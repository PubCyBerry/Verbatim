//! 토큰이 되풀이되는 정도를 재는 압축률.
//!
//! Whisper는 만든 토큰을 zlib으로 압축해 원래 크기의 몇 분의 일이 되는지를 보고 되풀이를 알아낸다. 크기만 필요하므로
//! 압축한 바이트는 만들지 않는다. zlib과 몇 바이트까지 다를 수 있지만, 2.4배를 넘는지 보는 데는 영향이 없다.

use std::{cmp::Reverse, collections::BinaryHeap};

/// 토큰을 2바이트씩 적은 것과 그것을 압축한 것의 크기의 비.
pub fn ratio(tokens: &[u32]) -> f32 {
    if tokens.is_empty() {
        return 0.0;
    }
    let bytes: Vec<u8> = tokens.iter().flat_map(|&token| (token as u16).to_le_bytes()).collect();
    bytes.len() as f32 / size(&bytes) as f32
}

/// zlib의 머리말 2바이트와 검사값 4바이트.
const WRAPPER: usize = 6;
const SHORTEST: usize = 3;
const LONGEST: usize = 258;
/// 블록의 끝을 나타내는 부호.
const END: usize = 256;

/// `bytes`를 deflate 블록 하나로 압축했을 때의 바이트 수.
fn size(bytes: &[u8]) -> usize {
    let mut literals = [0u32; 286];
    let mut distances = [0u32; 30];
    let mut extra = 0;
    literals[END] = 1;

    let mut at = 0;
    while at < bytes.len() {
        let (length, distance) = longest(bytes, at);
        // 다음 자리에서 더 길게 맞으면 글자 하나를 그대로 적고 그쪽을 쓴다.
        if length < SHORTEST || (at + 1 < bytes.len() && longest(bytes, at + 1).0 > length) {
            literals[usize::from(bytes[at])] += 1;
            at += 1;
            continue;
        }
        let (code, bits) = length_code(length);
        literals[code] += 1;
        let (code, more) = distance_code(distance);
        distances[code] += 1;
        extra += bits + more;
        at += length;
    }

    let (literal_lengths, distance_lengths) = (code_lengths(&literals), code_lengths(&distances));
    let cost = |counts: &[u32], lengths: &[u32]| -> u32 { counts.iter().zip(lengths).map(|(a, b)| a * b).sum() };
    let dynamic = table(&literal_lengths, &distance_lengths)
        + cost(&literals, &literal_lengths)
        + cost(&distances, &distance_lengths);
    let fixed_length = |code: usize| match code {
        0..=143 | 280.. => 8,
        144..=255 => 9,
        _ => 7,
    };
    let fixed: u32 = literals.iter().enumerate().map(|(code, count)| count * fixed_length(code)).sum::<u32>()
        + 5 * distances.iter().sum::<u32>();
    // 블록의 종류를 적는 3비트가 앞에 붙는다.
    let compressed = (3 + extra + dynamic.min(fixed)).div_ceil(8) as usize;
    WRAPPER + compressed.min(bytes.len() + 5)
}

/// `at`에서 시작하는 글이 앞에서 나온 적이 있으면 가장 길게 맞는 길이와 거리. 토큰이 수백 개뿐이라 모든 자리를 본다.
fn longest(bytes: &[u8], at: usize) -> (usize, usize) {
    let most = LONGEST.min(bytes.len() - at);
    let mut best = (0, 0);
    for start in (0..at).rev() {
        let length = (0..most).take_while(|&i| bytes[start + i] == bytes[at + i]).count();
        if length > best.0 {
            best = (length, at - start);
        }
    }
    best
}

/// 길이를 나타내는 부호와 덧붙는 비트 수.
fn length_code(length: usize) -> (usize, u32) {
    match length - SHORTEST {
        255 => (285, 0),
        value @ 0..=7 => (257 + value, 0),
        value => {
            let bits = value.ilog2() - 2;
            (257 + 4 * bits as usize + (value >> bits), bits)
        }
    }
}

fn distance_code(distance: usize) -> (usize, u32) {
    match distance - 1 {
        value @ 0..=3 => (value, 0),
        value => {
            let bits = value.ilog2() - 1;
            (2 * bits as usize + (value >> bits), bits)
        }
    }
}

/// 나온 횟수로 정한 Huffman 부호의 길이. 토큰 수백 개로는 부호가 deflate의 한도인 15비트보다 길어지지 않는다.
fn code_lengths(counts: &[u32]) -> Vec<u32> {
    let mut lengths = vec![0; counts.len()];
    let mut queue: BinaryHeap<_> = (counts.iter().enumerate())
        .filter(|(_, count)| **count > 0)
        .map(|(code, &count)| Reverse((count, vec![code])))
        .collect();
    if let (1, Some(Reverse((_, codes)))) = (queue.len(), queue.peek()) {
        lengths[codes[0]] = 1;
    }
    while queue.len() > 1 {
        let (Some(Reverse((a, mut codes))), Some(Reverse((b, others)))) = (queue.pop(), queue.pop()) else { break };
        codes.extend(others);
        codes.iter().for_each(|&code| lengths[code] += 1);
        queue.push(Reverse((a + b, codes)));
    }
    lengths
}

/// 부호의 길이를 적은 표의 비트 수.
fn table(literals: &[u32], distances: &[u32]) -> u32 {
    let used = |lengths: &[u32], least: usize| {
        lengths.iter().rposition(|&length| length > 0).map_or(least, |last| (last + 1).max(least))
    };
    let all = [&literals[..used(literals, 257)], &distances[..used(distances, 1)]].concat();
    let mut counts = [0u32; 19];
    let mut extra = 0;
    let mut rest = &all[..];
    while let Some(&length) = rest.first() {
        let run = rest.iter().take_while(|&&other| other == length).count();
        // 16은 앞의 길이를 3~6번, 17은 0을 3~10번, 18은 0을 11~138번 되풀이한다.
        let taken = if length == 0 && run >= 3 {
            let taken = run.min(138);
            let (code, bits) = if taken < 11 { (17, 3) } else { (18, 7) };
            counts[code] += 1;
            extra += bits;
            taken
        } else {
            counts[length as usize] += 1;
            let mut taken = 1;
            while length > 0 && run - taken >= 3 {
                counts[16] += 1;
                extra += 2;
                taken += (run - taken).min(6);
            }
            taken
        };
        rest = &rest[taken..];
    }
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let lengths = code_lengths(&counts);
    let written = ORDER.iter().rposition(|&code| lengths[code] > 0).map_or(4, |last| (last + 1).max(4));
    14 + 3 * written as u32 + extra + counts.iter().zip(&lengths).map(|(a, b)| a * b).sum::<u32>()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기준값은 Python의 `zlib.compress(bytes, 6)`의 길이다.
    #[test]
    fn the_size_is_close_to_zlib() {
        let make = |kind: &str, count: usize| -> Vec<u8> {
            let mut x = 12345u32;
            let mut token = |i: usize| {
                x = (x.wrapping_mul(1_103_515_245).wrapping_add(12345)) & 0x7fff_ffff;
                match kind {
                    "varied" => (x >> 8) % 50000,
                    "loop" => [401, 7, 1022, 88, 40000][i % 5],
                    "mixed" if i % 40 < 25 => (x >> 8) % 50000,
                    "mixed" => [401, 7, 1022][i % 3],
                    _ => (x >> 8) % 60,
                }
            };
            (0..count).flat_map(|i| (token(i) as u16).to_le_bytes()).collect()
        };
        for (kind, sizes) in ZLIB {
            for (count, expected) in [1, 30, 256].into_iter().zip(sizes) {
                let own = size(&make(kind, count));
                assert!(own.abs_diff(expected) <= 3 + expected / 50, "{kind} {count}: {own} {expected}");
            }
        }
    }

    const ZLIB: [(&str, [usize; 3]); 4] =
        [("varied", [10, 71, 523]), ("loop", [10, 21, 24]), ("mixed", [10, 68, 378]), ("few", [10, 59, 308])];

    #[test]
    fn repeated_tokens_have_a_high_ratio() {
        let words: Vec<u32> = (0..60).map(|i| i * 733 % 50000).collect();
        assert!(ratio(&words) < 1.2);
        assert!(ratio(&words[..6].repeat(20)) > 2.4);
        assert_eq!(ratio(&[]), 0.0);
    }
}
