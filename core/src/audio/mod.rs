//! 16 kHz mono float 오디오를 다루는 로직.

mod buffer;
mod downmix;
mod gain;
pub mod level;
mod wav;

pub use buffer::AudioBuffer;
pub use downmix::{MAX_LAG, StereoDownmix};
pub use gain::{AutoGain, MAX_GAIN_DB};
pub use wav::{WavError, decode_wav};

/// 앱이 쓰는 샘플 속도. 모델과 VAD가 모두 이 값을 받는다.
pub const SAMPLE_RATE: usize = 16_000;

/// 입력 조각 하나의 샘플 수(32 ms). Silero VAD의 프레임 길이와 같다.
pub const CHUNK_SAMPLES: usize = 512;

/// 입력 조각 하나.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioChunk {
    /// 16 kHz mono float 샘플.
    pub samples: Vec<f32>,
    /// 스테레오로 받은 입력이면 mono로 합치기 전 왼쪽, 오른쪽 채널의 peak.
    pub channel_peaks: Option<[f32; 2]>,
}

/// 샘플 수를 ms로 바꾼다.
pub fn samples_to_ms(samples: usize) -> u64 {
    samples as u64 * 1000 / SAMPLE_RATE as u64
}
