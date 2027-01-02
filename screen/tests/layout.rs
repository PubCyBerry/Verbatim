//! 모든 페이지와 창을 글자 크기와 방향을 바꿔 가며 끝까지 스크롤하고, 멈춘 곳마다 배치가 잘못된 항목을 찾는다.
//!
//! 페이지나 창을 새로 만들면 [`pages`]와 [`windows`]에 넣는 것으로 검사가 시작된다. 넣지 않으면 이 파일이 컴파일되지 않거나
//! `every_page_and_window_is_listed`가 실패한다.
//!
//! 글자의 폭은 [`FakeStage`]의 것이다. 로마자는 글꼴에서 잰 폭으로 재고, 한글은 기기의 글꼴보다 조금 넓게 잡으므로, 여기에서 들어가는 글은 기기에서도 들어간다.

use std::{
    collections::{BTreeMap, BTreeSet},
    panic::resume_unwind,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use verbatim_core::guide::Step;
use verbatim_core::tokens::{BESIDE_LIST, LARGE, LIST, RAIL, WIDE};
use verbatim_core::{
    compare::Compare,
    ipc::Command,
    paint::{Icon, Metrics, Rect, Ruler},
    say::{self, Locale},
    settings::Change,
    sizes::{DEVICES, SIZES, Size, any_density, density, random},
};
use verbatim_screen::{
    Act, Calendar, Grab, Id, Laid, Look, Mark, Next, Order, PageName, Role, Screen, Shape, Time, Touch, TouchKind,
    Widths, Window,
    fake::{FakeCalendar, FakeStage},
    most_text, record,
    sample::{App, Case, pages, windows},
};

const TEXTS: [f32; 3] = [1.0, 1.3, 2.0];
/// 누를 수 있는 것의 가장 작은 크기(dp). docs/standards/design.md의 "부품".
const TOUCHABLE: f32 = 44.0;
/// 글이 이보다 많이 겹치면 읽기 어렵다(dp).
const OVERLAP: f32 = 2.0;
/// 글을 옮겨 영어로도 보는 페이지와 창. 이름은 `sample.rs`의 것이다.
const ENGLISH: &[&str] = &[
    "locale",
    "appearance",
    "segment",
    "speaker",
    "move",
    "more",
    "listed",
    "again",
    "fix",
    "same",
    "alike",
    "ended",
    "trim",
    "shorten",
    "discard",
    "clear",
    "forget",
    "allow-images",
    "license",
    "delete-model",
    "delete-npu",
    "history",
    "dictionary",
    "dictation",
    "record",
    "new-word",
    "word",
    "new-phrase",
    "phrase",
    "home",
    "models",
    "compare",
    "model",
    "writer",
    "settings",
    "gestures",
    "typing",
    "autofill",
    "language",
    "second",
    "keep",
    "ending",
    "hangul",
    "pace",
    "switch",
    "grip",
];
/// 한 줄보다 길어 나눌 수밖에 없는 낱말의 처음. 예시 자료에 일부러 넣었다.
const LONG: &str = "Pneumono";
/// 낱말이 나뉘어도 되는 곳. 받아쓴 글은 말풍선보다 긴 낱말이 있을 수 있다.
const SPOKEN: &str = "para(";
const STEP: Time = Time::from_millis(50);

/// 목록에 없는 크기를 몇 가지 더 볼지. 가장 넘치기 쉬운 글자 크기로만 본다. `SIZES=300 cargo test ...`처럼 늘려 볼 수 있다. 씨앗은 0부터라 언제나 같은 크기를 본다.
const RANDOM: u64 = 10;

/// 검사하는 화면. 길이의 단위는 dp다.
struct View {
    name: String,
    width: f32,
    height: f32,
    insets: [f32; 4],
    /// 1 dp의 px. 없으면 볼 때마다 아무 배율이나 고른다.
    density: Option<f32>,
    /// 이 화면에서 볼 글자 크기.
    texts: &'static [f32],
    /// 화면 키보드의 높이. 기기에서 잰 것이 아니라 대강의 값이다.
    keyboard: f32,
}

fn views() -> &'static [View] {
    static VIEWS: OnceLock<Vec<View>> = OnceLock::new();
    VIEWS.get_or_init(|| {
        let more = std::env::var("SIZES").map_or(RANDOM, |count| count.parse().expect("SIZES is a number"));
        let named = SIZES.iter().map(|size| (size.name.to_owned(), *size, &TEXTS[..]));
        let made = (0..more).map(|seed| (format!("무작위 {seed}"), random(seed), &TEXTS[2..]));
        named
            .chain(made)
            .enumerate()
            .map(|(i, (name, size, texts))| View { texts, ..view(name, size, i % 2 == 1) })
            .collect()
    })
}

/// `buttons`면 시스템 막대가 제스처의 줄이 아니라 버튼 셋이나 작업 표시줄이다.
fn view(name: String, Size { width, height, .. }: Size, buttons: bool) -> View {
    // 화면을 나눈 좁은 창에는 옆에서 가려지는 곳이 없다.
    let wide = width > height && width >= LARGE;
    let insets = match (width.min(height) >= LARGE, buttons) {
        (true, true) => [24.0, 0.0, 56.0, 0.0],
        (true, false) => [24.0, 0.0, 24.0, 0.0],
        // 가로로 들면 카메라 구멍이 왼쪽에, 버튼이 오른쪽에 온다.
        (false, true) if wide => [24.0, 48.0, 0.0, 32.0],
        (false, false) if wide => [24.0, 0.0, 24.0, 32.0],
        (false, true) => [32.0, 0.0, 48.0, 0.0],
        (false, false) => [32.0, 0.0, 24.0, 0.0],
    };
    View {
        name: format!("{name} {width}x{height}"),
        width,
        height,
        insets,
        density: None,
        texts: &TEXTS,
        keyboard: (height * 0.55).min(340.0),
    }
}

/// `key`인 페이지나 창을 볼 언어. 영어는 한국어보다 길어 넘치기 쉽다.
fn locales(key: &str) -> &'static [Locale] {
    if ENGLISH.contains(&key) { &[Locale::Korean, Locale::English] } else { &[Locale::Korean] }
}

/// `case`인 앱. 예시의 기록이 많아 만드는 데 오래 걸리므로 한 번 만든 것을 복사한다.
fn app(case: Case) -> App {
    static MADE: Mutex<BTreeMap<String, App>> = Mutex::new(BTreeMap::new());
    let key = format!("{case:?} {:?}", say::locale());
    MADE.lock().unwrap().entry(key).or_insert_with(|| App::new(case, FakeCalendar.now())).clone()
}

/// 화면과, 앱을 대신하는 것.
struct Phone {
    screen: Screen,
    stage: FakeStage,
    app: App,
    shape: Shape,
    now: Time,
    /// 창이 열려 있는지 여부. 뒤에 있는 페이지는 보지 않는다.
    over: bool,
    /// 처음 만들 때의 상황, 글자 크기, 화면의 크기.
    made: (Case, f32, &'static View),
}

/// 화면에 보이는 글 한 줄.
struct Ink {
    /// 몇 번째로 그렸는지.
    order: usize,
    /// 창이 열려 있을 때 그 뒤에 있는지 여부.
    behind: bool,
    item: String,
    text: String,
    rect: Rect,
    /// 이 줄의 끝에서 둘로 나뉜 로마자 낱말.
    split: Option<String>,
}

impl Phone {
    fn new(case: Case, text: f32, size: &'static View) -> Self {
        // 정해 둔 배율만 보면, 화면의 크기를 설정에서 바꾼 기기에서만 생기는 잘못을 놓친다.
        let seed = (&size.name, text.to_bits(), format!("{case:?}"));
        let density = size.density.unwrap_or_else(|| any_density(seed));
        let shape = Shape {
            width: (size.width * density).round(),
            height: (size.height * density).round(),
            density,
            insets: size.insets.map(|dp| (dp * density).round()),
            typing: false,
            dark: false,
            // 움직이는 모습은 다른 시험이 본다. 여기에서는 멈춘 뒤의 자리만 본다.
            reduced: true,
        };
        let mut phone = Self {
            screen: Screen::new(Box::new(FakeCalendar), shape),
            stage: FakeStage { scale: text.min(most_text(size.width)) * density, exact: true, ..FakeStage::default() },
            app: app(case),
            shape,
            now: Time::ZERO,
            over: false,
            made: (case, text, size),
        };
        for event in phone.app.start() {
            phone.screen.apply(event, phone.now);
        }
        phone.ask(Command::OpenRecord(phone.app.newest()));
        phone
    }

    fn ask(&mut self, command: Command) {
        for event in self.app.ask(command, FakeCalendar.now() + self.now.as_millis() as u64) {
            self.screen.apply(event, self.now);
        }
    }

    /// `time` 동안 화면을 움직인다. `talking`이면 말하는 글이 계속 나온다.
    fn wait(&mut self, time: Time, talking: bool) {
        let end = self.now + time;
        while self.now < end {
            self.now += STEP;
            let mut asked = false;
            if talking {
                for event in self.app.tick(FakeCalendar.now() + self.now.as_millis() as u64) {
                    self.screen.apply(event, self.now);
                }
            }
            let next = self.screen.frame(self.now, &mut self.stage);
            for order in self.screen.take_orders() {
                asked = true;
                match order {
                    Order::Ask(command) => self.ask(command),
                    Order::Measure(texts) => {
                        let widths = texts.into_iter().map(|(letters, face)| {
                            let mut widths = Vec::new();
                            self.stage.widths(&letters, face, &mut widths);
                            Widths { letters, face, widths }
                        });
                        let widths = widths.collect();
                        self.screen.measured(widths, self.now);
                    }
                    Order::Edit(field) => self.type_in(field.is_some()),
                    _ => {}
                }
            }
            // 더 움직이지 않으면 기다려도 같다.
            if !talking && !asked && matches!(next, Next::Rest) {
                return;
            }
        }
    }

    /// 화면 키보드를 열거나 닫는다. 기기에서처럼 입력란이 생기면 열린다.
    fn type_in(&mut self, open: bool) {
        let size = self.made.2;
        self.shape.typing = open;
        self.shape.insets[2] = (if open { size.keyboard } else { size.insets[2] } * self.shape.density).round();
        self.screen.resize(self.shape, self.now);
    }

    /// 키보드에 가려지지 않는 곳의 아래 끝.
    fn bottom(&self) -> f32 {
        self.shape.height - if self.shape.typing { self.shape.insets[2] } else { 0.0 }
    }

    /// 맨 앞에 있는 `id`의 자리. 뒤의 페이지에도 같은 이름이 있을 수 있다. 나란한 목록은 맨 앞이 아니다.
    fn place(&self, id: Id) -> Rect {
        let laid = self.screen.laid(self.now);
        let found = laid.iter().filter(|laid| laid.item.id == id).max_by_key(|laid| laid.front);
        found.unwrap_or_else(|| panic!("no {id:?}")).rect
    }

    /// `id`가 보일 때까지 민 뒤 가운데를 누른다.
    fn tap(&mut self, id: Id) {
        for _ in 0..20 {
            if self.place(id).center().1 < self.bottom() {
                break;
            }
            self.scroll(0.2);
        }
        let (x, y) = self.place(id).center();
        for kind in [TouchKind::Down, TouchKind::Up] {
            self.screen.touch(Touch { kind, pointer: 1, x, y, at: self.now });
            self.wait(STEP, false);
        }
        self.wait(Time::from_secs(1), false);
    }

    fn fields(&self) -> Vec<Id> {
        let laid = self.screen.laid(self.now);
        laid.iter().filter(|laid| laid.item.field.is_some()).map(|laid| laid.item.id).collect()
    }

    /// 보이는 높이의 `part`만큼 위로 민다.
    fn scroll(&mut self, part: f32) {
        self.screen.nudge(self.bottom() * part, self.now);
        self.wait(Time::from_secs(1), false);
    }

    /// 스크롤되는 것이 놓인 자리. 더 스크롤되지 않으면 같다.
    fn position(&self) -> Vec<(String, i32)> {
        let moving = self.screen.laid(self.now).into_iter().filter(|laid| laid.front && !laid.item.pinned);
        moving.map(|laid| (format!("{:?}", laid.item.id), laid.rect.y.round() as i32)).collect()
    }

    /// 지금 보이는 것과, 끝까지 스크롤하며 보이는 것에서 잘못을 모두 찾는다.
    fn faults(&mut self) -> BTreeSet<String> {
        // 글의 끝에서 열리는 페이지도 맨 위부터 본다.
        let mut found = BTreeSet::from_iter(self.check());
        self.scroll(-1000.0);
        found.extend(self.under_bars());
        for _ in 0..400 {
            found.extend(self.check());
            let before = self.position();
            self.scroll(0.6);
            if self.position() == before {
                found.extend(self.unreachable());
                return found;
            }
        }
        panic!("the page never ends");
    }

    fn check(&mut self) -> Vec<String> {
        let density = self.shape.density;
        let mut found = self.tangled();
        let (inks, covers) = self.inks();
        let laid = self.screen.laid(self.now);
        let Shape { width, height, insets, .. } = self.shape;
        let bottom = self.bottom();
        let least = TOUCHABLE * density - 0.5;
        let dp = |px: f32| (px / density).round();
        for Laid { item, rect, .. } in laid.iter().filter(|laid| laid.front || !self.over) {
            let id = name(item.id);
            let pressed = item.act.is_some() || item.hold.is_some() || item.field.is_some();
            // 받아쓴 글처럼 글을 바로 누르는 자리. 화면 낭독기는 따로 적은 항목을 읽는다.
            let spoken = laid.iter().find(|other| {
                let (x, y) = rect.center();
                other.item.for_reader && other.item.node.is_some() && other.rect.contains(x, y)
            });
            let node = item.node.as_ref().or(spoken.and_then(|other| other.item.node.as_ref()));
            let line = item.node.is_none() && node.is_some_and(|node| node.role == Role::Text);
            if pressed && node.is_none_or(|node| node.name.trim().is_empty()) {
                found.push(format!("{id}: 누를 수 있는데 이름이 없음"));
            }
            if pressed && !item.for_reader && !line && (rect.w < least || rect.h < least) {
                found.push(format!("{id}: 누를 자리가 {}x{} dp로 작음", dp(rect.w), dp(rect.h)));
            }
            if !slides(&laid, rect) && (rect.x < -0.5 || rect.x + rect.w > width + 0.5) {
                found.push(format!(
                    "{id}: 가로로 {}~{} dp에 있어 화면({} dp) 밖으로 나감",
                    dp(rect.x),
                    dp(rect.x + rect.w),
                    dp(width)
                ));
            }
            // 뒤를 어둡게 하는 면은 화면을 모두 덮는다.
            let used = (pressed || item.node.is_some()) && rect.h < height;
            // 왼쪽에 붙은 막대는 키보드가 열려도 움직이지 않아 아래쪽이 가려진다.
            let in_rail = width >= WIDE * density && width > height && rect.x + rect.w <= RAIL * density;
            if self.shape.typing && item.pinned && used && !in_rail && rect.y + rect.h > bottom + 0.5 {
                found.push(format!(
                    "{id}: 세로로 {}~{} dp에 있어 키보드({} dp부터)에 가림",
                    dp(rect.y),
                    dp(rect.y + rect.h),
                    dp(bottom)
                ));
            }
            if item.pinned && (rect.y < -0.5 || rect.y + rect.h > height + 0.5) {
                found.push(format!(
                    "{id}: 세로로 {}~{} dp에 있어 화면({} dp) 밖으로 나감",
                    dp(rect.y),
                    dp(rect.y + rect.h),
                    dp(height)
                ));
            }
        }

        for ink in inks.iter().filter(|ink| !ink.behind) {
            let Ink { item, text, rect, .. } = ink;
            let slid = laid.iter().any(|shown| name(shown.item.id) == *item && slides(&laid, &shown.rect));
            let known = format!("{item}: 가로로");
            if !slid
                && !found.iter().any(|fault| fault.starts_with(&known))
                && (rect.x < insets[3] - 0.5 || rect.x + rect.w > width - insets[1] + 0.5)
            {
                found.push(format!(
                    "{item}: 글 \"{text}\"이 가로로 {}~{} dp에 있어 화면 밖으로 나감",
                    dp(rect.x),
                    dp(rect.x + rect.w)
                ));
            }
        }
        for ink in inks.iter().filter(|ink| !ink.behind) {
            if let Some(word) = ink.split.as_ref().filter(|_| !ink.item.starts_with(SPOKEN)) {
                found.push(format!("{}: 낱말 \"{word}\"이 두 줄로 나뉨", ink.item));
            }
        }
        for (i, below) in inks.iter().enumerate() {
            for above in &inks[i + 1..] {
                let shared = overlap(below.rect, above.rect);
                let seen = !below.behind || !above.behind;
                if !seen || shared.w < OVERLAP * density || shared.h < OVERLAP * density {
                    continue;
                }
                let hidden = |(order, cover): &(usize, Rect)| {
                    (below.order..above.order).contains(order) && holds(*cover, shared)
                };
                if !covers.iter().any(hidden) {
                    let (a, b) = (&below.item, &above.item);
                    found.push(format!("{a}, {b}: 글 \"{}\"과 \"{}\"이 겹침", below.text, above.text));
                }
            }
        }
        found
    }

    /// 시스템 막대나 카메라 구멍의 아래에 들어간 누를 것. 스크롤되는 것은 맨 위에 있을 때만 본다.
    fn under_bars(&self) -> BTreeSet<String> {
        let Shape { width, height, insets: [top, right, bottom, left], .. } = self.shape;
        let laid = self.screen.laid(self.now);
        let pressed = laid.iter().filter(|laid| laid.front && laid.item.act.is_some() && laid.rect.h < height);
        let hidden = pressed.filter(|Laid { item, rect, .. }| {
            let down = item.pinned && rect.y + rect.h > height - bottom + 0.5;
            rect.y < top - 0.5 || down || rect.x < left - 0.5 || (rect.x + rect.w > width - right + 0.5)
        });
        hidden
            .filter(|one| !slides(&laid, &one.rect))
            .map(|one| format!("{}: 시스템 막대의 아래에 들어감", name(one.item.id)))
            .collect()
    }

    /// 함께 있는 누를 것끼리 겹친 곳. 줄 안의 버튼처럼 하나가 다른 하나에 들어 있는 것은 괜찮다.
    fn tangled(&self) -> Vec<String> {
        let density = self.shape.density;
        let laid = self.screen.laid(self.now);
        let pressed = |laid: &&Laid| {
            laid.front && laid.item.act.is_some() && !laid.item.for_reader && laid.rect.h < self.shape.height
        };
        let pressed: Vec<_> = laid.iter().filter(pressed).collect();
        let mut found = Vec::new();
        for (i, a) in pressed.iter().enumerate() {
            for b in &pressed[i + 1..] {
                let shared = overlap(a.rect, b.rect);
                let apart = shared.w < OVERLAP * density || shared.h < OVERLAP * density;
                if !apart && a.item.pinned == b.item.pinned && !holds(a.rect, b.rect) && !holds(b.rect, a.rect) {
                    found.push(format!("{}, {}: 누르는 곳이 겹침", name(a.item.id), name(b.item.id)));
                }
            }
        }
        found
    }

    /// 끝까지 스크롤해도 화면 아래에 남은 것.
    fn unreachable(&self) -> Vec<String> {
        let end = self.shape.height - self.shape.insets[2];
        let below = |laid: &Laid| laid.front && !laid.item.pinned && laid.rect.y + laid.rect.h > end + 0.5;
        let laid = self.screen.laid(self.now);
        laid.iter()
            .filter(|laid| below(laid))
            .map(|laid| format!("{}: 끝까지 스크롤해도 화면 아래로 나감", name(laid.item.id)))
            .collect()
    }

    /// 화면에 그린 글과, 뒤의 것을 가리는 불투명한 면. 둘 다 그린 차례대로 있다.
    fn inks(&mut self) -> (Vec<Ink>, Vec<(usize, Rect)>) {
        let (mut inks, mut covers, mut order) = (Vec::new(), Vec::new(), 0);
        let screen = Rect::new(0.0, 0.0, self.shape.width, self.shape.height);
        for Laid { item, rect, clip, front } in self.screen.laid(self.now) {
            let size = (item.rect.w, item.rect.h);
            let marks = record(|painter| item.draw(size, self.now, painter));
            // 층의 밖으로 나간 그림은 잘린다.
            let own = Rect::new(rect.x, rect.y, rect.w, rect.h).inset(-item.bleed);
            let seen = clip.map_or(own, |clip| overlap(own, clip));
            let mut flat = Vec::new();
            flatten(&marks, (rect.x, rect.y, 1.0), None, &mut flat);
            let starts = flat.iter().filter_map(|(mark, ..)| match mark {
                Mark::Glyphs { text, range, .. } => Some((text.clone(), range.start)),
                _ => None,
            });
            let flat_lines: Vec<_> = starts.collect();
            for (mark, (x, y, scale), within) in flat {
                order += 1;
                let place =
                    |rect: Rect| Rect::new(x + rect.x * scale, y + rect.y * scale, rect.w * scale, rect.h * scale);
                match mark {
                    Mark::Fill { rect, color, .. } | Mark::Raised { rect, color, .. } if color.0 >> 24 == 0xff => {
                        let rect = within.map_or(place(*rect), |within| overlap(place(*rect), within));
                        covers.push((order, overlap(rect, seen)));
                    }
                    Mark::Glyphs { text, range, left, baseline, face, color } if color.0 >> 24 > 0 => {
                        let mut widths = Vec::new();
                        self.stage.widths(text, *face, &mut widths);
                        let em = self.stage.metrics(*face).em;
                        let wide = widths[range.clone()].iter().sum();
                        // 글자가 실제로 차지하는 높이. 줄의 높이로 보면 붙어 있는 두 줄이 겹친다.
                        let rect = place(Rect::new(*left, baseline - em * 0.75, wide, em * 0.9));
                        let rect = within.map_or(rect, |within| overlap(rect, within));
                        // 창의 안쪽처럼 스크롤되는 자리의 밖은 보이지 않는다.
                        let rect = clip.map_or(rect, |clip| overlap(rect, Rect { x: rect.x, w: rect.w, ..clip }));
                        // 줄임표로 줄인 글은 나머지를 그리지 않는다.
                        let goes_on = flat_lines.contains(&(text.clone(), range.end));
                        let split =
                            split_word(text.units(), range.end).filter(|word| goes_on && !word.starts_with(LONG));
                        let text = short(&text.units()[range.clone()]);
                        // 세로로 스크롤되어 보이지 않는 글은 지나간다.
                        if text.trim().is_empty() || !touches(overlap(rect, seen), screen) {
                            continue;
                        }
                        inks.push(Ink { order, behind: self.over && !front, item: name(item.id), text, rect, split });
                    }
                    Mark::Block { text, width, at, face, .. } => {
                        let high = self.stage.block(text, *width, *face).height;
                        let Metrics { em, baseline, .. } = self.stage.metrics(*face);
                        // 첫 줄과 마지막 줄에서 글자가 없는 곳을 뺀다.
                        let blank = (baseline - em * 0.75) * 2.0;
                        let rect = place(Rect::new(at.0, at.1 + blank / 2.0, *width, high - blank));
                        let text = short(text.units());
                        inks.push(Ink {
                            order,
                            behind: self.over && !front,
                            item: name(item.id),
                            text,
                            rect,
                            split: None,
                        });
                    }
                    _ => {}
                }
            }
        }
        (inks, covers)
    }
}

/// 알아볼 만큼만 남긴 글.
/// `at`에서 줄을 나눌 때 가운데가 잘린 로마자 낱말.
fn split_word(units: &[u16], at: usize) -> Option<String> {
    let letter = |unit: &&u16| u8::try_from(**unit).is_ok_and(|unit| unit.is_ascii_alphabetic());
    let (before, after) = units.split_at(at);
    let (head, tail) = (before.iter().rev().take_while(letter).count(), after.iter().take_while(letter).count());
    // 파일의 경로나 `self_attn.k_proj` 같은 이름은 띄운 곳이 없어 어디에서든 나뉜다.
    let space = |unit: &&u16| **unit != 0x20 && **unit != 0x0a;
    let whole = before.iter().rev().take_while(space).chain(after.iter().take_while(space));
    let path = whole.into_iter().any(|unit| b"/_".map(u16::from).contains(unit));
    (head > 0 && tail > 0 && !path).then(|| String::from_utf16_lossy(&units[at - head..at + tail]))
}

fn short(units: &[u16]) -> String {
    let text = String::from_utf16_lossy(units);
    match text.char_indices().nth(16) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// 괄호 안의 번호와 따옴표 안의 글을 뺀 것.
fn unnumbered(line: &str) -> String {
    let (mut out, mut quoted) = (String::new(), false);
    for c in line.chars() {
        quoted ^= c == '"';
        if !quoted && !c.is_ascii_digit() {
            out.push(c);
        }
    }
    out
}

fn name(id: Id) -> String {
    format!("{}({})", id.0, id.1)
}

/// 옆으로 미는 줄 안에 있는지 여부. 그런 것은 화면 밖에 있어도 밀어서 볼 수 있다.
fn slides(laid: &[Laid], rect: &Rect) -> bool {
    let (_, y) = rect.center();
    laid.iter().any(|row| row.item.grab == Grab::Across && (row.rect.y..row.rect.y + row.rect.h).contains(&y))
}

type Place = (f32, f32, f32);

/// 묶어서 옮긴 것을 풀어 화면의 자리와 함께 늘어놓는다.
fn flatten<'a>(marks: &'a [Mark], at: Place, within: Option<Rect>, out: &mut Vec<(&'a Mark, Place, Option<Rect>)>) {
    let (x, y, scale) = at;
    for mark in marks {
        let Mark::Posed { pose, clip, marks } = mark else {
            out.push((mark, at, within));
            continue;
        };
        if pose.alpha <= 0.05 {
            continue;
        }
        let clip = clip.map(|clip| Rect::new(x + clip.x * scale, y + clip.y * scale, clip.w * scale, clip.h * scale));
        let within = match (within, clip) {
            (Some(a), Some(b)) => Some(overlap(a, b)),
            (a, b) => a.or(b),
        };
        let shift = |by: f32, pivot: f32| (by + pivot * (1.0 - pose.scale)) * scale;
        let at = (x + shift(pose.x, pose.pivot.0), y + shift(pose.y, pose.pivot.1), scale * pose.scale);
        flatten(marks, at, within, out);
    }
}

fn overlap(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (right, bottom) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
}

fn touches(a: Rect, b: Rect) -> bool {
    let shared = overlap(a, b);
    shared.w > 0.0 && shared.h > 0.0
}

fn holds(outer: Rect, inner: Rect) -> bool {
    let near = overlap(outer, inner);
    near.w >= inner.w - 1.0 && near.h >= inner.h - 1.0
}

/// 찾은 잘못과, 그것이 나온 모양. 목록의 줄처럼 번호만 다른 항목의 잘못은 하나로 센다.
#[derive(Default)]
struct Report(BTreeMap<String, Fault>);

struct Fault {
    /// 처음 찾은 것.
    line: String,
    /// 상황과 언어마다 방향과 글자 크기.
    shapes: BTreeMap<String, BTreeSet<String>>,
}

impl Fault {
    fn describe(&self) -> String {
        let shapes = self.shapes.iter().map(|(case, shapes)| {
            let some: Vec<_> = shapes.iter().take(4).map(String::as_str).collect();
            format!("{case} {}가지, {}", shapes.len(), some.join(", "))
        });
        format!("{} ({})", self.line, shapes.collect::<Vec<_>>().join(" / "))
    }
}

impl Report {
    /// 언어, 글자 크기, 방향마다 `visit`이 찾은 잘못을 모은다. 같은 잘못은 한 줄로 모은다.
    ///
    /// 모양마다 화면을 새로 만들어 서로 관계가 없으므로 여러 스레드가 나눠 본다.
    fn sweep(
        &mut self,
        place: &str,
        case: Case,
        views: &'static [View],
        visit: impl Fn(&mut Phone) -> BTreeSet<String> + Sync,
    ) {
        let shapes = views.iter().flat_map(|size| size.texts.iter().map(move |&text| (size, text)));
        let shapes: Vec<_> =
            shapes.flat_map(|(size, text)| locales(place).iter().map(move |&l| (size, text, l))).collect();
        self.look(place, case, shapes, visit);
    }

    /// 화면의 크기, 글자 크기, 언어마다 본다.
    fn look(
        &mut self,
        place: &str,
        case: Case,
        shapes: Vec<(&'static View, f32, Locale)>,
        visit: impl Fn(&mut Phone) -> BTreeSet<String> + Sync,
    ) {
        let title = Case::ALL.iter().find(|(.., other)| *other == case).unwrap().1;
        let next = AtomicUsize::new(0);
        let look = || {
            let mut found = Vec::new();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(&(size, text, locale)) = shapes.get(at) else { return found };
                found.push((at, say::within(locale, || visit(&mut Phone::new(case, text, size)))));
            }
        };
        let mut found: Vec<_> = thread::scope(|scope| {
            let threads = thread::available_parallelism().map_or(1, usize::from).min(shapes.len());
            let running: Vec<_> = (0..threads).map(|_| scope.spawn(look)).collect();
            running.into_iter().flat_map(|thread| thread.join().unwrap_or_else(|panic| resume_unwind(panic))).collect()
        });
        found.sort_by_key(|(at, _)| *at);
        for (at, faults) in found {
            let (size, text, locale) = shapes[at];
            let title = if locale == Locale::Korean { title.to_owned() } else { format!("{title}, {locale:?}") };
            for fault in faults {
                let line = format!("{place}: {fault}");
                let fault = self.0.entry(unnumbered(&line)).or_insert_with(|| Fault { line, shapes: BTreeMap::new() });
                fault.shapes.entry(title.clone()).or_default().insert(format!("{} {text:.1}", size.name));
            }
        }
    }
}

impl Drop for Report {
    fn drop(&mut self) {
        if !std::thread::panicking() && !self.0.is_empty() {
            let lines = self.0.values().map(Fault::describe);
            panic!("배치가 잘못된 것 {}개\n{}", self.0.len(), lines.collect::<Vec<_>>().join("\n"));
        }
    }
}

/// `key`인 페이지나, 기록 위에 `key`인 창을 연다.
fn open(phone: &mut Phone, key: &str) {
    let record = phone.app.newest();
    if let Some((.., page)) = pages(record).into_iter().find(|(other, ..)| *other == key) {
        if page == PageName::Dictation {
            phone.ask(Command::Start { resume: false });
        }
        phone.screen.go(Act::Open(page), phone.now);
        if page == PageName::Dictation {
            phone.wait(Time::from_secs(12), true);
        }
        if page == PageName::Compare {
            // 들어올 때 남아 있던 것을 지우므로 연 뒤에 말한다.
            phone.wait(Time::from_secs(1), false);
            phone.ask(Command::Compare(Compare::Listen));
            phone.ask(Command::Compare(Compare::Done));
        }
    } else {
        let (.., window) = windows(record).into_iter().find(|(other, ..)| *other == key).unwrap();
        phone.screen.go(Act::Open(PageName::Record(record)), phone.now);
        phone.screen.go(Act::Show(window), phone.now);
        phone.over = true;
    }
    phone.wait(Time::from_secs(2), false);
}

/// 상황마다 `key`를 볼 크기. 앞에서 보지 않은 항목이 있는 상황은 모든 크기에서, 나머지는 휴대폰에서만 본다. 상황이 달라도 내용은 거의 같다.
fn cases(key: &str, seen: &mut BTreeSet<String>) -> Vec<(Case, &'static [View])> {
    let phone = &views()[4..5];
    let mut told = |case| {
        let mut shown = Phone::new(case, 1.0, &phone[0]);
        open(&mut shown, key);
        let mut fresh = false;
        for _ in 0..400 {
            let before = shown.position();
            for Laid { item, front, .. } in shown.screen.laid(shown.now) {
                if !front && shown.over {
                    continue;
                }
                let marks = record(|painter| item.draw((item.rect.w, item.rect.h), shown.now, painter));
                let mut flat = Vec::new();
                flatten(&marks, (0.0, 0.0, 1.0), None, &mut flat);
                let texts: String = flat
                    .iter()
                    .filter_map(|(mark, ..)| match mark {
                        Mark::Glyphs { text, .. } => Some(String::from_utf16_lossy(text.units())),
                        _ => None,
                    })
                    .collect();
                // 받는 중의 수처럼 숫자만 다른 것은 같은 것으로 본다.
                fresh |= seen.insert(format!("{} {}", item.id.0, unnumbered(&texts)));
            }
            shown.scroll(0.6);
            if shown.position() == before {
                break;
            }
        }
        fresh
    };
    Case::ALL.map(|(.., case)| (case, if told(case) { views() } else { phone })).into()
}

#[test]
fn every_page_fits() {
    let (mut report, mut seen) = (Report::default(), BTreeSet::new());
    for (key, ..) in pages(0) {
        for (case, views) in cases(key, &mut seen) {
            report.sweep(key, case, views, |phone| {
                open(phone, key);
                assert!(!phone.inks().0.is_empty(), "{key}: 글이 하나도 없음");
                phone.aligned().into_iter().chain(phone.faults()).collect()
            });
        }
    }
}

#[test]
fn every_window_fits() {
    let (mut report, mut seen) = (Report::default(), BTreeSet::new());
    for (key, ..) in windows(0) {
        for (case, views) in cases(key, &mut seen) {
            report.sweep(key, case, views, |phone| {
                open(phone, key);
                phone.aligned().into_iter().chain(phone.faults()).collect()
            });
        }
    }
}

/// 기기 17종에서 화면의 크기를 설정에서 바꿔 가며 모든 페이지와 창을 본다. 기기와 방향마다 크기 하나를 고르고, 페이지마다 다른 크기를 고른다.
#[test]
fn everything_fits_at_any_display_size() {
    static VIEWS: OnceLock<Vec<View>> = OnceLock::new();
    const STEPS: usize = 21;
    let views = VIEWS.get_or_init(|| {
        let made = DEVICES.into_iter().flat_map(|(short, long, dpi)| {
            (0..STEPS).flat_map(move |step| {
                [(short, long), (long, short)].map(|(width, height)| {
                    let percent = 85 + step as u32 * 3;
                    let dp = density(dpi, percent);
                    let size = Size { name: "", width: width / dp, height: height / dp };
                    let name = format!("{width}x{height} {dpi}dpi {percent}%");
                    View { density: Some(dp), ..view(name, size, step % 2 == 1) }
                })
            })
        });
        made.collect()
    });
    let mut report = Report::default();
    let keys = pages(0).map(|(key, ..)| key).into_iter().chain(windows(0).map(|(key, ..)| key));
    for (i, key) in keys.enumerate() {
        let case = if i % 2 == 0 { Case::Crowded } else { Case::Usual };
        let some = (0..DEVICES.len() * 2).map(|at| &views[(at / 2 * STEPS + (i * 5 + at * 2) % STEPS) * 2 + at % 2]);
        report.look(key, case, some.map(|size| (size, TEXTS[i % 3], locales(key)[0])).collect(), |phone| {
            open(phone, key);
            phone.aligned().into_iter().chain(phone.faults()).collect()
        });
    }
}

/// 입력란을 하나씩 눌러 키보드를 열고, 적는 칸과 나머지가 키보드의 위에 있는지 본다.
#[test]
fn everything_fits_above_the_keyboard() {
    let mut report = Report::default();
    let keys = pages(0).map(|(key, ..)| key).into_iter().chain(windows(0).map(|(key, ..)| key));
    for key in keys {
        for case in [Case::Usual, Case::Crowded] {
            // 누르면 입력란이 나오는 버튼이 있는 페이지.
            let button = (key == "history").then_some(Id::one("search"));
            let show = |phone: &mut Phone| {
                open(phone, key);
                if let Some(button) = button {
                    phone.tap(button);
                }
            };
            // 입력란은 화면의 크기와 상관없이 있거나 없다.
            let mut phone = Phone::new(case, 1.0, &views()[4]);
            show(&mut phone);
            if button.is_none() && phone.fields().is_empty() {
                continue;
            }
            report.sweep(key, case, views(), |phone| {
                show(phone);
                let mut found = BTreeSet::new();
                assert!(button.is_none() || !phone.fields().is_empty(), "{key}: 입력란이 나오지 않음");
                for field in phone.fields() {
                    // 앞의 칸을 검사하며 민 화면을 이어 쓰지 않는다.
                    let (case, text, size) = phone.made;
                    *phone = Phone::new(case, text, size);
                    show(phone);
                    phone.tap(field);
                    if !phone.shape.typing {
                        found.insert(format!("{}: 눌러도 키보드가 열리지 않음", name(field)));
                        continue;
                    }
                    let rect = phone.place(field);
                    if rect.y < phone.shape.insets[0] - 0.5 || rect.y + rect.h > phone.bottom() + 0.5 {
                        let (top, end, bottom) = (
                            rect.y / phone.shape.density,
                            (rect.y + rect.h) / phone.shape.density,
                            phone.bottom() / phone.shape.density,
                        );
                        found.insert(format!(
                            "{}: 적는 칸이 세로로 {top:.0}~{end:.0} dp에 있어 보이지 않음(키보드는 {bottom:.0} dp부터)",
                            name(field)
                        ));
                    }
                    phone.screen.typed("회의", phone.now);
                    phone.wait(Time::from_secs(1), false);
                    found.extend(phone.faults());
                }
                found
            });
        }
    }
}

/// 왼쪽 끝과 오른쪽 끝에서 이만큼 안에 있으면 그 끝에 맞추려던 것으로 본다(dp).
const NEAR: f32 = 6.0;

/// 끝에 맞추지 않은 것. 까닭은 `docs/standards/design.md`의 "정렬"에 있다.
const APART: [&str; 8] = ["week", "weekdays", "days", "switch", "slider", "said", "caret", "caret-left"];

/// 글의 길이를 따라 놓여 오른쪽 끝에는 맞추지 않는 것.
const LOOSE: [&str; 4] = ["sort", "only", "lesson", "phrase"];

impl Phone {
    /// 줄, 묶음, 버튼의 끝과 가운데가 맞지 않는 것.
    fn aligned(&mut self) -> BTreeSet<String> {
        self.ragged().into_iter().chain(self.off_center()).collect()
    }

    /// 줄과 묶음의 끝에서 조금 벗어난 그림, 면, 글의 처음.
    fn ragged(&mut self) -> BTreeSet<String> {
        let density = self.shape.density;
        let mut found = BTreeSet::new();
        let shown = self.screen.laid(self.now);
        let laid: Vec<_> = shown.iter().filter(|laid| laid.front && !laid.item.pinned).collect();
        // 내용의 양쪽 끝은 첫 묶음에서 읽고, 묶음이 없으면 제목에서 읽는다. 하위 페이지의 제목은 뒤로 버튼의 옆에서 시작한다.
        let first = |kinds: &[&str]| laid.iter().find(|laid| kinds.contains(&laid.item.id.0));
        let Some(column) = first(&["group"]).or_else(|| first(&["heading", "title"])) else { return found };
        let left = column.rect.x;
        let Shape { width, insets, .. } = self.shape;
        // 창의 제목과 묶음은 내용의 폭을 다 쓴다. 가려지는 폭이 왼쪽과 오른쪽에서 다르면 여백도 다르다.
        let right = match column.item.id.0 {
            "title" | "group" if self.over => left + column.rect.w,
            _ => width + insets[3] - insets[1] - left,
        };
        for Laid { item, rect, .. } in laid.iter().filter(|laid| !APART.contains(&laid.item.id.0)) {
            let size = (item.rect.w, item.rect.h);
            let marks = record(|painter| item.draw(size, self.now, painter));
            let mut flat = Vec::new();
            flatten(&marks, (rect.x, rect.y, 1.0), None, &mut flat);
            // 원의 가운데에 적는 글자는 끝에 맞추지 않는다.
            let mut round: Option<Rect> = None;
            for (mark, (x, _, scale), _) in flat {
                if let Mark::Fill { rect, .. } = mark {
                    round = Some(*rect).filter(|rect| rect.w == rect.h);
                }
                let (what, from, to) = match mark {
                    Mark::Icon { icon, center, size, turn: 0.0, .. } => {
                        let (ink, unit) = (icon.ink(), size / Icon::BOX);
                        let from = center.0 + (ink.x - Icon::BOX / 2.0) * unit;
                        // 줄마다 앞에 놓는 그림은 모양이 달라도 가운데가 한 줄에 오게, 네모를 왼쪽 끝에 맞춘다.
                        let column = (x + (center.0 - size / 2.0) * scale - left).abs() < 1.0;
                        (format!("{icon:?}"), if column { left - x } else { from }, Some(from + ink.w * unit))
                    }
                    // 글의 뒤에 놓는 표지처럼 좁은 면은 오른쪽 끝에 맞추려던 것이 아니다.
                    Mark::Fill { rect, .. } => {
                        let wide = rect.w > (right - left) / 2.0;
                        ("면".to_owned(), rect.x, wide.then_some(rect.x + rect.w))
                    }
                    // 오른쪽에서 왼쪽으로 쓰는 글은 오른쪽 끝에서 시작하고, 넘치면 왼쪽 끝에 말줄임표가 온다.
                    Mark::Glyphs { left, .. } if round.is_some_and(|rect| (rect.x..rect.x + rect.w).contains(left)) => {
                        continue;
                    }
                    Mark::Glyphs { text, range, left, .. } if !text.leftward() && text.units() != [0x2026] => {
                        (short(&text.units()[range.clone()]), *left, None)
                    }
                    _ => continue,
                };
                let mut look = |side: &str, at: f32, edge: f32| {
                    let off = (at - edge).abs();
                    if off > (0.6 * density).max(1.5) && off < NEAR * density {
                        found.insert(format!(
                            "{}: \"{what}\"의 {side} 끝이 {:.1} dp 벗어남",
                            name(item.id),
                            off / density
                        ));
                    }
                };
                look("왼쪽", x + from * scale, left);
                if let Some(to) = to.filter(|_| !LOOSE.contains(&item.id.0)) {
                    look("오른쪽", x + to * scale, right);
                }
            }
        }
        found
    }

    /// 글이 한 줄만 있는 둥근 면에서, 글의 줄이 면의 가운데에 있지 않은 것.
    fn off_center(&mut self) -> BTreeSet<String> {
        let density = self.shape.density;
        let mut found = BTreeSet::new();
        for Laid { item, rect, .. } in self.screen.laid(self.now) {
            let Look::Marks(marks) = &item.look else { continue };
            let mut flat = Vec::new();
            flatten(marks, (rect.x, rect.y, 1.0), None, &mut flat);
            let mut fills = flat.iter().filter_map(|(mark, ..)| match mark {
                Mark::Fill { rect, radius, .. } if *radius > rect.h * 0.45 && rect.h > 14.0 * density => Some(*rect),
                _ => None,
            });
            let mut texts = flat.iter().filter_map(|(mark, ..)| match mark {
                Mark::Glyphs { baseline, face, .. } => Some((*baseline, *face)),
                _ => None,
            });
            let (Some(fill), None, Some((baseline, face)), None) =
                (fills.next(), fills.next(), texts.next(), texts.next())
            else {
                continue;
            };
            let Metrics { line, baseline: down, .. } = self.stage.metrics(face);
            let off = baseline - down + line / 2.0 - fill.center().1;
            if off.abs() > 1.0 {
                found.insert(format!("{}: 글이 면의 가운데에서 {:.1} dp 벗어남", name(item.id), off / density));
            }
        }
        found
    }
}

/// 아래에서 올라오는 창, 가운데에 뜨는 창, 알림은 왼쪽의 막대를 뺀 나머지의 가운데에 있다. 뒤에 있는 내용도 그렇다.
#[test]
fn what_opens_over_a_page_is_in_the_middle_of_it() {
    for view in views() {
        let large = view.width.min(view.height) >= LARGE;
        let bar = if large && view.width >= WIDE && view.width > view.height { RAIL } else { 0.0 };
        let middle = (bar + view.width) / 2.0;
        for (key, id) in [("more", "panel"), ("delete-model", "card")] {
            let mut phone = Phone::new(Case::Usual, 1.0, view);
            open(&mut phone, key);
            let center = phone.place(Id::one(id)).center().0 / phone.shape.density;
            assert!((center - middle).abs() < 1.0, "{} {key}: {center}, not {middle}", view.name);
        }
    }
}

/// 뒤로 버튼은 어느 페이지에서나 같은 자리에 있고 모양이 같다.
#[test]
fn the_back_button_never_moves() {
    for size in views() {
        let places: Vec<_> = ["models", "compare", "gestures", "typing", "record", "dictation"]
            .map(|key| {
                let mut phone = Phone::new(Case::Usual, 1.0, size);
                open(&mut phone, key);
                (key, phone.place(Id::one("back")))
            })
            .into();
        for (key, rect) in &places[1..] {
            assert_eq!(*rect, places[0].1, "{} {key}", size.name);
        }
    }
}

/// 태블릿에서는 모든 페이지의 글이 같은 폭 안에 있어야 한다. 홈과 사전은 두 열이 들어가면 두 열의 폭을 쓴다. 전화기에서는 화면의 폭을 다 쓴다. 왼쪽에 막대가 있으면 그 나머지에서 가운데다.
#[test]
fn large_screens_keep_the_words_in_a_column() {
    for size in views() {
        let large = size.width.min(size.height) >= LARGE;
        for (key, ..) in pages(0) {
            let bar =
                if large && size.width >= WIDE && size.width > size.height && key != "shortcut" { RAIL } else { 0.0 };
            let whole = size.width - size.insets[1] - size.insets[3] - bar - 40.0;
            // 기록과 설정의 목록은 왼쪽 끝에 붙고 그 오른쪽에 고른 것이 펼쳐진다.
            let lists = large && ["history", "settings"].contains(&key) && whole + 40.0 - LIST >= BESIDE_LIST;
            let whole = if lists { LIST - 40.0 } else { whole };
            let end = if lists { size.insets[3] + bar + LIST } else { size.width };
            let twice = ["home", "dictionary"].contains(&key) && whole >= 712.0;
            let width = if large { whole.min(if twice { 1272.0 } else { 620.0 }) } else { whole };
            let left = size.insets[3] + bar + 20.0 + (whole - width) / 2.0;
            let mut phone = Phone::new(Case::Usual, 1.0, size);
            open(&mut phone, key);
            let density = phone.shape.density;
            let (inks, _) = phone.inks();
            let laid = phone.screen.laid(phone.now);
            // 화자의 줄처럼 옆으로 미는 것은 폭을 넘어도 된다.
            for ink in inks
                .iter()
                .filter(|ink| (bar * density..end * density).contains(&ink.rect.x) && !slides(&laid, &ink.rect))
            {
                let (from, to) = (ink.rect.x / density, (ink.rect.x + ink.rect.w) / density);
                let name = format!("{} {key} {}: {:?} {from}~{to}", size.name, ink.item, ink.text);
                // 아래의 막대는 두 면에 걸친다.
                if lists && ink.item.starts_with("tab(") {
                    continue;
                }
                // 홈의 큰 숫자는 칠해지는 자리를 맞추려고 조금 왼쪽에서 시작한다.
                let near = if ink.item.starts_with("week(") { 2.0 } else { (1.5 / density).max(0.5) };
                assert!(from >= left - near && to <= left + width + near, "{name} is outside {left}~{}", left + width);
            }
        }
    }
}

/// 열어 둔 화면에서 언어를 바꾸면, 처음부터 그 언어로 연 화면과 글이 같아야 한다. 만들어 둔 글을 다시 만들지 않으면 앞의 언어가 남는다.
#[test]
fn an_open_page_follows_the_chosen_language() {
    let texts = |phone: &mut Phone| phone.inks().0.into_iter().map(|ink| (ink.item, ink.text)).collect::<BTreeSet<_>>();
    let choose = |phone: &mut Phone| {
        phone.ask(Command::Change(Change::Locale(Some(Locale::English))));
        phone.wait(Time::from_secs(2), false);
    };
    // 말하는 동안 글이 자라는 페이지와, 모델마다 받아쓰는 페이지는 두 화면의 때가 다르다.
    for (key, ..) in pages(0).into_iter().filter(|(key, ..)| !["dictation", "compare"].contains(key)) {
        let made = |key| {
            let mut phone = Phone::new(Case::Crowded, 1.0, &views()[4]);
            open(&mut phone, key);
            phone
        };
        let mut open_one = say::within(Locale::Korean, || made(key));
        let before = say::within(Locale::Korean, || texts(&mut open_one));
        let (turned, fresh) = say::within(Locale::English, || {
            choose(&mut open_one);
            let mut fresh = made(key);
            choose(&mut fresh);
            (texts(&mut open_one), texts(&mut fresh))
        });
        assert_eq!(turned, fresh, "{key}");
        assert_ne!(before, turned, "{key}");
    }
}

/// 자판을 나누는 설정은 나눌 수 있는 화면에만 나온다.
#[test]
fn only_large_screens_offer_to_split_the_keyboard() {
    for size in views() {
        let mut phone = Phone::new(Case::Usual, 1.0, size);
        open(&mut phone, "typing");
        let count = phone.inks().0.iter().filter(|ink| ink.text == "분할 키보드").count();
        let expected = if size.width.min(size.height) < LARGE { 0 } else { 1 };
        assert_eq!(count, expected, "{}", size.name);
        // 켜 둔 채 앱을 좁은 창으로 띄워도 끌 수 있다.
        phone.ask(Command::Change(Change::Split([true, false])));
        phone.wait(Time::from_secs(1), false);
        assert!(phone.inks().0.iter().any(|ink| ink.text == "분할 키보드"), "{}", size.name);
    }
}

#[test]
fn every_page_and_window_is_listed() {
    // 종류를 더하면 여기에서 컴파일되지 않는다. 번호를 잇고 `sample.rs`의 목록에도 넣는다.
    let page = |page: &PageName| match page {
        PageName::Home => 0,
        PageName::History => 1,
        PageName::Dictionary => 2,
        PageName::Settings => 3,
        PageName::Models => 4,
        PageName::Dictation => 6,
        PageName::Record(_) => 7,
        PageName::Gestures => 8,
        PageName::Compare => 9,
        PageName::Typing => 10,
        PageName::Autofill => 5,
        PageName::People => 14,
        PageName::Shortcut => 11,
        PageName::Writers => 12,
        PageName::About => 13,
    };
    let window = |window: &Window| match window {
        Window::Segment { .. } => 0,
        Window::SpeakerName { .. } => 1,
        Window::Word(None) => 2,
        Window::Word(Some(_)) => 3,
        Window::Language => 4,
        Window::Keep => 5,
        Window::Model(_) => 6,
        Window::Discard => 7,
        Window::ClearRecords => 8,
        Window::ForgetWords => 9,
        Window::DeleteModel(_) | Window::DeleteNpu(_) => 10,
        Window::Hangul => 11,
        Window::Pace => 12,
        Window::AllowNotifications(_) => 13,
        Window::Switch => 14,
        Window::License => 15,
        Window::Phrase(None) => 16,
        Window::Phrase(Some(_)) => 17,
        Window::Fix(_) => 21,
        Window::Alike(_) => 22,
        Window::Shorten(_) => 18,
        Window::Split => 19,
        Window::Speaker { .. } => 20,
        Window::More(_) | Window::Listed(_) => 23,
        Window::Again(_) => 24,
        Window::Same { .. } => 25,
        Window::Ending => 27,
        Window::Locale => 31,
        Window::Ended => 28,
        Window::Trim(_) => 29,
        Window::CostsData(_) => 30,
        Window::Appearance => 26,
        Window::Person(_) => 32,
    };
    let listed: BTreeSet<_> = pages(0).iter().map(|(.., name)| page(name)).collect();
    assert_eq!(listed, (0..15).collect());
    let listed: BTreeSet<_> = windows(0).iter().map(|(.., name)| window(name)).collect();
    assert_eq!(listed, (0..33).collect());
    let case = |case: &Case| match case {
        Case::Usual => 0,
        Case::Crowded => 1,
        Case::Fresh => 2,
        Case::Opening => 3,
        Case::Importing => 4,
        Case::Failed => 5,
        Case::Again => 6,
        Case::Dividing => 7,
        Case::Guided(Step::Model) => 8,
        Case::Guided(Step::Microphone) => 9,
        Case::Guided(Step::Keyboard) => 10,
        Case::Guided(Step::Writer) => 11,
        Case::Redividing => 12,
    };
    let listed: BTreeSet<_> = Case::ALL.iter().map(|(.., name)| case(name)).collect();
    assert_eq!(listed, (0..13).collect());
}
