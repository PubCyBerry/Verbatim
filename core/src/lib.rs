//! 앱, 화면, 개발 도구가 함께 쓰는 형식과 로직. 운영체제와 네이티브 라이브러리에 의존하는 코드는 두지 않는다.

// 말한 글과 모델의 답이 시스템의 기록에 남지 않게, 로그는 verbatim_engine의 info!와 error!로만 적는다.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]

pub mod audio;
pub mod autotest;
pub mod bidi;
pub mod catalog;
pub mod check;
pub mod clip;
pub mod compare;
pub mod device;
pub mod dictionary;
#[cfg(not(target_arch = "wasm32"))]
pub mod download;
pub mod fingerprint;
pub mod flow;
pub mod fmt;
pub mod guard;
pub mod haptic;
pub mod import;
#[cfg(not(target_arch = "wasm32"))]
pub mod inflate;
pub mod ipc;
pub mod keyboard;
pub mod keys;
pub mod language;
pub mod moves;
pub mod paint;
pub mod partial;
pub mod phrases;
pub mod play;
pub mod polish;
pub mod power;
pub mod prose;
pub mod record;
pub mod refine;
pub mod rewrite;
pub mod sample;
pub mod screenshot;
pub mod settings;
pub mod shown;
pub mod sound;
pub mod speaker;
pub mod spring;
pub mod state;
pub mod text;
pub mod vad;
pub mod words;
pub mod work;
pub mod wrap;
pub mod writer;
