//! Tauri가 WebView에 넣어 주는 함수로 앱과 메시지를 주고받는다.

use std::cell::RefCell;

use leptos::prelude::window;
use serde::Serialize;
use verbatim_core::{
    haptic::Haptic,
    ipc::{Command, Event},
    settings::Change,
};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{PerformanceObserver, PerformanceObserverEntryList, PerformanceObserverInit};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(command: &str, arguments: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"])]
    type Channel;

    #[wasm_bindgen(constructor, js_namespace = ["window", "__TAURI__", "core"])]
    fn new() -> Channel;

    #[wasm_bindgen(method, setter)]
    fn set_onmessage(this: &Channel, handler: JsValue);
}

thread_local! {
    /// 뒤로 가기를 누를 때마다 부르는 함수.
    static ON_BACK: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}

/// 앱이 보내는 변경 사항을 받기 시작한다.
pub fn subscribe(mut on_event: impl FnMut(Event) + 'static) {
    let channel = Channel::new();
    channel.set_onmessage(handler(move |message| match serde_wasm_bindgen::from_value(message) {
        Ok(event) => on_event(event),
        Err(e) => web_sys::console::error_1(&e.into()),
    }));
    let arguments = js_sys::Object::new();
    js_sys::Reflect::set(&arguments, &"screen".into(), &channel).expect("a new object accepts any key");
    call("subscribe", arguments.into());
}

/// 앱에 요청을 보낸다.
pub fn send(command: Command) {
    #[derive(Serialize)]
    struct Arguments {
        command: Command,
    }
    // 값이 없음을 undefined로 적으면 앱이 읽지 못하므로 JSON과 같은 모양으로 만든다.
    let format = serde_wasm_bindgen::Serializer::json_compatible();
    let arguments = Arguments { command }.serialize(&format).expect("a command can be written as JSON");
    call("act", arguments);
}

pub fn change(change: Change) {
    send(Command::Change(change));
}

pub fn feel(haptic: Haptic) {
    send(Command::Feel(haptic));
}

/// 뒤로 가기를 누를 때마다 `on_back`을 부른다.
pub fn listen_for_back(on_back: impl FnMut() + 'static) {
    ON_BACK.set(Some(Box::new(on_back)));
}

/// 기기의 뒤로 가기를 눌렀다.
pub fn press_back() {
    ON_BACK.with_borrow_mut(|on_back| {
        if let Some(on_back) = on_back {
            on_back();
        }
    });
}

/// 화면의 내용이 처음 그려지면 앱에 알린다. 내용을 만들기 전에 부른다.
pub fn report_first_paint() {
    let handler = handler(|entries| {
        let entries: &PerformanceObserverEntryList = entries.unchecked_ref();
        if entries.get_entries_by_name("first-contentful-paint").length() > 0 {
            send(Command::Drawn);
        }
    });
    if let Ok(observer) = PerformanceObserver::new(handler.unchecked_ref()) {
        let kinds = js_sys::Array::of1(&"paint".into());
        observer.observe(&PerformanceObserverInit::new(&kinds));
    }
}

/// 시스템의 화면 모드가 바뀔 때마다 앱에 알린다.
pub fn report_theme_changes() {
    let dark = window().match_media("(prefers-color-scheme: dark)").ok().flatten();
    if let Some(dark) = dark {
        let handler = handler(|_| send(Command::ThemeChanged));
        let _ = dark.add_event_listener_with_callback("change", handler.unchecked_ref());
    }
}

fn call(command: &'static str, arguments: JsValue) {
    spawn_local(async move {
        if let Err(e) = invoke(command, arguments).await {
            web_sys::console::error_1(&e);
        }
    });
}

/// 화면이 닫힐 때까지 없어지지 않는 JavaScript 함수.
fn handler(f: impl FnMut(JsValue) + 'static) -> JsValue {
    Closure::<dyn FnMut(JsValue)>::new(f).into_js_value()
}
