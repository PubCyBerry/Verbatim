//! GGUF의 encoder를 길이가 고정된 ONNX 그래프로 내보낸다.
//!
//! NPU는 입력 크기가 정해진 그래프만 실행하므로 정한 길이까지 받는 그래프를 만든다. 더 짧은 음성은 mel을 0으로 채워 넣고,
//! 채운 부분이 결과에 영향을 주지 않도록 mask 입력으로 가린다.

use std::{collections::HashMap, fs, path::Path};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{cohere, gguf::Gguf, qwen};

/// 가려진 frame의 attention 점수에서 빼는 값. fp16으로 표현할 수 있고 softmax에서 0이 되기에 충분히 크다.
pub const HIDDEN_PENALTY: f32 = 30_000.0;

const SHAPE_FILE: &str = "encoder.json";

/// 그래프에 넣는 값과 그 이름.
pub type Inputs = HashMap<String, Vec<f32>>;

/// 그래프의 출력.
pub struct Output {
    pub name: &'static str,
    /// 같은 값이 들어 있는 transcribe.cpp dump의 이름.
    pub dump: String,
    /// frame 하나의 값의 수.
    pub width: usize,
}

/// 내보낸 그래프의 크기. 모델 구조마다 다르다.
#[derive(Serialize, Deserialize)]
#[serde(tag = "family")]
pub enum Shape {
    #[serde(rename = "cohere_v2")]
    Cohere(cohere::Shape),
    #[serde(rename = "qwen3_asr")]
    Qwen(qwen::Shape),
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

    /// 받는 길이마다의 크기. 긴 것부터 있다.
    pub fn sizes(self) -> Vec<Self> {
        match self {
            Self::Cohere(shape) => shape.sizes().into_iter().map(Self::Cohere).collect(),
            Self::Qwen(_) => vec![self],
        }
    }

    pub fn seconds(&self) -> usize {
        match self {
            Self::Cohere(shape) => shape.seconds,
            Self::Qwen(shape) => shape.seconds,
        }
    }

    /// 그래프의 이름. 실행하는 순서다.
    pub fn graphs(&self) -> &[String] {
        match self {
            Self::Cohere(shape) => &shape.graphs,
            Self::Qwen(shape) => &shape.graphs,
        }
    }

    /// 그래프에 넣을 값과 음성에 해당하는 출력의 frame 수. `mel`은 `[n_mels][frame 수]`다.
    pub fn inputs(&self, mel: &[f32]) -> Result<(Inputs, usize)> {
        match self {
            Self::Cohere(shape) => shape.inputs(mel),
            Self::Qwen(shape) => shape.inputs(mel),
        }
    }

    pub fn outputs(&self) -> Vec<Output> {
        match self {
            Self::Cohere(shape) => shape.outputs(),
            Self::Qwen(shape) => shape.outputs(),
        }
    }
}

/// `dir`에 그래프마다 ONNX 파일과 가중치 파일을, 그 크기를 적은 encoder.json을 쓴다. `seconds`는 긴 것부터 있다.
pub fn export(gguf: &Path, dir: &Path, seconds: &[usize], parts: usize, f16_conv: bool) -> Result<Shape> {
    let gguf = Gguf::open(gguf)?;
    let shape = match gguf.text("general.architecture")? {
        "cohere_v2" => {
            let mut shapes = seconds.iter().map(|&seconds| {
                let encoder = cohere::Encoder::new(&gguf, seconds, parts)?;
                encoder.graphs().try_for_each(|graph| graph?.save(dir))?;
                anyhow::Ok(encoder.into_shape())
            });
            let mut longest = shapes.next().context("no length is given")??;
            for shape in shapes {
                let cohere::Shape { seconds, lengths, graphs, .. } = shape?;
                longest.shorter.push(cohere::Shorter { seconds, lengths, graphs });
            }
            Shape::Cohere(longest)
        }
        "qwen3_asr" => {
            ensure!(parts == 1, "the encoder of Qwen3-ASR cannot be split");
            let &[seconds] = seconds else { bail!("the encoder of Qwen3-ASR takes one length") };
            let encoder = qwen::Encoder::new(&gguf, seconds, f16_conv)?;
            encoder.graph()?.save(dir)?;
            Shape::Qwen(encoder.into_shape())
        }
        other => bail!("unsupported model: {other}"),
    };
    shape.write(dir)?;
    println!("{}: {:?} s", dir.display(), seconds);
    Ok(shape)
}

/// 앞의 `valid`개만 1인 값.
pub fn mask(len: usize, valid: usize) -> Vec<f32> {
    let mut mask = vec![0.0; len];
    mask[..valid].fill(1.0);
    mask
}
