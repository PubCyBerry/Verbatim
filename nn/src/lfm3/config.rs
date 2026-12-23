//! GGUF에서 읽는 모델의 설정.

use crate::{Result, attention::MAX_HEAD_WIDTH, gguf::Gguf};

/// GGUF의 `general.architecture`.
pub const ARCHITECTURE: &str = "lfm3";

/// 층이 앞의 토큰을 읽는 방법.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 직전 토큰 몇 개를 합성곱으로 읽는다.
    Conv,
    /// 모든 토큰을 attention으로 읽는다.
    Full,
    /// 마지막 [`Config::window`]개를 attention으로 읽는다.
    Window,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub layers: Vec<Kind>,
    pub width: usize,
    pub heads: usize,
    /// key와 value는 head 여러 개가 함께 쓴다.
    pub kv_heads: usize,
    pub head_width: usize,
    pub ff_width: usize,
    pub eps: f32,
    /// `Full`과 `Window` 층의 RoPE.
    pub full_theta: f32,
    pub window_theta: f32,
    /// 지금 토큰까지 세어 `Window` 층이 읽는 토큰의 수.
    pub window: usize,
    /// 지금 토큰까지 세어 `Conv` 층이 읽는 토큰의 수.
    pub taps: usize,
    pub vocab: usize,
    /// 한 번에 다루는 토큰 수의 한도.
    pub max_tokens: usize,
    pub end: u32,
}

impl Config {
    pub fn load(gguf: &Gguf, max_tokens: usize) -> Result<Self> {
        if gguf.text("general.architecture")? != ARCHITECTURE {
            return Err("not an LFM3 model".into());
        }
        let size = |name: &str| gguf.size(&format!("lfm3.{name}"));
        let float = |name: &str| gguf.f32(&format!("lfm3.{name}"));
        // 합성곱 층은 key와 value의 head가 0개다.
        let kv_heads = gguf.integers("lfm3.attention.head_count_kv")?;
        let windows = gguf.bytes("lfm3.attention.sliding_window_pattern")?;
        let layers: Vec<Kind> = kv_heads
            .iter()
            .zip(windows)
            .map(|(&heads, &window)| match (heads, window) {
                (0, _) => Kind::Conv,
                (_, 0) => Kind::Full,
                _ => Kind::Window,
            })
            .collect();
        let count = usize::try_from(kv_heads.iter().copied().max().unwrap_or(0))?;
        let c = Self {
            width: size("embedding_length")?,
            heads: size("attention.head_count")?,
            kv_heads: count,
            head_width: size("attention.key_length")?,
            ff_width: size("feed_forward_length")?,
            eps: float("attention.layer_norm_rms_epsilon")?,
            full_theta: float("rope.freq_base")?,
            window_theta: float("rope.freq_base_swa")?,
            window: size("attention.sliding_window")?,
            taps: size("shortconv.l_cache")?,
            vocab: gguf.tensor("token_embd.weight")?.shape.get(1).copied().unwrap_or(0),
            max_tokens: size("context_length")?.min(max_tokens),
            end: gguf.id("tokenizer.ggml.eos_token_id")?,
            layers,
        };
        let fits = c.layers.len() == size("block_count")?
            && kv_heads.len() == windows.len()
            && kv_heads.iter().all(|&heads| heads == 0 || heads as usize == c.kv_heads)
            && c.kv_heads > 0
            && c.heads.is_multiple_of(c.kv_heads)
            && matches!(c.head_width, 2..=MAX_HEAD_WIDTH)
            && c.head_width.is_multiple_of(2)
            && c.window > 0
            && c.taps > 1;
        if fits { Ok(c) } else { Err("invalid LFM3 dimensions".into()) }
    }

    /// 층마다, 같은 종류의 층 가운데 몇 번째인지.
    pub(super) fn places(&self) -> Vec<usize> {
        let before = |index: usize| self.layers[..index].iter().filter(|&&kind| kind == self.layers[index]).count();
        (0..self.layers.len()).map(before).collect()
    }
}
