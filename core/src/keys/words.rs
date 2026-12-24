//! 이어 적을 낱말의 제안. 사용자의 사전과 이 기기에서 적은 글에서 배우고, 모자라면 앱에 든 낱말 목록에서 채운다.

use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState};

use serde::{Deserialize, Serialize};

use super::{Text, hangul, lexicon, sheet::split_word};
use crate::dictionary::Entry;

/// 한 번에 제안하는 낱말의 수.
pub const SHOWN: usize = 3;

/// 배우는 낱말의 수. 넘으면 적게 쓴 것부터 버린다.
const MOST: usize = 4000;
/// 가득 찼을 때 한 번에 버리는 수.
const DROPPED: usize = MOST / 8;
/// 한 낱말의 뒤에 이어지는 낱말의 수.
const FOLLOWERS: usize = 4;
/// 손으로 적은 낱말은 두 번 적어야 제안한다. 잘못 적은 낱말이 제안되지 않게 한다.
const TRUSTED: u16 = 2;
/// 받아쓴 글은 맞춤법에 맞으므로 한 번만 나와도 제안한다.
pub const SPOKEN: u16 = 2;
pub const TYPED: u16 = 1;
/// 사전에 있는 낱말에 더하는 점수.
const OWN: u32 = 8;
/// 앞의 낱말에 이어 적은 횟수에 곱하는 점수.
const FOLLOWED: u32 = 6;

const LONGEST: usize = 160;

/// 낱말을 적으려고 누르는 글쇠. 영어의 대소문자를 구분하지 않는다.
///
/// 한글을 글쇠로 바꾸면 "바"까지 적었을 때 "받아쓰기"도 찾을 수 있다. 한글의 글쇠는 최상위 비트를 켜서 영어와 구분한다.
pub(super) struct Strokes {
    bytes: [u8; LONGEST],
    len: usize,
}

impl Strokes {
    /// 이어진 두 글을 적는 글쇠.
    pub(super) fn join(first: &str, second: &str) -> Option<Self> {
        let mut strokes = Self::of(first)?;
        let second = Self::of(second)?;
        second.get().iter().all(|&byte| strokes.push(byte)).then_some(strokes)
    }

    /// 너무 길면 `None`.
    pub(super) fn of(text: &str) -> Option<Self> {
        let mut strokes = Self { bytes: [0; LONGEST], len: 0 };
        let mut fits = true;
        for c in text.chars() {
            let hangul = hangul::strokes(c, |jamo| {
                fits &= strokes.push(hangul::latin(jamo).unwrap_or_default() | 0x80);
            });
            if !hangul {
                let c = c.to_lowercase().next().unwrap_or(c);
                let mut bytes = [0; 4];
                // UTF-8에 없는 바이트를 앞에 두어 한글의 글쇠와 겹치지 않게 한다.
                fits &= c.is_ascii() || strokes.push(0xff);
                fits &= c.encode_utf8(&mut bytes).bytes().all(|byte| strokes.push(byte));
            }
        }
        fits.then_some(strokes)
    }

    fn push(&mut self, byte: u8) -> bool {
        let Some(slot) = self.bytes.get_mut(self.len) else { return false };
        *slot = byte;
        self.len += 1;
        true
    }

    pub(super) fn get(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Word {
    word: String,
    count: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    next: Vec<(String, u16)>,
    #[serde(skip)]
    strokes: Vec<u8>,
}

/// 배운 낱말.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Words {
    /// 글쇠의 순서로 정렬되어 있다.
    list: Vec<Word>,
    /// 손으로 한 번만 적은 표기의 해시. 오래된 것부터. 대소문자만 달라도 다른 표기다.
    ///
    /// 일반 입력란에 적은 비밀번호가 글자로 남지 않도록, 같은 표기를 다른 때에 다시 적을 때까지 글자를 두지 않는다.
    once: Vec<u64>,
    /// `once` 가운데 지금 입력란에서 적은 것. 지우고 다시 적은 비밀번호나 "horse.horse" 같은 비밀번호를 두 번 적은 것으로 세지 않게
    /// 한다.
    #[serde(skip)]
    here: Vec<u64>,
    /// 앱에 든 낱말 목록에서 제안하지 않을 낱말. 사용자가 제안을 길게 눌러 지운 것이다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    hidden: Vec<String>,
    /// 해시에 섞는 값. 설치마다 다르다. 아직 정하지 않았으면 0이다.
    salt: u64,
}

impl Words {
    /// 저장된 것을 읽은 뒤에 글쇠를 다시 계산한다.
    pub fn fit(&mut self) {
        self.list.retain_mut(|word| {
            let strokes = Strokes::of(&word.word).filter(|_| Text::new(&word.word).is_some());
            word.strokes = strokes.as_ref().map(|strokes| strokes.get().to_vec()).unwrap_or_default();
            !word.strokes.is_empty()
        });
        self.list.sort_by(|a, b| a.strokes.cmp(&b.strokes));
        self.list.dedup_by(|a, b| a.strokes == b.strokes);
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.once.is_empty() && self.hidden.is_empty()
    }

    /// 입력란을 떠났다. 같은 표기를 다음에 적으면 두 번째로 센다.
    pub fn leave(&mut self) {
        self.here.clear();
    }

    fn find(&self, strokes: &[u8]) -> Result<usize, usize> {
        self.list.binary_search_by(|word| word.strokes.as_slice().cmp(strokes))
    }

    /// 손으로 처음 적은 표기면 해시를 남기고 `false`를, 두 번째면 해시를 지우고 `true`를 돌려준다.
    fn seen(&mut self, word: &str) -> bool {
        if self.here.contains(&self.hash(word.as_bytes())) {
            return false;
        }
        if self.take_once(word) {
            return true;
        }
        while self.salt == 0 {
            self.salt = RandomState::new().build_hasher().finish();
        }
        let hash = self.hash(word.as_bytes());
        for hashes in [&mut self.once, &mut self.here] {
            if hashes.len() == MOST {
                hashes.remove(0);
            }
            hashes.push(hash);
        }
        false
    }

    /// 이 표기의 해시가 있으면 지우고 `true`를 돌려준다.
    fn take_once(&mut self, word: &str) -> bool {
        let hash = self.hash(word.as_bytes());
        let seen = self.once.iter().position(|&other| other == hash);
        seen.map(|i| self.once.remove(i)).is_some()
    }

    fn hash(&self, bytes: &[u8]) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.salt.hash(&mut hasher);
        bytes.hash(&mut hasher);
        hasher.finish()
    }

    /// 낱말 하나를 배운다. `exact`가 아니면 이미 배운 표기를 바꾸지 않는다.
    ///
    /// 낱말을 글자로 두었으면 `true`를 돌려준다. 손으로 처음 적은 표기는 해시만 남긴다.
    pub fn learn(&mut self, word: &str, previous: &str, weight: u16, exact: bool) -> bool {
        if !learnable(word) {
            return false;
        }
        let Some(strokes) = Strokes::of(word) else { return false };
        let at = match self.find(strokes.get()) {
            Ok(at) => {
                self.list[at].count = self.list[at].count.saturating_add(weight);
                if exact && self.list[at].word != word && self.seen(word) {
                    self.respell(at, word);
                }
                at
            }
            Err(_) => {
                let count = if weight >= TRUSTED {
                    self.take_once(word);
                    weight
                } else if self.seen(word) {
                    TRUSTED
                } else {
                    return false;
                };
                self.make_room();
                let at = self.find(strokes.get()).unwrap_or_else(|at| at);
                let strokes = strokes.get().to_vec();
                self.list.insert(at, Word { word: word.to_owned(), count, next: Vec::new(), strokes });
                at
            }
        };
        let previous = Strokes::of(previous).filter(|strokes| strokes.len > 0);
        if let Some(Ok(i)) = previous.map(|strokes| self.find(strokes.get())) {
            // 방금 적은 표기가 아니라 배운 표기를 잇는다. 처음 적은 표기가 여기에 글자로 남지 않게 한다.
            let word = std::mem::take(&mut self.list[at].word);
            follow(&mut self.list[i].next, &word);
            self.list[at].word = word;
        }
        true
    }

    /// 배운 낱말의 표기를 바꾼다. 다른 낱말에 이어지는 것도 함께 바꾼다.
    fn respell(&mut self, at: usize, word: &str) {
        let old = std::mem::replace(&mut self.list[at].word, word.to_owned());
        for (next, _) in self.list.iter_mut().flat_map(|known| &mut known.next).filter(|(next, _)| *next == old) {
            word.clone_into(next);
        }
    }

    /// 가득 차면 적게 쓴 낱말을 한꺼번에 버린다. 오래전에 많이 쓴 낱말이 계속 남지 않도록 횟수도 줄인다.
    fn make_room(&mut self) {
        if self.list.len() < MOST {
            return;
        }
        // 횟수가 같은 낱말은 해시의 순서로 버린다. 글쇠의 순서로 버리면 앞쪽의 글자로 시작하는 낱말만 없어진다.
        let rank = |words: &Self, word: &Word| (word.count, words.hash(&word.strokes));
        let mut ranks: Vec<_> = self.list.iter().map(|word| rank(self, word)).collect();
        let (_, &mut last, _) = ranks.select_nth_unstable(DROPPED);
        let mut list = std::mem::take(&mut self.list);
        list.retain(|word| rank(self, word) >= last);
        list.iter_mut().for_each(|word| word.count -= word.count / 4);
        self.list = list;
    }

    /// 낱말을 잊는다. 제안은 적던 글에 맞춰 대문자로 바뀌므로, 대소문자가 달라도 같은 낱말로 본다.
    pub fn forget(&mut self, word: &str) {
        self.take_once(word);
        let Some(strokes) = Strokes::of(word) else { return };
        let same = |other: &str| Strokes::of(other).is_some_and(|other| other.get() == strokes.get());
        self.list.retain(|known| known.strokes != strokes.get());
        self.list.iter_mut().for_each(|known| known.next.retain(|(next, _)| !same(next)));
        // 앱에 든 목록은 바꿀 수 없으므로 지운 것을 따로 적어 둔다.
        let listed = lexicon::starting(strokes.get()).next().map(|(listed, _)| listed).filter(|listed| same(listed));
        if let Some(listed) = listed.filter(|listed| !self.hidden.iter().any(|hidden| hidden == listed)) {
            self.hidden.push(listed.to_owned());
        }
    }

    /// 받아쓴 글의 낱말을 모두 배운다.
    pub fn read<'a>(&mut self, text: &'a str) {
        let bare = |piece: &'a str| piece.trim_matches(|c: char| !c.is_alphanumeric());
        let mut previous = "";
        let mut pieces = text.split_whitespace().peekable();
        let mut after_number = false;
        while let Some(piece) = pieces.next() {
            let word = bare(piece);
            // "이사 오구"처럼 띄어 적은 번호는 조각마다 낱말로 보일 수 있다.
            let number = is_number(word);
            let split = after_number && starts_number(word)
                || number && pieces.peek().is_some_and(|next| starts_number(bare(next)));
            after_number = number;
            if !split {
                self.learn(word, previous, SPOKEN, false);
            }
            // 문장 부호 뒤의 낱말은 이어진 것으로 보지 않는다.
            previous = if piece.ends_with(word) { word } else { "" };
        }
    }

    /// `typed`로 시작하는 낱말. `typed`가 비었으면 `previous`에 이어 적던 낱말이다. 가장 알맞은 것이 처음이다.
    ///
    /// 사전의 낱말과 배운 낱말이 먼저고, 남는 자리를 앱에 든 목록에서 자주 쓰는 순서로 채운다.
    pub fn suggest(&self, own: &Own, typed: &str, previous: &str, out: &mut Vec<Text>) {
        let mut best = self.known(own, typed, previous);
        self.fill(&mut best, typed);
        write(&best, typed, out);
    }

    /// 앱에 든 목록에서 남는 자리를 채운다.
    fn fill<'a>(&'a self, best: &mut Best<'a>, typed: &str) {
        let Some(strokes) = Strokes::of(typed).filter(|strokes| strokes.len > 0) else { return };
        let filled = best.iter().take_while(|(score, _)| *score > 0).count();
        if filled == SHOWN {
            return;
        }
        let same = |a: &str, b: &str| a == b || a.is_ascii() && a.eq_ignore_ascii_case(b);
        let mut listed: Best = [(0, ""); SHOWN];
        for (word, level) in lexicon::starting(strokes.get()) {
            let shown = best[..filled].iter().any(|(_, known)| same(known, word));
            if word != typed && !shown && !self.hidden.iter().any(|hidden| hidden == word) {
                rank(&mut listed, u32::from(level) + 1, word);
            }
        }
        best[filled..].copy_from_slice(&listed[..SHOWN - filled]);
    }

    /// 사전의 낱말과 배운 낱말 가운데 알맞은 것.
    fn known<'a>(&'a self, own: &'a Own, typed: &str, previous: &str) -> Best<'a> {
        let mut best: Best = [(0, ""); SHOWN];
        let previous = Strokes::of(previous).filter(|strokes| strokes.len > 0);
        let next = previous.and_then(|strokes| self.find(strokes.get()).ok()).map_or(&[][..], |i| &self.list[i].next);
        if typed.is_empty() {
            next.iter().filter(|(_, count)| *count >= TRUSTED).for_each(|(word, count)| {
                rank(&mut best, (*count).into(), word);
            });
        } else if let Some(strokes) = Strokes::of(typed) {
            let start = strokes.get();
            let after = |word: &str| next.iter().find(|(next, _)| next == word).map_or(0, |(_, count)| *count);
            for (form, word) in from(&own.0, start, |(form, _)| form) {
                if form.starts_with(start) && word != typed {
                    let known = self.find(form).map_or(0, |i| self.list[i].count);
                    rank(&mut best, OWN + u32::from(known) + FOLLOWED * u32::from(after(word)), word);
                }
            }
            for known in from(&self.list, start, |word| &word.strokes) {
                if known.count >= TRUSTED && known.word != typed {
                    let score = u32::from(known.count) + FOLLOWED * u32::from(after(&known.word));
                    rank(&mut best, score, &known.word);
                }
            }
        }
        best
    }
}

/// 점수와 낱말. 점수가 높은 것이 앞이고, 빈 자리의 점수는 0이다.
type Best<'a> = [(u32, &'a str); SHOWN];

/// 제안할 낱말을 적던 글의 대문자에 맞춰 쓴다.
fn write(best: &Best, typed: &str, out: &mut Vec<Text>) {
    out.clear();
    let capital = typed.chars().next().is_some_and(char::is_uppercase);
    out.extend(best.iter().filter(|(score, _)| *score > 0).filter_map(|(_, word)| {
        let mut chars = word.chars();
        match chars.next().filter(|first| capital && first.is_ascii_lowercase()) {
            Some(first) => {
                let mut bytes = [0; Text::MAX];
                let word = word.as_bytes();
                bytes.get_mut(..word.len())?.copy_from_slice(word);
                bytes[0] = first.to_ascii_uppercase() as u8;
                Text::new(str::from_utf8(&bytes[..word.len()]).ok()?).filter(|word| **word != *typed)
            }
            None => Text::new(word),
        }
    }));
}

/// 정렬된 목록에서 `start`로 시작하는 것.
fn from<'a, 's, T>(
    list: &'a [T],
    start: &'s [u8],
    strokes: fn(&T) -> &[u8],
) -> impl Iterator<Item = &'a T> + use<'a, 's, T> {
    let first = list.partition_point(|item| strokes(item) < start);
    list[first..].iter().take_while(move |item| strokes(item).starts_with(start))
}

/// 점수가 높은 순서로 남긴다. 점수가 같으면 먼저 온 것이 앞이다.
fn rank<'a>(best: &mut Best<'a>, score: u32, word: &'a str) {
    let known = best.iter().position(|(_, other)| *other == word);
    if known.is_some_and(|i| best[i].0 >= score) {
        return;
    }
    let end = known.unwrap_or(SHOWN - 1);
    let Some(at) = best[..=end].iter().position(|(other, _)| *other < score) else { return };
    best[at..=end].rotate_right(1);
    best[at] = (score, word);
}

fn follow(next: &mut Vec<(String, u16)>, word: &str) {
    if let Some((_, count)) = next.iter_mut().find(|(known, _)| known == word) {
        *count = count.saturating_add(1);
    } else if next.len() < FOLLOWERS {
        next.push((word.to_owned(), 1));
    } else if let Some(least) = next.iter_mut().min_by_key(|(_, count)| *count) {
        // 오래 쓰지 않은 낱말이 자리를 계속 차지하지 않게 한다.
        if least.1 > 1 { least.1 -= 1 } else { *least = (word.to_owned(), 1) }
    }
}

/// 숫자이거나 숫자를 하나씩 한글로 읽은 글자인지 여부.
fn is_digit(c: char) -> bool {
    c.is_numeric() || "영공일이삼사오육륙칠팔구".contains(c)
}

fn is_number(word: &str) -> bool {
    !word.is_empty() && word.chars().all(is_digit)
}

/// 숫자로 시작하는 말인지 여부. "칠팔입니다"처럼 뒤에 다른 말이 붙은 것도 해당한다.
fn starts_number(word: &str) -> bool {
    is_number(word) || word.chars().take(2).filter(|&c| is_digit(c)).count() == 2
}

/// 배워도 되는 낱말인지 여부. 숫자가 있거나 숫자를 읽은 말이면 전화번호나 인증 번호일 수 있어 배우지 않는다.
fn learnable(word: &str) -> bool {
    let letters = word.chars().all(|c| hangul::is_syllable(c) || (c.is_alphabetic() && !is_jamo(c)) || c == '\'');
    // "사이"나 "이사"처럼 짧은 것은 낱말일 때가 많다.
    let number = word.split(|c| !is_digit(c)).any(|digits| digits.chars().nth(2).is_some());
    letters && !number && word.chars().nth(1).is_some() && Text::new(word).is_some()
}

fn is_jamo(c: char) -> bool {
    ('\u{3131}'..='\u{318e}').contains(&c)
}

/// 사용자의 사전. 적는 표기의 글쇠와 넣을 낱말이고, 글쇠의 순서로 정렬되어 있다.
#[derive(Debug, Default)]
pub struct Own(Vec<(Vec<u8>, String)>);

impl Own {
    pub fn new(entries: &[Entry]) -> Self {
        let forms = |entry: &Entry| {
            let word = entry.word.trim().to_owned();
            let form = |form: &str| Some((Strokes::of(form.trim())?.get().to_vec(), word.clone()));
            let forms = entry.heard.iter().map(String::as_str).chain([entry.word.as_str()]).filter_map(form);
            forms.filter(|(form, word)| !form.is_empty() && Text::new(word).is_some()).collect::<Vec<_>>()
        };
        let mut list: Vec<_> = entries.iter().flat_map(forms).collect();
        list.sort();
        Self(list)
    }
}

/// 커서 앞의 글에서 적고 있는 낱말과 그 앞의 낱말. 사이에 문장 부호나 줄바꿈이 있으면 앞의 낱말은 비어 있다.
pub fn last_words(before: &str) -> (&str, &str) {
    let (head, word) = split_word(before);
    let left = head.trim_end_matches(' ');
    let previous = if left.len() < head.len() { split_word(left).1 } else { "" };
    (previous, word)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 앱에 든 목록을 뺀 제안.
    fn suggested(words: &Words, own: &Own, typed: &str, previous: &str) -> Vec<String> {
        let mut out = Vec::new();
        write(&words.known(own, typed, previous), typed, &mut out);
        out.iter().map(|text| text.to_string()).collect()
    }

    fn filled(words: &Words, typed: &str) -> Vec<String> {
        let mut out = Vec::new();
        words.suggest(&Own::default(), typed, "", &mut out);
        out.iter().map(|text| text.to_string()).collect()
    }

    #[test]
    fn a_new_keyboard_suggests_common_words() {
        let new = Words::default();
        assert!(filled(&new, "안").contains(&"안녕하세요".to_owned()), "{:?}", filled(&new, "안"));
        assert_eq!(filled(&new, "ㅇ").len(), SHOWN);
        assert!(filled(&new, "감사").contains(&"감사합니다".to_owned()));
        assert!(filled(&new, "Th").contains(&"The".to_owned()));
        assert!(filled(&new, "mond").contains(&"Monday".to_owned()));
        // 적은 것이 없으면 무엇을 적을지 짐작하지 않는다.
        assert!(filled(&new, "").is_empty());
        // 다 적은 낱말은 제안하지 않는다.
        assert!(!filled(&new, "안녕하세요").contains(&"안녕하세요".to_owned()));
    }

    #[test]
    fn learned_words_come_before_the_list() {
        let words = read("안경집 The");
        assert_eq!(filled(&words, "안")[0], "안경집");
        // 배운 낱말과 대소문자만 다른 것을 거듭 제안하지 않는다.
        let the = filled(&words, "th");
        assert_eq!((the[0].as_str(), the.iter().filter(|word| word.eq_ignore_ascii_case("the")).count()), ("The", 1));
    }

    #[test]
    fn a_listed_word_can_be_hidden() {
        let mut words = Words::default();
        words.forget("안녕하세요");
        words.forget("Monday");
        words.forget("Monday");
        assert_eq!(words.hidden, ["안녕하세요", "Monday"]);
        let mut words: Words = serde_json::from_str(&serde_json::to_string(&words).unwrap()).unwrap();
        words.fit();
        assert!(!words.is_empty());
        assert!(!filled(&words, "안녕").contains(&"안녕하세요".to_owned()));
        assert!(!filled(&words, "mond").contains(&"Monday".to_owned()));
        // 다시 두 번 적으면 배운 낱말로 제안한다.
        words.read("안녕하세요");
        assert_eq!(filled(&words, "안녕")[0], "안녕하세요");
    }

    fn read(text: &str) -> Words {
        let mut words = Words::default();
        words.read(text);
        words
    }

    #[test]
    fn a_word_is_found_from_any_stroke_of_it() {
        let words = read("받아쓰기 방법");
        let none = Own::default();
        for typed in ["ㅂ", "바", "받", "받아", "받아ㅆ", "받아쓰", "받아쓱"] {
            assert!(suggested(&words, &none, typed, "").contains(&"받아쓰기".to_owned()), "{typed}");
        }
        assert_eq!(suggested(&words, &none, "방", ""), ["방법"]);
        for typed in ["ㅃ", "반", "받아쓰기", "받아쓰기를", "q"] {
            assert!(suggested(&words, &none, typed, "").is_empty(), "{typed}");
        }
        // 이중 모음은 첫 모음까지 적었을 때도 찾는다.
        assert_eq!(suggested(&read("와이파이"), &none, "오", ""), ["와이파이"]);
    }

    #[test]
    fn the_words_used_most_come_first() {
        let words = read("회의 회사 회사 회사 회원 회원 회식");
        assert_eq!(suggested(&words, &Own::default(), "회", ""), ["회사", "회원", "회의"]);
    }

    #[test]
    fn a_typed_word_is_suggested_from_the_second_time() {
        let mut words = Words::default();
        words.learn("안녕하세요", "", TYPED, true);
        assert!(suggested(&words, &Own::default(), "안", "").is_empty());
        words.leave();
        words.learn("안녕하세요", "", TYPED, true);
        assert_eq!(suggested(&words, &Own::default(), "안", ""), ["안녕하세요"]);
        words.forget("안녕하세요");
        assert!(words.list.is_empty() && words.once.is_empty());
    }

    #[test]
    fn a_word_typed_once_leaves_only_a_hash() {
        let mut words = read("좋은 아침");
        let before = words.list.clone();
        assert!(!words.learn("hunter", "좋은", TYPED, true));
        assert_eq!((&words.list, words.once.len()), (&before, 1));
        // 같은 낱말도 설치마다 해시가 다르다.
        let mut other = Words::default();
        other.learn("hunter", "", TYPED, true);
        assert_ne!(words.once, other.once);
        // 저장했다가 읽어도 두 번째로 적은 것을 안다.
        let mut words: Words = serde_json::from_str(&serde_json::to_string(&words).unwrap()).unwrap();
        words.fit();
        assert!(words.learn("hunter", "", TYPED, true));
        assert_eq!((suggested(&words, &Own::default(), "hu", "").len(), words.once.len()), (1, 0));
        // 받아쓴 낱말은 바로 글자로 두고 해시는 지운다.
        other.read("hunter");
        assert_eq!((other.list.len(), other.once.len()), (1, 0));
        // 잊은 낱말은 처음 적는 것으로 본다.
        words.learn("secret", "", TYPED, true);
        words.forget("secret");
        assert!(!words.learn("secret", "", TYPED, true));
        for i in 0..MOST + 5 {
            words.learn(&format!("낱말{}", char::from_u32('가' as u32 + i as u32).unwrap()), "", TYPED, true);
        }
        assert_eq!(words.once.len(), MOST);
    }

    #[test]
    fn a_spelling_typed_once_is_not_kept() {
        let json = |words: &Words| serde_json::to_string(words).unwrap();
        // 배운 낱말과 대소문자만 다르다. 앞 낱말에 이어지는 낱말로도 남지 않는다.
        let mut words = read("the hunter");
        assert!(words.learn("HunTer", "the", TYPED, true));
        assert!(!json(&words).contains("HunTer"), "{}", json(&words));
        assert_eq!(suggested(&words, &Own::default(), "", "the"), ["hunter"]);
        // 같은 표기를 두 번 적으면 그 표기로 제안한다.
        words.leave();
        words.learn("HunTer", "the", TYPED, true);
        assert_eq!(suggested(&words, &Own::default(), "hu", ""), ["HunTer"]);
        assert_eq!(suggested(&words, &Own::default(), "", "the"), ["HunTer"]);
        assert!(!json(&words).contains("hunter"));

        // 다른 표기를 한 번 적은 것은 같은 낱말을 적은 것으로 세지 않는다.
        let mut words = Words::default();
        words.learn("hunter", "", TYPED, true);
        assert!(!words.learn("HunTer", "", TYPED, true));
        assert!(words.list.is_empty());
        words.leave();
        assert!(words.learn("hunter", "", TYPED, true));
        assert_eq!((words.list[0].word.as_str(), words.once.len()), ("hunter", 1));
    }

    #[test]
    fn a_word_is_forgotten_in_any_spelling() {
        let mut words = read("say hello say hello");
        assert_eq!(suggested(&words, &Own::default(), "He", ""), ["Hello"]);
        words.forget("Hello");
        assert!(suggested(&words, &Own::default(), "he", "").is_empty());
        assert!(suggested(&words, &Own::default(), "", "say").is_empty());
    }

    #[test]
    fn the_next_word_follows_the_previous_one() {
        let words = read("좋은 아침 좋은 아침 좋은 저녁. 좋은 아이디어 아이디어 아이디어");
        let none = Own::default();
        assert_eq!(suggested(&words, &none, "", "좋은"), ["아침"]);
        assert_eq!(suggested(&words, &none, "아", ""), ["아이디어", "아침"]);
        assert_eq!(suggested(&words, &none, "아", "좋은"), ["아침", "아이디어"]);
        // 마침표를 건너 이어지지 않는다.
        assert!(suggested(&words, &none, "", "저녁").is_empty());
    }

    #[test]
    fn the_dictionary_is_suggested_from_its_other_spellings() {
        let entry = |word: &str, heard: &[&str]| Entry {
            word: word.to_owned(),
            heard: heard.iter().map(|&h| h.to_owned()).collect(),
        };
        let own = Own::new(&[entry("Hexagon", &["헥사곤"]), entry("글렌 쿠싱", &[]), entry("", &[""])]);
        let words = Words::default();
        assert_eq!(suggested(&words, &own, "헥사", ""), ["Hexagon"]);
        assert_eq!(suggested(&words, &own, "hex", ""), ["Hexagon"]);
        assert_eq!(suggested(&words, &own, "글", ""), ["글렌 쿠싱"]);
    }

    #[test]
    fn capitals_follow_what_is_typed() {
        let words = read("hello Hexagon");
        assert_eq!(suggested(&words, &Own::default(), "He", "")[0], "Hello");
        assert_eq!(suggested(&words, &Own::default(), "he", ""), ["hello", "Hexagon"]);
        assert!(suggested(&words, &Own::default(), "Hello", "").is_empty());
    }

    #[test]
    fn numbers_and_loose_jamo_are_not_learned() {
        assert_eq!(read("010-1234-5678 a1b2 ㅋㅋㅋ 수 http://a.b/c x"), Words::default());
        assert_eq!(read(&"가".repeat(30)), Words::default());
    }

    #[test]
    fn numbers_read_aloud_are_not_learned() {
        for text in [
            "공일공 일이삼사 오육칠팔",
            "인증번호는 이사 구이 일삼.",
            "일이삼사오육",
            "사이 이사, 오이",
            "공일공이고 오육 칠팔입니다",
        ] {
            let words = read(text);
            assert!(words.list.iter().all(|word| word.word == "인증번호는"), "{text} {words:?}");
        }
        let words = read("우리 사이 오이 이사 준비");
        assert!(words.find(Strokes::of("사이").unwrap().get()).is_err());
        assert_eq!(read("우리 사이에 이사 준비").list.len(), 4);
    }

    #[test]
    fn rare_words_make_room() {
        let name = |i: usize| {
            [i / 676, i / 26 % 26, i % 26].map(|n| char::from(b'a' + n as u8)).iter().collect::<String>() + "x"
        };
        let mut words = Words::default();
        for _ in 0..9 {
            words.learn("자주", "", TYPED, true);
            words.leave();
        }
        for i in 0..MOST * 2 {
            words.learn(&name(i), "", SPOKEN, true);
        }
        assert!(words.list.len() <= MOST);
        assert_eq!(suggested(&words, &Own::default(), "자", ""), ["자주"]);
        assert!(words.list.is_sorted_by(|a, b| a.strokes < b.strokes));
    }

    #[test]
    fn words_are_restored_from_json() {
        let words = read("좋은 아침 Good 좋은 아침");
        let mut restored: Words = serde_json::from_str(&serde_json::to_string(&words).unwrap()).unwrap();
        restored.fit();
        assert_eq!(restored, words);
    }

    #[test]
    fn the_last_two_words_are_read() {
        let table = [
            ("", ("", "")),
            ("좋은", ("", "좋은")),
            ("좋은 ", ("좋은", "")),
            ("참 좋은 아", ("좋은", "아")),
            ("좋은. 아", ("", "아")),
            ("좋은\n아", ("", "아")),
            ("(아", ("", "아")),
        ];
        for (before, words) in table {
            assert_eq!(last_words(before), words, "{before:?}");
        }
    }
}
