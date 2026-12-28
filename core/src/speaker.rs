//! 화자 구분 모델이 낸 발화 시간을 정리하고 구간의 글을 화자별로 나눈다.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::state::Segment;

/// 이보다 짧은 발화는 버린다. 단어 하나를 말하기에도 짧은 시간이다.
///
/// 처음 나온 화자의 짧은 발화처럼 모델이 화자를 확신하지 못하는 구간에서는 확률이 기준값을 수십 ms만 넘기도 한다.
/// 그런 값으로 화자를 정하면 틀리므로 그 구간은 화자를 표시하지 않는다.
pub const MIN_TURN_MS: i64 = 200;

/// 단어가 어느 화자의 발화 시간과도 겹치지 않을 때, 이 거리 안에 있는 가장 가까운 발화의 화자를 쓴다.
pub const NEAREST_MS: i64 = 300;

/// 한 사람이 말하는 도중에 다른 화자로 잡힌 조각이 이보다 길면(ms) 그대로 둔다.
const MAX_FLIP_MS: i64 = 1500;

/// 그 조각을 말하는 동안 앞뒤 화자가 적어도 이만큼(%)은 말하고 있어야 앞뒤 화자의 글로 본다.
///
/// 모델이 한 사람의 말에 다른 화자를 겹쳐 잡으면 거의 모두 겹치고, 정말 끼어든 말은 앞사람이 잠깐 쉬거나 말을 마친 때가 많다.
const MIN_FLIP_PERCENT: i64 = 90;

/// 남이 말하는 도중에 끼어들어 하는 짧은 대답. 부호가 없어도 앞사람의 문장에 붙이지 않는다.
const REPLIES: [&str; 14] = [
    "네",
    "예",
    "응",
    "아",
    "네네",
    "예예",
    "네네네",
    "예예예",
    "그렇죠",
    "맞아요",
    "맞습니다",
    "그럼요",
    "그래요",
    "그렇군요",
];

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
    /// 이 글의 단어들. 단어 타임스탬프가 없으면 비어 있다.
    pub words: std::ops::Range<usize>,
}

/// 대화에 참여한 화자들과 각자 말한 시간의 합(ms). 화자가 한 명이면 비어 있다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cast(Vec<(i32, i64)>);

impl Cast {
    pub fn of<'a>(segments: impl IntoIterator<Item = &'a Segment>) -> Self {
        let segments: Vec<&Segment> = segments.into_iter().collect();
        let seen = segments.iter().filter_map(|segment| segment.heard.as_ref()).flat_map(|heard| &heard.seen);
        Self::count(segments.iter().map(|segment| &segment.turns[..]), &seen.copied().collect())
    }

    /// 사용자가 화자를 바꾸기 전에 모델이 구한 값으로 센 것.
    pub fn heard<'a>(segments: impl IntoIterator<Item = &'a Segment>) -> Self {
        Self::count(segments.into_iter().map(Segment::heard), &BTreeSet::new())
    }

    /// `seen`은 말한 시간이 짧아도 빼지 않을 화자.
    fn count<'a>(segments: impl IntoIterator<Item = &'a [SpeakerTurn]>, seen: &BTreeSet<i32>) -> Self {
        // 화자마다 말한 시간의 합과 가장 길게 이어 말한 시간.
        let mut spoken: BTreeMap<i32, (i64, i64)> = BTreeMap::new();
        for turns in segments {
            for turn in turns {
                let length = turn.end_ms - turn.start_ms;
                let (total, longest) = spoken.entry(turn.speaker).or_default();
                (*total, *longest) = (*total + length, length.max(*longest));
            }
        }
        let all: i64 = spoken.values().map(|(total, _)| total).sum();
        spoken.retain(|speaker, (total, longest)| {
            let long = *longest >= MIN_SPEAKER_MS || *total * 100 >= all * MIN_SPEAKER_PERCENT;
            *total > 0 && seen.contains(speaker) || *total >= MIN_SPEAKER_MS && long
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

/// 같은 음성에서 다시 구한 화자의 번호를, 지금 보이는 번호와 가장 많이 겹치게 바꾼다.
///
/// `before`와 `after`는 구간의 순서가 같다. 두 번호를 하나씩만 짝지으며, 이름을 붙인 화자(`named`)의 겹친 시간을 먼저 크게 하고 그다음에
/// 모두의 겹친 시간을 크게 한다. 둘 가운데 짧게 말한 쪽의 반도 겹치지 않으면 다른 사람으로 보고 짝짓지 않는다. 짝이 없는 화자에게는 말한 순서대로 `used`보다 큰 번호를 준다. `used`는 기록에서 쓴 가장 큰 번호다.
pub fn renumber(before: &[&[SpeakerTurn]], after: &mut [Vec<SpeakerTurn>], named: &[i32], used: i32) {
    debug_assert_eq!(before.len(), after.len());
    // 처음 말한 순서.
    let mut fresh: Vec<i32> = Vec::new();
    for turn in after.iter().flatten() {
        if !fresh.contains(&turn.speaker) {
            fresh.push(turn.speaker);
        }
    }
    let mut shared: BTreeMap<i32, Vec<i64>> = BTreeMap::new();
    for (before, after) in before.iter().zip(after.iter()) {
        for old in *before {
            for new in after {
                let overlap = old.end_ms.min(new.end_ms) - old.start_ms.max(new.start_ms);
                if overlap > 0 {
                    let at = fresh.iter().position(|speaker| *speaker == new.speaker).unwrap_or_default();
                    shared.entry(old.speaker).or_insert_with(|| vec![0; fresh.len()])[at] += overlap;
                }
            }
        }
    }

    let heard: Vec<i64> = (0..fresh.len()).map(|at| shared.values().map(|overlaps| overlaps[at]).sum()).collect();

    // 다시 구한 화자 가운데 짝지은 것의 집합마다, 지금까지의 번호로 만들 수 있는 가장 좋은 짝. 모델의 화자는 많아야 여덟 명이다.
    type Pairs = Vec<(usize, i32)>;
    let mut best: BTreeMap<u32, ((i64, i64), Pairs)> = BTreeMap::from([(0, ((0, 0), Vec::new()))]);
    for (&old, overlaps) in &shared {
        let said: i64 = overlaps.iter().sum();
        let same = |at: usize, overlap: i64| overlap > 0 && overlap * 2 >= said.min(heard[at]);
        for (taken, (score, pairs)) in best.clone() {
            for (at, &overlap) in overlaps.iter().enumerate().filter(|&(at, &ms)| taken >> at & 1 == 0 && same(at, ms))
            {
                let kept = if named.contains(&old) { overlap } else { 0 };
                let score = (score.0 + kept, score.1 + overlap);
                let entry = best.entry(taken | 1 << at).or_default();
                if score > entry.0 {
                    *entry = (score, [&pairs[..], &[(at, old)]].concat());
                }
            }
        }
    }
    let pairs = best.into_values().max_by_key(|(score, _)| *score).map(|(_, pairs)| pairs).unwrap_or_default();
    let mut next = used;
    let numbers: Vec<i32> = (0..fresh.len())
        .map(|at| {
            pairs.iter().find(|pair| pair.0 == at).map(|pair| pair.1).unwrap_or_else(|| {
                next += 1;
                next
            })
        })
        .collect();
    for turn in after.iter_mut().flatten() {
        if let Some(at) = fresh.iter().position(|speaker| *speaker == turn.speaker) {
            turn.speaker = numbers[at];
        }
    }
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
/// 한 사람이 말하는 도중에 한두 단어만 다른 화자로 잡힌 것은 그 사람의 글로 본다([`mend`]).
/// 단어 타임스탬프가 없으면 가장 오래 말한 화자 한 명의 글로 본다. `turns`가 비어 있으면 빈 목록.
pub fn split(text: &str, words: &[Word], turns: &[SpeakerTurn]) -> Vec<SpeakerRun> {
    let Some(main) = dominant(turns) else {
        return Vec::new();
    };
    if words.is_empty() {
        return vec![SpeakerRun { speaker: main, text: text.to_owned(), words: 0..0 }];
    }

    // 원문의 띄어쓰기와 문장 부호를 지키려고 단어가 글의 어디에 있는지 찾는다. 찾지 못하면 단어를 공백으로 잇는다.
    let offsets = locate(text, words);
    // 단어에는 부호가 없고 글에만 있을 수 있다.
    let marks: Vec<Mark> = (0..words.len())
        .map(|i| {
            Mark::of(match &offsets {
                Some(offsets) => &text[offsets[i]..offsets.get(i + 1).copied().unwrap_or(text.len())],
                None => &words[i].text,
            })
        })
        .collect();

    // 화자를 알 수 없는 단어는 앞 단어의 화자를, 맨 앞의 알 수 없는 단어는 뒤에 처음 나오는 화자를 따른다.
    let known = choose(words, turns, &marks);
    let mut previous = known.iter().flatten().next().copied().unwrap_or(main);
    let mut speakers: Vec<i32> = known
        .into_iter()
        .map(|speaker| {
            previous = speaker.unwrap_or(previous);
            previous
        })
        .collect();
    mend(&mut speakers, words, turns, &marks);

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
            runs.push(SpeakerRun { speaker: speakers[first], text: piece, words: first..i });
        }
        first = i;
    }
    runs
}

/// 글에서 본 단어의 모습.
#[derive(Clone, Copy)]
struct Mark {
    /// 문장을 끝맺는지 여부.
    ends: bool,
    /// 남의 말에 끼어들어 하는 짧은 대답인지 여부.
    reply: bool,
}

impl Mark {
    fn of(text: &str) -> Self {
        let word = text.trim_matches(|c: char| !c.is_alphanumeric());
        Self { ends: ends_sentence(text), reply: REPLIES.contains(&word) }
    }
}

/// 단어마다 발화 시간이 가장 많이 겹치는 화자. 알 수 없으면 `None`.
///
/// 두 화자와 똑같이 겹친 단어는 글을 보고 정한다. 말이 넘어가는 자리에서는 두 사람의 발화가 겹쳐 잡히므로, 앞에서 하던 문장은 끝날
/// 때까지 앞사람의 것이고 그 뒤는 뒷사람의 것이다. 대답만 겹쳤으면 앞사람이 아닌 쪽이 한 말이다.
fn choose(words: &[Word], turns: &[SpeakerTurn], marks: &[Mark]) -> Vec<Option<i32>> {
    let closest: Vec<Vec<i32>> = words.iter().map(|word| closest(word.start_ms, word.end_ms, turns)).collect();
    let mut chosen: Vec<Option<i32>> = closest
        .iter()
        .map(|speakers| match speakers[..] {
            [speaker] => Some(speaker),
            _ => None,
        })
        .collect();
    let mut first = 0;
    while first < words.len() {
        if closest[first].len() < 2 {
            first += 1;
            continue;
        }
        let end = (first..words.len()).find(|&i| closest[i].len() < 2).unwrap_or(words.len());
        let before = chosen[..first].iter().rev().flatten().next().copied();
        let after = chosen[end..].iter().flatten().next().copied();
        let continues = first > 0 && !marks[first - 1].ends;
        let turned = if continues { (first..end).find(|&i| marks[i].ends).map_or(end, |i| i + 1) } else { first };
        let mut start = first;
        for sentence in marks[first..end].split_inclusive(|mark| mark.ends) {
            // 앞에서 하던 문장의 끝("그게 맞습니다.")일 수도 있다. 앞뒤가 같은 사람일 때만 끼어든 대답으로 본다.
            let ends = sentence.iter().any(|mark| mark.ends);
            let ending = start == first && continues && ends && before != after;
            let replied = !ending && before.is_some() && sentence.iter().all(|mark| mark.reply);
            // 앞사람의 발화가 이어지는 동안 길게 말하고 끝맺은 것은 잘못 잡힌 것이 아니라 정말 한 말이다.
            let length = words[start + sentence.len() - 1].end_ms - words[start].start_ms;
            let apart = !replied && ends && before == after && length > MAX_FLIP_MS;
            for i in start..start + sentence.len() {
                let speakers = &closest[i];
                let [one, other] = if i < turned { [before, after] } else { [after, before] };
                let fits = |speaker: &i32| speakers.contains(speaker);
                chosen[i] = if apart {
                    speakers.first().copied()
                } else if replied {
                    speakers.iter().copied().find(|&speaker| Some(speaker) != before)
                } else {
                    one.filter(fits).or(other.filter(fits)).or(speakers.first().copied())
                };
            }
            start += sentence.len();
        }
        first = end;
    }
    chosen
}

/// 한 사람이 말하는 도중에 다른 화자로 잡힌 짧은 조각을 그 사람의 글로 바꾼다.
///
/// 앞뒤가 같은 화자이고, 문장을 끝맺지 않고, 대답이 아니고, 그동안 앞뒤 화자도 말하고 있던 조각만 바꾼다. 하나라도 아니면 정말
/// 끼어든 말일 수 있다.
fn mend(speakers: &mut [i32], words: &[Word], turns: &[SpeakerTurn], marks: &[Mark]) {
    loop {
        // 바뀌는 곳마다 앞에서부터의 범위.
        let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
        for i in 0..speakers.len() {
            match runs.last_mut() {
                Some(run) if speakers[run.start] == speakers[i] => run.end = i + 1,
                _ => runs.push(i..i + 1),
            }
        }
        let flip = |around: &[std::ops::Range<usize>]| {
            let [before, run, after] = around else { return None };
            let speaker = speakers[before.start];
            let inside = &marks[run.clone()];
            let replied = inside.iter().all(|mark| mark.reply);
            if speaker != speakers[after.start] || replied || inside.iter().any(|mark| mark.ends) {
                return None;
            }
            let (start, end) =
                (words[run.start].start_ms, words[run.end - 1].end_ms.max(words[run.start].start_ms + 1));
            let length = end - start;
            let spoken = overlap(start, end, turns.iter().filter(|turn| turn.speaker == speaker));
            let fits = length <= MAX_FLIP_MS && spoken * 100 >= length * MIN_FLIP_PERCENT;
            fits.then(|| (length, run.clone(), speaker))
        };
        // 두 사람의 짧은 조각이 이어지면 어느 쪽이 낀 것인지 모른다. 짧은 것부터 바꾸면 화자의 번호와 상관없이 정해진다.
        let Some((_, run, speaker)) = runs.windows(3).filter_map(flip).min_by_key(|(length, ..)| *length) else {
            return;
        };
        speakers[run].fill(speaker);
    }
}

/// 문장을 끝맺는 부호로 끝나는지 여부. 닫는 따옴표와 괄호는 건너뛴다.
fn ends_sentence(text: &str) -> bool {
    let closing = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '”' | '’' | ')' | ']' | '」' | '』');
    text.trim_end_matches(closing).ends_with(['.', '?', '!', '…', '。', '？', '！', '؟', '।'])
}

/// 주어진 시간과 겹치는 발화 시간의 합(ms).
fn overlap<'a>(start_ms: i64, end_ms: i64, turns: impl Iterator<Item = &'a SpeakerTurn>) -> i64 {
    turns.map(|turn| (end_ms.min(turn.end_ms) - start_ms.max(turn.start_ms)).max(0)).sum()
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

/// 주어진 시간과 가장 많이 겹치는 화자들. 똑같이 겹치면 여럿이고, 발화가 짧은 화자가 먼저다. 겹치는 화자가 없으면
/// [`NEAREST_MS`] 안의 가장 가까운 화자 한 명이고, 그것도 없으면 비어 있다.
fn closest(start_ms: i64, end_ms: i64, turns: &[SpeakerTurn]) -> Vec<i32> {
    let end_ms = end_ms.max(start_ms + 1);
    let length = |turn: &SpeakerTurn| turn.end_ms - turn.start_ms;
    // 화자마다 겹친 시간과, 겹친 발화 가운데 가장 짧은 것의 길이.
    let mut spoken: BTreeMap<i32, (i64, i64)> = BTreeMap::new();
    for turn in turns {
        let shared = overlap(start_ms, end_ms, std::iter::once(turn));
        if shared > 0 {
            let (total, shortest) = spoken.entry(turn.speaker).or_insert((0, i64::MAX));
            (*total, *shortest) = (*total + shared, (*shortest).min(length(turn)));
        }
    }
    if let Some(most) = spoken.values().map(|(total, _)| *total).max() {
        let mut speakers: Vec<(i64, i32)> = spoken
            .into_iter()
            .filter(|(_, (total, _))| *total == most)
            .map(|(speaker, (_, shortest))| (shortest, speaker))
            .collect();
        speakers.sort_unstable();
        return speakers.into_iter().map(|(_, speaker)| speaker).collect();
    }
    let gap = |turn: &SpeakerTurn| (turn.start_ms - end_ms).max(start_ms - turn.end_ms).max(0);
    let nearest = turns.iter().min_by_key(|turn| (gap(turn), length(turn)));
    nearest.filter(|turn| gap(turn) <= NEAREST_MS).map(|turn| turn.speaker).into_iter().collect()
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

    /// [`renumber`] 뒤의 화자 번호. 구간마다 (화자, 시작, 끝)을 적는다.
    fn renumbered(before: &[&[(i32, i64, i64)]], after: &[&[(i32, i64, i64)]], named: &[i32], used: i32) -> Vec<i32> {
        let read = |parts: &[&[(i32, i64, i64)]]| -> Vec<Vec<SpeakerTurn>> {
            parts.iter().map(|part| part.iter().map(|&(who, from, to)| turn(who, from, to)).collect()).collect()
        };
        let (before, mut after) = (read(before), read(after));
        renumber(&before.iter().map(Vec::as_slice).collect::<Vec<_>>(), &mut after, named, used);
        after.iter().flatten().map(|turn| turn.speaker).collect()
    }

    #[test]
    fn the_same_people_keep_their_numbers() {
        // 다시 구할 때는 번호를 다른 순서로 매겼다.
        let before: [&[_]; 2] = [&[(1, 0, 3000)], &[(2, 0, 2000), (1, 2000, 5000)]];
        let after: [&[_]; 2] = [&[(2, 0, 2900)], &[(1, 100, 2000), (2, 2100, 5000)]];
        assert_eq!(renumbered(&before, &after, &[], 2), [1, 2, 1]);
    }

    #[test]
    fn a_split_person_becomes_one_and_a_merged_one_gets_a_new_number() {
        // 1번과 3번이 한 사람이고, 2번은 두 사람이다.
        let before: [&[_]; 4] = [&[(1, 0, 9000)], &[(3, 0, 4000)], &[(2, 0, 5000)], &[(2, 0, 3000)]];
        let after: [&[_]; 4] = [&[(1, 0, 9000)], &[(1, 0, 4000)], &[(2, 0, 5000)], &[(3, 0, 3000)]];
        assert_eq!(renumbered(&before, &after, &[], 3), [1, 1, 2, 4]);
        // 이름을 붙인 번호는 짧게 말했어도 남는다.
        assert_eq!(renumbered(&before, &after, &[3], 3), [3, 3, 2, 4]);
    }

    #[test]
    fn people_are_paired_to_overlap_the_most_in_all() {
        // 1번은 다시 구한 1번과 가장 많이 겹치지만, 2번과 짝지어야 모두의 합이 크다.
        let before: [&[_]; 3] = [&[(1, 0, 5000)], &[(1, 0, 4000)], &[(2, 0, 4500)]];
        let after: [&[_]; 3] = [&[(1, 0, 5000)], &[(2, 0, 4000)], &[(1, 0, 4500)]];
        assert_eq!(renumbered(&before, &after, &[], 2), [2, 1, 2]);
    }

    #[test]
    fn a_name_does_not_move_to_someone_else() {
        // 1번과 2번이 다시 구하니 한 사람이다. 2번은 새로 나온 다른 사람과 잠깐 겹쳤을 뿐이다.
        let before: [&[_]; 3] = [&[(1, 0, 9000)], &[(2, 0, 5000)], &[(2, 0, 300), (3, 300, 8000)]];
        let after: [&[_]; 3] = [&[(1, 0, 9000)], &[(1, 0, 5000)], &[(2, 0, 8000)]];
        assert_eq!(renumbered(&before, &after, &[1, 2], 3), [1, 1, 3]);
    }

    #[test]
    fn people_nobody_saw_before_get_unused_numbers() {
        assert_eq!(renumbered(&[&[], &[]], &[&[(4, 0, 900)], &[(2, 0, 900), (4, 900, 1800)]], &[], 6), [7, 8, 7]);
        assert!(renumbered(&[&[(1, 0, 900)]], &[&[]], &[1], 1).is_empty());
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
    fn a_word_or_two_taken_from_the_middle_of_a_sentence_go_back() {
        let words = [
            word("다음", 0, 300),
            word("주에는", 300, 700),
            word("먼저", 700, 1000),
            word("모아", 1000, 1300),
            word("두고", 1300, 1600),
            word("보면서", 1600, 2100),
        ];
        let text = "다음 주에는 먼저 모아 두고 보면서";
        for (a, b) in [(1, 2), (2, 1)] {
            // 한 사람이 끝까지 말하는데 모델이 0.6초 동안 다른 사람도 말한다고 봤다.
            let turns = clean_turns(vec![turn(a, 0, 2100), turn(b, 900, 1500)]);
            assert_eq!(runs(text, &words, &turns), expect(&[(a, text)]), "{a}");
            // 앞뒤 화자가 말을 멈춘 사이에 한 말은 부호가 없어도 끼어든 말일 수 있다.
            let turns = clean_turns(vec![turn(a, 0, 1000), turn(b, 1000, 1300), turn(a, 1300, 2100)]);
            assert_eq!(
                runs(text, &words, &turns),
                expect(&[(a, "다음 주에는 먼저"), (b, "모아"), (a, "두고 보면서")]),
                "{a}"
            );
        }
    }

    #[test]
    fn what_someone_else_said_in_between_stays_apart() {
        // 앞사람이 말을 이어 가는 동안 겹쳐서 한 대답이다.
        let said = |reply: &[(&str, i64, i64)], text: &str| {
            let mut words = vec![word("그건", 0, 400), word("제가", 400, 900)];
            words.extend(reply.iter().map(|&(text, start, end)| word(text, start, end)));
            words.extend([word("다시", 2600, 2900), word("볼게요.", 2900, 3400)]);
            runs(text, &words, &[turn(2, 0, 3400), turn(1, 850, 2550)])
        };
        for (reply, words) in [
            ("네.", &[("네.", 900, 1300)][..]),
            ("맞아요.", &[("맞아요.", 900, 1500)]),
            ("아 그래요?", &[("아", 900, 1100), ("그래요?", 1100, 1700)]),
        ] {
            let text = format!("그건 제가 {reply} 다시 볼게요.");
            assert_eq!(said(words, &text), expect(&[(2, "그건 제가"), (1, reply), (2, "다시 볼게요.")]));
        }
        // 단어에는 부호가 없어도 글에 있으면 끝맺은 말이다.
        let words = [("맞아요", 900, 1500)];
        assert_eq!(
            said(&words, "그건 제가 맞아요. 다시 볼게요."),
            expect(&[(2, "그건 제가"), (1, "맞아요."), (2, "다시 볼게요.")])
        );
        // 앞사람이 쉬는 동안 한 말은 부호가 없고 길어도 그 사람의 말이다.
        let words = [
            ("그건", 0, 400),
            ("제가", 400, 900),
            ("저는", 1000, 1600),
            ("달라서", 1600, 2500),
            ("볼게요.", 2600, 3400),
        ];
        let words = words.map(|(text, start, end)| word(text, start, end));
        let turns = [turn(2, 0, 950), turn(1, 950, 2550), turn(2, 2550, 3400)];
        let expected = expect(&[(2, "그건 제가"), (1, "저는 달라서"), (2, "볼게요.")]);
        assert_eq!(runs("그건 제가 저는 달라서 볼게요.", &words, &turns), expected);
    }

    #[test]
    fn words_shared_by_two_people_follow_the_sentence() {
        // 앞사람이 문장을 끝맺기 전에 뒷사람의 발화가 겹쳐 잡혔다.
        let words = [
            word("이쪽이", 0, 400),
            word("좋을", 400, 700),
            word("것", 700, 900),
            word("같습니다.", 900, 1500),
            word("그런데", 1500, 1900),
            word("저건", 2000, 2300),
            word("어때요?", 2300, 2800),
        ];
        let text = "이쪽이 좋을 것 같습니다. 그런데 저건 어때요?";
        for (a, b) in [(1, 2), (2, 1)] {
            let split = expect(&[(a, "이쪽이 좋을 것 같습니다."), (b, "그런데 저건 어때요?")]);
            for turns in [[turn(a, 0, 1900), turn(b, 900, 2800)], [turn(a, 0, 1900), turn(b, 900, 9000)]] {
                assert_eq!(runs(text, &words, &clean_turns(turns.to_vec())), split, "{a}");
            }
        }
        // 구간이 겹친 말로 시작하거나 끝난다.
        let shared = [turn(1, 0, 1500), turn(2, 0, 2800)];
        assert_eq!(runs(text, &words, &shared), expect(&[(2, text)]));
        let shared = [turn(1, 0, 2800), turn(2, 1500, 2800)];
        assert_eq!(runs(text, &words, &shared), expect(&[(1, text)]));
    }

    #[test]
    fn a_long_sentence_over_someone_talking_stays_apart() {
        // 앞사람의 발화가 끊기지 않은 것으로 잡혔지만, 끝맺은 문장이 길어 잘못 잡힌 것으로 볼 수 없다.
        let words = [
            word("그래서", 0, 500),
            word("저는", 500, 1000),
            word("그건", 1000, 1500),
            word("어제", 1500, 2100),
            word("끝냈어요.", 2100, 2900),
            word("다시", 2900, 3300),
            word("볼게요.", 3300, 4000),
        ];
        let text = "그래서 저는 그건 어제 끝냈어요. 다시 볼게요.";
        for (a, b) in [(1, 2), (2, 1)] {
            let turns = clean_turns(vec![turn(a, 0, 4000), turn(b, 1000, 2900)]);
            let split = [(a, "그래서 저는"), (b, "그건 어제 끝냈어요."), (a, "다시 볼게요.")];
            assert_eq!(runs(text, &words, &turns), expect(&split));
        }
    }

    #[test]
    fn a_reply_over_someone_talking_belongs_to_the_other_person() {
        for reply in ["네.", "네", "네네", "맞아요", "그렇죠,"] {
            let words =
                [word("그건", 0, 400), word("제가", 400, 900), word(reply, 900, 1300), word("볼게요.", 1300, 1900)];
            let text = format!("그건 제가 {reply} 볼게요.");
            for (a, b) in [(1, 2), (2, 1)] {
                let split = expect(&[(a, "그건 제가"), (b, reply), (a, "볼게요.")]);
                assert_eq!(runs(&text, &words, &clean_turns(vec![turn(a, 0, 1900), turn(b, 900, 1300)])), split);
            }
        }
        // 대답과 같은 말로 문장을 끝맺었다.
        let words = [
            word("그게", 0, 500),
            word("맞습니다.", 500, 1000),
            word("그럼", 1000, 1400),
            word("시작하죠.", 1400, 2000),
        ];
        assert_eq!(
            runs("그게 맞습니다. 그럼 시작하죠.", &words, &[turn(1, 0, 1000), turn(2, 500, 2000)]),
            expect(&[(1, "그게 맞습니다."), (2, "그럼 시작하죠.")])
        );
        // 말을 넘겨받은 사람이 대답하고 이어 말한다.
        let words = [
            word("끝났습니다.", 0, 800),
            word("네.", 800, 1000),
            word("그럼", 1000, 1400),
            word("시작하죠.", 1400, 2000),
        ];
        assert_eq!(
            runs("끝났습니다. 네. 그럼 시작하죠.", &words, &[turn(1, 0, 1000), turn(2, 800, 2000)]),
            expect(&[(1, "끝났습니다."), (2, "네. 그럼 시작하죠.")])
        );
    }

    #[test]
    fn people_talking_in_turn_without_punctuation_stay_two() {
        let words = [word("언제", 0, 400), word("내일", 500, 900), word("몇", 1000, 1300), word("세", 1400, 1700)];
        let turns = [turn(1, 0, 450), turn(2, 450, 950), turn(1, 950, 1350), turn(2, 1350, 1800)];
        assert_eq!(runs("언제 내일 몇 세", &words, &turns), expect(&[(1, "언제"), (2, "내일"), (1, "몇"), (2, "세")]));
    }

    /// 화자의 번호를 바꿔도 글은 같은 곳에서 나뉘어야 한다.
    #[test]
    fn speaker_numbers_do_not_decide_who_said_it() {
        let mut seed = 7_u32;
        let mut pick = |count: i64| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            i64::from(seed >> 16) % count
        };
        for round in 0..3000 {
            let (mut at, mut words, mut turns) = (0, Vec::new(), Vec::new());
            for _ in 0..12 {
                let length = 80 * (1 + pick(8));
                words.push(word(["가", "나.", "다"][pick(3) as usize], at, at + length));
                at += length + 80 * pick(3);
            }
            for i in 0..8 {
                let start = 80 * pick(at / 80);
                // 시작과 끝이 모두 같은 두 발화는 번호 말고는 가릴 것이 없다.
                turns.push(turn(1 + pick(3) as i32, start, start + 200 + 80 * pick(20) + i));
            }
            let text = words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>().join(" ");
            let plain = runs(&text, &words, &clean_turns(turns.clone()));
            let swapped = |speaker: i32| 4 - speaker;
            turns.iter_mut().for_each(|turn| turn.speaker = swapped(turn.speaker));
            let mut other = runs(&text, &words, &clean_turns(turns));
            other.iter_mut().for_each(|(speaker, _)| *speaker = swapped(*speaker));
            assert_eq!(plain, other, "round {round}");
        }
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
