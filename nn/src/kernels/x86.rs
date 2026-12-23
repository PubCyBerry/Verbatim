//! x86_64 구현. PC와 에뮬레이터에서 쓴다. 8비트 행렬곱만 직접 쓰고 나머지는 `scalar.rs`의 본문을 AVX2로 컴파일한다.

use std::arch::x86_64::*;

use super::{packed::PANEL_BLOCK, scalar::export};

super::scalar::table!(pub AVX2, "avx2", crate::kernels::x86::mul1, #[target_feature(enable = "avx2,fma,f16c")]);

#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn mul1(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
    // SAFETY: 부르는 쪽이 `blocks`개의 block과 출력 8개를 보장한다.
    unsafe {
        let ones = _mm256_set1_epi16(1);
        let mut total = _mm256_setzero_ps();
        for block in 0..blocks {
            let (panel, x) = (panel.add(block * PANEL_BLOCK), x.add(block * 36));
            let mut sums = [_mm256_setzero_si256(); 2];
            for group in 0..4 {
                let x = _mm256_set1_epi64x(x.add(4 + group * 8).cast::<i64>().read_unaligned());
                for (half, sum) in sums.iter_mut().enumerate() {
                    let w = _mm256_loadu_si256(panel.add(16 + group * 64 + half * 32).cast());
                    // maddubs는 한쪽이 부호 없는 수여야 하므로 가중치의 부호를 입력으로 옮긴다. 입력은 ±127 안이라 넘치지 않는다.
                    let pairs = _mm256_maddubs_epi16(_mm256_abs_epi8(w), _mm256_sign_epi8(x, w));
                    *sum = _mm256_add_epi32(*sum, _mm256_madd_epi16(pairs, ones));
                }
            }
            let sums = _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_hadd_epi32(sums[0], sums[1]));
            let scale = _mm256_mul_ps(
                _mm256_cvtph_ps(_mm_loadu_si128(panel.cast())),
                _mm256_set1_ps(x.cast::<f32>().read_unaligned()),
            );
            total = _mm256_fmadd_ps(_mm256_cvtepi32_ps(sums), scale, total);
        }
        _mm256_storeu_ps(out, total);
    }
}
