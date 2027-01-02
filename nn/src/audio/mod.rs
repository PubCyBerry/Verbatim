//! 음성 신호 처리: FFT, log-mel, Silero VAD.

pub mod fbank;
pub(crate) mod fft;
pub mod mel;
pub(crate) mod simd;
pub mod vad;

pub use fbank::{Edges, Fbank};
pub use mel::{Mel, MelConfig, Normalize, Pad, by_mel};
pub use vad::Vad;
