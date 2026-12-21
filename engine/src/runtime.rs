//! transcribe.cpp 전체에 적용되는 호출: 백엔드 등록, GPU 목록, 버전, 로그.

use std::{
    ffi::{CStr, c_char, c_void},
    mem::MaybeUninit,
    ptr,
};

use verbatim_core::device::{Backend, ComputeDevice};

use crate::{Result, info, log, sys};

/// 백엔드를 등록한다. 이 crate의 다른 함수보다 먼저, 프로세스에서 한 번만 부른다.
///
/// GPU 백엔드를 등록하면 driver 코드가 실행되므로, 그 도중에 앱이 종료된 적이 있는 백엔드는 `blocked`에 넣어 건너뛴다.
pub fn init(blocked: &[Backend]) -> Result<()> {
    // SAFETY: 콜백은 인자로 받은 문자열만 읽고, 문자열은 호출되는 동안 살아 있다.
    unsafe { sys::transcribe_log_set(Some(forward_log), ptr::null_mut()) };
    // SAFETY: 라이브러리 안의 상수 문자열을 돌려준다.
    let commit = unsafe { text(sys::transcribe_version_commit()) };
    info!("verbatim-native", "transcribe.cpp {} ({commit})", version());

    let mut params = init_struct(sys::transcribe_backend_init_params_init);
    params.allowed_backends = sys::TRANSCRIBE_BACKEND_MASK_CPU;
    // 런타임은 OpenCL을 "그 밖의 백엔드"로 분류한다.
    let gpus =
        [(Backend::Vulkan, sys::TRANSCRIBE_BACKEND_MASK_VULKAN), (Backend::OpenCl, sys::TRANSCRIBE_BACKEND_MASK_OTHER)];
    for (backend, mask) in gpus {
        if !blocked.contains(&backend) {
            params.allowed_backends |= mask;
        }
    }
    // SAFETY: params는 호출이 끝날 때까지 살아 있다.
    check(unsafe { sys::transcribe_init_backends_ex(&params) })
}

pub fn version() -> &'static str {
    // SAFETY: 라이브러리 안의 상수 문자열을 돌려준다.
    unsafe { text(sys::transcribe_version()) }
}

/// 등록된 GPU 장치.
pub fn gpus() -> Vec<ComputeDevice> {
    devices()
        .filter_map(|(_, info)| {
            // SAFETY: 장치 정보의 문자열은 프로세스가 끝날 때까지 유효하다.
            let (kind, name, description) = unsafe { (text(info.kind), text(info.name), text(info.description)) };
            ComputeDevice::gpu(kind, name, description, info.memory_total)
        })
        .collect()
}

/// 이름이 `name`인 장치.
pub(crate) fn device(name: &str) -> Result<sys::transcribe_device_t> {
    devices()
        // SAFETY: 장치 정보의 문자열은 프로세스가 끝날 때까지 유효하다.
        .find(|(_, info)| unsafe { text(info.name) } == name)
        .map(|(device, _)| device)
        .ok_or_else(|| format!("compute device {name} is not registered"))
}

fn devices() -> impl Iterator<Item = (sys::transcribe_device_t, sys::transcribe_device_info)> {
    // SAFETY: 인자가 없는 조회다.
    let count = unsafe { sys::transcribe_device_count() };
    (0..count).filter_map(|index| {
        let mut info = init_struct(sys::transcribe_device_info_init);
        // SAFETY: index는 범위 안이고 info는 초기화된 구조체다.
        unsafe {
            let device = sys::transcribe_device_get(index);
            check(sys::transcribe_device_get_info(device, &mut info)).ok()?;
            Some((device, info))
        }
    })
}

pub(crate) fn check(status: sys::transcribe_status) -> Result<()> {
    if status == sys::transcribe_status::TRANSCRIBE_OK { Ok(()) } else { Err(status_text(status).to_owned()) }
}

pub(crate) fn status_text(status: sys::transcribe_status) -> &'static str {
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
