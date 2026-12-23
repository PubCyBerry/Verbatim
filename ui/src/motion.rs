//! 움직임. 스프링과 지속 시간은 [`verbatim_core::spring`]에서 정하고, 여기서는 그 값을 CSS와 Web Animations API로 옮긴다.
//!
//! 자리가 바뀐 것은 이미 새 자리에 놓은 뒤, 있던 자리에서 새 자리로 옮겨 오는 것처럼 보이게 한다. transform과 opacity만 바꾸므로
//! 움직이는 동안 글을 다시 배치하지 않는다.

use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

use js_sys::{Array, Object, Reflect};
use leptos::{html::ElementType, prelude::*};
use verbatim_core::spring::{
    DIM, FADE_IN, FADE_OUT, GLIDE, INK, LIT, MORPH, PRESSED, PRESSED_WIDE, SNAP, Spring, TOUCH,
};
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{Animation, Element, HtmlElement, MediaQueryList, ResizeObserver};

#[wasm_bindgen]
extern "C" {
    /// Web Animations API. web-sys는 아직 실험 기능으로 분류한다.
    #[wasm_bindgen(extends = Element)]
    type Animated;

    #[wasm_bindgen(method)]
    fn animate(this: &Animated, keyframes: &Array, options: &Object) -> Animation;

    #[wasm_bindgen(js_namespace = CSS, js_name = supports)]
    fn css_supports(property: &str, value: &str) -> bool;
}

/// 움직임을 줄이도록 설정한 기기인지 여부.
///
/// 물을 때마다 브라우저가 글을 다시 배치하므로 한 번만 묻고, 바뀌면 알려 오는 값을 쓴다.
pub fn reduced() -> bool {
    thread_local! {
        static REDUCED: Cell<Option<bool>> = const { Cell::new(None) };
    }
    REDUCED.get().unwrap_or_else(|| {
        let query = window().match_media("(prefers-reduced-motion: reduce)").ok().flatten();
        let now = query.as_ref().is_some_and(MediaQueryList::matches);
        REDUCED.set(Some(now));
        if let Some(query) = query {
            let changed = query.clone();
            let handler = Closure::<dyn Fn()>::new(move || REDUCED.set(Some(changed.matches())));
            let _ = query.add_event_listener_with_callback("change", handler.into_js_value().unchecked_ref());
        }
        now
    })
}

/// 스프링을 CSS의 easing으로 적은 것. `linear()`를 모르는 WebView에서는 지나치지 않는 곡선으로 대신한다.
///
/// 낱말마다 부르므로 긴 글자열을 JavaScript로 한 번만 넘긴다.
fn easing(spring: Spring) -> JsValue {
    thread_local! {
        static KNOWN: RefCell<Vec<(Spring, JsValue)>> = const { RefCell::new(Vec::new()) };
    }
    KNOWN.with_borrow_mut(|known| {
        if let Some((_, easing)) = known.iter().find(|(s, _)| *s == spring) {
            return easing.clone();
        }
        let easing = if css_supports("transition-timing-function", "linear(0, 1)") {
            spring.easing()
        } else {
            "cubic-bezier(0.2, 0.9, 0.3, 1)".to_owned()
        };
        let easing = JsValue::from(easing);
        known.push((spring, easing.clone()));
        easing
    })
}

/// 움직임의 토큰을 정의하는 CSS. 이름은 `verbatim_core::spring`의 이름과 같다.
pub fn tokens() -> String {
    let springs = [("touch", TOUCH), ("snap", SNAP), ("glide", GLIDE), ("morph", MORPH)];
    let springs = springs.map(|(name, spring)| {
        format!("--{name}:{}ms {};", spring.duration().as_millis(), easing(spring).as_string().unwrap_or_default())
    });
    let fades = [("fade-in", FADE_IN), ("fade-out", FADE_OUT), ("lit", LIT), ("dim", DIM), ("ink-in", INK)];
    let fades = fades.map(|(name, time)| format!("--{name}:{}ms ease;", time.as_millis()));
    let pressed = format!("--pressed:{PRESSED};--pressed-wide:{PRESSED_WIDE};");
    format!(":root{{{}{}{pressed}}}", springs.concat(), fades.concat())
}

/// 움직임 하나의 빠르기.
#[derive(Clone, Copy)]
pub enum Curve {
    Spring(Spring),
    /// 일정한 시간 동안 바뀐다. 투명도에 쓴다.
    Fade(Duration),
}

/// 요소가 움직이는 방법.
#[derive(Clone, Copy)]
pub struct Motion {
    pub curve: Curve,
    pub delay: Duration,
    /// 진행 중인 움직임에 더할지 여부. 더하면 움직이는 도중에 다시 움직여도 끊기지 않는다.
    pub add: bool,
    /// 끝난 뒤에도 끝의 모양으로 둘지 여부. 곧 없앨 요소에 쓴다.
    pub hold: bool,
}

impl Motion {
    pub const fn spring(spring: Spring) -> Self {
        Self { curve: Curve::Spring(spring), delay: Duration::ZERO, add: false, hold: false }
    }

    pub const fn fade(time: Duration) -> Self {
        Self { curve: Curve::Fade(time), ..Self::spring(GLIDE) }
    }

    pub const fn after(self, delay: Duration) -> Self {
        Self { delay, ..self }
    }

    pub const fn added(self) -> Self {
        Self { add: true, ..self }
    }

    pub const fn held(self) -> Self {
        Self { hold: true, ..self }
    }
}

fn object(pairs: &[(&str, JsValue)]) -> Object {
    let object = Object::new();
    for (name, value) in pairs {
        Reflect::set(&object, &(*name).into(), value).expect("a new object accepts any key");
    }
    object
}

/// CSS 속성 하나를 `from`에서 `to`로 움직인다. 움직임을 줄이도록 설정한 기기에서는 움직이지 않고 `None`을 돌려준다.
pub fn animate(element: &Element, property: &str, from: &str, to: &str, motion: Motion) -> Option<Animation> {
    if reduced() {
        return None;
    }
    let (time, easing) = match motion.curve {
        Curve::Spring(spring) => (spring.duration(), easing(spring)),
        Curve::Fade(time) => (time, "ease".into()),
    };
    let options = object(&[
        ("duration", (time.as_millis() as f64).into()),
        ("delay", (motion.delay.as_millis() as f64).into()),
        ("easing", easing),
        ("fill", if motion.hold { "both" } else { "backwards" }.into()),
        ("composite", if motion.add { "add" } else { "replace" }.into()),
    ]);
    let keyframes = Array::of2(&object(&[(property, from.into())]), &object(&[(property, to.into())]));
    Some(element.unchecked_ref::<Animated>().animate(&keyframes, &options))
}

/// CSS 속성 하나를 같은 간격으로 나눈 값들을 따라 움직인다.
pub fn follow_path(element: &Element, property: &str, values: &[String], time: Duration) -> Animation {
    let keyframes: Array = values.iter().map(|value| object(&[(property, value.into())])).collect();
    let options = object(&[("duration", (time.as_millis() as f64).into())]);
    element.unchecked_ref::<Animated>().animate(&keyframes, &options)
}

/// 움직임이 끝나면 `then`을 부른다. 도중에 취소하면 부르지 않는다. 움직이지 않으면 바로 부른다.
pub fn when_done(animation: Option<&Animation>, then: impl FnOnce() + 'static) {
    match animation {
        Some(animation) => animation.set_onfinish(Some(Closure::once_into_js(then).unchecked_ref())),
        None => then(),
    }
}

/// `dx`, `dy`만큼 떨어진 곳에서 지금 자리로 옮겨 온다.
pub fn slide(element: &Element, dx: i32, dy: i32, spring: Spring) {
    if (dx, dy) != (0, 0) {
        let from = format!("translate({dx}px, {dy}px)");
        animate(element, "transform", &from, "none", Motion::spring(spring).added());
    }
}

/// 투명한 상태에서 나타난다.
pub fn fade_in(element: &Element, delay: Duration) {
    animate(element, "opacity", "0", "1", Motion::fade(FADE_IN).after(delay));
}

/// 화면에서 뺀 요소를 `host`의 맨 앞에 그림으로만 다시 넣는다. 누르거나 읽을 수 없다. 움직임이 끝나면 부른 쪽에서 없앤다.
pub fn haunt(host: &Element, gone: &Element) {
    let _ = gone.set_attribute("inert", "");
    let _ = gone.set_attribute("aria-hidden", "true");
    let _ = gone.class_list().add_1("gone");
    let _ = host.insert_before(gone, host.first_child().as_ref());
}

/// 요소가 화면에 붙을 때마다 `f`를 부른다. `NodeRef::on_load`는 없어졌던 요소를 다시 만들면 패닉을 일으킨다.
pub fn on_mount<E>(node: NodeRef<E>, f: impl Fn(E::Output) + 'static)
where
    E: ElementType,
    E::Output: JsCast + Clone + 'static,
{
    Effect::new(move || {
        if let Some(element) = node.get() {
            untrack(|| f(element));
        }
    });
}

/// 요소의 크기가 바뀔 때마다 `on_change`를 부른다. 화면에 그리기 전에 부르므로 여기서 시작한 움직임은 깜빡이지 않는다.
pub fn watch_size(element: &HtmlElement, on_change: impl Fn() + 'static) {
    let handler = Closure::<dyn Fn()>::new(on_change);
    if let Ok(observer) = ResizeObserver::new(handler.as_ref().unchecked_ref()) {
        observer.observe(element);
        // 화면이 없어질 때까지 관찰한다.
        let keep = StoredValue::new_local((observer, handler));
        on_cleanup(move || keep.with_value(|(observer, _)| observer.disconnect()));
    }
}
