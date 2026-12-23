//! Cohere Transcribe 2의 decoder.
//!
//! 계산은 third_party/transcribe.cpp/src/arch/cohere_v2/decoder.cpp와 같다. KV cache를 두지 않고 정해진 수의 자리를 한 번에
//! 계산한다. 자리마다 위치와 볼 수 있는 자리를 입력으로 받으므로, 토큰열 하나를 넣을 수도 있고 서로 보지 않는 토큰열
//! 여러 개를 나란히 넣을 수도 있다. 내부의 값은 `[1, 채널, 1, 자리]` 배치다. N은 자리의 수, T는 encoder 출력의 frame 수다.
//!
//! cross-attention의 key와 value는 음성마다 한 번만 정해지므로 따로 만든 그래프가 계산한다. i는 block의 번호다.
//!
//! | 그래프 | 이름 | 크기 | 내용 |
//! |---|---|---|---|
//! | `decoder_cross`의 입력 | `enc_dec` | `[1, T, d_dec]` | encoder의 같은 이름의 출력 |
//! | 그 출력이자 `decoder_N`의 입력 | `cross_key_i` | `[1, head, head_dim, T]` | |
//! | | `cross_value_i` | `[1, head, T, head_dim]` | |
//! | `decoder_N`의 입력 | `tokens`, `positions` | `[N]` | 자리마다 토큰과 그 위치. int32 |
//! | | `self_mask` | `[1, 1, N, N]` | 행의 자리가 열의 자리를 볼 수 있으면 1, 아니면 0 |
//! | | `cross_mask` | `[1, 1, N, T]` | 행의 자리가 열의 frame을 볼 수 있으면 1, 아니면 0 |
//! | `decoder_N`의 출력 | `next` | `[1, 1, N]` | 자리마다 점수가 가장 높은 다음 토큰. int32 |

use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use half::f16;
use serde::{Deserialize, Serialize};

use crate::{
    cohere::{rms_norm, rotate, rotations, silu},
    encoder::{HIDDEN_PENALTY, Inputs},
    gguf::{Gguf, Tensor},
    graph::{Graph, Value},
};

/// key와 value를 계산하는 그래프의 이름.
pub const CROSS: &str = "decoder_cross";

const SHAPE_FILE: &str = "decoder.json";

/// 그래프의 크기. decoder.json에 적는다.
#[derive(Serialize, Deserialize)]
pub struct Shape {
    pub model: String,
    /// 그래프마다 한 번에 계산하는 자리의 수.
    pub slots: Vec<usize>,
    pub frames: usize,
    pub d_dec: usize,
    /// 토큰의 위치가 가질 수 있는 값의 수.
    pub positions: usize,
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

    /// [`CROSS`]의 입력. `encoded`는 `[frame 수][d_dec]`이고 남는 frame은 0으로 채운다.
    pub fn frame_inputs(&self, encoded: &[f32]) -> Result<Inputs> {
        ensure!(encoded.len() <= self.frames * self.d_dec, "the audio is longer than the graph");
        Ok(Inputs::from([("enc_dec".to_owned(), padded(encoded, self.frames * self.d_dec))]))
    }

    /// 토큰열 하나를 앞에서부터 차례로 보는 입력. 앞의 `frames`개 frame이 음성이고, 남는 자리와 frame은 가린다.
    pub fn inputs(&self, slots: usize, tokens: &[f32], frames: usize) -> Result<Inputs> {
        ensure!(tokens.len() <= slots && frames <= self.frames, "the sequence is longer than the graph");
        let rows = |columns: usize, visible: &dyn Fn(usize, usize) -> bool| {
            let at = |i: usize| if visible(i / columns, i % columns) { 1.0 } else { 0.0 };
            (0..slots * columns).map(at).collect::<Vec<f32>>()
        };
        Ok(Inputs::from([
            ("tokens".to_owned(), padded(tokens, slots)),
            ("positions".to_owned(), (0..slots).map(|i| i as f32).collect()),
            ("self_mask".to_owned(), rows(slots, &|row, column| column <= row)),
            ("cross_mask".to_owned(), rows(self.frames, &|_, column| column < frames)),
        ]))
    }

    /// 그래프의 이름. [`CROSS`] 뒤에 `slots`와 같은 순서로 있다.
    pub fn graphs(&self) -> Vec<String> {
        [CROSS.to_owned()].into_iter().chain(self.slots.iter().map(|slots| format!("decoder_{slots}"))).collect()
    }
}

/// 뒤를 0으로 채워 길이를 `len`으로 맞춘다.
fn padded(values: &[f32], len: usize) -> Vec<f32> {
    let mut padded = values.to_vec();
    padded.resize(len, 0.0);
    padded
}

struct Decoder<'a> {
    gguf: &'a Gguf,
    blocks: usize,
    heads: usize,
    kv_heads: usize,
    head_dim: usize,
    rope_theta: f64,
}

/// 모든 block이 함께 쓰는 값.
struct Common<'g> {
    slots: usize,
    cos: Value<'g>,
    sin: Value<'g>,
    /// attention 점수에 더하는 값.
    self_bias: Value<'g>,
    cross_bias: Value<'g>,
    /// block마다 key와 value.
    cross: Vec<[Value<'g>; 2]>,
}

/// `dir`에 자리 수마다 decoder_N.onnx와 decoder_N.data를, 그 크기를 적은 decoder.json을 쓴다.
pub fn export(gguf: &Path, dir: &Path, seconds: usize, slots: &[usize]) -> Result<Shape> {
    let gguf = Gguf::open(gguf)?;
    let architecture = gguf.text("general.architecture")?;
    ensure!(
        architecture == "cohere_v2",
        "only the decoder of Cohere Transcribe 2 can be converted, not {architecture}"
    );
    let size = |name: &str| gguf.size(&format!("stt.cohere_v2.decoder.{name}"));
    let mel_frames = seconds * gguf.size("stt.frontend.sample_rate")? / gguf.size("stt.frontend.hop_length")? + 1;
    let shape = Shape {
        model: gguf.text("general.name").unwrap_or_default().to_owned(),
        slots: slots.to_vec(),
        frames: mel_frames.div_ceil(8),
        d_dec: size("d_model")?,
        positions: gguf.size("stt.cohere_v2.generation.max_length")?,
    };
    let decoder = Decoder {
        gguf: &gguf,
        blocks: size("n_layers")?,
        heads: size("n_heads")?,
        kv_heads: size("n_kv_heads")?,
        head_dim: size("head_dim")?,
        rope_theta: gguf.number("stt.cohere_v2.decoder.rope_theta")?,
    };
    decoder.cross(&shape)?.save(dir)?;
    for (name, &slots) in shape.graphs().iter().skip(1).zip(slots) {
        decoder.graph(name, slots, &shape)?.save(dir)?;
    }
    shape.write(dir)?;
    println!("{}: {}", dir.display(), shape.graphs().join(", "));
    Ok(shape)
}

impl Decoder<'_> {
    fn cross(&self, &Shape { frames, d_dec, .. }: &Shape) -> Result<Graph> {
        let g = Graph::new(CROSS);
        let encoded = g.input("enc_dec", &[1, frames, d_dec]).transpose(&[0, 2, 1]).reshape(&[1, d_dec, 1, frames]);
        for i in 0..self.blocks {
            let w = |name: &str| self.gguf.tensor(&format!("dec.blocks.{i}.cross_attn.{name}.weight"));
            let [key, value] = self.cross_shapes(frames);
            let heads = |name: &str| Ok::<_, anyhow::Error>(encoded.linear(w(name)?, None).reshape(&key));
            g.output(&format!("cross_key_{i}"), &key, norm_frames(heads("k")?, w("k_norm")?));
            g.output(&format!("cross_value_{i}"), &value, heads("v")?.transpose(&[0, 1, 3, 2]));
        }
        Ok(g)
    }

    /// key와 value의 크기.
    fn cross_shapes(&self, frames: usize) -> [[usize; 4]; 2] {
        [[1, self.heads, self.head_dim, frames], [1, self.heads, frames, self.head_dim]]
    }

    fn graph(&self, name: &str, slots: usize, shape: &Shape) -> Result<Graph> {
        let &Shape { frames, d_dec, positions, .. } = shape;
        let g = Graph::new(name);
        let [key, value] = self.cross_shapes(frames);
        let cross = (0..self.blocks)
            .map(|i| [g.input(&format!("cross_key_{i}"), &key), g.input(&format!("cross_value_{i}"), &value)]);
        let cross = cross.collect();
        let tokens = g.indices("tokens", &[slots]);
        let place = g.indices("positions", &[slots]);
        let bias = |name: &str, columns: usize| (g.input(name, &[1, 1, slots, columns]) - 1.0) * HIDDEN_PENALTY;

        let [cos, sin] = rotations(self.rope_theta, self.head_dim, positions).map(|table| {
            let rows = g.tensor(&table.reshape(&[self.head_dim, positions])).transpose(&[1, 0]);
            rows.gather(place).transpose(&[1, 0]).reshape(&[1, 1, self.head_dim, slots])
        });
        let common = Common {
            slots,
            cos,
            sin,
            self_bias: bias("self_mask", slots),
            cross_bias: bias("cross_mask", frames),
            cross,
        };
        let embedding = self.gguf.tensor("dec.embed.token.weight")?;
        let mut x = g.tensor(&embedding).gather(tokens).transpose(&[1, 0]).reshape(&[1, d_dec, 1, slots]);
        for i in 0..self.blocks {
            x = self.block(x, i, &common)?;
        }
        let scores = rms_norm(x, self.gguf.tensor("dec.final_norm.weight")?, 1).linear(embedding, None);
        g.output_indices("next", &[1, 1, slots], scores.argmax(1));
        Ok(g)
    }

    fn block<'g>(&self, x: Value<'g>, index: usize, common: &Common<'g>) -> Result<Value<'g>> {
        let w = |name: &str| self.gguf.tensor(&format!("dec.blocks.{index}.{name}.weight"));
        let slots = common.slots;
        let (heads, kv_heads, head_dim) = (self.heads, self.kv_heads, self.head_dim);
        let scale = (head_dim as f64).powf(-0.5) as f32;
        let joined = |rows: Value<'g>| {
            rows.reshape(&[1, heads, slots, head_dim]).transpose(&[0, 1, 3, 2]).reshape(&[
                1,
                heads * head_dim,
                1,
                slots,
            ])
        };

        let h = rms_norm(x, w("norm_self")?, 1);
        let q = h.linear(w("self_attn.q")?, None).reshape(&[1, heads, head_dim, slots]);
        let k = h.linear(w("self_attn.k")?, None).reshape(&[1, kv_heads, head_dim, slots]);
        let v = h.linear(w("self_attn.v")?, None).reshape(&[1, kv_heads, head_dim, slots]);
        let q = rotate(rms_norm(q, w("self_attn.q_norm")?, 2), common.cos, common.sin) * scale;
        let k = rotate(rms_norm(k, w("self_attn.k_norm")?, 2), common.cos, common.sin);
        // key와 value의 head 하나를 query의 이웃한 head 여러 개가 함께 쓴다. 그 head들의 행을 이어 붙여 한 번에 곱한다.
        let shared = heads / kv_heads * slots;
        let q = q.transpose(&[0, 1, 3, 2]).reshape(&[1, kv_heads, shared, head_dim]);
        let scores = q.matmul(k).reshape(&[1, heads, slots, slots]) + common.self_bias;
        let weights = scores.softmax(3).reshape(&[1, kv_heads, shared, slots]);
        let x = x + joined(weights.matmul(v.transpose(&[0, 1, 3, 2]))).linear(w("self_attn.out")?, None);

        let h = rms_norm(x, w("norm_cross")?, 1);
        let q = h.linear(w("cross_attn.q")?, None).reshape(&[1, heads, head_dim, slots]);
        let q = rms_norm(q, w("cross_attn.q_norm")?, 2) * scale;
        let [k, v] = common.cross[index];
        let scores = q.transpose(&[0, 1, 3, 2]).matmul(k) + common.cross_bias;
        let out = scores.softmax(3).matmul(v);
        let x = x + joined(out).linear(w("cross_attn.out")?, None);

        let gates = Tensor::concat([w("ffn.gate_proj")?, w("ffn.up_proj")?]);
        let [gate, up] = rms_norm(x, w("norm_ff")?, 1).linear(gates, None).split(1);
        Ok(x + (silu(gate) * up).linear(w("ffn.down_proj")?, None))
    }
}

/// [`rms_norm`]과 같은 계산. 음성 뒤의 frame은 encoder의 출력이 모두 0일 수 있어서 0으로 나누지 않게 한다.
///
/// 최댓값으로 나눈 값의 제곱 평균은 head_dim의 역수보다 작을 수 없으므로 0이 아닌 frame의 결과는 바뀌지 않는다.
fn norm_frames(x: Value<'_>, weight: Tensor) -> Value<'_> {
    const TINY: f32 = 1e-3;
    let scaled = x / x.abs().max(2).clip(TINY, f32::from(f16::MAX));
    let mean = (scaled * scaled).mean(2).clip(TINY, 1.0);
    let shape = [1, 1, weight.values.len(), 1];
    scaled / mean.sqrt() * x.graph().tensor(&weight.reshape(&shape))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::tests::evaluate;

    #[test]
    fn silent_frames_stay_zero() {
        let x = Tensor::new(&[1, 1, 2, 2], vec![3.0, 0.0, -4.0, 0.0]);
        let y = evaluate(&x, |x| norm_frames(x, Tensor::new(&[2], vec![1.0, 10.0])));
        let rms = 12.5f32.sqrt();
        for (y, expected) in y.iter().zip([3.0 / rms, 0.0, -40.0 / rms, 0.0]) {
            assert!((y - expected).abs() < 1e-5, "{y} {expected}");
        }
    }

    #[test]
    fn a_sequence_sees_only_its_past_and_the_speech() {
        let shape = Shape { model: String::new(), slots: vec![3], frames: 4, d_dec: 1, positions: 8 };
        assert_eq!(shape.frame_inputs(&[0.5, 0.25]).unwrap()["enc_dec"], [0.5, 0.25, 0.0, 0.0]);
        let inputs = shape.inputs(3, &[7.0, 8.0], 2).unwrap();
        assert_eq!(inputs["tokens"], [7.0, 8.0, 0.0]);
        assert_eq!(inputs["positions"], [0.0, 1.0, 2.0]);
        assert_eq!(inputs["self_mask"], [1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(inputs["cross_mask"], [1.0, 1.0, 0.0, 0.0].repeat(3));
        assert!(shape.inputs(3, &[0.0; 4], 0).is_err());
    }
}
