//! 목록의 줄이 생기고 없어질 때 나머지 줄이 새 자리로 미끄러져 가게 한다.

use js_sys::{Array, Map};
use leptos::prelude::*;
use verbatim_core::spring::{FADE_OUT, GLIDE};
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{Element, HtmlElement, MutationObserver, MutationObserverInit, MutationRecord};

use crate::motion::{self, Motion, animate, fade_in, haunt, slide, when_done};

/// `list`의 자식 요소가 생기거나 없어질 때마다 움직인다. 화면을 벗어난 줄은 움직이지 않는다.
///
/// 줄을 다시 그리는 순서를 알 필요가 없도록, 요소가 바뀐 뒤 화면에 그리기 전에 알려 주는 MutationObserver를 쓴다.
pub fn watch_rows(list: &HtmlElement) {
    // 줄(요소)마다 마지막으로 본 자리.
    let places = Map::new();
    note(list, &places);
    let handler = {
        let (list, places) = (list.clone(), places.clone());
        Closure::<dyn Fn(Array)>::new(move |records: Array| {
            let removed = records.iter().flat_map(|record| {
                let nodes = record.unchecked_into::<MutationRecord>().removed_nodes();
                (0..nodes.length()).filter_map(move |i| nodes.item(i))
            });
            let removed: Vec<HtmlElement> = removed
                .filter_map(|node| node.dyn_into().ok())
                .filter(|row: &HtmlElement| !row.is_connected() && places.has(row))
                .collect();
            rearrange(&list, &places, removed);
        })
    };
    let Ok(observer) = MutationObserver::new(handler.as_ref().unchecked_ref()) else { return };
    let options = MutationObserverInit::new();
    options.set_child_list(true);
    let _ = observer.observe_with_options(list, &options);
    let keep = StoredValue::new_local((observer, handler));
    on_cleanup(move || keep.with_value(|(observer, _)| observer.disconnect()));
    // 화면의 폭이 바뀌면 줄의 높이도 바뀐다.
    let resized = list.clone();
    motion::watch_size(list, move || note(&resized, &places));
}

fn rows(list: &HtmlElement) -> impl Iterator<Item = HtmlElement> {
    let children = list.children();
    let rows = (0..children.length()).filter_map(move |i| children.item(i)?.dyn_into::<HtmlElement>().ok());
    rows.filter(|row| !is_gone(row))
}

/// 없어지는 모습을 보여 주려고 다시 넣은 줄인지 여부.
fn is_gone(row: &Element) -> bool {
    row.class_list().contains("gone")
}

fn note(list: &HtmlElement, places: &Map) {
    places.clear();
    for row in rows(list) {
        places.set(&row, &row.offset_top().into());
    }
}

fn rearrange(list: &HtmlElement, places: &Map, removed: Vec<HtmlElement>) {
    let place = |row: &HtmlElement| places.get(row).as_f64().map(|top| top as i32);
    let above = list.get_bounding_client_rect().top() as i32;
    let screen = window().inner_height().ok().and_then(|height| height.as_f64()).unwrap_or_default() as i32;
    let seen = |top: i32, height: i32| above + top < screen && above + top + height > 0;

    let mut changed = false;
    for row in rows(list) {
        let (top, height) = (row.offset_top(), row.offset_height());
        match place(&row) {
            Some(before) if before == top => {}
            Some(before) => {
                changed = true;
                if seen(top, height) || seen(before, height) {
                    slide(&row, 0, before - top, GLIDE);
                }
            }
            None => {
                changed = true;
                if seen(top, height) {
                    fade_in(&row, FADE_OUT / 2);
                    animate(&row, "transform", "scale(0.96)", "none", Motion::spring(GLIDE));
                }
            }
        }
    }
    let gone: Vec<_> = removed.into_iter().filter_map(|row| Some((place(&row)?, row))).collect();
    if !changed && gone.is_empty() {
        return;
    }
    note(list, places);
    for (top, row) in gone {
        let _ = row.style().set_property("top", &format!("{top}px"));
        haunt(list, &row);
        if !seen(top, row.offset_height()) {
            row.remove();
            continue;
        }
        animate(&row, "transform", "none", "scale(0.96)", Motion::spring(GLIDE).held());
        let fading = animate(&row, "opacity", "1", "0", Motion::fade(FADE_OUT).held());
        when_done(fading.as_ref(), move || row.remove());
    }
}
