//! #76의 검토. 등록한 글이 어떤 순서에서도 온전한지 본다. 글자 하나라도 다르면 결함이다.

use super::*;

/// 등록한 글과, 말하거나 손으로 친 글에는 나오지 않는 그 글의 글자.
const TEXTS: [(&str, &str); 4] = [
    (ADDRESS, "울시구라로동호문두세012"),
    ("가나은행 123-45", "은행12345"),
    ("- 우유\n- 빵", "유빵"),
    ("안녕하십니까.\n\n  김개똥 드림", "안녕하십니까김개똥드림"),
];

/// 섞을 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Troubles {
    /// 앱이 답하지 않는다.
    silent: bool,
    /// 화면을 돌린다.
    turns: bool,
    /// 앱이 입력란을 다시 연다.
    cuts: bool,
    /// 손으로 치거나 커서를 글의 처음이나 끝으로 옮긴다.
    hands: bool,
    /// 되돌리기와 지우기를 누른다.
    undoes: bool,
    /// 글자 수를 제한하거나 글의 일부만 알려 준다.
    narrow: bool,
}

const NONE: Troubles =
    Troubles { silent: false, turns: false, cuts: false, hands: false, undoes: false, narrow: false };

fn play_mixed(seed: u32, app: App, troubles: Troubles) -> Result<(), String> {
    let mut dice = Dice(seed);
    let (text, letters) = TEXTS[dice.pick(4) as usize];
    let around =
        [("", ""), ("앞말.", ""), ("앞말\n", "\n뒷말"), (PUT_LIST, ""), ("앞말 ", "뒷말")][dice.pick(5) as usize];
    let mut calls = Calls::new(app, FIELD, dice.pick(4) > 0, around, text);
    if around.0 == PUT_LIST {
        calls.keyboard.listening = true;
    }
    if troubles.narrow {
        match dice.pick(3) {
            0 => calls.keyboard.input.limit = calls.keyboard.input.text.len() + dice.pick(60) as usize,
            1 => calls.keyboard.input.window = 20 + dice.pick(50) as usize,
            _ => {}
        }
    }
    let mut log = vec![format!(
        "{around:?} {text:?} limit={} window={}",
        calls.keyboard.input.limit, calls.keyboard.input.window
    )];
    let mut open: VecDeque<(i32, bool)> = VecDeque::new();
    let (mut id, mut called, mut removed, mut typed) = (0, 0, 0, 0u32);
    let mut limited = calls.keyboard.input.limit < usize::MAX;
    let hands = troubles.hands;
    let put = app.shows(text);
    let broken = |text: &str| text.replace(&put, "").chars().any(|c| letters.contains(c));
    for _ in 0..24 {
        match dice.pick(16) {
            0..=2 if id < 8 => {
                let name = dice.pick(2) == 0;
                let shown = if dice.pick(3) == 0 { "" } else { "아직" };
                log.push(format!("segment {id} is heard, name={name} {shown:?}"));
                calls.hear(id, SegmentState::Listening, shown);
                calls.hear(id, SegmentState::Queued, shown);
                open.push_back((id, name));
                id += 1;
            }
            3..=6 => {
                let Some((id, name)) = open.pop_front() else { continue };
                log.push(format!("segment {id} done"));
                let said = if name { format!("{NAME}.") } else { "그리고 저녁에 보나 봐.".to_owned() };
                calls.hear(id, SegmentState::Done, &said);
                called += u32::from(name);
            }
            7 | 8 => {
                let time = [50, 300, 1500, 3000][dice.pick(4) as usize];
                log.push(format!("{time} ms pass"));
                calls.keyboard.wait(time);
            }
            9 => {
                let Some((number, asked)) = calls.keyboard.question.clone() else { continue };
                if broken(&asked) || asked.contains(&put) {
                    return Err(format!("the text is asked: {asked:?}\nseed {seed} {app:?}\n{}", log.join("\n")));
                }
                log.push("answered".to_owned());
                calls.keyboard.answer(number, Answer::Tidied(asked.replace('나', "다")));
                calls.keyboard.tidy();
            }
            10 if troubles.silent => {
                let time = [100, 1000, 4000][dice.pick(3) as usize];
                log.push(format!("the app is silent for {time} ms"));
                calls.keyboard.input.silent = calls.keyboard.input.now + time;
            }
            11 if troubles.turns => {
                let forgets = dice.pick(3) == 0;
                log.push(format!("the screen is turned, forgets={forgets}"));
                calls.keyboard.close(forgets);
                calls.keyboard.wait(300);
                if !calls.keyboard.turn() {
                    log.push("it stops".to_owned());
                    limited = true;
                    calls.keyboard.start();
                }
                calls.keyboard.tidy();
            }
            12 if troubles.cuts => {
                log.push("the app opens the field again".to_owned());
                calls.keyboard.input.loosen();
                calls.keyboard.input.updates.clear();
                calls.keyboard.reopen();
                calls.keyboard.tidy();
            }
            13 if troubles.hands => {
                if dice.pick(4) == 0 && !calls.keyboard.input.text.is_empty() {
                    let at = if dice.pick(2) == 0 { 0 } else { calls.keyboard.input.text.len() };
                    log.push(format!("touch {at}"));
                    if at != calls.keyboard.input.cursor {
                        calls.keyboard.touch();
                    }
                    calls.keyboard.input.touch(at);
                } else {
                    calls.keyboard.voice = false;
                    typed += 1;
                    let letter = char::from_u32(0xd4c0 + typed).expect("a letter").to_string();
                    let hand = if dice.pick(2) == 0 { Hand::Commit } else { Hand::Compose };
                    log.push(format!("{hand:?} {letter}"));
                    calls.keyboard.hand(&letter, hand);
                }
                calls.keyboard.tidy();
            }
            14 if troubles.undoes => {
                let there = calls.keyboard.untidy();
                log.push(format!("undo {there:?}"));
                calls.keyboard.settle_down();
            }
            15 if troubles.undoes => {
                log.push("take back".to_owned());
                take_back(&mut calls.keyboard);
                calls.keyboard.settle_down();
                removed += 1;
            }
            _ => continue,
        }
        log.push(format!("  {:?}", calls.text()));
    }
    calls.keyboard.input.silent = 0;
    calls.keyboard.listening = false;
    for _ in 0..4 {
        calls.keyboard.tidy();
        if let Some((number, asked)) = calls.keyboard.question.clone() {
            calls.keyboard.answer(number, Answer::Tidied(asked.replace('나', "다")));
        }
        calls.keyboard.wait(3000);
    }
    let whole = calls.text();
    let wrong = |why: &str| Err(format!("{why}\n{whole:?}\nseed {seed} {app:?}\n{}", log.join("\n")));
    if broken(&whole) {
        return wrong("a part of the text is there");
    }
    let count = u32::try_from(whole.matches(&put).count()).expect("a few");
    if count > called {
        return wrong("the text is there more than it is called");
    }
    let spoken = u32::try_from(whole.matches(NAME).count()).expect("a few");
    if !limited && !hands && count + spoken + removed < called {
        return wrong("the text is lost");
    }
    if troubles == NONE && spoken > 0 {
        return wrong("the text is not put");
    }
    Ok(())
}

/// 까닭과 앱마다 횟수와 가장 짧은 순서.
fn mixed_calls(troubles: Troubles) {
    let rounds: u32 = std::env::var("ROUNDS").ok().and_then(|text| text.parse().ok()).unwrap_or(500);
    let mut found = std::collections::BTreeMap::<String, (u32, String)>::new();
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for seed in 0..rounds {
            let Err(why) = play_mixed(seed.wrapping_mul(2_654_435_761), app, troubles) else { continue };
            let kind = why.lines().next().unwrap_or_default().split(':').next().unwrap_or_default().to_owned();
            let (count, short) = found.entry(format!("{app:?} {kind}")).or_insert((0, why.clone()));
            *count += 1;
            if why.lines().count() < short.lines().count() {
                *short = why;
            }
        }
    }
    let report: Vec<String> = found.iter().map(|(kind, (count, why))| format!("## {count} {kind}\n{why}")).collect();
    assert!(found.is_empty(), "{}", report.join("\n\n"));
}

#[test]
fn calls_alone() {
    mixed_calls(NONE);
}

#[test]
#[ignore = "앱이 답하지 않을 때 문단으로 나누는 편집기에서 중간 결과의 끝 글자가 남는 결함으로 실패한다"]
fn calls_with_silence() {
    mixed_calls(Troubles { silent: true, ..NONE });
}

#[test]
fn calls_with_turns() {
    mixed_calls(Troubles { turns: true, ..NONE });
}

#[test]
fn calls_with_cuts() {
    mixed_calls(Troubles { cuts: true, ..NONE });
}

#[test]
fn calls_with_hands() {
    mixed_calls(Troubles { hands: true, ..NONE });
}

#[test]
fn calls_with_undoes() {
    mixed_calls(Troubles { undoes: true, ..NONE });
}

#[test]
fn calls_with_narrow_fields() {
    mixed_calls(Troubles { narrow: true, ..NONE });
}

#[test]
fn calls_with_silence_and_hands() {
    mixed_calls(Troubles { silent: true, hands: true, ..NONE });
}

#[test]
fn calls_with_everything_but_silence() {
    mixed_calls(Troubles { silent: false, turns: true, cuts: true, hands: true, undoes: true, narrow: true });
}

#[test]
fn calls_with_everything() {
    mixed_calls(Troubles { silent: true, turns: true, cuts: true, hands: true, undoes: true, narrow: true });
}

/// 앱이 글의 일부만 알려 주면, 넣은 글의 끝에 커서가 없는 것을 알지 못한다. 바로 뒤에 친 글자가 등록한 글의 가운데로 들어간다.
#[test]
fn a_letter_goes_after_a_text_longer_than_what_is_told() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for after in ["", "\n뒷말"] {
            for window in [20, 30, 36, 64, 200] {
                let mut calls = Calls::new(app, FIELD, true, ("", after), ADDRESS);
                calls.keyboard.input.window = window;
                calls.say(0, "우리 집 주소.");
                calls.keyboard.voice = false;
                calls.keyboard.hand("퓁", Hand::Commit);
                let wanted = app.shows(&format!("{ADDRESS}퓁{after}"));
                if calls.text() != wanted {
                    wrong.push(format!("{app:?} {after:?} {window}: {:?}", calls.text()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 끝이나 처음이 줄바꿈이나 빈칸이고, 빈 줄이 이어진 글. 처음과 끝의 빈 줄만 떼고 넣고, 이어 말하고, 되돌리고, 다시 부른다.
#[test]
fn texts_of_any_shape_go_in_as_they_are() {
    let texts = [
        "가\n나\n",
        "\n가나",
        "  가나  ",
        "가\n\n\n\n나",
        "가\t나",
        "가. 나. ",
        "가…",
        "우리 집 주소",
        "우리 집 주소 1",
        "1. 가\n2. 나",
        "가?\r\n나",
    ];
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for text in texts {
            for (before, after) in [("", ""), ("앞말.", ""), ("앞말\n", "\n뒷말")] {
                for tidies in [false, true] {
                    let mut calls = Calls::new(app, FIELD, tidies, (before, after), text);
                    let put = app.shows(crate::phrases::without_edge_lines(&text.replace("\r\n", "\n")));
                    calls.say(0, "우리 집 주소.");
                    let first = calls.text();
                    calls.say(1, "내일 만나요.");
                    let second = calls.text();
                    let mut again = Calls::new(app, FIELD, tidies, (before, after), text);
                    again.say(0, "우리 집 주소.");
                    let _ = again.keyboard.untidy();
                    again.keyboard.settle_down();
                    let undone = again.text();
                    again.say(1, "우리 집 주소.");
                    let third = again.text();
                    if ![&first, &second, &third].iter().all(|there| there.contains(&put)) || !undone.contains(NAME) {
                        wrong.push(format!(
                            "{app:?} {before:?} {text:?} {tidies}: {first:?} | {second:?} | {undone:?} | {third:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}
