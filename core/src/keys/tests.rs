use std::collections::VecDeque;

use super::*;
use crate::{
    habits::{Habits, Lent},
    keyed,
    record::Source,
};

const PLAIN: i32 = 0x1;
const SENTENCES: i32 = 0x4001;
const PASSWORD: i32 = 0x81;
/// 기본 설정에서 길게 누르는 시간과, 지우기를 되풀이하는 시간(ms).
const HOLD: u64 = 150;
const REPEAT_AFTER: u64 = 300;
const REPEAT_WORD: u64 = 120;

/// Android의 입력란을 흉내 낸다. 글은 UTF-16 단위로 다룬다.
struct Phone {
    keys: Keys,
    text: Vec<u16>,
    cursor: (usize, usize),
    composing: Option<(usize, usize)>,
    /// 아직 키보드에 알리지 않은 커서.
    updates: VecDeque<Cursor>,
    /// 커서를 바로 알릴지 여부. 시스템은 늦게 알릴 때가 많다.
    prompt: bool,
    others: Vec<Action>,
    now: u64,
}

impl Phone {
    fn open(input_type: i32, ime_options: i32, text: &str) -> Self {
        Self::with(Keys::new(Memory::default()), input_type, ime_options, text)
    }

    fn with(mut keys: Keys, input_type: i32, ime_options: i32, text: &str) -> Self {
        // 끈 것을 보는 시험만 따로 끈다.
        keys.set_helps(true, true);
        let text: Vec<u16> = text.encode_utf16().collect();
        let at = text.len() as i32;
        let cursor = Cursor { start: at, end: at, composed: -1 };
        keys.open(Editor::from_editor(input_type, ime_options), &String::from_utf16(&text).unwrap(), cursor);
        let cursor = (text.len(), text.len());
        Self { keys, text, cursor, composing: None, updates: VecDeque::new(), prompt: true, others: vec![], now: 1000 }
    }

    fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    fn replace(&mut self, start: usize, end: usize, text: &str) {
        let text: Vec<u16> = text.encode_utf16().collect();
        self.cursor = (start + text.len(), start + text.len());
        self.text.splice(start..end, text);
    }

    fn run(&mut self, act: impl FnOnce(&mut Keys) -> &[Action]) {
        let actions = act(&mut self.keys).to_vec();
        for action in actions {
            let before = (self.cursor, self.composing);
            let (start, end) = self.composing.unwrap_or(self.cursor);
            match action {
                Action::Commit(text) => {
                    self.replace(start, end, &text);
                    self.composing = None;
                }
                Action::Compose(text) => {
                    self.replace(start, end, &text);
                    self.composing = (!text.is_empty()).then_some((start, self.cursor.0));
                }
                Action::Finish => self.composing = None,
                Action::Delete(length) => {
                    assert!(self.composing.is_none() && self.cursor.0 == self.cursor.1);
                    let at = self.cursor.0;
                    self.replace(at - usize::from(length), at, "");
                }
                Action::Erase if self.cursor.0 != self.cursor.1 => self.replace(self.cursor.0, self.cursor.1, ""),
                Action::Erase => {
                    let at = self.cursor.0;
                    self.replace(at.saturating_sub(1), at, "");
                }
                Action::Cursor(step) => {
                    let at = self.cursor.0.saturating_add_signed(step.into()).min(self.text.len());
                    self.cursor = (at, at);
                }
                other => self.others.push(other),
            }
            if before != (self.cursor, self.composing) {
                self.notify();
            }
        }
        if self.prompt {
            self.deliver();
        }
    }

    fn notify(&mut self) {
        let composed = self.composing.map_or(-1, |(_, end)| end as i32);
        self.updates.push_back(Cursor { start: self.cursor.0 as i32, end: self.cursor.1 as i32, composed });
    }

    /// 밀린 커서를 모두 알린다.
    fn deliver(&mut self) {
        while let Some(cursor) = self.updates.pop_front() {
            self.deliver_one(cursor);
        }
    }

    fn deliver_one(&mut self, cursor: Cursor) {
        if self.keys.selected(cursor) {
            let start = self.cursor.0.saturating_sub(self.keys.reading());
            let before = String::from_utf16_lossy(&self.text[start..self.cursor.0]);
            let prompt = std::mem::replace(&mut self.prompt, false);
            self.run(|keys| keys.sync(&before));
            let after = char::decode_utf16(self.text[self.cursor.1..].iter().copied()).next();
            self.keys.set_after(after.map(|c| c.unwrap_or('?')));
            self.prompt = prompt;
        }
    }

    /// 사용자가 입력란을 눌러 커서를 옮긴다.
    fn touch(&mut self, start: usize, end: usize) {
        self.cursor = (start, end);
        self.notify();
        self.deliver();
    }

    fn point(&self, code: Code) -> (f32, f32) {
        self.keys.board().find(code).unwrap_or_else(|| panic!("{code:?}")).rect.center()
    }

    fn down(&mut self, finger: i32, code: Code) {
        let ((x, y), now) = (self.point(code), self.now);
        self.run(|keys| keys.down(finger, x, y, now));
    }

    fn up(&mut self, finger: i32, code: Code) {
        let ((x, y), now) = (self.point(code), self.now);
        self.run(|keys| keys.up(finger, x, y, now));
    }

    fn press(&mut self, code: Code) {
        let ((x, y), now) = (self.point(code), self.now);
        self.run(|keys| keys.down(0, x, y, now));
        self.run(|keys| keys.up(0, x, y, now + 40));
        self.now += 1000;
    }

    /// 키를 누른 채로 `ms`만큼 기다린다.
    fn wait(&mut self, ms: u64) {
        let end = self.now + ms;
        while let Some(at) = self.keys.wake().filter(|&at| at <= end) {
            self.now = at;
            self.run(|keys| keys.tick(at));
        }
        self.now = end;
    }

    /// 글자를 하나씩 누른다. `<`는 지우기, `^`는 shift다.
    fn type_keys(&mut self, keys: &str) -> &mut Self {
        for c in keys.chars() {
            if let Some(plain) = ('ㄱ'..='ㅣ').find(|&jamo| jamo != c && shifted(jamo) == c) {
                self.press(Code::Shift);
                self.press(Code::Char(plain));
                continue;
            }
            self.press(match c {
                '<' => Code::Delete,
                '^' => Code::Shift,
                ' ' => Code::Space,
                '\n' => Code::Enter,
                c => Code::Char(c),
            });
        }
        self
    }

    fn latin(&mut self) -> &mut Self {
        self.press(Code::Language);
        self
    }

    fn suggestions(&self) -> Vec<&str> {
        self.keys.suggestions().iter().map(|one| &*one.text).collect()
    }
}

#[test]
fn hangul_is_typed_into_the_field() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.type_keys("ㅇㅏㄴㄴㅕㅇ ㅎㅏㅅㅔㅇㅛ");
    assert_eq!((phone.text().as_str(), phone.composing), ("안녕 하세요", Some((5, 6))));
    phone.type_keys("<<<");
    assert_eq!(phone.text(), "안녕 하");
    phone.type_keys("<ㅎㅏㄹㄲㅏ.");
    assert_eq!((phone.text().as_str(), phone.composing), ("안녕 할까.", None));
    phone.latin().type_keys("ok\n").latin().type_keys("ㅋㅋ");
    assert_eq!(phone.text(), "안녕 할까.ok\nㅋㅋ");
}

#[test]
fn moving_the_cursor_ends_the_syllable() {
    let mut phone = Phone::open(PLAIN, 0, "가나다");
    phone.type_keys("ㄹㅏ");
    phone.touch(1, 1);
    assert_eq!(phone.composing, None);
    phone.type_keys("ㅁㅏ");
    assert_eq!(phone.text(), "가마나다라");
    // 옮겨 간 곳의 글자는 조합하던 것이 아니므로 통째로 지운다.
    phone.touch(3, 3);
    phone.type_keys("<");
    assert_eq!(phone.text(), "가마다라");
}

#[test]
fn a_selection_is_replaced_or_erased() {
    let mut phone = Phone::open(PLAIN, 0, "하나 둘 셋");
    phone.touch(3, 4);
    phone.type_keys("ㄴㅔ");
    assert_eq!(phone.text(), "하나 네 셋");
    phone.touch(2, 4);
    phone.type_keys("<");
    assert_eq!((phone.text().as_str(), phone.others.len()), ("하나 셋", 0));
    phone.type_keys("<");
    assert_eq!(phone.text(), "하 셋");
}

#[test]
fn late_cursor_updates_do_not_break_a_syllable() {
    let mut phone = Phone::open(PLAIN, 0, "앞 ");
    phone.prompt = false;
    phone.type_keys("ㅂㅏㄷㅇㅏ ㅆㅡㄱㅣ");
    assert!(phone.updates.len() > 5);
    // 가장 늦은 것만 알리는 입력란도 있다.
    phone.updates.drain(..3);
    phone.deliver();
    phone.type_keys("ㅇㅛ<ㅓ");
    phone.deliver();
    assert_eq!((phone.text().as_str(), phone.composing), ("앞 받아 쓰기어", Some((7, 8))));
}

/// 받아쓴 글이 커서 자리에 들어갔다. 자판은 모른다.
fn dictate(phone: &mut Phone, text: &str) {
    phone.replace(phone.cursor.0, phone.cursor.1, text);
    phone.notify();
}

#[test]
fn a_syllable_begun_before_the_speech_is_told_stays_whole() {
    // 읽는 길이보다 앞에 글이 더 있거나 말한 글이 길 때도 같다.
    let befores = [String::new(), "네. ".to_owned(), "가 ".repeat(100)];
    let speeches = ["내일 봐요.".to_owned(), format!("{}내일 봐요.", "나는 😀 ".repeat(100))];
    for (before, said) in befores.iter().flat_map(|before| speeches.iter().map(move |said| (before, said))) {
        let mut phone = Phone::open(PLAIN, 0, before);
        phone.prompt = false;
        dictate(&mut phone, said);
        phone.press(Code::Char('ㅎ'));
        phone.deliver();
        phone.press(Code::Char('ㅏ'));
        phone.deliver();
        phone.type_keys("ㄴㅏ");
        assert_eq!(phone.text(), format!("{before}{said}하나"));
        // 커서를 옮기면 조합을 끝낸다. 앞의 글자가 조합하던 글자와 같아도 그 자리가 아니면 이어 가지 않는다.
        phone.type_keys("<<ㄴ");
        phone.deliver();
        let at = phone.text.len() - 3;
        phone.composing = None;
        phone.touch(at, at);
        phone.type_keys("ㅏ");
        assert!(phone.text().ends_with("봐요ㅏ.하ㄴ"), "{}", phone.text());
    }
}

#[test]
fn a_syllable_begun_before_a_tidied_text_is_told_stays_whole() {
    for (said, tidied) in [("음 내일 봐요", "내일 봐요"), ("내일 봐요", "내일 봐요, 그럼"), ("네 시", "세 시")]
    {
        for before in ["", "그럼 ", &"가 ".repeat(100)] {
            let mut phone = Phone::open(PLAIN, 0, before);
            dictate(&mut phone, said);
            phone.deliver();
            phone.prompt = false;
            let at = phone.cursor.0;
            phone.replace(at - said.encode_utf16().count(), at, tidied);
            phone.keys.rewritten(said, tidied);
            phone.notify();
            phone.press(Code::Char('ㅎ'));
            phone.deliver();
            phone.type_keys("ㅏㄴㅏ");
            phone.deliver();
            assert_eq!(phone.text(), format!("{before}{tidied}하나"));
        }
    }
}

#[test]
fn touching_behind_the_same_syllable_ends_the_composition() {
    for middle in [" 나 ", &" 나".repeat(60)] {
        let mut phone = Phone::open(PLAIN, 0, &format!("{}가{middle}", "다 ".repeat(40)));
        phone.type_keys("ㄱㅏ");
        // 앱이 조합을 끝내고 커서를 알린다.
        phone.composing = None;
        phone.touch(81, 81);
        phone.type_keys("ㅇ");
        assert_eq!(phone.text(), format!("{}가ㅇ{middle}가", "다 ".repeat(40)));
    }
}

#[test]
fn a_field_cleared_after_sending_keeps_the_new_syllable() {
    let mut phone = Phone::open(PLAIN, 4, "");
    phone.type_keys("ㄴㅔ\n");
    assert_eq!(phone.others, [Action::Submit]);
    // 앱이 글을 보내고 입력란을 비운 것을 알리기 전에 다음 글자를 적는다.
    (phone.text, phone.cursor) = (Vec::new(), (0, 0));
    phone.notify();
    phone.prompt = false;
    phone.type_keys("ㅎ");
    phone.updates.pop_front();
    phone.deliver();
    phone.type_keys("ㅏ");
    assert_eq!(phone.text(), "하");
}

#[test]
fn shift_works_once_and_locks_on_a_double_tap() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.latin().type_keys("^ab");
    assert_eq!(phone.text(), "Ab");
    phone.down(0, Code::Shift);
    phone.up(0, Code::Shift);
    assert_eq!(phone.keys.shift(), Shift::Once);
    phone.now += 100;
    phone.press(Code::Shift);
    assert_eq!(phone.keys.shift(), Shift::Locked);
    phone.type_keys("cd^e");
    assert_eq!(phone.text(), "AbCDe");
    // 천천히 두 번 누르면 켰다가 끈다.
    phone.type_keys("^^f");
    assert_eq!(phone.text(), "AbCDef");
}

#[test]
fn holding_shift_or_symbols_lasts_until_release() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.latin();
    phone.down(1, Code::Shift);
    for c in ['a', 'b'] {
        phone.down(0, Code::Char(c));
        phone.up(0, Code::Char(c));
    }
    phone.up(1, Code::Shift);
    phone.type_keys("c");
    assert_eq!(phone.text(), "ABc");

    let symbols = phone.point(Code::Layer(Layer::Symbols));
    phone.run(|keys| keys.down(1, symbols.0, symbols.1, 0));
    phone.down(0, Code::Char('#'));
    phone.up(0, Code::Char('#'));
    phone.run(|keys| keys.up(1, symbols.0, symbols.1, 0));
    assert_eq!(phone.keys.board().layer, Layer::Letters(Language::Latin));
    // 누른 채로 글자까지 밀어도 된다.
    phone.run(|keys| keys.down(0, symbols.0, symbols.1, 0));
    let (x, y) = phone.point(Code::Char('5'));
    phone.run(|keys| keys.drag(0, x, y, 0));
    assert!(phone.keys.pressed(&phone.keys.board().find(Code::Char('5')).unwrap().clone()));
    phone.run(|keys| keys.up(0, x, y, 0));
    let (x, y) = phone.point(Code::Shift);
    phone.run(|keys| keys.down(0, x, y, 0));
    phone.up(0, Code::Char('q'));
    phone.type_keys("q");
    assert_eq!(phone.text(), "ABc#5Qq");
    // 짧게 누르면 판이 그대로 바뀐다.
    phone.press(Code::Layer(Layer::Symbols));
    assert_eq!(phone.keys.board().layer, Layer::Symbols);
    phone.press(Code::Letters);
    assert_eq!(phone.keys.board().layer, Layer::Letters(Language::Latin));
}

#[test]
fn overlapping_presses_are_typed_in_order() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.down(0, Code::Char('ㅎ'));
    phone.down(1, Code::Char('ㅏ'));
    phone.up(1, Code::Char('ㅏ'));
    phone.up(0, Code::Char('ㅎ'));
    phone.down(0, Code::Char('ㄴ'));
    phone.down(1, Code::Space);
    phone.up(0, Code::Char('ㄴ'));
    phone.up(1, Code::Space);
    assert_eq!(phone.text(), "한 ");
}

#[test]
fn a_long_press_opens_choices() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.down(0, Code::Char('ㅂ'));
    assert_eq!(phone.keys.popup(), None);
    phone.wait(HOLD);
    let popup = phone.keys.popup().unwrap();
    assert_eq!((popup.texts, popup.chosen), (&["1", "ㅃ"][..], 0));
    phone.up(0, Code::Char('ㅂ'));
    // 옆으로 밀어 다른 글을 고른다. 자모는 조합된다.
    phone.down(0, Code::Char('ㅂ'));
    phone.wait(HOLD);
    let (x, now) = (popup.first.center().0 + popup.step, phone.now);
    phone.run(|keys| keys.drag(0, x, 0.0, now));
    assert_eq!(phone.keys.popup().unwrap().chosen, 1);
    phone.run(|keys| keys.up(0, x, 0.0, now));
    phone.type_keys("ㅏ");
    assert_eq!(phone.text(), "1빠");
    phone.latin().type_keys("^");
    phone.down(0, Code::Char('n'));
    phone.wait(HOLD);
    let popup = phone.keys.popup().unwrap();
    let (x, now) = (popup.first.center().0 + popup.step, phone.now);
    phone.run(|keys| keys.up(0, x, 0.0, now));
    assert_eq!(phone.text(), "1빠Ñ");
}

#[test]
fn the_language_key_leaves_the_symbol_boards() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.press(Code::Layer(Layer::Symbols));
    phone.press(Code::Char('₩'));
    // 기호 판에서 한/영을 바꾸면 바꾼 언어의 글자 판이 나온다. 그 언어로 연 기호 판에서는 `$`가 앞에 있다.
    phone.press(Code::Language);
    assert_eq!(phone.keys.board().layer, Layer::Letters(Language::Latin));
    phone.press(Code::Char('a'));
    phone.press(Code::Layer(Layer::Symbols));
    phone.press(Code::Char('$'));
    // 바꾸지 않고 돌아가는 키는 그대로다.
    phone.press(Code::Letters);
    assert_eq!(phone.keys.board().layer, Layer::Letters(Language::Latin));
    phone.press(Code::Layer(Layer::Symbols));
    phone.press(Code::Layer(Layer::More));
    phone.press(Code::Language);
    assert_eq!(phone.keys.board().layer, Layer::Letters(Language::Hangul));
    phone.press(Code::Char('ㅏ'));
    assert_eq!(phone.text(), "₩a$ㅏ");
    // 기호 판의 키를 누른 채 언어를 바꾸면, 그 키를 떼도 앞의 언어로 돌아가지 않는다.
    let symbols = phone.point(Code::Layer(Layer::Symbols));
    phone.run(|keys| keys.down(1, symbols.0, symbols.1, 0));
    phone.down(0, Code::Language);
    phone.up(0, Code::Language);
    phone.run(|keys| keys.up(1, symbols.0, symbols.1, 0));
    assert_eq!((phone.keys.board().layer, phone.keys.language()), (Layer::Letters(Language::Latin), Language::Latin));
    // 천지인을 쓰면 천지인이 나온다.
    let mut phone = with_switch(Switch::Both, true, "");
    phone.latin();
    phone.press(Code::Layer(Layer::Symbols));
    phone.press(Code::Language);
    assert!(phone.keys.board().find(Code::Skip).is_some());
    let mut phone = Phone::open(0x11, 0, "verbatim");
    phone.press(Code::Layer(Layer::Symbols));
    phone.press(Code::Domain);
    assert_eq!(phone.text(), "verbatim.com");
}

#[test]
fn choices_stay_on_the_board() {
    let layers = [
        Layer::Letters(Language::Hangul),
        Layer::Letters(Language::Latin),
        Layer::Symbols,
        Layer::More,
        Layer::Pad,
        Layer::Voice,
    ];
    for layer in layers {
        for kind in [Kind::Text, Kind::Email, Kind::Number, Kind::Phone, Kind::Date] {
            let wide = Wide::new(634.0, false, true).0;
            let boards = [false, true]
                .map(|numbers| [Board::new(layer, kind, numbers), Board::wide(layer, kind, numbers, wide)])
                .concat();
            for key in boards.iter().flat_map(Board::keys).filter(|key| !key.hold.is_empty()) {
                let popup = Popup::new(*key, 0);
                let last = popup.first.x + popup.step * (popup.texts.len() - 1) as f32;
                assert!(last >= -1e-3 && last + popup.first.w <= 1.001, "{key:?}");
                assert_eq!(popup.at(key.rect.center().0), 0);
                assert_eq!(popup.at(last + popup.first.w / 2.0), popup.texts.len() - 1);
            }
        }
    }
}

#[test]
fn holding_a_letter_types_its_double() {
    let hangul = Layer::Letters(Language::Hangul);
    let first = |numbers: bool, c: char| {
        Board::new(hangul, Kind::Text, numbers).find(Code::Char(c)).unwrap().hold.first().copied()
    };
    for (c, double, number) in [
        ('ㅂ', "ㅃ", "1"),
        ('ㅈ', "ㅉ", "2"),
        ('ㄷ', "ㄸ", "3"),
        ('ㄱ', "ㄲ", "4"),
        ('ㅅ', "ㅆ", "5"),
        ('ㅐ', "ㅒ", "9"),
        ('ㅔ', "ㅖ", "0"),
    ] {
        // 숫자 줄이 없으면 숫자가 먼저다.
        assert_eq!((first(true, c), first(false, c)), (Some(double), Some(number)));
    }
    assert_eq!(['ㅛ', 'ㅕ', 'ㅑ'].map(|c| first(true, c)), [Some("_"), Some("<"), Some(">")]);

    // 길게 눌러 적은 글자도 앞뒤의 글자와 이어진다. `true`는 길게 누른 것이다.
    for (keys, text) in [
        (&[('ㄱ', true), ('ㅏ', false)][..], "까"),
        (&[('ㄱ', false), ('ㅐ', true)], "걔"),
        (&[('ㄱ', false), ('ㅔ', true)], "계"),
        (&[('ㅇ', false), ('ㅣ', false), ('ㅅ', true), ('ㅓ', false)], "이써"),
        (&[('ㅇ', false), ('ㅣ', false), ('ㅅ', true), ('ㄷ', false), ('ㅏ', false)], "있다"),
        (&[('ㅂ', true), ('ㅏ', false), ('ㄹ', false), ('ㄹ', false), ('ㅣ', false)], "빨리"),
        (&[('ㅈ', true), ('ㅏ', false), ('ㄷ', true), ('ㅏ', false)], "짜따"),
    ] {
        let mut phone = Phone::open(PLAIN, 0, "");
        phone.keys.set_number_row(true);
        for &(c, held) in keys {
            if held {
                phone.down(0, Code::Char(c));
                phone.wait(HOLD);
                phone.up(0, Code::Char(c));
            } else {
                phone.press(Code::Char(c));
            }
        }
        assert_eq!(phone.text(), text);
    }
}

#[test]
fn sliding_moves_to_the_next_key() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.keys.set_gestures(Gestures { slide: false, ..Gestures::default() });
    phone.down(0, Code::Char('ㅎ'));
    phone.up(0, Code::Char('ㄹ'));
    assert_eq!(phone.text(), "ㄹ");
    // 조금 밀린 것은 누른 키 그대로다.
    let (x, y) = phone.point(Code::Char('ㅏ'));
    phone.run(|keys| keys.down(0, x + 0.035, y, 0));
    phone.run(|keys| keys.up(0, x + 0.055, y, 0));
    assert_eq!(phone.text(), "라");
    phone.down(0, Code::Enter);
    phone.up(0, Code::Char('ㅁ'));
    assert_eq!(phone.text(), "라");
}

#[test]
fn sliding_over_letters_moves_the_cursor_and_types_nothing() {
    for (cheonjiin, code) in [(false, Code::Char('ㅎ')), (true, Code::Stroke('ㄱ')), (false, Code::Char('5'))] {
        let numeric = code == Code::Char('5');
        let mut phone = Phone::open(if numeric { 0x2 } else { PLAIN }, 0, "123456");
        phone.keys.set_cheonjiin(cheonjiin);
        let ((x, y), start) = (phone.point(code), phone.now);
        let slide = |phone: &mut Phone, dp: f32, dy: f32, now: u64| {
            phone.run(|keys| keys.drag(0, x + dp / 360.0, y + dy / 216.0, now));
        };
        phone.down(0, code);
        slide(&mut phone, -12.0, 2.0, start + 60);
        // 느리게 밀어도 목록이 열리지 않는다.
        phone.wait(400);
        assert_eq!((phone.keys.popup(), phone.keys.steering()), (None, false));
        slide(&mut phone, -(STEER_LETTER + 1.0), 3.0, start + 460);
        assert!(phone.keys.steering());
        slide(&mut phone, -(STEER_LETTER + 1.5 + STEP * 2.0), 3.0, start + 500);
        assert_eq!(phone.cursor, (4, 4));
        let (x, now) = (x - (STEER_LETTER + 1.5 + STEP * 2.0) / 360.0, start + 520);
        phone.run(|keys| keys.up(0, x, y, now));
        assert_eq!((phone.text().as_str(), phone.cursor), ("123456", (4, 4)), "{code:?}");
        // 조금 밀린 것은 누른 키 그대로다.
        let ((x, y), now) = (phone.point(code), now + 1000);
        phone.run(|keys| keys.down(0, x, y, now));
        phone.run(|keys| keys.up(0, x + 20.0 / 360.0, y, now + 80));
        assert_eq!(phone.text().chars().count(), 7, "{code:?}: {}", phone.text());
    }
}

#[test]
fn quick_typing_is_never_a_long_press() {
    // 키마다 0.24초를 누르고, 떼기 전에 다음 키를 누른다. 앞의 키의 목록은 0.15초에 열렸다.
    let mut phone = Phone::open(PLAIN, 0, "");
    let keys = ['ㅂ', 'ㅏ', 'ㄴ', 'ㄱ', 'ㅏ', 'ㅂ'];
    for (i, c) in keys.into_iter().enumerate() {
        phone.down(i as i32, Code::Char(c));
        phone.wait(60);
        if i > 0 {
            phone.up(i as i32 - 1, Code::Char(keys[i - 1]));
        }
        phone.wait(140);
    }
    phone.down(9, Code::Space);
    phone.up(5, Code::Char('ㅂ'));
    phone.up(9, Code::Space);
    assert_eq!(phone.text(), "반갑 ");
    // 목록에서 고른 것이나 오래 열어 둔 것은 그대로 적는다.
    phone.down(0, Code::Char('ㅂ'));
    phone.wait(HOLD + ROLL);
    phone.down(1, Code::Char('ㅏ'));
    phone.up(1, Code::Char('ㅏ'));
    assert_eq!(phone.text(), "반갑 1ㅏ");
    // 천천히 눌러도 다음 키와 겹치지 않으면 설정한 시간 안에는 글자다.
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.down(0, Code::Char('ㅂ'));
    phone.wait(HOLD - 1);
    phone.up(0, Code::Char('ㅂ'));
    assert_eq!(phone.text(), "ㅂ");
}

#[test]
fn a_release_told_late_is_still_a_tap() {
    let mut phone = Phone::open(PLAIN, 0, "");
    let ((x, y), start) = (phone.point(Code::Char('ㅁ')), phone.now);
    for (held, expected) in [(HOLD - 1, "ㅁ"), (HOLD, "ㅁ!")] {
        phone.run(|keys| keys.down(0, x, y, start));
        // 앱이 바빠 목록을 열고 나서야 손을 뗀 것을 안다. 뗀 시각은 시스템이 알려 준다.
        phone.run(|keys| keys.tick(start + HOLD + 80));
        assert!(phone.keys.popup().is_some());
        phone.run(|keys| keys.up(0, x, y, start + held));
        assert_eq!((phone.text().as_str(), phone.keys.popup()), (expected, None));
    }
}

#[test]
fn holding_the_space_bar_moves_the_cursor_or_spaces() {
    let off = Gestures { slide: false, ..Gestures::default() };
    let mut phone = Phone::open(PLAIN, 0, "abcdef");
    phone.keys.set_gestures(off);
    let (x, y) = phone.point(Code::Space);
    let slide = |phone: &mut Phone, dp: f32| {
        let now = phone.now;
        phone.run(|keys| keys.drag(0, x + dp / 360.0, y, now));
    };
    // 밀기를 껐으면 길게 누른 뒤에만 옮긴다.
    phone.down(0, Code::Space);
    slide(&mut phone, -30.0);
    assert!(!phone.keys.steering());
    phone.up(0, Code::Space);
    assert_eq!(phone.text(), "abcdef ");
    phone.wait(1000);
    phone.down(0, Code::Space);
    phone.wait(SURE - 1);
    assert!(!phone.keys.steering());
    phone.wait(1);
    assert!(phone.keys.steering());
    slide(&mut phone, -(STEP * 2.0 + 1.0));
    let (x, now) = (x - (STEP * 2.0 + 1.0) / 360.0, phone.now);
    phone.run(|keys| keys.up(0, x, y, now));
    assert_eq!((phone.text().as_str(), phone.cursor), ("abcdef ", (5, 5)));
    // 밀지 않고 떼거나 다른 키를 누르면 띄어 쓴다.
    phone.down(0, Code::Space);
    phone.wait(SURE + 200);
    phone.down(1, Code::Char('ㅏ'));
    phone.up(0, Code::Space);
    phone.up(1, Code::Char('ㅏ'));
    assert_eq!(phone.text(), "abcde ㅏf ");
    // 쓰지 않으면 오래 눌러도 띄어 쓸 뿐이다.
    phone.keys.set_gestures(Gestures { space: false, ..off });
    phone.down(0, Code::Space);
    assert_eq!(phone.keys.wake(), None);
    phone.up(0, Code::Space);
}

#[test]
fn the_chosen_times_are_kept() {
    let mut phone = Phone::open(PLAIN, 0, &"가".repeat(60));
    phone.keys.set_gestures(Gestures { hold_ms: 400, ..Gestures::default() });
    phone.down(0, Code::Char('ㅂ'));
    phone.wait(399);
    assert_eq!(phone.keys.popup(), None);
    phone.wait(1);
    assert!(phone.keys.popup().is_some());
    phone.keys.cancel(phone.now);
    let left = [Pace::Slow, Pace::Normal, Pace::Fast].map(|erase| {
        let mut phone = Phone::open(PLAIN, 0, &"가".repeat(60));
        phone.keys.set_gestures(Gestures { erase, ..Gestures::default() });
        phone.down(0, Code::Delete);
        phone.wait(1200);
        phone.text().chars().count()
    });
    assert!(left.is_sorted_by(|slow, fast| slow > fast), "{left:?}");
    let odd = Gestures { hold_ms: 7, buzz: 99, ..Gestures::default() }.fitted();
    assert_eq!((odd.hold_ms, odd.buzz), (100, Gestures::STRONGEST));
    assert_eq!(Gestures { hold_ms: 174, ..odd }.fitted().hold_ms, 150);
}

#[test]
fn deleting_repeats_faster_and_then_by_words() {
    let mut phone = Phone::open(PLAIN, 0, &"가나다라 ".repeat(60));
    phone.down(0, Code::Delete);
    assert_eq!(phone.text.len(), 299);
    phone.wait(REPEAT_AFTER - 1);
    assert_eq!(phone.text.len(), 299);
    phone.wait(1);
    assert_eq!(phone.text.len(), 298);
    let mut waits = Vec::new();
    while phone.text.len() > 280 {
        let at = phone.keys.wake().unwrap();
        waits.push(at - phone.now);
        phone.wait(at - phone.now);
    }
    assert!(waits.is_sorted_by(|a, b| a >= b) && waits[0] > *waits.last().unwrap());
    phone.wait(REPEAT_WORD);
    assert_eq!(phone.text.len(), 275);
    // 키보드가 기억하는 글보다 많이 지워도 이어진다.
    phone.wait(80 * REPEAT_WORD);
    assert_eq!(phone.text(), "");
    phone.up(0, Code::Delete);
    assert_eq!(phone.keys.wake(), None);
}

#[test]
fn an_emoji_is_deleted_whole() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.run(|keys| keys.emoji("👨‍👩‍👧‍👦"));
    phone.run(|keys| keys.emoji("❤️"));
    phone.run(|keys| keys.emoji("👨‍👩‍👧‍👦"));
    assert_eq!(phone.keys.recent(), ["👨‍👩‍👧‍👦", "❤️"]);
    phone.type_keys("<<");
    assert_eq!(phone.text(), "👨‍👩‍👧‍👦");
}

#[test]
fn sliding_on_the_space_bar_moves_the_cursor() {
    let mut phone = Phone::open(PLAIN, 0, "abcdef");
    phone.keys.set_gestures(Gestures { switch: Switch::Key, ..Gestures::default() });
    phone.type_keys("ㅎㅏ");
    let ((x, y), now) = (phone.point(Code::Space), phone.now);
    phone.run(|keys| keys.down(0, x, y, now));
    phone.run(|keys| keys.drag(0, x - (STEER + 1.0) / 360.0, y, now));
    assert!(phone.keys.steering());
    phone.run(|keys| keys.drag(0, x - (STEER + 1.5 + STEP * 3.0) / 360.0, y, now));
    assert_eq!((phone.cursor, phone.composing), ((4, 4), None));
    phone.run(|keys| keys.drag(0, x - (STEER + 1.5 + STEP * 2.0) / 360.0, y, now));
    phone.run(|keys| keys.up(0, x - (STEER + 1.5 + STEP * 2.0) / 360.0, y, now));
    phone.type_keys("ㅋ");
    assert_eq!(phone.text(), if phone.cursor.0 == 5 { "abcdㅋef하" } else { "abcdeㅋf하" });
}

#[test]
fn two_spaces_make_a_full_stop() {
    let double = |phone: &mut Phone| {
        phone.press(Code::Space);
        phone.now -= 800;
        phone.press(Code::Space);
    };
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.type_keys("ㄴㅔ");
    double(&mut phone);
    assert_eq!(phone.text(), "네. ");
    // 바로 지우면 띄어쓰기 두 번으로 되돌아간다.
    phone.type_keys("<");
    assert_eq!(phone.text(), "네  ");
    phone.type_keys("ㄴㅔ  ");
    assert_eq!(phone.text(), "네  네  ");
    let mut phone = Phone::open(PLAIN, 0, "?");
    double(&mut phone);
    assert_eq!(phone.text(), "?  ");
    for (input_type, ime_options) in [(PASSWORD, 0), (PLAIN, 3)] {
        let mut phone = Phone::open(input_type, ime_options, "ab");
        double(&mut phone);
        assert_eq!(phone.text(), "ab  ");
    }
}

#[test]
fn sentences_begin_with_a_capital_in_english() {
    let mut phone = Phone::open(SENTENCES, 0, "");
    assert_eq!(phone.keys.shift(), Shift::Off);
    phone.latin();
    assert_eq!(phone.keys.shift(), Shift::Auto);
    phone.type_keys("hi. ok\nyes");
    assert_eq!(phone.text(), "Hi. Ok\nYes");
    // 저절로 켜진 shift는 한 번 눌러 끈다.
    phone.type_keys(". ^no");
    assert_eq!(phone.text(), "Hi. Ok\nYes. no");
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.latin().type_keys("hi");
    assert_eq!(phone.text(), "hi");
}

#[test]
fn capitals_and_full_stops_are_typed_by_hand_unless_chosen() {
    // CAP_CHARACTERS, CAP_WORDS, CAP_SENTENCES를 바라는 칸.
    for input_type in [0x1001, 0x2001, SENTENCES] {
        let mut phone = Phone::open(input_type, 0, "");
        phone.keys.set_helps(false, false);
        phone.latin();
        assert_eq!(phone.keys.shift(), Shift::Off);
        phone.type_keys("hi. ok\nyes  no");
        assert_eq!(phone.text(), "hi. ok\nyes  no", "{input_type:#x}");
        // shift를 눌러 쓰는 것과 고정하는 것은 그대로다.
        phone.type_keys(" ^no");
        assert!(phone.text().ends_with(" No"), "{}", phone.text());
        phone.press(Code::Shift);
        phone.now -= 900;
        phone.press(Code::Shift);
        assert_eq!(phone.keys.shift(), Shift::Locked);
        phone.type_keys("ab");
        assert!(phone.text().ends_with("NoAB"), "{}", phone.text());
    }
    // 하나씩 따로 켠다. 켜면 열려 있는 입력란에도 바로 듣는다.
    let mut phone = Phone::open(SENTENCES, 0, "");
    phone.keys.set_helps(false, true);
    phone.latin();
    assert_eq!(phone.keys.shift(), Shift::Off);
    phone.type_keys("ok");
    phone.press(Code::Space);
    phone.now -= 800;
    phone.press(Code::Space);
    assert_eq!((phone.text().as_str(), phone.keys.shift()), ("ok. ", Shift::Off));
    phone.keys.set_helps(true, false);
    assert_eq!(phone.keys.shift(), Shift::Auto);
    phone.type_keys("ok");
    phone.press(Code::Space);
    phone.now -= 800;
    phone.press(Code::Space);
    assert_eq!(phone.text(), "ok. Ok  ");
}

#[test]
fn each_field_opens_its_board() {
    let layer = |input_type| Phone::open(input_type, 0, "").keys.board().layer;
    assert_eq!(layer(PLAIN), Layer::Letters(Language::Hangul));
    for input_type in [0x11, 0x21, PASSWORD] {
        assert_eq!(layer(input_type), Layer::Letters(Language::Latin));
    }
    for input_type in [0x2, 0x3, 0x4, 0x12] {
        assert_eq!(layer(input_type), Layer::Pad);
    }
    let mut phone = Phone::open(PASSWORD, 0, "");
    assert_eq!(phone.keys.board().rows, 5);
    phone.type_keys("^a7");
    assert_eq!(phone.text(), "A7");
    // 비밀번호를 적으려고 연 영문 자판은 다음 입력란에 이어지지 않는다.
    let phone = Phone::with(phone.keys, PLAIN, 0, "");
    assert_eq!(phone.keys.language(), Language::Hangul);
    let mut phone = Phone::open(0x3, 0, "");
    phone.type_keys("010");
    phone.press(Code::Letters);
    phone.press(Code::Layer(Layer::Pad));
    phone.type_keys("#");
    assert_eq!(phone.text(), "010#");
}

#[test]
fn the_language_is_kept_for_the_next_field() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.latin();
    let memory = phone.keys.memory.take_changed().unwrap();
    assert!(phone.keys.memory.take_changed().is_none());
    let phone = Phone::with(Keys::new(memory), PLAIN, 0, "");
    assert_eq!(phone.keys.language(), Language::Latin);
}

#[test]
fn the_voice_key_listens_while_held() {
    // 쿼티에서는 마이크가 판의 밖에 있다.
    let mut keys = Keys::new(Memory::default());
    keys.set_cheonjiin(true);
    let mut phone = Phone::with(keys, PLAIN, 0, "");
    draw(&mut phone, "ㄱㅣㆍ");
    phone.press(Code::Voice);
    assert_eq!((phone.composing, phone.others.as_slice()), (None, &[Action::Voice][..]));
    phone.down(0, Code::Voice);
    phone.wait(TALK);
    phone.up(0, Code::Voice);
    assert_eq!(phone.others, [Action::Voice, Action::Voice, Action::VoiceEnd]);
    phone.down(0, Code::Language);
    phone.wait(SURE);
    phone.up(0, Code::Language);
    assert_eq!(phone.others.last(), Some(&Action::Keyboards));
    assert_eq!(phone.keys.language(), Language::Hangul);
}

/// 저마다 다른 때에 세 번 말했다. 앱의 목록에 없는 로마자 낱말도 글자로 남는다.
fn say(memory: &Shared, text: &str) {
    let permit = Permit::said_in_app();
    (1..=3).for_each(|id| memory.hear(&permit, crate::record::Source::App, id, text));
}

#[test]
fn words_are_learned_and_suggested() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.type_keys("ㅎㅗㅣㅇㅡㅣ ");
    phone.keys.leave();
    phone.type_keys("ㅎㅗㅣㅇㅡㅣ ㅎㅗ");
    assert_eq!(phone.suggestions()[0], "회의");
}

#[test]
fn a_suggestion_completes_the_word() {
    let mut phone = Phone::open(PLAIN, 0, "");
    say(&phone.keys.memory, "받아쓰기 받아쓰기 hello world");
    phone.type_keys("ㅂㅏㄷ");
    assert_eq!(phone.suggestions()[0], "받아쓰기");
    phone.run(|keys| keys.pick(0));
    // 저절로 띄운 칸을 지우고 조사를 이어 적는다.
    assert_eq!(phone.text(), "받아쓰기 ");
    phone.type_keys("<ㄹㅡㄹ ");
    assert_eq!((phone.text().as_str(), phone.composing), ("받아쓰기를 ", None));
    phone.type_keys("ㅂㅏㄷㅇㅏㅆ");
    phone.run(|keys| keys.pick(0));
    assert_eq!(phone.text(), "받아쓰기를 받아쓰기 ");
    // 문장 부호를 적으면 붙인다.
    phone.type_keys(" ").latin().type_keys("^he");
    assert_eq!(phone.suggestions()[0], "Hello");
    phone.run(|keys| keys.pick(0));
    assert_eq!(phone.text(), "받아쓰기를 받아쓰기 Hello ");
    phone.type_keys(" .");
    assert_eq!(phone.text(), "받아쓰기를 받아쓰기 Hello .");
    phone.type_keys("<< hel");
    phone.run(|keys| keys.pick(0));
    phone.type_keys(".");
    assert!(phone.text().ends_with("hello."), "{}", phone.text());
}

/// 제안의 종류와 글. 적던 낱말을 바꿀 것은 `=`, 다음 낱말은 `>`, 이모지는 그대로다.
fn offered(phone: &Phone) -> Vec<String> {
    let sign = |what| match what {
        What::Whole => "=",
        What::Next => ">",
        What::Emoji => "",
    };
    phone.keys.suggestions().iter().map(|one| format!("{}{}", sign(one.what), &*one.text)).collect()
}

/// 글이 `text`인 제안을 고른다.
fn pick(phone: &mut Phone, text: &str) {
    let at = phone.suggestions().iter().position(|one| *one == text);
    let at = at.unwrap_or_else(|| panic!("{text}: {:?}", offered(phone)));
    phone.run(|keys| keys.pick(at));
}

/// "생일 축하해"를 배운 키보드.
fn birthday(input_type: i32, ime_options: i32) -> Phone {
    let phone = Phone::open(PLAIN, 0, "");
    say(&phone.keys.memory, "생일 축하해");
    say(&phone.keys.memory, "생일상 차렸어");
    Phone::with(phone.keys, input_type, ime_options, "")
}

#[test]
fn a_word_its_follower_and_an_emoji_are_offered_together() {
    let mut phone = birthday(PLAIN, 0);
    phone.type_keys("ㅅㅐㅇㅇ");
    assert!(offered(&phone).iter().all(|one| one.starts_with('=')), "{:?}", offered(&phone));
    phone.type_keys("ㅣㄹ");
    assert_eq!(offered(&phone), ["=생일상", ">축하해", "🎂"]);
    // 띄어 쓰면 다음에 쓸 것만 있다.
    phone.type_keys(" ");
    assert_eq!(offered(&phone), [">축하해", "🎂"]);
    phone.type_keys("ㅊ");
    assert!(offered(&phone).iter().all(|one| one.starts_with('=')), "{:?}", offered(&phone));
}

#[test]
fn a_picked_word_is_not_completed_until_the_next_word() {
    let mut phone = birthday(PLAIN, 0);
    phone.type_keys("ㅅㅐㅇㅇㅣ");
    pick(&mut phone, "생일");
    assert_eq!((phone.text().as_str(), offered(&phone)), ("생일 ", vec![">축하해".to_owned(), "🎂".to_owned()]));
    // 저절로 띄운 칸을 지워도 같은 낱말이다.
    phone.type_keys("<");
    assert_eq!((phone.text().as_str(), offered(&phone)), ("생일", vec![">축하해".to_owned(), "🎂".to_owned()]));
    phone.type_keys(" ㅅㅐㅇㅇㅣㄹ");
    assert_eq!(offered(&phone)[0], "=생일상");
    // 고른 낱말을 지우고 다시 적으면 이어 적을 것을 제안한다.
    phone.type_keys("<<<<<");
    assert_eq!(phone.text(), "생일");
    phone.type_keys("<<ㅅㅐㅇㅇㅣㄹ");
    assert_eq!((phone.text().as_str(), &*offered(&phone)[0]), ("생일", "=생일상"));
}

#[test]
fn the_space_put_by_a_suggestion_is_taken_back() {
    for (what, then, text) in [
        ("생일", ".", "생일."),
        ("생일", " ", "생일 "),
        ("생일", " .", "생일 ."),
        ("생일", "<ㅇㅔ ", "생일에 "),
        ("생일", "ㅇㅔ ", "생일 에 "),
        ("생일", "\n", "생일 \n"),
        ("🎂", ".", "생이🎂."),
        ("🎂", "<", "생이🎂"),
        ("🎂", " ㅇㅏ ", "생이🎂 아 "),
    ] {
        let mut phone = birthday(PLAIN, 0);
        phone.type_keys("ㅅㅐㅇㅇㅣ");
        if what == "🎂" {
            phone.type_keys("ㄹ");
            pick(&mut phone, what);
            assert_eq!(phone.text(), "생일🎂 ");
        } else {
            pick(&mut phone, what);
        }
        for key in then.chars() {
            if key == '.' {
                mark(&mut phone, '.');
            } else {
                phone.type_keys(&key.to_string());
            }
        }
        assert_eq!(phone.text(), text.replace("생이", "생일"), "{what} {then:?}");
    }
}

#[test]
fn the_follower_is_put_after_the_word_being_typed() {
    let mut phone = birthday(PLAIN, 0);
    phone.type_keys("ㅅㅐㅇㅇㅣㄹ");
    pick(&mut phone, "축하해");
    assert_eq!((phone.text().as_str(), phone.composing), ("생일 축하해 ", None));
    // 저절로 띄운 칸을 없애고 이모지를 붙인 뒤 다시 띄운다.
    pick(&mut phone, "🎉");
    assert_eq!(phone.text(), "생일 축하해🎉 ");
    assert_eq!(phone.keys.recent(), ["🎉"]);
    // 이모지로 문장이 끝났다. 문장의 처음에 쓰던 낱말을 낸다.
    assert_eq!(offered(&phone), [">생일", ">생일상"]);
    // 손으로 띄운 칸은 그대로 둔다.
    phone.type_keys("ㅅㅐㅇㅇㅣㄹ ");
    pick(&mut phone, "🎂");
    assert_eq!(phone.text(), "생일 축하해🎉 생일 🎂 ");
}

#[test]
fn the_paste_button_comes_before_the_words_that_follow() {
    let phone = birthday(PLAIN, 0);
    let mut phone = Phone::with(phone.keys, PLAIN, 0, "엄마 생일 ");
    assert!(offered(&phone).is_empty(), "{:?}", offered(&phone));
    phone.type_keys("<");
    // 적던 낱말이 있으면 그것을 바꿀 것만 낸다.
    assert!(
        !offered(&phone).is_empty() && offered(&phone).iter().all(|one| one.starts_with('=')),
        "{:?}",
        offered(&phone)
    );
    phone.type_keys(" ");
    assert_eq!(offered(&phone), [">축하해", "🎂"]);
    // 쓰는 도중에 새로 복사했다.
    phone.keys.set_clip(Some(1));
    assert!(offered(&phone).is_empty());
    phone.type_keys("ㅊㅜㄱㅎㅏㅎㅐ ");
    assert!(offered(&phone).contains(&"🎉".to_owned()));
    phone.keys.set_clip(Some(1));
    phone.keys.set_clip(None);
    assert!(offered(&phone).contains(&"🎉".to_owned()));
}

/// 사전에는 칸이 든 말도 있다.
#[test]
fn an_entry_of_two_words_is_picked_like_any_other() {
    for (then, text) in [
        ("ㅈㅜㅓ ", "생일 선물 줘 "),
        ("<ㅇㅡㄹ ", "생일 선물을 "),
        (".", "생일 선물."),
        ("\n", "생일 선물 \n"),
        ("<<", "생일 선"),
        ("🎁", "생일 선물🎁 "),
        ("", "생일 선물 "),
    ] {
        let mut keys = Keys::new(Shared::default());
        keys.set_dictionary(&[Entry { word: "생일 선물".to_owned(), heard: Vec::new() }]);
        let mut phone = Phone::with(keys, PLAIN, 0, "");
        phone.type_keys("ㅅㅐㅇㅇㅣㄹ");
        pick(&mut phone, "생일 선물");
        assert_eq!(phone.text(), "생일 선물 ");
        match then {
            "." => mark(&mut phone, '.'),
            "🎁" => pick(&mut phone, then),
            _ => drop(phone.type_keys(then)),
        }
        // 키보드를 닫거나 앱의 버튼으로 보낸 것.
        phone.run(Keys::finish);
        phone.keys.leave();
        assert_eq!(phone.text(), text, "{then:?}");
    }
}

#[test]
fn a_word_used_as_a_password_does_not_follow() {
    let mut phone = Phone::open(PLAIN, 0, "");
    // 다른 말의 뒤에서는 나오는 차례다.
    say(&phone.keys.memory, "음 튤립 샀어");
    let habits = phone.keys.memory.habits.clone();
    habits.lend(habits.take_back(), Lent::of(&["음 튤립 샀어"]));
    phone.type_keys("ㅇㅡㅁ ");
    assert_eq!(offered(&phone), [">튤립"]);
    phone.type_keys("ㅂㅣㅂㅓㄴㅇㅡㄴ ㅇㅡㅁ ");
    assert!(offered(&phone).is_empty(), "{:?}", offered(&phone));
    // 손으로 거듭 적어도 차례를 배우지 않는다.
    for _ in 0..4 {
        phone.type_keys("ㅂㅣㅂㅓㄴㅇㅡㄴ ㅈㅓㄱㅣ ㅈㅓㄱㅣ ");
        phone.keys.leave();
    }
    let mut next = Vec::new();
    habits.next_words(&Own::default(), "비번은", 0.0, &mut next);
    habits.next_words(&Own::default(), "저기", 0.0, &mut next);
    assert!(next.is_empty(), "{next:?}");
}

#[test]
fn nothing_said_is_shown_or_learned_while_the_phone_is_locked() {
    let mut phone = birthday(PLAIN, 0);
    let habits = phone.keys.memory.habits.clone();
    habits.lend(habits.take_back(), Lent::of(&["생일 케이크 샀어"]));
    phone.keys.set_dictionary(&[Entry { word: "생일떡".to_owned(), heard: Vec::new() }]);
    let open = |phone: Phone, locked: bool| {
        let mut keys = phone.keys;
        let cursor = Cursor { start: 0, end: 0, composed: -1 };
        keys.open(Editor { locked, learns: !locked, ..Editor::from_editor(PLAIN, 0) }, "", cursor);
        let mut phone = Phone { keys, text: vec![], cursor: (0, 0), composing: None, ..Phone::open(PLAIN, 0, "") };
        phone.type_keys("ㅅㅐㅇㅇㅣㄹ");
        phone
    };
    habits.take_changed();
    let mut phone = open(phone, true);
    let shown = offered(&phone);
    assert!(shown.contains(&"🎂".to_owned()), "{shown:?}");
    for word in ["생일떡", "생일상", "축하해", "케이크"] {
        assert!(!shown.iter().any(|one| one.ends_with(word)), "{word}: {shown:?}");
    }
    pick(&mut phone, "🎂");
    phone.type_keys("ㅈㅏㄹㅎㅐ ㅈㅏㄹㅎㅐ ");
    phone.keys.leave();
    assert!(habits.take_changed().is_none() && phone.keys.recent().is_empty());
    // 잠금을 풀고 다시 열었다.
    let shown = offered(&open(phone, false));
    assert!(
        shown[0] == "=생일떡" && shown.contains(&">케이크".to_owned()) || shown.contains(&">축하해".to_owned()),
        "{shown:?}"
    );
}

/// `before`와 `after`의 사이에 커서를 둔 키보드.
fn between(before: &str, after: &str) -> Phone {
    let phone = birthday(PLAIN, 0);
    let mut phone = Phone::with(phone.keys, PLAIN, 0, &format!("{before}{after}"));
    let at = before.encode_utf16().count();
    phone.touch(at, at);
    phone
}

#[test]
fn a_pick_in_the_middle_fits_what_is_behind() {
    for (after, text, next) in [
        ("", "엄마 생일 ", "엄마 생일 축하해 "),
        ("\n뒤", "엄마 생일 \n뒤", "엄마 생일 축하해 \n뒤"),
        // 뒤에 있던 칸을 그대로 쓴다.
        (" 뒤", "엄마 생일 뒤", "엄마 생일 축하해 뒤"),
        // 낱말의 가운데이거나 부호의 앞이다.
        ("에 뒤", "엄마 생일에 뒤", ""),
        (".", "엄마 생일.", ""),
    ] {
        let mut phone = between("엄마 ", after);
        phone.type_keys("ㅅㅐㅇㅇㅣ");
        pick(&mut phone, "생일");
        assert_eq!(phone.text(), text, "{after:?}");
        // 띄우지 않았어도 고른 낱말에 이어 적을 것은 내지 않는다.
        if next.is_empty() {
            assert!(offered(&phone).is_empty(), "{after:?} {:?}", offered(&phone));
        } else {
            assert_eq!(offered(&phone), [">축하해", "🎂"], "{after:?}");
            pick(&mut phone, "축하해");
            assert_eq!(phone.text(), next, "{after:?}");
        }
    }
    // 뒤에 칸이 있는 곳에서 고른 말에 조사나 부호를 바로 이어 적는다.
    let mut phone = between("엄마 생일", " 뒤");
    phone.type_keys("ㅇ<");
    pick(&mut phone, "🎂");
    mark(&mut phone, '.');
    assert_eq!(phone.text(), "엄마 생일🎂. 뒤");
}

#[test]
fn nothing_is_put_into_a_word_when_the_cursor_has_just_moved() {
    for (before, after, next) in
        [("엄마 생일", "에 뒤", false), ("엄마 생일 ", "뒤", false), ("엄마 생일", " 뒤", true)]
    {
        let mut phone = between(before, after);
        phone.type_keys("ㅇ<");
        // 다른 곳에 갔다가 돌아왔다. 아직 아무것도 치지 않았다.
        let at = before.encode_utf16().count();
        phone.touch(0, 0);
        phone.touch(at, at);
        let offered = offered(&phone);
        assert_eq!(offered.contains(&">축하해".to_owned()), next, "{before}|{after} {offered:?}");
        assert_eq!(offered.contains(&"🎂".to_owned()), next, "{before}|{after} {offered:?}");
    }
}

#[test]
fn a_new_line_starts_without_a_space() {
    let mut phone = birthday(PLAIN, 0);
    phone.type_keys("ㄱㅏ");
    mark(&mut phone, '.');
    phone.type_keys("\n");
    pick(&mut phone, "생일");
    assert_eq!(phone.text(), "가.\n생일 ");
}

#[test]
fn the_space_put_by_a_suggestion_is_not_sent() {
    // 보내는 칸과 줄을 바꾸는 칸.
    for (ime_options, text) in [(4, "생일"), (0, "생일 \n")] {
        let mut phone = birthday(PLAIN, ime_options);
        phone.type_keys("ㅅㅐㅇㅇㅣ");
        pick(&mut phone, "생일");
        phone.press(Code::Enter);
        assert_eq!(phone.text(), text);
        assert_eq!(phone.others.contains(&Action::Submit), ime_options == 4);
    }
    // 손으로 띄운 칸은 보낸다.
    let mut phone = birthday(PLAIN, 4);
    phone.type_keys("ㅅㅐㅇㅇㅣㄹ \n");
    assert_eq!(phone.text(), "생일 ");
}

#[test]
fn a_picked_word_being_corrected_is_completed_again() {
    let mut phone = birthday(PLAIN, 0);
    phone.type_keys("ㅅㅐㅇㅇㅣ");
    pick(&mut phone, "생일");
    phone.type_keys("<<");
    assert!(phone.text() == "생" && offered(&phone)[0].starts_with('='), "{:?}", offered(&phone));
}

#[test]
fn a_picked_word_erased_at_once_is_not_counted() {
    let count = |erases: bool| {
        let mut phone = birthday(PLAIN, 0);
        mark(&mut phone, '(');
        phone.type_keys("ㅅㅐㅇㅇㅣ");
        pick(&mut phone, "생일");
        if erases {
            phone.run(|keys| {
                keys.sheet.out.clear();
                keys.erase(true);
                &keys.sheet.out
            });
            assert_eq!(phone.text(), "(");
        }
        phone.type_keys("ㅇㅏ ");
        phone.keys.memory.habits.touch();
        let file = serde_json::to_value(phone.keys.memory.habits.take_changed().unwrap()).unwrap();
        let words = file["words"].as_array().unwrap();
        words.iter().find(|known| known[0] == "생일").unwrap()[1].as_f64().unwrap().round()
    };
    assert_eq!(count(false), count(true) + 1.0);
}

#[test]
fn a_sentence_is_written_by_picking_only() {
    let phone = Phone::open(PLAIN, 0, "");
    let habits = &phone.keys.memory.habits;
    habits.lend(habits.take_back(), Lent::of(&["오늘 저녁 같이 먹고 영화 한 편 보자. 내일 봐"]));
    let mut phone = Phone::with(phone.keys, PLAIN, 0, "");
    assert!(offered(&phone).is_empty(), "the paste button is there");
    phone.type_keys("ㅇㅗㄴ");
    pick(&mut phone, "오늘");
    for word in ["저녁", "같이", "먹고", "영화", "한", "편", "보자"] {
        assert_eq!(offered(&phone)[0], format!(">{word}"), "{}", phone.text());
        phone.run(|keys| keys.pick(0));
    }
    assert_eq!(phone.text(), "오늘 저녁 같이 먹고 영화 한 편 보자 ");
    mark(&mut phone, '.');
    assert_eq!(phone.text(), "오늘 저녁 같이 먹고 영화 한 편 보자.");
    // 마침표의 바로 뒤에서 골라도 새 문장은 띄어 쓴다.
    pick(&mut phone, "내일");
    assert_eq!((phone.text().as_str(), &*offered(&phone)[0]), ("오늘 저녁 같이 먹고 영화 한 편 보자. 내일 ", ">봐"));
}

#[test]
fn picked_words_are_counted_once() {
    let seen = |keys: &str, picks: &[&str]| {
        let mut phone = birthday(PLAIN, 0);
        phone.keys.leave();
        phone.type_keys(keys);
        picks.iter().for_each(|text| pick(&mut phone, text));
        phone.type_keys(" ㅇㅏ ");
        phone.keys.memory.habits.touch();
        let file = serde_json::to_value(phone.keys.memory.habits.take_changed().unwrap()).unwrap();
        let words = file["words"].as_array().unwrap();
        let count = |word| words.iter().find(|known| known[0] == word).unwrap()[1].as_f64().unwrap().round();
        (count("생일"), count("축하해"))
    };
    let (word, next) = seen("ㅇㅏ", &[]);
    assert_eq!(seen("ㅅㅐㅇㅇㅣ", &["생일"]), (word + 1.0, next));
    assert_eq!(seen("ㅅㅐㅇㅇㅣㄹ", &["축하해"]), (word + 1.0, next + 1.0));
    assert_eq!(seen("ㅅㅐㅇㅇㅣ", &["생일", "축하해", "🎉"]), (word + 1.0, next + 1.0));
}

#[test]
fn emoji_are_offered_only_where_sentences_are_written() {
    // 찾기, 이동, 추천하지 말라는 칸.
    for (input_type, ime_options) in [(PLAIN, 3), (PLAIN, 2), (0x8_0001, 0), (PASSWORD, 0), (0x21, 0)] {
        let mut phone = birthday(input_type, ime_options);
        if phone.keys.language() == Language::Hangul {
            phone.type_keys("ㅅㅐㅇㅇㅣㄹ");
        } else {
            phone.type_keys("birthday");
        }
        let emoji = phone.keys.suggestions().iter().any(|one| one.what == What::Emoji);
        assert!(!emoji, "{input_type:#x} {ime_options:#x}");
    }
}

#[test]
fn a_key_still_held_is_typed_before_the_suggestion() {
    let mut phone = Phone::open(PLAIN, 0, "");
    say(&phone.keys.memory, "받아쓰기");
    phone.type_keys("ㅂ");
    phone.down(0, Code::Char('ㅏ'));
    phone.run(|keys| keys.pick(0));
    phone.up(0, Code::Char('ㅏ'));
    assert_eq!((phone.text().as_str(), phone.composing), ("받아쓰기 ", None));
    phone.down(0, Code::Char('ㅋ'));
    phone.run(|keys| keys.emoji("👍"));
    phone.up(0, Code::Char('ㅋ'));
    assert_eq!(phone.text(), "받아쓰기 ㅋ👍");
}

#[test]
fn typed_words_are_learned_except_in_secret() {
    let twice = |input_type, ime_options| {
        let mut phone = Phone::open(input_type, ime_options, "");
        if phone.keys.language() == Language::Hangul {
            phone.latin();
        }
        // 앱에 든 목록에 없는 낱말이라 세 번 적어야 한다.
        for _ in 0..3 {
            phone.type_keys("zorkle ");
            phone.keys.leave();
        }
        let mut phone = Phone::with(phone.keys, PLAIN, 0, "");
        if phone.keys.language() == Language::Hangul {
            phone.latin();
        }
        phone.type_keys("zork");
        phone.suggestions().join(",")
    };
    assert_eq!(twice(PLAIN, 0), "zorkle");
    for (input_type, ime_options) in [(PASSWORD, 0), (0x91, 0), (PLAIN, 0x0100_0000), (0x8_0001, 0), (0x21, 0)] {
        assert_eq!(twice(input_type, ime_options), "", "{input_type:#x} {ime_options:#x}");
    }
    let mut phone = Phone::open(PASSWORD, 0, "");
    phone.type_keys("abcabc abc ");
    phone.run(|keys| keys.emoji("👍"));
    assert_eq!(phone.keys.memory.take_changed().unwrap_or_default(), Memory::default());
    assert!(phone.keys.memory.habits.is_empty());
}

#[test]
fn a_field_that_must_not_be_recorded_works_the_same_but_teaches_nothing() {
    const UNRECORDED: i32 = 0x0100_0000;
    let phone = Phone::open(PLAIN, 0, "");
    say(&phone.keys.memory, "회의록 회의록 hello hello");
    let mut phone = Phone::with(phone.keys, PLAIN, UNRECORDED, "");
    phone.keys.memory.take_changed();
    phone.keys.memory.habits.take_changed();
    phone.type_keys("ㅎㅗㅣ");
    assert_eq!(phone.suggestions()[0], "회의록");
    phone.run(|keys| keys.pick(0));
    // 0.6초 안에 두 번 누른다.
    phone.press(Code::Space);
    phone.now -= 700;
    phone.press(Code::Space);
    assert_eq!(phone.text(), "회의록. ");
    phone.type_keys("ㅂㅣㅁㅣㄹ ㅂㅣㅁㅣㄹ ");
    phone.run(|keys| keys.emoji("👍"));
    phone.keys.leave();
    assert!(phone.keys.memory.take_changed().is_none() && phone.keys.memory.habits.take_changed().is_none());
}

#[test]
fn nothing_is_learned_from_text_while_paused() {
    let memory = Shared::default();
    memory.pause(true);
    let mut phone = Phone::with(Keys::new(memory.clone()), PLAIN, 0, "");
    phone.type_keys("ㅎㅗㅣㅇㅡㅣ ㅎㅗㅣㅇㅡㅣ ");
    say(&memory, "받아쓴 글");
    let mut kept = memory.take_changed().unwrap();
    kept.aim.forget_text();
    assert_eq!((memory.has_words(), &kept), (false, memory.lock().memory()));
    memory.pause(false);
    phone.type_keys("ㅎㅗㅣㅇㅡㅣ ");
    assert!(memory.has_words());
}

#[test]
fn words_forgotten_by_the_app_are_no_longer_suggested() {
    let memory = Shared::default();
    say(&memory, "방귤 밭귤");
    let mut phone = Phone::with(Keys::new(memory.clone()), PLAIN, 0, "");
    phone.run(|keys| keys.emoji("👍"));
    phone.type_keys("ㅂ");
    let learned = |phone: &Phone| phone.suggestions().iter().filter(|word| word.ends_with('귤')).count();
    assert_eq!(learned(&phone), 2);
    memory.forget_words(0);
    phone.type_keys("ㅏ");
    assert!(learned(&phone) == 0 && !memory.has_words());
    assert_eq!(phone.keys.recent(), ["👍"]);
}

/// 배운 것을 저장하는 모양.
fn saved(phone: &Phone) -> String {
    phone.keys.memory.habits.touch();
    let habits = serde_json::to_string(&phone.keys.memory.habits.take_changed()).unwrap();
    serde_json::to_string(phone.keys.memory.lock().memory()).unwrap() + &habits
}

#[test]
fn a_password_typed_once_in_a_plain_field_is_never_saved() {
    let entry = |word: &str| Entry { word: word.to_owned(), heard: Vec::new() };
    let open = || {
        let memory = Shared::default();
        say(&memory, "the horse the horse");
        let mut keys = Keys::new(memory);
        keys.set_dictionary(&[entry("horses")]);
        keys.set_number_row(true);
        let mut phone = Phone::with(keys, PLAIN, 0, "");
        phone.latin();
        phone
    };
    // 배운 낱말이나 사전의 단어와 대소문자만 다르거나, 숫자나 기호가 섞이거나, 그 낱말로 시작한다.
    for password in ["^ho^rse", "^ho^rses", "horse1a", "horse.^horse", "horse^battery", "1234^horse"] {
        let mut phone = open();
        let before = saved(&phone);
        phone.type_keys(&format!("the {password} "));
        let typed = phone.text();
        for piece in typed.trim_start_matches("the").split(['.', ' ']).filter(|piece| !piece.is_empty()) {
            assert!(before.contains(piece) || !saved(&phone).contains(piece), "{typed} {}", saved(&phone));
        }
    }
    // 앞부분을 적고 제안을 골라도 적은 표기는 남지 않는다.
    let mut phone = open();
    phone.type_keys("the ^ho^r");
    assert!(!phone.suggestions().is_empty());
    phone.run(|keys| keys.pick(0));
    let text = phone.text();
    assert!(!saved(&phone).contains("HoR") && !saved(&phone).contains("Horse"), "{text} {}", saved(&phone));
}

#[test]
fn a_word_is_counted_once_until_the_field_is_left() {
    let learned = |input_type, visits: &[&str]| {
        let mut phone = Phone::open(input_type, 0, "");
        phone.latin();
        for text in visits {
            phone.type_keys(text);
            phone.keys.leave();
        }
        saved(&phone).contains("battery")
    };
    // 기호로 나뉜 비밀번호, 잘못 적어 지우고 다시 적은 비밀번호, 틀려서 다시 적은 비밀번호.
    let back = "<".repeat(8);
    let again = [format!("battery {back}battery "), format!("battery.{back}battery\n")];
    for text in ["battery.battery ", "^battery.battery ", &again[0], &again[1], "battery\nbattery\n"] {
        assert!(!learned(PLAIN, &[text]), "{text}");
    }
    // 문장의 첫 글자여서 저절로 대문자가 된 것도 같은 낱말이다.
    assert!(!learned(SENTENCES, &["battery.battery "]));
    assert!(learned(PLAIN, &["battery ", "battery "]));
    // 기호로 나뉜 조각은 비밀번호나 주소일 수 있어 세지 않는다.
    assert!(!learned(PLAIN, &["battery.battery ", "horse battery "]));
}

#[test]
fn a_word_typed_from_its_middle_is_not_learned() {
    let mut phone = Phone::open(PLAIN, 0, "abc");
    phone.latin().type_keys("def abcdef");
    assert!(phone.suggestions().is_empty());
    phone.type_keys(" abc");
    assert!(phone.suggestions().is_empty(), "{:?}", phone.suggestions());
    // 앞에 있던 낱말까지 지우고 이어 적은 것도 배우지 않는다.
    let mut phone = Phone::open(PLAIN, 0, "abc ");
    phone.latin().type_keys("x<<def abc");
    assert!(!phone.keys.memory.has_words());
}

#[test]
fn a_capital_at_the_start_of_a_sentence_is_not_learned() {
    let mut phone = Phone::open(SENTENCES, 0, "");
    phone.latin().type_keys("hello. ");
    phone.keys.leave();
    phone.type_keys("hello. a he");
    assert_eq!(phone.suggestions()[0], "hello");
}

#[test]
fn a_field_without_text_gets_whole_syllables() {
    let mut phone = Phone::open(0, 0, "");
    phone.type_keys("ㄱㅏㄴ");
    phone.touch(0, 0);
    phone.type_keys("ㅏㄷ<");
    assert_eq!((phone.text().as_str(), phone.composing), ("가", None));
    phone.type_keys(" ㄷ\n");
    assert_eq!((phone.text().as_str(), phone.composing), ("가나 ㄷ\n", None));
    phone.type_keys("<<");
    assert_eq!(phone.text(), "가나 ");
}

#[test]
fn a_text_put_in_place_of_the_speech_is_not_learned() {
    let mut phone = Phone::open(PLAIN, 0, "");
    dictate(&mut phone, "집 주소");
    let at = phone.cursor.0;
    phone.replace(at - 4, at, "가나동 다라마바");
    phone.keys.rewritten("집 주소", "가나동 다라마바");
    phone.notify();
    phone.deliver();
    // 끝 낱말에 이어 적거나, 띄고 다른 낱말을 적는다.
    phone.type_keys("ㅅㅏ ㅎㅏㄴㅡㄹ ");
    // 낱말은 두 번 적어야 글자로 남고, 한 입력란에서는 한 번만 센다.
    phone.keys.leave();
    phone.type_keys("ㅎㅏㄴㅡㄹ ");
    assert_eq!(phone.text(), "가나동 다라마바사 하늘 하늘 ");
    let kept = saved(&phone);
    assert!(kept.contains("하늘"), "a typed word is learned");
    assert!(!["가나동", "다라마"].iter().any(|word| kept.contains(word)), "a part of the text is learned");
}

#[test]
fn pasted_text_is_not_learned() {
    let mut phone = Phone::open(PLAIN, 0, "");
    for _ in 0..3 {
        phone.type_keys("ㄱㅏ");
        phone.run(|keys| keys.paste());
        assert_eq!(phone.others.pop(), Some(Action::Paste));
        assert!(phone.composing.is_none() && !phone.keys.in_word());
        // 앱이 붙여넣고 시스템이 커서를 알려 준다.
        let at = phone.cursor.0;
        phone.replace(at, at, " hunter2word");
        phone.notify();
        phone.deliver();
        phone.type_keys(" ");
        phone.keys.leave();
    }
    phone.latin().type_keys("hunt");
    assert!(phone.suggestions().iter().all(|word| !word.contains('2')), "{:?}", phone.suggestions());
    assert!(!phone.keys.memory.has_words());
}

#[test]
fn a_comma_takes_one_press() {
    for layer in [Layer::Letters(Language::Hangul), Layer::Letters(Language::Latin), Layer::Symbols, Layer::More] {
        let mut phone = Phone::open(PLAIN, 0, "네");
        phone.keys.show(layer);
        phone.press(Code::Char(','));
        assert_eq!(phone.text(), "네,", "{layer:?}");
    }
    // 이메일과 주소를 적는 칸에서는 같은 자리에 더 자주 쓰는 글자가 있다.
    for (kind, c) in [(Kind::Email, '@'), (Kind::Url, '/'), (Kind::Text, ',')] {
        let board = Board::new(Layer::Letters(Language::Latin), kind, false);
        let (key, space) = (board.find(Code::Char(c)).unwrap().rect, board.find(Code::Space).unwrap().rect);
        assert!((key.x + key.w - space.x).abs() < 1e-6 && (space.w - 0.45).abs() < 1e-6, "{kind:?}");
    }
}

#[test]
fn the_voice_board_edits_by_hand() {
    let mut phone = Phone::open(PLAIN, 0, "네");
    phone.keys.show(Layer::Voice);
    phone.press(Code::Delete);
    assert_eq!(phone.text(), "");
    // 나머지는 글자 판에서 친다.
    let codes: Vec<Code> = phone.keys.board().keys().iter().map(|key| key.code).collect();
    assert_eq!(codes, [Code::Delete, Code::Space, Code::Enter]);
    phone.press(Code::Space);
    assert_eq!(phone.text(), " ");
}

#[test]
fn a_canceled_touch_types_nothing() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.down(0, Code::Char('ㅎ'));
    phone.run(|keys| keys.cancel(0));
    phone.up(0, Code::Char('ㅎ'));
    assert_eq!((phone.text().as_str(), phone.keys.wake()), ("", None));
}

/// 커서를 언제 알리든 같은 글이 적히고, 사본은 입력란의 글과 같다.
#[test]
fn random_typing_is_the_same_however_late_the_updates_are() {
    let mut seed = 99u32;
    let mut random = |limit: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % limit
    };
    for _ in 0..150 {
        let mut prompt = Phone::open(SENTENCES, 0, "처음 😀 Text. ");
        let mut late = Phone::open(SENTENCES, 0, "처음 😀 Text. ");
        late.prompt = false;
        for _ in 0..80 {
            let keys = prompt.keys.board().keys();
            let key = keys[random(keys.len())];
            let ((x, y), now) = (key.rect.center(), prompt.now);
            let hold = random(12) == 0;
            for phone in [&mut prompt, &mut late] {
                phone.run(|keys| keys.down(0, x, y, now));
                if hold {
                    phone.wait(500);
                }
                phone.run(|keys| keys.up(0, x, y, now + 500));
                phone.now = now + 700;
            }
            let count = late.updates.len();
            if random(4) == 0 || count > 20 {
                for _ in 0..if count > 20 { count } else { random(count + 1) } {
                    let cursor = late.updates.pop_front().unwrap();
                    late.deliver_one(cursor);
                }
            }
            assert_eq!(prompt.text(), late.text());
            assert_eq!(prompt.composing, late.composing);
            for phone in [&prompt, &late] {
                let sheet = &phone.keys.sheet;
                let known = sheet.before().to_owned() + &sheet.glyph().map(String::from).unwrap_or_default();
                assert!(phone.text().ends_with(&known), "{:?} {known:?}", phone.text());
            }
        }
    }
}

/// 천지인으로 적는다. `>`는 이동 키, `_`는 다음 글자로 넘어갈 만큼 기다리는 것이다.
fn draw(phone: &mut Phone, keys: &str) {
    for key in keys.chars() {
        let code = match key {
            '_' => {
                phone.now += cheonjiin::AGAIN;
                continue;
            }
            '>' => Code::Skip,
            '<' => Code::Delete,
            ' ' => Code::Space,
            key => Code::Stroke(key),
        };
        phone.press(code);
        phone.now -= 900;
    }
    phone.now += 1000;
}

#[test]
fn cheonjiin_types_into_the_field() {
    for prompt in [false, true] {
        for ime_options in [0, SENTENCES] {
            let mut keys = Keys::new(Memory::default());
            keys.set_cheonjiin(true);
            let mut phone = Phone::with(keys, PLAIN, ime_options, "네 ");
            phone.prompt = prompt;
            let text = "각각 꿰뚫는 의외의 왜 안내";
            draw(&mut phone, &cheonjiin::tests::presses(text));
            assert_eq!(phone.text(), format!("네 {text}"));
            phone.deliver();
            // 앞의 글자를 확정하지 않은 동안에도 입력란의 커서와 어긋나지 않는다.
            draw(&mut phone, " ㄱㅣㆍㅂㅅㅅㅅ");
            assert!(phone.text().ends_with("갑ㅆ"), "{}", phone.text());
            draw(&mut phone, "<<<<<<");
            phone.deliver();
            assert_eq!(phone.text(), format!("네 {text}"));
        }
    }
}

#[test]
fn cheonjiin_shares_words_and_layers() {
    let mut keys = Keys::new(Memory::default());
    keys.set_cheonjiin(true);
    let mut phone = Phone::with(keys, PLAIN, 0, "");
    for _ in 0..2 {
        draw(&mut phone, &cheonjiin::tests::presses("각각의 "));
        phone.keys.leave();
    }
    draw(&mut phone, "ㄱㅣㆍㄱ>ㄱㅣㆍㄱ");
    assert!(phone.suggestions().contains(&"각각의"), "{:?}", phone.suggestions());
    // 영문은 QWERTY다.
    phone.latin();
    phone.type_keys("a");
    phone.latin();
    assert!(phone.keys.board().find(Code::Stroke('ㄱ')).is_some());
    // 길게 누르면 숫자다.
    phone.down(0, Code::Stroke('ㄴ'));
    phone.wait(HOLD);
    phone.up(0, Code::Stroke('ㄴ'));
    assert!(phone.text().ends_with("a5"), "{}", phone.text());
    // 조합 중인 글자가 없으면 이동 키는 커서를 옮긴다.
    let end = phone.cursor.0;
    phone.touch(0, 0);
    phone.press(Code::Skip);
    assert_eq!((phone.cursor, end > 1), ((1, 1), true));
    phone.keys.set_cheonjiin(false);
    assert!(phone.keys.board().find(Code::Char('ㄱ')).is_some());
}

/// 띄어쓰기를 `at`(ms)까지 `path`의 자리(dp)를 지나 밀고 뗀다.
fn swipe(phone: &mut Phone, path: &[(f32, f32, u64)]) {
    let ((x, y), start) = (phone.point(Code::Space), phone.now);
    phone.down(0, Code::Space);
    let (width, height) = phone.keys.size;
    let at = |dx: f32, dy: f32| (x + dx / width, y + dy / height);
    for &(dx, dy, after) in path {
        phone.wait(start + after - phone.now);
        let (x, y) = at(dx, dy);
        phone.run(|keys| keys.drag(0, x, y, start + after));
    }
    let &(dx, dy, after) = path.last().unwrap();
    let (x, y) = at(dx, dy);
    phone.run(|keys| keys.up(0, x, y, start + after));
    phone.now = start + after + 1000;
}

fn with_switch(switch: Switch, cheonjiin: bool, text: &str) -> Phone {
    let mut phone = Phone::open(PLAIN, 0, text);
    phone.keys.set_cheonjiin(cheonjiin);
    phone.keys.set_gestures(Gestures { switch, ..Gestures::default() });
    phone
}

#[test]
fn the_language_is_switched_in_the_chosen_way() {
    use Language::{Hangul, Latin};
    for cheonjiin in [false, true] {
        for switch in Switch::ALL {
            let mut phone = with_switch(switch, cheonjiin, "abc");
            assert_eq!(phone.keys.board().find(Code::Language).is_some(), switch.has_key());
            for (dx, language) in [(40.0, Latin), (-40.0, Hangul), (-60.0, Latin), (90.0, Hangul)] {
                phone.touch(1, 1);
                let before = phone.cursor;
                swipe(&mut phone, &[(dx / 2.0, 1.0, 120), (dx, 2.0, 240)]);
                if switch.swipes() {
                    assert_eq!((phone.keys.language(), phone.cursor), (language, before), "{switch:?} {dx}");
                } else {
                    assert_eq!(phone.keys.language(), Hangul);
                    assert_ne!(phone.cursor, before);
                }
                assert_eq!(phone.text(), "abc");
            }
            // 길게 누른 뒤에 움직이면 커서가 움직인다.
            let ((x, y), start) = (phone.point(Code::Space), phone.now);
            phone.down(0, Code::Space);
            phone.wait(SURE);
            phone.run(|keys| keys.drag(0, x - 60.0 / 360.0, y, start + SURE + 100));
            phone.run(|keys| keys.up(0, x - 60.0 / 360.0, y, start + SURE + 120));
            assert_eq!((phone.keys.language(), phone.text().as_str(), phone.cursor), (Hangul, "abc", (0, 0)));
        }
    }
}

#[test]
fn a_thumb_brushing_the_space_bar_types_a_space() {
    for cheonjiin in [false, true] {
        for path in [
            // 빠르게 치며 밀린 것.
            &[(8.0, 2.0, 40), (16.0, 4.0, 80)][..],
            &[(-12.0, 3.0, 50), (-24.0, 6.0, 90)],
            &[(25.0, 0.0, 150)],
            // 비스듬히 스친 것.
            &[(30.0, 18.0, 80), (60.0, 36.0, 140)],
            &[(-25.0, -15.0, 120), (-45.0, -30.0, 220)],
            // 천천히 누르며 조금 밀린 것.
            &[(8.0, 1.0, 100), (18.0, 2.0, 250)],
            // 밀었다가 되돌아온 것.
            &[(50.0, 0.0, 120), (50.0, 0.0, 250), (12.0, 0.0, 400)],
        ] {
            let mut phone = with_switch(Switch::Both, cheonjiin, "가");
            swipe(&mut phone, path);
            assert_eq!((phone.text().as_str(), phone.keys.language()), ("가 ", Language::Hangul), "{path:?}");
        }
        // 짧고 빠르게 튕긴 것과 천천히 살짝 민 것은 민 것이다. 손을 뗀 것만 알려 주어도 같다.
        for path in [(27.0, 5.0, 90), (-28.0, 8.0, 100), (21.0, 3.0, 200), (55.0, 6.0, 70)] {
            let mut phone = with_switch(Switch::Both, cheonjiin, "가");
            swipe(&mut phone, &[path]);
            assert_eq!((phone.text().as_str(), phone.keys.language()), ("가", Language::Latin), "{path:?}");
        }
    }
    // 떼기 전에 다음 글자를 눌렀으면 아무리 밀렸어도 이어 친 것이다.
    let mut phone = with_switch(Switch::Both, false, "가");
    let ((x, y), now) = (phone.point(Code::Space), phone.now);
    phone.down(0, Code::Space);
    phone.run(|keys| keys.drag(0, x + 60.0 / 360.0, y, now + 90));
    phone.down(1, Code::Char('ㅏ'));
    phone.run(|keys| keys.up(0, x + 60.0 / 360.0, y, now + 120));
    phone.up(1, Code::Char('ㅏ'));
    assert_eq!((phone.text().as_str(), phone.keys.language()), ("가 ㅏ", Language::Hangul));
}

#[test]
fn how_a_swipe_ended_is_told_once() {
    let mut phone = with_switch(Switch::Both, false, "가");
    phone.press(Code::Space);
    assert_eq!(phone.keys.take_swiped(), None);
    for (path, switched) in [((30.0, 3.0, 100), true), ((-19.0, 2.0, 100), false)] {
        swipe(&mut phone, &[path]);
        let swiped = phone.keys.take_swiped().unwrap();
        assert!((swiped.dx - path.0).abs() < 0.1 && (swiped.dy - path.1).abs() < 0.1, "{swiped:?}");
        assert_eq!((swiped.ms, swiped.switched, swiped.rolled), (path.2, switched, false));
        assert_eq!(phone.keys.take_swiped(), None);
    }
    // 떼기 전에 다음 키를 눌렀으면 멀리 밀었어도 바뀌지 않는다.
    let ((x, y), now) = (phone.point(Code::Space), phone.now);
    phone.down(0, Code::Space);
    phone.run(|keys| keys.drag(0, x + 30.0 / 360.0, y, now + 60));
    phone.now += 80;
    phone.down(1, Code::Char('.'));
    let swiped = phone.keys.take_swiped().unwrap();
    assert_eq!((swiped.ms, swiped.switched, swiped.rolled), (80, false, true));
}

#[test]
fn a_swipe_ends_the_syllable_like_the_language_key() {
    let mut by_key = with_switch(Switch::Both, false, "");
    let mut by_swipe = with_switch(Switch::Swipe, false, "");
    for phone in [&mut by_key, &mut by_swipe] {
        for c in "ㅎㅏㄴ".chars() {
            phone.press(Code::Char(c));
        }
        assert!(phone.composing.is_some());
    }
    by_key.press(Code::Language);
    swipe(&mut by_swipe, &[(45.0, 0.0, 200)]);
    for phone in [&mut by_key, &mut by_swipe] {
        assert_eq!((phone.text().as_str(), phone.composing, phone.keys.language()), ("한", None, Language::Latin));
        phone.press(Code::Char('a'));
        assert_eq!(phone.text(), "한a");
    }
    // 기호 판에서는 바꾼 언어의 글자 판이 나오고, 숫자판과 음성 판에서는 바뀌지 않는다.
    for (layer, language) in [(Layer::Symbols, Language::Hangul), (Layer::More, Language::Latin)] {
        by_swipe.press(Code::Layer(Layer::Symbols));
        if layer == Layer::More {
            by_swipe.press(Code::Layer(layer));
        }
        assert_eq!(by_swipe.keys.board().layer, layer);
        swipe(&mut by_swipe, &[(45.0, 0.0, 200)]);
        assert_eq!((by_swipe.keys.board().layer, by_swipe.keys.language()), (Layer::Letters(language), language));
    }
    by_swipe.keys.show(Layer::Voice);
    assert!(!by_swipe.keys.swipes());
    // 취소하면 아무 일도 없다.
    let mut phone = with_switch(Switch::Both, false, "가");
    let ((x, y), now) = (phone.point(Code::Space), phone.now);
    phone.down(0, Code::Space);
    phone.run(|keys| keys.drag(0, x + 60.0 / 360.0, y, now + 200));
    assert_eq!(phone.keys.swiping().map(|swipe| swipe.ready), Some(true));
    phone.run(|keys| keys.cancel(now + 210));
    assert_eq!((phone.text().as_str(), phone.keys.language()), ("가", Language::Hangul));
}

#[test]
fn hiding_the_language_key_widens_the_space_bar() {
    for layer in [Layer::Letters(Language::Hangul), Layer::Letters(Language::Latin), Layer::Symbols, Layer::More] {
        for kind in [Kind::Text, Kind::Email, Kind::Url, Kind::Password] {
            let mut boards = vec![Board::new(layer, kind, true), Board::new(layer, kind, false)];
            boards.push(Board::cheonjiin(kind));
            boards.push(Board::wide(layer, kind, true, Wide::new(818.0, false, false).0));
            for board in boards {
                let bare = board.clone().without_language();
                assert_eq!((bare.keys().len(), bare.find(Code::Language)), (board.keys().len() - 1, None));
                let row = |board: &Board| {
                    let bottom = |key: &&Key| key.rect.y > 0.99 - 1.0 / board.rows as f32;
                    let mut row: Vec<Key> = board.keys().iter().filter(bottom).copied().collect();
                    row.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
                    row
                };
                // 키의 차례는 그대로이고, 빈틈이나 겹침이 없다.
                let codes = |board: &Board| row(board).into_iter().map(|key| key.code).collect::<Vec<_>>();
                let kept: Vec<_> = codes(&board).into_iter().filter(|code| *code != Code::Language).collect();
                assert_eq!(codes(&bare), kept);
                let mut end = 0.0;
                for key in row(&bare) {
                    assert!((key.rect.x - end).abs() < 1e-3, "{layer:?} {kind:?}: {key:?}");
                    end = key.rect.x + key.rect.w;
                }
                assert!((end - 1.0).abs() < 1e-3);
                let wide = |board: &Board| board.find(Code::Space).unwrap().rect.w;
                let strokes = board.keys().iter().any(|key| matches!(key.code, Code::Stroke(_)));
                assert_eq!(wide(&bare) > wide(&board) + 0.05, !strokes, "{layer:?} {kind:?}");
            }
        }
    }
}

fn split_keys() -> Keys {
    let mut keys = Keys::new(Shared::default());
    keys.resize(818.0, 254.0);
    keys.set_wide(Some(Wide::new(818.0, false, true).0));
    keys
}

/// `code`인 키 가운데 `nth`번째를 누르고 있다.
fn press(keys: &mut Keys, code: Code, nth: usize, now: u64) -> Vec<Action> {
    let (x, y) = keys.board().keys().iter().filter(|key| key.code == code).nth(nth).unwrap().rect.center();
    keys.down(0, x, y, now).to_vec()
}

#[test]
fn both_halves_have_a_space_bar() {
    let run = |sides: [usize; 2]| {
        let mut keys = split_keys();
        let mut done = Vec::new();
        for (i, (code, nth)) in [Code::Char('ㅇ'), Code::Space].into_iter().zip(sides).enumerate() {
            let now = 1000 + 200 * i as u64;
            done.extend(press(&mut keys, code, nth, now));
            let (x, y) = keys.board().keys().iter().filter(|key| key.code == code).nth(nth).unwrap().rect.center();
            done.extend(keys.up(0, x, y, now + 50).to_vec());
        }
        done
    };
    assert_eq!(run([0, 0]), run([0, 1]));
    assert!(!run([0, 0]).is_empty());
}

#[test]
fn the_middle_of_a_split_board_does_nothing() {
    let mut keys = split_keys();
    for y in [0.1, 0.35, 0.6, 0.9] {
        assert_eq!(keys.down(0, 0.5, y, 1000), []);
        assert_eq!(keys.up(0, 0.5, y, 1050), []);
    }
}

#[test]
fn arrows_move_the_cursor_while_they_are_held() {
    let mut keys = split_keys();
    assert_eq!(press(&mut keys, Code::Left, 0, 1000), [Action::Cursor(-1)]);
    let next = keys.wake().unwrap();
    assert!(next > 1100);
    assert_eq!(keys.tick(next - 1), []);
    assert_eq!(keys.tick(next), [Action::Cursor(-1)]);
    assert_eq!(keys.tick(next + 50), [Action::Cursor(-1)]);
    let (x, y) = keys.board().find(Code::Left).unwrap().rect.center();
    assert_eq!(keys.up(0, x, y, next + 60), []);
    assert_eq!(keys.wake(), None);
    // 조합하던 글자는 보이는 대로 확정하고 옮긴다.
    press(&mut keys, Code::Char('ㅇ'), 0, 5000);
    let (x, y) = keys.board().find(Code::Char('ㅇ')).unwrap().rect.center();
    keys.up(0, x, y, 5050);
    let moved = press(&mut keys, Code::Right, 0, 5200);
    assert_eq!(moved.last(), Some(&Action::Cursor(1)));
    assert!(moved.contains(&Action::Finish), "{moved:?}");
}

/// 나눈 판에서 한/영 키를 빼면 오른쪽의 띄어쓰기만 넓어진다.
#[test]
fn only_the_near_space_bar_takes_the_place_of_the_language_key() {
    let board = Board::wide(Layer::Letters(Language::Hangul), Kind::Text, true, Wide::new(818.0, false, true).0);
    let spaces = |board: &Board| {
        board.keys().iter().filter(|key| key.code == Code::Space).map(|key| key.rect).collect::<Vec<_>>()
    };
    let (before, after) = (spaces(&board), spaces(&board.clone().without_language()));
    assert_eq!(before[0], after[0]);
    assert!(before[1].x == after[1].x && after[1].w > before[1].w * 1.3);
    assert_eq!(board.find(Code::Left), board.clone().without_language().find(Code::Left));
}

#[test]
fn the_next_letter_is_deleted_while_the_key_is_held() {
    let mut keys = split_keys();
    keys.set_number_row(true);
    assert_eq!(press(&mut keys, Code::DeleteNext, 0, 1000), [Action::EraseNext]);
    let next = keys.wake().unwrap();
    assert_eq!(keys.tick(next), [Action::EraseNext]);
    let (x, y) = keys.board().find(Code::DeleteNext).unwrap().rect.center();
    assert_eq!(keys.up(0, x, y, next + 10), []);
    assert_eq!(keys.wake(), None);
}

/// 톡 누르면 다음 키 하나까지, 누르고 있으면 뗄 때까지 켜져 있다.
#[test]
fn control_lasts_for_one_key_or_while_it_is_held() {
    let control = Code::Layer(Layer::Control);
    let hangul = Layer::Letters(Language::Hangul);
    let tap = |keys: &mut Keys, finger: i32, code: Code, now: u64| {
        let (x, y) = keys.board().find(code).unwrap().rect.center();
        let mut done = keys.down(finger, x, y, now).to_vec();
        done.extend_from_slice(keys.up(finger, x, y, now + 50));
        done
    };
    let orders = [
        (Shortcut::SelectAll, Action::Shortcut(Shortcut::SelectAll)),
        (Shortcut::Undo, Action::Shortcut(Shortcut::Undo)),
        (Shortcut::Paste, Action::Paste),
    ];
    for (shortcut, action) in orders {
        let mut keys = split_keys();
        // 조합하던 글자는 보이는 대로 확정하고 시킨다.
        tap(&mut keys, 0, Code::Char('ㅎ'), 500);
        assert_eq!(tap(&mut keys, 0, control, 1000), []);
        assert_eq!((keys.board().layer, keys.language()), (Layer::Control, Language::Hangul));
        let done = tap(&mut keys, 0, Code::Shortcut(shortcut), 1200);
        assert_eq!((done.first(), done.last()), (Some(&Action::Finish), Some(&action)), "{done:?}");
        assert_eq!(keys.board().layer, hangul);
    }
    // 쓸 수 없는 글자는 적지 않고, Ctrl을 다시 누르면 꺼진다.
    let mut keys = split_keys();
    tap(&mut keys, 0, control, 1000);
    assert_eq!(tap(&mut keys, 0, Code::Char('q'), 1200), []);
    assert_eq!(keys.board().layer, hangul);
    tap(&mut keys, 0, control, 2000);
    tap(&mut keys, 0, Code::Letters, 2200);
    assert_eq!(keys.board().layer, hangul);
    // 누르고 있는 동안에는 여러 번 쓸 수 있다.
    let (x, y) = keys.board().find(control).unwrap().rect.center();
    keys.down(7, x, y, 3000);
    for (at, shortcut) in [(3200, Shortcut::SelectAll), (3400, Shortcut::Copy)] {
        assert_eq!(tap(&mut keys, 0, Code::Shortcut(shortcut), at), [Action::Shortcut(shortcut)]);
        assert_eq!(keys.board().layer, Layer::Control);
    }
    keys.up(7, x, y, 3600);
    assert_eq!(keys.board().layer, hangul);
    // 누르고 있다가 그만두면 꺼진다.
    keys.down(7, x, y, 3700);
    keys.up(7, x, y, 4050);
    assert_eq!(keys.board().layer, hangul);
    // 누르자마자 일하는 키도 키 하나로 센다. 켜진 채로 남으면 다음에 치려던 글자가 잘라내기가 된다.
    keys.set_number_row(true);
    let (x, y) = keys.board().find(control).unwrap().rect.center();
    for code in [Code::Left, Code::Right, Code::Delete, Code::DeleteNext, Code::Space, Code::Enter] {
        tap(&mut keys, 0, control, 4000);
        tap(&mut keys, 0, code, 4200);
        assert_eq!(keys.board().layer, hangul, "{code:?}");
        keys.down(7, x, y, 5000);
        tap(&mut keys, 0, code, 5200);
        assert_eq!(keys.board().layer, Layer::Control, "{code:?}");
        keys.up(7, x, y, 5400);
        assert_eq!(keys.board().layer, hangul, "{code:?}");
    }
    // shift와 함께 누른 Z는 다시 실행이다. shift는 Ctrl을 끄지 않는다.
    for code in [control, Code::Shift] {
        tap(&mut keys, 0, code, 6000);
    }
    let redo = tap(&mut keys, 0, Code::Shortcut(Shortcut::Undo), 6200);
    assert_eq!(redo.last(), Some(&Action::Shortcut(Shortcut::Redo)));
    assert_eq!((keys.board().layer, keys.shift()), (hangul, Shift::Off));
}

/// 모두 고른 것을 앱이 알려 주지 않아도, 지우기는 고른 글을 지우는 키로 보낸다. 커서 앞의 글을 지우라고 하면 고른 글이 그대로 남는다.
#[test]
fn a_text_selected_by_control_is_erased_before_the_app_tells() {
    let mut keys = split_keys();
    let tap = |keys: &mut Keys, code: Code, now: u64| {
        let (x, y) = keys.board().find(code).unwrap().rect.center();
        let mut done = keys.down(0, x, y, now).to_vec();
        done.extend_from_slice(keys.up(0, x, y, now + 50));
        done
    };
    for (i, c) in "ㄱㅏㄴㅏ".chars().enumerate() {
        tap(&mut keys, Code::Char(c), 1000 + 200 * i as u64);
    }
    tap(&mut keys, Code::Layer(Layer::Control), 2000);
    tap(&mut keys, Code::Shortcut(Shortcut::SelectAll), 2200);
    assert!(keys.suggestions().is_empty());
    assert_eq!(tap(&mut keys, Code::Delete, 2400), [Action::Erase]);
    assert_eq!(tap(&mut keys, Code::Delete, 2600), [Action::Erase]);
}

/// 조합하는 중에 다시 열린 적이 없는 입력란에서 부르는 일의 순서. 다시 열리는 입력란에서만 다르게 부른다.
#[test]
fn a_field_that_was_never_reopened_is_called_the_same_way() {
    let calls = |phone: &mut Phone, key: char| {
        let code = match key {
            ' ' => Code::Space,
            'X' => Code::Delete,
            _ => Code::Char(key),
        };
        let (x, y) = phone.keys.board().find(code).unwrap().rect.center();
        phone.now += 200;
        let now = phone.now;
        let mut actions = phone.keys.down(0, x, y, now).to_vec();
        actions.extend_from_slice(phone.keys.up(0, x, y, now + 40));
        actions
    };
    let [commit, compose] = [Action::Commit, Action::Compose].map(|of| move |text: &str| of(Text::new(text).unwrap()));
    let mut phone = Phone::open(PLAIN, 0, "");
    for (key, wanted) in [
        ('ㅇ', vec![compose("ㅇ")]),
        ('ㅣ', vec![compose("이")]),
        ('ㅍ', vec![compose("잎")]),
        // 앞의 글자를 확정하고 새 글자를 조합한다.
        ('ㅔ', vec![commit("이"), compose("페")]),
        ('ㅇ', vec![compose("펭")]),
        ('X', vec![compose("페")]),
        ('X', vec![compose("ㅍ")]),
        ('X', vec![compose("")]),
        ('X', vec![Action::Delete(1)]),
        ('ㄱ', vec![compose("ㄱ")]),
        (' ', vec![Action::Finish, commit(" ")]),
    ] {
        assert_eq!(calls(&mut phone, key), wanted, "{key}");
    }
}

/// 키보드가 닫힌 뒤에 입력란에서 읽은 글과 친 글, 제안하던 낱말이 남지 않는다.
#[test]
fn nothing_of_the_field_is_left_after_its_text_is_forgotten() {
    let mut phone = Phone::open(PLAIN, 0, "비밀 이야기 ");
    say(&phone.keys.memory, "받아쓰기");
    phone.type_keys("ㅂㅏㄷ");
    let state = |keys: &Keys| {
        format!("{:?} {:?} {:?} {:?} {:?}", keys.sheet, keys.suggestions, keys.typed, keys.kept, keys.piece)
    };
    let has = |state: &str| ["비밀", "이야기", "받", "받아쓰기", "회의"].map(|word| state.contains(word));
    let keys = &mut phone.keys;
    keys.piece = Piece::Picked(Text::new("회의").unwrap());
    keys.put_aside();
    assert_eq!(has(&state(keys)), [true; 5], "{}", state(keys));
    assert!(!keys.suggestions.is_empty());
    keys.forget_text();
    assert_eq!(has(&state(keys)), [false; 5], "{}", state(keys));
    assert!(keys.suggestions.is_empty());
}

/// 기호 판에서 `mark`를 적고 글자 판으로 돌아온다.
fn mark(phone: &mut Phone, mark: char) {
    if phone.keys.board().find(Code::Char(mark)).is_some() {
        phone.press(Code::Char(mark));
        return;
    }
    let letters = Layer::Letters(phone.keys.language());
    for layer in [Layer::Symbols, Layer::More] {
        phone.run(|keys| {
            keys.show(layer);
            &[]
        });
        if phone.keys.board().find(Code::Char(mark)).is_some() {
            phone.press(Code::Char(mark));
            break;
        }
    }
    phone.run(|keys| {
        keys.show(letters);
        &[]
    });
}

#[test]
fn a_piece_of_an_address_or_a_number_leaves_nothing() {
    for text in ["hong@example.com", "example.com/hong", "battery_horse", "horse@", "battery#", "horse1", "1234battery"]
    {
        let mut keys = Keys::new(Shared::default());
        keys.set_number_row(true);
        let mut phone = Phone::with(keys, PLAIN, 0, "");
        phone.latin();
        for end in [" ", "\n", " ", " "] {
            for c in text.chars() {
                if c.is_ascii_alphanumeric() {
                    phone.type_keys(&c.to_string());
                } else {
                    mark(&mut phone, c)
                }
            }
            phone.type_keys(end);
            phone.keys.leave();
        }
        assert!(phone.text().contains(text), "{}", phone.text());
        assert!(phone.keys.memory.habits.is_empty(), "{text}: {}", saved(&phone));
    }
}

#[test]
fn a_suggestion_inside_an_address_is_not_counted() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.latin();
    for _ in 0..3 {
        mark(&mut phone, '@');
        phone.type_keys("batter");
        let at = phone.suggestions().iter().position(|word| *word == "battery").unwrap();
        phone.run(|keys| keys.pick(at));
        phone.keys.leave();
    }
    assert!(phone.keys.memory.habits.is_empty(), "{}", saved(&phone));
}

#[test]
fn a_suggestion_erased_at_once_is_not_counted() {
    let mut phone = Phone::open(PLAIN, 0, "");
    for _ in 0..3 {
        phone.type_keys("ㅎㅗㅣㅇㅡ");
        phone.run(|keys| keys.pick(0));
        phone.type_keys("<< ");
        phone.keys.leave();
    }
    assert!(phone.keys.memory.habits.is_empty(), "{}", saved(&phone));
}

#[test]
fn words_around_punctuation_are_learned_when_the_piece_ends() {
    let mut phone = Phone::open(PLAIN, 0, "");
    for _ in 0..2 {
        phone.type_keys("ㄴㅐㅇㅣㄹ,ㅎㅗㅣㅇㅡㅣ.");
        phone.run(Keys::finish);
        phone.keys.leave();
        phone.type_keys(" ");
    }
    let kept = saved(&phone);
    assert!(kept.contains("내일") && kept.contains("회의"), "{kept}");
}

#[test]
fn a_piece_goes_on_when_the_field_is_reopened() {
    // 칸이 다시 열려도 이어 적은 낱말은 배우고, 이메일의 조각은 배우지 않는다.
    for (keys, rest, learned) in [("ㅎㅗㅣㅇ", "ㅡㅣ ", true), ("ㅎㅗㅣㅇㅡㅣ@", "ㅎㅗㅣㅇㅡㅣ ", false)]
    {
        let mut phone = Phone::open(PLAIN, 0, "");
        for _ in 0..2 {
            for key in keys.chars() {
                if key == '@' {
                    mark(&mut phone, key);
                } else {
                    phone.type_keys(&key.to_string());
                }
            }
            let (text, at) = (phone.text(), phone.cursor.0 as i32);
            let standing = phone.keys.standing(&text);
            assert_ne!(standing, Standing::Changed);
            phone.keys.keep(standing);
            phone.keys.open(Editor::from_editor(PLAIN, 0), &text, Cursor { start: at, end: at, composed: -1 });
            phone.type_keys(rest);
            phone.keys.leave();
        }
        assert_eq!(saved(&phone).contains("회의"), learned, "{keys}: {}", saved(&phone));
    }
}

#[test]
fn a_piece_begun_in_a_field_that_must_not_be_learned_is_not_counted_after_it_changes() {
    // 비밀번호 칸과, 배우지 말라고 한 칸이 적는 도중에 보통의 칸으로 바뀐다.
    for (input_type, ime_options) in [(PLAIN | 0x80, 0), (PLAIN, 0x0100_0000)] {
        let mut phone = Phone::open(input_type, ime_options, "");
        for _ in 0..3 {
            if phone.keys.language() != Language::Latin {
                phone.latin();
            }
            phone.type_keys("batt");
            let (text, at) = (phone.text(), phone.cursor.0 as i32);
            let standing = phone.keys.standing(&text);
            phone.keys.keep(standing);
            phone.keys.open(Editor::from_editor(PLAIN, 0), &text, Cursor { start: at, end: at, composed: -1 });
            if phone.keys.language() != Language::Latin {
                phone.latin();
            }
            phone.type_keys("ery ");
            phone.keys.leave();
            let cursor = Cursor { start: phone.cursor.0 as i32, end: phone.cursor.0 as i32, composed: -1 };
            phone.keys.open(Editor::from_editor(input_type, ime_options), &phone.text(), cursor);
        }
        assert!(phone.keys.memory.habits.is_empty(), "{input_type:#x}: {}", saved(&phone));
    }
}

/// 앱의 보내기 버튼을 누른다. 앱이 칸을 비우고 커서를 알린다.
fn send(phone: &mut Phone) {
    (phone.text, phone.cursor, phone.composing) = (Vec::new(), (0, 0), None);
    phone.notify();
    phone.deliver();
}

#[test]
fn the_last_word_before_the_send_button_is_learned() {
    let mut phone = Phone::open(PLAIN, 0, "");
    for _ in 0..2 {
        // 띄어쓰기도 엔터도 치지 않고, 마지막 글자를 조합하던 채로 보낸다.
        phone.type_keys("ㅈㅣㄱㅡㅁ ㅁㅏㄹㅏㅌㅏㅇ");
        send(&mut phone);
    }
    let kept = saved(&phone);
    assert!(kept.contains("지금") && kept.contains("마라탕"), "{kept}");
    phone.type_keys("ㅁㅏ");
    assert_eq!(phone.suggestions()[0], "마라탕");
}

#[test]
fn a_field_opened_again_after_sending_learns_the_last_word() {
    let mut phone = Phone::open(PLAIN, 0, "");
    for _ in 0..2 {
        phone.type_keys("ㅁㅏㄹㅏㅌㅏㅇ");
        phone = Phone::with(phone.keys, PLAIN, 0, "");
    }
    assert!(saved(&phone).contains("마라탕"));
    // 글이 남은 채로 다시 열리면 적는 중이다. 조각을 배우지 않는다.
    let mut phone = Phone::open(PLAIN, 0, "");
    for _ in 0..3 {
        phone.type_keys("ㅁㅏㄹㅏ");
        phone = Phone::with(phone.keys, PLAIN, 0, "마라");
    }
    assert!(phone.keys.memory.habits.is_empty());
}

#[test]
fn a_field_emptied_by_the_user_is_not_sent() {
    let mut phone = Phone::open(PLAIN, 0, "");
    for _ in 0..3 {
        phone.type_keys("ㅁㅏㄹㅏㅌㅏㅇ ");
        // 모두 골라 지운다.
        let end = phone.text.len();
        phone.touch(0, end);
        phone.press(Code::Delete);
    }
    assert!(!saved(&phone).contains("마라탕"));
}

#[test]
fn a_password_sent_again_and_again_from_a_plain_field_is_not_kept() {
    let mut phone = Phone::open(PLAIN, 0, "");
    phone.latin();
    for _ in 0..5 {
        phone.type_keys("correcthorse");
        send(&mut phone);
    }
    assert!(!saved(&phone).contains("correct"));
}

#[test]
fn a_word_said_again_counts_again_only_after_it_is_sent() {
    let mut phone = Phone::open(PLAIN, 0, "");
    let permit = Permit::of(&Editor::from_editor(PLAIN, 0)).unwrap();
    let say = |phone: &mut Phone, id| {
        phone.text = "안경집".encode_utf16().collect();
        phone.cursor = (3, 3);
        phone.notify();
        phone.deliver();
        phone.keys.memory.hear(&permit, Source::Keyboard, id, "안경집");
    };
    say(&mut phone, 1);
    say(&mut phone, 2);
    assert!(!saved(&phone).contains("안경집"));
    // 자판을 쓰지 않고 말만 해서 보내도 보낸 것을 안다.
    send(&mut phone);
    say(&mut phone, 3);
    assert!(saved(&phone).contains("안경집"));
}

#[test]
fn a_word_is_counted_once_when_the_keyboard_closes_and_forgets_the_field() {
    // 띄어쓰기를 치고 닫거나, 낱말을 적던 채로 닫는다. 오래 지나 읽은 글을 지운 뒤 같은 글이 든 칸이나 빈 칸이 열린다.
    for end in [" ", ""] {
        for left in [true, false] {
            let mut phone = Phone::open(PLAIN, 0, "");
            let close = |phone: &mut Phone| {
                phone.type_keys("ㅎㅗㅣㅇㅡㅣ");
                phone.type_keys(end);
                phone.run(Keys::finish);
                phone.keys.leave();
                phone.keys.forget_text();
            };
            close(&mut phone);
            let text = if left { phone.text() } else { String::new() };
            phone = Phone::with(phone.keys, PLAIN, 0, &text);
            phone.run(Keys::finish);
            phone.keys.leave();
            assert!(!saved(&phone).contains("회의"), "counted twice: {end:?} {left}");
            phone = Phone::with(phone.keys, PLAIN, 0, "");
            close(&mut phone);
            assert!(saved(&phone).contains("회의"), "not counted: {end:?} {left}");
        }
    }
}

/// 메신저의 대화 칸을 연다.
fn chat(text: &str) -> Phone {
    let mut phone = Phone::open(PLAIN, 0, text);
    talk(&mut phone);
    phone
}

/// 열린 칸을 메신저의 대화 칸으로 바꾼다.
fn talk(phone: &mut Phone) {
    let (text, at) = (phone.text(), phone.cursor.0 as i32);
    let editor = Editor { talks: true, ..Editor::from_editor(PLAIN, 0) };
    phone.keys.open(editor, &text, Cursor { start: at, end: at, composed: -1 });
}

fn has_manner(phone: &Phone) -> bool {
    !phone.keys.memory.habits.manner().is_empty()
}

const SAID: &str = "ㅅㅜㄱㅗㅎㅐㅆㅇㅗ";

#[test]
fn endings_typed_and_sent_in_a_messenger_are_counted_without_letters() {
    let mut phone = chat("");
    for _ in 0..30 {
        phone.type_keys(SAID);
        assert_eq!(phone.text(), "수고했오");
        send(&mut phone);
    }
    let manner = phone.keys.memory.habits.manner();
    // 같은 글만 되풀이했으므로 낱말은 글자로 남지만, 말투에는 수만 있다.
    let file = phone.keys.memory.habits.take_changed().unwrap();
    let saved = serde_json::to_value(&file).unwrap()["manner"].to_string();
    assert_eq!(saved, r#"{"반말 짧은 글":[30],"어":[0,30]}"#);
    // 저장한 것을 읽으면 같다.
    let read = serde_json::from_value(serde_json::to_value(&file).unwrap()).unwrap();
    assert_eq!(Habits::restore(read, keyed::Key::fresh()).manner(), manner);
    // 배운 낱말을 지우면 함께 지운다.
    phone.keys.memory.forget_words(0);
    assert!(!has_manner(&phone) && phone.keys.memory.habits.is_empty());
}

/// 엔터가 보내기인 칸, 글이 바뀌면 다시 열리는 칸에서도 한 번만 센다.
#[test]
fn a_text_is_counted_once_however_it_is_sent() {
    let count = |phone: &Phone| {
        let file = phone.keys.memory.habits.take_changed().unwrap();
        serde_json::to_value(&file).unwrap()["manner"]["어"][1].as_u64().unwrap()
    };
    let mut phone = chat("");
    phone.type_keys(SAID).type_keys("\n");
    send(&mut phone);
    send(&mut phone);
    // 줄바꿈으로 끝나도 한 문장이다.
    assert_eq!(count(&phone), 1);
    let mut phone = chat("");
    phone.type_keys(SAID);
    let keys = phone.keys;
    let mut phone = Phone::with(keys, PLAIN, 0, "");
    talk(&mut phone);
    assert_eq!(count(&phone), 1);
}

#[test]
fn only_a_text_written_by_hand_from_the_beginning_is_counted() {
    let learned = |mut phone: Phone| {
        phone.keys.leave();
        has_manner(&phone)
    };
    let sent = |before: &str, change: &dyn Fn(&mut Phone)| {
        let mut phone = chat(before);
        phone.type_keys(SAID);
        change(&mut phone);
        send(&mut phone);
        learned(phone)
    };
    assert!(sent("", &|_| ()));
    // 쓰다 만 글이 있던 칸.
    assert!(!sent("오늘 ", &|_| ()));
    // 받아쓴 글이나 붙여넣은 글이 들어왔다.
    assert!(!sent("", &|phone| {
        let end = phone.text.len();
        phone.text.extend(" 좋아요".encode_utf16());
        phone.cursor = (end + 4, end + 4);
        phone.composing = None;
        phone.notify();
        phone.deliver();
    }));
    assert!(!sent("", &|phone| phone.keys.rewritten("수고했오", "수고했어")));
    // 글자를 조합하는 동안 그 앞에 받아쓴 글이 들어왔다.
    let mut phone = chat("");
    phone.type_keys("ㄴ");
    let put: Vec<u16> = "수고했어. ".encode_utf16().collect();
    phone.text.splice(0..0, put.iter().copied());
    let moved = |(a, b): (usize, usize)| (a + put.len(), b + put.len());
    (phone.cursor, phone.composing) = (moved(phone.cursor), phone.composing.map(moved));
    phone.notify();
    phone.deliver();
    phone.type_keys("ㅔ");
    assert_eq!(phone.text(), "수고했어. 네");
    send(&mut phone);
    assert!(!learned(phone));
    // 앞의 글을 고치려고 커서를 옮겼다. 커서 뒤의 글을 알 수 없다.
    assert!(!sent("", &|phone| {
        phone.touch(2, 2);
        phone.deliver();
    }));
    // 번호가 든 글.
    assert!(!sent("", &|phone| {
        phone.keys.set_number_row(true);
        phone.type_keys(" 482913");
    }));
    // 보내지 않고 떠났다.
    let mut phone = chat("");
    phone.type_keys(SAID);
    phone.keys.finish();
    assert!(!learned(phone));
}

#[test]
fn endings_are_not_counted_outside_messengers_or_where_nothing_is_learned() {
    // 보통의 칸, 비밀번호, 배우지 말라고 한 칸.
    for (talks, input_type, ime_options) in [(false, PLAIN, 0), (true, PLAIN | 0x80, 0), (true, PLAIN, 0x0100_0000)] {
        let mut phone = Phone::open(input_type, ime_options, "");
        let editor = Editor { talks, ..Editor::from_editor(input_type, ime_options) };
        phone.keys.open(editor, "", Cursor { start: 0, end: 0, composed: -1 });
        if phone.keys.language() != Language::Hangul {
            phone.press(Code::Language);
        }
        for _ in 0..3 {
            phone.type_keys(SAID);
            send(&mut phone);
        }
        assert!(!has_manner(&phone), "{talks} {input_type:#x} {ime_options:#x}");
    }
    // 기록을 남기지 않는 동안.
    let mut phone = chat("");
    phone.keys.memory.pause(true);
    phone.type_keys(SAID);
    send(&mut phone);
    assert!(!has_manner(&phone));
}

/// 숫자 줄이 있는 나눈 자판과, 키 하나를 톡 누르는 방법.
fn control_keys() -> (Keys, impl Fn(&mut Keys, Code, u64) -> Vec<Action>) {
    let mut keys = split_keys();
    keys.set_number_row(true);
    let tap = |keys: &mut Keys, code: Code, now: u64| {
        let (x, y) = keys.board().find(code).unwrap_or_else(|| panic!("{code:?}")).rect.center();
        let mut done = keys.down(0, x, y, now).to_vec();
        done.extend_from_slice(keys.up(0, x, y, now + 50));
        done
    };
    (keys, tap)
}

/// 복사는 글을 바꾸지 않는다. 앞의 글을 잊으면 문장의 가운데에서 대문자가 켜진다.
#[test]
fn copying_does_not_capitalize() {
    let (mut keys, tap) = control_keys();
    keys.set_helps(true, false);
    let text = "see you at the ";
    let end = text.len() as i32;
    keys.open(Editor::from_editor(0x4001, 0), text, Cursor { start: end, end, composed: -1 });
    if keys.language() != Language::Latin {
        tap(&mut keys, Code::Language, 500);
    }
    assert_eq!(keys.shift(), Shift::Off);
    tap(&mut keys, Code::Layer(Layer::Control), 1000);
    tap(&mut keys, Code::Shortcut(Shortcut::Copy), 1200);
    assert_eq!(keys.shift(), Shift::Off);
}

/// 켜진 Ctrl을 다시 누르고 있어도 Ctrl이다. 글자를 적으면 고른 글이 없어진다.
#[test]
fn control_held_again_still_means_control() {
    let (mut keys, tap) = control_keys();
    tap(&mut keys, Code::Layer(Layer::Control), 1000);
    let (x, y) = keys.board().find(Code::Letters).unwrap().rect.center();
    keys.down(7, x, y, 2000);
    let done = tap(&mut keys, Code::Shortcut(Shortcut::Copy), 2400);
    assert_eq!(done, [Action::Shortcut(Shortcut::Copy)]);
    keys.up(7, x, y, 2700);
    assert_eq!(keys.board().layer, Layer::Letters(Language::Hangul));
}

/// 시킨 뒤에 알림이 오지 않아도 친 글자는 그대로 조합되고 지워진다. 늦게 온 알림은 다시 읽게 한다.
#[test]
fn letters_are_composed_after_an_order() {
    for shortcut in Shortcut::ALL {
        let (mut keys, tap) = control_keys();
        for (i, c) in "ㄱㅏㄴㅏ".chars().enumerate() {
            tap(&mut keys, Code::Char(c), 1000 + 200 * i as u64);
        }
        tap(&mut keys, Code::Layer(Layer::Control), 2000);
        tap(&mut keys, Code::Shortcut(shortcut), 2200);
        let mut done = Vec::new();
        for (i, c) in "ㅎㅏㄴ".chars().enumerate() {
            done.extend(tap(&mut keys, Code::Char(c), 2400 + 200 * i as u64));
        }
        let text = |s: &str| Action::Compose(Text::new(s).unwrap());
        assert_eq!(done, [text("ㅎ"), text("하"), text("한")], "{shortcut:?}");
        assert!(keys.selected(Cursor { start: 1, end: 1, composed: 1 }), "{shortcut:?}");
        assert_eq!(keys.sync("한"), [], "{shortcut:?}");
        assert_eq!(tap(&mut keys, Code::Delete, 3400), [text("하")], "{shortcut:?}");
    }
}
