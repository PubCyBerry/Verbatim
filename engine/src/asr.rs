//! 음성 인식 모델.

use std::{
    fs::File,
    io::Read,
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use verbatim_core::{
    audio::samples_to_ms,
    catalog::Model,
    dictionary,
    english::{self, Swap},
    fix::Listed,
    fmt, inflate, language,
    lessons::Past,
    mishear::{self, Offer},
    say,
    speaker::Word,
};
pub use verbatim_nn::{
    Unsaved,
    transcript::{Doubt, Other},
};
use verbatim_nn::{
    cohere::{self, External, Style},
    generate::Stop,
    gguf::Gguf,
    qwen, tiny,
    transcript::{self, Chosen},
    whisper,
};

use crate::{
    Result,
    before::{self, Spoken},
    error, gpu, info,
    missed::{self, Loud},
    npu::{self, length::Lengths},
    recheck::{self, Swapped},
};

/// 모델을 올릴 장치.
#[derive(Clone, Copy, Debug)]
pub enum Placement<'a> {
    Cpu,
    /// 모델 전체를 이 [`id`](crate::gpu::Gpu::id)의 GPU에서 실행한다. Cohere Transcribe 2만 된다.
    Gpu(&'a str),
    /// 이 폴더에 있는 파일로 encoder만 NPU에서 실행하고 나머지는 CPU에서 실행한다.
    Npu(&'a Path),
}

/// 적힌 말과 단어의 짝을 사용자가 앞서 어떻게 했는지 알려 주는 함수.
pub type Remembered = dyn Fn(&str, &str) -> Past + Send;

/// 전사 한 번에 쓰는 설정.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AsrOptions {
    /// 언어 코드. `None`이면 `candidates` 가운데서 정한다.
    pub language: Option<String>,
    /// `language`가 `None`일 때의 후보. 첫째가 늘 쓰는 언어다. 언어마다의 점수를 내는 모델은 이 가운데서 고른다. 다른 모델은 글이
    /// 후보가 쓰지 않는 문자로 나오면 첫째 언어로 다시 전사한다. 비어 있으면 모델이 정한 언어를 그대로 쓴다.
    ///
    /// 언어를 정했어도 `retry`가 켜져 있으면, 글에 빠진 말을 이 가운데의 다른 언어로 다시 듣는다.
    pub candidates: Vec<String>,
    /// `candidates`에서 고를 때 구간의 도중에 언어가 바뀌면 나눠서 받아쓸지 여부. 언어마다의 점수를 내는 모델에서만 쓴다.
    pub split: bool,
    /// true면 간투어와 반복을 제거한 clean 모드, false면 verbatim 모드. 모델이 지원하지 않으면 무시된다.
    pub clean: bool,
    /// 단어 타임스탬프도 구할지 여부. 모델이 지원하지 않으면 무시된다.
    pub words: bool,
    /// 음성에 나올 수 있는 단어. 앞에 있을수록 먼저 쓴다. 모델이 지원하지 않으면 무시된다.
    pub vocabulary: Vec<String>,
    /// 사용자가 받아쓴 글을 고쳐서 배운 단어. `vocabulary`와 함께, 그 단어로도 들리는 자리를 찾는 데만 쓴다.
    pub learned: Vec<String>,
    /// 시간이 더 걸려도 다시 전사할지 여부. worker가 최종 결과에서만 켠다. Whisper는 말이 가득한 긴 음성에서 글이 거의 나오지 않으면
    /// 나눠서 다시 전사하고, Cohere Transcribe 2는 글에 빠진 말만 다른 언어로 다시 듣고, 앱은 다른 모델로 다시 받아쓴다.
    pub retry: bool,
    /// 바로 앞에 한 말. 오래된 것부터 있다. 들어가는 만큼만 함께 듣는다. 모델이 지원하지 않으면 무시된다.
    pub before: Vec<Arc<Spoken>>,
    /// `before`까지 합쳐 이만큼(샘플 수)은 함께 듣는다. 0이면 듣지 않는다.
    pub joined: usize,
    /// CPU로 실행할 때 `before`까지 합쳐 이만큼(샘플 수)을 넘지 않는다. NPU는 짧게 들어도 걸리는 시간이 거의 같으므로 보지 않는다.
    pub affordable: usize,
}

/// 전사 결과.
#[derive(Clone, Debug)]
pub struct Transcript {
    pub text: String,
    /// 멈춘 이유. 실패했으면 `None`.
    stop: Option<Stop>,
    pub audio_ms: u64,
    /// 함께 들은 앞 구간의 길이. 함께 듣지 않았거나 그 결과를 쓰지 않았으면 0이다.
    pub before_ms: u64,
    pub wall_ms: u64,
    /// `wall_ms` 가운데 최종 결과에서만 하는 일의 시간. 글이 너무 적어 나눠서 다시 전사하거나, 다른 모델로 다시 받아쓰는 시간이다.
    pub retry_ms: u64,
    pub mel_ms: f32,
    pub encode_ms: f32,
    pub decode_ms: f32,
    /// 단어 타임스탬프. 요청하지 않았거나 모델이 지원하지 않으면 비어 있다.
    pub words: Vec<Word>,
    /// 글에서 사전의 단어로 바꾼 낱말. 바꾼 것이 없으면 `None`. 글이 그 뒤에 달라졌을 수 있다.
    pub listed: Option<Listed>,
    /// 사전의 단어로도 들리지만 저절로 바꾸지 않은 말. 글에는 적힌 그대로 있다.
    pub offers: Vec<Offer>,
    /// 전사한 언어의 코드. 모델이 정한 언어를 그대로 썼으면 `None`.
    pub language: Option<String>,
    /// 한글로 적힌 영어를 바꿀 낱말. `text`는 모델이 적은 글 그대로이고, 앱이 구간에 적을 때 바꾼다.
    pub swaps: Vec<Swap>,
    /// 같은 구간의 다음 전사도 `language`로 해야 하는지 여부. 언어를 바꿔 다시 전사했을 때만 true다.
    pub keep_language: bool,
    /// 말하는 언어가 바뀐 곳에서 나눠 전사했는지 여부. 그러면 글에 여러 언어가 섞여 있다.
    pub mixed: bool,
    /// 말소리가 있었는데 글이 나오지 않았는지 여부. 다른 모델로 다시 받아써 볼 만하다.
    pub unwritten: bool,
    /// 이 글을 받아쓴 음성 모델. 모델을 여는 쪽이 적는다.
    pub model: Option<Model>,
    /// `mixed`일 때 언어가 바뀐 곳마다 시작한 시각(ms)과 언어 코드.
    languages: Vec<(i64, String)>,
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
        before_ms: 0,
        wall_ms: 0,
        retry_ms: 0,
        mel_ms: 0.0,
        encode_ms: 0.0,
        decode_ms: 0.0,
        words: Vec::new(),
        listed: None,
        offers: Vec::new(),
        language: None,
        swaps: Vec::new(),
        keep_language: false,
        mixed: false,
        unwritten: false,
        model: None,
        languages: Vec::new(),
    };

    /// 여러 구간을 한 번에 전사한 이 결과에서, `start_ms`에 시작하는 구간 하나의 것. 걸린 시간은 구간의 길이로 나눈다.
    pub(crate) fn part(&self, text: String, words: Vec<Word>, start_ms: i64, samples: usize) -> Self {
        let spoken = |word: &Word| {
            let at = start_ms + (word.start_ms + word.end_ms) / 2;
            self.languages.iter().rev().find(|(from, _)| *from <= at).map(|(_, language)| language)
        };
        let (first, last) = (words.first().and_then(spoken), words.last().and_then(spoken));
        let (language, mixed) = (last.or(self.language.as_ref()).cloned(), first != last);
        let audio_ms = samples_to_ms(samples);
        let share = audio_ms as f64 / self.audio_ms.max(1) as f64;
        let split = |ms: f32| ms * share as f32;
        Self {
            text,
            words,
            audio_ms,
            wall_ms: (self.wall_ms as f64 * share) as u64,
            retry_ms: (self.retry_ms as f64 * share) as u64,
            mel_ms: split(self.mel_ms),
            encode_ms: split(self.encode_ms),
            decode_ms: split(self.decode_ms),
            language,
            mixed,
            unwritten: false,
            listed: None,
            offers: self.offers.clone(),
            languages: Vec::new(),
            swaps: Vec::new(),
            stop: self.stop,
            before_ms: 0,
            keep_language: self.keep_language,
            model: self.model,
        }
    }

    /// 이 결과를 다른 모델로 다시 받아써 볼 만한지 여부.
    ///
    /// 말이 없던 음성이면 다른 모델이 없는 말을 지어낼 수 있다.
    pub fn may_be_rewritten(&self) -> bool {
        self.usable() && !self.text.trim().is_empty()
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
    /// 다시 받아쓰지 못했거나, 글이 없거나 크게 짧거나, 이 결과는 온전한데 `again`이 도중에 끊겼으면 바꾸지 않는다. 두 언어를 이어 말한 글에서 한
    /// 언어가 빠졌을 때도 바꾸지 않는다.
    pub fn rewritten(self, again: Self, spent_ms: u64) -> (Self, bool) {
        let cut = again.truncated() && !self.truncated();
        // 긴 말을 정상으로 마치고도 글을 거의 다 빠뜨리는 모델이 있다.
        let (length, before) = (spoken_length(&again.text), spoken_length(&self.text));
        let lost = !self.truncated() && before > LONG_TEXT && 2 * length < before;
        let scripts = |text: &str| (text.contains(is_hangul), text.contains(|c: char| c.is_ascii_alphabetic()));
        let ((korean, latin), (korean_again, latin_again)) = (scripts(&self.text), scripts(&again.text));
        let one_sided = self.mixed && (korean && !korean_again || latin && !latin_again);
        let better = again.usable() && !again.text.trim().is_empty() && !cut && !lost && !one_sided;
        let times = Self {
            wall_ms: self.wall_ms + spent_ms,
            retry_ms: self.retry_ms + spent_ms,
            mel_ms: self.mel_ms + again.mel_ms,
            encode_ms: self.encode_ms + again.encode_ms,
            decode_ms: self.decode_ms + again.decode_ms,
            ..self
        };
        // 언어는 바꾸지 않는다. 같은 구간과 다음 구간의 언어를 이 값으로 정한다.
        let written = if better {
            let mixed = times.mixed || again.mixed;
            let Self { text, stop, words, listed, offers, model, .. } = again;
            Self { text, stop, words, listed, offers, model, mixed, ..times }
        } else {
            times
        };
        (written, better)
    }

    /// 앞 구간(`spoken`)과 함께 들은 결과를 믿기 어려워, 이 구간만 다시 들어 봐야 하는지 여부.
    fn is_doubtful(&self, spoken: &[Arc<Spoken>]) -> bool {
        self.usable()
            && (self.text.trim().is_empty()
                || self.truncated()
                || self.is_sparse()
                || before::repeats(&self.text, spoken))
    }

    /// 앞의 언어를 따라 받아쓴 글이 그 언어가 쓰지 않는 문자이면, 그 문자를 쓰는 후보의 언어로 적는다. 자동 포맷이 언어마다 다르다.
    fn name_language(&mut self, candidates: &[String]) {
        let fits = |language: &String| !language::is_foreign(&self.text, std::slice::from_ref(language));
        if self.language.as_ref().is_some_and(|language| !fits(language))
            && let Some(other) = candidates.iter().find(|language| fits(language))
        {
            self.language = Some(other.clone());
        }
    }

    /// 글의 낱말 가운데 `words`에 있는 것의 `swaps`. 자리는 `words`의 처음부터 센다.
    pub(crate) fn swaps_in(&self, words: Range<usize>) -> Vec<Swap> {
        let inside = |swap: &&Swap| words.start <= swap.words.start && swap.words.end <= words.end;
        let moved = |swap: &Swap| Swap {
            words: swap.words.start - words.start..swap.words.end - words.start,
            text: swap.text.clone(),
        };
        self.swaps.iter().filter(inside).map(moved).collect()
    }

    /// `start_ms`부터 `end_ms`까지는 `other`로 말했다고 적는다.
    fn add_language(&mut self, start_ms: i64, end_ms: i64, other: &str) {
        let main = self.language.clone().unwrap_or_default();
        if self.languages.is_empty() {
            self.languages.push((0, main.clone()));
        }
        let after =
            self.languages.iter().rev().find(|(from, _)| *from <= end_ms).map_or(main, |(_, code)| code.clone());
        self.languages.retain(|(from, _)| *from < start_ms || *from > end_ms);
        let at = self.languages.partition_point(|(from, _)| *from < start_ms);
        self.languages.splice(at..at, [(start_ms, other.to_owned()), (end_ms, after)]);
        self.mixed = true;
    }

    /// 말한 시간에 견줘 글이 너무 적은지 여부. 앞과 다른 언어로 말하면 앞의 끝만 이어 적고 멈추기도 한다.
    fn is_sparse(&self) -> bool {
        // 구간의 앞뒤에 둔 여유를 뺀다.
        let ms = self.audio_ms.saturating_sub(450);
        ms > 800 && spoken_length(&self.text) as u64 * 1_000 < 5 * ms
    }

    /// 믿기 어려운 이 결과 대신 혼자 들은 `alone`을 쓸지 여부.
    fn is_better_alone(&self, alone: &Self) -> bool {
        let (own, other) = (spoken_length(&self.text), spoken_length(&alone.text));
        let fuller = !self.is_sparse() || other >= 2 * own;
        alone.usable() && !alone.text.trim().is_empty() && (self.truncated() || !alone.truncated() && fuller)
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
            None => Some(say::app::cannot_run()),
            Some(Stop::Aborted) => Some(say::app::interrupted()),
            Some(Stop::End | Stop::Limit | Stop::Repeated) => None,
        }
    }

    pub fn rtfx(&self) -> f64 {
        fmt::rtfx(self.audio_ms, self.wall_ms)
    }

    /// 시험에서 쓰는, 같은 말을 되풀이해 끊긴 결과.
    #[cfg(test)]
    pub(crate) fn fake_repeated(text: &str, audio_ms: u64) -> Self {
        Self { stop: Some(Stop::Repeated), ..Self::written(text, audio_ms, 1) }
    }

    /// 시험에서 쓰는 결과.
    #[cfg(test)]
    pub(crate) fn fake(text: &str, audio_ms: u64, wall_ms: u64, aborted: bool) -> Self {
        let stop = Some(if aborted { Stop::Aborted } else { Stop::End });
        Self { stop, ..Self::written(text, audio_ms, wall_ms) }
    }
}

/// TinyASR의 모델 파일을 푼 크기의 한도. 가장 큰 모델도 45 MB가 안 된다.
const MOST_TINY_BYTES: u64 = 64 << 20;
/// 이보다 짧은 말(샘플 수)에서는 한글로 적힌 영어를 찾지 않는다. 짧은 한국어는 영어로 들으면 그럴듯한 영어가 되기도 한다. "알겠어"는
/// "guess"가 된다.
const LEAST_ENGLISH: usize = 16_000 * 3 / 2;
/// 큰 소리와 조용한 때의 차이(dB)가 이보다 작으면 소음이 크다고 보고 한글로 적힌 영어를 찾지 않는다. 소음이 크면 한국어도 많이 틀려서 거의 모든
/// 구간을 다시 듣게 되고, 틀린 한국어를 영어로 바꾸기도 한다.
const QUIET: f32 = 20.0;
/// 영어의 점수가 한국어보다 이만큼까지 낮으면 영어가 섞였는지 들어 본다. 한국어만 또렷하게 말하면 대부분 이보다 낮다.
const ENGLISH_NEAR: f32 = -12.0;
/// 영어로 받아쓴 글의 로그 확률이 한국어로 받아쓴 글보다 이만큼까지 낮으면 믿는다. 한국어만 말한 것을 영어로 받아쓰면 훨씬 낮다.
const ENGLISH_GAIN: f32 = -2.0;
/// 낱말의 가장 낮은 로그 확률이 이보다 높으면 모델이 헷갈리지 않은 것으로 본다.
const SURE: f32 = -0.2;

/// 한글로 적힌 영어를 찾아볼 만한지 여부.
pub fn may_have_english(pcm: &[f32], said: &Transcript, options: &AsrOptions) -> bool {
    let korean = said.language.as_deref() == Some("ko") && options.candidates.iter().any(|code| code == "en");
    korean
        && !said.mixed
        && said.usable()
        && !said.truncated()
        && pcm.len() >= LEAST_ENGLISH
        && english::is_suspected(&said.text)
        && missed::contrast(pcm) >= QUIET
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
    Tiny(Box<tiny::Session>),
}

impl Backend {
    /// 정한 언어로 한 번 전사한다. `pcm`의 앞에서 `said`의 두 번째 값만큼은 이미 첫 번째 값으로 적은 것으로 본다.
    fn run(&mut self, pcm: &[f32], options: &AsrOptions, said: (&str, usize), abort: &Abort) -> Transcript {
        let mut transcript = match self {
            Self::Cohere(session) => {
                let style = if options.clean { Style::Clean } else { Style::Verbatim };
                let (language, candidates) = (options.language.as_deref(), &options.candidates[..]);
                let options = cohere::Options {
                    language,
                    candidates,
                    split: options.split,
                    said: said.0,
                    said_samples: said.1,
                    style,
                    words: options.words,
                };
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
            Self::Tiny(session) => {
                // 정한 언어와 상관없이 모델의 언어로 받아쓴다. 한국어 모델은 영어로 한 말을 로마자로 적기도 하고, 그러면 언어를 알 수 없다.
                let mut transcript = from_nn(session.transcribe(pcm, &abort.0));
                let (own, text) = (session.language(), &transcript.text);
                let known = own != "ko" || text.is_empty() || text.contains(is_hangul);
                transcript.language = known.then(|| own.to_owned());
                return transcript;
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
    /// 단어로 바꾸지 않을 짝과, 물어보지 않고 바꿔도 되는 짝.
    pub past: Option<Box<Remembered>>,
    /// NPU용 encoder의 그래프가 받는 길이.
    lengths: Lengths,
    opened_on_gpu: bool,
    /// 바로 앞의 전사에서 사전의 단어로 바꾼 글.
    swapped: Option<Swapped>,
}

impl Asr {
    pub fn open(path: &Path, threads: usize, placement: Placement) -> Result<Self> {
        Self::open_stored(path, threads, placement, None)
    }

    /// 다시 놓은 가중치를 `store` 폴더에서 찾아 쓴다. 없으면 [`unsaved`](Self::unsaved)로 저장할 수 있다.
    pub fn open_stored(path: &Path, threads: usize, placement: Placement, store: Option<&Path>) -> Result<Self> {
        if is_tiny(path) {
            if matches!(placement, Placement::Gpu(_)) {
                return Err("tinyasr does not run on a GPU".to_owned());
            }
            return Self::open_tiny(path, threads);
        }
        let arch = Gguf::open(path).and_then(|gguf| Ok(gguf.text("general.architecture")?.to_owned()));
        let arch = arch.map_err(|e| format!("cannot read the model: {e}"))?;
        let failed = |e: verbatim_nn::Error| format!("model load failed: {e}");
        let mut lengths = Lengths::default();
        let (backend, variant) = match arch.as_str() {
            cohere::ARCHITECTURE => {
                let external = if let Placement::Gpu(id) = placement {
                    gpu::load(id, path, threads).map_err(|e| format!("GPU: {e}"))?
                } else {
                    let (encoder, own) = on_npu(placement, npu::cohere_encoder)?.unzip();
                    lengths = own.unwrap_or_default();
                    External { encoder, decoder: None }
                };
                let session = cohere::Session::open_on(path, threads, external, store).map_err(failed)?;
                let variant = session.variant().to_owned();
                (Backend::Cohere(Box::new(session)), variant)
            }
            _ if matches!(placement, Placement::Gpu(_)) => return Err(format!("{arch} does not run on a GPU")),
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
            past: None,
            lengths,
            opened_on_gpu: matches!(placement, Placement::Gpu(_)),
            swapped: None,
            backend,
        })
    }

    /// 가중치를 다시 놓는 시간이 짧아 파일로 저장하지 않는다.
    fn open_tiny(path: &Path, threads: usize) -> Result<Self> {
        let failed = |e: &dyn std::fmt::Display| format!("model load failed: {e}");
        let packed = File::open(path).map_err(|e| failed(&e))?;
        let bytes = inflate::gunzip(packed, MOST_TINY_BYTES).map_err(|e| failed(&e))?;
        let session = tiny::Session::new(bytes, threads).map_err(|e| failed(&e))?;
        Ok(Self {
            abort: Abort::default(),
            description: format!("tinyasr / {}", session.language()),
            supports_style: false,
            supports_words: true,
            can_align: false,
            first_run: None,
            past: None,
            lengths: Lengths::default(),
            opened_on_gpu: false,
            swapped: None,
            backend: Backend::Tiny(Box::new(session)),
        })
    }

    /// encoder를 NPU에서 실행하는지 여부. NPU로 열었어도 실행하다가 실패하면 CPU로 바꾸고 false가 된다.
    pub fn on_npu(&self) -> bool {
        !self.opened_on_gpu && self.has_external()
    }

    /// 모델 전체를 GPU에서 실행하는지 여부. GPU로 열었어도 실행하다가 실패하면 CPU로 바꾸고 false가 된다. 그 뒤에 GPU로 다시 열려면 이
    /// 모델을 먼저 버려야 한다. 그러지 않으면 잃은 장치가 다시 열린다.
    pub fn on_gpu(&self) -> bool {
        self.opened_on_gpu && self.has_external()
    }

    fn has_external(&self) -> bool {
        match &self.backend {
            Backend::Cohere(session) => session.has_external(),
            Backend::Qwen(session) => session.has_external(),
            Backend::Whisper(session) => session.has_external(),
            Backend::Tiny(_) => false,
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
            Backend::Tiny(session) => session.set_threads(threads),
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
            Backend::Tiny(_) => None,
        }
    }

    /// 저장이 끝난 가중치를 메모리에서 버리고 파일의 것으로 바꾼다. 결과는 같다.
    pub fn reopen(&mut self) -> Result<()> {
        let reopened = match &mut self.backend {
            Backend::Cohere(session) => session.reopen(),
            Backend::Qwen(session) => session.reopen(),
            Backend::Whisper(session) => session.reopen(),
            Backend::Tiny(_) => Ok(()),
        };
        reopened.map_err(|e| e.to_string())
    }

    /// 바로 앞의 전사에서 모델이 헷갈린 낱말. `text`가 그 글과 다르거나 모델이 지원하지 않으면 비어 있다.
    ///
    /// `known`은 글의 자리와, 그 자리에 올 수 있다고 이미 아는 말이다. 전사를 멈추는 신호로 이것도 멈춘다.
    pub fn doubts(&mut self, text: &str, known: &[(Range<usize>, String)]) -> Vec<Doubt> {
        let Backend::Cohere(session) = &mut self.backend else { return Vec::new() };
        match self.swapped.take().filter(|swapped| swapped.text == text) {
            // 음성 모델은 자기가 적은 글에서만 찾을 수 있다.
            Some(swapped) => swapped.carry(session.doubts(&swapped.heard, known, &self.abort.0)),
            None => session.doubts(text, known, &self.abort.0),
        }
    }

    /// 방금 전사한 글에서 사전의 단어로도 들리는 자리를 찾는다. 사용자가 두 번 고른 짝은 바꾸고, 나머지는 물어볼 것으로 적어 둔다.
    fn recheck(&mut self, transcript: &mut Transcript, words: &[String]) {
        let Backend::Cohere(session) = &mut self.backend else { return };
        let started = Instant::now();
        let past = |wrong: &str, right: &str| self.past.as_ref().map_or(Past::New, |past| past(wrong, right));
        let guesses = mishear::find(&transcript.text, words, &past);
        if guesses.is_empty() {
            return;
        }
        let known: Vec<_> = guesses.iter().map(|guess| (guess.range.clone(), guess.text.clone())).collect();
        let (swaps, asked) = recheck::settle(&session.recheck(&transcript.text, &known, &self.abort.0), &guesses);
        transcript.offers = asked.into_iter().map(|guess| guess.offer(&transcript.text)).collect();
        let changed = swaps.len();
        if !swaps.is_empty() {
            let (text, words) = dictionary::put(&transcript.text, &transcript.words, &swaps);
            let heard = std::mem::replace(&mut transcript.text, text.clone());
            transcript.words = words;
            let swapped = Swapped { heard, swaps, text };
            transcript.listed = Some(swapped.listed());
            self.swapped = Some(swapped);
        }
        let took = started.elapsed().as_millis() as u64;
        transcript.retry_ms += took;
        // 말한 내용은 로그에 적지 않는다.
        let (asked, offered) = (guesses.len(), transcript.offers.len());
        info!("verbatim-native", "listed words: asked={asked} changed={changed} offered={offered} took={took}ms");
    }

    /// 계산에 쓰는 메모리를 돌려준다. 모델은 열린 채로 남는다.
    pub fn trim(&mut self) {
        self.swapped = None;
        match &mut self.backend {
            Backend::Cohere(session) => session.trim(),
            Backend::Qwen(session) => session.trim(),
            Backend::Whisper(session) => session.trim(),
            Backend::Tiny(session) => session.trim(),
        }
    }

    /// 말하는 언어가 바뀐 곳을 찾아 음성을 나눠 실행할 수 있는지 여부.
    fn may_split(&self, options: &AsrOptions) -> bool {
        let choosing = options.language.is_none() && options.candidates.len() > 1;
        matches!(self.backend, Backend::Cohere(_)) && options.split && choosing
    }

    /// 앞 구간을 합쳐 함께 들을 수 있는 길이. 듣지 못하면 0이다.
    ///
    /// NPU의 그래프는 다 채우지 않아도 걸리는 시간이 같으므로 채울 수 있는 만큼 듣는다.
    fn room(&self, samples: usize, options: &AsrOptions) -> usize {
        if !matches!(self.backend, Backend::Cohere(_)) || options.joined == 0 {
            return 0;
        }
        if !self.on_npu() {
            return options.joined.min(options.affordable);
        }
        self.lengths.room(samples.max(options.joined)).map_or(0, |room| room.min(before::MOST.max(options.joined)))
    }

    /// 여러 구간을 이어 한 번에 전사해도 되는지 여부. 언어가 자동이면 도중에 언어가 바뀐 곳을 찾을 수 있어야 한다.
    pub fn can_pack(&self, options: &AsrOptions) -> bool {
        let one = options.candidates.len() < 2 || options.split;
        options.language.is_some() || matches!(self.backend, Backend::Cohere(_)) && one
    }

    /// `pcm`을 글로 바꾼다. 앞 구간이 있으면 함께 듣는다. 다른 언어로 이어 한 말이 빠졌으면 그곳만 다시 듣는다.
    pub fn transcribe(&mut self, pcm: &[f32], options: &AsrOptions) -> Transcript {
        let able = options.retry && options.candidates.len() > 1 && matches!(self.backend, Backend::Cohere(_));
        let Some(loud) = able.then(|| Loud::new(pcm)).filter(Loud::is_long) else { return self.hear(pcm, options) };
        let mut said = self.hear(pcm, &AsrOptions { words: true, ..options.clone() });
        if said.usable() && !said.words.is_empty() {
            self.fill(&mut said, pcm, &loud, options);
        }
        if !options.words {
            said.words.clear();
        }
        said
    }

    /// 한글로 적힌 영어를 찾아 `said`에 바꿀 낱말을 적는다. `said`는 이 모델이 `pcm`을 받아쓴 것이다. 글은 그대로 둔다.
    ///
    /// 영어로 한 번 더 받아쓰므로 글을 보여 준 뒤에 부른다. 한글로 적힌 영어로 의심할 낱말이 없으면 모델을 실행하지 않는다.
    pub fn find_english(&mut self, pcm: &[f32], said: &mut Transcript, options: &AsrOptions) {
        if !may_have_english(pcm, said, options) {
            return;
        }
        let Backend::Cohere(session) = &mut self.backend else { return };
        let style = if options.clean { Style::Clean } else { Style::Verbatim };
        let started = Instant::now();
        let again = session.again(pcm, &said.text, ["ko", "en"], style, ENGLISH_NEAR, &self.abort.0);
        let again = again.inspect_err(|e| error!("verbatim-native", "listening in English failed: {e}"));
        let again = again.unwrap_or_default();
        said.swaps = again.as_ref().filter(|again| again.gain > ENGLISH_GAIN).map_or_else(Vec::new, |again| {
            let sure: Vec<bool> = again.lowest.iter().map(|&chance| chance > SURE).collect();
            english::swaps(&said.text, &again.text, &sure, &[&options.vocabulary[..], &options.learned].concat())
        });
        let took = started.elapsed().as_millis() as u64;
        info!(
            "verbatim-native",
            "English in Hangul: audio={}ms took={took}ms listened={} swapped={}",
            said.audio_ms,
            again.is_some(),
            said.swaps.len()
        );
        (said.wall_ms, said.retry_ms) = (said.wall_ms + took, said.retry_ms + took);
    }

    /// `said`에 빠진 말을 다른 언어로 다시 듣고 끼워 넣는다.
    fn fill(&mut self, said: &mut Transcript, pcm: &[f32], loud: &Loud, options: &AsrOptions) {
        let Some(other) = language::other(&said.text, &options.candidates).map(str::to_owned) else { return };
        let asked =
            AsrOptions { language: Some(other.clone()), clean: options.clean, words: true, ..AsrOptions::default() };
        // 다시 들을 때마다 확정이 늦어지므로 가장 긴 곳 하나만 듣는다.
        let Some(mut gap) = loud.without(&said.words).into_iter().max_by_key(ExactSizeIterator::len) else { return };
        let (mut text, mut words) = (said.text.clone(), said.words.clone());
        if other != "en" {
            missed::before_sentence(&mut gap, &mut words);
        }
        let again = self.hear(&pcm[gap.start..gap.end.min(pcm.len())], &asked);
        said.wall_ms += again.wall_ms;
        said.retry_ms += again.wall_ms;
        if again.aborted() {
            said.stop = again.stop;
            return;
        }
        let at_ms = samples_to_ms(gap.start) as i64;
        let whole = again.usable() && !again.truncated() && missed::is_speech(&again.text);
        let used = whole && missed::insert(&mut text, &mut words, at_ms, &again.text, &again.words);
        info!(
            "verbatim-native",
            "missed words: at={at_ms}ms audio={}ms language={other} took={}ms used={used}",
            again.audio_ms,
            again.wall_ms
        );
        if used {
            (said.text, said.words) = (text, words);
            said.add_language(at_ms, at_ms + again.audio_ms as i64, &other);
        }
    }

    fn hear(&mut self, pcm: &[f32], options: &AsrOptions) -> Transcript {
        let spoken = before::last(&options.before, pcm.len(), self.room(pcm.len(), options));
        let Some(near) = spoken.last() else { return self.transcribe_after(&[], pcm, options) };
        if let Some(language) = language_after(near, pcm.len(), options) {
            // 다른 언어의 글 뒤에 이으면 그 언어로 적거나 틀린 글이 된다.
            if language != near.language {
                return self.transcribe_after(&[], pcm, options);
            }
            let known = AsrOptions { language, split: false, ..options.clone() };
            let mut joined = self.transcribe_after(&spoken, pcm, &known);
            if options.language.is_none() {
                joined.name_language(&options.candidates);
            }
            if !joined.is_doubtful(&spoken) {
                return joined;
            }
            // 짧은 대답은 앞과 함께 들으면 빠지기도 한다.
            let alone = self.transcribe_after(&[], pcm, options);
            let spent = if joined.is_better_alone(&alone) { joined.wall_ms } else { alone.wall_ms };
            let mut result = if joined.is_better_alone(&alone) { alone } else { joined };
            (result.wall_ms, result.retry_ms) = (result.wall_ms + spent, result.retry_ms + spent);
            return result;
        }
        // 지금 구간만 듣고 언어를 정한 뒤, 앞과 같은 언어일 때만 함께 듣는다.
        let alone = self.transcribe_after(&[], pcm, options);
        if !alone.usable() || alone.mixed || alone.language.is_none() || alone.language != near.language {
            return alone;
        }
        let known = AsrOptions { language: alone.language.clone(), split: false, ..options.clone() };
        let joined = self.transcribe_after(&spoken, pcm, &known);
        let wall_ms = alone.wall_ms + joined.wall_ms;
        let keeps = joined.is_doubtful(&spoken) && joined.is_better_alone(&alone);
        Transcript { wall_ms, ..if keeps || joined.failure().is_some() && !joined.aborted() { alone } else { joined } }
    }

    fn transcribe_after(&mut self, spoken: &[Arc<Spoken>], current: &[f32], options: &AsrOptions) -> Transcript {
        let joined: Vec<f32>;
        let texts: Vec<&str> = spoken.iter().map(|spoken| spoken.text.as_str()).collect();
        let (text, mut pcm) = (texts.join(" "), current);
        if !spoken.is_empty() {
            let parts: Vec<&[f32]> = spoken.iter().map(|spoken| &spoken.pcm[..]).chain([current]).collect();
            joined = parts.concat();
            pcm = &joined;
        }
        let said = (text.as_str(), pcm.len() - current.len());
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
        let mut transcript = self.backend.run(pcm, options, said, &self.abort);
        // 점수를 내지 않는 모델은 지원하는 모든 언어 가운데서 고르므로, 한국어로 말해도 일본어로 받아쓰는 일이 있다.
        if transcript.language.is_none()
            && transcript.usable()
            && let Some(usual) = options.candidates.first()
            && language::is_foreign(&transcript.text, &options.candidates)
        {
            info!("verbatim-native", "transcribing again in {usual}: the text is in another language");
            let options = AsrOptions { language: Some(usual.clone()), ..options.clone() };
            let again = self.backend.run(pcm, &options, said, &self.abort);
            if again.usable() || again.aborted() {
                let first = std::mem::replace(&mut transcript, again);
                transcript.retry_ms += first.retry_ms;
                transcript.mel_ms += first.mel_ms;
                transcript.encode_ms += first.encode_ms;
                transcript.decode_ms += first.decode_ms;
                transcript.keep_language = true;
            }
        }
        if let Some((guard, which)) = guard {
            guard.exit(which);
            // 중단된 전사는 모델을 끝까지 실행하지 않았으므로 다음 전사에서 다시 기록한다.
            if !transcript.aborted() {
                self.lengths.ran(pcm.len(), words);
            }
        }
        self.swapped = None;
        if options.retry && transcript.usable() {
            self.recheck(&mut transcript, &[&options.vocabulary[..], &options.learned].concat());
        }
        if !spoken.is_empty() {
            transcript.text = before::without_ending(&transcript.text).to_owned();
        }
        transcript.audio_ms = samples_to_ms(current.len());
        transcript.before_ms = samples_to_ms(said.1);
        transcript.wall_ms = started.elapsed().as_millis() as u64;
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

/// TinyASR의 모델 파일인지 여부. 이 모델만 gzip으로 압축된 파일이다.
fn is_tiny(path: &Path) -> bool {
    let mut start = [0; 2];
    File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok() && inflate::is_gzip(&start)
}

/// 앞 구간(`near`)과 함께 들을 때 쓸 언어. 모델이 언어를 정하게 하려면 `Some(None)`이고, 지금 구간만 먼저 들어 봐야 알 수 있으면 `None`이다.
fn language_after(near: &Spoken, samples: usize, options: &AsrOptions) -> Option<Option<String>> {
    if options.language.is_some() {
        return Some(options.language.clone());
    }
    // 3초가 안 되는 말은 언어부터 틀리기 쉬우므로 앞의 언어를 따른다. 앞의 글과 함께 들으면 다른 언어로 한 짧은 말도 그 언어로 적는다.
    (samples < cohere::LONG || near.language.is_none()).then(|| near.language.clone())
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
            out.unwritten = result.unwritten;
            out.languages = result.languages.into_iter().map(|(at, language)| (at as i64, language)).collect();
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
    fn a_part_has_the_language_it_was_said_in() {
        let mut whole = Transcript::written("네 알겠습니다 See you 내일 봐요", 6_000, 60);
        (whole.language, whole.mixed) = (Some("ko".to_owned()), true);
        whole.languages = [(0, "ko"), (2_000, "en"), (4_500, "ko")].map(|(at, code)| (at, code.to_owned())).to_vec();
        let part = |start_ms, words: &[(i64, i64)]| {
            let word = |&(start_ms, end_ms): &(i64, i64)| Word { text: String::new(), start_ms, end_ms };
            let part = whole.part(String::new(), words.iter().map(word).collect(), start_ms, 32_000);
            (part.language.unwrap(), part.mixed)
        };
        assert_eq!(part(0, &[(100, 500), (600, 1_900)]), ("ko".to_owned(), false));
        assert_eq!(part(2_000, &[(100, 500), (600, 1_900)]), ("en".to_owned(), false));
        assert_eq!(part(4_000, &[(0, 400), (700, 1_900)]), ("ko".to_owned(), true));
        // 글이 없는 구간은 전체의 언어를 따른다.
        assert_eq!(part(2_000, &[]), ("ko".to_owned(), false));
    }

    #[test]
    fn a_part_has_its_own_swaps() {
        let swap = |words: Range<usize>, text: &str| Swap { words, text: text.to_owned() };
        let swaps = vec![swap(1..2, "customer"), swap(3..5, "user experience")];
        let whole = Transcript {
            swaps, ..Transcript::written("그 커스터머 의견은 유저 엑스피어런스", 9_000, 60)
        };
        assert_eq!(whole.swaps_in(0..3), [swap(1..2, "customer")]);
        assert_eq!(whole.swaps_in(3..5), [swap(0..2, "user experience")]);
        // 두 구간에 걸친 것은 어느 쪽에서도 바꾸지 않는다.
        assert!(whole.swaps_in(4..5).is_empty());
    }

    #[test]
    fn only_long_enough_korean_is_heard_again_in_english() {
        let options = AsrOptions { candidates: ["ko", "en"].map(str::to_owned).to_vec(), ..AsrOptions::default() };
        let said = |text: &str| Transcript { language: Some("ko".to_owned()), ..Transcript::written(text, 2_000, 60) };
        let hangul = said("유저 엑스피어런스가 별로야.");
        let sound = |quiet: f32| -> Vec<f32> {
            (0..LEAST_ENGLISH).map(|at| if at < LEAST_ENGLISH / 2 { quiet } else { 0.3 }).collect()
        };
        let long = sound(0.0);
        assert!(!may_have_english(&sound(0.1), &hangul, &options));
        assert!(may_have_english(&long, &hangul, &options));
        assert!(!may_have_english(&long[1..], &hangul, &options));
        assert!(!may_have_english(&long, &said("오늘 저녁에 학교에 가요."), &options));
        assert!(!may_have_english(&long, &hangul, &AsrOptions::default()));
        assert!(!may_have_english(&long, &Transcript { mixed: true, ..hangul.clone() }, &options));
        assert!(!may_have_english(&long, &Transcript { language: Some("en".to_owned()), ..hangul }, &options));
    }

    #[test]
    fn words_heard_again_have_their_own_language() {
        let mut said = Transcript { language: Some("ko".to_owned()), ..Transcript::written("글", 9_000, 60) };
        said.add_language(2_000, 4_000, "en");
        said.add_language(7_000, 9_000, "en");
        assert!(said.mixed && said.language.as_deref() == Some("ko"));
        let codes: Vec<_> = said.languages.iter().map(|(at, code)| (*at, code.as_str())).collect();
        assert_eq!(codes, [(0, "ko"), (2_000, "en"), (4_000, "ko"), (7_000, "en"), (9_000, "ko")]);
        // 다시 받아쓴 글에 두 언어가 있으면 다음 구간이 이 글에 이어 듣지 않게 한다.
        let first = Transcript::written("회의는 끝났습니다", 4_000, 60);
        let again = Transcript { mixed: true, ..Transcript::written("회의는 끝났습니다. See you.", 4_000, 60) };
        assert!(first.rewritten(again, 1).0.mixed);
        // 처음 모델이 다시 들어 채운 말을 다른 모델이 빠뜨렸으면 바꾸지 않는다.
        let mixed =
            || Transcript { mixed: true, ..Transcript::written("회의는 끝났읍니다. See you.", 4_000, 60) };
        assert!(!mixed().rewritten(Transcript::written("회의는 끝났습니다.", 4_000, 60), 1).1);
        assert!(mixed().rewritten(Transcript::written("회의는 끝났습니다. See you.", 4_000, 60), 1).1);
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
    fn short_words_follow_the_language_that_was_spoken() {
        let near = |language: Option<&str>| Spoken { language: language.map(str::to_owned), ..Spoken::default() };
        let options =
            |language: Option<&str>| AsrOptions { language: language.map(str::to_owned), ..Default::default() };
        let after = |near: &Spoken, samples, options: &AsrOptions| {
            language_after(near, samples, options).map(|language| language.unwrap_or("-".to_owned()))
        };
        let (short, long) = (cohere::LONG - 1, cohere::LONG);
        assert_eq!(after(&near(Some("ko")), short, &options(None)).as_deref(), Some("ko"));
        // 길게 말하면 언어를 다시 정한다.
        assert_eq!(after(&near(Some("ko")), long, &options(None)), None);
        // 모델이 고른 언어를 알 수 없으면 이번에도 모델에게 맡긴다.
        assert_eq!(after(&near(None), long, &options(None)).as_deref(), Some("-"));
        assert_eq!(after(&near(Some("ko")), short, &options(Some("en"))).as_deref(), Some("en"));
    }

    #[test]
    fn a_text_in_another_script_is_named_after_its_own_language() {
        let named = |text: &str, language: &str| {
            let mut said = Transcript { language: Some(language.to_owned()), ..Transcript::written(text, 1, 1) };
            said.name_language(&["ko", "en"].map(str::to_owned));
            said.language.unwrap()
        };
        assert_eq!(named("영화 진짜 재미있더라.", "en"), "ko");
        assert_eq!((named("See you.", "en"), named("네.", "ko")), ("en".to_owned(), "ko".to_owned()));
        // 한국어 사이의 로마자는 한국어 말에도 나온다.
        assert_eq!(named("OK.", "ko"), "ko");
    }

    #[test]
    fn a_short_answer_that_is_lost_after_other_words_is_heard_alone() {
        let spoken =
            [Arc::new(Spoken {
                id: 0, pcm: vec![], text: "저녁은 먹고 들어올 거야?".to_owned(), ..Spoken::default()
            })];
        let written = |text: &str| Transcript::written(text, 500, 10);
        let ended = |text: &str, stop| Transcript { stop: Some(stop), ..written(text) };
        let kept =
            |joined: &Transcript, alone: &Transcript| !joined.is_doubtful(&spoken) || !joined.is_better_alone(alone);
        // 말이 분명히 있는데 글이 비었다.
        assert!(!kept(&written(" "), &written("응.")));
        assert!(!kept(&written("저녁은 먹고 들어올 거야? 응."), &written("응.")));
        assert!(!kept(&ended("아니 아니 아니", Stop::Limit), &written("아니.")));
        // 혼자 들어도 글이 없으면 말이 아니었다.
        assert!(kept(&written(""), &written("")));
        assert!(kept(&written("저녁은 먹고 들어올 거야?"), &ended("저녁 저녁", Stop::Repeated)));
        // 다른 언어로 이어 한 말이 빠지고 앞의 끝만 남았다.
        let long = |text: &str| Transcript::written(text, 1_950, 10);
        assert!(!kept(&long("well."), &long("영화 진짜 재미있더라.")));
        assert!(
            kept(&long("well."), &long("well,")) && kept(&long("영화 진짜 재미있더라."), &long("영화 진짜 재밌어."))
        );
        // 천천히 한 짧은 대답은 혼자 들어도 짧다.
        assert!(kept(&long("네."), &long("네.")));
        // 온전하면 다시 듣지 않는다. 멈추라고 한 것과 실패한 것도 그대로 돌려준다.
        assert!(kept(&written("응."), &written("음.")));
        assert!(!ended("", Stop::Aborted).is_doubtful(&spoken) && !Transcript::EMPTY.is_doubtful(&spoken));
    }

    #[test]
    fn silence_is_not_written_again() {
        assert!(Transcript::written("글", 1, 1).may_be_rewritten());
        assert!(!Transcript::written(" ", 1, 1).may_be_rewritten());
        assert!(!Transcript::EMPTY.may_be_rewritten());
    }
}
