//! 움직임. 스프링의 모양은 style.css의 토큰(`--spring`, `--glide`)에 있다.
//!
//! 자리가 바뀐 것은 이미 새 자리에 놓은 뒤, 있던 자리에서 새 자리로 옮겨 오는 것처럼 보이게 한다. transform과 opacity만 바꾸므로
//! 움직이는 동안 글을 다시 배치하지 않는다.

use js_sys::{Array, Object, Reflect};
use leptos::prelude::*;
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{Element, HtmlElement, ResizeObserver};

#[wasm_bindgen]
extern "C" {
    /// Web Animations API. web-sys는 아직 실험 기능으로 분류한다.
    #[wasm_bindgen(extends = Element)]
    type Animated;

    #[wasm_bindgen(method)]
    fn animate(this: &Animated, keyframes: &Array, options: &Object);
}

/// 움직임 하나가 끝까지 걸리는 시간. style.css의 `--t-move`와 같다.
pub const MOVE_MS: i32 = 520;

#[derive(Clone, Copy)]
pub enum Curve {
    /// 목표를 살짝 지나쳤다가 돌아온다.
    Spring,
    /// 지나치지 않고 멈춘다.
    Glide,
}

/// 움직임을 줄이도록 설정한 기기인지 여부.
fn reduced() -> bool {
    let query = window().match_media("(prefers-reduced-motion: reduce)").ok().flatten();
    query.is_some_and(|query| query.matches())
}

fn easing(curve: Curve) -> String {
    thread_local! {
        static SPRING: String = token("--spring");
        static GLIDE: String = token("--glide");
    }
    match curve {
        Curve::Spring => SPRING.with(String::clone),
        Curve::Glide => GLIDE.with(String::clone),
    }
}

/// style.css에 있는 토큰의 값.
fn token(name: &str) -> String {
    let style = document().document_element().and_then(|root| window().get_computed_style(&root).ok().flatten());
    let value = style.and_then(|style| style.get_property_value(name).ok()).unwrap_or_default();
    if value.is_empty() { "ease-out".to_owned() } else { value.trim().to_owned() }
}

/// 요소가 움직이는 방법.
pub struct Motion {
    pub curve: Curve,
    pub duration_ms: i32,
    pub delay_ms: i32,
    /// 진행 중인 움직임에 더할지 여부. 더하면 움직이는 도중에 다시 움직여도 끊기지 않는다.
    pub add: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Self { curve: Curve::Spring, duration_ms: MOVE_MS, delay_ms: 0, add: false }
    }
}

/// `from`의 모양에서 지금의 모양으로 움직인다. `from`은 CSS 속성의 이름과 값.
pub fn animate(element: &Element, from: &[(&str, String)], motion: Motion) {
    if reduced() {
        return;
    }
    let object = |pairs: &[(&str, JsValue)]| {
        let object = Object::new();
        for (name, value) in pairs {
            Reflect::set(&object, &(*name).into(), value).expect("a new object accepts any key");
        }
        object
    };
    let start: Vec<_> = from.iter().map(|(name, value)| (*name, value.into())).collect();
    let rest = |name| if name == "opacity" { "1" } else { "none" };
    let end: Vec<_> = from.iter().map(|&(name, _)| (name, rest(name).into())).collect();
    let options = object(&[
        ("duration", motion.duration_ms.into()),
        ("delay", motion.delay_ms.into()),
        ("easing", easing(motion.curve).into()),
        ("fill", "backwards".into()),
        ("composite", if motion.add { "add" } else { "replace" }.into()),
    ]);
    element.unchecked_ref::<Animated>().animate(&Array::of2(&object(&start), &object(&end)), &options);
}

/// `dx`, `dy`만큼 떨어진 곳에서 지금 자리로 옮겨 온다.
pub fn slide(element: &Element, dx: i32, dy: i32, curve: Curve) {
    if (dx, dy) != (0, 0) {
        let from = format!("translate({dx}px, {dy}px)");
        animate(element, &[("transform", from)], Motion { curve, add: true, ..Motion::default() });
    }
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
