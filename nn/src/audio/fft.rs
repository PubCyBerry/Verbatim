//! 실수 신호의 FFT. 길이가 같은 신호 여러 개를 벡터의 칸마다 하나씩 넣고 한꺼번에 변환한다.
//!
//! 레지스터 안에서 값의 순서를 바꾸는 명령이 필요 없어, 길이와 상관없이 모든 칸을 계산에 쓴다.

use std::f64::consts::PI;

use super::simd::Real;

#[derive(Clone, Copy, Default)]
pub struct Complex<V> {
    pub re: V,
    pub im: V,
}

impl<V: Real> Complex<V> {
    #[inline(always)]
    fn add(self, b: Self) -> Self {
        Self { re: self.re.add(b.re), im: self.im.add(b.im) }
    }

    #[inline(always)]
    fn sub(self, b: Self) -> Self {
        Self { re: self.re.sub(b.re), im: self.im.sub(b.im) }
    }

    #[inline(always)]
    fn mul(self, w: Self) -> Self {
        Self { re: self.re.mul(w.re).minus(self.im, w.im), im: self.re.mul(w.im).plus(self.im, w.re) }
    }

    #[inline(always)]
    fn scale(self, x: V) -> Self {
        Self { re: self.re.mul(x), im: self.im.mul(x) }
    }

    /// `self + b * x`
    #[inline(always)]
    fn plus(self, b: Self, x: V) -> Self {
        Self { re: self.re.plus(b.re, x), im: self.im.plus(b.im, x) }
    }

    /// `-i`를 곱한 값.
    #[inline(always)]
    fn turn(self) -> Self {
        Self { re: self.im, im: V::default().sub(self.re) }
    }
}

#[derive(Clone)]
struct Stage<V> {
    radix: usize,
    /// 나비 연산마다 `radix - 1`개.
    twiddles: Vec<Complex<V>>,
}

/// 길이가 `n`인 실수 신호의 power spectrum을 구한다. `n / 2`의 소인수는 2와 5뿐이어야 한다.
#[derive(Clone)]
pub struct RealFft<V> {
    half: usize,
    stages: Vec<Stage<V>>,
    /// 짝수 번째와 홀수 번째 샘플의 스펙트럼을 합칠 때 쓰는 회전 인자.
    split: Vec<Complex<V>>,
    work: [Vec<Complex<V>>; 2],
}

/// `exp(-2 pi i k / n)`
fn unit<V: Real>(k: usize, n: usize) -> Complex<V> {
    let angle = -2.0 * PI * (k % n) as f64 / n as f64;
    Complex { re: V::of(angle.cos()), im: V::of(angle.sin()) }
}

impl<V: Real> RealFft<V> {
    pub fn new(n: usize) -> Self {
        let half = n / 2;
        assert!(n >= 4 && n.is_multiple_of(4), "unsupported FFT length {n}");
        let (mut stages, mut rest) = (Vec::new(), half);
        while rest > 1 {
            let radix = [4, 2, 5].into_iter().find(|&r| rest.is_multiple_of(r));
            let radix = radix.unwrap_or_else(|| panic!("unsupported FFT length {n}"));
            let twiddles = (0..rest / radix).flat_map(|p| (1..radix).map(move |k| unit(p * k, rest))).collect();
            stages.push(Stage { radix, twiddles });
            rest /= radix;
        }
        let split = (0..=half / 2).map(|k| unit(k, n)).collect();
        Self { half, stages, split, work: [vec![Complex::default(); half], vec![Complex::default(); half]] }
    }

    /// 변환할 신호를 넣는 곳. `2k`번째 샘플은 `re`에, `2k + 1`번째 샘플은 `im`에 넣는다.
    ///
    /// 샘플에 1/2을 곱해 넣는다. [`power`](Self::power)는 넣은 값의 두 배를 변환한 결과를 낸다. 호출할 때마다 모두 다시
    /// 써야 한다.
    pub fn input(&mut self) -> &mut [Complex<V>] {
        &mut self.work[0]
    }

    /// 주파수 0부터 `n / 2`까지의 power.
    pub fn power(&mut self, out: &mut [V]) {
        let m = self.half;
        let out = &mut out[..=m];
        let [from, to] = &mut self.work;
        let (mut from, mut to) = (&mut from[..], &mut to[..]);
        let mut stride = 1;
        for stage in &self.stages {
            match stage.radix {
                4 => radix4(from, to, stride, &stage.twiddles),
                2 => radix2(from, to, stride, &stage.twiddles),
                _ => radix5(from, to, stride, &stage.twiddles),
            }
            (from, to) = (to, from);
            stride *= stage.radix;
        }

        let z = &from[..m];
        let square = |c: Complex<V>| c.re.mul(c.re).plus(c.im, c.im);
        let double = |x: V| x.add(x);
        let (low, high) = (double(z[0].re.add(z[0].im)), double(z[0].re.sub(z[0].im)));
        (out[0], out[m]) = (low.mul(low), high.mul(high));
        for (k, &w) in self.split.iter().enumerate().skip(1) {
            let (a, b) = (z[k], z[m - k]);
            let b = Complex { re: b.re, im: V::default().sub(b.im) };
            let (even, odd) = (a.add(b), a.sub(b).turn().mul(w));
            out[k] = square(even.add(odd));
            out[m - k] = square(even.sub(odd));
        }
    }
}

// Stockham 방식: 단계마다 결과를 다른 버퍼에 쓰면서 순서를 맞추므로, 순서를 바꾸는 단계가 따로 없다.
// p번째 나비 연산의 j번째 입력은 x[(p + j * m) * s..][..s]이고, k번째 출력은 y[(radix * p + k) * s..][..s]다.

#[inline(always)]
fn parts<const R: usize, V>(x: &[V], p: usize, m: usize, s: usize) -> [&[V]; R] {
    std::array::from_fn(|j| &x[(p + j * m) * s..][..s])
}

fn radix2<V: Real>(x: &[Complex<V>], y: &mut [Complex<V>], s: usize, twiddles: &[Complex<V>]) {
    let m = twiddles.len();
    for ((p, to), &w) in y.chunks_exact_mut(2 * s).enumerate().zip(twiddles) {
        let [a, b] = parts(x, p, m, s);
        let (y0, y1) = to.split_at_mut(s);
        let y1 = &mut y1[..s];
        for q in 0..s {
            (y0[q], y1[q]) = (a[q].add(b[q]), a[q].sub(b[q]).mul(w));
        }
    }
}

fn radix4<V: Real>(x: &[Complex<V>], y: &mut [Complex<V>], s: usize, twiddles: &[Complex<V>]) {
    let (twiddles, _) = twiddles.as_chunks::<3>();
    let m = twiddles.len();
    for ((p, to), &[w1, w2, w3]) in y.chunks_exact_mut(4 * s).enumerate().zip(twiddles) {
        let [a, b, c, d] = parts(x, p, m, s);
        let (y0, to) = to.split_at_mut(s);
        let (y1, to) = to.split_at_mut(s);
        let (y2, y3) = to.split_at_mut(s);
        let y3 = &mut y3[..s];
        for q in 0..s {
            let (ac, bd) = (a[q].add(c[q]), b[q].add(d[q]));
            let (a_c, b_d) = (a[q].sub(c[q]), b[q].sub(d[q]).turn());
            y0[q] = ac.add(bd);
            y1[q] = a_c.add(b_d).mul(w1);
            y2[q] = ac.sub(bd).mul(w2);
            y3[q] = a_c.sub(b_d).mul(w3);
        }
    }
}

fn radix5<V: Real>(x: &[Complex<V>], y: &mut [Complex<V>], s: usize, twiddles: &[Complex<V>]) {
    let (twiddles, _) = twiddles.as_chunks::<4>();
    let m = twiddles.len();
    let Complex { re: c1, im: minus_s1 } = unit::<V>(1, 5);
    let Complex { re: c2, im: minus_s2 } = unit::<V>(2, 5);
    let (s1, s2) = (V::default().sub(minus_s1), V::default().sub(minus_s2));
    for ((p, to), &[w1, w2, w3, w4]) in y.chunks_exact_mut(5 * s).enumerate().zip(twiddles) {
        let [a, b, c, d, e] = parts(x, p, m, s);
        let (y0, to) = to.split_at_mut(s);
        let (y1, to) = to.split_at_mut(s);
        let (y2, to) = to.split_at_mut(s);
        let (y3, y4) = to.split_at_mut(s);
        let y4 = &mut y4[..s];
        for q in 0..s {
            let (be, cd) = (b[q].add(e[q]), c[q].add(d[q]));
            let (b_e, c_d) = (b[q].sub(e[q]).turn(), c[q].sub(d[q]).turn());
            let (r1, r2) = (a[q].plus(be, c1).plus(cd, c2), a[q].plus(be, c2).plus(cd, c1));
            let (i1, i2) = (b_e.scale(s1).plus(c_d, s2), b_e.scale(s2).plus(c_d, minus_s1));
            y0[q] = a[q].add(be).add(cd);
            y1[q] = r1.add(i1).mul(w1);
            y2[q] = r2.add(i2).mul(w2);
            y3[q] = r2.sub(i2).mul(w3);
            y4[q] = r1.sub(i1).mul(w4);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::simd::F32x4;

    fn signal(n: usize, seed: u32) -> Vec<f64> {
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(x) / f64::from(u32::MAX) - 0.5
        };
        (0..n).map(|_| next()).collect()
    }

    /// 정의대로 계산한 power spectrum.
    fn direct(x: &[f64]) -> Vec<f64> {
        let n = x.len();
        let bin = |k: usize| {
            let (re, im) = x.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, x)| {
                let w = unit::<f64>(i * k, n);
                (re + x * w.re, im + x * w.im)
            });
            re * re + im * im
        };
        (0..=n / 2).map(bin).collect()
    }

    #[test]
    fn power_matches_the_definition() {
        for n in [4, 8, 20, 256, 400, 512] {
            let x = signal(n, n as u32);
            let mut fft = RealFft::<f64>::new(n);
            for (to, pair) in fft.input().iter_mut().zip(x.as_chunks::<2>().0) {
                *to = Complex { re: pair[0] / 2.0, im: pair[1] / 2.0 };
            }
            let mut out = vec![0.0; n / 2 + 1];
            fft.power(&mut out);
            for (k, (a, b)) in out.iter().zip(direct(&x)).enumerate() {
                assert!((a - b).abs() < 1e-11 * n as f64, "n {n}, bin {k}: {a} {b}");
            }
        }
    }

    #[test]
    fn lanes_hold_separate_signals() {
        for n in [256, 400, 512] {
            let signals = [1, 2, 3, 4].map(|seed| signal(n, seed));
            let mut fft = RealFft::<F32x4>::new(n);
            for (i, to) in fft.input().iter_mut().enumerate() {
                let at = |i: usize| F32x4::load(&std::array::from_fn(|l| signals[l][i] as f32 / 2.0));
                *to = Complex { re: at(2 * i), im: at(2 * i + 1) };
            }
            let mut out = vec![F32x4::ZERO; n / 2 + 1];
            fft.power(&mut out);
            for (lane, x) in signals.iter().enumerate() {
                let exact = direct(x);
                let peak = exact.iter().copied().fold(0.0, f64::max);
                for (v, b) in out.iter().zip(exact) {
                    let mut a = [0.0; 4];
                    v.store(&mut a);
                    assert!((f64::from(a[lane]) - b).abs() < 2e-6 * peak, "n {n}: {} {b}", a[lane]);
                }
            }
        }
    }
}
