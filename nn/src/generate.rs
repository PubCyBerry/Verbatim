//! 초안을 검증하면서 글을 만드는 greedy 해독.
//!
//! 토큰 하나를 실행하든 여러 개를 실행하든 가중치 전체를 메모리에서 읽어야 하므로 걸리는 시간이 비슷하다. 그래서 다음에
//! 올 것 같은 토큰을 함께 넣고, decoder가 고른 토큰과 같은 데까지 한 번에 받아들인다. 다르면 거기서부터 decoder가 고른
//! 토큰으로 이어 가므로 결과는 초안과 상관없이 하나씩 실행한 것과 같다.

use crate::{kernels::Pool, prefix::Saved};

/// 토큰 embedding 대신 넣는 값. 음성처럼 글이 아닌 입력을 언어 모델에 넣을 때 쓴다.
#[derive(Clone, Copy)]
pub struct Insert<'a> {
    /// 함께 넣는 토큰에서 바꿀 자리의 시작.
    pub at: usize,
    /// `[자리][width]`
    pub rows: &'a [f32],
}

impl<'a> Insert<'a> {
    /// `index`번째 토큰 대신 넣을 값.
    pub(crate) fn row(&self, index: usize, width: usize) -> Option<&'a [f32]> {
        let at = index.checked_sub(self.at)?;
        self.rows.get(at * width..(at + 1) * width)
    }
}

/// 점수를 남겨 두는 자리의 수. 점수는 자리마다 어휘의 크기만큼 커서 모두 남기지 않는다.
pub const SCORED: usize = 16;

/// 토큰을 이어 넣으면 다음 토큰을 고르는 모델.
#[allow(clippy::len_without_is_empty)]
pub trait Model {
    /// `tokens`를 이어서 넣고, `from`번째 토큰부터 토큰마다 그다음에 올 가능성이 가장 높은 토큰을 돌려준다. `insert`가 있으면
    /// 그 자리의 토큰은 embedding 대신 `insert`의 값을 넣는다.
    ///
    /// 여러 개를 한 번에 넣은 결과는 하나씩 넣은 결과와 비트까지 같다.
    fn advance(&mut self, pool: &mut Pool, tokens: &[u32], insert: Option<Insert>, from: usize) -> &[u32];

    /// 상태에서 앞의 토큰 `len`개만 남기고, 남은 토큰 수를 돌려준다. [`rewind`](Self::rewind)보다 멀리 되돌리면 `len`보다 적게
    /// 남을 수 있다. 그때는 모자란 토큰을 다시 넣어야 한다.
    fn truncate(&mut self, len: usize) -> usize;

    /// 언제나 정확히 되돌릴 수 있는 토큰 수. 되돌리지 못하는 모델은 0이고, 그러면 초안을 쓰지 않는다.
    fn rewind(&self) -> usize;

    /// 상태에 들어 있는 토큰 수.
    fn len(&self) -> usize;

    /// prompt를 포함한 토큰 수의 한도.
    fn max_tokens(&self) -> usize;

    /// 글의 끝을 나타내는 토큰.
    fn end(&self) -> u32;

    /// 마지막 [`advance`](Self::advance)에서 `from`부터 세어 `index`번째 토큰 다음에 올 토큰의 점수. 한 번에 [`SCORED`]개까지
    /// 넣었을 때만 쓴다.
    fn logits(&self, index: usize) -> &[f32];

    /// 지금 자리를 저장한다. 멀리 되돌릴 때 [`truncate`](Self::truncate)가 처음 대신 이 자리로 온다. 어디로든 되돌릴 수 있는
    /// 모델은 할 일이 없다.
    fn mark(&mut self) {}

    /// 방금 [`mark`](Self::mark)한 자리의 상태를 `out`에 이어 쓴다.
    fn save_state(&self, out: &mut Vec<u8>);

    /// [`save_state`](Self::save_state)가 쓴 상태를 올린다. 토큰 `len`개를 읽고 [`mark`](Self::mark)한 것과 같아진다. 내용이 맞지
    /// 않으면 `None`이고 상태는 비어 있다.
    fn load_state(&mut self, len: usize, saved: &mut Saved) -> Option<()>;

    /// 계산에 쓰는 메모리를 돌려준다. 상태도 비운다.
    fn trim(&mut self);

    /// 항목마다 차지하는 바이트.
    fn memory(&self) -> Vec<(&'static str, usize)>;
}

/// 토큰 수에 따라 고르는 스레드 풀.
///
/// 토큰이 적으면 가중치를 메모리에서 읽는 속도가 한계라서 스레드를 늘리면 오히려 느려진다.
pub struct Pools {
    pub many: Pool,
    few: Pool,
}

impl Pools {
    /// 이만큼까지의 토큰은 `few`로 계산한다.
    pub(crate) const FEW: usize = 4;

    pub fn new(threads: usize) -> Self {
        Self::with_few(threads, threads.min(2))
    }

    /// 토큰이 적을 때 쓸 스레드의 수도 정한다.
    pub fn with_few(threads: usize, few: usize) -> Self {
        Self { many: Pool::new(threads), few: Pool::new(few) }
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
    pub repeats: Repeats,
}

/// 모델이 같은 말을 되풀이할 때 하는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeats {
    /// 되풀이도 글이다.
    Keep,
    /// 한도에 닿았을 때만 찾아, 되풀이가 시작된 곳에서 자른다. 정말 여러 번 말한 것은 한도에 닿지 않으므로 그대로 남는다.
    CutAtLimit,
    /// 쓰는 도중에 찾아 멈춘다.
    Stop,
}

/// 점수에서 다음 토큰을 뽑는 함수.
pub type Pick<'a> = &'a mut dyn FnMut(&[f32]) -> u32;

/// 만드는 동안 확인하고 알리는 것.
pub struct Watch<'a> {
    /// 모델을 실행할 때마다 확인하고, 참이면 멈춘다.
    pub aborted: &'a dyn Fn() -> bool,
    /// 나오면 글을 끝내는 토큰들.
    pub ends: &'a [u32],
    /// 점수에서 다음 토큰을 뽑는 방법. 없으면 가장 높은 것을 고른다.
    pub pick: Option<Pick<'a>>,
    /// 글에 토큰을 더할 때마다 부른다.
    pub heard: &'a mut dyn FnMut(u32),
}

/// 모델의 상태에 `prompt`를 이어 넣고 점수가 가장 높은 토큰으로 글을 만든다. `insert`는 `prompt`의 일부를 다른 입력으로 바꾼다.
///
/// `aborted`는 모델을 실행할 때마다 확인한다.
pub fn generate(
    model: &mut dyn Model,
    pools: &mut Pools,
    prompt: &[u32],
    insert: Option<Insert>,
    draft: &mut dyn Draft,
    limits: Limits,
    aborted: &dyn Fn() -> bool,
) -> Generated {
    let ends = [model.end()];
    let watch = Watch { aborted, ends: &ends, pick: None, heard: &mut |_| {} };
    generate_with(model, pools, prompt, insert, draft, limits, watch)
}

/// [`generate`]와 같고, 토큰을 뽑는 방법과 끝내는 토큰을 정한다. 뽑는 방법을 정했으면 `prompt`는 토큰 하나여야 한다.
pub fn generate_with(
    model: &mut dyn Model,
    pools: &mut Pools,
    prompt: &[u32],
    mut insert: Option<Insert>,
    draft: &mut dyn Draft,
    limits: Limits,
    mut watch: Watch,
) -> Generated {
    assert!(watch.pick.is_none() || prompt.len() == 1, "the scores of a long prompt are not kept");
    let limit = limits.tokens.min(model.max_tokens());
    let mut out = Generated { tokens: Vec::new(), stop: Stop::Limit, passes: 0 };
    let start = model.len() + prompt.len();
    let mut batch = prompt.to_vec();
    loop {
        if (watch.aborted)() {
            out.stop = Stop::Aborted;
            return out;
        }
        let (past, certain) = (model.len(), batch.len());
        // 초안이 틀리면 되돌려야 한다.
        let room = limit.saturating_sub(past + certain + 1).min(model.rewind());
        let room = if watch.pick.is_some() { room.min(SCORED - 1) } else { room };
        batch.extend(draft.next().iter().take(room));
        let best = model.advance(pools.of(batch.len()), &batch, insert.take(), certain - 1).to_vec();
        out.passes += 1;

        let mut accepted = 0;
        let next = loop {
            let next = match &mut watch.pick {
                Some(pick) => pick(model.logits(accepted)),
                None => best[accepted],
            };
            if watch.ends.contains(&next) {
                out.stop = Stop::End;
                return out;
            }
            out.tokens.push(next);
            (watch.heard)(next);
            if limits.repeats == Repeats::Stop
                && let Some(block) = repeating_block(&out.tokens, &WHILE_WRITING)
            {
                drop_repeats(&mut out.tokens, block);
                out.stop = Stop::Repeated;
                return out;
            }
            if start + out.tokens.len() >= limit {
                match limits.repeats {
                    Repeats::Keep => {}
                    Repeats::CutAtLimit => {
                        if cut_repeats(&mut out.tokens) {
                            out.stop = Stop::Repeated;
                        }
                    }
                    Repeats::Stop => {
                        if let Some(block) = repeating_block(&out.tokens, &AT_THE_LIMIT) {
                            drop_repeats(&mut out.tokens, block);
                        }
                    }
                }
                return out;
            }
            if batch.get(certain + accepted) != Some(&next) {
                break next;
            }
            accepted += 1;
        };
        let kept = model.truncate(past + certain + accepted);
        debug_assert_eq!(kept, past + certain + accepted);
        draft.follow(accepted, next);
        batch.clear();
        batch.push(next);
    }
}

/// 끝에서 같은 묶음이 이어질 때 되풀이로 보는 기준. 짧은 묶음은 강조나 노래일 수 있어서 더 여러 번 이어져야 한다.
struct Rule {
    longest: usize,
    copies: usize,
    /// 이만큼의 토큰에 걸쳐 이어져야 한다.
    least: usize,
    /// 이만큼 이어졌으면 `copies`보다 적어도 된다.
    enough: usize,
    fewest: usize,
}

/// 쓰는 도중에 멈추는 기준. 멈추면 뒤의 말을 잃으므로 엄하게 본다.
const WHILE_WRITING: Rule = Rule { longest: 128, copies: 8, least: 64, enough: 192, fewest: 4 };
/// 이미 한도에 닿아 멈춘 글에서 되풀이한 끝을 지우는 기준.
const AT_THE_LIMIT: Rule = Rule { longest: 256, copies: 3, least: 32, enough: 768, fewest: 3 };

/// 글의 끝에서 되풀이되는 묶음의 길이.
fn repeating_block(tokens: &[u32], rule: &Rule) -> Option<usize> {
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

/// 처음으로 되풀이한 곳에서 묶음을 하나만 남기고 그 뒤를 모두 버린다. 되풀이하다가 조금씩 달라지는 글은 끝만 보아서는 찾지 못한다. 되풀이가
/// 없으면 false.
fn cut_repeats(tokens: &mut Vec<u32>) -> bool {
    let found = (AT_THE_LIMIT.least..=tokens.len())
        .find_map(|end| repeating_block(&tokens[..end], &AT_THE_LIMIT).map(|block| (end, block)));
    let Some((end, block)) = found else { return false };
    tokens.truncate(end);
    drop_repeats(tokens, block);
    true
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

    #[test]
    fn text_at_the_limit_is_cut_where_it_starts_to_repeat() {
        let mut same = [&[1, 2, 3][..], &[7, 8].repeat(40)].concat();
        assert!(cut_repeats(&mut same));
        assert_eq!(same, [1, 2, 3, 7, 8]);
        // 되풀이가 도중에 달라져 끝에서는 보이지 않는 글.
        let mut changed = [&[1, 2, 3][..], &[7, 8].repeat(20), &[9, 7, 8, 8, 9, 7]].concat();
        assert!(repeating_block(&changed, &AT_THE_LIMIT).is_none());
        assert!(cut_repeats(&mut changed));
        assert_eq!(changed, [1, 2, 3, 7, 8]);
        let mut plain: Vec<u32> = (0..100).collect();
        assert!(!cut_repeats(&mut plain));
        assert_eq!(plain.len(), 100);
    }
}
