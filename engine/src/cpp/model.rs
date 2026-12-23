//! transcribe.cpp로 실행하는 음성 인식 모델.

use std::{
    ffi::{CString, c_void},
    path::Path,
    ptr::{self, NonNull},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use verbatim_core::speaker::Word;
use verbatim_nn::generate::Stop;

use super::{
    check,
    encoder::{self, Encoder},
    init, init_struct, path_text,
    sys::{self, transcribe_status as Status},
    text,
};
use crate::{
    Result,
    asr::{Abort, AsrOptions, Placement},
    error, info,
};

/// 모델 하나와 세션 하나.
pub(crate) struct CppModel {
    session: NonNull<sys::transcribe_session>,
    /// NPU에서 실행하는 encoder. 세션이 부르므로 세션보다 나중에 정리해야 한다. 필드는 Drop::drop이 끝난 뒤에 정리된다.
    npu: Option<Encoder>,
    pub description: String,
    pub supports_style: bool,
    pub supports_words: bool,
    supports_vocabulary: bool,
}

// SAFETY: 세션은 한 번에 한 스레드에서만 쓰면 되고, 모든 호출이 &mut self를 거친다.
unsafe impl Send for CppModel {}

impl CppModel {
    /// `abort`는 이 모델보다 오래 살아야 한다.
    pub fn open(path: &Path, threads: usize, placement: Placement, abort: &Abort) -> Result<Self> {
        init()?;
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

        // SAFETY: session은 방금 연 세션이고 model은 세션이 살아 있는 동안 유효하다.
        // abort의 메모리는 Arc라 옮겨지지 않고, 부르는 쪽이 세션보다 오래 갖고 있는다.
        let mut opened = unsafe {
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
                npu: None,
                description: format!("{arch} / {variant}"),
                supports_style: sys::transcribe_model_supports(model, style),
                supports_words,
                supports_vocabulary: sys::transcribe_model_supports(model, vocabulary),
            }
        };

        if let Placement::Npu(dir) = placement {
            let arch = opened.description.split(' ').next().unwrap_or_default();
            // SAFETY: 세션은 열려 있고, encoder는 opened가 갖고 있다가 세션을 닫은 뒤에 정리한다.
            let encoder = unsafe { encoder::attach(opened.session.as_ptr(), arch, dir) };
            opened.npu = Some(encoder.map_err(|e| format!("NPU encoder: {e}"))?);
            info!("verbatim-native", "NPU encoder loaded from {}", dir.display());
        }
        Ok(opened)
    }

    pub fn on_npu(&self) -> bool {
        self.npu.is_some()
    }

    /// 전사하고 멈춘 이유를 돌려준다. 실패했으면 `None`.
    pub fn transcribe(&mut self, pcm: &[f32], options: &AsrOptions) -> Option<Stop> {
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
        match self.run(pcm, options.language.as_deref(), &mut params) {
            Status::TRANSCRIBE_OK => Some(Stop::End),
            Status::TRANSCRIBE_ERR_OUTPUT_TRUNCATED => Some(Stop::Limit),
            Status::TRANSCRIBE_ERR_OUTPUT_REPETITION => Some(Stop::Repeated),
            Status::TRANSCRIBE_ERR_ABORTED => Some(Stop::Aborted),
            status => {
                error!("verbatim-native", "transcription failed: {}", check(status).unwrap_err());
                None
            }
        }
    }

    /// 마지막 실행이 만든 글과 mel, encoder, decoder의 시간(ms).
    pub fn result(&self) -> (String, [f32; 3]) {
        let session = self.session.as_ptr();
        let mut timings = init_struct(sys::transcribe_timings_init);
        // SAFETY: 결과는 다음 실행까지 세션에 남아 있고 여기서 복사한다.
        let text = unsafe {
            sys::transcribe_get_timings(session, &mut timings);
            text(sys::transcribe_full_text(session)).trim().to_owned()
        };
        (text, [timings.mel_ms, timings.encode_ms, timings.decode_ms])
    }

    fn run(&mut self, pcm: &[f32], language: Option<&str>, params: &mut sys::transcribe_run_params) -> Status {
        let language = language.and_then(|code| CString::new(code).ok());
        params.language = language.as_ref().map_or(ptr::null(), |code| code.as_ptr());
        // SAFETY: 인자는 모두 호출이 끝날 때까지 살아 있다.
        unsafe { sys::transcribe_run(self.session.as_ptr(), pcm.as_ptr(), pcm.len() as i32, params) }
    }

    /// 마지막 실행이 구한 단어 타임스탬프.
    pub fn words(&self) -> Vec<Word> {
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

impl Drop for CppModel {
    fn drop(&mut self) {
        // SAFETY: 세션은 이 객체만 갖고 있다.
        unsafe { sys::transcribe_session_free(self.session.as_ptr()) };
    }
}

unsafe extern "C" fn is_aborted(user_data: *mut c_void) -> bool {
    // SAFETY: open이 넘긴 AtomicBool의 주소다.
    unsafe { &*user_data.cast::<AtomicBool>() }.load(Ordering::Relaxed)
}
