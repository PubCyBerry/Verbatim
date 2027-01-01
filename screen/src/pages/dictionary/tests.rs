use verbatim_core::{ipc::Event, lessons::Lesson, phrases::Phrase, settings::Settings, state::State};

use super::*;
use crate::{
    Gesture, Next, PageName, Screen, Shape, Touch, TouchKind,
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
        [("사전", None), ("단어 추가", None), ("검색", None), ("Hexagon", Some("헥사곤, 핵사곤")), ("받아쓰기", None)]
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
    let entries = |count: u32| (0..count).map(|i| entry(&format!("단어 {i:03}."), &[])).collect::<Vec<_>>();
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
    assert!(has(&screen, "단어 049."));
}

#[test]
fn a_learned_word_is_forgotten_at_once_and_can_be_brought_back() {
    let lesson = Lesson::new("가운누리", "가온누리");
    let mut data = data(Vec::new());
    data.apply(&Event::Lessons(vec![lesson.clone()]));
    let mut page = Dictionary::default();
    let acts = page.act("forget", 0, &data, Time::ZERO);
    let forget = Command::ForgetLesson { wrong: lesson.wrong.clone(), right: lesson.right.clone() };
    assert_eq!(acts[0], Act::Do(Order::Ask(forget)));
    assert!(matches!(&acts[1], Act::Notice { undo: Some(Command::RestoreLesson(back)), .. } if *back == lesson));
    assert_eq!(page.act("forget", 1, &data, Time::ZERO), []);
}

fn names(screen: &Screen) -> Vec<String> {
    screen.nodes().iter().map(|placed| placed.node.name.clone()).collect()
}

fn mixed() -> (Screen, FakeStage) {
    let (mut screen, mut stage) = shown(vec![entry("Hexagon", &["헥사곤"]), entry("나루", &[])]);
    let mut state = State::new(Settings::default());
    // 자동 학습을 꺼도 이미 배운 것은 보고 지울 수 있다.
    state.settings.lessons = false;
    screen.apply(Event::State(Box::new(state)), Time::ZERO);
    screen.apply(Event::Lessons(vec![Lesson::new("가운누리", "가온누리")]), Time::ZERO);
    screen.apply(Event::Phrases(vec![Phrase { call: "집 주소".to_owned(), text: "가온시 12".to_owned() }]), Time::ZERO);
    screen.frame(Time::ZERO, &mut stage);
    (screen, stage)
}

fn press(screen: &mut Screen, stage: &mut FakeStage, name: &str) {
    let key = screen.nodes().iter().find(|placed| placed.node.name == name).unwrap_or_else(|| panic!("{name}")).key;
    assert!(screen.perform(key, Gesture::Click, Time::ZERO), "{name}");
    screen.frame(Time::ZERO, stage);
}

const ALL: [&str; 4] = ["Hexagon", "가온누리", "나루", "집 주소"];

#[test]
fn everything_is_in_one_list_and_can_be_narrowed_down() {
    let (mut screen, mut stage) = mixed();
    let listed =
        |screen: &Screen| names(screen).into_iter().filter(|name| ALL.contains(&name.as_str())).collect::<Vec<_>>();
    assert_eq!(listed(&screen), ALL);
    // 표시는 보이기만 하므로 화면 낭독기는 종류를 함께 읽는다.
    let value = |name: &str| screen.nodes().iter().find(|placed| placed.node.name == name).unwrap().node.value.clone();
    assert_eq!(value("가온누리").unwrap(), "가운누리, 자동 학습");
    assert_eq!(value("집 주소").unwrap(), "가온시 12, 단축어");
    for (only, kept) in [
        ("직접 추가", &["Hexagon", "나루"][..]),
        ("자동 학습", &["가온누리"]),
        ("단축어", &["집 주소"]),
        ("전체", &ALL),
    ] {
        press(&mut screen, &mut stage, only);
        assert_eq!(listed(&screen), kept, "{only}");
        // 꺼 두어 배운 단어가 쓰이지 않는 것은 그것만 볼 때 알린다.
        assert_eq!(names(&screen).contains(&"자동 학습이 꺼져 있습니다".to_owned()), only == "자동 학습");
        // 단축어만 보고 있으면 더하는 것도 단축어다.
        assert_eq!(names(&screen).contains(&"단축어 추가".to_owned()), only == "단축어");
    }
    // 고른 종류의 마지막 것이 없어지면 모두 보인다.
    press(&mut screen, &mut stage, "자동 학습");
    screen.apply(Event::Lessons(Vec::new()), Time::ZERO);
    screen.frame(Time::ZERO, &mut stage);
    assert_eq!(listed(&screen), ["Hexagon", "나루", "집 주소"]);
}

#[test]
fn one_kind_has_nothing_to_choose_from() {
    let (screen, _) = shown(vec![entry("Hexagon", &[])]);
    assert!(!names(&screen).contains(&"전체".to_owned()));
}

#[test]
fn words_wrong_spellings_and_texts_are_searched() {
    let (mut screen, mut stage) = mixed();
    let mut page = Dictionary::default();
    press(&mut screen, &mut stage, "검색");
    assert!(names(&screen).contains(&"검색 닫기".to_owned()) && !names(&screen).contains(&"단어 추가".to_owned()));
    let mut data = data(vec![entry("Hexagon", &["헥사곤"]), entry("나루", &[])]);
    data.apply(&Event::Lessons(vec![Lesson::new("가운누리", "가온누리")]));
    data.apply(&Event::Phrases(vec![Phrase { call: "집 주소".to_owned(), text: "가온시\n12".to_owned() }]));
    let mut found = |query: &str| {
        page.typed(Id::one("query"), query, &data);
        page.shown(&data).iter().map(|line| line.name.to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(found("hexa"), ["Hexagon"]);
    assert_eq!(found(" 헥사 "), ["Hexagon"]);
    assert_eq!(found("가운"), ["가온누리"]);
    assert_eq!(found("가온"), ["가온누리", "집 주소"]);
    assert_eq!(found("가온시 12"), ["집 주소"]);
    assert!(found("없는 말").is_empty());
}

#[test]
fn the_kind_already_chosen_does_not_swap_the_form() {
    let (mut screen, mut stage) = shown(Vec::new());
    screen.go(Act::Show(Window::Word(None)), Time::ZERO);
    screen.frame(Time::ZERO, &mut stage);
    let pick = |screen: &mut Screen, stage: &mut FakeStage, name: &str| {
        let chosen = |placed: &&crate::screen::Placed| placed.node.name == name && placed.node.on.is_some();
        let key = screen.nodes().iter().find(chosen).unwrap().key;
        screen.perform(key, Gesture::Click, Time::ZERO);
        screen.frame(Time::ZERO, stage);
    };
    for (name, title) in
        [("단어", "단어 추가"), ("단축어", "단축어 추가"), ("단축어", "단축어 추가"), ("단어", "단어 추가")]
    {
        pick(&mut screen, &mut stage, name);
        assert!(names(&screen).contains(&title.to_owned()), "{name}: {:?}", names(&screen));
    }
}

#[test]
fn keyboards_do_not_learn_what_is_searched() {
    let (mut screen, mut stage) = mixed();
    press(&mut screen, &mut stage, "검색");
    let fields: Vec<_> = screen.laid(Time::ZERO).iter().filter_map(|laid| laid.item.field.clone()).collect();
    assert!(fields.len() == 1 && fields[0].private);
}
