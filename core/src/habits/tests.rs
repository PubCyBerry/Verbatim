use super::*;
use crate::{
    import::Origin,
    speaker::SpeakerTurn,
    state::{Segment, SegmentState},
};

fn segment(id: i32, text: &str, speakers: &[i32]) -> Segment {
    let turn = |&speaker: &i32| SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 };
    let turns = speakers.iter().map(turn).collect();
    Segment { id, state: SegmentState::Done, text: text.to_owned(), turns, ..Segment::default() }
}

fn own(record: &Record) -> Option<Vec<&str>> {
    own_words(record).map(|words| words.into_iter().map(|segment| segment.text.as_str()).collect())
}

#[test]
fn only_what_the_user_said_is_counted() {
    let mut record = Record { segments: vec![segment(0, "하나", &[]), segment(1, "둘", &[1])], ..Record::default() };
    assert_eq!(own(&record), Some(vec!["하나", "둘"]));
    // 여럿이 말했고 누가 사용자인지 모른다.
    record.segments.extend([segment(2, "셋", &[2]), segment(3, "넷", &[1, 2])]);
    assert_eq!(own(&record), None);
    record.own = Some(2);
    assert_eq!(own(&record), Some(vec!["셋"]));
    // 음성 파일에는 다른 사람의 말이 있을 수 있다.
    record.file = Some(Origin::default());
    assert_eq!(own(&record), None);
}

#[test]
fn a_field_that_must_not_be_learned_gives_no_permit() {
    let permit = |input_type, ime_options| Permit::of(&Editor::from_editor(input_type, ime_options));
    assert!(permit(0x1, 0).is_some() && permit(0x4001, 0).is_some());
    // 비밀번호 셋, 이메일 둘, 주소, 제안을 막은 칸, 숫자, 숫자 비밀번호, 전화번호, 날짜, 키 입력만 받는 칸.
    for input_type in [0x81, 0x91, 0xe1, 0x21, 0xd1, 0x11, 0x8_0001, 0x2, 0x12, 0x3, 0x4, 0x0] {
        assert_eq!(permit(input_type, 0), None, "{input_type:#x}");
    }
    assert_eq!(permit(0x1, 0x0100_0000), None);
}

#[test]
fn nothing_is_counted_while_paused_and_a_newer_file_is_left_alone() {
    let habits = Habits::default();
    let permit = Permit::said_in_app();
    habits.pause(true);
    assert!(habits.hear(&permit, Source::App, 1, "받아쓴 글").is_empty() && habits.take_changed().is_none());
    habits.pause(false);
    habits.hear(&permit, Source::App, 1, "받아쓴 글");
    assert!(habits.take_changed().is_some() && habits.take_changed().is_none());
    habits.touch();
    assert!(habits.take_changed().is_some());

    let frozen = Habits::frozen(Key::fresh());
    frozen.hear(&permit, Source::App, 1, "받아쓴 글");
    assert!(frozen.take_changed().is_none());
    // 사용자가 지우라고 하면 새 파일도 지운다.
    frozen.clear(0);
    assert!(frozen.take_changed().is_some());
}

#[test]
fn words_do_not_come_back_when_they_are_forgotten_while_the_records_are_read() {
    let habits = Habits::default();
    let suggested = || {
        let mut out = Vec::new();
        habits.suggest(&Own::default(), "판교", "", &mut out);
        out.iter().any(|word| **word == *"판교역")
    };
    let turn = habits.take_back();
    habits.lend(turn, Lent::of(&["판교역에 가자"]));
    assert!(suggested());
    let turn = habits.take_back();
    habits.clear(1);
    habits.lend(turn, Lent::of(&["판교역에 가자"]));
    assert!(!suggested());
}
