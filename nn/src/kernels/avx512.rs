//! AVX-512(VNNI)가 있는 x86_64의 구현. 행렬곱만 다르고 나머지는 `x86.rs`의 것을 쓴다.
//!
//! block의 묶음 하나가 64바이트(행 8개의 8바이트씩)라서 레지스터 하나로 읽는다.

use std::arch::x86_64::*;

use super::{
    cpu::Cpu,
    packed::Packing,
    x86::{AVX2, read_ahead},
};

pub static AVX512: Cpu = Cpu {
    name: "avx512",
    mul1: mul1_q8,
    mul4: Some(mul4_q8),
    mul1_q4,
    mul4_q4: Some(mul4_q4),
    mul1_s4,
    mul4_s4: Some(mul4_s4),
    gemm,
    ..AVX2
};

macro_rules! mul {
    ($($name:ident: $rows:literal, $packing:literal;)*) => {$(
        #[target_feature(enable = "avx512f,avx512bw,avx512vl,avx512dq,avx512vnni,fma,f16c")]
        unsafe extern "C" fn $name(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32, step: usize) {
            // SAFETY: 조건은 `Cpu`의 각 칸에 있고 부르는 쪽이 지킨다.
            unsafe { mul::<$rows, $packing>(blocks, panel, x, out, step) };
        }
    )*};
}

mul! { mul4_q8: 4, 8; mul4_q4: 4, 4; mul4_s4: 4, 5; }

macro_rules! mul1 {
    ($($name:ident: $packing:literal;)*) => {$(
        #[target_feature(enable = "avx512f,avx512bw,avx512vl,avx512dq,avx512vnni,fma,f16c")]
        unsafe extern "C" fn $name(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32) {
            // SAFETY: 조건은 `Cpu`의 각 칸에 있고 부르는 쪽이 지킨다.
            unsafe { mul::<1, $packing>(blocks, panel, x, out, 0) };
        }
    )*};
}

mul1! { mul1_q8: 8; mul1_q4: 4; mul1_s4: 5; }

/// `PACKING`은 배치의 번호([`Packing::id`])다.
#[inline]
#[target_feature(enable = "avx512f,avx512bw,avx512vl,avx512dq,avx512vnni,fma,f16c")]
unsafe fn mul<const ROWS: usize, const PACKING: u32>(
    blocks: usize,
    panel: *const u8,
    x: *const u8,
    out: *mut f32,
    step: usize,
) {
    // block의 크기, 가중치의 시작, 최솟값의 자리, 입력 행마다 값 앞에 있는 바이트.
    let (size, start, least, head) = match PACKING {
        8 => (Packing::Q8.block(), 16, 0, 4),
        4 => (Packing::Q4.block(), 32, 16, 8),
        _ => (Packing::S4.block(), 16, 0, 8),
    };
    // SAFETY: 부르는 쪽이 `blocks`개의 block과 행마다 출력 8개를 보장한다.
    unsafe {
        let low = _mm512_set1_epi8(15);
        let mut totals = [_mm256_setzero_ps(); ROWS];
        for block in 0..blocks {
            let (panel, x) = (panel.add(block * size), x.add(block * ROWS * (head + 32)));
            if ROWS == 1 {
                read_ahead(panel, size);
            }
            let mut sums = [_mm512_setzero_si512(); ROWS];
            for group in 0..4 {
                let values = x.add(ROWS * head + group * ROWS * 8);
                let value = |row: usize| _mm512_set1_epi64(values.add(row * 8).cast::<i64>().read_unaligned());
                if PACKING == 8 {
                    let w = _mm512_loadu_si512(panel.add(start + group * 64).cast());
                    // vpdpbusd는 한쪽이 부호 없는 수여야 하므로 가중치의 부호를 입력으로 옮긴다.
                    let (size, minus) = (_mm512_abs_epi8(w), _mm512_movepi8_mask(w));
                    for (row, sum) in sums.iter_mut().enumerate() {
                        let x = value(row);
                        let x = _mm512_mask_sub_epi8(x, minus, _mm512_setzero_si512(), x);
                        *sum = _mm512_dpbusd_epi32(*sum, size, x);
                    }
                } else {
                    let both = _mm512_loadu_si512(panel.add(start + group % 2 * 64).cast());
                    let w = _mm512_and_si512(if group < 2 { both } else { _mm512_srli_epi16::<4>(both) }, low);
                    for (row, sum) in sums.iter_mut().enumerate() {
                        *sum = _mm512_dpbusd_epi32(*sum, w, value(row));
                    }
                }
            }
            let halves = |at: usize| _mm256_cvtph_ps(_mm_loadu_si128(panel.add(at).cast()));
            let float = |at: usize| _mm256_set1_ps(x.add(at).cast::<f32>().read_unaligned());
            let (scales, leasts) = (halves(0), halves(least));
            for (row, (total, sum)) in totals.iter_mut().zip(sums).enumerate() {
                let sum = _mm512_cvtepi64_epi32(_mm512_add_epi32(sum, _mm512_srli_epi64::<32>(sum)));
                *total = _mm256_fmadd_ps(_mm256_cvtepi32_ps(sum), _mm256_mul_ps(scales, float(row * 4)), *total);
                if PACKING != 8 {
                    *total = _mm256_fmadd_ps(leasts, float((ROWS + row) * 4), *total);
                }
            }
        }
        for (row, total) in totals.into_iter().enumerate() {
            _mm256_storeu_ps(out.byte_add(row * step), total);
        }
    }
}

/// 8 × 12를 한 레지스터에 한 행씩 두고 계산한다.
#[target_feature(enable = "avx512f,avx512bw,avx512vl,avx512dq,avx512vnni,fma,f16c")]
unsafe extern "C" fn gemm(depth: usize, a: *const f32, b: *const f32, out: *mut f32, step: usize) {
    const TWELVE: __mmask16 = 0x0fff;
    // SAFETY: 조건은 `Cpu`의 `gemm`에 있고 부르는 쪽이 지킨다. mask 밖의 자리는 읽지도 쓰지도 않는다.
    unsafe {
        let mut sums = [_mm512_setzero_ps(); 8];
        for k in 0..depth {
            let b = _mm512_maskz_loadu_ps(TWELVE, b.add(k * 12));
            for (row, sum) in sums.iter_mut().enumerate() {
                *sum = _mm512_fmadd_ps(_mm512_set1_ps(*a.add(k * 8 + row)), b, *sum);
            }
        }
        for (row, sum) in sums.into_iter().enumerate() {
            let out = out.byte_add(row * step);
            let old = _mm512_maskz_loadu_ps(TWELVE, out);
            _mm512_mask_storeu_ps(out, TWELVE, _mm512_add_ps(old, sum));
        }
    }
}
