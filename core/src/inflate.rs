//! deflate와 gzip으로 압축된 데이터를 푼다.

use std::io::{self, Read, Write};

use flate2::read::{DeflateDecoder, GzDecoder};
use sha2::{Digest, Sha256};

const BUFFER: usize = 1 << 16;

/// 압축된 데이터를 `input`에서 읽어 풀어서 `output`에 쓰고, 푼 데이터의 SHA-256(소문자 16진수)을 돌려준다.
///
/// 푼 데이터가 `max_bytes`를 넘으면 중단한다. `keep_going`은 버퍼 하나를 처리할 때마다 부르며, 오류를 돌려주면
/// 거기서 멈추고 그 오류를 돌려준다. 압축된 데이터가 잘못되었으면 [`io::ErrorKind::InvalidData`]로 실패한다.
pub fn inflate_raw(
    input: impl Read,
    mut output: impl Write,
    max_bytes: u64,
    mut keep_going: impl FnMut() -> io::Result<()>,
) -> io::Result<String> {
    // zip의 항목에는 zlib header가 없다.
    let mut decoder = DeflateDecoder::new(input);
    let mut digest = Sha256::new();
    let mut buffer = vec![0; BUFFER];
    let mut written = 0;
    loop {
        let n = decoder.read(&mut buffer).map_err(|e| {
            let what = match e.kind() {
                io::ErrorKind::UnexpectedEof => "중간에 끝났습니다",
                io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => "손상됐습니다",
                // 파일을 읽지 못했다.
                _ => return e,
            };
            io::Error::new(io::ErrorKind::InvalidData, format!("압축된 데이터가 {what}"))
        })?;
        if n == 0 {
            return Ok(hex(&digest.finalize()));
        }
        written += n as u64;
        if written > max_bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "압축을 푼 크기가 예상보다 큽니다"));
        }
        output.write_all(&buffer[..n])?;
        digest.update(&buffer[..n]);
        keep_going()?;
    }
}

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

/// `input`을 끝까지 읽어 SHA-256(소문자 16진수)을 구한다. `keep_going`은 [`inflate_raw`]와 같다.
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
    use flate2::{
        Compression,
        write::{DeflateEncoder, GzEncoder},
    };

    use super::*;

    /// 압축이 잘 되는 부분과 안 되는 부분이 섞인 데이터. 버퍼 크기보다 크다.
    fn plain() -> Vec<u8> {
        (0..300_000usize).map(|i| if i % 1000 < 500 { (i / 1000) as u8 } else { (i * 31 + i / 7) as u8 }).collect()
    }

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn inflate(input: &[u8], max_bytes: u64) -> io::Result<(Vec<u8>, String)> {
        let mut out = Vec::new();
        let hash = inflate_raw(input, &mut out, max_bytes, || Ok(()))?;
        Ok((out, hash))
    }

    #[test]
    fn inflates_data_and_returns_its_hash() {
        let plain = plain();
        let (out, hash) = inflate(&deflate(&plain), plain.len() as u64).unwrap();
        assert!(out == plain);
        assert_eq!(hash, sha256(&plain[..], || Ok(())).unwrap());
    }

    #[test]
    fn hashes_match_a_known_value() {
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(&b"abc"[..], || Ok(())).unwrap(), expected);
    }

    #[test]
    fn data_after_the_compressed_stream_is_ignored() {
        // 앱은 zip에서 압축된 범위만 받지만, 범위 뒤에 다른 바이트가 있어도 결과는 같아야 한다.
        let mut bytes = deflate(b"encoder");
        bytes.extend(b"PK\x01\x02");
        assert_eq!(inflate(&bytes, 100).unwrap().0, b"encoder");
    }

    #[test]
    fn rejects_truncated_data() {
        let plain = plain();
        let compressed = deflate(&plain);
        let error = inflate(&compressed[..compressed.len() / 2], plain.len() as u64).unwrap_err();
        assert_eq!(error.to_string(), "압축된 데이터가 중간에 끝났습니다");
    }

    #[test]
    fn rejects_data_that_is_not_deflate() {
        let error = inflate(&[0xff; 4096], 1 << 20).unwrap_err();
        assert_eq!(error.to_string(), "압축된 데이터가 손상됐습니다");
    }

    #[test]
    fn stops_when_the_output_is_larger_than_expected() {
        let plain = plain();
        let error = inflate(&deflate(&plain), plain.len() as u64 - 1).unwrap_err();
        assert_eq!(error.to_string(), "압축을 푼 크기가 예상보다 큽니다");
    }

    #[test]
    fn stops_when_asked_to() {
        let error =
            inflate_raw(&deflate(&plain())[..], io::sink(), u64::MAX, || Err(io::Error::other("취소"))).unwrap_err();
        assert_eq!(error.to_string(), "취소");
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
