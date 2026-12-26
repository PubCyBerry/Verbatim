//! 화면 아래에 잠깐 보이는 알림. 옆으로 밀면 치워진다.

use std::time::Duration;

use leptos::{ev::PointerEvent, html::Div, prelude::*};
use verbatim_core::{
    haptic::Haptic,
    spring::{GLIDE, SNAP, throw},
};
use wasm_bindgen::JsCast;
use web_sys::Element;

use crate::{
    bridge,
    drag::{Finger, Layer, SLOP, Slider},
    motion::{Motion, animate, fade_in, on_mount},
    store::store,
    widgets::Button,
};

/// 알림을 보여 주는 시간.
const STAY: Duration = Duration::from_secs(4);

/// 손을 뗀 뒤 멈출 자리가 이보다 멀면 치운다(CSS px).
const AWAY: f32 = 96.0;

/// 치운 알림이 화면 밖으로 나가기까지의 거리(CSS px).
const OUT: f32 = 420.0;

/// 알림을 보여 줄 자리. 화면과 그 위에 여는 창마다 하나씩 있고, 맨 위에 있는 것만 `top`이 켜져 있다.
///
/// `<dialog>`가 열려 있으면 그 바깥은 가려지고 눌리지도 않으므로 알림을 창 안에 그려야 한다.
#[component]
pub fn Toasts(#[prop(into)] top: Signal<bool>) -> impl IntoView {
    let toast = store().toast;
    let mine = Memo::new(move |_| toast.get().filter(|_| top.get()));
    let (card, text) = (NodeRef::<Div>::new(), NodeRef::<Div>::new());
    let slider = StoredValue::new_local(None::<Slider>);
    let finger = StoredValue::new_local(Finger::default());
    // 끌기 시작한 때의 거리. 끌고 있지 않으면 `None`.
    let from = StoredValue::new(None::<f32>);
    let past = StoredValue::new(false);
    on_mount(card, move |card| {
        let layer =
            |property, draw: fn(f32) -> String| Layer { element: card.clone().into(), property, draw: Box::new(draw) };
        slider.set_value(Some(Slider::new(vec![
            layer("transform", |x| format!("translateX({x:.1}px)")),
            layer("opacity", |x| format!("{:.3}", (1.0 - x.abs() / (AWAY * 2.5)).clamp(0.0, 1.0))),
        ])));
    });
    let slide = move |act: &dyn Fn(&mut Slider)| slider.update_value(|slider| slider.iter_mut().for_each(act));

    let timer = StoredValue::new(None::<TimeoutHandle>);
    let wait = move |time: Option<Duration>| {
        if let Some(timer) = timer.try_update_value(Option::take).flatten() {
            timer.clear();
        }
        timer.set_value(time.and_then(|time| set_timeout_with_handle(move || toast.set(None), time).ok()));
    };
    Effect::new(move |before: Option<bool>| {
        let shown = mine.with(Option::is_some);
        wait(shown.then_some(STAY));
        if shown {
            slide(&|slider| slider.put(0.0));
            if let (Some(true), Some(card), Some(text)) = (before, card.get_untracked(), text.get_untracked()) {
                // 보고 있던 알림이 다른 알림으로 바뀌었다.
                animate(&card, "transform", "scale(0.97)", "none", Motion::spring(SNAP));
                fade_in(&text, Duration::ZERO);
            }
        }
        shown
    });
    // 사라지는 동안에도 글을 보여 준다.
    let last = Memo::new(move |last: Option<&_>| mine.get().or_else(|| last.cloned().flatten()));
    let undo = move || {
        if let Some(undo) = toast.get_untracked().and_then(|toast| toast.undo) {
            bridge::send(undo);
        }
        toast.set(None);
    };

    let press =
        move |event: PointerEvent| finger.update_value(|f| f.press(event.time_stamp(), event.client_x() as f32));
    let follow = move |event: PointerEvent| {
        let moved = finger.try_update_value(|f| f.follow(event.time_stamp(), event.client_x() as f32)).flatten();
        let Some(moved) = moved else { return };
        if from.get_value().is_none() {
            if moved.abs() < SLOP {
                return;
            }
            if let Some(card) = event.current_target().and_then(|target| target.dyn_into::<Element>().ok()) {
                let _ = card.set_pointer_capture(event.pointer_id());
            }
            let at = slider.try_update_value(|slider| slider.as_mut().map(Slider::catch)).flatten();
            from.set_value(at.map(|at| at - SLOP.copysign(moved)));
            past.set_value(false);
            // 손에 잡혀 있는 동안에는 저절로 사라지지 않는다.
            wait(None);
        }
        let at = from.get_value().unwrap_or_default() + moved;
        if (at.abs() > AWAY) != past.get_value() {
            past.set_value(at.abs() > AWAY);
            bridge::feel(Haptic::Threshold);
        }
        slide(&|slider| slider.put(at));
    };
    let release = move |event: PointerEvent| {
        let velocity = finger.try_update_value(|f| f.lift(event.time_stamp())).unwrap_or_default();
        if from.try_update_value(Option::take).flatten().is_none() {
            return;
        }
        slide(&|slider| {
            let end = throw(slider.toss(velocity));
            if end.abs() > AWAY {
                slider.send_off(OUT.copysign(end), GLIDE, move || toast.set(None));
            } else {
                slider.send(0.0, SNAP, || {});
                wait(Some(STAY));
            }
        });
    };
    view! {
        <div class="toast" role="status" class:shown=move || mine.with(Option::is_some)>
            <div
                class="card t-label"
                node_ref=card
                on:pointerdown=press
                on:pointermove=follow
                on:pointerup=release
                on:pointercancel=release
            >
                <div class="line" node_ref=text>
                    <span class="grow">{move || last.get().map(|toast| toast.text)}</span>
                    <Show when=move || last.with(|last| last.as_ref().is_some_and(|toast| toast.undo.is_some()))>
                        <Button text="되돌리기" class="small undo" on_press=undo />
                    </Show>
                </div>
            </div>
        </div>
    }
}
