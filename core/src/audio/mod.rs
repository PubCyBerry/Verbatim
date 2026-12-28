//! 16 kHz mono float 오디오를 다루는 로직.

mod buffer;
pub mod level;
mod resample;
mod wav;

pub use buffer::AudioBuffer;
pub use resample::{Resampler, mix};
pub use wav::{WAV_HEADER, WAV_MOST, WavError, decode_pcm, decode_wav, encode_pcm, wav_header};

/// 앱이 쓰는 샘플 속도. 모델과 VAD가 모두 이 값을 받는다.
pub const SAMPLE_RATE: usize = 16_000;

/// 입력 조각 하나의 샘플 수(32 ms). Silero VAD의 프레임 길이와 같다.
pub const CHUNK_SAMPLES: usize = 512;

/// 샘플 수를 ms로 바꾼다.
pub fn samples_to_ms(samples: usize) -> u64 {
    samples as u64 * 1000 / SAMPLE_RATE as u64
}
