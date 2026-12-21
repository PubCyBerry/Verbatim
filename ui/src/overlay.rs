//! 화면 위에 여는 창과 뒤로 가기.
//!
//! 창은 모두 `<dialog>`로 만든다. 열려 있는 동안 뒤의 화면은 눌리지 않고 화면 낭독기도 읽지 않는다.

use std::time::Duration;

use leptos::{ev::PointerEvent, html::Dialog, prelude::*};
use verbatim_core::ipc::Command;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlDialogElement};

use crate::{bridge, widgets::TextButton};

/// 닫히는 동작을 보여 주는 시간. style.css의 `--closing`과 같아야 한다.
const CLOSING: Duration = Duration::from_millis(200);

/// 이만큼 끌어내린 뒤 손을 떼면 창을 닫는다(CSS px).
const DRAG_TO_CLOSE: f64 = 96.0;

/// 열려 있는 창. 끝이 가장 나중에 연 것이다.
#[derive(Clone, Copy)]
struct Opened(StoredValue<Vec<RwSignal<bool>>>);

/// 뒤로 가기를 누르면 가장 나중에 연 창을 닫고, 열린 창이 없으면 홈 화면으로 나가게 한다.
pub fn handle_back() {
    let opened = Opened(StoredValue::default());
    provide_context(opened);
    bridge::listen_for_back(move || match opened.0.with_value(|windows| windows.last().copied()) {
        Some(open) => open.set(false),
        None => bridge::send(Command::Leave),
    });
}

/// `open`이 켜져 있는 동안 화면 위에 여는 창. 창의 바깥을 누르거나 뒤로 가기를 누르면 닫힌다.
#[component]
fn Window(
    open: RwSignal<bool>,
    class: &'static str,
    label: &'static str,
    #[prop(optional, into)] style: Signal<String>,
    children: ChildrenFn,
) -> impl IntoView {
    let children = StoredValue::new(children);
    view! {
        <AnimatedShow when=open show_class="window" hide_class="window closing" hide_delay=CLOSING>
            <OpenWindow open class label style>{children.with_value(|children| children())}</OpenWindow>
        </AnimatedShow>
    }
}

#[component]
fn OpenWindow(
    open: RwSignal<bool>,
    class: &'static str,
    label: &'static str,
    style: Signal<String>,
    children: Children,
) -> impl IntoView {
    let Opened(windows) = expect_context();
    windows.update_value(|windows| windows.push(open));
    on_cleanup(move || windows.update_value(|windows| windows.retain(|&window| window != open)));

    let node = NodeRef::<Dialog>::new();
    node.on_load(|dialog| {
        // 화면에 붙은 뒤에 열어야 한다.
        request_animation_frame(move || {
            let _ = dialog.show_modal();
        });
    });
    // 창의 안쪽은 모두 자식 요소가 덮고 있으므로 dialog 자신이 눌렸으면 바깥을 누른 것이다.
    let press = move |event: leptos::ev::MouseEvent| {
        if event.target().is_some_and(|target| target.is_instance_of::<HtmlDialogElement>()) {
            open.set(false);
        }
    };
    let cancel = move |event: leptos::ev::Event| {
        event.prevent_default();
        open.set(false);
    };
    view! {
        <dialog node_ref=node class=class aria-label=label style=style autofocus on:click=press on:cancel=cancel>
            {children()}
        </dialog>
    }
}

/// 아래에서 올라오는 패널. 위쪽 손잡이를 끌어내려도 닫힌다.
#[component]
pub fn Sheet(open: RwSignal<bool>, title: &'static str, children: ChildrenFn) -> impl IntoView {
    let drag = Drag::new(open);
    let children = StoredValue::new(children);
    view! {
        <Window open class="sheet" label=title style=Signal::derive(move || drag.style())>
            <div
                class="handle"
                on:pointerdown=move |event| drag.start(&event)
                on:pointermove=move |event| drag.follow(&event)
                on:pointerup=move |_| drag.release()
                on:pointercancel=move |_| drag.release()
            />
            <div class="content">
                <h2 class="title-large">{title}</h2>
                {children.with_value(|children| children())}
            </div>
        </Window>
    }
}

/// 패널을 끌어내리는 동작.
#[derive(Clone, Copy)]
struct Drag {
    open: RwSignal<bool>,
    /// 끌기 시작한 곳. 끌고 있지 않으면 `None`.
    from: RwSignal<Option<f64>>,
    offset: RwSignal<f64>,
}

impl Drag {
    fn new(open: RwSignal<bool>) -> Self {
        Self { open, from: RwSignal::new(None), offset: RwSignal::new(0.0) }
    }

    fn style(self) -> String {
        match (self.offset.get(), self.from.get()) {
            (0.0, None) => String::new(),
            (offset, None) => format!("--dragged: {offset}px"),
            (offset, Some(_)) => format!("--dragged: {offset}px; transition: none"),
        }
    }

    fn start(self, event: &PointerEvent) {
        if let Some(handle) = event.current_target().and_then(|target| target.dyn_into::<Element>().ok()) {
            let _ = handle.set_pointer_capture(event.pointer_id());
        }
        self.from.set(Some(event.client_y().into()));
    }

    fn follow(self, event: &PointerEvent) {
        if let Some(from) = self.from.get_untracked() {
            self.offset.set((f64::from(event.client_y()) - from).max(0.0));
        }
    }

    fn release(self) {
        self.from.set(None);
        if self.offset.get_untracked() > DRAG_TO_CLOSE {
            self.open.set(false);
            // 닫힌 뒤에 되돌려야 다음에 열 때 제자리에서 열린다.
            set_timeout(move || self.offset.set(0.0), CLOSING);
        } else {
            self.offset.set(0.0);
        }
    }
}

/// 되돌릴 수 없는 일을 하기 전에 묻는 창.
#[component]
pub fn Confirm(
    open: RwSignal<bool>,
    title: &'static str,
    #[prop(into)] text: String,
    action: &'static str,
    on_confirm: impl Fn() + Clone + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <Window open class="confirm" label=title>
            <div class="content">
                <h2 class="headline-small">{title}</h2>
                <p class="body-medium muted">{text.clone()}</p>
                <div class="actions">
                    <TextButton text="취소" on_press=move || open.set(false) />
                    <TextButton
                        text=action
                        on_press={
                            let on_confirm = on_confirm.clone();
                            move || {
                                on_confirm();
                                open.set(false);
                            }
                        }
                    />
                </div>
            </div>
        </Window>
    }
}

/// 누른 버튼 아래에 여는 목록. `place`는 버튼의 왼쪽 끝과 아래 끝의 위치(CSS px).
#[component]
pub fn Menu(
    open: RwSignal<bool>,
    label: &'static str,
    place: RwSignal<(f64, f64)>,
    children: ChildrenFn,
) -> impl IntoView {
    let style = move || {
        let (left, top) = place.get();
        format!("--left: {left}px; --top: {top}px")
    };
    let children = StoredValue::new(children);
    view! {
        <Window open class="menu" label style=Signal::derive(style)>
            <div class="content" role="listbox">{children.with_value(|children| children())}</div>
        </Window>
    }
}
