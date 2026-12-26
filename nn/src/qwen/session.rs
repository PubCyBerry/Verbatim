//! 모델 파일 하나를 열어 음성을 글로 바꾼다.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use super::encoder::{self, Encoder, EncoderConfig};
use crate::{
    Result, Unsaved,
    audio::{Mel, MelConfig},
    decoder::{Decoder, DecoderConfig, Names},
    draft::Previous,
    generate::{Insert, Limits, Model, Pools, Repeats, Stop, generate},
    gguf::Gguf,
    history::History,
    kernels::Pool,
    store,
    text::{ByteTokenizer, unicode},
    transcript::{Times, Transcript},
};

/// 음성과 글을 합한 토큰 수의 한도. 음성 1초가 13토큰이므로 약 8분이다.
const MAX_TOKENS: usize = 8192;
/// 음성이 짧아도 이만큼은 만들 수 있다.
const MIN_OUTPUT: usize = 256;
/// 음성 1초에 만들 수 있는 토큰 수.
const OUTPUT_PER_SECOND: usize = 12;
/// 미리 알려 주는 단어의 토큰 수의 한도.
const MAX_VOCABULARY: usize = 512;

const NAMES: Names = Names {
    embedding: "dec.token_embd",
    norm: "dec.output_norm",
    layer: "dec.blocks.",
    self_norm: "norm_attn",
    self_attention: ["attn.q", "attn.k", "attn.v", "attn.o", "attn.q_norm", "attn.k_norm"],
    cross_attention: None,
    ff_norm: "norm_ffn",
    ff: ["ffn.gate", "ffn.up", "ffn.down"],
};

/// 언어 코드와 모델이 배운 언어의 이름.
const LANGUAGES: [(&str, &str); 30] = [
    ("zh", "Chinese"),
    ("en", "English"),
    ("yue", "Cantonese"),
    ("ar", "Arabic"),
    ("de", "German"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("pt", "Portuguese"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ko", "Korean"),
    ("ru", "Russian"),
    ("th", "Thai"),
    ("vi", "Vietnamese"),
    ("ja", "Japanese"),
    ("tr", "Turkish"),
    ("hi", "Hindi"),
    ("ms", "Malay"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("da", "Danish"),
    ("fi", "Finnish"),
    ("pl", "Polish"),
    ("cs", "Czech"),
    ("fil", "Filipino"),
    ("fa", "Persian"),
    ("el", "Greek"),
    ("ro", "Romanian"),
    ("hu", "Hungarian"),
    ("mk", "Macedonian"),
];

/// 전사 한 번에 쓰는 설정.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    /// 언어 코드. `None`이면 모델이 언어를 정한다.
    pub language: Option<&'a str>,
    /// 음성에 나올 수 있는 단어. 앞에 있을수록 먼저 쓴다.
    pub vocabulary: &'a [String],
}

/// NPU처럼 이 crate 밖에서 실행하는 encoder. false를 돌려주면 이번 음성만, 오류를 돌려주면 그 뒤로 모두 CPU에서 한다.
pub trait ExternalEncoder: Send {
    /// mel(`[프레임][mel]`)을 계산해 `out`(`[출력 프레임][언어 모델의 크기]`)을 채운다. 배열의 크기는 맞춰져 있다.
    fn encode(&mut self, mel: &[f32], out: &mut [f32]) -> Result<bool>;
}

/// 대화의 틀에 쓰는 토큰.
struct Template {
    start: u32,
    end: u32,
    audio: [u32; 3],
    /// 언어의 이름과 글 사이에 오는 토큰.
    text: u32,
    system: Vec<u32>,
    user: Vec<u32>,
    assistant: Vec<u32>,
    newline: Vec<u32>,
}

impl Template {
    fn load(gguf: &Gguf, tokenizer: &ByteTokenizer) -> Result<Self> {
        let id = |name: &str| gguf.id(&format!("stt.qwen3_asr.{name}"));
        Ok(Self {
            start: tokenizer.control("<|im_start|>")?,
            end: tokenizer.control("<|im_end|>")?,
            audio: [id("audio_start_token_id")?, id("audio_token_id")?, id("audio_end_token_id")?],
            text: tokenizer.control("<asr_text>")?,
            system: tokenizer.encode("system"),
            user: tokenizer.encode("user"),
            assistant: tokenizer.encode("assistant"),
            newline: tokenizer.encode("\n"),
        })
    }

    /// 음성의 앞과 뒤에 오는 토큰.
    fn around(&self, vocabulary: &[u32], language: &[u32]) -> [Vec<u32>; 2] {
        let turn = |role: &[u32]| [&[self.start], role, &self.newline].concat();
        let end = [&[self.end], &self.newline[..]].concat();
        let before = [&turn(&self.system), vocabulary, &end, &turn(&self.user), &[self.audio[0]]].concat();
        [before, [&[self.audio[2]], &end[..], &turn(&self.assistant), language].concat()]
    }
}

pub struct Session {
    gguf: Arc<Gguf>,
    config: DecoderConfig,
    pools: Pools,
    tokenizer: ByteTokenizer,
    template: Template,
    mel: Mel,
    /// CPU용 encoder. `external`이 하지 못하는 음성이 들어올 때까지 읽지 않는다.
    encoder: Option<Encoder>,
    external: Option<Box<dyn ExternalEncoder>>,
    decoder: Decoder,
    history: History,
    features: Vec<f32>,
    embedded: Vec<f32>,
    mels: usize,
    width: usize,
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
        if gguf.text("general.architecture")? != super::ARCHITECTURE {
            return Err("not a Qwen3-ASR model".into());
        }
        let size = |name: &str| gguf.size(&format!("stt.qwen3_asr.decoder.{name}"));
        let float = |name: &str| gguf.f32(&format!("stt.qwen3_asr.decoder.{name}"));
        let encoder = EncoderConfig::load(&gguf)?;
        let config = DecoderConfig {
            layers: size("n_layers")?,
            width: size("hidden_size")?,
            heads: size("n_heads")?,
            kv_heads: size("n_kv_heads")?,
            head_width: size("head_dim")?,
            ff_width: size("intermediate_size")?,
            eps: float("rms_norm_eps")?,
            rope_theta: float("rope_theta")?,
            vocab: size("vocab_size")?,
            max_tokens: size("max_position_embeddings")?.min(MAX_TOKENS),
            end: gguf.id("tokenizer.ggml.eos_token_id")?,
        };
        if encoder.out != config.width {
            return Err("the encoder and the language model have different sizes".into());
        }
        let mel = MelConfig::read(&gguf)?;
        if mel.n_mels != encoder.mels || mel.hop != 160 {
            return Err("unsupported audio format of the model".into());
        }
        let tokenizer = ByteTokenizer::load(&gguf)?;
        tokenizer.check(config.vocab)?;
        let mut pools = Pools::new(threads);
        let session = Self {
            template: Template::load(&gguf, &tokenizer)?,
            mel: Mel::new(mel)?,
            decoder: load_decoder(&gguf, &config, &mut pools.many)?,
            encoder: if external.is_none() { Some(load_encoder(&gguf, &mut pools.many)?) } else { None },
            history: History::default(),
            features: Vec::new(),
            embedded: Vec::new(),
            mels: encoder.mels,
            width: config.width,
            config,
            gguf,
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
                _ => self.encoder = Some(load_encoder(&self.gguf, pool)?),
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

    /// 다음 계산부터 쓸 스레드 수를 바꾼다. 결과는 스레드 수와 상관없이 같다.
    pub fn set_threads(&mut self, threads: usize) {
        self.pools = Pools::new(threads);
    }

    /// 계산에 쓰는 메모리와 앞선 전사의 음성을 돌려준다. 가중치는 남는다.
    pub fn trim(&mut self) {
        self.history = History::default();
        self.mel.reset();
        (self.features, self.embedded) = (Vec::new(), Vec::new());
        self.decoder.trim();
        if let Some(encoder) = &mut self.encoder {
            encoder.trim();
        }
        self.gguf.release();
        self.gguf.release_packed();
    }

    /// 16 kHz 음성을 글로 바꾼다. `stop`이 켜지면 그때까지 만든 글을 돌려준다.
    pub fn transcribe(&mut self, pcm: &[f32], options: &Options, stop: &AtomicBool) -> Result<Transcript> {
        let mut out = Transcript::default();
        let [before, after] = self.template.around(&self.vocabulary(options.vocabulary), &self.language(options)?);
        if !self.history.follow(pcm) {
            self.mel.reset();
        }
        self.history.use_prompt(&[&before[..], &after].concat());
        if !self.encode(pcm, stop, &mut out)? {
            out.stop = Stop::Aborted;
            return Ok(out);
        }

        let started = Instant::now();
        let frames = self.embedded.len() / self.width;
        let prompt = [&before[..], &vec![self.template.audio[1]; frames], &after].concat();
        let output = MIN_OUTPUT.max(pcm.len() * OUTPUT_PER_SECOND / 16_000);
        if prompt.len() + MIN_OUTPUT > self.decoder.max_tokens() {
            return Err(format!("the audio is too long: {} s", pcm.len() / 16_000).into());
        }
        self.decoder.truncate(0);
        let mut draft = Previous::new(self.history.draft(0));
        let insert = Insert { at: before.len(), rows: &self.embedded };
        let limits = Limits { tokens: prompt.len() + output, repeats: Repeats::Stop };
        let aborted = || stop.load(Ordering::Relaxed);
        let generated =
            generate(&mut self.decoder, &mut self.pools, &prompt, Some(insert), &mut draft, limits, &aborted);
        self.history.keep(0, &generated);
        // 언어를 정해 주지 않으면 모델이 언어의 이름부터 쓴다.
        let start = match generated.tokens.iter().position(|&token| token == self.template.text) {
            Some(at) => at + 1,
            // 언어의 이름을 쓰다가 멈췄다.
            None if options.language.is_none() && generated.stop == Stop::Aborted => generated.tokens.len(),
            None => 0,
        };
        out.text = unicode::strip(&self.tokenizer.decode(&generated.tokens[start..])).to_owned();
        out.stop = generated.stop;
        out.passes = generated.passes;
        out.tokens = generated.tokens.len();
        out.times.decoder = started.elapsed();
        Ok(out)
    }

    /// 언어를 정해 줄 때 답의 앞에 미리 써 두는 토큰.
    fn language(&self, options: &Options) -> Result<Vec<u32>> {
        let Some(code) = options.language else { return Ok(Vec::new()) };
        let found = LANGUAGES.iter().find(|(known, _)| *known == code);
        let (_, name) = found.ok_or_else(|| format!("unsupported language: {code}"))?;
        let mut tokens = self.tokenizer.encode(&format!("language {name}"));
        tokens.push(self.template.text);
        Ok(tokens)
    }

    /// 단어를 빈칸으로 이은 토큰. 한도를 넘으면 뒤의 단어부터 뺀다.
    fn vocabulary(&self, words: &[String]) -> Vec<u32> {
        let mut words = words;
        loop {
            let tokens = self.tokenizer.encode(&words.join(" "));
            if tokens.len() <= MAX_VOCABULARY {
                return tokens;
            }
            words = &words[..words.len() * MAX_VOCABULARY / tokens.len()];
        }
    }

    /// mel과 encoder를 계산한다. 도중에 멈췄으면 false.
    fn encode(&mut self, pcm: &[f32], stop: &AtomicBool, out: &mut Transcript) -> Result<bool> {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let started = Instant::now();
        let mel_frames = self.mel.compute(pcm, 0, &mut self.features)?;
        out.times = Times { mel: started.elapsed(), ..Times::default() };

        let started = Instant::now();
        self.embedded.clear();
        self.embedded.resize(encoder::frames(mel_frames) * self.width, 0.0);
        debug_assert_eq!(self.features.len(), mel_frames * self.mels);
        let mut done = false;
        if let Some(external) = &mut self.external {
            match external.encode(&self.features, &mut self.embedded) {
                Ok(finished) => done = finished,
                Err(e) => {
                    out.failures.push(format!("external encoder: {e}"));
                    self.external = None;
                }
            }
        }
        if !done {
            let encoder = match &mut self.encoder {
                Some(encoder) => encoder,
                empty => empty.insert(load_encoder(&self.gguf, &mut self.pools.many)?),
            };
            done = encoder.run(&mut self.pools.many, &self.features, stop, &mut self.embedded);
        }
        out.times.encoder = started.elapsed();
        Ok(done)
    }
}

fn load_decoder(gguf: &Gguf, config: &DecoderConfig, pool: &mut Pool) -> Result<Decoder> {
    gguf.part(store::DECODER, pool, |pool| Decoder::load(gguf, config, &NAMES, pool))
}

fn load_encoder(gguf: &Gguf, pool: &mut Pool) -> Result<Encoder> {
    gguf.part(store::ENCODER, pool, |pool| Encoder::load(gguf, pool))
}
