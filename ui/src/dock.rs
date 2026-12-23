//! 화면 아래의 막대. 탭 사이에 마이크 버튼이 있고, 받아쓰는 화면에서는 마이크 버튼이 막대 전체로 늘어난다.

use std::time::Duration;

use js_sys::Date;
use leptos::{
    ev::{MouseEvent, PointerEvent},
    prelude::*,
};
use verbatim_core::{
    fmt,
    ipc::Command,
    state::{Engine, State},
};
use wasm_bindgen::JsCast;
use web_sys::Element;

use crate::{
    bridge, calendar,
    meter::Wave,
    nav::{Page, nav},
    overlay::Confirm,
    store::{Toast, store},
    widgets::{Icon, icon},
};

/// 이보다 오래 누르고 있으면 누르는 동안만 받아쓰는 것으로 보고, 손을 떼는 순간 멈춘다.
const HOLD_MS: f64 = 400.0;

const TABS: [(Page, &str, &str); 4] = [
    (Page::Home, icon::HOME, "홈"),
    (Page::History, icon::CLOCK, "기록"),
    (Page::Dictionary, icon::BOOK, "사전"),
    (Page::Settings, icon::TUNE, "설정"),
];

#[component]
pub fn Dock() -> impl IntoView {
    let nav = nav();
    let look = store().look;
    let wide = Memo::new(move |_| nav.page() == Page::Dictation);
    let tab = move |(page, path, label): (Page, &'static str, &'static str)| {
        let current = Memo::new(move |_| nav.page().tab() == page);
        view! {
            <button
                class="tab t-caption press"
                aria-current=move || current.get().then_some("page")
                on:click=move |_| nav.open(page)
            >
                <Icon path />
                {label}
            </button>
        }
    };
    let [home, history, dictionary, settings] = TABS.map(tab);
    view! {
        <footer class="dock" class:wide=wide hidden=move || look.get().typing>
            <nav class="tabs" inert=wide>{home} {history} <span /> {dictionary} {settings}</nav>
            <Pill wide />
        </footer>
    }
}

/// 마이크 버튼이면서 듣는 동안의 막대.
///
/// 짧게 누르면 다시 누를 때까지, 길게 누르면 누르는 동안만 받아쓴다.
#[component]
fn Pill(wide: Memo<bool>) -> impl IntoView {
    let (store, nav) = (store(), nav());
    let recording = store.watch(State::dictating);
    let transcribing = store.watch(|s| s.pending_finals > 0);
    let engine = store.watch(|s| s.engine.clone());

    // 모델이 준비되지 않았으면 이유를 알리고 받아쓰지 않는다.
    let start = move || match engine.get_untracked() {
        Engine::Ready(_) => {
            // 받아쓰는 화면에서 누르면 방금 받아쓴 글에 잇는다.
            bridge::send(Command::Start { resume: wide.get_untracked() });
            nav.open(Page::Dictation);
            true
        }
        Engine::Loading { .. } => {
            store.toast.set(Some(Toast { text: "모델을 여는 중입니다".to_owned(), undo: false }));
            false
        }
        Engine::NoModel | Engine::Failed(_) => {
            nav.open(Page::Models);
            false
        }
    };

    // 누르는 사이에 버튼의 모양이 바뀌므로, 바뀌지 않는 바깥 요소가 손가락을 따라간다.
    let pressed_at = StoredValue::new(None::<f64>);
    let down = move |event: PointerEvent| {
        if recording.get_untracked() || (wide.get_untracked() && transcribing.get_untracked()) {
            return;
        }
        if let Some(pill) = event.current_target().and_then(|target| target.dyn_into::<Element>().ok()) {
            let _ = pill.set_pointer_capture(event.pointer_id());
        }
        if start() {
            pressed_at.set_value(Some(Date::now()));
        }
    };
    let up = move |canceled: bool| {
        let Some(at) = pressed_at.try_update_value(Option::take).flatten() else { return };
        if canceled || Date::now() - at >= HOLD_MS {
            bridge::send(Command::Stop);
        }
    };
    // 화면 낭독기나 키보드로 누르면 pointer 이벤트 없이 click만 온다.
    let click = move |event: MouseEvent| {
        if event.detail() == 0 {
            start();
        }
    };

    let discarding = RwSignal::new(false);
    let discard = move || {
        bridge::send(Command::Discard);
        nav.back();
    };
    let cancel = move |_| {
        let said = store
            .pieces
            .with_untracked(|pieces| pieces.iter().any(|p| p.segment.with_untracked(|s| !s.text.is_empty())));
        if said { discarding.set(true) } else { discard() }
    };
    let content = move || {
        match (recording.get(), wide.get()) {
        (true, true) => view! {
            <button class="round press" aria-label="버리기" on:click=cancel><Icon path=icon::CLOSE /></button>
            <Wave />
            <Elapsed />
            <button class="round done press" aria-label="완료" on:click=|_| bridge::send(Command::Stop)>
                <Icon path=icon::CHECK />
            </button>
        }
        .into_any(),
        (true, false) => view! {
            <button class="mic" aria-label="받아쓰는 화면 열기" on:click=move |_| nav.open(Page::Dictation)><Wave /></button>
        }
        .into_any(),
        (false, true) if transcribing.get() => {
            view! { <span class="mic t-head"><i class="spinner" />"전사 중"</span> }.into_any()
        }
        (false, true) => {
            view! { <button class="mic t-head" on:click=click><Icon path=icon::MIC />"이어서 말하기"</button> }.into_any()
        }
        (false, false) => {
            view! { <button class="mic" aria-label="받아쓰기 시작" on:click=click><Icon path=icon::MIC /></button> }.into_any()
        }
    }
    };
    view! {
        <div
            class="pill"
            class:live=recording
            on:pointerdown=down
            on:pointerup=move |_| up(false)
            on:pointercancel=move |_| up(true)
            on:contextmenu=|event| event.prevent_default()
        >
            {content}
        </div>
        <Confirm open=discarding title="받아쓴 글을 버릴까요?" action="버리기" on_confirm=discard />
    }
}

/// 듣기 시작한 뒤 흐른 시간.
#[component]
fn Elapsed() -> impl IntoView {
    let since = store().watch(|s| s.recording_since);
    let now = RwSignal::new(calendar::now());
    let timer = set_interval_with_handle(move || now.set(calendar::now()), Duration::from_secs(1)).ok();
    on_cleanup(move || {
        if let Some(timer) = timer {
            timer.clear();
        }
    });
    view! { <span class="elapsed t-caption num">{move || fmt::clock(now.get().saturating_sub(since.get()))}</span> }
}
