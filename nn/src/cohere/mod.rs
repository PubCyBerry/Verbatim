//! Cohere Transcribe 2. Nano(456M)와 2B가 같은 코드를 쓴다.

mod align;
pub(crate) mod chunk;
mod config;
mod decoding;
mod encoder;
mod gpu;
mod heads;
mod language;
mod second;
mod session;

pub use align::{Labels, Scores, Targets};
pub use config::{ARCHITECTURE, Config, DECODER, Style};
pub use decoding::ExternalDecoder;
pub use encoder::{Encoded, Encoder};
#[cfg(windows)]
pub use gpu::load_on_gpu;
pub use gpu::{GpuEncoder, load_gpu_decoder};
pub use heads::{Boundary, Ctc};
pub use language::LONG;
pub use second::Second;
pub use session::{External, ExternalEncoder, Options, Output, Session};
