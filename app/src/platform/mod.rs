//! 운영체제의 기능.

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
use std::fs;
use std::path::PathBuf;

use crate::sent::Sent;

#[cfg(target_os = "android")]
pub use android::*;
#[cfg(not(target_os = "android"))]
pub use desktop::*;

/// 사용자가 허용해야 쓸 수 있는 기능.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Microphone,
    /// 앱이 가려진 동안의 상태와 멈춤 버튼을 보여 주는 알림.
    Notifications,
    /// 기기의 모든 사진. 찍은 화면을 알아차리는 데 쓴다.
    Images,
}

/// 다른 앱으로 보낼 것.
#[derive(Debug, PartialEq, Eq)]
pub enum Outgoing {
    Text(String),
    File(Sent),
}

/// 앱이 쓰는 폴더.
#[derive(Clone, Debug)]
pub struct Dirs {
    /// 앱 내부 저장소. 설정과 기록을 둔다.
    pub files: PathBuf,
    /// 앱 전용 외부 저장소. 자동 시험의 입력과 결과를 두며 adb로 읽고 쓸 수 있다.
    pub external: PathBuf,
    /// 모델 파일. 외부 저장소의 `models` 폴더.
    pub models: PathBuf,
    /// APK에서 풀린 네이티브 라이브러리의 폴더.
    pub native_libs: PathBuf,
}

/// 저장한 소리를 듣는 중에 알게 된 것. 자리는 ms다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Heard {
    /// 여기까지 들었다.
    At(u64),
    /// 전화가 왔거나 이어폰이 빠졌다. 여기에서 멈춰야 한다.
    Interrupted(u64),
    /// 끝까지 들었거나 시스템이 멈췄다.
    Ended,
}

/// 배터리에서 읽은 값.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    /// 배터리 전류(µA). 방전일 때의 부호는 기기마다 다르다.
    pub micro_amps: i32,
    /// 배터리에 남은 전하량(µAh).
    pub micro_amp_hours: i32,
}

/// 시스템이 배터리 상태가 바뀔 때 알리는 값.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatteryStatus {
    /// 충전기에 연결돼 있는지 여부. 연결돼 있으면 읽은 전류에 충전 전류가 섞인다.
    pub plugged: bool,
    pub milli_volts: i32,
    /// 남은 배터리(%). 모르면 `None`.
    pub percent: Option<u8>,
}

/// 앱 프로세스가 지금 물리 메모리에 올려 둔 크기(RSS). mmap으로 연 모델 가중치 중 읽힌 부분도 포함된다. 읽지 못하면 0.
pub fn rss_bytes() -> u64 {
    #[cfg(windows)]
    return verbatim_win::process::working_set()[0];
    #[cfg(not(windows))]
    process_status("VmRSS:")
}

/// 프로세스가 시작된 뒤 RSS의 최댓값. 읽지 못하면 0.
pub fn peak_rss_bytes() -> u64 {
    #[cfg(windows)]
    return verbatim_win::process::working_set()[1];
    #[cfg(not(windows))]
    process_status("VmHWM:")
}

#[cfg(not(windows))]
fn process_status(key: &str) -> u64 {
    // "VmRSS:    123456 kB"
    kilobytes("/proc/self/status", key).unwrap_or(0)
}

/// 다른 앱을 끝내지 않고 더 쓸 수 있는 메모리. 알 수 없으면 모자라지 않은 것으로 본다.
pub fn available_memory() -> u64 {
    #[cfg(windows)]
    return verbatim_win::process::available_memory().unwrap_or(u64::MAX);
    #[cfg(not(windows))]
    kilobytes("/proc/meminfo", "MemAvailable:").unwrap_or(u64::MAX)
}

/// kB로 적힌 값을 바이트로 읽는다.
#[cfg(not(windows))]
fn kilobytes(file: &str, key: &str) -> Option<u64> {
    let text = fs::read_to_string(file).ok()?;
    let value = text.lines().find_map(|line| line.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
    value.map(|value| value * 1024)
}
