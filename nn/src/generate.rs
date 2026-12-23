//! 초안을 검증하면서 글을 만드는 greedy 해독.
//!
//! 토큰 하나를 실행하든 여러 개를 실행하든 가중치 전체를 메모리에서 읽어야 하므로 걸리는 시간이 비슷하다. 그래서 다음에
//! 올 것 같은 토큰을 함께 넣고, decoder가 고른 토큰과 같은 데까지 한 번에 받아들인다. 다르면 거기서부터 decoder가 고른
//! 토큰으로 이어 가므로 결과는 초안과 상관없이 하나씩 실행한 것과 같다.

use crate::{
    decoder::{Decoder, Insert},
    kernels::Pool,
};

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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stop {
    /// 모델이 글을 끝냈다.
    #[default]
    End,
    /// 토큰 수의 한도에 닿았다.
    Limit,
    /// 같은 말을 되풀이해서 멈췄다. 되풀이한 부분은 하나만 남긴다.
    Repeated,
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

/// 해독을 멈추는 조건.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// 상태와 prompt와 글을 합한 토큰 수의 한도. 모델의 한도보다 크면 모델의 한도를 쓴다.
    pub tokens: usize,
    /// 같은 말을 되풀이하면 멈출지 여부.
    pub stop_repeats: bool,
}

/// decoder의 상태에 `prompt`를 이어 넣고 글을 만든다. `insert`는 `prompt`의 일부를 다른 입력으로 바꾼다.
///
/// `aborted`는 decoder를 실행할 때마다 확인한다.
pub fn generate(
    decoder: &mut Decoder,
    pools: &mut Pools,
    prompt: &[u32],
    mut insert: Option<Insert>,
    draft: &mut dyn Draft,
    limits: Limits,
    aborted: &dyn Fn() -> bool,
) -> Generated {
    let (limit, end) = (limits.tokens.min(decoder.max_tokens()), decoder.end());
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
        let best = decoder.advance_with(pools.of(batch.len()), &batch, insert.take(), certain - 1);
        out.passes += 1;

        let mut accepted = 0;
        let next = loop {
            let next = best[accepted];
            if next == end {
                out.stop = Stop::End;
                return out;
            }
            out.tokens.push(next);
            if limits.stop_repeats
                && let Some(block) = repeating_block(&out.tokens, &WHILE_WRITING)
            {
                drop_repeats(&mut out.tokens, block);
                out.stop = Stop::Repeated;
                return out;
            }
            if start + out.tokens.len() >= limit {
                if limits.stop_repeats
                    && let Some(block) = repeating_block(&out.tokens, &AT_THE_LIMIT)
                {
                    drop_repeats(&mut out.tokens, block);
                }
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

/// 끝에서 같은 묶음이 이어질 때 되풀이로 보는 기준. 짧은 묶음은 강조나 노래일 수 있어서 더 여러 번 이어져야 한다.
struct Repeats {
    longest: usize,
    copies: usize,
    /// 이만큼의 토큰에 걸쳐 이어져야 한다.
    least: usize,
    /// 이만큼 이어졌으면 `copies`보다 적어도 된다.
    enough: usize,
    fewest: usize,
}

/// 쓰는 도중에 멈추는 기준. 멈추면 뒤의 말을 잃으므로 엄하게 본다.
const WHILE_WRITING: Repeats = Repeats { longest: 128, copies: 8, least: 64, enough: 192, fewest: 4 };
/// 이미 한도에 닿아 멈춘 글에서 되풀이한 끝을 지우는 기준.
const AT_THE_LIMIT: Repeats = Repeats { longest: 256, copies: 3, least: 32, enough: 768, fewest: 3 };

/// 글의 끝에서 되풀이되는 묶음의 길이.
fn repeating_block(tokens: &[u32], rule: &Repeats) -> Option<usize> {
    (1..=rule.longest).find(|&block| {
        let span = (rule.copies * block).max(rule.least).min(rule.enough);
        let span = block * span.div_ceil(block).max(rule.fewest);
        let tail = tokens.len().checked_sub(span).map(|start| &tokens[start..]);
        tail.is_some_and(|tail| tail[block..] == tail[..span - block])
    })
}

/// 끝에서 되풀이되는 묶음을 하나만 남긴다.
fn drop_repeats(tokens: &mut Vec<u32>, block: usize) {
    while let Some(start) = tokens.len().checked_sub(2 * block)
        && tokens[start..start + block] == tokens[start + block..]
    {
        tokens.truncate(start + block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_is_found_and_one_copy_is_kept() {
        let text = |block: &[u32], copies: usize| [&[1, 2, 3], &block.repeat(copies)[..]].concat();
        let phrase: Vec<u32> = (10..20).collect();
        assert_eq!(repeating_block(&text(&phrase, 7), &WHILE_WRITING), None);
        let mut looped = text(&phrase, 8);
        assert_eq!(repeating_block(&looped, &WHILE_WRITING), Some(10));
        drop_repeats(&mut looped, 10);
        assert_eq!(looped, text(&phrase, 1));
        // 한 토큰은 64번 이어져야 한다.
        assert_eq!(repeating_block(&text(&[7], 63), &WHILE_WRITING), None);
        assert_eq!(repeating_block(&text(&[7], 64), &WHILE_WRITING), Some(1));
        assert_eq!(repeating_block(&text(&phrase, 4), &AT_THE_LIMIT), Some(10));
        assert_eq!(repeating_block(&text(&phrase, 3), &AT_THE_LIMIT), None);
    }
}
