//! transcribe.cpp(C++)를 부르는 코드. 화자 구분 모델과, 직접 만든 엔진의 결과와 비교할 전사 모델을 실행한다.

mod encoder;
mod model;
pub(crate) mod sys;

pub(crate) use model::CppModel;

use std::{
    ffi::{CStr, CString, c_char, c_void},
    mem::MaybeUninit,
    path::Path,
    ptr,
    sync::OnceLock,
};

use crate::{Result, info, log};

/// 백엔드를 등록하고 로그를 연결한다. 모델을 열기 전에 부른다. 처음 부를 때만 일한다.
pub(crate) fn init() -> Result<()> {
    static DONE: OnceLock<Result<()>> = OnceLock::new();
    DONE.get_or_init(register).clone()
}

fn register() -> Result<()> {
    // SAFETY: 콜백은 인자로 받은 문자열만 읽고, 문자열은 호출되는 동안 살아 있다.
    unsafe { sys::transcribe_log_set(Some(forward_log), ptr::null_mut()) };
    // SAFETY: 라이브러리 안의 상수 문자열을 돌려준다.
    let commit = unsafe { text(sys::transcribe_version_commit()) };
    info!("verbatim-native", "transcribe.cpp {} ({commit})", version());

    let mut params = init_struct(sys::transcribe_backend_init_params_init);
    params.allowed_backends = sys::TRANSCRIBE_BACKEND_MASK_CPU;
    // SAFETY: params는 호출이 끝날 때까지 살아 있다.
    check(unsafe { sys::transcribe_init_backends_ex(&params) })
}

/// transcribe.cpp의 버전. 화면에 적는다.
pub fn version() -> &'static str {
    // SAFETY: 라이브러리 안의 상수 문자열을 돌려준다.
    unsafe { text(sys::transcribe_version()) }
}

pub(crate) fn check(status: sys::transcribe_status) -> Result<()> {
    if status == sys::transcribe_status::TRANSCRIBE_OK { Ok(()) } else { Err(status_text(status).to_owned()) }
}

fn status_text(status: sys::transcribe_status) -> &'static str {
    // SAFETY: 라이브러리 안의 상수 문자열을 돌려준다.
    unsafe { text(sys::transcribe_status_string(status.0 as i32)) }
}

/// C API의 `*_init` 함수로 구조체를 기본값으로 채운다.
pub(crate) fn init_struct<T>(init: unsafe extern "C" fn(*mut T)) -> T {
    let mut value = MaybeUninit::zeroed();
    // SAFETY: init은 구조체의 모든 필드를 쓴다. C 구조체라 0으로 채운 상태도 유효하다.
    unsafe {
        init(value.as_mut_ptr());
        value.assume_init()
    }
}

/// C 문자열. null이거나 UTF-8이 아니면 빈 문자열.
///
/// # Safety
/// `s`는 null이거나 `'a` 동안 바뀌지 않는 C 문자열이어야 한다.
pub(crate) unsafe fn text<'a>(s: *const c_char) -> &'a str {
    // SAFETY: 위의 조건을 호출하는 쪽이 지킨다.
    if s.is_null() { "" } else { unsafe { CStr::from_ptr(s) }.to_str().unwrap_or_default() }
}

pub(crate) fn path_text(path: &Path) -> Result<CString> {
    let text = path.to_str().ok_or_else(|| format!("the path is not UTF-8: {}", path.display()))?;
    CString::new(text).map_err(|e| e.to_string())
}

unsafe extern "C" fn forward_log(level: sys::transcribe_log_level, message: *const c_char, _: *mut c_void) {
    let level = match level {
        sys::transcribe_log_level::TRANSCRIBE_LOG_LEVEL_DEBUG => return,
        sys::transcribe_log_level::TRANSCRIBE_LOG_LEVEL_WARN => log::Level::Warn,
        sys::transcribe_log_level::TRANSCRIBE_LOG_LEVEL_ERROR => log::Level::Error,
        _ => log::Level::Info,
    };
    // SAFETY: 라이브러리가 넘긴 문자열은 이 호출이 끝날 때까지 유효하다.
    let message = unsafe { text(message) }.trim_end();
    if !message.is_empty() {
        log::write(level, "transcribe.cpp", message);
    }
}
