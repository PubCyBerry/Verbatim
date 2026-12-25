use verbatim_core::{
    catalog,
    device::Device,
    haptic::Haptic,
    ipc::{Command, Event},
    keys::Gestures,
    paint::{Colors, Rect},
    settings::{Change, Settings},
    state::{Engine, FileState, Ready, State, Transfer, Wait, WordSource},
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

/// 설정과 고급의 모든 줄이 나오는 상태.
fn full() -> State {
    let mut state = State::new(Settings { threads: 4, ..Settings::default() });
    (state.max_threads, state.learned, state.npu_blocked) = (8, true, true);
    state.keyboard = verbatim_core::keyboard::Setup::On;
    state
}

#[test]
fn everything_that_can_be_pressed_has_a_name_and_is_tall_enough() {
    for page in [PageName::Settings, PageName::Gestures, PageName::Tuning] {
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
    let clean = rig.named("글 다듬기");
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
    assert_eq!(rig.named("글 다듬기").node.on, Some(false));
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
    let at = rig.named("글 다듬기").rect.center();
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

#[test]
fn a_slider_is_applied_once_when_the_finger_leaves() {
    let mut rig = Rig::new(PageName::Tuning, full(), Shape { height: 3_000.0, ..SHAPE }, 1.0);
    let Placed { rect: Rect { x, w, .. }, .. } = *rig.named("CPU 스레드 수");
    let y = rig.named("CPU 스레드 수").rect.center().1;
    rig.touch(TouchKind::Down, (x + w - 40.0, y));
    assert_eq!(rig.screen.take_orders(), []);
    rig.touch(TouchKind::Move, (x + w - 1.0, y));
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Tick)]);
    assert_eq!(rig.named("CPU 스레드 수").node.value.as_deref(), Some("8"));
    rig.touch(TouchKind::Move, (x + 1.0, y));
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Tick)]);
    // 끄는 동안 앱이 상태를 보내도 손가락이 고른 값이 남는다.
    rig.screen.apply(Event::State(Box::new(full())), rig.now);
    rig.touch(TouchKind::Up, (x + 1.0, y));
    assert_eq!(rig.screen.take_orders(), [Order::Ask(Command::Change(Change::Threads(1)))]);
    rig.settle();
    assert_eq!(rig.named("CPU 스레드 수").node.value.as_deref(), Some("1"));
}

#[test]
fn a_slider_takes_a_tap_but_not_a_scroll_over_it() {
    let mut rig = Rig::new(PageName::Tuning, full(), SHAPE, 1.0);
    let Placed { rect: Rect { x, w, .. }, .. } = *rig.named("CPU 스레드 수");
    let y = rig.named("CPU 스레드 수").rect.center().1;
    let value = |rig: &Rig| rig.named("CPU 스레드 수").node.value.clone();
    let before = value(&rig);
    // 막대 위에서 위로 민다. 페이지가 움직이고 값은 그대로다.
    rig.touch(TouchKind::Down, (x + 1.0, y));
    rig.touch(TouchKind::Move, (x + 1.0, y - 60.0));
    rig.touch(TouchKind::Up, (x + 1.0, y - 60.0));
    rig.settle();
    assert_eq!(value(&rig), before);
    let moved = rig.named("CPU 스레드 수").rect.center().1;
    assert!(moved < y, "the page did not scroll: {y} -> {moved}");
    let changed =
        |rig: &mut Rig| rig.screen.take_orders().into_iter().filter(|order| matches!(order, Order::Ask(_))).count();
    assert_eq!(changed(&mut rig), 0);
    rig.touch(TouchKind::Down, (x + w - 1.0, moved));
    rig.touch(TouchKind::Up, (x + w - 1.0, moved));
    assert_eq!(value(&rig).as_deref(), Some("8"));
    assert_eq!(changed(&mut rig), 1);
}

#[test]
fn a_screen_reader_moves_a_slider_one_step_at_a_time() {
    let mut rig = Rig::new(PageName::Tuning, full(), Shape { height: 3_000.0, ..SHAPE }, 1.0);
    let change = |ms| Order::Ask(Command::Change(Change::MinSilenceMs(ms)));
    let key = rig.named("구간을 닫는").key;
    assert!(rig.screen.perform(key, Gesture::More, rig.now));
    // 앱이 답하기 전에 또 올려도 이어서 올라간다.
    assert!(rig.screen.perform(key, Gesture::More, rig.now));
    assert_eq!(rig.screen.take_orders(), [change(700), change(800)]);
    rig.settle();
    assert_eq!(rig.named("구간을 닫는").node.range, Some((200.0, 1_500.0, 800.0)));
    for _ in 0..20 {
        rig.screen.perform(key, Gesture::Less, rig.now);
    }
    // 가장 작은 값에서는 더 내려가지 않는다.
    assert_eq!(rig.screen.take_orders(), [700, 600, 500, 400, 300, 200].map(change));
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
        let rig = Rig::new(PageName::Tuning, state, Shape { height: 3_000.0, ..SHAPE }, 1.0);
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
fn tidying_tells_what_it_needs() {
    const TITLE: &str = "말이 끝나면 저절로 다듬기";
    let mut state = full();
    let shape = Shape { height: 3_000.0, ..SHAPE };
    // 언어 모델이 없으면 받는 곳을 연다.
    let mut rig = Rig::new(PageName::Settings, state.clone(), shape, 1.0);
    let row = rig.named(TITLE).clone();
    assert_eq!((row.node.name.as_str(), row.node.on), ("말이 끝나면 저절로 다듬기, Gemma 4 E2B를 받으면 씁니다", None));
    assert!(rig.screen.perform(row.key, Gesture::Click, rig.now));
    assert_eq!(rig.screen.page_name(), PageName::Models);
    // 화면이 낮아도 받을 모델의 줄이 보인다. 앞 페이지로 돌아가 다시 열면 처음부터 보인다.
    let mut rig = Rig::new(PageName::Settings, state.clone(), SHAPE, 1.0);
    let row = rig.named(TITLE).clone();
    assert!(rig.screen.perform(row.key, Gesture::Click, rig.now));
    rig.settle();
    let model = verbatim_core::catalog::Model::tidier().title();
    let shown = rig.named(&model).rect;
    assert!(shown.y > SHAPE.insets[0] && shown.y + shown.h < SHAPE.height - 100.0, "{shown:?}");

    state.model_mut(verbatim_core::catalog::Model::tidier()).file.installed = true;
    let mut rig = Rig::new(PageName::Settings, state.clone(), shape, 1.0);
    let row = rig.named(TITLE).clone();
    assert_eq!((row.node.on, row.clicks), (Some(true), true));
    assert!(rig.screen.perform(row.key, Gesture::Click, rig.now));
    assert_eq!(rig.screen.take_orders()[1], Order::Ask(Command::Change(Change::Tidy(false))));

    // 글 다듬기를 끄면 켜 두었어도 꺼진 모양이고 눌리지 않는다.
    state.settings.clean = false;
    let rig = Rig::new(PageName::Settings, state, shape, 1.0);
    let row = rig.named(TITLE);
    assert_eq!((row.node.on, row.node.enabled, row.clicks), (Some(false), false, false));
}

#[test]
fn doubtful_answers_are_chosen_only_while_tidying() {
    const TITLE: &str = "확실하지 않아도 고치고 알리기";
    let shape = Shape { height: 3_000.0, ..SHAPE };
    let row = |state: &State| {
        let rig = Rig::new(PageName::Settings, state.clone(), shape, 1.0);
        let row = rig.named(TITLE);
        (row.node.on, row.node.enabled, row.clicks)
    };
    let dim = (Some(false), false, false);
    // 언어 모델이 없다.
    let mut state = full();
    assert_eq!(row(&state), dim);

    state.model_mut(verbatim_core::catalog::Model::tidier()).file.installed = true;
    assert_eq!(row(&state), (Some(true), true, true));
    let mut rig = Rig::new(PageName::Settings, state.clone(), shape, 1.0);
    let key = rig.named(TITLE).key;
    assert!(rig.screen.perform(key, Gesture::Click, rig.now));
    assert_eq!(rig.screen.take_orders()[1], Order::Ask(Command::Change(Change::Doubtful(false))));

    state.settings.tidy = false;
    assert_eq!(row(&state), dim);
    (state.settings.tidy, state.settings.clean) = (true, false);
    assert_eq!(row(&state), dim);
}
