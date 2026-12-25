//! 지금 화면을 보여 주고, 화면이 바뀌면 떠나는 화면과 오는 화면을 같은 방향으로 함께 움직인다.
//!
//! 떠나는 화면은 이미 정리되어 더 바뀌지 않는다. 그 요소를 잠시 그림으로만 다시 넣어 움직인 뒤 없앤다.

use leptos::{html::Main, prelude::*};
use verbatim_core::spring::{FADE_IN, FADE_OUT, GLIDE};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use crate::{
    motion::{Motion, animate, haunt, when_done},
    nav::{Nav, Page, Turn, nav},
    pages::{
        dictation::{DictationPage, RecordPage},
        dictionary::DictionaryPage,
        history::HistoryPage,
        home::HomePage,
        models::ModelsPage,
        settings::{GesturesPage, SettingsPage, TuningPage},
    },
};

/// 화면이 옆이나 위아래로 옮겨 오는 거리(CSS px). 방향을 알 수 있을 만큼만 움직인다.
const SHIFT: i32 = 32;

#[component]
pub fn Stage() -> impl IntoView {
    let nav = nav();
    let main = NodeRef::<Main>::new();
    let page = Memo::new(move |_| nav.page());
    let content = move || {
        let page = page.get();
        // 화면을 바꾸기 전에 지금 화면을 잡아 두고, 바꾼 뒤 그리기 전에 움직이기 시작한다.
        if let Some(main) = main.get_untracked()
            && let Some(leaving) = Leaving::of(&main)
        {
            queue_microtask(move || turn(nav, &main, leaving));
        }
        match page {
            Page::Home => view! { <HomePage /> }.into_any(),
            Page::History => view! { <HistoryPage /> }.into_any(),
            Page::Dictionary => view! { <DictionaryPage /> }.into_any(),
            Page::Settings => view! { <SettingsPage /> }.into_any(),
            Page::Models => view! { <ModelsPage /> }.into_any(),
            Page::Gestures => view! { <GesturesPage /> }.into_any(),
            Page::Tuning => view! { <TuningPage /> }.into_any(),
            Page::Dictation => view! { <DictationPage /> }.into_any(),
            Page::Record => view! { <RecordPage /> }.into_any(),
        }
    };
    view! { <main node_ref=main>{content}</main> }
}

/// 떠나는 화면.
struct Leaving {
    page: HtmlElement,
    /// 화면과 그 안의 글을 스크롤한 위치. 요소를 화면에서 빼면 없어진다.
    scroll: i32,
    flow: Option<(Element, i32)>,
    /// 움직이는 도중에 떠나면 그때의 모양에서 이어 간다.
    opacity: String,
    transform: String,
}

impl Leaving {
    fn of(main: &Element) -> Option<Self> {
        let page: HtmlElement = main.query_selector(".page:not(.gone)").ok()??.dyn_into().ok()?;
        let style = window().get_computed_style(&page).ok()??;
        let value = |name| style.get_property_value(name).unwrap_or_default();
        let flow = page.query_selector(".flow").ok().flatten().map(|flow| (flow.clone(), flow.scroll_top()));
        Some(Self { scroll: page.scroll_top(), flow, opacity: value("opacity"), transform: value("transform"), page })
    }

    fn put_back(&self, main: &Element) {
        haunt(main, &self.page);
        // 열린 창은 화면에서 빠질 때 닫혔다. 그대로 두면 화면 안에 끼어든다.
        while let Some(dialog) = self.page.query_selector("dialog").ok().flatten() {
            dialog.remove();
        }
        self.page.set_scroll_top(self.scroll);
        if let Some((flow, scroll)) = &self.flow {
            flow.set_scroll_top(*scroll);
        }
    }
}

fn find(root: &Element, selector: &str) -> Option<Element> {
    root.query_selector(selector).ok().flatten()
}

/// 찾아간 줄의 위에 남기는 폭(px). 줄이 속한 묶음의 제목이 함께 보인다.
const ABOVE: i32 = 72;

/// 이 기록의 줄에 적힌 글과 그 글의 위치. 화면에 보이지 않으면 `None`.
fn row(page: &Element, record: u64) -> Option<(Element, f64)> {
    let row = find(page, &format!("[data-record=\"{record}\"]"))?;
    let place = row.get_bounding_client_rect();
    let height = window().inner_height().ok()?.as_f64()?;
    (place.top() > 0.0 && place.bottom() < height).then(|| (row, place.top()))
}

fn turn(nav: Nav, main: &Element, leaving: Leaving) {
    let Some(page) = find(main, ".page:not(.gone)") else { return };
    // 화면을 빠르게 바꾸면 앞서 떠나던 화면이 남아 있다.
    while let Some(old) = find(main, ".page.gone") {
        old.remove();
    }
    nav.remember(leaving.scroll);
    page.set_scroll_top(nav.scroll());
    if let Some(row) = nav.sought().and_then(|id| find(&page, &format!("#{id}"))) {
        let away = row.get_bounding_client_rect().top() - page.get_bounding_client_rect().top();
        page.set_scroll_top(away as i32 - ABOVE);
    }
    leaving.put_back(main);
    let turn = nav.turn();
    let _ = leaving.page.class_list().toggle_with_force("over", !turn.covers());

    let old: &Element = &leaving.page;
    let still = if leaving.transform == "none" { "translate(0)" } else { &leaving.transform };
    let glide = Motion::spring(GLIDE);
    let come = |from: &str| {
        animate(&page, "transform", from, "none", glide);
    };
    let go = |to: &str| {
        animate(old, "transform", still, to, glide.held());
    };
    let (x, y) = (|px: i32| format!("translateX({px}px)"), |px: i32| format!("translateY({px}px)"));

    match turn {
        Turn::Side(true) | Turn::Deeper => {
            come(&x(SHIFT));
            go(&x(-SHIFT / 2));
        }
        Turn::Side(false) | Turn::Shallower => {
            come(&x(-SHIFT / 2));
            go(&x(SHIFT));
        }
        Turn::Rise => come(&y(SHIFT * 2)),
        Turn::Sink => go(&y(SHIFT * 2)),
        Turn::Drop => go("translateY(16px) scale(0.92)"),
        Turn::Unfold(record) | Turn::Fold(record) => {
            let (list, opened) = if turn.covers() { (old, &page) } else { (&page, old) };
            let paper = find(opened, ".paper");
            if let (Some((row, from)), Some(paper)) = (row(list, record), paper) {
                // 줄의 글과 펼친 글의 첫 줄을 겹쳐 두고 함께 옮긴다.
                let away = from - find(&paper, ".flow").map_or(0.0, |flow| flow.get_bounding_client_rect().top());
                let (at_row, at_page) = (format!("translateY({away:.0}px)"), format!("translateY({:.0}px)", -away));
                if turn.covers() {
                    animate(&paper, "transform", &at_row, "none", glide);
                    animate(&row, "transform", "none", &at_page, glide.held());
                } else {
                    animate(&paper, "transform", "none", &at_row, glide.held());
                    animate(&row, "transform", &at_page, "none", glide);
                }
            } else if turn.covers() {
                come(&x(SHIFT));
            } else {
                go(&x(SHIFT));
            }
        }
    }
    // 떠나는 화면과 함께 바뀌어야 그 사이에 바탕만 보이는 때가 없다.
    animate(&page, "opacity", "0", "1", Motion::fade(FADE_IN));
    let fading = animate(old, "opacity", &leaving.opacity, "0", Motion::fade(FADE_OUT).held());
    when_done(fading.as_ref(), move || leaving.page.remove());
}
