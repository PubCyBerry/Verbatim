//! 앱이 답하지 않는 동안 말하기 시작하면 커서 앞의 글자를 짐작한다. 짐작이 틀린 채로 화면을 돌리거나 다시 열면 말한 글이 없어지는지 본다.

use super::*;

/// 앱이 답하지 않는 동안 말하고, 답한 뒤에 입력란이 다시 열리거나 화면이 돌아간다. 뒤의 말까지 남아야 한다.
#[test]
fn a_wrong_guess_does_not_lose_the_speech() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for before in ["", "앞말", "앞말.", "앞말 ", "앞말\n", PUT_LIST] {
            for (act, forgets) in [("nothing", false), ("turn", false), ("turn", true), ("reopen", false)] {
                for silent_at in ["none", "start", "speech"] {
                    for middle in [false, true] {
                        // 답하지 않는 동안 넣은 여러 줄의 글은 밑줄과 커서를 제자리에 두지 못한다.
                        if app == App::Paragraphs && before == PUT_LIST && silent_at == "speech" {
                            continue;
                        }
                        let mut keyboard = Keyboard::new(app, FIELD, false, (before, ""));
                        let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                            keyboard.next = keyboard.next.max(id + 1);
                            keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
                            keyboard.tidy();
                        };
                        keyboard.next = 0;
                        if silent_at == "start" {
                            keyboard.input.silent = keyboard.input.now + 400;
                        }
                        keyboard.start();
                        keyboard.next = 0;
                        if silent_at == "speech" {
                            keyboard.input.silent = keyboard.input.now + 400;
                        }
                        hear(&mut keyboard, 0, SegmentState::Listening, "룀리");
                        hear(&mut keyboard, 0, SegmentState::Queued, "룀리");
                        if middle {
                            hear(&mut keyboard, 0, SegmentState::Done, "룀리 저녁에 봐요.");
                        }
                        hear(&mut keyboard, 1, SegmentState::Listening, "룁리");
                        hear(&mut keyboard, 1, SegmentState::Queued, "룁리");
                        keyboard.wait(2000);
                        let mut goes_on = true;
                        match act {
                            "turn" => {
                                keyboard.close(forgets);
                                keyboard.wait(100);
                                goes_on = keyboard.turn();
                            }
                            "reopen" => {
                                keyboard.input.loosen();
                                keyboard.input.updates.clear();
                                keyboard.reopen();
                            }
                            _ => {}
                        }
                        keyboard.tidy();
                        if !middle {
                            hear(&mut keyboard, 0, SegmentState::Done, "룀리 저녁에 봐요.");
                        }
                        hear(&mut keyboard, 1, SegmentState::Done, "룁리 저녁에 봐요.");
                        keyboard.wait(3000);
                        let text = keyboard.input.text();
                        if ["룀리 저녁에 봐요", "룁리 저녁에 봐요"].iter().any(|one| !text.contains(one))
                        {
                            wrong.push(format!("{app:?} {before:?} {act} forgets={forgets} silent={silent_at} middle={middle} goes_on={goes_on}: {text:?}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}
