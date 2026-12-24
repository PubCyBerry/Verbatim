//! x86_64 구현. PC와 에뮬레이터에서 쓴다. 8비트 행렬곱만 직접 쓰고 나머지는 `scalar.rs`의 본문을 AVX2로 컴파일한다.

use std::arch::x86_64::*;

use super::{packed::Packing, scalar::export};

super::scalar::table!(pub AVX2, "avx2", crate::kernels::x86::mul1_q8, crate::kernels::x86::mul1_q4, crate::kernels::x86::mul1_s4, #[target_feature(enable = "avx2,fma,f16c")]);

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
