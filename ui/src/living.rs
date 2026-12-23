//! 받아쓴 글 한 조각. 글이 바뀌면 바뀐 낱말만 움직인다.
//!
//! 중간 결과는 구간의 글 전체를 다시 보낸다. 그대로 바꿔 넣으면 글이 한꺼번에 튀어나오므로 앞의 글과 비교한다. 움직이는
//! 동안에만 낱말로 나누고, 움직임이 끝나면 글 하나로 되돌려 요소의 수를 줄인다.

use std::{cell::RefCell, collections::HashMap, time::Duration};

use leptos::{html::Span, prelude::*};
use verbatim_core::words::{Token, concat, is_item, lines};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use crate::shuffle::{Change, replace};

/// 확정된 글이 앞에서부터 모두 진해지기 시작할 때까지의 시간과, 낱말 하나에 쓰는 시간의 한계.
const INK_MS: usize = 260;
const INK_STEP_MS: usize = 14;

/// 움직인 글을 글 하나로 되돌릴 때까지 기다리는 시간.
pub const SETTLE: Duration = Duration::from_millis(1600);

thread_local! {
    /// 조각마다 마지막으로 보여 준 글. 문단이 다시 나뉘어 조각의 요소를 새로 만들어도 앞의 글에서 이어 움직인다.
    static SHOWN: RefCell<HashMap<String, Vec<Token>>> = RefCell::default();
}

/// 다른 글을 열 때 부른다. 조각의 이름은 글마다 처음부터 다시 센다.
pub fn forget() {
    SHOWN.take();
}

/// 조각이 마지막으로 보여 준 글.
pub fn shown(part: &Element) -> Option<Vec<Token>> {
    let name = part.get_attribute("data-part")?;
    SHOWN.with_borrow(|shown| shown.get(&name).cloned())
}

/// 구간의 글 한 조각. `pending`이면 아직 확정되지 않은 글이다.
#[component]
pub fn LivingText(
    /// 조각의 이름.
    name: String,
    #[prop(into)] text: Signal<Vec<Token>>,
    #[prop(into)] pending: Signal<bool>,
    /// 글 다듬기가 뺀 낱말. 다듬지 않았으면 `None`.
    #[prop(into)]
    removed: Signal<Option<Vec<String>>>,
    /// 방금 말한 글인지 여부. 아니면 처음 보여 줄 때 움직이지 않는다.
    fresh: bool,
) -> impl IntoView {
    let node = NodeRef::<Span>::new();
    // 요소를 만든 뒤 한 번이라도 글을 썼는지 여부. 빈 요소에도 Leptos가 넣은 자식이 있어 요소만 보고는 알 수 없다.
    let written = StoredValue::new(false);
    let settling = StoredValue::new(None::<TimeoutHandle>);
    let stop = move || {
        if let Some(timer) = settling.try_update_value(Option::take).flatten() {
            timer.clear();
        }
    };
    let key = name.clone();
    Effect::new(move |was_pending: Option<bool>| {
        let (Some(part), new, pending) = (node.get(), text.get(), pending.get()) else { return false };
        let part: &Element = part.unchecked_ref();
        let old = SHOWN.with_borrow_mut(|shown| shown.insert(key.clone(), new.clone()));
        match old.or_else(|| fresh.then(Vec::new)) {
            Some(old) if old != new => {
                replace(Change { part: part.clone(), old, new: new.clone(), removed: removed.get_untracked() });
            }
            _ if !written.get_value() => write_plain(part, &new),
            _ => {}
        }
        written.set_value(true);
        stop();
        if !pending && was_pending == Some(true) {
            let step = (INK_MS / new.len().max(1)).min(INK_STEP_MS);
            let _ = HtmlElement::style(part.unchecked_ref()).set_property("--step", &format!("{step}ms"));
        }
        if !pending {
            let part = part.clone();
            settling.set_value(set_timeout_with_handle(move || write_plain(&part, &new), SETTLE).ok());
        }
        pending
    });
    on_cleanup(stop);
    view! { <span class="part" data-part=name class:pending=pending node_ref=node /> }
}

fn create(tag: &str, class: &str, text: &str) -> Element {
    let element = document().create_element(tag).expect("the tag is a valid name");
    element.set_class_name(class);
    element.set_text_content(Some(text));
    element
}

fn append_text(to: &Element, text: &str) {
    if !text.is_empty() {
        let _ = to.append_child(&document().create_text_node(text));
    }
}

/// 줄마다 `write`로 채운다. 목록의 항목은 둘째 줄부터 안으로 들여 쓰도록 따로 묶는다.
fn write_lines(part: &Element, tokens: &[Token], mut write: impl FnMut(&Element, &[Token], bool)) {
    part.set_text_content(None);
    for line in lines(tokens) {
        if is_item(line) {
            let item = create("span", "item", "");
            write(&item, line, true);
            let _ = part.append_child(&item);
        } else {
            write(part, line, false);
        }
    }
}

/// 움직이지 않는 글. 요소를 가장 적게 쓴다.
pub fn write_plain(part: &Element, tokens: &[Token]) {
    let _ = part.remove_attribute("data-split");
    write_lines(part, tokens, |to, line, item| {
        let (mark, rest) = line.split_at(usize::from(item));
        for mark in mark {
            let _ = to.append_child(&create("span", "mark", mark.word()));
            append_text(to, mark.space());
        }
        for same in rest.chunk_by(|a, b| a.struck == b.struck) {
            let text = concat(same);
            let word = if same[0].struck { text.trim_end() } else { "" };
            if !word.is_empty() {
                let _ = to.append_child(&create("s", "", word));
            }
            append_text(to, &text[word.len()..]);
        }
    });
}

/// 낱말마다 `words`의 요소를 둔 글. 공백은 낱말 밖에 두어야 줄이 바뀌는 자리가 [`write_plain`]과 같다.
pub fn write_words(part: &Element, tokens: &[Token], words: &[Element]) {
    let _ = part.set_attribute("data-split", "");
    let mut words = words.iter();
    write_lines(part, tokens, |to, line, item| {
        for (i, (token, word)) in line.iter().zip(&mut words).enumerate() {
            let _ = word.class_list().toggle_with_force("mark", item && i == 0);
            let _ = to.append_child(word);
            append_text(to, token.space());
        }
    });
}

/// 낱말의 요소. `index`는 글이 확정될 때 진해지는 차례.
pub fn word(token: &Token, index: usize) -> Element {
    let word = create("span", if token.struck { "word cut" } else { "word" }, token.word());
    let _ = HtmlElement::style(word.unchecked_ref()).set_property("--i", &index.to_string());
    word
}

/// 글 하나인 조각을 낱말로 나눈다.
pub fn split(part: &Element, tokens: &[Token]) {
    if !part.has_attribute("data-split") {
        let words: Vec<_> = tokens.iter().enumerate().map(|(i, token)| word(token, i)).collect();
        write_words(part, tokens, &words);
    }
}

/// 조각에 있는 낱말의 요소. 낱말이 길어져 그 안에 넣은 요소는 뺀다.
pub fn words(part: &Element) -> Vec<Element> {
    all(part, ":scope > .word, :scope > .item > .word")
}

pub fn all(root: &Element, selector: &str) -> Vec<Element> {
    let found = root.query_selector_all(selector).ok();
    let nodes = found.iter().flat_map(|found| (0..found.length()).filter_map(|i| found.item(i)));
    nodes.filter_map(|node| node.dyn_into().ok()).collect()
}
