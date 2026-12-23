//! Verbatim 앱. 화면(WebView)과 받아쓰기 엔진을 잇는다.

// PC용 빌드에는 Android에서만 부르는 함수가 있다. 쓰지 않는 코드는 Android용 빌드가 찾는다.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

mod audio;
mod autotest;
mod controller;
mod driver;
mod files;
mod learned;
mod platform;
mod prefs;
mod records;
mod view;

use std::{sync::OnceLock, thread};

#[cfg(target_os = "android")]
use tauri::{AppHandle, RunEvent, WebviewWindowBuilder};
use tauri::{Manager, Window, WindowEvent, ipc::Channel};
use verbatim_core::ipc::{Command, Event};
#[cfg(target_os = "android")]
use verbatim_core::keyboard::Setup;

use controller::Controller;

/// 앱의 버전.
const VERSION: &str = include_str!("../../version.txt").trim_ascii_end();

static CONTROLLER: OnceLock<&'static Controller> = OnceLock::new();

/// 앱의 제어부. 화면과 음성 키보드 가운데 먼저 시작한 쪽이 만든다.
fn controller() -> &'static Controller {
    CONTROLLER.get_or_init(|| Controller::start(platform::dirs(), VERSION))
}

/// 화면이 열렸다. 지금까지의 상태와 앞으로 바뀌는 것을 `screen`으로 보낸다.
#[tauri::command]
fn subscribe(screen: Channel<Event>) {
    controller().view.attach(screen);
}

#[tauri::command]
fn act(command: Command) {
    controller().act(command);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 창과 WebView를 만드는 동안 모델을 열고 기록을 읽는다.
    thread::spawn(controller);
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![subscribe, act])
        .on_window_event(on_window_event)
        .setup(|app| {
            platform::attach(app.get_webview_window("main").expect("the window is in tauri.conf.json"));
            controller().refresh_keyboard();
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app can be started")
        .run(|_app, _event| {
            #[cfg(target_os = "android")]
            on_run_event(_app, _event);
        });
}

/// 하던 일이 남아 있거나 음성 키보드를 쓰고 있으면 activity가 없어져도 앱을 끝내지 않고, 앱을 다시 열면 화면을 새로 만든다.
///
/// 음성 키보드는 앱과 같은 프로세스에서 실행된다. 앱을 끝내면 키보드도 끝나, 다음에 입력란을 누를 때 모델을 처음부터 연다.
#[cfg(target_os = "android")]
fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        RunEvent::ExitRequested { api, .. } => {
            if controller().in_use() || platform::keyboard_setup() == Setup::Chosen {
                api.prevent_exit();
            }
        }
        RunEvent::ActivityRequested { activity_id, .. } => {
            let config = &app.config().app.windows[0];
            let window =
                WebviewWindowBuilder::from_config(app, config).and_then(|w| w.activity_id(activity_id).build());
            platform::attach(window.expect("the window can be created again"));
        }
        _ => {}
    }
}

fn on_window_event(_: &Window, event: &WindowEvent) {
    match event {
        #[cfg(mobile)]
        WindowEvent::Resumed => controller().on_resumed(),
        WindowEvent::Focused(true) => {
            platform::match_theme();
            platform::match_text_size();
            // 시스템의 창에서 키보드를 켜거나 고르고 돌아왔을 수 있다.
            controller().refresh_keyboard();
        }
        WindowEvent::Destroyed => {
            platform::detach();
            controller().view.detach();
        }
        _ => {}
    }
}
