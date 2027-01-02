//! 쓰는 도중에 접고 펴거나, 돌리거나, 창을 나눠도 보던 것과 적던 것이 그대로 있다.

use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use verbatim_core::tokens::{LIST, RAIL};
use verbatim_core::{
    compare::Compare,
    ipc::Command,
    paint::Rect,
    sizes::{SIZES, Size, any_density},
};
use verbatim_screen::{
    Act, Calendar, Id, Laid, Mark, Next, Order, PageName, Screen, Shape, Time, Touch, TouchKind,
    fake::{FakeCalendar, FakeStage},
    most_text, record,
    sample::{App, Case, pages, windows},
};

/// 오가는 두 크기. 접는 휴대폰의 덮개와 펼친 화면, 돌리기, 창 나누기와, 가장 좁은 것과 넓은 것이다. 번호는 [`SIZES`]의 차례다.
const TURNS: [(usize, usize); 11] =
    [(1, 8), (2, 9), (8, 9), (4, 6), (4, 7), (11, 12), (12, 13), (14, 15), (16, 17), (17, 18), (0, 19)];
const TEXTS: [f32; 2] = [1.0, 2.0];
/// 받아쓴 글 한 줄의 높이(dp)쯤.
const LINE: f32 = 32.0;
const STEP: Time = Time::from_millis(50);
/// 기록의 목록을 거쳐 연 기록. 넓은 화면에서는 목록과 글이 나란히 놓인다.
const LISTED: &str = "listed-record";

/// 예시의 기록이 많아 만드는 데 오래 걸리므로 한 번 만든 것을 복사한다.
fn app(case: Case) -> App {
    static MADE: Mutex<BTreeMap<String, App>> = Mutex::new(BTreeMap::new());
    let mut made = MADE.lock().unwrap();
    made.entry(format!("{case:?}")).or_insert_with(|| App::new(case, FakeCalendar.now())).clone()
}

struct Phone {
    screen: Screen,
    stage: FakeStage,
    app: App,
    shape: Shape,
    text: f32,
    now: Time,
    /// 기록이나 설정의 목록을 보는지 여부. 넓으면 옆에 고른 것이 펼쳐지므로 목록의 것만 본다.
    lists: bool,
}

impl Phone {
    fn new(case: Case, size: Size, text: f32, key: &str) -> Self {
        let density = any_density((key, text.to_bits()));
        let bar = (24.0 * density).round();
        let shape = Shape {
            width: (size.width * density).round(),
            height: (size.height * density).round(),
            density,
            insets: [bar, 0.0, bar, 0.0],
            typing: false,
            dark: false,
            reduced: true,
        };
        let app = app(case);
        let screen = Screen::new(Box::new(FakeCalendar), shape);
        let stage = FakeStage { scale: text.min(most_text(size.width)) * density, exact: true, ..FakeStage::default() };
        let mut phone =
            Self { screen, stage, app, shape, text, now: Time::ZERO, lists: ["history", "settings"].contains(&key) };
        for event in phone.app.start() {
            phone.screen.apply(event, phone.now);
        }
        let record = phone.app.newest();
        phone.ask(Command::OpenRecord(record));
        phone.open(key, record);
        phone
    }

    fn open(&mut self, key: &str, record: u64) {
        let go = |phone: &mut Self, act| phone.screen.go(act, phone.now);
        if key == LISTED {
            go(self, Act::Open(PageName::History));
            go(self, Act::Open(PageName::Record(record)));
        } else if let Some((.., page)) = pages(record).into_iter().find(|(known, ..)| *known == key) {
            if page == PageName::Dictation {
                self.ask(Command::Start { resume: false });
            }
            go(self, Act::Open(page));
            if page == PageName::Compare {
                self.settle();
                self.ask(Command::Compare(Compare::Listen));
                self.ask(Command::Compare(Compare::Done));
            }
        } else {
            let (.., window) = windows(record).into_iter().find(|(known, ..)| *known == key).expect("a known window");
            go(self, Act::Open(PageName::Record(record)));
            go(self, Act::Show(window));
        }
        self.settle();
    }

    fn ask(&mut self, command: Command) {
        for event in self.app.ask(command, FakeCalendar.now() + self.now.as_millis() as u64) {
            self.screen.apply(event, self.now);
        }
    }

    /// 읽는 글이나 목록을 민다. 나란하면 목록은 왼쪽의 막대 옆에 있다.
    fn scroll(&mut self, by: f32) {
        match self.lists {
            true => self.screen.wheel((RAIL + LIST / 2.0) * self.shape.density, by, self.now),
            false => self.screen.nudge(by, self.now),
        }
    }

    fn settle(&mut self) {
        for _ in 0..40 {
            self.now += STEP;
            let next = self.screen.frame(self.now, &mut self.stage);
            let orders = self.screen.take_orders();
            let busy = !orders.is_empty();
            for order in orders {
                match order {
                    Order::Ask(command) => self.ask(command),
                    Order::Edit(field) => self.cover(field.is_some()),
                    _ => {}
                }
            }
            if !busy && next == Next::Rest {
                break;
            }
        }
    }

    fn keyboard(&self) -> f32 {
        (self.shape.height * 0.5).min(340.0 * self.shape.density).round()
    }

    /// 창의 크기와 글자의 배율을 바꾼다.
    fn fit(&mut self, size: Size) {
        let density = self.shape.density;
        (self.shape.width, self.shape.height) = ((size.width * density).round(), (size.height * density).round());
        let scale = self.text.min(most_text(size.width)) * density;
        if self.stage.scale != scale {
            (self.stage.scale, self.stage.fonts) = (scale, self.stage.fonts + 1);
        }
        if self.shape.typing {
            self.shape.insets[2] = self.keyboard();
        }
    }

    /// 화면 키보드를 열거나 닫는다.
    fn cover(&mut self, open: bool) {
        self.shape.typing = open;
        self.shape.insets[2] = if open { self.keyboard() } else { self.shape.insets[0] };
        self.screen.resize(self.shape, self.now);
    }

    /// 크기를 바꾸고 한 번만 그린다.
    fn turn_only(&mut self, size: Size) {
        self.fit(size);
        self.screen.resize(self.shape, self.now);
        self.screen.frame(self.now, &mut self.stage);
        self.screen.take_orders();
    }

    fn turn(&mut self, size: Size) {
        self.fit(size);
        // 기기에서는 화면을 다시 만들면 그려 둔 층이 없어질 수 있다.
        self.screen.resize(self.shape, self.now);
        self.settle();
    }

    /// 보이는 것의 이름과 자리와 글.
    fn seen(&self) -> Vec<String> {
        let laid = self.screen.laid(self.now);
        let told = laid.iter().map(|laid| {
            let marks = record(|painter| laid.item.draw((laid.item.rect.w, laid.item.rect.h), self.now, painter));
            let mut lines = Vec::new();
            collect(&marks, (0.0, 0.0), &mut lines);
            format!("{:?} {:?} {lines:?}", laid.item.id, laid.rect)
        });
        told.collect()
    }

    /// 가려지지 않는 곳의 위쪽 끝. 창의 내용이 길면 손잡이의 아래다.
    fn top(&self) -> f32 {
        let laid = self.screen.laid(self.now);
        let clip = laid.iter().filter(|laid| laid.front && !laid.item.pinned).find_map(|laid| laid.clip);
        clip.map_or(self.shape.insets[0], |clip| clip.y)
    }

    /// 읽는 곳의 것인지 여부.
    fn reads(&self, laid: &Laid) -> bool {
        let beside = laid.rect.x > (RAIL + LIST) * self.shape.density;
        if self.lists { ["record", "day", "row", "section"].contains(&laid.item.id.0) && !beside } else { laid.front }
    }

    /// 읽는 곳의 것 가운데 `id`가 조금이라도 보이는지 여부. 내용이 다 들어가면 밀리지 않는 항목이 되기도 한다.
    fn shows(&self, id: Id) -> bool {
        let (top, end) = (self.top(), self.shape.height - self.shape.insets[2]);
        let laid = self.screen.laid(self.now);
        laid.iter()
            .any(|laid| self.reads(laid) && laid.item.id == id && laid.rect.y < end && laid.rect.y + laid.rect.h > top)
    }

    /// 읽는 글이나 목록에서 가려지지 않고 보이는 것. 위에서부터다.
    fn readable(&self) -> Vec<(Id, Rect)> {
        let (top, bottom) = (self.top(), self.shape.height - self.shape.insets[2]);
        let laid = self.screen.laid(self.now);
        let mut shown: Vec<_> = laid
            .iter()
            .filter(|laid| self.reads(laid) && !laid.item.pinned && laid.rect.h > 0.0)
            .filter(|laid| laid.rect.y + laid.rect.h > top + 1.0 && laid.rect.y < bottom - 1.0)
            .map(|laid| (laid.item.id, laid.rect))
            .collect();
        shown.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
        shown
    }

    /// 맨 앞의 글이나 목록에서 온전히 보이는 글의 줄과, 가려지지 않는 곳의 맨 위에서 그 기준선까지의 거리. 위에서부터이고, `more`만큼
    /// 위와 아래를 더 본다.
    fn lines(&self, more: f32) -> Vec<(f32, String)> {
        let (top, end) = (self.top(), self.shape.height - self.shape.insets[2]);
        let mut all = Vec::new();
        // 화자의 이름은 폭이 좁으면 줄여 적으므로 읽던 글로 찾을 수 없다.
        let words = |laid: &&Laid| laid.front && !laid.item.pinned && laid.item.id.0 != "name";
        for laid in self.screen.laid(self.now).iter().filter(words) {
            let marks = record(|painter| laid.item.draw((laid.item.rect.w, laid.item.rect.h), self.now, painter));
            collect(&marks, (laid.rect.x, laid.rect.y), &mut all);
        }
        all.retain(|(_, y, _)| *y > top + LINE * self.text * self.shape.density * 0.75 - more && *y < end + more);
        all.sort_by(|a, b| (a.1, a.0).partial_cmp(&(b.1, b.0)).expect("a place"));
        all.into_iter().map(|(_, y, text)| (y - top, text.replace([' ', '\n'], ""))).collect()
    }

    fn told(&self, more: f32) -> String {
        self.lines(more).into_iter().map(|(_, text)| text).collect()
    }
}

/// 글의 줄과 그 왼쪽 끝, 기준선.
fn collect(marks: &[Mark], (x, y): (f32, f32), out: &mut Vec<(f32, f32, String)>) {
    for mark in marks {
        match mark {
            Mark::Glyphs { text, range, left, baseline, .. } => {
                out.push((x + left, y + baseline, String::from_utf16_lossy(&text.units()[range.clone()])));
            }
            Mark::Posed { pose, marks, .. } => collect(marks, (x + pose.x, y + pose.y), out),
            _ => {}
        }
    }
}

/// 잘못과 그것이 나온 곳.
#[derive(Default)]
struct Report(BTreeMap<String, Vec<String>>);

impl Report {
    fn add(&mut self, what: String, at: &str) {
        self.0.entry(what).or_default().push(at.to_owned());
    }
}

impl Drop for Report {
    fn drop(&mut self) {
        if !std::thread::panicking() && !self.0.is_empty() {
            let lines = self.0.iter().map(|(what, at)| {
                format!("{what} ({}가지, {})", at.len(), at.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
            });
            panic!("크기를 바꾼 뒤 달라진 것 {}개\n{}", self.0.len(), lines.collect::<Vec<_>>().join("\n"));
        }
    }
}

/// 모든 페이지와 창을 크기를 바꿔 가며 본다. 서로 관계가 없으므로 여러 스레드가 나눠 본다.
fn each(visit: impl Fn(&str, Size, Size, f32, &mut Report, &str) + Sync) {
    let keys = pages(0).map(|(key, ..)| key).into_iter().chain([LISTED]).chain(windows(0).map(|(key, ..)| key));
    let keys: Vec<_> = keys.collect();
    let (next, report) = (AtomicUsize::new(0), Mutex::new(Report::default()));
    let look = || {
        while let Some(key) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
            let mut found = Report::default();
            for (a, b) in TURNS {
                for (from, to) in [(SIZES[a], SIZES[b]), (SIZES[b], SIZES[a])] {
                    for text in TEXTS {
                        let at = format!("{}에서 {}, {text:.1}", from.name, to.name);
                        visit(key, from, to, text, &mut found, &at);
                    }
                }
            }
            report.lock().unwrap().0.append(&mut found.0);
        }
    };
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(1, usize::from) {
            scope.spawn(look);
        }
    });
}

/// 두 화면에서 처음으로 다른 것.
fn unlike(a: &[String], b: &[String]) -> Option<String> {
    let at = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i))?;
    let (a, b) = (a.get(at).map_or("", String::as_str), b.get(at).map_or("", String::as_str));
    let from = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count().saturating_sub(30);
    let cut = |text: &str| {
        let text: String =
            text.chars().skip(text.char_indices().take_while(|(i, _)| *i < from).count()).take(70).collect();
        text
    };
    let id: String = a.chars().take(24).collect();
    Some(format!("{id} [{}] [{}]", cut(a), cut(b)))
}

/// 크기를 바꾼 화면은 처음부터 그 크기로 연 화면과 같고, 되돌리면 처음과 같다.
#[test]
fn a_resized_screen_is_the_same_as_one_opened_at_that_size() {
    each(|key, from, to, text, report, at| {
        // 말하는 동안에는 시각에 따라 그림이 다르다.
        if key == "dictation" {
            return;
        }
        let mut phone = Phone::new(Case::Crowded, from, text, key);
        // 열자마자 적는 창은 적는 칸이 보이게 민다. 그것은 아래의 시험이 본다.
        if phone.shape.typing {
            return;
        }
        let before = phone.seen();
        phone.turn(to);
        let new = Phone::new(Case::Crowded, to, text, key);
        if phone.screen.page_name() != new.screen.page_name() {
            report.add(format!("{key}: 다른 페이지로 바뀜"), at);
        }
        if let Some(other) = unlike(&phone.seen(), &new.seen()) {
            report.add(format!("{key}: 처음부터 그 크기로 연 것과 다름. {other}"), at);
        }
        phone.turn(from);
        if let Some(other) = unlike(&phone.seen(), &before) {
            report.add(format!("{key}: 되돌려도 처음과 다름. {other}"), at);
        }
    });
}

/// 밀어서 읽던 곳이 크기를 바꾼 뒤에도 화면에 있다.
#[test]
fn what_was_being_read_stays_on_the_screen() {
    each(|key, from, to, text, report, at| {
        for part in [0.5, 1.5] {
            let mut phone = Phone::new(Case::Crowded, from, text, key);
            if phone.shape.typing {
                return;
            }
            phone.scroll(phone.shape.height * part);
            phone.settle();
            let Some(&(item, _)) = phone.readable().iter().find(|(_, rect)| rect.y >= phone.top()) else { return };
            // 글은 줄이 다시 나뉘므로 항목이 아니라 적힌 말로 찾는다.
            let prose = ["record", LISTED].contains(&key);
            let near =
                |(at, line): &(f32, String)| *at < LINE * text * phone.shape.density * 5.0 && line.chars().count() >= 8;
            let line = phone.lines(0.0).into_iter().find(near);
            let words: String = line.iter().flat_map(|(_, line)| line.chars().take(8)).filter(|c| *c != '…').collect();
            for (size, what) in [(to, "읽던 곳이 화면에서 벗어남"), (from, "되돌려도 읽던 곳이 화면에 없음")]
            {
                phone.turn(size);
                let stays = match prose {
                    // 머리의 높이가 달라져 읽던 줄이 몇 줄 밀릴 수 있다.
                    true => phone.told(LINE * text * phone.shape.density * 4.0).contains(&words),
                    false => phone.shows(item),
                };
                if !stays {
                    report.add(format!("{key}: {what}"), at);
                }
            }
        }
    });
}

/// 적던 칸이 글과 함께 남아 있고, 키보드에 가리지 않는다.
#[test]
fn what_was_being_typed_stays() {
    each(|key, from, to, text, report, at| {
        let mut phone = Phone::new(Case::Usual, from, text, key);
        let fields: Vec<Id> = phone
            .screen
            .laid(phone.now)
            .iter()
            .filter(|laid| laid.front && laid.item.field.is_some())
            .map(|laid| laid.item.id)
            .collect();
        for field in fields {
            let laid = phone.screen.laid(phone.now);
            let (x, y) =
                laid.iter().find(|laid| laid.front && laid.item.id == field).expect("it is shown").rect.center();
            drop(laid);
            for kind in [TouchKind::Down, TouchKind::Up] {
                phone.screen.touch(Touch { kind, pointer: 0, x, y, at: phone.now });
                phone.now += STEP;
            }
            phone.settle();
            if !phone.shape.typing {
                continue;
            }
            phone.screen.typed("적던글", phone.now);
            phone.settle();
            for (size, back) in [(to, false), (from, true)] {
                phone.turn(size);
                let laid = phone.screen.laid(phone.now);
                let Some(found) = laid.iter().find(|laid| laid.front && laid.item.id == field) else {
                    report.add(format!("{key} {field:?}: 적던 칸이 없어짐"), at);
                    continue;
                };
                let kept = found.item.field.as_ref().is_some_and(|field| field.text == "적던글");
                let end = phone.shape.height - phone.shape.insets[2];
                if !kept {
                    report.add(format!("{key} {field:?}: 적던 글이 없어짐(되돌림 {back})"), at);
                }
                if !phone.shape.typing {
                    report.add(format!("{key} {field:?}: 키보드가 닫힘"), at);
                } else if found.rect.y < phone.shape.insets[0] - 0.5 || found.rect.y + found.rect.h > end + 0.5 {
                    report.add(format!("{key} {field:?}: 적던 칸이 가림"), at);
                }
            }
        }
    });
}

/// 받아쓰는 도중에 바꿔도 받아쓴 글이 남고 계속 듣는다.
#[test]
fn what_was_being_said_stays() {
    for (a, b) in TURNS {
        for (from, to) in [(SIZES[a], SIZES[b]), (SIZES[b], SIZES[a])] {
            for text in TEXTS {
                let mut phone = Phone::new(Case::Usual, from, text, "dictation");
                let talk = |phone: &mut Phone, seconds: u32| {
                    for _ in 0..seconds * 20 {
                        phone.now += STEP;
                        let events = phone.app.tick(FakeCalendar.now() + phone.now.as_millis() as u64);
                        events.into_iter().for_each(|event| phone.screen.apply(event, phone.now));
                        phone.screen.frame(phone.now, &mut phone.stage);
                        phone.screen.take_orders();
                    }
                };
                talk(&mut phone, 8);
                let name = format!("{} -> {} {text}", from.name, to.name);
                let first = "안녕하세요";
                let spoken = |phone: &Phone| phone.told(0.0);
                assert!(spoken(&phone).contains(first) || from.height < 500.0 || text > 1.0, "{name}");
                phone.turn(to);
                assert_eq!(phone.screen.page_name(), PageName::Dictation, "{name}");
                assert!(phone.app.listening(), "{name}");
                let before = spoken(&phone);
                talk(&mut phone, 4);
                assert_ne!(spoken(&phone), before, "{name}: 새로 말한 글이 보이지 않음");
                // 마지막에 말한 글이 막대에 가리지 않고 보인다.
                assert!(phone.readable().iter().any(|(id, _)| ["line", "para", "read"].contains(&id.0)), "{name}");
            }
        }
    }
}

/// 맨 위에 온전히 보이는 것과 그 자리.
fn first(phone: &Phone) -> Option<(Id, f32)> {
    let top = phone.top();
    phone.readable().into_iter().find(|(_, rect)| rect.y >= top).map(|(id, rect)| (id, rect.y))
}

/// 크기를 바꾼 뒤에 민 자리는 다른 까닭으로 다시 배치해도 그대로다.
#[test]
fn scrolling_after_a_turn_is_not_taken_back() {
    each(|key, from, to, text, report, at| {
        for part in [0.5, 1.5] {
            let mut phone = Phone::new(Case::Crowded, from, text, key);
            if phone.shape.typing || key == "dictation" {
                return;
            }
            phone.scroll(phone.shape.height * part);
            phone.settle();
            phone.turn(to);
            for by in [-0.3, 0.4] {
                phone.scroll(phone.shape.height * by);
                phone.settle();
                let was = first(&phone);
                // 크기가 아닌 까닭으로 다시 배치한다.
                phone.cover(true);
                phone.settle();
                phone.cover(false);
                phone.settle();
                let is = first(&phone);
                if was.zip(is).is_some_and(|(a, b)| a.0 != b.0 || (a.1 - b.1).abs() > 1.0) {
                    report.add(format!("{key}: 다시 배치하면 되돌아감"), at);
                }
            }
        }
    });
}

/// 밀고 있거나 던진 도중에 크기가 바뀌어도 이어지고 튀지 않는다.
#[test]
fn a_finger_or_a_fling_goes_on_over_a_turn() {
    each(|key, from, to, text, report, at| {
        for lets_go in [false, true] {
            let mut phone = Phone::new(Case::Crowded, from, text, key);
            if phone.shape.typing || key == "dictation" {
                return;
            }
            phone.shape.reduced = false;
            phone.screen.resize(phone.shape, phone.now);
            phone.scroll(phone.shape.height);
            phone.settle();
            let (x, mut y) = (
                from.width.min(to.width) * 0.5 * phone.shape.density,
                from.height.min(to.height) * 0.7 * phone.shape.density,
            );
            let touch = |phone: &mut Phone, kind, y: f32| {
                phone.now += Time::from_millis(16);
                phone.screen.touch(Touch { kind, pointer: 0, x, y, at: phone.now });
                phone.screen.frame(phone.now, &mut phone.stage);
                phone.screen.take_orders();
            };
            touch(&mut phone, TouchKind::Down, y);
            for _ in 0..6 {
                y -= 12.0 * phone.shape.density;
                touch(&mut phone, TouchKind::Move, y);
            }
            if lets_go {
                touch(&mut phone, TouchKind::Up, y);
            }
            phone.turn_only(to);
            let mut was = phone.readable();
            for step in 0..20 {
                if lets_go {
                    phone.now += Time::from_millis(16);
                    phone.screen.frame(phone.now, &mut phone.stage);
                } else {
                    y -= 4.0 * phone.shape.density;
                    touch(&mut phone, TouchKind::Move, y);
                }
                let is = phone.readable();
                let moved = was.iter().filter_map(|(id, a)| is.iter().find(|(b, _)| b == id).map(|(_, b)| b.y - a.y));
                let most = moved.fold(0.0_f32, |most, by| most.max(by.abs()));
                if most > 60.0 * phone.shape.density
                    || was.len() > 2 && !was.iter().any(|(id, _)| is.iter().any(|(b, _)| b == id))
                {
                    report.add(format!("{key}: 튐 놓음={lets_go} {step}번째 프레임"), &format!("{at} {most}"));
                }
                was = is;
            }
        }
    });
}

/// 보던 기록이 크기가 바뀌는 사이에 없어져도 목록은 그 뒤로 밀린다.
#[test]
fn an_anchor_that_is_gone_is_let_go() {
    let mut wrong = Vec::new();
    for (a, b) in TURNS {
        for (from, to) in [(SIZES[a], SIZES[b]), (SIZES[b], SIZES[a])] {
            let mut phone = Phone::new(Case::Crowded, from, 1.0, "history");
            phone.scroll(phone.shape.height * 1.5);
            phone.settle();
            let Some((id, _)) = first(&phone) else { continue };
            phone.fit(to);
            phone.screen.resize(phone.shape, phone.now);
            // 화면을 그리기 전에 그 기록이 없어진다.
            phone.ask(Command::DeleteRecord(id.1));
            phone.settle();
            let gone = !phone.screen.laid(phone.now).iter().any(|laid| laid.item.id == id);
            let here = phone.readable();
            let step = phone.shape.height * 0.25;
            phone.scroll(step);
            phone.settle();
            let was = first(&phone);
            let there = phone.readable();
            let by = here.iter().find_map(|(id, a)| there.iter().find(|(b, _)| b == id).map(|(_, b)| a.y - b.y));
            if by.is_some_and(|by| (by - step).abs() > 2.0) {
                wrong.push(format!("밀리지 않음 {} {} {step} {by:?} gone={gone}", from.name, to.name));
            }
            phone.cover(true);
            phone.settle();
            phone.cover(false);
            phone.settle();
            let is = first(&phone);
            if was != is {
                wrong.push(format!("{} {} {id:?} gone={gone}: {was:?} {is:?}", from.name, to.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}
