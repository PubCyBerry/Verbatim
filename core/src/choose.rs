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
/// 한 번에 견주는 가장 긴 글(글자). 더 길면 뒷부분만 본다.
const LONGEST: usize = 250;

/// 음성 모델이 헷갈린 낱말. `range`는 글에서 그 낱말의 자리(바이트)이고, `others`는 쓸 뻔한 말과 그것이 뒤진 점수다.
#[derive(Clone, Debug, PartialEq)]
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

impl Try {
    /// 바꾸기 전의 말과 바꾼 말. `said`는 [`tries`]에 준 글이다.
    pub fn pair<'a>(&'a self, said: &'a str) -> (&'a str, &'a str) {
        (&said[self.range.clone()], &self.word)
    }
}

/// 전사한 글마다 헷갈린 낱말 `heard`를, 그 글들을 다듬어 이은 `now`의 자리로 옮긴다. 다듬으면서 바뀌었거나 없어진 낱말은 뺀다.
pub fn carry(heard: &[(String, Vec<Doubt>)], now: &str) -> Vec<Doubt> {
    let before: Vec<(usize, Range<usize>)> =
        heard.iter().enumerate().flat_map(|(at, (said, _))| words(said).map(move |range| (at, range))).collect();
    let after: Vec<Range<usize>> = words(now).collect();
    let old: Vec<&str> = before.iter().map(|(at, range)| bare(&heard[*at].0[range.clone()])).collect();
    let new: Vec<&str> = after.iter().map(|range| bare(&now[range.clone()])).collect();
    let places = align(&old, &new);
    let next_to = |at: usize, place: usize| {
        let left = at > 0 && place > 0 && places[at - 1] == Some(place - 1);
        left || places.get(at + 1) == Some(&Some(place + 1))
    };
    let carried = |text: usize, doubt: &Doubt| {
        let inside = |(at, word): &(usize, Range<usize>)| {
            *at == text && word.start < doubt.range.end && doubt.range.start < word.end
        };
        let first = before.iter().position(inside)?;
        let count = before[first..].iter().take_while(|word| inside(word)).count();
        let place = places[first]?;
        let together = (0..count).all(|step| places[first + step] == Some(place + step));
        // 같은 낱말이 여럿이면 옆의 낱말도 그대로여야 어느 것인지 안다.
        let sure = next_to(first, place) || new.iter().filter(|word| **word == old[first]).count() == 1;
        let range = after[place].start..after[(place + count - 1).min(after.len() - 1)].end;
        (together && sure).then(|| Doubt { range, others: doubt.others.clone() })
    };
    let doubts = heard.iter().enumerate().flat_map(|(at, (_, doubts))| doubts.iter().map(move |doubt| (at, doubt)));
    doubts.filter_map(|(at, doubt)| carried(at, doubt)).collect()
}

/// 글이 길면 견줄 뒷부분이 시작하는 자리. 문장의 처음이다.
pub fn tail(text: &str) -> usize {
    let Some((from, _)) = text.char_indices().rev().nth(LONGEST).map(|(at, c)| (at + c.len_utf8(), c)) else {
        return 0;
    };
    let ends = [". ", "? ", "! "];
    ends.iter().filter_map(|end| text[from..].find(end)).min().map_or(text.len(), |at| from + at + 2)
}

/// 띄어쓰기로 나눈 낱말의 자리.
fn words(text: &str) -> impl Iterator<Item = Range<usize>> {
    text.split_whitespace().map(|word| {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        start..start + word.len()
    })
}

/// 앞뒤의 부호를 뺀 낱말.
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// 두 글에 같은 차례로 있는 낱말을 가장 많이 맞췄을 때, `old`의 낱말마다 `new`에서의 자리.
fn align(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let wide = new.len() + 1;
    let mut most = vec![0_u32; (old.len() + 1) * wide];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            most[i * wide + j] = if old[i] == new[j] {
                most[(i + 1) * wide + j + 1] + 1
            } else {
                most[(i + 1) * wide + j].max(most[i * wide + j + 1])
            };
        }
    }
    let (mut places, mut j) = (vec![None; old.len()], 0);
    for i in 0..old.len() {
        while j < new.len() && old[i] != new[j] && most[i * wide + j + 1] > most[(i + 1) * wide + j] {
            j += 1;
        }
        if j < new.len() && old[i] == new[j] {
            places[i] = Some(j);
            j += 1;
        }
    }
    places
}

/// 견줘 볼 말. 표기만 다른 것, 소리가 많이 다른 것, 글자가 줄거나 둘 넘게 느는 것은 뺀다. `dictionary`에 있는 말은 사용자가 바르다고 한 것이므로
/// 바꾸지 않는다.
pub fn tries(said: &str, doubts: &[Doubt], dictionary: &[String]) -> Vec<Try> {
    let mut found: Vec<Try> = Vec::new();
    for Doubt { range, others } in doubts {
        let Some(word) = said.get(range.clone()) else { continue };
        // 낱말의 앞뒤에 있는 부호는 그대로 둔다.
        let bare = bare(word);
        if bare.is_empty() || dictionary.iter().any(|known| !known.is_empty() && bare.starts_with(known.as_str())) {
            continue;
        }
        let start = range.start + (bare.as_ptr() as usize - word.as_ptr() as usize);
        let range = start..start + bare.len();
        let rest = &said[range.end..];
        let end = range.end + rest.match_indices(' ').nth(AFTER).map_or(rest.len(), |(at, _)| at);
        for (other, gap) in others {
            let other = self::bare(other);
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

/// [`pick`]으로 바꾼 글 `after`가 `before`와 다른 자리와 그 자리의 새 말. 낱말의 수가 달라졌으면 다른 곳을 모두 품는 하나다.
pub fn changes(before: &str, after: &str) -> Vec<(Range<usize>, String)> {
    let (old, new): (Vec<_>, Vec<_>) = (words(before).collect(), words(after).collect());
    let bare_range = |text: &str, range: &Range<usize>| {
        let (word, inner) = (&text[range.clone()], bare(&text[range.clone()]));
        let start = range.start + (inner.as_ptr() as usize - word.as_ptr() as usize);
        start..start + inner.len()
    };
    let differs = |(a, b): &(&Range<usize>, &Range<usize>)| before[(*a).clone()] != after[(*b).clone()];
    if old.len() == new.len() {
        let changed = old.iter().zip(&new).filter(differs);
        return changed.map(|(a, b)| (bare_range(before, a), after[bare_range(after, b)].to_owned())).collect();
    }
    let head = old.iter().zip(&new).take_while(|pair| !differs(pair)).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|pair| !differs(pair)).count();
    let span = |words: &[Range<usize>]| words[head].start..words[words.len() - tail - 1].end;
    if head + tail >= old.len().min(new.len()) {
        return Vec::new();
    }
    vec![(span(&old), after[span(&new)].to_owned())]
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
        assert_eq!(found[1].pair(said), ("갔어", "같어"));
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
    fn doubts_follow_their_words_into_the_tidied_text() {
        let first = "음 나는 소티라서 그 운세를 봐.";
        let second = "그 사람은 안 데 갔어.";
        let heard = [
            (
                first.to_owned(),
                vec![doubt(first, "소티라서", &[("소띠라서", 1.0)]), doubt(first, "음", &[("응", 1.0)])],
            ),
            (second.to_owned(), vec![doubt(second, "그", &[("구", 1.0)]), doubt(second, "안 데", &[("안대", 1.0)])]),
        ];
        let found = |now: &str| carry(&heard, now).iter().map(|d| now[d.range.clone()].to_owned()).collect::<Vec<_>>();
        assert_eq!(found("나는 소티라서 그 운세를 봐. 그 사람은 안 데 갔어"), ["소티라서", "그", "안 데"]);
        let now = "나는 소티라서 그 운세를 봐. 그 사람은 안 데 갔어";
        assert_eq!(carry(&heard, now)[1].range.start, now.rfind("그 ").unwrap());
        // 바뀌었거나 사이에 말이 들어간 낱말은 뺀다.
        assert_eq!(found("나는 소띠라서 운세를 봐. 사람은 안 그런 데 갔어"), Vec::<String>::new());
        assert_eq!(found(""), Vec::<String>::new());
    }

    #[test]
    fn what_was_changed_is_found_again() {
        let changed = |before: &str, after: &str| {
            let found = changes(before, after);
            found.into_iter().map(|(range, text)| format!("{}>{text}", &before[range])).collect::<Vec<_>>()
        };
        assert_eq!(
            changed("나는 소티라서, 운세가 궁굼해.", "나는 소띠라서, 운세가 궁금해."),
            ["소티라서>소띠라서", "궁굼해>궁금해"]
        );
        assert_eq!(changed("그 김치 주기에 두부를 넣어.", "그 김치찌개의 두부를 넣어."), ["김치 주기에>김치찌개의"]);
        assert_eq!(changed("밑에 있는 건타 곰팡이", "밑에 있는 건 다 곰팡이"), ["건타>건 다"]);
        assert_eq!(changed("같은 글", "같은 글"), Vec::<String>::new());
    }

    #[test]
    fn only_the_end_of_a_long_text_is_compared() {
        assert_eq!(tail("짧은 글이야."), 0);
        let long = "문장이 하나 있어. ".repeat(40);
        let start = tail(&long);
        assert!(long[start..].starts_with("문장이") && long[start..].chars().count() <= LONGEST);
        let endless = "말이 끝나지 않아 ".repeat(40);
        assert_eq!(tail(&endless), endless.len());
    }

    #[test]
    fn sounds_that_are_often_confused_are_close() {
        let apart = |a: &str, b: &str| apart(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        assert_eq!(apart("소티", "소띠"), 0.0);
        assert!(apart("링크가", "잉크가") <= APART && apart("집만", "짐만") <= APART);
        assert!(apart("비행받으러", "기름값으로") > APART);
    }
}
