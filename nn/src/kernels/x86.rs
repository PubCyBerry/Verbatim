//! AVX2가 있는 x86_64의 구현. PC와 에뮬레이터에서 쓴다. 원소별 함수는 `scalar.rs`의 본문을 AVX2로 컴파일하고, 컴파일러가 여러
//! 값을 한꺼번에 계산하지 못하는 것은 직접 쓴다. 더하는 순서는 `scalar.rs`와 같아서 결과의 비트가 같다.

use std::arch::x86_64::*;

use super::{
    cpu::Cpu,
    packed::{BLOCK, Packing},
    scalar::{TINY, export},
};

super::scalar::table!(BASE, "avx2", crate::kernels::x86::mul1_q8, crate::kernels::x86::mul1_q4, crate::kernels::x86::mul1_s4, #[target_feature(enable = "avx2,fma,f16c")]);

pub static AVX2: Cpu = Cpu {
    quantize,
    dot4: dot4_f32,
    dot4_f16,
    axpy4: axpy4_f32,
    axpy4_f16,
    gemm,
    depthwise,
    f16_to_f32,
    f32_to_f16,
    ..BASE
};

/// 값 8개를 읽는다.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn full(from: *const f32) -> __m256 {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { _mm256_loadu_ps(from) }
}

/// fp16 값 8개를 읽는다.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn half(from: *const u16) -> __m256 {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { _mm256_cvtph_ps(_mm_loadu_si128(from.cast())) }
}

/// 행 4개를 다루는 함수를 f32와 fp16으로 만든다.
macro_rules! rows {
    ($dot4:ident, $axpy4:ident, $t:ty, $load:ident) => {
        #[target_feature(enable = "avx2,fma,f16c")]
        unsafe extern "C" fn $dot4(count: usize, rows: *const $t, step: usize, x: *const f32, out: *mut f32) {
            // SAFETY: 조건은 `Cpu`의 각 칸에 있고 부르는 쪽이 지킨다.
            unsafe {
                let mut sums = [[_mm256_setzero_ps(); 2]; 4];
                for i in 0..count {
                    let x = [full(x.add(i * 16)), full(x.add(i * 16 + 8))];
                    for (row, sum) in sums.iter_mut().enumerate() {
                        let a = rows.byte_add(row * step).add(i * 16);
                        sum[0] = _mm256_fmadd_ps($load(a), x[0], sum[0]);
                        sum[1] = _mm256_fmadd_ps($load(a.add(8)), x[1], sum[1]);
                    }
                }
                let fold = |x: __m256| _mm_add_ps(_mm256_castps256_ps128(x), _mm256_extractf128_ps::<1>(x));
                let four = sums.map(|[low, high]| _mm_add_ps(fold(low), fold(high)));
                let pairs = _mm_hadd_ps(_mm_hadd_ps(four[0], four[1]), _mm_hadd_ps(four[2], four[3]));
                _mm_storeu_ps(out, pairs);
            }
        }

        #[target_feature(enable = "avx2,fma,f16c")]
        unsafe extern "C" fn $axpy4(count: usize, rows: *const $t, step: usize, weights: *const f32, out: *mut f32) {
            // SAFETY: 조건은 `Cpu`의 각 칸에 있고 부르는 쪽이 지킨다.
            unsafe {
                let weights: [__m256; 4] = std::array::from_fn(|row| _mm256_set1_ps(*weights.add(row)));
                for i in 0..count {
                    let mut sum = full(out.add(i * 8));
                    for (row, weight) in weights.into_iter().enumerate() {
                        sum = _mm256_fmadd_ps($load(rows.byte_add(row * step).add(i * 8)), weight, sum);
                    }
                    _mm256_storeu_ps(out.add(i * 8), sum);
                }
            }
        }
    };
}

rows!(dot4_f32, axpy4_f32, f32, full);
rows!(dot4_f16, axpy4_f16, u16, half);

#[target_feature(enable = "avx2,fma,f16c")]
unsafe extern "C" fn quantize(
    blocks: usize,
    x: *const f32,
    scale: *mut u8,
    values: *mut u8,
    group_step: usize,
    block_step: usize,
) {
    // SAFETY: 조건은 `Cpu`의 `quantize`에 있고 부르는 쪽이 지킨다.
    unsafe {
        let sign = _mm256_set1_ps(-0.0);
        let byte = _mm256_set1_epi32(255);
        for block in 0..blocks {
            let x: [__m256; 4] = std::array::from_fn(|group| full(x.add(block * BLOCK + group * 8)));
            // 한쪽이 NaN이면 뒤의 값을 고르므로, `f32::max`처럼 NaN이 가장 큰 값에 들어가지 않는다.
            let most = x.iter().fold(_mm256_setzero_ps(), |most, x| _mm256_max_ps(_mm256_andnot_ps(sign, *x), most));
            let most = _mm_max_ps(_mm256_castps256_ps128(most), _mm256_extractf128_ps::<1>(most));
            let most = _mm_max_ps(most, _mm_movehl_ps(most, most));
            let most = _mm_cvtss_f32(_mm_max_ss(most, _mm_movehdup_ps(most)));
            let (by, inverse) = if most < TINY { (0.0, 0.0) } else { (most / 127.0, 127.0 / most) };
            scale.add(block * block_step).cast::<f32>().write_unaligned(by);
            let inverse = _mm256_set1_ps(inverse);
            for (group, x) in x.into_iter().enumerate() {
                let x = _mm256_and_si256(_mm256_cvtps_epi32(_mm256_mul_ps(x, inverse)), byte);
                let x = _mm_packus_epi32(_mm256_castsi256_si128(x), _mm256_extracti128_si256::<1>(x));
                _mm_storel_epi64(values.add(block * block_step + group * group_step).cast(), _mm_packus_epi16(x, x));
            }
        }
    }
}

/// 레지스터가 16개라 행을 4개씩 나눠 계산한다.
#[target_feature(enable = "avx2,fma,f16c")]
unsafe extern "C" fn gemm(depth: usize, a: *const f32, b: *const f32, out: *mut f32, step: usize) {
    // SAFETY: 조건은 `Cpu`의 `gemm`에 있고 부르는 쪽이 지킨다.
    unsafe {
        for first in [0, 4] {
            let mut sums = [(_mm256_setzero_ps(), _mm_setzero_ps()); 4];
            for k in 0..depth {
                let (wide, narrow) = (full(b.add(k * 12)), _mm_loadu_ps(b.add(k * 12 + 8)));
                for (row, sum) in sums.iter_mut().enumerate() {
                    let a = _mm256_set1_ps(*a.add(k * 8 + first + row));
                    sum.0 = _mm256_fmadd_ps(a, wide, sum.0);
                    sum.1 = _mm_fmadd_ps(_mm256_castps256_ps128(a), narrow, sum.1);
                }
            }
            for (row, (wide, narrow)) in sums.into_iter().enumerate() {
                let out = out.byte_add((first + row) * step);
                _mm256_storeu_ps(out, _mm256_add_ps(full(out), wide));
                _mm_storeu_ps(out.add(8), _mm_add_ps(_mm_loadu_ps(out.add(8)), narrow));
            }
        }
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe extern "C" fn depthwise(
    length: usize,
    x: *const f32,
    x_step: usize,
    w: *const f32,
    w_step: usize,
    out: *mut f32,
) {
    // SAFETY: 조건은 `Cpu`의 `depthwise`에 있고 부르는 쪽이 지킨다.
    unsafe {
        let mut sums = [_mm256_setzero_ps(); 4];
        for k in 0..length {
            let (x, w) = (x.byte_add(k * x_step), w.byte_add(k * w_step));
            for (at, sum) in sums.iter_mut().enumerate() {
                *sum = _mm256_fmadd_ps(full(x.add(at * 8)), full(w.add(at * 8)), *sum);
            }
        }
        for (at, sum) in sums.into_iter().enumerate() {
            _mm256_storeu_ps(out.add(at * 8), sum);
        }
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe extern "C" fn f16_to_f32(count: usize, x: *const u16, out: *mut f32) {
    for i in 0..count {
        // SAFETY: 입력과 출력은 `count * 4`개다.
        unsafe { _mm_storeu_ps(out.add(i * 4), _mm_cvtph_ps(_mm_loadl_epi64(x.add(i * 4).cast()))) };
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
unsafe extern "C" fn f32_to_f16(count: usize, x: *const f32, out: *mut u16) {
    for i in 0..count {
        // SAFETY: 입력과 출력은 `count * 4`개다.
        unsafe {
            let halves = _mm_cvtps_ph::<_MM_FROUND_TO_NEAREST_INT>(_mm_loadu_ps(x.add(i * 4)));
            _mm_storel_epi64(out.add(i * 4).cast(), halves);
        }
    }
}

#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn mul1_q8(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { mul1::<8>(blocks, panel, x, out) };
}

#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn mul1_q4(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { mul1::<4>(blocks, panel, x, out) };
}

#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn mul1_s4(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { mul1::<5>(blocks, panel, x, out) };
}

/// 입력 한 행을 곱할 때 가중치를 이만큼(바이트) 앞서 읽어 둔다. 곱하는 시간보다 메모리에서 읽는 시간이 길고, CPU가 스스로 앞서 읽는 것은 4 KB마다
/// 끊긴다.
const AHEAD: usize = 1024;

/// `panel`에서 [`AHEAD`]만큼 뒤의 `size`바이트를 cache로 부른다.
#[inline(always)]
pub(super) fn read_ahead(panel: *const u8, size: usize) {
    for line in 0..size.div_ceil(64) {
        // SAFETY: 읽을 수 없는 주소를 주어도 아무 일도 하지 않는 명령이다.
        unsafe { _mm_prefetch::<_MM_HINT_T0>(panel.wrapping_add(AHEAD + line * 64).cast()) };
    }
}

/// `PACKING`은 배치의 번호([`Packing::id`])다.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn mul1<const PACKING: u32>(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    // block의 크기, 가중치의 시작, 최솟값의 자리, 입력의 시작.
    let (step, start, least, x_head) = match PACKING {
        8 => (Packing::Q8.block(), 16, 0, 4),
        4 => (Packing::Q4.block(), 32, 16, 8),
        _ => (Packing::S4.block(), 16, 0, 8),
    };
    // SAFETY: 부르는 쪽이 `blocks`개의 block과 출력 8개를 보장한다.
    unsafe {
        let (ones, low) = (_mm256_set1_epi16(1), _mm256_set1_epi8(15));
        let mut total = _mm256_setzero_ps();
        for block in 0..blocks {
            let (panel, x) = (panel.add(block * step), x.add(block * (x_head + 32)));
            read_ahead(panel, step);
            let mut sums = [_mm256_setzero_si256(); 2];
            for group in 0..4 {
                let x = _mm256_set1_epi64x(x.add(x_head + group * 8).cast::<i64>().read_unaligned());
                for (half, sum) in sums.iter_mut().enumerate() {
                    let w = if PACKING != 8 {
                        let both = _mm256_loadu_si256(panel.add(start + group % 2 * 64 + half * 32).cast());
                        _mm256_and_si256(if group < 2 { both } else { _mm256_srli_epi16::<4>(both) }, low)
                    } else {
                        _mm256_loadu_si256(panel.add(start + group * 64 + half * 32).cast())
                    };
                    // maddubs는 한쪽이 부호 없는 수여야 하므로 가중치의 부호를 입력으로 옮긴다. 입력은 ±127 안이라 넘치지 않는다.
                    let pairs = _mm256_maddubs_epi16(_mm256_abs_epi8(w), _mm256_sign_epi8(x, w));
                    *sum = _mm256_add_epi32(*sum, _mm256_madd_epi16(pairs, ones));
                }
            }
            let sums = _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_hadd_epi32(sums[0], sums[1]));
            let halves = |at: usize| _mm256_cvtph_ps(_mm_loadu_si128(panel.add(at).cast()));
            let float = |at: usize| _mm256_set1_ps(x.add(at).cast::<f32>().read_unaligned());
            total = _mm256_fmadd_ps(_mm256_cvtepi32_ps(sums), _mm256_mul_ps(halves(0), float(0)), total);
            if PACKING != 8 {
                total = _mm256_fmadd_ps(halves(least), float(4), total);
            }
        }
        _mm256_storeu_ps(out, total);
    }
}
