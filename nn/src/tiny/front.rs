//! encoder의 앞단. log-mel을 convolution으로 줄여 20 ms마다 한 행을 낸다. 값은 `[프레임][주파수][channel]`로 놓는다.

use super::{file::File, linear::Linear};
use crate::{
    Result,
    audio::simd::{F32x4, LANES},
    kernels::{Pool, Shared, Worker, vec},
};

/// convolution 세 층이 내는 주파수의 수와 channel의 수.
pub const BANDS: usize = 19;
pub const CHANNELS: usize = 128;
/// 마지막 convolution이 한 출력을 낼 때 앞뒤로 읽는 프레임.
const REACH: usize = 3;
/// 한 스레드가 한 번에 맡는 출력 프레임의 수.
const STEP: usize = 4;

/// 시간 3, 주파수 3 크기의 convolution과 Swash.
pub struct Conv {
    /// `[시간 3 x 주파수 3 x 입력][출력]`
    weights: Vec<f32>,
    pub bias: Vec<f32>,
    inputs: usize,
    time_stride: usize,
    band_stride: usize,
    /// 주파수의 양 끝에 붙이는 0의 수.
    pad: usize,
}

pub struct Front {
    pub convs: [Conv; 3],
    /// `[7 x 7][CHANNELS]`
    depth: Vec<f32>,
    depth_bias: Vec<f32>,
    /// `[입력][출력]`
    widen: Vec<f32>,
    widen_bias: Vec<f32>,
    narrow: Vec<f32>,
    narrow_bias: Vec<f32>,
    pub out: Linear,
}

/// `[rows][cols]`를 `[cols][rows]`로 바꾼다.
pub fn transposed(x: &[f32], rows: usize) -> Vec<f32> {
    let cols = x.len() / rows;
    (0..cols).flat_map(|col| (0..rows).map(move |row| x[row * cols + col])).collect()
}

/// `0.25 * softplus(4x - 1) - 0.08x - 0.0783`. 길이는 4의 배수다.
fn swash(x: &mut [f32]) {
    let [one, four, quarter, slope, shift] = [1.0, 4.0, 0.25, 0.08, 0.078_315_42].map(F32x4::splat);
    for x in x.as_chunks_mut::<LANES>().0 {
        let value = F32x4::load(x);
        let y = value.mul(four).sub(one);
        let tail = F32x4::ZERO.sub(y.abs()).exp().add(one).ln();
        let soft = y.max(F32x4::ZERO).add(tail);
        soft.mul(quarter).sub(value.mul(slope)).sub(shift).store(x);
    }
}

impl Conv {
    fn load(file: &File, name: &str, [inputs, outputs]: [usize; 2], strides: [usize; 2], pad: usize) -> Result<Self> {
        // 파일에는 출력마다 [입력][시간][주파수]로 있다.
        let stored = file.floats(&format!("{name}.weight"), outputs, inputs * 9)?;
        let places = (0..9).flat_map(|tap| (0..inputs).map(move |input| input * 9 + tap));
        let weights = places.flat_map(|at| stored[at..].iter().step_by(inputs * 9).copied()).collect();
        let bias = file.floats(&format!("{name}.bias"), outputs, 1)?;
        Ok(Self { weights, bias, inputs, time_stride: strides[0], band_stride: strides[1], pad })
    }

    pub fn frames(&self, frames: usize) -> usize {
        (frames - 3) / self.time_stride + 1
    }

    pub fn bands(&self, bands: usize) -> usize {
        (bands + 2 * self.pad - 3) / self.band_stride + 1
    }

    /// `x`는 `[frames][bands][입력]`이다.
    ///
    /// # Safety
    /// 모든 스레드가 같은 인자로 부르고, `x`에 쓰거나 `out`을 쓰는 다른 코드가 없어야 한다.
    pub unsafe fn run(&self, worker: &Worker, x: Shared<f32>, frames: usize, bands: usize, out: Shared<f32>) {
        let (inputs, outputs) = (self.inputs, self.bias.len());
        let (row, out_row) = (bands * inputs, self.bands(bands) * outputs);
        let mut taken = vec![0f32; 9 * inputs];
        for frame in worker.chunks(self.frames(frames), STEP).flatten() {
            let start = frame * self.time_stride * row;
            // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 자리가 다르다.
            let (x, out) =
                unsafe { (x.get(start..start + 3 * row), out.get_mut(frame * out_row..(frame + 1) * out_row)) };
            for (band, out) in out.chunks_exact_mut(outputs).enumerate() {
                for (tap, taken) in taken.chunks_exact_mut(inputs).enumerate() {
                    let at = (band * self.band_stride + tap % 3).checked_sub(self.pad).filter(|at| *at < bands);
                    match at {
                        Some(at) => taken.copy_from_slice(&x[tap / 3 * row + at * inputs..][..inputs]),
                        None => taken.fill(0.0),
                    }
                }
                vec::weighted_sum(&taken, &self.weights, out);
                vec::add(&self.bias, out);
            }
            swash(out);
        }
        worker.barrier();
    }
}

impl Front {
    pub fn load(file: &File, pool: &mut Pool, width: usize) -> Result<Self> {
        let name = |part: &str| format!("encoder_embed.{part}");
        let next = |part: &str| name(&format!("convnext.{part}"));
        let hidden = file.rows(&next("pointwise_conv1.weight"))?;
        if hidden == 0 || !hidden.is_multiple_of(LANES) {
            return Err(format!("unsupported convolution of {hidden} channels").into());
        }
        // 파일의 입력은 channel마다 주파수가 이어져 있다.
        let order = |at: usize| at % CHANNELS * BANDS + at / CHANNELS;
        let out = file.matrix(pool, &name("out.weight"), width, BANDS * CHANNELS, Some(&order))?;
        let point = |part: &str, rows: usize, cols: usize| -> Result<(Vec<f32>, Vec<f32>)> {
            let weights = file.floats(&next(&format!("{part}.weight")), rows, cols)?;
            Ok((transposed(&weights, rows), file.floats(&next(&format!("{part}.bias")), rows, 1)?))
        };
        let (widen, widen_bias) = point("pointwise_conv1", hidden, CHANNELS)?;
        let (narrow, narrow_bias) = point("pointwise_conv2", CHANNELS, hidden)?;
        Ok(Self {
            convs: [
                Conv::load(file, &name("conv.0"), [1, 16], [1, 1], 1)?,
                Conv::load(file, &name("conv.3"), [16, 64], [2, 2], 0)?,
                Conv::load(file, &name("conv.5"), [64, CHANNELS], [1, 2], 0)?,
            ],
            depth: transposed(&file.floats(&next("depthwise_conv.weight"), CHANNELS, 49)?, CHANNELS),
            depth_bias: file.floats(&next("depthwise_conv.bias"), CHANNELS, 1)?,
            widen,
            widen_bias,
            narrow,
            narrow_bias,
            out: Linear::of_matrix(out, file.floats(&name("out.bias"), width, 1)?),
        })
    }

    /// 7x7 convolution과, channel을 넓혔다가 줄이는 두 층. 입력을 더한다.
    ///
    /// # Safety
    /// [`Conv::run`]과 같다.
    pub unsafe fn mix(&self, worker: &Worker, x: Shared<f32>, count: usize, out: Shared<f32>) {
        let row = BANDS * CHANNELS;
        let mut wide = vec![0f32; self.widen_bias.len()];
        for frame in worker.chunks(count, STEP).flatten() {
            // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 자리가 다르다.
            let (x, out) = unsafe { (x.get(0..count * row), out.get_mut(frame * row..(frame + 1) * row)) };
            for (band, out) in out.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
                let mut mixed = [0f32; CHANNELS];
                mixed.copy_from_slice(&self.depth_bias);
                for (tap, weights) in self.depth.as_chunks::<CHANNELS>().0.iter().enumerate() {
                    let time = (frame + tap / 7).checked_sub(REACH).filter(|time| *time < count);
                    let from = (band + tap % 7).checked_sub(REACH).filter(|from| *from < BANDS);
                    if let (Some(time), Some(from)) = (time, from) {
                        vec::mul_add(&x[time * row + from * CHANNELS..][..CHANNELS], weights, &mut mixed);
                    }
                }
                vec::weighted_sum(&mixed, &self.widen, &mut wide);
                vec::add(&self.widen_bias, &mut wide);
                swash(&mut wide);
                vec::weighted_sum(&wide, &self.narrow, out);
                vec::add(&self.narrow_bias, out);
                vec::add(&x[frame * row + band * CHANNELS..][..CHANNELS], out);
            }
        }
        worker.barrier();
    }
}
