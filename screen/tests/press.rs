//! 작은 버튼은 보이는 것보다 조금 넓게 눌린다.

use std::time::Duration;

use verbatim_core::{paint::Rect, tokens::PRESS};
use verbatim_screen::{
    Act, Calendar, Id, Order, PageName, Screen, Shape, Time, Touch, TouchKind, Window,
    fake::{FakeCalendar, FakeStage},
    sample::{App, Case},
};

const SHAPE: Shape = Shape {
    width: 360.0,
    height: 780.0,
    density: 1.0,
    insets: [32.0, 0.0, 24.0, 0.0],
    typing: false,
    dark: false,
    reduced: true,
};

struct Rig {
    screen: Screen,
    stage: FakeStage,
    record: u64,
    now: Time,
}

impl Rig {
    fn new(open: impl Fn(u64) -> Vec<Act>) -> Self {
        let mut app = App::new(Case::Usual, FakeCalendar.now());
        let record = app.newest();
        let screen = Screen::new(Box::new(FakeCalendar), SHAPE);
        let mut rig = Self { screen, stage: FakeStage::new(), record, now: Time::ZERO };
        let record_events = app.ask(verbatim_core::ipc::Command::OpenRecord(record), FakeCalendar.now());
        app.start().into_iter().chain(record_events).for_each(|event| rig.screen.apply(event, rig.now));
        open(record).into_iter().for_each(|act| rig.screen.go(act, rig.now));
        rig.settle();
        rig
    }

    fn settle(&mut self) {
        for _ in 0..40 {
            self.now += Duration::from_millis(50);
            self.screen.frame(self.now, &mut self.stage);
        }
    }

    fn place(&self, id: &'static str) -> Rect {
        let laid = self.screen.laid(self.now);
        laid.iter().find(|laid| laid.front && laid.item.id == Id::one(id)).expect("it is shown").rect
    }

    fn tap(&mut self, at: (f32, f32)) -> Vec<Order> {
        self.press(at, Duration::from_millis(50))
    }

    /// `long` 동안 누르고 있다가 뗀다.
    fn press(&mut self, (x, y): (f32, f32), long: Duration) -> Vec<Order> {
        self.screen.take_orders();
        for (kind, after) in [(TouchKind::Down, long), (TouchKind::Up, Duration::ZERO)] {
            self.screen.touch(Touch { kind, pointer: 0, x, y, at: self.now });
            self.now += after;
            self.screen.frame(self.now, &mut self.stage);
        }
        let orders = self.screen.take_orders();
        self.settle();
        orders
    }
}

#[test]
fn a_small_button_is_pressed_just_outside_its_edge_but_not_farther() {
    let models = || Rig::new(|_| vec![Act::Open(PageName::Models)]);
    let back = models().place("back");
    let spare = (PRESS - back.w) / 2.0;
    assert!(spare > 0.0, "{back:?} is not small");
    let (x, y) = back.center();
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        for (beyond, page) in [(spare - 0.5, PageName::Home), (spare + 0.5, PageName::Models)] {
            let mut rig = models();
            let far = back.w / 2.0 + beyond;
            rig.tap((x + dx * far, y + dy * far));
            assert_eq!(rig.screen.page_name(), page, "{dx} {dy} {beyond}");
        }
    }
}

#[test]
fn the_button_under_the_finger_comes_before_the_one_beside_it() {
    let record = || Rig::new(|record| vec![Act::Open(PageName::Record(record))]);
    let (copy, more) = (record().place("copy"), record().place("more"));
    assert!(copy.x + copy.w <= more.x && more.x - copy.x - copy.w < PRESS);
    let y = copy.center().1;
    let copied = |orders: Vec<Order>| orders.iter().any(|order| matches!(order, Order::Copy(_)));
    // 가장자리 안쪽은 그 버튼이고, 사이는 가까운 버튼이다.
    assert!(copied(record().tap((copy.x + copy.w - 0.5, y))));
    assert!(copied(record().tap((copy.x + copy.w + 0.5, y))));
    assert!(!copied(record().tap((more.x - 0.5, y))) && !copied(record().tap((more.x + 0.5, y))));
}

/// 받아쓴 글은 줄마다 누를 수 있지만 버튼이 아니다. 글의 위아래 빈 곳을 누르면 전처럼 아무 일도 없다.
#[test]
fn the_space_around_the_words_is_not_pressed() {
    let record = || Rig::new(|record| vec![Act::Open(PageName::Record(record))]);
    let rig = record();
    let laid = rig.screen.laid(rig.now);
    let lines: Vec<Rect> = laid.iter().filter(|laid| laid.item.id.0 == "line").map(|laid| laid.rect).collect();
    let first = lines.iter().copied().min_by(|a, b| a.y.total_cmp(&b.y)).expect("the record has words");
    assert!(first.h < PRESS, "{first:?} is not small");
    let x = first.center().0;
    let column = |line: &&Rect| line.x <= x && x <= line.x + line.w;
    // 첫 구간의 마지막 줄까지는 줄이 이어진다.
    let mut bottom = first.y + first.h;
    while let Some(next) = lines.iter().filter(column).find(|line| (line.y - bottom).abs() < 1.0) {
        bottom = next.y + next.h;
    }
    let (short, long) = (Duration::from_millis(50), Duration::from_millis(600));
    let seen = |at, time| {
        let mut rig = record();
        let orders = rig.press(at, time);
        let chosen = orders.iter().any(|order| matches!(order, Order::Select(Some(_))));
        (rig.screen.nodes().iter().any(|placed| placed.node.name == "닫기"), chosen)
    };
    let inside = first.center();
    assert_eq!((seen(inside, short), seen(inside, long)), ((true, false), (false, true)));
    for y in [first.y - 8.0, bottom + 8.0] {
        assert_eq!(
            (seen((x, y), short), seen((x, y), long)),
            ((false, false), (false, false)),
            "{y} {first:?} {bottom}"
        );
    }
}

#[test]
fn a_button_behind_a_window_is_not_pressed() {
    let mut rig = Rig::new(|record| vec![Act::Open(PageName::Record(record)), Act::Show(Window::More(record))]);
    let panel = rig.place("panel");
    let orders = rig.tap((panel.center().0, panel.y + 6.0));
    assert!(orders.iter().all(|order| !matches!(order, Order::Copy(_) | Order::Ask(_))), "{orders:?}");
    assert_eq!(rig.screen.page_name(), PageName::Record(rig.record));
}
