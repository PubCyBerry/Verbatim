//! Verbatim의 화면. Leptos로 만들고 WebView에서 실행한다.
//!
//! 화면은 받아쓴 글이나 설정을 갖지 않는다. 앱이 보낸 [`Event`]를 그리고, 누른 것을 [`Command`](verbatim_core::ipc::Command)로
//! 보낸다.

// 말한 글과 모델의 답이 시스템의 기록에 남지 않게, 로그는 verbatim_engine의 info!와 error!로만 적는다.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]

mod app;
mod bridge;
mod calendar;
mod dock;
mod drag;
mod living;
mod meter;
mod motion;
mod nav;
mod overlay;
mod pages;
mod reading;
mod rolling;
mod rows;
mod shuffle;
mod stage;
mod store;
mod toast;
mod widgets;

use leptos::prelude::*;
use verbatim_core::ipc::Event;
use wasm_bindgen::prelude::*;

use app::App;
use store::Store;

#[wasm_bindgen(start)]
pub fn start() {
    let store = Store::new();
    let mut shown = false;
    bridge::subscribe(move |event| {
        // 처음 받는 상태로 화면을 그린다. 그 전에 그리면 모델이 없는 화면이 잠깐 보인다.
        let show = !shown && matches!(event, Event::State(_));
        store.apply(event);
        if show {
            shown = true;
            bridge::report_first_paint();
            mount_to_body(move || view! { <App store /> });
            bridge::report_theme_changes();
        }
    });
}
