//! 블록마다 배율을 다시 양자화한 GGUF 형식(Q5_K, Q6_K)을 f32로 푼다. Q4_K는 커널이 그대로 곱한다.
//!
//! 한 블록은 값 256개다. 가중치를 다시 놓을 때 필요한 만큼만 풀어 메모리를 더 쓰지 않도록 32개씩 푼다.

use crate::kernels::vec::f16_to_f32;

/// Q5_K와 Q6_K 블록의 바이트 수.
pub const Q5K: usize = 176;
pub const Q6K: usize = 210;

/// 배율과 최솟값을 묶은 12바이트에서 `index`번째 값 둘. 앞의 넷은 6비트씩, 뒤의 넷은 4비트와 2비트로 나뉘어 있다.
fn scale_and_min(packed: &[u8], index: usize) -> (f32, f32) {
    let low = index % 4;
    let (scale, min) = if index < 4 {
        (packed[low] & 63, packed[low + 4] & 63)
    } else {
        ((packed[low + 8] & 15) | (packed[low] >> 6 << 4), (packed[low + 8] >> 4) | (packed[low + 4] >> 6 << 4))
    };
    (f32::from(scale), f32::from(min))
}

fn half(bytes: &[u8]) -> f32 {
    f16_to_f32(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// Q5_K 블록의 `index`번째 값 32개. 아래 4비트는 값 64개마다 32바이트에 나뉘어 있고, 다섯째 비트는 따로 모여 있다.
pub fn five_bits(block: &[u8], index: usize) -> [f32; 32] {
    let (own_scale, own_min) = scale_and_min(&block[4..16], index);
    let (scale, min) = (half(block) * own_scale, half(&block[2..]) * own_min);
    let (high, low, shift) = (&block[16..48], &block[48 + index / 2 * 32..], index % 2 * 4);
    std::array::from_fn(|at| scale * f32::from(low[at] >> shift & 15 | (high[at] >> index & 1) << 4) - min)
}

/// Q6_K 블록의 `index`번째 값 32개. 배율은 값 16개마다 있다.
pub fn six_bits(block: &[u8], index: usize) -> [f32; 32] {
    let (part, row) = (index / 4, index % 4);
    let (low, high) = (&block[part * 64 + row % 2 * 32..], &block[128 + part * 32..]);
    let scales = &block[192 + index * 2..];
    let scale = half(&block[208..]);
    std::array::from_fn(|at| {
        let value = low[at] >> (row / 2 * 4) & 15 | (high[at] >> (row * 2) & 3) << 4;
        scale * f32::from(scales[at / 16].cast_signed()) * (f32::from(value) - 32.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_bit_values() {
        let mut block = [0u8; 176];
        block[..4].copy_from_slice(&[0x00, 0x3c, 0x00, 0x38]); // 배율 1, 최솟값 0.5
        // 0번 묶음은 (3, 2), 5번 묶음은 (0b100001, 0b010010)이다.
        (block[4], block[8]) = (3, 2);
        (block[5], block[9], block[13]) = (0b1000_0000, 0b0100_0000, 0b0010_0001);
        block[16] = 1; // 0번 묶음의 첫 값에 16을 더한다.
        block[48] = 7;
        block[48 + 64] = 9 << 4;
        assert_eq!(five_bits(&block, 0)[..2], [3.0 * 23.0 - 1.0, -1.0]);
        assert_eq!(five_bits(&block, 5)[..2], [33.0 * 9.0 - 9.0, -9.0]);
    }

    #[test]
    fn six_bit_values() {
        let mut block = [0u8; 210];
        block[208..].copy_from_slice(&[0x00, 0x3c]);
        block[192..208].iter_mut().enumerate().for_each(|(at, scale)| *scale = (at as i8 - 8) as u8);
        block[64 + 32 + 5] = 0xa0; // 둘째 절반, 넷째 줄, 다섯째 값의 아래 4비트
        block[128 + 32 + 5] = 0b1100_0000;
        assert_eq!(six_bits(&block, 0)[0], -8.0 * -32.0);
        assert_eq!(six_bits(&block, 7)[5], 6.0 * f32::from(0b11_1010u8 - 32));
    }
}
