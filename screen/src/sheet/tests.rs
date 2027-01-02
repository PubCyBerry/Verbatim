use verbatim_core::{
    alike,
    catalog::{self, LANGUAGES},
    check::DeviceCheck,
    dictionary::Entry,
    ending::{Question, stops_note},
    import::{Importing, Origin},
    ipc::{Command, Event, Fetch, Notify},
    mishear::Offer,
    moves::Reach,
    paint::{Colors, Letters},
    people::Known,
    play::{Play, Playing},
    record::{Keep, Record, Source, Summary},
    refine::{Edit, Kind, Rules},
    say::{self, Locale},
    send::Parcel,
    settings::{Change, Settings},
    speaker::{SpeakerTurn, Word},
    spellings::{Spelling, Spellings},
    state::{Said, Segment, SegmentState, State, Transfer},
    tidy,
};

use super::*;
use crate::{
    Calendar,
    fake::{FakeCalendar, FakeStage},
    mark::Mark,
    page::Chosen,
    screen::{Gesture, Placed, Screen, Shape, Touch, TouchKind},
    stage::Next,
    widgets::REACH,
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

const RECORD: u64 = 77;

struct Rig {
    screen: Screen,
    stage: FakeStage,
    now: Time,
    /// 듣는 동안에는 아래의 막대가 계속 움직인다.
    listening: bool,
}

impl Rig {
    fn new(window: Window, state: State, shape: Shape, scale: f32) -> Self {
        let (calendar, stage) = (Box::new(FakeCalendar), FakeStage { scale, ..FakeStage::new() });
        let mut rig = Self { screen: Screen::new(calendar, shape), stage, now: Time::ZERO, listening: state.recording };
        rig.screen.apply(Event::State(Box::new(state)), rig.now);
        rig.screen.apply(Event::Record(Box::new(record())), rig.now);
        rig.settle();
        rig.screen.go(Act::Show(window), rig.now);
        rig.settle();
        rig.screen.take_orders();
        rig
    }

    fn frame(&mut self) -> Next {
        self.screen.frame(self.now, &mut self.stage)
    }

    fn settle(&mut self) {
        for _ in 0..1_000 {
            match self.frame() {
                Next::Vsync => self.now += Time::from_millis(8),
                // 듣는 동안 막대에 적는 시간은 1초마다 바뀐다.
                Next::At(at) if at > self.now + Time::from_millis(500) => return,
                Next::At(at) => self.now = at.max(self.now + Time::from_millis(1)),
                Next::Rest => return,
            }
        }
        assert!(self.listening, "it never rests");
    }

    fn touch(&mut self, kind: TouchKind, (x, y): (f32, f32)) {
        self.screen.touch(Touch { kind, pointer: 0, x, y, at: self.now });
    }

    fn tap(&mut self, name: &str) {
        let at = self.named(name).rect.center();
        self.press(at);
    }

    fn press(&mut self, at: (f32, f32)) {
        self.touch(TouchKind::Down, at);
        self.now += Time::from_millis(30);
        self.touch(TouchKind::Up, at);
    }

    /// 이름이 `name`인 것 가운데 마지막 것을 누른다.
    fn tap_last(&mut self, name: &str) {
        let at = self.screen.nodes().iter().rfind(|placed| placed.node.name == name).unwrap().rect.center();
        self.touch(TouchKind::Down, at);
        self.now += Time::from_millis(30);
        self.touch(TouchKind::Up, at);
    }

    /// 위아래로 `by`만큼 끌고, 멈춘 뒤에 뗀다.
    fn pull(&mut self, from: (f32, f32), by: f32) {
        self.touch(TouchKind::Down, from);
        for i in 1..=30 {
            self.now += Time::from_millis(16);
            self.touch(TouchKind::Move, (from.0, from.1 + by * (i as f32 / 20.0).min(1.0)));
            self.frame();
        }
        self.touch(TouchKind::Up, (from.0, from.1 + by));
    }

    fn named(&self, name: &str) -> &Placed {
        let found = self.screen.nodes().iter().find(|placed| placed.node.name.starts_with(name));
        found.unwrap_or_else(|| panic!("there is no {name}"))
    }

    fn names(&self) -> Vec<String> {
        self.screen.nodes().iter().map(|placed| placed.node.name.clone()).collect()
    }

    fn texts(&self) -> Vec<String> {
        fn walk(marks: Vec<Mark>, found: &mut Vec<String>) {
            for mark in marks {
                match mark {
                    Mark::Glyphs { text, range, .. } => found.push(String::from_utf16_lossy(&text.units()[range])),
                    Mark::Posed { marks, .. } => walk(marks, found),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        let shown = self.stage.placed().into_iter().filter(|(pose, _)| pose.alpha > 0.0);
        shown.for_each(|(_, marks)| walk(marks, &mut found));
        found
    }

    /// 창이 열려 있는지 여부. 열려 있으면 화면의 이름이 창의 이름이다.
    fn is_open(&self) -> bool {
        self.screen.nodes().iter().all(|placed| placed.node.name != "홈")
    }
}

fn record() -> Record {
    let word = |i: i64| Word { text: "받아쓰기".to_owned(), start_ms: i * 400, end_ms: i * 400 + 300 };
    let words: Vec<_> = (0..12).map(word).collect();
    let text = "음 내일 만나요\n\n음 그래요".to_owned();
    let edit = |start: usize| Edit { start, end: start + "음 ".len(), text: String::new(), kind: Kind::Filler };
    let edits = vec![edit(0), edit(text.rfind('음').unwrap())];
    let said = Said { text, words: words.clone(), edits, whole: true, ..Said::default() };
    let segment = Segment {
        id: 3,
        state: SegmentState::Done,
        text: "내일 만나요\n\n그래요".to_owned(),
        audio_ms: 5_000,
        wall_ms: 400,
        words,
        said: Some(said),
        ..Segment::default()
    };
    Record { id: RECORD, names: vec![(1, "민수".to_owned())], segments: vec![segment], ..Record::default() }
}

fn state() -> State {
    State { npu: Some("Hexagon HTP v79".to_owned()), ..State::new(Settings::default()) }
}

fn windows() -> Vec<Window> {
    vec![
        Window::Segment { record: RECORD, segment: 3 },
        Window::SpeakerName { record: RECORD, speaker: 1 },
        Window::Speaker { record: RECORD, place: Spoken { segment: 3, run: 0, inside: false } },
        Window::More(RECORD),
        Window::Again(RECORD),
        Window::Same { record: RECORD, groups: groups() },
        Window::Word(None),
        Window::Word(Some("Hexagon".to_owned())),
        Window::Phrase(None),
        Window::Phrase(Some("집 주소".to_owned())),
        Window::Language,
        Window::Locale,
        Window::Split,
        Window::Keep,
        Window::Ending,
        Window::Appearance,
        Window::Ended,
        Window::Trim(RECORD),
        Window::Hangul,
        Window::Pace,
        Window::Switch,
        Window::Model(catalog::DEFAULT),
        Window::Model(catalog::DIARIZER),
        Window::Model(catalog::DEFAULT_WRITER),
        Window::Discard,
        Window::ClearRecords,
        Window::ForgetWords,
        Window::Shorten(Keep::Day),
        Window::CostsData(LARGE),
        Window::AllowNotifications(Notify::Received),
        Window::DeleteModel(catalog::DEFAULT),
        Window::DeleteNpu(catalog::DEFAULT),
    ]
}

#[test]
fn everything_that_can_be_pressed_has_a_name_and_is_tall_enough() {
    let wide = Shape { width: 780.0, height: 360.0, insets: [24.0, 24.0, 16.0, 24.0], ..SHAPE };
    for window in windows() {
        for (shape, scale) in [(SHAPE, 1.0), (SHAPE, 2.0), (wide, 1.0)] {
            let rig = Rig::new(window.clone(), state(), shape, scale);
            assert!(rig.is_open() && !rig.screen.title().is_empty(), "{window:?}");
            for Placed { rect, node, clicks, .. } in rig.screen.nodes() {
                assert!(!node.name.is_empty(), "{window:?}");
                assert!(rect.x >= 0.0 && rect.x + rect.w <= shape.width, "{window:?} {}: {rect:?}", node.name);
                assert!(!clicks || rect.h >= REACH && rect.w >= REACH, "{window:?} {}: {rect:?}", node.name);
            }
        }
    }
}

#[test]
fn a_short_panel_sits_on_the_bottom_and_everything_goes_away_with_it() {
    let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
    let last = rig.named(Keep::ALL[4].label()).rect;
    assert_eq!(last.y + last.h, SHAPE.height - 16.0 - 24.0);
    let layers = rig.stage.layers.len();
    assert!(rig.screen.back(rig.now));
    rig.settle();
    assert!(!rig.is_open() && rig.stage.layers.len() < layers - 5);
}

#[test]
fn a_choice_is_marked_at_once_and_the_window_closes_by_itself() {
    let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
    let keep = *Keep::ALL.iter().find(|&&keep| keep != Settings::default().keep).unwrap();
    rig.tap(keep.label());
    let change = Order::Ask(Command::Change(Change::Keep(keep)));
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Tick), change]);
    rig.frame();
    let node = &rig.named(keep.label()).node;
    assert_eq!((node.role, node.on), (Role::Radio, Some(true)));
    rig.settle();
    assert!(!rig.is_open());
}

#[test]
fn a_long_panel_scrolls_and_is_pulled_down_only_from_the_top() {
    let mut rig = Rig::new(Window::Language, state(), Shape { height: 500.0, ..SHAPE }, 1.0);
    let (first, last) = (LANGUAGES[0].label(), LANGUAGES[LANGUAGES.len() - 1].label());
    assert!(rig.named(last).rect.y > 500.0);
    // 위로 밀면 내용이 올라온다.
    rig.pull((180.0, 400.0), -300.0);
    rig.settle();
    let above = rig.named(first).rect.y;
    assert!(above < 0.0 && rig.is_open());
    // 가운데를 보고 있으면 아래로 끌어도 닫히지 않고 내용이 내려온다.
    rig.pull((180.0, 200.0), 100.0);
    rig.settle();
    assert!(rig.is_open() && rig.named(first).rect.y > above);
    while rig.screen.scroll(false, None, rig.now) {
        rig.settle();
    }
    rig.screen.take_orders();
    rig.pull((180.0, 100.0), 300.0);
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Threshold)]);
    rig.settle();
    assert!(!rig.is_open());
}

/// 내비게이션 버튼의 자리를 덮는 면. 덮지 않으면 `None`.
fn foot(rig: &Rig) -> Option<Rect> {
    let laid = rig.screen.laid(rig.now);
    let foot = laid.iter().find(|laid| laid.item.id == Id::one("foot")).expect("the foot");
    (!foot.item.look.is_empty()).then_some(foot.rect)
}

#[test]
fn a_long_panel_keeps_its_words_off_the_navigation_buttons() {
    for insets in [[24.0, 0.0, 16.0, 0.0], [24.0, 0.0, 48.0, 0.0]] {
        let shape = Shape { insets, ..SHAPE };
        let mut rig = Rig::new(Window::License, state(), shape, 1.0);
        let cover = foot(&rig).expect("the panel scrolls");
        assert_eq!((cover.y, cover.y + cover.h), (shape.height - insets[2] - BELOW, shape.height));
        while rig.screen.scroll(true, None, rig.now) {
            rig.settle();
        }
        let last = rig.named("Unless required by applicable law or agreed to in writing, software").rect;
        assert!(last.y > 0.0 && last.y + last.h <= cover.y + 0.5, "{last:?} {cover:?}");
        // 화면 키보드가 버튼의 자리를 덮는다.
        rig.screen.resize(Shape { typing: true, insets: [24.0, 0.0, 300.0, 0.0], ..shape }, rig.now);
        rig.settle();
        assert_eq!(foot(&rig), None);
    }
    // 다 보이는 패널에는 가릴 글이 없다.
    assert_eq!(foot(&Rig::new(Window::Keep, state(), SHAPE, 1.0)), None);
}

#[test]
fn a_panel_moves_its_words_in_only_where_it_is_covered() {
    // 카메라가 왼쪽에 있는 가로 화면. 넓으면 막대(88 dp)까지 뺀 나머지의 가운데라 패널이 거기까지 가지 않는다.
    for (width, bar, expected) in [(1318.0, 138.0, 0.0), (600.0, 0.0, 30.0), (400.0, 0.0, 50.0)] {
        let shape = Shape { width, insets: [24.0, 0.0, 16.0, 50.0], ..SHAPE };
        let rig = Rig::new(Window::Keep, state(), shape, 1.0);
        let title = rig
            .screen
            .nodes()
            .iter()
            .find(|placed| placed.node.role == Role::Heading)
            .expect("the name of the panel")
            .rect;
        let left = (bar + width - MOST_PANEL).max(0.0) / 2.0;
        assert_eq!(title.x, left + expected + MARGIN, "{width}");
    }
}

#[test]
fn a_panel_pulled_a_little_comes_back() {
    let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
    let title = rig.named("보관 기간").rect;
    rig.pull(title.center(), 50.0);
    rig.settle();
    assert_eq!(rig.named("보관 기간").rect, title);
    // 위로 당기면 조금만 따라온다.
    let (x, y) = title.center();
    rig.touch(TouchKind::Down, (x, y));
    for by in [20.0, 60.0, 200.0] {
        rig.now += Time::from_millis(16);
        rig.touch(TouchKind::Move, (x, y - by));
        rig.frame();
    }
    let lifted = title.y - rig.named("보관 기간").rect.y;
    assert!(lifted > 0.0 && lifted < STRETCH, "{lifted}");
}

#[test]
fn weights_kept_for_opening_are_counted_and_can_be_deleted_alone() {
    let model = catalog::ALL[3];
    let mut state = state();
    let file = &mut state.model_mut(model).file;
    (file.installed, file.packed_bytes) = (true, 1_200_000_000);
    let size = format!("용량 {}", verbatim_core::fmt::bytes(model.size_bytes + 1_200_000_000));
    let mut rig = Rig::new(Window::Model(model), state.clone(), SHAPE, 1.0);
    assert!(rig.screen.nodes().iter().any(|placed| placed.node.name == size));
    rig.tap("삭제 1.20 GB");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::DeletePacked(model))));

    // 쓰고 있는 전사 모델에는 버튼이 없다.
    let file = &mut state.model_mut(catalog::DEFAULT).file;
    (file.installed, file.packed_bytes) = (true, 400_000_000);
    let rig = Rig::new(Window::Model(catalog::DEFAULT), state, SHAPE, 1.0);
    assert!(!rig.screen.nodes().iter().any(|placed| placed.node.name.starts_with("삭제 ")));
}

#[test]
fn a_model_without_a_comparable_error_rate_says_so_and_tells_its_limits() {
    let model = catalog::Model::by_id("tinyasr-ko").unwrap();
    let named = |model, name: &str| {
        let rig = Rig::new(Window::Model(model), state(), SHAPE, 1.0);
        rig.screen.nodes().iter().any(|placed| placed.node.name == name)
    };
    assert!(named(model, "글자 오류율 측정 안 됨") && named(model, model.note.unwrap()()));
    assert!(named(catalog::DEFAULT, "글자 오류율 2.67%"));
}

#[test]
fn deleting_asks_first_and_tells_the_real_sizes() {
    let model = catalog::WRITERS[1];
    let mut state = state();
    let file = &mut state.model_mut(model).file;
    (file.installed, file.packed_bytes) = (true, 1_200_000_000);
    assert_eq!(state.delete_note(model), "2.25 GB 파일이 삭제됩니다. 다시 사용하려면 1.05 GB를 다운로드해야 합니다.");
    let model = catalog::DEFAULT;
    let npu = state.model_mut(model).npu.as_mut().unwrap();
    (npu.file.installed, npu.stored_bytes) = (true, 500_000_000);
    let mut rig = Rig::new(Window::Model(model), state, SHAPE, 1.0);
    rig.tap("삭제");
    rig.settle();
    let deletes = Order::Ask(Command::DeleteNpu(model));
    assert!(!rig.screen.take_orders().contains(&deletes));
    assert_eq!(rig.screen.title(), "NPU 가속 파일을 삭제할까요?");
    rig.tap("삭제");
    assert!(rig.screen.take_orders().contains(&deletes));
}

/// 낮은 화면에서 글자를 키우면 글이 넘친다. 그때도 버튼은 누를 수 있고, 글은 밀어서 끝까지 읽는다.
#[test]
fn a_question_taller_than_the_screen_keeps_its_buttons_and_scrolls_its_words() {
    let shape = Shape { width: 480.0, height: 320.0, ..SHAPE };
    for locale in [Locale::Korean, Locale::English] {
        say::within(locale, || {
            let mut rig = Rig::new(Window::ForgetWords, state(), shape, 2.4);
            let find = |rig: &Rig, id: &'static str| {
                let laid = rig.screen.laid(rig.now);
                laid.iter().rfind(|laid| laid.item.id == Id::one(id)).map(|laid| laid.rect).unwrap()
            };
            let bottom = shape.height - shape.insets[2];
            let (words, cancel, confirm) = (find(&rig, "words"), find(&rig, "cancel"), find(&rig, "confirm"));
            for button in [cancel, confirm] {
                assert!(button.y >= shape.insets[0] && button.y + button.h <= bottom, "{locale:?}: {button:?}");
            }
            assert!(words.y + words.h > cancel.y, "{locale:?}: it fits");
            rig.pull((240.0, shape.insets[0] + 40.0), -600.0);
            rig.settle();
            let moved = find(&rig, "words");
            assert!(moved.y < words.y && moved.y + moved.h <= cancel.y, "{locale:?}: {moved:?} {cancel:?}");
            assert_eq!(find(&rig, "cancel"), cancel);
            assert!(rig.is_open());
        });
    }
}

#[test]
fn an_npu_file_that_is_not_used_can_be_deleted() {
    let model = catalog::DEFAULT;
    let file = |state: &mut State| {
        let npu = state.model_mut(model).npu.as_mut().unwrap();
        (npu.file.installed, npu.stored_bytes) = (true, 500_000_000);
        npu.check = Some(DeviceCheck::failed("글이 다름"));
    };
    let mut failed = state();
    failed.npu = Some("NPU".to_owned());
    file(&mut failed);
    let mut blocked = state();
    (blocked.npu, blocked.npu_blocked) = (None, true);
    file(&mut blocked);
    for (state, checks_again) in [(failed, true), (blocked, false)] {
        let mut rig = Rig::new(Window::Model(model), state, SHAPE, 1.0);
        let names: Vec<_> = rig.screen.nodes().iter().map(|placed| placed.node.name.clone()).collect();
        assert_eq!(names.iter().any(|name| name == "다시 확인"), checks_again, "{names:?}");
        assert!(names.iter().any(|name| name.contains("500 MB")), "{names:?}");
        rig.tap("삭제");
        rig.settle();
        assert_eq!(rig.screen.title(), "NPU 가속 파일을 삭제할까요?");
    }
}

/// 녹음이 있고 화자가 둘 이상일 수 있는 기록에서만 화자를 다시 나눈다. 끝나면 되돌릴 수 있다.
#[test]
fn the_speakers_of_a_recording_are_divided_again() {
    let lines = |record: Record| {
        let mut state = state();
        state.model_mut(catalog::DIARIZER).file.installed = true;
        let mut rig = Rig::new(Window::More(RECORD), state, SHAPE, 1.0);
        rig.screen.apply(Event::Record(Box::new(record)), rig.now);
        rig.settle();
        rig
    };
    let turn = |speaker, start_ms| SpeakerTurn { speaker, start_ms, end_ms: start_ms + 2_000 };
    let segment = |id, turns| Segment {
        id,
        state: SegmentState::Done,
        text: "네.".to_owned(),
        turns,
        audio_ms: 4_000,
        ..Segment::default()
    };
    let kept = |turns: Vec<SpeakerTurn>| Record {
        id: RECORD,
        tape_ms: 4_000,
        segments: vec![segment(0, turns)],
        ..Record::default()
    };
    let offers = |rig: &Rig, name: &str| rig.names().iter().any(|known| known.starts_with(name));
    const DIVIDE: &str = "화자 다시 구분";
    let two = kept(vec![turn(1, 0), turn(2, 2_000)]);
    assert!(offers(&lines(two.clone()), DIVIDE));
    assert!(offers(&lines(kept(Vec::new())), DIVIDE), "nobody knows how many people spoke");
    // 한 사람으로 나온 짧은 메모에는 없고, 1분이 넘는 녹음에는 있다.
    let alone = |tape_ms| Record { tape_ms, ..kept(vec![turn(1, 0)]) };
    assert!(!offers(&lines(alone(60_000)), DIVIDE) && offers(&lines(alone(60_001)), DIVIDE));
    assert!(!offers(&lines(Record { tape_ms: 0, ..two.clone() }), DIVIDE));

    let mut rig = lines(two.clone());
    let name = rig.names().into_iter().find(|name| name.starts_with(DIVIDE)).unwrap();
    rig.tap(&name);
    rig.settle();
    assert_eq!(asked(&mut rig), [Command::DivideAgain(RECORD)]);
    rig.screen.apply(Event::Divided { record: RECORD, people: Some((3, 2)) }, rig.now);
    rig.settle();
    assert!(rig.texts().contains(&"화자 2명으로 구분했습니다".to_owned()));
    rig.tap("실행취소");
    assert_eq!(asked(&mut rig), [Command::UndoDivide(RECORD)]);
    let mut divided = two;
    assert!(divided.divide(vec![(0, vec![turn(1, 0), turn(1, 2_000)])]).is_some());
    assert!(offers(&lines(divided), "이전 화자 구분으로 되돌리기"));
}

#[test]
fn a_model_without_an_encoder_for_this_device_only_tells_so() {
    let model = catalog::Model::by_id("2b-q4_k_m").unwrap();
    let shown = |hexagon| {
        let mut state = state();
        state.use_hexagon(hexagon);
        let rig = Rig::new(Window::Model(model), state, SHAPE, 1.0);
        rig.screen.nodes().iter().map(|placed| placed.node.name.clone()).collect::<Vec<_>>()
    };
    // Snapdragon 8 Elite에서는 세 파일을 한 번에 받는다.
    let names = shown(catalog::HEXAGON_V79);
    assert!(names.iter().any(|name| name.contains("다운로드") && name.contains("4.11 GB")), "{names:?}");
    let names = shown(catalog::HEXAGON_V75);
    assert!(names.iter().any(|name| name.contains(say::models::no_npu_file())), "{names:?}");
    assert!(!names.iter().any(|name| name.contains("4.11 GB") || name.contains("넣는 방법")), "{names:?}");
}

#[test]
fn a_file_left_halfway_can_be_deleted() {
    let model = catalog::WRITERS[1];
    let mut state = state();
    state.model_mut(model).file.partial_bytes = 88_000_000;
    let mut rig = Rig::new(Window::Model(model), state, SHAPE, 1.0);
    assert!(rig.screen.nodes().iter().any(|placed| placed.node.name == "용량 88 MB / 1.05 GB"));
    rig.tap("삭제 88 MB");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::DeletePart(model))));
}

#[test]
fn a_writer_is_chosen() {
    let model = catalog::WRITERS[1];
    let mut state = state();
    state.model_mut(model).file.installed = true;
    let mut rig = Rig::new(Window::Model(model), state, SHAPE, 1.0);
    rig.tap("사용");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::Change(Change::Writer(model)))));
}

#[test]
fn asking_first_closes_only_itself_and_then_does_it() {
    let model = catalog::DEFAULT;
    let mut rig = Rig::new(Window::Model(model), state(), SHAPE, 1.0);
    rig.screen.go(Act::Show(Window::DeleteModel(model)), rig.now);
    rig.settle();
    rig.tap("삭제");
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Discard), Order::Ask(Command::Delete(model))]);
    rig.settle();
    assert_eq!(rig.screen.title(), model.title());

    rig.screen.go(Act::Show(Window::ClearRecords), rig.now);
    rig.settle();
    rig.tap("취소");
    rig.settle();
    assert_eq!(rig.screen.take_orders(), []);
    assert_eq!(rig.screen.title(), model.title());
}

#[test]
fn asking_to_discard_closes_when_the_words_are_already_kept() {
    let mut state = state();
    state.recording = true;
    let mut rig = Rig::new(Window::Discard, state.clone(), SHAPE, 1.0);
    rig.screen.apply(Event::State(Box::new(state.clone())), rig.now);
    rig.settle();
    assert!(rig.is_open());
    state.recording = false;
    rig.screen.apply(Event::State(Box::new(state)), rig.now);
    rig.settle();
    assert!(!rig.is_open());
}

#[test]
fn a_segment_strikes_only_what_was_removed() {
    let mut rig = Rig::new(Window::Segment { record: RECORD, segment: 3 }, state(), SHAPE, 1.0);
    let struck = |mark: &Mark| match mark {
        Mark::Glyphs { text, range, face, color, .. } if *color == Colors::LIGHT.ink_3 && face.style == Style::Body => {
            Some(String::from_utf16_lossy(&text.units()[range.clone()]).trim().to_owned())
        }
        _ => None,
    };
    let found: Vec<_> = rig.stage.picture().iter().flat_map(|(_, marks)| marks).filter_map(struck).collect();
    assert_eq!(found, ["음", "음"]);
    // 줄은 "음"의 폭에 양옆으로 조금 더한 만큼이고, 뒤의 빈칸까지 가지 않는다.
    let lines = rig.stage.picture().into_iter().flat_map(|(_, marks)| marks).filter_map(|mark| match mark {
        Mark::Fill { rect, color, .. } if color == Colors::LIGHT.ink_3 => Some(rect.w),
        _ => None,
    });
    let lines: Vec<_> = lines.collect();
    assert!(lines.len() == 2 && lines.iter().all(|&width| width < 16.0 + 4.0), "{lines:?}");
    rig.tap("원문 사용");
    let command = Command::UseSaid { record: RECORD, segment: 3, said: true };
    assert_eq!(rig.screen.take_orders(), [Order::Ask(command)]);
    rig.settle();
    assert!(!rig.is_open());
}

#[test]
fn a_guessed_word_shows_what_was_heard_and_can_be_put_back() {
    let mut record = record();
    let segment = &mut record.segments[0];
    let (word, id) = (segment.text.split_whitespace().next().unwrap().to_owned(), segment.id);
    assert!(verbatim_core::fix::apply_by(segment, 0..word.len(), "바로잡음", verbatim_core::fix::By::Listed));
    let mut rig = Rig::new(Window::Segment { record: RECORD, segment: id }, state(), SHAPE, 1.0);
    assert!(rig.names().iter().all(|name| name != "수정된 단어"));
    rig.screen.apply(Event::Record(Box::new(record)), rig.now);
    rig.settle();
    rig.named("수정된 단어");
    rig.tap("실행취소");
    let end = "바로잡음".len();
    let command = Command::RejectGuess { record: RECORD, segment: id, start: 0, end, old: "바로잡음".to_owned() };
    assert_eq!(asked(&mut rig), [command]);
}

/// 화자를 저절로 나누는 동안에는 창이 열린 것을 앱에 알린다. 닫힌 것은 적은 이름보다 나중에 알린다.
#[test]
fn what_is_typed_while_speakers_are_divided_is_told_first() {
    let state = State { redividing: Some(RECORD), ..state() };
    let window = || Window::SpeakerName { record: RECORD, speaker: 1 };
    let mut rig = Rig::new(window(), state, SHAPE, 1.0);
    rig.screen.back(rig.now);
    assert_eq!(rig.screen.take_orders(), [Order::Ask(Command::Busy(false))]);
    rig.screen.go(Act::Show(window()), rig.now);
    assert_eq!(rig.screen.take_orders(), [Order::Ask(Command::Busy(true))]);
    rig.settle();
    rig.tap("이름");
    rig.settle();
    rig.screen.typed("지수", rig.now);
    rig.screen.submitted(rig.now);
    rig.frame();
    let asked = rig.screen.take_orders().into_iter().filter_map(|order| match order {
        Order::Ask(command) => Some(command),
        _ => None,
    });
    let named = Command::NameSpeaker { record: RECORD, speaker: 1, name: "지수".to_owned() };
    assert_eq!(asked.collect::<Vec<_>>(), [named, Command::Busy(false)]);
}

/// 화자를 저절로 나누는 동안, 만지거나 스크롤하는 화면은 멈춘 뒤에야 바꿔도 된다고 알린다.
#[test]
fn a_touched_screen_is_busy_until_it_comes_to_rest() {
    let mut rig = Rig::new(Window::SpeakerName { record: RECORD, speaker: 1 }, state(), SHAPE, 1.0);
    rig.screen.back(rig.now);
    rig.settle();
    rig.screen.take_orders();
    rig.screen.apply(Event::State(Box::new(State { redividing: Some(RECORD), ..state() })), rig.now);
    let touch = |rig: &mut Rig, kind, y| {
        rig.now += Time::from_millis(16);
        rig.screen.touch(Touch { kind, pointer: 0, x: 180.0, y, at: rig.now });
        rig.screen.take_orders().contains(&Order::Ask(Command::Busy(true)))
    };
    assert!(touch(&mut rig, TouchKind::Down, 600.0));
    rig.frame();
    for y in [560.0, 500.0, 420.0] {
        touch(&mut rig, TouchKind::Move, y);
        rig.frame();
    }
    touch(&mut rig, TouchKind::Up, 420.0);
    let rested = Order::Ask(Command::Busy(false));
    assert!(!rig.screen.take_orders().contains(&rested), "it is not known to be at rest before the next frame");
    rig.settle();
    assert!(rig.screen.take_orders().contains(&rested));
}

#[test]
fn a_similar_word_is_offered_once_and_changed_when_it_is_tapped() {
    let mut record = record();
    let segment = &mut record.segments[0];
    let (word, id) = (segment.text.split_whitespace().next().unwrap().to_owned(), segment.id);
    let offer =
        Offer { heard: word.clone(), text: "헥사곤".to_owned(), wrong: word.clone(), right: "헥사곤".to_owned() };
    segment.offers = vec![offer.clone(), offer.clone()];
    let mut rig = Rig::new(Window::Segment { record: RECORD, segment: id }, state(), SHAPE, 1.0);
    assert!(rig.names().iter().all(|name| name != "사전의 비슷한 단어"));
    rig.screen.apply(Event::Record(Box::new(record)), rig.now);
    rig.settle();
    rig.named("사전의 비슷한 단어");
    let rows = rig.names().iter().filter(|name| name.contains(&format!("현재 표기: {word}"))).count();
    assert_eq!(rows, 1);
    rig.tap_last("변경");
    assert_eq!(asked(&mut rig), [Command::TakeOffer { record: RECORD, offer }]);
}

#[test]
fn a_speaker_is_named_with_what_was_typed() {
    let mut rig = Rig::new(Window::SpeakerName { record: RECORD, speaker: 1 }, state(), SHAPE, 1.0);
    // 누구인지 먼저 보여 주고, 이름을 눌러야 키보드가 올라온다.
    assert!(!rig.screen.take_orders().iter().any(|order| matches!(order, Order::Edit(Some(_)))));
    rig.tap("이름");
    rig.settle();
    assert!(rig.screen.take_orders().iter().any(|order| matches!(order, Order::Edit(Some(_)))));
    rig.screen.typed("지수", rig.now);
    rig.screen.submitted(rig.now);
    let named = Command::NameSpeaker { record: RECORD, speaker: 1, name: "지수".to_owned() };
    assert!(rig.screen.take_orders().contains(&Order::Ask(named)));
    rig.settle();
    assert!(!rig.is_open());
}

#[test]
fn a_model_offers_what_can_be_done_with_its_file() {
    let model = catalog::DEFAULT;
    let mut state = state();
    let mut rig = Rig::new(Window::Model(model), state.clone(), SHAPE, 1.0);
    // 모델과 NPU용 encoder를 따로 받는다.
    let (own, npu) = (state.model(model).file, model.npus[0].transfer_bytes());
    let buttons = [(model.size_bytes, Command::Download(model)), (npu, Command::DownloadNpu(model))];
    for (bytes, command) in buttons {
        let key = rig.named(&super::model::download_label(own, bytes)).key;
        assert!(rig.screen.perform(key, Gesture::Click, rig.now));
        assert_eq!(rig.screen.take_orders(), [Order::Ask(command)]);
    }

    let transfer = Transfer { done_bytes: 10, total_bytes: 100, bytes_per_sec: 5, verifying: true, waiting: None };
    state.model_mut(model).file.transfer = Some(transfer);
    rig.screen.apply(Event::State(Box::new(state.clone())), rig.now);
    rig.frame();
    let cancel = rig.named("다운로드 취소");
    assert!(!cancel.clicks && !cancel.node.enabled);

    let file = &mut state.model_mut(model).file;
    (file.transfer, file.installed) = (None, true);
    rig.screen.apply(Event::State(Box::new(state)), rig.now);
    rig.settle();
    assert!(!rig.named("사용 중").clicks);
    rig.tap("삭제");
    rig.settle();
    assert_eq!(rig.screen.title(), format!("{} 모델을 삭제할까요?", model.label()));
}

#[test]
fn a_field_that_is_not_being_typed_in_shows_its_text() {
    let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
    let entry = Entry { word: "Hexagon".to_owned(), heard: vec!["헥사곤".to_owned()] };
    rig.screen.back(rig.now);
    rig.screen.apply(Event::Dictionary(vec![entry]), rig.now);
    rig.screen.go(Act::Show(Window::Word(Some("Hexagon".to_owned()))), rig.now);
    rig.settle();
    let drawn = |rig: &Rig, text: &str| {
        format!("{:?}", rig.stage.picture()).contains(&format!("{:?}", Letters::from(text).units()))
    };
    assert!(drawn(&rig, "Hexagon") && drawn(&rig, "헥사곤"));
    // 적는 칸의 글은 시스템의 입력란이 그린다. 다음 칸으로 가면 다시 그린다.
    let word = rig.screen.nodes().iter().find(|placed| placed.node.role == Role::Field).unwrap().key;
    assert!(rig.screen.perform(word, Gesture::Click, rig.now));
    rig.settle();
    assert!(!drawn(&rig, "Hexagon") && drawn(&rig, "헥사곤"));
    rig.screen.submitted(rig.now);
    rig.settle();
    assert!(drawn(&rig, "Hexagon") && !drawn(&rig, "헥사곤"));
}

#[test]
fn buttons_that_do_not_fit_beside_each_other_are_stacked() {
    for (scale, stacked) in [(1.0, false), (2.0, true)] {
        let rig = Rig::new(Window::ClearRecords, state(), SHAPE, scale);
        let (cancel, confirm) = (rig.named("취소").rect, rig.named("모든 기록 삭제").rect);
        assert_eq!(cancel.y + cancel.h <= confirm.y, stacked);
        // 버튼의 글("모든 기록 삭제")은 양옆의 여백까지 모두 들어간다.
        assert!(confirm.w >= (5.25 * 16.0 * scale) + 40.0, "{confirm:?}");
    }
}

/// 영어의 버튼은 글자를 키우면 위아래로 놓아도 한 줄에 들어가지 않는 것이 있다.
#[test]
fn a_stacked_button_of_two_lines_is_not_covered() {
    say::within(Locale::English, || {
        for scale in [1.0, 1.3, 2.0, 2.4] {
            let rig = Rig::new(Window::Ended, State { recording: true, ..state() }, SHAPE, scale);
            let keep = rig.named("Keep recording").rect;
            let stop = rig.screen.nodes().iter().rfind(|placed| placed.node.name == "Stop").unwrap().rect;
            let beside = keep.x + keep.w <= stop.x;
            assert!(beside || keep.y + keep.h <= stop.y + 0.5, "{scale}: {keep:?} {stop:?}");
        }
    });
}

#[test]
fn a_segment_written_backwards_is_placed_from_the_right() {
    let mut rig = Rig::new(Window::Segment { record: RECORD, segment: 3 }, state(), SHAPE, 1.0);
    let mut record = record();
    let segment = &mut record.segments[0];
    let said = segment.said.as_mut().unwrap();
    segment.text = "مرحبا بكم".to_owned();
    said.text = "آه مرحبا بكم".to_owned();
    said.edits = vec![Edit { start: 0, end: "آه ".len(), text: String::new(), kind: Kind::Filler }];
    for (word, text) in segment.words.iter_mut().zip(["مرحبا", "بكم"]) {
        word.text = text.to_owned();
    }
    segment.words.truncate(2);
    rig.screen.apply(Event::Record(Box::new(record)), rig.now);
    rig.settle();

    // 뺀 말만 흐리게 적고 줄을 긋는다.
    let tints = rig.stage.picture().into_iter().flat_map(|(_, marks)| marks).find_map(|mark| match mark {
        Mark::Block { tints, .. } => Some(tints),
        _ => None,
    });
    let tints: Vec<_> = tints.unwrap().into_iter().map(|tint| (tint.range, tint.strike)).collect();
    assert_eq!(tints, [(0..3, true), (3..12, false)]);
    let (said, first, second) = (rig.named("آه").rect, rig.named("مرحبا,").rect, rig.named("بكم,").rect);
    assert_eq!(first.x + first.w, said.x + said.w);
    assert!(second.x + second.w < first.x && second.y == first.y, "{first:?} {second:?}");

    let at = said.center();
    rig.touch(TouchKind::Down, at);
    rig.now += Time::from_millis(600);
    rig.frame();
    let orders = rig.screen.take_orders();
    let [Order::Select(Some(selection))] = &orders[..] else { panic!("{orders:?}") };
    assert_eq!((selection.from, selection.to), ((0, 0), (0, 2)));
    assert_eq!(selection.blocks[0].spots[0].rect.y, said.y + (said.h - 24.0) / 2.0);
}

#[test]
fn what_was_said_can_be_selected() {
    let window = Window::Segment { record: RECORD, segment: 3 };
    let mut rig = Rig::new(window, state(), SHAPE, 1.0);
    let said = rig.named("음 내일 만나요").rect;
    // "음 내일"에서 "내"의 가운데.
    let at = (said.x + 16.0 + 4.0 + 8.0, said.y + 10.0);
    rig.touch(TouchKind::Down, at);
    rig.now += Time::from_millis(600);
    rig.frame();
    let orders = rig.screen.take_orders();
    let [Order::Select(Some(selection))] = &orders[..] else { panic!("{orders:?}") };
    assert_eq!((selection.from, selection.to), ((0, 2), (0, 4)));
    // 자리는 화면에서 잰 것이고, 셋째 문단은 빈 줄의 아래에 있다.
    let place = |block: usize| (selection.blocks[block].spots[0].rect.x, selection.blocks[block].spots[0].rect.y);
    assert_eq!((selection.blocks.len(), place(0), place(2)), (3, (said.x, said.y), (said.x, said.y + 48.0)));
    // 패널이 가리지 않게 글의 위에 덮는다.
    assert_eq!(selection.veil, Some(crate::veil(Colors::LIGHT.raised, Colors::LIGHT.accent_soft)));
    // 손잡이는 패널의 밖으로 나가지 않는다.
    let (from, to) = selection.seen;
    assert!(HANDLE < from && from < said.y && to == SHAPE.height - SHAPE.insets[2], "{from} {to}");
    rig.touch(TouchKind::Up, at);
    assert!(rig.screen.copy_all());
    assert_eq!(rig.screen.take_orders(), [Order::Copy("음 내일 만나요\n\n음 그래요".to_owned())]);

    // 고르는 동안 패널의 높이가 바뀌면 고르기를 끝낸다.
    let mut record = record();
    record.segments[0].words.clear();
    rig.screen.apply(Event::Record(Box::new(record)), rig.now);
    rig.frame();
    assert_eq!(rig.screen.take_orders(), [Order::Select(None)]);
    assert!(rig.is_open());
}

/// 모바일 데이터에서 받으려는 언어 모델.
const LARGE: Fetch = Fetch { model: catalog::DEFAULT_WRITER, npu: false, bytes: 3_349_516_256 };

#[test]
fn receiving_over_mobile_data_is_asked_about() {
    let answers = [("Wi-Fi에서 다운로드", Some(true)), ("지금 다운로드", Some(false)), ("", None)];
    for (name, free_only) in answers {
        // 모델의 패널에서 받기를 누른 것이다.
        let mut rig = Rig::new(Window::Model(LARGE.model), state(), SHAPE, 1.0);
        rig.screen.apply(Event::CostsData(LARGE), rig.now);
        rig.settle();
        assert_eq!(rig.screen.title(), "모바일 데이터로 다운로드할까요?");
        if free_only.is_some() {
            rig.tap(name);
        } else {
            rig.screen.back(rig.now);
        }
        rig.settle();
        let expected = free_only.map(|free_only| Order::Ask(Command::DownloadOver { fetch: LARGE, free_only }));
        assert_eq!(rig.screen.take_orders(), Vec::from_iter(expected));
        assert_eq!(rig.screen.title(), LARGE.model.title(), "the panel is still open");
    }
}

#[test]
fn why_notifications_are_useful_is_shown_before_the_system_asks() {
    for why in [Notify::Received, Notify::Hidden] {
        let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
        rig.screen.back(rig.now);
        rig.settle();
        rig.screen.apply(Event::AsksToNotify(why), rig.now);
        rig.settle();
        assert!(rig.screen.nodes().iter().any(|placed| placed.node.name.contains(why.text())));
        assert!(!rig.screen.take_orders().contains(&Order::Ask(Command::AllowNotifications)));
        rig.tap("허용");
        rig.settle();
        assert!(!rig.is_open());
        assert!(rig.screen.take_orders().contains(&Order::Ask(Command::AllowNotifications)));
    }
}

#[test]
fn whether_to_end_is_asked_once_and_answered() {
    let asks = |asks_end| State { recording: true, asks_end, ..state() };
    let tell = |rig: &mut Rig, state: State| {
        rig.screen.apply(Event::State(Box::new(state)), rig.now);
        rig.settle();
    };
    let title = "녹음을 종료할까요?";
    let at = FakeCalendar.now();
    let question = Some(Question { stops_at: at });
    let local = FakeCalendar.local(at);
    let note = stops_note(local.hour, local.minute);
    // 뒤로 가거나 바깥을 눌러 닫아도 계속이다.
    let answers = [
        (Some("종료"), Command::Stop),
        (Some("계속 녹음"), Command::GoOn),
        (Some("닫기"), Command::GoOn),
        (None, Command::GoOn),
    ];
    for (button, command) in answers {
        let mut rig = Rig::new(Window::Keep, asks(None), SHAPE, 1.0);
        rig.screen.back(rig.now);
        tell(&mut rig, asks(question));
        assert_eq!(rig.screen.title(), title);
        assert!(rig.names().iter().any(|name| name.contains(&note)));
        match button {
            // 가운데에는 상자가 있다.
            Some("닫기") => {
                let rect = rig.named("닫기").rect;
                rig.press((rect.x + 4.0, rect.y + 4.0));
            }
            Some(button) => rig.tap(button),
            None => assert!(rig.screen.back(rig.now)),
        }
        rig.settle();
        assert_ne!(rig.screen.title(), title);
        assert_eq!(asked(&mut rig), [command], "{button:?}");
        // 답이 앱에 닿기 전에 상태가 한 번 더 와도 다시 묻지 않는다.
        tell(&mut rig, asks(question));
        assert_ne!(rig.screen.title(), title);
    }
    // 묻는 동안 전화가 오면 멈출 때가 밀린다.
    let mut rig = Rig::new(Window::Keep, asks(None), SHAPE, 1.0);
    rig.screen.back(rig.now);
    tell(&mut rig, asks(question));
    let later = FakeCalendar.local(at + 5 * 60_000);
    let put_off = stops_note(later.hour, later.minute);
    assert!(put_off != note && !rig.names().iter().any(|name| name.contains(&put_off)));
    tell(&mut rig, asks(Some(Question { stops_at: at + 5 * 60_000 })));
    assert!(rig.names().iter().any(|name| name.contains(&put_off)) && rig.screen.title() == title);
    // 알림에서 답하면 닫히고, 다른 창을 가로막지 않는다.
    let mut rig = Rig::new(Window::Keep, asks(None), SHAPE, 1.0);
    tell(&mut rig, asks(question));
    assert_ne!(rig.screen.title(), title);
    rig.screen.back(rig.now);
    tell(&mut rig, asks(None));
    tell(&mut rig, asks(question));
    assert_eq!(rig.screen.title(), title);
    tell(&mut rig, asks(None));
    assert_ne!(rig.screen.title(), title);
    assert!(asked(&mut rig).is_empty());
}

#[test]
fn what_came_after_the_end_can_be_cut_from_the_record() {
    let mut segments = record().segments;
    segments.iter_mut().for_each(|segment| segment.at_ms = Some(0));
    let last = segments.last().unwrap();
    let ended = last.started_at + last.audio_ms;
    let open = |ended: Option<u64>, tape_ms: u64| {
        let mut rig = recorded(Window::More(RECORD), state(), &[]);
        let record = Record { ended, tape_ms, segments: segments.clone(), ..record() };
        rig.screen.apply(Event::Record(Box::new(record)), rig.now);
        rig.settle();
        rig
    };
    let line = "이후 내용 삭제";
    let find = |rig: &Rig| rig.names().into_iter().find(|name| name.starts_with(line));
    assert_eq!(find(&open(None, 3_600_000)), None);
    // 조금이면 바로 자르고, 많으면 한 번 묻는다.
    for (tape_ms, long) in [(200_000, false), (2_600_000, true)] {
        let mut rig = open(Some(ended), tape_ms);
        assert!(rig.texts().iter().any(|text| text.ends_with("분을 삭제합니다")), "{:?}", rig.texts());
        rig.tap(line);
        rig.settle();
        if long {
            assert!(asked(&mut rig).is_empty() && rig.screen.title().ends_with("분을 삭제할까요?"));
            rig.tap("삭제");
            rig.settle();
        }
        assert_eq!(asked(&mut rig), [Command::TrimRecord(RECORD)]);
        rig.screen.apply(Event::Trimmed { record: RECORD, tape_left: false }, rig.now);
        rig.settle();
        assert!(rig.texts().contains(&"이후 내용을 삭제했습니다".to_owned()));
        rig.tap("실행취소");
        assert_eq!(asked(&mut rig), [Command::UndoTrim(RECORD)]);
    }
    // 알림이 사라진 뒤에도 되돌릴 수 있다.
    let mut rig = recorded(Window::More(RECORD), State { trimmed: Some(RECORD), ..state() }, &[]);
    rig.tap("삭제한 뒷부분 복구");
    assert_eq!(asked(&mut rig), [Command::UndoTrim(RECORD)]);
}

#[test]
fn a_shorter_time_asks_before_it_deletes_records() {
    let now = FakeCalendar.now();
    let old = Summary { spoken_at: now - 3 * 86_400_000, preview: "사흘 전".to_owned(), ..Summary::default() };
    let open = || {
        let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
        rig.screen.apply(Event::Records(vec![old.clone()]), rig.now);
        rig.settle();
        rig.screen.take_orders();
        rig
    };
    // 지워지는 기록이 없으면 묻지 않는다.
    let mut rig = open();
    rig.tap(Keep::Week.label());
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::Change(Change::Keep(Keep::Week)))));

    let mut rig = open();
    rig.tap(Keep::Day.label());
    rig.settle();
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Tick)]);
    assert_eq!(rig.screen.title(), "기록 1개를 삭제할까요?");
    rig.tap("취소");
    rig.settle();
    assert!(rig.screen.take_orders().is_empty() && !rig.is_open());

    let mut rig = open();
    rig.tap(Keep::Never.label());
    rig.settle();
    rig.tap("삭제");
    let change = Order::Ask(Command::Change(Change::Keep(Keep::Never)));
    assert_eq!(rig.screen.take_orders(), [Order::Feel(Haptic::Tick), Order::Feel(Haptic::Discard), change]);
    rig.settle();
    assert!(!rig.is_open());
}

/// 구간마다 한 사람이 말한 기록. 구간의 사이를 `apart`(ms)만큼 띄운다.
fn talk(speakers: &[i32], apart: u64) -> Record {
    let segment = |(i, &speaker): (usize, &i32)| Segment {
        id: i as i32,
        state: SegmentState::Done,
        text: format!("{}번째 말입니다.", i + 1),
        audio_ms: 2_000,
        started_at: i as u64 * (2_000 + apart),
        turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 2_000 }],
        ..Segment::default()
    };
    let segments = speakers.iter().enumerate().map(segment).collect();
    Record { id: RECORD, names: vec![(1, "민수".to_owned())], segments, ..Record::default() }
}

fn moving(record: Record, segment: i32, inside: bool) -> Rig {
    let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
    rig.screen.go(Act::Back, rig.now);
    rig.screen.apply(Event::Record(Box::new(record)), rig.now);
    rig.settle();
    rig.screen.go(Act::Show(Window::Speaker { record: RECORD, place: Spoken { segment, run: 0, inside } }), rig.now);
    rig.settle();
    rig.screen.take_orders();
    rig
}

impl Rig {
    /// 창의 줄마다 이름과 값.
    fn rows(&self) -> Vec<(&str, &str)> {
        let nodes = self.screen.nodes().iter().map(|placed| &placed.node);
        let rows = nodes.filter(|node| node.role == Role::Button && node.name != "닫기");
        rows.map(|node| (node.name.as_str(), node.value.as_deref().unwrap_or_default())).collect()
    }

    /// 앱에 시킨 화자 바꾸기.
    fn moved(&mut self) -> (Option<i32>, Option<i32>, Reach) {
        let asked = self.screen.take_orders().into_iter().find_map(|order| match order {
            Order::Ask(Command::MoveSpeaker { record: RECORD, from, to, reach }) => Some((from, to, reach)),
            _ => None,
        });
        asked.expect("a speaker is moved")
    }
}

/// 소리의 2초부터 5초 동안 말한 구간의 창.
fn hearing(at_ms: Option<u64>, tape_ms: u64, playing: Option<(u64, bool)>) -> Rig {
    let mut open = record();
    (open.tape_ms, open.segments[0].at_ms) = (tape_ms, at_ms);
    let since = |on: bool| on.then(|| FakeCalendar.now());
    let playing = playing.map(|(at_ms, on)| Playing { record: RECORD, at_ms, since: since(on), length_ms: tape_ms });
    let window = Window::Segment { record: RECORD, segment: 3 };
    let mut rig = Rig::new(window, State { playing, ..state() }, SHAPE, 1.0);
    rig.screen.apply(Event::Record(Box::new(open)), rig.now);
    rig.frame();
    rig.settle();
    rig.screen.take_orders();
    rig
}

#[test]
fn a_segment_is_heard_from_its_place() {
    let play = |rig: &mut Rig, name: &str| {
        rig.tap(name);
        let orders = rig.screen.take_orders();
        assert!(rig.is_open(), "the window stays open");
        orders
    };
    let from = Order::Ask(Command::Play(Play::From { record: RECORD, at_ms: 2_000 }));
    let mut rig = hearing(Some(2_000), 60_000, None);
    assert_eq!(rig.named("여기부터 재생").node.value.as_deref(), Some("0:02"));
    assert_eq!(play(&mut rig, "여기부터 재생"), std::slice::from_ref(&from));
    // 다른 말을 듣고 있거나 멈춰 두었어도 이 구간부터 듣는다.
    for playing in [(30_000, true), (3_000, false)] {
        assert_eq!(
            play(&mut hearing(Some(2_000), 60_000, Some(playing)), "여기부터 재생"),
            std::slice::from_ref(&from)
        );
    }
    let mut rig = hearing(Some(2_000), 60_000, Some((3_000, true)));
    assert_eq!(play(&mut rig, "일시정지"), [Order::Ask(Command::Play(Play::Pause))]);
}

#[test]
fn a_segment_that_is_not_in_the_sound_cannot_be_heard() {
    for (at_ms, tape_ms) in [(None, 60_000), (Some(2_000), 0), (Some(2_000), 2_000)] {
        let rig = hearing(at_ms, tape_ms, None);
        assert!(rig.rows().iter().all(|(name, _)| !name.contains("재생")), "{at_ms:?} {tape_ms}");
    }
}

#[test]
fn a_segment_of_a_file_is_named_by_its_place() {
    let mut rig = hearing(Some(754_000), 900_000, None);
    let mut open = record();
    (open.tape_ms, open.segments[0].at_ms, open.file) = (900_000, Some(754_000), Some(Origin::default()));
    rig.screen.apply(Event::Record(Box::new(open)), rig.now);
    rig.frame();
    rig.named("12:34");
}

#[test]
fn two_speakers_are_joined_with_two_taps_and_it_can_be_undone() {
    let mut rig = moving(talk(&[1, 2, 3, 2, 1, 3], 0), 2, false);
    assert_eq!(rig.rows(), [("민수", "34%"), ("화자 2", "33%"), ("새 화자", "")]);
    rig.tap("화자 2");
    rig.settle();
    // 화자 3이 처음 나온 곳이라, 여기부터 바꾸는 것은 모두 바꾸는 것과 같다.
    assert_eq!(rig.rows(), [("이 문단만", ""), ("화자 3의 모든 내용", "2문단")]);
    rig.tap("화자 3의 모든 내용");
    assert_eq!(rig.moved(), (Some(3), Some(2), Reach::All));
    rig.settle();
    assert!(!rig.is_open());
    rig.named("화자 2로 변경했습니다");
    rig.tap("실행취소");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::UndoMoveSpeaker(RECORD))));
}

#[test]
fn someone_who_took_over_the_phone_becomes_a_new_speaker() {
    let mut rig = moving(talk(&[1, 2, 1, 2, 1], 0), 2, false);
    rig.tap("새 화자");
    rig.settle();
    // 새 화자로 모두 바꾸면 번호만 달라지므로 고를 수 없다.
    assert_eq!(rig.rows(), [("이 문단만", ""), ("여기부터 끝까지", "2문단")]);
    rig.tap("여기부터 끝까지");
    assert_eq!(rig.moved(), (Some(1), None, Reach::Onward { segment: 2, run: 0 }));
}

#[test]
fn the_only_speaker_can_be_split_from_the_middle_of_a_paragraph() {
    // 쉬지 않고 이어 말해 구간 넷이 한 문단이고, 화자가 한 명이라 이름이 없다.
    let mut rig = moving(talk(&[4, 4, 4, 4], 0), 2, true);
    assert_eq!(rig.rows(), [("이 부분만", ""), ("여기부터 끝까지", "")]);
    rig.tap("여기부터 끝까지");
    assert_eq!(rig.moved(), (None, None, Reach::Onward { segment: 2, run: 0 }));
    let mut rig = moving(talk(&[4, 4, 4, 4], 0), 1, true);
    rig.tap("이 부분만");
    assert_eq!(rig.moved(), (None, None, Reach::Part { segment: 1, run: 0 }));
}

#[test]
fn a_single_paragraph_is_asked_too_since_more_may_be_said() {
    // 모두 바꾸면 앞으로 이어 말할 글도 바뀐다.
    let mut rig = moving(talk(&[1, 2, 3, 1], 0), 1, false);
    rig.tap("화자 3");
    rig.settle();
    assert_eq!(rig.rows(), [("이 문단만", ""), ("화자 2의 모든 내용", "")]);
    rig.tap("이 문단만");
    assert_eq!(rig.moved(), (Some(2), Some(3), Reach::Paragraph { segment: 1, run: 0 }));
    rig.settle();
    assert!(!rig.is_open());
    // 새 화자로는 이 문단만 바꿀 수 있으므로 묻지 않는다.
    let mut rig = moving(talk(&[1, 2, 3, 1], 0), 1, false);
    rig.tap("새 화자");
    assert_eq!(rig.moved(), (Some(2), None, Reach::Paragraph { segment: 1, run: 0 }));
}

#[test]
fn a_segment_tells_who_said_it_and_opens_the_change() {
    let mut rig = moving(talk(&[1, 2, 1], 0), 0, false);
    rig.screen.go(Act::Back, rig.now);
    rig.screen.go(Act::Show(Window::Segment { record: RECORD, segment: 1 }), rig.now);
    rig.settle();
    assert_eq!(rig.rows(), [("화자 2", "변경")]);
    rig.tap("화자 2");
    rig.settle();
    assert_eq!(rig.screen.title(), "누가 말했나요?");
    // 화자를 구하지 않은 기록에는 바꿀 것이 없다.
    let mut rig = Rig::new(Window::Segment { record: RECORD, segment: 3 }, state(), SHAPE, 1.0);
    rig.settle();
    assert!(rig.rows().iter().all(|(_, value)| *value != "변경"));
}

#[test]
fn a_name_that_is_taken_joins_the_two_or_only_names() {
    let open = || {
        let mut rig = moving(talk(&[1, 2, 3, 1], 0), 1, false);
        rig.screen.go(Act::Back, rig.now);
        rig.screen.go(Act::Show(Window::SpeakerName { record: RECORD, speaker: 3 }), rig.now);
        rig.settle();
        rig.tap("이름");
        rig.settle();
        rig.screen.typed("민수", rig.now);
        rig.settle();
        // 완료 버튼으로는 어느 쪽인지 알 수 없다.
        rig.screen.submitted(rig.now);
        rig.settle();
        assert!(rig.is_open());
        rig.screen.take_orders();
        rig
    };
    let mut rig = open();
    rig.tap("같은 사람으로 합치기");
    assert_eq!(rig.moved(), (Some(3), Some(1), Reach::All));
    let mut rig = open();
    rig.tap("이름만 변경");
    let named = Command::NameSpeaker { record: RECORD, speaker: 3, name: "민수".to_owned() };
    assert!(rig.screen.take_orders().contains(&Order::Ask(named)));
}

#[test]
fn eight_people_with_long_names_fit_in_every_step() {
    let wide = Shape { width: 780.0, height: 360.0, insets: [24.0, 24.0, 16.0, 24.0], ..SHAPE };
    let mut long = talk(&[1, 2, 3, 4, 5, 6, 7, 8, 1, 2, 3, 2], 0);
    long.names = (1..=8).map(|speaker| (speaker, format!("마케팅본부 신규사업팀 박 책임 {speaker}"))).collect();
    for (shape, scale) in [(SHAPE, 1.0), (SHAPE, 2.0), (wide, 1.0), (wide, 2.0)] {
        let mut rig = Rig::new(Window::Keep, state(), shape, scale);
        rig.screen.go(Act::Back, rig.now);
        rig.screen.apply(Event::Record(Box::new(long.clone())), rig.now);
        rig.settle();
        let place = Spoken { segment: 9, run: 0, inside: false };
        rig.screen.go(Act::Show(Window::Speaker { record: RECORD, place }), rig.now);
        rig.settle();
        let fits = |rig: &Rig| {
            for Placed { rect, node, .. } in rig.screen.nodes() {
                assert!(rect.x >= 0.0 && rect.x + rect.w <= shape.width, "{scale} {}: {rect:?}", node.name);
            }
        };
        fits(&rig);
        // 낮은 화면에서는 줄이 화면의 밖에 있을 수 있다.
        let key = rig.named("마케팅본부 신규사업팀 박 책임 1").key;
        assert!(rig.screen.perform(key, Gesture::Click, rig.now));
        rig.settle();
        assert_eq!(rig.rows().len(), 3, "{scale} {:?}", rig.rows());
        fits(&rig);
    }
}

/// 시킨 일. 진동과 입력란은 뺀다.
fn asked(rig: &mut Rig) -> Vec<Command> {
    let asked = |order| if let Order::Ask(command) = order { Some(command) } else { None };
    rig.screen.take_orders().into_iter().filter_map(asked).collect()
}

fn fix(range: std::ops::Range<usize>) -> Rig {
    let old = record().segments[0].text[range.clone()].to_owned();
    Rig::new(Window::Fix(Chosen { record: RECORD, segment: 3, range, old }), state(), SHAPE, 1.0)
}

#[test]
fn a_name_is_offered_to_the_dictionary_and_a_common_word_is_not() {
    let listed = |rig: &Rig| rig.named("사전에도 추가").node.on;
    // "내일"을 고친다.
    let mut rig = fix(0.."내일".len());
    assert!(!rig.named("수정").node.enabled || !rig.named("수정").clicks);
    for (typed, on) in [("모레", false), ("이펭날", true), ("", false), ("내일", false), ("이펭날", true)] {
        rig.screen.typed(typed, rig.now);
        rig.settle();
        assert_eq!(listed(&rig), Some(on), "{typed}");
    }
    let expected = |listed| Command::FixText {
        record: RECORD,
        segment: 3,
        start: 0,
        end: "내일".len(),
        old: "내일".to_owned(),
        text: "이펭날".to_owned(),
        listed,
    };
    // 직접 정하면 그대로 둔다.
    rig.tap("사전에도 추가");
    rig.settle();
    assert_eq!(listed(&rig), Some(false));
    rig.screen.submitted(rig.now);
    assert_eq!(asked(&mut rig), [expected(false)]);
    rig.settle();
    assert!(!rig.is_open());
}

#[test]
fn only_the_chosen_forms_are_fixed_and_it_can_be_undone() {
    let form = |form: &str, likely, count| alike::Form {
        form: form.to_owned(),
        likely,
        listable: form != "기한",
        count,
        before: "그 ".to_owned(),
        after: "를 봐요".to_owned(),
    };
    let forms = vec![form("기안소", true, 7), form("귀안서", true, 3), form("기한", false, 4)];
    let (wrong, right) = ("기한서".to_owned(), "기안서".to_owned());
    let offer = alike::Offer { record: RECORD, wrong, right, listed: true, listable: true, forms };
    // 글을 고치는 창이 닫힌 뒤에 온다.
    let mut rig = fix(0..3);
    rig.screen.back(rig.now);
    rig.settle();
    rig.screen.apply(Event::Alike(Box::new(offer)), rig.now);
    rig.settle();
    rig.named("10곳 수정");
    rig.tap("귀안서");
    rig.settle();
    rig.tap("기한,");
    rig.settle();
    asked(&mut rig);
    // 고르지 않은 모양과 흔한 낱말은 사전에 넣지 않고, 넣을 것도 뺄 수 있다.
    let listed = |rig: &Rig| {
        let nodes = rig.screen.nodes();
        let names = nodes.iter().map(|placed| placed.node.name.clone());
        names.filter(|name| ["기한서", "기안소", "귀안서", "기한"].contains(&name.as_str())).collect::<Vec<_>>()
    };
    assert_eq!(listed(&rig), ["기한서", "기안소"]);
    let switch = rig.screen.nodes().iter().find(|placed| placed.node.name == "기한서").unwrap().rect;
    let at = (switch.x + 20.0, switch.y + switch.h / 2.0);
    rig.touch(TouchKind::Down, at);
    rig.touch(TouchKind::Up, at);
    rig.settle();
    asked(&mut rig);
    rig.tap("11곳 수정");
    let forms = vec!["기안소".to_owned(), "기한".to_owned()];
    let (wrong, right) = ("기한서".to_owned(), "기안서".to_owned());
    assert_eq!(
        asked(&mut rig),
        [Command::FixAlike { record: RECORD, wrong, right, forms, listed: vec!["기안소".to_owned()] }]
    );
    rig.settle();
    assert!(!rig.is_open());
    // 제어부가 고친 뒤에 알린다. 그 전에는 앞에서 고친 것을 되돌리는 버튼도 보이지 않는다.
    assert_eq!(rig.screen.notice_text(), None);
    rig.screen.apply(Event::Fixed { more: 1 }, rig.now);
    rig.settle();
    rig.named("1곳을 더 수정했습니다");
    rig.screen.apply(Event::Fixed { more: 11 }, rig.now);
    rig.settle();
    rig.named("11곳을 더 수정했습니다");
    rig.tap("실행취소");
    assert_eq!(asked(&mut rig), [Command::UndoFix]);
}

#[test]
fn one_fix_can_be_undone_after_the_similar_ones_are_left() {
    let forms = vec![alike::Form {
        form: "기안소".to_owned(),
        likely: true,
        listable: true,
        count: 1,
        before: String::new(),
        after: String::new(),
    }];
    let (wrong, right) = ("기한서".to_owned(), "기안서".to_owned());
    let offer = alike::Offer { record: RECORD, wrong, right, listed: true, listable: true, forms };
    for left in ["유지", "뒤로 가기", ""] {
        let mut rig = fix(0..3);
        rig.screen.back(rig.now);
        rig.settle();
        if !left.is_empty() {
            rig.screen.apply(Event::Alike(Box::new(offer.clone())), rig.now);
        }
        rig.screen.apply(Event::Fixed { more: 0 }, rig.now);
        rig.settle();
        if !left.is_empty() {
            assert!(rig.is_open() && rig.screen.notice_text().is_none(), "{left}");
        }
        match left {
            "유지" => rig.tap(left),
            "" => {}
            _ => assert!(rig.screen.back(rig.now)),
        }
        rig.settle();
        assert_eq!(rig.screen.notice_text().as_deref(), Some("텍스트를 수정했습니다"), "{left}");
        asked(&mut rig);
        rig.tap("실행취소");
        assert_eq!(asked(&mut rig), [Command::UndoFix], "{left}");
    }
}

#[test]
fn the_buttons_stay_in_sight_when_the_list_is_long() {
    let offer = crate::sample::windows(RECORD).into_iter().find_map(|(.., window)| match window {
        Window::Alike(offer) => Some(offer),
        _ => None,
    });
    let mut rig = Rig::new(Window::Alike(offer.unwrap()), state(), SHAPE, 1.0);
    let button = rig.named("20곳 수정").rect;
    assert!(button.y + button.h <= SHAPE.height - SHAPE.insets[2]);
    let first = rig.named("기안소").rect.y;
    assert!(
        first > SHAPE.height * 0.25 && rig.screen.nodes().iter().any(|placed| placed.node.name.starts_with("기안,"))
    );
    rig.pull((180.0, 500.0), -200.0);
    rig.settle();
    assert_eq!(rig.named("20곳 수정").rect, button);
    assert!(rig.screen.nodes().iter().all(|placed| !placed.node.name.starts_with("기안소,") || placed.rect.y < first));
}

/// 되돌릴 것은 정리한 기록에만 있고, 음성 키보드의 기록은 다시 정리하지 않는다.
#[test]
fn more_lists_what_can_be_done_to_the_record() {
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    let lines = |rig: &Rig| {
        let nodes = rig.screen.nodes();
        let named = |key: &str| nodes.iter().any(|placed| placed.node.name.starts_with(key));
        ["다시 정리", "정리 전으로 되돌리기", "기록 삭제"].map(named)
    };
    assert_eq!(lines(&rig), [true, false, true]);
    assert!(rig.names().iter().any(|name| name == "다시 정리"), "{:?}", rig.names());

    let settings = Settings { clean: false, ..Settings::default() };
    rig.screen.apply(Event::State(Box::new(State { settings, ..state() })), rig.now);
    rig.settle();
    assert!(rig.names().iter().any(|name| name.contains("자동 정리가 꺼져 있습니다")));

    let mut tidied = record();
    let mut old = tidied.segments[0].clone();
    old.said = None;
    old.text = "음 다온테크요.".to_owned();
    old.words.clear();
    tidied.segments = vec![old];
    let changed = tidy::tidy(&tidied.segments, &[], Rules::ALL).changed;
    tidied.segments = changed.into_iter().map(|(_, segment)| segment).collect();
    rig.screen.apply(Event::Record(Box::new(tidied.clone())), rig.now);
    rig.settle();
    assert_eq!(lines(&rig), [true, true, true]);
    tidied.source = Source::Keyboard;
    rig.screen.apply(Event::Record(Box::new(tidied)), rig.now);
    rig.settle();
    assert_eq!(lines(&rig), [false, true, true]);
}

#[test]
fn tidying_tells_how_much_changed_and_can_be_undone() {
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    let line = |rig: &Rig| rig.names().into_iter().find(|name| name.starts_with("다시 정리")).unwrap();
    let name = line(&rig);
    rig.tap(&name);
    rig.settle();
    assert_eq!(asked(&mut rig), [Command::TidyRecord(RECORD)]);
    assert!(!rig.names().contains(&name), "the panel is closed");
    rig.screen.apply(Event::Tidied { record: RECORD, places: 42 }, rig.now);
    rig.settle();
    assert!(rig.texts().contains(&"42곳이 변경되었습니다".to_owned()));
    rig.tap("실행취소");
    assert_eq!(asked(&mut rig), [Command::UndoTidy(RECORD)]);
    rig.screen.apply(Event::Tidied { record: RECORD, places: 0 }, rig.now);
    rig.settle();
    assert!(rig.texts().contains(&"변경된 내용이 없습니다".to_owned()));
    assert!(!rig.names().contains(&"실행취소".to_owned()));
}

#[test]
fn deleting_from_more_leaves_the_record_and_can_be_undone() {
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    rig.tap("기록 삭제");
    rig.settle();
    assert_eq!(asked(&mut rig), [Command::DeleteRecord(RECORD)]);
    assert!(rig.texts().contains(&"기록을 삭제했습니다".to_owned()));
    rig.tap("실행취소");
    assert_eq!(asked(&mut rig), [Command::RestoreRecord]);
    // 받아쓴 글이 없는 기록은 되돌릴 수 없다.
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    rig.screen.apply(Event::Record(Box::new(Record { segments: Vec::new(), ..record() })), rig.now);
    rig.settle();
    rig.tap("기록 삭제");
    rig.settle();
    assert!(rig.texts().contains(&"기록을 삭제했습니다".to_owned()));
    assert!(!rig.names().contains(&"실행취소".to_owned()));
}

#[test]
fn a_record_with_only_its_sound_offers_what_can_be_done_with_the_sound() {
    let mut rig = recorded(Window::More(RECORD), state(), &[catalog::DEFAULT, catalog::DIARIZER]);
    let sound = Record { segments: Vec::new(), tape_ms: 3_600_000, ..record() };
    rig.screen.apply(Event::Record(Box::new(sound.clone())), rig.now);
    let listed = Summary { id: RECORD, preview: "텍스트 없는 녹음".to_owned(), ..Summary::default() };
    rig.screen.apply(Event::Records(vec![listed]), rig.now);
    rig.settle();
    let names = rig.names();
    let offers = |name: &str| names.iter().any(|known| known.starts_with(name));
    assert!(offers("녹음으로 다시 받아쓰기") && offers("녹음 공유") && offers("기록 삭제"), "{names:?}");
    for name in ["화자 다시 구분", "다시 정리", "용어 통일", "텍스트 공유"] {
        assert!(!offers(name), "{name}");
    }
    assert!(names.iter().any(|name| name.contains("이 기록에 추가합니다")), "{names:?}");
    rig.tap("기록 삭제");
    rig.settle();
    rig.tap("실행취소");
    assert_eq!(asked(&mut rig), [Command::DeleteRecord(RECORD), Command::RestoreRecord]);
}

/// 소리가 있는 기록을 열어 둔 창. `models`를 받아 두었다.
fn recorded(window: Window, state: State, models: &[catalog::Model]) -> Rig {
    let mut state = State { npu: Some("Hexagon HTP v79, SoC 69, QNN 2.53.0".to_owned()), ..state };
    models.iter().for_each(|&model| state.model_mut(model).file.installed = true);
    let mut rig = Rig::new(window, state, SHAPE, 1.0);
    rig.screen.apply(Event::Record(Box::new(Record { tape_ms: 3_600_000, ..record() })), rig.now);
    rig.settle();
    rig
}

#[test]
fn the_text_and_the_sound_of_a_record_are_sent_to_other_apps() {
    let sent = |rig: &mut Rig, name: &str| {
        rig.tap(name);
        let mut orders = rig.screen.take_orders().into_iter();
        orders
            .find_map(|order| if let Order::Ask(Command::Send(parcel)) = order { Some(parcel) } else { None })
            .unwrap()
    };
    // 녹음이 없으면 글만 보낸다.
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    rig.settle();
    assert!(!rig.names().iter().any(|name| name.starts_with("녹음 공유")));
    let Parcel::Text { name, text } = sent(&mut rig, "텍스트 공유") else { panic!("it is the text") };
    assert!(!name.contains([':', '/']) && text.contains("년 ") && text.contains("내일 만나요"), "{name}: {text}");
    assert!(text.lines().nth(1).is_some_and(str::is_empty), "{text}");

    let mut rig = recorded(Window::More(RECORD), state(), &[]);
    let Parcel::Sound { record, .. } = sent(&mut rig, "녹음 공유") else { panic!("it is the sound") };
    assert_eq!(record, RECORD);

    // 음성 파일을 받아쓴 기록은 파일의 이름으로 보낸다.
    let file = Origin { name: "주간 회의.12월.m4a".to_owned(), done_ms: 90_000, ..Origin::default() };
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    rig.screen.apply(Event::Record(Box::new(Record { file: Some(file), ..self::record() })), rig.now);
    rig.settle();
    let Parcel::Text { name, text } = sent(&mut rig, "텍스트 공유") else { panic!("it is the text") };
    assert!(name == "주간 회의.12월" && text.starts_with("주간 회의.12월.m4a, 1분 30초\n\n"), "{name}: {text}");
}

#[test]
fn a_recording_is_transcribed_again_only_after_asking() {
    const AGAIN: &str = "녹음으로 다시 받아쓰기";
    let has = |rig: &Rig| rig.names().iter().any(|name| name.starts_with(AGAIN));
    // 녹음이나 모델이 없으면 할 수 없다.
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    rig.settle();
    assert!(!has(&rig) && !has(&recorded(Window::More(RECORD), state(), &[])));

    let mut rig = recorded(Window::More(RECORD), state(), &[catalog::DEFAULT]);
    rig.tap(AGAIN);
    rig.settle();
    assert!(asked(&mut rig).is_empty());
    let name = rig.names().into_iter().find(|name| name.contains("길이의 녹음을 받아씁니다")).unwrap();
    assert!(name.contains(catalog::DEFAULT.name) && name.contains("1시간") && name.contains("약 "), "{name}");
    rig.tap("다시 받아쓰기");
    assert_eq!(asked(&mut rig), [Command::TranscribeAgain { record: RECORD, model: catalog::DEFAULT }]);
    rig.settle();
    assert!(!rig.is_open());

    // 받아쓰고 있는 파일이 있으면 묻지 않고 알린다.
    let busy = State { importing: Some(Importing::default()), ..state() };
    let mut rig = recorded(Window::More(RECORD), busy, &[catalog::DEFAULT]);
    rig.tap(AGAIN);
    rig.settle();
    assert!(asked(&mut rig).is_empty() && !rig.is_open());
    assert!(rig.texts().contains(&"다른 파일을 받아쓰는 중입니다".to_owned()));
}

#[test]
fn the_model_that_transcribes_again_is_chosen_with_its_time() {
    let models = catalog::ALL;
    let untimed = models.into_iter().find(|model| model.seconds_per_minute.is_none()).unwrap();
    let chosen = |rig: &Rig| {
        let on = rig.screen.nodes().iter().filter(|placed| placed.node.on == Some(true));
        on.map(|placed| placed.node.name.clone()).collect::<Vec<_>>()
    };
    let mut rig = recorded(Window::Again(RECORD), state(), &models);
    let first = chosen(&rig);
    assert!(first.len() == 1 && first[0].starts_with(catalog::DEFAULT.label()), "{first:?}");
    assert!(first[0].contains(", 약 "), "{first:?}");
    // 재지 않은 모델에는 시간을 적지 않는다.
    assert_eq!(rig.named(untimed.label()).node.name, untimed.label());
    rig.tap(untimed.label());
    rig.settle();
    assert_eq!(chosen(&rig), [untimed.label()]);
    rig.tap("다시 받아쓰기");
    assert_eq!(asked(&mut rig), [Command::TranscribeAgain { record: RECORD, model: untimed }]);

    // 지금 기록을 받아쓴 모델을 가린다.
    let mut rig = recorded(Window::Again(RECORD), state(), &models);
    let marked = |rig: &Rig| rig.names().into_iter().filter(|name| name.contains("현재 기록에")).collect::<Vec<_>>();
    assert!(marked(&rig).is_empty());
    let written = Record { tape_ms: 3_600_000, model: Some(untimed), ..record() };
    rig.screen.apply(Event::Record(Box::new(written)), rig.now);
    rig.settle();
    assert_eq!(marked(&rig), [format!("{}, 현재 기록에 사용한 모델", untimed.label())]);
}

/// 시간은 Galaxy S25에서 쟀다.
#[test]
fn another_chip_is_not_given_the_time_of_the_measured_one() {
    let about = |npu: Option<&str>, length| {
        let state = State { npu: npu.map(str::to_owned), ..state() };
        again::about(&state, catalog::DEFAULT, length)
    };
    let seconds = catalog::DEFAULT.seconds_per_minute.unwrap().cpu;
    let minutes = (seconds * 60.0 / 60.0).ceil();
    assert_eq!(about(Some("Hexagon HTP v79, SoC 69"), 3_600_000), Some(format!("{minutes}분")));
    assert_eq!(about(Some("Hexagon HTP v79, SoC 69"), 1_000), Some("1분".to_owned()));
    assert_eq!(about(Some("Hexagon HTP v81, SoC 690"), 3_600_000), None);
    assert_eq!(about(None, 3_600_000), None);
}

fn groups() -> Vec<Spellings> {
    let spelling = |&(form, count): &(&str, usize)| Spelling {
        form: form.to_owned(),
        count,
        words: vec![format!("{form}를")],
        before: "그건 ".to_owned(),
        after: "를 봐요".to_owned(),
    };
    let group = |forms: &[(&str, usize)]| Spellings {
        forms: forms.iter().map(spelling).collect(),
        count: forms.iter().map(|(_, count)| count).sum(),
    };
    vec![group(&[("가운누리", 5), ("가온누리", 3), ("가온우리", 2)]), group(&[("한지혜", 3), ("한지해", 2)])]
}

fn same() -> Rig {
    Rig::new(Window::Same { record: RECORD, groups: groups() }, state(), SHAPE, 1.0)
}

/// 바른 것을 고르면 나머지가 골라져 있고, 고치면 다음 묶음을 묻는다. 고친 것은 창의 위에서 되돌린다.
#[test]
fn one_group_is_asked_at_a_time() {
    let mut rig = same();
    assert_eq!(rig.screen.title(), "같은 단어인가요?");
    rig.named("1/2 올바른");
    rig.tap("가온누리");
    rig.settle();
    assert_eq!(rig.screen.title(), "비슷한 표기");
    let forms = |rig: &Rig| rig.names().into_iter().filter(|name| name.contains("곳, ")).collect::<Vec<_>>();
    assert_eq!(forms(&rig), ["가운누리, 5곳, 그건 가운누리를 봐요", "가온우리, 2곳, 그건 가온우리를 봐요"]);
    rig.tap("가온우리, ");
    rig.settle();
    rig.tap("5곳 수정");
    rig.settle();
    let mut spelling = groups()[0].forms[0].clone();
    let expected = |spellings, listed: &[&str]| Command::FixSpellings {
        record: RECORD,
        right: "가온누리".to_owned(),
        spellings,
        listed: listed.iter().map(|form| (*form).to_owned()).collect(),
    };
    assert_eq!(asked(&mut rig), [expected(vec![spelling.clone()], &["가운누리"])]);
    rig.screen.apply(Event::SpellingsFixed(5), rig.now);
    rig.settle();
    rig.named("2/2 올바른");
    // 화면 아래의 알림은 버튼을 가리므로 창이 열려 있는 동안에는 띄우지 않는다.
    assert_eq!(rig.screen.notice_text(), None);
    rig.tap("5곳을 수정했습니다, 실행취소");
    rig.settle();
    assert_eq!(asked(&mut rig), [Command::UndoFix]);
    rig.named("1/2 올바른");
    // 되돌린 뒤에 닫으면 고쳤다고 알리지 않는다.
    rig.screen.go(Act::Back, rig.now);
    rig.settle();
    assert_eq!(rig.screen.notice_text(), None);

    // 마지막 묶음까지 고치면 창이 닫힌 뒤에 알린다.
    let mut rig = same();
    for (right, fix, count) in [("가온누리", "7곳 수정", 7), ("한지혜", "2곳 수정", 2)] {
        rig.tap(right);
        rig.settle();
        rig.tap(fix);
        rig.settle();
        rig.screen.apply(Event::SpellingsFixed(count), rig.now);
        rig.settle();
    }
    assert!(!rig.is_open());
    assert_eq!(rig.screen.notice_text().as_deref(), Some("2곳을 수정했습니다"));

    // 사전에 넣지 않기로 한 모양은 고치기만 한다.
    let mut rig = same();
    rig.tap("가온누리");
    rig.settle();
    rig.tap("가온우리, ");
    rig.settle();
    let row = |rig: &Rig| rig.names().into_iter().rfind(|name| name == "가운누리").unwrap();
    let name = row(&rig);
    rig.tap_last(&name);
    rig.settle();
    rig.tap("5곳 수정");
    spelling.count = 5;
    assert_eq!(asked(&mut rig), [expected(vec![spelling], &[])]);
}

#[test]
fn the_right_word_can_be_written() {
    let mut rig = same();
    rig.tap("직접 입력");
    rig.settle();
    assert_eq!(rig.screen.title(), "올바른 표기");
    assert!(!rig.named("다음").node.enabled);
    rig.screen.typed(" 가온뜰 ", rig.now);
    rig.settle();
    rig.tap("다음");
    rig.settle();
    rig.named("\"가온뜰\"로 함께 변경합니다");
    rig.tap("10곳 수정");
    rig.settle();
    let commands = asked(&mut rig);
    let [Command::FixSpellings { right, spellings, .. }] = &commands[..] else { panic!("{commands:?}") };
    assert_eq!((right.as_str(), spellings.len()), ("가온뜰", 3));
}

/// "뒤로"는 한 걸음만 돌아간다.
#[test]
fn going_back_returns_to_the_step_before() {
    let mut rig = same();
    rig.tap("가온누리");
    rig.settle();
    rig.tap("뒤로");
    rig.settle();
    assert_eq!(rig.screen.title(), "같은 단어인가요?");
    rig.tap("직접 입력");
    rig.settle();
    rig.screen.typed("가온뜰", rig.now);
    rig.settle();
    rig.tap("다음");
    rig.settle();
    rig.tap("뒤로");
    rig.settle();
    assert_eq!(rig.screen.title(), "올바른 표기");
    assert!(asked(&mut rig).is_empty());
}

#[test]
fn different_words_are_kept_apart_and_the_last_one_closes_the_panel() {
    let mut rig = same();
    rig.tap("다른 단어");
    rig.settle();
    let forms = |at: usize| groups()[at].forms.iter().map(|spelling| spelling.form.clone()).collect::<Vec<_>>();
    assert_eq!(asked(&mut rig), [Command::KeepApart { record: RECORD, forms: forms(0) }]);
    rig.tap("서로 다른 단어로 저장했습니다, 실행취소");
    rig.settle();
    assert_eq!(asked(&mut rig), [Command::UndoKeepApart(RECORD)]);
    rig.named("1/2 올바른");
    rig.tap("다른 단어");
    rig.settle();
    rig.tap_last("다른 단어");
    rig.settle();
    assert!(!rig.is_open());
    asked(&mut rig);
    rig.tap("실행취소");
    assert_eq!(asked(&mut rig), [Command::UndoKeepApart(RECORD)]);
}

#[test]
fn nothing_written_in_several_ways_is_told() {
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    rig.tap("용어 통일");
    rig.settle();
    assert_eq!(asked(&mut rig), [Command::FindSpellings(RECORD)]);
    rig.screen.apply(Event::Spellings { record: RECORD, groups: Vec::new() }, rig.now);
    rig.settle();
    assert!(rig.texts().contains(&"통일할 용어가 없습니다".to_owned()));
    rig.screen.apply(Event::Spellings { record: RECORD, groups: groups() }, rig.now);
    rig.settle();
    assert_eq!(rig.screen.title(), "같은 단어인가요?");
}

#[test]
fn a_record_held_in_a_list_is_copied_or_sent_but_not_changed() {
    let mut rig = recorded(Window::Listed(RECORD), state(), &[catalog::DEFAULT]);
    let has = |rig: &Rig, name: &str| rig.names().iter().any(|own| own.starts_with(name));
    for name in ["텍스트 복사", "텍스트 공유", "녹음 공유", "기록 삭제"] {
        assert!(has(&rig, name), "{name}: {:?}", rig.names());
    }
    for name in ["다시 정리", "용어 통일", "녹음으로 다시 받아쓰기"] {
        assert!(!has(&rig, name), "{name}");
    }
    rig.tap("텍스트 복사");
    assert!(rig.screen.take_orders().iter().any(|order| matches!(order, Order::Copy(text) if !text.is_empty())));
}

/// 세 사람이 말한 기록에서 화자 2의 이름을 여는 창.
fn meeting(own: Option<i32>) -> Rig {
    let turn = |speaker| SpeakerTurn { speaker, start_ms: 0, end_ms: 5_000 };
    let said = |id: i32| Segment {
        id,
        state: SegmentState::Done,
        text: "글".to_owned(),
        audio_ms: 5_000,
        turns: vec![turn(id + 1)],
        ..Segment::default()
    };
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    let names = vec![(1, "민지".to_owned())];
    let record = Record { id: RECORD, own, names, segments: (0..3).map(said).collect(), ..Record::default() };
    rig.screen.apply(Event::Record(Box::new(record)), rig.now);
    rig.screen.back(rig.now);
    rig.settle();
    rig.screen.go(Act::Show(Window::SpeakerName { record: RECORD, speaker: 2 }), rig.now);
    rig.settle();
    rig.screen.take_orders();
    rig
}

#[test]
fn a_speaker_is_marked_as_the_user_and_unmarked() {
    let mut rig = meeting(None);
    assert_eq!(rig.named("나로 표시").node.on, Some(false));
    rig.tap("나로 표시");
    assert_eq!(asked(&mut rig), [Command::MarkOwn { record: RECORD, speaker: Some(2) }]);
    assert!(rig.is_open(), "the name can still be changed");
    let mut rig = meeting(Some(2));
    assert_eq!(rig.named("나로 표시").node.on, Some(true));
    rig.tap("나로 표시");
    assert_eq!(asked(&mut rig), [Command::MarkOwn { record: RECORD, speaker: None }]);
    // 다른 화자를 표시하면 그 화자로 옮긴다.
    let mut rig = meeting(Some(1));
    rig.tap("나로 표시");
    assert_eq!(asked(&mut rig), [Command::MarkOwn { record: RECORD, speaker: Some(2) }]);
}

#[test]
fn a_speaker_is_merged_into_another_and_it_can_be_undone() {
    let mut rig = meeting(None);
    rig.tap("다른 화자와 합치기");
    rig.settle();
    assert_eq!(rig.screen.title(), "화자 2, 누구와 합칠까요?");
    assert!(!rig.names().contains(&"화자 2".to_owned()));
    rig.named("화자 3");
    rig.tap("민지");
    rig.settle();
    let merge = Command::MoveSpeaker { record: RECORD, from: Some(2), to: Some(1), reach: Reach::All };
    assert_eq!(asked(&mut rig), [merge]);
    assert!(!rig.is_open() && rig.texts().contains(&"민지로 합쳤습니다".to_owned()));
    rig.tap("실행취소");
    assert_eq!(asked(&mut rig), [Command::UndoMoveSpeaker(RECORD)]);
}

/// 혼자 말한 기록은 말풍선으로 보이지 않는다.
#[test]
fn a_record_with_one_speaker_has_only_the_name() {
    let rig = Rig::new(Window::SpeakerName { record: RECORD, speaker: 1 }, state(), SHAPE, 1.0);
    assert!(!rig.names().iter().any(|name| name.starts_with("나로 표시") || name.starts_with("다른 화자와")));
}

/// 화면에 보이는 글의 자리와 투명도.
fn seen(rig: &Rig, text: &str) -> Option<(f32, f32)> {
    let has = |marks: &[Mark]| {
        marks.iter().any(|mark| {
            matches!(mark, Mark::Glyphs { text: letters, range, .. }
                if String::from_utf16_lossy(&letters.units()[range.clone()]).contains(text))
        })
    };
    rig.stage.placed().into_iter().find(|(_, marks)| has(marks)).map(|(pose, _)| (pose.y, pose.alpha))
}

/// 패널의 위쪽 끝.
fn panel_top(rig: &Rig) -> f32 {
    let wide = |mark: &Mark| matches!(mark, Mark::Fill { rect, radius, .. } if rect.w == SHAPE.width && *radius > 20.0);
    rig.stage.placed().into_iter().find(|(_, marks)| marks.iter().any(wide)).unwrap().0.y
}

/// 움직이는 동안 창의 바탕과 그 위의 글이 떨어지지 않는다.
#[test]
fn what_comes_late_or_changes_moves_with_the_panel() {
    // 창을 연 뒤에 기록이 온다.
    let mut rig = Rig::new(Window::More(RECORD), state(), SHAPE, 1.0);
    rig.screen.back(rig.now);
    rig.settle();
    rig.screen.go(Act::Show(Window::More(RECORD)), rig.now);
    for _ in 0..4 {
        rig.now += Time::from_millis(16);
        rig.frame();
    }
    rig.screen.apply(Event::Record(Box::new(Record { tape_ms: 9_000, ..record() })), rig.now);
    rig.frame();
    let apart = |rig: &Rig, text: &str| seen(rig, text).map(|(y, _)| y - panel_top(rig));
    let mut ends = Vec::new();
    for _ in 0..60 {
        ends.push(["이 기록", "녹음 공유"].map(|text| apart(&rig, text)));
        rig.now += Time::from_millis(16);
        rig.frame();
    }
    let last = *ends.last().unwrap();
    for (i, at) in ends.iter().enumerate() {
        for (at, last) in at.iter().zip(last) {
            if let (Some(at), Some(last)) = (at, last) {
                assert!((at - last).abs() <= 2.0, "{i}: {at} {last}");
            }
        }
    }

    // 창 안에서 내용이 바뀐다.
    let mut rig = meeting(None);
    rig.tap("다른 화자와 합치기");
    rig.frame();
    let mut frames = Vec::new();
    for _ in 0..60 {
        frames.push((apart(&rig, "화자 3"), apart(&rig, "저장"), ["저장", "화자 3"].map(|text| seen(&rig, text))));
        rig.now += Time::from_millis(16);
        rig.frame();
    }
    let (rests, saved) = (frames.last().unwrap().0.unwrap(), frames[0].1.unwrap());
    for (i, (new, old, faces)) in frames.iter().enumerate() {
        assert!(new.is_none_or(|new| (new - rests).abs() <= 2.0), "{i}: {new:?} {rests}");
        assert!(old.is_none_or(|old| (old - saved).abs() <= 2.0), "{i}: {old:?} {saved}");
        // 옛것이 다 사라지기 전에 새것이 나타나 빈 창이 보이지 않는다.
        let shown: f32 = faces.iter().flatten().map(|(_, alpha)| alpha).sum();
        assert!(shown > 0.15, "{i}: {faces:?}");
    }
    assert!(seen(&rig, "저장").is_none());
}

/// 입력란은 시스템이 그리므로, 칸이 움직이는 동안 옮긴 거리를 알려야 글이 먼저 튀지 않는다.
#[test]
fn the_typed_text_moves_with_the_panel() {
    let mut rig = meeting(None);
    rig.tap("이름");
    rig.settle();
    rig.screen.take_orders();
    // 화면 키보드가 올라온다.
    let raised = Shape { insets: [24.0, 0.0, 316.0, 0.0], typing: true, ..SHAPE };
    rig.screen.resize(raised, rig.now);
    let (mut rect, mut away) = (None, (0.0, 0.0));
    let mut shown = Vec::new();
    for _ in 0..80 {
        rig.frame();
        for order in rig.screen.take_orders() {
            match order {
                Order::Edit(Some(field)) => (rect, away) = (Some(field.rect.y), (0.0, 0.0)),
                Order::CarryField(x, y) => away = (x, y),
                _ => {}
            }
        }
        shown.push(rect.map(|y| y.round() + away.1 - panel_top(&rig)));
        rig.now += Time::from_millis(16);
    }
    assert_eq!(away, (0.0, 0.0), "it ends in its own place");
    let apart: Vec<f32> = shown.into_iter().flatten().collect();
    let last = *apart.last().unwrap();
    assert!(apart.len() > 70 && apart.iter().all(|at| (at - last).abs() <= 2.0), "{apart:?}");
}

/// 창 안에서 다음 물음으로 넘어가는 동안 제목만 남고 내용이 비는 장면이 없다.
#[test]
fn a_window_is_never_empty_while_it_asks_the_next_thing() {
    // 창의 바탕보다 앞에 있고 제목의 아래에 있는 글 가운데 가장 진한 것.
    let filled = |rig: &Rig| {
        let top = panel_top(rig);
        let words = |marks: &[Mark]| marks.iter().any(|mark| matches!(mark, Mark::Glyphs { .. }));
        let all = rig.stage.placed();
        let wide =
            |mark: &Mark| matches!(mark, Mark::Fill { rect, radius, .. } if rect.w == SHAPE.width && *radius > 20.0);
        let from = all.iter().position(|(_, marks)| marks.iter().any(wide)).unwrap();
        let inside =
            all[from..].iter().filter(|(pose, marks)| words(marks) && (top + 70.0..SHAPE.height).contains(&pose.y));
        inside.map(|(pose, _)| pose.alpha).fold(0.0, f32::max)
    };
    let watch = |rig: &mut Rig, what: &str| {
        for i in 0..60 {
            rig.frame();
            assert!(filled(rig) > 0.15, "{what} {i}: {}", filled(rig));
            rig.now += Time::from_millis(16);
        }
    };
    let mut rig = same();
    rig.tap("가온누리");
    watch(&mut rig, "forms");
    rig.tap("7곳 수정");
    watch(&mut rig, "next group");
    let place = Spoken { segment: 0, run: 0, inside: false };
    let mut rig = meeting(None);
    rig.screen.back(rig.now);
    rig.settle();
    rig.screen.go(Act::Show(Window::Speaker { record: RECORD, place }), rig.now);
    rig.settle();
    rig.tap("화자 2");
    watch(&mut rig, "reach");
}

/// 화자의 이름을 적는 창에서 목소리를 아는 사람을 골라 바로 붙인다.
#[test]
fn a_known_person_can_be_picked_instead_of_typed() {
    let mut rig = Rig::new(Window::SpeakerName { record: RECORD, speaker: 2 }, state(), SHAPE, 1.0);
    let known = |name: &str, talks| Known { name: name.to_owned(), talks, ms: 60_000 };
    // 민수는 이 기록의 다른 화자가 쓰고 있다.
    let people = vec![known("서연", 1), known("민수", 9), known("서준", 3), known("Mina", 2)];
    rig.screen.apply(Event::People(people), rig.now);
    rig.settle();
    let offered = |rig: &Rig| {
        let all = rig.names().into_iter().filter(|name| ["서연", "민수", "서준", "Mina"].contains(&name.as_str()));
        all.collect::<Vec<_>>()
    };
    assert_eq!(offered(&rig), ["서준", "Mina", "서연"]);
    rig.tap("이름");
    rig.settle();
    for (typed, left) in
        [("서", &["서준", "서연"][..]), ("서연", &[]), ("mi", &["Mina"]), ("지", &[]), ("", &["서준", "Mina", "서연"])]
    {
        rig.screen.typed(typed, rig.now);
        rig.settle();
        assert_eq!(offered(&rig), left, "{typed}");
    }
    rig.screen.take_orders();
    rig.tap("서연");
    rig.frame();
    let named = Command::NameSpeaker { record: RECORD, speaker: 2, name: "서연".to_owned() };
    assert!(rig.screen.take_orders().contains(&Order::Ask(named)));
}
