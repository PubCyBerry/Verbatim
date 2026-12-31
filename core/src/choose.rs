//! 음성 모델이 헷갈린 낱말에서 어느 말이 맞는지 고른다.
//!
//! 음성 모델은 헷갈린 낱말마다 쓸 뻔한 다른 말과 그 점수를 알려 준다. 그 말([`tries`])을 넣은 글([`texts`])마다 언어 모델의 확률을 재고, 문맥에 훨씬 잘
//! 맞으면서 소리의 점수가 크게 나쁘지 않은 것만 고른다([`pick`]). 언어 모델에 글을 쓰게 하지 않으므로 없던 말이 생기지 않는다.

use std::ops::Range;

use crate::refine::words::is_hangul;

/// 언어 모델이 매긴 차이에 곱하는 값. 소리의 점수와 견줄 수 있게 한다.
const TRUST: f64 = 0.5;
/// 둘을 합친 점수가 이만큼은 되어야 바꾼다.
const LEAST: f64 = 4.0;
/// 바꾼 글의 토큰마다의 로그 확률이 평균 이만큼은 되어야 바꾼다. 바꾸고도 말이 되지 않는 글이면 앞뒤의 낱말도 틀린 것이라, 다른 틀린 말로 바꾸기
/// 쉽다.
const SENSE: f64 = -6.5;
/// 바꾼 낱말의 뒤에서 함께 보는 낱말의 수. 더 보아도 고르는 것이 달라지지 않고 시간만 는다.
const AFTER: usize = 3;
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
    /// 바꾼 낱말의 뒤로 낱말 [`AFTER`]개까지의 글과, 바꾸지 않은 같은 자리까지의 글.
    text: String,
    same: String,
    range: Range<usize>,
    word: String,
    gap: f32,
}

/// 견줘 볼 말. 표기만 다른 것, 소리가 많이 다른 것, 글자가 줄거나 둘 넘게 느는 것은 뺀다. `dictionary`에 있는 말은 사용자가 바르다고 한 것이므로
/// 바꾸지 않는다.
pub fn tries(said: &str, doubts: &[Doubt], dictionary: &[String]) -> Vec<Try> {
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
        let rest = &said[range.end..];
        let end = range.end + rest.match_indices(' ').nth(AFTER).map_or(rest.len(), |(at, _)| at);
        for (other, gap) in others {
            let other = other.trim_matches(|c: char| !c.is_alphanumeric());
            if !fits(bare, other) {
                continue;
            }
            match found.iter_mut().find(|found| found.range == range && found.word == other) {
                Some(known) => known.gap = known.gap.min(*gap),
                None => found.push(Try {
                    text: [&said[..range.start], other, &said[range.end..end]].concat(),
                    same: said[..end].to_owned(),
                    range: range.clone(),
                    word: other.to_owned(),
                    gap: *gap,
                }),
            }
        }
    }
    found
}

/// 언어 모델로 확률을 구할 글. 첫째는 `said`이고, 그 뒤로 후보마다 바꾸지 않은 글과 바꾼 글이 둘씩 있다. 바꾸지 않은 글은 `said`의 앞부분이라 더
/// 계산할 것이 없다.
pub fn texts<'a>(said: &'a str, tries: &'a [Try]) -> Vec<&'a str> {
    std::iter::once(said).chain(tries.iter().flat_map(|tried| [tried.same.as_str(), &tried.text])).collect()
}

/// 바꿀 말을 골라 넣은 글. 바꿀 것이 없으면 `None`이다.
///
/// `weights`는 [`texts`]의 글마다 언어 모델의 로그 확률과 토큰 수다.
pub fn pick(said: &str, tries: &[Try], weights: &[(f64, usize)]) -> Option<String> {
    let (&(whole, tokens), pairs) = weights.split_first()?;
    let score = |(tried, pair): (&Try, &[(f64, usize); 2])| {
        let better = pair[1].0 - pair[0].0;
        let sense = (whole + better) / tokens.max(1) as f64;
        let score = TRUST * better - f64::from(tried.gap);
        (sense >= SENSE && score >= LEAST).then_some(score)
    };
    let pairs = tries.iter().zip(pairs.as_chunks::<2>().0);
    let mut good: Vec<(f64, &Try)> = pairs.filter_map(|pair| Some((score(pair)?, pair.0))).collect();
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
        // 짧아진 후보는 소리의 일부를 빼고 들은 것일 때가 많다.
        && (old.len()..=old.len() + 1).contains(&new.len())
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

    /// 후보마다 `better`만큼 나아졌다고 본 값. 글은 토큰 열 개이고 로그 확률은 `whole`이다.
    fn weigh(tries: &[Try], whole: f64, better: &[f64]) -> Vec<(f64, usize)> {
        assert_eq!(tries.len(), better.len());
        std::iter::once((whole, 10)).chain(better.iter().flat_map(|better| [(-20.0, 5), (better - 20.0, 5)])).collect()
    }

    #[test]
    fn only_words_that_sound_alike_are_tried() {
        let said = "나는 소티라서 3층에 갔어.";
        #[rustfmt::skip]
        let doubts = [
            doubt(said, "소티라서", &[("소띠라서", 2.0), ("소띠라서", 1.0), ("\"소티라서", 0.5), ("냉장고라서", 1.0), ("sotira", 1.0), ("티라서", 1.0)]),
            doubt(said, "3층에", &[("5층에", 0.5)]),
            doubt(said, "갔어.", &[("같어.", 1.0)]),
        ];
        let found = tries(said, &doubts, &[]);
        let gaps: Vec<f32> = found.iter().map(|found| found.gap).collect();
        assert_eq!(texts(said, &found), [said, said, "나는 소띠라서 3층에 갔어.", said, "나는 소티라서 3층에 같어."]);
        assert_eq!(gaps, [1.0, 1.0]);
        // 사전에 있는 말은 바꾸지 않는다.
        assert_eq!(tries(said, &doubts, &["소티".to_owned()]).len(), 1);
    }

    #[test]
    fn only_a_few_words_after_the_change_are_read() {
        let said = "나는 소티라서 올해 운세가 아주 많이 궁금해.";
        let found = tries(said, &[doubt(said, "소티라서", &[("소띠라서", 1.0)])], &[]);
        assert_eq!(texts(said, &found), [said, "나는 소티라서 올해 운세가 아주", "나는 소띠라서 올해 운세가 아주"]);
        assert_eq!(
            pick(said, &found, &weigh(&found, -60.0, &[20.0])).as_deref(),
            Some("나는 소띠라서 올해 운세가 아주 많이 궁금해.")
        );
    }

    #[test]
    fn a_word_is_changed_only_when_the_context_is_much_better() {
        let said = "나는 소티라서 운세가 궁굼해.";
        let doubts = [
            doubt(said, "소티라서", &[("소띠라서", 2.0), ("소피라서", 0.5)]),
            doubt(said, "궁굼해.", &[("궁금해.", 1.0)]),
        ];
        let found = tries(said, &doubts, &[]);
        let picked = |whole, better: [f64; 3]| pick(said, &found, &weigh(&found, whole, &better));
        assert_eq!(picked(-60.0, [20.0, 8.0, 15.0]).as_deref(), Some("나는 소띠라서 운세가 궁금해."));
        assert_eq!(picked(-60.0, [20.0, 8.0, 9.9]).as_deref(), Some("나는 소띠라서 운세가 궁굼해."));
        assert_eq!(picked(-60.0, [11.9, 8.9, 9.9]), None);
        // 바꿔도 말이 되지 않는 글은 그대로 둔다.
        assert_eq!(picked(-90.0, [20.0, 8.0, 15.0]), None);
        assert_eq!(pick(said, &[], &[(-60.0, 10)]), None);
    }

    #[test]
    fn sounds_that_are_often_confused_are_close() {
        let apart = |a: &str, b: &str| apart(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        assert_eq!(apart("소티", "소띠"), 0.0);
        assert!(apart("링크가", "잉크가") <= APART && apart("집만", "짐만") <= APART);
        assert!(apart("비행받으러", "기름값으로") > APART);
    }
}
