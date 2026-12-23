//! Raon-1 nano. 선형 attention 층과 압축한 key를 쓰는 attention 층이 섞여 있고, 층 사이를 네 줄로 잇는 언어 모델.

mod chat;
mod config;
mod linear;
mod model;
mod state;
mod streams;

pub use chat::open;
pub use config::{ARCHITECTURE, Config};
pub use model::Raon1;
