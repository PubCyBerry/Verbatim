//! 넓은 화면에서 기록의 목록과 글을 나란히 놓는다.

use std::time::Duration;

use verbatim_core::paint::Rect;
use verbatim_core::tokens::{LIST, RAIL};
use verbatim_screen::{
    Act, Calendar, Order, PageName, Placed, Screen, Shape, Touch, TouchKind,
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
    assert!(rows.iter().all(|row| row.x >= RAIL && row.x + row.w <= EDGE) && rig.chosen().is_none());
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
    // 쌓이지 않으므로 한 번에 목록만 남는다.
    assert!(rig.screen.back(rig.at()));
    rig.wait(600);
    assert_eq!((rig.screen.page_name(), rig.rows(), rig.chosen()), (PageName::History, rows, None));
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
    let row = rig.rows()[0].center();
    rig.tap(row);
    rig.wait(600);
    rig.touch(TouchKind::Down, row);
    rig.wait(600);
    rig.touch(TouchKind::Up, row);
    rig.wait(600);
    rig.tap(rig.named("기록 삭제").unwrap().rect.center());
    rig.wait(600);
    assert_eq!((rig.screen.page_name(), rig.chosen()), (PageName::History, None));
}

#[test]
fn leaving_the_records_takes_the_list_and_the_words_together() {
    let mut rig = Rig::new(WIDE);
    rig.tap(rig.rows()[0].center());
    rig.wait(600);
    rig.tap(rig.named("설정").unwrap().rect.center());
    rig.wait(600);
    assert_eq!(rig.screen.page_name(), PageName::Settings);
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
