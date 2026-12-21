//! 여러 화면에서 쓰는 작은 부품.

use leptos::prelude::*;
use verbatim_core::{fmt, state::Transfer};

/// Material Icons의 경로(24 x 24).
pub mod icon {
    pub const CHEVRON_RIGHT: &str = "M10,6L8.59,7.41 13.17,12l-4.58,4.59L10,18l6,-6z";
    pub const CLOSE: &str =
        "M19,6.41L17.59,5 12,10.59 6.41,5 5,6.41 10.59,12 5,17.59 6.41,19 12,13.41 17.59,19 19,17.59 13.41,12z";
    pub const DELETE: &str = "M6,19c0,1.1 0.9,2 2,2h8c1.1,0 2,-0.9 2,-2V7H6v12zM19,4h-3.5l-1,-1h-5l-1,1H5v2h14V4z";
    pub const DOWNLOAD: &str = "M5,20h14v-2H5v2zM19,9h-4V3H9v6H5l7,7 7,-7z";
    pub const EXPAND_MORE: &str = "M16.59,8.59L12,13.17 7.41,8.59 6,10l6,6 6,-6z";
    pub const MIC: &str = "M12,14c1.66,0 2.99,-1.34 2.99,-3L15,5c0,-1.66 -1.34,-3 -3,-3S9,3.34 9,5v6c0,1.66 1.34,3 \
         3,3zM17.3,11c0,3 -2.54,5.1 -5.3,5.1S6.7,14 6.7,11L5,11c0,3.41 2.72,6.23 6,6.72L11,21h2v-3.28c3.28,-0.48 \
         6,-3.3 6,-6.72h-1.7z";
    pub const OPEN_IN_NEW: &str = "M19,19H5V5h7V3H5c-1.11,0 -2,0.9 -2,2v14c0,1.1 0.89,2 2,2h14c1.1,0 2,-0.9 \
         2,-2v-7h-2v7zM14,3v2h3.59l-9.83,9.83 1.41,1.41L19,6.41V10h2V3h-7z";
    pub const STOP: &str = "M6,6h12v12H6z";
    pub const TUNE: &str = "M3,17v2h6v-2L3,17zM3,5v2h10L13,5L3,5zM13,21v-2h8v-2h-8v-2h-2v6h2zM7,9v2L3,11v2h4v2h2L9,\
         9L7,9zM21,13v-2L11,11v2h10zM15,9h2L17,7h4L21,5h-4L17,3h-2v6z";
}

#[component]
pub fn Icon(#[prop(into)] path: Signal<&'static str>) -> impl IntoView {
    view! { <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d=path /></svg> }
}

/// 아이콘만 있는 버튼. `label`은 화면 낭독기가 읽는 이름이다.
#[component]
pub fn IconButton(
    icon: &'static str,
    #[prop(into)] label: Signal<String>,
    #[prop(optional)] class: &'static str,
    #[prop(optional, into)] disabled: Signal<bool>,
    on_press: impl Fn() + 'static,
) -> impl IntoView {
    let press = move |event: leptos::ev::MouseEvent| {
        // 줄 전체를 눌러 고르는 목록 안에서도 쓴다.
        event.stop_propagation();
        on_press();
    };
    view! {
        <button class=format!("icon-button {class}") aria-label=label disabled=disabled on:click=press>
            <Icon path=icon />
        </button>
    }
}

/// 글자만 있는 버튼.
#[component]
pub fn TextButton(
    #[prop(into)] text: Signal<String>,
    #[prop(optional, into)] disabled: Signal<bool>,
    on_press: impl Fn() + 'static,
) -> impl IntoView {
    let press = move |event: leptos::ev::MouseEvent| {
        event.stop_propagation();
        on_press();
    };
    view! { <button class="text-button" disabled=disabled on:click=press>{text}</button> }
}

/// 양자화 수준이나 상태를 적는 작은 표지.
#[component]
pub fn Tag(#[prop(into)] text: String, #[prop(optional, into)] highlighted: Signal<bool>) -> impl IntoView {
    view! { <span class="tag" class:highlighted=highlighted>{text}</span> }
}

/// 이름표 아래에 값을 두는 측정값 한 칸.
#[component]
pub fn Metric(label: &'static str, #[prop(into)] value: Signal<String>) -> impl IntoView {
    view! {
        <div class="metric">
            <span class="label-small muted">{label}</span>
            <span class="body-medium">{value}</span>
        </div>
    }
}

/// 파일을 받거나 검증하는 진행 상황.
#[component]
pub fn Progress(transfer: Transfer, verifying: &'static str) -> impl IntoView {
    let Transfer { done_bytes, total_bytes, bytes_per_sec, verifying: is_verifying } = transfer;
    let mut text = format!("{} / {}", fmt::bytes(done_bytes), fmt::bytes(total_bytes));
    if bytes_per_sec > 0 {
        text += &format!(", {}/s", fmt::bytes(bytes_per_sec));
    }
    let percent = done_bytes as f64 / total_bytes.max(1) as f64 * 100.0;
    view! {
        <div class="progress">
            <div class="track" class:moving=is_verifying>
                <div class="bar" style:width=(!is_verifying).then(|| format!("{percent:.1}%")) />
            </div>
            <p class="body-small muted">{if is_verifying { verifying.to_owned() } else { text }}</p>
        </div>
    }
}
