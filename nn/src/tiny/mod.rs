//! TinyASR의 음성 인식 모델. 언어 하나를 받아쓰는 Zapformer encoder와 TDT transducer다.
//!
//! 파일은 GGUF가 아니라 TZF이고, 가중치를 다시 놓은 것을 파일로 저장하지 않는다. 구조와 파일 형식은 <https://github.com/dkaraush/tinyasr>(Apache-2.0, c2e03f264)의 것을 옮겼다.

mod encoder;
mod fbank;
mod file;
mod front;
mod linear;
mod search;
mod session;
mod zapformer;
mod zipformer;

pub use encoder::Encoder;
pub use fbank::Fbank;
pub use file::File;
pub use search::{Decoder, Token};
pub use session::Session;
