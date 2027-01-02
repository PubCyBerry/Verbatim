use verbatim_core::{
    catalog,
    device::Device,
    ipc::Level,
    record::Source,
    settings::Settings,
    state::{Ready, Segment, SegmentState, State, Unheard},
};

use super::*;
use crate::{
    data::Calendar,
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

fn ms(ms: u64) -> Time {
    Time::from_millis(ms)
}

struct Rig {
    screen: Screen,
    stage: FakeStage,
    state: State,
}

impl Rig {
    fn new(shape: Shape) -> Self {
        let mut state = State::new(Settings::default());
        state.engine = ready();
        let mut rig = Self { screen: Screen::new(Box::new(FakeCalendar), shape), stage: FakeStage::new(), state };
        rig.tell(0);
        rig
    }

    fn frame(&mut self, now: u64) -> Next {
        self.screen.frame(ms(now), &mut self.stage)
    }

    fn apply(&mut self, event: Event, now: u64) {
        self.screen.apply(event, ms(now));
        self.frame(now);
    }

    fn tell(&mut self, now: u64) {
        self.apply(Event::State(Box::new(self.state.clone())), now);
    }

    fn listen(&mut self, on: bool, now: u64) {
        (self.state.recording, self.state.by) = (on, Source::App);
        self.state.recording_since = FakeCalendar.now() - 5_300;
        self.tell(now);
    }

    fn touch(&mut self, kind: TouchKind, (x, y): (f32, f32), now: u64) {
        self.screen.touch(Touch { kind, pointer: 0, x, y, at: ms(now) });
        self.frame(now);
    }

    fn tap(&mut self, at: (f32, f32), now: u64) -> Vec<Order> {
        self.touch(TouchKind::Down, at, now);
        self.touch(TouchKind::Up, at, now + 60);
        self.screen.take_orders()
    }

    fn find(&self, name: &str) -> Option<&Placed> {
        self.screen.nodes().iter().find(|placed| placed.node.name == name)
    }

    fn at(&self, name: &str) -> (f32, f32) {
        self.find(name).unwrap_or_else(|| panic!("no {name}")).rect.center()
    }

    /// 화면에 그려진 면 가운데 이 색인 것.
    fn fills(&self, color: verbatim_core::paint::Color) -> Vec<Rect> {
        fn walk(marks: &[Mark], color: verbatim_core::paint::Color, found: &mut Vec<Rect>) {
            for mark in marks {
                match mark {
                    Mark::Fill { rect, color: own, .. } if *own == color => found.push(*rect),
                    Mark::Posed { marks, .. } => walk(marks, color, found),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        self.stage.picture().iter().for_each(|(_, marks)| walk(marks, color, &mut found));
        found
    }
}

fn ready() -> Engine {
    Engine::Ready(Ready {
        model: catalog::DEFAULT,
        description: String::new(),
        device: Device::Cpu,
        load_ms: 0,
        threads: 4,
        supports_style: true,
    })
}

fn said(text: &str) -> Event {
    let started_at = FakeCalendar.now();
    let state = SegmentState::Done;
    Event::Segment(Box::new(Segment { text: text.to_owned(), state, started_at, ..Segment::default() }))
}

const START: [Order; 2] = [Order::Ask(Command::Start { resume: false }), Order::Feel(Haptic::Start)];
const STOP: [Order; 2] = [Order::Ask(Command::Stop), Order::Feel(Haptic::Done)];

#[test]
fn the_microphone_starts_when_touched_and_the_page_opens_when_it_listens() {
    let mut rig = Rig::new(SHAPE);
    let mic = rig.at("받아쓰기 시작");
    rig.touch(TouchKind::Down, mic, 1000);
    assert_eq!(rig.screen.take_orders(), START);
    rig.touch(TouchKind::Up, mic, 1100);
    // 권한을 거부하면 상태가 오지 않는다. 보던 페이지가 그대로다.
    rig.frame(5000);
    assert_eq!((rig.screen.take_orders(), rig.screen.page_name()), (vec![], PageName::Home));
    assert!(rig.find("받아쓰기 시작").is_some());
    rig.tap(mic, 6000);
    rig.listen(true, 6200);
    assert_eq!(rig.screen.page_name(), PageName::Dictation);
    assert!(rig.find("완료").is_some() && rig.find("홈").is_none());
}

#[test]
fn the_press_that_started_does_not_reach_done_or_discard() {
    // 손을 떼기 전에 막대가 늘어나 손가락 아래에 다른 버튼이 와도 같은 누름으로는 눌리지 않는다.
    for name in ["완료", "취소"] {
        let mut rig = Rig::new(SHAPE);
        rig.touch(TouchKind::Down, rig.at("받아쓰기 시작"), 1000);
        rig.listen(true, 1100);
        rig.frame(1300);
        rig.screen.take_orders();
        rig.touch(TouchKind::Up, rig.at(name), 1350);
        assert_eq!(rig.screen.take_orders(), [], "{name}");
        assert_eq!(rig.screen.page_name(), PageName::Dictation);
        // 다음 누름은 눌린다.
        assert_eq!(rig.tap(rig.at("완료"), 2000), STOP);
    }
}

#[test]
fn the_microphone_does_not_feel_started_while_earlier_words_wait_for_the_model() {
    let mut rig = Rig::new(SHAPE);
    rig.state.engine = Engine::Loading { model: catalog::DEFAULT, checking: false };
    (rig.state.held, rig.state.by) = (true, Source::Keyboard);
    rig.tell(0);
    let mic = rig.at("받아쓰기 시작");
    rig.touch(TouchKind::Down, mic, 1000);
    // 까닭은 거절하는 쪽이 알린다.
    assert_eq!(rig.screen.take_orders(), [Order::Ask(Command::Start { resume: false })]);
}

#[test]
fn a_long_press_listens_only_while_it_is_held() {
    for (kind, held, stops) in [(TouchKind::Up, 399, false), (TouchKind::Up, 400, true), (TouchKind::Cancel, 50, true)]
    {
        let mut rig = Rig::new(SHAPE);
        let mic = rig.at("받아쓰기 시작");
        rig.touch(TouchKind::Down, mic, 1000);
        rig.listen(true, 1040);
        rig.screen.take_orders();
        rig.touch(kind, mic, 1000 + held);
        assert_eq!(rig.screen.take_orders(), if stops { STOP.to_vec() } else { vec![] }, "{held}");
    }
}

#[test]
fn finishing_twice_does_not_start_again() {
    let mut rig = Rig::new(SHAPE);
    rig.listen(true, 1000);
    rig.apply(said("네."), 1500);
    rig.frame(3000);
    let done = rig.at("완료");
    assert_eq!(rig.tap(done, 3000), STOP);
    rig.listen(false, 3080);
    assert!(rig.find("이어서 녹음").is_some());
    assert_eq!(rig.tap(done, 3200), []);
    let resume = [Order::Ask(Command::Start { resume: true }), Order::Feel(Haptic::Start)];
    assert_eq!(rig.tap(done, 3800), resume);
}

#[test]
fn listening_goes_on_when_another_page_is_open() {
    let mut rig = Rig::new(SHAPE);
    rig.listen(true, 1000);
    assert!(rig.screen.back(ms(2000)));
    rig.frame(3000);
    assert_eq!(rig.screen.page_name(), PageName::Home);
    rig.screen.take_orders();
    // 듣는 중에 마이크의 자리를 누르면 멈추지 않고 받아쓰는 페이지로 돌아간다.
    assert_eq!(rig.tap(rig.at("받아쓰기 화면 열기"), 3000), []);
    assert_eq!(rig.screen.page_name(), PageName::Dictation);
}

#[test]
fn the_bar_says_why_nothing_is_heard() {
    let mut rig = Rig::new(SHAPE);
    rig.listen(true, 1000);
    // 마이크를 여는 동안에는 적는 것이 없고, 길어지면 적는다.
    rig.state.unheard = Some(Unheard::Opening);
    rig.tell(1200);
    rig.frame(1300);
    rig.at("완료");
    assert!(rig.find("").is_none(), "nothing without a name is read aloud");
    rig.state.unheard = Some(Unheard::Slow);
    rig.tell(1400);
    rig.frame(1500);
    rig.at("마이크 준비 중");
    rig.state.unheard = Some(Unheard::Taken);
    rig.tell(2000);
    rig.frame(3000);
    rig.at("다른 앱에서 마이크 사용 중");
    // 그동안에도 끝내거나 버릴 수 있다.
    rig.at("취소");
    rig.at("완료");
    rig.state.unheard = None;
    rig.tell(4000);
    rig.frame(5000);
    assert!(rig.find("다른 앱에서 마이크 사용 중").is_none());
}

#[test]
fn discarding_asks_only_when_something_was_said() {
    let mut rig = Rig::new(SHAPE);
    rig.listen(true, 1000);
    rig.frame(2000);
    let discard = [Order::Ask(Command::Discard), Order::Feel(Haptic::Discard)];
    assert_eq!(rig.tap(rig.at("취소"), 2000), discard);
    assert_eq!(rig.screen.page_name(), PageName::Home);

    let mut rig = Rig::new(SHAPE);
    rig.listen(true, 1000);
    rig.apply(said("네."), 1500);
    rig.frame(2000);
    assert_eq!(rig.tap(rig.at("취소"), 2000), []);
    assert_eq!(rig.screen.page_name(), PageName::Dictation);

    // 이어 말하기 전의 글만 있으면 묻지 않는다.
    let mut rig = Rig::new(SHAPE);
    rig.listen(true, 1000);
    let mut old = said("앞서 한 말.");
    if let Event::Segment(segment) = &mut old {
        segment.started_at = 1;
    }
    rig.apply(old, 1500);
    rig.frame(2000);
    assert_eq!(rig.tap(rig.at("취소"), 2000), discard);
}

#[test]
fn the_microphone_waits_for_a_model_only_when_there_is_none() {
    let mut rig = Rig::new(SHAPE);
    rig.state.engine = Engine::Loading { model: catalog::DEFAULT, checking: false };
    rig.tell(100);
    assert_eq!(rig.tap(rig.at("받아쓰기 시작"), 1000), START);
    rig.state.engine = Engine::NoModel;
    rig.tell(2000);
    assert_eq!(rig.tap(rig.at("받아쓰기 시작"), 3000), []);
    assert_eq!(rig.screen.page_name(), PageName::Models);
}

#[test]
fn a_screen_reader_starts_and_finishes_without_a_finger() {
    let mut rig = Rig::new(SHAPE);
    let key = rig.find("받아쓰기 시작").unwrap().key;
    assert!(rig.screen.perform(key, Gesture::Click, ms(1000)));
    assert_eq!(rig.screen.take_orders(), START);
    rig.listen(true, 1100);
    let key = rig.find("완료").unwrap().key;
    assert!(rig.screen.perform(key, Gesture::Click, ms(5000)));
    assert_eq!(rig.screen.take_orders(), STOP);
}

#[test]
fn tabs_open_their_pages_and_tell_which_is_open() {
    let mut rig = Rig::new(SHAPE);
    for (i, (page, _, name)) in TABS.into_iter().enumerate().rev() {
        let tab =
            rig.screen.nodes().iter().find(|placed| (placed.node.role, &*placed.node.name) == (Role::Tab, name()));
        rig.tap(tab.unwrap().rect.center(), 1000 * (5 - i as u64));
        assert_eq!(rig.screen.page_name(), page);
        rig.frame(1000 * (5 - i as u64) + 900);
        let tabs: Vec<_> = rig.screen.nodes().iter().filter(|placed| placed.node.role == Role::Tab).collect();
        let open: Vec<_> = tabs.iter().filter(|tab| tab.node.on == Some(true)).map(|tab| &tab.node.name).collect();
        assert_eq!(open, [name()]);
        assert!(tabs.iter().all(|tab| tab.rect.w >= REACH && tab.rect.h >= REACH));
    }
}

#[test]
fn the_microphone_grows_into_the_bar_without_jumping() {
    let mut rig = Rig::new(SHAPE);
    let (ink, pill) = (verbatim_core::paint::Colors::LIGHT.ink, verbatim_core::paint::Colors::LIGHT.pill);
    assert_eq!(ink, pill, "both ends have the same color in the light theme");
    let width = |rig: &Rig| rig.fills(ink).iter().map(|rect| rect.w).fold(0.0, f32::max);
    rig.frame(900);
    assert_eq!(width(&rig), rig.find("받아쓰기 시작").unwrap().rect.w);
    rig.listen(true, 1000);
    let mut last = width(&rig);
    for now in (1008..2000).step_by(8) {
        rig.frame(now);
        let next = width(&rig);
        assert!((next - last).abs() < 40.0, "{last} -> {next} at {now}");
        last = next;
    }
    assert_eq!(last, SHAPE.width - 2.0 * BESIDE);
    // 움직임을 줄이는 설정이면 바로 바뀐다.
    let mut rig = Rig::new(Shape { reduced: true, ..SHAPE });
    rig.listen(true, 1000);
    assert_eq!(width(&rig), SHAPE.width - 2.0 * BESIDE);
}

#[test]
fn the_shadow_is_left_in_dp() {
    // 그리는 쪽이 배율을 곱한다.
    let mut rig = Rig::new(Shape { width: 1080.0, height: 2340.0, density: 3.0, ..SHAPE });
    rig.frame(900);
    let shadows: Vec<_> = rig
        .stage
        .picture()
        .into_iter()
        .flat_map(|(_, marks)| marks)
        .flat_map(|mark| match mark {
            Mark::Posed { marks, .. } => marks,
            mark => vec![mark],
        })
        .collect();
    let found =
        shadows.into_iter().find_map(|mark| if let Mark::Raised { shadow, .. } = mark { Some(shadow) } else { None });
    assert_eq!(found, Some(verbatim_core::paint::Colors::LIGHT.shadow));
}

#[test]
fn the_wave_is_drawn_three_times_for_each_level_and_then_rests() {
    let mut rig = Rig::new(SHAPE);
    rig.listen(true, 1000);
    rig.frame(3000);
    rig.apply(Event::Level(Level { db: -14.0, voice: true }), 3000);
    let mut drawn = Vec::new();
    let mut now = 3000;
    while let Next::At(at) = rig.frame(now) {
        if at >= ms(3128) {
            break;
        }
        now = at.as_millis() as u64 + 1;
        drawn.push(now);
    }
    assert_eq!(drawn.len(), 2, "{drawn:?}");
    // 듣지 않고 움직임이 끝났으면 다시 그리지 않는다.
    rig.listen(false, 4000);
    let now = (4008..12_000).step_by(8).find(|now| rig.frame(*now) == Next::Rest);
    assert!(now.is_some());
}

#[test]
fn the_wave_makes_room_for_the_elapsed_time() {
    /// 파형의 오른쪽 끝과 시간의 왼쪽 끝.
    fn walk(marks: &[Mark], wave: &mut f32, time: &mut f32) {
        for mark in marks {
            match mark {
                Mark::Posed { clip, marks, .. } => {
                    let shaded = marks.iter().any(|mark| matches!(mark, Mark::Shade { across: true, .. }));
                    if let Some(clip) = clip.filter(|_| shaded) {
                        *wave = wave.max(clip.x + clip.w);
                    }
                    walk(marks, wave, time);
                }
                Mark::Glyphs { text, left, .. } if *text == "0:05".into() || *text == "0:07".into() => *time = *left,
                _ => {}
            }
        }
    }
    for scale in [1.0, 1.3, 2.0] {
        let mut rig = Rig::new(SHAPE);
        rig.stage.scale = scale;
        rig.listen(true, 1000);
        rig.apply(Event::Level(Level { db: -14.0, voice: true }), 3000);
        rig.frame(3010);
        let (mut wave, mut time) = (0.0, 0.0);
        rig.stage.picture().iter().for_each(|(_, marks)| walk(marks, &mut wave, &mut time));
        assert!(wave > 100.0 && time >= wave, "{scale}: the wave ends at {wave}, the time starts at {time}");
    }
}

#[test]
fn the_elapsed_time_is_written_once_a_second() {
    let mut rig = Rig::new(SHAPE);
    rig.listen(true, 1000);
    // 5.3초 전에 시작했으므로 0.7초 뒤에 다음 초가 된다.
    assert_eq!(rig.frame(1650), Next::At(ms(1700)));
}

#[test]
fn a_notice_is_put_away_by_a_swipe() {
    let notify = |rig: &mut Rig, now| rig.apply(Event::Notice("저장하지 못했습니다".to_owned()), now);
    let mut rig = Rig::new(SHAPE);
    notify(&mut rig, 1000);
    rig.frame(1600);
    let (x, y) = rig.at("저장하지 못했습니다");
    let swipe = |rig: &mut Rig, by: f32, from: u64| {
        rig.touch(TouchKind::Down, (x, y), from);
        for i in 1..=10 {
            rig.touch(TouchKind::Move, (x + by * i as f32 / 10.0, y), from + 30 * i);
        }
        rig.touch(TouchKind::Up, (x + by, y), from + 600);
    };
    // 조금 밀면 돌아오고, 보여 주는 시간을 다시 잰다.
    swipe(&mut rig, 40.0, 2000);
    rig.frame(5500);
    assert!(rig.screen.notice_text().is_some());
    // 멀리 밀면 치워진다. 그 사이에 온 알림은 제자리에 보인다.
    swipe(&mut rig, 150.0, 5600);
    assert!(rig.screen.take_orders().contains(&Order::Feel(Haptic::Threshold)));
    rig.frame(7500);
    assert_eq!(rig.screen.notice_text(), None);
    notify(&mut rig, 8000);
    rig.frame(8600);
    assert_eq!(rig.at("저장하지 못했습니다"), (x, y));
}

#[test]
fn a_deleted_record_can_be_restored_from_the_notice() {
    let mut rig = Rig::new(SHAPE);
    rig.screen.go(Act::Notice { text: "기록을 삭제했습니다".to_owned(), undo: Some(Command::RestoreRecord) }, ms(1000));
    rig.frame(1000);
    rig.frame(1600);
    let undo = rig.find("실행취소").unwrap().rect;
    assert!(undo.w >= REACH && undo.h >= REACH);
    assert_eq!(rig.tap(undo.center(), 2000), [Order::Ask(Command::RestoreRecord)]);
    assert_eq!(rig.screen.notice_text(), None);
}

#[test]
fn a_denied_permission_is_explained_before_the_system_settings_open() {
    let mut rig = Rig::new(SHAPE);
    rig.apply(Event::Denied("마이크 권한이 필요합니다".to_owned()), 1000);
    rig.frame(1600);
    assert_eq!(rig.screen.notice_text().as_deref(), Some("마이크 권한이 필요합니다"));
    assert!(rig.screen.take_orders().is_empty(), "nothing opens until the button is pressed");
    assert!(rig.find("실행취소").is_none());
    assert_eq!(rig.tap(rig.at("설정 열기"), 2000), [Order::Ask(Command::OpenAppSettings)]);
}

#[test]
fn a_notice_is_seen_and_used_over_a_window() {
    // 창의 버튼은 아래쪽에 있으므로 창이 열려 있는 동안에는 알림을 위쪽에 놓는다.
    let mut rig = Rig::new(SHAPE);
    let notice = Act::Notice { text: "기록을 삭제했습니다".to_owned(), undo: Some(Command::RestoreRecord) };
    rig.screen.go(notice.clone(), ms(1000));
    rig.frame(1000);
    rig.frame(1600);
    assert!(rig.at("기록을 삭제했습니다").1 > SHAPE.height / 2.0);
    rig.screen.go(Act::Show(Window::Discard), ms(1700));
    rig.frame(1700);
    rig.frame(2600);
    let rect = rig.find("기록을 삭제했습니다").unwrap().rect;
    assert_eq!(rect.y, SHAPE.insets[0] + 16.0);
    assert!(rig.stage.placed().last().is_some_and(|(at, _)| at.y < SHAPE.height / 2.0), "it is drawn on top");
    assert_eq!(rig.tap(rig.at("실행취소"), 2700), [Order::Ask(Command::RestoreRecord)]);
    assert!(rig.find("홈").is_none(), "the window is still open");
}

#[test]
fn a_gliding_list_does_not_swallow_the_microphone() {
    let mut rig = Rig::new(SHAPE);
    let record =
        |i: u64| verbatim_core::record::Summary { id: i * 3_600_000, preview: "네".to_owned(), ..Default::default() };
    rig.apply(Event::Records((1..200).rev().map(record).collect()), 100);
    rig.screen.go(Act::Open(PageName::History), ms(200));
    rig.frame(200);
    rig.frame(1000);
    let mic = rig.at("받아쓰기 시작");
    rig.touch(TouchKind::Down, (100.0, 600.0), 1000);
    for i in 1..6 {
        rig.touch(TouchKind::Move, (100.0, 600.0 - i as f32 * 60.0), 1000 + 8 * i);
    }
    rig.touch(TouchKind::Up, (100.0, 300.0), 1048);
    assert_eq!(rig.frame(1064), Next::Vsync);
    rig.screen.take_orders();
    assert_eq!(rig.tap(mic, 1070), START);
}

#[test]
fn the_microphone_waits_a_little_after_listening_ends() {
    let mut rig = Rig::new(SHAPE);
    let mic = rig.at("받아쓰기 시작");
    rig.listen(true, 1000);
    assert!(rig.screen.back(ms(2000)));
    rig.frame(3000);
    rig.listen(false, 3100);
    assert_eq!(rig.tap(mic, 3300), []);
    assert_eq!(rig.tap(mic, 3700), START);
}

#[test]
fn the_whole_bar_that_started_does_not_reach_the_buttons_at_its_ends() {
    // 받아쓰는 페이지에서는 막대 전체가 마이크라서, 누른 자리에 바로 완료나 버리기가 나타난다.
    for x in [52.0, 180.0, 308.0] {
        for wait in [0, 25, 60, 120, 380] {
            let mut rig = Rig::new(SHAPE);
            rig.screen.go(Act::Open(PageName::Dictation), ms(100));
            rig.frame(100);
            rig.frame(1000);
            let at = (x, rig.at("이어서 녹음").1);
            rig.touch(TouchKind::Down, at, 1000);
            rig.listen(true, 1000);
            rig.screen.take_orders();
            rig.frame(1000 + wait);
            rig.touch(TouchKind::Up, at, 1000 + wait);
            assert_eq!(rig.screen.take_orders(), [], "at {x} after {wait} ms");
            assert_eq!(rig.screen.page_name(), PageName::Dictation);
        }
    }
}

#[test]
fn everything_fits_with_large_letters_and_narrow_screens() {
    for width in [320.0, 360.0, 780.0] {
        for scale in [1.0, 1.3, 2.0] {
            let mut rig = Rig::new(Shape { width, ..SHAPE });
            rig.stage.scale = scale;
            // 화면 아래로 이어지는 내용이 없는 페이지.
            rig.screen.go(Act::Open(PageName::History), ms(100));
            rig.screen.go(
                Act::Notice { text: "기록을 삭제했습니다".to_owned(), undo: Some(Command::RestoreRecord) },
                ms(100),
            );
            for (listening, now) in [(false, 1000), (true, 2000)] {
                rig.listen(listening, now);
                rig.frame(now + 1000);
                for placed in rig.screen.nodes().iter().filter(|placed| placed.clicks) {
                    let Rect { x, y, w, h } = placed.rect;
                    let name = &placed.node.name;
                    assert!(x >= 0.0 && x + w <= width && y + h <= SHAPE.height, "{name} at {width} x {scale}");
                    assert!(w >= REACH && h >= REACH, "{name} is {w} x {h}");
                }
            }
        }
    }
}

#[test]
fn nothing_scrolls_into_the_clock() {
    let clock = Rect::new(0.0, 0.0, SHAPE.width, SHAPE.insets[0]);
    // 화면 키보드가 막대를 치워도 상태 표시줄은 그대로 있다.
    for typing in [false, true] {
        let rig = Rig::new(Shape { typing, ..SHAPE });
        assert!(rig.fills(rig.screen.colors().canvas).contains(&clock), "typing: {typing}");
    }
}

/// 막대가 왼쪽에 붙는 가장 작은 화면.
const LARGE_SHAPE: Shape = Shape { width: 800.0, height: 600.0, ..SHAPE };

#[test]
fn the_bar_goes_to_the_left_only_where_there_is_room() {
    let left = |width, height| {
        let rig = Rig::new(Shape { width, height, ..SHAPE });
        rig.at("받아쓰기 시작").0 < RAIL
    };
    assert!(left(800.0, 600.0) && left(1318.0, 824.0));
    // 전화기는 가로로 들어도 높이가 낮다.
    assert!(!left(360.0, 780.0) && !left(915.0, 412.0) && !left(799.0, 700.0));
    // 세로로 든 태블릿에서는 어느 손에도 치우치지 않게 아래의 가운데에 둔다.
    assert!(!left(824.0, 1318.0) && !left(1000.0, 1000.0));
}

#[test]
fn the_bar_on_the_left_stays_when_the_keyboard_opens() {
    let mic = |typing, below| {
        let rig = Rig::new(Shape { typing, insets: [0.0, 0.0, below, 0.0], ..LARGE_SHAPE });
        rig.at("받아쓰기 시작").1
    };
    // 가려지는 아래의 내비게이션 막대가 없는 것과 같다.
    assert_eq!(mic(true, 350.0), mic(false, 0.0));
}

#[test]
fn pages_keep_clear_of_the_bar_on_the_left() {
    let mut rig = Rig::new(LARGE_SHAPE);
    for (i, (page, _, name)) in TABS.into_iter().enumerate() {
        let now = 1000 * (i as u64 + 1);
        rig.tap(rig.at(name()), now);
        rig.frame(now + 900);
        assert_eq!(rig.screen.page_name(), page);
        let bar = |placed: &&Placed| placed.node.role == Role::Tab || placed.node.name == "받아쓰기 시작";
        for placed in rig.screen.nodes() {
            assert_eq!(placed.rect.x < RAIL, bar(&placed), "{page:?}: {}", placed.node.name);
        }
    }
}

#[test]
fn the_microphone_moves_from_the_left_to_the_bar_below_and_back() {
    let mut rig = Rig::new(LARGE_SHAPE);
    let ink = verbatim_core::paint::Colors::LIGHT.ink;
    // 홈에는 마이크 버튼과 색이 같은 버튼이 있다.
    rig.tap(rig.at("설정"), 100);
    rig.frame(900);
    let mic = rig.at("받아쓰기 시작");
    // 마이크 버튼의 면은 한순간도 둘이 아니고, 건너뛰지 않는다.
    fn walk(marks: &[Mark], (x, y): (f32, f32), ink: verbatim_core::paint::Color, found: &mut Vec<Rect>) {
        for mark in marks {
            match mark {
                Mark::Fill { rect, color, .. } if *color == ink && rect.w > BAR - 2.0 * MIC_INSIDE - 4.0 => {
                    found.push(rect.shifted(x, y))
                }
                Mark::Posed { pose, marks, .. } => walk(marks, (x + pose.x, y + pose.y), ink, found),
                _ => {}
            }
        }
    }
    let face = |rig: &Rig| {
        let mut found = Vec::new();
        rig.stage.placed().iter().for_each(|(pose, marks)| walk(marks, (pose.x, pose.y), ink, &mut found));
        let [face] = found[..] else { panic!("{found:?}") };
        face
    };
    assert_eq!(face(&rig).center(), mic);
    for (on, from, first) in [(true, 1000, 1008), (false, 3000, 3068)] {
        rig.listen(on, from);
        if !on {
            // 다 들은 뒤 다른 페이지로 가면 제자리로 돌아온다.
            rig.tap(rig.at("설정"), from);
        }
        let mut last = face(&rig).center();
        for now in (first..from + 1500).step_by(8) {
            rig.frame(now);
            let next = face(&rig).center();
            let step = (next.0 - last.0).hypot(next.1 - last.1);
            assert!(step < 60.0, "{last:?} -> {next:?} at {now}");
            last = next;
        }
        if on {
            assert!(last.0 > RAIL && last.1 > 500.0, "{last:?}");
            assert!(rig.find("받아쓰기 시작").is_none(), "there are two microphones");
            rig.at("완료");
            // 말한 것이 없으면 마칠 때 알림이 뜬다.
            rig.apply(said("네."), 2600);
            // 탭은 듣는 동안에도 눌린다.
            rig.at("설정");
        } else {
            assert_eq!(last, mic);
        }
    }
}

/// 마이크 버튼이 으뜸이다. 고른 탭의 바탕은 막대의 끝과 나란하고, 어느 크기에서나 마이크 버튼보다 작다.
#[test]
fn the_microphone_is_larger_than_the_chosen_tab() {
    let sizes = [(280.0, 653.0), (344.0, 882.0), (360.0, 780.0), (436.0, 824.0), (673.0, 841.0), (824.0, 1318.0)];
    for (width, height) in sizes.into_iter().chain([(841.0, 673.0), (1318.0, 824.0), (1920.0, 1080.0)]) {
        let marked = |name: &str| {
            let mut rig = Rig::new(Shape { width, height, ..SHAPE });
            rig.tell(0);
            rig.frame(1_000);
            let page = TABS.iter().find(|tab| (tab.2)() == name).unwrap().0;
            rig.screen.go(Act::Open(page), ms(1_000));
            (1..80).for_each(|i| _ = rig.frame(1_000 + i * 16));
            let marks = rig.fills(rig.screen.colors().fill.fade(0.6));
            let [mark] = marks[..] else { panic!("{width} {name}: {marks:?}") };
            (mark, rig.find("받아쓰기 시작").unwrap().rect)
        };
        for (_, _, name) in TABS {
            let (mark, mic) = marked(name());
            assert!(mark.w < mic.w && mark.h < mic.h, "{width} {}: {mark:?} {mic:?}", name());
        }
        // 첫 칸의 왼쪽과 끝 칸의 오른쪽은 막대의 위아래와 같은 만큼 떨어진다.
        let (first, last) = (marked(terms::home()).0, marked(terms::settings()).0);
        let beside = dock_is_beside(width, height);
        let long = if beside { RAIL } else { (width - 2.0 * BESIDE).min(MOST_BAR) };
        let end = if beside { first.x + first.w } else { last.x + last.w };
        assert_eq!((first.x, long - end), (INSIDE, INSIDE), "{width}");
        assert!(beside || first.y == INSIDE && first.h == BAR - 2.0 * INSIDE, "{width}: {first:?}");
    }
}

fn dock_is_beside(width: f32, height: f32) -> bool {
    beside(&Shape { width, height, ..SHAPE }, PageName::Home) > 0.0
}
