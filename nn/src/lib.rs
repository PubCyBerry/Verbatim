//! 음성 인식 모델과 언어 모델을 실행하는 엔진.
//!
//! - [`kernels`]: 스레드 풀, 양자화 행렬곱, 벡터 수학
//! - [`gpu`]: GPU에 맡기는 계산
//! - [`audio`]: FFT, mel, Silero VAD
//! - [`diar`]: 화자 구분
//! - [`gguf`]: 모델 파일 읽기
//! - [`attention`]: attention과 위치를 나타내는 회전
//! - [`decoder`], [`generate`], [`draft`]: 모델들이 함께 쓰는 decoder와 추측 해독
//! - [`history`], [`transcript`]: 음성 인식 모델들이 함께 쓰는 앞선 전사의 기록과 결과
//! - [`text`]: tokenizer와 Unicode 처리
//! - [`cohere`]: Cohere Transcribe 2
//! - [`qwen`]: Qwen3-ASR 계열의 음성 인식 모델
//! - [`tiny`]: TinyASR의 음성 인식 모델
//! - [`whisper`]: OpenAI Whisper
//! - [`chat`]: 언어 모델에 묻고 답을 받는 방법
//! - [`prefix`]: 읽어 둔 지시문의 상태를 저장하는 파일
//! - [`qwen3`]: Qwen3 언어 모델
//! - [`lfm3`]: LFM3 계열의 언어 모델
//! - [`raon1`]: Raon-1 nano 언어 모델
//! - [`gemma4`]: Gemma 4 언어 모델
//! - [`refine`]: 글을 다듬는 모델

// 말한 글과 모델의 답이 시스템의 기록에 남지 않게, 로그는 verbatim_engine의 info!와 error!로만 적는다.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]

pub mod attention;
pub mod audio;
mod bundle;
pub mod chat;
pub mod cohere;
pub mod decoder;
pub mod diar;
pub mod draft;
pub mod gemma4;
pub mod generate;
pub mod gguf;
pub mod gpu;
pub mod history;
pub mod kernels;
pub mod lfm3;
mod list_draft;
mod pace;
pub mod prefix;
mod quote;
pub mod qwen;
pub mod qwen3;
pub mod raon1;
pub mod refine;
mod rough;
mod state;
mod store;
pub mod text;
pub mod tiny;
pub mod transcript;
mod unpack;
mod weigh;
pub mod whisper;

pub use bundle::{Large, Origin, Suspect, Unfit, check_large, evict, origin, unfinished};
pub use store::{Unsaved, clean, clean_prefixes, is_saved};

/// 오류. 모델 파일이 잘못되었거나 입력이 맞지 않는 이유를 담는다.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
