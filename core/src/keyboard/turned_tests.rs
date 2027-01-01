//! 말한 글이 아직 보이지 않을 때 화면을 돌린다. 그 사이에 온 글은 옛 입력란으로 가서 없어진다.

use super::*;

const EMAIL: Field = Field { phrase: true, ..FIELD };
const WEB: Field = Field { web: true, ..FIELD };

fn hear(keyboard: &mut Keyboard, id: i32, state: SegmentState, text: &str) {
    keyboard.next = keyboard.next.max(id + 1);
    keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
    keyboard.tidy();
}

/// 중간 결과 없이 말하는 도중에 화면을 돌리고, 앱이 화면을 다시 만들기 전에 `heard`개의 결과가 온다.
fn turn_while_speaking(keyboard: &mut Keyboard, heard: i32) {
    keyboard.start();
    keyboard.next = 0;
    speak_and_turn(keyboard, heard);
}

thread_local! {
    /// 화면을 돌린 순간 옛 입력란이 이미 닫혀, 직전의 글을 읽지 못하는지 여부.
    static SHUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn close(keyboard: &mut Keyboard) {
    keyboard.input.cut = SHUT.get();
    keyboard.close(false);
    keyboard.input.cut = false;
}

fn speak_and_turn(keyboard: &mut Keyboard, heard: i32) {
    for id in 0..2 {
        hear(keyboard, id, SegmentState::Listening, "");
        hear(keyboard, id, SegmentState::Queued, "");
    }
    close(keyboard);
    keyboard.wait(100);
    (keyboard.closed, keyboard.input.cut) = (false, true);
    for id in 0..heard {
        hear(keyboard, id, SegmentState::Done, &format!("{} 저녁에 봐요.", ["하나", "둘째"][id as usize]));
    }
    keyboard.input.cut = false;
}

fn finish(keyboard: &mut Keyboard, heard: i32) -> String {
    for id in heard..2 {
        hear(keyboard, id, SegmentState::Done, &format!("{} 저녁에 봐요.", ["하나", "둘째"][id as usize]));
    }
    hear(keyboard, 2, SegmentState::Done, "셋째 저녁에 봐요.");
    keyboard.wait(3000);
    keyboard.input.text()
}

/// 받아쓰던 칸이 다시 열리면 말한 글이 모두 한 번씩 들어가고 듣기가 이어진다.
#[test]
fn what_was_said_before_any_text_is_kept() {
    for shut in [false, true] {
        SHUT.set(shut);
        kept_before_any_text();
    }
}

fn kept_before_any_text() {
    let mut wrong = Vec::new();
    for (app, restarts) in [(App::Plain, false), (App::Plain, true)] {
        for (before, after) in [("", ""), ("앞말", ""), ("앞말\n", ""), ("앞말 ", " 뒷말"), (PUT_NUMBERS, "")] {
            for typed in ["", "commit", "compose"] {
                for heard in 0..=2 {
                    let mut keyboard = Keyboard::new(app, FIELD, false, (before, after));
                    keyboard.restarts = restarts;
                    keyboard.start();
                    keyboard.next = 0;
                    match typed {
                        "commit" => keyboard.hand("퓁", Hand::Commit),
                        "compose" => keyboard.hand("퓁", Hand::Compose),
                        _ => {}
                    }
                    keyboard.tidy();
                    speak_and_turn(&mut keyboard, heard);
                    let listens = keyboard.turn();
                    keyboard.tidy();
                    let text = finish(&mut keyboard, heard);
                    let once = |what: &str| text.matches(what).count() == 1;
                    let words = ["하나", "둘째", "셋째"].map(|one| once(&format!("{one} 저녁에 봐요")));
                    let order = ["하나", "둘째", "셋째"].map(|one| text.find(one));
                    let letter = typed.is_empty() || once("퓁") && text.find('퓁') < order[0];
                    if typed.is_empty() && (text.contains("  ") || text.starts_with(' ')) {
                        wrong.push(format!("spaces {before:?} heard={heard}: {text:?}"));
                    }
                    if !listens || words.contains(&false) || !order.is_sorted() || !letter {
                        wrong.push(format!(
                            "{app:?} restarts={restarts} {before:?} {typed} heard={heard} listens={listens}: {text:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "shut={}, {} cases\n{}", SHUT.get(), wrong.len(), wrong.join("\n"));
}

/// 다른 칸이거나 다른 칸일 수 있으면, 돌리는 사이에 온 글을 넣지 않는다.
#[test]
fn what_was_said_before_any_text_does_not_go_elsewhere() {
    for shut in [false, true] {
        SHUT.set(shut);
        kept_from_elsewhere();
    }
}

fn kept_from_elsewhere() {
    let mut wrong = Vec::new();
    for (field, named) in [(FIELD, true), (FIELD, false), (WEB, true), (EMAIL, true)] {
        for restarts in [false, true] {
            for before in ["", "앞말", "앞말\n"] {
                for (other, behind) in
                    [("", ""), ("", "뒷말"), ("앞말", ""), ("다른 앞말", ""), ("앞", ""), ("앞말 하나", "")]
                {
                    // 번호와 글이 같으면 안내 글로만 가릴 수 있다. 안내 글까지 같으면 받아쓰던 칸과 구별할 수 없다.
                    let same = (other, behind) == (before, "");
                    let strange = same && field.waits() && (named || !before.is_empty());
                    for heard in 1..=2 {
                        let mut keyboard = Keyboard::new(App::Plain, field, false, (before, ""));
                        (keyboard.restarts, keyboard.named, keyboard.strange) = (restarts, named, strange);
                        turn_while_speaking(&mut keyboard, heard);
                        keyboard.input = Input { now: keyboard.input.now, ..Input::new(App::Plain, (other, behind)) };
                        keyboard.turn();
                        keyboard.tidy();
                        keyboard.wait(3000);
                        let text = keyboard.input.text();
                        if text != format!("{other}{behind}") {
                            wrong.push(format!(
                                "waits={} named={named} restarts={restarts} {before:?} -> {other:?}: {text:?}",
                                field.waits()
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "shut={}, {} cases\n{}", SHUT.get(), wrong.len(), wrong.join("\n"));
}

/// 돌려도 화면을 다시 만들지 않는 앱에서는 글이 그 칸에 들어간다. 그 뒤에 다른 빈 칸으로 옮겨도 따라가지 않는다.
#[test]
fn text_that_went_in_after_a_turn_does_not_follow_to_another_field() {
    for restarts in [false, true] {
        for sent in [false, true] {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, false, ("", ""));
            keyboard.restarts = restarts;
            keyboard.start();
            keyboard.next = 0;
            hear(&mut keyboard, 0, SegmentState::Listening, "");
            keyboard.close(false);
            keyboard.closed = false;
            hear(&mut keyboard, 0, SegmentState::Queued, "");
            hear(&mut keyboard, 0, SegmentState::Done, "하나 저녁에 봐요.");
            keyboard.wait(300);
            assert_eq!(keyboard.input.text(), "하나 저녁에 봐요");
            if sent {
                // 보내면 같은 칸이 빈다.
                keyboard.touch();
                keyboard.input.clear();
            } else {
                keyboard.input = Input { now: keyboard.input.now, ..Input::new(App::Plain, ("", "")) };
            }
            keyboard.turn();
            keyboard.tidy();
            keyboard.wait(3000);
            assert_eq!(keyboard.input.text(), "", "restarts={restarts} sent={sent}");
        }
    }
}

/// 말한 글이 보인 뒤에 글자를 이어 쳤거나, 그 전에 글을 보냈어도 받아쓰던 칸을 알아본다. 이어서 또 돌려도 마찬가지다.
#[test]
fn what_is_said_while_turning_is_kept_after_typing_or_sending() {
    for shut in [false, true] {
        SHUT.set(shut);
        kept_after_typing_or_sending();
    }
}

fn kept_after_typing_or_sending() {
    for restarts in [false, true] {
        for act in ["type", "send"] {
            if SHUT.get() && act == "send" {
                // 보낸 것을 아직 모르고 읽을 수도 없으면 알 길이 없다.
                continue;
            }
            let mut keyboard = Keyboard::new(App::Plain, FIELD, false, ("앞말\n", ""));
            keyboard.restarts = restarts;
            keyboard.start();
            keyboard.next = 0;
            hear(&mut keyboard, 0, SegmentState::Listening, "");
            if act == "send" {
                keyboard.touch();
                keyboard.input.clear();
            }
            hear(&mut keyboard, 0, SegmentState::Queued, "");
            hear(&mut keyboard, 0, SegmentState::Done, "처음 저녁에 봐요.");
            if act == "type" {
                keyboard.hand("퓁", Hand::Commit);
                keyboard.tidy();
            }
            for (id, said) in [(1, "하나"), (2, "둘째")] {
                hear(&mut keyboard, id, SegmentState::Listening, "");
                hear(&mut keyboard, id, SegmentState::Queued, "");
                close(&mut keyboard);
                keyboard.wait(100);
                (keyboard.closed, keyboard.input.cut) = (false, true);
                hear(&mut keyboard, id, SegmentState::Done, &format!("{said} 저녁에 봐요."));
                keyboard.input.cut = false;
                assert!(keyboard.turn(), "restarts={restarts} {act} {said}: it stops");
                keyboard.tidy();
            }
            keyboard.wait(3000);
            let text = keyboard.input.text();
            for one in ["처음", "하나", "둘째"] {
                assert_eq!(
                    text.matches(&format!("{one} 저녁에 봐요")).count(),
                    1,
                    "restarts={restarts} {act}: {text:?}"
                );
            }
        }
    }
}

/// 돌리는 사이에 글을 보냈거나 지웠으면 없어진 글로 보고 다시 넣지 않는다.
#[test]
fn what_the_user_sent_while_turning_is_not_put_again() {
    for restarts in [false, true] {
        for before in ["", "앞말 "] {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, false, (before, ""));
            keyboard.restarts = restarts;
            keyboard.start();
            keyboard.next = 0;
            hear(&mut keyboard, 0, SegmentState::Done, "하나 저녁에 봐요.");
            hear(&mut keyboard, 1, SegmentState::Listening, "");
            keyboard.close(false);
            keyboard.input = Input { now: keyboard.input.now, ..Input::new(App::Plain, ("", "")) };
            keyboard.turn();
            keyboard.tidy();
            keyboard.wait(3000);
            assert_eq!(keyboard.input.text(), "", "restarts={restarts} {before:?}");
        }
    }
}

/// 글을 보내 비운 칸을 돌린 뒤에 알아봤어도, 이어서 안내 글이 다른 빈 칸이 열리면 앞 칸에서 한 말을 넣지 않는다.
#[test]
fn what_was_said_does_not_go_to_the_next_blank_field() {
    for before in ["", "앞말"] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, false, (before, ""));
        keyboard.start();
        keyboard.next = 0;
        hear(&mut keyboard, 0, SegmentState::Listening, "");
        hear(&mut keyboard, 0, SegmentState::Queued, "");
        keyboard.touch();
        keyboard.input.clear();
        for strange in [false, true] {
            keyboard.close(false);
            keyboard.wait(100);
            keyboard.input = Input { now: keyboard.input.now, ..Input::new(App::Plain, ("", "")) };
            keyboard.strange = strange;
            assert_eq!(keyboard.turn(), !strange, "{before:?}");
        }
        hear(&mut keyboard, 0, SegmentState::Done, "하나 저녁에 봐요.");
        keyboard.wait(3000);
        assert_eq!(keyboard.input.text(), "", "{before:?}");
    }
}

/// 앱이 안내 글을 바꾸며 같은 칸을 다시 연 것은, 그 뒤에 화면을 돌릴 때 다른 칸으로 보는 까닭이 되지 않는다.
#[test]
fn a_hint_changed_before_a_turn_is_forgotten() {
    for before in ["", "앞말"] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, false, (before, ""));
        keyboard.start();
        keyboard.next = 0;
        keyboard.typing().strange();
        keyboard.reopen();
        hear(&mut keyboard, 0, SegmentState::Listening, "");
        keyboard.close(false);
        keyboard.wait(100);
        assert!(keyboard.turn(), "{before:?}: it stops");
        hear(&mut keyboard, 0, SegmentState::Done, "하나 저녁에 봐요.");
        keyboard.wait(3000);
        assert!(keyboard.input.text().contains("하나 저녁에 봐요"), "{before:?}: {:?}", keyboard.input.text());
    }
}

/// 보이던 중간 결과가 옛 칸과 함께 없어졌어도, 안내 글이 다른 빈 칸에는 다시 넣지 않는다.
#[test]
fn a_partial_result_does_not_go_to_the_next_blank_field() {
    for before in ["", "앞말"] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, false, (before, ""));
        keyboard.start();
        keyboard.next = 0;
        hear(&mut keyboard, 0, SegmentState::Listening, "");
        keyboard.touch();
        keyboard.input.clear();
        hear(&mut keyboard, 0, SegmentState::Queued, "하나 저녁");
        for strange in [false, true] {
            keyboard.close(false);
            keyboard.wait(100);
            if strange {
                keyboard.input = Input { now: keyboard.input.now, ..Input::new(App::Plain, ("", "")) };
            }
            keyboard.strange = strange;
            assert_eq!(keyboard.turn(), !strange, "{before:?}");
        }
        hear(&mut keyboard, 0, SegmentState::Done, "하나 저녁에 봐요.");
        keyboard.wait(3000);
        assert_eq!(keyboard.input.text(), "", "{before:?}");
    }
}

/// 화면을 돌린 뒤 앱이 새 칸을 열기 전에 글자를 조합하고, 그 앞의 말의 결과가 온다. 새 칸에는 그 전까지의 글만 있다. 말과 글자를 모두 넣는다.
#[test]
fn a_letter_composed_while_turning_is_put_with_the_speech() {
    for restarts in [false, true] {
        for tidies in [false, true] {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, tidies, ("앞말", ""));
            keyboard.restarts = restarts;
            keyboard.start();
            keyboard.next = 0;
            hear(&mut keyboard, 0, SegmentState::Done, "하나 저녁에 봐요.");
            hear(&mut keyboard, 1, SegmentState::Queued, "");
            let text = keyboard.input.text.clone();
            keyboard.close(false);
            keyboard.closed = false;
            keyboard.voice = false;
            keyboard.hand("퓁", Hand::Compose);
            keyboard.tidy();
            hear(&mut keyboard, 1, SegmentState::Done, "둘째 저녁에 봐요.");
            keyboard.input = Input { now: keyboard.input.now, ..Input::new(App::Plain, ("", "")) };
            (keyboard.input.cursor, keyboard.input.text) = (text.len(), text);
            assert!(keyboard.turn(), "restarts={restarts} tidies={tidies}: it stops");
            keyboard.tidy();
            keyboard.wait(3000);
            let text = keyboard.input.text();
            let words = ["앞말", "하나 저녁에 봐요", "둘째 저녁에 봐요", "퓁"];
            let places = words.map(|word| (text.matches(word).count() == 1).then(|| text.find(word)).flatten());
            assert!(
                places.iter().all(Option::is_some) && places.is_sorted(),
                "restarts={restarts} tidies={tidies}: {text:?}"
            );
        }
    }
}
