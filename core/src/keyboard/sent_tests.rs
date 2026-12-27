//! 글을 보내거나 손댄 뒤에 이어서 한 말이 따로 정리되는지 본다.

use super::*;
use crate::polish::Unsure;

/// 거둔 곳과 새로 정한 곳. 둘째 말에는 거둔 것이 없다.
pub(super) const PLACES: [Option<(&str, &str)>; 3] = [Some(("은행", "우체국")), None, Some(("서점", "약국"))];

pub(super) fn spoken(at: usize) -> String {
    match PLACES[at % PLACES.len()] {
        Some((old, new)) => format!("음 {old}에 가 줘. {old}은 닫았겠다. {new}에 가 줘."),
        None => "음 내일은 집에 있을 거야.".to_owned(),
    }
}

/// 거둔 말을 뺀 답.
pub(super) fn reply(asked: &str) -> Answer {
    let (mut text, mut dropped) = (asked.replace("음 내일은", "내일은"), Vec::new());
    for (old, new) in PLACES.into_iter().flatten() {
        let gone = format!("{old}에 가 줘. {old}은 닫았겠다");
        if text.contains(&format!("{gone}. {new}")) {
            text = text.replace(&format!("음 {gone}. "), "").replace(&format!("{gone}. "), "");
            dropped.push(gone);
        }
    }
    match dropped.is_empty() {
        true if text == asked => Answer::Same,
        true => Answer::Tidied(text),
        false => Answer::Unsure(Unsure { text, dropped: dropped.join(" ") }),
    }
}

/// 다음 말을 하고 전사를 마친다.
fn say(keyboard: &mut Keyboard, at: usize) {
    let id = keyboard.next;
    keyboard.next += 1;
    for state in [SegmentState::Listening, SegmentState::Queued, SegmentState::Done] {
        let language = Some("ko".to_owned());
        keyboard.hear(&Segment { id, state, text: spoken(at), language, ..Segment::default() });
        keyboard.tidy();
        keyboard.wait(100);
    }
}

/// 맡긴 글이 있으면 답을 받는다.
fn answer(keyboard: &mut Keyboard) {
    if let Some((number, asked)) = keyboard.question.clone() {
        assert!(!asked.contains("내일은"), "the sent text is asked: {asked:?}");
        keyboard.answer(number, reply(&asked));
    }
}

/// 말을 마치고 답을 모두 받는다.
fn finish(keyboard: &mut Keyboard) {
    answer(keyboard);
    keyboard.listening = false;
    keyboard.tidy();
    answer(keyboard);
    answer(keyboard);
    keyboard.settle_down();
    keyboard.tidy();
    keyboard.wait(1500);
}

/// 마이크를 켠 채 보내서 빈 칸에 이어 말하면 그 말도 처음 한 말처럼 정리한다. 보낸 글은 함께 묻지 않는다.
#[test]
fn what_is_said_after_sending_is_arranged_on_its_own() {
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for late in [false, true] {
            let mut keyboard = Keyboard::new(app, FIELD, true, ("", ""));
            say(&mut keyboard, 1);
            keyboard.wait(3000);
            keyboard.touch();
            keyboard.input.clear();
            keyboard.reopen_once();
            if !late {
                keyboard.wait(100);
            }
            say(&mut keyboard, 2);
            finish(&mut keyboard);
            let text = keyboard.input.text();
            assert!(text.contains("약국") && !text.contains("서점"), "{app:?} {late}: {text:?}");
        }
    }
}

/// 사용자가 글에 손을 댔으면 그 뒤에 한 말에서도 말을 빼지 않는다.
#[test]
fn what_is_said_after_the_text_is_touched_is_left_as_it_is() {
    for around in [("", ""), ("앞말 ", ""), ("", "\n뒷말")] {
        for act in ["erase", "move", "erase all but one"] {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, true, around);
            say(&mut keyboard, 1);
            keyboard.wait(3000);
            keyboard.touch();
            match act {
                "erase" => keyboard.hand("", Hand::Erase),
                "move" => keyboard.input.touch(keyboard.input.cursor - 2),
                _ => {
                    keyboard.input.text.drain(1..);
                    keyboard.input.touch(1);
                }
            }
            keyboard.wait(100);
            say(&mut keyboard, 2);
            finish(&mut keyboard);
            let text = keyboard.input.text();
            assert!(text.contains("서점"), "{around:?} {act}: {text:?}");
        }
    }
}
