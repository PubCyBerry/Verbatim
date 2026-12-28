//! Verbatim 앱. 화면(WebView)과 받아쓰기 엔진을 잇는다.

// PC용 빌드에는 Android에서만 부르는 함수가 있다. 쓰지 않는 코드는 Android용 빌드가 찾는다.
// 말한 글과 모델의 답이 시스템의 기록에 남지 않게, 로그는 verbatim_engine의 info!와 error!로만 적는다.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

mod audio;
mod autotest;
mod controller;
mod driver;
// adb의 방송은 Android에만 있다.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
mod export;
mod files;
mod learned;
mod panics;
mod platform;
mod prefs;
mod records;
mod screens;
mod sent;
mod sound;
mod tape;
mod view;

#[cfg(target_os = "android")]
use std::sync::Mutex;
use std::{sync::OnceLock, thread};

#[cfg(target_os = "android")]
use tauri::{AppHandle, RunEvent, WebviewWindowBuilder};
use tauri::{Manager, Window, WindowEvent, ipc::Channel};
use verbatim_core::ipc::{Command, Event};
#[cfg(target_os = "android")]
use verbatim_core::keyboard::Setup;
#[cfg(target_os = "android")]
use verbatim_engine::error;

use controller::Controller;

/// 앱의 버전.
const VERSION: &str = include_str!("../../version.txt").trim_ascii_end();

/// tauri.conf.json에 있는 창의 이름.
const SCREEN: &str = "main";

/// 앞의 창이 없어지기를 기다리는 activity의 번호.
#[cfg(target_os = "android")]
static WAITING: Mutex<Option<i32>> = Mutex::new(None);

static CONTROLLER: OnceLock<&'static Controller> = OnceLock::new();

/// 앱의 제어부. 화면과 음성 키보드 가운데 먼저 시작한 쪽이 만든다.
fn controller() -> &'static Controller {
    CONTROLLER.get_or_init(|| Controller::start(platform::dirs(), VERSION))
}

/// 화면이 열렸다. 지금까지의 상태와 앞으로 바뀌는 것을 `screen`으로 보낸다.
#[tauri::command]
fn subscribe(screen: Channel<Event>) {
    // 보내지 못하면 화면이 사라진 것이고, 다시 열릴 때 전체 상태를 받는다.
    controller().view.attach(Box::new(move |event| drop(screen.send(event))));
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
            platform::attach(app.get_webview_window(SCREEN).expect("the window is in tauri.conf.json"));
            controller().refresh_keyboard();
            if platform::gave_up_new_screen() {
                controller().view.notice_on_screen("새 화면을 열지 못해 이전 화면으로 바꿨습니다");
            }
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
            let waiting = WAITING.lock().unwrap().is_some();
            if waiting || controller().in_use() || platform::keyboard_setup() == Setup::Chosen {
                api.prevent_exit();
            }
        }
        RunEvent::ActivityRequested { activity_id, .. } => {
            // 앱이 켜지는 도중에 다시 열면 앞의 activity가 없어지기 전에 새 activity가 온다. 같은 이름의 창은 하나만 만들 수 있다.
            if app.get_webview_window(SCREEN).is_some() {
                *WAITING.lock().unwrap() = Some(activity_id);
                platform::close_screen();
            } else {
                open_screen(app, activity_id);
            }
        }
        RunEvent::WindowEvent { event: WindowEvent::Destroyed, .. } if WAITING.lock().unwrap().is_some() => {
            // wry는 앞의 창이 쓰던 것을 메인 스레드에서 창의 이름으로 지운다. 그 전에 만들면 새 창이 쓸 것까지 지워진다.
            let app = app.clone();
            platform::after_main(move || {
                let handle = app.clone();
                let sent = app.run_on_main_thread(move || {
                    let waiting = WAITING.lock().unwrap().take();
                    if let Some(activity_id) = waiting {
                        open_screen(&handle, activity_id);
                    }
                });
                if let Err(e) = sent {
                    error!("Verbatim", "screen: {e}");
                }
            });
        }
        _ => {}
    }
}

/// activity에 화면을 만든다. 그 사이에 activity가 없어졌으면 만들지 못하고, 앱을 다시 열 때 새로 만든다.
#[cfg(target_os = "android")]
fn open_screen(app: &AppHandle, activity_id: i32) {
    let config = &app.config().app.windows[0];
    match WebviewWindowBuilder::from_config(app, config).and_then(|w| w.activity_id(activity_id).build()) {
        Ok(window) => platform::attach(window),
        Err(e) => error!("Verbatim", "screen: {e}"),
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
