//! 홈. 지난 7일의 사용량, 사용 중인 모델, 최근 기록을 보여 준다.

use leptos::{html::Div, prelude::*};
use verbatim_core::{
    catalog::{self, Model},
    device::Device,
    fmt,
    ipc::Command,
    record::{DAYS, Week},
    state::{Engine, Ready},
};

use crate::{
    bridge, calendar,
    motion::on_mount,
    nav::{Page, nav},
    pages::dictation::RecordRow,
    rolling::{Bars, Rolling},
    rows::watch_rows,
    store::store,
    widgets::{Button, Icon, Phase, Progress, Tag, download_label, icon, phase_of, verifying},
};

/// 홈에 보여 주는 최근 기록의 수.
const RECENT: usize = 5;

#[component]
pub fn HomePage() -> impl IntoView {
    let store = store();
    let empty = store.watch(|s| matches!(s.engine, Engine::NoModel));
    let recent = move || store.records.with(|records| records.iter().take(RECENT).cloned().collect::<Vec<_>>());
    let has_recent = Memo::new(move |_| store.records.with(|records| !records.is_empty()));
    let used = Memo::new(move |_| store.usage.with(|usage| !usage.is_empty()));
    let list = NodeRef::<Div>::new();
    on_mount(list, |list| watch_rows(&list));
    view! {
        <section class="page">
            <header class="bar"><h1 class="t-head">"Verbatim"</h1></header>
            <Show when=move || !empty.get() fallback=Welcome>
                <Show
                    when=move || used.get()
                    fallback=|| view! { <p class="total t-title">"마이크를 누르고"<br />"말해 보세요"</p> }
                >
                    <WeekUsage />
                </Show>
                <div class="section group"><ModelRow /></div>
                <DiarizerNeeded />
                <Show when=move || has_recent.get()>
                    <section class="section">
                        <h2 class="t-head">"최근 기록"</h2>
                        <div class="list" node_ref=list>
                            <For each=recent key=|summary| summary.clone() children=|summary| view! { <RecordRow summary /> } />
                        </div>
                    </section>
                </Show>
            </Show>
        </section>
    }
}

/// 지난 7일 동안 받아쓴 시간과, 14일 동안 하루에 받아쓴 시간.
#[component]
fn WeekUsage() -> impl IntoView {
    let store = store();
    let today = calendar::day(calendar::now());
    let week = Memo::new(move |_| store.usage.with(|usage| Week::of(usage, today, calendar::day)));
    let heights = Memo::new(move |_| {
        let days = week.with(|week| week.days);
        let most = days.iter().copied().max().unwrap_or(0).max(1);
        days.map(|ms| ms as f64 / most as f64)
    });
    let names = (0..DAYS as i64).map(|i| {
        let day = today - (DAYS as i64 - 1) + i;
        view! { <span class="t-caption">{calendar::weekday(day)}</span> }
    });
    let value = move |read: fn(&Week) -> String| Signal::derive(move || week.with(read));
    let fact = |label: &'static str, value: Signal<String>| {
        view! { <div><p class="t-label num"><Rolling name=label value /></p><p class="t-caption ink-3">{label}</p></div> }
    };
    view! {
        <div class="total">
            <p class="t-display num"><Rolling name="week" value=value(|w| fmt::duration(w.audio_ms)) /></p>
            <p class="t-label ink-2">"지난 7일 동안 받아쓴 시간"</p>
        </div>
        <div class="days" role="img" aria-label="지난 14일 동안 하루에 받아쓴 시간">
            <Bars heights strong=DAYS - 7 />
            {names.collect_view()}
        </div>
        <div class="facts">
            {fact("받아쓴 글자", value(|w| fmt::count(w.chars)))}
            {fact("1분에 말한 글자", value(|w| fmt::count(w.chars_per_minute())))}
            {fact("평균 RTFx", value(|w| fmt::speed(w.audio_ms, w.wall_ms)))}
        </div>
    }
}

/// 사용 중인 모델과 그 모델의 측정값. 누르면 모델 목록이 열린다.
#[component]
fn ModelRow() -> impl IntoView {
    let (store, nav) = (store(), nav());
    let engine = store.watch(|s| s.engine.clone());
    let content = move || match engine.get() {
        Engine::Ready(ready) => view! { <ReadyModel ready /> }.into_any(),
        Engine::Loading { model, checking } => {
            let text = if checking { "NPU 검증 중" } else { "여는 중" };
            view! {
                <span class="grow appear"><Name model /><span class="meta t-caption ink-2">{text}</span></span>
                <i class="spinner" />
            }
            .into_any()
        }
        Engine::Failed(reason) => view! {
            <span class="grow">"모델을 열지 못했습니다"<span class="meta t-caption danger">{reason}</span></span>
            <Icon path=icon::RIGHT small=true />
        }
        .into_any(),
        Engine::NoModel => ().into_any(),
    };
    view! { <button class="row" on:click=move |_| nav.open(Page::Models)>{content}</button> }
}

#[component]
fn Name(model: Model, #[prop(optional)] device: Option<Device>) -> impl IntoView {
    let tag = device.map(|device| view! { <Tag text=device.label() on=device == Device::Npu /> });
    view! { <span class="meta t-head">{model.name}{tag}</span> }
}

#[component]
fn ReadyModel(ready: Ready) -> impl IntoView {
    let store = store();
    let totals = store.watch(|s| (s.total_wall_ms, s.total_audio_ms));
    let memory = store.watch(|s| s.memory_bytes);
    let rtfx = move || {
        let (wall_ms, audio_ms) = totals.get();
        (audio_ms > 0).then(|| view! { <span>{format!("RTFx {}", fmt::speed(audio_ms, wall_ms))}</span> })
    };
    let memory = move || {
        let bytes = memory.get();
        (bytes > 0).then(|| view! { <span>{format!("메모리 {}", fmt::bytes(bytes))}</span> })
    };
    view! {
        <span class="grow appear">
            <Name model=ready.model device=ready.device />
            <span class="meta t-caption ink-2 num"><span>{format!("로드 {}", fmt::seconds(ready.load_ms))}</span>{rtfx}{memory}</span>
        </span>
        <Icon path=icon::RIGHT small=true />
    }
}

/// 받은 모델이 없을 때 처음 쓸 모델을 받게 한다.
#[component]
fn Welcome() -> impl IntoView {
    let (store, nav) = (store(), nav());
    let model = catalog::DEFAULT;
    let file = store.watch(move |s| s.model(model).file);
    let bytes = store.settings(move |s| model.size_bytes + if s.diarize { catalog::DIARIZER.size_bytes } else { 0 });
    let phase = phase_of(file);
    let action = move || match phase.get() {
        Phase::Moving => view! {
            <Progress transfer=Signal::derive(move || file.get().transfer) />
            <Button
                text="받기 취소"
                disabled=Signal::derive(move || verifying(file.get()))
                on_press=move || bridge::send(Command::CancelDownload(model))
            />
        }
        .into_any(),
        _ => view! {
            <Button
                text=Signal::derive(move || download_label(file.get(), bytes.get()))
                class="primary"
                on_press=move || bridge::send(Command::Download(model))
            />
            <Button text="다른 모델 보기" class="plain" on_press=move || nav.open(Page::Models) />
        }
        .into_any(),
    };
    view! {
        <div class="welcome">
            <p class="t-title">"음성을 이 기기에서"<br />"글로 받아씁니다"</p>
            <p class="ink-2">{format!("먼저 받아쓰기 모델 {}를 받습니다. 말한 내용은 기기 밖으로 나가지 않습니다.", model.name)}</p>
            <div class="stack">{action}</div>
        </div>
    }
}

/// 화자 구분이 켜져 있는데 모델이 없으면 받게 한다.
#[component]
fn DiarizerNeeded() -> impl IntoView {
    let store = store();
    let model = catalog::DIARIZER;
    let file = store.watch(move |s| s.model(model).file);
    let needed = store.watch(move |s| s.settings.diarize && !s.model(model).file.installed);
    let phase = phase_of(file);
    let action = move || match phase.get() {
        Phase::Moving => view! { <Progress transfer=Signal::derive(move || file.get().transfer) /> }.into_any(),
        _ => view! {
            <Button
                text=Signal::derive(move || download_label(file.get(), model.size_bytes))
                class="small"
                on_press=move || bridge::send(Command::Download(model))
            />
        }
        .into_any(),
    };
    view! {
        <Show when=move || needed.get()>
            <div class="section group"><div class="row"><span class="grow">"화자 구분 모델이 필요합니다"</span>{action}</div></div>
        </Show>
    }
}
