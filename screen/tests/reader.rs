//! 화면 낭독기가 읽는 목록. 모든 페이지와 창에서 이름, 역할, 차례를 본다.

use std::collections::BTreeSet;

use verbatim_core::{
    ipc::{Command, Event},
    paint::Ruler,
};
use verbatim_screen::{
    Act, Calendar, Gesture, Order, PageName, Placed, Role, Screen, Shape, Time, Widths,
    fake::{FakeCalendar, FakeStage},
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
const WIDE: Shape = Shape { width: 780.0, height: 360.0, insets: [24.0, 0.0, 24.0, 32.0], ..SHAPE };

struct Rig {
    screen: Screen,
    stage: FakeStage,
    app: App,
    now: Time,
}

impl Rig {
    fn new(shape: Shape) -> Self {
        let screen = Screen::new(Box::new(FakeCalendar), shape);
        let app = App::new(Case::Usual, FakeCalendar.now());
        let mut rig = Self { screen, stage: FakeStage::new(), app, now: Time::ZERO };
        for event in rig.app.start() {
            rig.screen.apply(event, rig.now);
        }
        rig.ask(Command::OpenRecord(rig.app.newest()));
        rig
    }

    fn clock(&self) -> u64 {
        FakeCalendar.now() + self.now.as_millis() as u64
    }

    fn apply(&mut self, events: Vec<Event>) {
        for event in events {
            self.screen.apply(event, self.now);
        }
    }

    fn ask(&mut self, command: Command) {
        let events = self.app.ask(command, self.clock()).into_iter().collect();
        self.apply(events);
    }

    fn wait(&mut self, seconds: u64, talking: bool) {
        for _ in 0..seconds * 20 {
            self.now += Time::from_millis(50);
            if talking {
                let events = self.app.tick(self.clock()).into_iter().collect();
                self.apply(events);
            }
            self.screen.frame(self.now, &mut self.stage);
            for order in self.screen.take_orders() {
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
                    _ => {}
                }
            }
        }
    }

    fn open(&mut self, page: PageName) {
        if page == PageName::Dictation {
            self.ask(Command::Start { resume: false });
        }
        self.screen.go(Act::Open(page), self.now);
        self.wait(if page == PageName::Dictation { 12 } else { 2 }, page == PageName::Dictation);
    }

    fn names(&self) -> Vec<&str> {
        self.screen.nodes().iter().map(|placed| placed.node.name.as_str()).collect()
    }

    fn press(&mut self, name: &str) {
        let key = self.screen.nodes().iter().find(|placed| placed.node.name == name).unwrap().key;
        assert!(self.screen.perform(key, Gesture::Click, self.now), "{name}");
        self.wait(2, false);
    }
}

/// 모든 목록이 지켜야 하는 것.
fn check(case: &str, nodes: &[Placed]) {
    let mut keys = BTreeSet::new();
    for placed in nodes {
        let Placed { key, node, clicks, .. } = placed;
        assert!(!node.name.trim().is_empty(), "{case}: 이름이 없음 {placed:?}");
        assert!(keys.insert(*key), "{case}: 번호가 겹침 {placed:?}");
        // 누를 수 있다고 읽는 것은 눌리거나, 지금은 쓸 수 없다고 읽는다.
        let button = matches!(node.role, Role::Button | Role::Switch | Role::Radio | Role::Tab | Role::Link);
        assert!(!button || *clicks || !node.enabled || node.on == Some(true), "{case}: 눌리지 않음 {placed:?}");
        assert_eq!(node.on.is_some(), matches!(node.role, Role::Switch | Role::Radio | Role::Tab), "{case} {placed:?}");
    }
}

#[test]
fn every_page_starts_with_its_name_or_the_way_back() {
    for shape in [SHAPE, WIDE] {
        let record = Rig::new(shape).app.newest();
        for (key, _, page) in pages(record) {
            let mut rig = Rig::new(shape);
            rig.open(page);
            check(key, rig.screen.nodes());
            let first = &rig.screen.nodes()[0].node;
            let back = matches!(&*first.name, "뒤로" | "접기");
            assert!(back || first.role == Role::Heading, "{key}: {first:?}");
        }
    }
}

#[test]
fn an_open_window_hides_what_is_behind_it() {
    for shape in [SHAPE, WIDE] {
        let record = Rig::new(shape).app.newest();
        for (key, _, window) in windows(record) {
            let mut rig = Rig::new(shape);
            rig.open(PageName::Record(record));
            let behind: BTreeSet<_> = rig.screen.nodes().iter().map(|placed| placed.key).collect();
            let title = rig.screen.title().to_owned();
            rig.screen.go(Act::Show(window), rig.now);
            rig.wait(2, false);
            check(key, rig.screen.nodes());
            assert!(rig.screen.nodes().iter().all(|placed| !behind.contains(&placed.key)), "{key}");
            assert_ne!(rig.screen.title(), title, "{key}: 창의 이름을 알리지 않음");
        }
    }
}

#[test]
fn a_dictation_can_be_made_and_read_without_seeing() {
    let mut rig = Rig::new(SHAPE);
    rig.open(PageName::Dictation);
    let nodes = rig.screen.nodes();
    // 확정된 글만 저절로 읽는다.
    let spoken: Vec<_> = nodes.iter().filter(|placed| placed.node.live).map(|placed| &placed.node).collect();
    assert!(!spoken.is_empty() && spoken.iter().all(|node| node.role == Role::Text), "{spoken:?}");
    let at = |name: &str| rig.names().iter().position(|other| *other == name).unwrap_or_else(|| panic!("{name}"));
    let text = nodes.iter().position(|placed| placed.node.live).unwrap();
    assert!(at("접기") < at("말하는 언어") && at("말하는 언어") < text, "{:?}", rig.names());
}

#[test]
fn a_record_is_read_from_the_top() {
    let mut rig = Rig::new(SHAPE);
    let record = rig.app.newest();
    rig.open(PageName::Record(record));
    let names = rig.names();
    let at = |name: &str| names.iter().position(|other| other.contains(name)).unwrap_or_else(|| panic!("{name}"));
    // 머리에는 누르는 것만 있으므로, 글은 모두 그 뒤에 있다.
    let text = rig.screen.nodes().iter().position(|placed| placed.node.role == Role::Text).expect("there are words");
    assert!(at("뒤로") < at("모두 복사") && at("모두 복사") < at("더 보기") && at("더 보기") < text, "{names:?}");
}

/// 적는 칸에는 시스템의 입력란이 온다. 둘 다 읽으면 같은 칸이 두 번 나온다.
#[test]
fn the_field_being_typed_in_is_left_to_the_system() {
    let mut rig = Rig::new(SHAPE);
    rig.open(PageName::History);
    rig.press("찾기");
    let typing = |rig: &Rig| {
        let fields = rig.screen.nodes().iter().filter(|placed| placed.node.role == Role::Field);
        fields.map(|placed| placed.typing).collect::<Vec<_>>()
    };
    assert_eq!(typing(&rig), [true]);
    rig.open(PageName::Dictionary);
    assert!(rig.screen.nodes().iter().all(|placed| !placed.typing));
}
