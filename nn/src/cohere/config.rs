//! 모델의 크기와 prompt. 값은 모두 GGUF에 있다.

use crate::{
    Result,
    decoder::{DecoderConfig, Names},
    gguf::Gguf,
};

/// 전사한 글의 모양.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// 말한 그대로.
    Verbatim,
    /// 간투어와 되풀이한 말을 뺀 글.
    Clean,
}

#[derive(Clone, Debug)]
pub struct EncoderConfig {
    pub layers: usize,
    pub width: usize,
    pub heads: usize,
    pub head_width: usize,
    pub ff_width: usize,
    pub ff_scale: f32,
    pub eps: f32,
    pub rope_theta: f32,
    pub conv_kernel: usize,
    pub conv_eps: f32,
    pub sub_channels: usize,
    pub mels: usize,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub encoder: EncoderConfig,
    pub decoder: DecoderConfig,
    prefix: Vec<u32>,
    languages: Vec<(String, u32)>,
    any_language: u32,
    verbatim: u32,
    clean: u32,
}

/// GGUF의 `general.architecture`.
pub const ARCHITECTURE: &str = "cohere_v2";

/// decoder의 텐서 이름.
pub const DECODER: Names = Names {
    embedding: "dec.embed.token",
    norm: "dec.final_norm",
    layer: "dec.blocks.",
    self_norm: "norm_self",
    self_attention: [
        "self_attn.q",
        "self_attn.k",
        "self_attn.v",
        "self_attn.out",
        "self_attn.q_norm",
        "self_attn.k_norm",
    ],
    cross_attention: Some((
        "norm_cross",
        ["cross_attn.q", "cross_attn.k", "cross_attn.v", "cross_attn.out", "cross_attn.q_norm", "cross_attn.k_norm"],
    )),
    ff_norm: "norm_ff",
    ff: ["ffn.gate_proj", "ffn.up_proj", "ffn.down_proj"],
};

/// 시간 축을 줄이는 배수. convolution 세 층이 두 배씩 줄인다.
pub const SUBSAMPLING: usize = 8;

/// mel 프레임 수에 대응하는 encoder 프레임 수.
pub fn encoder_frames(mel_frames: usize) -> usize {
    mel_frames.div_ceil(SUBSAMPLING)
}

impl Config {
    pub fn load(gguf: &Gguf) -> Result<Self> {
        if gguf.text("general.architecture")? != ARCHITECTURE {
            return Err("not a Cohere Transcribe 2 model".into());
        }
        let key = |name: &str| format!("stt.cohere_v2.{name}");
        let size = |name: &str| gguf.size(&key(name));
        let float = |name: &str| gguf.f32(&key(name));
        let ids = |name: &str| -> Result<Vec<u32>> {
            gguf.integers(&key(name))?.into_iter().map(|id| Ok(u32::try_from(id)?)).collect()
        };
        for (name, expected) in [
            ("encoder.subsampling_factor", SUBSAMPLING),
            ("encoder.subsampling_kernel", 3),
            ("encoder.subsampling_stride", 2),
            ("ts.subsampling_factor", SUBSAMPLING),
        ] {
            if size(name)? != expected {
                return Err(format!("unsupported {name}").into());
            }
        }

        let encoder = EncoderConfig {
            layers: size("encoder.n_layers")?,
            width: size("encoder.d_model")?,
            heads: size("encoder.n_heads")?,
            head_width: size("encoder.head_dim")?,
            ff_width: size("encoder.d_ff")?,
            ff_scale: float("encoder.ffn_residual_scale")?,
            eps: float("encoder.rms_norm_eps")?,
            rope_theta: float("encoder.rope_theta")?,
            conv_kernel: size("encoder.conv_kernel")?,
            conv_eps: float("encoder.conv_bn_eps")?,
            sub_channels: size("encoder.subsampling_channels")?,
            mels: size("encoder.num_mel_bins")?,
        };
        let decoder = DecoderConfig {
            layers: size("decoder.n_layers")?,
            width: size("decoder.d_model")?,
            heads: size("decoder.n_heads")?,
            kv_heads: size("decoder.n_kv_heads")?,
            head_width: size("decoder.head_dim")?,
            ff_width: size("decoder.d_ff")?,
            eps: float("decoder.rms_norm_eps")?,
            rope_theta: float("decoder.rope_theta")?,
            vocab: size("decoder.vocab_size")?,
            max_tokens: size("generation.max_length")?,
            end: gguf.id("tokenizer.ggml.eos_token_id")?,
        };
        if encoder.heads * encoder.head_width != encoder.width || encoder.conv_kernel.is_multiple_of(2) {
            return Err("invalid model dimensions".into());
        }

        let styles = gguf.texts(&key("prompt.transcript_styles"))?;
        let style_ids = ids("prompt.transcript_style_token_ids")?;
        let style = |name: &str| {
            let found = styles.iter().zip(&style_ids).find(|(style, _)| **style == name);
            found.map(|(_, id)| *id).ok_or_else(|| format!("the model has no {name} style"))
        };
        let languages = gguf.texts(&key("prompt.languages"))?.into_iter().map(str::to_owned);
        Ok(Self {
            encoder,
            decoder,
            prefix: ids("prompt.prefix_token_ids")?,
            languages: languages.zip(ids("prompt.language_token_ids")?).collect(),
            any_language: gguf.id(&key("prompt.auto_language_token_id"))?,
            verbatim: style("verbatim")?,
            clean: style("clean")?,
        })
    }

    /// 언어를 나타내는 토큰. 모델이 모르는 언어면 `None`이다.
    pub fn language(&self, code: &str) -> Option<u32> {
        self.languages.iter().find(|(language, _)| language == code).map(|(_, token)| *token)
    }

    /// decoder에 처음 넣는 토큰. 마지막이 언어다. `language`가 `None`이면 모델이 언어를 정한다.
    pub fn prompt(&self, language: Option<&str>, style: Style) -> Result<Vec<u32>> {
        let mut prompt = self.prefix.clone();
        prompt.push(match style {
            Style::Verbatim => self.verbatim,
            Style::Clean => self.clean,
        });
        prompt.push(match language {
            None => self.any_language,
            Some(code) => self.language(code).ok_or_else(|| format!("unsupported language: {code}"))?,
        });
        Ok(prompt)
    }
}
