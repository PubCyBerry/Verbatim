//! 큰 파일을 모두 읽지 않고 구별하는 값.

const PIECE: usize = 4096;
const PIECES: usize = 256;

/// 고르게 떨어진 조각 [`PIECES`]개와 길이로 구한 값. 조각은 처음과 끝을 포함한다.
///
/// 받은 파일이 온전한지 확인하는 데는 쓰지 않는다. 조각 사이가 달라진 것은 알아내지 못한다.
pub fn fingerprint(bytes: &[u8]) -> u64 {
    let last = bytes.len().saturating_sub(PIECE);
    let piece = |i: usize| {
        let start = (last as u64 * i as u64 / (PIECES as u64 - 1)) as usize;
        &bytes[start..bytes.len().min(start + PIECE)]
    };
    // FNV-1a.
    let mix = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    let length = (bytes.len() as u64).to_le_bytes();
    (0..PIECES).map(piece).chain([&length[..]]).flatten().fold(0xcbf2_9ce4_8422_2325, mix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_the_middle_and_the_length_all_count() {
        let file = vec![7; 3_000_000];
        let changed = |at: usize| {
            let mut other = file.clone();
            other[at] = 8;
            fingerprint(&other)
        };
        let own = fingerprint(&file);
        assert_eq!(own, fingerprint(&file.clone()));
        for at in [0, PIECE - 1, file.len() - 1, (file.len() - PIECE) / (PIECES - 1) * 100 + 200] {
            assert_ne!(own, changed(at), "{at}");
        }
        assert_ne!(own, fingerprint(&file[1..]));
    }

    #[test]
    fn short_files_work() {
        assert_ne!(fingerprint(&[]), fingerprint(&[0]));
        assert_ne!(fingerprint(&[1, 2]), fingerprint(&[2, 1]));
    }
}
