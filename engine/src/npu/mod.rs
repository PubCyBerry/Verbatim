//! NPU에서 실행하는 encoder.
//!
//! encoder만 NPU가 실행하고 decoder는 CPU가 실행한다. transcribe.cpp는 encoder의 출력이 필요할 때 여기서 등록한 함수를
//! 부르고, verbatim-nn은 `ExternalEncoder`를 부른다.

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

use std::{any::Any, path::Path, sync::Arc};

use verbatim_nn::{cohere, qwen, whisper};

use self::length::Lengths;
use crate::{Result, sys};

/// 세션에 연결한 encoder. 세션보다 오래 살아야 한다.
pub(crate) type Encoder = Arc<dyn Any + Send + Sync>;

/// NPU에 연결하고 그 이름을 돌려준다. 기기에 쓸 수 있는 NPU가 없으면 이유를 돌려준다.
///
/// `library_dir`은 앱의 native 라이브러리가 있는 폴더다. DSP가 실행할 코드를 거기서 찾는다.
#[cfg(qnn)]
pub fn init(library_dir: &Path) -> Result<&'static str> {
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

/// `dir`에 있는 encoder를 열어 세션에 연결한다. `arch`는 transcribe.cpp가 알려 준 모델 구조다.
///
/// # Safety
/// `session`은 열려 있는 세션이어야 하고, 돌려받은 encoder를 세션보다 오래 갖고 있어야 한다.
#[cfg(qnn)]
pub(crate) unsafe fn attach(session: *mut sys::transcribe_session, arch: &str, dir: &Path) -> Result<Encoder> {
    // SAFETY: 등록하는 함수마다 받는 encoder의 형식이 맞고, encoder는 Arc 안에 있어 옮겨지지 않는다.
    unsafe {
        match arch {
            "whisper" => connect(whisper_encoder::Encoder::open(dir)?, |encoder| {
                sys::transcribe_whisper_set_cross_kv_source(session, Some(whisper_encoder::cross_kv), encoder)
            }),
            "cohere_v2" => connect(cohere_encoder::Encoder::open(dir)?, |encoder| {
                sys::transcribe_cohere_v2_set_encoder(session, Some(cohere_encoder::encode), encoder)
            }),
            "qwen3_asr" => connect(qwen_encoder::Encoder::open(dir)?, |encoder| {
                sys::transcribe_qwen3_asr_set_encoder(session, Some(qwen_encoder::encode), encoder)
            }),
            _ => Err(format!("no NPU encoder for {arch}")),
        }
    }
}

/// 콜백은 encoder를 공유 참조로 받으므로 Mutex에 넣는다. 부르는 것은 세션을 쓰는 스레드 하나뿐이다.
#[cfg(qnn)]
fn connect<T: Send + 'static>(
    encoder: T,
    register: impl FnOnce(*mut std::ffi::c_void) -> sys::transcribe_status,
) -> Result<Encoder> {
    let encoder = Arc::new(std::sync::Mutex::new(encoder));
    crate::runtime::check(register(Arc::as_ptr(&encoder).cast_mut().cast()))?;
    Ok(encoder)
}

/// 콜백이 돌려주는 값.
#[cfg(qnn)]
mod code {
    use std::ffi::c_int;

    pub const DONE: c_int = 0;
    /// 음성이 그래프가 받는 길이보다 길다. transcribe.cpp가 CPU에서 encoder를 실행한다.
    pub const TOO_LONG: c_int = 1;
    pub const FAILED: c_int = -1;
}

#[cfg(not(qnn))]
const UNSUPPORTED: &str = "this build has no NPU support";

#[cfg(not(qnn))]
pub fn init(_library_dir: &Path) -> Result<&'static str> {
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

/// # Safety
/// 아무 일도 하지 않으므로 지킬 조건이 없다.
#[cfg(not(qnn))]
pub(crate) unsafe fn attach(_session: *mut sys::transcribe_session, _arch: &str, _dir: &Path) -> Result<Encoder> {
    Err(UNSUPPORTED.to_owned())
}
