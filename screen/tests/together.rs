//! 어떤 면 위에 놓인 것은 그 면과 함께 움직이고, 나타나고, 눌리고, 사라지는지 프레임마다 본다.
//!
//! 무엇이 무엇 위에 있는지는 자리로 안다. 바탕을 칠한 면이나 누를 수 있는 줄이 다른 항목을 감싸면 그 항목은 그 면 위에 있다. 페이지나 창을
//! 새로 만들면 [`pages`]와 [`windows`]에 넣는 것으로 검사가 시작된다.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_core::{
    catalog,
    ipc::{Command, Event},
    paint::Rect,
};
use verbatim_screen::{
    Act, Calendar, Id, Item, Look, Mark, Order, PageName, Press, Screen, Shape, Shown, Time, Touch, TouchKind,
    fake::{FakeCalendar, FakeStage},
    record,
    sample::{App, Case, pages, windows},
};

const SHAPE: Shape = Shape {
    width: 360.0,
    height: 780.0,
    density: 1.0,
    insets: [32.0, 0.0, 24.0, 0.0],
    typing: false,
    dark: false,
    reduced: false,
};
const FRAME: Time = Time::from_millis(16);
/// 가장 느린 움직임이 가라앉을 때까지의 프레임.
const FRAMES: usize = 40;
/// 반올림해서 놓으므로 이만큼은 어긋날 수 있다(px).
const APART: f32 = 1.1;
const FADED: f32 = 0.12;

struct Phone {
    screen: Screen,
    stage: FakeStage,
    app: App,
    now: Time,
}

/// 판과 이름. 같은 이름이 판마다 있을 수 있다.
type Key = (u32, Id);

#[derive(Clone, Copy)]
struct Seen {
    rect: Rect,
    /// 다 움직인 뒤의 자리.
    rest: Rect,
    alpha: f32,
    /// 누르거나 읽기만 하는 자리는 그리지 않는다.
    drawn: bool,
}

type Frame = BTreeMap<Key, Seen>;

impl Phone {
    fn new(case: Case) -> Self {
        let mut phone = Self {
            screen: Screen::new(Box::new(FakeCalendar), SHAPE),
            stage: FakeStage::new(),
            app: App::new(case, FakeCalendar.now()),
            now: Time::ZERO,
        };
        phone.tell(phone.app.start());
        phone.run(60);
        phone
    }

    fn tell(&mut self, events: Vec<Event>) {
        events.into_iter().for_each(|event| self.screen.apply(event, self.now));
    }

    fn frame(&mut self) {
        self.now += FRAME;
        self.screen.frame(self.now, &mut self.stage);
        for order in self.screen.take_orders() {
            if let Order::Ask(command) = order {
                let events = self.app.ask(command, FakeCalendar.now() + self.now.as_millis() as u64);
                self.tell(events);
            }
        }
    }

    fn run(&mut self, frames: usize) {
        (0..frames).for_each(|_| self.frame());
    }

    fn look(&self) -> Frame {
        let shown = self.screen.shown(self.now);
        let drawn = |item: &Item| !matches!(&item.look, Look::Marks(marks) if marks.is_empty());
        let seen = |s: &Shown| Seen { rect: s.rect, rest: s.item.rect, alpha: s.alpha, drawn: drawn(s.item) };
        shown.iter().map(|s| ((s.board, s.item.id), seen(s))).collect()
    }

    /// 항목마다 그것이 놓인 면. 겹겹이 있으면 가장 안쪽의 면이다.
    fn faces(&self) -> BTreeMap<Key, Key> {
        let mut shown = self.screen.shown(self.now);
        shown.retain(|shown| !shown.leaves);
        let mut faces = BTreeMap::new();
        for (i, child) in shown.iter().enumerate() {
            let on = |face: &&Shown| {
                let same = face.board == child.board && face.item.pinned == child.item.pinned;
                same && is_face(face.item, self.now) && holds(face.item.rect, child.item.rect)
            };
            // 적어 둔 면과 자리로 찾은 면 가운데 안쪽의 것. 줄 위의 것을 카드 위에 있다고 적어도 걸린다.
            let told = |face: &Shown| face.board == child.board && Some(face.item.id) == child.item.on;
            if let Some(face) = shown[..i].iter().rfind(|face| told(face) || on(face)) {
                faces.insert((child.board, child.item.id), (face.board, face.item.id));
            }
        }
        faces
    }

    /// `what`이 일어난 뒤 가라앉을 때까지, 면 위에 놓인 것이 면과 떨어지는 때를 찾는다.
    fn watch(&mut self, what: &str, found: &mut BTreeSet<String>) {
        let mut faces = self.faces();
        let before = self.look();
        let mut frames = vec![before.clone()];
        for _ in 0..FRAMES {
            self.frame();
            frames.push(self.look());
            faces.extend(self.faces());
        }
        let last = &frames[FRAMES];
        let middle = |rect: Rect| rect.center();
        for (child, face) in faces {
            let (was, is) = (before.get(&child).zip(before.get(&face)), last.get(&child).zip(last.get(&face)));
            let rests = |(own, on): (&Seen, &Seen)| {
                let own = middle(own.rest);
                (own.0 - on.rest.x, own.1 - on.rest.y)
            };
            // 면 위에서 자리를 옮기는 것은 따로 움직인다.
            let Some(at) = is.or(was).map(rests).filter(|&at| was.is_none_or(|was| near(rests(was), at))) else {
                continue;
            };
            // 면이 그대로 있으면 그 위의 것은 따로 나타나고 사라져도 된다.
            let alone = before.contains_key(&child) != before.contains_key(&face)
                || last.contains_key(&child) != last.contains_key(&face);
            let mut worst = (0.0_f32, 0.0_f32);
            for frame in &frames {
                let (Some(own), Some(on)) = (frame.get(&child), frame.get(&face)) else { continue };
                if !visible(own) || !visible(on) {
                    continue;
                }
                let scale = if on.rest.w > 0.0 { on.rect.w / on.rest.w } else { 1.0 };
                let own_at = middle(own.rect);
                let apart =
                    (own_at.0 - on.rect.x - at.0 * scale).abs().max((own_at.1 - on.rect.y - at.1 * scale).abs());
                let faded = if alone { 0.0 } else { (own.alpha - on.alpha).abs() };
                worst = (worst.0.max(apart), worst.1.max(faded));
            }
            if worst.0 > APART || worst.1 > FADED {
                let (child, face) = (child.1, face.1);
                found.insert(format!(
                    "{what}: {}{} on {} {:.0}px {:.0}%",
                    child.0,
                    child.1,
                    face.0,
                    worst.0,
                    worst.1 * 100.0
                ));
            }
        }
        // 같은 만큼 옮겨 가는 이웃은 함께 간다.
        let mut moved: Vec<(Key, (f32, f32))> = Vec::new();
        for (key, is) in last {
            let Some(was) = before.get(key).filter(|_| !what.contains("press")) else { continue };
            let (a, b) = (middle(was.rest), middle(is.rest));
            if (was.rest.w, was.rest.h) != (is.rest.w, is.rest.h) {
                continue;
            }
            let by = (b.0 - a.0, b.1 - a.1);
            if !near(by, (0.0, 0.0)) {
                moved.push((*key, by));
            }
        }
        for (i, (one, by)) in moved.iter().enumerate() {
            let Some((other, _)) = moved[..i].iter().find(|(other, to)| other.0 == one.0 && near(*to, *by)) else {
                continue;
            };
            let apart = frames[1..].iter().filter_map(|frame| {
                let off = |key: &Key| {
                    let seen = frame.get(key).filter(|seen| visible(seen))?;
                    Some((middle(seen.rect).1 - middle(seen.rest).1, middle(seen.rect).0 - middle(seen.rest).0))
                };
                let (a, b) = (off(one)?, off(other)?);
                Some((a.0 - b.0).abs().max((a.1 - b.1).abs()))
            });
            let apart = apart.fold(0.0, f32::max);
            if apart > APART {
                found.insert(format!(
                    "{what}: {}{} beside {}{} {apart:.0}px 0%",
                    one.1.0, one.1.1, other.1.0, other.1.1
                ));
            }
        }
    }
}

fn visible(seen: &Seen) -> bool {
    seen.drawn && seen.alpha > 0.02 && seen.rect.y < SHAPE.height && seen.rect.y + seen.rect.h > 0.0
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.6 && (a.1 - b.1).abs() < 0.6
}

fn holds(outer: Rect, inner: Rect) -> bool {
    let (right, bottom) = (outer.x + outer.w + 0.6, outer.y + outer.h + 0.6);
    outer != inner
        && inner.x >= outer.x - 0.6
        && inner.y >= outer.y - 0.6
        && inner.x + inner.w <= right
        && inner.y + inner.h <= bottom
}

/// 바탕을 칠한 면이거나 누르면 통째로 줄어드는 줄인지 여부. 화면을 덮는 면은 뒤를 어둡게 할 뿐이다.
fn is_face(item: &Item, now: Time) -> bool {
    if item.rect.h >= SHAPE.height {
        return false;
    }
    let marks = match &item.look {
        Look::Marks(marks) => marks.clone(),
        Look::Live(live) => record(|painter| live.draw(now, painter)),
    };
    let painted = marks.iter().any(|mark| match mark {
        Mark::Fill { rect, .. } | Mark::Raised { rect, .. } => {
            rect.w >= item.rect.w * 0.95 && rect.h >= item.rect.h * 0.95
        }
        _ => false,
    });
    painted || item.press == Press::Wide
}

fn open(phone: &mut Phone, key: &str) {
    let record = phone.app.newest();
    if let Some((.., page)) = pages(record).into_iter().find(|(other, ..)| *other == key) {
        phone.screen.go(Act::Open(page), phone.now);
    } else {
        let (.., window) = windows(record).into_iter().find(|(other, ..)| *other == key).unwrap();
        phone.screen.go(Act::Show(window), phone.now);
    }
}

/// 페이지나 창 `key`를 연 화면.
fn opened(case: Case, key: &str) -> Phone {
    let mut phone = Phone::new(case);
    let record = phone.app.newest();
    phone.screen.go(Act::Do(Order::Ask(Command::OpenRecord(record))), phone.now);
    if windows(0).iter().any(|(other, ..)| *other == key) {
        phone.screen.go(Act::Open(PageName::Record(record)), phone.now);
    }
    phone.run(60);
    phone
}

#[test]
fn what_lies_on_a_face_moves_with_it() {
    let mut found = BTreeSet::new();
    let keys: Vec<&str> =
        pages(0).iter().map(|(key, ..)| *key).chain(windows(0).iter().map(|(key, ..)| *key)).collect();
    for key in keys {
        let mut phone = opened(Case::Usual, key);
        open(&mut phone, key);
        phone.watch(&format!("{key} open"), &mut found);
        // 내용이 통째로 바뀐다.
        for (name, _, case) in Case::ALL {
            phone.tell(App::new(case, FakeCalendar.now()).start());
            phone.watch(&format!("{key} to {name}"), &mut found);
        }
        // 올라오는 도중에 내용이 바뀐다.
        for (name, _, case) in Case::ALL {
            let mut phone = opened(Case::Usual, key);
            open(&mut phone, key);
            phone.run(5);
            phone.tell(App::new(case, FakeCalendar.now()).start());
            phone.watch(&format!("{key} amid {name}"), &mut found);
        }
        // 기록이 늦게 온다.
        let mut phone = Phone::new(Case::Usual);
        open(&mut phone, key);
        phone.run(5);
        let record = phone.app.newest();
        phone.screen.go(Act::Do(Order::Ask(Command::OpenRecord(record))), phone.now);
        phone.watch(&format!("{key} late"), &mut found);
        // 목록에서 하나를 지우고 되돌린다.
        let mut phone = opened(Case::Usual, key);
        open(&mut phone, key);
        phone.run(60);
        phone.screen.go(Act::Do(Order::Ask(Command::DeleteRecord(record))), phone.now);
        phone.watch(&format!("{key} delete"), &mut found);
        phone.screen.go(Act::Do(Order::Ask(Command::RestoreRecord)), phone.now);
        phone.watch(&format!("{key} restore"), &mut found);
        // 아래로 조금 끌었다가 놓는다. 창이면 창이, 페이지면 내용이 따라온다.
        let at = |phone: &Phone, kind, y| Touch { kind, pointer: 1, x: 180.0, y, at: phone.now };
        let top = phone
            .screen
            .laid(phone.now)
            .iter()
            .find(|laid| laid.item.id == Id::one("panel"))
            .map_or(300.0, |laid| laid.rect.y + 12.0);
        phone.screen.touch(at(&phone, TouchKind::Down, top));
        for step in 1..=5 {
            phone.run(1);
            phone.screen.touch(at(&phone, TouchKind::Move, top + step as f32 * 9.0));
        }
        phone.watch(&format!("{key} drag"), &mut found);
        phone.screen.touch(at(&phone, TouchKind::Up, top + 45.0));
        phone.watch(&format!("{key} drop"), &mut found);
        // 누르고 있는 동안.
        let mut phone = opened(Case::Usual, key);
        open(&mut phone, key);
        phone.run(60);
        let laid: Vec<_> = phone
            .screen
            .laid(phone.now)
            .into_iter()
            .filter(|laid| laid.front && laid.item.press != Press::None)
            .map(|laid| (laid.item.id, laid.rect))
            .collect();
        for (id, rect) in laid.into_iter().filter(|(_, rect)| rect.y + rect.h < SHAPE.height) {
            let touch = |kind, x| Touch { kind, pointer: 1, x, y: rect.center().1, at: Time::ZERO };
            let x = rect.x + 6.0;
            phone.screen.touch(Touch { at: phone.now, ..touch(TouchKind::Down, x) });
            phone.watch(&format!("{key} press {}", id.0), &mut found);
            phone.screen.touch(Touch { at: phone.now, ..touch(TouchKind::Cancel, x) });
            phone.run(30);
        }
        // 화면 키보드가 올라온다.
        let raised = Shape { insets: [32.0, 0.0, 300.0, 0.0], typing: true, ..SHAPE };
        phone.screen.resize(raised, phone.now);
        phone.watch(&format!("{key} keyboard"), &mut found);
        phone.screen.resize(SHAPE, phone.now);
        phone.run(60);
        phone.screen.back(phone.now);
        phone.watch(&format!("{key} close"), &mut found);
    }
    let all: Vec<_> = found.into_iter().collect();
    assert!(all.is_empty(), "면과 따로 움직이는 것 {}개\n{}", all.len(), all.join("\n"));
}

/// 말하는 글과 음성 파일을 받아쓴 글은 1초에 몇 번씩 바뀐다.
#[test]
fn what_lies_on_a_face_moves_with_it_while_words_come() {
    let mut found = BTreeSet::new();
    for what in ["talk", "file", "again"] {
        let mut phone = Phone::new(Case::Usual);
        let record = phone.app.newest();
        let command = match what {
            "talk" => Command::Start { resume: false },
            "file" => Command::PickFile,
            _ => Command::TranscribeAgain { record, model: catalog::DEFAULT },
        };
        let since = phone.now;
        phone.screen.go(Act::Do(Order::Ask(command)), phone.now);
        // 화자가 나뉘고 끝날 때까지.
        while phone.now < since + Time::from_secs(20) {
            if what == "talk" && phone.now > since + Time::from_secs(15) && phone.app.listening() {
                phone.screen.go(Act::Do(Order::Ask(Command::Stop)), phone.now);
            }
            let events = phone.app.tick(FakeCalendar.now() + phone.now.as_millis() as u64);
            phone.tell(events);
            phone.watch(what, &mut found);
        }
    }
    let all: Vec<_> = found.into_iter().collect();
    assert!(all.is_empty(), "면과 따로 움직이는 것 {}개\n{}", all.len(), all.join("\n"));
}
