//! Qwen3-ASR의 encoder.
//!
//! 그래프는 third_party/transcribe.cpp/src/arch/qwen3_asr/encoder.cpp와 같은 계산을 한다. 내부의 값은
//! `[1, 채널, 1, 시간]` 배치다.
//!
//! encoder는 mel을 chunk(100 frame, 1초)로 나눠 chunk마다 따로 convolution 3단을 거친다. 그래프는 chunk 사이에 0인 열을
//! 끼워 넣어 모든 chunk를 한 장으로 이어 붙이고 convolution을 한 번에 계산한다. 끼워 넣은 열이 chunk마다 두는 padding의
//! 역할을 하도록 convolution 뒤마다 그 자리를 다시 0으로 만든다.
//!
//! | 이름 | 크기 | 내용 |
//! |---|---|---|
//! | 입력 `mel` | `[1, 1, n_mels, mel frame 수]` | 정규화된 log-mel. 음성 뒤는 0 |
//! | 입력 `mask` | `[1, 1, 1, token 수]` | 음성에 해당하는 token은 1, 나머지는 0 |
//! | 출력 `enc_out` | `[1, token 수, d_out]` | 언어 모델에 넣는 token. 앞에서부터 음성에 해당하는 행만 쓴다 |

use std::f32::consts::SQRT_2;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    encoder::{HIDDEN_PENALTY, Inputs, Output, mask},
    gguf::{Gguf, Tensor},
    graph::{Conv, Graph, Value},
};

const LAYER_NORM_EPS: f64 = 1e-5;
const GELU_LIMIT: f32 = 5.0;

/// chunk마다 거치는 convolution. 모두 kernel 3, stride 2, padding 1이라 길이가 반으로 준다.
const N_CONV: usize = 3;

/// 그래프의 크기. encoder.json에 적는다.
#[derive(Serialize, Deserialize)]
pub struct Shape {
    pub model: String,
    pub seconds: usize,
    pub n_mels: usize,
    pub mel_per_chunk: usize,
    pub mel_frames: usize,
    pub frames_per_chunk: usize,
    /// token 수.
    pub frames: usize,
    pub d_out: usize,
    pub graphs: Vec<String>,
}

pub struct Encoder<'a> {
    gguf: &'a Gguf,
    shape: Shape,
    blocks: usize,
    width: usize,
    heads: usize,
    channels: usize,
    /// convolution의 입력과 kernel을 F16으로 반올림한다. transcribe.cpp의 convolution이 F16으로 계산하므로, CPU의 dump와
    /// 비교할 그래프를 만들 때 쓴다.
    f16_conv: bool,
}

/// convolution 3단을 거친 길이.
fn shrunk(length: usize) -> usize {
    length.div_ceil(1 << N_CONV)
}

impl Shape {
    /// 그래프에 넣을 값과 음성에 해당하는 token의 수. `mel`은 `[n_mels][frame 수]`다.
    pub fn inputs(&self, mel: &[f32]) -> Result<(Inputs, usize)> {
        let frames = mel.len() / self.n_mels;
        ensure!(
            frames <= self.mel_frames,
            "the audio ({frames} mel frames) is longer than the graph ({})",
            self.mel_frames
        );
        let mut padded = vec![0.0; self.n_mels * self.mel_frames];
        for (to, from) in padded.chunks_exact_mut(self.mel_frames).zip(mel.chunks_exact(frames)) {
            to[..frames].copy_from_slice(from);
        }
        let valid = frames / self.mel_per_chunk * self.frames_per_chunk + shrunk(frames % self.mel_per_chunk);
        let inputs = [("mel", padded), ("mask", mask(self.frames, valid))];
        Ok((inputs.map(|(name, values)| (name.to_owned(), values)).into(), valid))
    }

    pub fn outputs(&self) -> Vec<Output> {
        vec![Output { name: "enc_out", dump: "enc.proj.out".to_owned(), width: self.d_out }]
    }
}

impl<'a> Encoder<'a> {
    pub fn new(gguf: &'a Gguf, seconds: usize, f16_conv: bool) -> Result<Self> {
        let key = |name: &str| format!("stt.qwen3_asr.encoder.{name}");
        let size = |name: &str| gguf.size(&key(name));
        let activation = gguf.text(&key("activation"))?;
        ensure!(activation == "gelu", "the activation of the encoder is not gelu: {activation}");
        let mel_per_chunk = size("n_window")? * 2;
        let frames_per_chunk = shrunk(mel_per_chunk);
        ensure!(mel_per_chunk < frames_per_chunk << N_CONV, "no room for zero columns between chunks");
        let frames = seconds * gguf.size("stt.frontend.sample_rate")? / gguf.size("stt.frontend.hop_length")?;
        let chunks = frames / mel_per_chunk;
        let shape = Shape {
            model: gguf.text("general.name").unwrap_or_default().to_owned(),
            seconds,
            n_mels: size("num_mel_bins")?,
            mel_per_chunk,
            mel_frames: chunks * mel_per_chunk,
            frames_per_chunk,
            frames: chunks * frames_per_chunk,
            d_out: size("output_dim")?,
            graphs: vec!["encoder_0".to_owned()],
        };
        let (blocks, width) = (size("n_layers")?, size("d_model")?);
        Ok(Self { gguf, shape, blocks, width, heads: size("n_heads")?, channels: size("downsample_hidden")?, f16_conv })
    }

    pub fn into_shape(self) -> Shape {
        self.shape
    }

    pub fn graph(&self) -> Result<Graph> {
        let Shape { n_mels, mel_frames, frames_per_chunk, frames, d_out, .. } = self.shape;
        let w = |name: &str| self.gguf.tensor(&format!("enc.{name}"));
        let g = Graph::new(&self.shape.graphs[0]);
        let mel = g.input("mel", &[1, 1, n_mels, mel_frames]);
        let bias = (g.input("mask", &[1, 1, 1, frames]) - 1.0) * HIDDEN_PENALTY;
        let mut x = self.subsample(mel)? + g.tensor(&positions(self.width, frames_per_chunk, frames));
        for i in 0..self.blocks {
            x = self.block(x, i, bias)?;
        }
        x = layer_norm(x, w("ln_post.weight")?, w("ln_post.bias")?);
        x = gelu(x.linear(w("proj1.weight")?, Some(w("proj1.bias")?)));
        x = x.linear(w("proj2.weight")?, Some(w("proj2.bias")?));
        g.output("enc_out", &[1, frames, d_out], x.reshape(&[1, d_out, frames]).transpose(&[0, 2, 1]));
        Ok(g)
    }

    /// encoder.cpp의 "subsample_group". `[1, 1, n_mels, mel frame 수]`를 `[1, d_model, 1, token 수]`로 줄인다.
    fn subsample<'g>(&self, mel: Value<'g>) -> Result<Value<'g>> {
        let w = |name: &str| self.gguf.tensor(&format!("enc.{name}"));
        let Shape { n_mels, mel_per_chunk, mel_frames, frames_per_chunk, .. } = self.shape;
        let chunks = mel_frames / mel_per_chunk;
        // chunk 하나가 차지하는 열. 단을 지날 때마다 정확히 반이 되고, 마지막 단의 입력까지 chunk 사이에 0인 열이 남는다.
        let period = frames_per_chunk << N_CONV;
        let gap = [0, 0, 0, period - mel_per_chunk];
        let mut x =
            mel.reshape(&[1, n_mels, chunks, mel_per_chunk]).pad_end(&gap).reshape(&[1, 1, n_mels, chunks * period]);
        for stage in 0..N_CONV {
            let mut weight = w(&format!("conv.{stage}.weight"))?;
            if self.f16_conv {
                x = x.round_to_f16();
                weight.values.iter_mut().for_each(|v| *v = half::f16::from_f32(*v).to_f32());
            }
            let bias = w(&format!("conv.{stage}.bias"))?;
            x = gelu(x.conv(weight, Some(bias), Conv { stride: 2, pad: [1, 1], ..Conv::default() }));
            if stage + 1 < N_CONV {
                let (period, used) = (period >> (stage + 1), mel_per_chunk.div_ceil(2 << stage));
                x = x * x.graph().tensor(&Tensor::new(&[1, 1, 1, chunks * period], mask(period, used).repeat(chunks)));
            }
        }
        // 채널과 주파수를 이 순서로 펴서 d_model로 보내는 Linear는 주파수 축 전체를 덮는 convolution과 같다.
        let weight = w("conv_out.weight")?.reshape(&[self.width, self.channels, shrunk(n_mels), 1]);
        Ok(x.conv(weight, None, Conv::default()))
    }

    fn block<'g>(&self, x: Value<'g>, index: usize, attention_bias: Value<'g>) -> Result<Value<'g>> {
        let w = |name: &str| self.gguf.tensor(&format!("enc.blocks.{index}.{name}"));
        let (width, heads, frames) = (self.width, self.heads, self.shape.frames);
        let head_dim = width / heads;

        let h = layer_norm(x, w("norm_attn.weight")?, w("norm_attn.bias")?);
        let weight = Tensor::concat([w("attn.q.weight")?, w("attn.k.weight")?, w("attn.v.weight")?]);
        // key의 bias는 query마다 모든 점수에 같은 값을 더할 뿐이라 softmax 결과를 바꾸지 않으므로 뺀다.
        let bias = Tensor::concat([w("attn.q.bias")?, Tensor::new(&[width], vec![0.0; width]), w("attn.v.bias")?]);
        let [q, k, v] =
            h.linear(weight, Some(bias)).split(1).map(|t: Value<'g>| t.reshape(&[1, heads, head_dim, frames]));
        let q = q * (head_dim as f64).powf(-0.5) as f32;
        // [1, head, query의 시간, key의 시간]
        let scores = q.transpose(&[0, 1, 3, 2]).matmul(k) + attention_bias;
        let out = scores.softmax(3).matmul(v.transpose(&[0, 1, 3, 2]));
        let out = out.transpose(&[0, 1, 3, 2]).reshape(&[1, width, 1, frames]);
        let x = x + out.linear(w("attn.out.weight")?, Some(w("attn.out.bias")?));

        let h = layer_norm(x, w("norm_ffn.weight")?, w("norm_ffn.bias")?);
        let h = gelu(h.linear(w("ffn.fc1.weight")?, Some(w("ffn.fc1.bias")?)));
        Ok(x + h.linear(w("ffn.fc2.weight")?, Some(w("ffn.fc2.bias")?)))
    }
}

/// erf를 쓰는 GELU.
///
/// 입력을 [`GELU_LIMIT`]까지로 자른 값에 GELU를 적용하고, 잘려 나간 양수 부분을 그대로 더한다. x가 5 이상이면 GELU(x)와 x의
/// 차이가 1.5e-6 이하이고 -5 이하이면 GELU(x)가 0에서 1.5e-6 안에 있어서 결과는 같다.
///
/// HTP의 fp16 GELU는 입력이 크면 틀린 값을 낸다. 0.6B는 block 14에서 입력이 58까지 커지고, 자르지 않으면 HTP 시뮬레이터의
/// 출력이 fp32와 cosine 0.9976까지 벌어진다. QAIRT 변환기는 자른 값에 적용하는 연산을 이 순서로 쓰면 GELU 하나로 바꾼다.
pub fn gelu(x: Value<'_>) -> Value<'_> {
    let inner = x.clip(-GELU_LIMIT, GELU_LIMIT);
    inner * ((inner / SQRT_2).erf() + 1.0) * 0.5 + (x - GELU_LIMIT).relu()
}

/// 채널 축의 LayerNorm.
///
/// 평균을 뺀 뒤 그 축의 최댓값으로 나누고 나서 제곱한다. fp16은 65504까지만 표현하므로 256을 넘는 값을 제곱하면 넘치는데,
/// 나눈 뒤에는 제곱이 1 이하로 유지된다. eps도 같은 비율로 줄이며, 최댓값의 제곱이 넘치지 않도록 sqrt(eps)를 먼저 나눈 뒤
/// 제곱한다.
fn layer_norm(x: Value<'_>, weight: Tensor, bias: Tensor) -> Value<'_> {
    let parameter = |tensor: Tensor| {
        let channels = tensor.values.len();
        x.graph().tensor(&tensor.reshape(&[1, channels, 1, 1]))
    };
    let centered = x - x.mean(1);
    let peak = centered.abs().max(1);
    let scaled = centered / peak;
    let eps = LAYER_NORM_EPS.sqrt() as f32 / peak;
    let deviation = ((scaled * scaled).mean(1) + eps * eps).sqrt();
    scaled / deviation * parameter(weight) + parameter(bias)
}

/// chunk마다 0번부터 다시 시작하는 위치 임베딩. `[1, width, 1, frames]`.
fn positions(width: usize, frames_per_chunk: usize, frames: usize) -> Tensor {
    let half = width / 2;
    let step = 10_000f64.ln() / (half - 1) as f64;
    let value = |channel: usize, frame: usize| {
        let angle = (frame % frames_per_chunk) as f64 * (-step * (channel % half) as f64).exp();
        (if channel < half { angle.sin() } else { angle.cos() }) as f32
    };
    Tensor::new(&[1, width, 1, frames], (0..width).flat_map(|c| (0..frames).map(move |t| value(c, t))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::tests::evaluate;

    #[test]
    fn gelu_is_exact_on_both_sides_of_the_limit() {
        let x = Tensor::new(&[6], vec![-60.0, -1.0, 0.0, 1.0, 5.0, 58.0]);
        // scipy.special.erf로 구한 값.
        let expected = [0.0, -0.158_655_25, 0.0, 0.841_344_7, 4.999_998_6, 58.0];
        for (y, expected) in evaluate(&x, gelu).iter().zip(expected) {
            assert!((y - expected).abs() < 3e-6, "{y} {expected}");
        }
    }

    #[test]
    fn layer_norm_does_not_square_large_values() {
        let x = Tensor::new(&[1, 2, 1, 2], vec![30_000.0, 0.001, -10_000.0, 0.003]);
        let parameter = |values: [f32; 2]| Tensor::new(&[2], values.to_vec());
        let y = evaluate(&x, |x| layer_norm(x, parameter([1.0, 2.0]), parameter([0.0, 10.0])));
        // 두 번째 열은 분산이 1e-6이라 eps(1e-5)가 값을 줄인다.
        let small = 0.001 / 1.1e-5f32.sqrt();
        for (y, expected) in y.iter().zip([1.0, -small, 8.0, 10.0 + 2.0 * small]) {
            assert!((y - expected).abs() < 1e-5, "{y} {expected}");
        }
    }

    #[test]
    fn every_chunk_starts_at_position_zero() {
        let table = positions(4, 13, 39);
        assert_eq!(table.values[..13], table.values[13..26]);
        assert_eq!([table.values[0], table.values[2 * 39]], [0.0, 1.0]);
        assert_eq!(table.values[1], 1f64.sin() as f32);
    }

    #[test]
    fn the_last_chunk_may_be_short() {
        let shape = Shape {
            model: String::new(),
            seconds: 3,
            n_mels: 1,
            mel_per_chunk: 100,
            mel_frames: 300,
            frames_per_chunk: shrunk(100),
            frames: 39,
            d_out: 1,
            graphs: Vec::new(),
        };
        let tokens = |frames: usize| shape.inputs(&vec![1.0; frames]).unwrap().1;
        assert_eq!([1, 8, 9, 100, 101, 250, 300].map(tokens), [1, 1, 2, 13, 14, 33, 39]);
        let (inputs, valid) = shape.inputs(&[1.0; 250]).unwrap();
        assert_eq!(inputs["mask"].iter().sum::<f32>(), valid as f32);
        assert_eq!(inputs["mel"].iter().sum::<f32>(), 250.0);
        assert!(shape.inputs(&[1.0; 301]).is_err());
    }
}
