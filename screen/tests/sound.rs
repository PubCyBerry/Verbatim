//! 녹음을 듣는 동안 화면이 앱에 시키는 일.

use verbatim_core::{
    ipc::{Command, Event},
    paint::Letters,
    play::Play,
    record::Record,
    speaker::SpeakerTurn,
    state::{Segment, SegmentState},
};
use verbatim_screen::{
    Act, Calendar, Id, Laid, Look, Mark, Order, PageName, Screen, Shape, Time, Touch, TouchKind,
    fake::{FakeCalendar, FakeStage},
    record,
    sample::{App, Case},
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

const STEP: Time = Time::from_millis(50);

struct Phone {
    screen: Screen,
    stage: FakeStage,
    app: App,
    now: Time,
    asked: Vec<Command>,
}

impl Phone {
    fn new(case: Case) -> Self {
        let mut phone = Self {
            screen: Screen::new(Box::new(FakeCalendar), SHAPE),
            stage: FakeStage::new(),
            app: App::new(case, FakeCalendar.now()),
            now: Time::ZERO,
            asked: Vec::new(),
        };
        phone.tell(phone.app.start());
        phone.wait(1_000);
        phone
    }

    fn date(&self) -> u64 {
        FakeCalendar.now() + self.now.as_millis() as u64
    }

    fn tell(&mut self, events: Vec<Event>) {
        events.into_iter().for_each(|event| self.screen.apply(event, self.now));
    }

    fn wait(&mut self, ms: u64) {
        let end = self.now + Time::from_millis(ms);
        while self.now < end {
            self.now += STEP;
            let events = self.app.tick(self.date());
            self.tell(events);
            self.screen.frame(self.now, &mut self.stage);
            for order in self.screen.take_orders() {
                let Order::Ask(command) = order else { continue };
                self.asked.push(command.clone());
                let events = self.app.ask(command, self.date());
                self.tell(events);
            }
        }
    }

    /// 앱이 답하지 않는 동안 화면만 움직인다.
    fn settle(&mut self) {
        for _ in 0..40 {
            self.now += STEP;
            self.screen.frame(self.now, &mut self.stage);
        }
    }

    /// 세로로 끌고, 멈춘 뒤에 뗀다.
    fn drag(&mut self, from: f32, to: f32) {
        let touch = |phone: &mut Self, kind, y| {
            phone.screen.touch(Touch { kind, pointer: 1, x: 180.0, y, at: phone.now });
            phone.now += STEP;
            phone.screen.frame(phone.now, &mut phone.stage);
        };
        touch(self, TouchKind::Down, from);
        (1..=20).for_each(|i| touch(self, TouchKind::Move, from + (to - from) * (i as f32 / 10.0).min(1.0)));
        touch(self, TouchKind::Up, to);
        self.settle();
    }

    fn go(&mut self, page: PageName) {
        self.screen.go(Act::Open(page), self.now);
        self.wait(1_000);
    }

    /// 가장 새로운 기록을 연다.
    fn open_newest(&mut self) -> u64 {
        let id = self.app.newest();
        self.screen.go(Act::Do(Order::Ask(Command::OpenRecord(id))), self.now);
        self.go(PageName::Record(id));
        self.asked.clear();
        id
    }

    fn find(&self, id: Id) -> Option<Laid<'_>> {
        self.screen.laid(self.now).into_iter().find(|laid| laid.front && laid.item.id == id)
    }

    fn tap(&mut self, id: Id) {
        let (x, y) = self.find(id).unwrap_or_else(|| panic!("no {id:?}")).rect.center();
        for kind in [TouchKind::Down, TouchKind::Up] {
            self.screen.touch(Touch { kind, pointer: 1, x, y, at: self.now });
            self.wait(50);
        }
    }

    /// 이제까지 듣기에 대해 시킨 일. 잊고 새로 센다.
    fn plays(&mut self) -> Vec<Play> {
        let play = |command| if let Command::Play(play) = command { Some(play) } else { None };
        std::mem::take(&mut self.asked).into_iter().filter_map(play).collect()
    }

    /// `id`에 그린 글.
    fn text(&self, id: Id) -> String {
        let laid = self.find(id).unwrap_or_else(|| panic!("no {id:?}"));
        let marks = match &laid.item.look {
            Look::Marks(marks) => marks.clone(),
            Look::Live(live) => record(|painter| live.draw(self.now, painter)),
        };
        let text = |letters: &Letters| String::from_utf16_lossy(letters.units());
        let glyphs =
            |mark: &Mark| if let Mark::Glyphs { text: letters, .. } = mark { Some(text(letters)) } else { None };
        marks.iter().filter_map(glyphs).collect::<Vec<_>>().join(" ")
    }
}

const PLAY: Id = Id::one("play");

#[test]
fn a_recording_is_heard_stopped_and_heard_on() {
    let mut phone = Phone::new(Case::Usual);
    let record = phone.open_newest();
    phone.tap(PLAY);
    assert_eq!(phone.plays(), [Play::From { record, at_ms: 0 }]);
    phone.wait(3_100);
    assert!(phone.text(PLAY).starts_with("0:03 /"), "{}", phone.text(PLAY));
    phone.tap(PLAY);
    assert_eq!(phone.plays(), [Play::Pause]);
    let stopped = phone.text(PLAY);
    phone.wait(3_000);
    assert_eq!(phone.text(PLAY), stopped);
    phone.tap(PLAY);
    assert_eq!(phone.plays(), [Play::Resume]);
}

#[test]
fn leaving_the_record_stops_the_sound_once() {
    let mut phone = Phone::new(Case::Usual);
    phone.open_newest();
    phone.tap(PLAY);
    phone.plays();
    phone.go(PageName::Settings);
    assert_eq!(phone.plays(), [Play::Stop]);
    phone.go(PageName::Home);
    assert_eq!(phone.plays(), []);
    // 멈춰 둔 것도 자리를 잊는다. 다시 열면 처음부터 듣는다.
    phone.open_newest();
    phone.tap(PLAY);
    phone.tap(PLAY);
    phone.plays();
    phone.go(PageName::Home);
    assert_eq!(phone.plays(), [Play::Stop]);
}

/// `id`인 구간의 글이 있는 자리.
fn words(phone: &Phone, segment: u64) -> f32 {
    phone.find(Id("read", segment << 12)).unwrap_or_else(|| panic!("segment {segment} is not shown")).rect.y
}

#[test]
fn the_words_stay_while_the_recording_starts_and_ends() {
    let mut phone = Phone::new(Case::Usual);
    phone.screen.go(Act::Open(PageName::Dictation), phone.now);
    phone.screen.go(Act::Do(Order::Ask(Command::Start { resume: false })), phone.now);
    phone.wait(4_000);
    let mut state = phone.app.snapshot();
    let mut show = |phone: &mut Phone, recording, taping, tape_ms| {
        (state.recording, state.taping) = (recording, taping);
        state.session.as_mut().unwrap().tape_ms = tape_ms;
        phone.tell(vec![Event::State(Box::new(state.clone()))]);
        phone.settle();
        words(phone, 0)
    };
    // 누른 직후, 적는 중, 말끝을 듣는 중, 마친 뒤.
    let places = [(true, false, 0), (true, true, 0), (false, true, 0), (false, false, 4_000)]
        .map(|(recording, taping, tape_ms)| show(&mut phone, recording, taping, tape_ms));
    assert!(places.iter().all(|&place| place == places[0]), "{places:?}");
    assert!(phone.find(PLAY).is_some());
}

/// 긴 기록. 화자를 나눴으면 구간마다 화자가 바뀐다.
fn talk(id: u64, split: bool) -> Record {
    let segment = |i: i32| Segment {
        id: i,
        state: SegmentState::Done,
        text: format!("{i}번째로 한 말입니다. 문단이 나뉘는지 보려고 조금 길게 적습니다."),
        started_at: id + i as u64 * 3_000,
        audio_ms: 2_500,
        turns: split.then(|| SpeakerTurn { speaker: i % 3 + 1, start_ms: 0, end_ms: 2_500 }).into_iter().collect(),
        ..Segment::default()
    };
    Record { id, tape_ms: 180_000, segments: (0..60).map(segment).collect(), ..Record::default() }
}

fn show(phone: &mut Phone, id: u64, split: bool) {
    phone.tell(vec![Event::Record(Box::new(talk(id, split)))]);
    phone.settle();
}

#[test]
fn the_top_of_the_page_stays_when_the_speakers_come() {
    let mut phone = Phone::new(Case::Usual);
    let id = FakeCalendar.now();
    show(&mut phone, id, false);
    phone.go(PageName::Record(id));
    let before = phone.find(PLAY).unwrap().rect.y;
    show(&mut phone, id, true);
    // 화자의 목록이 위에 생긴 만큼만 내려가고, 목록에 가려지지 않는다.
    assert_eq!(phone.find(PLAY).unwrap().rect.y - before, 56.0);
}

#[test]
fn what_was_being_read_stays_when_the_speakers_come() {
    let mut phone = Phone::new(Case::Usual);
    let id = FakeCalendar.now();
    show(&mut phone, id, false);
    phone.go(PageName::Record(id));
    for _ in 0..4 {
        phone.drag(600.0, 200.0);
    }
    // 머리의 아래에 걸쳐 있는 구간.
    let top = 24.0 + 60.0;
    let read = |phone: &Phone, segment: u64| phone.find(Id("read", segment << 12)).map(|laid| laid.rect);
    let reading = (0..60).find(|&i| read(&phone, i).is_some_and(|rect| rect.y <= top && rect.y + rect.h > top));
    let reading = reading.expect("the page is in the middle of the words");
    let before = read(&phone, reading).unwrap();
    show(&mut phone, id, true);
    let after = read(&phone, reading).expect("it is still shown");
    // 화자의 목록이 위에 생긴 만큼 내려가고, 문단이 새 줄에서 시작해 한 줄까지 더 옮겨 갈 수 있다.
    let moved = after.y - before.y;
    assert!((56.0..=56.0 + 32.0).contains(&moved), "{moved}");
}
