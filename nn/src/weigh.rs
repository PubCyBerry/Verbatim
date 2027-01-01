//! 이미 쓴 글의 낱말을 다른 말로 바꿨다면 얼마나 그럴듯한지 견준다.

use std::{cmp::Reverse, ops::Range};

use crate::{
    generate::{Model, Pools, SCORED},
    kernels::vec,
};

/// 낱말의 뒤에 이어지는 글에서 함께 세는 토큰의 수. 다른 말로 바꾸면 그 뒤의 말도 어색해질 수 있다.
const AFTER: usize = 2;

/// 글 `written`에서 `asked`의 자리를 그 말로 바꾸면, 거기와 바로 뒤의 글을 쓸 로그 확률이 낮아지는 정도. 더 높아지면 음수다. 자리와 말은 토큰으로
/// 적는다. 도중에 멈추면 `None`이다.
///
/// `start`는 글을 쓰기 전에 모델의 상태에 있던 토큰의 수이고 `before`는 그 마지막 토큰이다. 모델의 상태에는 글까지 들어 있어야 하고, 끝나면 글의
/// 일부만 남는다. 어디로든 되돌릴 수 있는 모델에만 쓴다.
pub fn weigh(
    model: &mut dyn Model,
    pools: &mut Pools,
    (start, before): (usize, u32),
    written: &[u32],
    asked: &[(Range<usize>, Vec<u32>)],
    aborted: &dyn Fn() -> bool,
) -> Option<Vec<f32>> {
    let end = model.end();
    let mut order: Vec<usize> = (0..asked.len()).collect();
    // 뒤에서부터 견주면 앞의 상태가 그대로 남는다.
    order.sort_by_key(|&index| (Reverse(asked[index].0.start), asked[index].0.end));
    let mut gaps = vec![0.0; asked.len()];
    let mut own: Option<(&Range<usize>, f32)> = None;
    for index in order {
        let (range, tokens) = &asked[index];
        let after: Vec<u32> = written[range.end..].iter().copied().chain([end]).take(AFTER).collect();
        let before = if range.start == 0 { before } else { written[range.start - 1] };
        let mut chance = |tokens: &[u32]| {
            model.truncate(start + range.start - 1);
            chance_of(model, pools, before, &[tokens, &after].concat(), aborted)
        };
        let own = match own {
            Some((last, known)) if last == range => known,
            _ => own.insert((range, chance(&written[range.clone()])?)).1,
        };
        gaps[index] = own - chance(tokens)?;
    }
    Some(gaps)
}

/// `before` 뒤에 `tokens`를 쓸 로그 확률. 도중에 멈추면 `None`이다.
fn chance_of(
    model: &mut dyn Model,
    pools: &mut Pools,
    before: u32,
    tokens: &[u32],
    aborted: &dyn Fn() -> bool,
) -> Option<f32> {
    let fed = [&[before], &tokens[..tokens.len().saturating_sub(1)]].concat();
    let mut sum = 0.0;
    for (fed, tokens) in fed.chunks(SCORED).zip(tokens.chunks(SCORED)) {
        if aborted() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{generate::tests::Stuck, kernels::Pool};

    const WRITTEN: [u32; 5] = [20, 10, 30, 40, 50];

    /// [`WRITTEN`]을 쓰는 모델이 견준 결과. 앞의 글이 다르면 다른 것을 고른다.
    fn gaps(asked: &[(Range<usize>, Vec<u32>)], aborted: &dyn Fn() -> bool) -> Option<Vec<f32>> {
        let mut model = Stuck::new(|fed| match fed[1..] {
            [] => (20, 1, 9.0),
            [20] => (10, 1, 9.0),
            [20, 10] => (30, 1, 9.0),
            [20, 10, 30] => (40, 1, 9.0),
            [20, 10, 30, 40] => (50, 1, 9.0),
            _ => (0, 1, 9.0),
        });
        model.advance(&mut Pool::new(1), &[&[7], &WRITTEN[..]].concat(), None, 0);
        weigh(&mut model, &mut Pools::new(1), (1, 7), &WRITTEN, asked, aborted)
    }

    #[test]
    fn another_word_is_weighed_with_what_follows_it() {
        // 모델은 첫 낱말에서 다른 토큰의 점수를 모두 9만큼 낮게 보았다. 그 뒤의 두 토큰도 그만큼 낮아진다.
        let found = gaps(&[(0..1, vec![1]), (0..1, vec![60])], &|| false).unwrap();
        assert!(found.iter().all(|gap| (gap - 27.0).abs() < 1.0), "{found:?}");
        assert_eq!(gaps(&[(0..1, vec![20])], &|| false), Some(vec![0.0]));
        assert_eq!(gaps(&[], &|| false), Some(Vec::new()));
    }

    #[test]
    fn what_is_weighed_does_not_depend_on_what_else_is_asked() {
        let asked = [(0..1, vec![60]), (3..5, vec![70]), (3..4, vec![70, 20]), (3..5, vec![80]), (1..3, vec![90])];
        let alone: Vec<f32> = asked.iter().map(|one| gaps(std::slice::from_ref(one), &|| false).unwrap()[0]).collect();
        assert_eq!(gaps(&asked, &|| false), Some(alone));
    }

    #[test]
    fn it_stops_when_someone_speaks() {
        assert_eq!(gaps(&[(0..1, vec![60])], &|| true), None);
    }
}
