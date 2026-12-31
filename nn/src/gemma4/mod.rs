//! Gemma 4. 층마다 토큰의 embedding을 따로 읽고, 뒤의 층은 앞 층의 key와 value를 함께 쓰는 언어 모델.

mod chat;
mod config;
#[cfg(windows)]
mod gpu;
mod model;

pub use chat::open;
#[cfg(windows)]
pub use chat::open_on_gpu;
pub use config::{ARCHITECTURE, Config};
#[cfg(windows)]
pub use gpu::OnGpu;
pub use model::Gemma4;
