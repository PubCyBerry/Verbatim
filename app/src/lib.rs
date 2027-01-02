//! Verbatim 앱. 화면과 받아쓰기 엔진을 잇는다.

// PC용 빌드에는 Android에서만 부르는 함수가 있다. 쓰지 않는 코드는 Android용 빌드가 찾는다.
// 말한 글과 모델의 답이 시스템의 기록에 남지 않게, 로그는 verbatim_engine의 info!와 error!로만 적는다.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

mod audio;
mod autotest;
// 화면은 Android에만 있다.
mod bell;
mod controller;
mod driver;
// adb의 방송은 Android에만 있다.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
mod export;
mod files;
mod gpu_checks;
mod key;
mod learned;
mod panics;
mod people;
mod platform;
mod prefs;
mod records;
mod sent;
mod sound;
mod tape;
mod update;
mod view;

use std::sync::OnceLock;

use controller::Controller;

/// 앱의 버전.
const VERSION: &str = include_str!("../../version.txt").trim_ascii_end();

static CONTROLLER: OnceLock<&'static Controller> = OnceLock::new();

/// 앱의 제어부. 화면과 음성 키보드 가운데 먼저 시작한 쪽이 만든다.
fn controller() -> &'static Controller {
    CONTROLLER.get_or_init(|| Controller::start(platform::dirs(), VERSION))
}

/// PC에서 앱을 시작한다. Android에서는 시스템이 클래스의 메서드를 부른다(`xtask/src/class.rs`).
#[cfg(not(target_os = "android"))]
pub fn run() {
    platform::run();
}
