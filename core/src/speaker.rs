//! 화자 구분 모델이 낸 발화 시간을 정리하고 구간의 글을 화자별로 나눈다.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::state::Segment;

/// 이보다 짧은 발화는 버린다. 단어 하나를 말하기에도 짧은 시간이다.
///
/// 처음 나온 화자의 짧은 발화처럼 모델이 화자를 확신하지 못하는 구간에서는 확률이 기준값을 수십 ms만 넘기도 한다.
/// 그런 값으로 화자를 정하면 틀리므로 그 구간은 화자를 표시하지 않는다.
pub const MIN_TURN_MS: i64 = 200;

/// 단어가 어느 화자의 발화 시간과도 겹치지 않을 때, 이 거리 안에 있는 가장 가까운 발화의 화자를 쓴다.
pub const NEAREST_MS: i64 = 300;

/// 말한 시간의 합이 이보다 짧은 화자는 잘못 잡힌 것으로 본다.
const MIN_SPEAKER_MS: i64 = 600;

/// 한 번에 [`MIN_SPEAKER_MS`]만큼 말한 적이 없으면, 말한 시간의 합이 전체에서 이 비율(%)은 되어야 화자로 본다.
///
/// 오래 받아쓰면 잘못 잡힌 짧은 발화의 합도 [`MIN_SPEAKER_MS`]를 넘는다.
const MIN_SPEAKER_PERCENT: i64 = 1;

/// 단어 하나와 그 단어가 발화된 시각. 시각은 구간의 시작을 0으로 센다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Word {
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// 화자 한 명이 이어서 말한 시간. 화자 번호는 1부터 센다. 시각은 구간의 시작을 0으로 센다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeakerTurn {
    pub speaker: i32,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// 한 화자가 이어서 말한 글.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeakerRun {
    pub speaker: i32,
    pub text: String,
}

/// 대화에 참여한 화자들과 각자 말한 시간의 합(ms). 화자가 한 명이면 비어 있다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cast(Vec<(i32, i64)>);

impl Cast {
    pub fn of<'a>(segments: impl IntoIterator<Item = &'a Segment>) -> Self {
        // 화자마다 말한 시간의 합과 가장 길게 이어 말한 시간.
        let mut spoken: BTreeMap<i32, (i64, i64)> = BTreeMap::new();
        for turn in segments.into_iter().flat_map(|s| &s.turns) {
            let length = turn.end_ms - turn.start_ms;
            let (total, longest) = spoken.entry(turn.speaker).or_default();
            (*total, *longest) = (*total + length, length.max(*longest));
        }
        let all: i64 = spoken.values().map(|(total, _)| total).sum();
        spoken.retain(|_, (total, longest)| {
            *total >= MIN_SPEAKER_MS && (*longest >= MIN_SPEAKER_MS || *total * 100 >= all * MIN_SPEAKER_PERCENT)
        });
        if spoken.len() < 2 {
            return Self::default();
        }
        Self(spoken.into_iter().map(|(speaker, (total, _))| (speaker, total)).collect())
    }

    /// 화자의 수. 한 명이면 0.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// 화자 번호와 전체에서 그 화자가 말한 비율(%). 비율의 합은 100이다.
    pub fn shares(&self) -> Vec<(i32, u32)> {
        let all: i64 = self.0.iter().map(|(_, total)| total).sum();
        let mut shares: Vec<_> = self.0.iter().map(|&(speaker, total)| (speaker, (total * 100 / all) as u32)).collect();
        // 버린 소수 부분이 큰 화자부터 1씩 더한다.
        let left = 100 - shares.iter().map(|(_, share)| share).sum::<u32>();
        let mut order: Vec<usize> = (0..shares.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(self.0[i].1 * 100 % all));
        order.into_iter().take(left as usize).for_each(|i| shares[i].1 += 1);
        shares
    }

    /// 발화 시간 가운데 대화에 참여한 화자의 것.
    pub fn turns(&self, turns: &[SpeakerTurn]) -> Vec<SpeakerTurn> {
        turns.iter().filter(|turn| self.0.iter().any(|(speaker, _)| *speaker == turn.speaker)).copied().collect()
    }
}

/// [`MIN_TURN_MS`] 이상인 발화 시간만 남겨 시작 시각 순서로 돌려준다.
pub fn clean_turns(mut turns: Vec<SpeakerTurn>) -> Vec<SpeakerTurn> {
    turns.retain(|t| t.end_ms - t.start_ms >= MIN_TURN_MS);
    turns.sort_by_key(|t| (t.start_ms, t.speaker));
    turns
}

/// 구간에서 가장 오래 말한 화자. 길이가 같으면 먼저 말한 화자.
pub fn dominant(turns: &[SpeakerTurn]) -> Option<i32> {
    let mut totals: Vec<(i32, i64)> = Vec::new();
    for turn in turns {
        let length = turn.end_ms - turn.start_ms;
        match totals.iter_mut().find(|(speaker, _)| *speaker == turn.speaker) {
            Some((_, total)) => *total += length,
            None => totals.push((turn.speaker, length)),
        }
    }
    totals.into_iter().reduce(|best, next| if next.1 > best.1 { next } else { best }).map(|(speaker, _)| speaker)
}

/// `text`를 화자가 바뀌는 곳에서 나눈다.
///
/// 단어 타임스탬프가 있으면 단어마다 발화 시간이 가장 많이 겹치는 화자를 고르고, 같은 화자가 이어진 단어를 한 덩어리로 묶는다.
/// 단어 타임스탬프가 없으면 가장 오래 말한 화자 한 명의 글로 본다. `turns`가 비어 있으면 빈 목록.
pub fn split(text: &str, words: &[Word], turns: &[SpeakerTurn]) -> Vec<SpeakerRun> {
    let Some(main) = dominant(turns) else {
        return Vec::new();
    };
    if words.is_empty() {
        return vec![SpeakerRun { speaker: main, text: text.to_owned() }];
    }

    // 화자를 알 수 없는 단어는 앞 단어의 화자를, 맨 앞의 알 수 없는 단어는 뒤에 처음 나오는 화자를 따른다.
    let known: Vec<Option<i32>> = words.iter().map(|w| speaker_at(w.start_ms, w.end_ms, turns)).collect();
    let mut previous = known.iter().flatten().next().copied().unwrap_or(main);
    let speakers: Vec<i32> = known
        .into_iter()
        .map(|speaker| {
            previous = speaker.unwrap_or(previous);
            previous
        })
        .collect();

    // 원문의 띄어쓰기와 문장 부호를 지키려고 단어가 글의 어디에 있는지 찾는다. 찾지 못하면 단어를 공백으로 잇는다.
    let offsets = locate(text, words);

    let mut runs = Vec::new();
    let mut first = 0;
    for i in 1..=words.len() {
        if i < words.len() && speakers[i] == speakers[first] {
            continue;
        }
        let piece = match &offsets {
            Some(offsets) => {
                let from = if first == 0 { 0 } else { offsets[first] };
                let to = offsets.get(i).copied().unwrap_or(text.len());
                text[from..to].trim().to_owned()
            }
            None => words[first..i].iter().map(|w| w.text.trim()).collect::<Vec<_>>().join(" "),
        };
        if !piece.is_empty() {
            runs.push(SpeakerRun { speaker: speakers[first], text: piece });
        }
        first = i;
    }
    runs
}

/// 단어마다 글에서 시작하는 위치. 순서대로 찾지 못하는 단어가 있으면 `None`.
pub(crate) fn locate(text: &str, words: &[Word]) -> Option<Vec<usize>> {
    let mut cursor = 0;
    words
        .iter()
        .map(|word| {
            let token = word.text.trim();
            if token.is_empty() {
                return None;
            }
            let at = cursor + text[cursor..].find(token)?;
            cursor = at + token.len();
            Some(at)
        })
        .collect()
}

/// 주어진 시간과 가장 많이 겹치는 화자. 겹치는 화자가 없으면 [`NEAREST_MS`] 안의 가장 가까운 화자.
fn speaker_at(start_ms: i64, end_ms: i64, turns: &[SpeakerTurn]) -> Option<i32> {
    let end_ms = end_ms.max(start_ms + 1);
    let mut overlap: BTreeMap<i32, i64> = BTreeMap::new();
    for turn in turns {
        let shared = end_ms.min(turn.end_ms) - start_ms.max(turn.start_ms);
        if shared > 0 {
            *overlap.entry(turn.speaker).or_default() += shared;
        }
    }
    let most = overlap.into_iter().reduce(|best, next| if next.1 > best.1 { next } else { best });
    if let Some((speaker, _)) = most {
        return Some(speaker);
    }
    let gap = |turn: &SpeakerTurn| (turn.start_ms - end_ms).max(start_ms - turn.end_ms).max(0);
    turns.iter().min_by_key(|turn| gap(turn)).filter(|turn| gap(turn) <= NEAREST_MS).map(|turn| turn.speaker)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(speaker: i32, start_ms: i64, end_ms: i64) -> SpeakerTurn {
        SpeakerTurn { speaker, start_ms, end_ms }
    }

    fn word(text: &str, start_ms: i64, end_ms: i64) -> Word {
        Word { text: text.to_owned(), start_ms, end_ms }
    }

    /// 비교하기 쉽게 (화자, 글)로 바꾼 [`split`]의 결과.
    fn runs(text: &str, words: &[Word], turns: &[SpeakerTurn]) -> Vec<(i32, String)> {
        split(text, words, turns).into_iter().map(|run| (run.speaker, run.text)).collect()
    }

    fn expect(pairs: &[(i32, &str)]) -> Vec<(i32, String)> {
        pairs.iter().map(|&(speaker, text)| (speaker, text.to_owned())).collect()
    }

    /// 구간마다 화자 한 명이 이어서 말한 대화. (화자, 말한 시간)
    fn cast(turns: impl IntoIterator<Item = (i32, i64)>) -> Cast {
        let segment = |(speaker, length)| Segment { turns: vec![turn(speaker, 0, length)], ..Segment::default() };
        Cast::of(&turns.into_iter().map(segment).collect::<Vec<_>>())
    }

    #[test]
    fn misheard_turns_do_not_add_up_to_a_speaker() {
        let hour = || std::iter::repeat_n((1, 5000), 720);
        assert!(cast(hour().chain([(2, 200); 3])).is_empty());
        // 짧은 대답만 하는 사람과, 오래 듣다가 한마디 하는 사람은 화자다.
        assert_eq!(cast([(1, 5000), (2, 300), (1, 5000), (2, 300)]).len(), 2);
        assert_eq!(cast(hour().chain([(2, 700)])).len(), 2);
        assert!(cast([(1, 5000), (2, 400)]).is_empty());
    }

    #[test]
    fn shares_add_up_to_a_hundred() {
        assert_eq!(cast([(1, 7000), (2, 1000)]).shares(), [(1, 88), (2, 12)]);
        assert_eq!(cast([(1, 1000), (2, 1000), (3, 1000)]).shares(), [(1, 34), (2, 33), (3, 33)]);
        assert_eq!(cast([(1, 3000), (2, 1000)]).shares(), [(1, 75), (2, 25)]);
        assert!(Cast::default().shares().is_empty());
    }

    #[test]
    fn turns_come_out_in_order_of_start() {
        // 모델은 화자 번호 순서로 낸다.
        let turns = vec![turn(1, 2600, 4900), turn(2, 200, 2150), turn(2, 5000, 5400)];
        assert_eq!(clean_turns(turns), [turn(2, 200, 2150), turn(1, 2600, 4900), turn(2, 5000, 5400)]);
    }

    #[test]
    fn turns_that_start_together_are_ordered_by_speaker() {
        assert_eq!(clean_turns(vec![turn(3, 0, 900), turn(1, 0, 700)]), [turn(1, 0, 700), turn(3, 0, 900)]);
    }

    #[test]
    fn a_turn_shorter_than_the_minimum_is_dropped() {
        // 8명 샘플에서 본 값: 3번이 말하는 동안 2번이 30 ms 동안 잡혔다.
        let turns = vec![turn(2, 5180, 5210), turn(3, 4720, 10740), turn(4, 100, 300)];
        assert_eq!(clean_turns(turns), [turn(4, 100, 300), turn(3, 4720, 10740)]);
    }

    #[test]
    fn a_segment_with_only_a_short_turn_has_no_speaker() {
        assert!(clean_turns(vec![turn(2, 1040, 1060)]).is_empty());
        assert!(clean_turns(Vec::new()).is_empty());
    }

    #[test]
    fn no_turns_give_no_runs() {
        assert!(split("안녕하세요.", &[], &[]).is_empty());
        assert_eq!(dominant(&[]), None);
    }

    #[test]
    fn the_speaker_who_talked_longest_is_dominant() {
        assert_eq!(dominant(&[turn(1, 0, 900), turn(2, 1000, 1800), turn(2, 2000, 2400)]), Some(2));
    }

    #[test]
    fn equal_talk_time_goes_to_the_earlier_speaker() {
        assert_eq!(dominant(&[turn(2, 0, 1000), turn(1, 1000, 2000)]), Some(2));
    }

    #[test]
    fn without_word_timestamps_the_whole_text_goes_to_the_dominant_speaker() {
        let turns = [turn(1, 0, 500), turn(2, 600, 3000)];
        assert_eq!(runs("네, 알겠습니다.", &[], &turns), expect(&[(2, "네, 알겠습니다.")]));
    }

    #[test]
    fn text_is_split_where_the_speaker_changes_and_keeps_its_punctuation() {
        let words = [
            word("회의는", 100, 500),
            word("세", 520, 700),
            word("시에", 700, 1000),
            word("합니다.", 1000, 1500),
            word("네,", 1900, 2100),
            word("알겠습니다.", 2150, 2900),
        ];
        let turns = [turn(1, 50, 1550), turn(2, 1850, 3000)];
        assert_eq!(
            runs("회의는 세 시에 합니다. 네, 알겠습니다.", &words, &turns),
            expect(&[(1, "회의는 세 시에 합니다."), (2, "네, 알겠습니다.")]),
        );
    }

    #[test]
    fn a_word_takes_the_speaker_it_overlaps_most() {
        let words = [word("하나", 0, 400), word("둘", 400, 1000), word("셋", 1000, 1500)];
        // 둘째 단어는 1번과 200 ms, 2번과 400 ms 겹친다.
        let turns = [turn(1, 0, 600), turn(2, 600, 1500)];
        assert_eq!(runs("하나 둘 셋", &words, &turns), expect(&[(1, "하나"), (2, "둘 셋")]));
    }

    #[test]
    fn a_word_outside_every_turn_follows_the_nearest_turn_or_the_previous_word() {
        let words = [word("가", 0, 300), word("나", 400, 600), word("다", 2000, 2300), word("라", 3000, 3400)];
        // "나"는 1번의 끝에서 100 ms 떨어져 있고, "다"는 어느 발화와도 멀다.
        let turns = [turn(1, 0, 300), turn(2, 2900, 3500)];
        assert_eq!(runs("가 나 다 라", &words, &turns), expect(&[(1, "가 나 다"), (2, "라")]));
    }

    #[test]
    fn leading_words_with_no_speaker_follow_the_first_known_one() {
        let words = [word("음", 0, 100), word("네", 1000, 1400)];
        assert_eq!(runs("음 네", &words, &[turn(3, 900, 1500)]), expect(&[(3, "음 네")]));
    }

    #[test]
    fn words_that_are_not_in_the_text_are_joined_with_spaces() {
        let words = [word("hello", 0, 400), word("world", 500, 900), word("again", 1200, 1600)];
        let turns = [turn(1, 0, 1000), turn(2, 1100, 1700)];
        // 글은 대문자로 시작하지만 단어는 소문자라 첫 단어의 위치를 찾지 못한다.
        assert_eq!(runs("Hello world again", &words, &turns), expect(&[(1, "hello world"), (2, "again")]));
    }

    #[test]
    fn text_without_spaces_between_words_is_kept_as_written() {
        let words = [word("今日は", 0, 500), word("晴れ", 500, 900), word("です", 900, 1300), word("はい", 1600, 1900)];
        let turns = [turn(1, 0, 1350), turn(2, 1500, 2000)];
        assert_eq!(runs("今日は晴れです。はい。", &words, &turns), expect(&[(1, "今日は晴れです。"), (2, "はい。")]));
    }
}
