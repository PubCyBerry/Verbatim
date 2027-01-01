use verbatim_core::{
    catalog,
    ipc::Event,
    paint::Colors,
    record::{Summary, Usage},
    settings::Settings,
    state::{Ready, Transfer, Wait, WordSource},
};

use super::*;
use crate::{
    Calendar, Mark, Next, Screen, Shape,
    fake::{FakeCalendar, FakeStage},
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

const DAY: u64 = 86_400_000;

struct Rig {
    screen: Screen,
    stage: FakeStage,
    now: u64,
}

fn engine() -> Engine {
    Engine::Ready(Ready {
        model: catalog::DEFAULT,
        description: String::new(),
        device: Device::Npu,
        load_ms: 1_200,
        threads: 1,
        supports_style: true,
        words: WordSource::Model,
    })
}

/// 며칠 전에 받아쓴 시간(분).
fn used(minutes: &[(u64, u64)]) -> Event {
    let usage = |&(ago, minutes): &(u64, u64)| Usage {
        at: FakeCalendar.now() - ago * DAY,
        audio_ms: minutes * 60_000,
        wall_ms: minutes * 6_000,
        chars: minutes as usize * 300,
    };
    Event::Usage(minutes.iter().map(usage).collect())
}

impl Rig {
    fn new(shape: Shape, engine: Engine) -> Self {
        let mut rig = Self { screen: Screen::new(Box::new(FakeCalendar), shape), stage: FakeStage::new(), now: 1_000 };
        rig.engine(engine);
        rig
    }

    fn engine(&mut self, engine: Engine) {
        let mut state = State::new(Settings::default());
        (state.engine, state.settings.diarize) = (engine, false);
        self.send(Event::State(Box::new(state)));
    }

    fn send(&mut self, event: Event) {
        self.screen.apply(event, Time::from_millis(self.now));
        self.frame();
    }

    fn frame(&mut self) -> Next {
        self.screen.frame(Time::from_millis(self.now), &mut self.stage)
    }

    fn settle(&mut self) {
        for _ in 0..1_000 {
            match self.frame() {
                Next::Vsync => self.now += 8,
                Next::At(at) => self.now = (at.as_millis() as u64).max(self.now + 1),
                Next::Rest => return,
            }
        }
        panic!("it never rests");
    }

    /// 화면에 그려진 글과 그 불투명도, 세로로 옮긴 거리.
    fn texts(&self) -> Vec<(String, f32, f32)> {
        fn walk(marks: &[Mark], (alpha, y): (f32, f32), found: &mut Vec<(String, f32, f32)>) {
            for mark in marks {
                match mark {
                    Mark::Glyphs { text, range, .. } => {
                        found.push((String::from_utf16_lossy(&text.units()[range.clone()]), alpha, y));
                    }
                    Mark::Posed { marks, pose, .. } => walk(marks, (alpha * pose.alpha, y + pose.y), found),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        self.stage.placed().iter().for_each(|(pose, marks)| walk(marks, (pose.alpha, 0.0), &mut found));
        found
    }

    fn shows(&self, text: &str) -> bool {
        self.texts().iter().any(|(shown, alpha, _)| shown == text && *alpha == 1.0)
    }

    /// 막대의 높이. 앞의 7개가 옅고 뒤의 7개가 진하다.
    fn bars(&self) -> Vec<f32> {
        let color = |mark: &Mark| match mark {
            Mark::Fill { rect, color, .. } if [Colors::LIGHT.fill, Colors::LIGHT.ink].contains(color) => Some(rect.h),
            _ => None,
        };
        let all = self.stage.picture();
        let bars = all.iter().map(|(_, marks)| marks.iter().filter_map(color).collect::<Vec<_>>());
        bars.into_iter().find(|bars| bars.len() == DAYS).expect("the bars are drawn")
    }

    fn names(&self) -> Vec<&str> {
        self.screen.nodes().iter().map(|placed| placed.node.name.as_str()).collect()
    }
}

#[test]
fn the_first_values_stand_still_and_only_the_bars_grow() {
    let mut rig = Rig::new(SHAPE, engine());
    assert!(rig.shows("마이크를 누르고"));
    rig.settle();
    rig.send(used(&[(0, 30), (10, 60)]));
    assert!(rig.names().contains(&"최근 7일 받아쓰기 시간 30분"), "{:?}", rig.names());
    assert_eq!(rig.bars(), [0.0; DAYS]);
    rig.settle();
    assert!(rig.shows("30분"));
    let mut heights = [4.0; DAYS];
    (heights[DAYS - 1], heights[DAYS - 11]) = (40.0, 76.0);
    assert_eq!(rig.bars(), heights);
}

#[test]
fn only_what_changed_moves() {
    let mut rig = Rig::new(SHAPE, engine());
    rig.send(used(&[(0, 30), (1, 60)]));
    rig.settle();
    assert!(rig.shows("1시간 30분"));
    let before = rig.bars();
    rig.send(used(&[(0, 35), (1, 60)]));
    // 움직이기 시작할 때까지는 앞의 값이 보이고, 그동안 다시 그리지 않는다.
    assert!(matches!(rig.frame(), Next::Vsync | Next::At(_)));
    assert_eq!(rig.bars(), before);
    rig.now += 330;
    rig.frame();
    let moving: Vec<_> = rig.texts().into_iter().filter(|(_, _, y)| *y != 0.0).collect();
    // 받아쓴 글자와 바뀐 분의 끝자리만 움직인다. 1분에 말한 글자와 RTFx는 그대로다.
    assert!(moving.iter().any(|(text, ..)| text == "5"), "{moving:?}");
    assert!(!moving.iter().any(|(text, ..)| ["시", "간", "3", "분"].contains(&text.as_str())), "{moving:?}");
    let now = rig.bars();
    let changed: Vec<_> = (0..DAYS).filter(|&i| now[i] != before[i]).collect();
    assert_eq!(changed, [DAYS - 1]);
    rig.settle();
    assert!(rig.shows("1시간 35분") && rig.shows("28,500") && rig.shows("300"));
}

#[test]
fn values_that_changed_elsewhere_move_when_home_is_open_again() {
    let mut rig = Rig::new(SHAPE, engine());
    rig.send(used(&[(0, 30)]));
    rig.settle();
    rig.screen.go(Act::Open(PageName::Settings), Time::from_millis(rig.now));
    rig.settle();
    rig.send(used(&[(0, 31)]));
    rig.settle();
    rig.screen.go(Act::Open(PageName::Home), Time::from_millis(rig.now));
    rig.frame();
    assert!(!rig.shows("31분"), "it has not moved yet");
    rig.settle();
    assert!(rig.shows("31분"));
    // 달라진 것이 없으면 움직이지 않는다.
    rig.send(used(&[(0, 31)]));
    assert_eq!(rig.frame(), Next::Rest);
}

#[test]
fn reduced_motion_shows_the_values_at_once() {
    let mut rig = Rig::new(Shape { reduced: true, ..SHAPE }, engine());
    rig.send(used(&[(0, 30)]));
    assert_eq!(rig.bars()[DAYS - 1], 76.0);
    rig.send(used(&[(0, 31)]));
    assert!(rig.shows("31분"));
    assert_eq!(rig.frame(), Next::Rest);
}

#[test]
fn weekdays_end_with_today_and_skip_when_they_are_large() {
    // 2026-12-23은 수요일이다.
    assert_eq!(weekday(FakeCalendar.local(FakeCalendar.now()).days), "수");
    let days = |scale: f32| {
        let mut rig = Rig::new(SHAPE, engine());
        rig.stage.scale = scale;
        rig.send(used(&[(0, 30)]));
        let one = |text: &String| ["일", "월", "화", "수", "목", "금", "토"].contains(&text.as_str());
        rig.texts().into_iter().map(|(text, ..)| text).filter(one).collect::<Vec<_>>()
    };
    let all = days(1.0);
    assert_eq!((all.len(), all.last().map(String::as_str)), (DAYS, Some("수")));
    let some = days(2.0);
    assert_eq!((some.len(), some.last().map(String::as_str)), (DAYS / 2, Some("수")));
}

#[test]
fn the_model_row_follows_the_engine() {
    let mut rig = Rig::new(SHAPE, Engine::Loading { model: catalog::DEFAULT, checking: false });
    rig.now += 500;
    let loading = format!("{}, 불러오는 중", catalog::DEFAULT.name);
    assert!(rig.names().contains(&loading.as_str()), "{:?}", rig.names());
    assert_eq!(rig.frame(), Next::Vsync, "the spinner turns");
    rig.engine(engine());
    rig.settle();
    let ready = format!("{}, {}, 불러오기 1.2초", catalog::DEFAULT.name, Device::Npu.label());
    assert!(rig.names().contains(&ready.as_str()), "{:?}", rig.names());
    rig.engine(Engine::Failed("파일이 손상되었습니다".to_owned()));
    rig.settle();
    assert!(rig.names().contains(&"모델을 불러오지 못했습니다, 파일이 손상되었습니다"));
}

#[test]
fn without_a_model_it_offers_the_first_one() {
    let mut rig = Rig::new(SHAPE, Engine::NoModel);
    rig.settle();
    let get = rig.names().iter().position(|name| name.starts_with("다운로드 ")).expect("the button is shown");
    let key = rig.screen.nodes()[get].key;
    assert!(rig.screen.perform(key, crate::screen::Gesture::Click, Time::from_millis(rig.now)));
    assert_eq!(rig.screen.take_orders(), [Order::Ask(Command::Download(catalog::DEFAULT))]);
}

#[test]
fn what_is_left_to_set_up_is_listed_until_it_is_done() {
    let mut rig = Rig::new(SHAPE, engine());
    let mut shown = |engine: Engine, keyboard, writer: bool| {
        let mut state = State::new(Settings::default());
        (state.engine, state.keyboard) = (engine, keyboard);
        state.model_mut(catalog::DEFAULT_WRITER).file.installed = writer;
        rig.send(Event::State(Box::new(state)));
        rig.settle();
        let has = |text: &str| rig.names().iter().any(|name| name.starts_with(text));
        (has(say::home::turn_on_keyboard()), has(say::models::tidy_title()))
    };
    // 모델을 받기 전에도 키보드는 켤 수 있다. 언어 모델은 받아쓸 수 있게 된 뒤에 권한다.
    assert_eq!(shown(Engine::NoModel, Setup::Off, false), (true, false));
    assert_eq!(shown(engine(), Setup::Off, false), (true, true));
    assert_eq!(shown(engine(), Setup::On, false), (true, true));
    assert_eq!(shown(engine(), Setup::Chosen, false), (false, true));
    assert_eq!(shown(engine(), Setup::Chosen, true), (false, false));
    assert_eq!(shown(engine(), Setup::Unsupported, true), (false, false));
}

#[test]
fn the_first_download_can_be_canceled() {
    let mut rig = Rig::new(SHAPE, Engine::NoModel);
    let mut cancel = |verifying| {
        let mut state = State::new(Settings::default());
        state.engine = Engine::NoModel;
        let transfer = Transfer { total_bytes: 100, waiting: Some(Wait::Free), verifying, ..Transfer::default() };
        state.model_mut(catalog::DEFAULT).file.transfer = Some(transfer);
        rig.send(Event::State(Box::new(state)));
        let key =
            rig.screen.nodes().iter().find(|placed| placed.node.name == "다운로드 취소").expect("it is shown").key;
        rig.screen.perform(key, crate::screen::Gesture::Click, Time::from_millis(rig.now));
        rig.screen.take_orders()
    };
    assert_eq!(cancel(false), [Order::Ask(Command::CancelDownload(catalog::DEFAULT))]);
    // 다 받은 파일을 확인하는 동안에는 멈추지 않는다.
    assert_eq!(cancel(true), []);
}

#[test]
fn the_newest_records_are_listed_and_open() {
    let mut rig = Rig::new(SHAPE, engine());
    let record = |ago: u64| Summary {
        id: FakeCalendar.now() - ago * 60_000,
        preview: format!("기록 {ago}"),
        ..Summary::default()
    };
    rig.send(Event::Records((1..9).map(record).collect()));
    rig.settle();
    let names = rig.names();
    let listed = names.iter().filter(|name| name.starts_with("기록 ")).count();
    assert_eq!(listed, RECENT);
    let key = rig.screen.nodes().iter().find(|placed| placed.node.name.starts_with("기록 1")).unwrap().key;
    assert!(rig.screen.perform(key, crate::screen::Gesture::Click, Time::from_millis(rig.now)));
    assert_eq!(rig.screen.page_name(), PageName::Record(record(1).id));
}
