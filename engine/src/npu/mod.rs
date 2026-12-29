//! NPU에서 실행하는 encoder.
//!
//! encoder만 NPU가 실행하고 decoder는 CPU가 실행한다. verbatim-nn은 encoder의 출력이 필요할 때 `ExternalEncoder`를 부른다.

#[cfg(qnn)]
mod cohere_encoder;
#[cfg(any(qnn, test))]
mod known;
#[cfg(any(qnn, test))]
mod layout;
pub(crate) mod length;
#[cfg(qnn)]
mod qnn;
#[cfg(qnn)]
mod qwen_encoder;
#[cfg(qnn)]
mod whisper_encoder;

#[cfg(qnn)]
pub use qnn::run_graph;

use std::path::Path;

use verbatim_nn::{cohere, qwen, whisper};

use self::length::Lengths;
use crate::Result;

/// 찾은 NPU.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// 한 줄짜리 설명. 예: "Hexagon HTP v79, SoC 69, QNN 2.53.0"
    pub name: String,
    /// Hexagon의 세대. 드라이버가 알려 주지 않으면 0이다.
    pub hexagon: u32,
}

/// NPU에 연결하고 그 이름과 세대를 돌려준다. 기기에 쓸 수 있는 NPU가 없으면 이유를 돌려준다.
///
/// `library_dir`은 앱의 native 라이브러리가 있는 폴더다. DSP가 실행할 코드를 거기서 찾는다.
#[cfg(qnn)]
pub fn init(library_dir: &Path) -> Result<&'static Found> {
    qnn::init(library_dir)
}

/// `dir`에 있는 Cohere Transcribe 2의 encoder를 연다. 그래프가 받는 길이도 돌려준다.
#[cfg(qnn)]
pub(crate) fn cohere_encoder(dir: &Path) -> Result<(Box<dyn cohere::ExternalEncoder>, Lengths)> {
    let encoder = cohere_encoder::Encoder::open(dir)?;
    let lengths = encoder.lengths();
    Ok((Box::new(encoder), lengths))
}

/// `dir`에 있는 Qwen3-ASR의 encoder를 연다.
#[cfg(qnn)]
pub(crate) fn qwen_encoder(dir: &Path) -> Result<Box<dyn qwen::ExternalEncoder>> {
    Ok(Box::new(qwen_encoder::Encoder::open(dir)?))
}

/// `dir`에 있는 Whisper의 encoder를 연다.
#[cfg(qnn)]
pub(crate) fn whisper_encoder(dir: &Path) -> Result<Box<dyn whisper::ExternalEncoder>> {
    Ok(Box::new(whisper_encoder::Encoder::open(dir)?))
}

#[cfg(not(qnn))]
const UNSUPPORTED: &str = "this build has no NPU support";

#[cfg(not(qnn))]
pub fn init(_library_dir: &Path) -> Result<&'static Found> {
    Err(UNSUPPORTED.to_owned())
}

#[cfg(not(qnn))]
pub(crate) fn cohere_encoder(_dir: &Path) -> Result<(Box<dyn cohere::ExternalEncoder>, Lengths)> {
    Err(UNSUPPORTED.to_owned())
}

#[cfg(not(qnn))]
pub(crate) fn qwen_encoder(_dir: &Path) -> Result<Box<dyn qwen::ExternalEncoder>> {
    Err(UNSUPPORTED.to_owned())
}

#[cfg(not(qnn))]
pub(crate) fn whisper_encoder(_dir: &Path) -> Result<Box<dyn whisper::ExternalEncoder>> {
    Err(UNSUPPORTED.to_owned())
}
