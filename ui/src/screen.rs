//! 첫 화면. 위에서부터 사용 중인 모델, 언어와 모드, 메시지 목록, 녹음 버튼을 둔다.

use std::time::Duration;

use leptos::{html, prelude::*};
use verbatim_core::{
    catalog::{self, LANGUAGES},
    device::Backend,
    fmt,
    ipc::Look,
    settings::Change,
    state::{Engine, Ready},
};

use crate::{
    bridge,
    messages::MessageList,
    models::ModelSheet,
    overlay::{self, Menu},
    recorder::Recorder,
    settings::SettingsSheet,
    store::{Store, store},
    widgets::{Icon, IconButton, Metric, Tag, icon},
};

/// 알림을 보여 주는 시간.
const NOTICE: Duration = Duration::from_secs(4);

#[component]
pub fn Screen(store: Store) -> impl IntoView {
    provide_context(store);
    overlay::handle_back();
    let models = RwSignal::new(false);
    let settings = RwSignal::new(false);
    view! {
        <style>{move || store.look.with(style_of)}</style>
        <header>
            <h1 class="title-large">"Verbatim"</h1>
            <IconButton icon=icon::TUNE label="설정" on_press=move || settings.set(true) />
        </header>
        <main>
            <ModelCard on_press=move || models.set(true) />
            <Options />
            <MessageList />
            <Recorder />
        </main>
        <Notice />
        <ModelSheet open=models />
        <SettingsSheet open=settings />
    }
}

/// 기기의 색과 여백을 CSS 변수로 바꾼다. 색을 받지 못했으면 style.css의 기본색을 쓴다.
fn style_of(look: &Look) -> String {
    let colors = |pick: fn(&(String, u32, u32)) -> u32| -> String {
        look.colors.iter().map(|color| format!("--{}:#{:06x};", color.0, pick(color))).collect()
    };
    let [top, right, bottom, left] = look.insets;
    format!(
        ":root{{{}--inset-top:{top}px;--inset-right:{right}px;--inset-bottom:{bottom}px;--inset-left:{left}px}}\
         @media (prefers-color-scheme:dark){{:root{{{}}}}}",
        colors(|c| c.1),
        colors(|c| c.2)
    )
}

/// 사용 중인 모델과 그 모델의 측정값. 누르면 모델 목록이 열린다.
#[component]
fn ModelCard(on_press: impl Fn() + 'static) -> impl IntoView {
    let store = store();
    let engine = store.watch(|s| s.engine.clone());
    let checked = store.watch(|s| {
        let npu = s.devices.iter().any(|d| d.is_npu() && d.id == s.settings.device);
        if npu { "NPU" } else { "GPU" }
    });
    let content = move || match engine.get() {
        Engine::NoModel => view! {
            <p class="message body-medium">"받은 모델이 없습니다"</p>
            <span class="label-large accent">"모델 받기"</span>
        }
        .into_any(),
        Engine::Loading { model, checking } => {
            let title = model.title();
            let text =
                if checking { format!("{title} {} 검증 중", checked.get()) } else { format!("{title} 여는 중") };
            view! {
                <p class="message body-medium">{text}</p>
                <span class="spinner" />
            }
            .into_any()
        }
        Engine::Failed(reason) => view! {
            <p class="message body-medium failed">{format!("모델을 열지 못했습니다: {reason}")}</p>
            <Icon path=icon::CHEVRON_RIGHT />
        }
        .into_any(),
        Engine::Ready(ready) => view! { <ReadyModel ready /> }.into_any(),
    };
    view! { <button class="card model-card" aria-haspopup="dialog" on:click=move |_| on_press()>{content}</button> }
}

#[component]
fn ReadyModel(ready: Ready) -> impl IntoView {
    let store = store();
    let totals = store.watch(|s| (s.total_wall_ms, s.total_audio_ms));
    let memory = store.watch(|s| s.memory_bytes);
    let not_yet = || "측정 전".to_owned();
    let rtf = move || match totals.get() {
        (_, 0) => not_yet(),
        (wall_ms, audio_ms) => format!("{:.2}", fmt::rtf(wall_ms, audio_ms)),
    };
    let memory = move || match memory.get() {
        0 => not_yet(),
        bytes => fmt::bytes(bytes),
    };
    view! {
        <div class="ready">
            <div class="name">
                <span class="title-medium">{ready.model.name}</span>
                <Tag text=ready.model.quant />
                <Tag text=ready.backend.label() highlighted=ready.backend != Backend::Cpu />
            </div>
            <div class="metrics">
                <Metric label="로드" value=fmt::seconds(ready.load_ms) />
                <Metric label="평균 RTF" value=Signal::derive(rtf) />
                <Metric label="메모리" value=Signal::derive(memory) />
            </div>
        </div>
        <Icon path=icon::CHEVRON_RIGHT />
    }
}

/// 언어와 전사 모드.
#[component]
fn Options() -> impl IntoView {
    let store = store();
    let chosen = store.settings(|s| s.language.clone());
    let clean = store.settings(|s| s.clean);
    // 전사 모드는 Cohere Transcribe 2에만 있다.
    let supports_style = store.watch(|s| s.ready().is_some_and(|ready| ready.supports_style));
    let mode = move |label: &'static str, value: bool| {
        view! {
            <button
                class="chip"
                class:selected=move || clean.get() == value
                aria-pressed=move || (clean.get() == value).to_string()
                on:click=move |_| bridge::change(Change::Clean(value))
            >
                {label}
            </button>
        }
    };

    let (open, place) = (RwSignal::new(false), RwSignal::new((0.0, 0.0)));
    let chip = NodeRef::<html::Button>::new();
    let open_menu = move |_| {
        if let Some(chip) = chip.get_untracked() {
            let edge = chip.get_bounding_client_rect();
            place.set((edge.left(), edge.bottom()));
        }
        open.set(true);
    };
    let languages = move || {
        let item = |language: &'static catalog::Language| {
            view! {
                <button
                    class="body-large"
                    role="option"
                    aria-selected=move || (chosen.get().as_deref() == language.code).to_string()
                    on:click=move |_| {
                        open.set(false);
                        bridge::change(Change::Language(language.code.map(str::to_owned)));
                    }
                >
                    {language.label}
                </button>
            }
        };
        LANGUAGES.iter().map(item).collect_view()
    };
    view! {
        <div class="options">
            <button class="chip" aria-haspopup="listbox" node_ref=chip on:click=open_menu>
                {move || catalog::language_label(chosen.get().as_deref())}
            </button>
            <Show when=move || supports_style.get()>{mode("clean", true)} {mode("verbatim", false)}</Show>
        </div>
        <Menu open label="언어" place>{languages()}</Menu>
    }
}

/// 화면 아래에 잠깐 보이는 알림.
#[component]
fn Notice() -> impl IntoView {
    let notice = store().notice;
    Effect::new(move |previous: Option<Option<TimeoutHandle>>| {
        if let Some(timer) = previous.flatten() {
            timer.clear();
        }
        notice.with(Option::is_some).then(|| set_timeout_with_handle(move || notice.set(None), NOTICE).ok()).flatten()
    });
    view! {
        <div class="notice body-medium" role="status" class:shown=move || notice.with(Option::is_some)>
            {move || notice.get()}
        </div>
    }
}
