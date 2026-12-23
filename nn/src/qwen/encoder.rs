//! mel을 읽어 언어 모델에 넣을 embedding을 내는 encoder.
//!
//! mel을 1초(프레임 100개)씩 나눠 convolution으로 줄인 뒤, 모든 프레임이 서로를 보는 transformer를 통과시킨다.

use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

use crate::{
    Result,
    decoder::{grow, size},
    gguf::Gguf,
    kernels::{Matrix, Pool, Rhs, Rows, Shape, Shared, Source, Worker, gemm, gemm_scratch, vec},
};

/// 한 번에 줄이는 mel 프레임 수.
const CHUNK: usize = 100;
/// convolution 세 층이 시간과 주파수를 두 배씩 줄인 뒤의 프레임 수.
const CHUNK_OUT: usize = CHUNK.div_ceil(2).div_ceil(2).div_ceil(2);
/// convolution의 3x3 자리의 수.
const TAPS: usize = 9;
/// convolution에서 한 번에 곱하는 출력 프레임 수. 자리마다 입력 아홉 개를 모아 놓은 배열이 커서 나눠 계산한다.
const GROUP: usize = 5;
const EPS: f32 = 1e-5;

#[derive(Clone, Debug)]
pub struct EncoderConfig {
    pub layers: usize,
    pub width: usize,
    pub heads: usize,
    pub ff_width: usize,
    pub channels: usize,
    pub mels: usize,
    /// 언어 모델의 크기.
    pub out: usize,
}

impl EncoderConfig {
    pub fn load(gguf: &Gguf) -> Result<Self> {
        let size = |name: &str| gguf.size(&format!("stt.qwen3_asr.encoder.{name}"));
        let config = Self {
            layers: size("n_layers")?,
            width: size("d_model")?,
            heads: size("n_heads")?,
            ff_width: size("ffn_dim")?,
            channels: size("downsample_hidden")?,
            mels: size("num_mel_bins")?,
            out: size("output_dim")?,
        };
        if size("n_window")? * 2 != CHUNK
            || !config.mels.is_multiple_of(8)
            || config.heads == 0
            || !config.width.is_multiple_of(config.heads)
        {
            return Err("unsupported encoder dimensions".into());
        }
        Ok(config)
    }
}

/// mel 프레임 수에 대응하는 출력 프레임 수.
pub fn frames(mel_frames: usize) -> usize {
    let rest = mel_frames % CHUNK;
    mel_frames / CHUNK * CHUNK_OUT + rest.div_ceil(2).div_ceil(2).div_ceil(2)
}

struct Dense {
    weight: Matrix,
    bias: Vec<f32>,
}

struct Norm {
    scale: Vec<f32>,
    shift: Vec<f32>,
}

struct Layer {
    attention_norm: Norm,
    /// query, key, value를 이어 붙인 행렬.
    attention_in: Dense,
    attention_out: Dense,
    ff_norm: Norm,
    ff_in: Dense,
    ff_out: Dense,
}

#[derive(Default)]
struct Buffers {
    state: Vec<f32>,
    hidden: Vec<f32>,
    wide: Vec<f32>,
    /// `[head][프레임][head_width]`
    keys: Vec<f32>,
    values: Vec<f32>,
    weights: Vec<f32>,
    gemm: Vec<f32>,
    scratch: Vec<u8>,
    /// 줄이는 도중의 값 `[시간][주파수][channel]`과, 자리마다 모은 입력.
    images: [Vec<f32>; 2],
    taps: Vec<f32>,
}

pub struct Encoder {
    config: EncoderConfig,
    /// 첫 convolution. `[자리][channel]`
    first: Vec<f32>,
    first_bias: Vec<f32>,
    /// 나머지 convolution. 입력은 자리마다의 channel을 이어 붙인 것이다.
    convs: [Dense; 2],
    project: Matrix,
    /// 나눈 조각 안의 위치마다 더하는 값. `[CHUNK_OUT][width]`
    positions: Vec<f32>,
    layers: Vec<Layer>,
    norm: Norm,
    head: [Dense; 2],
    buffers: Buffers,
}

impl Encoder {
    pub fn load(gguf: &Gguf, pool: &mut Pool) -> Result<Self> {
        let c = EncoderConfig::load(gguf)?;
        let (width, channels) = (c.width, c.channels);
        let floats = |name: &str, len: usize| Ok::<_, crate::Error>(gguf.floats(name, &[len])?.to_vec());
        let norm = |name: &str| -> Result<Norm> {
            Ok(Norm {
                scale: floats(&format!("{name}.weight"), width)?,
                shift: floats(&format!("{name}.bias"), width)?,
            })
        };
        let mut dense = |cols: usize, parts: &[(usize, String)]| -> Result<Dense> {
            let weights: Vec<_> = parts.iter().map(|(rows, name)| (*rows, format!("{name}.weight"))).collect();
            let mut bias = Vec::new();
            for (rows, name) in parts {
                bias.extend(floats(&format!("{name}.bias"), *rows)?);
            }
            Ok(Dense { weight: gguf.matrix(pool, cols, &weights)?, bias })
        };

        let mut layers = Vec::new();
        for index in 0..c.layers {
            let name = |part: &str| format!("enc.blocks.{index}.{part}");
            layers.push(Layer {
                attention_norm: norm(&name("norm_attn"))?,
                attention_in: dense(width, &["q", "k", "v"].map(|part| (width, name(&format!("attn.{part}")))))?,
                attention_out: dense(width, &[(width, name("attn.out"))])?,
                ff_norm: norm(&name("norm_ffn"))?,
                ff_in: dense(width, &[(c.ff_width, name("ffn.fc1"))])?,
                ff_out: dense(c.ff_width, &[(width, name("ffn.fc2"))])?,
            });
        }
        let head =
            [dense(width, &[(width, "enc.proj1".to_owned())])?, dense(width, &[(c.out, "enc.proj2".to_owned())])?];

        // 파일에는 출력 channel마다 `[입력 channel][주파수 3][시간 3]`이 이어져 있다.
        let first = gguf.floats("enc.conv.0.weight", &[3, 3, 1, channels])?;
        let first = (0..TAPS).flat_map(|tap| first[file_place(tap)..].iter().step_by(TAPS).copied()).collect();
        let mut conv = |index: usize| -> Result<Dense> {
            let weight = gguf.floats(&format!("enc.conv.{index}.weight"), &[3, 3, channels, channels])?;
            let mut turned = Vec::with_capacity(weight.len());
            for row in weight.chunks_exact(TAPS * channels) {
                for tap in 0..TAPS {
                    turned.extend(row[file_place(tap)..].iter().step_by(TAPS));
                }
            }
            let name = format!("enc.conv.{index}.weight");
            Ok(Dense {
                weight: gguf.pack(pool, name, TAPS * channels, &[(channels, Source::F32(&turned))])?,
                bias: floats(&format!("enc.conv.{index}.bias"), channels)?,
            })
        };
        Ok(Self {
            first,
            first_bias: floats("enc.conv.0.bias", channels)?,
            convs: [conv(1)?, conv(2)?],
            project: gguf.matrix(pool, channels * c.mels / 8, &[(width, "enc.conv_out.weight".to_owned())])?,
            positions: positions(width),
            layers,
            norm: norm("enc.ln_post")?,
            head,
            buffers: Buffers::default(),
            config: c,
        })
    }

    /// mel(`[프레임][mel]`)을 계산해 `out`(`[프레임][언어 모델의 크기]`)에 쓴다. `stop`이 켜지면 멈추고 false를 돌려준다.
    pub fn run(&mut self, pool: &mut Pool, mel: &[f32], stop: &AtomicBool, out: &mut Vec<f32>) -> bool {
        let c = &self.config;
        let (width, count) = (c.width, frames(mel.len() / c.mels));
        let b = &mut self.buffers;
        grow(&mut b.state, count.next_multiple_of(CHUNK_OUT) * width);
        grow(&mut b.hidden, count * width);
        grow(&mut b.wide, count * (3 * width).max(c.ff_width));
        grow(&mut b.keys, count * width);
        grow(&mut b.values, count * width);
        grow(&mut b.weights, count * count);
        let shapes = shapes(count, width / c.heads);
        grow(&mut b.gemm, shapes.map(gemm_scratch).into_iter().max().unwrap_or(0));
        let layer = &self.layers[0];
        let matrices = [&layer.attention_in.weight, &layer.ff_out.weight, &layer.ff_in.weight, &self.head[1].weight];
        let conv_rows = GROUP * c.mels / 4;
        let scratch = matrices.map(|matrix| matrix.scratch(count)).into_iter().max().unwrap_or(0);
        let conv_scratch = self.convs[0].weight.scratch(conv_rows).max(self.project.scratch(CHUNK_OUT));
        grow(&mut b.scratch, scratch.max(conv_scratch));
        let image = CHUNK / 2 * c.mels / 2 * c.channels;
        b.images.iter_mut().for_each(|buffer| grow(buffer, image));
        grow(&mut b.taps, conv_rows * TAPS * c.channels);
        out.clear();
        out.resize(count * c.out, 0.0);

        let [image, reduced] = &mut b.images;
        let pass = Pass {
            encoder_config: c,
            count,
            state: Shared::new(&mut b.state),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            keys: Shared::new(&mut b.keys),
            values: Shared::new(&mut b.values),
            weights: Shared::new(&mut b.weights),
            gemm: Shared::new(&mut b.gemm),
            scratch: Shared::new(&mut b.scratch),
            taps: Shared::new(&mut b.taps),
        };
        let (images, out) = ([Shared::new(image), Shared::new(reduced)], Shared::new(out));
        let (first, first_bias, convs, project) = (&self.first, &self.first_bias, &self.convs, &self.project);
        let (positions, layers, norm, head) = (&self.positions, &self.layers, &self.norm, &self.head);
        // 모든 스레드가 같은 곳에서 멈추도록 한 스레드가 읽은 값을 함께 쓴다. 한 번 참이 되면 바뀌지 않는다.
        let stopped = AtomicBool::new(false);
        let check = |worker: &Worker| {
            worker.chunks(1, 1).for_each(|_| stopped.store(stop.load(Ordering::Relaxed), Ordering::Relaxed));
            worker.barrier();
            stopped.load(Ordering::Relaxed)
        };
        // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 단계마다 쓰는 범위는 겹치지 않는다.
        pool.run(&|worker| unsafe {
            for (index, mel) in mel.chunks(CHUNK * c.mels).enumerate() {
                pass.first_conv(worker, mel, first, first_bias, images[0]);
                pass.conv(worker, &convs[0], [images[0], images[1]], [CHUNK / 2, CHUNK / 4], c.mels / 4);
                pass.conv(worker, &convs[1], [images[1], images[0]], [CHUNK / 4, CHUNK_OUT], c.mels / 8);
                pass.project(worker, project, images[0], positions, index);
            }
            for layer in layers {
                if check(worker) {
                    return;
                }
                pass.layer(worker, layer);
            }
            pass.normalize(worker, norm);
            pass.dense(worker, &head[0], pass.hidden, pass.wide);
            for frame in worker.chunks(count, 8).flatten() {
                vec::gelu(pass.wide.get_mut(row(frame, width)));
            }
            worker.barrier();
            pass.dense(worker, &head[1], pass.wide, out);
        });
        !stopped.into_inner()
    }

    /// 계산에 쓰는 메모리를 돌려준다.
    pub fn trim(&mut self) {
        self.buffers = Buffers::default();
    }

    /// 다시 놓은 가중치의 바이트 수.
    pub fn weights(&self) -> usize {
        let layers = self.layers.iter().flat_map(|l| [&l.attention_in, &l.attention_out, &l.ff_in, &l.ff_out]);
        layers.chain(&self.convs).chain(&self.head).map(|dense| size(&dense.weight)).sum::<usize>()
            + size(&self.project)
    }
}

/// encoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
///
/// 이 형식의 unsafe 함수는 모든 스레드가 같은 순서로 부르고, 배열을 쓰는 다른 코드가 없어야 한다.
struct Pass<'a> {
    encoder_config: &'a EncoderConfig,
    count: usize,
    state: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    keys: Shared<'a, f32>,
    values: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    gemm: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
    taps: Shared<'a, f32>,
}

impl Pass<'_> {
    /// mel 한 조각에 첫 convolution을 한다. 모자라는 프레임은 0으로 본다.
    ///
    /// # Safety
    /// 형식의 설명과 같다.
    unsafe fn first_conv(&self, worker: &Worker, mel: &[f32], weights: &[f32], bias: &[f32], out: Shared<f32>) {
        let (mels, channels) = (self.encoder_config.mels, bias.len());
        let bands = mels / 2;
        for time in worker.chunks(CHUNK / 2, 1).flatten() {
            // SAFETY: 시간마다 쓰는 범위가 겹치지 않는다.
            let out = unsafe { out.get_mut(row(time, bands * channels)) };
            for (band, out) in out.chunks_exact_mut(channels).enumerate() {
                out.copy_from_slice(bias);
                for (tap, place) in places(time, band, mel.len() / mels, mels).enumerate() {
                    if let Some((time, band)) = place {
                        vec::axpy(mel[time * mels + band], &weights[row(tap, channels)], out);
                    }
                }
                vec::gelu(out);
            }
        }
        worker.barrier();
    }

    /// 입력 channel을 모두 섞는 convolution. 출력의 주파수는 `bands`개다.
    ///
    /// # Safety
    /// 형식의 설명과 같다.
    unsafe fn conv(
        &self,
        worker: &Worker,
        conv: &Dense,
        [input, out]: [Shared<f32>; 2],
        [input_times, times]: [usize; 2],
        bands: usize,
    ) {
        let channels = conv.bias.len();
        for start in (0..times).step_by(GROUP) {
            let count = GROUP.min(times - start) * bands;
            // SAFETY: 부르는 쪽이 지킨다. 자리마다 쓰는 범위는 겹치지 않는다.
            unsafe {
                for at in worker.chunks(count, 8).flatten() {
                    let taps = self.taps.get_mut(row(at, TAPS * channels));
                    let places = places(start + at / bands, at % bands, input_times, 2 * bands);
                    for (to, place) in taps.chunks_exact_mut(channels).zip(places) {
                        match place {
                            Some((time, band)) => to.copy_from_slice(input.get(row(time * 2 * bands + band, channels))),
                            None => to.fill(0.0),
                        }
                    }
                }
                worker.barrier();
                let out = out.part(start * bands * channels..(start * bands + count) * channels);
                conv.weight.mul(worker, self.taps, count, out, self.scratch);
                for at in worker.chunks(count, 16).flatten() {
                    let row = out.get_mut(row(at, channels));
                    vec::add(&conv.bias, row);
                    vec::gelu(row);
                }
                worker.barrier();
            }
        }
    }

    /// 줄인 조각을 encoder의 크기로 바꾸고 위치를 더해 `state`의 `index`번째 조각에 쓴다.
    ///
    /// # Safety
    /// 형식의 설명과 같다.
    unsafe fn project(&self, worker: &Worker, project: &Matrix, image: Shared<f32>, positions: &[f32], index: usize) {
        let c = self.encoder_config;
        let (bands, width) = (c.mels / 8, c.width);
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            for time in worker.chunks(CHUNK_OUT, 1).flatten() {
                let from = image.get(row(time, bands * c.channels));
                let to = self.taps.get_mut(row(time, bands * c.channels));
                // channel마다 주파수를 이어 놓는다.
                for (channel, to) in to.chunks_exact_mut(bands).enumerate() {
                    to.iter_mut().zip(from[channel..].iter().step_by(c.channels)).for_each(|(to, from)| *to = *from);
                }
            }
            worker.barrier();
            let state = self.state.part(row(index, CHUNK_OUT * width));
            project.mul(worker, self.taps, CHUNK_OUT, state, self.scratch);
            for time in worker.chunks(CHUNK_OUT, 1).flatten() {
                vec::add(&positions[row(time, width)], state.get_mut(row(time, width)));
            }
            worker.barrier();
        }
    }

    /// # Safety
    /// 형식의 설명과 같다.
    unsafe fn layer(&self, worker: &Worker, layer: &Layer) {
        let c = self.encoder_config;
        let (width, count, head_width) = (c.width, self.count, c.width / c.heads);
        let each = || worker.chunks(count, 8).flatten();
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            self.normalize(worker, &layer.attention_norm);
            self.dense(worker, &layer.attention_in, self.hidden, self.wide);
            for frame in each() {
                let values = self.wide.get(row(frame, 3 * width));
                for head in 0..c.heads {
                    let to = row(head * count + frame, head_width);
                    self.keys.get_mut(to.clone()).copy_from_slice(&values[width..][row(head, head_width)]);
                    self.values.get_mut(to).copy_from_slice(&values[2 * width..][row(head, head_width)]);
                }
            }
            worker.barrier();
            let [score, mix] = shapes(count, head_width);
            for head in 0..c.heads {
                let (at, all) = (head * head_width, row(head, count * head_width));
                let queries = Rows { data: self.wide.part(at..count * 3 * width), step: 3 * width };
                let keys = Rhs::Transposed(Rows { data: self.keys.part(all.clone()), step: head_width });
                gemm(worker, score, queries, keys, self.weights, count, self.gemm);
                for frame in each() {
                    vec::softmax(self.weights.get_mut(row(frame, count)), 1.0 / (head_width as f32).sqrt());
                }
                worker.barrier();
                let weights = Rows { data: self.weights.part(0..count * count), step: count };
                let values = Rhs::Plain(Rows { data: self.values.part(all), step: head_width });
                gemm(worker, mix, weights, values, self.hidden.part(at..count * width), width, self.gemm);
            }
            self.dense(worker, &layer.attention_out, self.hidden, self.wide);
            self.accumulate(worker);

            self.normalize(worker, &layer.ff_norm);
            self.dense(worker, &layer.ff_in, self.hidden, self.wide);
            for frame in each() {
                vec::gelu(self.wide.get_mut(row(frame, c.ff_width)));
            }
            worker.barrier();
            self.dense(worker, &layer.ff_out, self.wide, self.hidden);
            for frame in each() {
                vec::add(self.hidden.get(row(frame, width)), self.state.get_mut(row(frame, width)));
            }
            worker.barrier();
        }
    }

    /// `state += wide`
    ///
    /// # Safety
    /// 형식의 설명과 같다.
    unsafe fn accumulate(&self, worker: &Worker) {
        let width = self.encoder_config.width;
        for frame in worker.chunks(self.count, 8).flatten() {
            // SAFETY: 프레임마다 쓰는 범위가 겹치지 않는다.
            unsafe { vec::add(self.wide.get(row(frame, width)), self.state.get_mut(row(frame, width))) };
        }
        worker.barrier();
    }

    /// `hidden`에 정규화한 `state`를 쓴다.
    ///
    /// # Safety
    /// 형식의 설명과 같다.
    unsafe fn normalize(&self, worker: &Worker, norm: &Norm) {
        for frame in worker.chunks(self.count, 8).flatten() {
            let at = row(frame, norm.scale.len());
            // SAFETY: 프레임마다 쓰는 범위가 겹치지 않는다.
            let (from, to) = unsafe { (self.state.get(at.clone()), self.hidden.get_mut(at)) };
            vec::layer_norm(from, &norm.scale, &norm.shift, EPS, to);
        }
        worker.barrier();
    }

    /// 프레임마다 행렬을 곱하고 bias를 더한다.
    ///
    /// # Safety
    /// 형식의 설명과 같다.
    unsafe fn dense(&self, worker: &Worker, dense: &Dense, input: Shared<f32>, out: Shared<f32>) {
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            dense.weight.mul(worker, input, self.count, out, self.scratch);
            for frame in worker.chunks(self.count, 8).flatten() {
                vec::add(&dense.bias, out.get_mut(row(frame, dense.bias.len())));
            }
        }
        worker.barrier();
    }
}

fn row(index: usize, width: usize) -> Range<usize> {
    index * width..(index + 1) * width
}

/// head 하나의 attention에서 하는 두 행렬곱의 크기.
fn shapes(count: usize, head_width: usize) -> [Shape; 2] {
    [Shape { m: count, n: count, depth: head_width }, Shape { m: count, n: head_width, depth: count }]
}

/// 여기서는 시간이 먼저인 3x3의 자리 번호를, 주파수가 먼저인 파일의 자리 번호로 바꾼다.
fn file_place(tap: usize) -> usize {
    tap % 3 * 3 + tap / 3
}

/// 간격이 2인 3x3 convolution의 한 출력이 읽는 입력(시간, 주파수). 시간이 먼저이고, 범위 밖은 `None`이다.
fn places(time: usize, band: usize, times: usize, bands: usize) -> impl Iterator<Item = Option<(usize, usize)>> {
    let near = |at: usize, len: usize| [0, 1, 2].map(|tap| (2 * at + tap).checked_sub(1).filter(|&from| from < len));
    let bands = near(band, bands);
    near(time, times).into_iter().flat_map(move |time| bands.map(|band| time.zip(band)))
}

/// 앞 절반은 sin, 뒤 절반은 cos인 위치 표.
fn positions(width: usize) -> Vec<f32> {
    let half = width / 2;
    let step = 10_000f64.ln() / (half - 1) as f64;
    let angle = move |time: usize, at: usize| time as f64 * (-step * at as f64).exp();
    let row = |time: usize| {
        let sin = (0..half).map(move |at| angle(time, at).sin() as f32);
        sin.chain((0..half).map(move |at| angle(time, at).cos() as f32))
    };
    (0..CHUNK_OUT).flat_map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_counts() {
        assert_eq!(CHUNK_OUT, 13);
        assert_eq!([1, 8, 9, 100, 101, 250].map(frames), [1, 1, 2, 13, 14, 33]);
    }

    #[test]
    fn a_convolution_reads_its_neighbours() {
        let corner: Vec<_> = places(0, 0, 4, 6).collect();
        assert_eq!(corner[..5], [None, None, None, None, Some((0, 0))]);
        let inside: Vec<_> = places(1, 2, 4, 6).flatten().collect();
        assert_eq!((inside.len(), inside[0], inside[1], inside[8]), (9, (1, 3), (1, 4), (3, 5)));
    }
}
