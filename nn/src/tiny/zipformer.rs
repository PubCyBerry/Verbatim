//! Zipformer encoder. 영어 모델에서 쓴다.
//!
//! 음성 전체를 한 번에 듣는다. 층은 묶음으로 나뉘고, 묶음마다 이웃한 프레임을 `down`개씩 더해 한 행으로 줄였다가 되돌린다. 묶음마다 폭이
//! 달라서 앞 묶음의 출력을 자르거나 0으로 채워 넘긴다.

use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    file::File,
    front::{Front, swoosh, transposed},
    linear::{Linear, Scratch, Shares},
};
use crate::{
    Result,
    audio::fbank::BINS,
    decoder::grow,
    kernels::{Pool, Rhs, Rows, Shape, Shared, Worker, depthwise_conv1d, gemm, gemm_scratch, vec},
};

/// 활성 함수의 상수: 옮기는 값과 빼는 값.
const LEFT: (f32, f32) = (4.0, 0.035);
const RIGHT: (f32, f32) = (1.0, 0.313_261_7);
/// [`swoosh`]와 `tanh`는 이만큼씩 묶어 계산한다.
const LANES: usize = 4;

struct FeedForward {
    input: Linear,
    output: Linear,
}

/// attention의 비율로 값을 섞는 부분. 비율은 층의 처음에 한 번 구해 함께 쓴다.
struct Mix {
    input: Linear,
    output: Linear,
}

struct Convolution {
    input: Linear,
    /// 앞의 프레임만 보는 kernel. `[kernel / 2 + 1][width]`
    causal: Vec<f32>,
    causal_bias: Vec<f32>,
    /// 앞뒤를 함께 보는 kernel. `[kernel][width]`
    centred: Vec<f32>,
    centred_bias: Vec<f32>,
    /// 음성의 처음과 끝에서 `centred`의 출력을 키우는 값. `[처음, 끝][kernel][width]`
    edges: Vec<f32>,
    output: Linear,
}

/// 평균에서 떨어진 정도로 나누는 정규화.
struct BiasNorm {
    bias: Vec<f32>,
    scale: f32,
}

struct Layer {
    /// query, key, 위치를 이어 붙인 행렬.
    scores: Linear,
    /// `[head x 위치][PLACE]`
    places: Vec<f32>,
    forwards: [FeedForward; 3],
    nonlinear: Mix,
    attentions: [Mix; 2],
    convolutions: [Convolution; 2],
    norm: BiasNorm,
    bypass: Vec<f32>,
    bypass_middle: Vec<f32>,
}

struct Stack {
    down: usize,
    width: usize,
    heads: usize,
    query: usize,
    place: usize,
    /// 이웃한 프레임을 더할 때 곱하는 값.
    shares: Vec<f32>,
    /// 줄이기 전의 값과 섞는 비율.
    combine: Vec<f32>,
    layers: Vec<Layer>,
}

#[derive(Default)]
struct Buffers {
    images: [Vec<f32>; 4],
    /// 묶음에 들어가는 값과 나온 값.
    frames: Vec<f32>,
    state: Vec<f32>,
    first: Vec<f32>,
    hidden: Vec<f32>,
    wide: Vec<f32>,
    values: Vec<f32>,
    mixed: Vec<f32>,
    centred: Vec<f32>,
    /// `[head][프레임][프레임]`
    weights: Vec<f32>,
    /// `[head x 위치][거리]`
    places: Vec<f32>,
    out: Vec<f32>,
    scratch: Scratch,
}

pub struct Zipformer {
    front: Front,
    norm: BiasNorm,
    stacks: Vec<Stack>,
    language: Vec<f32>,
    /// 출력 한 행에 더하는 프레임마다 곱하는 값.
    shares: Vec<f32>,
    width: usize,
    /// 상대 위치 하나를 나타내는 값의 수.
    place: usize,
    /// 거리마다의 상대 위치. `[2 x reach - 1][place]`이고 가운데가 거리 0이다.
    table: Vec<f32>,
    buffers: Buffers,
}

fn row(index: usize, width: usize) -> Range<usize> {
    index * width..(index + 1) * width
}

fn softmax(mut x: Vec<f32>) -> Vec<f32> {
    let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    x.iter_mut().for_each(|x| *x = (*x - max).exp());
    let total: f32 = x.iter().sum();
    x.iter_mut().for_each(|x| *x /= total);
    x
}

/// 거리 `-(reach - 1)`부터 `reach - 1`까지의 상대 위치. 멀수록 촘촘하지 않게 눌러 각도로 바꾼다.
fn places(reach: usize, width: usize) -> Vec<f32> {
    let root = (width as f32).sqrt();
    let scale = width as f32 / std::f32::consts::TAU;
    let mut table = vec![0f32; (2 * reach - 1) * width];
    for (index, out) in table.chunks_exact_mut(width).enumerate() {
        let distance = index as f32 - (reach - 1) as f32;
        let pressed = root * ((distance.abs() + root).ln() - root.ln()) * if distance < 0.0 { -1.0 } else { 1.0 };
        let angle = (pressed / scale).atan();
        for (k, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (sin, cos) = (angle * (k + 1) as f32).sin_cos();
            (pair[0], pair[1]) = (cos, sin);
        }
        out[width - 1] = 1.0;
    }
    table
}

impl BiasNorm {
    fn load(file: &File, name: &str, width: usize) -> Result<Self> {
        let scale = file.scalar(&format!("{name}.log_scale"))?.exp();
        Ok(Self { bias: file.floats(&format!("{name}.bias"), width, 1)?, scale })
    }

    fn apply(&self, x: &mut [f32]) {
        let square: f32 = x.iter().zip(&self.bias).map(|(x, bias)| (x - bias) * (x - bias)).sum();
        let scale = self.scale / (square / x.len() as f32).sqrt();
        x.iter_mut().for_each(|x| *x *= scale);
    }
}

/// `x = first + (x - first) * scale`
fn bypass(first: &[f32], x: &mut [f32], scale: &[f32]) {
    x.iter_mut().zip(first).zip(scale).for_each(|((x, first), scale)| *x = first + (*x - first) * scale);
}

impl Mix {
    /// `input`의 출력은 `inner`의 `parts`배다.
    fn load(file: &File, pool: &mut Pool, name: &str, width: usize, inner: usize, parts: usize) -> Result<Self> {
        Ok(Self {
            input: Linear::load(file, pool, &format!("{name}.in_proj"), parts * inner, width, true)?,
            output: Linear::load(file, pool, &format!("{name}.out_proj"), width, inner, true)?,
        })
    }
}

impl Convolution {
    fn load(file: &File, pool: &mut Pool, name: &str, width: usize, kernel: usize) -> Result<Self> {
        let part = |part: &str| format!("{name}.depthwise_conv.{part}");
        let edges = file.floats(&part("chunkwise_conv_scale"), 2, width * kernel)?;
        let taps =
            |part: String, kernel: usize| Ok::<_, crate::Error>(transposed(&file.floats(&part, width, kernel)?, width));
        Ok(Self {
            input: Linear::load(file, pool, &format!("{name}.in_proj"), 2 * width, width, true)?,
            causal: taps(part("causal_conv.weight"), kernel / 2 + 1)?,
            causal_bias: file.floats(&part("causal_conv.bias"), width, 1)?,
            centred: taps(part("chunkwise_conv.weight"), kernel)?,
            centred_bias: file.floats(&part("chunkwise_conv.bias"), width, 1)?,
            edges: edges.chunks_exact(width * kernel).flat_map(|side| transposed(side, width)).collect(),
            output: Linear::load(file, pool, &format!("{name}.out_proj"), width, width, true)?,
        })
    }
}

impl Stack {
    fn load(file: &File, pool: &mut Pool, index: usize, place_width: usize) -> Result<Self> {
        let number = |name: &str| {
            file.number(&format!("{name}.{index}")).and_then(|value| match value {
                0 => Err(format!("{name}.{index} is zero").into()),
                value => Ok(value),
            })
        };
        let (width, count, down) =
            (number("encoder_dim")?, number("num_encoder_layers")?, number("downsampling_factor")?);
        let (heads, query, value) = (number("num_heads")?, number("query_head_dim")?, number("value_head_dim")?);
        let (place, kernel) = (number("pos_head_dim")?, number("cnn_module_kernel")?);
        if !width.is_multiple_of(4 * LANES) || kernel.is_multiple_of(2) {
            return Err(format!("unsupported encoder width {width} or kernel {kernel}").into());
        }
        let base = format!("encoder.encoders.{index}");
        let inner = if down == 1 { base.clone() } else { format!("{base}.encoder") };
        let mut layers = Vec::with_capacity(count);
        for layer in 0..count {
            let name = |part: &str| format!("{inner}.layers.{layer}.{part}");
            let mut forward = |part: &str| -> Result<FeedForward> {
                let name = name(part);
                let hidden = file.rows(&format!("{name}.in_proj.weight"))?;
                if !hidden.is_multiple_of(LANES) {
                    return Err(format!("unsupported width {hidden} of {name}").into());
                }
                Ok(FeedForward {
                    input: Linear::load(file, pool, &format!("{name}.in_proj"), hidden, width, true)?,
                    output: Linear::load(file, pool, &format!("{name}.out_proj"), width, hidden, true)?,
                })
            };
            layers.push(Layer {
                forwards: [forward("feed_forward1")?, forward("feed_forward2")?, forward("feed_forward3")?],
                scores: {
                    let rows = heads * (2 * query + place);
                    Linear::load(file, pool, &name("self_attn_weights.in_proj"), rows, width, true)?
                },
                places: file.floats(&name("self_attn_weights.linear_pos.weight"), heads * place, place_width)?,
                nonlinear: Mix::load(file, pool, &name("nonlin_attention"), width, 3 * width / 4, 3)?,
                attentions: [
                    Mix::load(file, pool, &name("self_attn1"), width, heads * value, 1)?,
                    Mix::load(file, pool, &name("self_attn2"), width, heads * value, 1)?,
                ],
                convolutions: [
                    Convolution::load(file, pool, &name("conv_module1"), width, kernel)?,
                    Convolution::load(file, pool, &name("conv_module2"), width, kernel)?,
                ],
                norm: BiasNorm::load(file, &name("norm"), width)?,
                bypass: file.floats(&name("bypass.bypass_scale"), width, 1)?,
                bypass_middle: file.floats(&name("bypass_mid.bypass_scale"), width, 1)?,
            });
        }
        let (shares, combine) = match down {
            1 => (vec![1.0], Vec::new()),
            _ => (
                softmax(file.floats(&format!("{base}.downsample.bias"), down, 1)?),
                file.floats(&format!("{base}.out_combiner.bypass_scale"), width, 1)?,
            ),
        };
        Ok(Self { down, width, heads, query, place, shares, combine, layers })
    }

    fn linears(&self) -> impl Iterator<Item = &Linear> {
        self.layers.iter().flat_map(|layer| {
            let forwards = layer.forwards.iter().flat_map(|part| [&part.input, &part.output]);
            let mixes = [&layer.nonlinear, &layer.attentions[0], &layer.attentions[1]];
            let mixes = mixes.into_iter().flat_map(|part| [&part.input, &part.output]);
            let convolutions = layer.convolutions.iter().flat_map(|part| [&part.input, &part.output]);
            [&layer.scores].into_iter().chain(forwards).chain(mixes).chain(convolutions)
        })
    }
}

impl Zipformer {
    pub fn load(file: &File, pool: &mut Pool, language: usize) -> Result<Self> {
        let (first, place) = (file.number("encoder_dim.0")?, file.number("pos_dim")?);
        if place == 0 || !place.is_multiple_of(2) {
            return Err("unsupported width of the relative positions".into());
        }
        let stacks = (0..file.number("n_stacks")?)
            .map(|index| Stack::load(file, pool, index, place))
            .collect::<Result<Vec<_>>>()?;
        let shares =
            softmax(file.floats("encoder.downsample_output.bias", file.rows("encoder.downsample_output.bias")?, 1)?);
        let languages = file.floats("lang_embed.weight", file.rows("lang_embed.weight")?, first)?;
        Ok(Self {
            front: Front::load(file, pool, first)?,
            norm: BiasNorm::load(file, "encoder_embed.out_norm", first)?,
            width: stacks.iter().map(|stack| stack.width).max().ok_or("the encoder has no layers")?,
            stacks,
            language: languages.chunks_exact(first).nth(language).ok_or("the language is out of range")?.to_vec(),
            shares,
            place,
            table: Vec::new(),
            buffers: Buffers::default(),
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn trim(&mut self) {
        self.buffers = Buffers::default();
        self.table = Vec::new();
    }

    pub fn size(&self) -> usize {
        self.stacks.iter().flat_map(Stack::linears).map(Linear::size).sum::<usize>() + self.front.out.size()
    }

    pub fn run(&mut self, pool: &mut Pool, mel: &[f32], stop: &AtomicBool) -> Option<&[f32]> {
        let frames = mel.len() / BINS;
        if frames < 7 {
            return Some(&[]);
        }
        let b = &mut self.buffers;
        let (sizes, count) = self.front.fit(frames, &mut b.images);
        if self.table.len() < (2 * count - 1) * self.place {
            self.table = places(count.next_multiple_of(128), self.place);
        }
        let full = self.width;
        // 묶음은 `frames`의 앞쪽 `width`개 열만 읽고 쓴다. 넓은 묶음이 뒤쪽 열에 쓴 값은 좁은 묶음이 지나가도 남아, 끝나면 폭마다 마지막으로
        // 그 열을 쓴 묶음의 값이 모인다.
        grow(&mut b.frames, count * full);
        b.frames[..count * full].fill(0.0);
        grow(&mut b.out, count.div_ceil(self.shares.len()) * full);
        grow(&mut b.state, count * self.language.len());
        b.scratch.fit(&self.front.out, count);
        for stack in &self.stacks {
            let (n, width) = (count.div_ceil(stack.down), stack.width);
            let wide = stack.linears().map(|linear| linear.rows).max().unwrap_or(0).max(width);
            for x in [&mut b.state, &mut b.first, &mut b.hidden, &mut b.centred] {
                grow(x, n * width);
            }
            for x in [&mut b.wide, &mut b.values, &mut b.mixed] {
                grow(x, n * wide);
            }
            grow(&mut b.weights, stack.heads * n * n);
            grow(&mut b.places, stack.heads * stack.place * (2 * n - 1));
            stack.linears().for_each(|linear| b.scratch.fit(linear, n));
            let shapes = [Shape { m: n, n, depth: stack.query }, Shape { m: n, n: width, depth: n }];
            shapes.map(gemm_scratch).into_iter().for_each(|len| grow(&mut b.scratch.floats, len));
        }

        let [first, second, third, fourth] = &mut b.images;
        let images = [first, second, third, fourth].map(|image| Shared::new(image));
        let frames = Shared::new(&mut b.frames);
        let out = Shared::new(&mut b.out);
        let pass = Pass {
            state: Shared::new(&mut b.state),
            first: Shared::new(&mut b.first),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            values: Shared::new(&mut b.values),
            mixed: Shared::new(&mut b.mixed),
            centred: Shared::new(&mut b.centred),
            weights: Shared::new(&mut b.weights),
            places: Shared::new(&mut b.places),
            scratch: b.scratch.share(),
            table: &self.table,
            place: self.place,
        };
        let (front, stacks, norm, language, shares) =
            (&self.front, &self.stacks, &self.norm, &self.language, &self.shares);
        // 모든 스레드가 같은 곳에서 멈추도록 한 스레드가 읽은 값을 함께 쓴다. 한 번 참이 되면 바뀌지 않는다.
        let stopped = AtomicBool::new(false);
        let check = |worker: &Worker| {
            worker.chunks(1, 1).for_each(|_| stopped.store(stop.load(Ordering::Relaxed), Ordering::Relaxed));
            worker.barrier();
            stopped.load(Ordering::Relaxed)
        };
        let steps = count.div_ceil(shares.len());
        // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 단계마다 스레드가 쓰는 범위는 겹치지 않는다.
        pool.run(&|worker| unsafe {
            front.run(worker, Shared::read_only(mel), &sizes, count, images, pass.state, pass.scratch);
            for frame in worker.chunks(count, 16).flatten() {
                let from = pass.state.get_mut(row(frame, language.len()));
                norm.apply(from);
                vec::add(language, from);
                frames.get_mut(frame * full..frame * full + from.len()).copy_from_slice(from);
            }
            worker.barrier();
            let mut before = language.len();
            for stack in stacks {
                if !pass.stack(worker, stack, frames, count, full, before, &check) {
                    return;
                }
                before = stack.width;
            }
            for step in worker.chunks(steps, 8).flatten() {
                add_neighbours(frames, count, full, full, shares, step, out.get_mut(row(step, full)));
            }
            worker.barrier();
        });
        if stopped.into_inner() { None } else { Some(&b.out[..steps * full]) }
    }
}

/// `frames`(`[count][full]`)의 앞쪽 `width`개 열에서 이웃한 프레임 `shares.len()`개를 비율대로 더한다. 모자라면 마지막 프레임을 되풀이한다.
///
/// # Safety
/// `frames`에 쓰는 다른 코드가 없어야 한다.
unsafe fn add_neighbours(
    frames: Shared<f32>,
    count: usize,
    full: usize,
    width: usize,
    shares: &[f32],
    step: usize,
    out: &mut [f32],
) {
    out.fill(0.0);
    for (at, share) in shares.iter().enumerate() {
        let from = (step * shares.len() + at).min(count - 1) * full;
        // SAFETY: 부르는 쪽이 지킨다.
        vec::axpy(*share, unsafe { frames.get(from..from + width) }, out);
    }
}

/// encoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 배열.
///
/// unsafe 함수는 모든 스레드가 같은 순서로 부르고, 배열을 쓰는 다른 코드가 없어야 한다.
struct Pass<'a> {
    state: Shared<'a, f32>,
    /// 층의 입력.
    first: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    values: Shared<'a, f32>,
    mixed: Shared<'a, f32>,
    centred: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    places: Shared<'a, f32>,
    scratch: Shares<'a>,
    table: &'a [f32],
    place: usize,
}

impl Pass<'_> {
    /// `frames`(`[count][full]`)의 앞쪽 열을 묶음의 출력으로 바꾼다. `before`는 앞 묶음의 폭이다. 멈췄으면 false를 돌려준다.
    ///
    /// # Safety
    /// 위와 같다. `frames`도 이 함수에서만 쓴다.
    #[allow(clippy::too_many_arguments)]
    unsafe fn stack(
        &self,
        worker: &Worker,
        stack: &Stack,
        frames: Shared<f32>,
        count: usize,
        full: usize,
        before: usize,
        stop: &dyn Fn(&Worker) -> bool,
    ) -> bool {
        let (n, width) = (count.div_ceil(stack.down), stack.width);
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            if before < width {
                // 앞의 넓은 묶음이 남긴 값이 아니라 0에서 시작한다.
                for frame in worker.chunks(count, 16).flatten() {
                    frames.get_mut(frame * full + before..frame * full + width).fill(0.0);
                }
                worker.barrier();
            }
            for step in worker.chunks(n, 8).flatten() {
                add_neighbours(frames, count, full, width, &stack.shares, step, self.state.get_mut(row(step, width)));
            }
            worker.barrier();
            for layer in &stack.layers {
                if stop(worker) {
                    return false;
                }
                self.layer(worker, stack, layer, n);
            }
            for frame in worker.chunks(count, 16).flatten() {
                let from = self.state.get(row(frame / stack.down, width));
                let to = frames.get_mut(frame * full..frame * full + width);
                if stack.down == 1 {
                    to.copy_from_slice(from);
                } else {
                    let mixed = to.iter_mut().zip(from).zip(&stack.combine);
                    mixed.for_each(|((to, from), scale)| *to += (from - *to) * scale);
                }
            }
            worker.barrier();
        }
        true
    }

    /// # Safety
    /// 위와 같다.
    unsafe fn layer(&self, worker: &Worker, stack: &Stack, layer: &Layer, n: usize) {
        let width = stack.width;
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            for range in worker.chunks(n * width, 16 * width) {
                self.first.get_mut(range.clone()).copy_from_slice(self.state.get(range));
            }
            worker.barrier();
            self.attend(worker, stack, layer, n);
            self.feed_forward(worker, &layer.forwards[0], n, width);
            self.nonlinear(worker, &layer.nonlinear, n, width);
            self.mix(worker, stack, &layer.attentions[0], n);
            self.convolution(worker, &layer.convolutions[0], n, width);
            self.feed_forward(worker, &layer.forwards[1], n, width);
            for frame in worker.chunks(n, 16).flatten() {
                let first = self.first.get(row(frame, width));
                bypass(first, self.state.get_mut(row(frame, width)), &layer.bypass_middle);
            }
            worker.barrier();
            self.mix(worker, stack, &layer.attentions[1], n);
            self.convolution(worker, &layer.convolutions[1], n, width);
            self.feed_forward(worker, &layer.forwards[2], n, width);
            for frame in worker.chunks(n, 16).flatten() {
                let (first, state) = (self.first.get(row(frame, width)), self.state.get_mut(row(frame, width)));
                layer.norm.apply(state);
                bypass(first, state, &layer.bypass);
            }
            worker.barrier();
        }
    }

    /// `state += linear(x)`
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn accumulate(&self, worker: &Worker, linear: &Linear, x: Shared<f32>, n: usize, width: usize) {
        // SAFETY: 부르는 쪽이 지킨다. 조각은 서로 겹치지 않는다.
        unsafe {
            linear.run(worker, x, n, self.hidden, self.scratch);
            for range in worker.chunks(n * width, 8 * width) {
                vec::add(self.hidden.get(range.clone()), self.state.get_mut(range));
            }
            worker.barrier();
        }
    }

    /// # Safety
    /// 위와 같다.
    unsafe fn feed_forward(&self, worker: &Worker, layer: &FeedForward, n: usize, width: usize) {
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            layer.input.run(worker, self.state, n, self.wide, self.scratch);
            for frame in worker.chunks(n, 8).flatten() {
                swoosh(self.wide.get_mut(row(frame, layer.input.rows)), LEFT);
            }
            worker.barrier();
            self.accumulate(worker, &layer.output, self.wide, n, width);
        }
    }

    /// 층에서 함께 쓸 attention의 비율을 구한다.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn attend(&self, worker: &Worker, stack: &Stack, layer: &Layer, n: usize) {
        let Stack { heads, query, place, .. } = *stack;
        let (width, distances) = (layer.scores.rows, 2 * n - 1);
        // SAFETY: 부르는 쪽이 지킨다. 프레임이나 head마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            layer.scores.run(worker, self.state, n, self.wide, self.scratch);
            let middle = self.table.len() / self.place / 2;
            let table = &self.table[(middle + 1 - n) * self.place..][..distances * self.place];
            for index in worker.chunks(heads * place, 1).flatten() {
                let weights = &layer.places[row(index, self.place)];
                vec::dots(weights, table, self.places.get_mut(row(index, distances)));
            }
            worker.barrier();
            let shape = Shape { m: n, n, depth: query };
            for head in 0..heads {
                let part = |start: usize| Rows { data: self.wide.part(start..n * width), step: width };
                let weights = self.weights.part(head * n * n..(head + 1) * n * n);
                let keys = Rhs::Transposed(part((heads + head) * query));
                gemm(worker, shape, part(head * query), keys, weights, n, self.scratch.floats);
                for frame in worker.chunks(n, 4).flatten() {
                    let weights = weights.get_mut(row(frame, n));
                    let start = frame * width + 2 * heads * query + head * place;
                    for (index, amount) in self.wide.get(start..start + place).iter().enumerate() {
                        // 거리는 상대의 번호에서 자기 번호를 뺀 것이다.
                        let at = (head * place + index) * distances + n - 1 - frame;
                        vec::axpy(*amount, self.places.get(at..at + n), weights);
                    }
                    vec::softmax(weights, 1.0);
                }
                worker.barrier();
            }
        }
    }

    /// # Safety
    /// 위와 같다.
    unsafe fn mix(&self, worker: &Worker, stack: &Stack, layer: &Mix, n: usize) {
        let inner = layer.input.rows;
        let value = inner / stack.heads;
        // SAFETY: 부르는 쪽이 지킨다. head마다 쓰는 열이 다르다.
        unsafe {
            layer.input.run(worker, self.state, n, self.values, self.scratch);
            for head in 0..stack.heads {
                let columns = head * value..n * inner;
                let weights = Rows { data: self.weights.part(head * n * n..(head + 1) * n * n), step: n };
                let values = Rhs::Plain(Rows { data: self.values.part(columns.clone()), step: inner });
                let shape = Shape { m: n, n: value, depth: n };
                gemm(worker, shape, weights, values, self.mixed.part(columns), inner, self.scratch.floats);
            }
            self.accumulate(worker, &layer.output, self.mixed, n, stack.width);
        }
    }

    /// 첫 head의 비율로 섞고, 섞기 전과 후에 저마다 다른 값을 곱한다.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn nonlinear(&self, worker: &Worker, layer: &Mix, n: usize, width: usize) {
        let (inner, wide) = (layer.output.cols, layer.input.rows);
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            layer.input.run(worker, self.state, n, self.wide, self.scratch);
            for frame in worker.chunks(n, 8).flatten() {
                let (gates, values) = self.wide.get_mut(row(frame, wide)).split_at_mut(inner);
                vec::tanh(gates);
                let to = self.values.get_mut(row(frame, inner));
                to.iter_mut().zip(gates).zip(values).for_each(|((to, gate), value)| *to = *gate * *value);
            }
            worker.barrier();
            let weights = Rows { data: self.weights.part(0..n * n), step: n };
            let values = Rhs::Plain(Rows { data: self.values.part(0..n * inner), step: inner });
            let shape = Shape { m: n, n: inner, depth: n };
            gemm(worker, shape, weights, values, self.mixed.part(0..n * inner), inner, self.scratch.floats);
            for frame in worker.chunks(n, 8).flatten() {
                let gates = self.wide.get(frame * wide + 2 * inner..(frame + 1) * wide);
                self.mixed.get_mut(row(frame, inner)).iter_mut().zip(gates).for_each(|(x, gate)| *x *= gate);
            }
            worker.barrier();
            self.accumulate(worker, &layer.output, self.mixed, n, width);
        }
    }

    /// # Safety
    /// 위와 같다.
    unsafe fn convolution(&self, worker: &Worker, layer: &Convolution, n: usize, width: usize) {
        let kernel = layer.centred.len() / width;
        let [starts, ends] = [0, 1].map(|side| &layer.edges[row(side, kernel * width)]);
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            layer.input.run(worker, self.state, n, self.wide, self.scratch);
            for frame in worker.chunks(n, 8).flatten() {
                let (x, gates) = self.wide.get_mut(row(frame, 2 * width)).split_at_mut(width);
                vec::sigmoid(gates);
                let to = self.values.get_mut(row(frame, width));
                to.iter_mut().zip(x).zip(gates).for_each(|((to, x), gate)| *to = *x * *gate);
            }
            worker.barrier();
            let (input, causal, centred) =
                (self.values.part(0..n * width), self.mixed.part(0..n * width), self.centred.part(0..n * width));
            depthwise_conv1d(worker, input, &layer.causal, width, kernel / 2, causal);
            depthwise_conv1d(worker, input, &layer.centred, width, kernel / 2, centred);
            for frame in worker.chunks(n, 8).flatten() {
                let (to, from) = (causal.get_mut(row(frame, width)), centred.get_mut(row(frame, width)));
                vec::add(&layer.centred_bias, from);
                // kernel이 음성의 밖을 볼 때는 모자란 만큼 키운다. 음성이 kernel보다 짧으면 모든 프레임이 양쪽에 걸친다.
                let start = Some(frame).filter(|at| *at < kernel);
                let end = (frame + kernel).checked_sub(n).filter(|at| *at < kernel);
                match (start.map(|at| &starts[row(at, width)]), end.map(|at| &ends[row(at, width)])) {
                    (None, None) => {}
                    (Some(edge), None) | (None, Some(edge)) => {
                        from.iter_mut().zip(edge).for_each(|(x, edge)| *x *= 1.0 + edge);
                    }
                    (Some(start), Some(end)) => {
                        from.iter_mut().zip(start).zip(end).for_each(|((x, start), end)| *x *= 1.0 + start + end);
                    }
                }
                vec::add(&layer.causal_bias, to);
                vec::add(from, to);
                swoosh(to, RIGHT);
            }
            worker.barrier();
            self.accumulate(worker, &layer.output, self.mixed, n, width);
        }
    }
}
