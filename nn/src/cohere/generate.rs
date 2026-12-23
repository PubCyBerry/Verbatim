//! 초안을 검증하면서 글을 만드는 greedy 해독.
//!
//! 토큰 하나를 실행하든 여러 개를 실행하든 가중치 전체를 메모리에서 읽어야 하므로 걸리는 시간이 비슷하다. 그래서 다음에
//! 올 것 같은 토큰을 함께 넣고, decoder가 고른 토큰과 같은 데까지 한 번에 받아들인다. 다르면 거기서부터 decoder가 고른
//! 토큰으로 이어 가므로 결과는 초안과 상관없이 하나씩 실행한 것과 같다.

use super::decoder::Decoder;
use crate::kernels::Pool;

/// 초안이 어긋난 뒤에 처음 넣는 토큰 수. 다 맞으면 두 배씩 늘린다.
const RETRY: usize = 8;
/// 어긋난 뒤에 초안에서 같은 토큰을 찾는 범위.
const SEARCH: usize = 8;

/// 토큰 수에 따라 고르는 스레드 풀.
///
/// 토큰이 적으면 가중치를 메모리에서 읽는 속도가 한계라서 스레드를 늘리면 오히려 느려진다.
pub struct Pools {
    pub many: Pool,
    few: Pool,
}

impl Pools {
    /// 이만큼까지의 토큰은 스레드 두 개로 계산한다.
    const FEW: usize = 4;

    pub fn new(threads: usize) -> Self {
        Self { many: Pool::new(threads), few: Pool::new(threads.min(2)) }
    }

    fn of(&mut self, tokens: usize) -> &mut Pool {
        if tokens <= Self::FEW { &mut self.few } else { &mut self.many }
    }
}

/// 해독이 끝난 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// 모델이 글을 끝냈다.
    End,
    /// 토큰 수의 한도에 닿았다.
    Limit,
    /// 부르는 쪽이 멈췄다.
    Aborted,
}

#[derive(Clone, Debug)]
pub struct Generated {
    pub tokens: Vec<u32>,
    pub stop: Stop,
    /// decoder를 실행한 횟수.
    pub passes: usize,
}

/// `decoder`에 넣어 둔 음성을 글로 바꾼다. `draft`는 예상하는 토큰이고 비어 있어도 된다.
///
/// `aborted`는 decoder를 실행할 때마다 확인한다.
pub fn generate(
    decoder: &mut Decoder,
    pools: &mut Pools,
    prompt: &[u32],
    draft: &[u32],
    aborted: &dyn Fn() -> bool,
) -> Generated {
    let (limit, end) = (decoder.max_tokens(), decoder.end());
    let mut out = Generated { tokens: Vec::new(), stop: Stop::Limit, passes: 0 };
    let mut draft = Draft { tokens: draft, at: 0 };
    let mut batch = prompt.to_vec();
    let mut ahead = usize::MAX;
    decoder.truncate(0);
    loop {
        if aborted() {
            out.stop = Stop::Aborted;
            return out;
        }
        let (past, certain) = (decoder.len(), batch.len());
        let room = limit.saturating_sub(past + certain + 1);
        batch.extend(draft.rest().iter().take(ahead.min(room)));
        let best = decoder.advance(pools.of(batch.len()), &batch);
        out.passes += 1;

        let guessed = batch.len() - certain;
        let mut accepted = 0;
        let next = loop {
            let next = best[certain - 1 + accepted];
            if next == end {
                out.stop = Stop::End;
                return out;
            }
            out.tokens.push(next);
            if prompt.len() + out.tokens.len() >= limit {
                return out;
            }
            if batch.get(certain + accepted) != Some(&next) {
                break next;
            }
            accepted += 1;
        };
        decoder.truncate(past + certain + accepted);
        draft.at += accepted;
        ahead = if accepted == guessed { ahead.saturating_mul(2) } else { RETRY };
        draft.follow(next);
        batch.clear();
        batch.push(next);
    }
}

struct Draft<'a> {
    tokens: &'a [u32],
    /// 다음에 넣을 자리.
    at: usize,
}

impl<'a> Draft<'a> {
    fn rest(&self) -> &'a [u32] {
        self.tokens.get(self.at..).unwrap_or_default()
    }

    /// 초안과 다른 토큰 `next`가 나왔을 때 초안을 이어 갈 자리를 정한다.
    ///
    /// 가까운 곳에 같은 토큰이 있으면 그다음부터 잇는다. 없으면 토큰 하나가 바뀐 것으로 본다. 실제로는 끼어든 토큰이어서 한
    /// 칸을 더 갔을 수 있으므로 한 칸 앞에서부터 찾는다.
    fn follow(&mut self, next: u32) {
        let start = self.at.saturating_sub(1);
        let near = self.tokens.iter().enumerate().skip(start).take(SEARCH);
        self.at = near.filter(|(_, token)| **token == next).map(|(at, _)| at + 1).next().unwrap_or(self.at + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_draft_continues_after_a_changed_an_added_and_a_missing_token() {
        let tokens = [10, 11, 12, 13, 14, 15];
        let follow = |truth: &[u32]| {
            let mut draft = Draft { tokens: &tokens, at: 2 };
            for &token in truth {
                if draft.rest().first() == Some(&token) { draft.at += 1 } else { draft.follow(token) }
            }
            draft.rest().to_vec()
        };
        assert_eq!(follow(&[99]), [13, 14, 15]);
        assert_eq!(follow(&[99, 12]), [13, 14, 15]);
        assert_eq!(follow(&[14]), [15]);
        assert_eq!(follow(&[1, 2, 3, 4, 5, 6]), [] as [u32; 0]);
    }
}
