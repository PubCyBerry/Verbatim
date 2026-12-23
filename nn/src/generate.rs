//! 초안을 검증하면서 글을 만드는 greedy 해독.
//!
//! 토큰 하나를 실행하든 여러 개를 실행하든 가중치 전체를 메모리에서 읽어야 하므로 걸리는 시간이 비슷하다. 그래서 다음에
//! 올 것 같은 토큰을 함께 넣고, decoder가 고른 토큰과 같은 데까지 한 번에 받아들인다. 다르면 거기서부터 decoder가 고른
//! 토큰으로 이어 가므로 결과는 초안과 상관없이 하나씩 실행한 것과 같다.

use crate::{decoder::Decoder, kernels::Pool};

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

    pub(crate) fn of(&mut self, tokens: usize) -> &mut Pool {
        if tokens <= Self::FEW { &mut self.few } else { &mut self.many }
    }
}

/// 다음에 올 것으로 예상하는 토큰.
pub trait Draft {
    /// 이번에 함께 넣을 토큰.
    fn next(&self) -> &[u32];

    /// 방금 넣은 토큰 가운데 앞의 `accepted`개가 맞았고, 그다음에는 `token`이 나왔다.
    fn follow(&mut self, accepted: usize, token: u32);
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

/// decoder의 상태에 `prompt`를 이어 넣고 글을 만든다. 상태와 `prompt`와 글을 합한 토큰 수가 `limit`에 닿으면 멈춘다.
///
/// `aborted`는 decoder를 실행할 때마다 확인한다.
pub fn generate(
    decoder: &mut Decoder,
    pools: &mut Pools,
    prompt: &[u32],
    draft: &mut dyn Draft,
    limit: usize,
    aborted: &dyn Fn() -> bool,
) -> Generated {
    let (limit, end) = (limit.min(decoder.max_tokens()), decoder.end());
    let mut out = Generated { tokens: Vec::new(), stop: Stop::Limit, passes: 0 };
    let start = decoder.len() + prompt.len();
    let mut batch = prompt.to_vec();
    loop {
        if aborted() {
            out.stop = Stop::Aborted;
            return out;
        }
        let (past, certain) = (decoder.len(), batch.len());
        let room = limit.saturating_sub(past + certain + 1);
        batch.extend(draft.next().iter().take(room));
        let best = decoder.advance(pools.of(batch.len()), &batch, certain - 1);
        out.passes += 1;

        let mut accepted = 0;
        let next = loop {
            let next = best[accepted];
            if next == end {
                out.stop = Stop::End;
                return out;
            }
            out.tokens.push(next);
            if start + out.tokens.len() >= limit {
                return out;
            }
            if batch.get(certain + accepted) != Some(&next) {
                break next;
            }
            accepted += 1;
        };
        decoder.truncate(past + certain + accepted);
        draft.follow(accepted, next);
        batch.clear();
        batch.push(next);
    }
}
