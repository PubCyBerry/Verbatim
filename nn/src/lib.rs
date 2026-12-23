//! 음성 인식 모델을 CPU에서 실행하는 엔진.
//!
//! - [`kernels`]: 스레드 풀, 양자화 행렬곱, 벡터 수학
//! - [`audio`]: FFT, mel, Silero VAD
//! - [`gguf`]: 모델 파일 읽기
//! - [`text`]: tokenizer와 Unicode 처리
//! - [`cohere`]: Cohere Transcribe 2

pub mod audio;
pub mod cohere;
pub mod gguf;
pub mod kernels;
pub mod text;
mod unpack;

/// 오류. 모델 파일이 잘못되었거나 입력이 맞지 않는 이유를 담는다.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
