//! 모든 페이지와 창에서 그린 것의 자리를 재어 정렬을 본다. `layout.rs`가 보는 바깥의 끝에 더해, 나란한 목록, 고정된 줄,
//! 카드의 안쪽, 그림과 글의 세로 가운데, 나란한 두 쪽의 제목, 묶음의 간격을 본다.
//!
//! 조금 다른 두 자리를 찾는다. 몇 dp만 다른 것은 맞추려다 어긋난 것이고, 많이 다른 것은 일부러 그렇게 둔 것이다.

use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration as Time,
};

use verbatim_core::{
    ipc::Command,
    paint::{Icon, Rect, Ruler},
    say::{self, Locale},
    settings::Change,
};
use verbatim_screen::{
    Act, Calendar, Mark, Next, Order, PageName, Screen, Shape,
    fake::{FakeCalendar, FakeStage},
    record,
    sample::{App, Case, pages, windows},
};

/// 반올림한 1픽셀이 어긋난 것으로 보이지 않게 크게 그린다.
const DENSITY: f32 = 4.0;

/// 이보다 가까우면 맞추려던 것으로 보고(dp), 반올림보다 많이 다르면 어긋난 것으로 본다.
const NEAR: f32 = 9.0;
const SAME: f32 = 0.3;

/// 줄의 양쪽 끝에서 이만큼 안에 있는 것만 끝으로 본다(dp). 더 안쪽은 글의 길이를 따라 놓인다.
const MARGIN: f32 = 24.0;

const SIZES: [(f32, f32); 5] = [(360.0, 780.0), (412.0, 915.0), (673.0, 841.0), (824.0, 1318.0), (1318.0, 824.0)];

/// "녹음을 끝낼까요"는 물을 때만 떠서 뒤의 기록이 보인다.
const HIDDEN: [&str; 2] = ["listed", "ended"];

/// 아래의 막대와 흐리는 면.
const BARS: [&str; 10] = ["tab", "tabs", "mic", "pill", "veil", "brim", "ground", "away", "scrim", "chosen"];

/// 끝에 맞추지 않는 것. 사람의 이름은 원의 가운데에 맞춘다. 까닭은 `docs/standards/design.md`의 "정렬"에 있다.
const APART: [&str; 8] = ["week", "days", "weekdays", "slider", "only", "sort", "phrase", "known"];

/// 그린 것 하나. 길이의 단위는 dp다.
#[derive(Clone, Debug)]
struct Thing {
    item: &'static str,
    what: String,
    /// 넓은 면인지 여부. 글이나 그림은 면의 안쪽에 있어 따로 견준다.
    face: bool,
    text: bool,
    icon: bool,
    rect: Rect,
    /// 그림의 네모의 왼쪽 끝. 그림이 아니면 0이다.
    square: f32,
    /// 글의 밑선. 글이 아니면 0이다.
    base: f32,
    /// 이것을 그린 항목의 자리.
    on: Rect,
}

struct Phone {
    screen: Screen,
    stage: FakeStage,
    app: App,
    now: Time,
}

impl Phone {
    fn new(case: Case, (width, height): (f32, f32), text: f32, key: &str, locale: Locale) -> Self {
        let bar = 24.0 * DENSITY;
        let shape = Shape {
            width: width * DENSITY,
            height: height * DENSITY,
            density: DENSITY,
            insets: [bar, 0.0, bar, 0.0],
            typing: false,
            dark: false,
            reduced: true,
        };
        let stage = FakeStage { scale: text * DENSITY, exact: true, ..FakeStage::default() };
        let screen = Screen::new(Box::new(FakeCalendar), shape);
        let mut phone = Self { screen, stage, app: App::new(case, FakeCalendar.now()), now: Time::ZERO };
        phone.app.start().into_iter().for_each(|event| phone.screen.apply(event, Time::ZERO));
        phone.ask(Command::Change(Change::Locale(Some(locale))));
        let record = phone.app.newest();
        phone.ask(Command::OpenRecord(record));
        let page = pages(record).into_iter().find(|(known, ..)| *known == key).map(|(.., page)| page);
        let window = windows(record).into_iter().find(|(known, ..)| *known == key).map(|(.., window)| window);
        let page = page.unwrap_or(PageName::Record(record));
        // 나란한 화면에서는 목록에서 연 것과 같다.
        phone.screen.go(Act::Open(page.tab()), phone.now);
        phone.screen.go(Act::Open(page), phone.now);
        window.into_iter().for_each(|window| phone.screen.go(Act::Show(window), phone.now));
        phone.settle();
        phone
    }

    fn ask(&mut self, command: Command) {
        for event in self.app.ask(command, FakeCalendar.now() + self.now.as_millis() as u64) {
            self.screen.apply(event, self.now);
        }
    }

    fn settle(&mut self) {
        for _ in 0..40 {
            self.now += Time::from_millis(50);
            let next = self.screen.frame(self.now, &mut self.stage);
            let orders = self.screen.take_orders();
            let busy = !orders.is_empty();
            for order in orders {
                if let Order::Ask(command) = order {
                    self.ask(command);
                }
            }
            if !busy && next == Next::Rest {
                break;
            }
        }
    }

    /// 맨 앞의 페이지나 창에서, `behind`면 그 옆의 목록에서 그린 것.
    fn things(&mut self, behind: bool) -> Vec<Thing> {
        let laid = self.screen.laid(self.now);
        let shown = laid.iter().filter(|laid| laid.front != behind && !BARS.contains(&laid.item.id.0));
        let drawn = shown.map(|laid| {
            let marks = record(|painter| laid.item.draw((laid.item.rect.w, laid.item.rect.h), self.now, painter));
            (laid.item.id.0, laid.rect, marks)
        });
        let drawn: Vec<_> = drawn.collect();
        let mut things = Vec::new();
        for (item, on, marks) in drawn {
            self.add(item, on, &marks, (on.x, on.y, 1.0), &mut things);
        }
        things
    }

    fn add(&mut self, item: &'static str, on: Rect, marks: &[Mark], at: (f32, f32, f32), things: &mut Vec<Thing>) {
        let (x, y, scale) = at;
        let dp = |rect: Rect| {
            let [w, h] = [rect.w, rect.h].map(|length| length * scale / DENSITY);
            Rect::new((x + rect.x * scale) / DENSITY, (y + rect.y * scale) / DENSITY, w, h)
        };
        let [left, top, w, h] = [on.x, on.y, on.w, on.h].map(|length| length / DENSITY);
        let thing = Thing {
            item,
            what: String::new(),
            face: false,
            text: false,
            icon: false,
            rect: on,
            square: 0.0,
            base: 0.0,
            on: Rect::new(left, top, w, h),
        };
        for mark in marks {
            match mark {
                Mark::Posed { pose, marks, .. } if pose.alpha > 0.0 => {
                    let (px, py) = pose.pivot;
                    let x = x + scale * (pose.x + px * (1.0 - pose.scale));
                    let y = y + scale * (pose.y + py * (1.0 - pose.scale));
                    self.add(item, on, marks, (x, y, scale * pose.scale), things);
                }
                Mark::Fill { rect, color, .. } | Mark::Raised { rect, color, .. } if color.0 >> 24 > 0 => {
                    let rect = dp(*rect);
                    // 선은 면이 아니다.
                    if rect.h > 2.0 {
                        things.push(Thing { what: "면".to_owned(), face: rect.w > 100.0, rect, ..thing.clone() });
                    }
                }
                Mark::Icon { icon, center, size, color, .. } if color.0 >> 24 > 0 => {
                    let (ink, unit) = (icon.ink(), size / Icon::BOX);
                    let corner = |center: f32, ink: f32| center + (ink - Icon::BOX / 2.0) * unit;
                    // 세로로는 그림의 네모를 본다. 그림마다 칠한 높이가 다르다.
                    let (x, y) = (corner(center.0, ink.x), center.1 - size / 2.0);
                    let rect = dp(Rect::new(x, y, ink.w * unit, *size));
                    let square = dp(Rect::new(center.0 - size / 2.0, y, *size, *size)).x;
                    things.push(Thing { what: format!("{icon:?}"), icon: true, rect, square, ..thing.clone() });
                }
                Mark::Glyphs { text, range, left, baseline, face, color } if color.0 >> 24 > 0 => {
                    // 오른쪽에서 왼쪽으로 쓰는 글은 오른쪽 끝에서 시작하고, 넘치면 왼쪽에 말줄임표가 온다.
                    let words = String::from_utf16_lossy(&text.units()[range.clone()]);
                    if words.trim().is_empty() || words == "…" || text.leftward() {
                        continue;
                    }
                    let mut widths = Vec::new();
                    self.stage.widths(text, *face, &mut widths);
                    let metrics = self.stage.metrics(*face);
                    let wide = widths[range.clone()].iter().sum();
                    let rect = dp(Rect::new(*left, baseline - metrics.baseline, wide, metrics.line));
                    let base = (y + baseline * scale) / DENSITY;
                    things.push(Thing { what: words, text: true, rect, base, ..thing.clone() });
                }
                _ => {}
            }
        }
    }
}

/// 줄마다 왼쪽의 첫 것과 오른쪽의 끝 것을 견줘, 조금 다른 것을 찾는다.
fn uneven_ends(things: &[Thing]) -> Vec<String> {
    let mut rows: BTreeMap<(i32, i32, &str), Vec<&Thing>> = BTreeMap::new();
    for thing in things.iter().filter(|thing| !APART.contains(&thing.item) && !(thing.item == "person" && thing.text)) {
        let at = |length: f32| (length * DENSITY).round() as i32;
        rows.entry((at(thing.on.y), at(thing.on.x), thing.item)).or_default().push(thing);
    }
    let mut found = Vec::new();
    for right in [false, true] {
        let end = |rect: Rect| if right { -(rect.x + rect.w) } else { rect.x };
        let mut ends: Vec<(f32, &Thing)> = Vec::new();
        for row in rows.values() {
            for face in [false, true] {
                let same = row.iter().filter(|thing| thing.face == face);
                let Some(first) = same.min_by(|a, b| end(a.rect).total_cmp(&end(b.rect))) else { continue };
                // 글의 오른쪽 끝은 글의 길이를 따르고, 버튼 안의 글은 가운데에 있다.
                let inside = (end(first.rect) - end(first.on)).abs() > MARGIN;
                if !(right && first.text || inside && !face) {
                    ends.push((end(first.rect), first));
                    // 여러 줄로 나뉜 글도 같은 끝에서 시작한다.
                    let lines =
                        row.iter().filter(|thing| thing.text && !face && !right && thing.rect.y != first.rect.y);
                    let near = lines.filter(|thing| (SAME..NEAR).contains(&(end(thing.rect) - end(first.rect))));
                    ends.extend(near.map(|thing| (end(thing.rect), *thing)));
                }
            }
        }
        // 줄마다 앞에 놓은 그림은 모양이 달라도 가운데가 한 줄에 오게 네모를 맞춘다.
        let column = |thing: &Thing| {
            let same = ends.iter().filter(|(_, other)| other.icon && (other.square - thing.square).abs() < SAME);
            !right && thing.icon && same.count() > 1
        };
        let squares: Vec<_> = ends.iter().map(|(at, thing)| if column(thing) { thing.square } else { *at }).collect();
        ends.iter_mut().zip(squares).for_each(|((at, _), square)| *at = square);
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let edge = ends.first().map_or(0.0, |(at, _)| *at);
        ends.retain(|(at, _)| *at < edge + MARGIN);
        for pair in ends.windows(2) {
            let [(a, one), (b, other)] = pair else { unreachable!() };
            if (SAME..NEAR).contains(&(b - a)) {
                let side = if right { "오른쪽" } else { "왼쪽" };
                let name = |thing: &Thing| format!("{}의 \"{}\"", thing.item, thing.what);
                found.push(format!("{side} 끝이 {:.1} dp 다름: {}, {}", b - a, name(one), name(other)));
            }
        }
    }
    found
}

/// 글과 같은 줄에 있는데 세로의 가운데가 조금 다른 그림과 작은 면.
fn off_middle(things: &[Thing]) -> Vec<String> {
    let middle = |thing: &Thing| thing.rect.center().1;
    let small =
        |thing: &&Thing| thing.icon || !thing.text && thing.rect.w > 4.0 && (12.0..40.0).contains(&thing.rect.h);
    let mut found = Vec::new();
    for mark in things.iter().filter(small) {
        let beside = |thing: &&Thing| {
            let inside = !mark.icon && mark.rect.contains(thing.rect.center().0, middle(mark));
            let level = thing.rect.y < middle(mark) && middle(mark) < thing.rect.y + thing.rect.h;
            thing.text && thing.item == mark.item && thing.on == mark.on && !inside && level
        };
        let words: Vec<_> = things.iter().filter(beside).collect();
        let (Some(top), Some(end)) = (
            words.iter().map(|thing| thing.rect.y).reduce(f32::min),
            words.iter().map(|thing| thing.rect.y + thing.rect.h).reduce(f32::max),
        ) else {
            continue;
        };
        // 글 한 줄이나, 여러 줄로 된 글 전체의 가운데에 있으면 된다.
        let whole = [(top + end) / 2.0, mark.on.center().1];
        let off = words.iter().map(|thing| middle(thing)).chain(whole).map(|at| (middle(mark) - at).abs());
        let off = off.reduce(f32::min).unwrap_or(0.0);
        if (0.6..NEAR).contains(&off) {
            found.push(format!(
                "세로의 가운데가 {off:.1} dp 다름: {}의 {}, \"{}\"",
                mark.item, mark.what, words[0].what
            ));
        }
    }
    found
}

/// 나란한 두 쪽의 제목의 밑선.
fn uneven_titles(list: &[Thing], page: &[Thing]) -> Option<String> {
    let title = |things: &[Thing]| things.iter().find(|thing| thing.item == "heading").map(|thing| thing.base);
    let off = (title(list)? - title(page)?).abs();
    (off > SAME).then(|| format!("두 쪽의 제목의 밑선이 {off:.1} dp 다름"))
}

/// 묶음의 사이가 정해진 값이 아닌 것. 묶음과 그 제목의 사이는 8 dp, 다음 묶음까지는 32 dp다.
fn uneven_gaps(things: &[Thing]) -> Vec<String> {
    let mut boxes: Vec<_> = things.iter().filter(|thing| ["group", "section"].contains(&thing.item)).collect();
    boxes.sort_by(|a, b| a.on.y.total_cmp(&b.on.y));
    boxes.dedup_by(|a, b| a.on == b.on);
    let mut found = Vec::new();
    for pair in boxes.windows(2) {
        let gap = pair[1].on.y - pair[0].on.y - pair[0].on.h;
        let wanted = if pair[0].item == "section" { 8.0 } else { 32.0 };
        // 사이에 다른 것이 있으면 견줄 것이 없다.
        let between = things.iter().any(|thing| {
            thing.on.y >= pair[0].on.y + pair[0].on.h - SAME && thing.on.y + thing.on.h <= pair[1].on.y + SAME
        });
        if (gap - wanted).abs() > SAME && !between {
            found.push(format!("{}와 {} 사이가 {gap:.1} dp", pair[0].item, pair[1].item));
        }
    }
    found
}

fn faults(phone: &mut Phone, window: bool) -> Vec<String> {
    let page = phone.things(false);
    let list = if window { Vec::new() } else { phone.things(true) };
    let each = [&page, &list].into_iter().flat_map(|things| {
        uneven_ends(things).into_iter().chain(off_middle(things)).chain(uneven_gaps(things)).collect::<Vec<_>>()
    });
    each.chain(uneven_titles(&list, &page)).collect()
}

#[test]
fn everything_lines_up() {
    let names = pages(0).map(|(key, ..)| (key, false)).into_iter().chain(windows(0).map(|(key, ..)| (key, true)));
    let keys: Vec<_> = names.filter(|(key, _)| !HIDDEN.contains(key)).collect();
    let (next, found) = (AtomicUsize::new(0), Mutex::new(BTreeMap::<String, String>::new()));
    let look = || {
        while let Some(&(key, window)) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
            for size in SIZES {
                for (text, locale) in [(1.0, Locale::Korean), (1.0, Locale::English), (1.3, Locale::Korean)] {
                    for case in [Case::Usual, Case::Crowded] {
                        let found_here =
                            say::within(locale, || faults(&mut Phone::new(case, size, text, key, locale), window));
                        for fault in found_here {
                            let at = format!("{}x{}, {text:.1}, {locale:?}", size.0, size.1);
                            found.lock().unwrap().entry(format!("{key}: {fault}")).or_insert(at);
                        }
                    }
                }
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(1, usize::from) {
            scope.spawn(look);
        }
    });
    let found = found.into_inner().unwrap();
    let lines: Vec<_> = found.iter().map(|(what, at)| format!("{what} ({at})")).collect();
    assert!(lines.is_empty(), "어긋난 것 {}개\n{}", lines.len(), lines.join("\n"));
}

/// 1 dp만 옮겨도 찾는다.
#[test]
fn a_shift_of_one_dp_is_found() {
    let mut phone = Phone::new(Case::Usual, (824.0, 1318.0), 1.0, "typing", Locale::Korean);
    let (page, list) = (phone.things(false), phone.things(true));
    let clean = |things: &[Thing]| {
        uneven_ends(things).is_empty() && off_middle(things).is_empty() && uneven_gaps(things).is_empty()
    };
    assert!(clean(&page) && clean(&list) && uneven_titles(&list, &page).is_none());
    let moved = |things: &[Thing], pick: &dyn Fn(&Thing) -> bool, (x, y): (f32, f32), all: bool| {
        let mut things = things.to_vec();
        let thing = things.iter_mut().find(|thing| pick(thing)).expect("something to move");
        (thing.rect.x, thing.rect.y, thing.base) = (thing.rect.x + x, thing.rect.y + y, thing.base + y);
        if all {
            (thing.on.x, thing.on.y) = (thing.on.x + x, thing.on.y + y);
        }
        things
    };
    let row = |thing: &Thing| thing.item == "row" && thing.text;
    assert!(!uneven_ends(&moved(&page, &row, (1.0, 0.0), false)).is_empty());
    assert!(!uneven_ends(&moved(&list, &row, (1.0, 0.0), false)).is_empty());
    assert!(!uneven_ends(&moved(&page, &|thing| thing.face, (1.0, 0.0), false)).is_empty());
    let icon = |thing: &Thing| thing.item == "row" && thing.icon;
    assert!(!uneven_ends(&moved(&page, &icon, (-1.0, 0.0), false)).is_empty());
    assert!(!off_middle(&moved(&page, &icon, (0.0, 1.0), false)).is_empty());
    assert!(!uneven_gaps(&moved(&page, &|thing| thing.item == "section", (0.0, 1.0), true)).is_empty());
    let heading = |thing: &Thing| thing.item == "heading";
    assert!(uneven_titles(&list, &moved(&page, &heading, (0.0, 1.0), false)).is_some());
}

/// 이름을 붙이지 않은 화자는 줄이면 몇 번인지 알 수 없다.
#[test]
fn numbered_speakers_are_never_cut() {
    for (locale, name) in [(Locale::Korean, "화자 1"), (Locale::English, "Speaker 1")] {
        for text in [1.0, 1.3, 2.0] {
            let things =
                say::within(locale, || Phone::new(Case::Usual, SIZES[0], text, "record", locale).things(false));
            let people = things.into_iter().filter(|thing| thing.item == "person" && thing.text);
            let words: Vec<_> = people.map(|thing| thing.what).collect();
            assert!(words.iter().all(|word| !word.contains('…')), "{words:?}");
            assert!(text > 1.0 || words.iter().any(|word| word == name), "{words:?}");
        }
    }
}
