//! 블록마다 배율을 다시 양자화한 GGUF 형식(Q4_K, Q5_K, Q6_K)을 f32로 푼다. 한 블록은 값 256개다.

use crate::kernels::{Source, vec::f16_to_f32};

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

/// 값 64개마다 32바이트에 나뉘어 있는 4비트 값을 푼다. `high`가 있으면 다섯째 비트를 더한다.
fn four_bits(block: &[u8], values: &[u8], high: Option<&[u8]>, out: &mut Vec<f32>) {
    let (scale, min) = (half(block), half(&block[2..]));
    for (index, values) in values.as_chunks::<32>().0.iter().flat_map(|values| [(0, values), (4, values)]).enumerate() {
        let (shift, values) = values;
        let (own_scale, own_min) = scale_and_min(&block[4..16], index);
        let (scale, min) = (scale * own_scale, min * own_min);
        out.extend(values.iter().enumerate().map(|(at, value)| {
            let high = high.map_or(0, |high| (high[at] >> index & 1) << 4);
            scale * f32::from(value >> shift & 15 | high) - min
        }));
    }
}

fn six_bits(block: &[u8], out: &mut Vec<f32>) {
    let (low, high, scales) = (&block[..128], &block[128..192], &block[192..208]);
    let scale = half(&block[208..]);
    for index in 0..256 {
        let (part, at) = (index / 128, index % 128);
        let (row, column) = (at / 32, at % 32);
        let low = low[part * 64 + row % 2 * 32 + column] >> (row / 2 * 4) & 15;
        let high = high[part * 32 + column] >> (row * 2) & 3;
        let own = f32::from(scales[index / 16].cast_signed());
        out.push(scale * own * (f32::from(low | high << 4) - 32.0));
    }
}

/// 다른 형식이면 `None`.
pub fn unpack(source: Source) -> Option<Vec<f32>> {
    let mut out = Vec::new();
    match source {
        Source::Q4K(bytes) => {
            bytes.as_chunks::<144>().0.iter().for_each(|block| four_bits(block, &block[16..], None, &mut out));
        }
        Source::Q5K(bytes) => {
            let blocks = bytes.as_chunks::<176>().0.iter();
            blocks.for_each(|block| four_bits(block, &block[48..], Some(&block[16..48]), &mut out));
        }
        Source::Q6K(bytes) => bytes.as_chunks::<210>().0.iter().for_each(|block| six_bits(block, &mut out)),
        _ => return None,
    }
    Some(out)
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
        let values = unpack(Source::Q5K(&block)).unwrap();
        assert_eq!(values.len(), 256);
        assert_eq!(values[..2], [3.0 * 23.0 - 1.0, -1.0]);
        assert_eq!(values[160..162], [33.0 * 9.0 - 9.0, -9.0]);
    }

    #[test]
    fn six_bit_values() {
        let mut block = [0u8; 210];
        block[208..].copy_from_slice(&[0x00, 0x3c]);
        block[192..208].iter_mut().enumerate().for_each(|(at, scale)| *scale = (at as i8 - 8) as u8);
        block[64 + 32 + 5] = 0xa0; // 둘째 절반, 넷째 줄, 다섯째 값의 아래 4비트
        block[128 + 32 + 5] = 0b1100_0000;
        let values = unpack(Source::Q6K(&block)).unwrap();
        assert_eq!(values[0], -8.0 * -32.0);
        assert_eq!(values[128 + 96 + 5], 6.0 * f32::from(0b11_1010u8 - 32));
    }
}
