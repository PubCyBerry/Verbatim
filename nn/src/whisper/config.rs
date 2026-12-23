//! 모델의 크기와 특별한 토큰. 값은 모두 GGUF에 있다.

use crate::{Result, gguf::Gguf, text::ByteTokenizer};

pub const ARCHITECTURE: &str = "whisper";

/// 층 정규화에서 분산에 더하는 값.
pub(super) const EPS: f32 = 1e-5;

/// encoder와 decoder가 함께 쓰는 크기.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub layers: usize,
    pub width: usize,
    pub heads: usize,
    pub head_width: usize,
    pub ff_width: usize,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub encoder: Size,
    pub decoder: Size,
    pub mels: usize,
    /// 한 번에 전사하는 mel 프레임 수(30초)와 샘플 수.
    pub window: usize,
    pub samples: usize,
    /// encoder의 출력 프레임 수.
    pub frames: usize,
    pub vocab: usize,
    /// prompt를 포함한 토큰 수의 한도.
    pub max_tokens: usize,
    pub tokens: Tokens,
}

/// 특별한 토큰.
#[derive(Clone, Debug)]
pub struct Tokens {
    pub start: u32,
    pub transcribe: u32,
    pub no_timestamps: u32,
    /// 앞선 글의 시작.
    pub previous: u32,
    /// 글의 끝. 이보다 작은 번호만 글자다.
    pub end: u32,
    /// 고르지 않는 토큰.
    pub never: Vec<u32>,
    /// 맨 처음에는 고르지 않는 토큰.
    pub never_first: Vec<u32>,
    /// 언어 코드와 토큰.
    pub languages: Vec<(String, u32)>,
}

impl Config {
    pub fn load(gguf: &Gguf, tokenizer: &ByteTokenizer) -> Result<Self> {
        if gguf.text("general.architecture")? != ARCHITECTURE {
            return Err("not a Whisper model".into());
        }
        let key = |name: &str| format!("stt.whisper.{name}");
        let size = |name: &str| gguf.size(&key(name));
        let id = |name: &str| gguf.id(&key(name));
        let ids = |name: &str| -> Result<Vec<u32>> {
            gguf.integers(&key(name))?.into_iter().map(|id| Ok(u32::try_from(id)?)).collect()
        };
        let part = |name: &str| -> Result<Size> {
            let size = |field: &str| size(&format!("{name}.{field}"));
            let (width, heads) = (size("d_model")?, size("n_heads")?);
            if heads == 0 || !width.is_multiple_of(heads) {
                return Err("invalid model dimensions".into());
            }
            Ok(Size { layers: size("n_layers")?, width, heads, head_width: width / heads, ff_width: size("ffn_dim")? })
        };
        let (encoder, decoder) = (part("encoder")?, part("decoder")?);
        // 영어 전용 모델에는 언어 토큰이 없다.
        if !gguf.flag("stt.capability.lang_detect")? {
            return Err("English-only Whisper models are not supported".into());
        }
        let languages = gguf.texts("general.languages")?.into_iter();
        let languages = languages.map(|code| Ok((code.to_owned(), tokenizer.control(&format!("<|{code}|>"))?)));
        let config = Self {
            mels: size("encoder.num_mel_bins")?,
            window: gguf.size("stt.frontend.nb_max_frames")?,
            samples: gguf.size("stt.frontend.n_samples")?,
            frames: size("encoder.max_source_positions")?,
            vocab: size("decoder.vocab_size")?,
            max_tokens: size("decoder.max_target_positions")?,
            tokens: Tokens {
                start: id("decoder_start_token_id")?,
                transcribe: id("transcribe_token_id")?,
                no_timestamps: id("no_timestamps_token_id")?,
                previous: id("prev_sot_token_id")?,
                end: gguf.id("tokenizer.ggml.eos_token_id")?,
                never: ids("suppress_tokens")?,
                never_first: ids("begin_suppress_tokens")?,
                languages: languages.collect::<Result<_>>()?,
            },
            encoder,
            decoder,
        };
        tokenizer.check(config.vocab)?;
        let known = |ids: &[u32]| ids.iter().all(|&id| (id as usize) < config.vocab);
        let t = &config.tokens;
        let single = [t.start, t.transcribe, t.no_timestamps, t.previous, t.end];
        let languages: Vec<u32> = t.languages.iter().map(|(_, id)| *id).collect();
        if config.window != 2 * config.frames
            || encoder.width != decoder.width
            || t.no_timestamps == 0
            || !(known(&single) && known(&t.never) && known(&t.never_first) && known(&languages))
        {
            return Err("invalid model dimensions".into());
        }
        Ok(config)
    }

    pub fn language(&self, code: &str) -> Result<u32> {
        let found = self.tokens.languages.iter().find(|(language, _)| language == code);
        Ok(found.ok_or_else(|| format!("unsupported language: {code}"))?.1)
    }

    /// 사전의 단어를 앞선 글로 넣는 토큰. 앞에 있는 단어부터 넣고, 들어가지 않는 뒤의 단어는 뺀다.
    ///
    /// 앞선 글에는 decoder가 다루는 토큰의 절반까지만 쓴다.
    pub fn vocabulary(&self, tokenizer: &ByteTokenizer, terms: &[String]) -> Vec<u32> {
        let terms: Vec<&str> = terms.iter().map(|term| term.trim()).filter(|term| !term.is_empty()).collect();
        let limit = self.max_tokens / 2 - 1;
        let encode = |count: usize| tokenizer.encode(&format!(" {}", terms[..count].join(", ")));
        // 단어가 늘면 토큰도 늘므로 들어가는 개수를 반씩 좁혀 찾는다.
        let (mut fits, mut over) = (0, terms.len() + 1);
        while over - fits > 1 {
            let middle = fits + (over - fits) / 2;
            if encode(middle).len() <= limit { fits = middle } else { over = middle }
        }
        if fits == 0 { Vec::new() } else { [vec![self.tokens.previous], encode(fits)].concat() }
    }
}
