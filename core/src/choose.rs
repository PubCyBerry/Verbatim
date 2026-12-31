//! 음성 모델이 헷갈린 낱말에서 어느 말이 맞는지 고른다.
//!
//! 음성 모델은 헷갈린 낱말마다 쓸 뻔한 다른 말과 그 점수를 알려 준다. 그 말을 넣은 글([`tries`])마다 언어 모델의 확률을 재고, 문맥에 훨씬 잘
//! 맞으면서 소리의 점수가 크게 나쁘지 않은 것만 고른다([`pick`]). 언어 모델에 글을 쓰게 하지 않으므로 없던 말이 생기지 않는다.

use std::ops::Range;

use crate::refine::words::is_hangul;

/// 언어 모델이 매긴 차이에 곱하는 값. 소리의 점수와 견줄 수 있게 한다.
const TRUST: f64 = 0.5;
/// 둘을 합친 점수가 이만큼은 되어야 바꾼다.
const LEAST: f64 = 3.0;
/// 헷갈린 낱말이 [`MANY`]개부터면 이만큼 더 되어야 바꾼다. 앞뒤의 말도 틀렸을 수 있어 문맥을 믿기 어렵다.
const CAREFUL: f64 = 2.0;
const MANY: usize = 3;
/// 소리가 이보다 다른 말은 후보로 보지 않는다. 0이면 같고 1이면 모두 다르다.
const APART: f64 = 0.5;

/// 음성 모델이 헷갈린 낱말. `range`는 글에서 그 낱말의 자리(바이트)이고, `others`는 쓸 뻔한 말과 그것이 뒤진 점수다.
pub struct Doubt {
    pub range: Range<usize>,
    pub others: Vec<(String, f32)>,
}

/// 낱말 하나를 바꿔 본 글.
#[derive(Clone, Debug, PartialEq)]
pub struct Try {
    pub text: String,
    range: Range<usize>,
    word: String,
    gap: f32,
    /// 바꾸는 데 필요한 점수.
    least: f64,
}

/// 언어 모델로 견줘 볼 글. 표기만 다른 것, 소리가 많이 다른 것, 글자 수가 둘 넘게 다른 것은 뺀다. `dictionary`에 있는 말은 사용자가 바르다고 한 것이므로
/// 바꾸지 않는다.
pub fn tries(said: &str, doubts: &[Doubt], dictionary: &[String]) -> Vec<Try> {
    let least = if doubts.len() < MANY { LEAST } else { LEAST + CAREFUL };
    let mut found: Vec<Try> = Vec::new();
    for Doubt { range, others } in doubts {
        let Some(word) = said.get(range.clone()) else { continue };
        // 낱말의 앞뒤에 있는 부호는 그대로 둔다.
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        if bare.is_empty() || dictionary.iter().any(|known| !known.is_empty() && bare.starts_with(known.as_str())) {
            continue;
        }
        let start = range.start + (bare.as_ptr() as usize - word.as_ptr() as usize);
        let range = start..start + bare.len();
        for (other, gap) in others {
            let other = other.trim_matches(|c: char| !c.is_alphanumeric());
            if !fits(bare, other) {
                continue;
            }
            let text = [&said[..range.start], other, &said[range.end..]].concat();
            match found.iter_mut().find(|found| found.text == text) {
                Some(same) => same.gap = same.gap.min(*gap),
                None => found.push(Try { text, range: range.clone(), word: other.to_owned(), gap: *gap, least }),
            }
        }
    }
    found
}

/// 바꿀 말을 골라 넣은 글. 바꿀 것이 없으면 `None`이다.
///
/// `weights`는 `tries`의 글마다 언어 모델의 로그 확률에서 `said`의 것을 뺀 값이다.
pub fn pick(said: &str, tries: &[Try], weights: &[f64]) -> Option<String> {
    let score = |(tried, weight): (&Try, &f64)| TRUST * weight - f64::from(tried.gap);
    let mut good: Vec<(f64, &Try)> = tries
        .iter()
        .zip(weights)
        .map(|pair| (score(pair), pair.0))
        .filter(|(score, tried)| *score >= tried.least)
        .collect();
    good.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut chosen: Vec<&Try> = Vec::new();
    for (_, tried) in good {
        let clear = |other: &&Try| other.range.end <= tried.range.start || tried.range.end <= other.range.start;
        if chosen.iter().all(clear) {
            chosen.push(tried);
        }
    }
    chosen.sort_by_key(|tried| std::cmp::Reverse(tried.range.start));
    let mut text = said.to_owned();
    chosen.iter().for_each(|tried| text.replace_range(tried.range.clone(), &tried.word));
    (!chosen.is_empty()).then_some(text)
}

fn fits(word: &str, other: &str) -> bool {
    let letters =
        |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<Vec<_>>();
    let (old, new) = (letters(word), letters(other));
    // 숫자는 문맥으로 고를 수 없고, 한글을 로마자로 바꾸는 것은 표기의 일이다.
    let same_script = old.iter().all(|&c| is_hangul(c)) == new.iter().all(|&c| is_hangul(c));
    let numbers = |letters: &[char]| letters.iter().filter(|c| c.is_ascii_digit()).copied().collect::<Vec<_>>();
    !new.is_empty()
        && old != new
        && old.len().abs_diff(new.len()) <= 1
        && same_script
        && numbers(&old) == numbers(&new)
        && apart(&old, &new) <= APART
}

/// 두 말의 소리가 다른 정도. 예사소리, 된소리, 거센소리와 받침의 같은 소리는 같은 것으로 본다.
fn apart(a: &[char], b: &[char]) -> f64 {
    let (a, b) = (sounds(a), sounds(b));
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut next = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            next.push((row[j + 1] + 1).min(next[j] + 1).min(row[j] + usize::from(x != y)));
        }
        row = next;
    }
    row[b.len()] as f64 / a.len().max(b.len()).max(1) as f64
}

fn sounds(word: &[char]) -> Vec<char> {
    // 첫소리와 받침의 차례. 소리 없는 "ㅇ"은 '-'로 적고 뺀다.
    const FIRST: [char; 19] = [
        'ㄱ', 'ㄱ', 'ㄴ', 'ㄷ', 'ㄷ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅂ', 'ㅅ', 'ㅅ', '-', 'ㅈ', 'ㅈ', 'ㅈ', 'ㄱ', 'ㄷ', 'ㅂ', 'ㅎ',
    ];
    #[rustfmt::skip]
    const LAST: [char; 28] = [
        '-', 'ㄱ', 'ㄱ', 'ㄱ', 'ㄴ', 'ㄴ', 'ㄴ', 'ㄷ', 'ㄹ', 'ㄱ', 'ㅁ', 'ㄹ', 'ㄹ', 'ㄹ', 'ㅂ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅂ', 'ㄷ', 'ㄷ', 'ㅇ', 'ㄷ', 'ㄷ', 'ㄱ', 'ㄷ', 'ㅂ', 'ㄷ',
    ];
    let split = |&c: &char| {
        if !is_hangul(c) || !('가'..='힣').contains(&c) {
            return vec![c];
        }
        let at = c as usize - '가' as usize;
        let vowel = char::from_u32('ㅏ' as u32 + (at % 588 / 28) as u32).expect("the vowels are in a row");
        vec![FIRST[at / 588], vowel, LAST[at % 28]]
    };
    word.iter().flat_map(split).filter(|&c| c != '-').collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doubt(said: &str, word: &str, others: &[(&str, f32)]) -> Doubt {
        let start = said.find(word).unwrap();
        let others = others.iter().map(|&(other, gap)| (other.to_owned(), gap)).collect();
        Doubt { range: start..start + word.len(), others }
    }

    #[test]
    fn only_words_that_sound_alike_are_tried() {
        let said = "나는 소티라서 3층에 갔어.";
        let doubts = [
            doubt(
                said,
                "소티라서",
                &[("소띠라서", 2.0), ("소띠라서", 1.0), ("\"소티라서", 0.5), ("냉장고라서", 1.0), ("sotira", 1.0)],
            ),
            doubt(said, "3층에", &[("5층에", 0.5)]),
            doubt(said, "갔어.", &[("같어.", 1.0)]),
        ];
        let found = tries(said, &doubts, &[]);
        let texts: Vec<(&str, f32)> = found.iter().map(|found| (found.text.as_str(), found.gap)).collect();
        assert_eq!(texts, [("나는 소띠라서 3층에 갔어.", 1.0), ("나는 소티라서 3층에 같어.", 1.0)]);
        // 사전에 있는 말은 바꾸지 않는다.
        assert_eq!(tries(said, &doubts, &["소티".to_owned()]).len(), 1);
    }

    #[test]
    fn a_word_is_changed_only_when_the_context_is_much_better() {
        let said = "나는 소티라서 운세가 궁굼해.";
        let doubts = [
            doubt(said, "소티라서", &[("소띠라서", 2.0), ("소피라서", 0.5)]),
            doubt(said, "궁굼해.", &[("궁금해.", 1.0)]),
        ];
        let found = tries(said, &doubts, &[]);
        assert_eq!(found.len(), 3);
        assert_eq!(pick(said, &found, &[20.0, 8.0, 15.0]).as_deref(), Some("나는 소띠라서 운세가 궁금해."));
        assert_eq!(pick(said, &found, &[20.0, 8.0, 7.9]).as_deref(), Some("나는 소띠라서 운세가 궁굼해."));
        assert_eq!(pick(said, &found, &[9.9, 6.9, 7.9]), None);
        assert_eq!(pick(said, &[], &[]), None);
    }

    #[test]
    fn a_text_with_many_doubts_is_changed_less() {
        let said = "나는 소티라서 운세가 궁굼해.";
        let change = |doubts: &[Doubt]| {
            let found = tries(said, doubts, &[]);
            pick(said, &found, &vec![9.0; found.len()])
        };
        let first = || doubt(said, "소티라서", &[("소띠라서", 1.0)]);
        let others = || [doubt(said, "나는", &[]), doubt(said, "운세가", &[])];
        assert_eq!(change(&[first()]).as_deref(), Some("나는 소띠라서 운세가 궁굼해."));
        assert_eq!(change(&others().into_iter().chain([first()]).collect::<Vec<_>>()), None);
    }

    #[test]
    fn sounds_that_are_often_confused_are_close() {
        let apart = |a: &str, b: &str| apart(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        assert_eq!(apart("소티", "소띠"), 0.0);
        assert!(apart("링크가", "잉크가") <= APART && apart("집만", "짐만") <= APART);
        assert!(apart("비행받으러", "기름값으로") > APART);
    }
}
