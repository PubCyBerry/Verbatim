//! 천지인 자판의 조합. 획과 자음 묶음을 두벌식의 자모로 바꿔 [`Hangul`]에 넘긴다.
//!
//! 자음은 한 키에 둘씩 있어 이어 누르면 다음 것으로 바뀐다. 그래서 앞의 글자가 끝났어도 바로 확정하지 않는다. "갑"의 뒤에서
//! ㅅ 키를 누르면 "값", "갑ㅎ", "갑ㅆ"을 지나 다시 "값"이 되어야 한다.

use super::{Text, hangul::Hangul};

/// 같은 자음 키를 이 시간 안에 다시 누르면 다음 자음으로 바꾼다. 더 늦으면 다음 글자의 자음이다(ms).
pub const AGAIN: u64 = 1000;

/// 아직 모음이 되지 않은 ㆍ.
pub const DOT: char = 'ㆍ';

/// 모음에 획을 더하면 되는 모음. ㅓ, ㅕ, ㅗ, ㅛ는 ㆍ으로 시작하므로 여기에 없다.
const STROKES: [(char, char, char); 15] = [
    ('ㅣ', DOT, 'ㅏ'),
    ('ㅏ', DOT, 'ㅑ'),
    ('ㅏ', 'ㅣ', 'ㅐ'),
    ('ㅑ', 'ㅣ', 'ㅒ'),
    ('ㅓ', 'ㅣ', 'ㅔ'),
    ('ㅕ', 'ㅣ', 'ㅖ'),
    ('ㅗ', 'ㅣ', 'ㅚ'),
    ('ㅚ', DOT, 'ㅘ'),
    ('ㅘ', 'ㅣ', 'ㅙ'),
    ('ㅡ', DOT, 'ㅜ'),
    ('ㅜ', DOT, 'ㅠ'),
    ('ㅜ', 'ㅣ', 'ㅟ'),
    ('ㅠ', 'ㅣ', 'ㅝ'),
    ('ㅝ', 'ㅣ', 'ㅞ'),
    ('ㅡ', 'ㅣ', 'ㅢ'),
];

/// ㆍ의 수와 그 뒤의 획으로 되는 모음.
const DOTTED: [(u8, char, char); 4] = [(1, 'ㅣ', 'ㅓ'), (2, 'ㅣ', 'ㅕ'), (1, 'ㅡ', 'ㅗ'), (2, 'ㅡ', 'ㅛ')];

/// 자음 키를 이어 누를 때 나오는 순서. 키의 이름은 첫 자음이다.
const GROUPS: [&[char]; 7] = [
    &['ㄱ', 'ㅋ', 'ㄲ'],
    &['ㄴ', 'ㄹ'],
    &['ㄷ', 'ㅌ', 'ㄸ'],
    &['ㅂ', 'ㅍ', 'ㅃ'],
    &['ㅅ', 'ㅎ', 'ㅆ'],
    &['ㅈ', 'ㅊ', 'ㅉ'],
    &['ㅇ', 'ㅁ'],
];

/// 방금 누른 자음 키.
#[derive(Clone, Copy, Debug)]
struct Turn {
    group: &'static [char],
    index: usize,
    at: u64,
    /// 이 자음을 넣기 전의 글자.
    base: Hangul,
}

/// 조합 중인 글. 두벌식이면 음절 하나이고, 천지인이면 그 앞의 음절과 ㆍ이 더 있을 수 있다.
#[derive(Clone, Copy, Debug, Default)]
pub struct Composer {
    /// 끝났지만 아직 확정하지 않은 앞의 음절.
    held: Option<char>,
    hangul: Hangul,
    dots: u8,
    turn: Option<Turn>,
    /// 천지인으로 적은 음절인지 여부. 모음을 획 하나씩 지운다.
    drawn: bool,
}

impl Composer {
    /// 두벌식의 자모를 더하고, 확정할 글을 돌려준다.
    pub fn jamo(&mut self, jamo: char) -> Text {
        let settled = self.settle();
        self.drawn = false;
        settled.chars().chain(self.hangul.push(jamo)).collect()
    }

    /// 천지인의 키를 더하고, 확정할 글을 돌려준다. `key`는 ㅣ, ㆍ, ㅡ이거나 [`GROUPS`]의 첫 자음이다.
    pub fn press(&mut self, key: char, now: u64) -> Text {
        self.drawn = true;
        match GROUPS.into_iter().find(|group| group[0] == key) {
            Some(group) => self.consonant(group, now),
            None => self.stroke(key),
        }
    }

    fn consonant(&mut self, group: &'static [char], now: u64) -> Text {
        let again = self.turn.filter(|turn| turn.group == group && now.saturating_sub(turn.at) <= AGAIN);
        let (done, turn) = match again {
            Some(turn) => {
                (self.hangul, self.held) = (turn.base, None);
                (Text::EMPTY, Turn { index: (turn.index + 1) % group.len(), at: now, ..turn })
            }
            None => {
                let done = self.settle();
                (done, Turn { group, index: 0, at: now, base: self.hangul })
            }
        };
        self.held = self.hangul.push(group[turn.index]);
        self.turn = Some(turn);
        done
    }

    fn stroke(&mut self, stroke: char) -> Text {
        let ended = self.end_turn();
        let mut done = None;
        if self.dots > 0 {
            match DOTTED.into_iter().find(|&(dots, next, _)| (dots, next) == (self.dots, stroke)) {
                Some((_, _, vowel)) => {
                    self.dots = 0;
                    done = self.hangul.push(vowel);
                }
                None => self.dots = self.dots % 2 + 1,
            }
        } else if let Some(vowel) = self.hangul.last_vowel().and_then(|vowel| added(vowel, stroke)) {
            self.hangul.set_vowel(Some(vowel));
        } else if stroke == DOT {
            self.dots = 1;
        } else {
            done = self.hangul.push(stroke);
        }
        [ended, done].into_iter().flatten().collect()
    }

    /// 자음을 더 바꾸지 않는다. 앞의 음절을 확정할 때가 되었으면 돌려준다.
    fn end_turn(&mut self) -> Option<char> {
        self.turn = None;
        self.held.take()
    }

    /// 모음이 되지 못한 ㆍ이 있으면 앞의 음절과 함께 확정한다.
    fn settle(&mut self) -> Text {
        let ended = self.end_turn();
        if self.dots == 0 {
            return ended.into_iter().collect();
        }
        ended.into_iter().chain(std::mem::take(self).text().chars()).collect()
    }

    /// 마지막에 누른 획이나 자음을 되돌린다. 조합 중인 것이 없으면 `false`.
    pub fn pop(&mut self) -> bool {
        let turn = self.turn.take();
        if self.dots > 0 {
            self.dots -= 1;
            return true;
        }
        if let Some(turn) = turn {
            (self.hangul, self.held) = (turn.base, None);
            return true;
        }
        let Some(vowel) = self.hangul.last_vowel().filter(|_| self.drawn) else { return self.hangul.pop() };
        if let Some(&(dots, _, _)) = DOTTED.iter().find(|row| row.2 == vowel) {
            self.dots = dots;
            self.hangul.set_vowel(None);
        } else {
            self.hangul.set_vowel(STROKES.iter().find(|row| row.2 == vowel).map(|row| row.0));
        }
        true
    }

    /// 조합 중인 마지막 글자. 조합 중인 것이 없으면 `None`.
    pub fn glyph(&self) -> Option<char> {
        if self.dots > 0 { Some(DOT) } else { self.hangul.glyph() }
    }

    /// 조합 중인 글 전체. 모두 UTF-16 한 단위인 글자다.
    pub fn text(&self) -> Text {
        let dots = std::iter::repeat_n(DOT, self.dots.into());
        self.held.into_iter().chain(self.hangul.glyph()).chain(dots).collect()
    }
}

/// 키를 이어 누르면 나오는 자모. 획은 그 획 하나다.
pub fn group(key: char) -> &'static [char] {
    match key {
        'ㅣ' => &['ㅣ'],
        'ㅡ' => &['ㅡ'],
        _ => GROUPS.into_iter().find(|group| group[0] == key).unwrap_or(&[DOT]),
    }
}

fn added(vowel: char, stroke: char) -> Option<char> {
    STROKES.iter().find(|row| (row.0, row.1) == (vowel, stroke)).map(|row| row.2)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::keys::hangul::{TAIL_PAIRS, is_syllable, parts, split};

    /// 이동 키.
    pub const SKIP: char = '>';

    /// 모음을 적는 획.
    fn strokes(vowel: char) -> String {
        if let Some(&(dots, stroke, _)) = DOTTED.iter().find(|row| row.2 == vowel) {
            return std::iter::repeat_n(DOT, dots.into()).chain([stroke]).collect();
        }
        match STROKES.iter().find(|row| row.2 == vowel) {
            Some(&(before, stroke, _)) => strokes(before) + &stroke.to_string(),
            None => vowel.to_string(),
        }
    }

    /// 글을 적으려고 누르는 키. 같은 키의 자음이 이어지면 이동 키로 나눈다.
    pub fn presses(text: &str) -> String {
        let mut keys = String::new();
        let consonant = |keys: &mut String, jamo: char| {
            let group = GROUPS.into_iter().find(|group| group.contains(&jamo)).expect("every consonant has a key");
            if keys.ends_with(group[0]) {
                keys.push(SKIP);
            }
            let times = group.iter().position(|&c| c == jamo).expect("found above") + 1;
            keys.extend(std::iter::repeat_n(group[0], times));
        };
        for c in text.chars() {
            if !is_syllable(c) {
                keys.push(c);
                continue;
            }
            let (lead, vowel, tail) = parts(c);
            consonant(&mut keys, lead);
            keys += &strokes(vowel);
            match tail.map(|tail| split(&TAIL_PAIRS, tail).unwrap_or((tail, tail))) {
                Some((a, b)) if a == b => consonant(&mut keys, a),
                Some((a, b)) => [a, b].into_iter().for_each(|jamo| consonant(&mut keys, jamo)),
                None => {}
            }
        }
        keys
    }

    /// `<`는 지우기, `_`는 다음 글자로 넘어갈 만큼 기다리는 것이다.
    fn typed(keys: &str) -> String {
        let (mut composer, mut text, mut now) = (Composer::default(), String::new(), 0);
        for key in keys.chars() {
            now += 100;
            match key {
                '_' => now += AGAIN,
                SKIP => text.push_str(&std::mem::take(&mut composer).text()),
                '<' => {
                    if !composer.pop() {
                        text.pop();
                    }
                }
                key => text.push_str(&composer.press(key, now)),
            }
        }
        text + &composer.text()
    }

    #[test]
    fn every_syllable_can_be_typed() {
        for c in '가'..='힣' {
            let keys = presses(&c.to_string());
            assert_eq!(typed(&keys), c.to_string(), "{keys}");
            // 같은 글자를 이어 적어도 섞이지 않는다.
            let twice = format!("{c}{c}");
            assert_eq!(typed(&presses(&twice)), twice, "{}", presses(&twice));
        }
    }

    #[test]
    fn deleting_undoes_one_stroke_or_consonant() {
        for c in '가'..='힣' {
            let keys = presses(&c.to_string());
            let (mut composer, mut seen) = (Composer::default(), vec![String::new()]);
            let mut last = None;
            for (i, key) in keys.chars().enumerate() {
                assert_eq!(&*composer.press(key, i as u64), "", "{c}");
                // 이어 눌러 바꾼 자음은 한 번에 지운다.
                if last == Some(key) && GROUPS.iter().any(|group| group[0] == key) {
                    seen.pop();
                }
                seen.push(composer.text().to_string());
                last = Some(key);
            }
            while seen.pop().is_some() {
                let expected = seen.last().cloned().unwrap_or_default();
                assert_eq!(composer.pop(), !seen.is_empty(), "{c}");
                assert_eq!(&*composer.text(), expected, "{c}");
            }
        }
    }

    #[test]
    fn words_are_typed() {
        for word in ["안녕하세요", "꿰뚫는", "의외의 왜", "각각", "안내", "초성이", "장마", "없소", "곡괭이", "값싼"]
        {
            assert_eq!(typed(&presses(word)), word, "{}", presses(word));
        }
        let table = [
            // 기다리면 이동 키를 누르지 않아도 된다.
            ("ㄱㅣㆍㄱ_ㄱㅣㆍㄱ", "각각"),
            ("ㅇㅣㆍㄴ_ㄴㅣㆍㅣ", "안내"),
            ("ㄱㅣㆍㄱㄱ", "갘"),
            // 받침이 될 수 없는 자음을 지나 다시 받침이 된다.
            ("ㄷㅣㆍㄷㄷㄷ", "다ㄸ"),
            ("ㄷㅣㆍㄷㄷㄷㄷ", "닫"),
            ("ㄱㅣㆍㅂㅅ", "값"),
            ("ㄱㅣㆍㅂㅅㅅ", "갑ㅎ"),
            ("ㄱㅣㆍㅂㅅㅅㅅ", "갑ㅆ"),
            ("ㄱㅣㆍㅂㅅㅅㅅㅅ", "값"),
            ("ㄱㅣㆍㅂㅅㅅㅅㅣㆍ", "갑싸"),
            // 바꾼 자음을 지우면 앞의 글자가 그대로 남는다.
            ("ㄱㅣㆍㅂㅅㅅ<", "갑"),
            ("ㄱㅣㆍㅂㅅㅅ<ㅣ", "가비"),
            // 아직 모음이 되지 않은 ㆍ.
            ("ㄱㆍ", "ㄱㆍ"),
            ("ㄱㆍㆍ<ㅣ", "거"),
            ("ㄱㆍㆍㆍㅡ", "고"),
            ("ㄱㅣㆍㄱㆍㅣ", "가거"),
            ("ㄱㆍㄴ", "ㄱㆍㄴ"),
            ("ㄴㆍㅡㅣㆍ<", "뇌"),
        ];
        for (keys, text) in table {
            assert_eq!(typed(keys), text, "{keys}");
        }
    }
}
