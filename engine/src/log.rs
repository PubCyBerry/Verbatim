//! 로그. Android에서는 logcat에, PC에서는 stderr에 쓴다.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[cfg(target_os = "android")]
pub fn write(level: Level, tag: &str, message: &str) {
    use std::ffi::{CString, c_char, c_int};

    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    let priority = match level {
        Level::Info => 4,
        Level::Warn => 5,
        Level::Error => 6,
    };
    let text = |s: &str| CString::new(s.replace('\0', " ")).expect("NUL is replaced");
    let (tag, message) = (text(tag), text(message));
    // SAFETY: 두 문자열은 호출이 끝날 때까지 살아 있다.
    unsafe { __android_log_write(priority, tag.as_ptr(), message.as_ptr()) };
}

#[cfg(not(target_os = "android"))]
#[allow(clippy::print_stderr)]
pub fn write(level: Level, tag: &str, message: &str) {
    eprintln!("{level:?} {tag}: {message}");
}

#[macro_export]
macro_rules! info {
    ($tag:expr, $($arg:tt)+) => { $crate::log::write($crate::log::Level::Info, $tag, &format!($($arg)+)) };
}

#[macro_export]
macro_rules! error {
    ($tag:expr, $($arg:tt)+) => { $crate::log::write($crate::log::Level::Error, $tag, &format!($($arg)+)) };
}
