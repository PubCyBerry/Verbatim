//! 받아쓰기 엔진.
//!
//! 모델은 verbatim-nn이 실행한다. NPU를 쓰는 QNN도 감싸고, 그 위에서 마이크 입력을 구간으로 나누어 전사한다.

// 말한 글과 모델의 답이 시스템의 기록에 남지 않게, 로그는 verbatim_engine의 info!와 error!로만 적는다.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]

pub mod asr;
mod background;
pub mod before;
pub mod check;
pub mod diarizer;
pub mod followup;
pub mod gpu;
pub mod log;
mod missed;
pub mod npu;
pub mod pack;
pub mod recheck;
pub mod samples;
pub mod session;
pub mod vad;
pub mod worker;
pub mod writer;

/// 오류는 화면과 로그에 그대로 적는 글이다.
pub type Result<T> = std::result::Result<T, String>;
