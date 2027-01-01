//! gzip으로 압축된 데이터를 풀고 SHA-256을 구한다.

use std::io::{self, Read};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};

/// gzip으로 압축된 데이터인지 여부.
pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b])
}

/// gzip으로 압축된 `input`을 메모리에 푼다. 푼 데이터가 `max_bytes`를 넘으면 실패한다.
pub fn gunzip(input: impl Read, max_bytes: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    GzDecoder::new(input).take(max_bytes + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max_bytes {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "압축을 푼 크기가 예상보다 큽니다"));
    }
    Ok(out)
}

/// `input`을 끝까지 읽어 SHA-256(소문자 16진수)을 구한다. `keep_going`은 버퍼 하나를 처리할 때마다 부르며,
/// 오류를 돌려주면 거기서 멈추고 그 오류를 돌려준다.
pub fn sha256(mut input: impl Read, mut keep_going: impl FnMut() -> io::Result<()>) -> io::Result<String> {
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            return Ok(hex(&digest.finalize()));
        }
        digest.update(&buffer[..n]);
        keep_going()?;
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::{Compression, write::GzEncoder};

    use super::*;

    #[test]
    fn hashes_match_a_known_value() {
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(&b"abc"[..], || Ok(())).unwrap(), expected);
    }

    #[test]
    fn a_gzip_file_is_unpacked_within_its_limit() {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&[7; 1000]).unwrap();
        let packed = encoder.finish().unwrap();
        assert!(is_gzip(&packed) && !is_gzip(b"GGUF"));
        assert_eq!(gunzip(&packed[..], 1000).unwrap(), [7; 1000]);
        assert!(gunzip(&packed[..], 999).is_err());
        assert!(gunzip(&packed[..packed.len() - 9], 1000).is_err());
    }
}
