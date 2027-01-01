use verbatim_core::{
    catalog,
    device::Device,
    haptic::Haptic,
    ipc::{Command, Event},
    keys::Gestures,
    paint::{Colors, Rect},
    settings::{Change, Settings},
    state::{Engine, FileState, Ready, Second, State, Transfer, Wait, WordSource},
};

use super::*;
use crate::{
    fake::{FakeCalendar, FakeStage},
    item::{Drag, Order},
    mark::Mark,
    page::{Lines, Measured, PageName},
    screen::{Gesture, Placed, Screen, Shape, Touch, TouchKind},
    stage::{Next, Time},
};

const SHAPE: Shape = Shape {
    width: 360.0,
    height: 780.0,
    density: 1.0,
    insets: [24.0, 0.0, 16.0, 0.0],
    typing: false,
    dark: false,
    reduced: false,
};

struct Rig {
    screen: Screen,
    stage: FakeStage,
    now: Time,
}

impl Rig {
    fn new(page: PageName, state: State, shape: Shape, scale: f32) -> Self {
        let (calendar, stage) = (Box::new(FakeCalendar), FakeStage { scale, ..FakeStage::new() });
        let mut rig = Self { screen: Screen::new(calendar, shape), stage, now: Time::ZERO };
        rig.screen.apply(Event::State(Box::new(state)), rig.now);
        rig.screen.go(Act::Open(page), rig.now);
        rig.settle();
        rig.screen.take_orders();
        rig
    }

    fn settle(&mut self) {
        for _ in 0..1_000 {
            match self.screen.frame(self.now, &mut self.stage) {
                Next::Vsync => self.now += Time::from_millis(8),
                Next::At(at) => self.now = at.max(self.now + Time::from_millis(1)),
                Next::Rest => return,
            }
        }
        panic!("it never rests");
    }

    fn touch(&mut self, kind: TouchKind, (x, y): (f32, f32)) {
        self.screen.touch(Touch { pointer: 0, kind, x, y, at: self.now });
        self.now += Time::from_millis(16);
        self.screen.frame(self.now, &mut self.stage);
    }

    fn named(&self, name: &str) -> &Placed {
        let found = self.screen.nodes().iter().find(|placed| placed.node.name.starts_with(name));
        found.unwrap_or_else(|| panic!("there is no {name}"))
    }
}

/// 부품만 배치해 볼 자리.
fn with_room(lay: impl FnOnce(&mut Room)) {
    with_room_of(SHAPE, 1.0, lay);
}

/// `text`는 글자 크기 설정이다.
fn with_room_of(shape: Shape, text: f32, lay: impl FnOnce(&mut Room)) {
    lay(&mut Room {
        width: shape.width,
        height: shape.height,
        top: 0.0,
        at_end: false,
        insets: shape.insets,
        rail: 0.0..0.0,
        beside: None,
        typing: false,
        editing: None,
        density: shape.density,
        colors: Colors::LIGHT,
        reduced: false,
        now: Time::ZERO,
        ruler: &mut FakeStage { scale: shape.density * text, ..FakeStage::new() },
        measured: &Measured::new(),
        lines: &mut Lines::default(),
        orders: &mut Vec::new(),
    });
}

/// 설정과 모델의 모든 줄이 나오는 상태.
fn full() -> State {
    let mut state = State::new(Settings::default());
    (state.learned, state.npu_blocked) = (true, true);
    state.keyboard = verbatim_core::keyboard::Setup::On;
    state
}

#[test]
fn everything_that_can_be_pressed_has_a_name_and_is_tall_enough() {
    for page in [PageName::Settings, PageName::Gestures, PageName::Models] {
        for scale in [1.0, 2.0] {
            let rig = Rig::new(page, full(), Shape { height: 3_000.0, ..SHAPE }, scale);
            for Placed { rect, node, clicks, .. } in rig.screen.nodes() {
                assert!(!node.name.is_empty());
                assert!(rect.x >= 0.0 && rect.x + rect.w <= SHAPE.width, "{} is outside: {rect:?}", node.name);
                if *clicks || node.role == Role::Slider {
                    assert!(rect.h >= REACH && rect.w >= REACH, "{} is too small: {rect:?}", node.name);
                }
            }
        }
    }
}

#[test]
fn a_switch_asks_for_the_change_and_moves_when_the_state_comes() {
    let mut rig = Rig::new(PageName::Settings, full(), SHAPE, 1.0);
    let clean = rig.named("자동 포맷");
    assert_eq!((clean.node.role, clean.node.on), (Role::Switch, Some(true)));
    let at = clean.rect.center();
    rig.touch(TouchKind::Down, at);
    rig.touch(TouchKind::Up, at);
    let change = Order::Ask(Command::Change(Change::Clean(false)));
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Off), change]);
    rig.settle();

    let mut state = full();
    state.settings.clean = false;
    rig.screen.apply(Event::State(Box::new(state)), rig.now);
    assert_eq!(rig.screen.frame(rig.now, &mut rig.stage), Next::Vsync);
    assert_eq!(rig.named("자동 포맷").node.on, Some(false));
    rig.settle();
}

#[test]
fn the_knob_grows_while_its_row_is_pressed() {
    let mut rig = Rig::new(PageName::Settings, full(), SHAPE, 1.0);
    let knob = |rig: &Rig| {
        let marks = rig.stage.picture().into_iter().flat_map(|(_, marks)| marks);
        let wide = marks.filter_map(|mark| if let Mark::Raised { rect, .. } = mark { Some(rect.w) } else { None });
        wide.fold(0.0, f32::max)
    };
    assert_eq!(knob(&rig), 22.0);
    let at = rig.named("자동 포맷").rect.center();
    rig.touch(TouchKind::Down, at);
    let drawn = rig.stage.drawn;
    // 길게 눌러도 하는 일이 없는 줄이라 누르고 있는 동안에도 멈춘다.
    rig.settle();
    assert!((knob(&rig) - 22.0 * 1.12).abs() < 0.01, "{}", knob(&rig));
    assert!(rig.stage.drawn > drawn);
    rig.touch(TouchKind::Up, at);
    rig.settle();
    assert_eq!(knob(&rig), 22.0);
}

const HOLD: &str = "길게 누르기 반응 시간";

/// 길게 누르기 반응 시간을 `hold_ms`로 바꾸라는 요청.
fn hold(hold_ms: u32) -> Order {
    Order::Ask(Command::Change(Change::Gestures(Gestures { hold_ms, ..Gestures::default() })))
}

#[test]
fn a_slider_is_applied_once_when_the_finger_leaves() {
    let mut rig = Rig::new(PageName::Gestures, full(), Shape { height: 3_000.0, ..SHAPE }, 1.0);
    let Placed { rect: Rect { x, w, .. }, .. } = *rig.named(HOLD);
    let y = rig.named(HOLD).rect.center().1;
    rig.touch(TouchKind::Down, (x + w - 40.0, y));
    assert_eq!(rig.screen.take_orders(), []);
    rig.touch(TouchKind::Move, (x + w - 1.0, y));
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Tick)]);
    assert_eq!(rig.named(HOLD).node.value.as_deref(), Some("0.50초"));
    rig.touch(TouchKind::Move, (x + 1.0, y));
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Tick)]);
    // 끄는 동안 앱이 상태를 보내도 손가락이 고른 값이 남는다.
    rig.screen.apply(Event::State(Box::new(full())), rig.now);
    rig.touch(TouchKind::Up, (x + 1.0, y));
    assert_eq!(rig.screen.take_orders(), [hold(100)]);
    rig.settle();
    assert_eq!(rig.named(HOLD).node.value.as_deref(), Some("0.10초"));
}

#[test]
fn a_slider_takes_a_tap_but_not_a_scroll_over_it() {
    let mut rig = Rig::new(PageName::Gestures, full(), Shape { height: 480.0, ..SHAPE }, 1.0);
    let Placed { rect: Rect { x, w, .. }, .. } = *rig.named(HOLD);
    let y = rig.named(HOLD).rect.center().1;
    let value = |rig: &Rig| rig.named(HOLD).node.value.clone();
    let before = value(&rig);
    // 막대 위에서 위로 민다. 페이지가 움직이고 값은 그대로다.
    rig.touch(TouchKind::Down, (x + 1.0, y));
    rig.touch(TouchKind::Move, (x + 1.0, y - 60.0));
    rig.touch(TouchKind::Up, (x + 1.0, y - 60.0));
    rig.settle();
    assert_eq!(value(&rig), before);
    let moved = rig.named(HOLD).rect.center().1;
    assert!(moved < y, "the page did not scroll: {y} -> {moved}");
    let changed =
        |rig: &mut Rig| rig.screen.take_orders().into_iter().filter(|order| matches!(order, Order::Ask(_))).count();
    assert_eq!(changed(&mut rig), 0);
    rig.touch(TouchKind::Down, (x + w - 1.0, moved));
    rig.touch(TouchKind::Up, (x + w - 1.0, moved));
    assert_eq!(value(&rig).as_deref(), Some("0.50초"));
    assert_eq!(changed(&mut rig), 1);
}

#[test]
fn a_screen_reader_moves_a_slider_one_step_at_a_time() {
    let mut rig = Rig::new(PageName::Gestures, full(), Shape { height: 3_000.0, ..SHAPE }, 1.0);
    let key = rig.named(HOLD).key;
    assert!(rig.screen.perform(key, Gesture::More, rig.now));
    // 앱이 답하기 전에 또 올려도 이어서 올라간다.
    assert!(rig.screen.perform(key, Gesture::More, rig.now));
    assert_eq!(rig.screen.take_orders(), [hold(200), hold(250)]);
    rig.settle();
    assert_eq!(rig.named(HOLD).node.range, Some((100.0, 500.0, 250.0)));
    for _ in 0..20 {
        rig.screen.perform(key, Gesture::Less, rig.now);
    }
    // 가장 작은 값에서는 더 내려가지 않는다.
    assert_eq!(rig.screen.take_orders(), [200, 150, 100].map(hold));
}

#[test]
fn a_slider_stops_only_at_its_steps() {
    let slider = Slider { value: 600, min: 200, max: 1_500, step: 100, show: |ms| ms.to_string() };
    let mut living = Living::default();
    with_room(|room| {
        let rail = Rect::new(0.0, 0.0, 300.0, 32.0);
        living.slider(7, slider, "침묵", rail, room);
        let mut drag = Drag { at: (0.0, 0.0), by: (0.0, 0.0), velocity: (0.0, 0.0), ended: true };
        for x in 0..300 {
            drag.at.0 = x as f32;
            let (number, slid) = living.drag(Id("slider", 7), drag, Time::ZERO).unwrap();
            assert_eq!(number, 7);
            if let Slid::Done(value) = slid {
                assert!((200..=1_500).contains(&value) && value % 100 == 0 && value != 600);
            }
        }
        assert_eq!(living.drag(Id("row", 7), drag, Time::ZERO), None);
    });
}

#[test]
fn a_long_value_leaves_room_for_the_title() {
    with_room(|room| {
        let (mut stack, mut living) = (Stack::new(room), Living::default());
        let row = Row::new(1, "모델").value("아주 긴 이름을 가진 모델 ".repeat(4).trim()).opens(Act::Back);
        stack.group("", vec![row], &mut living, room);
        let row = stack.items.iter().find(|item| item.id == Id("row", 1)).unwrap();
        assert!(row.rect.h > 56.0);
        let Look::Marks(marks) = &row.look else { panic!() };
        let lefts = marks.iter().filter_map(|mark| match mark {
            crate::Mark::Glyphs { left, .. } => Some(*left),
            _ => None,
        });
        let lefts: Vec<_> = lefts.collect();
        // 제목이 차지한 폭(두 글자)과 사이의 폭 뒤에서 값이 시작한다.
        assert!(lefts.len() > 2 && lefts[1..].iter().all(|&left| left >= 16.0 + 32.0 + 12.0), "{lefts:?}");
    });
}

/// 줄마다 적힌 글.
fn lines_of(item: &Item) -> Vec<String> {
    let Look::Marks(marks) = &item.look else { panic!() };
    let line = |mark: &Mark| match mark {
        Mark::Glyphs { text, range, .. } => Some(String::from_utf16_lossy(&text.units()[range.clone()])),
        _ => None,
    };
    marks.iter().filter_map(line).collect()
}

#[test]
fn a_long_value_never_splits_a_word_of_the_title() {
    for tenth in 2_000..2_100 {
        with_room(|room| {
            let (mut stack, mut living) = (Stack::within(tenth as f32 / 10.0), Living::default());
            let row = Row::new(1, "Model").value("Cohere Transcribe 2 Nano").opens(Act::Back);
            stack.block(vec![row], &mut living, room);
            let row = stack.items.iter().find(|item| item.id == Id("row", 1)).unwrap();
            assert_eq!(lines_of(row)[0], "Model", "{tenth}");
        });
    }
}

#[test]
fn a_value_goes_under_the_text_when_a_word_of_either_would_be_split() {
    for (width, under) in [(360.0, false), (180.0, true)] {
        with_room(|room| {
            let (mut stack, mut living) = (Stack::within(width), Living::default());
            let row = Row::new(1, "Tidy more with a language model").value("Download").opens(Act::Back);
            stack.block(vec![row], &mut living, room);
            let row = stack.items.iter().find(|item| item.id == Id("row", 1)).unwrap();
            let lines = lines_of(row);
            assert_eq!(lines.last().unwrap(), "Download", "{width}: {lines:?}");
            let Look::Marks(marks) = &row.look else { panic!() };
            let mut lefts = marks.iter().filter_map(|mark| match mark {
                Mark::Glyphs { left, .. } => Some(*left),
                _ => None,
            });
            assert_eq!(lefts.next_back() == Some(16.0), under, "{width}");
        });
    }
}

#[test]
fn a_wide_button_divides_a_text_that_does_not_fit() {
    with_room(|room| {
        let made = |text: &str, room: &mut Room| {
            let mut stack = Stack::within(200.0);
            stack.button(Button::new(Id::one("made"), text, Act::Back), room);
            (stack.items.remove(0), stack.y)
        };
        let (short, one) = made("Open", room);
        let (long, two) = made("Open the last transcribed file", room);
        assert_eq!((lines_of(&short).len(), one), (1, 48.0));
        assert!(lines_of(&long).len() > 1 && two > one, "{:?}", lines_of(&long));
        assert_eq!(long.rect.h, two);
    });
}

#[test]
fn two_buttons_are_equally_tall_or_one_above_the_other() {
    for width in [320.0, 200.0, 150.0, 100.0] {
        with_room(|room| {
            let button = |name: &'static str| Button::new(Id::one(name), name, Act::Back);
            let (items, height) = pair(button("Remove"), button("Save"), width, room);
            let [leave, main] = &items[..] else { panic!() };
            if leave.rect.y == main.rect.y {
                assert_eq!(leave.rect.h, main.rect.h, "{width}");
                assert_eq!([lines_of(leave).len(), lines_of(main).len()], [1, 1], "{width}");
            } else {
                assert!(main.rect.y + main.rect.h <= leave.rect.y, "{width}");
            }
            assert!(items.iter().all(|item| item.rect.y + item.rect.h <= height), "{width}");
        });
    }
}

#[test]
fn a_long_title_stays_away_from_the_button_beside_it() {
    with_room_of(SHAPE, 2.0, |room| {
        for name in ["기록", "Dictionary", "Transcripts"] {
            let mut stack = Stack::new(room);
            stack.title(name, room);
            let right = stack.left + stack.width - room.dp(REACH);
            assert!(stack.items[0].rect.x + stack.items[0].rect.w < right, "{name}");
        }
    });
}

#[test]
fn a_progress_bar_grows_and_then_rests() {
    with_room(|room| {
        let mut living = Living::default();
        let mut transfer = Transfer { total_bytes: 100, ..Transfer::default() };
        let mut bar = |transfer, room: &mut Room| {
            let [bar, text] = living.progress(1, transfer, (0.0, 0.0), 200.0, room);
            let Look::Live(live) = bar.look else { panic!() };
            (live, text.node.unwrap())
        };
        let (first, _) = bar(transfer, room);
        assert_eq!(first.next(room.now), Next::Rest);
        transfer.done_bytes = 50;
        let (second, node) = bar(transfer, room);
        assert_ne!(first.version(), second.version());
        assert_eq!((second.next(room.now), second.next(Time::from_secs(1))), (Next::Vsync, Next::Rest));
        assert_eq!(node.role, Role::Progress);
        let (same, _) = bar(transfer, room);
        assert_eq!(same.version(), second.version());
        transfer.waiting = Some(Wait::Connection);
        let (_, node) = bar(transfer, room);
        assert!(node.name.ends_with(", 연결을 기다리는 중"), "{}", node.name);
        transfer.verifying = true;
        let (sweeps, node) = bar(transfer, room);
        assert_eq!((sweeps.next(Time::from_secs(9)), node.name.as_str()), (Next::Vsync, "파일 검증 중"));
    });
}

#[test]
fn a_button_goes_under_the_text_when_a_word_would_be_split() {
    for (width, under) in [(320.0, false), (190.0, true)] {
        with_room(|room| {
            let (mut stack, mut living) = (Stack::within(width), Living::default());
            stack.block(vec![Row::new(1, "아주긴낱말이다 필요").button("받기 109 MB", Act::Back)], &mut living, room);
            let find = |id| stack.items.iter().find(|item| item.id == id).unwrap().rect;
            let (row, button, back) = (find(Id("row", 1)), find(Id("button", 1)), find(Id("group", 1)));
            assert_eq!(button.y > row.y + 24.0, under);
            assert!(button.x >= 16.0 && button.x + button.w <= width - 16.0, "{button:?}");
            assert!(button.y + button.h <= back.y + back.h, "{button:?} {back:?}");
        });
    }
}

#[test]
fn only_large_screens_narrow_the_column() {
    let column = |width: f32, height: f32, text: f32| {
        let shape = Shape { width: width * 3.0, height: height * 3.0, density: 3.0, insets: [0.0; 4], ..SHAPE };
        let mut found = (0.0, 0.0);
        with_room_of(shape, text, |room| found = room.column());
        (found.0 / 3.0, found.1 / 3.0)
    };
    // 전화기는 어느 방향으로 들어도 화면의 폭을 다 쓴다.
    for (width, height) in [(320.0, 640.0), (360.0, 780.0), (412.0, 915.0), (480.0, 1040.0)] {
        for text in [0.85, 1.0, 1.3, 2.0] {
            assert_eq!(column(width, height, text), (20.0, width - 40.0));
            assert_eq!(column(height, width, text), (20.0, height - 40.0));
        }
    }
    assert_eq!(column(824.0, 1318.0, 1.0), (102.0, 620.0));
    assert_eq!(column(1318.0, 824.0, 1.0), (349.0, 620.0));
    // 글자를 키우면 한 줄에 들어가는 글자 수를 지키도록 폭도 넓어진다.
    assert_eq!(column(1318.0, 824.0, 1.3), (256.0, 806.0));
    assert_eq!(column(824.0, 1318.0, 2.0), (20.0, 784.0));
    // 나눈 화면은 좁아서 그대로다.
    assert_eq!(column(653.0, 824.0, 1.0), (20.0, 613.0));
}

#[test]
fn gestures_are_changed_one_at_a_time() {
    let mut rig = Rig::new(PageName::Gestures, full(), Shape { height: 3_000.0, ..SHAPE }, 1.0);
    let usual = Gestures::default();
    let ask = |gestures| Order::Ask(Command::Change(Change::Gestures(gestures)));
    // 고른 값이 함께 읽힌다.
    for name in ["키 위에서 밀기, 커서 이동", "띄어쓰기 키를 길게 누르기, 커서 이동", "지우기 속도, 빠르게"]
    {
        rig.named(name);
    }
    let at = rig.named("키 위에서 밀기").rect.center();
    rig.touch(TouchKind::Down, at);
    rig.touch(TouchKind::Up, at);
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Off), ask(Gestures { slide: false, ..usual })]);

    // 시간은 단계마다 진동하고, 진동의 세기는 고르는 동안 그 세기로 울린다.
    let hold = rig.named("길게 누르기 반응 시간").clone();
    assert_eq!((hold.node.value.as_deref(), hold.node.range), (Some("0.15초"), Some((100.0, 500.0, 150.0))));
    let (left, y) = (hold.rect.x + 1.0, hold.rect.center().1);
    rig.touch(TouchKind::Down, (left, y));
    rig.touch(TouchKind::Up, (left, y));
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Tick), ask(Gestures { hold_ms: 100, ..usual })]);
    let buzz = rig.named("진동").clone();
    assert_eq!(buzz.node.value.as_deref(), Some("4단계"));
    let (left, y) = (buzz.rect.x + 1.0, buzz.rect.center().1);
    rig.touch(TouchKind::Down, (left, y));
    rig.touch(TouchKind::Up, (left, y));
    let buzzed = |level| Order::Ask(Command::TryBuzz(level));
    assert_eq!(rig.screen.take_orders(), [buzzed(0), ask(Gestures { buzz: 0, ..usual })]);
    rig.settle();
    assert_eq!(rig.named("진동").node.value.as_deref(), Some("끄기"));
    let key = rig.named("진동").key;
    assert!(rig.screen.perform(key, Gesture::More, rig.now));
    assert_eq!(rig.screen.take_orders(), [buzzed(1), ask(Gestures { buzz: 1, ..usual })]);
}

#[test]
fn the_aligner_row_follows_its_file() {
    let model = catalog::ALIGNER;
    let names = |file| {
        let mut state = full();
        let ready = Ready {
            model: catalog::ALL[1],
            description: String::new(),
            device: Device::Cpu,
            load_ms: 1,
            threads: 4,
            supports_style: true,
            words: WordSource::AlignerMissing,
        };
        state.engine = Engine::Ready(ready);
        state.model_mut(model).file = file;
        let rig = Rig::new(PageName::Models, state, Shape { height: 3_000.0, ..SHAPE }, 1.0);
        rig.screen.nodes().iter().map(|placed| placed.node.name.clone()).collect::<Vec<_>>()
    };
    let has = |names: &[String], start: &str| names.iter().any(|name| name.starts_with(start));
    let missing = names(FileState::default());
    assert!(
        has(&missing, "지금 모델은 정렬 모델이") && has(&missing, "받기 ") && !has(&missing, "취소"),
        "{missing:?}"
    );
    let transfer = Transfer { done_bytes: 1, total_bytes: 100, ..Transfer::default() };
    let moving = names(FileState { transfer: Some(transfer), ..FileState::default() });
    assert!(has(&moving, "지금 모델은 정렬 모델이") && has(&moving, "취소") && !has(&moving, "받기 "), "{moving:?}");
    // 받은 뒤 받아쓰기를 끝낼 때까지 모델을 다시 열지 않아도 받으라고 하지 않는다.
    let installed = names(FileState { installed: true, ..FileState::default() });
    assert!(!has(&installed, "지금 모델은 정렬 모델이") && !has(&installed, "받기 "), "{installed:?}");
}

#[test]
fn the_text_is_settled_by_a_better_model_when_there_is_one() {
    const SETTLE: &str = "확정은 더 정확한 모델로";
    let accurate = catalog::ACCURATE;
    let page = |state: &State| {
        let mut rig = Rig::new(PageName::Settings, state.clone(), Shape { height: 4_000.0, ..SHAPE }, 1.0);
        rig.settle();
        rig
    };
    let row = |rig: &Rig| rig.screen.nodes().iter().find(|placed| placed.node.name.starts_with(SETTLE)).cloned();
    let on = |rig: &Rig| row(rig).unwrap().node.on;
    // 받아 두지 않았으면 그 모델의 창을 연다.
    let mut state = full();
    let mut rig = page(&state);
    assert_eq!(on(&rig), None);
    assert!(rig.screen.perform(row(&rig).unwrap().key, Gesture::Click, rig.now));
    rig.settle();
    rig.named("받기 1.40 GB");
    // 받아 두었으면 켜고 끈다.
    state.settings.settles = false;
    state.model_mut(accurate).file.installed = true;
    let mut rig = page(&state);
    assert_eq!(on(&rig), Some(false));
    assert!(rig.screen.perform(row(&rig).unwrap().key, Gesture::Click, rig.now));
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::Change(Change::Settles(true)))));
    // 쓰지 못하는 까닭은 켜 두었을 때만 적는다.
    state.second = Second::Short;
    let short = |state: &State| row(&page(state)).unwrap().node.name.contains("메모리가 모자라");
    assert!(!short(&state));
    state.settings.settles = true;
    assert!(short(&state) && on(&page(&state)) == Some(true));
    // 가장 정확한 모델을 쓰고 있으면 줄이 없다.
    state.settings.model = accurate;
    assert!(row(&page(&state)).is_none());
}

#[test]
fn auto_format_leads_to_the_language_model_it_needs() {
    const FORMAT: &str = "자동 포맷";
    const MORE: &str = "언어 모델로 더 정리하기";
    let tidier = verbatim_core::catalog::DEFAULT_WRITER;
    let mut state = full();
    let rows = |state: &State| {
        let rig = Rig::new(PageName::Settings, state.clone(), SHAPE, 1.0);
        let more = rig.screen.nodes().iter().find(|placed| placed.node.name.starts_with(MORE));
        // 받기 전에 어디에 쓰이는지 알 수 있다.
        assert!(more.is_none_or(|placed| placed.node.name.contains("음성 키보드")));
        (rig.named(FORMAT).node.on, more.and_then(|placed| placed.node.value.clone()))
    };
    // 모델이 없어도 규칙으로는 정리하므로 켜고 끌 수 있다.
    assert_eq!(rows(&state), (Some(true), Some("받기".to_owned())));
    state.model_mut(tidier).file.transfer = Some(Transfer { done_bytes: 42, total_bytes: 100, ..Transfer::default() });
    assert_eq!(rows(&state), (Some(true), Some("42%".to_owned())));
    state.model_mut(tidier).file.transfer = None;
    // 화면이 낮아도 언어 모델의 묶음과 받을 모델의 줄이 보인다.
    let mut rig = Rig::new(PageName::Settings, state.clone(), SHAPE, 1.0);
    let row = rig.named(MORE).clone();
    assert!(rig.screen.perform(row.key, Gesture::Click, rig.now));
    assert_eq!(rig.screen.page_name(), PageName::Models);
    rig.settle();
    for name in ["언어 모델", &tidier.title()] {
        let shown = rig.named(name).rect;
        assert!(shown.y > SHAPE.insets[0] && shown.y + shown.h < SHAPE.height - 100.0, "{name} {shown:?}");
    }

    // 껐으면 받으라고 하지 않는다.
    state.settings.clean = false;
    assert_eq!(rows(&state), (Some(false), None));
    state.settings.clean = true;
    state.model_mut(tidier).file.installed = true;
    assert_eq!(rows(&state), (Some(true), None));
}
