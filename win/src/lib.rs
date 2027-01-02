//! 받아쓰기 앱이 쓰는 Windows의 기능. 다른 앱의 칸에 글을 적고, 마이크를 듣고, 단축키와 사용자의 조작을 알아차린다.
//!
//! 무엇을 언제 적을지는 `verbatim_core::typist`와 `verbatim_core::shortcut`이 정한다. 말한 글과 칸에서 읽은 글은 오류나 로그에 적지
//! 않는다.
#![cfg(windows)]
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]

pub mod aim;
pub mod clip;
mod com;
pub mod field;
pub mod float;
pub mod input;
pub mod language;
pub mod mic;
pub mod page;
pub mod process;
pub mod startup;
pub mod tone;
pub mod tray;
pub mod watch;
