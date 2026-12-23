//! 여러 화면에서 쓰는 부품.

use leptos::{ev::MouseEvent, prelude::*};
use verbatim_core::{
    fmt,
    state::{FileState, Transfer},
};

/// 24 x 24 크기의 선 아이콘. 굵기와 끝 모양은 style.css의 `.icon`이 정한다.
pub mod icon {
    pub const HOME: &str =
        "M4.5 10.6 12 4.6l7.5 6v7.6a1.6 1.6 0 0 1-1.6 1.6H6.1a1.6 1.6 0 0 1-1.6-1.6zM9.6 19.6v-5.2h4.8v5.2";
    pub const CLOCK: &str = "M12 7.6V12l3 1.9M12 20.2a8.2 8.2 0 1 0 0-16.4 8.2 8.2 0 0 0 0 16.4z";
    pub const BOOK: &str = "M6 5.8A1.8 1.8 0 0 1 7.8 4H18v16H7.8A1.8 1.8 0 0 1 6 18.2zM6 18.2a1.8 1.8 0 0 1 \
                            1.8-1.8H18M9.6 8h4.8";
    pub const TUNE: &str = "M4 8h8.6M17.4 8H20M4 16h2.6M11.4 16H20M15 10.4a2.4 2.4 0 1 0 0-4.8 2.4 2.4 0 0 0 0 \
                            4.8zM9 18.4a2.4 2.4 0 1 0 0-4.8 2.4 2.4 0 0 0 0 4.8z";
    pub const MIC: &str = "M12 14.6a3.1 3.1 0 0 0 3.1-3.1V6.6a3.1 3.1 0 0 0-6.2 0v4.9a3.1 3.1 0 0 0 3.1 3.1zM5.8 \
                           11.6a6.2 6.2 0 0 0 12.4 0M12 17.8v3";
    pub const CLOSE: &str = "M6.8 6.8l10.4 10.4M17.2 6.8 6.8 17.2";
    pub const CHECK: &str = "M5.6 12.5l4.2 4.2 8.6-9.2";
    pub const RIGHT: &str = "M9.5 6l6 6-6 6";
    pub const DOWN: &str = "M6 9.5l6 6 6-6";
    pub const LEFT: &str = "M14.5 6l-6 6 6 6";
    pub const SEARCH: &str = "M11 17.2a6.2 6.2 0 1 0 0-12.4 6.2 6.2 0 0 0 0 12.4zM15.5 15.5 20 20";
    pub const PLUS: &str = "M12 5.5v13M5.5 12h13";
    pub const TRASH: &str = "M5 7h14M9.5 7V5.4A1.4 1.4 0 0 1 10.9 4h2.2a1.4 1.4 0 0 1 1.4 1.4V7M7 7l.8 11.4A1.7 1.7 0 \
                             0 0 9.5 20h5a1.7 1.7 0 0 0 1.7-1.6L17 7";
    pub const DOWNLOAD: &str = "M12 4.8v10M7.6 10.6 12 15l4.4-4.4M5.4 19.2h13.2";
}

#[component]
pub fn Icon(path: &'static str, #[prop(optional)] small: bool) -> impl IntoView {
    let class = if small { "icon small" } else { "icon" };
    view! { <svg class=class viewBox="0 0 24 24" aria-hidden="true"><path d=path /></svg> }
}

/// 아이콘만 있는 버튼. `label`은 화면 낭독기가 읽는 이름이다.
#[component]
pub fn IconButton(
    icon: &'static str,
    #[prop(into)] label: Signal<String>,
    /// 바탕을 칠하지 않는다.
    #[prop(optional)]
    plain: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoView {
    let class = if plain { "icon-button press" } else { "icon-button filled press" };
    view! { <button class=class aria-label=label on:click=move |_| on_press()><Icon path=icon /></button> }
}

/// 글자가 있는 버튼. `class`는 style.css의 `.button`에 더하는 모양.
#[component]
pub fn Button(
    #[prop(into)] text: Signal<String>,
    #[prop(optional)] class: &'static str,
    #[prop(optional, into)] disabled: Signal<bool>,
    on_press: impl Fn() + 'static,
) -> impl IntoView {
    let press = move |event: MouseEvent| {
        // 줄 전체를 누르는 목록 안에서도 쓴다.
        event.stop_propagation();
        on_press();
    };
    view! { <button class=format!("button press {class}") disabled=disabled on:click=press>{text}</button> }
}

/// 양자화 수준이나 상태를 적는 작은 표지.
#[component]
pub fn Tag(#[prop(into)] text: String, #[prop(optional, into)] on: Signal<bool>) -> impl IntoView {
    view! { <span class="tag t-caption" class:on=on>{text}</span> }
}

/// 제목이 있는 묶음.
#[component]
pub fn Section(#[prop(optional)] title: &'static str, children: Children) -> impl IntoView {
    let title = (!title.is_empty()).then(|| view! { <h2 class="t-caption ink-2">{title}</h2> });
    view! { <section class="section">{title}<div class="group">{children()}</div></section> }
}

/// 줄의 제목 아래에 적는 설명.
fn describe(detail: &'static str) -> impl IntoView {
    (!detail.is_empty()).then(|| view! { <span class="detail t-caption ink-2">{detail}</span> })
}

/// 누르면 다른 화면이나 창이 열리는 줄.
#[component]
pub fn Row(
    title: &'static str,
    #[prop(optional)] detail: &'static str,
    #[prop(optional, into)] value: Signal<String>,
    on_press: impl Fn() + 'static,
) -> impl IntoView {
    view! {
        <button class="row" on:click=move |_| on_press()>
            <span class="grow">{title}{describe(detail)}</span>
            <span class="value">{value}</span>
            <Icon path=icon::RIGHT small=true />
        </button>
    }
}

/// 줄 전체를 눌러 켜고 끄는 스위치.
#[component]
pub fn SwitchRow(
    title: &'static str,
    #[prop(optional)] detail: &'static str,
    checked: Memo<bool>,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoView {
    let detail = describe(detail);
    view! {
        <button
            class="row"
            role="switch"
            aria-checked=move || checked.get().to_string()
            on:click=move |_| on_change(!checked.get_untracked())
        >
            <span class="grow">{title}{detail}</span>
            <i class="switch" />
        </button>
    }
}

/// 이름표와 값 한 칸.
#[component]
pub fn Fact(#[prop(into)] label: Signal<String>, #[prop(into)] value: Signal<String>) -> impl IntoView {
    view! { <div><p class="t-label num">{value}</p><p class="t-caption ink-3">{label}</p></div> }
}

/// 파일을 받거나 검증하는 진행 상황.
#[component]
pub fn Progress(transfer: Transfer) -> impl IntoView {
    let Transfer { done_bytes, total_bytes, bytes_per_sec, verifying } = transfer;
    let done = done_bytes as f64 / total_bytes.max(1) as f64;
    let speed = (bytes_per_sec > 0).then(|| view! { <span>{fmt::bytes(bytes_per_sec)}"/초"</span> });
    let text = if verifying {
        view! { <span>"파일 검증 중"</span> }.into_any()
    } else {
        view! { <span>{fmt::bytes(done_bytes)}" / "{fmt::bytes(total_bytes)}</span>{speed} }.into_any()
    };
    view! {
        <div class="progress">
            <div class="track" class:unknown=verifying>
                <i style:transform=(!verifying).then(|| format!("scaleX({done:.3})")) />
            </div>
            <p class="meta t-caption ink-2 num">{text}</p>
        </div>
    }
}

/// 파일을 받는 버튼에 적는 글. 받다 만 파일이 있으면 남은 크기를 적는다.
pub fn download_label(file: FileState, bytes: u64) -> String {
    match file.partial_bytes {
        0 => format!("받기 {}", fmt::bytes(bytes)),
        done => format!("이어 받기 {}", fmt::bytes(bytes.saturating_sub(done))),
    }
}
