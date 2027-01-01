//! 메신저에 손으로 적은 글에서 말끝의 표기와 글 끝의 부호를 세고, 메신저에 말로 쓴 글도 그렇게 적는다.
//!
//! 세는 말끝은 [`Spot`]의 표에 있는 것뿐이다. 같은 높임 안에서 표기만 다른 것을 모았다. 센 수만 남고 사용자가 쓴 글자는 남지 않는다.
//! 어느 앱의 글인지, 손으로 적은 글인지는 부르는 쪽이 본다.

mod place;
mod spot;
mod write;

use std::collections::BTreeMap;

pub use place::Place;
use serde::{Deserialize, Serialize};
use spot::{Spot, find};

use crate::{habits::is_plain, polish::is_question};

/// 이만큼 세면 반으로 줄인다. 버릇이 바뀌면 따라간다.
const FULL: u32 = 200;

/// 받아쓴 말끝을 손으로 고친 것은 이만큼 친 것으로 센다.
const FIXED: u32 = 3;

/// 이 글자 수까지는 짧은 글로 따로 센다. 빈칸은 세지 않는다.
const SHORT: usize = 10;

/// 글의 맨 끝에 붙는 것. 차례대로 저장하므로 새것은 뒤에 더한다. 마지막은 "ㅎㅎ", "ㅋㅋ", "ㅠㅠ"다.
const MARKS: [&str; 6] = ["", ".", "...", "~", "!", "ㅋ"];

/// 말끝마다, 표에 있는 표기를 차례대로 센 수. 첫째가 표준 표기다. 글 끝의 부호는 "요 짧은 글"처럼 마지막 말끝과 글의 길이마다 센다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manner(BTreeMap<String, Vec<u32>>);

impl Manner {
    /// 손으로 적어 보낸 글 하나를 센다. 번호, 이메일, 링크가 든 글은 세지 않는다.
    pub fn count(&mut self, text: &str) {
        if !text.split_whitespace().all(is_plain) {
            return;
        }
        for sentence in sentences(text) {
            if let Some((spot, choice, _)) = sentence.end() {
                self.add(spot.forms()[0], choice, 1);
            }
        }
        if let Some((place, mark)) = closing(text) {
            self.add(&place, mark, 1);
        }
    }

    /// 받아쓴 말끝 `from`을 사용자가 `to`로 고쳤다. 표에 있는 말끝을 바꾼 것만 센다.
    pub fn fixed(&mut self, from: &str, to: &str) {
        if let Some((spot, choice)) = swapped(from, to) {
            self.add(spot.forms()[0], choice, FIXED);
        }
    }

    fn add(&mut self, place: &str, choice: usize, times: u32) {
        let counts = self.0.entry(place.to_owned()).or_default();
        counts.resize(counts.len().max(choice + 1), 0);
        counts[choice] += times;
        if counts.iter().sum::<u32>() >= FULL {
            counts.iter_mut().for_each(|count| *count /= 2);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `from`을 `to`로 고친 것이 말끝의 표기만 바꾼 것인지 여부. 낱말로 배우면 메신저가 아닌 곳에도 그렇게 적는다.
pub fn is_ending(from: &str, to: &str) -> bool {
    swapped(from, to).is_some()
}

/// 표에 있는 말끝만 바꿨으면 그 자리와 바꾼 표기의 차례.
fn swapped(from: &str, to: &str) -> Option<(Spot, usize)> {
    let (from, to) = (from.trim_end_matches(is_tail), to.trim_end_matches(is_tail));
    let ((was, before, old), (is, after, new)) = (find(from, true)?, find(to, true)?);
    // 앞부분이 다르면 다른 낱말로 바꾼 것이다.
    let same = was == is && before != after && from[..old.start] == to[..new.start];
    same.then_some((is, after))
}

/// 문장 하나.
struct Sentence<'a> {
    text: &'a str,
    /// 글에서의 자리.
    at: usize,
    asks: bool,
}

impl Sentence<'_> {
    /// 말끝이 표에 있으면 그 자리와 표기의 차례, 글에서의 범위. 묻는 문장과 남의 말을 옮긴 문장은 보지 않는다.
    fn end(&self) -> Option<(Spot, usize, std::ops::Range<usize>)> {
        if self.asks {
            return None;
        }
        let bare = self.text.trim_end_matches(is_tail);
        let word = bare.split_whitespace().next_back()?;
        // 따옴표 안의 말은 남의 말이다. 따옴표를 닫은 뒤에 말한 사람의 말끝이 따로 있으면 그것만 본다.
        let quoted = |c: char| ['"', '\'', '“', '”', '‘', '’', '「', '」'].contains(&c);
        if self.text.matches(quoted).count() % 2 == 1
            || word.contains(quoted)
            || self.text[bare.len()..].contains(quoted)
        {
            return None;
        }
        let alone = bare.trim_start() == word;
        let (spot, choice, range) = find(word, alone)?;
        let start = self.at + bare.len() - word.len();
        Some((spot, choice, start + range.start..start + range.end))
    }
}

/// 문장의 끝에 붙어 말끝이 아닌 것. 부호, 이모지, "ㅎㅎ"
fn is_tail(c: char) -> bool {
    !c.is_alphanumeric() || ('\u{3131}'..='\u{318e}').contains(&c)
}

fn sentences(text: &str) -> impl DoubleEndedIterator<Item = Sentence<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    for part in text.split_inclusive(['.', '!', '?', '…', '~', '\n']) {
        // "3.5"와 "보고서.hwp"의 점은 문장의 끝이 아니다.
        let ended = text[at + part.len()..].chars().next().is_none_or(|next| !next.is_alphanumeric());
        found.push((Sentence { text: part, at, asks: part.ends_with('?') || is_question(part) }, ended));
        at += part.len();
    }
    found.into_iter().filter(|(_, ended)| *ended).map(|(sentence, _)| sentence)
}

/// 끝의 부호를 세는 자리와, [`MARKS`]에서 끝에 붙은 것의 차례. 자리는 마지막 말끝과, 글이 짧은지 긴지로 정한다. 글자가 없거나 묻는 글이면
/// `None`이다.
fn closing(text: &str) -> Option<(String, usize)> {
    let text = text.trim();
    let body = text.trim_end_matches(is_tail);
    let tail: String = text[body.len()..].chars().filter(|c| !c.is_whitespace()).collect();
    if body.is_empty() || tail.contains('?') || sentences(text).next_back().is_some_and(|last| last.asks) {
        return None;
    }
    let length = if body.chars().filter(|c| !c.is_whitespace()).count() > SHORT { "긴 글" } else { "짧은 글" };
    let all = |marks: &[char]| tail.chars().all(|c| marks.contains(&c));
    let mark = match tail.as_str() {
        "" | "." => &tail,
        _ if tail.contains(|c| ('\u{3131}'..='\u{318e}').contains(&c)) => "ㅋ",
        _ if all(&['.', '…']) => "...",
        _ if all(&['~']) => "~",
        _ if all(&['!']) => "!",
        // 이모지나 섞인 부호는 어느 것인지 정하지 않는다.
        _ => return None,
    };
    let mark = MARKS.iter().position(|known| *known == mark)?;
    Some((format!("{} {length}", close_of(body)), mark))
}

/// 글의 마지막 말끝. 부호를 쓰는 버릇은 말끝마다 다르다. "퇴근..."이라고 쓰는 사람도 "감사합니다"에는 붙이지 않는다.
fn close_of(text: &str) -> &'static str {
    let last = text.rsplit(['.', '!', '?', '…', '~', '\n']).next().unwrap_or(text).trim();
    let word = last.split_whitespace().next_back().unwrap_or_default();
    match find(word, word == last) {
        Some((Spot::Yo | Spot::Ne, ..)) => "요",
        Some((Spot::Nida, ..)) => "니다",
        Some(_) => "반말",
        None if is_casual(last) => "반말",
        None => "명사",
    }
}

/// 문장의 끝 `end`가 반말이나 "~다"인지 여부.
fn is_casual(end: &str) -> bool {
    const POLITE: [&str; 6] = ["요", "니다", "니까", "시오", "죠", "시다"];
    // "준비가 필요"와 "왔으니까"는 말끝이 아니다.
    const NOUNS: [&str; 6] = ["필요", "중요", "수요", "개요", "주요", "소요"];
    const CASUAL: [char; 30] = [
        '어', '아', '야', '해', '지', '자', '게', '래', '대', '네', '줘', '와', '봐', '워', '냐', '니', '까', '돼',
        '데', '걸', '마', '라', '써', '려', '놔', '춰', '겨', '쳐', '켜', '꿔',
    ];
    // "가"로 끝난 다른 말은 조사이거나 "휴가"다.
    const GO: [&str; 8] = ["가", "나가", "들어가", "올라가", "내려가", "돌아가", "걸어가", "사"];
    let Some(word) = end.split_whitespace().next_back().filter(|word| !NOUNS.contains(word)) else { return false };
    let reason = word.strip_suffix("니까").is_some_and(|stem| {
        // "갑니까"와 "먹습니까"의 앞 글자는 받침이 ㅂ이다. "가니까"와 "먹으니까"는 까닭이다.
        stem.chars().next_back().is_none_or(|c| !('가'..='힣').contains(&c) || (c as u32 - 0xac00) % 28 != 17)
    });
    let polite = POLITE.iter().any(|tail| word.ends_with(tail)) && !reason;
    !polite && (word.ends_with('다') || word.ends_with(CASUAL) || GO.contains(&word))
}

#[cfg(test)]
mod tests;
