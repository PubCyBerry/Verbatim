//! 앱의 화면 전체. 지금 화면과 아래 막대, 알림을 둔다.

use leptos::prelude::*;
use verbatim_core::state::State;

use crate::{
    bridge,
    dock::Dock,
    motion,
    nav::{Nav, Page},
    stage::Stage,
    store::Store,
    toast::Toasts,
};

#[component]
pub fn App(store: Store) -> impl IntoView {
    let nav = Nav::new();
    provide_context(store);
    provide_context(nav);
    bridge::listen_for_back(move || nav.press_back());
    // 자동 시험처럼 화면 밖에서 시작한 받아쓰기도 보여 준다.
    let recording = store.watch(State::dictating);
    Effect::new(move |before: Option<bool>| {
        let recording = recording.get();
        if recording && before != Some(true) {
            nav.open(Page::Dictation);
        }
        recording
    });
    let insets = move || {
        let [top, right, bottom, left] = store.look.get().insets;
        format!(":root{{--inset-top:{top}px;--inset-right:{right}px;--inset-bottom:{bottom}px;--inset-left:{left}px}}")
    };
    view! {
        <style>{motion::tokens()}</style>
        <style>{insets}</style>
        <Stage />
        <Dock />
        <Toasts />
    }
}
