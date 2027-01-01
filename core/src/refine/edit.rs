//! 고친 곳의 목록과, 고친 글에 단어 타임스탬프를 맞추는 방법.

use std::ops::Range;

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{IntoDeserializer, value},
};

use crate::speaker::{Word, locate};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// 간투어를 뺌.
    Filler,
    /// 되풀이한 말을 뺌.
    Repeat,
    /// 스스로 고친 말을 반영함.
    Repair,
    /// 숫자, 전화번호, 주소, 대문자, 문장 부호의 표기.
    Notation,
    /// 줄바꿈과 목록.
    Layout,
}

/// 원래 글의 `start`부터 `end` 앞까지를 `text`로 바꾼다. 위치는 UTF-8 바이트로 센다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    #[serde(deserialize_with = "known_kind")]
    pub kind: Kind,
    pub text: String,
}

/// 새 버전이 더한 종류는 표기를 바꾼 것으로 본다. 읽지 못하면 그 구간의 말한 그대로의 글이 보이지 않는다.
fn known_kind<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Kind, D::Error> {
    let name = String::deserialize(deserializer)?;
    let known: Result<_, value::Error> = Kind::deserialize(name.as_str().into_deserializer());
    Ok(known.unwrap_or(Kind::Notation))
}

/// 고친 곳마다 원래 글에서의 자리. 글자(`char`) 단위로 센다.
pub fn char_ranges(source: &str, edits: &[Edit]) -> Vec<Range<usize>> {
    let (mut at, mut count) = (0, 0);
    let mut chars_to = |end: usize| {
        count += source[at..end].chars().count();
        at = end;
        count
    };
    edits.iter().map(|edit| chars_to(edit.start)..chars_to(edit.end)).collect()
}

/// 원래 글에 고친 곳을 적용한다. 되돌릴 것을 빼고 넘기면 나머지만 고친 글이 된다.
pub fn apply<'a>(source: &str, edits: impl IntoIterator<Item = &'a Edit>) -> String {
    let mut text = String::with_capacity(source.len());
    let mut at = 0;
    for edit in edits {
        text += &source[at..edit.start];
        text += &edit.text;
        at = edit.end;
    }
    text + &source[at..]
}

/// 단어 타임스탬프의 글을 고친 글에 맞춘다.
///
/// 뺀 단어는 없애고, 여러 단어를 하나로 바꿨으면 단어도 하나로 합친다. 원래 글에서 단어를 찾지 못하면 그대로 돌려준다.
pub fn follow(source: &str, words: &[Word], edits: &[Edit]) -> Vec<Word> {
    let Some(starts) = locate(source, words).filter(|_| !edits.is_empty()) else { return words.to_vec() };
    let fixed = apply(source, edits);
    // 고친 글에서의 위치. 바꾼 말의 안쪽이면 단어의 시작은 그 말의 처음으로, 단어의 끝은 그 말의 마지막으로 본다.
    let moved = |at: usize, is_end: bool| {
        let mut shift = 0;
        for edit in edits {
            // 단어의 끝에 끼워 넣은 글은 다음 단어의 것이다.
            let before = edit.end < at || edit.end == at && !(is_end && edit.start == at);
            if edit.start > at || !before && edit.start == at {
                break;
            }
            let start = (edit.start as isize + shift) as usize;
            shift += edit.text.len() as isize - (edit.end - edit.start) as isize;
            if !before {
                return if is_end { start + edit.text.len() } else { start };
            }
        }
        (at as isize + shift) as usize
    };
    let mut merged: Vec<(usize, usize, Word)> = Vec::new();
    // 지난 단어들보다 앞에서 끝난 고침은 다시 보지 않는다.
    let mut first = 0;
    for (word, &start) in words.iter().zip(&starts) {
        let end = start + word.text.trim().len();
        let last_end = merged.last().map_or(0, |last| last.1);
        while edits.get(first).is_some_and(|e| e.end <= last_end.min(start)) {
            first += 1;
        }
        let near = edits[first..].iter().take_while(|e| e.start < end);
        let joined = near.clone().any(|e| !e.text.trim().is_empty() && e.start < last_end && start < e.end);
        match merged.last_mut().filter(|_| joined) {
            Some(last) => (last.1, last.2.end_ms) = (end, word.end_ms),
            None => merged.push((start, end, word.clone())),
        }
    }
    let kept = merged.into_iter().filter_map(|(start, end, word)| {
        // 글의 끝에 끼워 넣은 말은 뒤에 단어가 없으므로 마지막 단어의 것이다. 다음 구간에서 옮겨 온 단위가 여기에 온다.
        let to = if end == source.trim_end().len() { fixed.len() } else { moved(end, true) };
        let from = moved(start, false);
        let text = fixed.get(from..to)?.trim();
        (!text.is_empty()).then(|| Word { text: text.to_owned(), ..word })
    });
    kept.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<Word> {
        let word = |(i, text): (usize, &str)| {
            let start_ms = i as i64 * 100;
            Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 }
        };
        text.split_whitespace().enumerate().map(word).collect()
    }

    fn edit(source: &str, from: &str, text: &str) -> Edit {
        let start = source.find(from).unwrap();
        Edit { start, end: start + from.len(), kind: Kind::Repair, text: text.to_owned() }
    }

    fn times(source: &str, edits: &[Edit]) -> Vec<(String, i64, i64)> {
        follow(source, &words(source), edits).into_iter().map(|w| (w.text, w.start_ms, w.end_ms)).collect()
    }

    #[test]
    fn places_are_counted_in_characters() {
        let source = "음, 내일 um 봐요";
        let edits = [edit(source, "음, ", ""), edit(source, "um ", "")];
        assert_eq!(char_ranges(source, &edits), [0..3, 6..9]);
    }

    #[test]
    fn a_removed_word_loses_its_time() {
        let source = "음, 내일, 어, 봐요.";
        let edits = [edit(source, "음, ", ""), edit(source, ", 어,", "")];
        assert_eq!(apply(source, &edits), "내일 봐요.");
        assert_eq!(times(source, &edits), [("내일".to_owned(), 100, 200), ("봐요.".to_owned(), 300, 400)]);
    }

    #[test]
    fn words_written_as_one_share_the_time() {
        let source = "내일 세 시 삼십 분에 봐요.";
        let edits = [edit(source, "세 시", "3시"), edit(source, "삼십 분", "30분")];
        let got = times(source, &edits);
        assert_eq!(got[1..3], [("3시".to_owned(), 100, 300), ("30분에".to_owned(), 300, 500)]);
    }

    #[test]
    fn inserted_text_moves_the_words_behind_it() {
        let source = "hi anna, my";
        let edits = [edit(source, " my", "\n\nMy")];
        let got: Vec<String> = times(source, &edits).into_iter().map(|(text, ..)| text).collect();
        assert_eq!(got, ["hi", "anna,", "My"]);
        let marker = Edit { start: 0, end: 0, kind: Kind::Layout, text: "1. ".to_owned() };
        assert_eq!(times("우유", &[marker])[0].0, "우유");
    }
}
