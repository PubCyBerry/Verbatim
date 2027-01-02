//! 펜이 말한 글을 쓰고, 정리한 글로 바꾸고, 그만두는 것. 입력란의 모습과 밑줄까지 본다.

use super::*;
use crate::keyboard::{
    pen::{Pen, SLOW},
    tidying::Step as TidyStep,
};

const SAID: &str = "내일 회의는 세 시, 아니 네 시에 해요";
const TIDIED: &str = "내일 회의는 네 시에 해요";
const NEXT: &str = "그리고 우유도 사 와요";

fn hear(keyboard: &mut Keyboard, id: i32, state: SegmentState, text: &str) {
    keyboard.next = keyboard.next.max(id + 1);
    let language = Some("ko".to_owned());
    keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
    keyboard.tidy();
}

/// 말을 마친 글이 밑줄과 함께 보이고, 언어 모델에 맡긴 번호.
fn said(around: (&str, &str)) -> (Keyboard, u64) {
    let mut keyboard = Keyboard::new(App::Plain, FIELD, true, around);
    hear(&mut keyboard, 0, SegmentState::Done, &format!("{SAID}."));
    let number = keyboard.question.as_ref().expect("the text is asked").0;
    (keyboard, number)
}

#[test]
fn a_tidied_text_is_put_and_settled() {
    let (mut keyboard, number) = said(("앞말 ", ""));
    assert!(keyboard.input.text().ends_with(SAID) && keyboard.input.underlined.is_some());
    keyboard.answer(number, Answer::Tidied(format!("{TIDIED}.")));
    assert!(keyboard.input.text().ends_with(TIDIED) && keyboard.input.underlined.is_some());
    keyboard.wait(2000);
    assert_eq!(keyboard.input.text(), format!("앞말 {TIDIED}"));
    assert_eq!(keyboard.input.underlined, None);
}

/// 정리한 글, 이어 말한 것, 확정하는 때 가운데 무엇이 와도 보낸 글이 돌아오지 않는다.
#[test]
fn a_sent_text_does_not_come_back_whatever_comes_next() {
    for next in ["답", "말", "때"] {
        let (mut keyboard, number) = said(("", ""));
        keyboard.wait(100);
        keyboard.input.clear();
        match next {
            "답" => keyboard.answer(number, Answer::Tidied(format!("{TIDIED}."))),
            "말" => hear(&mut keyboard, 1, SegmentState::Listening, NEXT),
            _ => {}
        }
        keyboard.wait(5000);
        assert_eq!(keyboard.input.text(), if next == "말" { NEXT } else { "" }, "{next}");
    }
}

/// 커서를 옮긴 뒤에 온 정리한 글은 넣지 않는다. 밑줄이 남으면 다음에 친 글자가 문장 전체를 덮는다.
#[test]
fn a_moved_cursor_leaves_no_mark_behind() {
    let (mut keyboard, number) = said(("", ""));
    keyboard.wait(100);
    keyboard.input.touch(3);
    keyboard.answer(number, Answer::Tidied(format!("{TIDIED}.")));
    keyboard.wait(3000);
    assert_eq!((keyboard.input.text().as_str(), keyboard.input.underlined.clone()), (SAID, None));
    assert!(!keyboard.typing().speaks());
}

/// 앱이 밑줄만 없앤 뒤에 온 글은 앞의 것을 바꾼다. 뒤에 붙으면 두 번 적힌다.
#[test]
fn a_text_whose_mark_was_removed_is_not_written_twice() {
    let (mut keyboard, number) = said(("네. ", ""));
    keyboard.wait(300);
    keyboard.input.loosen();
    keyboard.wait(300);
    keyboard.answer(number, Answer::Tidied(format!("{TIDIED}.")));
    assert_eq!(keyboard.input.text(), format!("네. {TIDIED}"));
    hear(&mut keyboard, 1, SegmentState::Listening, NEXT);
    keyboard.wait(3000);
    assert_eq!(keyboard.input.text(), format!("네. {TIDIED}. {NEXT}"));
}

/// 앱이 띄어쓰기를 다른 글자로 바꿔 보여 줘도 말한 글을 찾아 바꾼다.
#[test]
fn a_field_that_changes_the_letters_still_works() {
    HABIT.set(Habit::Hyphens);
    let mut keyboard = Keyboard::new(App::Plain, FIELD, false, ("앞말 ", ""));
    for text in ["하나", "하나 둘", "하나 둘 셋"] {
        hear(&mut keyboard, 0, SegmentState::Listening, text);
        keyboard.wait(100);
    }
    hear(&mut keyboard, 0, SegmentState::Done, "하나 두 셋.");
    keyboard.wait(3000);
    assert_eq!(keyboard.input.text(), "앞말 하나-두-셋");
    HABIT.set(Habit::None);
}

/// 답하지 않는 앱에는 이어지는 글을 바로 더하고, 바뀐 글은 답할 때 한 번만 적는다.
#[test]
fn nothing_said_is_lost_or_doubled_when_the_field_cannot_be_read() {
    let mut keyboard = Keyboard::new(App::Plain, FIELD, false, ("네. ", ""));
    hear(&mut keyboard, 0, SegmentState::Listening, "하나");
    keyboard.wait(100);
    keyboard.input.silent = keyboard.input.now + 10_000;
    hear(&mut keyboard, 0, SegmentState::Listening, "하나 둘");
    assert_eq!(keyboard.input.text(), "네. 하나 둘");
    hear(&mut keyboard, 0, SegmentState::Done, "한 번 둘.");
    hear(&mut keyboard, 1, SegmentState::Done, "셋.");
    keyboard.wait(3000);
    assert_eq!(keyboard.input.text(), "네. 하나 둘");
    keyboard.wait(10_000);
    assert_eq!(keyboard.input.text(), "네. 한 번 둘. 셋");
}

/// 글이 맞아도 늦게 답한 앱의 글은 저절로 바꾸지 않는다. 바꾸는 동안 키보드가 멈춘다.
#[test]
fn a_slow_app_is_not_changed_by_itself() {
    let mut input = Input::new(App::Plain, (SAID, ""));
    let mut pen = Pen::default();
    assert!(done(pen.stands(&mut input, SAID)) && !done(pen.stands(&mut input, TIDIED)));
    input.slow = SLOW + 1;
    assert!(!done(pen.stands(&mut input, SAID)) && pen.rests(input.now));
}

/// 글 하나를 넣지 못하면 뒤의 것도 넣지 않는다. 뒤의 것은 그 글이 있다고 보고 만든 것이다.
#[test]
fn nothing_more_is_written_after_a_text_is_lost() {
    let (mut keyboard, _) = said(("", ""));
    keyboard.wait(100);
    keyboard.input.clear();
    let write =
        |text: &str| TidyStep::Write { over: String::new(), edits: vec![Edit::Commit(text.to_owned())], settles: true };
    let Session { typing, pen, .. } = &mut keyboard.session;
    let typing = typing.as_mut().expect("it is there");
    let tidied = done(pen.carry_out(&mut keyboard.input, typing, vec![write("하나"), write("둘")]));
    assert!(tidied.moved && !tidied.settled);
    assert_eq!(keyboard.input.text(), "");
}
