//! 화면이 약속대로 배치하고 그리는지 확인한다.

use verbatim_core::ipc::Event;
use verbatim_screen::{
    Calendar, Local, Mark, Next, Order, PageName, Role, Screen, Shape, Time,
    fake::{FakeCalendar, FakeStage},
};

const SHAPE: Shape = Shape {
    width: 360.0,
    height: 780.0,
    density: 1.0,
    insets: [24.0, 0.0, 16.0, 0.0],
    typing: false,
    dark: true,
    reduced: false,
};

#[test]
fn the_first_frame_shows_the_home_page_and_rests() {
    let (mut screen, mut stage) = (Screen::new(Box::new(FakeCalendar), SHAPE), FakeStage::new());
    assert_eq!(screen.frame(Time::ZERO, &mut stage), Next::Rest);
    assert_eq!(screen.page_name(), PageName::Home);
    let node = &screen.nodes()[0];
    assert_eq!((node.node.role, node.node.name.as_str()), (Role::Heading, "Verbatim"));
    assert!(stage.picture().iter().flat_map(|(_, marks)| marks).any(|mark| matches!(mark, Mark::Glyphs { .. })));
}

#[test]
fn going_back_from_home_is_left_to_the_app() {
    let mut screen = Screen::new(Box::new(FakeCalendar), SHAPE);
    assert!(!screen.back(Time::ZERO));
    assert_eq!(screen.take_orders(), []);
    screen.apply(Event::Back, Time::ZERO);
    assert_eq!(screen.take_orders(), [Order::Leave]);
    assert_eq!(screen.page_name(), PageName::Home);
}

#[test]
fn the_fake_calendar_reads_dates() {
    let local = |ms| FakeCalendar.local(ms);
    let now = Local { year: 2026, month: 12, day: 23, hour: 9, minute: 0, days: 20_810 };
    assert_eq!(local(FakeCalendar.now()), now);
    assert_eq!(local(0), Local { year: 1970, month: 1, day: 1, hour: 0, minute: 0, days: 0 });
    assert_eq!((local(951_782_400_000).month, local(951_782_400_000).day), (2, 29));
}

#[test]
fn nothing_is_listed_while_no_one_reads() {
    let (mut screen, mut stage) = (Screen::new(Box::new(FakeCalendar), SHAPE), FakeStage::new());
    screen.frame(Time::ZERO, &mut stage);
    let names = |screen: &Screen| screen.nodes().iter().map(|placed| placed.node.name.clone()).collect::<Vec<_>>();
    let before = names(&screen);
    screen.set_heard(false, Time::ZERO);
    screen.resize(Shape { width: 400.0, ..SHAPE }, Time::ZERO);
    screen.frame(Time::ZERO, &mut stage);
    assert!(screen.nodes().is_empty());
    // 켜면 다음 프레임을 기다리지 않는다.
    screen.set_heard(true, Time::ZERO);
    assert_eq!(names(&screen), before);
}
