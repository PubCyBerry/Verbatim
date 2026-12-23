//! Qwen3-ASR. 음성을 embedding으로 바꿔 대화의 사용자 자리에 넣으면 언어 모델이 글을 이어 쓴다.

mod encoder;
mod session;

pub use encoder::{Encoder, EncoderConfig};
pub use session::{ExternalEncoder, Options, Session};

/// GGUF의 `general.architecture`.
pub const ARCHITECTURE: &str = "qwen3_asr";
