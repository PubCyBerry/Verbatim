//! 두벌식 한글 조합.

/// 두 글쇠로 적는 이중 모음.
const VOWEL_PAIRS: [(char, char, char); 7] = [
    ('ㅗ', 'ㅏ', 'ㅘ'),
    ('ㅗ', 'ㅐ', 'ㅙ'),
    ('ㅗ', 'ㅣ', 'ㅚ'),
    ('ㅜ', 'ㅓ', 'ㅝ'),
    ('ㅜ', 'ㅔ', 'ㅞ'),
    ('ㅜ', 'ㅣ', 'ㅟ'),
    ('ㅡ', 'ㅣ', 'ㅢ'),
];

/// 두 글쇠로 적는 겹받침.
pub const TAIL_PAIRS: [(char, char, char); 11] = [
    ('ㄱ', 'ㅅ', 'ㄳ'),
    ('ㄴ', 'ㅈ', 'ㄵ'),
    ('ㄴ', 'ㅎ', 'ㄶ'),
    ('ㄹ', 'ㄱ', 'ㄺ'),
    ('ㄹ', 'ㅁ', 'ㄻ'),
    ('ㄹ', 'ㅂ', 'ㄼ'),
    ('ㄹ', 'ㅅ', 'ㄽ'),
    ('ㄹ', 'ㅌ', 'ㄾ'),
    ('ㄹ', 'ㅍ', 'ㄿ'),
    ('ㄹ', 'ㅎ', 'ㅀ'),
    ('ㅂ', 'ㅅ', 'ㅄ'),
];

/// 유니코드의 음절이 초성과 종성을 세는 순서.
const LEADS: &str = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
const TAILS: &str = "ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ";

/// 음절의 시작과 수, 초성 하나와 중성 하나에 딸린 음절의 수.
const FIRST: u32 = 0xac00;
const SYLLABLES: u32 = 11_172;
const PER_LEAD: u32 = 588;
const PER_VOWEL: u32 = 28;

/// 조합 중인 음절 하나. 자모는 모두 호환용 자모다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hangul {
    lead: Option<char>,
    vowel: Option<char>,
    tail: Option<char>,
}

impl Hangul {
    /// 글쇠 하나를 더한다. 앞의 음절이 끝나면 그 음절을 돌려주고 새 음절을 조합한다.
    pub fn push(&mut self, jamo: char) -> Option<char> {
        let next = if is_vowel(jamo) {
            match (self.vowel, self.tail) {
                (None, _) => {
                    self.vowel = Some(jamo);
                    return None;
                }
                (Some(vowel), None) => {
                    if let Some(joined) = join(&VOWEL_PAIRS, vowel, jamo) {
                        self.vowel = Some(joined);
                        return None;
                    }
                    Self { vowel: Some(jamo), ..Self::default() }
                }
                // 받침의 마지막 자음은 이 모음의 초성이다.
                (Some(_), Some(tail)) => {
                    let (left, moved) = split(&TAIL_PAIRS, tail).map_or((None, tail), |(a, b)| (Some(a), b));
                    self.tail = left;
                    Self { lead: Some(moved), vowel: Some(jamo), tail: None }
                }
            }
        } else {
            let tail = match (self.lead, self.vowel, self.tail) {
                (Some(_), Some(_), None) => Some(jamo).filter(|&jamo| TAILS.contains(jamo)),
                (Some(_), Some(_), Some(tail)) => join(&TAIL_PAIRS, tail, jamo),
                _ => None,
            };
            if tail.is_some() {
                self.tail = tail;
                return None;
            }
            Self { lead: Some(jamo), ..Self::default() }
        };
        std::mem::replace(self, next).glyph()
    }

    /// 마지막 글쇠를 되돌린다. 조합 중인 것이 없으면 `false`.
    pub fn pop(&mut self) -> bool {
        if let Some(tail) = self.tail {
            self.tail = split(&TAIL_PAIRS, tail).map(|(first, _)| first);
        } else if let Some(vowel) = self.vowel {
            self.vowel = split(&VOWEL_PAIRS, vowel).map(|(first, _)| first);
        } else {
            return self.lead.take().is_some();
        }
        true
    }

    /// 받침이 없는 음절의 모음.
    pub fn last_vowel(&self) -> Option<char> {
        self.vowel.filter(|_| self.tail.is_none())
    }

    pub fn set_vowel(&mut self, vowel: Option<char>) {
        self.vowel = vowel;
    }

    /// 지금까지 조합한 글자. 조합 중인 것이 없으면 `None`.
    pub fn glyph(&self) -> Option<char> {
        let (Some(lead), Some(vowel)) = (self.lead, self.vowel) else { return self.lead.or(self.vowel) };
        let index = |list: &str, jamo| list.chars().position(|j| j == jamo).map(|i| i as u32);
        let tail = self.tail.map_or(Some(0), |tail| index(TAILS, tail).map(|i| i + 1))?;
        let vowel = vowel as u32 - 'ㅏ' as u32;
        char::from_u32(FIRST + index(LEADS, lead)? * PER_LEAD + vowel * PER_VOWEL + tail)
    }
}

type Pairs = [(char, char, char)];

fn join(pairs: &Pairs, a: char, b: char) -> Option<char> {
    pairs.iter().find(|pair| (pair.0, pair.1) == (a, b)).map(|pair| pair.2)
}

pub fn split(pairs: &Pairs, joined: char) -> Option<(char, char)> {
    pairs.iter().find(|pair| pair.2 == joined).map(|pair| (pair.0, pair.1))
}

fn is_vowel(jamo: char) -> bool {
    ('ㅏ'..='ㅣ').contains(&jamo)
}

/// 글쇠 하나로 적는 자모인지 여부.
pub fn is_jamo(c: char) -> bool {
    latin(c).is_some()
}

pub fn is_syllable(c: char) -> bool {
    (FIRST..FIRST + SYLLABLES).contains(&(c as u32))
}

/// shift를 누르고 적는 자모.
pub fn doubled(jamo: char) -> char {
    match jamo {
        'ㅂ' => 'ㅃ',
        'ㅈ' => 'ㅉ',
        'ㄷ' => 'ㄸ',
        'ㄱ' => 'ㄲ',
        'ㅅ' => 'ㅆ',
        'ㅐ' => 'ㅒ',
        'ㅔ' => 'ㅖ',
        other => other,
    }
}

/// 글자를 적으려고 누르는 자모를 순서대로 넘긴다. 한글이 아니면 `false`.
pub fn strokes(c: char, mut each: impl FnMut(char)) -> bool {
    let mut apart = |jamo| match split(&VOWEL_PAIRS, jamo).or_else(|| split(&TAIL_PAIRS, jamo)) {
        Some((a, b)) => {
            each(a);
            each(b);
        }
        None => each(jamo),
    };
    if !is_syllable(c) {
        let jamo = ('ㄱ'..='ㅣ').contains(&c);
        if jamo {
            apart(c);
        }
        return jamo;
    }
    let (lead, vowel, tail) = parts(c);
    [Some(lead), Some(vowel), tail].into_iter().flatten().for_each(&mut apart);
    true
}

/// 음절의 초성, 중성, 종성.
pub fn parts(syllable: char) -> (char, char, Option<char>) {
    let index = syllable as u32 - FIRST;
    let nth = |list: &str, i: u32| list.chars().nth(i as usize);
    let lead = nth(LEADS, index / PER_LEAD).unwrap_or_default();
    let vowel = char::from_u32('ㅏ' as u32 + index % PER_LEAD / PER_VOWEL).unwrap_or_default();
    (lead, vowel, (index % PER_VOWEL).checked_sub(1).and_then(|i| nth(TAILS, i)))
}

/// 두벌식에서 자모가 있는 자리의 QWERTY 글자. shift를 눌러야 하면 대문자다.
pub fn latin(jamo: char) -> Option<u8> {
    const JAMO: &str = "ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔㅁㄴㅇㄹㅎㅗㅓㅏㅣㅋㅌㅊㅍㅠㅜㅡㅃㅉㄸㄲㅆㅒㅖ";
    const KEYS: &[u8; 33] = b"qwertyuiopasdfghjklzxcvbnmQWERTOP";
    JAMO.chars().position(|j| j == jamo).map(|i| KEYS[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// QWERTY로 적은 글쇠. `<`는 지우기다.
    fn typed(keys: &str) -> String {
        let mut hangul = Hangul::default();
        let mut text = String::new();
        for key in keys.chars() {
            if key == '<' {
                if !hangul.pop() {
                    text.pop();
                }
            } else {
                let jamo = ('ㄱ'..='ㅣ').find(|&jamo| latin(jamo) == Some(key as u8)).unwrap();
                text.extend(hangul.push(jamo));
            }
        }
        text.extend(hangul.glyph());
        text
    }

    #[test]
    fn syllables_are_composed() {
        let table = [
            ("dkssudgktpdy", "안녕하세요"),
            ("rkatkgkqslek", "감사합니다"),
            // 받침이 다음 글자의 초성으로 넘어간다.
            ("rkrk", "가가"),
            ("dlTdj", "있어"),
            ("dlTj", "이써"),
            ("RkRk", "까까"),
            ("dhkd", "왕"),
            // 겹받침은 뒤의 자음만 넘어간다.
            ("ekfr", "닭"),
            ("ekfrdl", "닭이"),
            ("ekfrl", "달기"),
            ("rkqtl", "갑시"),
            ("djqtdj", "없어"),
            ("dkswdk", "앉아"),
            ("aksgdl", "많이"),
            ("sjrtdl", "넋이"),
            ("tkfadl", "삶이"),
            ("qkfqdk", "밟아"),
            ("ghfxdk", "홅아"),
            ("dmfvek", "읊다"),
            ("dlfgek", "잃다"),
            ("rhftdl", "곬이"),
            // 겹받침이 되지 않는 자음은 다음 글자다.
            ("rkrr", "각ㄱ"),
            ("rkss", "간ㄴ"),
            ("ekfrt", "닭ㅅ"),
            ("rkrtk", "각사"),
            // ㄸ, ㅃ, ㅉ는 받침이 될 수 없다.
            ("rkE", "가ㄸ"),
            ("rkQk", "가빠"),
            ("rkWk", "가짜"),
            // 이중 모음.
            ("dhk", "와"),
            ("dho", "왜"),
            ("dhl", "외"),
            ("dnj", "워"),
            ("dnp", "웨"),
            ("dnl", "위"),
            ("dml", "의"),
            ("dml<", "으"),
            ("dhkl", "와ㅣ"),
            ("dkl", "아ㅣ"),
            ("Oh", "ㅒㅗ"),
            ("dO", "얘"),
            ("dP", "예"),
            // 초성이나 중성만 적는다.
            ("zzz", "ㅋㅋㅋ"),
            ("gg", "ㅎㅎ"),
            ("rt", "ㄱㅅ"),
            ("bb", "ㅠㅠ"),
            ("hk", "ㅘ"),
            ("kr", "ㅏㄱ"),
            ("krk", "ㅏ가"),
            ("", ""),
        ];
        for (keys, text) in table {
            assert_eq!(typed(keys), text, "{keys}");
        }
    }

    #[test]
    fn deleting_undoes_one_key_at_a_time() {
        let table = [
            ("ekfr<", "달"),
            ("ekfr<<", "다"),
            ("ekfr<<<", "ㄷ"),
            ("ekfr<<<<", ""),
            ("dhks<<", "오"),
            ("dhks<<k", "와"),
            ("dlT<", "이"),
            ("RkR<<<", ""),
            // 넘어간 초성까지 지우면 앞의 글자는 그대로 남고, 그다음에는 통째로 지워진다.
            ("ekfrl<", "달ㄱ"),
            ("ekfrl<<", "달"),
            ("ekfrl<<<", ""),
            ("dkssud<<<<", ""),
            ("<<r", "ㄱ"),
        ];
        for (keys, text) in table {
            assert_eq!(typed(keys), text, "{keys}");
        }
    }

    #[test]
    fn every_syllable_is_composed_from_its_strokes() {
        for c in ('가'..='힣').chain('ㄱ'..='ㅣ') {
            let mut hangul = Hangul::default();
            let (mut keys, mut done) = (0, String::new());
            assert!(strokes(c, |jamo| {
                assert!(is_jamo(jamo), "{c} {jamo}");
                keys += 1;
                done.extend(hangul.push(jamo));
            }));
            if is_syllable(c) || is_vowel(c) || is_jamo(c) {
                assert_eq!((done.as_str(), hangul.glyph()), ("", Some(c)));
                // 지우기는 누른 횟수만큼 되돌아간다.
                assert!((0..keys).all(|_| hangul.pop()), "{c}");
            }
            assert_eq!((hangul.pop(), hangul.glyph()), (keys == 2 && !is_vowel(c) && !is_syllable(c), None), "{c}");
        }
        assert!(!strokes('a', |_| panic!()) && !strokes('漢', |_| panic!()));
    }

    #[test]
    fn a_key_after_a_syllable_and_its_deletion_change_nothing() {
        for c in '가'..='힣' {
            for jamo in ('ㄱ'..='ㅣ').filter(|&jamo| is_jamo(jamo)) {
                let mut hangul = Hangul::default();
                strokes(c, |jamo| assert_eq!(hangul.push(jamo), None));
                let before = hangul;
                if hangul.push(jamo).is_none() {
                    assert!(hangul.glyph().is_some_and(is_syllable), "{c} {jamo}");
                    assert!(hangul.pop());
                    assert_eq!(hangul, before, "{c} {jamo}");
                }
            }
        }
    }

    #[test]
    fn random_keys_never_lose_a_jamo() {
        let jamo: Vec<char> = ('ㄱ'..='ㅣ').filter(|&jamo| is_jamo(jamo)).collect();
        let mut seed = 1u32;
        for _ in 0..2000 {
            let (mut hangul, mut keys, mut text) = (Hangul::default(), String::new(), String::new());
            for _ in 0..40 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let jamo = jamo[seed as usize % jamo.len()];
                keys.push(jamo);
                text.extend(hangul.push(jamo));
            }
            text.extend(hangul.glyph());
            let mut again = String::new();
            text.chars().for_each(|c| assert!(strokes(c, |jamo| again.push(jamo))));
            assert_eq!(again, keys, "{text}");
        }
    }
}
