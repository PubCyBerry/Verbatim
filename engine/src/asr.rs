//! 음성 인식 모델.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use verbatim_core::{audio::samples_to_ms, fmt, language, speaker::Word};
pub use verbatim_nn::Unsaved;
use verbatim_nn::{
    cohere::{self, Style},
    generate::Stop,
    gguf::Gguf,
    qwen, transcript, whisper,
};

use crate::{
    Result,
    cpp::CppModel,
    error, info,
    npu::{self, length::Lengths},
    runtime,
    sys::transcribe_status as Status,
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
    /// `language`가 `None`일 때의 후보. 글이 후보에 없는 언어로 나오면 첫째 언어로 다시 전사한다. 비어 있으면 다시 하지 않는다.
    pub candidates: Vec<String>,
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
    /// 전사한 언어의 코드. 모델이 정한 언어를 그대로 썼으면 `None`.
    pub language: Option<String>,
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
        let (text, words, language) = (text.to_owned(), Vec::new(), None);
        Self { text, status, audio_ms, wall_ms, mel_ms, encode_ms, decode_ms, words, language }
    }
}

/// 실행 중인 전사를 다른 스레드에서 중단시키는 신호.
#[derive(Clone, Debug, Default)]
pub struct Abort(pub(crate) Arc<AtomicBool>);

impl Abort {
    pub fn set(&self, value: bool) {
        self.0.store(value, Ordering::Relaxed);
    }

    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// NPU의 그래프를 처음 실행하는 전사의 앞뒤에 호출된다.
///
/// 그래프가 여러 개면 저마다 처음 실행될 때 호출된다. `which`는 그 일을 구별하는 번호이고, 모델 파일이 같으면 다음 실행에서도
/// 같다. 그 도중에 앱이 종료되는 경우를 다음 실행에서 알아낼 수 있도록 기록하는 데 쓴다.
pub trait FirstRun: Send {
    fn enter(&self, which: u32);
    fn exit(&self, which: u32);
}

/// 모델을 실행하는 엔진.
enum Backend {
    Cpp(CppModel),
    Cohere(Box<cohere::Session>),
    Qwen(Box<qwen::Session>),
    Whisper(Box<whisper::Session>),
}

impl Backend {
    /// 정한 언어로 한 번 전사한다. `words`는 이 모델이 단어 타임스탬프를 만들 수 있는지 여부.
    fn run(&mut self, pcm: &[f32], options: &AsrOptions, words: bool, abort: &Abort) -> Transcript {
        let mut transcript = match self {
            Self::Cpp(model) => {
                let status = model.transcribe(pcm, options);
                let (text, [mel_ms, encode_ms, decode_ms]) = model.result();
                let words = if options.words && words { model.words() } else { Vec::new() };
                let (audio_ms, wall_ms, language) = (0, 0, None);
                Transcript { text, status, audio_ms, wall_ms, mel_ms, encode_ms, decode_ms, words, language }
            }
            Self::Cohere(session) => {
                let style = if options.clean { Style::Clean } else { Style::Verbatim };
                let options = cohere::Options { language: options.language.as_deref(), style, words: options.words };
                from_nn(session.transcribe(pcm, &options, &abort.0))
            }
            Self::Qwen(session) => {
                let options = qwen::Options { language: options.language.as_deref(), vocabulary: &options.vocabulary };
                from_nn(session.transcribe(pcm, &options, &abort.0))
            }
            Self::Whisper(session) => {
                let language = options.language.as_deref();
                let options = whisper::Options { language, vocabulary: &options.vocabulary };
                from_nn(session.transcribe(pcm, &options, &abort.0))
            }
        };
        transcript.language.clone_from(&options.language);
        transcript
    }
}

/// 음성 인식 모델 하나.
pub struct Asr {
    // 정리하는 순서가 선언한 순서다. backend가 abort를 읽으므로 먼저 정리한다.
    backend: Backend,
    abort: Abort,
    /// 모델 구조와 이름.
    pub description: String,
    /// clean과 verbatim 모드를 고를 수 있는 모델인지 여부. Cohere Transcribe 2만 해당한다.
    pub supports_style: bool,
    /// 단어 타임스탬프를 내는 모델인지 여부.
    pub supports_words: bool,
    /// 다른 모델이 쓴 글에 단어 타임스탬프를 붙일 수 있는 모델인지 여부. Cohere Transcribe 2 계열만 해당한다.
    pub can_align: bool,
    pub first_run: Option<Box<dyn FirstRun>>,
    /// NPU용 encoder의 그래프가 받는 길이.
    lengths: Lengths,
}

impl Asr {
    pub fn open(path: &Path, threads: usize, placement: Placement) -> Result<Self> {
        Self::open_stored(path, threads, placement, None)
    }

    /// 다시 놓은 가중치를 `store` 폴더에서 찾아 쓴다. 없으면 [`unsaved`](Self::unsaved)로 저장할 수 있다.
    pub fn open_stored(path: &Path, threads: usize, placement: Placement, store: Option<&Path>) -> Result<Self> {
        let arch = Gguf::open(path).and_then(|gguf| Ok(gguf.text("general.architecture")?.to_owned()));
        let arch = arch.map_err(|e| format!("cannot read the model: {e}"))?;
        let failed = |e: verbatim_nn::Error| format!("model load failed: {e}");
        let mut lengths = Lengths::default();
        let (backend, variant) = match arch.as_str() {
            cohere::ARCHITECTURE => {
                let (encoder, own) = on_npu(placement, npu::cohere_encoder)?.unzip();
                lengths = own.unwrap_or_default();
                let session = cohere::Session::open(path, threads, encoder, store).map_err(failed)?;
                let variant = session.variant().to_owned();
                (Backend::Cohere(Box::new(session)), variant)
            }
            qwen::ARCHITECTURE => {
                let encoder = on_npu(placement, npu::qwen_encoder)?;
                let session = qwen::Session::open(path, threads, encoder, store).map_err(failed)?;
                let variant = session.variant().to_owned();
                (Backend::Qwen(Box::new(session)), variant)
            }
            whisper::ARCHITECTURE => {
                let encoder = on_npu(placement, npu::whisper_encoder)?;
                let session = whisper::Session::open(path, threads, encoder, store).map_err(failed)?;
                let variant = session.variant().to_owned();
                (Backend::Whisper(Box::new(session)), variant)
            }
            _ => return Self::open_cpp(path, threads, placement),
        };
        let is_cohere = matches!(backend, Backend::Cohere(_));
        Ok(Self {
            abort: Abort::default(),
            description: format!("{arch} / {variant}"),
            supports_style: is_cohere,
            supports_words: is_cohere,
            can_align: is_cohere,
            first_run: None,
            lengths,
            backend,
        })
    }

    /// 모델 구조와 상관없이 transcribe.cpp로 연다. [`open`](Self::open)이 여는 엔진과 결과를 비교할 때 쓴다.
    pub fn open_cpp(path: &Path, threads: usize, placement: Placement) -> Result<Self> {
        let abort = Abort::default();
        let model = CppModel::open(path, threads, placement, &abort)?;
        Ok(Self {
            abort,
            description: model.description.clone(),
            supports_style: model.supports_style,
            supports_words: model.supports_words,
            can_align: false,
            first_run: None,
            lengths: Lengths::default(),
            backend: Backend::Cpp(model),
        })
    }

    /// encoder를 NPU에서 실행하는지 여부. NPU로 열었어도 실행하다가 실패하면 CPU로 바꾸고 false가 된다.
    pub fn on_npu(&self) -> bool {
        match &self.backend {
            Backend::Cpp(model) => model.on_npu(),
            Backend::Cohere(session) => session.has_external(),
            Backend::Qwen(session) => session.has_external(),
            Backend::Whisper(session) => session.has_external(),
        }
    }

    /// NPU용 encoder의 그래프가 받는 길이.
    pub(crate) fn lengths(&self) -> &Lengths {
        &self.lengths
    }

    /// 다음 전사부터 쓸 CPU 스레드 수를 바꾼다. transcribe.cpp의 모델은 연 뒤에 바꿀 수 없어 그대로 둔다.
    pub fn set_threads(&mut self, threads: usize) {
        match &mut self.backend {
            Backend::Cpp(_) => {}
            Backend::Cohere(session) => session.set_threads(threads),
            Backend::Qwen(session) => session.set_threads(threads),
            Backend::Whisper(session) => session.set_threads(threads),
        }
    }

    /// 실행 중인 [`transcribe`](Self::transcribe)를 다른 스레드에서 중단시키는 신호.
    pub fn abort(&self) -> Abort {
        self.abort.clone()
    }

    /// `store`에 있는 가중치만으로 열 수 있는지 여부. 그러면 모델 파일을 미리 읽을 필요가 없다.
    pub fn is_saved(path: &Path, store: &Path, on_npu: bool) -> bool {
        verbatim_nn::is_saved(path, store, on_npu)
    }

    /// `store`에서 이 모델에 쓸 수 없는 옛 파일을 지운다. 모델을 열기 전에 부른다.
    pub fn clean(path: &Path, store: &Path) {
        verbatim_nn::clean(path, store);
    }

    /// 아직 파일에 없는 가중치. 저장한 뒤에 [`reopen`](Self::reopen)을 부른다.
    pub fn unsaved(&self) -> Option<Unsaved> {
        match &self.backend {
            Backend::Cpp(_) => None,
            Backend::Cohere(session) => session.unsaved(),
            Backend::Qwen(session) => session.unsaved(),
            Backend::Whisper(session) => session.unsaved(),
        }
    }

    /// 저장이 끝난 가중치를 메모리에서 버리고 파일의 것으로 바꾼다. 결과는 같다.
    pub fn reopen(&mut self) -> Result<()> {
        let reopened = match &mut self.backend {
            Backend::Cpp(_) => Ok(()),
            Backend::Cohere(session) => session.reopen(),
            Backend::Qwen(session) => session.reopen(),
            Backend::Whisper(session) => session.reopen(),
        };
        reopened.map_err(|e| e.to_string())
    }

    /// 계산에 쓰는 메모리를 돌려준다. 모델은 열린 채로 남는다.
    pub fn trim(&mut self) {
        match &mut self.backend {
            Backend::Cpp(_) => {}
            Backend::Cohere(session) => session.trim(),
            Backend::Qwen(session) => session.trim(),
            Backend::Whisper(session) => session.trim(),
        }
    }

    pub fn transcribe(&mut self, pcm: &[f32], options: &AsrOptions) -> Transcript {
        let words = options.words && self.supports_words;
        // NPU가 실패해 CPU로 바뀐 뒤에는 드라이버 코드를 실행하지 않는다.
        let which = self.lengths.first(pcm.len(), words).filter(|_| self.on_npu());
        let guard = self.first_run.as_ref().zip(which);
        if let Some((guard, which)) = guard {
            guard.enter(which);
        }
        let started = Instant::now();
        let mut transcript = self.backend.run(pcm, options, self.supports_words, &self.abort);
        // 모델은 지원하는 모든 언어 가운데서 고르므로, 한국어로 말해도 일본어로 받아쓰는 일이 있다.
        if options.language.is_none()
            && transcript.usable()
            && let Some(usual) = options.candidates.first()
            && language::is_foreign(&transcript.text, &options.candidates)
        {
            info!("verbatim-native", "transcribing again in {usual}: the text is in another language");
            let options = AsrOptions { language: Some(usual.clone()), ..options.clone() };
            let again = self.backend.run(pcm, &options, self.supports_words, &self.abort);
            if again.usable() || again.aborted() {
                let first = std::mem::replace(&mut transcript, again);
                transcript.mel_ms += first.mel_ms;
                transcript.encode_ms += first.encode_ms;
                transcript.decode_ms += first.decode_ms;
            }
        }
        transcript.audio_ms = samples_to_ms(pcm.len());
        transcript.wall_ms = started.elapsed().as_millis() as u64;
        if let Some((guard, which)) = guard {
            guard.exit(which);
            // 중단된 전사는 모델을 끝까지 실행하지 않았으므로 다음 전사에서 다시 기록한다.
            if !transcript.aborted() {
                self.lengths.ran(pcm.len(), words);
            }
        }
        transcript
    }

    /// `text`를 음성에 맞춰 정렬해 단어 타임스탬프를 구한다. 전사는 하지 않고 encoder만 실행한다.
    ///
    /// 정렬하지 못하면 비어 있다. [`can_align`](Self::can_align)이 false이거나 음성이 encoder 한 번에 들어가지 않는
    /// 경우다. `language`가 `None`이면 글자의 종류를 보고 언어를 정한다.
    pub fn align(&mut self, pcm: &[f32], language: Option<&str>, transcript: &str) -> Vec<Word> {
        let Backend::Cohere(session) = &mut self.backend else { return Vec::new() };
        let words = session.align(pcm, language, transcript, &self.abort.0);
        words.inspect_err(|e| error!("verbatim-native", "alignment failed: {e}")).map_or_else(|_| Vec::new(), to_words)
    }
}

/// NPU를 쓰기로 했으면 `open`으로 NPU용 encoder를 연다.
fn on_npu<T>(placement: Placement, open: impl FnOnce(&Path) -> Result<T>) -> Result<Option<T>> {
    let Placement::Npu(dir) = placement else { return Ok(None) };
    let encoder = open(dir).map_err(|e| format!("NPU encoder: {e}"))?;
    info!("verbatim-native", "NPU encoder loaded from {}", dir.display());
    Ok(Some(encoder))
}

fn from_nn(result: verbatim_nn::Result<transcript::Transcript>) -> Transcript {
    let mut out = Transcript {
        text: String::new(),
        status: Status::TRANSCRIBE_ERR_BACKEND,
        audio_ms: 0,
        wall_ms: 0,
        mel_ms: 0.0,
        encode_ms: 0.0,
        decode_ms: 0.0,
        words: Vec::new(),
        language: None,
    };
    match result {
        Ok(result) => {
            result.failures.iter().for_each(|e| error!("verbatim-native", "continued without a failed part: {e}"));
            let ms = |time: std::time::Duration| time.as_secs_f32() * 1000.0;
            out.status = match result.stop {
                Stop::End => Status::TRANSCRIBE_OK,
                Stop::Limit => Status::TRANSCRIBE_ERR_OUTPUT_TRUNCATED,
                Stop::Repeated => Status::TRANSCRIBE_ERR_OUTPUT_REPETITION,
                Stop::Aborted => Status::TRANSCRIBE_ERR_ABORTED,
            };
            out.text = result.text;
            out.words = to_words(result.words);
            out.mel_ms = ms(result.times.mel);
            out.encode_ms = ms(result.times.encoder);
            out.decode_ms = ms(result.times.decoder + result.times.words);
        }
        Err(e) => error!("verbatim-native", "transcription failed: {e}"),
    }
    out
}

fn to_words(words: Vec<transcript::Word>) -> Vec<Word> {
    let word = |word: transcript::Word| Word {
        text: word.text.replace('\n', " "),
        start_ms: word.start_ms as i64,
        end_ms: word.end_ms as i64,
    };
    words.into_iter().map(word).collect()
}
