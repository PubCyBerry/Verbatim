//! 이미 쓴 글에서 모델이 헷갈린 낱말과, 그 자리에 쓸 뻔한 다른 말을 찾는다.
//!
//! 글을 쓰는 동안에는 자리마다 둘째로 가까웠던 토큰만 적어 둔다([`Near`]). 다 쓴 뒤에 헷갈린 낱말에서만 그 토큰으로 갈라 써 본다. 어느 말이
//! 맞는지는 정하지 않는다.

use std::ops::Range;

use crate::{
    decoder::Near,
    generate::{Model, Pools, SCORED},
    kernels::vec,
};

/// 낱말의 모든 자리에서 다른 토큰이 이보다 많이 뒤졌으면 헷갈리지 않은 것으로 본다.
const SURE: f32 = 3.0;
/// 헷갈린 낱말에서는 이만큼까지 뒤진 토큰으로 갈라 쓴다.
const ROOM: f32 = 4.0;
/// 글 하나에서 볼 낱말의 수. 가장 헷갈린 것부터 보고, 긴 글은 토큰 [`SHARE`]개마다 하나까지 본다. 소음이 크면 거의 모든 낱말이 헷갈린 것으로
/// 나오는데, 그런 글에서는 더 보아도 고칠 수 있는 것이 거의 늘지 않는다.
const MOST: usize = 2;
const SHARE: usize = 10;
/// 아는 말을 견줄 때 뒤에 이어지는 글에서 함께 세는 토큰의 수. 다른 말로 바꾸면 그 뒤의 말도 어색해질 수 있다.
const AFTER: usize = 2;
/// 갈라 쓴 낱말의 가장 긴 길이(토큰).
const LONGEST: usize = 16;

/// 모델이 헷갈린 낱말. 자리는 쓴 토큰의 번호다.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub range: Range<usize>,
    /// 가장 헷갈린 자리에서 다른 토큰이 뒤진 점수. 작을수록 헷갈렸다.
    pub margin: f32,
    /// 그 자리에 쓸 뻔한 말. 덜 뒤진 것부터 둔다.
    pub others: Vec<Branch>,
}

/// 갈라 쓴 말.
#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub tokens: Vec<u32>,
    /// 갈라진 자리에서 고른 토큰보다 뒤진 점수. `known`이면 낱말과 바로 뒤의 글을 쓸 로그 확률이 쓴 낱말보다 낮은 정도다. 더
    /// 높으면 음수다.
    pub gap: f32,
    /// 모델이 쓸 뻔한 말이 아니라 이미 아는 말인지 여부.
    pub known: bool,
}

/// 글의 낱말이나 이어진 두 낱말(토큰의 자리)을 받아, 그 자리에 올 수 있다고 이미 아는 말을 돌려주는 함수.
pub type Known<'a> = &'a dyn Fn(Range<usize>) -> Vec<Vec<u32>>;

/// 토큰을 보는 방법.
pub struct Reader<'a> {
    /// 낱말이 시작하는 토큰인지 여부.
    pub begins: &'a dyn Fn(u32) -> bool,
    /// 말을 적는 토큰인지 여부. 문장 부호와 제어 토큰으로는 갈라 쓰지 않는다.
    pub speaks: &'a dyn Fn(u32) -> bool,
    pub aborted: &'a dyn Fn() -> bool,
}

/// `written`에서 헷갈린 낱말과, `known`이 다른 말을 아는 낱말을 찾는다. 도중에 멈추면 `None`이다.
///
/// `start`는 글을 쓰기 전에 모델의 상태에 있던 토큰의 수이고 `before`는 그 마지막 토큰이다. 모델의 상태에는 글까지 들어 있어야 한다. `near`는
/// 글의 토큰마다 그것을 고를 때 가까웠던 것이다. 끝나면 모델의 상태에는 글의 일부만 남는다.
/// 어디로든 되돌릴 수 있는 모델에만 쓴다.
pub fn find(
    model: &mut dyn Model,
    pools: &mut Pools,
    (start, before): (usize, u32),
    written: &[u32],
    near: &[Near],
    known: Known,
    reader: &Reader,
) -> Option<Vec<Spot>> {
    let end = model.end();
    // 자리마다 갈라 쓸 토큰.
    let others = |at: usize| {
        let Near { second, watched } = near[at];
        let watched = Some(watched).filter(|&(token, _)| token != second.0);
        let fits = |&(token, gap): &(u32, f32)| gap <= ROOM && token != end && (reader.speaks)(token);
        [Some(second), watched].into_iter().flatten().filter(fits)
    };
    let mut starts: Vec<usize> = (0..written.len()).filter(|&at| at == 0 || (reader.begins)(written[at])).collect();
    starts.push(written.len());
    let margin = |index: usize| {
        let gaps = (starts[index]..starts[index + 1]).flat_map(others).map(|(_, gap)| gap);
        gaps.fold(f32::INFINITY, f32::min)
    };
    let mut unsure: Vec<(usize, f32)> = (0..starts.len() - 1).map(|index| (index, margin(index))).collect();
    // 소리가 같은 말은 모델이 헷갈리지 않고도 틀리므로 언제나 본다.
    let named = |index: usize| known(starts[index]..starts[index + 1]);
    let named: Vec<_> = (0..starts.len() - 1).map(named).collect();
    let sure: Vec<_> = unsure.iter().copied().filter(|&(index, _)| !named[index].is_empty()).collect();
    unsure.retain(|&(_, margin)| margin <= SURE);
    unsure.sort_by(|a, b| a.1.total_cmp(&b.1));
    unsure.truncate(MOST.max(written.len() / SHARE));
    let doubted: Vec<usize> = unsure.iter().map(|&(index, _)| index).collect();
    unsure.extend(sure.into_iter().filter(|(index, _)| !doubted.contains(index)));
    // 아는 말을 쓴 말과 견준다. `range`의 앞까지는 상태가 글과 같아야 하고, 그 뒤는 바뀐다.
    let versus = |model: &mut dyn Model, pools: &mut Pools, range: &Range<usize>, known: &[Vec<u32>]| {
        if known.is_empty() {
            return Some(Vec::new());
        }
        let before = if range.start == 0 { before } else { written[range.start - 1] };
        let after = written[range.end..].iter().copied().chain([end]).take(AFTER).collect::<Vec<_>>();
        let mut weigh = |tokens: &[u32]| {
            model.truncate(start + range.start - 1);
            weigh(model, pools, before, &[tokens, &after].concat(), reader)
        };
        let chance = weigh(&written[range.clone()])?;
        let branch =
            |tokens: &Vec<u32>| Some(Branch { tokens: tokens.clone(), gap: chance - weigh(tokens)?, known: true });
        known.iter().map(branch).collect::<Option<Vec<_>>>()
    };
    let mut spots = Vec::new();
    let mut add = |range: Range<usize>, margin: f32, mut others: Vec<Branch>| {
        if !others.is_empty() {
            others.sort_by(|a, b| a.gap.total_cmp(&b.gap));
            spots.push(Spot { range, margin, others });
        }
    };
    // 뒤에서부터 갈라 쓰면 앞의 상태가 그대로 남는다.
    for index in (0..starts.len() - 1).rev() {
        let word = starts[index]..starts[index + 1];
        if let Some(&(_, margin)) = unsure.iter().find(|(unsure, _)| *unsure == index) {
            let (mut own, mut joined) = (Vec::new(), Vec::new());
            for at in word.clone().rev().filter(|_| doubted.contains(&index)) {
                for (token, gap) in others(at) {
                    // 낱말의 처음에서 앞 낱말에 이어 쓰면 두 낱말이 하나가 된다.
                    let joins = at == word.start && !(reader.begins)(token);
                    if joins && index == 0 {
                        continue;
                    }
                    let first = if joins { starts[index - 1] } else { word.start };
                    model.truncate(start + at);
                    let mut tokens = written[first..at].to_vec();
                    tokens.extend(finish(model, pools, token, reader)?);
                    if joins { &mut joined } else { &mut own }.push(Branch { tokens, gap, known: false });
                }
            }
            own.extend(versus(model, pools, &word, &named[index])?);
            add(word.clone(), margin, own);
            add(starts[index.saturating_sub(1)]..word.end, margin, joined);
        }
        // 이 낱말에서 시작하는 두 낱말을 하나로 바꿔 견준다.
        if let Some(&next) = starts.get(index + 2) {
            let both = word.start..next;
            let others = versus(model, pools, &both, &known(both.clone()))?;
            add(both, f32::INFINITY, others);
        }
    }
    spots.sort_by_key(|spot| (spot.range.start, spot.range.end));
    Some(spots)
}

/// `before` 뒤에 `tokens`를 쓸 로그 확률. 도중에 멈추면 `None`이다.
fn weigh(model: &mut dyn Model, pools: &mut Pools, before: u32, tokens: &[u32], reader: &Reader) -> Option<f32> {
    let fed = [&[before], &tokens[..tokens.len().saturating_sub(1)]].concat();
    let mut sum = 0.0;
    for (fed, tokens) in fed.chunks(SCORED).zip(tokens.chunks(SCORED)) {
        if (reader.aborted)() {
            return None;
        }
        model.advance(pools.of(fed.len()), fed, None, 0);
        sum += tokens.iter().enumerate().map(|(index, &token)| chance(model.logits(index), token)).sum::<f32>();
    }
    Some(sum)
}

/// `token`의 로그 확률.
pub(crate) fn chance(logits: &[f32], token: u32) -> f32 {
    let best = logits[vec::argmax(logits)];
    let total: f32 = logits.iter().map(|logit| (logit - best).exp()).sum();
    logits[token as usize] - best - total.ln()
}

/// `token`으로 갈라져 낱말의 끝까지 쓴다. 도중에 멈추면 `None`이다.
fn finish(model: &mut dyn Model, pools: &mut Pools, token: u32, reader: &Reader) -> Option<Vec<u32>> {
    let mut tokens = vec![token];
    while tokens.len() < LONGEST {
        if (reader.aborted)() {
            return None;
        }
        let next = model.advance(pools.of(1), &tokens[tokens.len() - 1..], None, 0)[0];
        if next == model.end() || (reader.begins)(next) {
            break;
        }
        tokens.push(next);
    }
    Some(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        draft::Previous,
        generate::{Limits, generate, tests::Stuck},
        kernels::Pool,
    };

    type Next = fn(&[u32]) -> (u32, u32, f32);

    fn found(next: Next, aborted: &dyn Fn() -> bool) -> (Vec<u32>, Option<Vec<Spot>>) {
        found_with(next, &|_| Vec::new(), aborted)
    }

    /// 낱말은 10의 배수로 시작하고, 9는 문장 부호다.
    fn found_with(next: Next, known: Known, aborted: &dyn Fn() -> bool) -> (Vec<u32>, Option<Vec<Spot>>) {
        let mut model = Stuck::new(next);
        let (mut pools, limits) = (Pools::new(1), Limits { tokens: 100, stop_repeats: false });
        let written = generate(&mut model, &mut pools, &[7], None, &mut Previous::new(&[]), limits, &|| false).tokens;
        let near = |at: usize| {
            let (_, second, gap) = next(&[&[7], &written[..at]].concat());
            Near { second: (second, gap), ..Near::default() }
        };
        let near: Vec<Near> = (0..written.len()).map(near).collect();
        let reader = Reader { begins: &|token| token.is_multiple_of(10), speaks: &|token| token != 9, aborted };
        let spots = find(&mut model, &mut pools, (1, 7), &written, &near, known, &reader);
        (written, spots)
    }

    /// "20 10 13 30"을 쓰는 모델. 13 대신 `other`를 쓸 뻔했다.
    fn heard(fed: &[u32], other: u32) -> (u32, u32, f32) {
        match fed[1..] {
            [] => (20, 1, 9.0),
            [20] => (10, 1, 9.0),
            [20, 10] => (13, other, 1.0),
            [20, 10, 14] => (15, 1, 9.0),
            [20, 10, _] | [20, 10, 14, 15] => (30, 1, 9.0),
            _ => (0, 1, 9.0),
        }
    }

    fn places(spots: Option<Vec<Spot>>) -> Vec<(Range<usize>, Vec<Vec<u32>>)> {
        let words = |spot: Spot| (spot.range, spot.others.into_iter().map(|other| other.tokens).collect());
        spots.unwrap().into_iter().map(words).collect()
    }

    #[test]
    fn a_word_that_was_nearly_another_one_is_found() {
        let (written, spots) = found(|fed| heard(fed, 14), &|| false);
        assert_eq!(written, [20, 10, 13, 30]);
        let spots = spots.unwrap();
        assert_eq!((spots[0].margin, spots[0].others[0].gap), (1.0, 1.0));
        // 갈라 쓴 낱말은 끝까지 이어진다.
        assert_eq!(places(Some(spots)), [(1..3, vec![vec![10, 14, 15]])]);
    }

    #[test]
    fn a_sure_text_and_a_punctuation_mark_are_left() {
        assert_eq!(found(|fed| heard(fed, 9), &|| false).1, Some(Vec::new()));
        let sure: Next = |fed| if fed[1..] == [20, 10] { (13, 14, 9.0) } else { heard(fed, 14) };
        assert_eq!(found(sure, &|| false).1, Some(Vec::new()));
        let silent: Next = |_| (0, 1, 9.0);
        assert_eq!(found(silent, &|| false), (Vec::new(), Some(Vec::new())));
    }

    #[test]
    fn two_words_that_were_nearly_one_are_found_together() {
        let next: Next = |fed| match fed[1..] {
            [] => (20, 1, 9.0),
            [20] => (10, 21, 1.0),
            [20, 21] | [20, 10] => (30, 1, 9.0),
            _ => (0, 1, 9.0),
        };
        assert_eq!(places(found(next, &|| false).1), [(0..2, vec![vec![20, 21]])]);
    }

    #[test]
    fn only_the_most_doubtful_words_are_looked_into() {
        // 낱말 다섯 개를 쓰는 모델. 앞의 두 낱말은 덜 헷갈렸다.
        let next: Next = |fed| match fed.len() {
            len @ 1..=5 => (10 * len as u32, 60, if len <= 2 { 2.0 } else { 1.0 }),
            _ => (0, 1, 9.0),
        };
        let places = places(found(next, &|| false).1);
        assert_eq!(places.into_iter().map(|(range, _)| range).collect::<Vec<_>>(), [2..3, 3..4]);
    }

    #[test]
    fn a_known_word_is_weighed_even_where_the_model_was_sure() {
        let next: Next = |fed| heard(fed, 9);
        let known = |word: Range<usize>| if word == (0..1) { vec![vec![1], vec![50]] } else { Vec::new() };
        let spots = found_with(next, &known, &|| false).1.unwrap();
        assert_eq!((spots.len(), spots[0].range.clone(), spots[0].others.len()), (1, 0..1, 2));
        // 모델은 첫 낱말에서 1과 다른 토큰의 점수를 모두 9만큼 낮게 보았다. 그 뒤의 두 토큰도 그만큼 낮아진다.
        assert!(
            spots[0].margin > SURE && spots[0].others.iter().all(|other| other.known && (other.gap - 27.0).abs() < 1.0)
        );
    }

    #[test]
    fn two_words_behind_a_weighed_word_keep_their_context() {
        // "20 10 30 40 50"을 쓴다. 앞의 글이 다르면 다른 것을 고른다.
        let next: Next = |fed| match fed[1..] {
            [] => (20, 1, 9.0),
            [20] => (10, 1, 9.0),
            [20, 10] => (30, 1, 9.0),
            [20, 10, 30] => (40, 1, 9.0),
            [20, 10, 30, 40] => (50, 1, 9.0),
            _ => (0, 1, 9.0),
        };
        let gap = |first: bool| {
            let known = move |words: Range<usize>| match (words.start, words.end) {
                (0, 1) if first => vec![vec![60]],
                (3, 5) => vec![vec![70]],
                _ => Vec::new(),
            };
            let (written, spots) = found_with(next, &known, &|| false);
            assert_eq!(written, [20, 10, 30, 40, 50]);
            spots.unwrap().into_iter().find(|spot| spot.range == (3..5)).unwrap().others[0].gap
        };
        assert_eq!(gap(false), gap(true));
    }

    #[test]
    fn two_words_are_weighed_as_one_beside_the_others() {
        let next: Next = |fed| heard(fed, 14);
        let known = |words: Range<usize>| if words == (0..3) { vec![vec![40]] } else { Vec::new() };
        let spots = found_with(next, &known, &|| false).1.unwrap();
        let found: Vec<_> = spots.iter().map(|spot| (spot.range.clone(), spot.others[0].known)).collect();
        // 헷갈린 낱말도 그대로 찾는다.
        assert_eq!(found, [(0..3, true), (1..3, false)]);
        assert_eq!(spots[1], found_with(next, &|_| Vec::new(), &|| false).1.unwrap()[0]);
    }

    #[test]
    fn the_first_byte_of_a_missing_letter_is_tried_behind_the_second() {
        let next: Next = |fed| heard(fed, 14);
        let mut model = Stuck::new(next);
        let near = Near { second: (14, 1.0), watched: (16, 3.5) };
        let near = [Near::default(), Near::default(), near, Near::default()];
        let reader = Reader { begins: &|token| token.is_multiple_of(10), speaks: &|_| true, aborted: &|| false };
        model.advance(&mut Pool::new(1), &[7, 20, 10, 13, 30], None, 0);
        let mut found = |near: &[Near]| {
            places(find(&mut model, &mut Pools::new(1), (1, 7), &[20, 10, 13, 30], near, &|_| Vec::new(), &reader))
        };
        assert_eq!(found(&near), [(1..3, vec![vec![10, 14, 15], vec![10, 16]])]);
        // 둘째가 바로 그 바이트이면 한 번만 쓴다.
        let same = Near { second: (14, 1.0), watched: (14, 1.0) };
        assert_eq!(found(&[near[0], near[0], same, near[0]]), [(1..3, vec![vec![10, 14, 15]])]);
    }

    #[test]
    fn it_stops_when_someone_speaks() {
        assert_eq!(found(|fed| heard(fed, 14), &|| true).1, None);
    }
}
