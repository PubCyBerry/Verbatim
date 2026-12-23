//! 음성 인식 모델.

use std::{
    ffi::{CString, c_void},
    path::Path,
    ptr::{self, NonNull},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use verbatim_core::{audio::samples_to_ms, fmt, speaker::Word};

use crate::{
    Result, info, npu, path_text,
    runtime::{self, check, init_struct, text},
    sys::{self, transcribe_status as Status},
};

/// 모델을 올릴 장치.
#[derive(Clone, Copy, Debug)]
pub enum Placement<'a> {
    Cpu,
    /// 이 폴더에 있는 파일로 encoder만 NPU에서 실행하고 나머지는 CPU에서 실행한다.
    Npu(&'a Path),
}

/// 전사 한 번에 쓰는 설정.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AsrOptions {
    /// 언어 코드. `None`이면 자동 감지.
    pub language: Option<String>,
    /// true면 간투어와 반복을 제거한 clean 모드, false면 verbatim 모드. 모델이 지원하지 않으면 무시된다.
    pub clean: bool,
    /// 단어 타임스탬프도 구할지 여부. 모델이 지원하지 않으면 무시된다.
    pub words: bool,
    /// 음성에 나올 수 있는 단어. 앞에 있을수록 먼저 쓴다. 모델이 지원하지 않으면 무시된다.
    pub vocabulary: Vec<String>,
}

/// 전사 결과.
#[derive(Clone, Debug)]
pub struct Transcript {
    pub text: String,
    status: Status,
    pub audio_ms: u64,
    pub wall_ms: u64,
    pub mel_ms: f32,
    pub encode_ms: f32,
    pub decode_ms: f32,
    /// 단어 타임스탬프. 요청하지 않았거나 모델이 지원하지 않으면 비어 있다.
    pub words: Vec<Word>,
}

impl Transcript {
    pub fn aborted(&self) -> bool {
        self.status == Status::TRANSCRIBE_ERR_ABORTED
    }

    /// 출력 한도나 반복 감지로 중간에 끊겼지만 글은 쓸 수 있는지 여부.
    pub fn truncated(&self) -> bool {
        matches!(self.status, Status::TRANSCRIBE_ERR_OUTPUT_TRUNCATED | Status::TRANSCRIBE_ERR_OUTPUT_REPETITION)
    }

    /// 글을 쓸 수 있는지 여부.
    pub fn usable(&self) -> bool {
        self.status == Status::TRANSCRIBE_OK || self.truncated()
    }

    /// 런타임이 돌려준 상태 코드.
    pub fn status_code(&self) -> i32 {
        self.status.0 as i32
    }

    pub fn status_text(&self) -> &'static str {
        runtime::status_text(self.status)
    }

    pub fn rtfx(&self) -> f64 {
        fmt::rtfx(self.audio_ms, self.wall_ms)
    }

    /// 시험에서 쓰는 결과.
    #[cfg(test)]
    pub(crate) fn fake(text: &str, audio_ms: u64, wall_ms: u64, aborted: bool) -> Self {
        let status = if aborted { Status::TRANSCRIBE_ERR_ABORTED } else { Status::TRANSCRIBE_OK };
        let (mel_ms, encode_ms, decode_ms) = (0.0, 0.0, 0.0);
        Self { text: text.to_owned(), status, audio_ms, wall_ms, mel_ms, encode_ms, decode_ms, words: Vec::new() }
    }
}

/// 실행 중인 전사를 다른 스레드에서 중단시키는 신호.
#[derive(Clone, Debug, Default)]
pub struct Abort(Arc<AtomicBool>);

impl Abort {
    pub fn set(&self, value: bool) {
        self.0.store(value, Ordering::Relaxed);
    }

    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// 첫 전사의 앞뒤에 호출된다.
///
/// NPU의 그래프는 첫 전사 때 처음 실행된다. 그 도중에 앱이 종료되는 경우를 다음 실행에서 알아낼 수 있도록 기록하는 데 쓴다.
pub trait FirstRun: Send {
    fn enter(&self);
    fn exit(&self);
}

/// 모델 하나와 세션 하나.
pub struct Asr {
    session: NonNull<sys::transcribe_session>,
    abort: Abort,
    /// NPU에서 실행하는 encoder. 세션이 부르므로 세션보다 나중에 정리해야 한다. 필드는 Drop::drop이 끝난 뒤에 정리된다.
    npu: Option<npu::Encoder>,
    /// 런타임이 보고한 모델 구조와 이름.
    pub description: String,
    /// clean과 verbatim 모드를 고를 수 있는 모델인지 여부. Cohere Transcribe 2만 해당한다.
    pub supports_style: bool,
    /// 단어 타임스탬프를 내는 모델인지 여부.
    pub supports_words: bool,
    /// 음성에 나올 수 있는 단어를 미리 알려 줄 수 있는 모델인지 여부.
    supports_vocabulary: bool,
    /// 다른 모델이 쓴 글에 단어 타임스탬프를 붙일 수 있는 모델인지 여부. Cohere Transcribe 2 계열만 해당한다.
    pub can_align: bool,
    pub first_run: Option<Box<dyn FirstRun>>,
}

// SAFETY: 세션은 한 번에 한 스레드에서만 쓰면 되고, 모든 호출이 &mut self를 거친다.
unsafe impl Send for Asr {}

impl Asr {
    pub fn open(path: &Path, threads: usize, placement: Placement) -> Result<Self> {
        let mut load = init_struct(sys::transcribe_model_load_params_init);
        load.backend = sys::transcribe_backend_request::TRANSCRIBE_BACKEND_CPU;
        let mut params = init_struct(sys::transcribe_session_params_init);
        params.n_threads = threads as i32;

        let path = path_text(path)?;
        let mut session = ptr::null_mut();
        // SAFETY: 인자는 모두 호출이 끝날 때까지 살아 있다.
        check(unsafe { sys::transcribe_open(path.as_ptr(), &load, &params, &mut session) })
            .map_err(|e| format!("transcribe_open failed: {e}"))?;
        let session = NonNull::new(session).ok_or("transcribe_open returned no session")?;

        let abort = Abort::default();
        // SAFETY: session은 방금 연 세션이고 model은 세션이 살아 있는 동안 유효하다.
        // abort의 메모리는 Arc라 옮겨지지 않고 세션보다 오래 산다.
        let mut asr = unsafe {
            sys::transcribe_set_abort_callback(
                session.as_ptr(),
                Some(is_aborted),
                Arc::as_ptr(&abort.0).cast_mut().cast(),
            );
            let model = sys::transcribe_get_model(session.as_ptr());
            let arch = text(sys::transcribe_model_arch_string(model));
            let variant = text(sys::transcribe_model_variant_string(model));
            let mut caps = init_struct(sys::transcribe_capabilities_init);
            let supports_words = check(sys::transcribe_model_get_capabilities(model, &mut caps)).is_ok()
                && matches!(
                    caps.max_timestamp_kind,
                    sys::transcribe_timestamp_kind::TRANSCRIBE_TIMESTAMPS_WORD
                        | sys::transcribe_timestamp_kind::TRANSCRIBE_TIMESTAMPS_TOKEN
                );
            let style = sys::transcribe_feature::TRANSCRIBE_FEATURE_TRANSCRIPT_STYLE;
            let vocabulary = sys::transcribe_feature::TRANSCRIBE_FEATURE_VOCABULARY;
            Self {
                session,
                abort,
                npu: None,
                description: format!("{arch} / {variant}"),
                supports_style: sys::transcribe_model_supports(model, style),
                supports_words,
                supports_vocabulary: sys::transcribe_model_supports(model, vocabulary),
                can_align: arch == "cohere_v2" && supports_words,
                first_run: None,
            }
        };

        if let Placement::Npu(dir) = placement {
            let arch = asr.description.split(' ').next().unwrap_or_default();
            // SAFETY: 세션은 열려 있고, encoder는 asr이 갖고 있다가 세션을 닫은 뒤에 정리한다.
            let encoder = unsafe { npu::attach(asr.session.as_ptr(), arch, dir) };
            asr.npu = Some(encoder.map_err(|e| format!("NPU encoder: {e}"))?);
            info!("verbatim-native", "NPU encoder loaded from {}", dir.display());
        }
        Ok(asr)
    }

    /// encoder를 NPU에서 실행하는지 여부.
    pub fn on_npu(&self) -> bool {
        self.npu.is_some()
    }

    /// 실행 중인 [`transcribe`](Self::transcribe)를 다른 스레드에서 중단시키는 신호.
    pub fn abort(&self) -> Abort {
        self.abort.clone()
    }

    pub fn transcribe(&mut self, pcm: &[f32], options: &AsrOptions) -> Transcript {
        let mut params = init_struct(sys::transcribe_run_params_init);
        params.task = sys::transcribe_task::TRANSCRIBE_TASK_TRANSCRIBE;
        // 정하지 않으면 라이브러리가 단어 타임스탬프를 구하므로, 쓰지 않을 때는 head를 계산하지 않도록 명시한다.
        params.timestamps = if options.words && self.supports_words {
            sys::transcribe_timestamp_kind::TRANSCRIBE_TIMESTAMPS_WORD
        } else {
            sys::transcribe_timestamp_kind::TRANSCRIBE_TIMESTAMPS_NONE
        };
        // 이 모드가 없는 모델에 값을 주면 라이브러리가 전사할 때마다 경고를 남긴다.
        if self.supports_style {
            params.transcript_style = if options.clean {
                sys::transcribe_transcript_style::TRANSCRIBE_TRANSCRIPT_STYLE_CLEAN
            } else {
                sys::transcribe_transcript_style::TRANSCRIBE_TRANSCRIPT_STYLE_VERBATIM
            };
        }

        let terms = if self.supports_vocabulary { &options.vocabulary[..] } else { &[] };
        let terms: Vec<CString> = terms.iter().filter_map(|term| CString::new(term.as_str()).ok()).collect();
        let pointers: Vec<_> = terms.iter().map(|term| term.as_ptr()).collect();
        if !pointers.is_empty() {
            (params.vocabulary, params.n_vocabulary) = (pointers.as_ptr(), pointers.len() as i32);
        }

        if let Some(guard) = &self.first_run {
            guard.enter();
        }
        let started = Instant::now();
        let status = self.run(pcm, options.language.as_deref(), &mut params);
        let wall_ms = started.elapsed().as_millis() as u64;
        if let Some(guard) = &self.first_run {
            guard.exit();
            // 중단된 전사는 모델을 끝까지 실행하지 않았으므로 다음 전사에서 다시 기록한다.
            if status != Status::TRANSCRIBE_ERR_ABORTED {
                self.first_run = None;
            }
        }

        let session = self.session.as_ptr();
        let mut timings = init_struct(sys::transcribe_timings_init);
        // SAFETY: 결과는 다음 실행까지 세션에 남아 있고 여기서 복사한다.
        let full_text = unsafe {
            sys::transcribe_get_timings(session, &mut timings);
            text(sys::transcribe_full_text(session)).trim().to_owned()
        };
        Transcript {
            text: full_text,
            status,
            audio_ms: samples_to_ms(pcm.len()),
            wall_ms,
            mel_ms: timings.mel_ms,
            encode_ms: timings.encode_ms,
            decode_ms: timings.decode_ms,
            words: if options.words && self.supports_words { self.words() } else { Vec::new() },
        }
    }

    /// `text`를 음성에 맞춰 정렬해 단어 타임스탬프를 구한다. 전사는 하지 않고 encoder만 실행한다.
    ///
    /// 정렬하지 못하면 비어 있다. [`can_align`](Self::can_align)이 false이거나 음성이 encoder 한 번에 들어가지 않는
    /// 경우다. `language`가 `None`이면 글자의 종류를 보고 언어를 정한다.
    pub fn align(&mut self, pcm: &[f32], language: Option<&str>, transcript: &str) -> Vec<Word> {
        if !self.can_align || transcript.trim().is_empty() {
            return Vec::new();
        }
        let Ok(transcript) = CString::new(transcript) else { return Vec::new() };
        // SAFETY: 세션은 이 글을 복사한다.
        let status = unsafe { sys::transcribe_cohere_v2_set_align_text(self.session.as_ptr(), transcript.as_ptr()) };
        if status != Status::TRANSCRIBE_OK {
            return Vec::new();
        }
        let mut params = init_struct(sys::transcribe_run_params_init);
        params.task = sys::transcribe_task::TRANSCRIBE_TASK_TRANSCRIBE;
        params.timestamps = sys::transcribe_timestamp_kind::TRANSCRIBE_TIMESTAMPS_WORD;
        if self.run(pcm, language, &mut params) == Status::TRANSCRIBE_OK { self.words() } else { Vec::new() }
    }

    fn run(&mut self, pcm: &[f32], language: Option<&str>, params: &mut sys::transcribe_run_params) -> Status {
        let language = language.and_then(|code| CString::new(code).ok());
        params.language = language.as_ref().map_or(ptr::null(), |code| code.as_ptr());
        // SAFETY: 인자는 모두 호출이 끝날 때까지 살아 있다.
        unsafe { sys::transcribe_run(self.session.as_ptr(), pcm.as_ptr(), pcm.len() as i32, params) }
    }

    /// 마지막 실행이 구한 단어 타임스탬프.
    fn words(&self) -> Vec<Word> {
        let session = self.session.as_ptr();
        // SAFETY: 결과는 다음 실행까지 세션에 남아 있고 여기서 복사한다.
        unsafe {
            (0..sys::transcribe_n_words(session))
                .filter_map(|index| {
                    let mut word = init_struct(sys::transcribe_word_init);
                    check(sys::transcribe_get_word(session, index, &mut word)).ok()?;
                    Some(Word { text: text(word.text).replace('\n', " "), start_ms: word.t0_ms, end_ms: word.t1_ms })
                })
                .collect()
        }
    }
}

impl Drop for Asr {
    fn drop(&mut self) {
        // SAFETY: 세션은 이 객체만 갖고 있다.
        unsafe { sys::transcribe_session_free(self.session.as_ptr()) };
    }
}

unsafe extern "C" fn is_aborted(user_data: *mut c_void) -> bool {
    // SAFETY: open이 넘긴 AtomicBool의 주소다.
    unsafe { &*user_data.cast::<AtomicBool>() }.load(Ordering::Relaxed)
}
