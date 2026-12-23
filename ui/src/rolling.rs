//! 홈의 수와 막대. 지난번에 보여 준 값과 달라진 것만 움직여, 방금 받아쓴 만큼 늘어난 것이 보이게 한다.

use std::time::Duration;

use leptos::{
    html::{Div, Span},
    prelude::*,
};
use verbatim_core::spring::{FADE_IN, FADE_OUT, SNAP};
use web_sys::Element;

use crate::{
    motion::{Motion, animate, when_done},
    store::store,
};

/// 화면이 바뀌는 움직임이 거의 끝난 뒤에 움직인다.
const START: Duration = FADE_OUT;

/// 막대 하나가 앞의 막대보다 늦게 움직이는 시간.
const STEP: Duration = Duration::from_millis(12);

/// 막대의 가장 큰 높이와, 받아쓰지 않은 날의 높이(px). style.css의 `.days`와 같다.
const BAR: f64 = 72.0;
const NO_BAR: f64 = 4.0;

/// 바뀌는 수. `name`은 화면을 다시 열어도 같은 값임을 알아보는 이름.
#[component]
pub fn Rolling(name: &'static str, #[prop(into)] value: Signal<String>) -> impl IntoView {
    let shown = store().shown;
    let node = NodeRef::<Span>::new();
    Effect::new(move || {
        let (Some(node), new) = (node.get(), value.get()) else { return };
        let old = shown.try_update_value(|shown| shown.texts.insert(name, new.clone())).flatten();
        roll(&node, old.as_deref().unwrap_or(&new), &new);
    });
    view! { <span class="rolling" node_ref=node /> }
}

/// 오른쪽 끝을 맞춰 비교해 달라진 글자만 굴러 올라오게 한다.
fn roll(node: &Element, old: &str, new: &str) {
    node.set_text_content(Some(new));
    if old == new {
        return;
    }
    let old: Vec<char> = old.chars().rev().collect();
    let len = new.chars().count();
    node.set_text_content(None);
    let mut last = None;
    for (i, c) in new.chars().enumerate() {
        let cell = document().create_element("span").expect("a span can be created");
        let _ = node.append_child(&cell);
        let put = |tag: &str, c: char| {
            let letter = document().create_element(tag).expect("the tag is a valid name");
            letter.set_text_content(Some(&c.to_string()));
            let _ = cell.append_child(&letter);
            letter
        };
        let before = old.get(len - 1 - i).copied();
        let delay = START + STEP * 2 * i as u32;
        // 있던 글자는 위로 비켜나고 새 글자가 그 자리로 올라온다.
        if let Some(before) = before.filter(|&before| before != c) {
            let letter = put("i", before);
            animate(&letter, "opacity", "1", "0", Motion::fade(FADE_OUT).after(delay).held());
            animate(&letter, "transform", "none", "translateY(-0.4em)", Motion::spring(SNAP).after(delay).held());
        }
        let letter = put("b", c);
        if before != Some(c) {
            animate(&letter, "opacity", "0", "1", Motion::fade(FADE_IN).after(delay));
            last = animate(&letter, "transform", "translateY(0.4em)", "none", Motion::spring(SNAP).after(delay));
        }
    }
    // 화면 낭독기가 글자마다 끊어 읽지 않도록 글 하나로 되돌린다.
    let (node, text) = (node.clone(), new.to_owned());
    when_done(last.as_ref(), move || node.set_text_content(Some(&text)));
}

/// 날마다 하나씩 세우는 막대. `heights`는 0~1, `strong`은 진하게 그릴 막대의 시작.
#[component]
pub fn Bars<const N: usize>(heights: Memo<[f64; N]>, strong: usize) -> impl IntoView {
    let shown = store().shown;
    let node = NodeRef::<Div>::new();
    Effect::new(move || {
        let (Some(node), new) = (node.get(), heights.get()) else { return };
        let old = shown.try_update_value(|shown| std::mem::replace(&mut shown.bars, new.to_vec())).unwrap_or_default();
        // 막대의 높이가 새 값으로 바뀐 뒤에 움직인다.
        request_animation_frame(move || {
            let bars = node.children();
            for (i, new) in new.into_iter().enumerate() {
                let old = old.get(i).map_or(0.0, |old| old * BAR + NO_BAR);
                let new = new * BAR + NO_BAR;
                if let (Some(bar), true) = (bars.item(i as u32), (old - new).abs() > 0.5) {
                    let from = format!("scaleY({:.3})", old / new);
                    animate(&bar, "transform", &from, "none", Motion::spring(SNAP).after(START + STEP * i as u32));
                }
            }
        });
    });
    let bar = move |i: usize| {
        let now = i >= strong;
        let height = move || format!("--h:{:.3}", heights.with(|heights| heights[i]));
        view! { <i class:now=now style=height /> }
    };
    view! { <div class="bars" node_ref=node>{(0..N).map(bar).collect_view()}</div> }
}
