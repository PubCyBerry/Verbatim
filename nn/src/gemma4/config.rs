//! GGUF에서 읽는 모델의 설정.

use crate::{Result, attention::MAX_HEAD_WIDTH, gguf::Gguf};

/// GGUF의 `general.architecture`.
pub const ARCHITECTURE: &str = "gemma4";

/// 층 하나가 읽는 key와 value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reads {
    /// 마지막 [`Config::window`]개만 읽는지 여부. 아니면 모든 토큰을 읽는다.
    pub window: bool,
    /// 읽는 범위가 같은 층 가운데 몇 번째가 남긴 것인지.
    pub place: usize,
    /// 이 층이 직접 만드는지 여부. 아니면 앞의 층이 만든 것을 읽는다.
    pub own: bool,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub layers: Vec<Reads>,
    /// 층마다 feed-forward의 폭.
    pub ff_widths: Vec<usize>,
    pub width: usize,
    pub heads: usize,
    /// key와 value는 head 여러 개가 함께 쓴다.
    pub kv_heads: usize,
    /// 모든 토큰을 읽는 층과 창만 읽는 층의 head의 크기.
    pub head_widths: [usize; 2],
    /// 위와 같은 순서의 RoPE.
    pub thetas: [f32; 2],
    /// 층마다 따로 읽는 embedding의 폭.
    pub side: usize,
    pub eps: f32,
    /// 지금 토큰까지 세어 창만 읽는 층이 읽는 토큰의 수.
    pub window: usize,
    /// 점수의 절댓값의 한도.
    pub cap: f32,
    pub vocab: usize,
    /// 한 번에 다루는 토큰 수의 한도.
    pub max_tokens: usize,
    pub end: u32,
}

impl Config {
    pub fn load(gguf: &Gguf, max_tokens: usize) -> Result<Self> {
        if gguf.text("general.architecture")? != ARCHITECTURE {
            return Err("not a Gemma 4 model".into());
        }
        let size = |name: &str| gguf.size(&format!("gemma4.{name}"));
        let float = |name: &str| gguf.f32(&format!("gemma4.{name}"));
        let windows = gguf.bytes("gemma4.attention.sliding_window_pattern")?;
        let ff_widths = gguf.integers("gemma4.feed_forward_length")?;
        let count = size("block_count")?;
        let own = count.checked_sub(size("attention.shared_kv_layers")?).ok_or("too many shared layers")?;
        if windows.len() != count || ff_widths.len() != count {
            return Err("the number of layers differs".into());
        }
        let c = Self {
            layers: layers(windows, own).ok_or("a layer has no keys to read")?,
            ff_widths: ff_widths.into_iter().map(usize::try_from).collect::<std::result::Result<_, _>>()?,
            width: size("embedding_length")?,
            heads: size("attention.head_count")?,
            kv_heads: size("attention.head_count_kv")?,
            head_widths: [size("attention.key_length")?, size("attention.key_length_swa")?],
            thetas: [float("rope.freq_base")?, float("rope.freq_base_swa")?],
            side: size("embedding_length_per_layer_input")?,
            eps: float("attention.layer_norm_rms_epsilon")?,
            window: size("attention.sliding_window")?,
            cap: float("final_logit_softcapping")?,
            vocab: gguf.tensor("token_embd.weight")?.shape.get(1).copied().unwrap_or(0),
            max_tokens: size("context_length")?.min(max_tokens),
            end: gguf.id("tokenizer.ggml.eos_token_id")?,
        };
        let fits = c.head_widths.iter().all(|&width| matches!(width, 2..=MAX_HEAD_WIDTH) && width.is_multiple_of(2))
            && c.kv_heads > 0
            && c.heads.is_multiple_of(c.kv_heads)
            && c.side > 0
            && c.window > 0
            && c.cap > 0.0;
        if fits { Ok(c) } else { Err("invalid Gemma 4 dimensions".into()) }
    }

    /// key와 value를 직접 만드는 층의 수. 그 뒤의 층은 모두 앞의 것을 읽는다.
    pub fn own_layers(&self) -> usize {
        self.layers.iter().take_while(|layer| layer.own).count()
    }
}

/// 앞의 `own`개 층은 key와 value를 직접 만들고, 그 뒤의 층은 읽는 범위가 같은 층이 마지막으로 만든 것을 읽는다.
fn layers(windows: &[u8], own: usize) -> Option<Vec<Reads>> {
    let mut made = [0; 2];
    let read = |(index, &window): (usize, &u8)| {
        let made = &mut made[usize::from(window != 0)];
        *made += usize::from(index < own);
        Some(Reads { window: window != 0, place: made.checked_sub(1)?, own: index < own })
    };
    windows.iter().enumerate().map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_layers_read_what_the_last_owner_left() {
        let layers = layers(&[1, 1, 0, 1, 0, 1, 0], 4).unwrap();
        let places: Vec<_> = layers.iter().map(|layer| (layer.window, layer.place, layer.own)).collect();
        assert_eq!(
            places,
            [
                (true, 0, true),
                (true, 1, true),
                (false, 0, true),
                (true, 2, true),
                (false, 0, false),
                (true, 2, false),
                (false, 0, false),
            ]
        );
        assert!(super::layers(&[1, 0], 1).is_none());
    }
}
