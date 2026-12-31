//! 순수 Rust 구현. 시험에서 어셈블리의 기준이고, SIMD를 쓸 수 없는 CPU에서 실행된다.
//!
//! 본문은 모두 `inline(always)`라서 `x86.rs`가 같은 본문을 AVX2로 컴파일해 쓴다.

use super::{
    packed::{BLOCK, PANEL, Packing},
    vec::f16_to_f32,
};

/// 지수 함수와 그것으로 만든 함수의 상수. `arm64.rs`의 어셈블리가 이 순서로 읽는다.
#[repr(C, align(16))]
pub struct Constants {
    /// 1 / ln 2, ln 2의 위쪽, ln 2의 아래쪽, 1. ln 2를 나누어 빼면 큰 x에서도 나머지가 정확하다.
    pub reduce: [f32; 4],
    /// `exp(r) = 1 + r + r²·p(r)`, |r| <= ln 2 / 2. 최대 상대 오차를 줄이도록 맞춘 계수다(3.1e-9).
    pub exp: [f32; 5],
    /// 결과가 f32의 범위를 벗어나기 시작하는 x.
    pub low: f32,
    pub high: f32,
    /// 이보다 작은 |x|에서는 `1 - 2 / (exp(2x) + 1)`의 유효 숫자가 줄어들어 다항식을 쓴다.
    pub tanh_split: f32,
    /// `tanh(x) = x + x³·p(x²)`. 계수를 맞춘 방법은 `exp`와 같다(4.4e-9).
    pub tanh: [f32; 5],
    /// `t = 1 / (1 + gelu_t·|x|)`로 두면 정규분포의 꼬리 확률이 `exp(-x²/2)·t·p(t)`다(1.5e-7).
    pub gelu_t: f32,
    pub half: f32,
    /// `gelu_tanh`의 `2·sqrt(2 / pi)`.
    pub gelu_tanh_scale: f32,
    pub gelu: [f32; 8],
    pub gelu_tanh_cube: f32,
}

pub static CONSTANTS: Constants = Constants {
    reduce: [std::f32::consts::LOG2_E, 0.693_359_4, -2.121_944_4e-4, 1.0],
    exp: [0.499_999_94, 0.166_665_2, 0.041_668_393, 0.008_368_781, 0.001_381_446_7],
    low: -104.0,
    high: 89.0,
    tanh_split: 0.625,
    tanh: [-0.333_332_8, 0.133_314_42, -0.053_739_715, 0.020_639_088, -0.005_704_987_3],
    gelu_t: 0.3,
    half: 0.5,
    gelu_tanh_scale: 1.595_769_2,
    gelu: [
        0.119_629_3,
        0.120_753_96,
        0.099_913_49,
        0.128_561_63,
        -0.053_683_642,
        0.206_353_5,
        -0.157_203_08,
        0.035_674_773,
    ],
    gelu_tanh_cube: 0.044_715,
};

/// 가장 큰 절댓값이 이보다 작은 block은 0으로 본다. 역수가 무한대가 되는 것을 막는다.
pub const TINY: f32 = 1e-30;

#[inline(always)]
pub unsafe fn quantize(
    blocks: usize,
    x: *const f32,
    scale: *mut u8,
    values: *mut u8,
    group_step: usize,
    block_step: usize,
) {
    for block in 0..blocks {
        // SAFETY: 부르는 쪽이 block마다 f32 32개를 읽고, 배율 4바이트와 8바이트 묶음 4개를 쓸 수 있음을 보장한다.
        unsafe {
            let x = &*x.add(block * BLOCK).cast::<[f32; BLOCK]>();
            let mut lanes = [0f32; 8];
            for x in x.as_chunks::<8>().0 {
                for (max, x) in lanes.iter_mut().zip(x) {
                    *max = max.max(x.abs());
                }
            }
            let max = lanes.into_iter().fold(0f32, f32::max);
            let (by, inverse) = if max < TINY { (0.0, 0.0) } else { (max / 127.0, 127.0 / max) };
            scale.add(block * block_step).cast::<f32>().write_unaligned(by);
            let mut out = [0i8; BLOCK];
            for (out, x) in out.iter_mut().zip(x) {
                *out = (x * inverse).round_ties_even() as i32 as i8;
            }
            for group in 0..4 {
                let to = values.add(block * block_step + group * group_step);
                to.copy_from_nonoverlapping(out.as_ptr().cast::<u8>().add(group * 8), 8);
            }
        }
    }
}

#[inline(always)]
pub unsafe fn mul1(packing: Packing, blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    let head = if packing == Packing::Q8 { 4 } else { 8 };
    let mut sums = [0f32; PANEL];
    for block in 0..blocks {
        // SAFETY: 부르는 쪽이 `blocks`개의 block을 보장한다.
        let (panel, x) = unsafe {
            (
                std::slice::from_raw_parts(panel.add(block * packing.block()), packing.block()),
                std::slice::from_raw_parts(x.add(block * (head + BLOCK)), head + BLOCK),
            )
        };
        let float = |at: usize| f32::from_le_bytes([x[at], x[at + 1], x[at + 2], x[at + 3]]);
        for (row, sum) in sums.iter_mut().enumerate() {
            let lane = packing.read(panel, row);
            let dot: i32 = lane.values.iter().zip(&x[head..]).map(|(w, x)| i32::from(*w) * i32::from(*x as i8)).sum();
            *sum = (dot as f32).mul_add(f16_to_f32(lane.scale) * float(0), *sum);
            match packing {
                Packing::Q4 => *sum = f16_to_f32(lane.least).mul_add(float(4), *sum),
                Packing::S4 => *sum = f16_to_f32(lane.scale).mul_add(float(4), *sum),
                _ => {}
            }
        }
    }
    // SAFETY: 출력은 f32 8개다.
    unsafe { out.cast::<[f32; PANEL]>().write_unaligned(sums) };
}

/// 16개 lane의 합. 더하는 순서가 어셈블리와 같다.
#[inline(always)]
fn fold(lanes: &[f32; 16]) -> f32 {
    let four: [f32; 4] = std::array::from_fn(|i| (lanes[i] + lanes[i + 4]) + (lanes[i + 8] + lanes[i + 12]));
    (four[0] + four[1]) + (four[2] + four[3])
}

#[inline(always)]
pub unsafe fn dot4<T: Copy>(
    count: usize,
    rows: *const T,
    step: usize,
    x: *const f32,
    out: *mut f32,
    get: impl Fn(T) -> f32,
) {
    for row in 0..4 {
        let mut lanes = [0f32; 16];
        for i in 0..count {
            // SAFETY: 행과 벡터는 원소가 `count * 16`개다.
            let (a, x) = unsafe {
                (
                    &*rows.byte_add(row * step).add(i * 16).cast::<[T; 16]>(), //
                    &*x.add(i * 16).cast::<[f32; 16]>(),
                )
            };
            for lane in 0..16 {
                lanes[lane] = get(a[lane]).mul_add(x[lane], lanes[lane]);
            }
        }
        // SAFETY: 출력은 4개다.
        unsafe { *out.add(row) = fold(&lanes) };
    }
}

#[inline(always)]
pub unsafe fn axpy4<T: Copy>(
    count: usize,
    rows: *const T,
    step: usize,
    weights: *const f32,
    out: *mut f32,
    get: impl Fn(T) -> f32,
) {
    // SAFETY: 가중치는 4개다.
    let weights = unsafe { *weights.cast::<[f32; 4]>() };
    for i in 0..count {
        // SAFETY: 행과 출력은 원소가 `count * 8`개다.
        let out = unsafe { &mut *out.add(i * 8).cast::<[f32; 8]>() };
        for (row, weight) in weights.into_iter().enumerate() {
            // SAFETY: 위와 같다.
            let a = unsafe { &*rows.byte_add(row * step).add(i * 8).cast::<[T; 8]>() };
            for lane in 0..8 {
                out[lane] = get(a[lane]).mul_add(weight, out[lane]);
            }
        }
    }
}

#[inline(always)]
pub unsafe fn gemm(depth: usize, a: *const f32, b: *const f32, out: *mut f32, step: usize) {
    let mut sums = [[0f32; 12]; 8];
    for k in 0..depth {
        // SAFETY: A는 깊이마다 8개, B는 12개다.
        let (a, b) = unsafe { (&*a.add(k * 8).cast::<[f32; 8]>(), &*b.add(k * 12).cast::<[f32; 12]>()) };
        for (sums, a) in sums.iter_mut().zip(a) {
            for (sum, b) in sums.iter_mut().zip(b) {
                *sum = a.mul_add(*b, *sum);
            }
        }
    }
    for (row, sums) in sums.iter().enumerate() {
        // SAFETY: 출력의 행마다 12개다.
        let out = unsafe { &mut *out.byte_add(row * step).cast::<[f32; 12]>() };
        for (out, sum) in out.iter_mut().zip(sums) {
            *out += sum;
        }
    }
}

#[inline(always)]
pub unsafe fn depthwise(length: usize, x: *const f32, x_step: usize, w: *const f32, w_step: usize, out: *mut f32) {
    let mut sums = [0f32; 32];
    for k in 0..length {
        // SAFETY: 시점마다 채널이 32개다.
        let (x, w) = unsafe {
            (
                &*x.byte_add(k * x_step).cast::<[f32; 32]>(), //
                &*w.byte_add(k * w_step).cast::<[f32; 32]>(),
            )
        };
        for lane in 0..32 {
            sums[lane] = x[lane].mul_add(w[lane], sums[lane]);
        }
    }
    // SAFETY: 출력은 32개다.
    unsafe { out.cast::<[f32; 32]>().write_unaligned(sums) };
}

#[inline(always)]
pub fn exp(x: f32) -> f32 {
    let c = &CONSTANTS;
    let x = x.max(c.low).min(c.high);
    let n = (x * c.reduce[0]).round_ties_even();
    let r = (-n).mul_add(c.reduce[1], x);
    let r = (-n).mul_add(c.reduce[2], r);
    let mut p = c.exp[4];
    for k in (0..4).rev() {
        p = p.mul_add(r, c.exp[k]);
    }
    let y = p.mul_add(r * r, r) + 1.0;
    // 2^n을 두 번에 나누어 곱하면 결과가 비정규 수이거나 무한대여도 중간 값은 정규 수다.
    // SAFETY: x를 위에서 잘랐으므로 n은 -150과 129 사이의 정수다. NaN은 `max`가 `low`로 바꾼다.
    let n: i32 = unsafe { n.to_int_unchecked() };
    let first = n >> 1;
    y * f32::from_bits(((first + 127) << 23) as u32) * f32::from_bits(((n - first + 127) << 23) as u32)
}

#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    1.0 / (exp(-x) + 1.0)
}

#[inline(always)]
pub fn silu(x: f32) -> f32 {
    x * sigmoid(x)
}

#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    let c = &CONSTANTS;
    let a = x.abs();
    let large = 1.0 - 2.0 / (exp(a + a) + 1.0);
    let square = a * a;
    let mut p = c.tanh[4];
    for k in (0..4).rev() {
        p = p.mul_add(square, c.tanh[k]);
    }
    let small = p.mul_add(square * a, a);
    (if a < c.tanh_split { small } else { large }).copysign(x)
}

#[inline(always)]
pub fn gelu(x: f32) -> f32 {
    let c = &CONSTANTS;
    let a = x.abs();
    let t = 1.0 / a.mul_add(c.gelu_t, 1.0);
    let mut p = c.gelu[7];
    for k in (0..7).rev() {
        p = p.mul_add(t, c.gelu[k]);
    }
    let tail = exp(-(a * a * c.half)) * (p * t);
    (-a).mul_add(tail, x.max(0.0))
}

#[inline(always)]
pub fn gelu_tanh(x: f32) -> f32 {
    let c = &CONSTANTS;
    x * sigmoid((x * x * c.gelu_tanh_cube).mul_add(x, x) * c.gelu_tanh_scale)
}

#[inline(always)]
pub unsafe fn unary(count: usize, x: *const f32, out: *mut f32, f: impl Fn(f32) -> f32) {
    // 입력과 출력이 겹칠 수 있으므로, 묶음을 배열에 옮겨 두어야 컴파일러가 여러 값을 한꺼번에 계산한다.
    for i in 0..count {
        // SAFETY: 입력과 출력은 `count * 16`개다.
        let mut values = unsafe { x.add(i * 16).cast::<[f32; 16]>().read_unaligned() };
        for value in &mut values {
            *value = f(*value);
        }
        // SAFETY: 위와 같다.
        unsafe { out.add(i * 16).cast::<[f32; 16]>().write_unaligned(values) };
    }
}

#[inline(always)]
pub unsafe fn exp_sum(count: usize, x: *mut f32, max: f32, scale: f32) -> f32 {
    let mut lanes = [0f32; 4];
    for i in 0..count {
        // SAFETY: 값은 `count * 16`개다.
        let mut values = unsafe { x.add(i * 16).cast::<[f32; 16]>().read_unaligned() };
        for value in &mut values {
            *value = exp((*value - max) * scale);
        }
        for four in values.as_chunks::<4>().0 {
            for (sum, value) in lanes.iter_mut().zip(four) {
                *sum += value;
            }
        }
        // SAFETY: 위와 같다.
        unsafe { x.add(i * 16).cast::<[f32; 16]>().write_unaligned(values) };
    }
    (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
}

/// 본문을 부르는 `extern "C"` 함수를 만든다.
macro_rules! export {
    ([$(#[$feature:meta])*] $f:ident($($a:ident: $t:ty),*) $(-> $r:ty)? $code:block) => {{
        $(#[$feature])*
        unsafe extern "C" fn $f($($a: $t),*) $(-> $r)? {
            // SAFETY: 조건은 `Cpu`의 각 칸에 있고 부르는 쪽이 지킨다.
            unsafe { $code }
        }
        $f
    }};
}
#[cfg(target_arch = "x86_64")]
pub(super) use export;

/// 본문을 `Cpu`의 표에 넣는다. `$feature`가 있으면 그 명령어로 컴파일한다.
macro_rules! table {
    ($vis:vis $table:ident, $name:literal, $mul1:path, $mul1_q4:path, $mul1_s4:path, $(#[$feature:meta])*) => {
        $vis static $table: $crate::kernels::cpu::Cpu = {
            use $crate::kernels::{scalar as body, vec};
            $crate::kernels::cpu::Cpu {
                name: $name,
                quantize: export!([$(#[$feature])*] quantize(n: usize, x: *const f32, s: *mut u8, v: *mut u8, g: usize, b: usize) {
                    body::quantize(n, x, s, v, g, b)
                }),
                mul1: export!([$(#[$feature])*] mul1(n: usize, w: *const u8, x: *const u8, out: *mut f32) { $mul1(n, w, x, out) }),
                mul4: None,
                mul1_q4: export!([$(#[$feature])*] mul1_q4(n: usize, w: *const u8, x: *const u8, out: *mut f32) {
                    $mul1_q4(n, w, x, out)
                }),
                mul4_q4: None,
                mul1_s4: export!([$(#[$feature])*] mul1_s4(n: usize, w: *const u8, x: *const u8, out: *mut f32) {
                    $mul1_s4(n, w, x, out)
                }),
                mul4_s4: None,
                dot4: export!([$(#[$feature])*] dot4(n: usize, a: *const f32, step: usize, x: *const f32, out: *mut f32) {
                    body::dot4(n, a, step, x, out, |a| a)
                }),
                dot4_f16: export!([$(#[$feature])*] dot4_f16(n: usize, a: *const u16, step: usize, x: *const f32, out: *mut f32) {
                    body::dot4(n, a, step, x, out, |a| vec::f16_to_f32(a))
                }),
                axpy4: export!([$(#[$feature])*] axpy4(n: usize, a: *const f32, step: usize, w: *const f32, out: *mut f32) {
                    body::axpy4(n, a, step, w, out, |a| a)
                }),
                axpy4_f16: export!([$(#[$feature])*] axpy4_f16(n: usize, a: *const u16, step: usize, w: *const f32, out: *mut f32) {
                    body::axpy4(n, a, step, w, out, |a| vec::f16_to_f32(a))
                }),
                gemm: export!([$(#[$feature])*] gemm(k: usize, a: *const f32, b: *const f32, out: *mut f32, step: usize) {
                    body::gemm(k, a, b, out, step)
                }),
                depthwise: export!([$(#[$feature])*] depthwise(k: usize, x: *const f32, xs: usize, w: *const f32, ws: usize, out: *mut f32) {
                        body::depthwise(k, x, xs, w, ws, out)
                    }
                ),
                exp: export!([$(#[$feature])*] exp(n: usize, x: *const f32, out: *mut f32) { body::unary(n, x, out, |x| body::exp(x)) }),
                sigmoid: export!([$(#[$feature])*] sigmoid(n: usize, x: *const f32, out: *mut f32) {
                    body::unary(n, x, out, |x| body::sigmoid(x))
                }),
                silu: export!([$(#[$feature])*] silu(n: usize, x: *const f32, out: *mut f32) { body::unary(n, x, out, |x| body::silu(x)) }),
                tanh: export!([$(#[$feature])*] tanh(n: usize, x: *const f32, out: *mut f32) { body::unary(n, x, out, |x| body::tanh(x)) }),
                gelu: export!([$(#[$feature])*] gelu(n: usize, x: *const f32, out: *mut f32) { body::unary(n, x, out, |x| body::gelu(x)) }),
                gelu_tanh: export!([$(#[$feature])*] gelu_tanh(n: usize, x: *const f32, out: *mut f32) {
                    body::unary(n, x, out, |x| body::gelu_tanh(x))
                }),
                exp_sum: export!([$(#[$feature])*] exp_sum(n: usize, x: *mut f32, max: f32, scale: f32) -> f32 {
                    body::exp_sum(n, x, max, scale)
                }),
                f16_to_f32: export!([$(#[$feature])*] f16_to_f32(n: usize, x: *const u16, out: *mut f32) {
                    for i in 0..n * 4 {
                        *out.add(i) = vec::f16_to_f32(*x.add(i));
                    }
                }),
                f32_to_f16: export!([$(#[$feature])*] f32_to_f16(n: usize, x: *const f32, out: *mut u16) {
                    for i in 0..n * 4 {
                        *out.add(i) = vec::f32_to_f16(*x.add(i));
                    }
                }),
            }
        };
    };
}
#[cfg(target_arch = "x86_64")]
pub(super) use table;

#[inline(always)]
unsafe fn mul1_q8(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { mul1(Packing::Q8, blocks, panel, x, out) };
}

#[inline(always)]
unsafe fn mul1_q4(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { mul1(Packing::Q4, blocks, panel, x, out) };
}

#[inline(always)]
unsafe fn mul1_s4(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { mul1(Packing::S4, blocks, panel, x, out) };
}

table!(pub SCALAR, "scalar", body::mul1_q8, body::mul1_q4, body::mul1_s4,);
