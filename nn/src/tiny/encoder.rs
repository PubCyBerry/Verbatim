//! log-mel을 읽어 40 ms마다 값 한 행을 내는 encoder(Zapformer).
//!
//! 음성 전체를 한 번에 듣는다. 층은 묶음으로 나뉘고, 묶음마다 이웃한 프레임을 `down`개씩 이어 한 행으로 본다.

use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    fbank::BINS,
    file::File,
    front::{BANDS, CHANNELS, Front, transposed},
    linear::{Linear, Scratch, Shares},
};
use crate::{
    Result,
    decoder::grow,
    kernels::{Pool, Rhs, Rows, Shape, Shared, Worker, depthwise_conv1d, gemm, gemm_scratch, vec},
};

/// 상대 위치 하나를 나타내는 주파수의 수. 위치마다 실수부와 허수부가 있다.
const FREQUENCIES: usize = 64;
const PLACE: usize = 2 * FREQUENCIES;

struct FeedForward {
    input: Linear,
    output: Linear,
}

struct Attention {
    scale: f32,
    /// 평균 제곱에 더하는 값.
    guard: f32,
    /// query, key, 위치를 이어 붙인 행렬.
    scores: Linear,
    /// `[head x 위치][PLACE]`
    places: Vec<f32>,
    /// value와, value에 곱하는 gate와, 결과에 곱하는 gate를 이어 붙인 행렬.
    values: Linear,
    /// 지금까지의 평균에 곱하는 값.
    mean: Vec<f32>,
    out: Linear,
}

struct Convolution {
    input: Linear,
    /// `[kernel][width]`
    taps: Vec<f32>,
    /// 지금까지의 평균에 곱하는 값.
    mean: Vec<f32>,
    out: Linear,
}

/// 앞에서부터 지금까지의 크기로 나누는 정규화. 처음에 크기가 정해진 프레임이 `ballast`개 있었던 것으로 본다.
struct RunningNorm {
    scale: f32,
    offset: f32,
    ballast: f32,
    energy: f32,
}

struct Layer {
    before: FeedForward,
    attention: Attention,
    after: Option<(Convolution, FeedForward)>,
    norm: RunningNorm,
}

struct Stack {
    down: usize,
    width: usize,
    heads: usize,
    query: usize,
    place: usize,
    value: usize,
    input: Linear,
    output: Linear,
    scale: f32,
    /// 묶음의 입력과 층마다의 출력을 더할 때 곱하는 값.
    residuals: Vec<f32>,
    layers: Vec<Layer>,
}

#[derive(Default)]
struct Buffers {
    images: [Vec<f32>; 4],
    frames: Vec<f32>,
    state: Vec<f32>,
    first: Vec<f32>,
    sum: Vec<f32>,
    hidden: Vec<f32>,
    wide: Vec<f32>,
    values: Vec<f32>,
    mixed: Vec<f32>,
    weights: Vec<f32>,
    places: Vec<f32>,
    energy: Vec<f32>,
    out: Vec<f32>,
    scratch: Scratch,
}

pub struct Encoder {
    front: Front,
    stacks: Vec<Stack>,
    scale: f32,
    guard: f32,
    /// 언어를 나타내는 값. 앞단의 출력에 더한다.
    language: Vec<f32>,
    width: usize,
    /// 출력 한 행으로 이어 붙이는 프레임의 수.
    down: usize,
    /// 묶음이 한 행으로 잇는 프레임의 수 가운데 가장 큰 것. 나머지는 모두 이것을 나눈다.
    longest: usize,
    /// 거리마다의 상대 위치. `[2 x reach - 1][PLACE]`이고 가운데가 거리 0이다.
    table: Vec<f32>,
    buffers: Buffers,
}

/// 평균 제곱에 더하는 값은 파일에 제곱하지 않고 있다.
fn guard(eps: f32) -> f32 {
    (eps * eps).max(1e-12)
}

impl FeedForward {
    fn load(file: &File, pool: &mut Pool, name: &str, width: usize) -> Result<Self> {
        let hidden = file.rows(&format!("{name}.in_proj.weight"))?;
        Ok(Self {
            input: Linear::load(file, pool, &format!("{name}.in_proj"), hidden, width, true)?,
            output: Linear::load(file, pool, &format!("{name}.out_proj"), width, hidden, true)?,
        })
    }
}

impl Stack {
    fn load(file: &File, pool: &mut Pool, index: usize, full: usize) -> Result<Self> {
        let number = |name: &str| {
            file.number(&format!("{name}.{index}")).and_then(|value| match value {
                0 => Err(format!("{name}.{index} is zero").into()),
                value => Ok(value),
            })
        };
        let (width, count, down) =
            (number("encoder_dim")?, number("num_encoder_layers")?, number("downsampling_factor")?);
        let (heads, query) = (number("num_heads")?, number("query_head_dim")?);
        let (value, place) = (number("value_head_dim")?, number("pos_head_dim")?);
        let kernel = file.number(&format!("cnn_module_kernel.{index}"))?;
        let base = format!("encoder.encoders.{index}");
        let mut layers = Vec::with_capacity(count);
        for layer in 0..count {
            let name = |part: &str| format!("{base}.layers.{layer}.{part}");
            let scalar = |part: &str| file.scalar(&name(part));
            let mut linear =
                |part: &str, rows: usize, cols: usize| Linear::load(file, pool, &name(part), rows, cols, true);
            let attention = Attention {
                scale: scalar("self_attn.in_norm.scale")?,
                guard: guard(scalar("self_attn.in_norm.eps")?),
                scores: linear("self_attn.qkp_in_proj", heads * (2 * query + place), width)?,
                places: file.floats(&name("self_attn.rel_pos.weight"), heads, place * PLACE)?,
                values: linear("self_attn.vg_in_proj", 3 * heads * value, width)?,
                mean: file.floats(&name("self_attn.weighted_mean.weights"), heads * value, 1)?,
                out: linear("self_attn.out_proj", width, heads * value)?,
            };
            let convolution = if kernel == 0 {
                None
            } else {
                let taps = file.floats(&name("conv_module.depthwise_conv.weight"), width, kernel)?;
                Some(Convolution {
                    input: linear("conv_module.in_proj", 2 * width, width)?,
                    taps: transposed(&taps, width),
                    mean: file.floats(&name("conv_module.weighted_mean.weights"), width, 1)?,
                    out: linear("conv_module.out_proj", width, width)?,
                })
            };
            let after = match convolution {
                None => None,
                Some(conv) => Some((conv, FeedForward::load(file, pool, &name("feed_forward2"), width)?)),
            };
            let ballast = 100.0 * scalar("norm.ballast_frames")?.abs();
            layers.push(Layer {
                before: FeedForward::load(file, pool, &name("feed_forward1"), width)?,
                attention,
                after,
                norm: RunningNorm {
                    scale: scalar("norm.scale")?,
                    offset: scalar("norm.offset")?,
                    ballast,
                    energy: ballast * scalar("norm.ballast_rms")?.powi(2),
                },
            });
        }
        let projection = file.floats(&format!("{base}.proj.weight"), width, full * down)?;
        Ok(Self {
            input: Linear::load(file, pool, &format!("{base}.proj"), width, full * down, false)?,
            // 들어올 때 쓴 행렬을 뒤집어 나갈 때도 쓴다.
            output: Linear::of_floats(transposed(&projection, width), full * down, width),
            scale: file.scalar(&format!("{base}.input_scale"))?,
            residuals: file.floats(&format!("{base}.residual_scales"), count + 1, 1)?,
            down,
            width,
            heads,
            query,
            place,
            value,
            layers,
        })
    }

    fn linears(&self) -> impl Iterator<Item = &Linear> {
        let layers = self.layers.iter().flat_map(|layer| {
            let attention = [&layer.attention.scores, &layer.attention.values, &layer.attention.out];
            let after = layer.after.iter().flat_map(|(conv, ff)| [&conv.input, &conv.out, &ff.input, &ff.output]);
            [&layer.before.input, &layer.before.output].into_iter().chain(attention).chain(after)
        });
        [&self.input, &self.output].into_iter().chain(layers)
    }

    /// head 하나의 attention에서 하는 두 행렬곱의 크기.
    fn shapes(&self, n: usize) -> [Shape; 2] {
        [Shape { m: n, n, depth: self.query }, Shape { m: n, n: self.value, depth: n }]
    }
}

/// 거리 `-(reach - 1)`부터 `reach - 1`까지의 상대 위치. 주파수마다 삼각형 모양의 띠로 거른 신호의 값이다.
fn places(reach: usize) -> Vec<f32> {
    let low = 0.001f64;
    let (from, to) = (low.ln(), (1.0 + low).ln());
    let frequency = |k: usize| match k {
        0 => 0.0,
        k => std::f64::consts::PI * ((from + (to - from) * k as f64 / (FREQUENCIES - 1) as f64).exp() - low),
    };
    let mut table = vec![0f32; (2 * reach - 1) * PLACE];
    let (behind, ahead) = table.split_at_mut((reach - 1) * PLACE);
    ahead[..FREQUENCIES].fill(1.0);
    for k in 0..FREQUENCIES {
        let at = frequency(k);
        let left = if k == 0 { frequency(1) } else { at - frequency(k - 1) };
        let right = if k + 1 == FREQUENCIES { left } else { frequency(k + 1) - at };
        for distance in 1..reach {
            let t = distance as f64;
            let part = |f: fn(f64) -> f64| {
                let middle = f(at * t);
                let sides =
                    (middle - f((at - right) * t)) / (right * t * t) + (middle - f((at + left) * t)) / (left * t * t);
                (sides / (0.5 * (left + right))) as f32
            };
            let (re, im) = (part(f64::cos), part(f64::sin));
            let ahead = &mut ahead[distance * PLACE..][..PLACE];
            (ahead[k], ahead[FREQUENCIES + k]) = (re, im);
            let behind = &mut behind[(reach - 1 - distance) * PLACE..][..PLACE];
            (behind[k], behind[FREQUENCIES + k]) = (re, -im);
        }
    }
    table
}

impl Encoder {
    /// `language`는 파일에 있는 언어의 순서다.
    pub fn load(file: &File, pool: &mut Pool, language: usize) -> Result<Self> {
        if file.setting("arch") != Some("zapformer") {
            return Err("unsupported TinyASR encoder".into());
        }
        let width = file.number("encoder_dim.0")?;
        let down = file.number("output_downsampling_factor")?;
        let stacks = (0..file.number("n_stacks")?)
            .map(|index| Stack::load(file, pool, index, width))
            .collect::<Result<Vec<_>>>()?;
        // 가장 많이 잇는 묶음에 맞춰 프레임을 채우므로 나머지는 그 수를 나눠야 한다.
        let longest = stacks.iter().map(|stack| stack.down).max().unwrap_or(0);
        let divides = |down: usize| down > 0 && longest.is_multiple_of(down);
        if longest == 0 || !divides(down) || !stacks.iter().all(|stack| divides(stack.down)) {
            return Err("unsupported downsampling factors".into());
        }
        let languages = file.floats("lang_embed.weight", file.rows("lang_embed.weight")?, width)?;
        Ok(Self {
            front: Front::load(file, pool, width)?,
            stacks,
            scale: file.scalar("encoder.out_norm.scale")?,
            guard: guard(file.scalar("encoder.out_norm.eps")?),
            language: languages.chunks_exact(width).nth(language).ok_or("the language is out of range")?.to_vec(),
            width,
            down,
            longest,
            table: Vec::new(),
            buffers: Buffers::default(),
        })
    }

    /// 출력 한 행의 크기.
    pub fn width(&self) -> usize {
        self.width * self.down
    }

    /// 계산에 쓰는 메모리를 돌려준다.
    pub fn trim(&mut self) {
        self.buffers = Buffers::default();
        self.table = Vec::new();
    }

    /// 다시 놓은 가중치의 바이트 수.
    pub fn size(&self) -> usize {
        self.stacks.iter().flat_map(Stack::linears).map(Linear::size).sum::<usize>() + self.front.out.size()
    }

    /// log-mel(`[프레임][BINS]`)을 계산해 `[프레임][width]`를 돌려준다. 음성이 너무 짧으면 비어 있다. `stop`이 켜지면 층
    /// 사이에서 멈추고 `None`을 돌려준다.
    pub fn run(&mut self, pool: &mut Pool, mel: &[f32], stop: &AtomicBool) -> Option<&[f32]> {
        let frames = mel.len() / BINS;
        if frames < 7 {
            return Some(&[]);
        }
        let b = &mut self.buffers;
        let (mut times, mut bands) = (frames, BINS);
        let mut sizes = [(0, 0); 3];
        for (conv, (image, size)) in self.front.convs.iter().zip(b.images.iter_mut().zip(&mut sizes)) {
            *size = (times, bands);
            (times, bands) = (conv.frames(times), conv.bands(bands));
            grow(image, times * bands * conv.bias.len());
        }
        let count = times;
        assert_eq!(bands, BANDS);
        // 모든 묶음이 나누어떨어지게 마지막 프레임을 되풀이한다.
        let padded = count.next_multiple_of(self.longest);
        if self.table.len() < (2 * padded - 1) * PLACE {
            self.table = places(padded.next_multiple_of(128));
        }
        grow(&mut b.images[3], count * BANDS * CHANNELS);
        grow(&mut b.frames, padded * self.width);
        grow(&mut b.out, padded * self.width);
        b.scratch.fit(&self.front.out, count);
        for stack in &self.stacks {
            let n = padded / stack.down;
            let (width, inner) = (stack.width, stack.heads * stack.value);
            [&mut b.state, &mut b.first, &mut b.sum, &mut b.hidden].into_iter().for_each(|x| grow(x, n * width));
            grow(&mut b.wide, n * stack.linears().map(|linear| linear.rows).max().unwrap_or(0));
            grow(&mut b.values, n * (3 * inner).max(width));
            grow(&mut b.mixed, n * inner.max(width));
            grow(&mut b.weights, n * n);
            grow(&mut b.places, stack.heads * stack.place * (2 * n - 1));
            grow(&mut b.energy, n);
            stack.linears().for_each(|linear| b.scratch.fit(linear, n));
            stack.shapes(n).map(gemm_scratch).into_iter().for_each(|len| grow(&mut b.scratch.floats, len));
        }

        let [first, second, third, fourth] = &mut b.images;
        let images = [first, second, third, fourth].map(|image| Shared::new(image));
        let out = Shared::new(&mut b.frames);
        let pass = Pass {
            state: Shared::new(&mut b.state),
            first: Shared::new(&mut b.first),
            sum: Shared::new(&mut b.sum),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            values: Shared::new(&mut b.values),
            mixed: Shared::new(&mut b.mixed),
            weights: Shared::new(&mut b.weights),
            places: Shared::new(&mut b.places),
            energy: Shared::new(&mut b.energy),
            out: Shared::new(&mut b.out),
            scratch: b.scratch.share(),
            table: &self.table,
        };
        let (front, stacks, language, width) = (&self.front, &self.stacks, &self.language, self.width);
        // 모든 스레드가 같은 곳에서 멈추도록 한 스레드가 읽은 값을 함께 쓴다. 한 번 참이 되면 바뀌지 않는다.
        let stopped = AtomicBool::new(false);
        let check = |worker: &Worker| {
            worker.chunks(1, 1).for_each(|_| stopped.store(stop.load(Ordering::Relaxed), Ordering::Relaxed));
            worker.barrier();
            stopped.load(Ordering::Relaxed)
        };
        // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 단계마다 스레드가 쓰는 범위는 겹치지 않는다.
        pool.run(&|worker| unsafe {
            let mut input = Shared::read_only(mel);
            for ((conv, (times, bands)), image) in front.convs.iter().zip(sizes).zip(images) {
                conv.run(worker, input, times, bands, image);
                input = image;
            }
            front.mix(worker, input, count, images[3]);
            front.out.run(worker, images[3], count, out, pass.scratch);
            for frame in worker.chunks(count, 16).flatten() {
                let row = out.get_mut(row(frame, width));
                row.iter_mut().zip(language).for_each(|(x, language)| *x = *x * 0.15 + language);
            }
            worker.barrier();
            for _ in worker.chunks(1, 1) {
                let last = out.get(row(count - 1, width));
                (count..padded).for_each(|frame| out.get_mut(row(frame, width)).copy_from_slice(last));
            }
            worker.barrier();
            for stack in stacks {
                if !pass.stack(worker, stack, out, padded, width, &check) {
                    return;
                }
            }
        });
        if stopped.into_inner() {
            return None;
        }
        let out = &mut b.frames[..count.div_ceil(self.down) * width * self.down];
        for row in out.chunks_exact_mut(width * self.down) {
            let scale = self.scale / (vec::dot(row, row) / row.len() as f32 + self.guard).sqrt();
            row.iter_mut().for_each(|x| *x *= scale);
        }
        Some(out)
    }
}

/// encoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 배열.
///
/// unsafe 함수는 모든 스레드가 같은 순서로 부르고, 배열을 쓰는 다른 코드가 없어야 한다.
struct Pass<'a> {
    state: Shared<'a, f32>,
    /// 층의 입력.
    first: Shared<'a, f32>,
    sum: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    values: Shared<'a, f32>,
    mixed: Shared<'a, f32>,
    /// head 하나의 attention 비율. `[프레임][프레임]`
    weights: Shared<'a, f32>,
    /// `[head x 위치][거리]`
    places: Shared<'a, f32>,
    energy: Shared<'a, f32>,
    out: Shared<'a, f32>,
    scratch: Shares<'a>,
    table: &'a [f32],
}

fn row(index: usize, width: usize) -> Range<usize> {
    index * width..(index + 1) * width
}

/// 앞에서부터 지금까지의 평균에 `weights`를 곱해 `out`에 더한다. 앞의 합을 이어 쓰므로 프레임이 아니라 열을 나눠 맡는다.
///
/// # Safety
/// 모든 스레드가 같은 인자로 부르고, `x`에 쓰거나 `out`을 쓰는 다른 코드가 없어야 한다.
unsafe fn add_mean(worker: &Worker, x: Shared<f32>, step: usize, n: usize, weights: &[f32], out: Shared<f32>) {
    const COLUMNS: usize = 64;
    let width = weights.len();
    for columns in worker.chunks(width, COLUMNS) {
        let mut totals = [0f32; COLUMNS];
        let weights = &weights[columns.clone()];
        for frame in 0..n {
            let share = 1.0 / (frame + 1) as f32;
            let of = |step: usize| frame * step + columns.start..frame * step + columns.end;
            // SAFETY: 부르는 쪽이 지킨다. 조각마다 쓰는 열이 다르다.
            let (x, out) = unsafe { (x.get(of(step)), out.get_mut(of(width))) };
            for (((total, x), weight), out) in totals.iter_mut().zip(x).zip(weights).zip(out) {
                *total += x;
                *out += *total * share * weight;
            }
        }
    }
    worker.barrier();
}

impl Pass<'_> {
    /// `frames`(`[count][full]`)에 묶음의 출력을 더한다. 멈췄으면 false를 돌려준다.
    ///
    /// # Safety
    /// 위와 같다. `frames`도 이 함수에서만 쓴다.
    unsafe fn stack(
        &self,
        worker: &Worker,
        stack: &Stack,
        frames: Shared<f32>,
        count: usize,
        full: usize,
        stop: &dyn Fn(&Worker) -> bool,
    ) -> bool {
        let (n, width) = (count / stack.down, stack.width);
        let each = || worker.chunks(n, 8).flatten().map(|frame| row(frame, width));
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            stack.input.run(worker, frames, n, self.state, self.scratch);
            for range in each() {
                let (state, sum) = (self.state.get_mut(range.clone()), self.sum.get_mut(range));
                for (state, sum) in state.iter_mut().zip(sum) {
                    *sum = stack.residuals[0] * *state;
                    *state *= stack.scale;
                }
            }
            worker.barrier();
            for (layer, residual) in stack.layers.iter().zip(&stack.residuals[1..]) {
                if stop(worker) {
                    return false;
                }
                self.layer(worker, stack, layer, n);
                for range in each() {
                    vec::axpy(*residual, self.state.get(range.clone()), self.sum.get_mut(range));
                }
                worker.barrier();
            }
            stack.output.run(worker, self.sum, n, self.out, self.scratch);
            for range in worker.chunks(count * full, 16 * full) {
                vec::add(self.out.get(range.clone()), frames.get_mut(range));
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
            self.feed_forward(worker, &layer.before, n, width);
            self.attention(worker, stack, &layer.attention, n);
            if let Some((convolution, after)) = &layer.after {
                self.convolution(worker, convolution, n, width);
                self.feed_forward(worker, after, n, width);
            }

            for frame in worker.chunks(n, 8).flatten() {
                let (state, first) = (self.state.get_mut(row(frame, width)), self.first.get(row(frame, width)));
                state.iter_mut().zip(first).for_each(|(x, first)| *x = first + 0.25 * (*x - first));
                self.energy.get_mut(frame..frame + 1)[0] = vec::dot(state, state) / width as f32;
            }
            worker.barrier();
            // 앞에서부터 더해야 하므로 한 스레드가 모든 프레임의 배율을 구한다.
            for _ in worker.chunks(1, 1) {
                let norm = &layer.norm;
                let mut total = norm.energy;
                for (frame, energy) in self.energy.get_mut(0..n).iter_mut().enumerate() {
                    total += *energy;
                    let length = norm.ballast + (frame + 1) as f32;
                    *energy = norm.scale * (length / total.max(1e-12)).sqrt() + norm.offset;
                }
            }
            worker.barrier();
            for frame in worker.chunks(n, 8).flatten() {
                let scale = self.energy.get(frame..frame + 1)[0];
                self.state.get_mut(row(frame, width)).iter_mut().for_each(|x| *x = (*x * scale).clamp(-5.0, 5.0));
            }
            worker.barrier();
        }
    }

    /// `state += layer(state)`
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn feed_forward(&self, worker: &Worker, layer: &FeedForward, n: usize, width: usize) {
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            layer.input.run(worker, self.state, n, self.wide, self.scratch);
            for frame in worker.chunks(n, 8).flatten() {
                vec::silu(self.wide.get_mut(row(frame, layer.input.rows)));
            }
            worker.barrier();
            self.accumulate(worker, &layer.output, self.wide, n, width);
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

    /// 점수는 층의 입력에서, value는 지금 값에서 구한다.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn attention(&self, worker: &Worker, stack: &Stack, layer: &Attention, n: usize) {
        let Stack { width, heads, query, place, value, .. } = *stack;
        let inner = heads * value;
        let (score_row, value_row) = (layer.scores.rows, layer.values.rows);
        let distances = 2 * n - 1;
        // SAFETY: 부르는 쪽이 지킨다. 프레임이나 head마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            for frame in worker.chunks(n, 8).flatten() {
                let from = self.first.get(row(frame, width));
                let scale = layer.scale / (vec::dot(from, from) / width as f32 + layer.guard).sqrt();
                let to = self.hidden.get_mut(row(frame, width));
                to.iter_mut().zip(from).for_each(|(to, from)| *to = from * scale);
            }
            worker.barrier();
            layer.scores.run(worker, self.hidden, n, self.wide, self.scratch);
            layer.values.run(worker, self.state, n, self.values, self.scratch);
            for frame in worker.chunks(n, 8).flatten() {
                let (values, gates) = self.values.get_mut(row(frame, value_row)).split_at_mut(inner);
                vec::sigmoid(gates);
                values.iter_mut().zip(gates).for_each(|(value, gate)| *value *= *gate);
            }
            worker.barrier();
            let middle = self.table.len() / PLACE / 2;
            let table = &self.table[(middle + 1 - n) * PLACE..][..distances * PLACE];
            for index in worker.chunks(heads * place, 1).flatten() {
                vec::dots(&layer.places[row(index, PLACE)], table, self.places.get_mut(row(index, distances)));
            }
            worker.barrier();

            let [score, mix] = stack.shapes(n);
            let scale = 1.0 / (query as f32).sqrt();
            for head in 0..heads {
                let part = |start: usize| Rows { data: self.wide.part(start..n * score_row), step: score_row };
                let keys = Rhs::Transposed(part((heads + head) * query));
                gemm(worker, score, part(head * query), keys, self.weights, n, self.scratch.floats);
                for frame in worker.chunks(n, 4).flatten() {
                    let weights = self.weights.get_mut(row(frame, n));
                    weights.iter_mut().for_each(|x| *x *= scale);
                    let start = frame * score_row + 2 * heads * query + head * place;
                    for (index, amount) in self.wide.get(start..start + place).iter().enumerate() {
                        // 거리는 상대의 번호에서 자기 번호를 뺀 것이다.
                        let at = (head * place + index) * distances + n - 1 - frame;
                        vec::axpy(*amount, self.places.get(at..at + n), weights);
                    }
                    vec::softmax(weights, 1.0);
                }
                worker.barrier();
                let weights = Rows { data: self.weights.part(0..n * n), step: n };
                let values = Rows { data: self.values.part(head * value..n * value_row), step: value_row };
                let out = self.mixed.part(head * value..n * inner);
                gemm(worker, mix, weights, Rhs::Plain(values), out, inner, self.scratch.floats);
            }
            add_mean(worker, self.values, value_row, n, &layer.mean, self.mixed);
            for frame in worker.chunks(n, 8).flatten() {
                let gates = self.values.get(frame * value_row + 2 * inner..(frame + 1) * value_row);
                self.mixed.get_mut(row(frame, inner)).iter_mut().zip(gates).for_each(|(x, gate)| *x *= gate);
            }
            worker.barrier();
            self.accumulate(worker, &layer.out, self.mixed, n, width);
        }
    }

    /// 앞의 프레임만 읽는 convolution.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn convolution(&self, worker: &Worker, layer: &Convolution, n: usize, width: usize) {
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            for frame in worker.chunks(n, 8).flatten() {
                let to = self.hidden.get_mut(row(frame, width));
                to.iter_mut().zip(self.state.get(row(frame, width))).for_each(|(to, from)| *to = 3.0 * from);
            }
            worker.barrier();
            layer.input.run(worker, self.hidden, n, self.wide, self.scratch);
            for frame in worker.chunks(n, 8).flatten() {
                let (x, gates) = self.wide.get_mut(row(frame, 2 * width)).split_at_mut(width);
                vec::sigmoid(gates);
                self.values.get_mut(row(frame, width)).copy_from_slice(x);
            }
            worker.barrier();
            let input = self.values.part(0..n * width);
            let left = layer.taps.len() / width - 1;
            depthwise_conv1d(worker, input, &layer.taps, width, left, self.mixed.part(0..n * width));
            add_mean(worker, input, width, n, &layer.mean, self.mixed);
            for frame in worker.chunks(n, 8).flatten() {
                let gates = self.wide.get((2 * frame + 1) * width..(2 * frame + 2) * width);
                let x = self.mixed.get_mut(row(frame, width));
                x.iter_mut().zip(gates).for_each(|(x, gate)| *x *= gate);
                vec::silu(x);
            }
            worker.barrier();
            self.accumulate(worker, &layer.out, self.mixed, n, width);
        }
    }
}
