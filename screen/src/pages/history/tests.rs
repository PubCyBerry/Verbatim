use verbatim_core::{
    paint::{Bounds, LayerId, Letter, Pose, Ruler, Spot},
    record::Record,
    settings::Settings,
    state,
    state::{Session, State},
};

use super::*;
use crate::{
    Calendar, Gesture, Screen, Shape, Stage, Touch, TouchKind,
    fake::{FakeCalendar, FakeStage},
    mark::Mark,
    stage::Next,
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

const HOUR: u64 = 3_600_000;

fn ms(ms: u64) -> Time {
    Time::from_millis(ms)
}

fn summary(id: u64, preview: &str) -> Summary {
    Summary { id, preview: preview.to_owned(), audio_ms: 65_000, ..Summary::default() }
}

/// 한 시간마다 하나씩, 새것부터. 글은 한 줄인 것과 두 줄인 것이 섞여 있다.
fn records(count: u64) -> Vec<Summary> {
    let long = "다음 주 발표 자료는 목요일까지 만들고 그다음에 같이 보기로 해요.";
    let record = |i: u64| {
        summary(FakeCalendar.now() - i * HOUR, &format!("{i}번 {}", if i.is_multiple_of(3) { long } else { "네" }))
    };
    (0..count).map(record).collect()
}

struct Rig {
    screen: Screen,
    stage: FakeStage,
    now: u64,
}

impl Rig {
    fn new(records: Vec<Summary>) -> Self {
        let mut rig = Self { screen: Screen::new(Box::new(FakeCalendar), SHAPE), stage: FakeStage::new(), now: 0 };
        rig.send(Event::Records(records));
        rig.screen.go(Act::Open(PageName::History), ms(0));
        rig.settle();
        rig.screen.take_orders();
        rig
    }

    fn send(&mut self, event: Event) {
        self.screen.apply(event, ms(self.now));
    }

    fn settle(&mut self) {
        for _ in 0..3_000 {
            match self.screen.frame(ms(self.now), &mut self.stage) {
                Next::Vsync => self.now += 8,
                Next::At(at) => self.now = (at.as_millis() as u64).max(self.now + 1),
                Next::Rest => return,
            }
        }
        panic!("it never rests");
    }

    fn names(&self) -> Vec<String> {
        self.screen.nodes().iter().map(|placed| placed.node.name.clone()).collect()
    }

    /// `name`으로 시작하는 것의 가운데를 누른다.
    fn tap(&mut self, name: &str) {
        let found = self.screen.nodes().iter().find(|placed| placed.node.name.starts_with(name));
        let (x, y) = found.unwrap_or_else(|| panic!("no {name}: {:?}", self.names())).rect.center();
        for kind in [TouchKind::Down, TouchKind::Up] {
            self.screen.touch(Touch { kind, pointer: 0, x, y, at: ms(self.now) });
            self.now += 20;
        }
    }

    /// 화면에 보이는 글.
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
}

#[test]
fn records_are_grouped_by_day() {
    let rig = Rig::new(records(12));
    let names = rig.names();
    assert_eq!(&names[..4], ["기록", "검색", "오늘", &names[3]]);
    assert!(names[3].starts_with("0번 다음 주 발표 자료는") && names[3].ends_with(", 9:00, 1분 5초"), "{}", names[3]);
    // 지금은 9시이므로 열 번째 기록까지가 오늘이다.
    let yesterday = names.iter().position(|name| name == "어제").unwrap();
    assert!(names[yesterday - 1].starts_with("9번") && names[yesterday + 1].starts_with("10번"));
}

#[test]
fn a_row_tells_which_records_can_be_heard() {
    let now = FakeCalendar.now();
    let taped = Summary { taped: true, speakers: 3, again: true, audio_ms: 3_725_000, ..summary(now, "회의") };
    let file = Summary { taped: true, file: true, ..summary(now - 1, "파일") };
    for (scale, all) in [(1.0, true), (2.0, false)] {
        let mut rig = Rig::new(Vec::new());
        rig.stage = FakeStage { scale, ..FakeStage::new() };
        rig.send(Event::Records(vec![taped.clone(), file.clone()]));
        rig.settle();
        let row = |start: &str| rig.names().into_iter().find(|name| name.starts_with(start)).unwrap();
        assert!(row("회의,").ends_with(", 1시간 2분, 녹음, 화자 3명, 다시 받아씀"), "{}", row("회의,"));
        assert!(!row("파일,").contains("녹음"), "{}", row("파일,"));
        // 들어가지 않는 것은 뒤에서부터 빼고, 넘치게 그리지 않는다.
        let texts = rig.texts();
        assert!(texts.iter().any(|text| text == "녹음"), "{texts:?}");
        assert_eq!(texts.iter().any(|text| text == "다시 받아씀"), all, "{texts:?}");
    }
}

#[test]
fn a_long_list_makes_only_the_rows_near_the_screen() {
    let mut rig = Rig::new(records(3_000));
    let near = rig.names().len();
    assert!(near < 30, "{near} items");
    // 끝까지 던져도 층은 늘지 않는다.
    let layers = rig.stage.layers.len();
    for _ in 0..12 {
        for (kind, y) in
            [(TouchKind::Down, 700.0), (TouchKind::Move, 500.0), (TouchKind::Move, 100.0), (TouchKind::Up, 100.0)]
        {
            rig.now += 8;
            rig.screen.touch(Touch { kind, pointer: 0, x: 100.0, y, at: ms(rig.now) });
        }
        for _ in 0..20 {
            rig.now += 16;
            rig.screen.frame(ms(rig.now), &mut rig.stage);
            assert!(rig.stage.layers.len() < layers + 20);
        }
    }
    rig.settle();
    assert!(!rig.names().iter().any(|name| name.starts_with("0번")));
}

/// 글의 폭을 잰 횟수를 세는 [`Stage`].
struct Counting {
    stage: FakeStage,
    measured: usize,
}

impl Ruler for Counting {
    fn metrics(&mut self, face: Face) -> Metrics {
        self.stage.metrics(face)
    }

    fn widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>) {
        self.measured += 1;
        self.stage.widths(text, face, out);
    }

    fn block(&mut self, text: &Letters, width: f32, face: Face) -> Bounds {
        self.stage.block(text, width, face)
    }

    fn block_letter(&mut self, text: &Letters, width: f32, face: Face, at: (f32, f32)) -> Letter {
        self.stage.block_letter(text, width, face, at)
    }

    fn block_spots(&mut self, text: &Letters, width: f32, face: Face, range: Range<usize>, out: &mut Vec<Spot>) {
        self.stage.block_spots(text, width, face, range, out);
    }
}

impl Stage for Counting {
    fn draw(&mut self, id: LayerId, size: (f32, f32), bleed: f32, draw: &mut dyn FnMut(&mut dyn Painter)) {
        self.stage.draw(id, size, bleed, draw);
    }

    fn place(&mut self, id: LayerId, pose: Pose) {
        self.stage.place(id, pose);
    }

    fn flatten(&mut self, id: LayerId, on: bool) {
        self.stage.flatten(id, on);
    }

    fn holds(&mut self, id: LayerId) -> bool {
        self.stage.holds(id)
    }

    fn remove(&mut self, id: LayerId) {
        self.stage.remove(id);
    }
}

#[test]
fn most_rows_need_no_measuring() {
    let mut screen = Screen::new(Box::new(FakeCalendar), SHAPE);
    let mut stage = Counting { stage: FakeStage::new(), measured: 0 };
    // 폭 320에는 16 px 글자가 스무 자 들어간다. 스무 자 안팎인 글만 재어 봐야 안다.
    let long = |i: u64| "가".repeat(if i.is_multiple_of(100) { 20 } else { 5 + (i % 2) as usize * 60 });
    screen.apply(Event::Records((0..3_000).map(|i| summary(FakeCalendar.now() - i * HOUR, &long(i))).collect()), ms(0));
    screen.go(Act::Open(PageName::History), ms(0));
    screen.frame(ms(0), &mut stage);
    // 경계에 있는 줄 서른 개와, 보이는 줄의 글과 측정값.
    assert!((30..150).contains(&stage.measured), "{} texts were measured", stage.measured);
    let before = stage.measured;
    screen.apply(Event::Records((1..3_000).map(|i| summary(FakeCalendar.now() - i * HOUR, &long(i))).collect()), ms(0));
    screen.frame(ms(0), &mut stage);
    assert!(stage.measured - before < 40, "{} texts were measured again", stage.measured - before);
}

#[test]
fn the_number_of_lines_is_the_same_whether_it_was_measured() {
    let texts = ["네", "a b c", "안녕하세요 반갑습니다", "The quick brown fox jumps over the lazy dog", "สวัสดี"];
    let rows = texts.iter().map(|text| text.to_string()).chain((1..60).map(|n| "가 ".repeat(n)));
    let all: Vec<_> = rows.enumerate().map(|(i, text)| summary(FakeCalendar.now() - i as u64, &text)).collect();
    let mut rig = Rig::new(all.clone());
    let one = 32.0 + 24.0 + 4.0 + 16.0;
    for (i, summary) in all.iter().enumerate() {
        let mut widths = Vec::new();
        let text = summary.preview.trim();
        rig.stage.widths(&Letters::from(text), BODY, &mut widths);
        let lines = wrap(text, &widths, 320.0).len().min(MOST);
        rig.send(Event::Records(vec![summary.clone()]));
        rig.settle();
        let row = rig.screen.nodes().iter().find(|placed| placed.clicks && placed.rect.w > 300.0).unwrap();
        assert_eq!(row.rect.h, one + 24.0 * (lines - 1) as f32, "{i}: {text}");
    }
}

#[test]
fn a_long_preview_ends_with_dots_inside_its_width() {
    let rig = Rig::new(vec![summary(FakeCalendar.now(), &"아주 긴 글이 여기에 이어집니다. ".repeat(9))]);
    let texts = rig.texts();
    let dots = texts.iter().position(|text| text == "…").unwrap();
    let mut stage = FakeStage::new();
    let mut widths = Vec::new();
    stage.widths(&Letters::from(texts[dots - 1].as_str()), BODY, &mut widths);
    stage.widths(&Letters::from("…"), BODY, &mut widths);
    let wide: f32 = widths.iter().sum();
    assert!((280.0..=320.0).contains(&wide), "{wide}: {texts:?}");
}

#[test]
fn a_preview_written_backwards_ends_at_the_left() {
    let rig = Rig::new(vec![summary(FakeCalendar.now(), &"مرحبا بكم في الاجتماع ".repeat(9))]);
    let is_preview = |mark: &Mark| matches!(mark, Mark::Glyphs { text, .. } if text.leftward());
    let marks = rig.stage.picture().into_iter().find(|(_, marks)| marks.iter().any(is_preview)).unwrap().1;
    let glyphs = |mark| match mark {
        Mark::Glyphs { text, range, left, .. } => Some((text, range, left)),
        _ => None,
    };
    let marks: Vec<_> = marks.into_iter().filter_map(glyphs).collect();
    let mut stage = FakeStage::new();
    for (text, range, left) in &marks[..2] {
        let mut widths = Vec::new();
        stage.widths(text, BODY, &mut widths);
        assert_eq!(left + widths[range.clone()].iter().sum::<f32>(), OUT + 320.0);
    }
    // 말줄임표는 마지막 줄의 왼쪽에 붙는다.
    let (dots, _, left) = &marks[2];
    assert_eq!((dots, *left), (&Letters::from("…"), marks[1].2 - 16.0));
    assert!(*left >= OUT, "{left}");
}

#[test]
fn a_record_unfolds_and_the_current_one_can_be_continued() {
    let all = records(4);
    let (current, other) = (all[0].id, all[1].id);
    let mut rig = Rig::new(all);
    let session = Session { record: current, ..Session::default() };
    let state = State { session: Some(session), ..State::new(Settings::default()) };
    rig.send(Event::State(Box::new(state)));
    rig.settle();
    rig.tap("0번");
    assert_eq!((rig.screen.page_name(), rig.screen.take_orders()), (PageName::Dictation, vec![]));
    rig.settle();
    rig.screen.back(ms(rig.now));
    rig.settle();
    rig.tap("1번");
    assert_eq!(rig.screen.page_name(), PageName::Record(other));
    assert_eq!(rig.screen.take_orders(), [Order::Ask(Command::OpenRecord(other))]);
    // 내용이 오기 전에는 지우거나 바꾸지 못한다.
    rig.settle();
    let more = |rig: &Rig| rig.screen.nodes().iter().find(|placed| placed.node.name == "더 보기").unwrap().clone();
    assert!(!more(&rig).clicks && !more(&rig).node.enabled);
    rig.send(Event::Record(Box::new(Record { id: other, ..Record::default() })));
    rig.settle();
    assert!(more(&rig).clicks && more(&rig).node.enabled);
}

#[test]
fn a_record_changed_by_the_app_does_not_empty_the_one_being_read() {
    let all = records(3);
    let (read, changed) = (all[1].id, all[0].id);
    let mut rig = Rig::new(all);
    rig.tap("1번");
    rig.settle();
    let PageName::Record(open) = rig.screen.page_name() else { panic!("{:?}", rig.screen.page_name()) };
    let (read, changed) =
        if open == read { (read, changed) } else { (open, if open == changed { read } else { changed }) };
    let record = |id, text: &str| {
        let segment = state::Segment {
            state: state::SegmentState::Done,
            text: text.to_owned(),
            audio_ms: 1_000,
            ..Default::default()
        };
        Event::Record(Box::new(Record { id, segments: vec![segment], ..Record::default() }))
    };
    rig.send(record(read, "읽고 있는 글."));
    rig.settle();
    // 시켜 둔 "화자 다시 구분"가 다른 기록에서 끝났다.
    rig.send(record(changed, "다른 글."));
    rig.settle();
    let names: Vec<String> = rig.screen.nodes().iter().map(|placed| placed.node.name.clone()).collect();
    assert!(names.iter().any(|name| name.contains("읽고 있는 글")), "{names:?}");
    assert!(!names.iter().any(|name| name.contains("다른 글")), "{names:?}");
    let more = rig.screen.nodes().iter().find(|placed| placed.node.name == "더 보기").unwrap().clone();
    assert!(more.clicks && more.node.enabled);
}

#[test]
fn searching_shows_what_was_found_and_back_only_closes_it() {
    let all = records(30);
    let found = all[7].id;
    let mut rig = Rig::new(all);
    rig.tap("검색");
    rig.settle();
    let orders = rig.screen.take_orders();
    let Some(Order::Edit(Some(field))) = orders.last() else { panic!("{orders:?}") };
    assert_eq!((field.text.as_str(), field.opens), ("", true));
    assert!(rig.names().contains(&"검색 닫기".to_owned()) && rig.texts().contains(&"기록 검색".to_owned()));

    rig.screen.typed("발표", ms(rig.now));
    assert_eq!(rig.screen.take_orders(), [Order::Ask(Command::Search("발표".to_owned()))]);
    rig.settle();
    assert!(rig.names().iter().any(|name| name.starts_with("0번")), "the list stays until the answer comes");
    assert!(!rig.texts().contains(&"기록 검색".to_owned()));
    rig.send(Event::Found(vec![found]));
    rig.settle();
    let records = |rig: &Rig| rig.names().into_iter().filter(|name| name.contains("번 ")).count();
    assert_eq!(records(&rig), 1);
    rig.send(Event::Found(Vec::new()));
    rig.settle();
    assert!(rig.names().contains(&"검색 결과가 없습니다".to_owned()));

    // 뒤로 가기는 찾기만 닫는다.
    assert!(rig.screen.back(ms(rig.now)));
    rig.settle();
    assert_eq!(rig.screen.page_name(), PageName::History);
    assert!(records(&rig) > 5);
    assert_eq!(rig.screen.take_orders().last(), Some(&Order::Edit(None)));
    // 닫은 뒤에 늦게 온 답은 쓰지 않는다.
    rig.send(Event::Found(vec![found]));
    rig.settle();
    assert!(records(&rig) > 5);
    assert!(rig.screen.back(ms(rig.now)));
    assert_eq!(rig.screen.page_name(), PageName::Home);
}

#[test]
fn a_deleted_record_leaves_and_the_rows_below_come_up() {
    let mut all = records(9);
    let mut rig = Rig::new(all.clone());
    let place = |rig: &Rig, name: &str| {
        rig.screen.nodes().iter().find(|placed| placed.node.name.starts_with(name)).map(|placed| placed.rect.y)
    };
    let (second, third) = (place(&rig, "1번").unwrap(), place(&rig, "2번").unwrap());
    all.remove(1);
    rig.send(Event::Records(all));
    rig.settle();
    assert_eq!((place(&rig, "1번"), place(&rig, "2번")), (None, Some(second)));
    assert!(third > second);
}

/// 줄마다의 이름과 자리.
fn rows(rig: &Rig) -> Vec<(String, f32)> {
    rig.screen.nodes().iter().map(|placed| (placed.node.name.clone(), placed.rect.y)).collect()
}

/// 처음부터 `records`가 있던 화면과 같은지 본다.
fn is_as_if_opened_with(rig: &Rig, records: Vec<Summary>) {
    assert_eq!(rows(rig), rows(&Rig::new(records)));
}

#[test]
fn what_changed_under_another_page_is_there_when_the_list_comes_back() {
    let all = records(12);
    let mut longer = all.clone();
    longer.insert(0, summary(FakeCalendar.now() + 60_000, "방금 한 말"));
    // 앞의 것은 두는 기간이 지나 지워진 때다. 뒤의 것은 이어서 말해 한 줄이던 글이 두 줄이 된 때다.
    let shorter = all[..2].to_vec();
    let mut continued = all.clone();
    continued[1].preview = all[0].preview.clone();
    for (before, after) in
        [(Vec::new(), longer.clone()), (all.clone(), longer), (all.clone(), shorter), (all.clone(), continued)]
    {
        for page in [PageName::Dictation, PageName::Record(all[0].id)] {
            let mut rig = Rig::new(before.clone());
            rig.screen.go(Act::Open(page), ms(rig.now));
            rig.settle();
            rig.send(Event::Records(after.clone()));
            rig.settle();
            rig.screen.back(ms(rig.now));
            rig.settle();
            assert_eq!(rig.screen.page_name(), PageName::History);
            is_as_if_opened_with(&rig, after.clone());
        }
    }
}

#[test]
fn a_continued_record_gets_the_height_of_its_new_text() {
    let mut all = records(6);
    let mut rig = Rig::new(all.clone());
    all[1].preview = all[0].preview.clone();
    rig.send(Event::Records(all.clone()));
    rig.settle();
    is_as_if_opened_with(&rig, all);
}

#[test]
fn an_empty_list_says_so() {
    let rig = Rig::new(Vec::new());
    assert!(rig.names().contains(&"기록이 없습니다".to_owned()));
}

#[test]
#[ignore = "measures the speed"]
fn speed() {
    let all = records(3_000);
    let mut rig = Rig::new(all.clone());
    let mut time = |name: &str, run: &mut dyn FnMut(&mut Rig)| {
        let mut times: Vec<_> = (0..31)
            .map(|_| {
                let start = std::time::Instant::now();
                run(&mut rig);
                start.elapsed()
            })
            .collect();
        times.sort();
        println!("{name}: {:?}, longest {:?}", times[15], times[30]);
    };
    time("open", &mut |rig| {
        rig.screen.go(Act::Open(PageName::Home), ms(rig.now));
        rig.screen.go(Act::Open(PageName::History), ms(rig.now));
        rig.screen.frame(ms(rig.now), &mut rig.stage);
    });
    time("records changed", &mut |rig| {
        rig.send(Event::Records(all.clone()));
        rig.screen.frame(ms(rig.now), &mut rig.stage);
    });
    let mut at = 0;
    time("scroll one screen", &mut |rig| {
        at += 600;
        let y = 700.0 - (at % 600) as f32;
        rig.screen.touch(Touch { kind: TouchKind::Down, pointer: 0, x: 9.0, y, at: ms(rig.now) });
        rig.screen.touch(Touch { kind: TouchKind::Move, pointer: 0, x: 9.0, y: y - 20.0, at: ms(rig.now) });
        rig.screen.touch(Touch { kind: TouchKind::Move, pointer: 0, x: 9.0, y: y - 620.0, at: ms(rig.now) });
        rig.screen.touch(Touch { kind: TouchKind::Cancel, pointer: 0, x: 9.0, y, at: ms(rig.now) });
        rig.screen.frame(ms(rig.now), &mut rig.stage);
    });
}

/// `word`가 든 글이 있는 층의 가장 큰 불투명도.
fn strongest(rig: &Rig, word: &str) -> f32 {
    fn has(marks: &[Mark], word: &str) -> bool {
        marks.iter().any(|mark| match mark {
            Mark::Glyphs { text, .. } => String::from_utf16_lossy(text.units()).contains(word),
            Mark::Posed { marks, .. } => has(marks, word),
            _ => false,
        })
    }
    let shown = rig.stage.placed().into_iter().filter(|(_, marks)| has(marks, word));
    shown.map(|(pose, _)| pose.alpha).fold(0.0, f32::max)
}

#[test]
fn one_of_the_two_pages_can_always_be_seen() {
    let mut rig = Rig::new(records(12));
    let rows = |rig: &Rig| strongest(rig, "번 ");
    assert_eq!(rows(&rig), 1.0);
    rig.screen.go(Act::Open(PageName::Models), ms(rig.now));
    let mut least = f32::MAX;
    for _ in 0..40 {
        rig.screen.frame(ms(rig.now), &mut rig.stage);
        let (old, new) = (rows(&rig), strongest(&rig, "모델"));
        // 두 페이지를 겹쳐 그렸을 때 바탕이 가려지는 만큼.
        least = least.min(1.0 - (1.0 - old) * (1.0 - new));
        rig.now += 8;
    }
    assert!(least > 0.55, "{least}");
    assert_eq!(rows(&rig), 0.0);
}

#[test]
fn the_cursor_waits_until_the_search_is_spread_under_it() {
    let mut rig = Rig::new(records(12));
    rig.tap("검색");
    let start = rig.now;
    rig.screen.frame(ms(rig.now), &mut rig.stage);
    let orders = rig.screen.take_orders();
    let field = orders.iter().find_map(|order| if let Order::Edit(field) = order { field.clone() } else { None });
    let field = field.expect("the keyboard opens at once");
    assert_eq!(field.waits, crate::pages::finder::SPREADS);
    rig.now = start + crate::pages::finder::SPREADS.as_millis() as u64;
    rig.screen.frame(ms(rig.now), &mut rig.stage);
    let surface = rig.screen.colors().surface;
    let left = rig.stage.placed().into_iter().flat_map(|(pose, marks)| marks.into_iter().map(move |mark| (pose, mark)));
    let left = left.filter_map(|(pose, mark)| match mark {
        Mark::Fill { rect, color, .. } if color == surface && rect.h == field.rect.h => Some(pose.x + rect.x),
        _ => None,
    });
    let left = left.fold(f32::MAX, f32::min);
    assert!(left <= field.rect.x, "{left} is right of {}", field.rect.x);
}

#[test]
fn the_search_hides_the_title_while_it_folds() {
    let mut rig = Rig::new(records(3));
    rig.tap("검색");
    rig.settle();
    rig.tap("검색 닫기");
    rig.screen.frame(ms(rig.now), &mut rig.stage);
    rig.now += 16;
    rig.screen.frame(ms(rig.now), &mut rig.stage);
    let surface = rig.screen.colors().surface;
    let (mut title, mut field) = (None, None);
    for (index, mark) in rig.stage.placed().into_iter().flat_map(|(_, marks)| marks).enumerate() {
        match mark {
            Mark::Glyphs { text, .. } if text.units() == "기록".encode_utf16().collect::<Vec<_>>() => {
                title = title.or(Some(index));
            }
            Mark::Fill { rect, color, .. } if color == surface && rect.w > 200.0 => field = Some(index),
            _ => {}
        }
    }
    assert!(title.expect("the title comes back") < field.expect("the field is still there"));
}

#[test]
fn the_bar_fades_when_the_keyboard_opens() {
    let mut rig = Rig::new(records(3));
    let tabs = |rig: &Rig| strongest(rig, "사전");
    assert_eq!(tabs(&rig), 1.0);
    for (typing, end) in [(true, 0.0), (false, 1.0)] {
        rig.screen.resize(Shape { typing, ..SHAPE }, ms(rig.now));
        rig.screen.frame(ms(rig.now), &mut rig.stage);
        rig.now += 40;
        rig.screen.frame(ms(rig.now), &mut rig.stage);
        assert!((0.05..0.95).contains(&tabs(&rig)), "typing: {typing}, {}", tabs(&rig));
        rig.settle();
        assert_eq!(tabs(&rig), end);
    }
}

#[test]
fn a_list_that_got_shorter_than_the_scrolled_place_shows_its_end() {
    let all = records(60);
    for covered in [true, false] {
        let mut rig = Rig::new(all.clone());
        for _ in 0..40 {
            for (kind, y) in [(TouchKind::Down, 700.0), (TouchKind::Move, 100.0), (TouchKind::Up, 100.0)] {
                rig.screen.touch(Touch { kind, pointer: 0, x: 180.0, y, at: ms(rig.now) });
                rig.now += 16;
            }
            rig.settle();
        }
        assert!(rig.names().iter().any(|name| name.contains("59번")));
        if covered {
            rig.screen.go(Act::Open(PageName::Dictation), ms(rig.now));
            rig.settle();
        }
        rig.send(Event::Records(all[..30].to_vec()));
        rig.settle();
        if covered {
            rig.screen.back(ms(rig.now));
            rig.settle();
        }
        assert!(rig.names().iter().any(|name| name.contains("29번")), "{:?}", rig.names());
    }
}

#[test]
fn a_search_is_asked_again_when_the_list_comes_back() {
    let all = records(30);
    let found = all[7].id;
    let mut rig = Rig::new(all);
    let asked = |rig: &mut Rig| {
        let orders = rig.screen.take_orders();
        orders.into_iter().filter(|order| matches!(order, Order::Ask(Command::Search(_)))).collect::<Vec<_>>()
    };
    let cover = |rig: &mut Rig| {
        rig.screen.go(Act::Open(PageName::Dictation), ms(rig.now));
        rig.settle();
    };
    let uncover = |rig: &mut Rig| {
        rig.screen.back(ms(rig.now));
        rig.settle();
    };
    cover(&mut rig);
    uncover(&mut rig);
    assert_eq!(asked(&mut rig), [], "nothing is searched for");

    rig.tap("검색");
    rig.settle();
    rig.screen.typed("발표", ms(rig.now));
    let search = [Order::Ask(Command::Search("발표".to_owned()))];
    assert_eq!(asked(&mut rig), search);
    // 답이 오기 전에 다른 페이지를 열었다.
    cover(&mut rig);
    rig.send(Event::Found(vec![found]));
    uncover(&mut rig);
    assert_eq!(asked(&mut rig), search);
    rig.send(Event::Found(vec![found]));
    rig.settle();
    assert_eq!(rig.names().iter().filter(|name| name.contains("번 ")).count(), 1);
}

#[test]
fn holding_a_record_offers_what_can_be_done_without_opening_it() {
    let all = records(5);
    let id = all[2].id;
    let mut rig = Rig::new(all);
    let row = rig.screen.nodes().iter().find(|placed| placed.node.name.starts_with("2번")).unwrap().clone();
    assert!(row.holds);
    assert!(rig.screen.perform(row.key, Gesture::Hold, ms(rig.now)));
    rig.settle();
    // 기록을 다 읽을 때까지 창을 열지 않는다. 먼저 열면 줄이 뒤늦게 하나씩 들어온다.
    assert_ne!(rig.screen.title(), "이 기록");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::OpenRecord(id))));
    rig.send(Event::Record(Box::new(Record { id, ..Record::default() })));
    rig.settle();
    assert_eq!(rig.screen.title(), "이 기록");
    // 지우면 목록에 남는다.
    rig.tap("기록 삭제");
    assert!(rig.screen.take_orders().contains(&Order::Ask(Command::DeleteRecord(id))));
    rig.now += 300;
    rig.screen.frame(ms(rig.now), &mut rig.stage);
    let told = |placed: &crate::Placed| placed.node.name.contains("기록을 삭제했습니다");
    assert!(rig.screen.nodes().iter().any(told));
    rig.settle();
    assert_eq!(rig.screen.page_name(), PageName::History);
}
