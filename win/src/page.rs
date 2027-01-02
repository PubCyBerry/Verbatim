//! 웹 브라우저로 페이지를 연다.

use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

/// `https`로 시작하는 주소만 연다. 셸은 파일의 경로를 받으면 그 파일을 실행한다.
pub fn open(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("it is not a page".to_owned());
    }
    let url = HSTRING::from(url);
    // SAFETY: 모든 글은 부르는 동안 살아 있고 0으로 끝난다.
    let done = unsafe { ShellExecuteW(None, w!("open"), &url, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // 32보다 크면 열었다.
    let code = done.0 as usize;
    if code > 32 { Ok(()) } else { Err(format!("code {code}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_are_opened() {
        for wrong in ["C:\\Windows\\notepad.exe", "notepad", "file:///C:/", "http://example.com", ""] {
            assert!(open(wrong).is_err(), "{wrong}");
        }
    }
}
