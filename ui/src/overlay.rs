//! 화면 위에 여는 창.
//!
//! 창은 모두 `<dialog>`로 만든다. 열려 있는 동안 뒤의 화면은 눌리지 않고 화면 낭독기도 읽지 않는다.

use std::time::Duration;

use leptos::{
    ev::{Event, PointerEvent},
    html::{self, Dialog},
    prelude::*,
};
use verbatim_core::{
    haptic::Haptic,
    spring::{FADE_IN, FADE_OUT, GLIDE, SNAP, STRETCH, stretch, throw},
};
use wasm_bindgen::JsCast;
use web_sys::{Element, EventTarget, HtmlDialogElement, HtmlElement};

use crate::{
    bridge,
    drag::{Finger, Layer, SLOP, Slider},
    motion::{Motion, animate, on_mount, when_done},
    nav::nav,
    store::store,
    toast::Toasts,
    widgets::{Button, Icon, icon},
};

/// 손을 뗀 뒤 멈출 자리가 패널 높이의 이 비율보다 아래면 닫는다.
const CLOSE_AT: f32 = 0.33;

/// 고른 값에 표시가 옮겨 가는 것을 보여 준 뒤 창을 닫을 때까지의 시간.
const CHOSEN: Duration = Duration::from_millis(140);

/// 창이 나타나고 사라지는 모습.
#[derive(Clone, Copy)]
enum Frame {
    /// 아래에서 올라오는 패널. 손가락을 따라 내려간다.
    Sheet(Drag),
    /// 가운데에서 나타나는 대화 상자.
    Card,
}

/// `open`이 켜져 있는 동안 화면 위에 여는 창. 창의 바깥을 누르거나 뒤로 가기를 누르면 닫힌다.
#[component]
fn Window(
    open: RwSignal<bool>,
    frame: Frame,
    #[prop(into)] label: Signal<String>,
    children: ChildrenFn,
) -> impl IntoView {
    nav().close_first(open);
    let windows = store().windows;
    let close = move || windows.update(|windows| windows.retain(|&window| window != open));
    Effect::new(move || {
        close();
        if open.get() {
            windows.update(|windows| windows.push(open));
        }
    });
    on_cleanup(close);
    // 닫히는 모습을 다 보여 준 뒤에 없앤다.
    let shown = RwSignal::new(false);
    let dialog = NodeRef::<Dialog>::new();
    let children = StoredValue::new(children);
    let gone = move || {
        // 닫히는 동안 다시 열었거나 화면이 없어졌으면 그대로 둔다.
        if open.try_get_untracked() == Some(false) {
            shown.set(false);
        }
    };
    Effect::new(move |_| {
        let open = open.get();
        // NodeRef는 요소가 없어진 뒤에도 비워지지 않는다.
        let dialog = dialog.get_untracked().filter(|dialog| shown.get_untracked() && dialog.is_connected());
        match dialog {
            Some(dialog) if open => frame.enter(&dialog),
            Some(dialog) => frame.leave(&dialog, gone),
            None => shown.set(open),
        }
    });
    on_mount(dialog, move |dialog| {
        // 화면에 붙은 뒤에 열어야 한다.
        queue_microtask(move || {
            let _ = dialog.show_modal();
            frame.enter(&dialog);
            // 적을 것이 있는 창은 바로 적을 수 있게 하고, 나머지는 키보드가 열리지 않게 창 자신에 초점을 둔다.
            let field = dialog.query_selector("[autofocus]").ok().flatten();
            let focused = field.and_then(|field| field.dyn_into::<HtmlElement>().ok()).unwrap_or(dialog.into());
            let _ = focused.focus();
        });
    });
    let cancel = move |event: Event| {
        event.prevent_default();
        open.set(false);
    };
    view! {
        <Show when=move || shown.get()>
            <dialog node_ref=dialog aria-label=label tabindex="-1" on:cancel=cancel>
                <i class="scrim" on:click=move |_| open.set(false) />
                {children.with_value(|children| children())}
                <Toasts top=Signal::derive(move || windows.with(|windows| windows.last() == Some(&open))) />
            </dialog>
        </Show>
    }
}

fn part(dialog: &Element, selector: &str) -> Option<HtmlElement> {
    dialog.query_selector(selector).ok()??.dyn_into().ok()
}

impl Frame {
    fn enter(self, dialog: &HtmlDialogElement) {
        let (Some(scrim), Some(panel)) = (part(dialog, ".scrim"), part(dialog, ".panel")) else { return };
        match self {
            Self::Sheet(drag) => drag.rise(scrim, panel),
            Self::Card => {
                animate(&scrim, "opacity", "0", "1", Motion::fade(FADE_IN));
                animate(&panel, "opacity", "0", "1", Motion::fade(FADE_IN));
                animate(&panel, "transform", "scale(0.92)", "none", Motion::spring(SNAP));
            }
        }
    }

    fn leave(self, dialog: &HtmlDialogElement, gone: impl FnOnce() + 'static) {
        let (Some(scrim), Some(panel)) = (part(dialog, ".scrim"), part(dialog, ".panel")) else { return gone() };
        match self {
            Self::Sheet(drag) => drag.sink(&panel, gone),
            Self::Card => {
                animate(&panel, "transform", "none", "scale(0.96)", Motion::spring(GLIDE).held());
                animate(&panel, "opacity", "1", "0", Motion::fade(FADE_OUT).held());
                let fading = animate(&scrim, "opacity", "1", "0", Motion::fade(FADE_OUT).held());
                when_done(fading.as_ref(), gone);
            }
        }
    }
}

/// 아래에서 올라오는 패널. 끌어내려도 닫힌다.
#[component]
pub fn Sheet(open: RwSignal<bool>, #[prop(into)] title: Signal<String>, children: ChildrenFn) -> impl IntoView {
    let drag = Drag::new(open);
    let children = StoredValue::new(children);
    // 글을 맨 위까지 올린 상태에서만 끌어내릴 수 있다. 그 아래에서는 브라우저가 글을 스크롤한다.
    let at_top = RwSignal::new(true);
    let content = NodeRef::<html::Div>::new();
    let scrolled = move |_| {
        let top = content.get_untracked().is_none_or(|content| content.scroll_top() <= 0);
        if top != at_top.get_untracked() {
            at_top.set(top);
        }
    };
    view! {
        <Window open frame=Frame::Sheet(drag) label=title>
            <div
                class="sheet panel"
                on:pointerdown=move |event| drag.press(&event, at_top.get_untracked())
                on:pointermove=move |event| drag.follow(&event)
                on:pointerup=move |event| drag.release(&event)
                on:pointercancel=move |event| drag.release(&event)
            >
                <i class="handle" />
                <div class="content" class:at-top=at_top node_ref=content on:scroll=scrolled>
                    <h2 class="t-head">{title}</h2>
                    {children.with_value(|children| children())}
                </div>
            </div>
        </Window>
    }
}

/// 패널을 끌어내리는 동작.
#[derive(Clone, Copy)]
struct Drag {
    open: RwSignal<bool>,
    /// 패널이 다 열린 자리에서 내려온 거리.
    slider: StoredValue<Option<Slider>, LocalStorage>,
    finger: StoredValue<Finger, LocalStorage>,
    /// 끌기 시작한 때의 거리. 끌고 있지 않으면 `None`.
    from: StoredValue<Option<f32>>,
    /// 여기서 손을 떼면 닫히는지 여부.
    past: StoredValue<bool>,
}

impl Drag {
    fn new(open: RwSignal<bool>) -> Self {
        Self {
            open,
            slider: StoredValue::new_local(None),
            finger: StoredValue::new_local(Finger::default()),
            from: StoredValue::new(None),
            past: StoredValue::new(false),
        }
    }

    /// 패널의 높이. 위로 당겨도 바닥이 드러나지 않게 화면 아래에 더 둔 만큼은 뺀다.
    fn height(panel: &HtmlElement) -> f32 {
        panel.offset_height() as f32 - STRETCH
    }

    fn rise(self, scrim: HtmlElement, panel: HtmlElement) {
        let start = || {
            let measured = panel.clone();
            let dim = move |at: f32| format!("{:.3}", (1.0 - at / Self::height(&measured).max(1.0)).clamp(0.0, 1.0));
            let shift = |at: f32| format!("translateY({at:.1}px)");
            let mut slider = Slider::new(vec![
                Layer { element: panel.clone(), property: "transform", draw: Box::new(shift) },
                Layer { element: scrim, property: "opacity", draw: Box::new(dim) },
            ]);
            slider.put(Self::height(&panel));
            slider
        };
        self.slider.update_value(|slider| slider.get_or_insert_with(start).send(0.0, GLIDE, || {}));
    }

    fn sink(self, panel: &HtmlElement, gone: impl FnOnce() + 'static) {
        let away = Self::height(panel);
        let gone = move || {
            // 다음에 열 때는 새로 만든 요소를 움직인다.
            self.slider.try_update_value(Option::take);
            gone();
        };
        self.slider.update_value(|slider| {
            if let Some(slider) = slider {
                slider.send_off(away, GLIDE, gone);
            }
        });
    }

    fn press(self, event: &PointerEvent, at_top: bool) {
        let dialog = |target: Option<EventTarget>| target?.dyn_into::<Element>().ok()?.closest("dialog").ok()?;
        // 패널 안에서 연 창을 누른 것도 여기로 전달된다.
        if at_top && dialog(event.target()) == dialog(event.current_target()) {
            self.finger.update_value(|finger| finger.press(event.time_stamp(), event.client_y() as f32));
        }
    }

    fn follow(self, event: &PointerEvent) {
        let moved = self.finger.try_update_value(|f| f.follow(event.time_stamp(), event.client_y() as f32)).flatten();
        let panel = event.current_target().and_then(|target| target.dyn_into::<HtmlElement>().ok());
        let (Some(moved), Some(panel)) = (moved, panel) else { return };
        if self.from.get_value().is_none() {
            if moved.abs() < SLOP {
                return;
            }
            let _ = panel.set_pointer_capture(event.pointer_id());
            let at = self.slider.try_update_value(|slider| slider.as_mut().map(Slider::catch)).flatten();
            self.from.set_value(at.map(|at| at - SLOP.copysign(moved)));
            self.past.set_value(false);
        }
        let Some(from) = self.from.get_value() else { return };
        let at = from + moved;
        let past = at > Self::height(&panel) * CLOSE_AT;
        if past != self.past.get_value() {
            self.past.set_value(past);
            bridge::feel(Haptic::Threshold);
        }
        self.slider.update_value(|slider| {
            if let Some(slider) = slider {
                slider.put(if at < 0.0 { -stretch(-at, STRETCH) } else { at });
            }
        });
    }

    fn release(self, event: &PointerEvent) {
        let velocity = self.finger.try_update_value(|finger| finger.lift(event.time_stamp())).unwrap_or_default();
        let panel = event.current_target().and_then(|target| target.dyn_into::<HtmlElement>().ok());
        let (Some(_), Some(panel)) = (self.from.try_update_value(Option::take).flatten(), panel) else { return };
        let close = self.slider.try_update_value(|slider| {
            let slider = slider.as_mut()?;
            let close = throw(slider.toss(velocity)) > Self::height(&panel) * CLOSE_AT;
            if !close {
                slider.send(0.0, GLIDE, || {});
            }
            Some(close)
        });
        if close.flatten() == Some(true) {
            self.open.set(false);
        }
    }
}

/// 되돌릴 수 없는 일을 하기 전에 묻는 창.
#[component]
pub fn Confirm(
    open: RwSignal<bool>,
    #[prop(into)] title: Signal<String>,
    #[prop(optional, into)] text: Signal<String>,
    action: &'static str,
    on_confirm: impl Fn() + Clone + Send + Sync + 'static,
) -> impl IntoView {
    let text = move || {
        Some(text.get()).filter(|text| !text.is_empty()).map(|text| view! { <p class="t-label ink-2">{text}</p> })
    };
    view! {
        <Window open frame=Frame::Card label=title>
            <div class="confirm panel">
                <h2 class="t-head">{title}</h2>
                {text}
                <div class="actions">
                    <Button text="취소" on_press=move || open.set(false) />
                    <Button
                        text=action
                        class="primary"
                        on_press={
                            let on_confirm = on_confirm.clone();
                            move || {
                                open.set(false);
                                bridge::feel(Haptic::Discard);
                                on_confirm();
                            }
                        }
                    />
                </div>
            </div>
        </Window>
    }
}

/// 여러 값 가운데 하나를 고르는 패널. `options`는 값과 이름이고, `detail`은 첫째 값의 설명이다.
#[component]
pub fn Choices<T>(
    open: RwSignal<bool>,
    title: &'static str,
    options: Vec<(T, &'static str)>,
    chosen: Memo<T>,
    #[prop(optional, into)] detail: Signal<String>,
    on_choose: impl Fn(T) + Clone + Send + Sync + 'static,
) -> impl IntoView
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let options = StoredValue::new(options);
    // 앱이 답하기 전에 고른 값에 바로 표시한다.
    let picked = RwSignal::new(chosen.get_untracked());
    Effect::new(move || {
        // 고른 뒤 묻는 창에서 취소했으면 표시가 남아 있다.
        open.track();
        picked.set(chosen.get());
    });
    view! {
        <Sheet open title>
            <div class="list" role="radiogroup" aria-label=title>
                {
                    let on_choose = on_choose.clone();
                    options.get_value().into_iter().enumerate().map(move |(index, (value, label))| {
                        let on_choose = on_choose.clone();
                        let selected = { let value = value.clone(); Memo::new(move |_| picked.with(|c| *c == value)) };
                        view! {
                            <button
                                class="choice"
                                role="radio"
                                aria-checked=move || selected.get().to_string()
                                on:click=move |_| {
                                    if !selected.get_untracked() {
                                        picked.set(value.clone());
                                        bridge::feel(Haptic::Tick);
                                        on_choose(value.clone());
                                    }
                                    set_timeout(move || { open.try_set(false); }, CHOSEN);
                                }
                            >
                                <span class="grow">
                                    {label}
                                    <Show when=move || index == 0 && !detail.read().is_empty()>
                                        <span class="detail t-caption ink-2">{detail}</span>
                                    </Show>
                                </span>
                                <Icon path=icon::CHECK />
                            </button>
                        }
                    }).collect_view()
                }
            </div>
        </Sheet>
    }
}
