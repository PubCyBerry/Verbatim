//! 기록의 목록.

use leptos::{
    html::{Div, Input},
    prelude::*,
};
use verbatim_core::{ipc::Command, record::Summary};

use crate::{
    bridge, calendar,
    motion::on_mount,
    nav::nav,
    pages::dictation::RecordRow,
    rows::watch_rows,
    store::store,
    widgets::{Capsule, Icon, icon},
};

/// 목록의 한 줄. 날짜와 기록을 한 목록에 두어야 줄이 없어졌을 때 그 아래의 날짜까지 함께 올라온다.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Line {
    Day(String),
    Record(Summary),
}

#[component]
pub fn HistoryPage() -> impl IntoView {
    let store = store();
    let lines = Memo::new(move |_| {
        let mut lines = Vec::new();
        let mut last = None;
        store.records.with(|records| {
            let found = store.found.get();
            for summary in records.iter().filter(|r| found.as_ref().is_none_or(|found| found.contains(&r.id))) {
                let day = calendar::day(summary.id);
                if last.replace(day) != Some(day) {
                    lines.push(Line::Day(calendar::day_name(summary.id)));
                }
                lines.push(Line::Record(summary.clone()));
            }
        });
        lines
    });
    let line = |line: Line| match line {
        Line::Day(name) => view! { <h2 class="t-caption ink-2">{name}</h2> }.into_any(),
        Line::Record(summary) => view! { <RecordRow summary /> }.into_any(),
    };
    let reading = store.watch(|s| s.reading_records);
    let empty = move || {
        if store.found.with(Option::is_some) {
            "찾은 기록이 없습니다"
        } else if reading.get() {
            "기록을 읽는 중입니다"
        } else {
            "아직 기록이 없습니다"
        }
    };
    let list = NodeRef::<Div>::new();
    on_mount(list, |list| watch_rows(&list));
    view! {
        <section class="page">
            <SearchBar />
            <Show when=move || lines.with(|lines| !lines.is_empty()) fallback=move || view! { <p class="empty">{empty}</p> }>
                <div class="list section" node_ref=list>
                    <For each=move || lines.get() key=|line| line.clone() children=line />
                </div>
            </Show>
        </section>
    }
}

/// 화면의 제목과 기록을 찾는 입력란. 오른쪽 버튼을 누르면 입력란이 제목 위로 펼쳐지고, 닫으면 다시 모든 기록을 보여 준다.
#[component]
fn SearchBar() -> impl IntoView {
    let (found, asks) = (store().found, store().asks);
    let searching = RwSignal::new(false);
    nav().close_first(searching);
    on_cleanup(move || {
        asks.set_value(false);
        found.set(None);
    });
    let search = move |query: String| {
        asks.set_value(!query.trim().is_empty());
        if query.trim().is_empty() {
            found.set(None);
        } else {
            bridge::send(Command::Search(query));
        }
    };
    let input = NodeRef::<Input>::new();
    Effect::new(move |before: Option<bool>| {
        let searching = searching.get();
        if let (Some(before), Some(input)) = (before, input.get_untracked())
            && before != searching
        {
            if searching {
                let _ = input.focus();
            } else {
                let _ = input.blur();
                input.set_value("");
                asks.set_value(false);
                found.set(None);
            }
        }
        searching
    });
    let label = move || if searching.get() { "찾기 닫기" } else { "찾기" };
    view! {
        <header class="bar search" class:open=searching>
            <h1 class="t-title">"기록"</h1>
            <label class="field" inert=move || !searching.get()>
                <Capsule />
                <Icon path=icon::SEARCH />
                <input
                    type="search"
                    placeholder="기록 찾기"
                    aria-label="기록 찾기"
                    node_ref=input
                    on:input=move |event| search(event_target_value(&event))
                />
            </label>
            <button class="icon-button filled press" aria-label=label on:click=move |_| searching.update(|on| *on = !*on)>
                <span class="swap">
                    <span class:off=searching><Icon path=icon::SEARCH /></span>
                    <span class:off=move || !searching.get()><Icon path=icon::CLOSE /></span>
                </span>
            </button>
        </header>
    }
}
