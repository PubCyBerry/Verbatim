//! 고칠 글에서 말한 것을 찾는다.

use std::ops::Range;

use crate::refine::{
    Rules, refine,
    value::{counted, is_sino, native, split_unit, values},
    words::{attaches, fit_josa, is_hangul, is_josas},
};

/// 찾은 말에 이어 쓴 말로 받아들일 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tail {
    /// 명사에 붙는 말. "회의가", "회의였어요", "회의해요"
    Any,
    /// 조사. 명사와 함께 뺄 수 있다.
    Josa,
}

/// 명사에 붙어 서술어를 만드는 말의 첫 글자와, 명사에 붙는 접미사.
const NOUN_TAILS: [&str; 12] = ["하", "해", "했", "합", "할", "한", "되", "돼", "됐", "된", "들", "님"];

/// 받아쓴 글처럼 적은 말. "세 시"는 "3시", "에스에스엘"은 "SSL"이 된다. 대소문자만 달라지는 것은 그대로 둔다.
pub fn noted(text: &str) -> String {
    let rules = Rules { notation: true, ..Rules::NONE };
    let written = refine(text, &[], Some("ko"), rules).text;
    if written.to_lowercase() == text.to_lowercase() { text.to_owned() } else { written }
}

fn has_digit(text: &str) -> bool {
    text.contains(|c: char| c.is_ascii_digit())
}

/// 글의 `place`에 적힌 표기에 맞춰 적은 `text`. `said`는 `place`를 찾은 말이고, 글자가 같으면 말한 대로 적는다.
pub fn written(text: &str, said: &str, place: &str) -> String {
    if place == said && !has_digit(place) {
        return text.to_owned();
    }
    let noted = noted(text);
    // 혼자 있는 "네 개"는 숫자로 적지 않는다. 바꿀 자리가 숫자면 숫자로 적는다.
    if has_digit(&noted) || !has_digit(place) { noted } else { counted(text).unwrap_or(noted) }
}

/// 띄어쓰기, 문장 부호, 대소문자, 숫자와 약어의 표기가 달라도 같은 글자.
fn key(text: &str) -> String {
    let noted = noted(text);
    let text = if has_digit(&noted) { noted } else { counted(text).unwrap_or(noted) };
    let chars: Vec<char> = text.chars().collect();
    let digit = |at: Option<usize>| at.and_then(|at| chars.get(at)).is_some_and(char::is_ascii_digit);
    let kept = |(at, &c): (usize, &char)| {
        // "3.5"와 "35"는 다르다.
        let point = c == '.' && digit(at.checked_sub(1)) && digit(Some(at + 1));
        (c.is_alphanumeric() || point || matches!(c, '%' | '-' | '+')).then_some(c)
    };
    chars.iter().enumerate().filter_map(kept).flat_map(char::to_lowercase).collect()
}

/// 두 글자의 사이에서 낱말이 나뉠 수 있는지 여부. 띄어 쓰지 않는 글자는 어디에서나 나뉜다.
///
/// 숫자 뒤의 한글은 "1만", "15일"처럼 그 수에 붙은 말이므로 나뉘지 않는다.
fn parts(left: char, right: char) -> bool {
    let kind = |c: char| match c {
        c if is_hangul(c) => 1,
        c if c.is_ascii_digit() => 2,
        c if c.is_alphabetic() && c < '\u{2e80}' => 3,
        _ => 0,
    };
    kind(left) == 0 || kind(left) != kind(right) && (kind(left), kind(right)) != (2, 1)
}

/// 앞에서부터 이어진 글자. 부호나 공백에서 끝난다.
fn word(text: &str) -> &str {
    &text[..text.find(|c: char| !c.is_alphanumeric()).unwrap_or(text.len())]
}

/// `place`가 앞의 수에 이어진 말인지 여부. "1만 5천 원"의 "5천 원"과 "두 개"의 "개"는 따로 쓰인 말이 아니다.
fn counts_on(before: &str, place: &str) -> bool {
    let Some(last) = before.strip_suffix(' ').and_then(|before| before.split_whitespace().next_back()) else {
        return false;
    };
    let digits = last.starts_with(|c: char| c.is_ascii_digit()) && !last.ends_with(|c: char| !c.is_alphanumeric());
    let spoken = last.chars().all(is_sino);
    let large = last.ends_with(['만', '억', '조', '천']) && (digits || spoken);
    let number =
        last.chars().all(|c| c.is_ascii_digit()) || spoken || native(last).is_some_and(|(_, rest)| rest.is_empty());
    let first = place.chars().next();
    let amount = first.is_some_and(|c| c.is_ascii_digit() || is_sino(c)) && !values(place).is_empty();
    large && amount || number && split_unit(place).is_some_and(|(_, josa)| josa.is_empty())
}

/// `text`의 `range`가 낱말의 처음에서 시작하고, 그 뒤에는 `tail`만 붙어 있는지 여부.
fn fits(text: &str, range: &Range<usize>, tail: Tail) -> bool {
    let (Some(first), Some(last)) = (text[range.clone()].chars().next(), text[range.clone()].chars().last()) else {
        return false;
    };
    let starts = text[..range.start].chars().last().is_none_or(|before| parts(before, first));
    if counts_on(&text[..range.start], &text[range.clone()]) {
        return false;
    }
    let (place, rest) = (&text[range.clone()], word(&text[range.end..]));
    let ends = match rest.chars().next() {
        None => true,
        Some(next) if !is_hangul(next) => parts(last, next),
        Some(_) if tail == Tail::Josa => is_josas(rest) && fit_josa(place, rest).is_none_or(|fitted| fitted == rest),
        // "원하는"의 "원"처럼 한 글자는 다른 낱말의 처음일 때가 많다.
        Some(_) if NOUN_TAILS.iter().any(|start| rest.starts_with(start)) => place.chars().count() > 1,
        Some(_) => attaches(place, rest, values(place).last().is_some_and(|(_, value)| value.end == place.len())),
    };
    starts && ends
}

/// `phrase`가 있는 곳을 모두 찾는다. 같은 글자가 없으면 띄어쓰기와 숫자의 표기만 다른 것을 찾는다.
pub fn find(text: &str, phrase: &str, tail: Tail) -> Vec<Range<usize>> {
    if phrase.is_empty() {
        return Vec::new();
    }
    let same = text.match_indices(phrase).map(|(at, _)| at..at + phrase.len());
    let same: Vec<_> = same.filter(|range| fits(text, range, tail)).collect();
    if same.is_empty() { alike(text, phrase, tail) } else { same }
}

fn alike(text: &str, phrase: &str, tail: Tail) -> Vec<Range<usize>> {
    let wanted = key(phrase);
    let words: Vec<Range<usize>> = text
        .split_whitespace()
        .map(|word| word.as_ptr() as usize - text.as_ptr() as usize)
        .zip(text.split_whitespace())
        .map(|(at, word)| {
            let start = word.find(char::is_alphanumeric).unwrap_or(0);
            at + start..at + word.len()
        })
        .collect();
    // 띄어쓰기가 달라 낱말이 나뉜 수만큼 더 본다.
    let most = phrase.split_whitespace().count() + 2;
    let mut found = Vec::new();
    let mut at = 0;
    while !wanted.is_empty() && at < words.len() {
        let hit = words[at..].iter().take(most).find_map(|last| {
            let start = words[at].start;
            let ends = text[last.clone()].char_indices().map(|(i, c)| last.start + i + c.len_utf8());
            ends.filter(|&end| end > start && text[..end].ends_with(|c: char| c.is_alphanumeric() || c == '%'))
                .map(|end| start..end)
                .find(|range| fits(text, range, tail) && key(&text[range.clone()]) == wanted)
        });
        match hit {
            Some(range) => {
                at = words.iter().position(|word| word.start >= range.end).unwrap_or(words.len());
                found.push(range);
            }
            None => at += 1,
        }
    }
    found
}
