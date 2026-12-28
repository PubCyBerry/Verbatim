use verbatim_core::{
    record::Record,
    refine::{Rules, refine},
    settings::Settings,
    speaker::SpeakerTurn,
    state::{SegmentState, Session, State, Unheard},
};

use super::*;
use crate::{
    Gesture, Next, PageName, Screen, Shape, Touch, TouchKind, Widths,
    fake::{FakeCalendar, FakeStage},
    mark::Mark,
    page::MARGIN,
};

const SHAPE: Shape = Shape {
    width: 360.0,
    height: 800.0,
    density: 1.0,
    insets: [24.0, 0.0, 16.0, 0.0],
    typing: false,
    dark: false,
    reduced: false,
};

/// 글이 시작하는 화면에서의 자리. 위에서부터 상태 표시줄, 머리, 빈 곳이다.
const TOP: f32 = 24.0 + 60.0 + ABOVE;

fn ms(ms: u64) -> Time {
    Time::from_millis(ms)
}

fn segment(id: i32, text: &str) -> Segment {
    let started_at = id as u64 * 3_000;
    Segment {
        id,
        state: SegmentState::Done,
        text: text.to_owned(),
        started_at,
        audio_ms: 2_500,
        wall_ms: 250,
        ..Segment::default()
    }
}

fn listening(id: i32, text: &str) -> Segment {
    Segment { state: SegmentState::Listening, ..segment(id, text) }
}

fn refined(id: i32, said: &str) -> Segment {
    let mut segment = segment(id, said);
    segment.set_refined(refine(said, &[], Some("ko"), Rules::ALL));
    segment
}

struct Rig {
    screen: Screen,
    stage: FakeStage,
    now: u64,
}

impl Rig {
    /// 받아쓰는 화면. `recording`이면 듣는 중이다.
    fn dictating(segments: Vec<Segment>, recording: bool) -> Self {
        let mut rig = Self { screen: Screen::new(Box::new(FakeCalendar), SHAPE), stage: FakeStage::new(), now: 0 };
        rig.record(recording);
        rig.send(Event::Segments(segments));
        rig.screen.go(Act::Open(PageName::Dictation), ms(0));
        rig.settle();
        rig
    }

    fn record(&mut self, recording: bool) {
        let session = Session { record: 1_798_016_400_000, ..Session::default() };
        let state =
            State { recording, session: Some(session), ..State::new(Settings { tape: false, ..Settings::default() }) };
        self.send(Event::State(Box::new(state)));
    }

    fn send(&mut self, event: Event) {
        self.screen.apply(event, ms(self.now));
    }

    fn frame(&mut self) -> Next {
        self.screen.frame(ms(self.now), &mut self.stage)
    }

    fn settle(&mut self) {
        for _ in 0..3_000 {
            match self.frame() {
                Next::Vsync => self.now += 8,
                // 듣는 동안 막대에 적는 시간은 1초마다 바뀐다.
                Next::At(at) if at > ms(self.now + 500) => return,
                Next::At(at) => self.now = (at.as_millis() as u64).max(self.now + 1),
                Next::Rest => return,
            }
        }
        panic!("it never rests");
    }

    /// 화면에 보이는 글과 자리. 투명한 것은 뺀다.
    fn texts(&self) -> Vec<(String, f32, f32)> {
        fn collect(marks: &[Mark], at: (f32, f32), all: &mut Vec<(String, f32, f32)>) {
            for mark in marks {
                match mark {
                    Mark::Glyphs { text, range, left, baseline, color, .. } if color.0 >> 24 > 0 => {
                        all.push((
                            String::from_utf16_lossy(&text.units()[range.clone()]),
                            at.0 + left,
                            at.1 + baseline,
                        ));
                    }
                    Mark::Posed { marks, .. } => collect(marks, at, all),
                    _ => {}
                }
            }
        }
        let mut all = Vec::new();
        for (pose, marks) in self.stage.placed().into_iter().filter(|(pose, _)| pose.alpha > 0.0) {
            collect(&marks, (pose.x, pose.y), &mut all);
        }
        all
    }

    /// `word`가 든 글의 왼쪽과 줄의 위.
    fn find(&self, word: &str) -> Option<(f32, f32)> {
        let baseline = 23.0;
        self.texts().into_iter().rev().find(|(text, ..)| text.contains(word)).map(|(_, x, y)| (x, y - baseline))
    }

    fn touch(&mut self, kind: TouchKind, x: f32, y: f32) {
        self.screen.touch(Touch { kind, pointer: 0, x, y, at: ms(self.now) });
    }

    fn tap(&mut self, x: f32, y: f32) {
        self.touch(TouchKind::Down, x, y);
        self.now += 20;
        self.touch(TouchKind::Up, x, y);
    }

    fn names(&self) -> Vec<String> {
        self.screen.nodes().iter().map(|placed| placed.node.name.clone()).collect()
    }
}

#[test]
fn text_is_laid_under_the_head() {
    let rig = Rig::dictating(vec![segment(1, "내일 봐요."), segment(2, "네, 좋아요.")], false);
    assert_eq!(rig.find("내일 봐요."), Some((MARGIN, TOP)));
    assert!(rig.find("오늘 9:00").is_some(), "{:?}", rig.texts());
    assert_eq!(
        rig.names(),
        ["내일 봐요.", "네, 좋아요.", "뒤로", "기록 지우기", "모두 복사", "오늘 9:00, 5초, RTFx 10", "이어서 말하기"]
    );
}

#[test]
fn a_tap_on_a_segment_opens_it() {
    let mut rig = Rig::dictating(vec![segment(1, "내일 봐요."), segment(2, "네, 좋아요.")], false);
    rig.tap(MARGIN + 200.0, TOP + 100.0);
    assert!(rig.names().len() > 2, "a tap beside the text does nothing");
    rig.tap(MARGIN + 150.0, TOP + 10.0);
    rig.settle();
    // 창이 열리면 뒤에 있는 것은 읽지 않는다.
    let facts = ["닫기", "0:00", "음성 2.5초", "전사 0.25초", "RTFx 10"];
    assert_eq!(rig.names(), facts);
    assert!(rig.screen.back(ms(rig.now)));
    rig.settle();
    assert_eq!(rig.names()[0], "내일 봐요.");
}

#[test]
fn words_move_and_only_their_paragraph_is_drawn() {
    let far = Segment { started_at: 60_000, ..segment(9, "다른 문단이에요.") };
    let mut rig = Rig::dictating(vec![segment(1, "음, 내일 봐요."), far.clone()], true);
    rig.send(Event::Level(Level::default()));
    rig.settle();
    let below = rig.find("다른 문단").unwrap();
    rig.send(Event::Segment(Box::new(refined(1, "음, 내일 봐요."))));
    rig.frame();
    let drawn = rig.stage.drawn;
    rig.now += 100;
    rig.frame();
    // 줄을 긋는 문단만 다시 그린다.
    assert_eq!(rig.stage.drawn - drawn, 1);
    assert!(rig.find("음,").is_some());
    rig.settle();
    assert_eq!((rig.find("음,"), rig.find("내일 봐요.")), (None, Some((MARGIN, TOP))));
    assert_eq!(rig.find("다른 문단"), Some(below));
}

#[test]
fn a_paragraph_that_is_pushed_down_is_not_drawn_again() {
    let far = Segment { started_at: 60_000, ..segment(9, "다른 문단이에요.") };
    let mut rig = Rig::dictating(vec![segment(1, "내일 봐요."), far], false);
    let below = rig.find("다른 문단").unwrap();
    rig.send(Event::Segment(Box::new(segment(1, "내일 봐요. 그리고 다음 주 회의는 목요일 세 시에 해요."))));
    rig.frame();
    assert_eq!(rig.find("다른 문단"), Some(below));
    let drawn = rig.stage.drawn;
    rig.now += 60;
    rig.frame();
    assert!((below.1 + 1.0..below.1 + 31.0).contains(&rig.find("다른 문단").unwrap().1));
    assert_eq!(rig.stage.drawn - drawn, 1);
    rig.settle();
    assert_eq!(rig.find("다른 문단").unwrap().1, below.1 + 32.0);
}

#[test]
fn listening_follows_the_end_and_shows_the_dot() {
    let mut rig = Rig::dictating(Vec::new(), true);
    assert_eq!(rig.find("듣고 있습니다"), Some((MARGIN, TOP)));
    let session = Session { record: 1_798_016_400_000, ..Session::default() };
    let heard = State {
        recording: true,
        session: Some(session),
        ..State::new(Settings { tape: false, ..Settings::default() })
    };
    rig.send(Event::State(Box::new(State { unheard: Some(Unheard::Opening), ..heard.clone() })));
    rig.settle();
    assert_eq!(rig.find("듣고 있습니다"), None);
    assert!(rig.screen.nodes().iter().all(|placed| !placed.node.name.is_empty()), "nothing without a name is read");
    rig.send(Event::State(Box::new(State { unheard: Some(Unheard::Taken), ..heard.clone() })));
    rig.settle();
    assert_eq!(rig.find("듣고 있습니다"), None);
    assert_eq!(rig.find("다른 앱이 마이크 쓰는 중"), Some((MARGIN, TOP)));
    rig.send(Event::State(Box::new(heard)));
    rig.settle();
    let mut all = Vec::new();
    for i in 1..=40 {
        let started_at = i as u64 * 10_000;
        all.push(Segment { started_at, ..segment(i, &format!("{i}번 문단이에요.")) });
        rig.send(Event::Segment(Box::new(all.last().unwrap().clone())));
        rig.now += 100;
        rig.frame();
    }
    rig.settle();
    assert_eq!(rig.find("듣고 있습니다"), None);
    // 마지막 문단의 아래에 빈 곳(32)과 막대의 자리(120)를 둔다.
    let last = rig.find("40번 문단").unwrap().1;
    assert_eq!(last + 32.0, 800.0 - 120.0 - BELOW);
    // 위로 올려 지난 글을 읽는 동안에는 새 글이 와도 움직이지 않는다.
    rig.touch(TouchKind::Down, 100.0, 300.0);
    for y in [340.0, 400.0, 460.0] {
        rig.now += 100;
        rig.touch(TouchKind::Move, 100.0, y);
    }
    rig.now += 200;
    rig.touch(TouchKind::Up, 100.0, 460.0);
    rig.settle();
    let before = rig.find("35번 문단").unwrap();
    rig.send(Event::Segment(Box::new(listening(41, "그리고"))));
    for _ in 0..60 {
        rig.now += 10;
        rig.frame();
        assert_eq!(rig.find("35번 문단"), Some(before));
    }
}

#[test]
fn the_dot_appears_anew_on_another_line() {
    let mut rig = Rig::dictating(vec![listening(1, "내일은")], true);
    let accent = Colors::LIGHT.accent.0 & 0xff_ffff;
    let dot = |rig: &Rig| {
        let mut dots = rig.stage.placed().into_iter().filter_map(|(pose, marks)| match marks.last() {
            Some(Mark::Fill { color, .. }) if color.0 & 0xff_ffff == accent => Some((pose.x, pose.y, color.0 >> 24)),
            _ => None,
        });
        dots.next_back().unwrap()
    };
    let (x, y, _) = dot(&rig);
    assert_eq!((x, y), (MARGIN + 60.0 + 11.0, TOP + 11.0));
    rig.send(Event::Segment(Box::new(listening(1, "내일은 다음 주 회의에서 쓸 자료를 만들게요"))));
    rig.frame();
    assert_eq!(dot(&rig).2, 0);
    rig.now += 90;
    rig.frame();
    assert!((1..255).contains(&dot(&rig).2));
    rig.settle();
    assert_eq!((dot(&rig).1, dot(&rig).2), (y + 32.0, 255));
}

#[test]
fn the_dot_is_drawn_three_times_for_each_level() {
    let mut rig = Rig::dictating(vec![listening(1, "내일")], true);
    let drawn = rig.stage.drawn;
    rig.send(Event::Level(Level { db: -20.0, voice: true }));
    rig.settle();
    // 글의 끝에 있는 점과 막대의 파형.
    assert_eq!(rig.stage.drawn - drawn, 2 * 3);
}

#[test]
fn the_dot_never_blinks_when_the_words_go_to_a_new_line() {
    let mut rig = Rig::dictating(vec![listening(1, "가나다라 마바사아 자차카타")], true);
    // 화면에 보이는 듣는 점의 자리와 불투명도.
    let dots = |rig: &Rig| {
        let accent = verbatim_core::paint::Colors::LIGHT.accent;
        let mut found = Vec::new();
        for (pose, marks) in rig.stage.placed() {
            let core = marks.iter().rev().find_map(|mark| match mark {
                Mark::Fill { color, .. } if color.0 << 8 == accent.0 << 8 => Some((color.0 >> 24) as f32 / 255.0),
                _ => None,
            });
            found.extend(core.map(|alpha| (pose.x, pose.y, alpha * pose.alpha)));
        }
        found
    };
    let (x, y, alpha) = dots(&rig)[0];
    assert_eq!((dots(&rig).len(), alpha), (1, 1.0));
    assert!(x < SHAPE.width);
    rig.send(Event::Segment(Box::new(listening(1, "가나다라 마바사아 자차카타 파하가나다"))));
    let mut last = 1.0;
    for _ in 0..60 {
        rig.now += 8;
        rig.frame();
        let shown: f32 = dots(&rig).iter().map(|(.., alpha)| alpha).sum();
        assert!(shown > 0.3 && (shown - last).abs() < 0.25, "{last} -> {shown}: {:?}", dots(&rig));
        last = shown;
    }
    rig.settle();
    assert_eq!(dots(&rig).len(), 1);
    assert!(dots(&rig)[0].1 > y, "it has gone to the new line");
}

#[test]
fn what_was_said_can_be_seen() {
    let mut rig = Rig::dictating(vec![refined(1, "음, 내일 제가 제가 갈게요.")], false);
    assert_eq!((rig.find("음,"), rig.find("말한 그대로 보기").is_some()), (None, true));
    let button = rig.screen.nodes().iter().find(|placed| placed.node.name.contains("다듬음 2")).unwrap().clone();
    assert!(rig.screen.perform(button.key, Gesture::Click, ms(rig.now)));
    rig.settle();
    assert!(rig.find("음,").is_some() && rig.find("다듬은 글 보기").is_some());
    // 보이는 글을 복사하고, 무엇을 복사했는지 알린다.
    rig.screen.take_orders();
    let copy = rig.screen.nodes().iter().find(|placed| placed.node.name == "모두 복사").unwrap().key;
    assert!(rig.screen.perform(copy, Gesture::Click, ms(rig.now)));
    let said = Order::Copy("음, 내일 제가 제가 갈게요.".to_owned());
    assert_eq!(rig.screen.take_orders()[0], said);
    assert_eq!(rig.screen.notice_text().as_deref(), Some("말한 그대로 복사했습니다"));
    assert!(rig.screen.copy_all());
    assert_eq!(rig.screen.take_orders(), [said]);
    // 받아쓰기를 다시 시작하면 다듬은 글로 돌아간다.
    rig.record(true);
    rig.settle();
    assert_eq!(rig.find("음,"), None);
}

#[test]
fn nothing_heard_goes_back() {
    let mut rig = Rig::dictating(vec![listening(1, "")], true);
    rig.send(Event::Segments(vec![segment(1, " ")]));
    rig.record(false);
    rig.settle();
    assert_eq!(rig.screen.page_name(), PageName::Home);
}

#[test]
fn speakers_get_a_list_and_the_text_makes_room_for_it() {
    let turn = |speaker| vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 60_000 }];
    let minute = |id: i32, speaker| Segment {
        started_at: id as u64 * 61_000,
        audio_ms: 60_000,
        wall_ms: 6_000,
        turns: turn(speaker),
        ..segment(id, &format!("{id}번 말이에요."))
    };
    let mut rig = Rig::dictating(vec![minute(1, 1), Segment { turns: Vec::new(), ..minute(2, 2) }], false);
    assert_eq!(rig.find("1번 말이에요."), Some((MARGIN, TOP)));
    rig.send(Event::Segment(Box::new(minute(2, 2))));
    rig.frame();
    // 글은 있던 자리에서 출발한다.
    assert_eq!(rig.find("1번 말이에요.").unwrap().1, TOP);
    rig.settle();
    assert_eq!(rig.find("1번 말이에요."), Some((MARGIN, TOP + PEOPLE + NAME)));
    assert!(rig.find("50%").is_some());
    let names = rig.names();
    assert_eq!(names.iter().filter(|name| *name == "화자 2").count(), 2, "{names:?}");
}

#[test]
fn a_long_press_selects_the_word_and_holds_the_text() {
    let mut rig = Rig::dictating(vec![segment(1, "내일 봐요. 네, 좋아요.")], false);
    rig.screen.take_orders();
    rig.touch(TouchKind::Down, MARGIN + 60.0, TOP + 10.0);
    rig.now += 450;
    rig.frame();
    let orders = rig.screen.take_orders();
    let [Order::Select(Some(selection))] = &orders[..] else { panic!("{orders:?}") };
    assert_eq!((selection.from, selection.to, selection.panel), ((0, 3), (0, 6), None));
    assert_eq!((selection.blocks[0].spots[0].rect.x, selection.blocks[0].spots[0].rect.y), (MARGIN, TOP));
    // 손잡이는 위의 버튼과 아래의 막대에 겹치지 않는다.
    let (from, to) = selection.seen;
    assert!(SHAPE.insets[0] < from && from <= TOP && TOP < to && to < SHAPE.height - SHAPE.insets[2]);
    rig.touch(TouchKind::Up, MARGIN + 60.0, TOP + 10.0);
    // 고르는 동안 온 글은 고르기가 끝나면 보여 준다.
    rig.send(Event::Segment(Box::new(segment(1, "내일 만나요."))));
    rig.settle();
    assert!(rig.find("봐요.").is_some());
    // 짧게 누르면 고르기만 끝나고 그동안 온 글이 보인다.
    rig.tap(MARGIN + 60.0, TOP + 10.0);
    assert_eq!(rig.screen.take_orders(), [Order::Select(None)]);
    rig.settle();
    assert!(rig.find("만나요.").is_some() && rig.names().len() > 2);
    assert!(rig.screen.copy_all());
    assert_eq!(rig.screen.take_orders(), [Order::Copy("내일 만나요.".to_owned())]);
}

/// 고르는 동안에만 밀리고, 겹친 글은 화면의 글과 똑같이 옮겨진다. 그사이 새 글이 와도 어긋나지 않는다. 화자의 이름이 끼어 있거나
/// 움직임을 줄였어도 같다.
#[test]
fn the_text_runs_under_a_handle_pulled_to_the_end() {
    for (speakers, reduced) in [(1, false), (3, false), (1, true), (3, true)] {
        let line = |id: i32| Segment {
            started_at: id as u64 * 61_000,
            audio_ms: 60_000,
            turns: vec![SpeakerTurn { speaker: id % speakers, start_ms: 0, end_ms: 60_000 }],
            ..segment(id, &format!("{id}번째 말이에요. 뒤에 다른 말이 이어집니다."))
        };
        let mut rig = Rig::dictating((1..60).map(line).collect(), true);
        rig.screen.resize(Shape { reduced, ..SHAPE }, ms(rig.now));
        rig.settle();
        let place = |rig: &Rig| rig.find("30번째").expect("it is on the page").1;
        for _ in 0..20 {
            if rig.find("30번째").is_some_and(|(_, y)| y > 100.0) {
                break;
            }
            rig.screen.scroll(false, ms(rig.now));
            rig.settle();
        }
        rig.screen.drift(500.0, ms(rig.now));
        let still = place(&rig);
        rig.settle();
        assert_eq!(place(&rig), still);
        let at = (MARGIN + 60.0, still + 10.0);
        rig.touch(TouchKind::Down, at.0, at.1);
        rig.now += 450;
        rig.frame();
        rig.touch(TouchKind::Up, at.0, at.1);
        let orders = rig.screen.take_orders();
        let [Order::Select(Some(selection))] = &orders[..] else { panic!("{orders:?}") };
        // 겹친 글의 자리도 이름만큼 내려가 있다.
        let spot = |block: &TextBlock| {
            let text = String::from_utf16_lossy(block.letters.units());
            let at = text[..text.find("30번째")?].encode_utf16().count();
            block.spots.iter().find(|spot| spot.range.contains(&at)).map(|spot| spot.rect.y)
        };
        let laid = selection.blocks.iter().find_map(spot).expect("it can be selected");
        let start = place(&rig);
        assert!((laid - start).abs() < 1.0, "{laid} {start}");
        let mut slid = 0.0;
        for (velocity, frames) in [(-500.0, 40), (300.0, 20), (0.0, 60)] {
            rig.screen.drift(velocity, ms(rig.now));
            for frame in 0..frames {
                if frame == 10 {
                    rig.send(Event::Segment(Box::new(line(100))));
                }
                rig.now += 16;
                rig.frame();
                for order in rig.screen.take_orders() {
                    if let Order::SlideSelection(by) = order {
                        slid += by;
                    }
                }
            }
        }
        let moved = place(&rig) - start;
        assert!(slid > 100.0 && (moved - slid).abs() < 0.5, "{speakers} {reduced}: {slid} {moved}");
        // 놓은 줄이 보이게 미는 것은, 움직임을 줄였으면 한 번에 끝난다.
        rig.screen.nudge(-50.0, ms(rig.now));
        rig.frame();
        assert_eq!(place(&rig) - start - moved == 50.0, reduced, "{speakers}");
        rig.settle();
        assert!((place(&rig) - start - moved - 50.0).abs() < 0.5);
    }
}

/// 손잡이를 끄는 도중에 고르기가 끝나면 손을 뗀 것이 오지 않는다. 글이 혼자 끝까지 가지 않는다.
#[test]
fn the_text_stops_when_the_selection_ends_under_the_finger() {
    let line = |id: i32| segment(id, &format!("{id}번째 말이에요. 뒤에 다른 말이 이어집니다."));
    type End = fn(&mut Rig);
    let ends: [End; 2] = [
        // 시스템이 끝냈다. 겹친 View를 새로 만들 때도 이렇게 알린다.
        |rig| rig.screen.deselected(ms(rig.now)),
        // 그사이 창이 열려, 밀리던 페이지가 맨 위가 아니다.
        |rig| {
            rig.screen.go(Act::Show(Window::Language), ms(rig.now));
            rig.screen.deselected(ms(rig.now));
        },
    ];
    for end in ends {
        let mut rig = Rig::dictating((1..60).map(line).collect(), true);
        rig.screen.scroll(false, ms(rig.now));
        rig.settle();
        rig.touch(TouchKind::Down, MARGIN + 60.0, 400.0);
        rig.now += 450;
        rig.frame();
        rig.touch(TouchKind::Up, MARGIN + 60.0, 400.0);
        let at = |rig: &Rig| rig.find("30번째").expect("it is on the page").1;
        let start = at(&rig);
        rig.screen.drift(-300.0, ms(rig.now));
        for _ in 0..30 {
            rig.now += 16;
            rig.frame();
        }
        let ran = at(&rig);
        assert!(ran > start + 50.0, "{start} {ran}");
        end(&mut rig);
        rig.now += 3_000;
        rig.frame();
        assert!(at(&rig) - ran < 40.0, "{ran} {}", at(&rig));
    }
}

#[test]
fn long_text_is_measured_elsewhere_and_shown_at_once() {
    let segments: Vec<_> = (0..200)
        .map(|i| Segment {
            started_at: i as u64 * 10_000,
            ..segment(i, &format!("{i}번 문단에는 글이 꽤 길게 들어 있어요. 그래서 재는 데 오래 걸려요."))
        })
        .collect();
    let mut rig = Rig { screen: Screen::new(Box::new(FakeCalendar), SHAPE), stage: FakeStage::new(), now: 0 };
    rig.send(Event::Record(Box::new(Record { id: 7, segments, ..Record::default() })));
    rig.screen.go(Act::Open(PageName::Record(7)), ms(0));
    rig.settle();
    let orders = rig.screen.take_orders();
    let [Order::Measure(texts)] = &orders[..] else { panic!("{} orders", orders.len()) };
    assert_eq!((texts.len(), rig.find("0번 문단")), (200, None));
    let widths = texts.iter().map(|(letters, face)| {
        let mut widths = Vec::new();
        rig.stage.widths(letters, *face, &mut widths);
        Widths { letters: letters.clone(), face: *face, widths }
    });
    let widths = widths.collect();
    rig.screen.measured(widths, ms(rig.now));
    rig.settle();
    // 측정값이 길어 버튼 아래에 놓이므로 글도 한 줄만큼 내려간다.
    assert_eq!(rig.find("0번 문단"), Some((MARGIN, TOP + 16.0)));
    assert!(rig.screen.take_orders().is_empty());

    // 글자의 크기가 바뀌면 앞서 받은 폭을 쓰지 않고 다시 맡긴다.
    rig.stage.scale = 1.5;
    rig.screen.resize(SHAPE, ms(rig.now));
    rig.settle();
    assert!(matches!(&rig.screen.take_orders()[..], [Order::Measure(texts)] if texts.len() == 200));
}

#[test]
fn a_word_is_found_from_any_of_its_letters() {
    let units: Vec<u16> = "내일 봐요. 今日は".encode_utf16().collect();
    let word = |at| word_at(&units, at);
    assert_eq!((word(0), word(1), word(3), word(5)), (0..2, 0..2, 3..6, 3..6));
    assert_eq!((word(7), word(8)), (7..8, 8..9));
    assert_eq!(word_at(&[], 0), 0..0);
}

/// 다른 앱에 다녀온다. 시스템이 층의 내용을 지운다.
fn away(rig: &mut Rig) {
    rig.now += 60_000;
    rig.stage = FakeStage::new();
}

#[test]
fn coming_back_shows_everything_at_once() {
    for live in [false, true] {
        let all = vec![segment(1, "내일 봐요."), segment(2, "네, 좋아요."), segment(3, "그럼 세 시에 만나요.")];
        let mut rig = Rig::dictating(all.clone(), live);
        let before = rig.stage.picture();
        away(&mut rig);
        rig.record(live);
        rig.send(Event::Segments(all));
        let next = rig.frame();
        assert_eq!(rig.stage.picture(), before, "live={live}");
        // 듣는 동안에는 막대에 적는 시간만 1초 뒤에 바뀐다.
        assert!(next == Next::Rest || live && next == Next::At(ms(rig.now + 1_000)), "live={live}: {next:?}");
    }
}

#[test]
fn old_text_stays_while_new_text_arrives_after_coming_back() {
    let mut rig = Rig::dictating(vec![segment(1, "내일 봐요.")], true);
    away(&mut rig);
    rig.record(true);
    rig.send(Event::Segments(vec![segment(1, "내일 봐요."), segment(2, "네, 좋아요."), listening(3, "그럼")]));
    rig.frame();
    assert_eq!(rig.find("내일"), Some((MARGIN, TOP)));
}

#[test]
fn a_failed_segment_keeps_its_reason() {
    let mut rig = Rig::dictating(vec![listening(1, "")], true);
    rig.send(Event::Notice("전사하지 못한 구간이 있습니다".to_owned()));
    rig.send(Event::Segments(vec![Segment { state: SegmentState::Failed, ..segment(1, "") }]));
    rig.record(false);
    assert_eq!(rig.screen.notice_text().as_deref(), Some("전사하지 못한 구간이 있습니다"));
}

#[test]
fn a_busy_microphone_keeps_its_reason() {
    let mut rig = Rig::dictating(vec![], true);
    rig.send(Event::Notice("녹음을 시작할 수 없습니다".to_owned()));
    rig.record(false);
    assert_eq!(rig.screen.notice_text().as_deref(), Some("녹음을 시작할 수 없습니다"));
}

#[test]
fn silence_with_the_language_window_open_leaves_the_page() {
    let mut rig = Rig::dictating(vec![], true);
    rig.screen.go(Act::Show(Window::Language), ms(rig.now));
    rig.settle();
    rig.record(false);
    rig.settle();
    assert_eq!(rig.screen.page_name(), PageName::Home);
}

#[test]
fn the_line_at_the_top_stays_when_the_width_changes() {
    let text = |i| format!("표{i:03} 오늘 회의는 세 시에 시작하고 네 시에 끝납니다. 모두 와 주세요.");
    let all: Vec<_> = (1..70).map(|i| Segment { started_at: i as u64 * 10_000, ..segment(i, &text(i)) }).collect();
    let mut rig = Rig::dictating(all, false);
    rig.touch(TouchKind::Down, 100.0, 300.0);
    for i in 1..40 {
        rig.now += 8;
        rig.touch(TouchKind::Move, 100.0, 300.0 + i as f32 * 40.0);
    }
    rig.now += 200;
    rig.touch(TouchKind::Up, 100.0, 1_900.0);
    rig.settle();
    // 화면에서 글이 보이는 곳의 맨 위에 있는 줄의 글자와 높이.
    let first = |rig: &Rig| {
        let mut all: Vec<_> =
            rig.texts().into_iter().filter(|(text, _, y)| text.len() > 12 && *y - 23.0 >= 84.0).collect();
        all.sort_by(|a, b| a.2.total_cmp(&b.2));
        (all[0].0.clone(), all[0].2)
    };
    let before = first(&rig);
    for shape in [Shape { width: 800.0, height: 360.0, ..SHAPE }, SHAPE] {
        rig.screen.resize(shape, ms(rig.now));
        rig.settle();
        let start: String = before.0.chars().take(4).collect();
        let (_, y) = rig.find(&start).unwrap_or_else(|| panic!("{start} left the screen: {:?}", rig.texts()));
        assert!((y + 23.0 - before.1).abs() < 33.0, "{y} was {}", before.1);
    }
}

#[test]
fn text_behind_the_head_is_not_read() {
    let all: Vec<_> =
        (1..30).map(|i| Segment { started_at: i as u64 * 10_000, ..segment(i, &format!("{i}번 말")) }).collect();
    let rig = Rig::dictating(all, false);
    // 맨 끝을 보고 있으므로 앞의 글은 머리에 가려지거나 화면의 위에 있다.
    for placed in rig.screen.nodes().iter().filter(|placed| placed.node.name.ends_with("번 말")) {
        let Rect { y, h, .. } = placed.rect;
        assert!(!(y >= 0.0 && y + h <= 84.0) && !(y >= 680.0 && y + h <= 800.0), "{placed:?}");
    }
}

#[test]
fn everything_can_be_copied_at_once() {
    let mut rig = Rig::dictating(vec![segment(1, "내일 봐요."), segment(2, "네.")], false);
    let button = rig.screen.nodes().iter().find(|placed| placed.node.name == "모두 복사").unwrap().clone();
    rig.screen.take_orders();
    assert!(rig.screen.perform(button.key, Gesture::Click, ms(rig.now)));
    assert_eq!(rig.screen.take_orders()[0], Order::Copy("내일 봐요. 네.".to_owned()));
    rig.record(true);
    rig.settle();
    assert!(!rig.names().contains(&"모두 복사".to_owned()));
}

#[test]
fn the_head_grows_with_the_letters() {
    let turn = |speaker| vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 60_000 }];
    let minute = |id: i32| Segment {
        started_at: id as u64 * 61_000,
        audio_ms: 60_000,
        turns: turn(id),
        ..refined(id, "음, 내일 제가 제가 갈게요.")
    };
    for scale in [1.0, 1.3, 2.0] {
        let mut rig = Rig {
            screen: Screen::new(Box::new(FakeCalendar), SHAPE),
            stage: FakeStage { scale, ..FakeStage::new() },
            now: 0,
        };
        rig.record(false);
        rig.send(Event::Segments(vec![minute(1), minute(2)]));
        rig.screen.go(Act::Open(PageName::Dictation), ms(0));
        rig.settle();
        let nodes: Vec<_> = rig.screen.nodes().iter().map(|placed| (placed.node.name.clone(), placed.rect)).collect();
        for (i, (name, a)) in nodes.iter().enumerate() {
            assert!(a.x >= 0.0 && a.x + a.w <= 360.0 || name.starts_with("화자"), "{scale}: {name} {a:?}");
            for (other, b) in &nodes[i + 1..] {
                let apart = a.x + a.w <= b.x + 1.0
                    || b.x + b.w <= a.x + 1.0
                    || a.y + a.h <= b.y + 1.0
                    || b.y + b.h <= a.y + 1.0;
                assert!(apart, "{scale}: {name} {a:?} is over {other} {b:?}");
            }
        }
    }
}

#[test]
fn the_dot_starts_an_empty_paragraph_where_its_text_will() {
    let accent = Colors::LIGHT.accent;
    let dot = |rig: &Rig| {
        let all = rig.stage.placed().into_iter();
        let mut dots = all
            .filter(|(_, marks)| marks.iter().any(|mark| matches!(mark, Mark::Fill { color, .. } if *color == accent)));
        dots.find(|(pose, _)| pose.y > TOP && pose.y < 600.0).map(|(pose, _)| pose.x)
    };
    let mut rig = Rig::dictating(vec![segment(0, "첫 문단입니다.")], true);
    let text = rig.find("첫").unwrap().0;
    let after = dot(&rig).unwrap();
    assert!(after > text + 20.0);
    rig.send(Event::Segment(Box::new(Segment { started_at: 60_000, ..listening(1, "") })));
    rig.settle();
    assert!(dot(&rig).is_some_and(|x| (x - text).abs() < 1.0), "{:?} {text}", dot(&rig));
}

#[test]
fn the_text_is_below_the_head_at_once_when_the_screen_turns() {
    let tall = Shape { insets: [48.0, 0.0, 16.0, 0.0], ..SHAPE };
    let wide = Shape { width: 800.0, height: 360.0, insets: [24.0, 0.0, 16.0, 48.0], ..SHAPE };
    // 앱은 화면의 크기와 막대가 가리는 폭을 따로 받는다. 어느 것이 먼저 올지는 정해져 있지 않다.
    for insets_first in [false, true] {
        let mut rig = Rig::dictating(vec![segment(0, "첫 문단입니다."), listening(1, "말하는 중")], true);
        let mut last = SHAPE;
        for shape in [tall, wide, tall] {
            let (size, insets) = if insets_first { (last, shape.insets) } else { (shape, last.insets) };
            for shape in [Shape { insets, ..size }, shape] {
                rig.screen.resize(shape, ms(rig.now));
                rig.frame();
                assert_eq!(rig.find("첫").unwrap().1, shape.insets[0] + 60.0 + ABOVE);
            }
            rig.settle();
            last = shape;
        }
    }
}

#[test]
fn a_text_that_was_cut_short_says_so_below_it() {
    let cut =
        |id: i32, text: &str| Segment { note: Some("출력이 중간에 끊김".to_owned()), ..segment(id, text) };
    let rows = |rig: &Rig| {
        let mut rows: Vec<_> = rig.texts().into_iter().filter(|(.., y)| *y > TOP).map(|(t, _, y)| (t, y)).collect();
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        rows
    };
    let whole = Rig::dictating(vec![segment(0, "카드 번호는 1234"), segment(1, "다음 말")], false);
    assert!(rows(&whole).iter().all(|(text, _)| text != CUT_SHORT));
    let rig = Rig::dictating(vec![cut(0, "카드 번호는 1234"), segment(1, "다음 말")], false);
    let texts = rows(&rig);
    let at = |word: &str| texts.iter().find(|(text, _)| text.contains(word)).unwrap_or_else(|| panic!("{texts:?}")).1;
    assert!(at("1234") < at(CUT_SHORT) && at(CUT_SHORT) + 10.0 < at("다음"), "{texts:?}");
    // 맨 끝에 있어도 막대에 가리지 않는다.
    let mut all: Vec<_> = (0..30).map(|i| Segment { started_at: i as u64 * 10_000, ..segment(i, "말") }).collect();
    all.push(Segment { started_at: 400_000, ..cut(30, "카드 번호는 1234") });
    let rig = Rig::dictating(all, true);
    let texts = rows(&rig);
    let at = texts.iter().find(|(text, _)| text == CUT_SHORT).unwrap_or_else(|| panic!("{texts:?}")).1;
    assert!(at < 800.0 - 16.0 - 12.0 - 64.0, "{at} is behind the bar");
}

/// 읽고 있던 긴 기록의 글이 바뀌면 한 번만 재고 새 글을 보여 준다. 바뀐 글이 다른 문단에 있던 글과 같아도 그렇다.
#[test]
fn long_text_that_changed_is_measured_once_and_shown() {
    let record = |lines: &dyn Fn(i32) -> String| {
        let one = |i: i32| Segment { started_at: i as u64 * 10_000, ..segment(i, &lines(i)) };
        let segments = (0..400).map(one).collect();
        Event::Record(Box::new(Record { id: 7, segments, ..Record::default() }))
    };
    let same = "이 문단의 글은 여러 곳에 똑같이 적혀 있어서 폭을 이미 알아요.";
    let mut rig = Rig { screen: Screen::new(Box::new(FakeCalendar), SHAPE), stage: FakeStage::new(), now: 0 };
    rig.screen.go(Act::Open(PageName::Record(7)), ms(0));
    let measure = |rig: &mut Rig| {
        let mut count = 0;
        loop {
            rig.settle();
            let Some(Order::Measure(texts)) =
                rig.screen.take_orders().into_iter().find(|o| matches!(o, Order::Measure(_)))
            else {
                return count;
            };
            count += 1;
            assert!(count < 5, "it never stops measuring");
            let widths = texts.into_iter().map(|(letters, face)| {
                let mut widths = Vec::new();
                rig.stage.widths(&letters, face, &mut widths);
                Widths { letters, face, widths }
            });
            let widths = widths.collect();
            rig.screen.measured(widths, ms(rig.now));
        }
    };
    rig.send(record(&|i| if i % 2 == 0 { same.to_owned() } else { format!("{i}번 옛글이라 {same}") }));
    assert_eq!(measure(&mut rig), 1);
    assert!(rig.find("옛글이라").is_some());
    // 반은 이미 있던 글이 되고, 반은 처음 보는 글이 된다.
    rig.send(record(&|i| if i % 2 == 1 { same.to_owned() } else { format!("{i}번 새글이라 {same}") }));
    assert_eq!(measure(&mut rig), 1);
    assert!(rig.find("새글이라").is_some() && rig.find("옛글이라").is_none());
}

#[test]
fn a_speaker_made_by_hand_does_not_take_a_color_in_use() {
    let colors = Colors::LIGHT;
    let hue = |speaker, speakers: &[i32]| {
        let color = tint(speaker, speakers, &colors);
        colors.speakers.iter().position(|&known| known == color).unwrap()
    };
    let (new, newer) = (HAND + 1, HAND + 2);
    assert_eq!([1, 2, new].map(|speaker| hue(speaker, &[1, 2, new])), [0, 1, 2]);
    assert_eq!([2, 3, new, newer].map(|speaker| hue(speaker, &[2, 3, new, newer])), [1, 2, 0, 3]);
    // 색이 모자라면 되풀이한다.
    let all: Vec<i32> = (1..=8).chain([new]).collect();
    assert_eq!(hue(new, &all), 0);
}

#[test]
fn a_tap_on_the_name_above_a_paragraph_asks_who_said_it() {
    let said = |id: i32, speaker: i32| Segment {
        turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 2_000 }],
        ..segment(id, "그럼 그렇게 할게요.")
    };
    let mut rig = Rig::dictating(vec![said(0, 1), said(1, 2), said(2, 1)], false);
    rig.settle();
    // 위의 목록에는 비율이 함께 있다.
    let above = |placed: &&crate::Placed| placed.node.name == "화자 2" && placed.node.value.is_none();
    let name = rig.screen.nodes().iter().find(above).unwrap();
    assert_eq!(name.node.role, Role::Button);
    let (x, y) = name.rect.center();
    rig.tap(x, y);
    rig.settle();
    assert_eq!(rig.screen.title(), "누구의 말인가요?");
    assert!(rig.names().contains(&"지금은 화자 2".to_owned()), "{:?}", rig.names());
}

/// 자동 포맷이 줄만 나눈 곳에서 화자가 바뀌어도, 이름을 누르는 곳이 앞의 글을 덮지 않는다.
#[test]
fn a_name_does_not_cover_the_line_above_it() {
    let said = |id: i32, speaker: i32, text: &str| Segment {
        turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 2_000 }],
        ..segment(id, text)
    };
    let mut rig = Rig::dictating(vec![said(0, 1, "첫째 사과."), said(1, 2, "\n둘째 포도."), said(2, 1, "네.")], false);
    rig.settle();
    let rect = |name: &str| {
        let mut nodes = rig.screen.nodes().iter();
        nodes.rfind(|placed| placed.node.name == name && placed.node.value.is_none()).unwrap().rect
    };
    let (text, name) = (rect("첫째 사과."), rect("화자 2"));
    assert!(name.y >= text.y + text.h, "{name:?} covers {text:?}");
}
