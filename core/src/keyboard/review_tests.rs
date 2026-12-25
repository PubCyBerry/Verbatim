//! 저절로 정리된 글과 목록의 앞뒤에서, 앱의 성격마다 순서를 섞어 본다. `ignore`가 붙은 것은 지금 실패한다.
//!
//! 모두 돌리려면 `cargo test --package verbatim-core field_tests::review -- --include-ignored`를 쓴다.

use super::{super::card::Card, *};

const LIST: &str = "할 일\n- 보고서\n- 장 보기";
const LONG: &str = "내일은 빨래 청소 설거지.";
const LONG_LIST: &str = "내일:\n- 빨래\n- 청소\n- 설거지";

/// 앱이 넣은 `LIST`의 뒤에 커서가 있는 키보드.
fn after_list(app: App) -> Keyboard {
    let mut keyboard = Keyboard::new(app, FIELD, true, (LIST, ""));
    let text = keyboard.input.text();
    keyboard.listing.put(&Site::default(), &text);
    keyboard
}

/// 마이크를 눌러 `text`를 말하고 끝낸다. 물으면 `answer`로 답하고, 없으면 고칠 것이 없다고 답한다.
fn say(keyboard: &mut Keyboard, text: &str, answer: Option<&str>) {
    let id = keyboard.next;
    keyboard.start();
    keyboard.next = id + 1;
    hear(keyboard, id, text);
    keyboard.listening = false;
    keyboard.tidy();
    keyboard.wait(500);
    reply(keyboard, answer);
}

fn hear(keyboard: &mut Keyboard, id: i32, text: &str) {
    let first: String = text.chars().take(2).collect();
    for (state, text) in
        [(SegmentState::Listening, first.as_str()), (SegmentState::Queued, first.as_str()), (SegmentState::Done, text)]
    {
        let language = Some("ko".to_owned());
        keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
        keyboard.tidy();
        keyboard.wait(300);
    }
}

fn reply(keyboard: &mut Keyboard, answer: Option<&str>) {
    if let Some((number, _)) = keyboard.question.clone() {
        let answer = answer.map_or(Answer::Same, |text| Answer::Tidied(text.to_owned()));
        keyboard.answer(number, answer);
    }
    keyboard.wait(3000);
}

/// "지우기"를 누른다. 앱의 `take_back`과 같다.
fn take_back(keyboard: &mut Keyboard) {
    keyboard.grip();
    let mut typing = std::mem::take(&mut keyboard.typing);
    let edits = std::mem::take(&mut typing).retract();
    done(keyboard.pen.write(&mut keyboard.input, &mut typing, edits));
    keyboard.stale = true;
    keyboard.wait(300);
}

/// 목록 뒤에 말한 글도 목록이 된 다음, 되돌리고 지우고 다시 말한다. 앞의 목록 뒤의 새 줄에서 시작해야 한다.
#[test]
fn the_first_list_is_known_after_the_second_is_gone() {
    let mut keyboard = after_list(App::Plain);
    say(&mut keyboard, LONG, Some(LONG_LIST));
    let _ = keyboard.untidy();
    keyboard.wait(300);
    take_back(&mut keyboard);
    assert_eq!(keyboard.input.text(), LIST, "only the first list is left");
    say(&mut keyboard, "우산도.", None);
    assert_eq!(keyboard.input.text(), format!("{LIST}\n우산도"));
}

/// 답을 기다리는 동안 끝에 손으로 마침표를 찍는다. 손댄 글이므로 정리하지 않아야 한다.
#[test]
fn a_typed_stop_stops_the_arranging() {
    let mut wrong = Vec::new();
    for mark in [".", "?", "~"] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, true, ("", ""));
        keyboard.next = 1;
        hear(&mut keyboard, 0, LONG);
        // 듣는 동안 먼저 확정된다.
        keyboard.wait(3000);
        keyboard.listening = false;
        keyboard.tidy();
        keyboard.wait(300);
        assert!(keyboard.question.is_some() && !keyboard.typing.speaks());
        keyboard.hand(mark, Hand::Commit);
        keyboard.tidy();
        keyboard.wait(300);
        let typed = keyboard.input.text();
        reply(&mut keyboard, Some(LONG_LIST));
        if keyboard.input.text() != typed {
            wrong.push(format!("{mark}: {typed:?} became {:?}", keyboard.input.text()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 같은 일을 줄마다 문단으로 나누는 편집기와 보통의 입력란에서 한 결과. 읽히는 글이 다른 순서와 두 글이다.
fn differs(same: impl Fn(&str, &str) -> bool) -> Vec<String> {
    let says: [(&str, Option<&str>); 5] = [
        ("우산도.", None),
        (LONG, Some(LONG_LIST)),
        ("모레 오전에는 병원에 가요.", None),
        ("회의는 본관에서 네 시에 해요.", Some("회의는 본관에서 4시에 해요.")),
        ("네.", None),
    ];
    let mut wrong = std::collections::BTreeMap::new();
    // 5는 되돌리기, 6은 지우기다.
    for first in 0..5 {
        for rest in 0..49 {
            let steps = [first, rest / 7, rest % 7];
            let run = |app: App| {
                let mut keyboard = after_list(app);
                let mut texts = Vec::new();
                for step in steps {
                    match step {
                        5 => {
                            let _ = keyboard.untidy();
                            keyboard.wait(300);
                        }
                        6 => take_back(&mut keyboard),
                        at => say(&mut keyboard, says[at].0, says[at].1),
                    }
                    texts.push(keyboard.input.text());
                }
                texts
            };
            let (plain, web) = (run(App::Plain), run(App::Paragraphs));
            if let Some(at) = (0..3).find(|&at| !same(&App::Paragraphs.shows(&plain[at]), &web[at])) {
                let steps = &steps[..=at];
                wrong.entry(steps.to_vec()).or_insert(format!("{steps:?} plain {:?} web {:?}", plain[at], web[at]));
            }
        }
    }
    wrong.into_values().collect()
}

/// 줄마다 문단으로 나누는 편집기에서 새 줄에 말한 글의 뒤에 이어 말하면, 앞 문장의 마침표가 있어야 한다.
#[test]
fn the_stop_before_the_next_text_is_kept_in_paragraphs() {
    let line = |text: &str| text.trim_end().to_owned();
    let wrong = differs(|plain, web| line(plain) == line(web));
    assert!(wrong.is_empty(), "{} orders\n{}", wrong.len(), wrong.join("\n"));
}

/// 그 편집기에서 새 줄에 말한 글을 지우면 빈 줄이 남지 않아야 한다.
#[test]
fn no_empty_line_is_left_in_paragraphs() {
    let bare = |text: &str| text.replace('.', "");
    let wrong = differs(|plain, web| bare(plain) == bare(web));
    assert!(wrong.is_empty(), "{} orders\n{}", wrong.len(), wrong.join("\n"));
}

/// 위의 둘을 빼면 두 입력란의 글이 같다.
#[test]
fn nothing_else_differs_in_paragraphs() {
    let bare = |text: &str| text.replace('.', "").replace("\n\n", "\n").trim_end().to_owned();
    let wrong = differs(|plain, web| bare(plain) == bare(web));
    assert!(wrong.is_empty(), "{} orders\n{}", wrong.len(), wrong.join("\n"));
}

/// 카드에 그은 줄. 바뀐 곳을 앞의 말로 되돌리면 말한 글이어야 한다. 이모지와 줄바꿈을 섞는다.
#[test]
fn a_card_with_emoji_and_lines_can_be_read_back() {
    let words = ["내일", "세 시에", "보자.", "🙂", "👨‍👩‍👧", "아니", "네 시에", "\n", "- 우유", "가자", "é", "봐?", "네."];
    let mut dice = Dice(7);
    let mut wrong = Vec::new();
    for _ in 0..200_000 {
        let mut pick = |count: u32| -> Vec<&str> {
            (0..=dice.pick(count)).map(|_| words[dice.pick(words.len() as u32) as usize]).collect()
        };
        let (head, gone, tail) = (pick(3).join(" "), pick(4).join(" "), pick(4).join(" "));
        let was = format!("{head} {gone} {tail}");
        for now in [format!("{head} {tail}"), tail.clone(), format!("{tail}."), head.clone()] {
            let dropped = gone.trim().trim_end_matches(['.', '?']).to_owned();
            if dropped.is_empty() || now.trim().is_empty() {
                continue;
            }
            let read = std::panic::catch_unwind(|| {
                let card = Card::dropped(&was, &now, &dropped);
                let mut text = card.text.clone();
                for part in card.parts.iter().rev() {
                    text.replace_range(part.now.clone(), &part.was);
                }
                (text, card.text)
            });
            let bare = |text: &str| text.split_whitespace().collect::<String>();
            let fine = matches!(&read, Ok((text, shown)) if bare(text) == bare(&was) && bare(shown) == bare(&now));
            if !fine && wrong.len() < 6 {
                wrong.push(format!("{was:?} => {now:?}, {dropped:?}: {read:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 목록의 뒤에서 길게 말하며 아무 순서로 섞는다. 까닭과 앱마다 횟수와 가장 짧은 순서를 센다.
fn mixed(mix: Mix, list: &'static str) {
    AFTER_LIST.set(Some(list));
    let rounds: u32 = std::env::var("ROUNDS").ok().and_then(|text| text.parse().ok()).unwrap_or(400);
    let mut found = std::collections::BTreeMap::<String, (u32, String)>::new();
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for seed in 0..rounds {
            let Err(why) = play(seed.wrapping_mul(2_654_435_761), app, FIELD, mix) else { continue };
            let kind = why.lines().next().unwrap_or_default().split([':', '~', '?', '!']).next().unwrap_or_default();
            let kind: String =
                kind.chars().filter(|c| !c.is_ascii_digit() && !('\u{ac00}'..='\u{d7a3}').contains(c)).collect();
            let (count, shortest) = found.entry(format!("{mix:?} {app:?} {kind}")).or_insert((0, why.clone()));
            *count += 1;
            if why.lines().count() < shortest.lines().count() {
                *shortest = why;
            }
        }
    }
    AFTER_LIST.set(None);
    let report: Vec<String> = found.iter().map(|(kind, (count, why))| format!("## {count} {kind}\n{why}")).collect();
    assert!(found.is_empty(), "{}", report.join("\n\n"));
}

#[test]
#[ignore = "아직 고치지 못한 순서가 있다"]
fn after_a_list_speech() {
    mixed(Mix::Speech, PUT_LIST);
}

#[test]
#[ignore = "오래된 결함이 남아 있다. 두 판의 횟수를 견줄 때 쓴다"]
fn after_numbers_speech() {
    mixed(Mix::Speech, PUT_NUMBERS);
}

#[test]
#[ignore = "아직 고치지 못한 순서가 있다"]
fn after_a_list_user() {
    mixed(Mix::User, PUT_LIST);
}

#[test]
#[ignore = "오래된 결함이 남아 있다. 두 판의 횟수를 견줄 때 쓴다"]
fn after_numbers_user() {
    mixed(Mix::User, PUT_NUMBERS);
}

#[test]
#[ignore = "아직 고치지 못한 순서가 있다"]
fn after_a_list_app() {
    mixed(Mix::App, PUT_LIST);
}

#[test]
#[ignore = "오래된 결함이 남아 있다. 두 판의 횟수를 견줄 때 쓴다"]
fn after_numbers_app() {
    mixed(Mix::App, PUT_NUMBERS);
}

#[test]
#[ignore = "아직 고치지 못한 순서가 있다"]
fn after_a_list_end() {
    mixed(Mix::End, PUT_LIST);
}

#[test]
#[ignore = "오래된 결함이 남아 있다. 두 판의 횟수를 견줄 때 쓴다"]
fn after_numbers_end() {
    mixed(Mix::End, PUT_NUMBERS);
}

/// 글자 수를 제한하는 입력란. 정리한 글이 다 들어가지 않으면 다듬지 않을 때와 같아야 한다.
#[test]
fn limited_fields_keep_the_spoken_text() {
    let mut wrong = Vec::new();
    let says = [(LONG, LONG_LIST), ("회의는 본관에서 네 시에 해요.", "회의 안내\n- 본관\n- 4시")];
    for app in [App::Plain, App::Paragraphs, App::Restless] {
        for before in ["", LIST] {
            for (text, answer) in says {
                for room in 1..40 {
                    let run = |tidies: bool| {
                        let mut keyboard = if before.is_empty() {
                            Keyboard::new(app, FIELD, tidies, ("", ""))
                        } else {
                            after_list(app)
                        };
                        keyboard.tidies = tidies;
                        keyboard.input.limit = keyboard.input.text.len() + room;
                        say(&mut keyboard, text, Some(answer));
                        keyboard
                    };
                    let (mut keyboard, plain) = (run(true), run(false).input.text());
                    let there = keyboard.input.text();
                    let whole = there.ends_with(&app.shows(answer));
                    if there != plain && !whole {
                        wrong.push(format!("{app:?} room {room}: {there:?}, wanted {plain:?}"));
                        continue;
                    }
                    if whole {
                        let _ = keyboard.untidy();
                        keyboard.wait(300);
                        if keyboard.input.text() != plain && keyboard.input.text() != there {
                            wrong.push(format!(
                                "{app:?} room {room} undone: {:?}, wanted {plain:?}",
                                keyboard.input.text()
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 커서의 둘레만 알려 주는 앱. 글 전체를 알려 줄 때와 결과가 같아야 한다.
#[test]
fn a_field_told_in_part_ends_the_same() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Paragraphs, App::Restless] {
        for window in [20, 30, 45, 64, 100] {
            for after in ["", "\n뒤에 적어 둔 글이 조금 더 있습니다."] {
                let run = |window: usize| {
                    let long = format!("{}\n{LIST}", "앞에 적어 둔 글. ".repeat(12).trim_end());
                    let mut keyboard = Keyboard::new(app, FIELD, true, (&long, after));
                    let end = keyboard.input.near().expect("it answers");
                    keyboard.listing.put(&Site::default(), &end);
                    keyboard.input.window = window;
                    let mut texts = Vec::new();
                    say(&mut keyboard, LONG, Some(LONG_LIST));
                    texts.push(keyboard.input.text());
                    let _ = keyboard.untidy();
                    keyboard.wait(300);
                    texts.push(keyboard.input.text());
                    say(&mut keyboard, "회의는 본관에서 네 시에 해요.", Some("회의 안내\n- 본관\n- 4시"));
                    texts.push(keyboard.input.text());
                    texts
                };
                // 알려 주는 범위가 되돌릴 글보다 짧으면 그 글이 거기 있는지 볼 수 없어 되돌리지 않는다.
                if app == App::Paragraphs && window < app.shows(LONG_LIST).chars().count() {
                    continue;
                }
                let (all, part) = (run(usize::MAX), run(window));
                if let Some(at) = (0..3).find(|&at| all[at] != part[at]) {
                    let tail = |text: &str| text.chars().skip(110).collect::<String>();
                    wrong.push(format!(
                        "{app:?} {window} step {at}: {:?}, wanted {:?}",
                        tail(&part[at]),
                        tail(&all[at])
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 목록 둘을 이어 정리한 뒤 되돌리기를 두 번 누르고 다시 말한다.
#[test]
fn undoing_twice_touches_only_the_last_text() {
    for app in [App::Plain, App::Paragraphs] {
        let mut keyboard = Keyboard::new(app, FIELD, true, ("", ""));
        say(&mut keyboard, "할 일은 보고서 쓰고 장 보는 거야.", Some(LIST));
        assert_eq!(keyboard.input.text(), app.shows(LIST));
        say(&mut keyboard, LONG, Some(LONG_LIST));
        assert_eq!(keyboard.input.text(), app.shows(&format!("{LIST}\n{LONG_LIST}")));
        assert!(keyboard.untidy().is_some());
        keyboard.wait(300);
        let once = app.shows(&format!("{LIST}\n{}", LONG.trim_end_matches('.')));
        assert_eq!(keyboard.input.text(), once, "{app:?}");
        assert!(keyboard.untidy().is_none(), "{app:?}");
        keyboard.wait(300);
        assert_eq!(keyboard.input.text(), once, "{app:?}");
    }
}

/// 번호를 붙인 목록 뒤에 말한다.
fn say_after_numbers(app: App) {
    let numbered = "할 일\n1. 보고서\n2. 장 보기";
    for (text, answer, expected) in [
        (LONG, Some(LONG_LIST), LONG_LIST),
        ("먼저 물을 끓이고 다음에 면을 넣어.", Some("1. 물 끓이기\n2. 면 넣기"), "1. 물 끓이기\n2. 면 넣기"),
        ("우산도.", None, "우산도"),
        ("셋째, 우유.", None, "3. 우유"),
    ] {
        let mut keyboard = Keyboard::new(app, FIELD, true, (numbered, ""));
        say(&mut keyboard, text, answer);
        assert_eq!(keyboard.input.text(), app.shows(&format!("{numbered}\n{expected}")), "{app:?}");
    }
}

#[test]
fn numbered_lists_are_kept_and_continued() {
    say_after_numbers(App::Plain);
}

/// 줄마다 문단으로 나누는 웹의 편집기에서도 같아야 한다. 앱이 넣은 목록일 때만이다.
#[test]
fn numbered_lists_are_continued_in_paragraphs() {
    say_after_numbers(App::Paragraphs);
}

/// 목록 뒤에 말한 글이 밑줄 친 채 화면을 돌리고, 앱이 그 글을 새 화면으로 옮기지 않는다. 다시 넣는 글도 새 줄에서 시작해야 한다.
#[test]
fn turning_puts_the_text_on_a_new_line_after_a_list() {
    let mut keyboard = after_list(App::Plain);
    keyboard.start();
    keyboard.next = 1;
    for (state, text) in [(SegmentState::Listening, "내"), (SegmentState::Queued, "내"), (SegmentState::Done, LONG)] {
        let language = Some("ko".to_owned());
        keyboard.hear(&Segment { id: 0, state, text: text.to_owned(), language, ..Segment::default() });
        keyboard.tidy();
    }
    keyboard.close(true);
    keyboard.wait(300);
    keyboard.turn();
    keyboard.tidy();
    keyboard.listening = false;
    keyboard.tidy();
    keyboard.wait(500);
    reply(&mut keyboard, None);
    assert_eq!(keyboard.input.text(), format!("{LIST}\n{}", LONG.trim_end_matches('.')));
}

/// 목록 뒤에 말하고 정리한 답을 기다리는 동안 사용자가 무언가를 한다. 그 뒤에 답이 온다.
fn asked_after_list(app: App) -> Keyboard {
    let mut keyboard = after_list(app);
    let id = keyboard.next;
    hear(&mut keyboard, id, LONG);
    for _ in 0..40 {
        if keyboard.question.is_some() {
            break;
        }
        keyboard.wait(100);
        keyboard.tidy();
    }
    assert!(keyboard.question.is_some(), "it asks");
    keyboard
}

#[test]
fn what_the_user_does_while_it_is_arranged_is_kept() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Paragraphs, App::Restless] {
        for case in ["send", "letter", "edit the list", "edit the list and come back", "move and come back"] {
            let mut keyboard = asked_after_list(app);
            let end = keyboard.input.text.len();
            let mut expected = keyboard.input.text();
            match case {
                "send" => {
                    keyboard.touch();
                    let _ = keyboard.input.clear();
                    expected.clear();
                }
                "letter" => {
                    keyboard.finish_hand();
                    keyboard.hand("가", Hand::Commit);
                    expected = keyboard.input.text();
                }
                _ => {
                    keyboard.touch();
                    keyboard.input.touch(3);
                    keyboard.wait(50);
                    let mut back = end;
                    if case != "move and come back" {
                        keyboard.finish_hand();
                        keyboard.hand("들", Hand::Commit);
                        expected = keyboard.input.text();
                        back += 1;
                    }
                    if case != "edit the list" {
                        keyboard.wait(50);
                        keyboard.touch();
                        keyboard.input.touch(back);
                    }
                }
            }
            keyboard.wait(50);
            reply(&mut keyboard, Some(LONG_LIST));
            let there = keyboard.input.text();
            let arranged = there.ends_with(&app.shows(LONG_LIST)) && case == "move and come back";
            let bare = |text: &str| text.trim_end_matches('.').to_owned();
            if bare(&there) != bare(&expected) && !arranged {
                wrong.push(format!("{app:?} {case}: {there:?}, wanted {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 글자 수를 제한하면서 커서의 둘레만 알려 주는 앱.
#[test]
fn limited_fields_told_in_part_keep_the_spoken_text() {
    let mut wrong = Vec::new();
    for room in 10..40 {
        let run = |tidies: bool| {
            let long = "앞에 적어 둔 글. ".repeat(12);
            let mut keyboard = Keyboard::new(App::Plain, FIELD, tidies, (&long, ""));
            keyboard.input.window = 40;
            keyboard.input.limit = keyboard.input.text.len() + room;
            say(&mut keyboard, LONG, Some(LONG_LIST));
            keyboard.input.text().chars().skip(120).collect::<String>()
        };
        let (there, plain) = (run(true), run(false));
        if there != plain && !there.ends_with(LONG_LIST) {
            wrong.push(format!("room {room}: {there:?}, wanted {plain:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 웹의 편집기에서 목록 뒤의 글이 밑줄 친 채 화면을 돌린다. 말한 글이 남아야 한다.
#[test]
fn turning_keeps_the_text_after_a_list() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Paragraphs] {
        for forgets in [false, true] {
            let mut keyboard = after_list(app);
            keyboard.start();
            let language = Some("ko".to_owned());
            let said = Segment { state: SegmentState::Done, text: LONG.to_owned(), language, ..Segment::default() };
            keyboard.hear(&Segment { state: SegmentState::Listening, text: "내".to_owned(), ..said.clone() });
            keyboard.hear(&Segment { state: SegmentState::Queued, text: "내".to_owned(), ..said.clone() });
            keyboard.hear(&said);
            keyboard.close(forgets);
            keyboard.wait(300);
            let goes_on = keyboard.turn();
            keyboard.tidy();
            keyboard.wait(3000);
            let text = keyboard.input.text();
            if text.matches("내일은 빨래 청소 설거지").count() != 1 {
                wrong.push(format!("{app:?} forgets={forgets} goes_on={goes_on}: {text:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 앱이 잠깐 답하지 않는 동안 목록 뒤에 말하고 손으로 친다.
#[test]
#[ignore = "앱이 답하지 않으면 문단으로 나누는 편집기인지, 커서가 글의 끝에 있는지 알 수 없다"]
fn a_letter_typed_while_the_app_is_silent_goes_after_the_text() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Paragraphs] {
        for list in [true, false] {
            let mut keyboard = if list { after_list(app) } else { Keyboard::new(app, FIELD, true, ("앞말", "")) };
            keyboard.input.silent = keyboard.input.now + 2000;
            let id = keyboard.next;
            hear(&mut keyboard, id, "우산도.");
            keyboard.finish_hand();
            keyboard.hand("가", Hand::Commit);
            let text = keyboard.input.text();
            if !text.contains("우산도가") && !text.contains("우산도.가") {
                wrong.push(format!("{app:?} list={list}: {text:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 목록이 없을 때. 화면을 돌려도 말한 글이 남는다.
#[test]
fn turning_keeps_the_text_without_a_list() {
    for (app, before) in [(App::Plain, "앞말"), (App::Paragraphs, "앞말"), (App::Paragraphs, "앞말\n둘째 줄")]
    {
        let mut keyboard = Keyboard::new(app, FIELD, true, (before, ""));
        keyboard.start();
        for state in [SegmentState::Listening, SegmentState::Queued, SegmentState::Done] {
            keyboard.hear(&Segment { state, text: LONG.to_owned(), ..Segment::default() });
        }
        keyboard.close(true);
        keyboard.wait(300);
        keyboard.turn();
        keyboard.tidy();
        keyboard.wait(3000);
        let text = keyboard.input.text();
        assert_eq!(text.matches("내일은 빨래 청소 설거지").count(), 1, "{app:?} {text:?}");
    }
}

/// 글의 일부만 알려 주는 웹의 편집기에서, 목록이 없던 칸의 글을 정리하고 되돌린다.
#[test]
fn a_first_list_told_in_part_can_be_undone() {
    let long = "앞에 적어 둔 글. ".repeat(12);
    let run = |window: usize| {
        let mut keyboard = Keyboard::new(App::Paragraphs, FIELD, true, (&long, ""));
        keyboard.input.window = window;
        say(&mut keyboard, LONG, Some(LONG_LIST));
        let arranged = keyboard.input.text();
        let _ = keyboard.untidy();
        keyboard.wait(300);
        [arranged, keyboard.input.text()]
    };
    assert_eq!(run(40), run(usize::MAX));
}

/// 목록 뒤에 말하는 도중 화면을 돌리고 이어 말해도 빈 줄이 늘지 않는다.
#[test]
fn turning_adds_no_empty_line_after_a_list() {
    for app in [App::Plain, App::Paragraphs] {
        let mut keyboard = after_list(app);
        keyboard.start();
        keyboard.next = 1;
        for (state, text) in
            [(SegmentState::Listening, "내일"), (SegmentState::Listening, "내일은 빨래"), (SegmentState::Done, LONG)]
        {
            keyboard.hear(&Segment { state, text: text.to_owned(), ..Segment::default() });
            keyboard.tidy();
            keyboard.wait(300);
            keyboard.close(false);
            keyboard.wait(300);
            assert!(keyboard.turn(), "{app:?}");
            keyboard.tidy();
        }
        keyboard.wait(3000);
        let whole = app.shows(&format!("{LIST}\n{}", LONG.trim_end_matches('.')));
        assert_eq!(keyboard.input.text().trim_end_matches('.'), whole, "{app:?}");
    }
}

/// 보통의 입력란에서 빈 줄을 두고 적은 번호 문단은 목록이 아니다. 웹의 칸에서도 줄바꿈이 섞여 있으면 마찬가지다.
#[test]
fn numbered_paragraphs_written_by_hand_go_on_in_the_same_line() {
    let wrote = "1. 서론을 먼저 쓴다.\n\n2. 본론은 나중에 쓴다.";
    for (web, before) in [(false, wrote.to_owned()), (true, format!("보고서\n{wrote}"))] {
        let mut keyboard = Keyboard::new(App::Plain, Field { web, ..FIELD }, true, (&before, ""));
        say(&mut keyboard, "그리고 결론도 쓴다.", None);
        assert_eq!(keyboard.input.text(), format!("{before} 그리고 결론도 쓴다"), "{web}");
    }
}

/// 목록에 이모지가 있어도 화면을 돌리면 새 줄에 다시 넣는다.
#[test]
fn turning_knows_a_list_with_emoji() {
    let list = format!("{}\n- 케이크 \u{1f382}\u{1f382}\n- 장 보기", "앞에 적어 둔 글. ".repeat(12).trim_end());
    let mut keyboard = Keyboard::new(App::Plain, FIELD, true, (&list, ""));
    let text = keyboard.input.near().expect("it answers");
    keyboard.listing.put(&Site::default(), &text);
    keyboard.start();
    for (state, text) in [(SegmentState::Listening, "내"), (SegmentState::Done, LONG)] {
        keyboard.hear(&Segment { state, text: text.to_owned(), ..Segment::default() });
    }
    keyboard.close(true);
    keyboard.wait(300);
    assert!(keyboard.turn());
    keyboard.tidy();
    keyboard.wait(3000);
    assert_eq!(keyboard.input.text().trim_end_matches('.'), format!("{list}\n{}", LONG.trim_end_matches('.')));
}

/// 사용자가 빈 줄을 두고 적은 번호 문단의 뒤에 말한다. 같은 문단에 이어져야 한다.
#[test]
fn numbered_paragraphs_with_a_blank_line_go_on_in_the_same_line() {
    for text in ["1. 서론을 먼저 쓴다\n\n2. 본론은 나중에 쓴다", "2023. 봄\n\n2024. 여름"] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, true, (text, ""));
        say(&mut keyboard, "그리고 결론도 쓴다.", None);
        assert_eq!(keyboard.input.text(), format!("{text} 그리고 결론도 쓴다"));
    }
}

/// 커서 앞을 다시 읽은 것이 이모지 때문에 기억한 것보다 짧아도, 목록의 뒤라는 것을 잊지 않는다.
#[test]
fn turning_after_a_long_list_with_an_emoji_keeps_the_new_line() {
    let list = format!("{}🙂 {LIST}", "앞에 적어 둔 글이 조금 있습니다. ".repeat(4));
    let mut listing = Listing::default();
    listing.put(&Site::default(), &list);
    let around = listing.read(&Site::default(), list.clone(), String::new());
    let mut typing = Typing::new(around, FIELD, 0);
    let said = Segment { state: SegmentState::Queued, text: "우산도".to_owned(), ..Segment::default() };
    typing.update(&said);
    let near = crate::keyboard::nearest(&list);
    typing.rejoin(FIELD, Reading::Text(near), Some(""), 1).expect("it goes on");
    let edits = typing.update(&Segment { state: SegmentState::Done, ..said });
    assert!(matches!(&edits[..], [Edit::Commit(text)] if text.starts_with('\n')), "{edits:?}");
}

/// 앱이 넣은 목록의 뒤에서 말하는 도중 화면을 돌리고, 앱이 밑줄 친 글을 옮기지 않는다. 앞의 글이 [`BEFORE`]보다 길어도 같다.
#[test]
fn turning_after_a_long_list_keeps_the_text_on_a_new_line() {
    let mut wrong = Vec::new();
    let long = "앞에 적어 둔 글이 조금 있습니다. ".repeat(4);
    let lists = [LIST.to_owned(), format!("{long}\n{LIST}")];
    for app in [App::Plain, App::Paragraphs] {
        for list in &lists {
            let mut keyboard = Keyboard::new(app, FIELD, true, (list, ""));
            let text = keyboard.input.text();
            keyboard.listing.put(&Site::default(), &text);
            keyboard.start();
            let language = Some("ko".to_owned());
            let said =
                Segment { state: SegmentState::Done, text: "우산도.".to_owned(), language, ..Segment::default() };
            keyboard.hear(&Segment { state: SegmentState::Listening, text: "우".to_owned(), ..said.clone() });
            keyboard.hear(&Segment { state: SegmentState::Queued, text: "우산".to_owned(), ..said.clone() });
            keyboard.close(true);
            keyboard.wait(300);
            let goes_on = keyboard.turn();
            if goes_on {
                keyboard.hear(&said);
                keyboard.tidy();
            }
            keyboard.wait(3000);
            let text = keyboard.input.text();
            if text.trim_end_matches('.') != app.shows(&format!("{list}\n우산도")) {
                let end: Vec<char> = text.chars().rev().take(14).collect();
                let end: String = end.into_iter().rev().collect();
                wrong.push(format!("{app:?} {} units, goes_on={goes_on}: {end:?}", list.encode_utf16().count()));
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 앱이 넣은 번호 목록 뒤에 항목을 하나씩 말로 더한다. 마이크를 다시 눌러도 번호가 이어지고, 사용자가 손댄 뒤에는 잇지 않는다.
#[test]
fn numbers_go_on_until_the_list_is_changed_by_hand() {
    for app in [App::Plain, App::Paragraphs] {
        let mut keyboard = Keyboard::new(app, FIELD, true, (PUT_NUMBERS, ""));
        say(&mut keyboard, "셋째, 우유.", None);
        say(&mut keyboard, "넷째, 달걀.", None);
        let four = format!("{PUT_NUMBERS}\n3. 우유\n4. 달걀");
        assert_eq!(keyboard.input.text(), app.shows(&four), "{app:?}");
        // 두 번째 목록을 넣고 되돌리고 지워도 앞의 목록에 이어진다.
        say(&mut keyboard, LONG, Some(LONG_LIST));
        assert!(keyboard.untidy().is_some(), "{app:?}");
        keyboard.wait(300);
        take_back(&mut keyboard);
        assert_eq!(keyboard.input.text(), app.shows(&four), "{app:?}");
        say(&mut keyboard, "다섯째, 두부.", None);
        assert_eq!(keyboard.input.text(), app.shows(&format!("{four}\n5. 두부")), "{app:?}");
    }
    // 웹의 편집기에서 마지막 항목을 손으로 고쳤다. 글만으로는 사용자가 적은 문단과 가를 수 없다.
    let mut keyboard = Keyboard::new(App::Paragraphs, FIELD, true, (PUT_NUMBERS, ""));
    keyboard.finish_hand();
    keyboard.hand("서", Hand::Commit);
    keyboard.wait(300);
    say(&mut keyboard, "셋째, 우유.", None);
    let there = keyboard.input.text();
    assert!(!there.contains("3. 우유") && there.contains("장 보기서"), "{there:?}");
}

/// 말한 글의 가운데에 줄바꿈이 있어도, 화면을 돌리거나 손으로 친 뒤에 온 결과를 잃지 않는다.
#[test]
fn a_break_inside_the_spoken_text_is_read_in_paragraphs() {
    for (list, first) in [(PUT_LIST, "- 달걀"), (PUT_NUMBERS, "3. 달걀")] {
        for (app, turns) in [(App::Plain, true), (App::Paragraphs, true), (App::Paragraphs, false)] {
            let mut keyboard = Keyboard::new(app, FIELD, true, (list, ""));
            let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
                keyboard.tidy();
            };
            keyboard.next = 2;
            hear(&mut keyboard, 0, SegmentState::Queued, "");
            hear(&mut keyboard, 1, SegmentState::Listening, "");
            keyboard.listening = false;
            hear(&mut keyboard, 1, SegmentState::Queued, "두부");
            hear(&mut keyboard, 0, SegmentState::Done, first);
            if turns {
                keyboard.close(false);
                keyboard.wait(300);
                assert!(keyboard.turn(), "{app:?}");
            }
            keyboard.hand("도", Hand::Commit);
            keyboard.wait(300);
            hear(&mut keyboard, 1, SegmentState::Done, "두부랑 콩나물");
            let whole = app.shows(&format!("{list}\n{first}\n두부랑 콩나물도"));
            assert_eq!(keyboard.input.text(), whole, "{app:?} {turns}");
        }
    }
}

/// 새 줄로 나뉜 말의 뒤쪽을 다듬은 뒤에도 되돌린다.
#[test]
fn tidied_text_with_a_break_can_be_undone() {
    for app in [App::Plain, App::Paragraphs] {
        let mut keyboard = Keyboard::new(app, FIELD, true, (PUT_NUMBERS, ""));
        keyboard.start();
        keyboard.next = 2;
        hear(&mut keyboard, 0, "셋째, 달걀.");
        keyboard.wait(3000);
        hear(&mut keyboard, 1, "음, 회의는 본관에서 해요.");
        reply(&mut keyboard, Some("회의는 본관에서 해요."));
        let whole = |last: &str| app.shows(&format!("{PUT_NUMBERS}\n3. 달걀\n{last}"));
        let there = |keyboard: &Keyboard| keyboard.input.text().trim_end_matches('.').to_owned();
        assert_eq!(there(&keyboard), whole("회의는 본관에서 해요"), "{app:?}");
        assert!(keyboard.untidy().is_some(), "{app:?}");
        assert_eq!(there(&keyboard), whole("음, 회의는 본관에서 해요"), "{app:?}");
    }
}

/// 웹의 편집기에서 앱이 넣은 번호 목록의 항목이 길다. 마이크를 다시 눌러 항목을 하나씩 더한다.
#[test]
fn long_numbers_go_on_in_paragraphs() {
    let list = "할 일\n1. 다음 주 월요일까지 분기 보고서를 다 써서 팀장님께 메일로 보내기\n2. 퇴근하는 길에 마트에 들러 우유 두 팩과 식빵 한 봉지와 달걀 한 판을 사기";
    for app in [App::Plain, App::Paragraphs] {
        let mut keyboard = Keyboard::new(app, FIELD, true, ("", ""));
        say(&mut keyboard, "할 일은 보고서 쓰고 장 보는 거야.", Some(list));
        assert_eq!(keyboard.input.text(), app.shows(list));
        say(&mut keyboard, "셋째, 우유.", None);
        assert_eq!(keyboard.input.text(), app.shows(&format!("{list}\n3. 우유")), "{app:?}");
        say(&mut keyboard, "넷째, 달걀.", None);
        assert_eq!(keyboard.input.text(), app.shows(&format!("{list}\n3. 우유\n4. 달걀")), "{app:?}");
    }
}

/// 문단으로 나누는 편집기에서 읽은 글의 줄 수(빈 줄까지)가 새 글의 줄 수와 우연히 같아도, 줄 사이는 다른 줄과 같다.
#[test]
fn a_text_with_as_many_lines_as_what_is_read_keeps_its_breaks() {
    let texts = ["가나 다라\n마바", "가나 다라\n마바\n사아", "가나\n마바"];
    let news = ["하나", "하나\n둘", "하나\n둘\n셋", "하나\n둘\n셋\n넷", "하나\n둘\n셋\n넷\n다섯", "가나\n둘\n마바"];
    for app in [App::Plain, App::Paragraphs] {
        for before in ["", "앞말"] {
            for (from, to) in texts.iter().flat_map(|from| news.map(|to| (from, to))) {
                let lead = if before.is_empty() { "" } else { "\n" };
                let mut input = Input::new(app, (&format!("{before}{lead}{from}"), "\n뒷말"));
                let [from, to] = [from, to].map(|text| format!("{lead}{text}"));
                let swap = Swap { place: Place::Behind, from, to, end: None, before: None };
                let put = done(swap.put(&mut input));
                assert!(matches!(put, Put::Whole(..)), "{app:?} {swap:?} {put:?}");
                assert_eq!(input.text(), app.shows(&format!("{before}{}\n뒷말", swap.to)), "{app:?} {swap:?}");
            }
        }
    }
}

/// 말로 더한 번호 항목의 끝에 손으로 글자를 이어 친 뒤 다시 말한다. 앞의 말에 밑줄이 있든 없든 새 줄에서 시작한다.
#[test]
fn speech_after_a_typed_item_starts_a_new_line_whenever_it_was_typed() {
    let item = format!("{PUT_NUMBERS}\n3. 우유");
    for app in [App::Plain, App::Paragraphs] {
        for settled in [false, true] {
            // 쉼표나 띄어쓰기를 쳤으면 그 항목에 이어 말하려는 것이다. 그 뒤에 글자를 더 치면 다시 항목의 끝이다.
            for (typed, said, last) in [
                ("도", "내일은 병원에 가요.", "도\n내일은 병원에 가요"),
                ("도", "넷째, 달걀.", "도\n4. 달걀"),
                (", 빵", "내일은 병원에 가요.", ", 빵\n내일은 병원에 가요"),
                (", ", "식빵.", ", 식빵"),
                (" ", "두 팩.", " 두 팩"),
            ] {
                let mut keyboard = Keyboard::new(app, FIELD, true, (PUT_NUMBERS, ""));
                keyboard.start();
                keyboard.next = 2;
                hear(&mut keyboard, 0, "셋째, 우유.");
                if settled {
                    keyboard.wait(3000);
                }
                assert_ne!(keyboard.typing.speaks(), settled);
                for letter in typed.chars() {
                    keyboard.hand(&letter.to_string(), Hand::Commit);
                }
                keyboard.wait(100);
                hear(&mut keyboard, 1, said);
                keyboard.wait(3000);
                let whole = app.shows(&format!("{item}{last}"));
                assert_eq!(keyboard.input.text().trim_end_matches('.'), whole, "{app:?} settled={settled}");
            }
        }
    }
}

/// 확정하지 않은 글이 여러 줄일 때 화면을 돌리고, 앱이 밑줄 친 글을 옮기지 않는다. 웹의 편집기에서는 밑줄이 마지막 줄에만 있어 윗줄은 남는다.
#[test]
fn turning_keeps_a_text_of_several_lines() {
    let long = format!("{}\n{PUT_NUMBERS}", "앞에 적어 둔 글이 조금 있습니다. ".repeat(4).trim_end());
    for app in [App::Plain, App::Paragraphs] {
        for list in [PUT_NUMBERS, &long] {
            for forgets in [false, true] {
                let mut keyboard = Keyboard::new(app, FIELD, true, (list, ""));
                let text = keyboard.input.text();
                keyboard.listing.put(&Site::default(), &text);
                keyboard.start();
                keyboard.next = 2;
                let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                    keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
                    keyboard.tidy();
                };
                hear(&mut keyboard, 0, SegmentState::Queued, "");
                hear(&mut keyboard, 1, SegmentState::Listening, "내일은");
                hear(&mut keyboard, 0, SegmentState::Done, "셋째, 우유.");
                assert!(keyboard.typing.composed().trim_start().contains('\n'), "{:?}", keyboard.typing.composed());
                keyboard.close(forgets);
                keyboard.wait(300);
                assert!(keyboard.turn(), "{app:?} {forgets}");
                hear(&mut keyboard, 1, SegmentState::Done, "내일은 병원에 가요.");
                keyboard.wait(3000);
                let whole = app.shows(&format!("{list}\n3. 우유\n내일은 병원에 가요"));
                assert_eq!(keyboard.input.text().trim_end_matches('.'), whole, "{app:?} {forgets}");
            }
        }
    }
}
