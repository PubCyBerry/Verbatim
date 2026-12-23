//! 모델 파일 하나를 열어 음성을 글로 바꾼다.

use std::{
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use super::{
    align::{self, Labels, Scores},
    chunk,
    config::{Config, DECODER, Style, encoder_frames},
    draft::Previous,
    encoder::Encoder,
    heads::{Boundary, Ctc},
};
use crate::{
    Result,
    audio::{Mel, MelConfig},
    decoder::Decoder,
    generate::{Pools, Stop, generate},
    gguf::Gguf,
    kernels::Pool,
    text::{Tokenizer, unicode},
};

/// mel 프레임 하나의 길이.
const FRAME_MS: usize = 10;

/// 전사 한 번에 쓰는 설정.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    /// 언어 코드. `None`이면 모델이 언어를 정한다.
    pub language: Option<&'a str>,
    pub style: Style,
    /// 단어 타임스탬프도 구할지 여부.
    pub words: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub start_ms: usize,
    pub end_ms: usize,
}

#[derive(Clone, Debug)]
pub struct Transcript {
    pub text: String,
    pub words: Vec<Word>,
    pub stop: Stop,
    pub times: Times,
    /// decoder를 실행한 횟수와 만든 토큰 수.
    pub passes: usize,
    pub tokens: usize,
    /// 다른 방법으로 이어서 했거나 결과의 일부를 비운 실패. 글은 쓸 수 있다.
    pub failures: Vec<String>,
}

/// 단계마다 걸린 시간.
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    pub mel: Duration,
    pub encoder: Duration,
    pub decoder: Duration,
    /// 단어 타임스탬프.
    pub words: Duration,
}

/// encoder의 출력을 받을 곳.
#[derive(Default)]
pub struct Output {
    /// `[프레임][decoder width]`
    pub encoded: Vec<f32>,
    /// CTC head가 읽는 중간 출력. `[프레임][encoder width]`
    pub ctc: Vec<f32>,
    /// 단어 경계 head가 읽는 중간 출력. `[프레임][encoder width]`
    pub boundary: Vec<f32>,
}

/// NPU처럼 이 crate 밖에서 실행하는 부분. 하지 못하는 일에는 false를 돌려주면 CPU가 대신한다. 오류를
/// 돌려주면 그 뒤로는 부르지 않고 모두 CPU에서 한다.
pub trait ExternalEncoder: Send {
    /// mel(`[프레임][mel]`)을 계산해 `out`을 채운다. 배열의 크기는 맞춰져 있다. `heads`가 false이면 중간 출력은 비어
    /// 있다. 음성이 너무 길면 false를 돌려준다.
    fn encode(&mut self, mel: &[f32], heads: bool, out: &mut Output) -> Result<bool>;

    /// 방금 [`encode`](Self::encode)한 음성의 단어 경계 점수를 mel 프레임마다 (시작, 끝)으로 구한다.
    fn boundary(&mut self, _scores: &mut [[f32; 2]]) -> Result<bool> {
        Ok(false)
    }
}

/// 모델과 앞선 전사의 상태.
///
/// 받아쓰기는 말하는 동안 같은 구간을 처음부터 여러 번 전사한다. 앞의 전사와 이어지는 음성이면 mel을 다시 쓰고, 앞의 글을
/// decoder의 초안으로 쓴다.
pub struct Session {
    gguf: Arc<Gguf>,
    config: Config,
    pools: Pools,
    tokenizer: Tokenizer,
    labels: Labels,
    mel: Mel,
    /// CPU용 encoder. `external`이 하지 못하는 음성이 들어올 때까지 읽지 않는다.
    encoder: Option<Encoder>,
    external: Option<Box<dyn ExternalEncoder>>,
    /// `external`과 단어 타임스탬프에서 생긴 실패. 전사가 끝날 때 결과로 옮긴다.
    failures: Vec<String>,
    /// 마지막 encoder 실행을 `external`이 했는지 여부.
    on_external: bool,
    decoder: Decoder,
    ctc: Ctc,
    /// CPU에서 실행하는 단어 경계 head. 처음 필요할 때 읽는다.
    boundary: Option<Boundary>,
    /// 앞에서 전사한 음성과 조각마다의 토큰.
    previous: Vec<f32>,
    drafts: Vec<Vec<u32>>,
    /// 초안을 만들 때 쓴 prompt. 언어나 모드가 바뀌면 글도 달라진다.
    drafted_for: Vec<u32>,
    features: Vec<f32>,
    output: Output,
    /// `output`과 `features`가 `previous`의 어느 부분에서 나왔는지와, 중간 출력도 있는지 여부. 같은 음성을 언어만 바꿔 다시
    /// 전사할 때 encoder를 다시 실행하지 않는다.
    encoded: Option<(Range<usize>, bool)>,
    /// 단어 경계 점수.
    scores: Vec<[f32; 2]>,
}

impl Session {
    /// `external`이 있으면 CPU용 encoder의 가중치는 필요할 때 읽는다.
    pub fn open(path: &Path, threads: usize, external: Option<Box<dyn ExternalEncoder>>) -> Result<Self> {
        let gguf = Arc::new(Gguf::open(path)?);
        let config = Config::load(&gguf)?;
        let mut pools = Pools::new(threads);
        let pool = &mut pools.many;
        let tokenizer = Tokenizer::load(&gguf)?;
        let mel = MelConfig::read(&gguf)?;
        if mel.n_mels != config.encoder.mels || mel.hop != FRAME_MS * 16 {
            return Err("unsupported audio format of the model".into());
        }
        let mel = Mel::new(mel)?;
        let encoder = if external.is_none() { Some(load_encoder(&gguf, &config, pool)?) } else { None };
        let session = Self {
            labels: Labels::load(&gguf, &tokenizer)?,
            mel,
            decoder: Decoder::load(&gguf, &config.decoder, &DECODER, pool)?,
            ctc: Ctc::load(&gguf, &config)?,
            boundary: None,
            previous: Vec::new(),
            drafts: Vec::new(),
            drafted_for: Vec::new(),
            features: Vec::new(),
            output: Output::default(),
            encoded: None,
            scores: Vec::new(),
            gguf,
            config,
            pools,
            tokenizer,
            encoder,
            external,
            on_external: false,
            failures: Vec::new(),
        };
        session.gguf.release();
        Ok(session)
    }

    /// 파일에 적힌 모델의 이름.
    pub fn variant(&self) -> &str {
        self.gguf.text("stt.variant").unwrap_or_default()
    }

    /// encoder를 이 crate 밖에서 실행하는지 여부. 실패한 뒤로는 false다.
    pub fn has_external(&self) -> bool {
        self.external.is_some()
    }

    /// 다음 계산부터 쓸 스레드 수를 바꾼다. 결과는 스레드 수와 상관없이 같다.
    pub fn set_threads(&mut self, threads: usize) {
        self.pools = Pools::new(threads);
    }

    /// 계산에 쓰는 메모리와 앞선 전사의 음성을 돌려준다. 가중치는 남으므로 다음 전사는 다시 열지 않고 할 수 있다.
    pub fn trim(&mut self) {
        self.previous = Vec::new();
        self.drafts.clear();
        self.mel.reset();
        self.features = Vec::new();
        self.output = Output::default();
        self.encoded = None;
        self.scores = Vec::new();
        self.decoder.trim();
        if let Some(encoder) = &mut self.encoder {
            encoder.trim();
        }
        self.gguf.release();
    }

    /// 항목마다 차지하는 바이트.
    pub fn memory(&self) -> Vec<(&'static str, usize)> {
        let output = [&self.output.encoded, &self.output.ctc, &self.output.boundary];
        let mut parts = self.decoder.memory();
        parts.extend([
            ("encoder: weights", self.encoder.as_ref().map_or(0, Encoder::weights)),
            ("word boundary head: weights", self.boundary.as_ref().map_or(0, Boundary::weights)),
            ("encoder outputs", output.iter().map(|values| size_of_val(&values[..])).sum()),
            ("mel", size_of_val(&self.features[..])),
            ("previous audio", size_of_val(&self.previous[..])),
        ]);
        parts
    }

    /// 16 kHz 음성을 글로 바꾼다. `stop`이 켜지면 그때까지 만든 글을 돌려준다.
    pub fn transcribe(&mut self, pcm: &[f32], options: &Options, stop: &AtomicBool) -> Result<Transcript> {
        let prompt = self.config.prompt(options.language, options.style)?;
        self.continue_from(pcm);
        if self.drafted_for != prompt {
            self.drafts.clear();
            self.drafted_for.clone_from(&prompt);
        }
        let mut out = Transcript {
            text: String::new(),
            words: Vec::new(),
            stop: Stop::End,
            times: Times::default(),
            passes: 0,
            tokens: 0,
            failures: Vec::new(),
        };
        let mut texts: Vec<String> = Vec::new();
        for (index, part) in chunk::split(pcm).into_iter().enumerate() {
            // 마지막 조각이 mel 두 프레임보다 짧으면 전사할 말이 없다.
            if index > 0 && part.len() < 2 * FRAME_MS * 16 {
                continue;
            }
            if !self.encode(pcm, part.clone(), options.words, &mut out.times, stop)? {
                out.stop = Stop::Aborted;
                break;
            }

            let started = Instant::now();
            self.decoder.start(&mut self.pools.many, &mut self.output.encoded);
            let draft = self.drafts.get(index).map_or(&[][..], |draft| draft);
            let aborted = || stop.load(Ordering::Relaxed);
            let mut draft = Previous::new(draft);
            let generated = generate(&mut self.decoder, &mut self.pools, &prompt, &mut draft, usize::MAX, &aborted);
            out.times.decoder += started.elapsed();
            out.passes += generated.passes;
            out.tokens += generated.tokens.len();
            let text = self.tokenizer.decode(&generated.tokens);
            self.drafts.resize(self.drafts.len().max(index + 1), Vec::new());
            let mut tokens = generated.tokens;
            if generated.stop == Stop::Aborted {
                // 최종 결과가 중간 결과를 멈춘 때다. 만들던 글도 최종 결과의 좋은 초안이다.
                tokens.extend(self.drafts[index].iter().skip(tokens.len()).copied().collect::<Vec<_>>());
            }
            self.drafts[index] = tokens;
            if generated.stop != Stop::Aborted && options.words {
                match self.place(&text, options.language, false, &mut out.times) {
                    Ok(words) => out.words.extend(words.into_iter().map(|word| shift(word, part.start))),
                    // 글은 이미 있으므로 이 조각의 단어 타임스탬프만 비운다.
                    Err(e) => self.failures.push(format!("word timestamps: {e}")),
                }
            }
            if !text.is_empty() {
                texts.push(text);
            }
            if generated.stop != Stop::End {
                out.stop = generated.stop;
            }
            if generated.stop == Stop::Aborted {
                break;
            }
        }
        let unspaced = match options.language {
            Some(language) => unicode::is_unspaced(language),
            None => unicode::is_chinese_or_japanese(&texts.concat()),
        };
        out.text = texts.join(if unspaced { "" } else { " " });
        out.failures = std::mem::take(&mut self.failures);
        Ok(out)
    }

    /// `text`를 음성에 맞춰 정렬해 단어 타임스탬프를 구한다. 전사는 하지 않는다.
    ///
    /// 정렬하지 못하거나 음성이 encoder 한 번에 들어가지 않으면 비어 있다.
    pub fn align(&mut self, pcm: &[f32], language: Option<&str>, text: &str, stop: &AtomicBool) -> Result<Vec<Word>> {
        let text = unicode::strip(text);
        if text.is_empty() || chunk::split(pcm).len() > 1 {
            return Ok(Vec::new());
        }
        self.continue_from(pcm);
        let mut times = Times::default();
        if !self.encode(pcm, 0..pcm.len(), true, &mut times, stop)? {
            return Ok(Vec::new());
        }
        Ok(self.place(text, language, true, &mut times)?.into_iter().map(|word| shift(word, 0)).collect())
    }

    /// 앞에서 전사한 음성과 이어지지 않으면 남겨 둔 것을 버린다.
    fn continue_from(&mut self, pcm: &[f32]) {
        if self.previous != pcm {
            self.encoded = None;
        }
        let shared = self.previous.len().min(pcm.len());
        if shared == 0 || self.previous[..shared] != pcm[..shared] {
            self.previous.clear();
            self.drafts.clear();
            self.mel.reset();
        }
        self.previous.truncate(pcm.len());
        self.previous.extend_from_slice(&pcm[self.previous.len()..]);
    }

    /// `pcm`에서 `part`의 mel과 encoder를 계산한다. 바로 앞에서 계산한 것이면 그대로 쓴다. 도중에 멈췄으면 false.
    fn encode(
        &mut self,
        pcm: &[f32],
        part: Range<usize>,
        heads: bool,
        times: &mut Times,
        stop: &AtomicBool,
    ) -> Result<bool> {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        if self.encoded.as_ref().is_some_and(|(known, had)| *known == part && (*had || !heads)) {
            return Ok(true);
        }
        self.encoded = None;
        let (first, pcm) = (part.start == 0, &pcm[part.clone()]);
        let started = Instant::now();
        if !first {
            self.mel.reset();
        }
        let frames = self.mel.compute(pcm, pcm.len(), &mut self.features)?;
        if !first {
            self.mel.reset();
        }
        times.mel += started.elapsed();

        let started = Instant::now();
        let count = encoder_frames(frames);
        let width = self.config.encoder.width;
        self.output.encoded.resize(count * self.config.decoder.width, 0.0);
        // 단어 타임스탬프를 구하지 않으면 중간 출력은 필요 없다.
        let hidden = if heads { count * width } else { 0 };
        self.output.ctc.resize(hidden, 0.0);
        self.output.boundary.resize(hidden, 0.0);
        let result = self.external.as_mut().map(|external| external.encode(&self.features, heads, &mut self.output));
        let mut done = self.settle(result, "encoder");
        self.on_external = done;
        if !done {
            let encoder = match &mut self.encoder {
                Some(encoder) => encoder,
                empty => empty.insert(load_encoder(&self.gguf, &self.config, &mut self.pools.many)?),
            };
            if let Some(encoded) = encoder.run(&mut self.pools.many, &self.features, stop) {
                self.output.encoded.copy_from_slice(encoded.out);
                self.output.ctc.copy_from_slice(&encoded.ctc[..hidden]);
                self.output.boundary.copy_from_slice(&encoded.boundary[..hidden]);
                done = true;
            }
        }
        times.encoder += started.elapsed();
        self.encoded = done.then_some((part, heads));
        Ok(done)
    }

    /// `external`이 일을 끝냈는지 돌려준다. 실패했으면 버려서 이번 일과 앞으로의 일을 CPU가 하게 한다.
    fn settle(&mut self, result: Option<Result<bool>>, part: &str) -> bool {
        match result {
            None => false,
            Some(Ok(done)) => done,
            Some(Err(e)) => {
                self.failures.push(format!("external {part}: {e}"));
                self.external = None;
                false
            }
        }
    }

    /// 마지막으로 계산한 조각에서 `text`의 단어를 찾는다.
    fn place(
        &mut self,
        text: &str,
        language: Option<&str>,
        lenient: bool,
        times: &mut Times,
    ) -> Result<Vec<align::Word>> {
        let started = Instant::now();
        let Some(targets) = self.labels.targets(&self.tokenizer, text, language, lenient) else {
            return Ok(Vec::new());
        };
        let ctc = self.ctc.run(&mut self.pools.many, &self.output.ctc, &targets.classes)?;
        self.scores.resize(self.features.len() / self.config.encoder.mels, [0.0; 2]);
        let external = self.external.as_mut().filter(|_| self.on_external);
        let result = external.map(|external| external.boundary(&mut self.scores));
        if !self.settle(result, "word boundary head") {
            let boundary = match &mut self.boundary {
                Some(boundary) => boundary,
                empty => empty.insert(Boundary::load(&self.gguf, &self.config, &mut self.pools.many)?),
            };
            boundary.run(&mut self.pools.many, &mut self.output.boundary, &self.features, &mut self.scores);
        }
        // CTC head의 가중치는 파일에서 바로 읽는다.
        self.gguf.release();
        let words = targets.place(&Scores { ctc: &ctc, boundary: &self.scores });
        times.words += started.elapsed();
        Ok(words)
    }
}

fn load_encoder(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Encoder> {
    Encoder::load(gguf, config, [Ctc::layer(gguf)?, Boundary::layer(gguf)?], pool)
}

fn shift(word: align::Word, start: usize) -> Word {
    let start = start / 16;
    Word { text: word.text, start_ms: start + word.start * FRAME_MS, end_ms: start + word.end * FRAME_MS }
}
