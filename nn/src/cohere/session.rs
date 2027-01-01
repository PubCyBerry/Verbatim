//! 모델 파일 하나를 열어 음성을 글로 바꾼다.

use std::{
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use super::{
    align::{self, Labels, Scores},
    chunk,
    config::{Config, Style, encoder_frames},
    decoding::{Decoding, ExternalDecoder},
    encoder::Encoder,
    heads::{Boundary, Ctc},
    language,
};
use crate::{
    Result, Unsaved,
    audio::{Mel, MelConfig},
    decoder::Near,
    doubt::{self, Branch, Reader, Spot},
    draft::Previous,
    generate::{Limits, Model, Pools, SCORED, Stop, generate, leave_repeats},
    gguf::Gguf,
    history::History,
    kernels::Pool,
    store,
    text::{Tokenizer, unicode},
    transcript::{Chosen, Doubt, Other, Times, Transcript, Word},
};

/// 음성이 짧아도 이만큼은 만들 수 있다.
const MIN_OUTPUT: usize = 64;
/// 음성 1초에 만들 수 있는 토큰 수.
const OUTPUT_PER_SECOND: usize = 10;

/// mel 프레임 하나의 길이.
const FRAME_MS: usize = 10;

/// 전사 한 번에 쓰는 설정.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    /// 언어 코드. `None`이면 `candidates`에서 고른다.
    pub language: Option<&'a str>,
    /// 언어를 자동으로 정할 때의 후보. 첫째가 늘 쓰는 언어다. 비어 있거나 첫째를 모델이 모르면 모델이 아는 모든 언어에서 모델이
    /// 정한다.
    pub candidates: &'a [String],
    /// 후보에서 고를 때, 음성의 도중에 언어가 바뀌면 나눠서 전사할지 여부. 3초마다, 다른 언어의 낌새가 있으면 1초마다 3초의 음성을
    /// encoder에 더 넣는다.
    pub split: bool,
    /// 음성의 앞부분에서 이미 적은 글. 그 뒤부터 적는다. 이 글을 말한 부분과 그 뒤가 encoder 한 번에 들어가야 하고, `split`과 함께 쓰지 않는다.
    pub said: &'a str,
    /// `said`를 말한 앞부분의 샘플 수. 결과에는 그 뒤에 말한 것만 담고, 단어의 시각도 그 뒤부터 센다.
    pub said_samples: usize,
    pub style: Style,
    /// 단어 타임스탬프도 구할지 여부.
    pub words: bool,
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

    /// 계산에 쓰는 메모리를 돌려준다. 다음에 쓰면 다시 잡는다.
    fn trim(&mut self) {}

    /// 방금 [`encode`](Self::encode)한 음성의 단어 경계 점수를 mel 프레임마다 (시작, 끝)으로 구한다.
    fn boundary(&mut self, _scores: &mut [[f32; 2]]) -> Result<bool> {
        Ok(false)
    }
}

/// 이 crate의 CPU 코드가 아닌 곳에서 실행하는 부분. 없는 것은 CPU에서 실행한다.
#[derive(Default)]
pub struct External {
    pub encoder: Option<Box<dyn ExternalEncoder>>,
    pub decoder: Option<Box<dyn ExternalDecoder>>,
}

/// 모델과 앞선 전사의 상태.
///
/// 받아쓰기는 말하는 동안 같은 구간을 처음부터 여러 번 전사한다. 앞의 전사와 이어지는 음성이면 mel을 다시 쓰고, 앞의 글을
/// decoder의 초안으로 쓴다.
pub struct Session {
    gguf: Arc<Gguf>,
    pub(super) config: Config,
    pub(super) pools: Pools,
    pub(super) tokenizer: Tokenizer,
    labels: Labels,
    mel: Mel,
    /// 음성의 일부만 계산할 때 쓴다. `mel`은 이어지는 음성에서 앞의 계산을 다시 쓴다.
    part_mel: Mel,
    /// CPU용 encoder. `external`이 하지 못하는 음성이 들어올 때까지 읽지 않는다.
    encoder: Option<Encoder>,
    external: Option<Box<dyn ExternalEncoder>>,
    /// 지금 전사에서 encoder에 넣은 샘플 수. 전사가 끝날 때 결과로 옮긴다.
    samples: usize,
    /// `external`과 단어 타임스탬프에서 생긴 실패. 전사가 끝날 때 결과로 옮긴다.
    failures: Vec<String>,
    /// 마지막 encoder 실행을 `external`이 했는지 여부.
    on_external: bool,
    /// decoder도 `external`과 같은 장치에서 실행하도록 열었는지 여부.
    decodes_outside: bool,
    pub(super) decoder: Decoding,
    ctc: Ctc,
    /// CPU에서 실행하는 단어 경계 head. 처음 필요할 때 읽는다.
    boundary: Option<Boundary>,
    pub(super) history: History,
    features: Vec<f32>,
    pub(super) output: Output,
    /// `output`과 `features`가 앞에서 전사한 음성의 어느 부분에서 나왔는지와, 중간 출력도 있는지 여부. 같은 음성을 언어만 바꿔 다시
    /// 전사할 때 encoder를 다시 실행하지 않는다.
    encoded: Option<(Range<usize>, bool)>,
    /// 단어 경계 점수.
    scores: Vec<[f32; 2]>,
    /// 지금 음성의 창마다 구한 언어의 점수와, 그때의 후보. 아직 보지 않은 창은 `None`이다.
    windows: (Vec<u32>, Vec<Option<Vec<f32>>>),
    /// 마지막으로 쓴 글. decoder의 상태가 그 음성의 것일 때만 있다.
    pub(super) written: Option<Written>,
}

/// 음성 하나를 듣고 쓴 글.
pub(super) struct Written {
    /// 글을 쓰기 전에 decoder의 상태에 있던 토큰의 수와 그 마지막 토큰.
    pub(super) start: (usize, u32),
    pub(super) tokens: Vec<u32>,
    /// 글을 쓴 뒤에 [`Session::recheck`]나 [`Session::again`]으로 decoder의 상태를 바꿨으면, 그 전에 적어 둔 것과 decoder의 상태에 남은 토큰의 수.
    pub(super) kept: Option<(Vec<Near>, usize)>,
}

/// 따로 전사할 조각.
struct Part {
    range: Range<usize>,
    /// 정해진 언어가 있으면 그 후보의 자리.
    language: Option<usize>,
}

impl Session {
    /// `external`이 있으면 CPU용 encoder의 가중치는 필요할 때 읽는다.
    ///
    /// `store`는 다시 놓은 가중치를 두는 폴더다. 거기에 이 모델의 파일이 있으면 그대로 쓴다.
    pub fn open(
        path: &Path,
        threads: usize,
        external: Option<Box<dyn ExternalEncoder>>,
        store: Option<&Path>,
    ) -> Result<Self> {
        Self::open_on(path, threads, External { encoder: external, decoder: None }, store)
    }

    /// [`open`](Self::open)과 같고 decoder도 이 crate의 CPU 코드가 아닌 곳에서 실행한다.
    pub fn open_on(path: &Path, threads: usize, external: External, store: Option<&Path>) -> Result<Self> {
        let External { encoder: external, decoder } = external;
        let decodes_outside = decoder.is_some();
        let gguf = Arc::new(Gguf::open_stored(path, store)?);
        let config = Config::load(&gguf)?;
        let mut pools = Pools::new(threads);
        let pool = &mut pools.many;
        let tokenizer = Tokenizer::load(&gguf)?;
        let mel = MelConfig::read(&gguf)?;
        if mel.n_mels != config.encoder.mels || mel.hop != FRAME_MS * 16 {
            return Err("unsupported audio format of the model".into());
        }
        let encoder = if external.is_none() { Some(load_encoder(&gguf, &config, pool)?) } else { None };
        let decoder = Decoding::new(&gguf, &config, decoder, first_bytes(&tokenizer), pool)?;
        let session = Self {
            labels: Labels::load(&gguf, &tokenizer)?,
            mel: Mel::new(mel.clone())?,
            part_mel: Mel::new(mel)?,
            decoder,
            ctc: Ctc::load(&gguf, &config)?,
            boundary: None,
            history: History::default(),
            features: Vec::new(),
            output: Output::default(),
            encoded: None,
            scores: Vec::new(),
            windows: Default::default(),
            gguf,
            config,
            pools,
            tokenizer,
            encoder,
            external,
            written: None,
            on_external: false,
            decodes_outside,
            failures: Vec::new(),
            samples: 0,
        };
        session.gguf.release();
        Ok(session)
    }

    /// 파일에 없어서 메모리에 놓은 가중치. 저장한 뒤에 [`reopen`](Self::reopen)을 부른다.
    pub fn unsaved(&self) -> Option<Unsaved> {
        self.gguf.unsaved()
    }

    /// 저장이 끝난 가중치를 메모리에서 버리고 파일의 것으로 바꾼다. 값은 같다.
    pub fn reopen(&mut self) -> Result<()> {
        let pool = &mut self.pools.many;
        for part in self.gguf.take_saved() {
            match part {
                store::DECODER => self.decoder.load(pool)?,
                store::ENCODER => self.encoder = Some(load_encoder(&self.gguf, &self.config, pool)?),
                _ => self.boundary = Some(load_boundary(&self.gguf, &self.config, pool)?),
            }
        }
        self.gguf.release();
        Ok(())
    }

    /// 파일에 적힌 모델의 이름.
    pub fn variant(&self) -> &str {
        self.gguf.text("stt.variant").unwrap_or_default()
    }

    /// 연 대로 이 crate의 CPU 코드가 아닌 곳에서 실행하는지 여부. decoder까지 맡긴 것은 하나라도 실패하면 false다.
    pub fn has_external(&self) -> bool {
        self.external.is_some() && self.decoder.has_external() == self.decodes_outside
    }

    /// 다음 계산부터 쓸 스레드 수를 바꾼다. 결과는 스레드 수와 상관없이 같다.
    pub fn set_threads(&mut self, threads: usize) {
        self.pools = Pools::new(threads);
    }

    /// 계산에 쓰는 메모리와 앞선 전사의 음성을 돌려준다. 가중치는 남으므로 다음 전사는 다시 열지 않고 할 수 있다.
    pub fn trim(&mut self) {
        self.history = History::default();
        self.mel.reset();
        self.features = Vec::new();
        self.output = Output::default();
        self.encoded = None;
        self.scores = Vec::new();
        self.windows = Default::default();
        self.part_mel.reset();
        self.written = None;
        self.decoder.trim();
        if let Some(encoder) = &mut self.encoder {
            encoder.trim();
        }
        if let Some(external) = &mut self.external {
            external.trim();
        }
        self.gguf.release();
        self.gguf.release_packed();
        #[cfg(windows)]
        self.gguf.give_back();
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
            ("previous audio", self.history.memory()),
        ]);
        parts
    }

    /// 후보에서 모델이 아는 언어와 그 토큰. 첫째를 모르면 견줄 기준이 없으므로 비어 있다.
    fn candidates<'a>(&self, codes: &'a [String]) -> Vec<(&'a str, u32)> {
        let known = |code: &'a String| Some((code.as_str(), self.config.language(code)?));
        if codes.first().and_then(known).is_none() { Vec::new() } else { codes.iter().filter_map(known).collect() }
    }

    /// 언어 앞까지의 prompt를 넣고 언어를 고른다. 고른 언어의 자리와 점수 차를 돌려준다.
    fn listen(&mut self, prompt: &[u32], candidates: &[(&str, u32)], samples: usize) -> (usize, Option<f32>) {
        let scores = self.scores_of(prompt, candidates);
        let scores: Vec<_> = candidates.iter().zip(scores).map(|((code, _), score)| (*code, score)).collect();
        language::choose(&scores, samples)
    }

    /// decoder를 쓴 뒤에 부른다. 생긴 실패를 옮기고, CPU가 이어받지 못했으면 오류를 돌려준다.
    pub(super) fn settle_decoder(&mut self) -> Result<()> {
        self.failures.append(&mut self.decoder.failures);
        // 장치 하나를 함께 쓰므로 한쪽이 실패했으면 다른 쪽도 놓는다. 하나라도 붙잡고 있으면 잃은 장치를 다시 열 수 없다.
        if self.decodes_outside && !self.decoder.has_external() {
            self.external = None;
        }
        self.decoder.check()
    }

    /// decoder가 읽고 있는 음성에서 후보마다의 점수.
    pub(super) fn scores_of(&mut self, prompt: &[u32], candidates: &[(&str, u32)]) -> Vec<f32> {
        let before = &prompt[..prompt.len() - 1];
        self.decoder.advance(self.pools.of(before.len()), before, None, before.len() - 1);
        let logits = self.decoder.logits(0);
        candidates.iter().map(|(_, token)| logits[*token as usize]).collect()
    }

    /// 창 하나의 점수를 구해 둔다. 이미 구했으면 아무 일도 하지 않는다. 도중에 멈췄으면 false.
    fn see(
        &mut self,
        pcm: &[f32],
        index: usize,
        prompt: &[u32],
        candidates: &[(&str, u32)],
        times: &mut Times,
        stop: &AtomicBool,
    ) -> Result<bool> {
        if self.windows.1[index].is_some() {
            return Ok(true);
        }
        let start = index * language::STEP;
        if !self.encode(pcm, start..start + language::LONG, false, times, stop)? {
            return Ok(false);
        }
        let started = Instant::now();
        self.decoder.start(&mut self.pools.many, &mut self.output.encoded)?;
        let scores = self.scores_of(prompt, candidates);
        self.decoder.check()?;
        self.windows.1[index] = Some(scores);
        times.decoder += started.elapsed();
        Ok(true)
    }

    /// 전사할 조각. 한 구간에서 언어가 바뀌면 바뀐 곳에서 나눈다. 도중에 멈췄으면 `None`.
    ///
    /// 창을 띄엄띄엄 먼저 보고, 한 언어가 뚜렷하지 않은 창이 있으면 그 옆도 본다. 앞의 전사에 이어지는 음성이면 그때 본 창은 다시 계산하지
    /// 않는다.
    fn parts(
        &mut self,
        pcm: &[f32],
        prompt: &[u32],
        candidates: &[(&str, u32)],
        times: &mut Times,
        stop: &AtomicBool,
    ) -> Result<Option<Vec<Part>>> {
        let whole = chunk::split(pcm);
        let count = language::windows(pcm.len());
        if whole.len() > 1 || candidates.len() < 2 || count < 2 {
            return Ok(Some(whole.into_iter().map(|range| Part { range, language: None }).collect()));
        }
        let tokens: Vec<u32> = candidates.iter().map(|(_, token)| *token).collect();
        if self.windows.0 != tokens {
            self.windows = (tokens, Vec::new());
        }
        self.windows.1.resize(count, None);
        let first: Vec<usize> = language::first_windows(count).collect();
        for &index in &first {
            if !self.see(pcm, index, prompt, candidates, times, stop)? {
                return Ok(None);
            }
        }
        let seen = |windows: &[Option<Vec<f32>>], index: usize| windows[index].clone().expect("the window was seen");
        let scores: Vec<Vec<f32>> = first.iter().map(|&index| seen(&self.windows.1, index)).collect();
        let usual = language::usual(&scores.iter().collect::<Vec<_>>());
        // 뚜렷하지 않은 창의 옆을 차례로 본다. 다른 언어로 말한 곳은 그 둘레까지 모두 보게 된다.
        let (mut near, mut done) = (first, vec![false; count]);
        while let Some(index) = near.pop() {
            if std::mem::replace(&mut done[index], true) {
                continue;
            }
            if !self.see(pcm, index, prompt, candidates, times, stop)? {
                return Ok(None);
            }
            if !language::is_clear(&seen(&self.windows.1, index), usual) {
                near.extend([index.checked_sub(1), Some(index + 1).filter(|next| *next < count)].into_iter().flatten());
            }
        }
        let changes = language::changes(&language::filled(&self.windows.1));
        if changes.len() < 2 {
            return Ok(Some(vec![Part { range: 0..pcm.len(), language: None }]));
        }
        let mut parts: Vec<Part> = Vec::new();
        for (window, language) in changes {
            let start = parts.last_mut().map_or(0, |Part { range, .. }| {
                range.end = language::boundary(pcm, range.start, window);
                range.end
            });
            parts.push(Part { range: start..pcm.len(), language: Some(language) });
        }
        Ok(Some(parts))
    }

    /// 16 kHz 음성을 글로 바꾼다. `stop`이 켜지면 그때까지 만든 글을 돌려준다.
    pub fn transcribe(&mut self, pcm: &[f32], options: &Options, stop: &AtomicBool) -> Result<Transcript> {
        let prompt = self.config.prompt(options.language, options.style)?;
        self.continue_from(pcm);
        self.history.use_prompt(&prompt);
        let mut out = Transcript::default();
        self.samples = 0;
        self.written = None;
        let mut texts: Vec<String> = Vec::new();
        let candidates = if options.language.is_none() { self.candidates(options.candidates) } else { Vec::new() };
        // 지금 조각의 언어.
        let mut chosen: Option<(&str, u32)> = None;
        let listened = if options.split { &candidates[..] } else { &[] };
        let Some(parts) = self.parts(pcm, &prompt, listened, &mut out.times, stop)? else {
            out.stop = Stop::Aborted;
            out.encoded = std::mem::take(&mut self.samples);
            out.failures = std::mem::take(&mut self.failures);
            return Ok(out);
        };
        let changed = parts.len() > 1 && parts.iter().any(|part| part.language.is_some());
        let whole = parts.len() == 1;
        for (index, Part { range: part, language: decided }) in parts.into_iter().enumerate() {
            // 마지막 조각이 mel 두 프레임보다 짧으면 전사할 말이 없다.
            if index > 0 && part.len() < 2 * FRAME_MS * 16 {
                continue;
            }
            if !self.encode(pcm, part.clone(), options.words, &mut out.times, stop)? {
                out.stop = Stop::Aborted;
                break;
            }

            let started = Instant::now();
            self.decoder.start(&mut self.pools.many, &mut self.output.encoded)?;
            // 나눠서 전사할 때 끝에 남은 짧은 조각은 앞 조각의 언어를 따른다.
            let known = match decided {
                Some(place) => {
                    let (code, token) = candidates[place];
                    chosen = Some((code, token));
                    // 이어지는 말은 마지막 언어를 따른다.
                    out.chosen = Some(Chosen { language: code.to_owned(), lead: None });
                    out.languages.push((part.start / 16, code.to_owned()));
                    Some(token)
                }
                None => chosen.filter(|_| part.len() < language::LONG).map(|(_, token)| token),
            };
            let mut rest = prompt.clone();
            if let Some(token) = known {
                *rest.last_mut().expect("a prompt ends with the language") = token;
            } else if !candidates.is_empty() {
                let (place, lead) = self.listen(&prompt, &candidates, part.len());
                let (code, token) = candidates[place];
                chosen = Some((code, token));
                let first = Chosen { language: code.to_owned(), lead };
                out.chosen.get_or_insert(first);
                // 그 앞은 점수를 구하면서 이미 넣었다.
                rest = vec![token];
            }
            if index == 0 && !options.said.is_empty() {
                rest.extend(self.tokenizer.encode(options.said));
            }
            let aborted = || stop.load(Ordering::Relaxed);
            let mut draft = Previous::new(self.history.draft(index));
            // 빠르게 말한 글도 이 한도의 절반쯤이다. 닿으면 같은 말을 되풀이하고 있는 것이다.
            let fresh = part.len() - if index == 0 { options.said_samples.min(part.len()) } else { 0 };
            let output = most_output(fresh);
            let limits = Limits { tokens: prompt.len().max(rest.len()) + output, stop_repeats: false };
            let start = self.decoder.len() + rest.len();
            let mut generated = generate(&mut self.decoder, &mut self.pools, &rest, None, &mut draft, limits, &aborted);
            leave_repeats(&mut self.decoder, &mut self.pools, start, limits, &mut generated, &aborted);
            self.settle_decoder()?;
            self.history.keep(index, &generated);
            out.times.decoder += started.elapsed();
            out.passes += generated.passes;
            out.tokens += generated.tokens.len();
            if whole && generated.stop == Stop::End {
                let last = *rest.last().expect("a prompt ends with the language");
                self.written = Some(Written { start: (start, last), tokens: generated.tokens.clone(), kept: None });
            }
            let text = self.tokenizer.decode(&generated.tokens);
            if generated.stop != Stop::Aborted && options.words {
                let language = options.language.or(chosen.map(|(code, _)| code));
                // 앞의 글까지 맞춰야 새 글이 앞의 음성에 놓이지 않는다. 앞의 글에는 CTC의 어휘에 없는 글자가 있을 수 있다.
                let after = index == 0 && !options.said.is_empty();
                let whole = if after { format!("{} {text}", options.said) } else { String::new() };
                let placed = self.place(if after { &whole } else { &text }, language, after, &mut out.times);
                match placed {
                    Ok(words) if after => out.words.extend(after_said(words, &text, options.said_samples)),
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
            None => !changed && unicode::is_chinese_or_japanese(&texts.concat()),
        };
        out.mixed = changed;
        out.text = texts.join(if unspaced { "" } else { " " });
        out.encoded = std::mem::take(&mut self.samples);
        out.failures = std::mem::take(&mut self.failures);
        Ok(out)
    }

    /// 마지막 전사에서 모델이 헷갈린 낱말과 그 자리에 쓸 뻔한 말. `text`가 그 전사의 글과 다르면 비어 있다.
    ///
    /// `known`은 그 자리에 올 수 있다고 이미 아는 말이다. 자리는 `text`에서 띄어쓰기로 나뉜 낱말이나 이어진 두 낱말(조사와 문장 부호까지)의 바이트 범위이고, 모델이
    /// 헷갈리지 않은 낱말이어도 된다.
    ///
    /// decoder를 더 실행하므로 글을 보여 준 뒤에 부르고, 새 음성이 오면 `stop`을 켠다. 멈췄거나, 음성을 나눠 전사했거나, 띄어쓰기를 하지
    /// 않는 말이면 비어 있다.
    pub fn doubts(&mut self, text: &str, known: &[(Range<usize>, String)], stop: &AtomicBool) -> Vec<Doubt> {
        let doubts = self.find_doubts(text, known, stop);
        self.decoder.forget_near();
        doubts
    }

    fn find_doubts(&mut self, text: &str, known: &[(Range<usize>, String)], stop: &AtomicBool) -> Vec<Doubt> {
        let Some(mut written) = self.written.take() else { return Vec::new() };
        if self.tokenizer.decode(&written.tokens) != text || unicode::is_chinese_or_japanese(text) {
            return Vec::new();
        }
        let near = match written.kept.take() {
            Some((near, left)) => {
                self.write_again(written.start, &written.tokens, left);
                near
            }
            None => self.near(&written),
        };
        self.look(text, &written, &near, known, stop).unwrap_or_default()
    }

    /// 마지막 전사의 글 `text`에서 `known`의 말만 견준다. 점수는 [`Self::doubts`]와 같고, 그 뒤에 [`Self::doubts`]를 불러도 된다.
    pub fn recheck(&mut self, text: &str, known: &[(Range<usize>, String)], stop: &AtomicBool) -> Vec<Doubt> {
        let Some(mut written) = self.written.take().filter(|written| self.tokenizer.decode(&written.tokens) == text)
        else {
            return Vec::new();
        };
        let near = self.near(&written);
        let sure = vec![Near::default(); near.len()];
        // decoder가 실패했으면 이 글에서는 더 찾지 않는다.
        let Some(doubts) = self.look(text, &written, &sure, known, stop) else { return Vec::new() };
        // 견준 낱말의 바로 앞까지만 남아 있다.
        let left = (0..written.tokens.len())
            .find(|&at| {
                let end = self.tokenizer.decode(&written.tokens[..=at]).len();
                known.iter().any(|(place, _)| place.start < end)
            })
            .map_or(written.tokens.len(), |at| at.saturating_sub(1));
        written.kept = Some((near, left));
        self.written = Some(written);
        doubts
    }

    /// decoder의 상태를 토큰 `left`개까지 되돌리고 나머지를 다시 넣는다.
    fn write_again(&mut self, (start, before): (usize, u32), tokens: &[u32], left: usize) {
        self.decoder.truncate(start + left - usize::from(left == 0));
        let rest = if left == 0 { [&[before], tokens].concat() } else { tokens[left..].to_vec() };
        for part in rest.chunks(SCORED) {
            self.decoder.advance(self.pools.of(part.len()), part, None, part.len());
        }
    }

    /// 글의 토큰마다 적어 둔 것. 되풀이한 말을 지워 글과 상태가 다르면 비어 있다.
    pub(super) fn near(&self, written: &Written) -> Vec<Near> {
        let near = self.decoder.near(written.start.0 - 1);
        near.get(..written.tokens.len()).unwrap_or_default().to_vec()
    }

    /// 견줄 것이 적혀 있지 않거나 decoder가 실패하면 `None`이다.
    fn look(
        &mut self,
        text: &str,
        Written { start, tokens, .. }: &Written,
        near: &[Near],
        known: &[(Range<usize>, String)],
        stop: &AtomicBool,
    ) -> Option<Vec<Doubt>> {
        if near.len() < tokens.len() {
            return None;
        }
        let tokenizer = &self.tokenizer;
        let reader = Reader {
            begins: &|token| tokenizer.piece(token).starts_with(Tokenizer::WORD_START),
            speaks: &|token| tokenizer.piece(token).contains(char::is_alphanumeric) && !tokenizer.is_special(token),
            aborted: &|| stop.load(Ordering::Relaxed),
        };
        let others = |word: Range<usize>| {
            if known.is_empty() {
                return Vec::new();
            }
            let range = place(tokenizer, tokens, word);
            let here = known.iter().filter(|(place, _)| Some(place) == range.as_ref());
            here.map(|(_, other)| tokenizer.encode(other)).filter(|tokens| !tokens.is_empty()).collect()
        };
        let decoder = &mut self.decoder;
        let spots = doubt::find(decoder, &mut self.pools, *start, tokens, near, &others, &reader).unwrap_or_default();
        // 글은 이미 있으므로 실패는 다음 전사의 결과에 적는다.
        decoder.check().ok()?;
        Some(spots.into_iter().filter_map(|spot| name(tokenizer, text, tokens, spot)).collect())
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

    /// 앞에서 전사한 음성과 이어지지 않으면 남겨 둔 mel과 초안을 버린다.
    pub(super) fn continue_from(&mut self, pcm: &[f32]) {
        if !self.history.is(pcm) {
            self.encoded = None;
        }
        if !self.history.follow(pcm) {
            self.mel.reset();
            self.windows.1.clear();
        }
        // 구간은 말이 이어지는 동안 앞에서 나뉘기도 한다. 그 뒤에 다른 음성이 이어지면 남은 창은 틀린 것이 된다.
        self.windows.1.truncate(language::windows(pcm.len()));
    }

    /// `pcm`에서 `part`의 mel과 encoder를 계산한다. 바로 앞에서 계산한 것이면 그대로 쓴다. 도중에 멈췄으면 false.
    pub(super) fn encode(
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
        let started = Instant::now();
        let mel = if part.len() == pcm.len() { &mut self.mel } else { &mut self.part_mel };
        if part.len() < pcm.len() {
            mel.reset();
        }
        let pcm = &pcm[part.clone()];
        self.samples += pcm.len();
        let frames = mel.compute(pcm, pcm.len(), &mut self.features)?;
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
                if self.decodes_outside {
                    self.decoder.leave_external();
                }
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
                empty => empty.insert(load_boundary(&self.gguf, &self.config, &mut self.pools.many)?),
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

/// 토큰의 자리에 해당하는 글의 바이트 범위. 앞뒤의 공백은 넣지 않는다.
fn place(tokenizer: &Tokenizer, tokens: &[u32], range: Range<usize>) -> Option<Range<usize>> {
    let own = unicode::strip(&tokenizer.join(tokens[range.clone()].iter().copied())).len();
    // 앞의 글을 함께 풀어야 바이트로 적은 글자와 앞뒤의 공백까지 글과 같다.
    let end = tokenizer.decode(&tokens[..range.end]).len();
    Some(end.checked_sub(own)?..end)
}

/// 토큰의 자리를 글의 자리로 바꾼다. 글이 되지 않거나 쓴 것과 부호만 다른 말은 뺀다.
fn name(tokenizer: &Tokenizer, text: &str, tokens: &[u32], spot: Spot) -> Option<Doubt> {
    let word = |tokens: &[u32]| unicode::strip(&tokenizer.join(tokens.iter().copied())).to_owned();
    let own = word(&tokens[spot.range.clone()]);
    let range = place(tokenizer, tokens, spot.range)?;
    if own.is_empty() || text.get(range.clone()) != Some(&own) {
        return None;
    }
    let others =
        spot.others.iter().map(|Branch { tokens, gap, known }| Other { text: word(tokens), gap: *gap, known: *known });
    let others = tidy(&own, others.collect());
    (!others.is_empty()).then_some(Doubt { range, margin: spot.margin, others })
}

/// 글이 되지 않는 말, 쓴 낱말과 부호만 다른 말, 두 번 나온 말을 뺀다. 두 길로 나온 같은 말은 부르는 쪽이 준 것을 남긴다.
fn tidy(own: &str, mut others: Vec<Other>) -> Vec<Other> {
    let letters = |word: &str| word.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let mut seen = vec![String::new(), letters(own)];
    others.sort_by_key(|other| !other.known);
    others.retain(|other| {
        let plain = letters(&other.text);
        let fits = !other.text.contains(char::REPLACEMENT_CHARACTER) && !seen.contains(&plain);
        if fits {
            seen.push(plain);
        }
        fits
    });
    others.sort_by(|a, b| a.gap.total_cmp(&b.gap));
    others
}

/// 음성 `samples`개의 글에 쓸 토큰의 한도.
pub(super) fn most_output(samples: usize) -> usize {
    MIN_OUTPUT + samples * OUTPUT_PER_SECOND / 16_000
}

/// 어휘에 없는 한글은 UTF-8 바이트로 적고, 이 바이트들로 시작한다. 첫 바이트가 다른 토큰에 밀려 있어도 거기로 갈라지면 나머지는 거의 언제나
/// 맞게 이어 쓴다.
fn first_bytes(tokenizer: &Tokenizer) -> Vec<u32> {
    ["<0xEA>", "<0xEB>", "<0xEC>", "<0xED>"].iter().filter_map(|byte| tokenizer.id(byte)).collect()
}

fn load_encoder(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Encoder> {
    let taken = [Ctc::layer(gguf)?, Boundary::layer(gguf)?];
    gguf.part(store::ENCODER, pool, |pool| Encoder::load(gguf, config, taken, pool))
}

fn load_boundary(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Boundary> {
    gguf.part(store::BOUNDARY, pool, |pool| Boundary::load(gguf, config, pool))
}

/// 앞의 글과 함께 맞춘 단어에서 `text`의 것만 남긴다. 시각은 앞부분(`samples`)의 뒤부터 센다. 단어가 글과 맞지 않으면 비어 있다.
fn after_said(mut words: Vec<align::Word>, text: &str, samples: usize) -> Vec<Word> {
    // 앞 문장을 마치는 부호부터 적기도 한다. 홀로 있는 부호는 맞춘 단어에 없으므로 글자만 센다.
    let size = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).count();
    let (wanted, mut found) = (size(text), 0);
    let count =
        words.iter().rev().take_while(|word| (found < wanted).then(|| found += size(&word.text)).is_some()).count();
    if found != wanted {
        return Vec::new();
    }
    let start = samples / 16;
    let words = words.split_off(words.len() - count).into_iter().map(|word| shift(word, 0));
    words
        .map(|w| Word { start_ms: w.start_ms.saturating_sub(start), end_ms: w.end_ms.saturating_sub(start), ..w })
        .collect()
}

fn shift(word: align::Word, start: usize) -> Word {
    let start = start / 16;
    Word { text: word.text, start_ms: start + word.start * FRAME_MS, end_ms: start + word.end * FRAME_MS }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_heard_and_known_is_kept_once_as_the_known_one() {
        let other = |text: &str, gap: f32, known: bool| Other { text: text.to_owned(), gap, known };
        let others = vec![
            other("결재를.", 0.5, false),
            other("결제를,", 0.7, false),
            other("결\u{fffd}", 0.8, false),
            other("결과를", 2.0, false),
            other("결재를", 1.0, true),
        ];
        assert_eq!(tidy("결제를", others), [other("결재를", 1.0, true), other("결과를", 2.0, false)]);
    }

    #[test]
    fn only_the_words_after_what_was_said_are_left() {
        let words = |texts: &[&str]| -> Vec<align::Word> {
            let word = |(at, text): (usize, &&str)| align::Word {
                text: (*text).to_owned(),
                start: at * 100,
                end: at * 100 + 50,
            };
            texts.iter().enumerate().map(word).collect()
        };
        let left = |texts: &[&str], text: &str| {
            let found = after_said(words(texts), text, 2 * 16_000);
            found.into_iter().map(|word| (word.text, word.start_ms, word.end_ms)).collect::<Vec<_>>()
        };
        let expected = [("확인해".to_owned(), 0, 500), ("주세요.".to_owned(), 1_000, 1_500)];
        assert_eq!(left(&["네,", "네.", "확인해", "주세요."], "확인해 주세요."), expected);
        // 앞 문장의 부호부터 적어도, 앞의 마지막 단어가 한 글자여도 섞이지 않는다.
        assert_eq!(left(&["네,", "네.", "확인해", "주세요."], ". 확인해 주세요."), expected);
        // 앞의 음성에 걸친 단어는 처음부터 센다.
        assert_eq!(left(&["네", "확인"], "확인"), [("확인".to_owned(), 0, 0)]);
        assert!(left(&["네."], ".").is_empty());
        // 글과 단어가 어긋나면 쓰지 않는다.
        assert!(left(&["네,", "확인해주세요."], "해주세요.").is_empty());
    }
}
