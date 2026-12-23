//! 앱의 화면 전체. 지금 화면과 아래 막대, 알림을 둔다.

use leptos::prelude::*;
use verbatim_core::{ipc::Look, state::State};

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
    // 마이크 버튼으로 시작했든 자동 시험처럼 화면 밖에서 시작했든, 듣기 시작하면 받아쓰는 화면을 연다.
    let recording = store.watch(State::dictating);
    Effect::new(move |before: Option<bool>| {
        let recording = recording.get();
        if recording && before != Some(true) {
            nav.open(Page::Dictation);
        }
        recording
    });
    let insets = move || {
        let Look { insets: [top, right, bottom, left], text, .. } = store.look.get();
        format!(
            ":root{{--inset-top:{top}px;--inset-right:{right}px;--inset-bottom:{bottom}px;--inset-left:{left}px;--text:{text}}}"
        )
    };
    view! {
        <style>{motion::tokens()}</style>
        <style>{insets}</style>
        <Stage />
        <Dock />
        <Toasts top=Signal::derive(move || store.windows.with(Vec::is_empty)) />
    }
}
