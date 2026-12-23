//! 글이 바뀔 때의 움직임. 새 낱말이 나타나고, 빠지는 낱말이 접히고, 남은 낱말과 문단이 새 자리로 옮겨 간다.
//!
//! 글은 먼저 새 글로 바꿔 놓고, 있던 자리에서 옮겨 오는 것처럼 보이게 한다. 화면 가까이에 있는 낱말만 움직이므로 글이 길어도
//! 움직이는 요소는 늘지 않는다.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    time::Duration,
};

use leptos::prelude::*;
use verbatim_core::{
    spring::{FADE_OUT, GLIDE, SNAP, Spring},
    words::{Exit, Token, align, concat, exits, is_item, lines},
};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, Node};

use crate::{
    living::{SETTLE, all, shown, split, word, words, write_plain, write_words},
    motion::{self, Motion, animate, fade_in, when_done},
};

/// 새 낱말들이 모두 나타나기 시작할 때까지의 시간. 다음 중간 결과가 오기 전에 끝난다.
const FLOW_MS: usize = 360;

/// 낱말 하나가 앞 낱말보다 늦게 나타나는 시간의 범위.
const STEP_MS: (usize, usize) = (6, 60);

/// 빠지는 말에 줄을 긋는 시간. 다 그은 뒤에 접히므로 구간 하나는 이 시간과 `SNAP`의 시간을 더한 만큼 움직인다.
const STRIKE: Duration = Duration::from_millis(150);

/// 화면에서 이만큼 벗어난 글까지 움직인다. 움직이면서 화면에 들어올 수 있다(CSS px).
const MARGIN: f64 = 160.0;

/// 이보다 낮은 문단은 한 줄이다(CSS px).
const SHORT: i32 = 60;

/// 글 한 줄의 높이(CSS px). style.css의 `.para > p`와 같다.
const LINE: i32 = 32;

/// 같은 줄에서도 이보다 멀리 가는 낱말은 미끄러지지 않는다(CSS px).
const FAR: i32 = 120;

/// 글 조각 하나가 바뀐 것.
pub struct Change {
    pub part: Element,
    pub old: Vec<Token>,
    pub new: Vec<Token>,
    /// 글 다듬기가 뺀 낱말. 다듬지 않았으면 `None`.
    pub removed: Option<Vec<String>>,
}

thread_local! {
    /// 다음 프레임에 함께 보여 줄 것.
    static CHANGES: RefCell<Vec<Change>> = const { RefCell::new(Vec::new()) };
    /// 이 프레임에 글을 바꾸면서 문단도 함께 멈춰 있어야 하는 시간.
    static HOLD: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    /// 이 프레임에 글을 바꾸면서, 보던 글이 그대로 보이도록 스크롤한 거리.
    static SCROLLED: Cell<i32> = const { Cell::new(0) };
    /// 글을 움직인 횟수. 뒤에 다시 움직인 조각은 앞의 타이머가 되돌리지 않는다.
    static TURN: Cell<u32> = const { Cell::new(0) };
}

/// 조각의 글을 바꾼다. 받아쓰기가 끝나면 여러 구간이 잇달아 바뀌므로, 한 프레임 안에 바뀐 것은 모아서 한 번에 움직인다.
pub fn replace(change: Change) {
    // 화면을 끄면 프레임이 오지 않는다.
    if document().hidden() || motion::reduced() {
        return write_plain(&change.part, &change.new);
    }
    CHANGES.with_borrow_mut(|changes| {
        let idle = changes.is_empty();
        match changes.iter_mut().find(|waiting| waiting.part == change.part) {
            Some(waiting) => *waiting = Change { old: std::mem::take(&mut waiting.old), ..change },
            // 글은 같고 줄만 달라졌으면 낱말이 움직일 까닭이 없다.
            None if concat(&change.old) == concat(&change.new) => write_plain(&change.part, &change.new),
            None => changes.push(change),
        }
        if idle && !changes.is_empty() {
            request_animation_frame(|| show(CHANGES.take()));
        }
    });
}

fn screen_height() -> f64 {
    window().inner_height().ok().and_then(|height| height.as_f64()).unwrap_or_default()
}

fn is_near(element: &Element) -> bool {
    let place = element.get_bounding_client_rect();
    place.bottom() >= -MARGIN && place.top() <= screen_height() + MARGIN
}

/// 화면 가까이에 글이 있는 구간의 번호.
pub fn near_segments() -> HashSet<i32> {
    let Some(text) = document().query_selector(".page:not(.gone) .prose").ok().flatten() else { return HashSet::new() };
    let near = all(&text, "[data-part]").into_iter().filter(is_near);
    near.filter_map(|part| part.get_attribute("data-part")?.split_once('-')?.0.parse().ok()).collect()
}

fn html(element: &Element) -> &HtmlElement {
    element.unchecked_ref()
}

/// 요소가 놓인 자리. 움직이는 중이어도 움직임을 뺀 자리다.
fn place(element: &Element) -> (i32, i32) {
    (html(element).offset_left(), html(element).offset_top())
}

/// 바뀐 것이 있는 문단. 화면 가까이에 있는 조각만 본다.
struct Near {
    paragraph: Element,
    /// 처음 바뀐 조각과 그 뒤의 조각. 뒤의 조각은 바뀌지 않았어도 밀려난다.
    parts: Vec<Element>,
    changes: Vec<Change>,
}

/// 문단마다 화면 가까이에서 바뀐 것과, 멀리서 바뀐 것.
fn sort(changes: Vec<Change>) -> (Vec<Near>, Vec<Change>) {
    let mut paragraphs: Vec<(Element, Vec<Change>)> = Vec::new();
    for change in changes {
        let Some(paragraph) = change.part.closest("p").ok().flatten() else { continue };
        match paragraphs.last_mut().filter(|(last, _)| *last == paragraph) {
            Some((_, changes)) => changes.push(change),
            None => paragraphs.push((paragraph, vec![change])),
        }
    }
    let (mut near, mut far) = (Vec::new(), Vec::new());
    for (paragraph, changes) in paragraphs {
        if !is_near(&paragraph) {
            far.extend(changes);
            continue;
        }
        let parts = all(&paragraph, ".part").into_iter();
        let parts = parts.skip_while(|part| changes.iter().all(|change| change.part != *part));
        let parts: Vec<_> = parts.filter(is_near).collect();
        let (changes, away): (Vec<_>, Vec<_>) = changes.into_iter().partition(|change| parts.contains(&change.part));
        far.extend(away);
        near.push(Near { paragraph, parts, changes });
    }
    (near, far)
}

fn show(changes: Vec<Change>) {
    let changes: Vec<_> = changes.into_iter().filter(|change| change.part.is_connected()).collect();
    let Some(scroller) = changes.first().and_then(|change| change.part.closest(".flow").ok().flatten()) else { return };
    // 자리를 모두 읽은 뒤에 고친다. 번갈아 하면 고칠 때마다 글 전체를 다시 배치한다.
    let (near, far) = sort(changes);
    for Near { parts, changes, .. } in &near {
        for part in parts {
            let old = changes.iter().find(|change| change.part == *part).map(|change| change.old.clone());
            if let Some(old) = old.or_else(|| shown(part)) {
                split(part, &old);
            }
        }
    }
    let before: Vec<_> = near.into_iter().map(Before::read).collect();
    let anchor = Anchor::of(html(&scroller), &before);
    // 줄을 긋는 동안에는 모두 제자리에 멈춰 있다가, 다 그으면 한꺼번에 움직인다.
    let striking = before.iter().flat_map(|before| &before.leaving).any(|leaving| leaving.exit == Exit::Struck);
    let beat = if striking { STRIKE } else { Duration::ZERO };

    let turn = TURN.replace(TURN.get().wrapping_add(1)).to_string();
    for Change { part, new, .. } in far {
        write_plain(&part, &new);
    }
    for before in &before {
        for part in &before.parts {
            let _ = part.set_attribute("data-turn", &turn);
        }
        before.plans.iter().for_each(|plan| write(plan, beat));
    }
    let scrolled = anchor.map_or(0, Anchor::restore);

    HOLD.set(beat);
    SCROLLED.set(scrolled);
    // follow_text는 이 프레임의 콜백이 모두 끝난 뒤에 불린다.
    request_animation_frame(|| {
        HOLD.set(Duration::ZERO);
        SCROLLED.set(0);
    });
    let parts: Vec<_> = before.iter().flat_map(|before| before.parts.clone()).collect();
    let height = screen_height() as i32;
    let moves: Vec<_> = before.into_iter().map(|before| before.measure(scrolled, height)).collect();
    moves.into_iter().for_each(|moves| moves.play(beat));
    set_timeout(move || settle(&parts, &turn), SETTLE);
}

/// 글이 바뀌어도 화면의 같은 높이에 있어야 하는 것.
struct Anchor {
    scroller: HtmlElement,
    element: Element,
    top: f64,
}

impl Anchor {
    /// 화면의 맨 위에 보이는 남는 낱말로 정한다. 맨 끝을 보고 있으면 끝에 머물러야 하므로 정하지 않는다.
    fn of(scroller: &HtmlElement, before: &[Before]) -> Option<Self> {
        if ["follow-end", "at-end"].iter().all(|class| scroller.class_list().contains(class)) {
            return None;
        }
        let edges = scroller.get_bounding_client_rect();
        let visible = |element: Element| {
            let top = element.get_bounding_client_rect().top();
            (edges.top()..edges.bottom()).contains(&top).then_some((element, top))
        };
        let word = before.iter().flat_map(Before::staying).find_map(visible);
        let (element, top) = word.or_else(|| all(scroller, ".para").into_iter().find_map(visible))?;
        // 브라우저도 보던 글을 붙잡으므로 그대로 두면 두 번 스크롤한다.
        let _ = scroller.style().set_property("overflow-anchor", "none");
        Some(Self { scroller: scroller.clone(), element, top })
    }

    /// 옮겨 간 만큼 스크롤하고 그 거리를 돌려준다.
    fn restore(self) -> i32 {
        let Self { scroller, element, top } = self;
        let moved = element.get_bounding_client_rect().top() - top;
        let from = scroller.scroll_top();
        scroller.set_scroll_top(from + moved.round() as i32);
        let scrolled = scroller.scroll_top() - from;
        request_animation_frame(move || drop(scroller.style().remove_property("overflow-anchor")));
        scrolled
    }
}

struct Plan {
    change: Change,
    /// 새 글의 낱말마다, 남겨 둘 앞 글의 낱말.
    kept: Vec<Option<usize>>,
    exits: Vec<Option<Exit>>,
}

/// 없어지는 낱말.
struct Leaving {
    exit: Exit,
    text: String,
    place: (i32, i32),
    color: String,
}

/// 글을 바꾸기 전의 문단.
struct Before {
    paragraph: Element,
    /// 글 전체에서 문단이 있던 높이.
    top: i32,
    parts: Vec<Element>,
    plans: Vec<Plan>,
    movable: Vec<(Element, (i32, i32))>,
    leaving: Vec<Leaving>,
}

impl Before {
    fn read(Near { paragraph, parts, changes }: Near) -> Self {
        let plan = |change: Change| {
            let kept = align(&change.old, &change.new);
            let exits = exits(&change.old, &change.new, &kept, change.removed.as_deref());
            Plan { change, kept, exits }
        };
        let plans: Vec<_> = changes.into_iter().map(plan).collect();
        let caret = paragraph.query_selector(".caret").ok().flatten();
        let placed = |element: Element| {
            let at = place(&element);
            (element, at)
        };
        let movable = parts.iter().flat_map(words).chain(caret).map(placed).collect();
        let mut leaving = Vec::new();
        for Plan { change, exits, .. } in &plans {
            for ((word, token), exit) in words(&change.part).iter().zip(&change.old).zip(exits) {
                if let Some(exit) = *exit {
                    let text = token.word().to_owned();
                    leaving.push(Leaving { exit, text, place: place(word), color: color_of(word) });
                }
            }
        }
        Self { top: html(&paragraph).offset_top(), paragraph, parts, plans, movable, leaving }
    }

    /// 새 글에도 남는 낱말.
    fn staying(&self) -> impl Iterator<Item = Element> {
        self.parts.iter().flat_map(|part| {
            let exits = self.plans.iter().find(|plan| plan.change.part == *part).map(|plan| &plan.exits);
            let stays = move |i: usize| exits.is_none_or(|exits| exits.get(i) == Some(&None));
            words(part).into_iter().enumerate().filter(move |(i, _)| stays(*i)).map(|(_, word)| word)
        })
    }

    /// 새 글로 바꾼 뒤, 낱말마다 어떻게 옮겨 갈지 정한다. `scrolled`는 보던 글을 붙잡으려고 스크롤한 거리.
    fn measure(self, scrolled: i32, height: i32) -> Moves {
        let Self { paragraph, top: paragraph_top, plans, movable, mut leaving, .. } = self;
        let refined = plans.iter().any(|plan| plan.change.removed.is_some());
        // 목록으로 나뉘면 낱말이 새 줄까지 옮겨 가는 것을 보여 준다.
        let unfolding = plans.iter().any(|Plan { change: Change { old, new, removed, .. }, .. }| {
            removed.is_some() && lines(new).count() > lines(old).count()
        });
        // 문단은 follow_text가 옮기므로 낱말은 문단 안에서 바뀐 만큼만 움직인다. 화면에서 실제로 옮겨 간 거리는 문단이
        // 옮겨 간 거리에서 스크롤한 거리를 빼고 더해야 나온다.
        let sunk = html(&paragraph).offset_top() - paragraph_top - scrolled;
        let above = paragraph.get_bounding_client_rect().top() as i32;
        let seen = |top: i32| (-SHORT..height).contains(&(above + top));
        leaving.retain(|word| seen(word.place.1 - sunk));
        let mut moves = Vec::new();
        for (element, (left, top)) in movable {
            if !element.is_connected() {
                continue;
            }
            let (new_left, new_top) = place(&element);
            let (dx, dy) = (left - new_left, top - new_top);
            if (dx, dy) == (0, 0) || !seen(new_top) && !seen(top - sunk) {
                continue;
            }
            let step = if unfolding {
                Step::Across(dx, dy)
            } else if dy == sunk && dx.abs() < FAR {
                Step::Along(dx, dy)
            } else {
                if refined && element.class_list().contains("word") {
                    let text = element.text_content().unwrap_or_default();
                    leaving.push(Leaving { exit: Exit::Swapped, text, place: (left, top), color: color_of(&element) });
                }
                Step::Again
            };
            moves.push((element, step));
        }
        Moves { paragraph, leaving, moves }
    }
}

/// 남은 낱말이 새 자리로 가는 방법.
enum Step {
    /// 새 줄까지 가로질러 간다.
    Across(i32, i32),
    /// 화면에서 같은 줄에 남는다.
    Along(i32, i32),
    /// 다른 줄로 넘어가거나 멀리 가면 다른 낱말 위를 가로질러 옮기지 않고 새 자리에서 나타난다.
    Again,
}

/// 문단 하나의 움직임.
struct Moves {
    paragraph: Element,
    leaving: Vec<Leaving>,
    moves: Vec<(Element, Step)>,
}

impl Moves {
    fn play(self, beat: Duration) {
        let Self { paragraph, leaving, moves } = self;
        let struck = leaving.iter().filter(|leaving| leaving.exit == Exit::Struck).count() as u32;
        let mut drawn = 0;
        for word in &leaving {
            match word.exit {
                Exit::Plain => {}
                Exit::Swapped => leave(&ghost(&paragraph, word), beat),
                Exit::Folded => {
                    let ghost = ghost(&paragraph, word);
                    let _ = ghost.class_list().add_1("cut");
                    fold(&ghost, beat);
                }
                Exit::Struck => {
                    strike(&ghost(&paragraph, word), &word.color, drawn, struck);
                    drawn += 1;
                }
            }
        }
        for (element, step) in moves {
            match step {
                Step::Across(dx, dy) => shift(&element, dx, dy, SNAP, beat),
                Step::Along(dx, dy) => {
                    // 세로로는 문단이 움직이는 만큼 반대로 움직여 제자리를 지킨다.
                    shift(&element, dx, 0, SNAP, beat);
                    shift(&element, 0, dy, GLIDE, beat);
                }
                Step::Again => enter(&element, beat),
            }
        }
    }
}

/// 새 낱말이 나타나는 모습.
enum Entry {
    /// 이만큼 기다렸다가 아래에서 올라온다.
    Rise(Duration),
    /// 거의 제자리에서 나타난다.
    Sharpen,
    /// 줄이 그어진 채 펼쳐진다.
    Unfold,
}

/// 조각의 글을 새 글로 바꾸고 새 낱말이 나타나게 한다.
fn write(Plan { change, kept, .. }: &Plan, beat: Duration) {
    let Change { part, old, new, removed } = change;
    let existing = words(part);
    if existing.len() != old.len() {
        return write_plain(part, new);
    }
    let last_kept = kept.iter().rposition(Option::is_some);
    let added_at_end = new.len() - last_kept.map_or(0, |i| i + 1);
    let step = (FLOW_MS / added_at_end.max(1)).clamp(STEP_MS.0, STEP_MS.1);
    let mut entered = 0;
    // 앞의 낱말과 지금 낱말 사이에서 없어진 낱말의 수. 그만큼은 고친 낱말로 본다.
    let (mut previous, mut replaced) = (None::<usize>, 0);
    let mut added = Vec::new();
    let mut elements = Vec::with_capacity(new.len());
    for (i, token) in new.iter().enumerate() {
        let next_kept = kept[i..].iter().flatten().next();
        if i == 0 || kept[i - 1].is_some() {
            replaced = next_kept.copied().unwrap_or(old.len()) - previous.map_or(0, |p| p + 1);
        }
        if let Some(index) = kept[i] {
            rewrite(&existing[index], &old[index], token, i, beat);
            previous = Some(index);
            elements.push(existing[index].clone());
            continue;
        }
        let entry = if token.struck {
            Entry::Unfold
        } else if replaced > 0 {
            replaced -= 1;
            if removed.is_some() { Entry::Rise(beat) } else { Entry::Sharpen }
        } else if next_kept.is_some() {
            Entry::Sharpen
        } else {
            entered += 1;
            Entry::Rise(beat + Duration::from_millis(((entered - 1) * step) as u64))
        };
        elements.push(word(token, i));
        added.push((i, entry));
    }
    let listed = |tokens| lines(tokens).any(is_item);
    if listed(old) || listed(new) {
        write_words(part, new, &elements);
    } else {
        patch(part, new, kept, &existing, &elements);
    }
    for (i, entry) in added {
        match entry {
            Entry::Rise(delay) => enter(&elements[i], delay),
            Entry::Sharpen => sharpen(&elements[i], beat),
            Entry::Unfold => unfold(&elements[i]),
        }
    }
}

/// 바뀐 요소와 공백만 고친다. 남는 요소를 뺐다가 다시 넣으면 진해지던 글자색이 처음으로 돌아간다.
fn patch(part: &Element, new: &[Token], kept: &[Option<usize>], existing: &[Element], elements: &[Element]) {
    let mut stays = vec![false; existing.len()];
    kept.iter().flatten().for_each(|&i| stays[i] = true);
    for (word, _) in existing.iter().zip(stays).filter(|(_, stays)| !stays) {
        if let Some(space) = space_after(word) {
            let _ = part.remove_child(&space);
        }
        word.remove();
    }
    let mut next: Option<Node> = None;
    for ((token, element), kept) in new.iter().zip(elements).zip(kept).rev() {
        if kept.is_none() {
            let _ = part.insert_before(element, next.as_ref());
        }
        match (space_after(element), token.space()) {
            (Some(space), "") => drop(part.remove_child(&space)),
            (Some(space), new) => space.set_text_content(Some(new)),
            (None, "") => {}
            (None, new) => {
                let _ = part.insert_before(&document().create_text_node(new), element.next_sibling().as_ref());
            }
        }
        next = Some(element.clone().into());
    }
}

fn space_after(word: &Element) -> Option<Node> {
    word.next_sibling().filter(|node| node.node_type() == Node::TEXT_NODE)
}

/// 남겨 둔 낱말의 글을 새 글에 맞춘다. 길어졌으면 늘어난 글자만 나타나게 한다.
fn rewrite(element: &Element, old: &Token, new: &Token, index: usize, delay: Duration) {
    if let Some(grown) = new.word().strip_prefix(old.word()).filter(|grown| !grown.is_empty()) {
        let grown = word(&Token { text: grown.to_owned(), struck: false }, index);
        let _ = element.append_child(&grown);
        enter(&grown, delay);
    } else if old.word() != new.word() {
        element.set_text_content(Some(new.word()));
    }
}

/// 움직임이 끝난 조각을 글 하나로 되돌린다.
fn settle(parts: &[Element], turn: &str) {
    for part in parts {
        let latest = part.get_attribute("data-turn").as_deref() == Some(turn);
        if latest
            && part.has_attribute("data-split")
            && !part.class_list().contains("pending")
            && let Some(tokens) = shown(part)
        {
            write_plain(part, &tokens);
        }
    }
}

fn color_of(element: &Element) -> String {
    let style = window().get_computed_style(element).ok().flatten();
    style.and_then(|style| style.get_property_value("color").ok()).unwrap_or_default()
}

/// 문단에서 뺀 낱말을 있던 자리에 그림으로만 다시 놓는다. 남은 낱말은 이미 새 자리에 있다.
fn ghost(paragraph: &Element, word: &Leaving) -> Element {
    let ghost = document().create_element("span").expect("a span can be created");
    ghost.set_class_name("word leaving");
    ghost.set_text_content(Some(&word.text));
    let _ = ghost.set_attribute("aria-hidden", "true");
    let (left, top) = word.place;
    let style = html(&ghost).style();
    let _ = style.set_property("left", &format!("{left}px"));
    let _ = style.set_property("top", &format!("{top}px"));
    let _ = style.set_property("color", &word.color);
    let _ = paragraph.append_child(&ghost);
    ghost
}

/// 앞에서부터 줄을 긋고 접는다. `index`는 줄을 긋는 `count`개 가운데 차례.
fn strike(ghost: &Element, color: &str, index: u32, count: u32) {
    animate(ghost, "color", color, "var(--ink-3)", Motion::fade(STRIKE).held());
    let line = document().create_element("i").expect("the tag is a valid name");
    let _ = ghost.append_child(&line);
    // 여러 낱말에 걸쳐도 줄을 긋는 시간은 같다.
    let each = STRIKE / count.max(1);
    let draw = Motion::fade(each.max(STRIKE / 3)).after(each * index * 2 / 3);
    animate(&line, "transform", "scaleX(0)", "none", draw);
    fold(ghost, STRIKE);
}

/// 뒤의 글이 다가오는 만큼 왼쪽으로 접힌다.
fn fold(ghost: &Element, delay: Duration) {
    animate(ghost, "transform", "none", "scaleX(0)", Motion::spring(SNAP).after(delay).held());
    vanish(ghost, delay + FADE_OUT / 4);
}

/// 줄이 그어진 말이 뒤의 글을 밀어내며 펼쳐진다.
fn unfold(element: &Element) {
    fade_in(element, Duration::ZERO);
    animate(element, "transform", "scaleX(0)", "none", Motion::spring(SNAP));
}

/// 위로 비켜나며 사라진다.
fn leave(ghost: &Element, delay: Duration) {
    animate(ghost, "transform", "none", "translateY(-0.3em)", Motion::spring(SNAP).after(delay).held());
    vanish(ghost, delay);
}

fn vanish(ghost: &Element, delay: Duration) {
    let fading = animate(ghost, "opacity", "1", "0", Motion::fade(FADE_OUT).after(delay).held());
    let ghost = ghost.clone();
    when_done(fading.as_ref(), move || ghost.remove());
}

/// 살짝 아래에서 커지며 올라와 자리를 잡는다.
fn enter(element: &Element, delay: Duration) {
    fade_in(element, delay);
    animate(element, "transform", "translateY(0.4em) scale(0.84)", "none", Motion::spring(SNAP).after(delay));
}

/// 고친 낱말. 읽던 자리에서 눈을 옮기지 않도록 거의 제자리에서 나타난다.
fn sharpen(element: &Element, delay: Duration) {
    fade_in(element, delay);
    animate(element, "transform", "scale(0.92)", "none", Motion::spring(SNAP).after(delay));
}

/// `delay` 동안 있던 자리에 머물다가 지금 자리로 옮겨 온다.
fn shift(element: &Element, dx: i32, dy: i32, spring: Spring, delay: Duration) {
    if (dx, dy) != (0, 0) {
        let from = format!("translate({dx}px, {dy}px)");
        animate(element, "transform", &from, "none", Motion::spring(spring).after(delay).added());
    }
}

/// 글의 크기가 바뀌면 자리가 달라진 문단을 있던 자리에서 옮겨 오고, 맨 끝을 보고 있으면 글 전체를 밀려난 만큼 미끄러지게 한다.
/// `text`는 글 전체, `scroller`는 그 글을 스크롤하는 요소.
pub fn follow_text(text: &HtmlElement, scroller: &HtmlElement, follow_end: bool) {
    let hidden = |scroller: &HtmlElement| (scroller.scroll_height() - scroller.client_height()).max(0);
    let before = StoredValue::new(hidden(scroller));
    let resized = scroller.clone();
    // 글이 아니라 글을 보여 주는 자리가 줄어든 만큼은 글이 길어진 것으로 보지 않는다.
    motion::watch_size(scroller, move || before.set_value(hidden(&resized)));
    let places = StoredValue::new(HashMap::new());
    let (body, scroller) = (text.clone(), scroller.clone());
    motion::watch_size(text, move || {
        let (delay, scrolled) = (HOLD.get(), SCROLLED.get());
        let now = hidden(&scroller);
        let grown = now - before.get_value();
        before.set_value(now);
        // 지난 글을 읽고 있으면 움직이지 않는다.
        let grown_by = if follow_end && scroller.scroll_top().abs() <= 1 { grown } else { 0 };
        let new = part_places(&body);
        let old = places.try_update_value(|places| std::mem::replace(places, new.clone())).unwrap_or_default();
        // 움직이기 시작하면 다음 자리를 읽을 때 모양을 다시 계산하므로 모두 읽은 뒤에 움직인다.
        let mut moved = Vec::new();
        for paragraph in all(&body, ".para").into_iter().filter(is_near) {
            let first = paragraph.query_selector("[data-part]").ok().flatten();
            let places = first.and_then(|part| part.get_attribute("data-part")).and_then(|first| {
                let new = new.get(&first).copied()?;
                Some((*old.get(&first)?, new))
            });
            let Some(((left, top), (new_left, new_top))) = places else { continue };
            // 여러 줄인 문단이 옆으로 가로지르면 어수선하다. 줄의 가운데에서 시작하던 글이면 앞의 글과 겹치지 않게 그 아랫줄에서
            // 출발한다.
            let dx = if html(&paragraph).offset_height() < SHORT { left - new_left } else { 0 };
            let start = if dx == 0 && left > new_left + 1 && top < new_top { (top + LINE).min(new_top) } else { top };
            moved.push((paragraph, dx, start - new_top + scrolled));
        }
        for (paragraph, dx, dy) in moved {
            shift(&paragraph, dx, dy, GLIDE, delay);
        }
        shift(&body, 0, grown_by, GLIDE, delay);
    });
}

/// 글 조각마다 글 전체에서 시작하는 자리.
fn part_places(text: &HtmlElement) -> HashMap<String, (i32, i32)> {
    let place_of = |part: Element| {
        let paragraph = part.closest("p").ok()??;
        let ((left, top), (across, down)) = (place(&part), place(&paragraph));
        Some((part.get_attribute("data-part")?, (left + across, top + down)))
    };
    all(text, "[data-part]").into_iter().filter_map(place_of).collect()
}
