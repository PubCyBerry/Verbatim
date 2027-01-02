//! 넓은 화면에서 기록의 목록과 글을 나란히 놓는다.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use verbatim_core::catalog;
use verbatim_core::ipc::Event;
use verbatim_core::paint::Rect;
use verbatim_core::tokens::{LIST, RAIL};
use verbatim_screen::{
    Act, Calendar, Gesture, Laid, Order, PageName, Placed, Screen, Shape, Touch, TouchKind,
    fake::{FakeCalendar, FakeStage},
    sample::{App, Case},
};

const WIDE: Shape =
    Shape { width: 1200.0, height: 780.0, density: 1.0, insets: [0.0; 4], typing: false, dark: false, reduced: false };
const NARROW: Shape = Shape { width: 700.0, ..WIDE };
/// 줄의 높이. 고른 줄은 아래의 선이 없어 그만큼 낮으므로, 높이는 견주지 않는다.
const ROW: f32 = 70.0;
/// 막대와 목록의 오른쪽 끝.
const EDGE: f32 = RAIL + LIST;

struct Rig {
    screen: Screen,
    stage: FakeStage,
    app: App,
    now: u64,
}

impl Rig {
    fn new(shape: Shape) -> Self {
        let app = App::new(Case::Crowded, FakeCalendar.now());
        let screen = Screen::new(Box::new(FakeCalendar), shape);
        let mut rig = Self { screen, stage: FakeStage::new(), app, now: 0 };
        rig.app.start().into_iter().for_each(|event| rig.screen.apply(event, Duration::ZERO));
        rig.screen.go(Act::Open(PageName::History), Duration::ZERO);
        rig.wait(1_000);
        rig
    }

    fn at(&self) -> Duration {
        Duration::from_millis(self.now)
    }

    fn step(&mut self) {
        self.now += 20;
        for order in self.screen.take_orders() {
            if let Order::Ask(command) = order {
                let events = self.app.ask(command, FakeCalendar.now() + self.now);
                events.into_iter().for_each(|event| self.screen.apply(event, Duration::from_millis(self.now)));
            }
        }
        self.screen.frame(self.at(), &mut self.stage);
    }

    fn wait(&mut self, ms: u64) {
        (0..ms / 20).for_each(|_| self.step());
    }

    fn touch(&mut self, kind: TouchKind, (x, y): (f32, f32)) {
        self.screen.touch(Touch { kind, pointer: 0, x, y, at: self.at() });
    }

    fn tap(&mut self, at: (f32, f32)) {
        self.touch(TouchKind::Down, at);
        self.step();
        self.touch(TouchKind::Up, at);
        self.step();
    }

    fn named(&self, name: &str) -> Option<&Placed> {
        self.screen.nodes().iter().find(|placed| placed.node.name.starts_with(name))
    }

    /// 이름이 `name`으로 시작하는 `id`를 보일 때까지 민 뒤의 가운데.
    fn first_in(&mut self, id: &str, name: &str, height: f32) -> (f32, f32) {
        for _ in 0..20 {
            let laid = self.screen.laid(self.at());
            let named = |laid: &&Laid| laid.item.node.as_ref().is_some_and(|node| node.name.starts_with(name));
            let found = laid.iter().filter(|laid| laid.item.id.0 == id).find(named).map(|laid| laid.rect.center());
            drop(laid);
            if let Some(at) = found.filter(|at| at.1 < height - 100.0) {
                return at;
            }
            self.screen.nudge(150.0, self.at());
            self.wait(400);
        }
        panic!("no {name}")
    }

    /// 이 이름의 항목 가운데 처음 것의 가운데.
    fn first(&self, name: &str) -> (f32, f32) {
        self.screen.laid(self.at()).iter().find(|laid| laid.item.id.0 == name).unwrap().rect.center()
    }

    /// 목록에 보이는 기록의 줄.
    fn rows(&self) -> Vec<Rect> {
        let laid = self.screen.laid(self.at());
        laid.iter().filter(|laid| laid.item.id.0 == "record").map(|laid| Rect { h: ROW, ..laid.rect }).collect()
    }

    /// 고른 줄에 깐 면.
    fn chosen(&self) -> Option<Rect> {
        self.screen
            .laid(self.at())
            .iter()
            .find(|laid| laid.item.id.0 == "chosen")
            .map(|laid| Rect { h: ROW, ..laid.rect })
    }

    fn record(&self) -> Option<u64> {
        match self.screen.page_name() {
            PageName::Record(id) => Some(id),
            _ => None,
        }
    }
}

#[test]
fn a_record_opens_beside_the_list_and_the_list_stays_still() {
    let mut rig = Rig::new(WIDE);
    let rows = rig.rows();
    assert!(rows.iter().all(|row| row.x >= RAIL && row.x + row.w <= EDGE));
    rig.tap(rows[1].center());
    let first = rig.record();
    assert!(first.is_some());
    // 글이 들어오는 동안에도 목록은 움직이지 않는다.
    for _ in 0..30 {
        rig.step();
        assert_eq!(rig.rows(), rows);
        let shown = rig.screen.shown(rig.at());
        assert!(shown.iter().filter(|shown| shown.item.id.0 == "record").all(|shown| shown.alpha == 1.0));
    }
    assert_eq!(rig.chosen(), Some(rows[1]));
    assert!(rig.named("뒤로").is_none() && rig.named("더 보기").unwrap().rect.x > EDGE);

    // 다른 기록을 고르면 글만 바뀐다.
    rig.tap(rows[2].center());
    rig.wait(600);
    assert!(rig.record().is_some() && rig.record() != first);
    assert_eq!((rig.rows(), rig.chosen()), (rows.clone(), Some(rows[2])));
    // 쌓이지 않고, 나란한 목록과 함께 떠난다.
    assert!(rig.screen.back(rig.at()));
    rig.wait(600);
    assert_eq!(rig.screen.page_name(), PageName::Home);
}

/// 고른 것이 없으면 가장 새로운 기록이 옆에 펼쳐져 있고, 좁아지면 닫힌다.
#[test]
fn the_newest_record_opens_by_itself_and_closes_when_the_list_is_alone() {
    let mut rig = Rig::new(WIDE);
    let newest = Some(rig.app.newest());
    for _ in 0..2 {
        assert_eq!((rig.record(), rig.chosen()), (newest, Some(rig.rows()[0])));
        assert!(rig.named("더 보기").unwrap().rect.x > EDGE);
        rig.screen.resize(NARROW, rig.at());
        rig.wait(600);
        assert_eq!((rig.screen.page_name(), rig.chosen()), (PageName::History, None));
        rig.screen.resize(WIDE, rig.at());
        rig.wait(600);
    }
    // 뒤로 가면 기록을 다시 열지 않고 탭을 떠난다.
    assert!(rig.screen.back(rig.at()));
    rig.wait(600);
    assert_eq!(rig.screen.page_name(), PageName::Home);
}

/// 앱이 펼친 기록이라도 고르거나 만졌으면 좁아져도 남는다.
#[test]
fn a_record_that_was_touched_stays_when_the_list_goes() {
    let ways: [fn(&mut Rig); 5] = [
        |rig| rig.tap(rig.rows()[0].center()),
        // 글이 없는 곳.
        |rig| rig.tap((WIDE.width - 4.0, 700.0)),
        |rig| rig.screen.wheel(EDGE + 200.0, 60.0, rig.at()),
        // 화면 낭독기로 누르고 민다.
        |rig| {
            let key = rig.named("더 보기").unwrap().key;
            assert!(rig.screen.perform(key, Gesture::Click, rig.at()));
            rig.wait(600);
            assert!(rig.screen.back(rig.at()));
        },
        |rig| _ = rig.screen.scroll(true, None, rig.at()),
    ];
    for touch in ways {
        let mut rig = Rig::new(WIDE);
        let newest = rig.record();
        touch(&mut rig);
        rig.wait(600);
        rig.screen.resize(NARROW, rig.at());
        rig.wait(600);
        assert!(newest.is_some() && rig.record() == newest && rig.named("뒤로").is_some());
        assert!(rig.screen.back(rig.at()));
        rig.wait(600);
        assert_eq!(rig.screen.page_name(), PageName::History);
    }
    // 목록만 밀었으면 기록을 만진 것이 아니다.
    let mut rig = Rig::new(WIDE);
    rig.screen.wheel(EDGE - 200.0, 60.0, rig.at());
    rig.wait(600);
    rig.screen.resize(NARROW, rig.at());
    rig.wait(600);
    assert_eq!(rig.screen.page_name(), PageName::History);
}

/// 목록에서 찾는 중이면 뒤로 가도 찾기만 끝난다.
#[test]
fn going_back_ends_the_search_before_leaving() {
    let mut rig = Rig::new(WIDE);
    let search = |laid: &&Laid| laid.item.id.0 == "search";
    let at = rig.screen.laid(rig.at()).iter().find(search).unwrap().rect.center();
    rig.tap(at);
    rig.wait(600);
    let searches = |rig: &Rig| rig.screen.laid(rig.at()).iter().any(|laid| laid.item.field.is_some());
    assert!(searches(&rig));
    assert!(rig.screen.back(rig.at()));
    rig.wait(600);
    assert!(!searches(&rig) && rig.record() == Some(rig.app.newest()));
}

/// 말이 없던 녹음처럼 기록이 목록에서 먼저 빠지고 스스로 닫혀도, 옆이 비지 않는다.
#[test]
fn a_record_that_closes_by_itself_is_replaced() {
    let mut rig = Rig::new(WIDE);
    let first = rig.record();
    let started = App::new(Case::Crowded, FakeCalendar.now()).start();
    let list = |event| if let Event::Records(records) = event { Some(records) } else { None };
    let mut records = started.into_iter().find_map(list).unwrap();
    records.retain(|record| Some(record.id) != first);
    let next = records.first().map(|record| record.id);
    rig.screen.apply(Event::Records(records), rig.at());
    rig.wait(600);
    rig.screen.go(Act::Back, rig.at());
    rig.wait(600);
    assert!(next.is_some() && rig.record() == next, "{:?}", rig.screen.page_name());
}

#[test]
fn nothing_opens_beside_an_empty_list() {
    let mut rig = Rig::new(WIDE);
    rig.screen.apply(Event::Records(Vec::new()), rig.at());
    rig.screen.back(rig.at());
    rig.screen.go(Act::Open(PageName::History), rig.at());
    rig.wait(600);
    assert_eq!((rig.screen.page_name(), rig.chosen()), (PageName::History, None));
}

#[test]
fn the_list_and_the_words_scroll_apart() {
    let mut rig = Rig::new(WIDE);
    rig.tap(rig.rows()[0].center());
    rig.wait(600);
    let tops = |rig: &Rig| {
        let laid = rig.screen.laid(rig.at());
        let words = laid.iter().filter(|laid| !laid.item.pinned && laid.rect.x > EDGE);
        (rig.rows()[0].y, words.map(|laid| laid.rect.y).fold(f32::INFINITY, f32::min))
    };
    let before = tops(&rig);
    rig.screen.wheel(EDGE - 10.0, 60.0, rig.at());
    rig.wait(600);
    let listed = tops(&rig);
    assert!(listed.0 < before.0 && listed.1 == before.1, "{before:?} {listed:?}");
    rig.screen.wheel(EDGE + 10.0, 60.0, rig.at());
    rig.wait(600);
    let read = tops(&rig);
    assert!(read.0 == listed.0 && read.1 < listed.1, "{listed:?} {read:?}");
}

/// 화면 낭독기와 Page Down은 읽거나 가리키는 쪽을 민다. 낭독기는 화면 가까이에 있는 줄만 알므로, 밀리지 않으면 뒤의 기록에 닿지 못한다.
#[test]
fn the_reader_reaches_every_record_of_the_list() {
    let mut rig = Rig::new(WIDE);
    let heard = |rig: &Rig| -> BTreeSet<i32> {
        let rows = rig.screen.nodes().iter().filter(|placed| placed.holds && placed.rect.x < EDGE);
        rows.map(|placed| placed.key).collect()
    };
    let (mut all, words) = (heard(&rig), rig.named("더 보기").unwrap().rect);
    let first = all.len();
    while rig.screen.scroll(true, Some(EDGE - 100.0), rig.at()) {
        rig.wait(600);
        all.extend(heard(&rig));
    }
    assert!(all.len() > first, "{first} {}", all.len());
    // 목록만 밀렸으므로 앱이 펼친 기록은 만진 것이 아니다.
    assert_eq!(rig.named("더 보기").unwrap().rect, words);
    rig.screen.resize(NARROW, rig.at());
    rig.wait(600);
    assert_eq!(rig.screen.page_name(), PageName::History);
}

#[test]
fn nothing_is_chosen_while_listening() {
    let mut rig = Rig::new(WIDE);
    let rows = rig.rows();
    rig.tap(rows[0].center());
    rig.wait(600);
    rig.tap(rig.named("받아쓰기 시작").unwrap().rect.center());
    rig.wait(1_000);
    assert_eq!((rig.screen.page_name(), rig.chosen()), (PageName::Dictation, None));
    assert!(rig.rows().iter().all(|row| row.x + row.w <= EDGE) && !rig.rows().is_empty());
    assert!(rig.named("완료").unwrap().rect.x > EDGE);
}

#[test]
fn the_list_hides_and_returns_with_the_width() {
    let mut rig = Rig::new(WIDE);
    rig.tap(rig.rows()[0].center());
    rig.wait(600);
    let open = rig.record();
    rig.screen.resize(NARROW, rig.at());
    rig.wait(600);
    assert!(rig.record() == open && rig.rows().is_empty() && rig.named("뒤로").is_some());
    rig.screen.resize(WIDE, rig.at());
    rig.wait(600);
    assert!(rig.record() == open && rig.chosen() == rig.rows().first().copied() && rig.named("뒤로").is_none());
}

#[test]
fn a_record_deleted_from_the_list_closes_beside_it() {
    let mut rig = Rig::new(WIDE);
    let (row, deleted) = (rig.rows()[0].center(), rig.record());
    rig.tap(row);
    rig.wait(600);
    rig.touch(TouchKind::Down, row);
    rig.wait(600);
    rig.touch(TouchKind::Up, row);
    rig.wait(600);
    rig.tap(rig.named("기록 삭제").unwrap().rect.center());
    rig.wait(600);
    // 그 자리에는 다음으로 새로운 기록이 펼쳐진다.
    assert_eq!((rig.record(), rig.chosen()), (Some(rig.app.newest()), Some(rig.rows()[0])));
    assert_ne!(rig.record(), deleted);
}

#[test]
fn leaving_the_records_takes_the_list_and_the_words_together() {
    let mut rig = Rig::new(WIDE);
    rig.tap(rig.rows()[0].center());
    rig.wait(600);
    rig.tap(rig.named("설정").unwrap().rect.center());
    rig.wait(600);
    assert_eq!(rig.screen.page_name(), PageName::Models);
    assert!(rig.rows().is_empty() && rig.chosen().is_none());
    rig.screen.back(rig.at());
    rig.wait(600);
    assert_eq!(rig.screen.page_name(), PageName::Home);
}

/// 글을 고치다가 태블릿을 돌려도 적던 것이 없어지지 않는다.
#[test]
fn an_open_window_survives_turning_the_screen() {
    let mut rig = Rig::new(WIDE);
    rig.tap(rig.rows()[0].center());
    rig.wait(600);
    rig.tap(rig.named("더 보기").unwrap().rect.center());
    rig.wait(600);
    for shape in [NARROW, WIDE] {
        rig.screen.resize(shape, rig.at());
        rig.wait(600);
        assert!(rig.named("기록 삭제").is_some());
    }
}

const TALL: Shape = Shape { width: 824.0, height: 1318.0, insets: [24.0, 0.0, 24.0, 0.0], ..WIDE };

/// 설정도 목록의 옆에 고른 페이지를 놓고, 거기에서 더 들어가면 그 자리에 쌓는다.
#[test]
fn settings_open_beside_their_list() {
    for (shape, left) in [(WIDE, RAIL), (TALL, 0.0)] {
        let mut rig = Rig::new(shape);
        // 모델이 둘이어야 견줄 수 있다.
        let started = App::new(Case::Crowded, FakeCalendar.now()).start();
        let mut state =
            started.into_iter().find_map(|event| if let Event::State(state) = event { Some(state) } else { None });
        let state = state.as_mut().unwrap();
        catalog::ALL.iter().for_each(|&model| state.model_mut(model).file.installed = true);
        rig.screen.apply(Event::State(state.clone()), rig.at());
        rig.tap(rig.named("설정").unwrap().rect.center());
        rig.wait(600);
        assert_eq!(rig.screen.page_name(), PageName::Models);
        let row = |rig: &Rig, name| rig.named(name).unwrap().rect;
        assert!(row(&rig, "언어 모델").x >= left && row(&rig, "언어 모델").x + 300.0 < left + LIST);
        assert!(rig.named("뒤로").is_none());
        // 더 들어간 페이지에서 뒤로 가면 그 앞의 페이지다.
        let compare = rig.first_in("row", "모델 비교", shape.height);
        rig.tap(compare);
        rig.wait(600);
        assert_eq!(rig.screen.page_name(), PageName::Compare);
        assert!(rig.named("뒤로").unwrap().rect.x > left + LIST && rig.named("인식 언어").is_some());
        assert!(rig.screen.back(rig.at()));
        rig.wait(600);
        assert_eq!(rig.screen.page_name(), PageName::Models);
        // 목록에서 고르면 옆만 바뀐다.
        rig.tap(row(&rig, "언어 모델").center());
        rig.wait(600);
        assert_eq!(rig.screen.page_name(), PageName::Writers);
        let back = rig.named("언어 모델").is_some() && rig.named("음성 모델").is_some();
        assert!(back && rig.screen.back(rig.at()));
        rig.wait(600);
        assert_eq!(rig.screen.page_name(), PageName::Home);
    }
}

/// 세로로 든 태블릿에서는 탭을 바꿔도 아래의 막대가 움직이지 않고, 목록의 끝까지 밀면 마지막 줄이 막대의 위에 있다.
#[test]
fn the_bar_below_stays_and_does_not_cover_the_list() {
    let mut rig = Rig::new(TALL);
    let mic = |rig: &Rig| rig.named("받아쓰기 시작").unwrap().rect;
    let at = mic(&rig);
    assert_eq!(at.center().0, TALL.width / 2.0);
    for name in ["설정", "사전", "홈", "기록"] {
        rig.tap(rig.named(name).unwrap().rect.center());
        rig.wait(600);
        assert_eq!(mic(&rig), at, "{name}");
        if ["설정", "기록"].contains(&name) {
            (0..30).for_each(|_| {
                rig.screen.wheel(LIST / 2.0, 2_000.0, rig.at());
                rig.wait(300);
            });
            let laid = rig.screen.laid(rig.at());
            let rows =
                laid.iter().filter(|laid| ["row", "record"].contains(&laid.item.id.0) && laid.rect.x < LIST / 2.0);
            let end = rows.map(|laid| laid.rect.y + laid.rect.h).fold(0.0, f32::max);
            assert!(end > 0.0 && end < at.y, "{name}: {end} {at:?}");
        }
    }
}

/// 기록이 없으면 홈은 한 열이고 그 폭을 넘지 않는다.
#[test]
fn home_without_records_keeps_to_one_column() {
    let shape = Shape { width: 1920.0, height: 1080.0, ..WIDE };
    let mut rig = Rig::new(shape);
    rig.screen.go(Act::Open(PageName::Home), rig.at());
    rig.wait(1_000);
    let widest = |rig: &Rig| {
        let laid = rig.screen.laid(rig.at());
        laid.iter().filter(|laid| !laid.item.pinned).map(|laid| laid.rect.x + laid.rect.w).fold(0.0, f32::max)
            - laid.iter().filter(|laid| !laid.item.pinned).map(|laid| laid.rect.x).fold(f32::MAX, f32::min)
    };
    assert!(widest(&rig) > 1_200.0);
    rig.screen.apply(Event::Records(Vec::new()), rig.at());
    rig.wait(1_000);
    // 큰 숫자는 칠해지는 자리를 맞추려고 2 dp쯤 왼쪽에서 시작한다.
    assert!(widest(&rig) <= 622.0, "{}", widest(&rig));
}

/// 찾는 말을 쳐도 남아 있는 단어는 한 번도 옅어지지 않는다. 자리를 옮기면 사라졌다 나타나지 않고 미끄러진다.
#[test]
fn words_slide_and_never_blink_while_searching() {
    let mut rig = Rig::new(WIDE);
    rig.screen.go(Act::Open(PageName::Dictionary), rig.at());
    rig.wait(1_000);
    let words = |rig: &Rig| -> BTreeMap<u64, (f32, f32)> {
        let shown = rig.screen.shown(rig.at());
        let words = shown.iter().filter(|shown| ["word", "lesson", "phrase"].contains(&shown.item.id.0));
        words.filter(|shown| !shown.leaves).map(|shown| (shown.item.id.1, (shown.rect.x, shown.alpha))).collect()
    };
    let search = rig.first("search");
    rig.tap(search);
    rig.wait(600);
    let name = rig.screen.laid(rig.at()).iter().find(|laid| laid.item.id.0 == "word").unwrap().item.node.clone();
    let first: String = name.unwrap().name.chars().take(1).collect();
    let all = words(&rig);
    // 보이는 단어가 그대로인 것, 줄어드는 것, 다시 늘어나는 것.
    for query in [" ", &first, " "] {
        let before = words(&rig);
        rig.screen.typed(query, rig.at());
        let mut last = before.clone();
        for _ in 0..40 {
            rig.step();
            let now = words(&rig);
            for (id, (x, alpha)) in now.iter().filter(|(id, _)| before.contains_key(id)) {
                assert_eq!(*alpha, 1.0, "{query:?} {id}");
                assert!(last.get(id).is_none_or(|(was, _)| (x - was).abs() < 200.0), "{query:?} {id} jumped");
            }
            last = now;
        }
        assert_eq!(words(&rig).len() < all.len(), query != " ", "{query:?}");
        // 하나만 남아도 왼쪽부터 있다.
        assert!(words(&rig).values().any(|(x, _)| *x < 600.0), "{query:?}");
    }
}

/// 두 열로 놓은 사전에서 단어를 지우면 나머지는 열을 건너지 않고 위로만 당겨진다.
#[test]
fn a_forgotten_word_moves_only_its_own_column() {
    let mut rig = Rig::new(WIDE);
    rig.screen.go(Act::Open(PageName::Dictionary), rig.at());
    rig.wait(1_000);
    let words = |rig: &Rig| -> BTreeMap<u64, (f32, f32)> {
        let shown = rig.screen.shown(rig.at());
        let words = shown.iter().filter(|shown| ["word", "lesson", "phrase"].contains(&shown.item.id.0));
        words.map(|shown| (shown.item.id.1, (shown.rect.x, shown.rect.y))).collect()
    };
    let before = words(&rig);
    let sides = before.values().map(|(x, _)| x.to_bits()).collect::<BTreeSet<_>>();
    assert_eq!(sides.len(), 2);
    let forget = rig.first("forget-lesson");
    rig.tap(forget);
    for _ in 0..40 {
        rig.step();
        for (id, (x, y)) in words(&rig) {
            // 아래에 있다가 올라온 줄은 견줄 것이 없다.
            let Some(&(was, top)) = before.get(&id) else { continue };
            // 사라지는 줄은 조금 작아진다.
            assert!((x - was).abs() < 20.0 && y <= top + 4.0, "{id}: {was},{top} {x},{y}");
        }
    }
    let after = words(&rig);
    assert_eq!(before.keys().filter(|id| !after.contains_key(id)).count(), 1);
}

/// 사람이 많아 줄을 옆으로 밀어도 왼쪽의 목록 위로 나가지 않는다.
#[test]
fn people_pushed_aside_do_not_cover_the_list() {
    let mut rig = Rig::new(Shape { width: 824.0, height: 1318.0, ..WIDE });
    let people = |rig: &Rig| {
        let laid = rig.screen.laid(rig.at());
        laid.iter().filter(|laid| laid.item.id.0 == "person").map(|laid| laid.rect).collect::<Vec<_>>()
    };
    let (before, list) = (people(&rig), rig.rows()[0]);
    assert!(before.len() == 8 && before.iter().all(|rect| rect.x >= list.x + list.w), "{before:?} {list:?}");
    let (x, y) = before[3].center();
    rig.touch(TouchKind::Down, (x, y));
    for step in 1..=10 {
        rig.step();
        rig.touch(TouchKind::Move, (x - 20.0 * step as f32, y));
    }
    rig.touch(TouchKind::Up, (x - 200.0, y));
    rig.wait(600);
    let after = people(&rig);
    assert!(after.len() < 8 && after.iter().all(|rect| rect.x >= list.x + list.w), "{after:?} {list:?}");
}
