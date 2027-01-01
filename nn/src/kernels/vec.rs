//! f32 벡터 계산. 한 스레드에서 실행한다.

use super::cpu::{Cpu, Unary, cpu};

/// IEEE 754 half를 f32로 바꾼다. 모든 갈래를 계산한 뒤 고르므로 컴파일러가 벡터 명령어로 바꿀 수 있다.
#[inline(always)]
pub fn f16_to_f32(half: u16) -> f32 {
    let sign = u32::from(half & 0x8000) << 16;
    let rest = u32::from(half & 0x7fff) << 13;
    // 지수의 기준을 15에서 127로 옮긴다. 비정규 수는 f32의 뺄셈이 정규화한다.
    let normal = rest + (112 << 23);
    let special = rest + (224 << 23);
    let tiny = (f32::from_bits(rest + (113 << 23)) - f32::from_bits(113 << 23)).to_bits();
    let bits = if rest >= 31 << 23 {
        special
    } else if rest < 1 << 23 {
        tiny
    } else {
        normal
    };
    f32::from_bits(bits | sign)
}

/// 가장 가까운 IEEE 754 half로 바꾼다. 범위를 넘으면 무한대가 된다.
#[inline(always)]
pub fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = (bits >> 16) as u16 & 0x8000;
    let rest = bits & 0x7fff_ffff;
    let half = if rest > 0x7f80_0000 {
        0x7e00 | (rest >> 13) as u16 & 0x3ff
    } else if rest >= 0x4780_0000 {
        0x7c00
    } else if rest < 0x3880_0000 {
        // 0.5를 더하면 half의 비정규 수의 가장 작은 단위가 f32의 마지막 자리와 같아져 덧셈이 반올림한다.
        (f32::from_bits(rest) + 0.5).to_bits() as u16
    } else {
        let odd = (rest >> 13) & 1;
        ((rest - (112 << 23) + 0xfff + odd) >> 13) as u16
    };
    half | sign
}

/// 배열 전체를 half에서 f32로 바꾼다.
pub fn widen(x: &[u16], out: &mut [f32]) {
    assert_eq!(x.len(), out.len());
    let whole = x.len() / 4 * 4;
    // SAFETY: 입력과 출력은 `whole`개 이상이다.
    unsafe { (cpu().f16_to_f32)(whole / 4, x.as_ptr(), out.as_mut_ptr()) };
    x[whole..].iter().zip(&mut out[whole..]).for_each(|(x, out)| *out = f16_to_f32(*x));
}

/// 배열 전체를 f32에서 half로 바꾼다.
pub fn narrow(x: &[f32], out: &mut [u16]) {
    assert_eq!(x.len(), out.len());
    let whole = x.len() / 4 * 4;
    // SAFETY: 입력과 출력은 `whole`개 이상이다.
    unsafe { (cpu().f32_to_f16)(whole / 4, x.as_ptr(), out.as_mut_ptr()) };
    x[whole..].iter().zip(&mut out[whole..]).for_each(|(x, out)| *out = f32_to_f16(*x));
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0.0f32; 16];
    let ((a, a_tail), (b, b_tail)) = (a.as_chunks::<16>(), b.as_chunks::<16>());
    let tail: f32 = a_tail.iter().zip(b_tail).map(|(a, b)| a * b).sum();
    for (a, b) in a.iter().zip(b) {
        for lane in 0..16 {
            sums[lane] += a[lane] * b[lane];
        }
    }
    sums.iter().sum::<f32>() + tail
}

/// `out += scale * x`
pub fn axpy(scale: f32, x: &[f32], out: &mut [f32]) {
    out.iter_mut().zip(x).for_each(|(out, x)| *out += scale * x);
}

/// `out += x`
pub fn add(x: &[f32], out: &mut [f32]) {
    out.iter_mut().zip(x).for_each(|(out, x)| *out += x);
}

/// `out[i] = dot(query, keys[i])`. `keys`는 `query`와 길이가 같은 행 `out.len()`개가 이어진 배열이다.
pub fn dots(query: &[f32], keys: &[f32], out: &mut [f32]) {
    dots_on(cpu().dot4, query, keys, |key| key, out);
}

/// [`dots`]와 같고 `keys`가 half다.
pub fn dots_f16(query: &[f32], keys: &[u16], out: &mut [f32]) {
    dots_on(cpu().dot4_f16, query, keys, f16_to_f32, out);
}

fn dots_on<T: Copy>(
    dot4: unsafe extern "C" fn(usize, *const T, usize, *const f32, *mut f32),
    query: &[f32],
    keys: &[T],
    wide: impl Fn(T) -> f32,
    out: &mut [f32],
) {
    let width = query.len();
    assert_eq!(keys.len(), width * out.len());
    let whole = width / 16;
    // 행 `first`부터 네 행. `repeat`이면 같은 행을 네 번 읽는다.
    let four = |first: usize, repeat: bool| {
        let step = if repeat { 0 } else { width * size_of::<T>() };
        let mut sums = [0f32; 4];
        // SAFETY: 아래에서 있는 행만 넘기고, 행마다 `whole * 16`개를 읽는다.
        unsafe { dot4(whole, keys.as_ptr().add(first * width), step, query.as_ptr(), sums.as_mut_ptr()) };
        sums
    };
    for (group, out) in out.chunks_mut(4).enumerate() {
        let first = group * 4;
        if out.len() == 4 {
            out.copy_from_slice(&four(first, false));
        } else {
            out.iter_mut().enumerate().for_each(|(i, out)| *out = four(first + i, true)[0]);
        }
        for (i, out) in out.iter_mut().enumerate() {
            for k in whole * 16..width {
                *out = wide(keys[(first + i) * width + k]).mul_add(query[k], *out);
            }
        }
    }
}

/// `out = sum(weights[i] * rows[i])`. `rows`는 `out`과 길이가 같은 행 `weights.len()`개가 이어진 배열이다.
pub fn weighted_sum(weights: &[f32], rows: &[f32], out: &mut [f32]) {
    weighted_sum_on(cpu().axpy4, weights, rows, |value| value, out);
}

/// [`weighted_sum`]과 같고 `rows`가 half다.
pub fn weighted_sum_f16(weights: &[f32], rows: &[u16], out: &mut [f32]) {
    weighted_sum_on(cpu().axpy4_f16, weights, rows, f16_to_f32, out);
}

fn weighted_sum_on<T: Copy>(
    axpy4: unsafe extern "C" fn(usize, *const T, usize, *const f32, *mut f32),
    weights: &[f32],
    rows: &[T],
    wide: impl Fn(T) -> f32,
    out: &mut [f32],
) {
    let width = out.len();
    assert_eq!(rows.len(), width * weights.len());
    out.fill(0.0);
    let whole = width / 8;
    for (group, weights) in weights.chunks(4).enumerate() {
        let first = group * 4;
        let mut add = |first: usize, step: usize, four: [f32; 4]| {
            // SAFETY: 있는 행만 넘기고, 행마다 `whole * 8`개를 읽는다. 출력도 그만큼 있다.
            unsafe { axpy4(whole, rows.as_ptr().add(first * width), step, four.as_ptr(), out.as_mut_ptr()) };
        };
        if let Ok(four) = <[f32; 4]>::try_from(weights) {
            add(first, width * size_of::<T>(), four);
        } else {
            // 네 행이 안 되면 같은 행을 네 번 읽고 나머지 가중치를 0으로 둔다.
            weights.iter().enumerate().for_each(|(i, weight)| add(first + i, 0, [*weight, 0.0, 0.0, 0.0]));
        }
        for (i, weight) in weights.iter().enumerate() {
            for k in whole * 8..width {
                out[k] = wide(rows[(first + i) * width + k]).mul_add(*weight, out[k]);
            }
        }
    }
}

/// `out = x / sqrt(mean(x^2) + eps) * weight`
pub fn rms_norm(x: &[f32], weight: &[f32], eps: f32, out: &mut [f32]) {
    let scale = 1.0 / (dot(x, x) / x.len() as f32 + eps).sqrt();
    out.iter_mut().zip(x).zip(weight).for_each(|((out, x), weight)| *out = x * scale * weight);
}

/// `out = (x - mean(x)) / sqrt(variance(x) + eps) * weight + bias`
pub fn layer_norm(x: &[f32], weight: &[f32], bias: &[f32], eps: f32, out: &mut [f32]) {
    let sum = |f: &dyn Fn(&[f32; 16], &mut [f32; 16]), tail: &dyn Fn(f32) -> f32| {
        let mut sums = [0.0f32; 16];
        let (whole, rest) = x.as_chunks::<16>();
        whole.iter().for_each(|x| f(x, &mut sums));
        sums.iter().sum::<f32>() + rest.iter().map(|x| tail(*x)).sum::<f32>()
    };
    let count = x.len() as f32;
    let mean = sum(&|x, sums| sums.iter_mut().zip(x).for_each(|(sum, x)| *sum += x), &|x| x) / count;
    let square = |x: f32| (x - mean) * (x - mean);
    let variance = sum(&|x, sums| sums.iter_mut().zip(x).for_each(|(sum, x)| *sum += square(*x)), &square) / count;
    let scale = 1.0 / (variance + eps).sqrt();
    for (((out, x), weight), bias) in out.iter_mut().zip(x).zip(weight).zip(bias) {
        *out = (x - mean) * scale * weight + bias;
    }
}

/// `x = softmax(x * scale)`. 값이 `-inf`인 자리는 0이 된다.
pub fn softmax(x: &mut [f32], scale: f32) {
    softmax_on(cpu(), x, scale);
}

pub(super) fn softmax_on(cpu: &Cpu, x: &mut [f32], scale: f32) {
    let mut lanes = [f32::NEG_INFINITY; 16];
    let (whole, rest) = x.as_chunks::<16>();
    whole.iter().for_each(|x| lanes.iter_mut().zip(x).for_each(|(max, x)| *max = max.max(*x)));
    let max = lanes.iter().chain(rest).copied().fold(f32::NEG_INFINITY, f32::max);

    let (whole, rest) = x.as_chunks_mut::<16>();
    // SAFETY: `whole`은 값 16개 묶음 `whole.len()`개다.
    let mut sum = unsafe { (cpu.exp_sum)(whole.len(), whole.as_mut_ptr().cast(), max, scale) };
    if !rest.is_empty() {
        let mut last = [f32::NEG_INFINITY; 16];
        last[..rest.len()].copy_from_slice(rest);
        // SAFETY: `last`는 묶음 하나다.
        sum += unsafe { (cpu.exp_sum)(1, last.as_mut_ptr(), max, scale) };
        rest.copy_from_slice(&last[..rest.len()]);
    }
    let inverse = 1.0 / sum;
    x.iter_mut().for_each(|value| *value *= inverse);
}

/// `ln(sum(exp(x)))`
pub fn log_sum_exp(x: &[f32]) -> f32 {
    let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    max + x.iter().map(|value| (value - max).exp()).sum::<f32>().ln()
}

/// `gate = silu(gate) * up`
pub fn swiglu(gate: &mut [f32], up: &[f32]) {
    silu(gate);
    gate.iter_mut().zip(up).for_each(|(gate, up)| *gate *= up);
}

/// `x = f(x)`. 16개가 안 되는 나머지는 0으로 채운 묶음 하나로 계산한다.
fn apply(kernel: Unary, x: &mut [f32]) {
    let (whole, rest) = x.as_chunks_mut::<16>();
    let start = whole.as_mut_ptr().cast::<f32>();
    // SAFETY: `whole`은 값 16개 묶음 `whole.len()`개다. 입력과 출력이 같아도 된다.
    unsafe { kernel(whole.len(), start, start) };
    if !rest.is_empty() {
        let mut last = [0f32; 16];
        last[..rest.len()].copy_from_slice(rest);
        // SAFETY: `last`는 묶음 하나다.
        unsafe { kernel(1, last.as_ptr(), last.as_mut_ptr()) };
        rest.copy_from_slice(&last[..rest.len()]);
    }
}

pub fn exp(x: &mut [f32]) {
    apply(cpu().exp, x);
}

pub fn sigmoid(x: &mut [f32]) {
    apply(cpu().sigmoid, x);
}

/// `x = x * sigmoid(x)`
pub fn silu(x: &mut [f32]) {
    apply(cpu().silu, x);
}

pub fn tanh(x: &mut [f32]) {
    apply(cpu().tanh, x);
}

/// 정규분포의 누적 확률로 정의한 GELU. PyTorch의 기본값이다.
pub fn gelu(x: &mut [f32]) {
    apply(cpu().gelu, x);
}

/// tanh로 근사한 GELU. PyTorch의 `approximate="tanh"`다.
pub fn gelu_tanh(x: &mut [f32]) {
    apply(cpu().gelu_tanh, x);
}

/// `x = x * sigmoid(gate)`. `gate`에는 sigmoid를 구한 값이 남는다.
pub fn glu(x: &mut [f32], gate: &mut [f32]) {
    sigmoid(gate);
    x.iter_mut().zip(gate).for_each(|(x, gate)| *x *= *gate);
}

/// `out += x * y`
pub fn mul_add(x: &[f32], y: &[f32], out: &mut [f32]) {
    out.iter_mut().zip(x).zip(y).for_each(|((out, x), y)| *out += x * y);
}

/// 가장 큰 값의 위치. 같은 값이면 앞의 것이다.
pub fn argmax(x: &[f32]) -> usize {
    // 묶음마다 최댓값을 먼저 구하고, 가장 큰 값이 나온 묶음에서만 위치를 찾는다.
    let mut best = (f32::NEG_INFINITY, 0);
    for (index, x) in x.chunks(64).enumerate() {
        let max = if let Ok(x) = <&[f32; 64]>::try_from(x) {
            let mut lanes = [f32::NEG_INFINITY; 16];
            for x in x.as_chunks::<16>().0 {
                lanes.iter_mut().zip(x).for_each(|(max, x)| *max = max.max(*x));
            }
            lanes.into_iter().fold(f32::NEG_INFINITY, f32::max)
        } else {
            x.iter().copied().fold(f32::NEG_INFINITY, f32::max)
        };
        if max > best.0 {
            best = (max, index * 64);
        }
    }
    x[best.1..].iter().take(64).position(|value| *value == best.0).map_or(0, |offset| best.1 + offset)
}

#[cfg(test)]
pub(super) mod tests {
    use super::{super::cpu::available, *};

    /// 시험 입력을 만드는 난수(xorshift).
    pub struct Random(pub u64);

    impl Random {
        pub fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 16
        }

        pub fn unit(&mut self) -> f32 {
            (self.next() & 0xff_ffff) as f32 / 16_777_216.0
        }

        /// 표준편차가 1에 가까운 값.
        pub fn normal(&mut self) -> f32 {
            (0..12).map(|_| self.unit()).sum::<f32>() - 6.0
        }
    }

    fn inputs() -> Vec<f32> {
        let mut x: Vec<f32> = (-120_000..120_000).map(|i| i as f32 * 1e-3).collect();
        x.extend((-1000..1000).map(|i| i as f32 * 1e-6));
        x.extend([0.0, -0.0, 1e-40, -1e-40, 1e30, -1e30]);
        x.resize(x.len().next_multiple_of(16), 0.5);
        x
    }

    /// 결과가 모든 구현에서 같고, f64로 계산한 값과의 차이가 `relative`와 `absolute` 안인지 확인한다.
    fn check(name: &str, get: fn(&Cpu) -> Unary, exact: fn(f64) -> f64, range: f32, relative: f64, absolute: f64) {
        let x = inputs();
        let mut results = Vec::new();
        for cpu in available() {
            let mut out = vec![0f32; x.len()];
            // SAFETY: 길이는 16의 배수다.
            unsafe { get(cpu)(x.len() / 16, x.as_ptr(), out.as_mut_ptr()) };
            results.push((cpu.name, out));
        }
        let (_, expected) = results.last().unwrap();
        for (cpu, out) in &results {
            for ((x, a), b) in x.iter().zip(out).zip(expected) {
                assert_eq!(a.to_bits(), b.to_bits(), "{name} on {cpu} at {x}: {a} {b}");
            }
        }
        let mut worst = (0.0, 0.0);
        for (x, y) in x.iter().zip(expected).filter(|(x, _)| x.abs() <= range) {
            let exact = exact(f64::from(*x));
            let error = (f64::from(*y) - exact).abs();
            assert!(error <= relative * exact.abs() + absolute, "{name}({x}) = {y}, exact {exact}");
            if exact.abs() > 1e-30 && error / exact.abs() > worst.0 {
                worst = (error / exact.abs(), *x);
            }
        }
        println!("{name}: worst relative error {:.2e} at {}", worst.0, worst.1);
    }

    /// 급수와 연분수로 구한 정규분포의 누적 확률.
    fn normal_cdf(x: f64) -> f64 {
        let a = x.abs();
        let density = (-a * a / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt();
        let tail = if a < 3.0 {
            let (mut term, mut sum) = (a, a);
            for k in 1..100 {
                term *= a * a / f64::from(2 * k + 1);
                sum += term;
            }
            0.5 - density * sum
        } else {
            density / (a + (1..200).rev().fold(0.0, |f, k| f64::from(k) / (a + f)))
        };
        if x > 0.0 { 1.0 - tail } else { tail }
    }

    #[test]
    fn exponentials() {
        check("exp", |cpu| cpu.exp, f64::exp, 87.0, 2e-7, 0.0);
        check("sigmoid", |cpu| cpu.sigmoid, |x| 1.0 / (1.0 + (-x).exp()), 87.0, 3e-7, 0.0);
        check("silu", |cpu| cpu.silu, |x| x / (1.0 + (-x).exp()), 80.0, 4e-7, 1e-44);
        check("tanh", |cpu| cpu.tanh, f64::tanh, 1e30, 3e-7, 1e-44);
        check("gelu", |cpu| cpu.gelu, |x| x * normal_cdf(x), 120.0, 1e-6, 5e-7);
        let gelu_tanh =
            |x: f64| x / (1.0 + (-2.0 * (2.0 / std::f64::consts::PI).sqrt() * (x + 0.044715 * x * x * x)).exp());
        check("gelu_tanh", |cpu| cpu.gelu_tanh, gelu_tanh, 120.0, 1e-6, 5e-7);
    }

    #[test]
    fn softmax_sums_to_one_and_drops_masked_values() {
        let mut random = Random(3);
        for length in [1, 3, 4, 5, 16, 1500, 51_867] {
            let mut x: Vec<f32> = (0..length).map(|_| random.normal() * 5.0).collect();
            if length > 3 {
                x[length - 2] = f32::NEG_INFINITY;
            }
            let exact: Vec<f64> = x.iter().map(|x| (f64::from(*x) * f64::from(0.7f32)).exp()).collect();
            let sum: f64 = exact.iter().sum();
            let results: Vec<_> = available()
                .into_iter()
                .map(|cpu| {
                    let mut x = x.clone();
                    softmax_on(cpu, &mut x, 0.7);
                    x
                })
                .collect();
            assert!(results.iter().all(|x| x == results.last().unwrap()));
            for (y, exact) in results[0].iter().zip(&exact) {
                assert!((f64::from(*y) - exact / sum).abs() < 3e-5 * (exact / sum) + 1e-12, "{y} {}", exact / sum);
            }
            assert!(length < 4 || results[0][length - 2] == 0.0);
        }
    }

    #[test]
    fn half_precision_matches_the_definition() {
        let all: Vec<u16> = (0..=u16::MAX).collect();
        for cpu in available() {
            let mut wide = vec![0f32; all.len()];
            let mut back = vec![0u16; all.len()];
            // SAFETY: 길이는 65536이다.
            unsafe {
                (cpu.f16_to_f32)(all.len() / 4, all.as_ptr(), wide.as_mut_ptr());
                (cpu.f32_to_f16)(all.len() / 4, wide.as_ptr(), back.as_mut_ptr());
            }
            for (bits, x) in all.iter().zip(&wide) {
                let (exponent, fraction) = (i32::from(bits >> 10 & 31), f32::from(bits & 1023));
                let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
                let expected = match exponent {
                    0 => fraction * 2f32.powi(-24),
                    31 if fraction == 0.0 => f32::INFINITY,
                    31 => f32::NAN,
                    _ => (1024.0 + fraction) * 2f32.powi(exponent - 25),
                };
                assert!(*x == sign * expected || x.is_nan() && expected.is_nan(), "{}: {bits:#x}", cpu.name);
                assert!(x.is_nan() || back[usize::from(*bits)] == *bits, "{}: {bits:#x}", cpu.name);
            }
            let mut random = Random(4);
            for _ in 0..100_000 {
                let x = f32::from_bits(random.next() as u32);
                let mut out = [0u16; 4];
                // SAFETY: 벡터 하나다.
                unsafe { (cpu.f32_to_f16)(1, [x; 4].as_ptr(), out.as_mut_ptr()) };
                assert!(x.is_nan() || out[0] == f32_to_f16(x), "{}: {x}", cpu.name);
            }
        }
    }

    #[test]
    fn norms() {
        let mut random = Random(5);
        for length in [1, 15, 16, 1280, 1283] {
            let x: Vec<f32> = (0..length).map(|_| random.normal() * 3.0 + 1.0).collect();
            let scale: Vec<f32> = (0..length).map(|_| random.normal()).collect();
            let bias: Vec<f32> = (0..length).map(|_| random.normal()).collect();
            let wide = |x: &f32| f64::from(*x);
            let mean = x.iter().map(wide).sum::<f64>() / length as f64;
            let variance = x.iter().map(|x| (wide(x) - mean).powi(2)).sum::<f64>() / length as f64;
            let square = x.iter().map(|x| wide(x).powi(2)).sum::<f64>() / length as f64;
            let (mut layer, mut rms) = (vec![0.0; length], vec![0.0; length]);
            layer_norm(&x, &scale, &bias, 1e-5, &mut layer);
            rms_norm(&x, &scale, 1e-6, &mut rms);
            for i in 0..length {
                let exact = (wide(&x[i]) - mean) / (variance + 1e-5).sqrt() * wide(&scale[i]) + wide(&bias[i]);
                assert!((wide(&layer[i]) - exact).abs() < 2e-5, "{length} {i}: {} {exact}", layer[i]);
                let exact = wide(&x[i]) / (square + 1e-6).sqrt() * wide(&scale[i]);
                assert!((wide(&rms[i]) - exact).abs() < 2e-5);
            }
        }
    }

    #[test]
    fn attention_matches_the_definition() {
        let mut random = Random(7);
        for (count, width) in [(1, 1), (3, 16), (4, 64), (9, 37), (31, 80), (5, 7), (64, 128)] {
            let mut values = |len: usize| (0..len).map(|_| random.normal()).collect::<Vec<_>>();
            let (rows, query, weights) = (values(count * width), values(width), values(count));
            let mut halves = vec![0u16; rows.len()];
            narrow(&rows, &mut halves);
            let mut wide = vec![0f32; rows.len()];
            widen(&halves, &mut wide);
            for (half, rows) in [(false, &rows), (true, &wide)] {
                let mut results = Vec::new();
                for cpu in available() {
                    let (mut dots, mut sums) = (vec![0f32; count], vec![9f32; width]);
                    if half {
                        dots_on(cpu.dot4_f16, &query, &halves, f16_to_f32, &mut dots);
                        weighted_sum_on(cpu.axpy4_f16, &weights, &halves, f16_to_f32, &mut sums);
                    } else {
                        dots_on(cpu.dot4, &query, rows, |key| key, &mut dots);
                        weighted_sum_on(cpu.axpy4, &weights, rows, |value| value, &mut sums);
                    }
                    results.push((dots, sums));
                }
                assert!(results.iter().all(|result| *result == results[0]));
                let (dots, sums) = &results[0];
                for (row, value) in rows.chunks(width).zip(dots) {
                    let exact: f64 = row.iter().zip(&query).map(|(a, b)| f64::from(*a) * f64::from(*b)).sum();
                    assert!((f64::from(*value) - exact).abs() < 1e-4);
                }
                for (k, value) in sums.iter().enumerate() {
                    let exact: f64 = (0..count).map(|i| f64::from(rows[i * width + k]) * f64::from(weights[i])).sum();
                    assert!((f64::from(*value) - exact).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn argmax_returns_the_first_of_equal_values() {
        let mut random = Random(8);
        for length in [1, 63, 64, 65, 1000] {
            let mut x: Vec<f32> = (0..length).map(|_| random.unit()).collect();
            for at in [length - 1, length / 2, 0] {
                x[at] = 2.0;
                assert_eq!(argmax(&x), at);
            }
        }
        assert_eq!(argmax(&[f32::NEG_INFINITY; 3]), 0);
    }

    #[test]
    fn half_floats() {
        for (half, value) in [(0x3c00, 1.0), (0xc000, -2.0), (0x0001, 5.960_464_5e-8), (0x7bff, 65504.0), (0, 0.0)] {
            assert_eq!(f16_to_f32(half), value);
        }
        assert_eq!(f16_to_f32(0xfc00), f32::NEG_INFINITY);
        assert!(f16_to_f32(0x7e00).is_nan());
    }
}
