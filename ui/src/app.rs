//! 앱의 화면 전체. 지금 화면과 아래 막대, 알림을 둔다.

use leptos::prelude::*;
use verbatim_core::{
    ipc::{Command, Look},
    state::State,
};

use crate::{
    bridge,
    dock::Dock,
    motion,
    nav::{Nav, Page},
    overlay::Confirm,
    stage::Stage,
    store::Store,
    toast::Toasts,
};

use verbatim_core::screenshot::ASK_FOR_IMAGES;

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
    Effect::new(move || {
        if store.reopened.get() > 0 {
            nav.open(Page::Dictation);
        }
    });
    Effect::new(move || {
        if store.settings_opened.get() > 0 {
            nav.open(Page::Settings);
        }
    });
    // 음성 키보드를 고른 사람에게 한 번만 묻는다.
    let (asks_for_images, asking) = (store.watch(|s| s.asks_for_images), RwSignal::new(false));
    Effect::new(move || {
        if asks_for_images.get() {
            asking.set(true);
            bridge::send(Command::ExplainedImages);
        }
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
        <Confirm
            open=asking
            title="스크린샷을 클립보드에 넣을까요?"
            text=ASK_FOR_IMAGES
            action="허용하기"
            on_confirm=|| bridge::send(Command::AllowImages)
        />
        <Toasts top=Signal::derive(move || store.windows.with(Vec::is_empty)) />
    }
}
