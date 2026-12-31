//! mel을 읽어 decoder와 head가 쓸 값을 내는 encoder(FastConformer).
//!
//! 원래 구현은 mel 끝에 붙는 빈 프레임까지 계산하고 mask로 지운다. 여기서는 음성이 있는 프레임만 계산하며, 결과는 같다.

use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

use super::config::{Config, EncoderConfig, SUBSAMPLING, encoder_frames};
use crate::{
    Result,
    attention::{Rope, turn},
    decoder::{grow, size},
    gguf::Gguf,
    kernels::{Matrix, Pool, Rhs, Rows, Shape, Shared, Worker, depthwise_conv1d, gemm, gemm_scratch, vec},
};

/// 한 번에 처리하는 subsampling의 출력 프레임 수. 중간값이 캐시에 들어갈 만큼만 처리한다.
const CHUNK: usize = 16;

struct FeedForward {
    norm: Vec<f32>,
    /// gate와 up을 이어 붙인 행렬과 bias.
    input: Matrix,
    input_bias: Vec<f32>,
    output: Matrix,
    output_bias: Vec<f32>,
}

struct Layer {
    before: FeedForward,
    attention_norm: Vec<f32>,
    /// query, key, value를 이어 붙인 행렬.
    attention_in: Matrix,
    query_norm: Vec<f32>,
    key_norm: Vec<f32>,
    attention_out: Matrix,
    attention_bias: Vec<f32>,
    conv_norm: Vec<f32>,
    conv_in: Matrix,
    conv_in_bias: Vec<f32>,
    /// 시간 방향 convolution의 가중치. `[kernel][width]`
    taps: Vec<f32>,
    /// 시간 방향 convolution의 bias와 batch normalization을 합친 덧셈.
    taps_bias: Vec<f32>,
    conv_out: Matrix,
    conv_out_bias: Vec<f32>,
    after: FeedForward,
}

/// 시간과 주파수를 여덟 배로 줄이는 convolution. 값은 `[시간][주파수][channel]`로 놓는다.
struct Subsampling {
    /// `[시간 3 x 주파수 3][channel]`
    first: Vec<f32>,
    first_bias: Vec<f32>,
    stages: [Stage; 2],
    out: Matrix,
    out_bias: Vec<f32>,
}

struct Stage {
    /// `[시간 3 x 주파수 3][channel]`
    depth: Vec<f32>,
    depth_bias: Vec<f32>,
    point: Matrix,
    point_bias: Vec<f32>,
}

#[derive(Default)]
struct Buffers {
    state: Vec<f32>,
    hidden: Vec<f32>,
    wide: Vec<f32>,
    inner: Vec<f32>,
    /// `[head][프레임][head_width]`
    keys: Vec<f32>,
    values: Vec<f32>,
    /// head 하나의 attention 비율. `[프레임][프레임]`
    weights: Vec<f32>,
    gemm: Vec<f32>,
    scratch: Vec<u8>,
    images: [Vec<f32>; 4],
    out: Vec<f32>,
    taken: [Vec<f32>; 2],
}

pub struct Encoder {
    config: EncoderConfig,
    subsampling: Subsampling,
    layers: Vec<Layer>,
    norm: Vec<f32>,
    /// decoder의 크기로 바꾸는 행렬.
    out: Matrix,
    /// 출력을 남길 층. CTC head와 단어 경계 head가 읽는다.
    taken: [usize; 2],
    rope: Vec<(f32, f32)>,
    buffers: Buffers,
}

/// encoder의 결과.
pub struct Encoded<'a> {
    /// `[프레임][decoder width]`
    pub out: &'a mut [f32],
    /// CTC head가 읽는 중간 출력. `[프레임][encoder width]`
    pub ctc: &'a mut [f32],
    /// 단어 경계 head가 읽는 중간 출력. `[프레임][encoder width]`
    pub boundary: &'a mut [f32],
}

impl Encoder {
    /// `taken`은 CTC head와 단어 경계 head가 읽는 층의 번호다.
    pub fn load(gguf: &Gguf, config: &Config, taken: [usize; 2], pool: &mut Pool) -> Result<Self> {
        let c = config.encoder.clone();
        let width = c.width;
        let floats = |name: &str, len: usize| Ok::<_, crate::Error>(gguf.floats(name, &[len])?.to_vec());
        let channels = c.sub_channels;
        let kernel = |name: &str| kernel_of(gguf, name, channels);
        let conv = |index: usize, part: &str| format!("enc.pre_encode.conv.{index}.{part}");
        let mut stage = |index: usize| -> Result<Stage> {
            let source = gguf.source(&conv(index + 1, "weight"), &[1, 1, channels, channels])?;
            Ok(Stage {
                depth: kernel(&conv(index, "weight"))?,
                depth_bias: floats(&conv(index, "bias"), channels)?,
                point: gguf.pack(pool, conv(index + 1, "weight"), channels, &[(channels, source)])?,
                point_bias: floats(&conv(index + 1, "bias"), channels)?,
            })
        };
        let stages = [stage(2)?, stage(5)?];
        let mut pack = |cols: usize, parts: &[(usize, String)]| gguf.matrix(pool, cols, parts);
        let subsampling = Subsampling {
            first: kernel(&conv(0, "weight"))?,
            first_bias: floats(&conv(0, "bias"), channels)?,
            stages,
            out: pack(channels * c.mels / SUBSAMPLING, &[(width, "enc.pre_encode.out.weight".to_owned())])?,
            out_bias: floats("enc.pre_encode.out.bias", width)?,
        };

        let mut layers = Vec::new();
        for index in 0..c.layers {
            let name = |part: &str| format!("enc.blocks.{index}.{part}");
            let mut feed_forward = |part: &str| -> Result<FeedForward> {
                let ff = |rest: &str| name(&format!("ff{part}.{rest}"));
                let mut input_bias = floats(&ff("gate_proj.bias"), c.ff_width)?;
                input_bias.extend(floats(&ff("up_proj.bias"), c.ff_width)?);
                Ok(FeedForward {
                    norm: floats(&name(&format!("norm_ff{part}.weight")), width)?,
                    input: pack(width, &[(c.ff_width, ff("gate_proj.weight")), (c.ff_width, ff("up_proj.weight"))])?,
                    input_bias,
                    output: pack(c.ff_width, &[(width, ff("down_proj.weight"))])?,
                    output_bias: floats(&ff("down_proj.bias"), width)?,
                })
            };
            let (before, after) = (feed_forward("1")?, feed_forward("2")?);

            let (taps, taps_bias) = taps_of(gguf, &c, index)?;
            layers.push(Layer {
                before,
                after,
                attention_norm: floats(&name("norm_attn.weight"), width)?,
                attention_in: pack(
                    width,
                    &["q", "k", "v"].map(|part| (width, name(&format!("attn.linear_{part}.weight")))),
                )?,
                query_norm: floats(&name("attn.q_norm.weight"), c.head_width)?,
                key_norm: floats(&name("attn.k_norm.weight"), c.head_width)?,
                attention_out: pack(width, &[(width, name("attn.linear_out.weight"))])?,
                attention_bias: floats(&name("attn.linear_out.bias"), width)?,
                conv_norm: floats(&name("norm_conv.weight"), width)?,
                conv_in: pack(width, &[(2 * width, name("conv.pointwise1.weight"))])?,
                conv_in_bias: floats(&name("conv.pointwise1.bias"), 2 * width)?,
                taps,
                taps_bias,
                conv_out: pack(width, &[(width, name("conv.pointwise2.weight"))])?,
                conv_out_bias: floats(&name("conv.pointwise2.bias"), width)?,
            });
        }
        Ok(Self {
            subsampling,
            layers,
            norm: floats("enc.final_norm.weight", width)?,
            out: pack(width, &[(config.decoder.width, "enc_dec_proj.weight".to_owned())])?,
            taken,
            rope: Vec::new(),
            buffers: Buffers::default(),
            config: c,
        })
    }

    /// mel(`[프레임][mel]`)을 계산한다. `stop`이 켜지면 층 사이에서 멈추고 `None`을 돌려준다.
    pub fn run(&mut self, pool: &mut Pool, mel: &[f32], stop: &AtomicBool) -> Option<Encoded<'_>> {
        let c = &self.config;
        let frames = mel.len() / c.mels;
        let (width, count) = (c.width, encoder_frames(frames));
        assert!(count > 0);
        if self.rope.len() < count * c.head_width / 2 {
            self.rope = Rope::new(c.rope_theta, c.head_width).turns(count.next_multiple_of(128));
        }
        let b = &mut self.buffers;
        grow(&mut b.state, count * width);
        grow(&mut b.hidden, count * width);
        grow(&mut b.wide, count * (2 * c.ff_width).max(3 * width));
        grow(&mut b.inner, count * c.ff_width.max(width));
        grow(&mut b.keys, count * width);
        grow(&mut b.values, count * width);
        grow(&mut b.weights, count * count);
        grow(&mut b.gemm, self::shapes(count, c.head_width).map(gemm_scratch).into_iter().max().unwrap_or(0));
        grow(&mut b.out, count * self.out.rows());
        b.taken.iter_mut().for_each(|taken| grow(taken, count * width));
        let layer = &self.layers[0];
        let scratch =
            [&layer.attention_in, &layer.before.input, &layer.before.output].map(|matrix| matrix.scratch(count));
        let sub = &self.subsampling;
        let sub_scratch = sub.stages[0].point.scratch((2 * CHUNK + 1) * c.mels / 4).max(sub.out.scratch(CHUNK));
        grow(&mut b.scratch, scratch.into_iter().max().unwrap_or(0).max(sub_scratch));
        // 첫 convolution의 출력, 단계마다의 출력, 이어 붙인 출력.
        let row = c.sub_channels * c.mels;
        for (image, len) in b.images.iter_mut().zip([
            (4 * CHUNK + 3) * row / 2,
            (2 * CHUNK + 1) * row / 4,
            (2 * CHUNK + 1) * row / 4,
            CHUNK * row / 8,
        ]) {
            grow(image, len);
        }

        let [first, depth, point, flat] = &mut b.images;
        let [taken_ctc, taken_boundary] = &mut b.taken;
        let pass = Pass {
            config: c,
            rope: &self.rope,
            count,
            state: Shared::new(&mut b.state),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            inner: Shared::new(&mut b.inner),
            keys: Shared::new(&mut b.keys),
            values: Shared::new(&mut b.values),
            weights: Shared::new(&mut b.weights),
            gemm: Shared::new(&mut b.gemm),
            scratch: Shared::new(&mut b.scratch),
        };
        let images = [first, depth, point, flat].map(|image| Shared::new(image));
        let taken = [Shared::new(taken_ctc), Shared::new(taken_boundary)];
        let out = Shared::new(&mut b.out);
        let (layers, norm, last) = (&self.layers, &self.norm, &self.out);
        // 모든 스레드가 같은 곳에서 멈추도록 한 스레드가 읽은 값을 함께 쓴다. 한 번 참이 되면 바뀌지 않는다.
        let stopped = AtomicBool::new(false);
        let check = |worker: &Worker| {
            worker.chunks(1, 1).for_each(|_| stopped.store(stop.load(Ordering::Relaxed), Ordering::Relaxed));
            worker.barrier();
            stopped.load(Ordering::Relaxed)
        };
        // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 프레임마다 쓰는 범위는 겹치지 않는다.
        pool.run(&|worker| unsafe {
            pass.subsample(worker, sub, mel, images);
            for (index, layer) in layers.iter().enumerate() {
                if check(worker) {
                    return;
                }
                pass.layer(worker, layer);
                for (_, taken) in self.taken.iter().zip(taken).filter(|(at, _)| **at == index) {
                    for range in worker.chunks(count * width, 16 * width) {
                        taken.get_mut(range.clone()).copy_from_slice(pass.state.get(range));
                    }
                    worker.barrier();
                }
            }
            pass.normalize(worker, norm);
            last.mul(worker, pass.hidden, count, out, pass.scratch);
        });
        if stopped.into_inner() {
            return None;
        }
        let [ctc, boundary] = &mut self.buffers.taken;
        Some(Encoded {
            out: &mut self.buffers.out[..count * self.out.rows()],
            ctc: &mut ctc[..count * width],
            boundary: &mut boundary[..count * width],
        })
    }
}

impl Encoder {
    /// 계산에 쓰는 메모리를 돌려준다.
    pub fn trim(&mut self) {
        self.buffers = Buffers::default();
    }

    /// 다시 놓은 가중치의 바이트 수.
    pub fn weights(&self) -> usize {
        let feed_forward = |layer: &FeedForward| size(&layer.input) + size(&layer.output);
        let layer = |layer: &Layer| {
            let own = [&layer.attention_in, &layer.attention_out, &layer.conv_in, &layer.conv_out].map(size);
            own.iter().sum::<usize>() + feed_forward(&layer.before) + feed_forward(&layer.after)
        };
        let stages = self.subsampling.stages.iter().map(|stage| size(&stage.point)).sum::<usize>();
        self.layers.iter().map(layer).sum::<usize>() + stages + size(&self.subsampling.out) + size(&self.out)
    }
}

/// 3x3 convolution의 가중치를 `[3 x 3][channel]`로 읽는다. 파일에는 channel마다 3x3이 이어져 있다.
pub(super) fn kernel_of(gguf: &Gguf, name: &str, channels: usize) -> Result<Vec<f32>> {
    let weights = gguf.floats(name, &[3, 3, 1, channels])?;
    Ok((0..9).flat_map(|tap| weights[tap..].iter().step_by(9).copied()).collect())
}

/// 층 `index`의 시간 방향 convolution의 가중치 `[kernel][width]`와 덧셈.
///
/// 추론할 때의 batch normalization은 채널마다 곱셈과 덧셈 하나다. 곱셈은 convolution의 가중치에, 덧셈은 bias에 합친다.
pub(super) fn taps_of(gguf: &Gguf, c: &EncoderConfig, index: usize) -> Result<(Vec<f32>, Vec<f32>)> {
    let name = |part: &str| format!("enc.blocks.{index}.conv.{part}");
    let norm = |part: &str| gguf.floats(&name(&format!("bn.{part}")), &[c.width]);
    let (scale, shift, mean, variance) = (norm("weight")?, norm("bias")?, norm("running_mean")?, norm("running_var")?);
    let scale: Vec<f32> =
        scale.iter().zip(variance).map(|(scale, variance)| scale / (variance + c.conv_eps).sqrt()).collect();
    let depth = gguf.floats(&name("depthwise.weight"), &[c.conv_kernel, 1, c.width])?;
    let bias = gguf.floats(&name("depthwise.bias"), &[c.width])?;
    let taps = (0..c.conv_kernel)
        .flat_map(|tap| depth[tap..].iter().step_by(c.conv_kernel).zip(&scale).map(|(weight, scale)| weight * scale));
    let shift = (0..c.width).map(|at| (bias[at] - mean[at]) * scale[at] + shift[at]);
    Ok((taps.collect(), shift.collect()))
}

/// encoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
struct Pass<'a> {
    config: &'a EncoderConfig,
    rope: &'a [(f32, f32)],
    /// 프레임 수.
    count: usize,
    state: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    inner: Shared<'a, f32>,
    keys: Shared<'a, f32>,
    values: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    gemm: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
}

/// head 하나의 attention에서 하는 두 행렬곱의 크기.
fn shapes(count: usize, head_width: usize) -> [Shape; 2] {
    [Shape { m: count, n: count, depth: head_width }, Shape { m: count, n: head_width, depth: count }]
}

/// 간격이 2인 convolution의 출력 `at`번째가 읽는 입력 세 개. 범위 밖은 `None`이다.
fn taps(at: usize, len: usize) -> [Option<usize>; 3] {
    [0, 1, 2].map(|tap| (2 * at + tap).checked_sub(1).filter(|&from| from < len))
}

/// 이 모듈의 unsafe 함수는 모든 스레드가 같은 순서로 부르고, `Pass`의 배열을 쓰는 다른 코드가 없어야 한다.
impl Pass<'_> {
    fn row(&self, frame: usize, width: usize) -> Range<usize> {
        frame * width..(frame + 1) * width
    }

    /// # Safety
    /// 위와 같다. `images`도 이 함수에서만 쓴다.
    unsafe fn subsample(&self, worker: &Worker, sub: &Subsampling, mel: &[f32], images: [Shared<f32>; 4]) {
        let c = self.config;
        let (channels, frames) = (c.sub_channels, mel.len() / c.mels);
        let [first, depth, point, flat] = images;
        let bands = [c.mels / 2, c.mels / 4, c.mels / 8];
        // 단계마다 음성이 있는 프레임의 수.
        let valid = [frames.div_ceil(2), frames.div_ceil(4), self.count];
        for start in (0..self.count).step_by(CHUNK) {
            let end = (start + CHUNK).min(self.count);
            // 마지막 convolution이 읽는 앞뒤 한 프레임까지 앞 단계를 계산한다.
            let middle = (2 * start).saturating_sub(1)..(2 * end).min(valid[1]);
            let early = (2 * middle.start).saturating_sub(1)..(2 * middle.end).min(valid[0]);
            // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
            unsafe {
                let width = bands[0] * channels;
                for frame in worker.chunks(early.len(), 1).map(|range| range.start) {
                    let rows = taps(early.start + frame, frames);
                    let out = first.get_mut(self.row(frame, width));
                    for (band, out) in out.chunks_exact_mut(channels).enumerate() {
                        out.copy_from_slice(&sub.first_bias);
                        for (tap, (row, column)) in
                            rows.iter().flat_map(|row| taps(band, c.mels).map(|column| (*row, column))).enumerate()
                        {
                            if let (Some(row), Some(column)) = (row, column) {
                                vec::axpy(mel[row * c.mels + column], &sub.first[tap * channels..][..channels], out);
                            }
                        }
                        vec::silu(out);
                    }
                }
                worker.barrier();
                self.stage(worker, &sub.stages[0], [first, depth, point], [&early, &middle], [bands[0], bands[1]]);
                self.stage(
                    worker,
                    &sub.stages[1],
                    [point, depth, first],
                    [&middle, &(start..end)],
                    [bands[1], bands[2]],
                );

                // 다음 행렬은 channel마다 주파수가 이어진 입력을 받는다.
                let width = channels * bands[2];
                for frame in worker.chunks(end - start, 1).map(|range| range.start) {
                    let from = first.get(self.row(frame, width));
                    let to = flat.get_mut(self.row(frame, width));
                    for (channel, to) in to.chunks_exact_mut(bands[2]).enumerate() {
                        to.iter_mut().zip(from[channel..].iter().step_by(channels)).for_each(|(to, from)| *to = *from);
                    }
                }
                worker.barrier();
                let state = self.state.part(start * c.width..end * c.width);
                sub.out.mul(worker, flat, end - start, state, self.scratch);
                self.add_bias(worker, state, &sub.out_bias);
            }
        }
    }

    /// 채널마다의 3x3 convolution과 채널을 섞는 1x1 convolution. `images`는 입력, 중간값, 출력이다.
    ///
    /// # Safety
    /// [`subsample`](Self::subsample)과 같다.
    unsafe fn stage(
        &self,
        worker: &Worker,
        stage: &Stage,
        [input, depth, out]: [Shared<f32>; 3],
        [from, to]: [&Range<usize>; 2],
        [input_bands, bands]: [usize; 2],
    ) {
        let channels = stage.depth_bias.len();
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            for frame in worker.chunks(to.len(), 1).map(|range| range.start) {
                let rows = taps(to.start + frame, from.end);
                let image = depth.get_mut(self.row(frame, bands * channels));
                for (band, out) in image.chunks_exact_mut(channels).enumerate() {
                    out.copy_from_slice(&stage.depth_bias);
                    let columns = taps(band, input_bands);
                    for (tap, (row, column)) in
                        rows.iter().flat_map(|row| columns.map(|column| (*row, column))).enumerate()
                    {
                        if let (Some(row), Some(column)) = (row, column) {
                            let at = (row - from.start) * input_bands + column;
                            vec::mul_add(
                                input.get(self.row(at, channels)),
                                &stage.depth[tap * channels..][..channels],
                                out,
                            );
                        }
                    }
                }
            }
            worker.barrier();
            let count = to.len() * bands;
            stage.point.mul(worker, depth, count, out, self.scratch);
            for at in worker.chunks(count, 16).flatten() {
                let row = out.get_mut(self.row(at, channels));
                vec::add(&stage.point_bias, row);
                vec::silu(row);
            }
            worker.barrier();
        }
    }

    /// # Safety
    /// 위와 같다.
    unsafe fn layer(&self, worker: &Worker, layer: &Layer) {
        let c = self.config;
        let (width, hd, count) = (c.width, c.head_width, self.count);
        let each = || worker.chunks(count, 4).flatten();
        // SAFETY: 부르는 쪽이 지킨다. 프레임이나 (프레임, head)마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            self.feed_forward(worker, &layer.before);

            // attention
            self.normalize(worker, &layer.attention_norm);
            layer.attention_in.mul(worker, self.hidden, count, self.wide, self.scratch);
            for frame in each() {
                let turns = &self.rope[self.row(frame, hd / 2)];
                let (queries, rest) = self.wide.get(self.row(frame, 3 * width)).split_at(width);
                let (keys, values) = rest.split_at(width);
                let hidden = self.hidden.get_mut(self.row(frame, width));
                for head in 0..c.heads {
                    let from = self.row(head, hd);
                    let query = &mut hidden[from.clone()];
                    vec::rms_norm(&queries[from.clone()], &layer.query_norm, c.eps, query);
                    turn(query, turns);
                    let to = self.row(head * count + frame, hd);
                    let key = self.keys.get_mut(to.clone());
                    vec::rms_norm(&keys[from.clone()], &layer.key_norm, c.eps, key);
                    turn(key, turns);
                    self.values.get_mut(to).copy_from_slice(&values[from]);
                }
            }
            worker.barrier();
            let [score, mix] = shapes(count, hd);
            for head in 0..c.heads {
                let at = head * hd;
                let all = self.row(head, count * hd);
                let queries = Rows { data: self.hidden.part(at..count * width), step: width };
                let keys = Rhs::Transposed(Rows { data: self.keys.part(all.clone()), step: hd });
                gemm(worker, score, queries, keys, self.weights, count, self.gemm);
                for frame in each() {
                    vec::softmax(self.weights.get_mut(self.row(frame, count)), 1.0 / (hd as f32).sqrt());
                }
                worker.barrier();
                let weights = Rows { data: self.weights.part(0..count * count), step: count };
                let values = Rhs::Plain(Rows { data: self.values.part(all), step: hd });
                gemm(worker, mix, weights, values, self.inner.part(at..count * width), width, self.gemm);
            }
            layer.attention_out.mul(worker, self.inner, count, self.hidden, self.scratch);
            self.add_bias(worker, self.hidden, &layer.attention_bias);
            self.accumulate(worker, 1.0);

            // convolution
            self.normalize(worker, &layer.conv_norm);
            layer.conv_in.mul(worker, self.hidden, count, self.wide, self.scratch);
            for frame in each() {
                let row = self.wide.get_mut(self.row(frame, 2 * width));
                vec::add(&layer.conv_in_bias, row);
                let (x, gate) = row.split_at_mut(width);
                vec::glu(x, gate);
                self.inner.get_mut(self.row(frame, width)).copy_from_slice(x);
            }
            worker.barrier();
            let input = self.inner.part(0..count * width);
            depthwise_conv1d(worker, input, &layer.taps, width, c.conv_kernel / 2, self.wide.part(0..count * width));
            for frame in each() {
                let row = self.wide.get_mut(self.row(frame, width));
                vec::add(&layer.taps_bias, row);
                vec::silu(row);
            }
            worker.barrier();
            layer.conv_out.mul(worker, self.wide, count, self.hidden, self.scratch);
            self.add_bias(worker, self.hidden, &layer.conv_out_bias);
            self.accumulate(worker, 1.0);

            self.feed_forward(worker, &layer.after);
        }
    }

    /// # Safety
    /// 위와 같다.
    unsafe fn feed_forward(&self, worker: &Worker, layer: &FeedForward) {
        let width = self.config.ff_width;
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            self.normalize(worker, &layer.norm);
            layer.input.mul(worker, self.hidden, self.count, self.wide, self.scratch);
            for frame in worker.chunks(self.count, 4).flatten() {
                let row = self.wide.get_mut(self.row(frame, 2 * width));
                vec::add(&layer.input_bias, row);
                let (gate, up) = row.split_at_mut(width);
                vec::swiglu(gate, up);
                self.inner.get_mut(self.row(frame, width)).copy_from_slice(gate);
            }
            worker.barrier();
            layer.output.mul(worker, self.inner, self.count, self.hidden, self.scratch);
            self.add_bias(worker, self.hidden, &layer.output_bias);
            self.accumulate(worker, self.config.ff_scale);
        }
    }

    /// `hidden`에 정규화한 `state`를 쓴다.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn normalize(&self, worker: &Worker, norm: &[f32]) {
        for frame in worker.chunks(self.count, 8).flatten() {
            let row = self.row(frame, norm.len());
            // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
            unsafe { vec::rms_norm(self.state.get(row.clone()), norm, self.config.eps, self.hidden.get_mut(row)) };
        }
        worker.barrier();
    }

    /// `state += scale * hidden`
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn accumulate(&self, worker: &Worker, scale: f32) {
        for frame in worker.chunks(self.count, 8).flatten() {
            let row = self.row(frame, self.config.width);
            // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
            unsafe { vec::axpy(scale, self.hidden.get(row.clone()), self.state.get_mut(row)) };
        }
        worker.barrier();
    }

    /// `out`의 행마다 `bias`를 더한다.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn add_bias(&self, worker: &Worker, out: Shared<f32>, bias: &[f32]) {
        for row in worker.chunks(self.count.min(out.len() / bias.len()), 8).flatten() {
            // SAFETY: 부르는 쪽이 지킨다. 행마다 쓰는 범위는 겹치지 않는다.
            unsafe { vec::add(bias, out.get_mut(self.row(row, bias.len()))) };
        }
        worker.barrier();
    }
}
