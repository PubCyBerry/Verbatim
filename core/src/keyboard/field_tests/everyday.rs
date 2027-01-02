//! 사람이 날마다 하는 순서. 끊김이나 늦은 답처럼 드문 일은 섞지 않는다.

use super::*;

/// 입력란의 글, 커서의 자리, 말하기 전에 골라 둔 범위.
type Place = (&'static str, &'static str, Option<(usize, usize)>);

const PLACES: [(&str, Place); 7] = [
    ("빈 칸", ("", "", None)),
    ("글의 뒤", ("앞말 ", "", None)),
    ("글의 가운데", ("앞말 ", " 뒷말", None)),
    ("줄의 뒤", ("앞줄\n", "", None)),
    ("낱말을 고름", ("첫말 고름 끝말", "", Some((3, 5)))),
    ("끝 낱말을 고름", ("첫말 고름", "", Some((3, 5)))),
    ("모두 고름", ("첫말 고름 끝말", "", Some((0, 8)))),
];

const ACTS: [&str; 22] = [
    "그대로",
    "조합",
    "조합하고 띄움",
    "글자",
    "지움",
    "네 번 지움",
    "줄 바꿈",
    "보냄",
    "맨 앞으로",
    "가운데로",
    "앞 낱말 고름",
    "말한 낱말 고름",
    "모두 고름",
    "모두 고르고 지움",
    "말한 글 삭제",
    "실행취소",
    "닫음",
    "닫았다 엶",
    "화면 돌림",
    "마이크 다시",
    "고르고 마이크 다시",
    "말한 것 고르고 마이크 다시",
];

const TIMES: [&str; 6] = ["말하기 전", "첫 글 뒤", "둘째 글 뒤", "첫 말 뒤", "마친 뒤", "정리한 뒤"];

fn say(keyboard: &mut Keyboard, parted: bool, id: i32, state: SegmentState, text: &str) {
    keyboard.next = keyboard.next.max(id + 1);
    let text = if keyboard.partials || state == SegmentState::Done { text } else { "" };
    let segment = Segment { id, state, text: text.to_owned(), language: Some("ko".to_owned()), ..Segment::default() };
    if parted {
        keyboard.late(&segment);
    } else {
        keyboard.hear(&segment);
        keyboard.tidy();
    }
}

fn choose(keyboard: &mut Keyboard, range: Range<usize>) {
    keyboard.input.touch(range.end);
    keyboard.input.chosen = Some(range).filter(|range| !range.is_empty());
    keyboard.input.tell();
}

/// 사용자가 한 일. 보낸 글을 돌려준다.
fn act(keyboard: &mut Keyboard, name: &str, parted: &mut bool) -> String {
    let length = keyboard.input.text.len();
    match name {
        "조합" | "조합하고 띄움" => {
            keyboard.voice = false;
            for text in ["ㅋ", "쿄", "쿈"] {
                keyboard.hand(text, Hand::Compose);
                keyboard.wait(120);
            }
            if name == "조합하고 띄움" {
                keyboard.hand("", Hand::Finish);
                keyboard.hand(" ", Hand::Commit);
            }
        }
        "글자" => keyboard.hand("7", Hand::Commit),
        "지움" | "네 번 지움" => {
            for _ in 0..if name == "지움" { 1 } else { 4 } {
                keyboard.hand("", Hand::Erase);
                keyboard.wait(60);
            }
        }
        "줄 바꿈" => keyboard.hand("\n", Hand::Commit),
        "보냄" => {
            keyboard.touch();
            let sent = keyboard.input.clear();
            keyboard.reopen_once();
            return sent;
        }
        "맨 앞으로" => keyboard.move_cursor(0),
        "가운데로" => keyboard.move_cursor(length / 2),
        "앞 낱말 고름" => choose(keyboard, 0..2.min(length)),
        "말한 낱말 고름" => {
            let text: String = keyboard.input.text.iter().collect();
            let Some(at) = text.find("아침") else { return String::new() };
            let at = text[..at].chars().count();
            choose(keyboard, at..at + 2);
        }
        "모두 고름" => choose(keyboard, 0..length),
        "모두 고르고 지움" => {
            choose(keyboard, 0..length);
            keyboard.wait(200);
            // 앱이 고른 글을 지운다.
            keyboard.input.clear();
            keyboard.input.tell();
        }
        "말한 글 삭제" => take_back(keyboard),
        "실행취소" => drop(keyboard.untidy()),
        "닫음" => {
            keyboard.part();
            *parted = true;
        }
        "닫았다 엶" | "화면 돌림" => {
            keyboard.restarts = name == "닫았다 엶";
            keyboard.close(false);
            keyboard.input.now += 300;
            keyboard.turn();
        }
        "고르고 마이크 다시" | "말한 것 고르고 마이크 다시" => {
            let text: String = keyboard.input.text.iter().collect();
            let word = if name.starts_with("말한") { "아침" } else { "첫말" };
            let Some(at) = text.find(word) else { return String::new() };
            let at = text[..at].chars().count();
            choose(keyboard, at..at + 2);
            keyboard.wait(300);
            keyboard.listening = false;
            keyboard.tidy();
            keyboard.start();
        }
        "마이크 다시" => {
            keyboard.listening = false;
            keyboard.tidy();
            keyboard.start();
        }
        _ => {}
    }
    String::new()
}

/// 끝의 모습. 보낸 글, 남은 글, 고른 범위다.
type End = (String, String, Option<Range<usize>>);

fn run(app: App, place: Place, name: &str, time: &str, rest: u64, partials: bool, tidies: bool) -> End {
    let (before, after, chosen) = place;
    let mut keyboard = Keyboard::new(app, FIELD, tidies, (before, after));
    keyboard.partials = partials;
    let (mut sent, mut parted) = (String::new(), false);
    if let Some((start, end)) = chosen {
        choose(&mut keyboard, start..end);
        keyboard.wait(500);
    }
    keyboard.start();
    let mut at = |keyboard: &mut Keyboard, now: &str, parted: &mut bool| {
        keyboard.wait(300);
        if now == time {
            sent += &act(keyboard, name, parted);
            if !keyboard.closed {
                keyboard.wait(rest);
            }
        }
    };
    at(&mut keyboard, "말하기 전", &mut parted);
    say(&mut keyboard, parted, 0, SegmentState::Listening, "내일");
    at(&mut keyboard, "첫 글 뒤", &mut parted);
    say(&mut keyboard, parted, 0, SegmentState::Listening, "내일 아침");
    at(&mut keyboard, "둘째 글 뒤", &mut parted);
    say(&mut keyboard, parted, 0, SegmentState::Queued, "내일 아침");
    say(&mut keyboard, parted, 0, SegmentState::Done, "내일 아침에 만나요.");
    at(&mut keyboard, "첫 말 뒤", &mut parted);
    say(&mut keyboard, parted, 1, SegmentState::Listening, "회의실");
    say(&mut keyboard, parted, 1, SegmentState::Done, "회의실도 예약해 줘.");
    if !parted {
        keyboard.listening = false;
        keyboard.tidy();
    }
    at(&mut keyboard, "마친 뒤", &mut parted);
    if let Some((number, text)) = keyboard.question.clone().filter(|_| !parted) {
        keyboard.answer(number, Answer::Tidied(text.replace("예약해 줘", "예약해")));
        keyboard.tidy();
        at(&mut keyboard, "정리한 뒤", &mut parted);
    }
    if !keyboard.closed {
        keyboard.wait(5000);
    }
    (sent, keyboard.input.text(), keyboard.input.chosen.clone())
}

/// 지켜지지 않은 것. 말은 한 번씩 들어가고, 골라 둔 글은 말로 바뀌고, 나머지 글은 그대로여야 한다.
fn broken(
    app: App,
    place: &str,
    name: &str,
    time: &str,
    partials: bool,
    (sent, text, _): &End,
) -> Option<&'static str> {
    let count = |word: &str| sent.matches(word).count() + text.matches(word).count();
    let words = ["내일", "아침", "만나", "회의실", "예약"].map(count);
    if words.iter().any(|count| *count > 1) {
        return Some("두 번 적힘");
    }
    // 웹의 편집기에서는 고른 글을 바꾼 뒤 화면을 돌리면 받아쓰던 칸인지 가릴 수 없다.
    let renewed = matches!(name, "화면 돌림" | "닫았다 엶");
    let stops = app == App::Paragraphs && renewed && place.contains("고름");
    let whole = matches!(
        name,
        "그대로"
            | "조합"
            | "조합하고 띄움"
            | "글자"
            | "줄 바꿈"
            | "실행취소"
            | "앞 낱말 고름"
            | "말한 낱말 고름"
            | "모두 고름"
    ) || renewed;
    if whole && !stops && words.contains(&0) {
        return Some("말이 빠짐");
    }
    let later = !matches!(time, "마친 뒤" | "정리한 뒤");
    let goes_on = !matches!(name, "모두 고르고 지움" | "말한 글 삭제" | "닫음");
    if later && goes_on && !stops && words[3] == 0 {
        return Some("뒤에 한 말이 빠짐");
    }
    // 말이 보이기 전에 다른 글을 다시 골랐으면 골라 둔 글은 그대로다.
    let other =
        (time == "말하기 전" || !partials && matches!(time, "첫 글 뒤" | "둘째 글 뒤")) && name.contains("고름");
    if whole && !other && text.contains("고름") {
        return Some("골라 둔 글이 남음");
    }
    let kept: &[&str] = match place {
        "글의 뒤" => &["앞말"],
        "글의 가운데" => &["앞말", "뒷말"],
        "줄의 뒤" => &["앞줄"],
        "낱말을 고름" => &["첫말", "끝말"],
        "끝 낱말을 고름" => &["첫말"],
        _ => &[],
    };
    (whole && kept.iter().any(|word| !text.contains(word))).then_some("있던 글이 없어짐")
}

#[test]
fn what_people_do_every_day_keeps_the_speech() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for (place, field) in PLACES {
            for name in ACTS {
                for time in TIMES {
                    for rest in [0, 150] {
                        for (partials, tidies) in [(true, false), (false, false), (true, true)] {
                            if time == "정리한 뒤" && !tidies {
                                continue;
                            }
                            let end = run(app, field, name, time, rest, partials, tidies);
                            if let Some(why) = broken(app, place, name, time, partials, &end) {
                                wrong.push(format!(
                                    "{why}: {app:?} {place} {name} {time} {rest} {partials} {tidies} {end:?}"
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong[..wrong.len().min(20)].join("\n"));
}

/// 사용자가 고른 글은 말을 마친 뒤에 저절로 바뀌거나 풀리지 않는다.
#[test]
fn a_text_selected_after_the_speech_is_left_alone() {
    for app in [App::Plain, App::Messenger, App::Paragraphs] {
        let (_, text, chosen) = run(app, PLACES[1].1, "말한 낱말 고름", "마친 뒤", 0, true, true);
        assert_eq!((text.as_str(), chosen), ("앞말 내일 아침에 만나요. 회의실도 예약해 줘", Some(6..8)), "{app:?}");
    }
}

/// 글을 알려 주지 않는 앱에서도 말하는 도중에 누른 지우기 키가 듣는다.
#[test]
fn erasing_works_in_an_app_that_does_not_tell_its_text() {
    for (time, text) in
        [("첫 말 뒤", "내일 아침에 만나 회의실도 예약해 줘"), ("마친 뒤", "내일 아침에 만나요. 회의실도 예약해 ")]
    {
        assert_eq!(run(App::Blind, PLACES[0].1, "지움", time, 0, true, false).1, text, "{time}");
    }
}

/// 친 글자가 늦게 읽히는 앱에서, 글자를 치고 바로 이어 말한다.
#[test]
fn speech_goes_on_after_a_letter_that_shows_late() {
    LAG.set(60);
    for name in ["글자", "줄 바꿈", "조합하고 띄움"] {
        let end = run(App::Plain, PLACES[1].1, name, "첫 말 뒤", 0, true, false);
        assert_eq!(broken(App::Plain, "글의 뒤", name, "첫 말 뒤", true, &end), None, "{end:?}");
    }
    // 모두 골라 글자로 바꾸고 바로 말한다. 말을 시작할 때 읽은 것은 글자를 치기 전의 글이다.
    for name in ["글자", "줄 바꿈"] {
        let end = run(App::Plain, PLACES[6].1, name, "말하기 전", 0, true, false);
        assert_eq!(broken(App::Plain, "모두 고름", name, "말하기 전", true, &end), None, "{end:?}");
    }
}

/// 골라 둔 글을 말로 바꾸는 순간에 연결이 끊기거나 앱이 늦게 답해도, 고른 글은 말로 한 번 바뀐다.
#[test]
fn a_selected_text_is_replaced_even_if_the_app_stumbles() {
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for (trouble, silent) in [("cut", 0), ("lost", 0), ("silent", 400), ("silent", 3000)] {
            let mut keyboard = Keyboard::new(app, FIELD, false, ("첫말 고름 끝말", ""));
            choose(&mut keyboard, 3..5);
            keyboard.wait(500);
            keyboard.start();
            keyboard.input.silent = if silent > 0 { keyboard.input.now + silent } else { 0 };
            (keyboard.input.cut, keyboard.input.loses) = (trouble == "cut", trouble == "lost");
            say(&mut keyboard, false, 0, SegmentState::Listening, "내일");
            keyboard.wait(300);
            if trouble == "cut" {
                keyboard.input.cut = false;
                keyboard.input.loosen();
                keyboard.input.updates.clear();
                keyboard.reopen();
            }
            say(&mut keyboard, false, 0, SegmentState::Done, "내일 아침에 만나요.");
            keyboard.wait(5000);
            let text = keyboard.input.text();
            let once = text.matches("내일 아침에 만나").count() == 1 && text.matches("내일").count() == 1;
            let kept = text.starts_with("첫말 ") && text.ends_with(" 끝말") && !text.contains("고름");
            assert!(once && kept, "{app:?} {trouble} {silent}: {text:?}");
        }
    }
}

/// 일반 앱에서는 글을 고르면 앱이 잠깐 바빠 첫 읽기가 늦는다. 늦은 것은 그때뿐이고, 그 뒤의 말은 모두 들어간다.
#[test]
fn one_late_answer_does_not_stop_the_rest() {
    for (place, field) in PLACES {
        let (before, after, chosen) = field;
        let mut keyboard = Keyboard::new(App::Plain, FIELD, false, (before, after));
        if let Some((start, end)) = chosen {
            choose(&mut keyboard, start..end);
            keyboard.wait(500);
        }
        keyboard.start();
        keyboard.wait(300);
        keyboard.input.silent = keyboard.input.now + 700;
        say(&mut keyboard, false, 0, SegmentState::Listening, "에어로스");
        for (state, text) in [
            (SegmentState::Listening, "에어로스미스는 투어"),
            (SegmentState::Listening, "에어로 스미스는 남은 공연을"),
            (SegmentState::Done, "에어로 스미스는 남은 공연을 취소했다."),
        ] {
            keyboard.wait(1000);
            say(&mut keyboard, false, 0, state, text);
        }
        keyboard.wait(3000);
        let text = keyboard.input.text();
        assert!(text.contains("에어로 스미스는 남은 공연을 취소했") && !text.contains("고름"), "{place}: {text:?}");
    }
}

/// 앱이 멈춰 다 적지 못한 채 다른 칸으로 옮겼다. 남은 말은 새 칸에 들어가지 않는다.
#[test]
fn words_left_behind_do_not_go_to_the_next_field() {
    for app in [App::Plain, App::Messenger, App::Paragraphs, App::Blind] {
        for (done, next) in [false, true].into_iter().flat_map(|done| ["첫말 고름 끝말", ""].map(|next| (done, next)))
        {
            let mut keyboard = Keyboard::new(app, FIELD, false, ("앞말 ", ""));
            keyboard.start();
            keyboard.wait(300);
            say(&mut keyboard, false, 0, SegmentState::Listening, "에어로스");
            keyboard.wait(300);
            keyboard.input.silent = keyboard.input.now + 60_000;
            say(&mut keyboard, false, 0, SegmentState::Listening, "에어로 스미스는");
            if done {
                say(&mut keyboard, false, 0, SegmentState::Done, "에어로 스미스는 남은 공연을 취소했다.");
                say(&mut keyboard, false, 1, SegmentState::Done, "표는 돌려준다.");
            }
            keyboard.wait(500);
            // 키보드가 닫히고 다른 앱의 칸이 열린다.
            let now = keyboard.input.now;
            keyboard.input = Input::new(app, (next, ""));
            keyboard.input.now = now + 5000;
            keyboard.session.typing = None;
            let opening = keyboard.opening(Way::Anew, Reading::Text(next));
            assert!(keyboard.session.reopen(opening, None).is_none());
            let around = keyboard.around();
            keyboard.session.typing = Some(Typing::new(around, FIELD, 2));
            choose(&mut keyboard, 0..next.chars().count());
            keyboard.wait(3000);
            assert_eq!(keyboard.input.text(), next, "{app:?} {done}");
            keyboard.start();
            keyboard.wait(3000);
            say(&mut keyboard, false, 2, SegmentState::Listening, "내일");
            say(&mut keyboard, false, 2, SegmentState::Done, "내일 만나요.");
            keyboard.wait(3000);
            assert_eq!(keyboard.input.text().trim(), "내일 만나요", "{app:?} {done}");
        }
    }
}

/// 키보드가 닫혔다가 열렸는데 앱이 답하지 않아 받아쓰던 칸인지 알 수 없다. 모르는 칸에는 적지 않는다.
#[test]
fn nothing_is_written_in_a_field_that_cannot_be_told_apart() {
    for next in ["첫말 끝말", ""] {
        for (silent, reopens) in [500, 3000, 20_000].into_iter().flat_map(|silent| [(silent, false), (silent, true)]) {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, false, ("앞말 ", ""));
            keyboard.start();
            keyboard.wait(300);
            say(&mut keyboard, false, 0, SegmentState::Listening, "에어로스");
            keyboard.wait(300);
            keyboard.input.silent = keyboard.input.now + 60_000;
            if reopens {
                // 앱이 같은 칸을 한 번 다시 열어, 뒤에 온 말을 아직 보내지 않는다.
                keyboard.reopen();
            }
            say(&mut keyboard, false, 0, SegmentState::Done, "에어로스 미스는 남은 공연을 취소했다.");
            say(&mut keyboard, false, 1, SegmentState::Done, "표는 돌려준다.");
            keyboard.close(false);
            let now = keyboard.input.now;
            keyboard.input = Input::new(App::Plain, (next, ""));
            (keyboard.input.now, keyboard.input.silent) = (now + 300, now + 300 + silent);
            keyboard.session.pen.open();
            let opening = keyboard.opening(Way::Anew, Reading::Failed);
            keyboard.closed = false;
            let edits = keyboard.session.reopen(opening, None);
            if keyboard.session.typing.is_none() {
                keyboard.session.typing = Some(Typing::new("", FIELD, 2));
            }
            keyboard.write(edits.unwrap_or_default());
            keyboard.wait(30_000);
            assert_eq!(keyboard.input.text(), next, "{silent} {reopens}");
        }
    }
}

/// 말을 마치고 곧바로 낱말을 고른 뒤 마이크를 다시 누른다. 정리를 기다리는 중이어도 고른 글은 새로 한 말로 바뀐다.
#[test]
fn a_word_selected_right_after_the_speech_is_replaced_by_the_next() {
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for tidies in [false, true] {
            for (gap, hold) in [(0, 300), (300, 300), (1000, 500), (3000, 500)] {
                let mut keyboard = Keyboard::new(app, FIELD, tidies, ("첫말 고름 끝말 ", ""));
                keyboard.start();
                keyboard.wait(300);
                say(&mut keyboard, false, 0, SegmentState::Listening, "내일");
                keyboard.wait(1000);
                say(&mut keyboard, false, 0, SegmentState::Done, "내일 아침에 만나요.");
                keyboard.wait(gap);
                choose(&mut keyboard, 3..5);
                keyboard.wait(hold);
                keyboard.start();
                keyboard.wait(300);
                say(&mut keyboard, false, 1, SegmentState::Done, "새 낱말.");
                keyboard.wait(5000);
                let text = keyboard.input.text();
                let right = text.starts_with("첫말 ") && text.contains("새 낱말 끝말 내일 아침에 만나요");
                assert!(right && !text.contains("고름"), "{app:?} {tidies} {gap}: {text:?}");
            }
        }
    }
}

/// 앱이 멈춰 이어지는 말을 아직 보내지 못한 채, 읽을 수 없는 다른 칸이 열린다. 기다리다가 모르는 칸에 이어 적지 않는다.
#[test]
fn a_tail_is_not_added_to_a_field_that_does_not_answer() {
    for (app, next) in [App::Plain, App::Paragraphs].into_iter().flat_map(|app| [(app, "첫말 끝말"), (app, "")]) {
        for (silent, wait) in [500, 1700, 20_000].into_iter().flat_map(|silent| [(silent, 0), (silent, 1000)]) {
            for (closes, way) in [(false, Way::Anew), (false, Way::Renewed), (true, Way::Anew), (true, Way::Renewed)] {
                let mut keyboard = Keyboard::new(app, FIELD, false, ("앞말 ", ""));
                keyboard.start();
                keyboard.wait(300);
                say(&mut keyboard, false, 0, SegmentState::Listening, "에어로스");
                keyboard.wait(1000);
                keyboard.input.silent = keyboard.input.now + 60_000;
                // 앱이 같은 칸을 한 번 다시 열어, 뒤에 온 말을 아직 보내지 않는다.
                keyboard.reopen();
                keyboard.wait(wait);
                say(&mut keyboard, false, 0, SegmentState::Listening, "에어로스 미스는 남은");
                if closes {
                    keyboard.close(false);
                }
                let now = keyboard.input.now;
                keyboard.input = Input::new(app, (next, ""));
                (keyboard.input.now, keyboard.input.silent) = (now + 300, now + 300 + silent);
                keyboard.session.pen.open();
                let opening = keyboard.opening(way, Reading::Failed);
                keyboard.closed = false;
                let edits = keyboard.session.reopen(opening, None);
                if edits.is_none() {
                    // 앱에는 받아쓰는 글이 없다.
                    keyboard.session.typing = Some(Typing::default());
                    keyboard.typing().end();
                    keyboard.session.stale = true;
                }
                keyboard.write(edits.unwrap_or_default());
                keyboard.wait(30_000);
                assert_eq!(keyboard.input.text(), next, "{app:?} {silent} {wait} {closes}");
            }
        }
    }
}
