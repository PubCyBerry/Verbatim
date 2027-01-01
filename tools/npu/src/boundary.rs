//! Cohere Transcribe 2에서 단어의 시작과 끝을 찾는 head.
//!
//! 계산은 transcribe.cpp의 src/arch/cohere_v2/encoder.cpp의 `build_heads`와 같다. F는 그래프가 받는 mel frame의 수로
//! `8 * T`이고, T는 encoder 출력의 frame 수다.
//!
//! | 그래프 | 이름 | 크기 | 내용 |
//! |---|---|---|---|
//! | 입력 | `mel` | `[1, 1, T0, n_mels]` | encoder의 같은 이름의 입력 |
//! | | `wbh_hidden` | `[1, T, d_enc]` | encoder의 같은 이름의 출력 |
//! | | `mask` | `[1, 1, 1, F]` | 음성에 해당하는 frame은 1, 나머지는 0 |
//! | | `scale` | `[1, 1, 1, 1]` | F를 음성의 frame 수로 나눈 값 |
//! | 출력 | `boundary` | `[1, F, 2]` | frame마다 단어가 시작하는 점수와 끝나는 점수 |

use std::f32::consts::SQRT_2;
use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use half::f16;
use serde::{Deserialize, Serialize};

use crate::{
    encoder::{Inputs, mask},
    gguf::{Gguf, Tensor},
    graph::{Conv, Graph, Value},
};

const SHAPE_FILE: &str = "boundary.json";
const GELU_LIMIT: f32 = 5.0;

/// 그래프의 크기. boundary.json에 적는다.
#[derive(Serialize, Deserialize)]
pub struct Shape {
    pub model: String,
    pub n_mels: usize,
    pub d_enc: usize,
    /// 출력을 읽는 encoder의 block.
    pub layer: usize,
    /// 긴 것부터 있다.
    pub sizes: Vec<Size>,
}

/// 그래프 하나가 받는 mel과 encoder 출력의 frame 수.
#[derive(Serialize, Deserialize)]
pub struct Size {
    pub seconds: usize,
    pub mel_frames: usize,
    pub frames: usize,
}

impl Size {
    pub fn graph(&self) -> String {
        format!("boundary_{}s", self.seconds)
    }
}

impl Shape {
    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.join(SHAPE_FILE);
        let text = fs::read_to_string(&path).with_context(|| path.display().to_string())?;
        serde_json::from_str(&text).with_context(|| path.display().to_string())
    }

    pub fn write(&self, dir: &Path) -> Result<()> {
        Ok(fs::write(dir.join(SHAPE_FILE), serde_json::to_string_pretty(self)? + "\n")?)
    }

    /// 그래프의 입력. `mel`은 encoder 그래프에 넣는 배치이고, 음성은 mel frame `valid`개다.
    pub fn inputs(&self, size: &Size, mel: Vec<f32>, hidden: &[f32], valid: usize) -> Inputs {
        let length = size.frames * 8;
        let mut padded = hidden.to_vec();
        padded.resize(size.frames * self.d_enc, 0.0);
        Inputs::from([
            ("mel".to_owned(), mel),
            ("wbh_hidden".to_owned(), padded),
            ("mask".to_owned(), mask(length, valid)),
            ("scale".to_owned(), vec![length as f32 / valid as f32]),
        ])
    }
}

/// `dir`에 길이마다 ONNX 파일과 가중치 파일을, 그 크기를 적은 boundary.json을 쓴다. `seconds`는 긴 것부터 있다.
pub fn export(gguf: &Path, dir: &Path, seconds: &[usize]) -> Result<Shape> {
    let gguf = Gguf::open(gguf)?;
    let architecture = gguf.text("general.architecture")?;
    ensure!(architecture == "cohere_v2", "{architecture} has no word boundary head");
    let rate = gguf.size("stt.frontend.sample_rate")? / gguf.size("stt.frontend.hop_length")?;
    let size = |&seconds: &usize| {
        let mel_frames = seconds * rate + 1;
        Size { seconds, mel_frames, frames: mel_frames.div_ceil(8) }
    };
    let shape = Shape {
        model: gguf.text("general.name").unwrap_or_default().to_owned(),
        n_mels: gguf.size("stt.cohere_v2.encoder.num_mel_bins")?,
        d_enc: gguf.size("stt.cohere_v2.encoder.d_model")?,
        layer: gguf.size("stt.cohere_v2.ts.boundary.layer")?,
        sizes: seconds.iter().map(size).collect(),
    };
    shape.sizes.iter().try_for_each(|size| graph(&gguf, &shape, size)?.save(dir))?;
    shape.write(dir)?;
    Ok(shape)
}

fn graph(gguf: &Gguf, &Shape { n_mels, d_enc, .. }: &Shape, size: &Size) -> Result<Graph> {
    let &Size { mel_frames, frames, .. } = size;
    let number = |name: &str| gguf.number(&format!("stt.cohere_v2.ts.{name}"));
    let w = |name: &str| gguf.tensor(&format!("ts.boundary.{name}"));
    let (width, factor) = (number("boundary.hidden_size")? as usize, number("subsampling_factor")? as usize);
    let length = frames * factor;
    ensure!(mel_frames <= length, "the graph is shorter than the mel");

    let g = Graph::new(&size.graph());
    let mel = g.input("mel", &[1, 1, mel_frames, n_mels]);
    let hidden = g.input("wbh_hidden", &[1, frames, d_enc]).transpose(&[0, 2, 1]).reshape(&[1, d_enc, 1, frames]);
    let speech = g.input("mask", &[1, 1, 1, length]);
    let scale = g.input("scale", &[1, 1, 1, 1]);

    // encoder의 frame 하나를 mel frame 여러 개로 펴고 자리마다 다른 값을 더한다. 자리마다 bias만 다른 Linear와 같다.
    let (weight, bias, places) = (w("enc_proj.weight")?, w("enc_proj.bias")?, w("subframe_emb")?);
    let bias = places.values.iter().enumerate().map(|(i, place)| place + bias.values[i % width]).collect();
    let weight = Tensor::new(&[factor * width, d_enc], weight.values.repeat(factor));
    let spread = hidden.linear(weight, Some(Tensor::new(&[factor * width], bias)));
    let spread = spread.reshape(&[1, factor, width, frames]).transpose(&[0, 2, 3, 1]).reshape(&[1, width, 1, length]);

    let head = Head { gguf, width };
    let mel = mel.transpose(&[0, 3, 1, 2]).pad_end(&[0, 0, 0, length - mel_frames]);
    let mut x = (spread + head.conv(mel, "mel_proj", n_mels, 1)?) * speech;
    let eps = number("boundary.group_norm_eps_f64")? as f32;
    // convolution의 간격은 층마다 두 배다. GGUF의 배열은 읽지 않으므로 여기에 적는다.
    for block in 0..4 {
        let name = |part: &str| format!("blocks.{block}.{part}");
        // 음성 전체의 평균과 분산으로 정규화하는 GroupNorm. 음성 뒤의 0까지 넣어 구한 평균에 `scale`을 곱하면 음성만의
        // 평균이 된다.
        // 제곱이 fp16의 범위를 넘지 않게 최댓값으로 나눈다. 분산에 더하는 eps도 같은 비율로 줄인다.
        let centered = (x - average(x, scale)) * speech;
        let peak = centered.abs().max(1).max(3).clip(1e-3, f32::from(f16::MAX));
        let (centered, floor) = (centered / peak, eps.sqrt() / peak);
        let deviation = (average(centered * centered, scale) + floor * floor).sqrt();
        let affine = |part: &str| Ok::<_, anyhow::Error>(g.tensor(&w(&name(part))?.reshape(&[1, width, 1, 1])));
        let normed = (centered / deviation * affine("norm.weight")? + affine("norm.bias")?) * speech;
        let h = gelu(head.conv(normed, &name("conv"), width, 1 << block)?);
        x = (x + h.linear(w(&name("pw.weight"))?, Some(w(&name("pw.bias"))?))) * speech;
    }
    let scores = x.linear(w("classifier.weight")?, Some(w("classifier.bias")?));
    g.output("boundary", &[1, length, 2], scores.reshape(&[1, 2, length]).transpose(&[0, 2, 1]));
    Ok(g)
}

struct Head<'a> {
    gguf: &'a Gguf,
    width: usize,
}

impl Head<'_> {
    /// 길이를 바꾸지 않는 convolution. `x`는 `[1, inputs, 1, 길이]`다.
    fn conv<'g>(&self, x: Value<'g>, name: &str, inputs: usize, dilation: usize) -> Result<Value<'g>> {
        let weight = self.gguf.tensor(&format!("ts.boundary.{name}.weight"))?;
        let bias = self.gguf.tensor(&format!("ts.boundary.{name}.bias"))?;
        let kernel = weight.shape[2];
        let options = Conv { pad: [0, dilation * (kernel / 2)], dilation, ..Conv::default() };
        Ok(x.conv(weight.reshape(&[self.width, inputs, 1, kernel]), Some(bias), options))
    }
}

fn average<'g>(x: Value<'g>, scale: Value<'g>) -> Value<'g> {
    x.mean(1).mean(3) * scale
}

/// erf를 쓰는 GELU.
///
/// 입력을 [`GELU_LIMIT`]까지로 자른 값에 GELU를 적용하고, 잘려 나간 양수 부분을 그대로 더한다. x가 5 이상이면 GELU(x)와 x의
/// 차이가 1.5e-6 이하이고 -5 이하이면 GELU(x)가 0에서 1.5e-6 안에 있어서 결과는 같다.
///
/// HTP의 fp16 GELU는 입력이 크면 틀린 값을 낸다. QAIRT 변환기는 자른 값에 적용하는 연산을 이 순서로 쓰면 GELU 하나로 바꾼다.
fn gelu(x: Value<'_>) -> Value<'_> {
    let inner = x.clip(-GELU_LIMIT, GELU_LIMIT);
    inner * ((inner / SQRT_2).erf() + 1.0) * 0.5 + (x - GELU_LIMIT).relu()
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
}
