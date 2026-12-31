//! 이 프로그램과 PC의 메모리, 폴더, 한 번만 실행.

use std::{env, path::PathBuf};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::{CreateMutexW, GetCurrentProcess, TerminateProcess},
        },
        UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW},
    },
    core::{BOOL, HSTRING, w},
};

/// 물리 메모리에 올라와 있는 크기와 그 최댓값(바이트). 읽지 못하면 0이다.
pub fn working_set() -> [u64; 2] {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: 받을 자리와 그 크기를 넘긴다.
    match unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) } {
        Ok(()) => [counters.WorkingSetSize as u64, counters.PeakWorkingSetSize as u64],
        Err(_) => [0; 2],
    }
}

/// 더 쓸 수 있는 메모리(바이트). 물리 메모리와 커밋 메모리 가운데 적은 쪽이다. 커밋 메모리가 없으면 물리 메모리가 남아도 할당이 실패한다.
pub fn available_memory() -> Option<u64> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: 크기를 적은 자리를 넘긴다.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullAvailPhys.min(status.ullAvailPageFile))
}

/// 다른 스레드를 기다리지 않고 바로 끝낸다. 오류 보고를 남기지 않는다.
pub fn end() -> ! {
    // SAFETY: 이 프로세스 자신을 끝낸다.
    _ = unsafe { TerminateProcess(GetCurrentProcess(), 1) };
    std::process::abort()
}

/// 이 사용자의 앱 자료를 두는 폴더. 다른 PC로 옮겨지지 않는다.
pub fn local_folder() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|folder| folder.is_absolute())
}

/// 사용자가 Windows의 설정에서 고른 화면의 모양.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    /// "애니메이션 효과"를 껐는지 여부.
    pub still: bool,
    /// "텍스트 크기". 보통이 1이다.
    pub text: f32,
}

impl Look {
    pub fn read() -> Self {
        let light = number(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme");
        let text = number(r"Software\Microsoft\Accessibility", "TextScaleFactor");
        let mut moves = BOOL::from(true);
        // SAFETY: 이 설정은 `BOOL` 하나를 적고, 적을 자리는 부르는 동안 살아 있다. 읽지 못하면 처음 값이 남는다.
        _ = unsafe {
            let place = Some((&raw mut moves).cast());
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, place, Default::default())
        };
        let text = text.map_or(1.0, |percent| percent as f32 / 100.0).clamp(1.0, 2.25);
        Self { dark: light == Some(0), still: !moves.as_bool(), text }
    }
}

/// 이 사용자의 레지스트리에 있는 수. 없으면 `None`.
fn number(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: 형식을 DWORD로 제한했으므로 `value`의 크기만큼만 적는다.
    let read = unsafe {
        let place = Some((&raw mut value).cast());
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_DWORD, None, place, Some(&mut size))
    };
    read.is_ok().then_some(value)
}

/// 이 앱이 실행 중이라는 표시. 버리면 다른 프로세스가 실행할 수 있다.
pub struct Only(HANDLE);

impl Only {
    /// 이미 실행 중이면 `None`.
    pub fn take() -> Option<Self> {
        // SAFETY: 이름은 상수이고, 받은 것은 `drop`이 닫는다.
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\dev.verbatim.app")).ok()?;
            let running = GetLastError() == ERROR_ALREADY_EXISTS;
            let only = Self(mutex);
            (!running).then_some(only)
        }
    }
}

impl Drop for Only {
    fn drop(&mut self) {
        // SAFETY: `take`가 받은 것을 한 번 닫는다.
        drop(unsafe { CloseHandle(self.0) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_read() {
        let [now, peak] = working_set();
        assert!(now > 1 << 20 && peak >= now);
        assert!(available_memory().unwrap() > 1 << 20);
    }

    #[test]
    fn the_app_runs_once() {
        let first = Only::take().expect("no other copy is running");
        assert!(Only::take().is_none());
        drop(first);
        assert!(Only::take().is_some());
    }
}
