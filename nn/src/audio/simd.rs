//! float 네 개를 한꺼번에 계산하는 벡터. aarch64에서는 NEON 레지스터 하나이고, 그 밖에서는 배열이다.

pub const LANES: usize = 4;

#[cfg(target_arch = "aarch64")]
mod imp {
    use std::arch::aarch64::*;

    use super::F32x4;

    pub type Raw = float32x4_t;

    macro_rules! neon {
        ($e:expr) => {
            // SAFETY: aarch64용 Android와 Linux target은 NEON을 항상 쓴다. 메모리는 4칸 배열로만 읽고 쓴다.
            unsafe { $e }
        };
    }

    impl F32x4 {
        #[inline(always)]
        pub fn splat(x: f32) -> Self {
            neon!(Self(vdupq_n_f32(x)))
        }

        #[inline(always)]
        pub fn load(x: &[f32; 4]) -> Self {
            neon!(Self(vld1q_f32(x.as_ptr())))
        }

        #[inline(always)]
        pub fn store(self, to: &mut [f32; 4]) {
            neon!(vst1q_f32(to.as_mut_ptr(), self.0))
        }

        #[inline(always)]
        pub fn add(self, b: Self) -> Self {
            neon!(Self(vaddq_f32(self.0, b.0)))
        }

        #[inline(always)]
        pub fn sub(self, b: Self) -> Self {
            neon!(Self(vsubq_f32(self.0, b.0)))
        }

        #[inline(always)]
        pub fn mul(self, b: Self) -> Self {
            neon!(Self(vmulq_f32(self.0, b.0)))
        }

        #[inline(always)]
        pub fn div(self, b: Self) -> Self {
            neon!(Self(vdivq_f32(self.0, b.0)))
        }

        /// `self + a * b`
        #[inline(always)]
        pub fn plus(self, a: Self, b: Self) -> Self {
            neon!(Self(vfmaq_f32(self.0, a.0, b.0)))
        }

        /// `self - a * b`
        #[inline(always)]
        pub fn minus(self, a: Self, b: Self) -> Self {
            neon!(Self(vfmsq_f32(self.0, a.0, b.0)))
        }

        #[inline(always)]
        pub fn max(self, b: Self) -> Self {
            neon!(Self(vmaxq_f32(self.0, b.0)))
        }

        #[inline(always)]
        pub fn min(self, b: Self) -> Self {
            neon!(Self(vminq_f32(self.0, b.0)))
        }

        #[inline(always)]
        pub fn abs(self) -> Self {
            neon!(Self(vabsq_f32(self.0)))
        }

        #[inline(always)]
        pub fn sqrt(self) -> Self {
            neon!(Self(vsqrtq_f32(self.0)))
        }

        #[inline(always)]
        pub fn round(self) -> Self {
            neon!(Self(vrndnq_f32(self.0)))
        }

        /// 크기는 `self`, 부호는 `sign`인 값.
        #[inline(always)]
        pub fn copysign(self, sign: Self) -> Self {
            neon!(Self(vbslq_f32(vdupq_n_u32(0x8000_0000), sign.0, self.0)))
        }

        /// 정수 값인 `self`에 대한 2의 거듭제곱.
        #[inline(always)]
        pub fn exp2_int(self) -> Self {
            neon!(Self(vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(vcvtq_s32_f32(self.0), vdupq_n_s32(127))))))
        }

        /// `self = m * 2^e`로 나눈 `(m, e)`. m은 sqrt(1/2)부터 sqrt(2)까지다. `self`는 정규화된 양수여야 한다.
        #[inline(always)]
        pub fn split_exp(self) -> (Self, Self) {
            neon!({
                let bits = vsubq_s32(vreinterpretq_s32_f32(self.0), vdupq_n_s32(super::SQRT_HALF));
                let e = vshrq_n_s32::<23>(bits);
                let m = vaddq_s32(vandq_s32(bits, vdupq_n_s32(0x007f_ffff)), vdupq_n_s32(super::SQRT_HALF));
                (Self(vreinterpretq_f32_s32(m)), Self(vcvtq_f32_s32(e)))
            })
        }

        #[inline(always)]
        pub fn sum(self) -> f32 {
            neon!(vaddvq_f32(self.0))
        }

        #[inline(always)]
        pub fn highest(self) -> f32 {
            neon!(vmaxvq_f32(self.0))
        }
    }

    /// 4x4 행렬의 행과 열을 바꾼다.
    #[inline(always)]
    pub fn transpose([a, b, c, d]: [F32x4; 4]) -> [F32x4; 4] {
        neon!({
            let wide = |x: float32x4_t| vreinterpretq_f64_f32(x);
            let (ab0, ab1) = (wide(vtrn1q_f32(a.0, b.0)), wide(vtrn2q_f32(a.0, b.0)));
            let (cd0, cd1) = (wide(vtrn1q_f32(c.0, d.0)), wide(vtrn2q_f32(c.0, d.0)));
            [vtrn1q_f64(ab0, cd0), vtrn1q_f64(ab1, cd1), vtrn2q_f64(ab0, cd0), vtrn2q_f64(ab1, cd1)]
                .map(|x| F32x4(vreinterpretq_f32_f64(x)))
        })
    }
}

#[cfg(not(target_arch = "aarch64"))]
mod imp {
    use std::array::from_fn;

    use super::F32x4;

    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    pub struct Raw([f32; 4]);

    impl F32x4 {
        #[inline(always)]
        fn each(f: impl FnMut(usize) -> f32) -> Self {
            Self(Raw(from_fn(f)))
        }

        #[inline(always)]
        pub fn splat(x: f32) -> Self {
            Self::each(|_| x)
        }

        #[inline(always)]
        pub fn load(x: &[f32; 4]) -> Self {
            Self(Raw(*x))
        }

        #[inline(always)]
        pub fn store(self, to: &mut [f32; 4]) {
            *to = self.0.0;
        }

        #[inline(always)]
        pub fn add(self, b: Self) -> Self {
            Self::each(|i| self.0.0[i] + b.0.0[i])
        }

        #[inline(always)]
        pub fn sub(self, b: Self) -> Self {
            Self::each(|i| self.0.0[i] - b.0.0[i])
        }

        #[inline(always)]
        pub fn mul(self, b: Self) -> Self {
            Self::each(|i| self.0.0[i] * b.0.0[i])
        }

        #[inline(always)]
        pub fn div(self, b: Self) -> Self {
            Self::each(|i| self.0.0[i] / b.0.0[i])
        }

        /// `self + a * b`
        #[inline(always)]
        pub fn plus(self, a: Self, b: Self) -> Self {
            self.add(a.mul(b))
        }

        /// `self - a * b`
        #[inline(always)]
        pub fn minus(self, a: Self, b: Self) -> Self {
            self.sub(a.mul(b))
        }

        #[inline(always)]
        pub fn max(self, b: Self) -> Self {
            Self::each(|i| self.0.0[i].max(b.0.0[i]))
        }

        #[inline(always)]
        pub fn min(self, b: Self) -> Self {
            Self::each(|i| self.0.0[i].min(b.0.0[i]))
        }

        #[inline(always)]
        pub fn abs(self) -> Self {
            Self::each(|i| self.0.0[i].abs())
        }

        #[inline(always)]
        pub fn sqrt(self) -> Self {
            Self::each(|i| self.0.0[i].sqrt())
        }

        #[inline(always)]
        pub fn round(self) -> Self {
            Self::each(|i| self.0.0[i].round_ties_even())
        }

        /// 크기는 `self`, 부호는 `sign`인 값.
        #[inline(always)]
        pub fn copysign(self, sign: Self) -> Self {
            Self::each(|i| self.0.0[i].copysign(sign.0.0[i]))
        }

        /// 정수 값인 `self`에 대한 2의 거듭제곱.
        #[inline(always)]
        pub fn exp2_int(self) -> Self {
            Self::each(|i| f32::from_bits(((self.0.0[i] as i32 + 127) << 23) as u32))
        }

        /// `self = m * 2^e`로 나눈 `(m, e)`. m은 sqrt(1/2)부터 sqrt(2)까지다. `self`는 정규화된 양수여야 한다.
        #[inline(always)]
        pub fn split_exp(self) -> (Self, Self) {
            let bits = |i: usize| self.0.0[i].to_bits() as i32 - super::SQRT_HALF;
            (
                Self::each(|i| f32::from_bits(((bits(i) & 0x007f_ffff) + super::SQRT_HALF) as u32)),
                Self::each(|i| (bits(i) >> 23) as f32),
            )
        }

        #[inline(always)]
        pub fn sum(self) -> f32 {
            self.0.0.iter().sum()
        }

        #[inline(always)]
        pub fn highest(self) -> f32 {
            self.0.0.into_iter().fold(f32::NEG_INFINITY, f32::max)
        }
    }

    /// 4x4 행렬의 행과 열을 바꾼다.
    #[inline(always)]
    pub fn transpose(rows: [F32x4; 4]) -> [F32x4; 4] {
        from_fn(|i| F32x4::each(|j| rows[j].0.0[i]))
    }
}

pub use imp::transpose;

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct F32x4(imp::Raw);

/// sqrt(1/2)의 비트.
const SQRT_HALF: i32 = 0x3f35_04f3;

impl F32x4 {
    // SAFETY: 모든 비트가 0인 값은 0.0 네 개다.
    pub const ZERO: Self = unsafe { std::mem::zeroed() };

    /// 상대 오차는 2e-7보다 작다. 인자는 -87부터 88까지로 자른다.
    #[inline(always)]
    pub fn exp(self) -> Self {
        let c = Self::splat;
        let x = self.max(c(-87.0)).min(c(88.0));
        // x = n * ln2 + r. ln2를 두 수로 나누어 r의 반올림 오차를 줄인다.
        let n = x.mul(c(std::f32::consts::LOG2_E)).round();
        let r = x.plus(n, c(-0.693_359_4)).plus(n, c(2.121_944_4e-4));
        let p = c(1.987_569_1e-4);
        let p = c(1.398_199_9e-3).plus(p, r);
        let p = c(8.333_452e-3).plus(p, r);
        let p = c(4.166_579_6e-2).plus(p, r);
        let p = c(1.666_666_5e-1).plus(p, r);
        let p = c(0.5).plus(p, r);
        r.plus(p.mul(r), r).add(c(1.0)).mul(n.exp2_int())
    }

    #[inline(always)]
    pub fn sigmoid(self) -> Self {
        let one = Self::splat(1.0);
        one.div(one.add(Self::ZERO.sub(self).exp()))
    }

    #[inline(always)]
    pub fn tanh(self) -> Self {
        let one = Self::splat(1.0);
        let e = self.abs().mul(Self::splat(-2.0)).exp();
        one.sub(e).div(one.add(e)).copysign(self)
    }

    /// 자연로그. 정규화된 양수만 받는다.
    #[inline(always)]
    pub fn ln(self) -> Self {
        let c = Self::splat;
        let (m, e) = self.split_exp();
        let x = m.sub(c(1.0));
        let z = x.mul(x);
        let p = c(7.037_683_6e-2);
        let p = c(-1.151_461e-1).plus(p, x);
        let p = c(1.167_699_9e-1).plus(p, x);
        let p = c(-1.242_014_1e-1).plus(p, x);
        let p = c(1.424_932_3e-1).plus(p, x);
        let p = c(-1.666_805_7e-1).plus(p, x);
        let p = c(2.000_071_5e-1).plus(p, x);
        let p = c(-2.499_999_4e-1).plus(p, x);
        let p = c(3.333_333e-1).plus(p, x);
        let y = e.mul(c(-2.121_944_4e-4)).plus(p.mul(x), z).minus(c(0.5), z);
        x.add(y).plus(e, c(0.693_359_4))
    }
}

/// FFT가 계산하는 값. 벡터이면 칸마다 다른 신호를 변환한다.
pub trait Real: Copy + Default {
    fn of(x: f64) -> Self;
    fn add(self, b: Self) -> Self;
    fn sub(self, b: Self) -> Self;
    fn mul(self, b: Self) -> Self;
    /// `self + a * b`
    fn plus(self, a: Self, b: Self) -> Self;
    /// `self - a * b`
    fn minus(self, a: Self, b: Self) -> Self;
}

impl Default for F32x4 {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Real for F32x4 {
    #[inline(always)]
    fn of(x: f64) -> Self {
        Self::splat(x as f32)
    }
    #[inline(always)]
    fn add(self, b: Self) -> Self {
        Self::add(self, b)
    }
    #[inline(always)]
    fn sub(self, b: Self) -> Self {
        Self::sub(self, b)
    }
    #[inline(always)]
    fn mul(self, b: Self) -> Self {
        Self::mul(self, b)
    }
    #[inline(always)]
    fn plus(self, a: Self, b: Self) -> Self {
        Self::plus(self, a, b)
    }
    #[inline(always)]
    fn minus(self, a: Self, b: Self) -> Self {
        Self::minus(self, a, b)
    }
}

/// 시험에서 정확한 값을 구할 때 쓴다.
#[cfg(test)]
impl Real for f64 {
    fn of(x: f64) -> Self {
        x
    }
    fn add(self, b: Self) -> Self {
        self + b
    }
    fn sub(self, b: Self) -> Self {
        self - b
    }
    fn mul(self, b: Self) -> Self {
        self * b
    }
    fn plus(self, a: Self, b: Self) -> Self {
        self + a * b
    }
    fn minus(self, a: Self, b: Self) -> Self {
        self - a * b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 두 함수의 차이 가운데 가장 큰 것.
    fn worst(from: f32, to: f32, f: impl Fn(F32x4) -> F32x4, exact: impl Fn(f64) -> f64, relative: bool) -> f64 {
        (0..=200_000)
            .map(|i| {
                let x = from + (to - from) * i as f32 / 200_000.0;
                let mut y = [0.0; 4];
                f(F32x4::splat(x)).store(&mut y);
                let exact = exact(f64::from(x));
                (f64::from(y[2]) - exact).abs() / if relative { exact.abs().max(1e-30) } else { 1.0 }
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn functions_are_accurate() {
        assert!(worst(-80.0, 80.0, F32x4::exp, f64::exp, true) < 2e-7);
        assert!(worst(-30.0, 30.0, F32x4::sigmoid, |x| 1.0 / (1.0 + (-x).exp()), false) < 2e-7);
        assert!(worst(-12.0, 12.0, F32x4::tanh, f64::tanh, false) < 2e-7);
        assert!(worst(1e-10, 1e-3, F32x4::ln, f64::ln, true) < 2e-7);
        assert!(worst(1e-3, 4.0, F32x4::ln, f64::ln, false) < 8e-7);
        assert!(worst(4.0, 1e6, F32x4::ln, f64::ln, true) < 2e-7);
    }

    #[test]
    fn transpose_swaps_rows_and_columns() {
        let rows = [0, 4, 8, 12].map(|r| F32x4::load(&[r, r + 1, r + 2, r + 3].map(|x| x as f32)));
        let mut out = [[0.0; 4]; 4];
        transpose(rows).iter().zip(&mut out).for_each(|(v, to)| v.store(to));
        assert_eq!(out[1], [1.0, 5.0, 9.0, 13.0]);
        assert_eq!(out[3], [3.0, 7.0, 11.0, 15.0]);
    }
}
