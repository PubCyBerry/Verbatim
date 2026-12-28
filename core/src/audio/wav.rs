use std::fmt;

use super::SAMPLE_RATE;

/// WAV를 읽지 못한 이유.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WavError {
    NotWav,
    Encoding { format: u16, bits: u16 },
    SampleRate(u32),
    NoChannels,
    NoData,
}

impl fmt::Display for WavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotWav => write!(f, "WAV 파일이 아닙니다"),
            Self::Encoding { format, bits } => write!(f, "PCM 16-bit WAV만 지원합니다 (format={format}, bits={bits})"),
            Self::SampleRate(rate) => write!(f, "16 kHz WAV만 지원합니다 (입력 {rate} Hz)"),
            Self::NoChannels => write!(f, "채널 정보가 없습니다"),
            Self::NoData => write!(f, "WAV data chunk를 찾지 못했습니다"),
        }
    }
}

impl std::error::Error for WavError {}

/// 16 kHz PCM 16-bit WAV를 mono float 샘플로 푼다. 다채널은 평균해서 mono로 만든다.
pub fn decode_wav(bytes: &[u8]) -> Result<Vec<f32>, WavError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(WavError::NotWav);
    }
    let u16_at = |pos: usize| bytes.get(pos..pos + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |pos: usize| bytes.get(pos..pos + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));

    let (mut format, mut channels, mut sample_rate, mut bits) = (0, 0, 0, 0);
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let len = u32_at(pos + 4) as usize;
        let body = pos + 8;
        match &bytes[pos..pos + 4] {
            b"fmt " => {
                format = u16_at(body);
                channels = usize::from(u16_at(body + 2));
                sample_rate = u32_at(body + 4);
                bits = u16_at(body + 14);
            }
            b"data" => {
                if format != 1 || bits != 16 {
                    return Err(WavError::Encoding { format, bits });
                }
                if sample_rate as usize != SAMPLE_RATE {
                    return Err(WavError::SampleRate(sample_rate));
                }
                if channels == 0 {
                    return Err(WavError::NoChannels);
                }
                let data = &bytes[body..bytes.len().min(body.saturating_add(len))];
                return Ok(data
                    .chunks_exact(2 * channels)
                    .map(|frame| {
                        let sum: i32 = frame.as_chunks().0.iter().map(|&s| i32::from(i16::from_le_bytes(s))).sum();
                        sum as f32 / (32768.0 * channels as f32)
                    })
                    .collect());
            }
            _ => {}
        }
        // 길이가 홀수인 chunk 뒤에는 padding 1바이트가 온다.
        pos = body.saturating_add(len).saturating_add(len & 1);
    }
    Err(WavError::NoData)
}

/// [`wav_header`]의 길이.
pub const WAV_HEADER: usize = 44;

/// WAV 파일 하나에 적을 수 있는 샘플의 수. 머리가 길이를 32비트로 적는다. 37시간쯤이다.
pub const WAV_MOST: u64 = (u32::MAX as u64 - WAV_HEADER as u64) / 2;

/// 샘플 `samples`개가 뒤에 오는 16 kHz mono PCM 16-bit WAV의 머리.
pub fn wav_header(samples: u64) -> [u8; WAV_HEADER] {
    let data = 2 * samples.min(WAV_MOST) as u32;
    let rate = SAMPLE_RATE as u32;
    let mut header = [0; WAV_HEADER];
    let parts: [&[u8]; 13] = [
        b"RIFF",
        &(data + WAV_HEADER as u32 - 8).to_le_bytes(),
        b"WAVE",
        b"fmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &1u16.to_le_bytes(),
        &rate.to_le_bytes(),
        &(2 * rate).to_le_bytes(),
        &2u16.to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
        &data.to_le_bytes(),
    ];
    let mut at = 0;
    for part in parts {
        header[at..at + part.len()].copy_from_slice(part);
        at += part.len();
    }
    header
}

/// [`encode_pcm`]으로 바꾼 것을 샘플로 되돌려 `out`의 뒤에 붙인다.
pub fn decode_pcm(bytes: &[u8], out: &mut Vec<f32>) {
    out.extend(bytes.as_chunks().0.iter().map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0));
}

/// 샘플을 PCM 16-bit로 바꿔 `out`의 뒤에 붙인다. [`decode_wav`]로 다시 읽을 수 있다.
pub fn encode_pcm(samples: &[f32], out: &mut Vec<u8>) {
    // 범위를 벗어난 값은 `as`가 끝값으로 바꾼다.
    out.extend(samples.iter().flat_map(|sample| ((sample * 32768.0).round() as i16).to_le_bytes()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_back() {
        let samples = [0.0, 0.5, -0.5, 32767.0 / 32768.0, -1.0];
        let mut bytes = wav_header(5).to_vec();
        assert_eq!(bytes, wav(16_000, 1, &[0; 5], false)[..WAV_HEADER]);
        encode_pcm(&samples, &mut bytes);
        assert_eq!(decode_wav(&bytes).unwrap(), samples);
        let mut again = Vec::new();
        decode_pcm(&bytes[WAV_HEADER..], &mut again);
        assert_eq!(again, samples);
        // 너무 큰 소리는 잘린다.
        let mut loud = Vec::new();
        encode_pcm(&[1.5, -1.5], &mut loud);
        assert_eq!(loud, [i16::MAX.to_le_bytes(), i16::MIN.to_le_bytes()].concat());
        assert_eq!(wav_header(u64::MAX)[4..8], (u32::MAX - 9).to_le_bytes());
    }

    fn wav(sample_rate: u32, channels: u16, samples: &[i16], extra_chunk: bool) -> Vec<u8> {
        let data_len = samples.len() as u32 * 2;
        let extra = if extra_chunk { 8 + 3 + 1 } else { 0 };
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend((36 + extra + data_len).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(channels.to_le_bytes());
        out.extend(sample_rate.to_le_bytes());
        out.extend((sample_rate * u32::from(channels) * 2).to_le_bytes());
        out.extend((channels * 2).to_le_bytes());
        out.extend(16u16.to_le_bytes());
        if extra_chunk {
            out.extend(b"LIST");
            out.extend(3u32.to_le_bytes());
            out.extend([1, 2, 3, 0]);
        }
        out.extend(b"data");
        out.extend(data_len.to_le_bytes());
        out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }

    #[test]
    fn mono_wav_is_decoded_to_floats() {
        let pcm = decode_wav(&wav(16_000, 1, &[0, 16384, -16384, 32767, -32768], false)).unwrap();
        assert_eq!(pcm, [0.0, 0.5, -0.5, 32767.0 / 32768.0, -1.0]);
    }

    #[test]
    fn stereo_wav_is_averaged_to_mono() {
        let pcm = decode_wav(&wav(16_000, 2, &[16384, 0, -16384, -16384], false)).unwrap();
        assert_eq!(pcm, [0.25, -0.5]);
    }

    #[test]
    fn chunks_before_data_are_skipped() {
        let pcm = decode_wav(&wav(16_000, 1, &[16384, -16384], true)).unwrap();
        assert_eq!(pcm, [0.5, -0.5]);
    }

    #[test]
    fn other_sample_rates_are_rejected() {
        assert_eq!(decode_wav(&wav(44_100, 1, &[0, 0], false)), Err(WavError::SampleRate(44_100)));
    }

    #[test]
    fn non_wav_data_is_rejected() {
        assert_eq!(decode_wav(&[0; 64]), Err(WavError::NotWav));
    }

    #[test]
    fn a_file_cut_in_the_middle_gives_what_is_there() {
        let mut bytes = wav(16_000, 1, &[16384, -16384, 0], false);
        bytes.truncate(bytes.len() - 3);
        assert_eq!(decode_wav(&bytes).unwrap(), [0.5]);
    }
}
