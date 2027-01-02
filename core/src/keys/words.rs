//! 이어 적을 낱말의 제안을 고르는 데 쓰는 글쇠와 사용자의 사전, 고른 것을 줄 세우는 방법.

use super::{
    Text, hangul,
    sheet::{is_word, split_word},
};
use crate::dictionary::Entry;

/// 한 번에 제안하는 낱말의 수.
pub const SHOWN: usize = 3;

/// 낱말을 적는 중에 다음 낱말을 제안하는 가장 낮은 확률. 적던 낱말의 제안이 들어갈 자리를 쓰므로 맞을 만한 것만 낸다.
pub const LIKELY: f32 = 0.1;

/// 위쪽 줄에 제안하는 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub text: Text,
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// 적고 있는 낱말을 이것으로 바꾼다.
    Whole,
    /// 적던 낱말의 다음에 쓴다.
    Next,
    Emoji,
}

const LONGEST: usize = 160;

/// 낱말을 적으려고 누르는 글쇠. 영어의 대소문자를 구분하지 않는다.
///
/// 한글을 글쇠로 바꾸면 "바"까지 적었을 때 "받아쓰기"도 찾을 수 있다. 한글의 글쇠는 최상위 비트를 켜서 영어와 구분한다.
pub(crate) struct Strokes {
    bytes: [u8; LONGEST],
    len: usize,
}

impl Strokes {
    /// 이어진 두 글을 적는 글쇠.
    pub(crate) fn join(first: &str, second: &str) -> Option<Self> {
        let mut strokes = Self::of(first)?;
        let second = Self::of(second)?;
        second.get().iter().all(|&byte| strokes.push(byte)).then_some(strokes)
    }

    /// 너무 길면 `None`.
    pub(crate) fn of(text: &str) -> Option<Self> {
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

    pub(crate) fn get(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// 점수와 낱말. 점수가 높은 것이 앞이고, 빈 자리의 점수는 0이다.
pub(crate) type Best<'a> = [(u32, &'a str); SHOWN];

/// 제안할 낱말을 적던 글의 대문자에 맞춰 쓴다.
pub(crate) fn write(best: &Best, typed: &str, out: &mut Vec<Text>) {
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
                Text::new(str::from_utf8(&bytes[..word.len()]).ok()?)
            }
            None => Text::new(word),
        }
    }));
}

/// 정렬된 목록에서 `start`로 시작하는 것.
pub(crate) fn from<'a, 's, T>(
    list: &'a [T],
    start: &'s [u8],
    strokes: fn(&T) -> &[u8],
) -> impl Iterator<Item = &'a T> + use<'a, 's, T> {
    let first = list.partition_point(|item| strokes(item) < start);
    list[first..].iter().take_while(move |item| strokes(item).starts_with(start))
}

/// 점수가 높은 순서로 남긴다. 점수가 같으면 먼저 온 것이 앞이다. 대소문자만 다른 낱말은 점수가 높은 표기 하나만 남긴다.
pub(crate) fn rank<'a>(best: &mut Best<'a>, score: u32, word: &'a str) {
    let known = best.iter().position(|(_, other)| other.eq_ignore_ascii_case(word));
    if known.is_some_and(|i| best[i].0 >= score) {
        return;
    }
    let end = known.unwrap_or(SHOWN - 1);
    let Some(at) = best[..=end].iter().position(|(other, _)| *other < score) else { return };
    best[at..=end].rotate_right(1);
    best[at] = (score, word);
}

/// 사용자의 사전. 적는 표기의 글쇠와 넣을 낱말이고, 글쇠의 순서로 정렬되어 있다.
#[derive(Debug, Default)]
pub struct Own(pub(crate) Vec<(Vec<u8>, String)>);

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

/// `before`의 끝이 문장의 끝이라 새 문장을 적을 자리인지 여부. 빈 칸은 아니다. 거기에는 붙여넣기 버튼이 있다.
pub fn is_over(before: &str) -> bool {
    let last = before.trim_end().chars().next_back();
    last.is_some_and(|c| !is_word(c) && !",、:;-/@#&(['\"“‘「".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_sentence_starts_after_the_last_one() {
        for before in ["갔어. ", "갔어?\n", "축하해🎉 ", "갔어… ", "갔어\n안녕! "] {
            assert!(is_over(before), "{before:?}");
        }
        for before in ["", " ", "갔어 ", "갔어, ", "(", "hong@"] {
            assert!(!is_over(before), "{before:?}");
        }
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
