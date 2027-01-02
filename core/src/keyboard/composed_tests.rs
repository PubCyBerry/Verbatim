//! 글자를 조합하는 중에 앱이 입력란을 다시 열어도 이어서 조합하는지 본다. 자판은 앱과 같은 [`Keys`]를 쓴다.

use super::{super::resuming::Resuming, *};
use crate::keys::{Action, Code, Language, Memory};

/// 두벌식의 글쇠와, 다시 열리지 않으면 적히는 글.
const WORDS: [(&str, &str); 5] = [
    ("ㅇㅣㅍㅔㅇ", "이펭"),
    ("ㄱㅏㅂㅅㅇㅣ", "값이"),
    ("ㄷㅏㄹㄱㅏ", "달가"),
    ("ㅇㅗㅏ ㄱㅏ", "와 가"),
    ("ㅋㅋㅋ", "ㅋㅋㅋ"),
];

fn typist(app: App, around: (&str, &str), cheonjiin: bool) -> Keyboard {
    let mut keyboard = Keyboard::new(app, FIELD, false, around);
    keyboard.listening = false;
    let mut keys = Keys::new(Memory::default());
    keys.set_cheonjiin(cheonjiin);
    let at = keyboard.input.place(keyboard.input.cursor);
    keys.open(editor(), around.0, Cursor { start: at, end: at, composed: -1 });
    keyboard.keys = Some(keys);
    keyboard
}

/// 자판이 시킨 일을 한다. 다시 열렸다는 알림은 글쇠 하나의 일을 모두 보낸 뒤에 온다.
fn act(keyboard: &mut Keyboard, run: impl FnOnce(&mut Keys) -> Vec<Action>) {
    let actions = run(keyboard.keys.as_mut().unwrap());
    keyboard.late = true;
    for action in actions {
        match action {
            Action::Compose(text) => keyboard.hand(&text, Hand::Compose),
            Action::Commit(text) => keyboard.hand(&text, Hand::Commit),
            Action::Finish => keyboard.hand("", Hand::Finish),
            Action::Delete(count) => (0..count).for_each(|_| keyboard.hand("", Hand::Erase)),
            Action::Erase => keyboard.hand("", Hand::Erase),
            other => panic!("{other:?}"),
        }
    }
    keyboard.late = false;
    keyboard.settle_down();
}

/// 말한 글이 들어가 커서가 옮겨진 것을 자판에 알린다.
fn told(keyboard: &mut Keyboard) {
    let at = keyboard.input.place(keyboard.input.cursor);
    let composed = keyboard.input.underlined.as_ref().map_or(-1, |range| keyboard.input.place(range.end));
    let before = keyboard.input.near().unwrap_or_default();
    act(keyboard, |keys| {
        if keys.selected(Cursor { start: at, end: at, composed }) { keys.sync(&before).to_vec() } else { Vec::new() }
    });
}

/// 글쇠를 눌렀다 뗀다. `X`는 지우기다.
fn tap(keys: &mut Keys, key: char, now: u64) -> Vec<Action> {
    let code = match key {
        ' ' => Some(Code::Space),
        'X' => Some(Code::Delete),
        _ => [Code::Stroke(key), Code::Char(key)].into_iter().find(|code| keys.board().find(*code).is_some()),
    };
    let code = code.unwrap_or_else(|| panic!("{key:?}"));
    let (x, y) = keys.board().find(code).unwrap().rect.center();
    let mut actions = keys.down(0, x, y, now).to_vec();
    actions.extend_from_slice(keys.up(0, x, y, now + 40));
    actions
}

fn press(keyboard: &mut Keyboard, key: char) {
    let now = keyboard.input.now;
    act(keyboard, |keys| tap(keys, key, now));
    keyboard.input.now += 200;
}

/// `at`번째 글쇠의 뒤에 `trouble`을 하며 `keys`를 친다.
fn write(keyboard: &mut Keyboard, keys: &str, at: usize, trouble: impl Fn(&mut Keyboard)) -> String {
    for (i, key) in keys.chars().enumerate() {
        press(keyboard, key);
        if i == at {
            trouble(keyboard);
        }
    }
    keyboard.input.text()
}

#[test]
fn a_letter_goes_on_when_the_field_is_reopened() {
    for (keys, word) in WORDS {
        for before in ["", "앞말 ", "앞"] {
            let wanted = format!("{before}{word}뒤");
            for app in [App::Plain, App::Restless, App::Messenger] {
                let mut keyboard = typist(app, (before, "뒤"), false);
                assert_eq!(write(&mut keyboard, keys, usize::MAX, |_| ()), wanted, "{app:?}");
            }
            for at in 0..keys.chars().count() {
                for (loosens, times) in [(false, 1), (true, 1), (true, 2)] {
                    let mut keyboard = typist(App::Plain, (before, "뒤"), false);
                    let text = write(&mut keyboard, keys, at, |keyboard| {
                        for _ in 0..times {
                            if loosens {
                                keyboard.input.loosen();
                            }
                            keyboard.reopen();
                        }
                    });
                    assert_eq!(text, wanted, "{keys} at={at} loosens={loosens} times={times}");
                }
            }
        }
    }
}

#[test]
fn strokes_go_on_when_the_field_is_reopened() {
    for (keys, word) in [("ㅇㅣㅂㅂㆍㅣㅣㅇ", "이펭"), ("ㄱㅣㆍㅂㅅㅇㅣ", "값이"), ("ㅅㅅㆍㆍㅣㅇ", "형")]
    {
        for app in [App::Plain, App::Restless] {
            let mut keyboard = typist(app, ("앞말 ", ""), true);
            assert_eq!(write(&mut keyboard, keys, usize::MAX, |_| ()), format!("앞말 {word}"), "{app:?}");
        }
        for at in 0..keys.chars().count() {
            let mut keyboard = typist(App::Plain, ("앞말 ", ""), true);
            let text = write(&mut keyboard, keys, at, Keyboard::reopen);
            assert_eq!(text, format!("앞말 {word}"), "{keys} at={at}");
        }
    }
}

/// 앱이 글을 바꾸며 다시 열었으면 이어서 조합하지 않는다. 앱이 넣은 글은 그대로 남고, 친 글자는 그 뒤에 적힌다.
#[test]
fn what_the_app_wrote_is_not_composed_over() {
    let (keys, all) = ("ㅇㅣㅍㅔㅇ", 5);
    for at in 0..all {
        for text in ["", "자동 완성", "이펭 축제", "앞말", "말 ", "앞말 이펭 "] {
            for loosens in [false, true] {
                let mut keyboard = typist(App::Plain, ("앞말 ", ""), false);
                let put = write(&mut keyboard, keys, at, |keyboard| {
                    let rest = keyboard.input.underlined.take().filter(|_| !loosens);
                    keyboard.input.text = text.chars().collect();
                    keyboard.input.cursor = text.chars().count();
                    // 밑줄을 풀지 않은 앱이다.
                    keyboard.input.underlined =
                        rest.filter(|range| range.end <= text.chars().count() && !text.is_empty());
                    keyboard.reopen();
                });
                assert!(put.starts_with(text), "at={at} {text:?} -> {put:?}");
                let typed: String = keys.chars().skip(at + 1).collect();
                assert!(typed.is_empty() == (put == text), "at={at} {text:?} -> {put:?}");
            }
        }
    }
}

/// 읽지 못하면 이어 가지 않는다. 글자는 나뉘어도 남는다.
#[test]
fn a_letter_is_kept_when_the_field_cannot_be_read() {
    for at in 0..5 {
        for app in [App::Plain, App::Blind] {
            let mut keyboard = typist(app, ("앞말 ", ""), false);
            let text = write(&mut keyboard, "ㅇㅣㅍㅔㅇ", at, |keyboard| {
                keyboard.input.silent = keyboard.input.now + 100;
                keyboard.reopen();
            });
            let mut whole = typist(app, ("앞말 ", ""), false);
            let shown: Vec<String> = "ㅇㅣㅍㅔㅇ"
                .chars()
                .map(|key| {
                    press(&mut whole, key);
                    whole.input.text()
                })
                .collect();
            assert!(text.starts_with(&shown[at]), "{app:?} at={at} {text:?}");
        }
    }
}

/// 밑줄을 칠 때마다 다시 여는 앱에서도 끝없이 되풀이하지 않는다.
#[test]
fn an_endless_reopening_ends() {
    let mut keyboard = typist(App::Plain, ("", ""), false);
    press(&mut keyboard, 'ㄱ');
    for _ in 0..10 {
        keyboard.reopen();
    }
    assert!(keyboard.session.composing.is_empty() && keyboard.input.underlined.is_none());
    press(&mut keyboard, 'ㅏ');
    assert_eq!(keyboard.input.text(), "ㄱㅏ");
}

/// 제안한 영어 낱말을 고른 뒤 다시 열려도, 저절로 띄운 자리에 문장 부호를 붙인다.
#[test]
fn a_suggested_word_is_followed_by_a_mark_after_the_field_is_reopened() {
    for reopens in [false, true] {
        let mut keyboard = typist(App::Plain, ("", ""), false);
        keyboard.keys.as_mut().unwrap().switch_language(0);
        for key in "hel".chars() {
            press(&mut keyboard, key);
            if reopens {
                keyboard.reopen();
            }
        }
        let word = keyboard.keys.as_ref().unwrap().suggestions()[0].text.to_string();
        act(&mut keyboard, |keys| keys.pick(0).to_vec());
        if reopens {
            keyboard.reopen();
        }
        press(&mut keyboard, '.');
        assert_eq!(keyboard.input.text(), format!("{word}."), "reopens={reopens}");
    }
}

/// 제안을 고르고 이어서 말하면, 저절로 띄운 칸 하나만 사이에 있다.
#[test]
fn speech_after_a_suggestion_is_one_space_away() {
    let mut keyboard = typist(App::Plain, ("", ""), false);
    "ㅎㅗㅣ".chars().for_each(|key| press(&mut keyboard, key));
    let word = keyboard.keys.as_ref().unwrap().suggestions()[0].text.to_string();
    act(&mut keyboard, |keys| keys.pick(0).to_vec());
    act(&mut keyboard, |keys| keys.finish().to_vec());
    keyboard.start();
    keyboard.next = 1;
    keyboard
        .hear(&Segment { id: 0, state: SegmentState::Done, text: "내일 봐요.".to_owned(), ..Segment::default() });
    keyboard.settle_down();
    keyboard.wait(3000);
    assert_eq!(keyboard.input.text(), format!("{word} 내일 봐요"));
}

/// 말하는 중에 친 글자는 받아쓰는 글이 맡는다. 다시 열려도 말한 글과 친 글이 한 번씩 남는다.
#[test]
fn letters_typed_while_speaking_stay_with_the_speech() {
    for at in 0..5 {
        for state in [None, Some(SegmentState::Listening), Some(SegmentState::Done)] {
            for app in [App::Plain, App::Restless] {
                let mut keyboard = typist(app, ("", ""), false);
                keyboard.start();
                keyboard.next = 1;
                let hear = |keyboard: &mut Keyboard, state, text: &str| {
                    keyboard.hear(&Segment { id: 0, state, text: text.to_owned(), ..Segment::default() });
                    keyboard.settle_down();
                    keyboard.tidy();
                    told(keyboard);
                };
                if let Some(state) = state {
                    hear(&mut keyboard, state, "하나 저녁");
                }
                write(&mut keyboard, "ㅇㅣㅍㅔㅇ", at, Keyboard::reopen);
                if state != Some(SegmentState::Done) {
                    act(&mut keyboard, |keys| keys.finish().to_vec());
                    hear(&mut keyboard, SegmentState::Done, "하나 저녁.");
                }
                keyboard.finish_hand();
                keyboard.wait(3000);
                let text = keyboard.input.text();
                let case = format!("{app:?} at={at} {state:?}: {text:?}");
                assert_eq!(text.matches("하나 저녁").count(), 1, "{case}");
                if state.is_none() || state == Some(SegmentState::Done) {
                    assert_eq!(text.matches("이펭").count(), 1, "{case}");
                }
            }
        }
    }
}

/// 앱이 잇달아 두 번 다시 열면, 첫 번째에는 연결이 이미 바뀌어 있어 읽지도 쓰지도 못한다. 밑줄은 그대로 남아 있다.
#[test]
fn a_letter_goes_on_when_the_field_is_reopened_twice_at_once() {
    for (keys, word) in WORDS {
        for before in ["", "앞말 "] {
            for at in 0..keys.chars().count() {
                for loosens in [false, true] {
                    let mut keyboard = typist(App::Plain, (before, "뒤"), false);
                    let text = write(&mut keyboard, keys, at, |keyboard| {
                        keyboard.input.cut = true;
                        keyboard.reopen();
                        keyboard.input.cut = false;
                        if loosens {
                            keyboard.input.loosen();
                        }
                        keyboard.reopen();
                    });
                    assert_eq!(text, format!("{before}{word}뒤"), "{keys} at={at} loosens={loosens}");
                }
            }
        }
    }
}

/// 글쇠마다 다르게 다시 열리는 순서를 모두 섞는다. 읽을 수 있을 때마다 이어서 조합하고, 어느 때에도 글자를 잃거나 앞뒤의 글을 바꾸지 않는다.
#[test]
fn no_letter_is_lost_in_any_order_of_reopening() {
    /// 다섯째와 일곱째(읽지 못하고 다시 열리지도 않음)에서만 글자가 나뉠 수 있다.
    const TROUBLES: usize = 7;
    let keys = "ㅇㅣㅍㅔㅇ";
    let trouble = |keyboard: &mut Keyboard, kind: usize| match kind {
        0 => {}
        1 => keyboard.reopen(),
        2 => {
            keyboard.input.loosen();
            keyboard.reopen();
        }
        3 => {
            keyboard.input.cut = true;
            keyboard.reopen();
            keyboard.input.cut = false;
            keyboard.reopen();
        }
        // 읽지 못했지만 넣은 것은 들어간다.
        4 => {
            keyboard.input.silent = keyboard.input.now + 100;
            keyboard.reopen();
        }
        5 => {
            keyboard.input.silent = keyboard.input.now + 100;
            keyboard.reopen();
            keyboard.input.now += 100;
            keyboard.reopen();
        }
        // 밑줄을 풀지 못했는데 또 열리지 않는다.
        _ => {
            keyboard.input.cut = true;
            keyboard.reopen();
            keyboard.input.cut = false;
        }
    };
    for app in [App::Plain, App::Restless] {
        // 모두 돌리면 debug 빌드에서 1분 반이 걸린다. 7과 서로소인 수로 건너뛰어 고르게 본다.
        for order in (0..TROUBLES.pow(5)).step_by(11) {
            let kinds: Vec<usize> = (0..5).map(|at| order / TROUBLES.pow(at) % TROUBLES).collect();
            let mut keyboard = typist(app, ("앞말 ", "뒤"), false);
            for (key, kind) in keys.chars().zip(&kinds) {
                press(&mut keyboard, key);
                trouble(&mut keyboard, *kind);
            }
            let text = keyboard.input.text();
            let typed = text.strip_prefix("앞말 ").and_then(|text| text.strip_suffix("뒤"));
            let typed = typed.unwrap_or_else(|| panic!("{app:?} {kinds:?} {text:?}"));
            let mut strokes = String::new();
            typed.chars().for_each(|c| assert!(crate::keys::strokes(c, |jamo| strokes.push(jamo)), "{typed:?}"));
            assert_eq!(strokes, keys, "{app:?} {kinds:?} {typed:?}");
            if !kinds.contains(&4) && !kinds.contains(&6) {
                assert_eq!(typed, "이펭", "{app:?} {kinds:?}");
            }
        }
    }
}

/// 다시 열린 적이 있는 입력란에서는 글쇠 하나로 글을 한 번만 바꾼다. 두 번 바꾸면 입력란이 두 번 다시 열려, 그사이에 친 글자가 없어진다.
#[test]
fn a_key_changes_the_text_once_after_the_field_is_reopened() {
    let changes = |actions: &[Action]| actions.iter().filter(|a| !matches!(a, Action::Finish)).count();
    for cheonjiin in [false, true] {
        let mut keyboard = typist(App::Plain, ("", ""), cheonjiin);
        let keys = if cheonjiin {
            "ㅇㅣㅂㅂㆍㅣㅣㅇ ㅈㅈㅜㄱ"
        } else {
            "ㅇㅣㅍㅔㅇ ㅊㅜㄱㅈㅔ ㄱㅏㅂㅅㅇㅣ"
        };
        for key in keys.chars().filter(|key| !cheonjiin || *key != 'ㅜ') {
            let now = keyboard.input.now;
            act(&mut keyboard, |keys| {
                let actions = tap(keys, key, now);
                assert!(changes(&actions) <= 1, "{key} {actions:?}");
                actions
            });
            keyboard.input.now += 200;
            keyboard.reopen();
        }
    }
}

/// 이어 둔 글자를 지우고 다시 쳐도, 다시 열리지 않은 입력란에서 친 것과 같다.
#[test]
fn letters_are_erased_the_same_after_the_field_is_reopened() {
    // X는 지우기다.
    for keys in
        ["ㅇㅣㅍㅔㅇXXㅔㅇ", "ㄱㅏㅂㅅㅇㅣXXXXㅅ", "ㅇㅣㅍㅔㅇXXXXXXㄱㅏ", "ㅇㅣㅍㅔ XXㅇ", "ㄱㅏㄴㅏㄷㅏXXXXXXXXㄱ"]
    {
        for reopens in [false, true] {
            let mut keyboard = typist(App::Plain, ("앞말 ", "뒤"), false);
            let mut plain = typist(App::Plain, ("앞말 ", "뒤"), false);
            for key in keys.chars() {
                press(&mut keyboard, key);
                press(&mut plain, key);
                if reopens {
                    keyboard.reopen();
                }
            }
            for keyboard in [&mut keyboard, &mut plain] {
                keyboard.finish_hand();
            }
            assert_eq!(keyboard.input.text(), plain.input.text(), "{keys} reopens={reopens}");
        }
    }
}

/// 한 번 담을 수 있는 것보다 길게 이어 쳐도 글자를 잃지 않는다.
#[test]
fn a_very_long_word_is_kept_after_the_field_is_reopened() {
    for app in [App::Plain, App::Restless] {
        let mut keyboard = typist(app, ("", ""), false);
        for key in "ㄱㅏㄴㅏㄷㅏㄹㅏ".repeat(12).chars() {
            press(&mut keyboard, key);
            if app == App::Plain {
                keyboard.reopen();
            }
        }
        assert_eq!(keyboard.input.text(), "가나다라".repeat(12), "{app:?}");
    }
}

/// 화면을 돌리거나 접고 펴서 입력란이 닫혔다가 새로 열린다. `renews`면 키보드의 화면도 새로 만들어 자판이 처음부터 시작한다. 앱이 화면을 다시 만드는
/// 사이에 보낸 것은 옛 입력란으로 가므로, 조합을 끝낸 것이 앱에 닿지 않아 밑줄이 남을 수 있다(`reaches`).
fn fold(keyboard: &mut Keyboard, renews: bool, reaches: bool) {
    let carried = keyboard.keys.as_ref().unwrap().carry();
    let underlined = keyboard.input.underlined.clone();
    act(keyboard, |keys| keys.finish().to_vec());
    if !reaches {
        keyboard.input.underlined = underlined;
    }
    if renews {
        let mut keys = Keys::new(Memory::default());
        keys.set_cheonjiin(keyboard.keys.as_ref().unwrap().board().narrow);
        keyboard.keys = Some(keys);
        keyboard.session.resuming = Resuming::default();
    }
    let before = keyboard.input.near();
    let keys = keyboard.keys.as_mut().unwrap();
    if let Some(carried) = carried {
        keys.take_over(carried);
    }
    let resumed = done(keyboard.session.resuming.resume(&mut keyboard.input, keys, before.as_deref()));
    keyboard.session.composing = if resumed { keys.composed().to_string() } else { String::new() };
    let at = keyboard.input.place(keyboard.input.cursor);
    if resumed {
        keys.hold_on();
    }
    keys.open(editor(), &before.unwrap_or_default(), Cursor { start: at, end: at, composed: -1 });
}

#[test]
fn a_letter_goes_on_after_the_phone_is_folded() {
    let words = WORDS.into_iter().chain([("ㄴㅏㄹㅏㄹㅏ", "나라라")]);
    for (keys, word) in words {
        for (before, at) in
            ["", "앞말 "].into_iter().flat_map(|before| (0..keys.chars().count()).map(move |at| (before, at)))
        {
            for (renews, reaches) in [(false, false), (false, true), (true, false), (true, true)] {
                let mut keyboard = typist(App::Plain, (before, "뒤"), false);
                let text = write(&mut keyboard, keys, at, |keyboard| fold(keyboard, renews, reaches));
                assert_eq!(text, format!("{before}{word}뒤"), "{keys} at={at} renews={renews} reaches={reaches}");
            }
        }
    }
}

/// 접는 사이에 앱이 글을 바꿨으면 이어 가지 않는다. 앱의 글은 덮이지 않는다.
#[test]
fn another_text_is_not_composed_over_after_folding() {
    for (text, renews) in ["", "자동 완성", "앞말", "나날"].into_iter().flat_map(|text| [(text, false), (text, true)])
    {
        let mut keyboard = typist(App::Plain, ("앞말 ", ""), false);
        let put = write(&mut keyboard, "ㄴㅏㄹㅏ", 2, |keyboard| {
            let carried = keyboard.keys.as_ref().unwrap().carry();
            assert!(carried.is_some());
            keyboard.input.text = text.chars().collect();
            keyboard.input.cursor = text.chars().count();
            keyboard.input.underlined = None;
            fold(keyboard, renews, true);
        });
        assert_eq!(put, format!("{text}ㅏ"), "{renews}");
    }
}

/// 되풀이해도 같은 순서로 나오는 수.
fn dice(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |count| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % count as u64) as usize
    }
}

fn letters(cheonjiin: bool) -> Vec<char> {
    if cheonjiin { "ㄱㄴㄷㅂㅅㅈㅇㅣㆍㅡ  X" } else { "ㅂㅈㄷㄱㅅㅁㄴㅇㄹㅎㅏㅓㅗㅜㅣㅔ  .X" }.chars().collect()
}

/// shift를 누른 뒤에 앞의 글쇠 때문에 입력란이 다시 열려도, 다시 열리지 않은 입력란에 친 것과 같다.
#[test]
fn shift_stays_when_the_field_is_reopened_late() {
    let shift = |keyboard: &mut Keyboard| {
        let now = keyboard.input.now;
        act(keyboard, |keys| {
            let (x, y) = keys.board().find(Code::Shift).unwrap().rect.center();
            let mut actions = keys.down(0, x, y, now).to_vec();
            actions.extend_from_slice(keys.up(0, x, y, now + 40));
            actions
        });
        keyboard.input.now += 500;
    };
    let mut keyboard = typist(App::Plain, ("", ""), false);
    for key in ['ㄷ', 'ㅔ'] {
        press(&mut keyboard, key);
    }
    shift(&mut keyboard);
    keyboard.reopen();
    press(&mut keyboard, 'ㅂ');
    assert_eq!(keyboard.input.text(), "데ㅃ");
    let (mut dice, letters) = (dice(804), letters(false));
    for _ in 0..500 {
        let steps: Vec<(char, bool)> = (0..4 + dice(14)).map(|_| (letters[dice(letters.len())], dice(5) < 2)).collect();
        let run = |reopens: bool| {
            let mut keyboard = typist(App::Plain, ("앞말 ", "뒤"), false);
            for (key, shifts) in &steps {
                if *shifts {
                    shift(&mut keyboard);
                    if reopens {
                        keyboard.reopen();
                    }
                }
                press(&mut keyboard, *key);
                if reopens {
                    keyboard.reopen();
                }
            }
            keyboard.finish_hand();
            keyboard.input.text()
        };
        assert_eq!(run(true), run(false), "{steps:?}");
    }
}

/// 치는 도중에 접고 펴거나 입력란이 다시 열려도, 아무 일도 없던 입력란에 친 것과 같다.
#[test]
fn folding_and_reopening_in_any_order_change_nothing() {
    let mut dice = dice(830);
    for round in 0..500 {
        let cheonjiin = round % 4 == 3;
        let (letters, before) = (letters(cheonjiin), ["", "앞말 ", "앞"][dice(3)]);
        let steps: Vec<(char, usize)> = (0..3 + dice(14)).map(|_| (letters[dice(letters.len())], dice(9))).collect();
        let run = |troubles: bool| {
            let mut keyboard = typist(App::Plain, (before, "뒤"), cheonjiin);
            for (key, trouble) in &steps {
                press(&mut keyboard, *key);
                match trouble {
                    _ if !troubles => {}
                    0..=3 => fold(&mut keyboard, trouble % 2 == 0, *trouble < 2),
                    4 | 5 => keyboard.reopen(),
                    6 => {
                        fold(&mut keyboard, true, true);
                        keyboard.reopen();
                    }
                    _ => {}
                }
            }
            keyboard.finish_hand();
            keyboard.input.text()
        };
        assert_eq!(run(true), run(false), "{before:?} {steps:?} cheonjiin={cheonjiin}");
    }
}

/// 닫힌 동안 기억하던 글을 버려도, 다시 열면 읽어서 전과 같이 적는다.
#[test]
fn the_field_is_read_again_after_its_text_is_forgotten() {
    for cheonjiin in [false, true] {
        let mut keyboard = typist(App::Plain, ("비밀 이야기 ", ""), cheonjiin);
        for key in ['ㄱ', if cheonjiin { 'ㅣ' } else { 'ㅏ' }] {
            press(&mut keyboard, key);
        }
        let text = keyboard.input.text();
        let keys = keyboard.keys.as_mut().unwrap();
        keys.put_aside();
        keys.finish();
        keys.forget_text();
        assert!(keys.carry().is_none() && keys.composed().is_empty() && keys.suggestions().is_empty());
        keyboard.input.end();
        keyboard.reopen();
        press(&mut keyboard, 'ㄴ');
        keyboard.finish_hand();
        assert_eq!(keyboard.input.text(), format!("{text}ㄴ"), "{cheonjiin}");
    }
}

/// `lost`번째 글쇠들을 누르는 사이에 입력란이 다시 열려, 그 글쇠로 바꾼 글이 옛 입력란으로 가서 없어진다. `fails`면 앱이 바로 답하지 않아
/// 두 번째로 다시 열릴 때 읽는다.
fn write_with_lost(keyboard: &mut Keyboard, keys: &str, lost: Range<usize>, fails: bool) -> String {
    for (i, key) in keys.chars().enumerate() {
        keyboard.input.cut = lost.contains(&i);
        press(keyboard, key);
        if i == 0 {
            // 글이 바뀔 때마다 다시 여는 칸이라는 것을 안다.
            keyboard.reopen();
        }
        if i + 1 == lost.end {
            keyboard.input.cut = false;
            keyboard.input.loosen();
            keyboard.input.updates.clear();
            if fails {
                keyboard.input.silent = u64::MAX;
                keyboard.reopen();
                keyboard.input.silent = 0;
            }
            keyboard.reopen();
        }
    }
    keyboard.finish_hand();
    keyboard.input.text()
}

/// 글쇠를 누른 순간에 입력란이 다시 열려도 그 글자가 없어지지 않는다.
#[test]
fn letters_lost_while_the_field_is_reopened_are_put_again() {
    let words = [
        ("ㅇㅣㅍㅔㅇ", "이펭", false),
        ("ㄱㅏㅂㅅㅇㅣ", "값이", false),
        ("ㄷㅏㄹㄱㅏ", "달가", false),
        ("ㅋㅋㅋ", "ㅋㅋㅋ", false),
        ("ㄱㅏㅂXㄴㅏ", "가나", false),
        ("ㄷㅔㅂXXㅏ", "다", false),
        ("ㅇㅣㅂㅂㆍㅣㅣㅇ", "이펭", true),
        ("ㅅㅅㆍㆍㅣㅇ", "형", true),
    ];
    for (keys, word, cheonjiin) in words {
        let count = keys.chars().count();
        for (before, fails) in [("", false), ("앞말 ", false), ("앞", false), ("앞말 ", true)] {
            for (from, length) in (1..count).flat_map(|from| (1..=3).map(move |length| (from, length))) {
                let lost = from..(from + length).min(count);
                let mut keyboard = typist(App::Plain, (before, "뒤"), cheonjiin);
                let text = write_with_lost(&mut keyboard, keys, lost.clone(), fails);
                assert_eq!(text, format!("{before}{word}뒤"), "{keys} {lost:?} fails={fails}");
            }
        }
    }
}

/// 웹의 입력란은 다시 열 일을 미뤄 두었다가 묶은 일이 끝나면 다시 연다. 밑줄을 푸는 일을 묶어 보내면 바로 뒤에 보낸 첫소리가 옛 연결로 가서
/// 없어진다.
#[test]
fn a_letter_is_kept_when_the_app_puts_off_reopening() {
    for (keys, word) in WORDS {
        for before in ["", "앞말 ", "앞"] {
            let mut keyboard = typist(App::Plain, (before, "뒤"), false);
            for key in keys.chars() {
                press(&mut keyboard, key);
                keyboard.input.due = true;
            }
            assert_eq!(keyboard.input.text(), format!("{before}{word}뒤"), "{keys}");
        }
    }
}

/// 앱이 글을 바꿨으면 되살리지 않는다. 친 글자를 막는 칸에서는 한 번만 다시 넣는다.
#[test]
fn a_field_that_takes_the_letter_back_is_left_alone() {
    let mut keyboard = typist(App::Plain, ("앞말 ", ""), false);
    for key in ['ㄷ', 'ㅔ'] {
        press(&mut keyboard, key);
    }
    for expected in ["앞말 데", "앞말 ㄷ", "앞말 ㄷ"] {
        // 앱이 앞의 글로 되돌리고 다시 연다.
        keyboard.input.text = "앞말 ㄷ".chars().collect();
        keyboard.input.cursor = keyboard.input.text.len();
        (keyboard.input.underlined, keyboard.input.loose) = (None, None);
        keyboard.input.updates.clear();
        keyboard.reopen();
        assert_eq!(keyboard.input.text(), expected);
    }
}

/// 글쇠가 없어진 사이에 사용자가 커서를 옮겼거나 앱이 글을 바꿨으면, 그 자리의 글을 덮지 않는다.
#[test]
fn nothing_else_is_covered_when_a_lost_letter_is_looked_for() {
    for before in ["", "ㄷ ", "앞말 ㄷ ", "ㄷㄷ"] {
        // 없어진 글쇠 앞까지 들어간 글.
        let there = format!("{before}ㄷ뒤 ㄷ");
        let end = before.chars().count() + 1;
        let moved = (0..=there.chars().count()).filter(|at| *at != end).map(|at| (there.clone(), at));
        let whole = |text: &str| (text.to_owned(), text.chars().count());
        let changed = ["", "뒤", "자동 완성", "다른 글 ㄷ", "ㄷ다", "데리", "앞말 드"].map(whole);
        for (text, cursor) in moved.chain(changed) {
            let mut keyboard = typist(App::Plain, (before, "뒤 ㄷ"), false);
            press(&mut keyboard, 'ㄷ');
            keyboard.reopen();
            keyboard.input.cut = true;
            press(&mut keyboard, 'ㅔ');
            keyboard.input.cut = false;
            keyboard.input.text = text.chars().collect();
            keyboard.input.cursor = cursor;
            (keyboard.input.underlined, keyboard.input.loose) = (None, None);
            keyboard.input.updates.clear();
            keyboard.reopen();
            assert_eq!(keyboard.input.text(), text, "{before:?} {cursor}");
            // 다음 글자는 커서 자리에 들어간다.
            press(&mut keyboard, 'ㅋ');
            let (head, tail): (String, String) =
                (text.chars().take(cursor).collect(), text.chars().skip(cursor).collect());
            assert_eq!(keyboard.input.text(), format!("{head}ㅋ{tail}"), "{before:?} {cursor}");
        }
    }
}

/// 닫힌 동안 글을 버린 자판과 버리지 않은 자판이, 다시 연 뒤에 같은 글을 적고 같은 낱말을 제안한다.
#[test]
fn forgetting_the_text_while_closed_changes_nothing_after_opening() {
    let mut dice = dice(852);
    for round in 0..500 {
        let (cheonjiin, latin) = (round % 4 == 3, round % 4 == 1);
        let letters = if latin { "helotahnsw  ..X".chars().collect() } else { letters(cheonjiin) };
        let before = ["", "앞말 ", "앞", "Hello ", "우리 집 ", "끝. "][dice(6)];
        let steps: Vec<(char, bool)> =
            (0..4 + dice(12)).map(|_| (letters[dice(letters.len())], dice(4) == 0)).collect();
        let speak_latin = |keys: &mut Keys| {
            if latin && keys.language() != Language::Latin {
                keys.switch_language(0);
            }
        };
        let run = |forgets: bool| {
            let mut keyboard = typist(App::Plain, (before, ""), cheonjiin);
            let keys = keyboard.keys.as_mut().unwrap();
            keys.set_helps(true, true);
            speak_latin(keys);
            let mut seen = Vec::new();
            for (key, closes) in &steps {
                press(&mut keyboard, *key);
                if *closes {
                    act(&mut keyboard, |keys| keys.finish().to_vec());
                    let near = keyboard.input.near().unwrap_or_default();
                    let at = keyboard.input.place(keyboard.input.cursor);
                    keyboard.session.resuming = Resuming::default();
                    let keys = keyboard.keys.as_mut().unwrap();
                    keys.leave();
                    keys.leave_aside();
                    if forgets {
                        keys.forget_text();
                    }
                    keys.open(editor(), &near, Cursor { start: at, end: at, composed: -1 });
                    speak_latin(keys);
                }
                let keys = keyboard.keys.as_ref().unwrap();
                seen.push((keyboard.input.text(), keys.suggestions().to_vec(), keys.shift()));
            }
            seen
        };
        assert_eq!(run(true), run(false), "{before:?} {steps:?}");
    }
}

/// 조합하던 글자를 모두 지운 것이 입력란에 들어갔으면, 그 글자로 되돌아가지 않는다. 커서가 우연히 같은 글자의 뒤로 옮겨 가도 덮지 않는다.
#[test]
fn a_letter_that_was_erased_is_not_looked_for() {
    for (before, after) in [("ㄷ", ""), ("", "ㄷ"), ("앞 ㄷ", "뒤")] {
        for cursor in 0..=(before.chars().count() + after.chars().count()) {
            let mut keyboard = typist(App::Plain, (before, after), false);
            press(&mut keyboard, 'ㄷ');
            // 글이 바뀔 때마다 다시 여는 칸이라는 것을 안다.
            keyboard.reopen();
            press(&mut keyboard, 'X');
            told(&mut keyboard);
            keyboard.input.cut = true;
            for key in ['X', 'ㅏ', 'ㅋ'] {
                press(&mut keyboard, key);
            }
            keyboard.input.cut = false;
            keyboard.input.cursor = cursor;
            (keyboard.input.underlined, keyboard.input.loose) = (None, None);
            keyboard.input.updates.clear();
            keyboard.reopen();
            assert_eq!(keyboard.input.text(), format!("{before}{after}"), "{before:?} {cursor}");
        }
    }
}

/// 말하는 동안 글쇠를 치며 말도 이어서 들어온다. 친 글자는 갈라지지 않고 말의 뒤에 온전하게 남는다. 글이 바뀔 때마다 다시 여는 입력란은
/// 아직 갈라진다(#1120).
#[test]
fn letters_typed_while_speaking_stay_whole() {
    let more = [("ㄱㅏㅂXㄴㅏ", "가나"), ("ㄷㅔㅂXXㅏ", "다"), ("ㅇㅏㄴㄴㅕㅇ", "안녕")];
    let all = WORDS.iter().chain(&more).map(|&(keys, word)| (keys, word, false));
    let strokes = [
        ("ㄴㆍㆍㅡ", "뇨"),
        ("ㅇㅣㅂㅂㆍㅣㅣㅇ", "이펭"),
        ("ㄱㅣㆍㅂㅅㅇㅣ", "값이"),
        ("ㅅㅅㆍㆍㅣㅇ", "형"),
        ("ㄴㆍXㆍㆍㅡ", "뇨"),
        ("ㄴㆍㆍㅡXㅡ ㄴㅣ", "뇨 니"),
    ];
    let all: Vec<_> = all.chain(strokes.map(|(keys, word)| (keys, word, true))).collect();
    let partials = ["내일", "내일 아침", "내일 아침에", "내일 아침에 만나", "내일 아침에 만나요"];
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Messenger, App::Paragraphs] {
        for &(keys, word, cheonjiin) in &all {
            let count = keys.chars().count();
            // `from`번째 글쇠부터 `every`개마다 말이 바뀌고, `done`번째 뒤에 말이 끝난다.
            for (from, every) in [(0, 99), (0, 1), (0, 2), (1, 2), (1, 3)] {
                for done in (0..=count).chain([99]) {
                    for told_late in [false, true] {
                        let mut keyboard = typist(app, ("앞말 ", ""), cheonjiin);
                        keyboard.listening = true;
                        keyboard.start();
                        let speak = |keyboard: &mut Keyboard, state, text: &str| {
                            keyboard.next = keyboard.next.max(1);
                            keyboard.hear(&Segment { id: 0, state, text: text.to_owned(), ..Segment::default() });
                            keyboard.tidy();
                        };
                        speak(&mut keyboard, SegmentState::Listening, partials[0]);
                        keyboard.wait(300);
                        let (mut said, mut ended) = (0, false);
                        for (i, key) in keys.chars().enumerate() {
                            if i == done {
                                speak(&mut keyboard, SegmentState::Done, "내일 아침에 만나요.");
                                ended = true;
                            }
                            press(&mut keyboard, key);
                            if !ended && i >= from && (i - from) % every == 0 {
                                said = (said + 1).min(partials.len() - 1);
                                speak(&mut keyboard, SegmentState::Listening, partials[said]);
                            }
                            if told_late {
                                keyboard.wait(300);
                            }
                        }
                        if !ended {
                            speak(&mut keyboard, SegmentState::Done, "내일 아침에 만나요.");
                        }
                        press(&mut keyboard, ' ');
                        keyboard.wait(5000);
                        let text = keyboard.input.text();
                        let whole = ["", ".", " ", ". "].map(|gap| format!("앞말 내일 아침에 만나요{gap}{word} "));
                        if !whole.contains(&text) {
                            wrong.push(format!("{app:?} {keys} {from}/{every} {done} {told_late}: {text:?}"));
                        }
                    }
                }
            }
        }
    }
    let count = |app: &str| wrong.iter().filter(|line| line.starts_with(app)).count();
    let counts = ["Plain", "Messenger", "Paragraphs"].map(count);
    assert!(wrong.is_empty(), "{counts:?}\n{}", wrong[..wrong.len().min(40)].join("\n"));
}

/// 말과 글쇠를 아무 때나 섞는다. 말과 친 낱말은 모두 한 번씩, 갈라지지 않고 남는다.
#[test]
fn speech_and_keys_mixed_at_any_time_both_stay_whole() {
    let plain =
        [("ㄴㅛ", "뇨"), ("ㄱㅏㅂㅅㅇㅣ", "값이"), ("ㅇㅣㅍㅔㅇ", "이펭"), ("ㅎㅕㅇ", "형"), ("ㄷㅔㅂXXㅏ", "다")];
    let strokes =
        [("ㄴㆍㆍㅡ", "뇨"), ("ㄱㅣㆍㅂㅅㅇㅣ", "값이"), ("ㅇㅣㅂㅂㆍㅣㅣㅇ", "이펭"), ("ㅅㅅㆍㆍㅣㅇ", "형")];
    let speech = [
        ["내일", "내일 아침", "내일 아침에 만나요."],
        ["회의", "회의실도", "회의실도 예약해 줘."],
        ["그럼", "그럼 저녁", "그럼 저녁은 나중에."],
    ];
    let keep = ["내일 아침에 만나", "회의실도 예약해", "그럼 저녁은 나중에"];
    let mut wrong = Vec::new();
    for lag in [0, 20, 60] {
        for app in [App::Plain, App::Messenger, App::Paragraphs] {
            let mut dice = dice(1120);
            for round in 0..100 {
                LAG.set(lag);
                let cheonjiin = round % 2 == 1;
                let words: Vec<_> = if cheonjiin { strokes.to_vec() } else { plain.to_vec() };
                let mut keyboard = typist(app, ("앞말 ", ""), cheonjiin);
                keyboard.listening = true;
                keyboard.start();
                let mut log = String::new();
                let (mut typed, mut left) = (Vec::new(), Vec::new());
                let (mut id, mut part) = (0, 0);
                loop {
                    // 새 말이 글자를 조합하는 중에 시작하면 그 글자는 말의 앞에서 끝난다.
                    let speaks = id < 3
                        && (part > 0 || left.is_empty())
                        && (dice(2) == 0 || typed.len() == words.len() && left.is_empty());
                    if speaks {
                        let state = if part == 2 { SegmentState::Done } else { SegmentState::Listening };
                        keyboard.next = keyboard.next.max(id as i32 + 1);
                        let text = speech[id][part].to_owned();
                        log += &format!("[{text}]");
                        keyboard.hear(&Segment { id: id as i32, state, text, ..Segment::default() });
                        keyboard.tidy();
                        part += 1;
                        if part == 3 {
                            (id, part) = (id + 1, 0);
                        }
                    } else {
                        if left.is_empty() {
                            if typed.len() == words.len() {
                                break;
                            }
                            let (keys, word) = words[typed.len()];
                            left = keys.chars().rev().collect();
                            left.insert(0, ' ');
                            typed.push(word);
                        }
                        let key = left.pop().unwrap();
                        log.push(key);
                        press(&mut keyboard, key);
                        keyboard.input.now -= 150;
                    }
                    let rest = [0, 0, 5, 30, 100, 300][dice(6)];
                    log += &format!("{rest}");
                    keyboard.wait(rest);
                    if dice(3) > 0 {
                        while !keyboard.input.updates.is_empty() {
                            keyboard.select();
                        }
                        log.push('!');
                    }
                }
                keyboard.wait(5000);
                let text = keyboard.input.text();
                let split = text.chars().any(|c| ('ㄱ'..='ㅣ').contains(&c) || c == 'ㆍ');
                let once = |word: &&str| text.matches(*word).count() == 1;
                let why = if !keep.iter().all(once) {
                    "말"
                } else if split {
                    "갈라짐"
                } else if !typed.iter().all(once) {
                    "글자"
                } else {
                    continue;
                };
                wrong.push(format!("{why} {lag} {app:?} {round}: {text:?}\n      {log}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}

/// 말하며 이어 친다. 마지막 결과의 앞과 뒤의 사이(ms)와, 앱이 글을 늦게 반영하는 시간을 바꾼다.
#[test]
fn a_late_app_keeps_the_speech_and_the_letters() {
    let words = [
        ("ㄴㅛ", "뇨", false),
        ("ㄱㅏㅂㅅㅇㅣ", "값이", false),
        ("ㄴㆍㆍㅡ", "뇨", true),
        ("ㅅㅅㆍㆍㅣㅇ", "형", true),
    ];
    let gaps = [0, 30, 300].into_iter().flat_map(|a| [0, 30, 300].map(|b| (a, b)));
    let cases: Vec<_> = [(App::Plain, 20), (App::Plain, 150), (App::Plain, 400)]
        .into_iter()
        .flat_map(|(app, lag)| gaps.clone().map(move |(before, after)| (app, lag, before, after)))
        .collect();
    for (app, lag, before, after) in cases {
        LAG.set(lag);
        for (keys, word, cheonjiin) in words {
            for done in 0..=keys.chars().count() {
                let mut keyboard = typist(app, ("앞말 ", ""), cheonjiin);
                keyboard.listening = true;
                keyboard.start();
                keyboard.next = 1;
                let speak = |keyboard: &mut Keyboard, state, text: &str| {
                    keyboard.hear(&Segment { id: 0, state, text: text.to_owned(), ..Segment::default() });
                    keyboard.tidy();
                };
                speak(&mut keyboard, SegmentState::Listening, "내일");
                keyboard.wait(300);
                for (i, key) in keys.chars().chain([' ']).enumerate() {
                    if i == done {
                        speak(&mut keyboard, SegmentState::Listening, "내일 아침");
                        keyboard.wait(before);
                        speak(&mut keyboard, SegmentState::Done, "내일 아침에 만나요.");
                        keyboard.wait(after);
                    }
                    press(&mut keyboard, key);
                }
                keyboard.wait(5000);
                let text = keyboard.input.text();
                let whole = ["", ".", " ", ". "].map(|gap| format!("앞말 내일 아침에 만나요{gap}{word} "));
                assert!(whole.contains(&text), "{app:?} {lag} {before} {after} {keys} {done}: {text:?}");
            }
        }
    }
}

/// 앱이 답하지 않는 동안 친 낱자는 하나씩 뒤에 더하므로 밑줄이 마지막 낱자에만 있다. 답이 온 뒤에 친 글쇠는 조합하던 글자를 모두 바꾼다.
#[test]
fn letters_typed_while_the_app_is_silent_are_replaced_together() {
    let mut keyboard = typist(App::Plain, ("앞말 ", ""), true);
    keyboard.listening = true;
    keyboard.start();
    keyboard.next = 1;
    let hear = |keyboard: &mut Keyboard, state, text: &str| {
        keyboard.hear(&Segment { id: 0, state, text: text.to_owned(), ..Segment::default() });
        keyboard.tidy();
    };
    hear(&mut keyboard, SegmentState::Listening, "내일");
    keyboard.wait(300);
    keyboard.input.silent = u64::MAX;
    hear(&mut keyboard, SegmentState::Done, "내일 봐요.");
    for (i, key) in "ㄴㆍㆍㅡ ".chars().enumerate() {
        if i == 3 {
            keyboard.input.silent = 0;
            keyboard.wait(100);
        }
        press(&mut keyboard, key);
    }
    keyboard.wait(5000);
    assert_eq!(keyboard.input.text(), "앞말 내일 봐요뇨 ");
}
