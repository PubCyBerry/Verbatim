//! 앱, 화면, 개발 도구가 함께 쓰는 형식과 로직. 운영체제와 네이티브 라이브러리에 의존하는 코드는 두지 않는다.

pub mod audio;
pub mod autotest;
pub mod catalog;
pub mod check;
pub mod device;
pub mod dictionary;
#[cfg(not(target_arch = "wasm32"))]
pub mod download;
pub mod fmt;
#[cfg(not(target_arch = "wasm32"))]
pub mod inflate;
pub mod ipc;
pub mod keyboard;
pub mod partial;
pub mod polish;
pub mod power;
pub mod prose;
pub mod record;
pub mod sample;
pub mod settings;
pub mod speaker;
pub mod state;
pub mod text;
pub mod vad;
pub mod work;
