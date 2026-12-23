//! Gemma 4. 층마다 토큰의 embedding을 따로 읽고, 뒤의 층은 앞 층의 key와 value를 함께 쓰는 언어 모델.

mod chat;
mod config;
mod model;

pub use chat::open;
pub use config::{ARCHITECTURE, Config};
pub use model::Gemma4;
