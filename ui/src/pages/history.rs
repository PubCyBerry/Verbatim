//! 기록의 목록.

use leptos::{html::Input, prelude::*};
use verbatim_core::{ipc::Command, record::Summary};

use crate::{
    bridge, calendar,
    nav::nav,
    pages::dictation::RecordRow,
    store::store,
    widgets::{Icon, IconButton, icon},
};

#[component]
pub fn HistoryPage() -> impl IntoView {
    let store = store();
    let searching = RwSignal::new(false);
    let days = Memo::new(move |_| {
        let mut days: Vec<(i64, Vec<Summary>)> = Vec::new();
        store.records.with(|records| {
            let found = store.found.get();
            for summary in records.iter().filter(|r| found.as_ref().is_none_or(|found| found.contains(&r.id))) {
                let day = calendar::day(summary.id);
                match days.last_mut().filter(|(last, _)| *last == day) {
                    Some((_, summaries)) => summaries.push(summary.clone()),
                    None => days.push((day, vec![summary.clone()])),
                }
            }
        });
        days
    });
    let day = move |(_, summaries): (i64, Vec<Summary>)| {
        view! {
            <section class="section">
                <h2 class="t-caption ink-2">{calendar::day_name(summaries[0].id)}</h2>
                <div class="list">{summaries.into_iter().map(|summary| view! { <RecordRow summary /> }).collect_view()}</div>
            </section>
        }
    };
    let empty = move || {
        if store.found.with(Option::is_some) {
            "찾은 기록이 없습니다"
        } else {
            "아직 기록이 없습니다"
        }
    };
    view! {
        <section class="page">
            <header class="bar">
                <Show
                    when=move || searching.get()
                    fallback=move || view! {
                        <h1 class="t-title">"기록"</h1>
                        <IconButton icon=icon::SEARCH label="찾기" on_press=move || searching.set(true) />
                    }
                >
                    <SearchBar searching />
                </Show>
            </header>
            <Show when=move || days.with(|days| !days.is_empty()) fallback=move || view! { <p class="empty">{empty}</p> }>
                <For each=move || days.get() key=|day| day.clone() children=day />
            </Show>
        </section>
    }
}

/// 기록을 찾는 입력란. 닫으면 다시 모든 기록을 보여 준다.
#[component]
fn SearchBar(searching: RwSignal<bool>) -> impl IntoView {
    let found = store().found;
    nav().close_first(searching);
    on_cleanup(move || found.set(None));
    let search = move |query: String| {
        if query.trim().is_empty() {
            found.set(None);
        } else {
            bridge::send(Command::Search(query));
        }
    };
    let input = NodeRef::<Input>::new();
    input.on_load(|input| {
        // 화면에 붙은 뒤에야 초점을 받는다.
        request_animation_frame(move || {
            let _ = input.focus();
        });
    });
    view! {
        <label class="field grow">
            <Icon path=icon::SEARCH />
            <input
                type="search"
                placeholder="기록 찾기"
                aria-label="기록 찾기"
                node_ref=input
                on:input=move |event| search(event_target_value(&event))
            />
        </label>
        <IconButton icon=icon::CLOSE label="찾기 닫기" on_press=move || searching.set(false) />
    }
}
