//! 언어를 바꿔 같은 말을 다시 받아쓴 글로 바꾸는 것.

use super::{marks::Marks, spacing::Around, *};

fn done(id: i32, text: &str) -> Segment {
    let state = if text.is_empty() { SegmentState::Empty } else { SegmentState::Done };
    Segment { id, state, text: text.to_owned(), ..Segment::default() }
}

fn chat() -> Field {
    Field { lines: true, ..Field::default() }
}

fn say(before: &str, field: Field, said: &[&str]) -> Typing {
    let mut typing = Typing::new(Around { before: before.to_owned(), ..Around::default() }, field, 3);
    for (id, text) in (3..).zip(said) {
        typing.update(&done(id, text));
    }
    typing
}

fn again(typing: &Typing, said: &[&str]) -> Option<(String, String, Option<char>)> {
    let segments: Vec<_> = (3..).zip(said).map(|(id, text)| done(id, text)).collect();
    typing.again(&segments).map(|(swap, held)| (swap.from, swap.to, held))
}

#[test]
fn everything_said_is_taken_again() {
    let typing = say("", chat(), &["See you at three.", "Bring the book."]);
    let (from, to, held) = again(&typing, &["세 시에 만나요.", "책을 가져오세요."]).unwrap();
    assert_eq!((from.as_str(), to.as_str()), ("See you at three. Bring the book.", "세 시에 만나요. 책을 가져오세요."));
    assert_eq!(held, None);
}

#[test]
fn the_text_before_it_is_kept_apart() {
    let typing = say("먼저 쓴 글.", chat(), &["Hello."]);
    let (from, to, _) = again(&typing, &["안녕하세요."]).unwrap();
    assert_eq!((from.as_str(), to.as_str()), (" Hello.", " 안녕하세요."));
}

#[test]
fn the_last_stop_is_held_as_the_field_wants() {
    let field = Field { drops_stop: true, ..chat() };
    let typing = say("", field, &["Hello."]);
    let (from, to, held) = again(&typing, &["안녕하세요."]).unwrap();
    assert_eq!((from.as_str(), to.as_str(), held), ("Hello", "안녕하세요", Some('.')));
    let field = Field { marks: Marks::ENDS, ..chat() };
    let (_, to, _) = again(&say("", field, &["Yes! Please."]), &["네! 주세요."]).unwrap();
    assert_eq!(to, "네 주세요");
}

#[test]
fn a_part_that_was_silent_in_one_language_may_speak_in_the_other() {
    let typing = say("", chat(), &["Hello.", ""]);
    assert_eq!(again(&typing, &["안녕하세요.", "반갑습니다."]).unwrap().1, "안녕하세요. 반갑습니다.");
    assert_eq!(again(&typing, &["", ""]), None, "nothing is erased");
}

#[test]
fn text_touched_by_hand_is_left_alone() {
    let mut typed = say("", chat(), &["Hello."]);
    typed.hand("a", true);
    assert_eq!(typed.whole_from(), None);
    let mut moved = say("", chat(), &["Hello."]);
    moved.moved("Hello. a");
    assert_eq!(moved.whole_from(), None);
    let mut fixed = say("", chat(), &["Hello."]);
    fixed.rewrite("Hello there.", None);
    assert_eq!(again(&fixed, &["안녕하세요."]), None);
}

#[test]
fn it_can_be_undone_and_done_again() {
    let mut typing = say("", chat(), &["Hello."]);
    let (from, to, held) = again(&typing, &["안녕하세요."]).unwrap();
    typing.rewrite(&to, held);
    typing.stays_whole(3);
    assert_eq!(typing.typed(), "안녕하세요.");
    typing.rewrite(&from, None);
    typing.stays_whole(3);
    assert_eq!(again(&typing, &["こんにちは。"]).unwrap().1, "こんにちは。");
}

#[test]
fn what_was_sent_before_is_not_said_again() {
    let mut typing = say("", chat(), &["Hello."]);
    typing.moved("");
    typing.follow(Around::default());
    assert!(typing.starts_over());
    assert_eq!(typing.whole_from(), Some(4));
    typing.update(&done(4, "Bye."));
    let (swap, _) = typing.again(&[done(4, "잘 가요.")]).unwrap();
    assert_eq!((swap.from.as_str(), swap.to.as_str()), ("Bye.", "잘 가요."));
}

#[test]
fn it_waits_until_the_last_words_are_written() {
    let mut typing = say("", chat(), &["Hello."]);
    typing.update(&Segment { id: 4, state: SegmentState::Listening, text: "and".to_owned(), ..Segment::default() });
    assert_eq!(typing.whole_from(), Some(3));
    assert_eq!(again(&typing, &["안녕하세요."]), None);
}
