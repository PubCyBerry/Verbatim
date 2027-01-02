//! 녹음을 듣고 음성 파일을 받아쓰는 동안 화면이 앱에 시키는 일.

use verbatim_core::{
    catalog,
    import::{Importing, Step},
    ipc::{Command, Event},
    paint::Letters,
    play::Play,
    record::Record,
    speaker::SpeakerTurn,
    state::{Segment, SegmentState, State},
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

    /// 들린 말이 없다고 알리는 글.
    fn notice(&self) -> Option<String> {
        let laid = self.screen.laid(self.now);
        let names = laid.iter().filter_map(|laid| laid.item.node.as_ref()).map(|node| node.name.clone());
        names.into_iter().find(|name| name.contains("인식된 음성이 없습니다"))
    }
}

const PLAY: Id = Id::one("play");
/// 사람의 줄과 그 위아래의 빈 곳을 더한 높이.
const PEOPLE: f32 = 108.0;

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

#[test]
fn a_picked_file_opens_its_record_and_shows_how_far_it_is() {
    let mut phone = Phone::new(Case::Usual);
    phone.tap(Id::one("import"));
    assert!(phone.asked.contains(&Command::PickFile));
    let record = phone.app.newest();
    phone.wait(1_000);
    assert!(phone.asked.contains(&Command::OpenRecord(record)));
    assert!(phone.text(Id::one("importing")).contains("가져오는 중"));
    assert!(phone.find(Id::one("stop-import")).is_some(), "it can be stopped while it is copied");
    phone.wait(5_000);
    assert!(phone.text(Id::one("importing")).contains("화자 구분은 마지막에 진행됩니다"));
    // 홈에서도 진행을 보고 돌아올 수 있다.
    phone.go(PageName::Home);
    assert!(phone.text(Id::one("import")).starts_with("받아쓰는 중 "));
    phone.tap(Id::one("import"));
    phone.wait(1_000);
    assert!(phone.find(Id::one("importing")).is_some());
    phone.wait(5_000);
    assert!(phone.find(PLAY).is_some(), "the file is heard after it is transcribed");
    assert!(phone.find(Id::one("until")).is_none());
}

/// 앱은 파일을 고른 순간에 기록의 번호를 정하고 다 받아쓸 때까지 같은 번호를 보낸다.
#[test]
fn a_file_with_a_number_from_the_start_stays_in_view() {
    let mut phone = Phone::new(Case::Usual);
    let id = FakeCalendar.now();
    let mut state = phone.app.snapshot();
    for step in [Step::Copying, Step::Writing] {
        state.importing = Some(Importing { record: id, step, ..Importing::default() });
        phone.tell(vec![
            Event::Record(Box::new(Record { id, ..Record::default() })),
            Event::State(Box::new(state.clone())),
        ]);
        phone.settle();
        assert!(phone.find(Id::one("importing")).is_some(), "{step:?}");
    }
}

#[test]
fn a_stopped_file_says_how_far_it_was_read() {
    let mut phone = Phone::new(Case::Importing);
    phone.open_newest();
    phone.wait(4_000);
    phone.tap(Id::one("stop-import"));
    phone.wait(1_000);
    assert!(phone.asked.contains(&Command::StopImport));
    assert!(phone.text(Id::one("until")).ends_with("까지 완료"));
    assert_eq!(phone.notice(), None);
}

#[test]
fn a_file_without_words_goes_back_and_tells_why() {
    for stopped in [false, true] {
        let mut phone = Phone::new(Case::Usual);
        let id = FakeCalendar.now();
        let mut state = phone.app.snapshot();
        state.importing = Some(Importing { record: id, step: Step::Writing, ..Importing::default() });
        let open = Record { id, ..Record::default() };
        phone.tell(vec![Event::State(Box::new(state.clone()))]);
        phone.screen.frame(phone.now, &mut phone.stage);
        phone.tell(vec![Event::Record(Box::new(open))]);
        phone.now += Time::from_secs(1);
        phone.screen.frame(phone.now, &mut phone.stage);
        assert!(phone.find(Id::one("importing")).is_some());
        if stopped {
            phone.tap(Id::one("stop-import"));
        }
        state.importing = None;
        phone.tell(vec![Event::State(Box::new(state))]);
        phone.now += Time::from_secs(1);
        phone.screen.frame(phone.now, &mut phone.stage);
        assert!(phone.find(Id::one("import")).is_some(), "it is home again");
        // 스스로 멈췄으면 까닭을 안다.
        assert_eq!(phone.notice().is_some(), !stopped);
    }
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

/// 음성 파일의 기록. 구간마다 화자가 바뀐다.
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
    // 다 받아쓴 뒤에는 소리가 남아 소리 줄의 높이가 그대로다.
    let tape_ms = if split { 180_000 } else { 0 };
    Record { id, tape_ms, segments: (0..60).map(segment).collect(), ..Record::default() }
}

/// 기록을 먼저, 상태를 그다음에 보낸다. 앱이 보내는 차례다.
fn show(phone: &mut Phone, id: u64, state: &State, split: bool) {
    phone.tell(vec![Event::Record(Box::new(talk(id, split))), Event::State(Box::new(state.clone()))]);
    phone.settle();
}

#[test]
fn the_top_of_the_page_stays_when_the_speakers_come() {
    let mut phone = Phone::new(Case::Usual);
    let id = FakeCalendar.now();
    let mut state = phone.app.snapshot();
    state.importing = Some(Importing { record: id, step: Step::Splitting, ..Importing::default() });
    show(&mut phone, id, &state, false);
    show(&mut phone, id, &state, false);
    let before = phone.find(Id::one("importing")).unwrap().rect.y;
    state.importing = None;
    show(&mut phone, id, &state, true);
    // 사람의 줄이 위에 생긴 만큼만 내려가고, 그 줄과 겹치지 않는다.
    assert_eq!(phone.find(PLAY).unwrap().rect.y - before, PEOPLE);
    // 글자 크기를 바꿔도 가려지지 않는다.
    for text in [2.0, 1.0] {
        phone.stage.scale = text;
        phone.screen.resize(Shape { dark: text > 1.0, ..SHAPE }, phone.now);
        phone.settle();
        let list = phone.find(Id::one("people")).unwrap().rect;
        let play = phone.find(PLAY).unwrap().rect;
        assert!(play.y >= list.y + list.h, "{text}: {play:?} is over {list:?}");
    }
}

#[test]
fn what_was_being_read_stays_when_the_speakers_come() {
    let mut phone = Phone::new(Case::Usual);
    let id = FakeCalendar.now();
    let mut state = phone.app.snapshot();
    state.importing = Some(Importing { record: id, step: Step::Splitting, ..Importing::default() });
    show(&mut phone, id, &state, false);
    show(&mut phone, id, &state, false);
    for _ in 0..4 {
        phone.drag(600.0, 200.0);
    }
    // 머리의 아래에서 가장 위에 보이는 구간.
    let top = 24.0 + 60.0;
    let read = |phone: &Phone, segment: u64| phone.find(Id("read", segment << 12)).map(|laid| laid.rect);
    let reading = (0..60).find(|&i| read(&phone, i).is_some_and(|rect| rect.y + rect.h > top));
    let reading = reading.expect("the page is in the middle of the words");
    let before = read(&phone, reading).unwrap();
    state.importing = None;
    show(&mut phone, id, &state, true);
    let after = read(&phone, reading).expect("it is still shown");
    // 사람의 줄이 위에 생겨도 읽던 자리에 있다. 문단이 새 줄에서 시작해 한 줄까지 옮겨 갈 수 있다.
    let moved = after.y - before.y;
    assert!((0.0..=32.0).contains(&moved), "{moved}");
}

#[test]
fn a_recording_is_transcribed_again_and_compared_with_the_first() {
    let importing = Id::one("importing");
    let before = Id::one("before");
    let mut phone = Phone::new(Case::Usual);
    let old = phone.open_newest();
    phone.tap(Id::one("again"));
    phone.wait(1_000);
    phone.tap(Id::one("again"));
    phone.wait(3_000);
    let again = Command::TranscribeAgain { record: old, model: catalog::DEFAULT };
    assert!(phone.asked.contains(&again), "{:?}", phone.asked);
    let new = phone.app.newest();
    assert_ne!(new, old);
    assert!(phone.text(importing).starts_with("다시 받아쓰는 중"), "{}", phone.text(importing));
    phone.wait(12_000);
    assert!(phone.text(PLAY).starts_with("듣기"), "{}", phone.text(PLAY));
    phone.asked.clear();
    phone.tap(before);
    phone.wait(1_000);
    assert_eq!(phone.asked, [Command::OpenRecord(old)]);
    assert!(phone.find(before).is_none() && phone.find(PLAY).is_some());
    // 뒤로 가면 견주던 기록으로 돌아온다.
    assert!(phone.screen.back(phone.now));
    phone.wait(1_000);
    assert_eq!(phone.asked.last(), Some(&Command::OpenRecord(new)));
    assert!(phone.find(before).is_some());
    // 앞의 기록을 지우면 갈 곳이 없다.
    phone.screen.go(Act::Do(Order::Ask(Command::DeleteRecord(old))), phone.now);
    phone.wait(1_000);
    assert!(phone.find(before).is_none() && phone.find(PLAY).is_some());
}

/// 위에 다른 기록을 열었다가 닫으면 아래의 기록이 비지 않고 바로 보인다.
#[test]
fn a_record_is_shown_at_once_when_the_one_above_it_closes() {
    let mut phone = Phone::new(Case::Again);
    let new = phone.open_newest();
    let (before, more, delete) = (Id::one("before"), Id::one("more"), Id::one("delete"));
    let whole = |phone: &Phone| (phone.text(PLAY), phone.find(Id("read", 0)).map(|laid| laid.rect));
    let shown = whole(&phone);
    assert!(shown.1.is_some());
    // 앱이 답하지 않아도 한 장면도 비지 않는다.
    let comes_back = |phone: &mut Phone| {
        for _ in 0..40 {
            phone.now += STEP;
            phone.screen.frame(phone.now, &mut phone.stage);
            let laid = phone.screen.laid(phone.now);
            assert!(laid.iter().any(|laid| laid.front && laid.item.id == Id("read", 0)));
        }
        assert_eq!(phone.screen.page_name(), PageName::Record(new));
        let (sound, words) = whole(phone);
        // 앞의 기록을 지웠으면 그리로 가는 줄이 없어진 만큼 글이 올라온다.
        let gone = if phone.find(before).is_none() { 44.0 } else { 0.0 };
        assert_eq!((sound, words.map(|rect| rect.y + gone)), (shown.0.clone(), shown.1.map(|rect| rect.y)));
    };
    // 듣고 있던 소리는 떠날 때 멈추고, 돌아와도 처음 모습이다.
    phone.tap(PLAY);
    phone.wait(1_000);
    phone.plays();
    phone.tap(before);
    phone.wait(1_000);
    assert_eq!(phone.plays(), [Play::Stop]);
    assert!(phone.find(before).is_none());
    assert!(phone.screen.back(phone.now));
    comes_back(&mut phone);
    phone.wait(1_000);
    assert_eq!(whole(&phone), shown);

    // 위의 기록을 지워서 닫는다.
    phone.tap(before);
    phone.wait(1_000);
    phone.tap(more);
    phone.wait(1_000);
    phone.tap(delete);
    comes_back(&mut phone);
    phone.wait(1_000);
    assert!(phone.find(before).is_none(), "the first record is gone");
    let (sound, words) = whole(&phone);
    assert_eq!((sound, words.map(|rect| rect.y + 44.0)), (shown.0, shown.1.map(|rect| rect.y)));
}
