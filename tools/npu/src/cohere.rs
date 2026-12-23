//! Cohere Transcribe 2의 encoder.
//!
//! 그래프는 third_party/transcribe.cpp/src/arch/cohere_v2/encoder.cpp와 같은 계산을 한다. 내부의 값은
//! `[1, 채널, 1, 시간]` 배치다. T0은 mel의 frame 수이고 T1, T2, T3은 stride 2 convolution을 한 번씩 거친 길이다.
//!
//! | 그래프 | 이름 | 크기 | 내용 |
//! |---|---|---|---|
//! | 첫 구간의 입력 | `mel` | `[1, 1, T0, n_mels]` | 정규화된 log-mel. 음성 뒤는 0 |
//! | | `mask0`, `mask1` | `[1, 1, T1, 1]`, `[1, 1, T2, 1]` | 음성에 해당하는 frame은 1, 나머지는 0 |
//! | 다음 구간의 입력 | `hidden_in` | `[1, d_enc, 1, T3]` | 앞 구간의 `hidden_out` |
//! | 모든 구간의 입력 | `mask2` | `[1, 1, T3, 1]` | |
//! | 마지막이 아닌 구간의 출력 | `hidden_out` | `[1, d_enc, 1, T3]` | |
//! | 마지막 구간의 출력 | `enc_dec` | `[1, T3, d_dec]` | decoder가 읽는 encoder 출력 |
//! | 그 block이 있는 구간의 출력 | `ctc_hidden`, `wbh_hidden` | `[1, T3, d_enc]` | 단어 타임스탬프를 구하는 두 head의 입력 |

use std::ops::Range;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    encoder::{HIDDEN_PENALTY, Inputs, Output, mask},
    gguf::{Gguf, Tensor},
    graph::{Conv, Graph, Value},
};

/// 그래프의 크기. encoder.json에 적는다.
#[derive(Clone, Serialize, Deserialize)]
pub struct Shape {
    pub model: String,
    pub seconds: usize,
    /// T0, T1, T2, T3.
    pub lengths: [usize; 4],
    pub n_mels: usize,
    pub d_enc: usize,
    pub d_dec: usize,
    /// 단어 타임스탬프의 두 head가 출력을 읽는 block.
    pub ctc_layer: usize,
    pub wbh_layer: usize,
    pub graphs: Vec<String>,
    /// 같은 파일에 함께 담은, 더 짧은 음성을 받는 그래프. 긴 것부터 있다.
    #[serde(default)]
    pub shorter: Vec<Shorter>,
}

/// 길이만 다른 그래프.
#[derive(Clone, Serialize, Deserialize)]
pub struct Shorter {
    pub seconds: usize,
    pub lengths: [usize; 4],
    pub graphs: Vec<String>,
}

pub struct Encoder<'a> {
    gguf: &'a Gguf,
    shape: Shape,
    blocks: usize,
    heads: usize,
    head_dim: usize,
    ffn_scale: f32,
    rope_theta: f64,
    subsampling_channels: usize,
    conv_kernel: usize,
    batch_norm_eps: f64,
}

/// 모든 block이 함께 쓰는 값.
struct Common<'g> {
    cos: Value<'g>,
    sin: Value<'g>,
    /// attention 점수에 더하는 값.
    bias: Value<'g>,
    /// `[1, 1, 1, T3]`.
    mask: Value<'g>,
}

/// mel과 subsampling의 각 단을 거친 frame 수.
fn lengths(frames: usize) -> [usize; 4] {
    [1, 2, 4, 8].map(|stride| frames.div_ceil(stride))
}

impl Shape {
    /// 받는 길이마다의 크기. 긴 것부터 있다.
    pub fn sizes(&self) -> Vec<Self> {
        let own = Self { shorter: Vec::new(), ..self.clone() };
        let shorter = self.shorter.iter().cloned().map(|Shorter { seconds, lengths, graphs }| Self {
            seconds,
            lengths,
            graphs,
            ..own.clone()
        });
        [own.clone()].into_iter().chain(shorter).collect()
    }

    /// 그래프에 넣을 값과 음성에 해당하는 출력의 frame 수. `mel`은 `[n_mels][frame 수]`다.
    pub fn inputs(&self, mel: &[f32]) -> Result<(Inputs, usize)> {
        let frames = mel.len() / self.n_mels;
        ensure!(
            frames <= self.lengths[0],
            "the audio ({frames} mel frames) is longer than the graph ({})",
            self.lengths[0]
        );
        let mut padded = vec![0.0; self.lengths[0] * self.n_mels];
        for (i, value) in mel.iter().enumerate() {
            padded[i % frames * self.n_mels + i / frames] = *value;
        }
        let mut inputs = Inputs::from([("mel".to_owned(), padded)]);
        // mel의 마지막 frame은 0이라 음성으로 세지 않는다.
        let valid = lengths(frames - 1);
        for i in 0..3 {
            inputs.insert(format!("mask{i}"), mask(self.lengths[i + 1], valid[i + 1]));
        }
        Ok((inputs, valid[3]))
    }

    pub fn outputs(&self) -> Vec<Output> {
        vec![
            Output { name: "enc_dec", dump: "enc_dec_proj.out".to_owned(), width: self.d_dec },
            Output { name: "ctc_hidden", dump: format!("enc.block.{}.out", self.ctc_layer), width: self.d_enc },
            Output { name: "wbh_hidden", dump: format!("enc.block.{}.out", self.wbh_layer), width: self.d_enc },
        ]
    }
}

impl<'a> Encoder<'a> {
    pub fn new(gguf: &'a Gguf, seconds: usize, parts: usize) -> Result<Self> {
        let number = |name: &str| gguf.number(&format!("stt.cohere_v2.encoder.{name}"));
        let size = |name: &str| gguf.size(&format!("stt.cohere_v2.encoder.{name}"));
        let subsampling = ["kernel", "stride", "factor"].map(|name| size(&format!("subsampling_{name}")).unwrap_or(0));
        ensure!(
            subsampling == [3, 2, 8],
            "subsampling is not three convolutions of kernel 3 and stride 2: {subsampling:?}"
        );
        let blocks = size("n_layers")?;
        ensure!((1..=blocks).contains(&parts), "the number of parts must be from 1 to {blocks}");
        let frames = seconds * gguf.size("stt.frontend.sample_rate")? / gguf.size("stt.frontend.hop_length")? + 1;
        let shape = Shape {
            model: gguf.text("general.name").unwrap_or_default().to_owned(),
            seconds,
            lengths: lengths(frames),
            n_mels: size("num_mel_bins")?,
            d_enc: size("d_model")?,
            d_dec: gguf.size("stt.cohere_v2.decoder.d_model")?,
            ctc_layer: gguf.size("stt.cohere_v2.ts.ctc.layer")?,
            wbh_layer: gguf.size("stt.cohere_v2.ts.boundary.layer")?,
            graphs: (0..parts).map(|part| format!("encoder_{part}_{seconds}s")).collect(),
            shorter: Vec::new(),
        };
        Ok(Self {
            gguf,
            shape,
            blocks,
            heads: size("n_heads")?,
            head_dim: size("head_dim")?,
            ffn_scale: number("ffn_residual_scale")? as f32,
            rope_theta: number("rope_theta")?,
            subsampling_channels: size("subsampling_channels")?,
            conv_kernel: size("conv_kernel")?,
            batch_norm_eps: number("conv_bn_eps_f64")?,
        })
    }

    pub fn into_shape(self) -> Shape {
        self.shape
    }

    /// 차례로 만드는 그래프. block을 그래프의 수만큼 고르게 나눠 담는다.
    pub fn graphs(&self) -> impl Iterator<Item = Result<Graph>> {
        let parts = self.shape.graphs.len();
        let bound = move |part: usize| (part * self.blocks + parts / 2) / parts;
        self.shape.graphs.iter().enumerate().map(move |(i, name)| self.graph(name, bound(i)..bound(i + 1)))
    }

    fn graph(&self, name: &str, blocks: Range<usize>) -> Result<Graph> {
        let Shape { lengths: [t0, .., t3], n_mels, d_enc, d_dec, ctc_layer, wbh_layer, .. } = self.shape;
        let g = Graph::new(name);
        let mask = |i: usize| g.input(&format!("mask{i}"), &[1, 1, self.shape.lengths[i + 1], 1]);
        let (mut x, mask) = if blocks.start == 0 {
            let mel = g.input("mel", &[1, 1, t0, n_mels]);
            let masks = [0, 1, 2].map(mask);
            (self.subsample(mel, masks)?, masks[2])
        } else {
            (g.input("hidden_in", &[1, d_enc, 1, t3]), mask(2))
        };
        let mask = mask.transpose(&[0, 1, 3, 2]);
        let [cos, sin] = rotations(self.rope_theta, self.head_dim, t3).map(|table| g.tensor(&table));
        let common = Common { cos, sin, bias: (mask - 1.0) * HIDDEN_PENALTY, mask };

        // [1, width, 1, T3] -> [1, T3, width]
        let rows = |name: &str, width: usize, value: Value<'_>| {
            g.output(name, &[1, t3, width], value.reshape(&[1, width, t3]).transpose(&[0, 2, 1]));
        };
        for i in blocks.clone() {
            x = self.block(x, i, &common)?;
            if i == ctc_layer {
                rows("ctc_hidden", d_enc, x);
            }
            if i == wbh_layer {
                rows("wbh_hidden", d_enc, x);
            }
        }
        if blocks.end == self.blocks {
            let normed = rms_norm(x, self.gguf.tensor("enc.final_norm.weight")?, 1);
            rows("enc_dec", d_dec, normed.linear(self.gguf.tensor("enc_dec_proj.weight")?, None));
        } else {
            g.output("hidden_out", &[1, d_enc, 1, t3], x);
        }
        Ok(g)
    }

    /// encoder.cpp의 "Subsampling". `[1, 1, T0, n_mels]`를 `[1, d_enc, 1, T3]`으로 줄인다.
    fn subsample<'g>(&self, mel: Value<'g>, masks: [Value<'g>; 3]) -> Result<Value<'g>> {
        let w = |name: &str| self.gguf.tensor(&format!("enc.pre_encode.{name}"));
        let halve = Conv { stride: 2, pad: [1, 1], ..Conv::default() };
        let mut x = mel.conv(w("conv.0.weight")?, Some(w("conv.0.bias")?), halve) * masks[0];
        x = silu(x);
        for (depthwise, pointwise, mask) in [(2, 3, masks[1]), (5, 6, masks[2])] {
            let weights = |layer: usize| {
                Ok::<_, anyhow::Error>((w(&format!("conv.{layer}.weight"))?, w(&format!("conv.{layer}.bias"))?))
            };
            let (weight, bias) = weights(depthwise)?;
            x = x.conv(weight, Some(bias), Conv { groups: self.subsampling_channels, ..halve }) * mask;
            let (weight, bias) = weights(pointwise)?;
            x = silu(x.conv(weight, Some(bias), Conv::default()) * mask);
        }
        // [1, 채널, T3, 주파수] -> [1, 채널 * 주파수, 1, T3]
        let channels = self.subsampling_channels * lengths(self.shape.n_mels)[3];
        let x = x.transpose(&[0, 1, 3, 2]).reshape(&[1, channels, 1, self.shape.lengths[3]]);
        Ok(x.linear(w("out.weight")?, Some(w("out.bias")?)))
    }

    fn block<'g>(&self, x: Value<'g>, index: usize, common: &Common<'g>) -> Result<Value<'g>> {
        let prefix = format!("enc.blocks.{index}");
        let w = |name: &str| self.gguf.tensor(&format!("{prefix}.{name}"));
        let find = |name: &str| self.gguf.find(&format!("{prefix}.{name}"));
        let (heads, head_dim, frames) = (self.heads, self.head_dim, self.shape.lengths[3]);

        let x =
            x + self.feed_forward(rms_norm(x, w("norm_ff1.weight")?, 1), &format!("{prefix}.ff1"))? * self.ffn_scale;

        let weights =
            Tensor::concat([w("attn.linear_q.weight")?, w("attn.linear_k.weight")?, w("attn.linear_v.weight")?]);
        let [q, k, v] = rms_norm(x, w("norm_attn.weight")?, 1).linear(weights, None).split(1);
        let [q, k, v] = [q, k, v].map(|t| t.reshape(&[1, heads, head_dim, frames]));
        let q = rotate(rms_norm(q, w("attn.q_norm.weight")?, 2), common.cos, common.sin)
            * (head_dim as f64).powf(-0.5) as f32;
        let k = rotate(rms_norm(k, w("attn.k_norm.weight")?, 2), common.cos, common.sin);
        // [1, head, query의 시간, key의 시간]
        let scores = q.transpose(&[0, 1, 3, 2]).matmul(k) + common.bias;
        let out = scores.softmax(3).matmul(v.transpose(&[0, 1, 3, 2]));
        let out = out.transpose(&[0, 1, 3, 2]).reshape(&[1, self.shape.d_enc, 1, frames]);
        let x = x + out.linear(w("attn.linear_out.weight")?, find("attn.linear_out.bias")?);

        let h = rms_norm(x, w("norm_conv.weight")?, 1);
        let [h, gate] = h.linear(w("conv.pointwise1.weight")?, find("conv.pointwise1.bias")?).split(1);
        let h = self.depthwise(h * gate.sigmoid() * common.mask, &prefix)?;
        let x = x + silu(h).linear(w("conv.pointwise2.weight")?, find("conv.pointwise2.bias")?);

        Ok(x + self.feed_forward(rms_norm(x, w("norm_ff2.weight")?, 1), &format!("{prefix}.ff2"))? * self.ffn_scale)
    }

    fn feed_forward<'g>(&self, x: Value<'g>, prefix: &str) -> Result<Value<'g>> {
        let w = |name: &str| self.gguf.tensor(&format!("{prefix}.{name}"));
        let find = |name: &str| self.gguf.find(&format!("{prefix}.{name}"));
        let bias = find("gate_proj.bias")?.zip(find("up_proj.bias")?).map(|(gate, up)| Tensor::concat([gate, up]));
        let [gate, up] = x.linear(Tensor::concat([w("gate_proj.weight")?, w("up_proj.weight")?]), bias).split(1);
        Ok((silu(gate) * up).linear(w("down_proj.weight")?, find("down_proj.bias")?))
    }

    /// depthwise convolution과 BatchNorm. BatchNorm은 채널마다 곱하고 더하는 연산이라 convolution의 가중치에 합친다.
    fn depthwise<'g>(&self, x: Value<'g>, prefix: &str) -> Result<Value<'g>> {
        let w = |name: &str| self.gguf.tensor(&format!("{prefix}.conv.{name}"));
        let mut weight = w("depthwise.weight")?;
        let mut bias = self.gguf.find(&format!("{prefix}.conv.depthwise.bias"))?;
        let bias = bias.get_or_insert_with(|| Tensor::new(&[self.shape.d_enc], vec![0.0; self.shape.d_enc]));
        let (scale, shift) = (w("bn.weight")?.values, w("bn.bias")?.values);
        let (mean, variance) = (w("bn.running_mean")?.values, w("bn.running_var")?.values);
        for (i, kernel) in weight.values.chunks_exact_mut(self.conv_kernel).enumerate() {
            let [scale, shift, mean, variance, own] =
                [scale[i], shift[i], mean[i], variance[i], bias.values[i]].map(f64::from);
            let scale = scale / (variance + self.batch_norm_eps).sqrt();
            kernel.iter_mut().for_each(|v| *v = (f64::from(*v) * scale) as f32);
            bias.values[i] = (own * scale + (shift - mean * scale)) as f32;
        }
        let groups = self.shape.d_enc;
        let options = Conv { pad: [0, (self.conv_kernel - 1) / 2], groups, ..Conv::default() };
        Ok(x.conv(weight.reshape(&[groups, 1, 1, self.conv_kernel]), Some(bias.clone()), options))
    }
}

pub fn silu(x: Value<'_>) -> Value<'_> {
    x * x.sigmoid()
}

/// `x / sqrt(mean(x^2)) * weight`.
///
/// 제곱하기 전에 그 축의 최댓값으로 나눈다. fp16은 65504까지만 표현하므로 256을 넘는 값을 제곱하면 넘치는데, 나눈 뒤에는
/// 제곱이 1 이하로 유지된다. 원래 식의 eps(2.4e-10)는 넣지 않는다.
pub fn rms_norm(x: Value<'_>, weight: Tensor, axis: usize) -> Value<'_> {
    let mut shape = [1; 4];
    shape[axis] = weight.values.len();
    let scaled = x / x.abs().max(axis);
    scaled / (scaled * scaled).mean(axis).sqrt() * x.graph().tensor(&weight.reshape(&shape))
}

/// 회전 위치 임베딩을 적용한다. `x`는 `[1, head, head_dim, 시간]`.
pub fn rotate<'g>(x: Value<'g>, cos: Value<'g>, sin: Value<'g>) -> Value<'g> {
    let [first, second] = x.split(2);
    x * cos + (-second).concat(first, 2) * sin
}

/// 회전 위치 임베딩의 cos과 sin. encoder.cpp의 rope_tables와 같은 정밀도로 계산한다. `[1, 1, head_dim, frames]`.
pub fn rotations(theta: f64, head_dim: usize, frames: usize) -> [Tensor; 2] {
    let half = head_dim / 2;
    let angle = |channel: usize, frame: usize| {
        let exponent = (channel % half * 2) as f32 / head_dim as f32;
        let frequency = 1.0 / theta.powf(exponent.into()) as f32;
        f64::from(frame as f32 * frequency)
    };
    [f64::cos, f64::sin].map(|function| {
        let channel = |c: usize| (0..frames).map(move |t| function(angle(c, t)) as f32);
        Tensor::new(&[1, 1, head_dim, frames], (0..head_dim).flat_map(channel).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::tests::evaluate;

    #[test]
    fn rms_norm_does_not_square_large_values() {
        let x = Tensor::new(&[1, 2, 1, 2], vec![30_000.0, 0.3, -40_000.0, 0.4]);
        let y = evaluate(&x, |x| rms_norm(x, Tensor::new(&[2], vec![1.0, 10.0]), 1));
        let rms = 0.125f32.sqrt();
        for (y, expected) in y.iter().zip([0.3 / rms, 0.3 / rms, -4.0 / rms, 4.0 / rms]) {
            assert!((y - expected).abs() < 1e-5, "{y} {expected}");
        }
    }

    #[test]
    fn rotation_starts_at_zero_and_slows_down_with_the_channel() {
        let [cos, sin] = rotations(10_000.0, 4, 3);
        assert_eq!(cos.values[..3], [1.0, 1f64.cos() as f32, 2f64.cos() as f32]);
        assert_eq!(sin.values[3..6], [0.0, 0.01f64.sin() as f32, 0.02f64.sin() as f32]);
        assert_eq!(cos.values[..6], cos.values[6..]);
    }

    #[test]
    fn inputs_hide_what_follows_the_speech() {
        let shape = Shape {
            model: String::new(),
            seconds: 0,
            lengths: lengths(17),
            n_mels: 2,
            d_enc: 1,
            d_dec: 1,
            ctc_layer: 0,
            wbh_layer: 0,
            graphs: Vec::new(),
            shorter: Vec::new(),
        };
        assert_eq!(shape.lengths, [17, 9, 5, 3]);
        let mel: Vec<f32> = (0..20).map(|v| v as f32).collect();
        let (inputs, valid) = shape.inputs(&mel).unwrap();
        assert_eq!(valid, 2);
        assert_eq!(inputs["mel"][..4], [0.0, 10.0, 1.0, 11.0]);
        assert_eq!(inputs["mask2"], [1.0, 1.0, 0.0]);
        assert!(shape.inputs(&[0.0; 36]).is_err());
    }
}
