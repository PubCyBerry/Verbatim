use verbatim_core::{
    catalog::{self, LANGUAGES},
    check::DeviceCheck,
    dictionary::Entry,
    import::Origin,
    ipc::{Command, Event},
    moves::Reach,
    paint::{Colors, Letters},
    play::{Play, Playing},
    record::{Keep, Record, Summary},
    refine::{Edit, Kind},
    settings::{Change, Settings},
    speaker::{SpeakerTurn, Word},
    state::{Said, Segment, SegmentState, State, Transfer},
};

use super::*;
use crate::{
    Calendar,
    fake::{FakeCalendar, FakeStage},
    mark::Mark,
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
    let said = Said { text, words: words.clone(), edits, whole: true, kept: false };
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
    let candidates = ["ko", "en", "ja"].map(str::to_owned).to_vec();
    State { npu: Some("Hexagon HTP v79".to_owned()), candidates, ..State::new(Settings::default()) }
}

fn windows() -> Vec<Window> {
    vec![
        Window::Segment { record: RECORD, segment: 3 },
        Window::SpeakerName { record: RECORD, speaker: 1 },
        Window::Speaker { record: RECORD, place: Spoken { segment: 3, run: 0, inside: false } },
        Window::Word(None),
        Window::Word(Some("Hexagon".to_owned())),
        Window::Phrase(None),
        Window::Phrase(Some("집 주소".to_owned())),
        Window::Language,
        Window::Second,
        Window::Keep,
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
        Window::AllowImages,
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
fn the_automatic_language_tells_what_it_hears() {
    let auto = LANGUAGES[0].label;
    let rig = Rig::new(Window::Language, state(), SHAPE, 1.0);
    let row = rig.named(auto);
    assert_eq!(row.node.name, format!("{auto}, 한국어, English, 日本語"));
    let next = rig.named(LANGUAGES[2].label);
    assert!(!next.node.name.contains(','));
    // 설명은 다음 줄을 가리지 않는다.
    assert!(row.rect.y + row.rect.h <= rig.named(LANGUAGES[1].label).rect.y);
    let quiet = Rig::new(Window::Language, State { candidates: Vec::new(), ..state() }, SHAPE, 1.0);
    assert_eq!(quiet.named(auto).node.name, auto);
}

#[test]
fn a_long_panel_scrolls_and_is_pulled_down_only_from_the_top() {
    let mut rig = Rig::new(Window::Language, state(), Shape { height: 500.0, ..SHAPE }, 1.0);
    let (first, last) = (LANGUAGES[0].label, LANGUAGES[LANGUAGES.len() - 1].label);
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
    while rig.screen.scroll(false, rig.now) {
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
        while rig.screen.scroll(true, rig.now) {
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
    // 카메라가 왼쪽에 있는 가로 화면. 넓으면 패널이 거기까지 가지 않는다.
    for (width, expected) in [(1318.0, 0.0), (600.0, 30.0), (400.0, 50.0)] {
        let shape = Shape { width, insets: [24.0, 0.0, 16.0, 50.0], ..SHAPE };
        let rig = Rig::new(Window::Keep, state(), shape, 1.0);
        let title = rig
            .screen
            .nodes()
            .iter()
            .find(|placed| placed.node.role == Role::Heading)
            .expect("the name of the panel")
            .rect;
        let left = (width - WIDEST).max(0.0) / 2.0;
        assert_eq!(title.x, left + expected + MARGIN, "{width}");
    }
}

#[test]
fn a_panel_pulled_a_little_comes_back() {
    let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
    let title = rig.named("기록을 두는 기간").rect;
    rig.pull(title.center(), 50.0);
    rig.settle();
    assert_eq!(rig.named("기록을 두는 기간").rect, title);
    // 위로 당기면 조금만 따라온다.
    let (x, y) = title.center();
    rig.touch(TouchKind::Down, (x, y));
    for by in [20.0, 60.0, 200.0] {
        rig.now += Time::from_millis(16);
        rig.touch(TouchKind::Move, (x, y - by));
        rig.frame();
    }
    let lifted = title.y - rig.named("기록을 두는 기간").rect.y;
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
    rig.tap("지우기 1.20 GB");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::DeletePacked(model))));

    // 쓰고 있는 전사 모델에는 버튼이 없다.
    let file = &mut state.model_mut(catalog::DEFAULT).file;
    (file.installed, file.packed_bytes) = (true, 400_000_000);
    let rig = Rig::new(Window::Model(catalog::DEFAULT), state, SHAPE, 1.0);
    assert!(!rig.screen.nodes().iter().any(|placed| placed.node.name.starts_with("지우기 ")));
}

#[test]
fn deleting_asks_first_and_tells_the_real_sizes() {
    let model = catalog::WRITERS[1];
    let mut state = state();
    let file = &mut state.model_mut(model).file;
    (file.installed, file.packed_bytes) = (true, 1_200_000_000);
    assert_eq!(state.delete_note(model), "파일 2.25 GB를 기기에서 지웁니다. 다시 쓰려면 1.05 GB를 새로 받아야 합니다.");
    let model = catalog::DEFAULT;
    let npu = state.model_mut(model).npu.as_mut().unwrap();
    (npu.file.installed, npu.stored_bytes) = (true, 500_000_000);
    let mut rig = Rig::new(Window::Model(model), state, SHAPE, 1.0);
    rig.tap("지우기");
    rig.settle();
    let deletes = Order::Ask(Command::DeleteNpu(model));
    assert!(!rig.screen.take_orders().contains(&deletes));
    assert_eq!(rig.screen.title(), "NPU용 encoder를 지울까요?");
    rig.tap("지우기");
    assert!(rig.screen.take_orders().contains(&deletes));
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
        assert_eq!(names.iter().any(|name| name == "다시 검증"), checks_again, "{names:?}");
        assert!(names.iter().any(|name| name.contains("용량 500 MB")), "{names:?}");
        rig.tap("지우기");
        rig.settle();
        assert_eq!(rig.screen.title(), "NPU용 encoder를 지울까요?");
    }
}

#[test]
fn a_file_left_halfway_can_be_deleted() {
    let model = catalog::WRITERS[1];
    let mut state = state();
    state.model_mut(model).file.partial_bytes = 88_000_000;
    let mut rig = Rig::new(Window::Model(model), state, SHAPE, 1.0);
    assert!(rig.screen.nodes().iter().any(|placed| placed.node.name == "용량 88 MB / 1.05 GB"));
    rig.tap("지우기 88 MB");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::DeletePart(model))));
}

#[test]
fn a_writer_is_chosen_and_told_whether_to_think() {
    let model = catalog::WRITERS[1];
    let mut state = state();
    state.model_mut(model).file.installed = true;
    let mut rig = Rig::new(Window::Model(model), state, SHAPE, 1.0);
    rig.tap("답하기 전에 생각하기");
    let think = Order::Ask(Command::Change(Change::Thinks(model, false)));
    assert!(rig.screen.take_orders().contains(&think));
    rig.tap("사용하기");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::Change(Change::Writer(model)))));
}

#[test]
fn asking_first_closes_only_itself_and_then_does_it() {
    let model = catalog::DEFAULT;
    let mut rig = Rig::new(Window::Model(model), state(), SHAPE, 1.0);
    rig.screen.go(Act::Show(Window::DeleteModel(model)), rig.now);
    rig.settle();
    rig.tap("지우기");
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
    rig.tap("말한 그대로 쓰기");
    let command = Command::UseSaid { record: RECORD, segment: 3, said: true };
    assert_eq!(rig.screen.take_orders(), [Order::Ask(command)]);
    rig.settle();
    assert!(!rig.is_open());
}

#[test]
fn a_speaker_is_named_with_what_was_typed() {
    let mut rig = Rig::new(Window::SpeakerName { record: RECORD, speaker: 1 }, state(), SHAPE, 1.0);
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
    let (own, npu) = (state.model(model).file, model.npu.unwrap().transfer_bytes());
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
    let cancel = rig.named("받기 취소");
    assert!(!cancel.clicks && !cancel.node.enabled);

    let file = &mut state.model_mut(model).file;
    (file.transfer, file.installed) = (None, true);
    rig.screen.apply(Event::State(Box::new(state)), rig.now);
    rig.settle();
    assert!(!rig.named("사용 중").clicks);
    rig.tap("지우기");
    rig.settle();
    assert_eq!(rig.screen.title(), format!("{}을 지울까요?", model.title()));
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
        let (cancel, confirm) = (rig.named("취소").rect, rig.named("모두 지우기").rect);
        assert_eq!(cancel.y + cancel.h <= confirm.y, stacked);
        // 버튼의 글("모두 지우기")은 양옆의 여백까지 모두 들어간다.
        assert!(confirm.w >= (5.25 * 16.0 * scale) + 40.0, "{confirm:?}");
    }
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
    assert_eq!(selection.panel, Some(Colors::LIGHT.raised));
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

#[test]
fn seeing_the_photos_is_asked_for_once_and_only_when_nothing_is_open() {
    let asks = State { asks_for_images: true, ..state() };
    let mut rig = Rig::new(Window::Keep, state(), SHAPE, 1.0);
    rig.screen.apply(Event::State(Box::new(asks.clone())), rig.now);
    rig.settle();
    assert_eq!(rig.screen.take_orders(), []);
    rig.screen.back(rig.now);
    rig.settle();
    rig.screen.apply(Event::State(Box::new(asks.clone())), rig.now);
    // 까닭을 보여 준 것이 저장되기 전에 상태가 한 번 더 와도 창은 하나만 연다.
    rig.screen.apply(Event::State(Box::new(asks)), rig.now);
    rig.settle();
    assert_eq!(rig.screen.title(), "스크린샷을 클립보드에 넣을까요?");
    assert_eq!(rig.screen.take_orders(), [Order::Ask(Command::ExplainedImages)]);
    rig.tap("허용하기");
    rig.settle();
    assert!(!rig.is_open());
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::AllowImages)));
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
    assert_eq!(rig.screen.title(), "기록 1개를 지울까요?");
    rig.tap("취소");
    rig.settle();
    assert!(rig.screen.take_orders().is_empty() && !rig.is_open());

    let mut rig = open();
    rig.tap(Keep::Never.label());
    rig.settle();
    rig.tap("지우기");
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

#[test]
fn two_speakers_are_joined_with_two_taps_and_it_can_be_undone() {
    let mut rig = moving(talk(&[1, 2, 3, 2, 1, 3], 0), 2, false);
    assert_eq!(rig.rows(), [("민수", "34%"), ("화자 2", "33%"), ("새 화자", "")]);
    rig.tap("화자 2");
    rig.settle();
    // 화자 3이 처음 나온 곳이라, 여기부터 바꾸는 것은 모두 바꾸는 것과 같다.
    assert_eq!(rig.rows(), [("이 문단만", ""), ("화자 3의 글 모두", "2문단")]);
    rig.tap("화자 3의 글 모두");
    assert_eq!(rig.moved(), (Some(3), Some(2), Reach::All));
    rig.settle();
    assert!(!rig.is_open());
    rig.named("화자 2의 글로 바꿨습니다");
    rig.tap("되돌리기");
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
    assert_eq!(rig.rows(), [("이 문단만", ""), ("화자 2의 글 모두", "")]);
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
    assert_eq!(rig.rows(), [("화자 2", "바꾸기")]);
    rig.tap("화자 2");
    rig.settle();
    assert_eq!(rig.screen.title(), "누구의 말인가요?");
    // 화자를 구하지 않은 기록에는 바꿀 것이 없다.
    let mut rig = Rig::new(Window::Segment { record: RECORD, segment: 3 }, state(), SHAPE, 1.0);
    rig.settle();
    assert!(rig.rows().iter().all(|(_, value)| *value != "바꾸기"));
}

#[test]
fn a_name_that_is_taken_joins_the_two_or_only_names() {
    let open = || {
        let mut rig = moving(talk(&[1, 2, 3, 1], 0), 1, false);
        rig.screen.go(Act::Back, rig.now);
        rig.screen.go(Act::Show(Window::SpeakerName { record: RECORD, speaker: 3 }), rig.now);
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
    rig.tap("한 사람으로 합치기");
    assert_eq!(rig.moved(), (Some(3), Some(1), Reach::All));
    let mut rig = open();
    rig.tap("이름만 붙이기");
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
    assert_eq!(rig.named("여기부터 듣기").node.value.as_deref(), Some("0:02"));
    assert_eq!(play(&mut rig, "여기부터 듣기"), std::slice::from_ref(&from));
    // 다른 말을 듣고 있거나 멈춰 두었어도 이 구간부터 듣는다.
    for playing in [(30_000, true), (3_000, false)] {
        assert_eq!(
            play(&mut hearing(Some(2_000), 60_000, Some(playing)), "여기부터 듣기"),
            std::slice::from_ref(&from)
        );
    }
    let mut rig = hearing(Some(2_000), 60_000, Some((3_000, true)));
    assert_eq!(play(&mut rig, "잠시 멈추기"), [Order::Ask(Command::Play(Play::Pause))]);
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
fn a_segment_that_is_not_in_the_sound_cannot_be_heard() {
    for (at_ms, tape_ms) in [(None, 60_000), (Some(2_000), 0), (Some(2_000), 2_000)] {
        let rig = hearing(at_ms, tape_ms, None);
        assert!(rig.screen.nodes().iter().all(|placed| !placed.node.name.contains("듣기")), "{at_ms:?} {tape_ms}");
    }
}
