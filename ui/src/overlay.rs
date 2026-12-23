//! 화면 위에 여는 창.
//!
//! 창은 모두 `<dialog>`로 만든다. 열려 있는 동안 뒤의 화면은 눌리지 않고 화면 낭독기도 읽지 않는다.

use std::time::Duration;

use leptos::{
    ev::{Event, MouseEvent, PointerEvent},
    html::Dialog,
    prelude::*,
};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlDialogElement, HtmlElement};

use crate::{
    nav::nav,
    widgets::{Button, Icon, icon},
};

/// 닫히는 동작을 보여 주는 시간. style.css의 `--t-close`와 같아야 한다.
const CLOSING: Duration = Duration::from_millis(200);

/// 이만큼 끌어내린 뒤 손을 떼면 창을 닫는다(CSS px).
const DRAG_TO_CLOSE: f64 = 96.0;

/// `open`이 켜져 있는 동안 화면 위에 여는 창. 창의 바깥을 누르거나 뒤로 가기를 누르면 닫힌다.
#[component]
fn Window(
    open: RwSignal<bool>,
    class: &'static str,
    #[prop(into)] label: Signal<String>,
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
    label: Signal<String>,
    style: Signal<String>,
    children: Children,
) -> impl IntoView {
    nav().close_first(open);
    let node = NodeRef::<Dialog>::new();
    node.on_load(|dialog| {
        // 화면에 붙은 뒤에 열어야 한다.
        request_animation_frame(move || {
            let _ = dialog.show_modal();
            // 적을 것이 있는 창은 바로 적을 수 있게 하고, 나머지는 키보드가 열리지 않게 창 자신에 초점을 둔다.
            let field = dialog.query_selector("[autofocus]").ok().flatten();
            let focused = field.and_then(|field| field.dyn_into::<HtmlElement>().ok()).unwrap_or(dialog.into());
            let _ = focused.focus();
        });
    });
    // 창의 안쪽은 모두 자식 요소가 덮고 있으므로 dialog 자신이 눌렸으면 바깥을 누른 것이다.
    let press = move |event: MouseEvent| {
        if event.target().is_some_and(|target| target.is_instance_of::<HtmlDialogElement>()) {
            open.set(false);
        }
    };
    let cancel = move |event: Event| {
        event.prevent_default();
        open.set(false);
    };
    view! {
        <dialog node_ref=node class=class aria-label=label style=style tabindex="-1" on:click=press on:cancel=cancel>
            {children()}
        </dialog>
    }
}

/// 아래에서 올라오는 패널. 위쪽 손잡이를 끌어내려도 닫힌다.
#[component]
pub fn Sheet(open: RwSignal<bool>, #[prop(into)] title: Signal<String>, children: ChildrenFn) -> impl IntoView {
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
                <h2 class="t-head">{title}</h2>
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
    #[prop(into)] title: String,
    #[prop(optional, into)] text: String,
    action: &'static str,
    on_confirm: impl Fn() + Clone + Send + Sync + 'static,
) -> impl IntoView {
    let label = title.clone();
    let text = move || (!text.is_empty()).then(|| view! { <p class="t-label ink-2">{text.clone()}</p> });
    view! {
        <Window open class="confirm" label=label>
            <div class="content">
                <h2 class="t-head">{title.clone()}</h2>
                {text.clone()}
                <div class="actions">
                    <Button text="취소" on_press=move || open.set(false) />
                    <Button
                        text=action
                        class="primary"
                        on_press={
                            let on_confirm = on_confirm.clone();
                            move || {
                                open.set(false);
                                on_confirm();
                            }
                        }
                    />
                </div>
            </div>
        </Window>
    }
}

/// 여러 값 가운데 하나를 고르는 패널. `options`는 값과 이름.
#[component]
pub fn Choices<T>(
    open: RwSignal<bool>,
    title: &'static str,
    options: Vec<(T, &'static str)>,
    chosen: Memo<T>,
    on_choose: impl Fn(T) + Clone + Send + Sync + 'static,
) -> impl IntoView
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let options = StoredValue::new(options);
    view! {
        <Sheet open title>
            <div class="list" role="radiogroup" aria-label=title>
                {
                    let on_choose = on_choose.clone();
                    options.get_value().into_iter().map(move |(value, label)| {
                        let on_choose = on_choose.clone();
                        let selected = { let value = value.clone(); Memo::new(move |_| chosen.with(|c| *c == value)) };
                        view! {
                            <button
                                class="choice"
                                role="radio"
                                aria-checked=move || selected.get().to_string()
                                on:click=move |_| {
                                    open.set(false);
                                    on_choose(value.clone());
                                }
                            >
                                {label}
                                <Show when=move || selected.get()><Icon path=icon::CHECK /></Show>
                            </button>
                        }
                    }).collect_view()
                }
            </div>
        </Sheet>
    }
}
