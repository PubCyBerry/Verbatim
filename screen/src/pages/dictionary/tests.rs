use verbatim_core::{ipc::Event, lessons::Lesson, settings::Settings, state::State};

use super::*;
use crate::{
    Next, PageName, Screen, Shape, Touch, TouchKind,
    fake::{FakeCalendar, FakeStage},
};

const SHAPE: Shape = Shape {
    width: 360.0,
    height: 800.0,
    density: 1.0,
    insets: [24.0, 0.0, 16.0, 0.0],
    typing: false,
    dark: false,
    reduced: true,
};

fn entry(word: &str, heard: &[&str]) -> Entry {
    Entry { word: word.to_owned(), heard: heard.iter().map(|&heard| heard.to_owned()).collect() }
}

fn data(entries: Vec<Entry>) -> Data {
    let mut data = Data::new(Box::new(FakeCalendar));
    data.apply(&Event::Dictionary(entries));
    data
}

fn shown(entries: Vec<Entry>) -> (Screen, FakeStage) {
    let (mut screen, mut stage) = (Screen::new(Box::new(FakeCalendar), SHAPE), FakeStage::new());
    screen.apply(Event::Dictionary(entries), Time::ZERO);
    screen.go(Act::Open(PageName::Dictionary), Time::ZERO);
    assert_eq!(screen.frame(Time::ZERO, &mut stage), Next::Rest);
    (screen, stage)
}

#[test]
fn words_are_listed_with_what_they_were_heard_as() {
    let (screen, _) = shown(vec![entry("Hexagon", &["헥사곤", "핵사곤"]), entry("받아쓰기", &[])]);
    // 그 뒤는 아래의 막대다.
    let nodes: Vec<_> =
        screen.nodes()[..5].iter().map(|placed| (placed.node.name.as_str(), placed.node.value.as_deref())).collect();
    assert_eq!(
        nodes,
        [
            ("사전", None),
            ("추가한 단어", None),
            ("단어 추가", None),
            ("Hexagon", Some("헥사곤, 핵사곤")),
            ("받아쓰기", None)
        ]
    );
    let heights: Vec<_> = screen.nodes()[3..5].iter().map(|placed| placed.rect.h).collect();
    // 줄의 아래에 긋는 선은 줄의 높이에 더한다.
    assert_eq!(heights, [32.0 + 24.0 + 20.0 + 1.0, 32.0 + 24.0]);
}

#[test]
fn an_empty_dictionary_says_what_it_is_for() {
    let (screen, _) = shown(Vec::new());
    assert!(screen.nodes().iter().any(|placed| placed.node.name.starts_with("이름이나 전문 용어를")));
}

#[test]
fn a_long_dictionary_makes_only_the_rows_near_the_screen() {
    let (screen, _) = shown((0..2_000).map(|i| entry(&format!("단어 {i}"), &[])).collect());
    // 단어 말고 묶음의 제목과 버튼, 안내가 더 있다.
    assert!(screen.nodes().len() < 36);
}

#[test]
fn a_new_word_is_saved_only_when_it_is_written() {
    let mut form = WordForm::new(None, &data(Vec::new()));
    assert_eq!((form.title(), form.act("save")), ("단어 추가", vec![]));
    form.typed(WORD, " Hexagon ");
    form.typed(HEARD, "헥사곤, , 핵사곤 ");
    assert_eq!(form.submitted(WORD), [Act::Focus(HEARD)]);
    let saved = Command::SaveWord { word: None, entry: entry("Hexagon", &["헥사곤", "핵사곤"]) };
    assert_eq!(form.submitted(HEARD), [Act::Do(Order::Ask(saved)), Act::Back]);
    assert_eq!(form.act("delete"), []);
}

#[test]
fn a_known_word_can_be_changed_or_removed() {
    let mut form = WordForm::new(Some("Hexagon".to_owned()), &data(vec![entry("Hexagon", &["헥사곤"])]));
    assert_eq!((form.title(), form.word.as_str(), form.heard.as_str()), ("단어 편집", "Hexagon", "헥사곤"));
    form.typed(WORD, "Hexagon NPU");
    let word = Some("Hexagon".to_owned());
    let saved = Command::SaveWord { word: word.clone(), entry: entry("Hexagon NPU", &["헥사곤"]) };
    assert_eq!(form.act("save")[0], Act::Do(Order::Ask(saved)));
    // 되돌리면 창에서 고치던 단어가 아니라 있던 단어가 돌아온다.
    let undo = Command::SaveWord { word: None, entry: entry("Hexagon", &["헥사곤"]) };
    let delete = Act::Do(Order::Ask(Command::DeleteWord("Hexagon".to_owned())));
    let notice = Act::Notice { text: "단어를 삭제했습니다".to_owned(), undo: Some(undo) };
    assert_eq!(form.act("delete"), [delete, Act::Back, notice]);
}

#[test]
fn a_dictionary_that_got_shorter_than_the_scrolled_place_shows_its_end() {
    let entries = |count: u32| (0..count).map(|i| entry(&format!("단어 {i}."), &[])).collect::<Vec<_>>();
    let (mut screen, mut stage) = shown(entries(200));
    let mut now = 0;
    for _ in 0..100 {
        for (kind, y) in [(TouchKind::Down, 700.0), (TouchKind::Move, 100.0), (TouchKind::Up, 100.0)] {
            screen.touch(Touch { kind, pointer: 0, x: 180.0, y, at: Time::from_millis(now) });
            now += 200;
        }
        screen.frame(Time::from_millis(now), &mut stage);
        now += 5_000;
        screen.frame(Time::from_millis(now), &mut stage);
    }
    let has = |screen: &Screen, word: &str| screen.nodes().iter().any(|placed| placed.node.name == word);
    assert!(has(&screen, "단어 199."));
    screen.apply(Event::Dictionary(entries(50)), Time::from_millis(now));
    screen.frame(Time::from_millis(now), &mut stage);
    assert!(has(&screen, "단어 49."));
}

#[test]
fn a_learned_word_is_forgotten_at_once_and_can_be_brought_back() {
    let lesson = Lesson::new("가운누리", "가온누리");
    let mut data = data(Vec::new());
    data.apply(&Event::Lessons(vec![lesson.clone()]));
    let mut page = Dictionary;
    let acts = page.act("forget", 0, &data, Time::ZERO);
    let forget = Command::ForgetLesson { wrong: lesson.wrong.clone(), right: lesson.right.clone() };
    assert_eq!(acts[0], Act::Do(Order::Ask(forget)));
    assert!(matches!(&acts[1], Act::Notice { undo: Some(Command::RestoreLesson(back)), .. } if *back == lesson));
    assert_eq!(page.act("forget", 1, &data, Time::ZERO), []);
}

/// 배운 것이 없으면 묶음도 없다. 자동 학습을 꺼도 이미 배운 것은 보고 지울 수 있다.
#[test]
fn learned_words_are_listed_apart_from_the_added_ones() {
    let (mut screen, mut stage) = shown(vec![entry("Hexagon", &[])]);
    let names = |screen: &Screen| screen.nodes().iter().map(|placed| placed.node.name.clone()).collect::<Vec<_>>();
    assert!(!names(&screen).contains(&"자동 학습된 단어".to_owned()));
    let mut state = State::new(Settings::default());
    state.settings.lessons = false;
    screen.apply(Event::State(Box::new(state)), Time::ZERO);
    screen.apply(Event::Lessons(vec![Lesson::new("가운누리", "가온누리")]), Time::ZERO);
    screen.frame(Time::ZERO, &mut stage);
    let names = names(&screen);
    let at = |name: &str| names.iter().position(|other| other == name).unwrap_or_else(|| panic!("{name}: {names:?}"));
    let order = ["추가한 단어", "Hexagon", "자동 학습된 단어", "가온누리", "가온누리 삭제", "단축어"].map(at);
    assert!(order.is_sorted(), "{names:?}");
}
