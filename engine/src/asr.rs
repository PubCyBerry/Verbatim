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
    qwen,
    transcript::{self, Chosen},
    whisper,
};

use crate::{
    Result, error, info,
    npu::{self, length::Lengths},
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
    /// `language`가 `None`일 때의 후보. 첫째가 늘 쓰는 언어다. 언어마다의 점수를 내는 모델은 이 가운데서 고른다. 다른 모델은 글이
    /// 앞의 두 언어가 쓰지 않는 문자로 나오면 첫째 언어로 다시 전사한다. 비어 있으면 모델이 정한 언어를 그대로 쓴다.
    pub candidates: Vec<String>,
    /// `candidates`에서 고를 때 구간의 도중에 언어가 바뀌면 나눠서 받아쓸지 여부. 언어마다의 점수를 내는 모델에서만 쓴다.
    pub split: bool,
    /// true면 간투어와 반복을 제거한 clean 모드, false면 verbatim 모드. 모델이 지원하지 않으면 무시된다.
    pub clean: bool,
    /// 단어 타임스탬프도 구할지 여부. 모델이 지원하지 않으면 무시된다.
    pub words: bool,
    /// 음성에 나올 수 있는 단어. 앞에 있을수록 먼저 쓴다. 모델이 지원하지 않으면 무시된다.
    pub vocabulary: Vec<String>,
    /// 시간이 더 걸려도 다시 전사할지 여부. worker가 최종 결과에서만 켠다. Whisper는 말이 가득한 긴 음성에서 글이 거의 나오지 않으면
    /// 나눠서 다시 전사하고, 앱은 다른 모델로 다시 받아쓴다.
    pub retry: bool,
}

/// 전사 결과.
#[derive(Clone, Debug)]
pub struct Transcript {
    pub text: String,
    /// 멈춘 이유. 실패했으면 `None`.
    stop: Option<Stop>,
    pub audio_ms: u64,
    pub wall_ms: u64,
    /// `wall_ms` 가운데 최종 결과에서만 하는 일의 시간. 글이 너무 적어 나눠서 다시 전사하거나, 다른 모델로 다시 받아쓰는 시간이다.
    pub retry_ms: u64,
    pub mel_ms: f32,
    pub encode_ms: f32,
    pub decode_ms: f32,
    /// 단어 타임스탬프. 요청하지 않았거나 모델이 지원하지 않으면 비어 있다.
    pub words: Vec<Word>,
    /// 전사한 언어의 코드. 모델이 정한 언어를 그대로 썼으면 `None`.
    pub language: Option<String>,
    /// 같은 구간의 다음 전사도 `language`로 해야 하는지 여부. 언어를 바꿔 다시 전사했을 때만 true다.
    pub keep_language: bool,
    /// 말하는 언어가 바뀐 곳에서 나눠 전사했는지 여부. 그러면 글에 여러 언어가 섞여 있다.
    pub mixed: bool,
}

impl Transcript {
    /// 끝까지 전사한 결과. 엔진 밖의 시험에서 쓴다.
    pub fn written(text: &str, audio_ms: u64, wall_ms: u64) -> Self {
        Self { text: text.to_owned(), stop: Some(Stop::End), audio_ms, wall_ms, ..Self::EMPTY }
    }

    /// 실패한 결과.
    const EMPTY: Self = Self {
        text: String::new(),
        stop: None,
        audio_ms: 0,
        wall_ms: 0,
        retry_ms: 0,
        mel_ms: 0.0,
        encode_ms: 0.0,
        decode_ms: 0.0,
        words: Vec::new(),
        language: None,
        keep_language: false,
        mixed: false,
    };

    /// 이 결과를 다른 모델로 다시 받아써 볼 만한지 여부.
    ///
    /// 말이 없던 음성이면 다른 모델이 없는 말을 지어낼 수 있다. 여러 언어가 섞인 글은 한 언어로 다시 받아쓰면 나머지가 빠진다.
    pub fn may_be_rewritten(&self) -> bool {
        self.usable() && !self.text.trim().is_empty() && !self.mixed
    }

    /// 한글 낱말과 로마자 낱말이 둘 이상씩 있는지 여부. 모델이 언어를 알려 주지 않으면 이것으로 두 언어를 섞어 말했는지 짐작한다.
    pub fn mixes_scripts(&self) -> bool {
        let words = |starts: fn(char) -> bool| {
            self.text
                .split_whitespace()
                .filter(|word| word.chars().find(|c| c.is_alphanumeric()).is_some_and(starts))
                .count()
        };
        words(is_hangul) >= 2 && words(|c| c.is_ascii_alphabetic()) >= 2
    }

    /// 같은 음성을 다른 모델로 다시 받아쓴 `again`으로 바꾼다. `spent_ms`는 거기에 든 시간이다. 바꿨는지 여부도 돌려준다.
    ///
    /// 다시 받아쓰지 못했거나, 글이 없거나 크게 짧거나, 이 결과는 온전한데 `again`이 도중에 끊겼으면 바꾸지 않는다.
    pub fn rewritten(self, again: Self, spent_ms: u64) -> (Self, bool) {
        let cut = again.truncated() && !self.truncated();
        // 긴 말을 정상으로 마치고도 글을 거의 다 빠뜨리는 모델이 있다.
        let (length, before) = (spoken_length(&again.text), spoken_length(&self.text));
        let lost = !self.truncated() && before > LONG_TEXT && 2 * length < before;
        let better = again.usable() && !again.text.trim().is_empty() && !cut && !lost;
        let times = Self {
            wall_ms: self.wall_ms + spent_ms,
            retry_ms: self.retry_ms + spent_ms,
            mel_ms: self.mel_ms + again.mel_ms,
            encode_ms: self.encode_ms + again.encode_ms,
            decode_ms: self.decode_ms + again.decode_ms,
            ..self
        };
        // 언어는 바꾸지 않는다. 같은 구간과 다음 구간의 언어를 이 값으로 정한다.
        let written =
            if better { Self { text: again.text, stop: again.stop, words: again.words, ..times } } else { times };
        (written, better)
    }

    pub fn aborted(&self) -> bool {
        self.stop == Some(Stop::Aborted)
    }

    /// 출력 한도나 반복 감지로 중간에 끊겼지만 글은 쓸 수 있는지 여부.
    pub fn truncated(&self) -> bool {
        matches!(self.stop, Some(Stop::Limit | Stop::Repeated))
    }

    /// 글을 쓸 수 있는지 여부.
    pub fn usable(&self) -> bool {
        self.stop == Some(Stop::End) || self.truncated()
    }

    /// 로그에 적는 결과의 이름.
    pub fn status(&self) -> &'static str {
        match self.stop {
            Some(Stop::End) => "ok",
            Some(Stop::Limit) => "limit",
            Some(Stop::Repeated) => "repeated",
            Some(Stop::Aborted) => "aborted",
            None => "failed",
        }
    }

    /// 화면에 적는, 글을 쓸 수 없는 이유. 자세한 것은 로그에 있다.
    pub fn failure(&self) -> Option<&'static str> {
        match self.stop {
            None => Some("모델을 실행하지 못함"),
            Some(Stop::Aborted) => Some("중단됨"),
            Some(Stop::End | Stop::Limit | Stop::Repeated) => None,
        }
    }

    pub fn rtfx(&self) -> f64 {
        fmt::rtfx(self.audio_ms, self.wall_ms)
    }

    /// 시험에서 쓰는 결과.
    #[cfg(test)]
    pub(crate) fn fake(text: &str, audio_ms: u64, wall_ms: u64, aborted: bool) -> Self {
        let stop = Some(if aborted { Stop::Aborted } else { Stop::End });
        Self { stop, ..Self::written(text, audio_ms, wall_ms) }
    }
}

/// 이보다 긴 글만 다시 받아쓴 글과 길이를 견준다. 한글 20자다. 짧은 글은 "음" 같은 말만 빠져도 크게 짧아진다.
const LONG_TEXT: usize = 40;

fn is_hangul(c: char) -> bool {
    matches!(c, '가'..='힣' | 'ㄱ'..='ㅣ')
}

/// 말한 양을 견주는 길이. 로마자 한 자가 1이다.
///
/// 한글이나 한자 한 자는 로마자 두 자만큼으로 본다. "공일공"과 "010"처럼 숫자는 적는 방법에 따라 글자 수가 달라지므로 한 자를 넉넉히 센다.
fn spoken_length(text: &str) -> usize {
    let length = |c: char| match c {
        c if c.is_numeric() => 4,
        c if !c.is_alphanumeric() => 0,
        c if c.is_ascii() => 1,
        _ => 2,
    };
    text.chars().map(length).sum()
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

/// 구조마다 다른 모델의 실행.
enum Backend {
    Cohere(Box<cohere::Session>),
    Qwen(Box<qwen::Session>),
    Whisper(Box<whisper::Session>),
}

impl Backend {
    /// 정한 언어로 한 번 전사한다.
    fn run(&mut self, pcm: &[f32], options: &AsrOptions, abort: &Abort) -> Transcript {
        let mut transcript = match self {
            Self::Cohere(session) => {
                let style = if options.clean { Style::Clean } else { Style::Verbatim };
                let (language, candidates) = (options.language.as_deref(), &options.candidates[..]);
                let options =
                    cohere::Options { language, candidates, split: options.split, style, words: options.words };
                from_nn(session.transcribe(pcm, &options, &abort.0))
            }
            Self::Qwen(session) => {
                let options = qwen::Options { language: options.language.as_deref(), vocabulary: &options.vocabulary };
                from_nn(session.transcribe(pcm, &options, &abort.0))
            }
            Self::Whisper(session) => {
                let language = options.language.as_deref();
                let options = whisper::Options { language, vocabulary: &options.vocabulary, retry: options.retry };
                from_nn(session.transcribe(pcm, &options, &abort.0))
            }
        };
        if options.language.is_some() {
            transcript.language.clone_from(&options.language);
        }
        transcript
    }
}

/// 음성 인식 모델 하나.
pub struct Asr {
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
            _ => return Err(format!("unsupported model: {arch}")),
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

    /// encoder를 NPU에서 실행하는지 여부. NPU로 열었어도 실행하다가 실패하면 CPU로 바꾸고 false가 된다.
    pub fn on_npu(&self) -> bool {
        match &self.backend {
            Backend::Cohere(session) => session.has_external(),
            Backend::Qwen(session) => session.has_external(),
            Backend::Whisper(session) => session.has_external(),
        }
    }

    /// NPU용 encoder의 그래프가 받는 길이.
    pub(crate) fn lengths(&self) -> &Lengths {
        &self.lengths
    }

    /// 다음 전사부터 쓸 CPU 스레드 수를 바꾼다.
    pub fn set_threads(&mut self, threads: usize) {
        match &mut self.backend {
            Backend::Cohere(session) => session.set_threads(threads),
            Backend::Qwen(session) => session.set_threads(threads),
            Backend::Whisper(session) => session.set_threads(threads),
        }
    }

    /// 실행 중인 [`transcribe`](Self::transcribe)를 다른 스레드에서 중단시키는 신호.
    pub fn abort(&self) -> Abort {
        self.abort.clone()
    }

    /// 이제부터 `abort`가 켜지면 전사를 중단한다. 다른 모델과 같은 신호로 멈추게 할 때 쓴다.
    pub fn obey(&mut self, abort: &Abort) {
        self.abort = abort.clone();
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
            Backend::Cohere(session) => session.unsaved(),
            Backend::Qwen(session) => session.unsaved(),
            Backend::Whisper(session) => session.unsaved(),
        }
    }

    /// 저장이 끝난 가중치를 메모리에서 버리고 파일의 것으로 바꾼다. 결과는 같다.
    pub fn reopen(&mut self) -> Result<()> {
        let reopened = match &mut self.backend {
            Backend::Cohere(session) => session.reopen(),
            Backend::Qwen(session) => session.reopen(),
            Backend::Whisper(session) => session.reopen(),
        };
        reopened.map_err(|e| e.to_string())
    }

    /// 계산에 쓰는 메모리를 돌려준다. 모델은 열린 채로 남는다.
    pub fn trim(&mut self) {
        match &mut self.backend {
            Backend::Cohere(session) => session.trim(),
            Backend::Qwen(session) => session.trim(),
            Backend::Whisper(session) => session.trim(),
        }
    }

    /// 말하는 언어가 바뀐 곳을 찾아 음성을 나눠 실행할 수 있는지 여부.
    fn may_split(&self, options: &AsrOptions) -> bool {
        let choosing = options.language.is_none() && options.candidates.len() > 1;
        matches!(self.backend, Backend::Cohere(_)) && options.split && choosing
    }

    pub fn transcribe(&mut self, pcm: &[f32], options: &AsrOptions) -> Transcript {
        let words = options.words && self.supports_words;
        // NPU가 실패해 CPU로 바뀐 뒤에는 드라이버 코드를 실행하지 않는다.
        let which = if self.may_split(options) {
            self.lengths.first_of_parts(pcm.len(), words)
        } else {
            self.lengths.first(pcm.len(), words)
        };
        let which = which.filter(|_| self.on_npu());
        let guard = self.first_run.as_ref().zip(which);
        if let Some((guard, which)) = guard {
            guard.enter(which);
        }
        let started = Instant::now();
        let mut transcript = self.backend.run(pcm, options, &self.abort);
        // 점수를 내지 않는 모델은 지원하는 모든 언어 가운데서 고르므로, 한국어로 말해도 일본어로 받아쓰는 일이 있다.
        if transcript.language.is_none()
            && transcript.usable()
            && let Some(usual) = options.candidates.first()
            && language::is_foreign(&transcript.text, language::usual(&options.candidates))
        {
            info!("verbatim-native", "transcribing again in {usual}: the text is in another language");
            let options = AsrOptions { language: Some(usual.clone()), ..options.clone() };
            let again = self.backend.run(pcm, &options, &self.abort);
            if again.usable() || again.aborted() {
                let first = std::mem::replace(&mut transcript, again);
                transcript.retry_ms += first.retry_ms;
                transcript.mel_ms += first.mel_ms;
                transcript.encode_ms += first.encode_ms;
                transcript.decode_ms += first.decode_ms;
                transcript.keep_language = true;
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
    let mut out = Transcript::EMPTY;
    match result {
        Ok(result) => {
            result.failures.iter().for_each(|e| error!("verbatim-native", "continued without a failed part: {e}"));
            let ms = |time: std::time::Duration| time.as_secs_f32() * 1000.0;
            out.stop = Some(result.stop);
            out.text = result.text;
            if let Some(Chosen { language, lead }) = result.chosen {
                let lead = lead.map_or("-".to_owned(), |lead| format!("{lead:.1}"));
                info!("verbatim-native", "heard {language}, lead {lead}");
                out.language = Some(language);
            }
            out.mixed = result.mixed;
            out.words = to_words(result.words);
            out.retry_ms = result.times.retry.as_millis() as u64;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_written_again_keeps_the_language_and_counts_its_time_apart() {
        let word = |text: &str| Word { text: text.to_owned(), start_ms: 0, end_ms: 1 };
        let first = Transcript {
            language: Some("ko".to_owned()),
            keep_language: true,
            words: vec![word("뚫리나")],
            ..Transcript::written("뚫리나", 2_000, 100)
        };
        let again = Transcript { language: Some("ja".to_owned()), ..Transcript::written("들리나", 2_000, 280) };
        let (result, changed) = first.rewritten(again, 300);
        assert!(changed);
        assert_eq!((result.text.as_str(), result.words.len()), ("들리나", 0));
        assert_eq!((result.language.as_deref(), result.keep_language), (Some("ko"), true));
        // 중간 결과에 걸릴 시간은 두 값의 차이로 내다본다.
        assert_eq!((result.wall_ms, result.retry_ms), (400, 300));
    }

    #[test]
    fn a_worse_text_does_not_replace_the_first() {
        let first = || Transcript::written("온전한 글", 2_000, 100);
        let ended = |stop| Transcript { stop, ..Transcript::written("다른 글", 2_000, 100) };
        for again in [
            Transcript::EMPTY,
            Transcript::written(" ", 2_000, 100),
            ended(Some(Stop::Aborted)),
            ended(Some(Stop::Limit)),
            ended(Some(Stop::Repeated)),
        ] {
            let (result, changed) = first().rewritten(again, 300);
            assert_eq!((result.text.as_str(), result.status(), changed), ("온전한 글", "ok", false));
            assert_eq!((result.wall_ms, result.retry_ms), (400, 300));
        }
        // 처음 글도 끊겼으면 바꾼다.
        let cut = Transcript { stop: Some(Stop::Repeated), ..first() };
        let (result, changed) = cut.rewritten(ended(Some(Stop::Limit)), 300);
        assert_eq!((result.text.as_str(), result.status(), changed), ("다른 글", "limit", true));
    }

    #[test]
    fn a_text_that_lost_most_of_the_words_does_not_replace_the_first() {
        let replaced = |first: &str, again: &str| {
            let [first, again] = [first, again].map(|text| Transcript::written(text, 20_000, 100));
            first.rewritten(again, 1).1
        };
        let long = "내일 오후 세 시에 본관 회의실에서 만나서 자료를 함께 보고 정하기로 했습니다.";
        assert!(!replaced(long, "감사합니다."));
        assert!(!replaced("We will meet at the main hall tomorrow and go over the papers.", "Thank you."));
        assert!(replaced(long, "내일 세 시에 본관 회의실에서 만나 자료를 보고 정합니다."));
        // 되풀이하다가 끊긴 글은 길어도 온전하지 않다.
        for stop in [Stop::Repeated, Stop::Limit] {
            let first = Transcript { stop: Some(stop), ..Transcript::written(long, 20_000, 100) };
            assert!(first.rewritten(Transcript::written("감사합니다.", 20_000, 100), 1).1);
        }
        // 짧은 글은 견주지 않는다.
        assert!(replaced("음 그러니까 그 네.", "네."));
        // 숫자로 적으면 글자가 적다.
        assert!(replaced(
            "공일공 일이삼사 오육칠팔 그리고 공일공 팔칠육오 사삼이일",
            "010-1234-5678 그리고 010-8765-4321"
        ));
        assert!(replaced("one hundred twenty three thousand four hundred fifty six", "123,456"));
    }

    #[test]
    fn a_mix_of_languages_is_guessed_from_the_letters() {
        let mixes = |text: &str| Transcript::written(text, 1, 1).mixes_scripts();
        assert!(mixes("오늘 회의는 여기까지 하고 Let's meet again tomorrow."));
        assert!(!mixes("오늘은 Galaxy에서 시험합니다."));
        assert!(!mixes("오늘 회의는 여기까지 합니다.") && !mixes("See you tomorrow.") && !mixes(""));
    }

    #[test]
    fn silence_and_a_mix_of_languages_are_not_written_again() {
        assert!(Transcript::written("글", 1, 1).may_be_rewritten());
        assert!(!Transcript::written(" ", 1, 1).may_be_rewritten());
        assert!(!Transcript::EMPTY.may_be_rewritten());
        assert!(!Transcript { mixed: true, ..Transcript::written("글", 1, 1) }.may_be_rewritten());
    }
}
