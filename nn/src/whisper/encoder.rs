//! 30초의 mel을 읽어 decoder가 쓸 값을 내는 encoder.

use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    config::{Config, Size},
    decoder::{Linear, Norm},
};
use crate::{
    Result,
    decoder::grow,
    gguf::Gguf,
    kernels::{Pool, Rhs, Rows, Shape, Shared, Worker, gemm, gemm_scratch, vec},
};

struct Layer {
    attention_norm: Norm,
    /// query, key, value를 이어 붙인 행렬.
    attention_in: Linear,
    attention_out: Linear,
    ff_norm: Norm,
    ff_in: Linear,
    ff_out: Linear,
}

/// 시간 방향으로 프레임 세 개를 읽는 convolution.
struct Conv {
    inputs: usize,
    stride: usize,
    /// `[출력][입력][프레임 3]`
    weight: Vec<f32>,
    bias: Vec<f32>,
}

const KERNEL: usize = 3;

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
    /// convolution이 읽는 순서로 놓은 입력. `[프레임][입력][프레임 3]`
    taps: Vec<f32>,
    /// 첫 convolution의 출력.
    image: Vec<f32>,
}

pub struct Encoder {
    size: Size,
    mels: usize,
    frames: usize,
    convs: [Conv; 2],
    /// `[프레임][width]`
    places: Vec<f32>,
    layers: Vec<Layer>,
    norm: Norm,
    buffers: Buffers,
}

impl Encoder {
    pub fn load(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Self> {
        let size = config.encoder;
        let width = size.width;
        let conv = |index: usize, inputs: usize, stride: usize| -> Result<Conv> {
            let name = |part: &str| format!("enc.conv.{index}.{part}");
            Ok(Conv {
                inputs,
                stride,
                weight: gguf.floats(&name("weight"), &[KERNEL, inputs, width])?.to_vec(),
                bias: gguf.floats(&name("bias"), &[width])?.to_vec(),
            })
        };
        let convs = [conv(0, config.mels, 1)?, conv(1, width, 2)?];
        let layers = (0..size.layers).map(|index| {
            let name = |part: &str| format!("enc.blocks.{index}.{part}");
            let mut linear = |cols: usize, parts: &[(&str, usize, bool)]| {
                let parts: Vec<_> = parts.iter().map(|&(part, rows, bias)| (name(part), rows, bias)).collect();
                Linear::load(gguf, pool, cols, &parts)
            };
            Ok(Layer {
                attention_norm: Norm::load(gguf, &name("norm_attn"), width)?,
                attention_in: linear(
                    width,
                    &[("attn.q", width, true), ("attn.k", width, false), ("attn.v", width, true)],
                )?,
                attention_out: linear(width, &[("attn.out", width, true)])?,
                ff_norm: Norm::load(gguf, &name("norm_ffn"), width)?,
                ff_in: linear(width, &[("ffn.fc1", size.ff_width, true)])?,
                ff_out: linear(size.ff_width, &[("ffn.fc2", width, true)])?,
            })
        });
        Ok(Self {
            layers: layers.collect::<Result<_>>()?,
            places: gguf.floats("enc.pos_emb.weight", &[width, config.frames])?.to_vec(),
            norm: Norm::load(gguf, "enc.final_norm", width)?,
            buffers: Buffers::default(),
            mels: config.mels,
            frames: config.frames,
            convs,
            size,
        })
    }

    /// 30초의 mel(`[프레임][mel]`)을 계산한 `[프레임][width]`. `stop`이 켜지면 `None`.
    pub fn run(&mut self, pool: &mut Pool, mel: &[f32], stop: &AtomicBool) -> Option<&mut [f32]> {
        let Size { width, head_width, ff_width, .. } = self.size;
        let count = self.frames;
        assert_eq!(mel.len(), 2 * count * self.mels);
        let shapes = self.conv_shapes();
        let b = &mut self.buffers;
        for buffer in [&mut b.state, &mut b.hidden, &mut b.inner, &mut b.keys, &mut b.values] {
            grow(buffer, count * width);
        }
        grow(&mut b.wide, count * ff_width.max(3 * width));
        grow(&mut b.weights, count * count);
        grow(&mut b.image, 2 * count * width);
        grow(&mut b.taps, shapes.iter().map(|shape| shape.m * shape.depth).max().unwrap_or(0));
        let gemms = attention(count, head_width).into_iter().chain(shapes);
        grow(&mut b.gemm, gemms.map(gemm_scratch).max().unwrap_or(0));
        let matrices = self.layers.iter().flat_map(|layer| [&layer.attention_in, &layer.ff_out]);
        grow(&mut b.scratch, matrices.map(|linear| linear.weight.scratch(count)).max().unwrap_or(0));

        let pass = Pass {
            size: self.size,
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
            taps: Shared::new(&mut b.taps),
        };
        let image = Shared::new(&mut b.image);
        let (convs, places, layers, norm) = (&self.convs, &self.places, &self.layers, &self.norm);
        // 모든 스레드가 같은 곳에서 멈추도록 한 스레드가 읽은 값을 함께 쓴다. 한 번 참이 되면 바뀌지 않는다.
        let stopped = AtomicBool::new(false);
        let check = |worker: &Worker| {
            worker.chunks(1, 1).for_each(|_| stopped.store(stop.load(Ordering::Relaxed), Ordering::Relaxed));
            worker.barrier();
            stopped.load(Ordering::Relaxed)
        };
        // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 프레임마다 쓰는 범위는 겹치지 않는다.
        pool.run(&|worker| unsafe {
            pass.conv(worker, &convs[0], shapes[0], |frame| &mel[row(frame, convs[0].inputs)], image);
            pass.conv(worker, &convs[1], shapes[1], |frame| image.get(row(frame, width)), pass.state);
            for frame in worker.chunks(count, 8).flatten() {
                vec::add(&places[row(frame, width)], pass.state.get_mut(row(frame, width)));
            }
            worker.barrier();
            for layer in layers {
                if check(worker) {
                    return;
                }
                pass.layer(worker, layer);
            }
            pass.normalize(worker, norm);
        });
        (!stopped.into_inner()).then(|| &mut self.buffers.hidden[..count * width])
    }

    /// 계산에 쓰는 메모리를 돌려준다.
    pub fn trim(&mut self) {
        self.buffers = Buffers::default();
    }

    fn conv_shapes(&self) -> [Shape; 2] {
        let mut frames = 2 * self.frames;
        self.convs.each_ref().map(|conv| {
            frames /= conv.stride;
            Shape { m: frames, n: self.size.width, depth: KERNEL * conv.inputs }
        })
    }
}

fn row(index: usize, width: usize) -> Range<usize> {
    index * width..(index + 1) * width
}

/// head 하나의 점수를 구하는 행렬곱과 value를 섞는 행렬곱의 크기.
fn attention(count: usize, head_width: usize) -> [Shape; 2] {
    [Shape { m: count, n: count, depth: head_width }, Shape { m: count, n: head_width, depth: count }]
}

/// encoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
struct Pass<'a> {
    size: Size,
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
    taps: Shared<'a, f32>,
}

impl Pass<'_> {
    /// convolution과 GELU를 계산한다. `input`은 입력 프레임 하나를 돌려준다.
    ///
    /// # Safety
    /// 모든 스레드가 같은 순서로 부르고, `self`의 배열과 `out`을 쓰는 다른 코드가 없어야 한다.
    unsafe fn conv<'x>(
        &self,
        worker: &Worker,
        conv: &Conv,
        shape: Shape,
        input: impl Fn(usize) -> &'x [f32],
        out: Shared<f32>,
    ) {
        let Shape { m: frames, n: width, depth } = shape;
        let inputs = frames * conv.stride;
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            for frame in worker.chunks(frames, 8).flatten() {
                let to = self.taps.get_mut(row(frame, depth));
                for tap in 0..KERNEL {
                    let to = to[tap..].iter_mut().step_by(KERNEL);
                    // 음성의 앞뒤에는 0이 있는 것으로 본다.
                    match (frame * conv.stride + tap).checked_sub(1).filter(|&from| from < inputs) {
                        Some(from) => to.zip(input(from)).for_each(|(to, from)| *to = *from),
                        None => to.for_each(|to| *to = 0.0),
                    }
                }
            }
            worker.barrier();
            let taps = Rows { data: self.taps.part(0..frames * depth), step: depth };
            let weight = Rhs::Transposed(Rows { data: Shared::read_only(&conv.weight), step: depth });
            gemm(worker, shape, taps, weight, out, width, self.gemm);
            for frame in worker.chunks(frames, 8).flatten() {
                let values = out.get_mut(row(frame, width));
                vec::add(&conv.bias, values);
                vec::gelu(values);
            }
            worker.barrier();
        }
    }

    /// # Safety
    /// 모든 스레드가 같은 순서로 부르고, `self`의 배열을 쓰는 다른 코드가 없어야 한다.
    unsafe fn layer(&self, worker: &Worker, layer: &Layer) {
        let Size { width, heads, head_width: hd, ff_width, .. } = self.size;
        let count = self.count;
        let each = || worker.chunks(count, 4).flatten();
        // SAFETY: 부르는 쪽이 지킨다. 프레임이나 (프레임, head)마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            self.normalize(worker, &layer.attention_norm);
            layer.attention_in.weight.mul(worker, self.hidden, count, self.wide, self.scratch);
            for frame in each() {
                let values = self.wide.get_mut(row(frame, 3 * width));
                vec::add(&layer.attention_in.bias, values);
                let (keys, values) = values[width..].split_at(width);
                for head in 0..heads {
                    let to = row(head * count + frame, hd);
                    self.keys.get_mut(to.clone()).copy_from_slice(&keys[row(head, hd)]);
                    self.values.get_mut(to).copy_from_slice(&values[row(head, hd)]);
                }
            }
            worker.barrier();
            let [score, mix] = attention(count, hd);
            for head in 0..heads {
                let all = row(head, count * hd);
                let queries = Rows { data: self.wide.part(head * hd..count * 3 * width), step: 3 * width };
                let keys = Rhs::Transposed(Rows { data: self.keys.part(all.clone()), step: hd });
                gemm(worker, score, queries, keys, self.weights, count, self.gemm);
                for frame in each() {
                    vec::softmax(self.weights.get_mut(row(frame, count)), 1.0 / (hd as f32).sqrt());
                }
                worker.barrier();
                let weights = Rows { data: self.weights.part(0..count * count), step: count };
                let values = Rhs::Plain(Rows { data: self.values.part(all), step: hd });
                gemm(worker, mix, weights, values, self.inner.part(head * hd..count * width), width, self.gemm);
            }
            layer.attention_out.weight.mul(worker, self.inner, count, self.hidden, self.scratch);
            self.accumulate(worker, &layer.attention_out.bias);

            self.normalize(worker, &layer.ff_norm);
            layer.ff_in.weight.mul(worker, self.hidden, count, self.wide, self.scratch);
            for frame in each() {
                let values = self.wide.get_mut(row(frame, ff_width));
                vec::add(&layer.ff_in.bias, values);
                vec::gelu(values);
            }
            worker.barrier();
            layer.ff_out.weight.mul(worker, self.wide, count, self.hidden, self.scratch);
            self.accumulate(worker, &layer.ff_out.bias);
        }
    }

    /// `hidden`에 정규화한 `state`를 쓴다.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn normalize(&self, worker: &Worker, norm: &Norm) {
        for frame in worker.chunks(self.count, 8).flatten() {
            let at = row(frame, self.size.width);
            // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
            unsafe { norm.apply(self.state.get(at.clone()), self.hidden.get_mut(at)) };
        }
        worker.barrier();
    }

    /// `state += hidden + bias`
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn accumulate(&self, worker: &Worker, bias: &[f32]) {
        for frame in worker.chunks(self.count, 8).flatten() {
            let at = row(frame, self.size.width);
            // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
            let (state, hidden) = unsafe { (self.state.get_mut(at.clone()), self.hidden.get(at)) };
            vec::add(hidden, state);
            vec::add(bias, state);
        }
        worker.barrier();
    }
}
