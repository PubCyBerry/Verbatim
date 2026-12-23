//! 앱의 화면 전체. 지금 화면과 아래 막대, 알림을 둔다.

use std::time::Duration;

use leptos::prelude::*;
use verbatim_core::{ipc::Command, state::State};

use crate::{
    bridge,
    dock::Dock,
    nav::{Nav, Page},
    pages::{
        dictation::{DictationPage, RecordPage},
        dictionary::DictionaryPage,
        history::HistoryPage,
        home::HomePage,
        models::ModelsPage,
        settings::{SettingsPage, TuningPage},
    },
    store::{Store, store},
    widgets::Button,
};

/// 알림을 보여 주는 시간.
const TOAST: Duration = Duration::from_secs(4);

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
    let page = Memo::new(move |_| nav.page());
    let content = move || match page.get() {
        Page::Home => view! { <HomePage /> }.into_any(),
        Page::History => view! { <HistoryPage /> }.into_any(),
        Page::Dictionary => view! { <DictionaryPage /> }.into_any(),
        Page::Settings => view! { <SettingsPage /> }.into_any(),
        Page::Models => view! { <ModelsPage /> }.into_any(),
        Page::Tuning => view! { <TuningPage /> }.into_any(),
        Page::Dictation => view! { <DictationPage /> }.into_any(),
        Page::Record => view! { <RecordPage /> }.into_any(),
    };
    let insets = move || {
        let [top, right, bottom, left] = store.look.get().insets;
        format!(":root{{--inset-top:{top}px;--inset-right:{right}px;--inset-bottom:{bottom}px;--inset-left:{left}px}}")
    };
    view! {
        <style>{insets}</style>
        <main>{content}</main>
        <Dock />
        <ToastBar />
    }
}

/// 화면 아래에 잠깐 보이는 알림.
#[component]
fn ToastBar() -> impl IntoView {
    let toast = store().toast;
    Effect::new(move |timer: Option<Option<TimeoutHandle>>| {
        if let Some(timer) = timer.flatten() {
            timer.clear();
        }
        toast.with(Option::is_some).then(|| set_timeout_with_handle(move || toast.set(None), TOAST).ok()).flatten()
    });
    // 사라지는 동안에도 글을 보여 준다.
    let last = Memo::new(move |last: Option<&_>| toast.get().or_else(|| last.cloned().flatten()));
    let undo = move || {
        bridge::send(Command::RestoreRecord);
        toast.set(None);
    };
    view! {
        <div class="toast t-label" role="status" class:shown=move || toast.with(Option::is_some)>
            <span>{move || last.get().map(|toast| toast.text)}</span>
            <Show when=move || last.with(|last| last.as_ref().is_some_and(|toast| toast.undo))>
                <Button text="되돌리기" class="small undo" on_press=undo />
            </Show>
        </div>
    }
}
