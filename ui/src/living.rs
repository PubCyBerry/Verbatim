//! 글이 바뀔 때 낱말이 자연스럽게 나타나고 자리를 옮기게 한다.
//!
//! 중간 결과는 구간의 글 전체를 다시 보낸다. 그대로 바꿔 넣으면 글이 한꺼번에 튀어나오므로, 앞의 글과 비교해 바뀐 낱말만
//! 움직인다. 글이 확정되고 움직임이 끝나면 낱말로 나눈 것을 글 하나로 되돌려 요소의 수를 줄인다.

use std::time::Duration;

use leptos::{html::Span, prelude::*};
use verbatim_core::{
    spring::{GLIDE, SNAP},
    text::unspaced,
};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, Node, Text};

use crate::motion::{self, Motion, animate, fade_in, slide};

/// 새 낱말들이 모두 나타나기 시작할 때까지의 시간. 다음 중간 결과가 오기 전에 끝난다.
const FLOW_MS: usize = 360;

/// 확정된 글이 앞에서부터 모두 진해지기 시작할 때까지의 시간과, 낱말 하나에 쓰는 시간의 한계.
const INK_MS: usize = 260;
const INK_STEP_MS: usize = 14;

/// 낱말 하나가 앞 낱말보다 늦게 나타나는 시간의 범위.
const STEP_MS: (usize, usize) = (6, 60);

/// 확정된 글을 글 하나로 되돌릴 때까지 기다리는 시간.
const SETTLE: Duration = Duration::from_millis(1600);

/// 구간의 글 한 조각. `pending`이면 아직 확정되지 않은 글이다.
#[component]
pub fn LivingText(
    #[prop(into)] text: Signal<String>,
    #[prop(into)] pending: Signal<bool>,
    /// 방금 말한 글인지 여부. 아니면 처음 보여 줄 때 움직이지 않는다.
    fresh: bool,
) -> impl IntoView {
    let node = NodeRef::<Span>::new();
    let shown = StoredValue::new(None::<Vec<String>>);
    let settling = StoredValue::new(None::<TimeoutHandle>);
    Effect::new(move || {
        let (Some(node), text) = (node.get(), text.get()) else { return };
        let pending = pending.get();
        let new = tokens(&text);
        let part: &Element = node.unchecked_ref();
        match shown.get_value() {
            None if fresh => replace(part, &[], &new),
            None => part.set_text_content(Some(&text)),
            Some(old) if old == new => {}
            Some(old) => replace(part, &old, &new),
        }
        shown.set_value(Some(new));
        if let Some(timer) = settling.try_update_value(Option::take).flatten() {
            timer.clear();
        }
        if !pending {
            let step = (INK_MS / tokens(&text).len().max(1)).min(INK_STEP_MS);
            let _ = node.style(("--step", format!("{step}ms")));
            let settle = move || {
                if let Some(part) = node_of(node) {
                    part.set_text_content(Some(&text));
                }
            };
            settling.set_value(set_timeout_with_handle(settle, SETTLE).ok());
        }
    });
    on_cleanup(move || {
        if let Some(timer) = settling.try_update_value(Option::take).flatten() {
            timer.clear();
        }
    });
    view! { <span class="part" class:pending=pending node_ref=node /> }
}

/// 화면에 아직 붙어 있는 요소.
fn node_of(node: impl JsCast) -> Option<Element> {
    node.dyn_into::<Element>().ok().filter(|element| element.is_connected())
}

/// 낱말과 그 뒤의 공백. 이으면 원래 글이 된다. 띄어 쓰지 않는 언어는 글자마다 나눈다.
fn tokens(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut ended = true;
    for c in text.chars() {
        match tokens.last_mut().filter(|_| !ended || c.is_whitespace()) {
            Some(token) => token.push(c),
            None => tokens.push(c.to_string()),
        }
        ended = c.is_whitespace() || unspaced(c);
    }
    tokens
}

/// 새 글의 낱말마다, 그 자리에 남겨 둘 앞 글의 낱말. 없으면 새로 나타나는 낱말이다.
///
/// 순서를 지키면서 가장 많은 낱말을 남긴다. 확정될 때는 문장 부호가 붙거나 낱말이 길어지는 일이 많으므로, 앞부분이 같은
/// 낱말도 같은 낱말로 본다.
fn align(old: &[String], new: &[String]) -> Vec<Option<usize>> {
    let stem = |token: &str| token.trim_end_matches(|c: char| !c.is_alphanumeric()).to_owned();
    let (old, new): (Vec<_>, Vec<_>) = (old.iter().map(|t| stem(t)).collect(), new.iter().map(|t| stem(t)).collect());
    let score = |a: &str, b: &str| match () {
        () if a == b => 3,
        () if !a.is_empty() && !b.is_empty() && (a.starts_with(b) || b.starts_with(a)) => 2,
        () => 0,
    };
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let (rest_old, rest_new) = (&old[head..], &new[head..]);
    // best[i][j]는 rest_old[i..]와 rest_new[j..]에서 얻을 수 있는 가장 높은 점수.
    let mut best = vec![vec![0; rest_new.len() + 1]; rest_old.len() + 1];
    for i in (0..rest_old.len()).rev() {
        for j in (0..rest_new.len()).rev() {
            let matched = match score(&rest_old[i], &rest_new[j]) {
                0 => 0,
                score => score + best[i + 1][j + 1],
            };
            best[i][j] = matched.max(best[i + 1][j]).max(best[i][j + 1]);
        }
    }
    let mut kept: Vec<Option<usize>> = (0..head).map(Some).collect();
    let mut i = 0;
    for j in 0..rest_new.len() {
        while i < rest_old.len() && best[i][j] == best[i + 1][j] {
            i += 1;
        }
        let matched = i < rest_old.len() && best[i][j] > best[i][j + 1];
        kept.push(matched.then_some(head + i));
        i += usize::from(matched);
    }
    kept
}

/// 요소가 놓인 자리.
fn place(element: &Element) -> (i32, i32) {
    let element: &HtmlElement = element.unchecked_ref();
    (element.offset_left(), element.offset_top())
}

/// 낱말 하나를 `next` 앞에 넣는다. 공백은 낱말 밖에 두어야 줄이 바뀌는 자리가 글 하나로 되돌린 뒤와 같다.
fn insert(part: &Element, token: &str, index: usize, next: Option<&Node>) -> Element {
    let word = document().create_element("span").expect("a span can be created");
    word.set_class_name("word");
    word.set_text_content(Some(token.trim_end()));
    let _ = word.unchecked_ref::<HtmlElement>().style().set_property("--i", &index.to_string());
    let _ = part.insert_before(&word, next);
    if token.ends_with(char::is_whitespace) {
        let _ = part.insert_before(&document().create_text_node(" "), next);
    }
    word
}

/// 낱말과 그 뒤의 공백을 없앤다.
fn remove(word: &Element) {
    if let Some(space) = space_after(word) {
        space.unchecked_ref::<Text>().remove();
    }
    word.remove();
}

fn space_after(word: &Element) -> Option<Node> {
    word.next_sibling().filter(|node| node.node_type() == Node::TEXT_NODE)
}

fn words(part: &Element) -> Vec<Element> {
    let children = part.children();
    (0..children.length()).filter_map(|i| children.item(i)).collect()
}

fn replace(part: &Element, old: &[String], new: &[String]) {
    if words(part).len() != old.len() {
        // 글 하나로 되돌린 상태다. 움직이기 전에 낱말로 다시 나눈다.
        part.set_text_content(None);
        for (i, token) in old.iter().enumerate() {
            insert(part, token, i, None);
        }
    }
    let kept = align(old, new);
    let existing = words(part);
    let caret = part.closest("p").ok().flatten().and_then(|p| p.query_selector(".caret").ok().flatten());
    let first_change = kept.iter().enumerate().take_while(|(i, k)| **k == Some(*i)).count();
    let movable: Vec<&Element> = kept[first_change..].iter().flatten().map(|&i| &existing[i]).chain(&caret).collect();
    let before: Vec<_> = movable.iter().map(|element| place(element)).collect();

    for (i, word) in existing.iter().enumerate() {
        if !kept.contains(&Some(i)) {
            remove(word);
        }
    }
    let last_kept = kept.iter().rposition(Option::is_some);
    let added_at_end = new.len() - last_kept.map_or(0, |i| i + 1);
    let step = (FLOW_MS / added_at_end.max(1)).clamp(STEP_MS.0, STEP_MS.1);
    let mut entered = 0;
    // 앞의 낱말과 지금 낱말 사이에서 없어진 낱말의 수. 그만큼은 고친 낱말로 본다.
    let (mut previous, mut replaced) = (None::<usize>, 0);
    for (i, token) in new.iter().enumerate() {
        let next_kept = kept[i..].iter().flatten().next();
        if i == 0 || kept[i - 1].is_some() {
            replaced = next_kept.copied().unwrap_or(old.len()) - previous.map_or(0, |p| p + 1);
        }
        if let Some(index) = kept[i] {
            rewrite(part, &existing[index], &old[index], token, i);
            previous = Some(index);
            continue;
        }
        let next = next_kept.map(|&index| existing[index].unchecked_ref());
        let word = insert(part, token, i, next);
        if replaced > 0 || next.is_some() {
            sharpen(&word);
            replaced = replaced.saturating_sub(1);
        } else {
            enter(&word, Duration::from_millis((entered * step) as u64));
            entered += 1;
        }
    }

    for (element, (left, top)) in movable.into_iter().zip(before) {
        let (new_left, new_top) = place(element);
        if top == new_top {
            slide(element, left - new_left, 0, SNAP);
        } else {
            // 다른 줄로 넘어가면 가로질러 옮기지 않고 새 자리에서 나타난다.
            enter(element, Duration::ZERO);
        }
    }
}

/// 남겨 둔 낱말의 글과 그 뒤의 공백을 새 글에 맞춘다. 길어졌으면 늘어난 글자만 나타나게 한다.
fn rewrite(part: &Element, word: &Element, old: &str, new: &str, index: usize) {
    let (old, text) = (old.trim_end(), new.trim_end());
    if let Some(grown) = text.strip_prefix(old).filter(|grown| !grown.is_empty()) {
        enter(&insert(word, grown, index, None), Duration::ZERO);
    } else if old != text {
        word.set_text_content(Some(text));
    }
    let space = space_after(word);
    if space.is_none() && new.ends_with(char::is_whitespace) {
        let _ = part.insert_before(&document().create_text_node(" "), word.next_sibling().as_ref());
    }
}

/// 살짝 아래에서 커지며 올라와 자리를 잡는다.
fn enter(element: &Element, delay: Duration) {
    fade_in(element, delay);
    animate(element, "transform", "translateY(0.4em) scale(0.84)", "none", Motion::spring(SNAP).after(delay));
}

/// 고친 낱말. 읽던 자리에서 눈을 옮기지 않도록 거의 제자리에서 나타난다.
fn sharpen(element: &Element) {
    fade_in(element, Duration::ZERO);
    animate(element, "transform", "scale(0.92)", "none", Motion::spring(SNAP));
}

/// 글이 길어져 위로 밀려 올라간 만큼 아래에서 미끄러져 올라오게 한다. `node`는 글 전체, `scroller`는 그 글을 스크롤하는 요소.
pub fn follow_growth(node: &HtmlElement, scroller: &HtmlElement) {
    let hidden = |scroller: &HtmlElement| (scroller.scroll_height() - scroller.client_height()).max(0);
    let before = StoredValue::new(hidden(scroller));
    let (text, resized) = (node.clone(), scroller.clone());
    // 글이 아니라 글을 보여 주는 자리가 줄어든 만큼은 글이 길어진 것으로 보지 않는다.
    motion::watch_size(scroller, move || before.set_value(hidden(&resized)));
    let scroller = scroller.clone();
    motion::watch_size(node, move || {
        let now = hidden(&scroller);
        let grown = now - before.get_value();
        before.set_value(now);
        // 지난 글을 읽고 있으면 움직이지 않는다.
        if grown > 0 && scroller.scroll_top().abs() <= 1 {
            slide(&text, 0, grown, GLIDE);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 새 글의 낱말 가운데 새로 나타나는 것은 대괄호로 묶어 적는다.
    fn shown(old: &str, new: &str) -> String {
        let (old, new) = (tokens(old), tokens(new));
        let word = |(token, kept): (&String, Option<usize>)| match kept {
            Some(_) => token.trim_end().to_owned(),
            None => format!("[{}]", token.trim_end()),
        };
        new.iter().zip(align(&old, &new)).map(word).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn words_added_at_the_end_leave_the_rest_alone() {
        assert_eq!(shown("다음 주", "다음 주 발표 자료는"), "다음 주 [발표] [자료는]");
        assert_eq!(shown("", "다음 주"), "[다음] [주]");
    }

    #[test]
    fn a_word_that_got_longer_or_punctuated_stays() {
        assert_eq!(shown("자료는 보낼", "자료는 보낼게요. 그럼"), "자료는 보낼게요. [그럼]");
        assert_eq!(shown("만들고 금요일 오전에", "만들고, 금요일 오전에 같이"), "만들고, 금요일 오전에 [같이]");
        assert_eq!(shown("네, 네", "네. 네,"), "네. 네,");
    }

    #[test]
    fn only_the_corrected_word_changes() {
        assert_eq!(shown("다음 주 발표는 세 시", "다음 주 발표를 세 시"), "다음 주 [발표를] 세 시");
        assert_eq!(shown("하나 둘 셋", "하나 셋"), "하나 셋");
        assert_eq!(shown("오전에 같이 보면", "오전에 다 같이 한번 보면"), "오전에 [다] 같이 [한번] 보면");
        assert_eq!(shown("하나 둘", "셋 넷"), "[셋] [넷]");
    }

    #[test]
    fn repeated_words_are_not_counted_twice() {
        assert_eq!(shown("네 네", "네"), "네");
        assert_eq!(shown("네", "네 네"), "네 [네]");
    }

    #[test]
    fn tokens_join_back_into_the_text() {
        for text in ["안녕하세요.  반갑습니다", "今日は晴れ OK です。", ""] {
            assert_eq!(tokens(text).concat(), text);
        }
        assert_eq!(tokens("今日は OK です"), ["今", "日", "は ", "OK ", "で", "す"]);
    }
}
