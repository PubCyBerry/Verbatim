//! 모델 파일 하나를 열어 음성을 글로 바꾼다.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use super::{config::Config, decoder::Decoder, encoder::Encoder, generate::Window};
use crate::{
    Result, Unsaved,
    audio::{Mel, MelConfig},
    generate::{Generated, Pools, Stop},
    gguf::Gguf,
    history::History,
    kernels::Pool,
    store,
    text::ByteTokenizer,
    transcript::Transcript,
};

/// 앞 창에 이어지는 음성이 이보다 짧으면 버린다(16 kHz 샘플 수). 나머지가 침묵인 창에서는 말하지 않은 글이 나온다.
const TAIL: usize = 8_000;

/// 전사 한 번에 쓰는 설정.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// 언어 코드. `None`이면 모델이 언어를 정한다.
    pub language: Option<&'a str>,
    /// 음성에 나올 수 있는 단어. 앞에 있을수록 먼저 쓴다.
    pub vocabulary: &'a [String],
}

/// NPU처럼 이 crate 밖에서 실행하는 encoder. 오류를 돌려주면 그 뒤로 모두 CPU에서 한다.
///
/// decoder는 음성을 key와 value로만 읽는다. Qualcomm AI Hub가 배포하는 그래프가 encoder의 출력 대신 이 값을 내므로 그대로
/// 받는다.
pub trait ExternalEncoder: Send {
    /// 30초의 mel(`[프레임][mel]`)로 decoder의 층마다 key와 value(`[layer][head][프레임][head_width]`)를 채운다. 배열의
    /// 크기는 맞춰져 있다.
    fn encode(&mut self, mel: &[f32], keys: &mut [f32], values: &mut [f32]) -> Result<()>;
}

struct External {
    encoder: Box<dyn ExternalEncoder>,
    keys: Vec<f32>,
    values: Vec<f32>,
}

pub struct Session {
    gguf: Arc<Gguf>,
    config: Config,
    pools: Pools,
    tokenizer: ByteTokenizer,
    mel: Mel,
    /// CPU용 encoder. `external`이 있으면 읽지 않는다.
    encoder: Option<Encoder>,
    external: Option<External>,
    decoder: Decoder,
    history: History,
    features: Vec<f32>,
    /// 끝을 0으로 채운 창 하나의 mel.
    window: Vec<f32>,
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
        let gguf = Arc::new(Gguf::open_stored(path, store)?);
        let tokenizer = ByteTokenizer::load(&gguf)?;
        let config = Config::load(&gguf, &tokenizer)?;
        let mel = MelConfig::read(&gguf)?;
        if mel.n_mels != config.mels || mel.hop * config.window != config.samples {
            return Err("unsupported audio format of the model".into());
        }
        let mut pools = Pools::new(threads);
        let len = config.decoder.layers * config.frames * config.decoder.width;
        let external = external.map(|encoder| External { encoder, keys: vec![0.0; len], values: vec![0.0; len] });
        let session = Self {
            decoder: load_decoder(&gguf, &config, &mut pools.many)?,
            encoder: if external.is_none() { Some(load_encoder(&gguf, &config, &mut pools.many)?) } else { None },
            window: vec![0.0; config.window * config.mels],
            mel: Mel::new(mel)?,
            history: History::default(),
            features: Vec::new(),
            gguf,
            config,
            pools,
            tokenizer,
            external,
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
                store::DECODER => self.decoder = load_decoder(&self.gguf, &self.config, pool)?,
                _ => self.encoder = Some(load_encoder(&self.gguf, &self.config, pool)?),
            }
        }
        self.gguf.release();
        Ok(())
    }

    /// 파일에 적힌 모델의 이름.
    pub fn variant(&self) -> &str {
        self.gguf.text("stt.variant").unwrap_or_default()
    }

    /// encoder를 이 crate 밖에서 실행하는지 여부. 실패한 뒤로는 false다.
    pub fn has_external(&self) -> bool {
        self.external.is_some()
    }

    /// 다음 전사부터 쓸 스레드 수를 바꾼다.
    pub fn set_threads(&mut self, threads: usize) {
        self.pools = Pools::new(threads);
    }

    /// 16 kHz 음성을 글로 바꾼다. `stop`이 켜지면 그때까지 만든 글을 돌려준다.
    pub fn transcribe(&mut self, pcm: &[f32], options: &Options, stop: &AtomicBool) -> Result<Transcript> {
        let mut language = options.language.map(|code| self.config.language(code)).transpose()?;
        let vocabulary = self.config.vocabulary(&self.tokenizer, options.vocabulary);
        let mut out = Transcript::default();
        if !self.history.follow(pcm) {
            self.mel.reset();
        }
        self.history.use_prompt(&[&vocabulary[..], language.as_slice()].concat());
        let started = Instant::now();
        // 30초가 안 되는 음성은 뒤를 침묵으로 채운다.
        self.mel.compute(pcm, self.config.samples, &mut self.features)?;
        out.times.mel = started.elapsed();

        let mut tokens = Vec::new();
        for index in 0..windows(pcm.len(), self.config.samples) {
            let start = index * self.config.window;
            let started = Instant::now();
            let encoded = self.encode(start, stop, &mut out.failures)?;
            out.times.encoder += started.elapsed();
            if !encoded {
                out.stop = Stop::Aborted;
                break;
            }
            let started = Instant::now();
            let language = match language {
                Some(language) => language,
                None => {
                    out.passes += 1;
                    *language.insert(self.detect())
                }
            };
            // 사전은 첫 창에만 넣는다.
            let generated = self.generate(index, language, if index == 0 { &vocabulary } else { &[] }, stop);
            out.times.decoder += started.elapsed();
            out.passes += generated.passes;
            out.tokens += generated.tokens.len();
            tokens.extend(generated.tokens.iter().filter(|&&token| token < self.config.tokens.end));
            self.history.keep(index, &generated);
            if generated.stop != Stop::End {
                out.stop = generated.stop;
            }
            if generated.stop == Stop::Aborted {
                break;
            }
        }
        out.text = self.tokenizer.decode(&tokens).trim().to_owned();
        Ok(out)
    }

    /// 계산에 쓰는 메모리와 앞선 전사의 음성을 돌려준다. 가중치는 남으므로 다음 전사는 다시 열지 않고 할 수 있다.
    pub fn trim(&mut self) {
        self.history = History::default();
        self.mel.reset();
        self.features = Vec::new();
        self.decoder.trim();
        if let Some(encoder) = &mut self.encoder {
            encoder.trim();
        }
        if let Some(External { keys, values, .. }) = &mut self.external {
            // 0으로 채운 큰 배열은 처음 쓸 때까지 메모리를 차지하지 않는다.
            (*keys, *values) = (vec![0.0; keys.len()], vec![0.0; values.len()]);
        }
        self.gguf.release();
        self.gguf.release_packed();
    }

    /// mel 프레임 `start`에서 시작하는 창을 계산해 decoder에 넣는다. 도중에 멈췄으면 false.
    fn encode(&mut self, start: usize, stop: &AtomicBool, failures: &mut Vec<String>) -> Result<bool> {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let mel = &self.features[start * self.config.mels..];
        let mel = &mel[..mel.len().min(self.window.len())];
        self.window[..mel.len()].copy_from_slice(mel);
        self.window[mel.len()..].fill(0.0);
        let pool = &mut self.pools.many;
        if let Some(External { encoder, keys, values }) = &mut self.external {
            match encoder.encode(&self.window, keys, values) {
                Ok(()) => {
                    self.decoder.start_with(pool, keys, values);
                    return Ok(true);
                }
                Err(e) => {
                    failures.push(format!("external encoder: {e}"));
                    self.external = None;
                }
            }
        }
        let encoder = match &mut self.encoder {
            Some(encoder) => encoder,
            empty => empty.insert(load_encoder(&self.gguf, &self.config, pool)?),
        };
        let Some(encoded) = encoder.run(pool, &self.window, stop) else { return Ok(false) };
        self.decoder.start(pool, encoded);
        Ok(true)
    }

    /// 지금 창의 언어 토큰.
    fn detect(&mut self) -> u32 {
        self.decoder.truncate(0);
        self.decoder.advance(self.pools.of(1), &[self.config.tokens.start], 0);
        let logits = self.decoder.logits(0);
        let languages = self.config.tokens.languages.iter().map(|(_, token)| *token);
        // 점수가 같으면 앞의 언어를 쓴다.
        languages
            .reduce(|best, token| if logits[token as usize] > logits[best as usize] { token } else { best })
            .unwrap()
    }

    /// `vocabulary`는 앞선 글로 넣는 토큰이다.
    fn generate(&mut self, index: usize, language: u32, vocabulary: &[u32], stop: &AtomicBool) -> Generated {
        let tokens = &self.config.tokens;
        let start = [tokens.start, language, tokens.transcribe, tokens.no_timestamps];
        let prompt = [vocabulary, &start].concat();
        let window = Window { tokens, max_tokens: self.config.max_tokens, prompt: &prompt, start: vocabulary.len() };
        let draft = self.history.draft(index);
        window.decode(&mut self.decoder, &mut self.pools, draft, &|| stop.load(Ordering::Relaxed))
    }
}

/// 음성 `samples`개를 `window`개씩 나눠 전사할 때의 창의 수.
fn windows(samples: usize, window: usize) -> usize {
    (samples / window + usize::from(samples % window >= TAIL)).max(1)
}

fn load_decoder(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Decoder> {
    gguf.part(store::DECODER, pool, |pool| Decoder::load(gguf, config, pool))
}

fn load_encoder(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Encoder> {
    gguf.part(store::ENCODER, pool, |pool| Encoder::load(gguf, config, pool))
}

#[cfg(test)]
mod tests {
    use super::{TAIL, windows};

    #[test]
    fn a_short_tail_has_no_window() {
        const WINDOW: usize = 480_000;
        // VAD는 512샘플마다 보므로 30초에서 나눈 구간은 160샘플이나 256샘플이 더 길다.
        for samples in [0, 1, WINDOW, WINDOW + 160, WINDOW + 256, WINDOW + TAIL - 1] {
            assert_eq!(windows(samples, WINDOW), 1, "{samples}");
        }
        assert_eq!(windows(WINDOW + TAIL, WINDOW), 2);
        assert_eq!(windows(2 * WINDOW + 256, WINDOW), 2);
        assert_eq!(windows(3 * WINDOW - 1, WINDOW), 3);
    }
}
