//! 화면 아래의 막대. 탭 사이에 마이크 버튼이 있고, 받아쓰는 화면에서는 마이크 버튼이 막대 전체로 늘어난다.

use std::time::Duration;

use leptos::{
    ev::{MouseEvent, PointerEvent},
    html::Div,
    prelude::*,
};
use verbatim_core::{
    fmt,
    haptic::Haptic,
    ipc::Command,
    state::{Engine, Segment, State, Unheard},
};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use crate::{
    bridge, calendar,
    meter::Wave,
    motion::{on_mount, watch_size},
    nav::{Page, nav},
    overlay::Confirm,
    store::{Toast, store},
    widgets::{Capsule, Icon, icon},
};

/// 이보다 오래 누르고 있으면 누르는 동안만 받아쓰는 것으로 보고, 손을 떼는 순간 멈춘다.
const HOLD_MS: f64 = 400.0;

/// 완료나 버리기를 누른 뒤 이 시간 안에 마이크를 누르면 끝내려고 두 번 누른 것으로 본다. 같은 자리에 "이어서 말하기"가 나타난다.
const TWICE_MS: f64 = 500.0;

/// 누른 뒤 듣기 시작했다는 답을 기다리는 시간. 그동안 마이크 아이콘을 그대로 둔다.
const STARTING: Duration = Duration::from_millis(700);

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
    let at = Memo::new(move |_| nav.page().index());
    // 마이크 버튼의 오른쪽에 있는 탭.
    let beyond = move || at.get() > 1;
    let place = move || format!("--at:{}", at.get());
    view! {
        <footer class="dock" class:wide=wide hidden=move || look.get().typing>
            <nav class="tabs" inert=wide>
                <i class="here" class:right=beyond style=place />
                {home} {history} <span /> {dictionary} {settings}
            </nav>
            <Pill wide />
        </footer>
    }
}

/// 마이크 버튼의 모습. 모두 만들어 두고 하나만 보여 주므로, 도중에 바뀌어도 겹치며 이어진다.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    /// 탭 사이의 마이크 버튼.
    Mic,
    /// 다른 화면을 보는 동안 듣고 있음.
    Away,
    /// 듣는 동안의 막대.
    Live,
    Transcribing,
    Resume,
}

/// 마이크 버튼이면서 듣는 동안의 막대.
///
/// 짧게 누르면 다시 누를 때까지, 길게 누르면 누르는 동안만 받아쓴다.
#[component]
fn Pill(wide: Memo<bool>) -> impl IntoView {
    let (store, nav) = (store(), nav());
    let recording = store.watch(State::dictating);
    let unheard = store.watch(|s| s.unheard);
    let transcribing = store.watch(State::transcribing);
    let engine = store.watch(|s| s.engine.clone());
    let loading = Memo::new(move |_| engine.with(|engine| matches!(engine, Engine::Loading { .. })));

    let starting = RwSignal::new(false);
    Effect::new(move || {
        if recording.get() {
            starting.set(false);
        }
    });
    // 모델이 준비되지 않았으면 이유를 알리고 받아쓰지 않는다.
    let start = move || match engine.get_untracked() {
        Engine::Ready(_) => {
            // 받아쓰는 화면에서 누르면 방금 받아쓴 글에 잇는다.
            bridge::send(Command::Start { resume: wide.get_untracked() });
            bridge::feel(Haptic::Start);
            starting.set(true);
            // 받아쓰는 화면은 듣기 시작했다는 답이 오면 열린다(app.rs). 마이크 권한이 없으면 시작하지 못한다.
            set_timeout(move || starting.set(false), STARTING);
            true
        }
        Engine::Loading { .. } => {
            store.toast.set(Some(Toast { text: "모델을 여는 중입니다".to_owned(), undo: None }));
            false
        }
        Engine::NoModel | Engine::Failed(_) => {
            nav.open(Page::Models);
            false
        }
    };
    let stop = move || {
        bridge::send(Command::Stop);
        bridge::feel(Haptic::Done);
    };

    // 누르는 사이에 버튼의 모양이 바뀌므로, 바뀌지 않는 바깥 요소가 손가락을 따라간다.
    //
    // 누른 시간은 이벤트가 생긴 시각으로 잰다. 화면이 바쁘면 손을 뗀 것을 늦게 처리하므로 처리한 시각으로는 길게 누른 것이 된다.
    let pressed_at = StoredValue::new(None::<f64>);
    // 받아쓰기를 시작한 누름의 click이 아직 오지 않았는지 여부.
    let opening = StoredValue::new(false);
    let ended = StoredValue::new(f64::NEG_INFINITY);
    let down = move |event: PointerEvent| {
        opening.set_value(false);
        let twice = event.time_stamp() - ended.get_value() < TWICE_MS;
        if twice || recording.get_untracked() || (wide.get_untracked() && transcribing.get_untracked()) {
            return;
        }
        if let Some(pill) = event.current_target().and_then(|target| target.dyn_into::<Element>().ok()) {
            let _ = pill.set_pointer_capture(event.pointer_id());
        }
        if start() {
            pressed_at.set_value(Some(event.time_stamp()));
            opening.set_value(true);
        }
    };
    let up = move |event: PointerEvent, canceled: bool| {
        let Some(at) = pressed_at.try_update_value(Option::take).flatten() else { return };
        if canceled || event.time_stamp() - at >= HOLD_MS {
            ended.set_value(event.time_stamp());
            stop();
        }
    };
    // 손을 떼기 전에 손가락 아래가 "완료"나 "버리기"로 바뀌면 WebView에 따라 같은 누름의 click이 그 버튼에 닿는다. 버튼보다 먼저
    // 받아서 버린다.
    let intercept = move |event: MouseEvent| {
        if event.detail() > 0 && opening.get_value() {
            opening.set_value(false);
            event.stop_propagation();
        }
    };
    // 화면 낭독기나 키보드로 누르면 pointer 이벤트 없이 click만 온다.
    let click = move |event: MouseEvent| {
        if event.detail() == 0 {
            start();
        }
    };

    let discarding = RwSignal::new(false);
    let asking = RwSignal::new(("", ""));
    // 묻는 동안 듣기가 끝나면 글이 이미 저장되므로 버릴 것이 없다.
    Effect::new(move || {
        if !recording.get() {
            discarding.set(false);
        }
    });
    let discard = move || {
        bridge::send(Command::Discard);
        nav.drop_back();
    };
    let finish = move |event: MouseEvent| {
        ended.set_value(event.time_stamp());
        stop();
    };
    let cancel = move |event: MouseEvent| {
        ended.set_value(event.time_stamp());
        let segments: Vec<Segment> =
            store.pieces.with_untracked(|pieces| pieces.iter().map(|p| p.segment.get_untracked()).collect());
        match store.read(|s| s.discarding(&segments)) {
            Some(words) => {
                asking.set(words);
                discarding.set(true);
            }
            None => discard(),
        }
    };

    let face = Memo::new(move |_| match (recording.get(), wide.get()) {
        (true, true) => Face::Live,
        (true, false) => Face::Away,
        (false, false) => Face::Mic,
        (false, true) if starting.get() => Face::Mic,
        (false, true) if transcribing.get() => Face::Transcribing,
        (false, true) => Face::Resume,
    });
    let on = move |this: Face| Signal::derive(move || face.get() == this);
    // 듣기가 끝나도 막대가 사라지는 동안에는 파형을 그대로 둔다. 멈춘 파형은 다시 그리지 않는다.
    let wave = Memo::new(move |last: Option<&Face>| match face.get() {
        this @ (Face::Live | Face::Away) => this,
        _ => last.copied().unwrap_or(Face::Mic),
    });
    // 파형이 없는 동안에도 자리는 그대로 둔다.
    let wave_in = move |this: Face| {
        view! { <span class="grow"><Show when=move || wave.get() == this><Wave /></Show></span> }
    };

    // 막대의 폭에 대한 비율은 CSS만으로 구할 수 없다.
    let pill = NodeRef::<Div>::new();
    // 비율을 처음 정할 때도 움직이면, 앱을 켤 때마다 막대만 한 버튼이 줄어드는 것이 보인다.
    let placed = RwSignal::new(false);
    on_mount(pill, move |pill| {
        let measured = pill.clone();
        watch_size(&pill, move || {
            let width = f64::from(measured.offset_width());
            if width == 0.0 {
                // 글을 적는 동안 숨겼다. 그사이에 폭이 달라져도 다시 보일 때 움직이지 않게, 처음처럼 정한다.
                placed.try_set(false);
                return;
            }
            let set = |name, value: String| drop(HtmlElement::style(&measured).set_property(name, &value));
            // 좁을 때 양 끝의 원의 중심은 가운데에서 10px, 넓을 때는 끝에서 36px 떨어져 있다.
            set("--narrow", format!("{:.4}", 20.0 / (width - 72.0).max(20.0)));
            set("--reach", format!("{:.1}px", (width / 2.0 - 46.0).max(0.0)));
            if !placed.get_untracked() {
                request_animation_frame(move || {
                    placed.try_set(true);
                });
            }
        });
    });
    view! {
        <div
            class="pill"
            node_ref=pill
            class:live=recording
            class:loading=loading
            class:placed=placed
            on:pointerdown=down
            on:click:capture=intercept
            on:pointerup=move |event| up(event, false)
            on:pointercancel=move |event| up(event, true)
            on:contextmenu=|event| event.prevent_default()
        >
            <Capsule />
            <FaceBox on=on(Face::Mic) narrow=true>
                <button class="mic" aria-label="받아쓰기 시작" on:click=click><Icon path=icon::MIC /></button>
            </FaceBox>
            <FaceBox on=on(Face::Away) narrow=true>
                <button class="mic" aria-label="받아쓰는 화면 열기" on:click=move |_| nav.open(Page::Dictation)>
                    {wave_in(Face::Away)}
                </button>
            </FaceBox>
            <FaceBox on=on(Face::Live)>
                <button class="round press" aria-label="버리기" on:click=cancel><Icon path=icon::CLOSE /></button>
                <Show when=move || unheard.get().is_some() fallback=move || wave_in(Face::Live)>
                    <span class="grow t-caption">{move || unheard.get().map(Unheard::text)}</span>
                </Show>
                <Elapsed />
                <button class="round done press" aria-label="완료" on:click=finish>
                    <Icon path=icon::CHECK />
                </button>
            </FaceBox>
            <FaceBox on=on(Face::Transcribing)>
                <span class="mic t-head"><i class="spinner" />"전사 중"</span>
            </FaceBox>
            <FaceBox on=on(Face::Resume)>
                <button class="mic t-head" on:click=click><Icon path=icon::MIC />"이어서 말하기"</button>
            </FaceBox>
        </div>
        <Confirm open=discarding title=Signal::derive(move || asking.get().0.to_owned())
            text=Signal::derive(move || asking.get().1.to_owned())
            action="버리기"
            on_confirm=discard />
    }
}

#[component]
fn FaceBox(on: Signal<bool>, #[prop(optional)] narrow: bool, children: Children) -> impl IntoView {
    view! { <div class="face" class:on=on class:narrow=narrow inert=move || !on.get()>{children()}</div> }
}

/// 듣기 시작한 뒤 흐른 시간. 듣기를 마치면 마지막 값에 멈춘다.
#[component]
fn Elapsed() -> impl IntoView {
    let store = store();
    let since = store.watch(|s| s.recording_since);
    let recording = store.watch(State::dictating);
    let text = RwSignal::new(fmt::clock(0));
    Effect::new(move |timer: Option<Option<IntervalHandle>>| {
        if let Some(timer) = timer.flatten() {
            timer.clear();
        }
        let since = since.get();
        let tick = move || text.set(fmt::clock(calendar::now().saturating_sub(since)));
        recording.get().then(|| {
            tick();
            set_interval_with_handle(tick, Duration::from_secs(1)).ok()
        })?
    });
    view! { <span class="elapsed t-caption num">{text}</span> }
}
