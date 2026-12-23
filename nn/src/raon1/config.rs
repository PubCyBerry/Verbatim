//! GGUF에서 읽는 모델의 설정.

use super::streams::STREAMS;
use crate::{Result, gguf::Gguf};

/// GGUF의 `general.architecture`.
pub const ARCHITECTURE: &str = "raon1nano";

#[derive(Clone, Debug)]
pub struct Config {
    /// 층마다 선형 attention인지 여부. 아니면 압축한 key를 쓰는 attention이다.
    pub linear: Vec<bool>,
    pub width: usize,
    pub ff_width: usize,
    pub eps: f32,
    pub vocab: usize,
    /// 한 번에 다루는 토큰 수의 한도.
    pub max_tokens: usize,
    pub end: u32,

    /// 선형 attention의 head 수와, head마다의 key와 value의 크기.
    pub linear_heads: usize,
    pub linear_width: usize,
    /// 지금 토큰까지 세어 합성곱이 읽는 토큰의 수.
    pub taps: usize,
    /// 상태가 줄어드는 비율을 만드는 중간값의 크기.
    pub decay_rank: usize,
    /// 상태에 남는 비율의 로그가 가질 수 있는 가장 작은 값.
    pub least_decay: f32,

    /// 압축한 key를 쓰는 attention의 head 수.
    pub heads: usize,
    /// 압축한 query의 크기.
    pub query_rank: usize,
    /// 압축한 key와 value의 크기. key와 value가 함께 쓴다.
    pub key_rank: usize,
    /// 압축하지 않고 모든 head가 함께 쓰는 key의 크기.
    pub shared_width: usize,
    /// head마다의 value의 크기. 압축을 푼 key의 크기도 같다.
    pub head_width: usize,
    pub latent_eps: f32,

    /// 층마다 넣는 embedding의 크기.
    pub extra_width: usize,
    /// 네 줄을 섞는 비율을 구할 때 더하는 값.
    pub mix_eps: f32,
}

impl Config {
    pub fn load(gguf: &Gguf, max_tokens: usize) -> Result<Self> {
        if gguf.text("general.architecture")? != ARCHITECTURE {
            return Err("not a Raon-1 nano model".into());
        }
        let size = |name: &str| gguf.size(&format!("raon1nano.{name}"));
        let float = |name: &str| gguf.f32(&format!("raon1nano.{name}"));
        // 선형 attention 층은 key와 value의 head가 0개다.
        let linear: Vec<bool> =
            gguf.integers("raon1nano.attention.head_count_kv")?.iter().map(|&heads| heads == 0).collect();
        let heads = gguf.integers("raon1nano.attention.head_count")?;
        let heads_of = |kind: bool| -> Result<usize> {
            let mut all = heads.iter().zip(&linear).filter(|(_, linear)| **linear == kind).map(|(heads, _)| *heads);
            let first = all.next().ok_or("Raon-1 nano needs both kinds of layers")?;
            if first > 0 && all.all(|heads| heads == first) {
                Ok(usize::try_from(first)?)
            } else {
                Err("the layers have different numbers of heads".into())
            }
        };
        let c = Self {
            width: size("embedding_length")?,
            ff_width: size("feed_forward_length")?,
            eps: float("attention.layer_norm_rms_epsilon")?,
            vocab: size("vocab_size")?,
            max_tokens: size("context_length")?.min(max_tokens),
            end: gguf.id("tokenizer.ggml.eos_token_id")?,
            linear_heads: heads_of(true)?,
            linear_width: size("kda.head_dim")?,
            taps: size("ssm.conv_kernel")?,
            decay_rank: size("ssm.time_step_rank")?,
            least_decay: float("kda.gate_lower_bound")?,
            heads: heads_of(false)?,
            query_rank: size("attention.q_lora_rank")?,
            key_rank: size("attention.kv_lora_rank")?,
            shared_width: size("rope.dimension_count")?,
            head_width: size("attention.value_length_mla")?,
            latent_eps: float("attention.latent_norm_rms_epsilon")?,
            extra_width: size("embedding_length_per_layer_input")?,
            mix_eps: float("hyper_connection.epsilon")?,
            linear,
        };
        let fits = c.linear.len() == size("block_count")?
            && heads.len() == c.linear.len()
            && size("hyper_connection.count")? == STREAMS
            // 출력을 더하는 비율은 출력 행렬에 이미 곱해져 있다.
            && float("hyper_connection.magnitude")? == 1.0
            && size("attention.key_length_mla")? == c.head_width + c.shared_width
            && c.width > 0
            && c.linear_width > 0
            && c.taps > 1;
        if fits { Ok(c) } else { Err("invalid Raon-1 nano dimensions".into()) }
    }

    /// 선형 attention에서 모든 head의 key를 이은 길이.
    pub(super) fn linear_size(&self) -> usize {
        self.linear_heads * self.linear_width
    }

    /// attention에서 모든 head의 query를 이은 길이.
    pub(super) fn query_size(&self) -> usize {
        self.heads * (self.head_width + self.shared_width)
    }

    /// 토큰마다 남겨 두는 key의 크기.
    pub(super) fn kept_width(&self) -> usize {
        self.key_rank + self.shared_width
    }

    /// 층마다, 같은 종류의 층 가운데 몇 번째인지.
    pub(super) fn places(&self) -> Vec<usize> {
        let mut counts = [0; 2];
        let place = |linear: &bool| {
            let count = &mut counts[usize::from(*linear)];
            *count += 1;
            *count - 1
        };
        self.linear.iter().map(place).collect()
    }
}
