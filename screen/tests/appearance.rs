//! 밝은 모드와 어두운 모드를 바꾸는 동안의 색.

use verbatim_core::{
    appearance::Appearance,
    ipc::Command,
    paint::{Colors, Ruler},
    settings::Change,
};
use verbatim_screen::{
    Act, Calendar, Next, Order, PageName, Screen, Shape, Time, Widths,
    fake::{FakeCalendar, FakeStage},
    sample::{App, Case, pages},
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
const FRAME: Time = Time::from_millis(8);

struct Rig {
    screen: Screen,
    stage: FakeStage,
    app: App,
    now: Time,
}

impl Rig {
    fn new(shape: Shape, appearance: Appearance, page: PageName) -> Self {
        let screen = Screen::new(Box::new(FakeCalendar), shape);
        let app = App::new(Case::Usual, FakeCalendar.now());
        let mut rig = Self { screen, stage: FakeStage::new(), app, now: Time::ZERO };
        for event in rig.app.start() {
            rig.screen.apply(event, rig.now);
        }
        rig.ask(Command::Change(Change::Appearance(appearance)));
        rig.ask(Command::OpenRecord(rig.app.newest()));
        rig.screen.go(Act::Open(page), rig.now);
        rig.wait();
        rig
    }

    fn ask(&mut self, command: Command) {
        for event in self.app.ask(command, FakeCalendar.now()) {
            self.screen.apply(event, self.now);
        }
    }

    fn frame(&mut self) -> Next {
        self.now += FRAME;
        let next = self.screen.frame(self.now, &mut self.stage);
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
        next
    }

    fn wait(&mut self) {
        for _ in 0..250 {
            self.frame();
        }
    }
}

/// 바탕의 밝기.
fn light(rig: &Rig) -> i32 {
    (rig.screen.colors().canvas.0 & 0xff) as i32
}

#[test]
fn the_color_changes_little_by_little_on_every_page() {
    let record = Rig::new(SHAPE, Appearance::Light, PageName::Home).app.newest();
    for (key, _, page) in pages(record).into_iter().filter(|(.., page)| *page != PageName::Dictation) {
        let mut rig = Rig::new(SHAPE, Appearance::Light, page);
        rig.ask(Command::Change(Change::Appearance(Appearance::Dark)));
        let mut seen = vec![light(&rig)];
        while rig.frame() == Next::Vsync {
            seen.push(light(&rig));
        }
        seen.push(light(&rig));
        assert_eq!((seen[0], *seen.last().unwrap()), (255, 0), "{key}");
        assert!(seen.windows(2).all(|pair| (0..=32).contains(&(pair[0] - pair[1]))), "{key}: {seen:?}");
        // 앞의 색으로 남은 것이 없다.
        let fresh = Rig::new(SHAPE, Appearance::Dark, page);
        rig.wait();
        assert_eq!(rig.stage.picture(), fresh.stage.picture(), "{key}");
        assert_eq!(rig.screen.colors(), Colors::DARK);
    }
}

#[test]
fn the_choice_comes_before_the_system() {
    let dark = Shape { dark: true, ..SHAPE };
    for (appearance, shape, expected) in [
        (Appearance::System, SHAPE, false),
        (Appearance::System, dark, true),
        (Appearance::Light, dark, false),
        (Appearance::Dark, SHAPE, true),
    ] {
        let mut rig = Rig::new(shape, appearance, PageName::Home);
        assert_eq!(rig.screen.is_dark(), expected, "{appearance:?}");
        // 고른 것이 있으면 시스템의 모드가 바뀌어도 그대로다.
        rig.screen.resize(Shape { dark: !shape.dark, ..shape }, rig.now);
        rig.wait();
        let follows = appearance == Appearance::System;
        assert_eq!(
            rig.screen.colors(),
            if expected != follows { Colors::DARK } else { Colors::LIGHT },
            "{appearance:?}"
        );
    }
}

#[test]
fn nothing_of_the_other_mode_is_seen_at_first() {
    // 시스템은 밝은 모드인데 어둡게 골랐다. 첫 프레임을 그리기 전에 물어도 어두운 색이다.
    let mut screen = Screen::new(Box::new(FakeCalendar), SHAPE);
    let mut app = App::new(Case::Usual, FakeCalendar.now());
    app.ask(Command::Change(Change::Appearance(Appearance::Dark)), FakeCalendar.now());
    app.start().into_iter().for_each(|event| screen.apply(event, Time::ZERO));
    assert_eq!(screen.colors(), Colors::DARK);
    screen.frame(Time::ZERO, &mut FakeStage::new());
    assert_eq!(screen.colors(), Colors::DARK);
}

#[test]
fn it_changes_at_once_without_motion_or_while_hidden() {
    let to_dark = |rig: &mut Rig| rig.ask(Command::Change(Change::Appearance(Appearance::Dark)));
    let mut rig = Rig::new(Shape { reduced: true, ..SHAPE }, Appearance::Light, PageName::Home);
    to_dark(&mut rig);
    rig.frame();
    assert_eq!(rig.screen.colors(), Colors::DARK);
    let mut rig = Rig::new(SHAPE, Appearance::Light, PageName::Home);
    to_dark(&mut rig);
    rig.screen.skip_tint();
    rig.frame();
    assert_eq!(rig.screen.colors(), Colors::DARK);
}

/// 모드를 바꾸는 창은 색이 바뀌는 동안 닫힌다. 움직임이 끊기지 않아야 한다.
#[test]
fn a_moving_panel_keeps_moving() {
    let heights = |tints: bool| {
        let mut rig = Rig::new(SHAPE, Appearance::Light, PageName::Settings);
        rig.screen.go(Act::Show(verbatim_screen::Window::Appearance), rig.now);
        if tints {
            rig.screen.resize(Shape { dark: true, ..SHAPE }, rig.now);
        }
        for _ in 0..60 {
            rig.frame();
        }
        rig.stage.placed().into_iter().map(|(pose, _)| (pose.x, pose.y)).collect::<Vec<_>>()
    };
    assert_eq!(heights(true), heights(false));
}
