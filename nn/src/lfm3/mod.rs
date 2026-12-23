//! LFM3. 합성곱 층과 attention 층이 번갈아 있는 언어 모델.

mod chat;
mod config;
mod model;
mod state;

pub use chat::open;
pub use config::{ARCHITECTURE, Config, Kind};
pub use model::Lfm3;
