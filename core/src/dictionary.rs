//! 사용자가 사전에 넣은 단어. 받아쓴 글에 다르게 적힌 말을 이 단어로 고친다.

use serde::{Deserialize, Serialize};

use crate::speaker::{Word, locate};

/// 비슷하게 적힌 말로 볼 수 있는 차이. 자모 이만큼에 하나까지 달라도 된다.
///
/// 이보다 짧은 단어는 자모 하나로 다른 말이 되므로 표기가 같을 때만 고친다.
const JAMO_PER_MISTAKE: usize = 9;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Entry {
    pub word: String,
    /// 이 단어로 고칠 다른 표기. 발음은 같지만 글자가 많이 다른 말("헥사곤"과 "Hexagon")에 쓴다.
    pub heard: Vec<String>,
}

/// 글에서 공백을 뺀 글자 하나.
struct Letter {
    folded: char,
    start: usize,
    end: usize,
    /// 앞에 이어진 글자가 없어 단어가 시작될 수 있는지 여부.
    starts_word: bool,
}

/// 글의 `start`부터 `end` 앞까지를 `word`로 바꾼다.
struct Fix<'a> {
    start: usize,
    end: usize,
    word: &'a str,
}

/// 사전의 단어로 고친 글과, 그 글에 맞춘 단어 타임스탬프. 고칠 것이 없으면 `None`.
pub fn correct(text: &str, words: &[Word], entries: &[Entry]) -> Option<(String, Vec<Word>)> {
    let fixes = find(text, entries);
    if fixes.is_empty() {
        return None;
    }
    let mut fixed = String::new();
    let mut end = 0;
    for fix in &fixes {
        fixed += &text[end..fix.start];
        fixed += fix.word;
        end = fix.end;
    }
    fixed += &text[end..];
    let words = rewrite(text, &fixed, words, &fixes);
    Some((fixed, words))
}

fn find<'a>(text: &str, entries: &'a [Entry]) -> Vec<Fix<'a>> {
    let letters = letters(text);
    // (찾을 글자, 바꿀 단어, 달라도 되는 자모의 수). 긴 표기를 먼저 찾는다.
    let mut patterns: Vec<(Vec<char>, &str, usize)> = Vec::new();
    for entry in entries {
        let fold = |form: &str| self::letters(form).iter().map(|l| l.folded).collect::<Vec<_>>();
        let word = fold(&entry.word);
        let allowed = word.iter().map(|&c| jamo(c).iter().flatten().count()).sum::<usize>() / JAMO_PER_MISTAKE;
        patterns.push((word, &entry.word, allowed));
        patterns.extend(entry.heard.iter().map(|form| (fold(form), entry.word.as_str(), 0)));
    }
    patterns.retain(|(form, ..)| !form.is_empty());
    patterns.sort_by_key(|(form, _, allowed)| (std::cmp::Reverse(form.len()), *allowed));

    let mut fixes = Vec::new();
    let mut at = 0;
    while at < letters.len() {
        let matched = patterns.iter().filter(|_| letters[at].starts_word).find(|(form, _, allowed)| {
            let Some(window) = letters.get(at..at + form.len()) else { return false };
            let whole = !form[form.len() - 1].is_ascii_alphanumeric()
                || text[window[form.len() - 1].end..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric());
            whole && window.iter().zip(form).map(|(l, &c)| distance(l.folded, c)).sum::<usize>() <= *allowed
        });
        let Some((form, word, _)) = matched else {
            at += 1;
            continue;
        };
        let (start, end) = (letters[at].start, letters[at + form.len() - 1].end);
        if text[start..end] != **word {
            fixes.push(Fix { start, end, word });
        }
        at += form.len();
    }
    fixes
}

fn letters(text: &str) -> Vec<Letter> {
    let mut previous = None;
    let mut letters = Vec::new();
    for (start, c) in text.char_indices() {
        if !c.is_whitespace() {
            let folded = c.to_lowercase().next().unwrap_or(c);
            let starts_word = previous.is_none_or(|p: char| !p.is_alphanumeric());
            letters.push(Letter { folded, start, end: start + c.len_utf8(), starts_word });
        }
        previous = Some(c);
    }
    letters
}

/// 한글 음절의 초성, 중성, 종성. 한글이 아니면 글자 하나로 본다.
fn jamo(c: char) -> [Option<u32>; 3] {
    match (c as u32).checked_sub(0xac00).filter(|&i| i < 11_172) {
        Some(i) => [Some(i / 588), Some(i / 28 % 21), Some(i % 28).filter(|&last| last > 0)],
        None => [Some(c as u32), None, None],
    }
}

/// 두 글자에서 서로 다른 자모의 수.
fn distance(a: char, b: char) -> usize {
    jamo(a).iter().zip(jamo(b)).filter(|(a, b)| **a != *b).count()
}

/// 단어 타임스탬프의 글을 고친 글에 맞춘다. 단어 여러 개에 걸쳐 고친 말은 단어 하나로 합친다.
fn rewrite(text: &str, fixed: &str, words: &[Word], fixes: &[Fix]) -> Vec<Word> {
    let Some(starts) = locate(text, words) else { return words.to_vec() };
    // 고친 글에서의 위치. 고친 말의 안쪽을 가리키면 그 말의 끝으로 본다.
    let moved = |at: usize| {
        let mut shift = 0;
        for fix in fixes {
            if at <= fix.start {
                break;
            }
            shift += fix.word.len() as isize - (fix.end - fix.start) as isize;
            if at < fix.end {
                return (fix.end as isize + shift) as usize;
            }
        }
        (at as isize + shift) as usize
    };
    let mut merged: Vec<(usize, usize, Word)> = Vec::new();
    for (word, &start) in words.iter().zip(&starts) {
        let end = start + word.text.trim().len();
        // 앞 단어와 같은 말 안에 있으면 앞 단어에 붙인다.
        let joined = |last: &(usize, usize, Word)| fixes.iter().any(|f| f.start < last.1 && start < f.end);
        match merged.last_mut().filter(|last| joined(last)) {
            Some(last) => (last.1, last.2.end_ms) = (end, word.end_ms),
            None => merged.push((start, end, word.clone())),
        }
    }
    merged
        .into_iter()
        .map(|(start, end, word)| Word { text: fixed[moved(start)..moved(end)].to_owned(), ..word })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(word: &str, heard: &[&str]) -> Entry {
        Entry { word: word.to_owned(), heard: heard.iter().map(|&h| h.to_owned()).collect() }
    }

    fn fixed(text: &str, entries: &[Entry]) -> String {
        correct(text, &[], entries).map_or_else(|| text.to_owned(), |(text, _)| text)
    }

    #[test]
    fn a_word_spelled_almost_right_is_corrected_with_its_particle_kept() {
        let entries = [entry("플래그스태프", &[]), entry("글렌 쿠싱", &[])];
        assert_eq!(fixed("플래그스테프의 글랜 쿠싱은 말했다.", &entries), "플래그스태프의 글렌 쿠싱은 말했다.");
        assert_eq!(fixed("아리조나주 플래그 스태프에서", &entries), "아리조나주 플래그스태프에서");
        assert_eq!(correct("플래그스태프의 글렌 쿠싱은", &[], &entries), None);
    }

    #[test]
    fn a_short_word_is_not_guessed() {
        // 자모 하나만 달라도 다른 말이다.
        assert_eq!(fixed("전선비가 좋다", &[entry("전성비", &[])]), "전선비가 좋다");
        assert_eq!(fixed("전 성비가 좋다", &[entry("전성비", &[])]), "전성비가 좋다");
    }

    #[test]
    fn listed_spellings_are_replaced_only_at_the_start_of_a_word() {
        let entries = [entry("Hexagon", &["헥사곤", "핵사곤"]), entry("Tauri", &["타우리"])];
        assert_eq!(fixed("헥사곤 NPU와 타우리로", &entries), "Hexagon NPU와 Tauri로");
        assert_eq!(fixed("스타우리, tauri, Taurine", &entries), "스타우리, Tauri, Taurine");
    }

    #[test]
    fn the_longest_entry_wins() {
        let entries = [entry("코난", &["코낭"]), entry("코난테크놀로지", &["코낭 테크놀로지"])];
        assert_eq!(fixed("코낭 테크놀로지와 코낭", &entries), "코난테크놀로지와 코난");
    }

    #[test]
    fn word_times_follow_the_corrected_text() {
        let word = |text: &str, start_ms| Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 };
        let words = [word("그", 0), word("플래그", 100), word("스태프의", 200), word("대학", 300)];
        let (text, words) = correct("그 플래그 스태프의 대학", &words, &[entry("플래그스태프", &[])]).unwrap();
        assert_eq!(text, "그 플래그스태프의 대학");
        let got: Vec<_> = words.iter().map(|w| (w.text.as_str(), w.start_ms, w.end_ms)).collect();
        assert_eq!(got, [("그", 0, 100), ("플래그스태프의", 100, 300), ("대학", 300, 400)]);
    }

    #[test]
    fn words_that_cannot_be_located_are_left_alone() {
        let words = [Word { text: "다른".to_owned(), start_ms: 0, end_ms: 10 }];
        assert_eq!(correct("헥사곤", &words, &[entry("Hexagon", &["헥사곤"])]).unwrap().1, words);
    }
}
