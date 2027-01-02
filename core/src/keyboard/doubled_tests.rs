//! 앱이 답하지 않는 동안 온 말이 두 번 적히거나 빠지지 않는지 본다.

use super::*;

const SNIPPET: &str = "가나다\n - 네네 좋아요\n\n가나다";

/// 받아쓰는 도중에 입력란의 밑줄이 풀리는 까닭.
#[derive(Clone, Copy, Debug)]
enum Way {
    /// 화면을 돌려 새 칸이 열린다.
    Turned,
    /// 화면을 돌렸고, 앱이 같은 칸을 다시 연 것으로 알린다.
    Restarted,
    /// 화면을 돌리지 않았는데 앱이 같은 칸을 다시 연다.
    Reopened,
}

const WAYS: [Way; 3] = [Way::Turned, Way::Restarted, Way::Reopened];

impl Way {
    fn open(self, calls: &mut Calls) {
        let keyboard = &mut calls.keyboard;
        keyboard.restarts = matches!(self, Self::Restarted);
        if matches!(self, Self::Reopened) {
            keyboard.input.loosen();
            keyboard.input.updates.clear();
            keyboard.reopen();
        } else {
            keyboard.close(false);
            keyboard.wait(100);
            if !keyboard.turn() {
                keyboard.start();
            }
        }
        keyboard.tidy();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// 중간 결과를 보인 뒤 입력란의 밑줄이 풀리고, 최종 결과가 온다.
    Say,
    /// 바로 앞에 말한 것과 같은 글을 이 키보드로 친다.
    Hand,
    /// 같은 글을 앱에서 붙여 넣는다.
    Paste,
    /// 부르는 말.
    Name,
    /// 번호 항목.
    Item,
    /// 다음 말의 중간 결과가 보인 뒤, 최종 결과가 오기 전부터 1초 동안 앱이 답하지 않는다.
    Quiet,
    /// 앱이 답할 때까지 기다린다.
    Wait,
}

const STEPS: [Step; 7] = [Step::Say, Step::Hand, Step::Paste, Step::Name, Step::Item, Step::Quiet, Step::Wait];

/// 끝난 뒤의 글. `quiet`가 거짓이면 앱이 늘 답한다.
fn act_out(app: App, way: Way, around: (&str, &str), steps: &[Step], quiet: bool) -> String {
    let mut calls = Calls::new(app, FIELD, false, around, SNIPPET);
    let (mut id, mut number, mut hushed) = (0, 3, false);
    calls.keyboard.next = 0;
    for step in steps {
        match step {
            Step::Say | Step::Name | Step::Item => {
                let text = match step {
                    Step::Say => "네네 좋아요.".to_owned(),
                    Step::Name => NAME.to_owned(),
                    _ => format!("{number}. 네네 좋아요"),
                };
                number += i32::from(*step == Step::Item);
                // 최종 결과의 앞부분이면 이어 붙으므로 두 번 적히지 않는다.
                let shown = "아직";
                calls.keyboard.next = id + 1;
                calls.hear(id, SegmentState::Listening, shown);
                calls.hear(id, SegmentState::Queued, shown);
                way.open(&mut calls);
                if std::mem::take(&mut hushed) {
                    calls.keyboard.input.silent = calls.keyboard.input.now + 1000;
                }
                calls.hear(id, SegmentState::Done, &text);
                id += 1;
            }
            Step::Hand => {
                calls.keyboard.voice = false;
                calls.keyboard.finish_hand();
                calls.keyboard.hand("네네 좋아요", Hand::Commit);
                calls.keyboard.tidy();
            }
            Step::Paste => {
                // 사용자는 앞의 글이 보인 뒤에 붙여 넣는다.
                calls.keyboard.settle_in();
                let at = calls.keyboard.input.cursor;
                calls.keyboard.input.end();
                calls.keyboard.touch();
                calls.keyboard.input.replace(at..at, "네네 좋아요");
                calls.keyboard.input.tell();
                calls.keyboard.settle_down();
            }
            Step::Quiet => hushed = quiet,
            Step::Wait => calls.keyboard.wait(2500),
        }
        calls.keyboard.wait(20);
    }
    calls.keyboard.wait(6000);
    calls.text()
}

/// 앱이 답하지 않는 것으로 시작하는 다섯 걸음의 모든 순서에서, 끝난 뒤의 글이 앱이 늘 답할 때와 같다. 두 번 적히거나 빠지는 것이 없다.
#[test]
fn a_silent_second_makes_no_difference_in_the_end() {
    std::thread::scope(|scope| {
        for (app, way) in
            [App::Plain, App::Paragraphs, App::Restless].into_iter().flat_map(|app| WAYS.map(|way| (app, way)))
        {
            for around in [("", ""), ("네네 좋아요", ""), ("앞말\n", "\n네네 좋아요"), (PUT_NUMBERS, "")] {
                scope.spawn(move || {
                    let mut wrong = Vec::new();
                    for order in 0..7usize.pow(4) {
                        let rest = (0..4).map(|at| STEPS[order / 7usize.pow(at) % 7]);
                        let steps: Vec<Step> = std::iter::once(Step::Quiet).chain(rest).collect();
                        let whole = act_out(app, way, around, &steps, false);
                        let text = act_out(app, way, around, &steps, true);
                        // 부르는 말을 바꾸지 못하고 그대로 두었으면 등록한 글로 친다.
                        let count = |text: &str| {
                            let text = text.replace(NAME, &app.shows(SNIPPET));
                            text.matches("네네 좋아요").count()
                        };
                        let ahead = count(around.0) + count(around.1);
                        let right =
                            ahead + steps.iter().filter(|step| !matches!(step, Step::Quiet | Step::Wait)).count();
                        // 답하지 않는 사이에 화면을 돌리면 받아쓰던 칸인지 몰라 멈추고, 다른 글이 끼어들면 중간 결과를 바꾸지 못한다. 말이 빠질 수는 있어도
                        // 두 번 적히지는 않는다.
                        let keeps = matches!(way, Way::Reopened) && !steps.contains(&Step::Paste);
                        let now = count(&text);
                        if count(&whole) != right || now > right || keeps && now < right {
                            wrong.push(format!("{steps:?}: {text:?}, answering {whole:?}"));
                        }
                    }
                    let some = wrong.iter().take(3).map(String::as_str).collect::<Vec<_>>().join("\n");
                    assert!(wrong.is_empty(), "{app:?} {way:?} {around:?}: {} orders\n{some}", wrong.len());
                });
            }
        }
    });
}

/// 앱이 답하지 않는 동안 말의 결과가 온 뒤 다른 일이 생긴다. 말한 글이 남아야 한다.
#[test]
fn results_put_in_silence_are_not_lost() {
    let mut wrong = Vec::new();
    for (app, way) in
        [App::Plain, App::Restless, App::Paragraphs].into_iter().flat_map(|app| WAYS.map(|way| (app, way)))
    {
        // 보이던 말을 사용자가 보냈거나, 답을 듣기 전에 키보드를 닫으면 입력란에 넣을 수 없다. 그 말은 앱의 기록에 있다.
        for act in ["nothing", "type and turn", "turn", "turn twice", "reopen", "cut", "silent again"] {
            for told in [true, false] {
                // 웹의 칸을 화면을 돌려 새로 열면 다른 칸과 가릴 수 없다.
                if told && app == App::Paragraphs && act.contains("turn") {
                    continue;
                }
                TOLD.set(told);
                let mut calls = Calls::new(app, FIELD, true, ("앞말\n", ""), "가나은행 123-45");
                calls.keyboard.next = 1;
                calls.hear(0, SegmentState::Listening, "룀리");
                calls.hear(0, SegmentState::Queued, "룀리");
                calls.keyboard.next = 2;
                calls.hear(1, SegmentState::Listening, "룁리");
                calls.hear(1, SegmentState::Queued, "룁리");
                calls.keyboard.listening = false;
                way.open(&mut calls);
                calls.keyboard.input.silent = calls.keyboard.input.now + 1000;
                calls.hear(0, SegmentState::Done, "룀리 저녁에 봐요.");
                calls.hear(1, SegmentState::Done, "룁리 저녁에 봐요.");
                let turn = |calls: &mut Calls| {
                    calls.keyboard.close(false);
                    calls.keyboard.wait(100);
                    calls.keyboard.turn();
                    calls.keyboard.tidy();
                };
                match act {
                    "type and turn" => {
                        calls.keyboard.voice = false;
                        calls.keyboard.hand("퓁", Hand::Commit);
                        turn(&mut calls);
                    }
                    "turn" => turn(&mut calls),
                    "turn twice" => {
                        turn(&mut calls);
                        turn(&mut calls);
                    }
                    "reopen" => {
                        calls.keyboard.input.loosen();
                        calls.keyboard.reopen();
                    }
                    "cut" => {
                        calls.keyboard.input.cut = true;
                        calls.keyboard.wait(3000);
                        calls.keyboard.input.cut = false;
                        calls.keyboard.input.loosen();
                        calls.keyboard.reopen();
                    }
                    "silent again" => {
                        calls.keyboard.wait(1050);
                        calls.keyboard.input.silent = calls.keyboard.input.now + 1900;
                    }
                    _ => {}
                }
                if act != "close" {
                    calls.keyboard.wait(6000);
                }
                let there = calls.text();
                let lost = ["룀리 저녁에 봐요", "룁리 저녁에 봐요"].iter().filter(|one| !there.contains(**one)).count();
                if lost > 0 {
                    wrong.push(format!("{act}, {app:?} {way:?} told={told}: {lost} lost {there:?}"));
                }
            }
        }
    }
    wrong.sort();
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.iter().rev().cloned().collect::<Vec<_>>().join("\n"));
}
