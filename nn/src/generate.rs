//! 초안을 검증하면서 글을 만드는 greedy 해독.
//!
//! 토큰 하나를 실행하든 여러 개를 실행하든 가중치 전체를 메모리에서 읽어야 하므로 걸리는 시간이 비슷하다. 그래서 다음에
//! 올 것 같은 토큰을 함께 넣고, decoder가 고른 토큰과 같은 데까지 한 번에 받아들인다. 다르면 거기서부터 decoder가 고른
//! 토큰으로 이어 가므로 결과는 초안과 상관없이 하나씩 실행한 것과 같다.

use crate::{
    draft::Previous,
    kernels::{Pool, cores},
    prefix::Saved,
};

/// 점수를 남겨 두는 자리의 수. 점수는 자리마다 어휘의 크기만큼 커서 모두 남기지 않는다.
pub const SCORED: usize = 16;

/// 토큰을 이어 넣으면 다음 토큰을 고르는 모델.
#[allow(clippy::len_without_is_empty)]
pub trait Model {
    /// `tokens`를 이어서 넣고, `from`번째 토큰부터 토큰마다 그다음에 올 가능성이 가장 높은 토큰을 돌려준다.
    ///
    /// 여러 개를 한 번에 넣은 결과는 하나씩 넣은 결과와 비트까지 같다.
    fn advance(&mut self, pool: &mut Pool, tokens: &[u32], from: usize) -> &[u32];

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

    /// 앞으로 [`logits`](Self::logits)를 읽을지 여부. 읽지 않으면 가장 높은 토큰만 더 빨리 고르는 모델이 있다. 처음에는 읽는 것으로 본다.
    fn keep_logits(&mut self, _keep: bool) {}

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

    /// GPU에서 실행하는지 여부. 실패해 CPU가 이어받은 뒤로는 false다.
    fn on_gpu(&self) -> bool {
        false
    }

    /// 더는 계산할 수 없는 까닭. 있으면 그 뒤로 나온 토큰과 점수를 쓰면 안 된다. [`advance`](Self::advance)가 오류를 돌려주지 않으므로
    /// 결과를 쓰기 전에 부른다.
    fn failure(&self) -> Option<&str> {
        None
    }
}

/// 토큰 수에 따라 고르는 스레드 풀.
///
/// 토큰이 적으면 가중치를 메모리에서 읽는 속도가 한계라서, 스레드를 늘려도 어느 수부터는 빨라지지 않거나 오히려 느려진다.
pub struct Pools {
    pub many: Pool,
    few: Pool,
}

impl Pools {
    /// 이만큼까지의 토큰은 `few`로 계산한다.
    pub(crate) const FEW: usize = 4;

    pub fn new(threads: usize) -> Self {
        Self::with_few(threads, threads.min(Self::most_for_few()))
    }

    /// 토큰이 적을 때 쓰는 스레드의 수의 한도.
    ///
    /// Galaxy S25에서는 2개가 가장 빨랐다. PC는 코어 하나가 메모리를 읽는 속도가 느려 더 써야 하지만, 코어의 수를 넘기면 느려진다. 다른
    /// 프로그램이 쓸 코어도 남긴다.
    fn most_for_few() -> usize {
        if cfg!(target_arch = "x86_64") { cores().min(6) } else { 2 }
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
    /// 적을 수 있는 토큰이 없다. 글을 끝낼 수도 없는 곳이다.
    Stuck,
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

/// 점수가 가장 높은 토큰과 모든 토큰의 점수에서 다음 토큰을 뽑는 함수. 뽑을 것이 없으면 `None`이고, 그러면 글이 [`Stop::Stuck`]으로 끝난다.
pub type Pick<'a> = &'a mut dyn FnMut(u32, &[f32]) -> Option<u32>;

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

/// 모델의 상태에 `prompt`를 이어 넣고 점수가 가장 높은 토큰으로 글을 만든다.
///
/// `aborted`는 모델을 실행할 때마다 확인한다.
pub fn generate(
    model: &mut dyn Model,
    pools: &mut Pools,
    prompt: &[u32],
    draft: &mut dyn Draft,
    limits: Limits,
    aborted: &dyn Fn() -> bool,
) -> Generated {
    let ends = [model.end()];
    let watch = Watch { aborted, ends: &ends, pick: None, heard: &mut |_| {} };
    generate_with(model, pools, prompt, draft, limits, watch)
}

/// [`generate`]와 같고, 토큰을 뽑는 방법과 끝내는 토큰을 정한다. 뽑는 방법을 정했으면 `prompt`는 토큰 하나여야 한다.
pub fn generate_with(
    model: &mut dyn Model,
    pools: &mut Pools,
    prompt: &[u32],
    draft: &mut dyn Draft,
    limits: Limits,
    mut watch: Watch,
) -> Generated {
    assert!(watch.pick.is_none() || prompt.len() == 1, "the scores of a long prompt are not kept");
    model.keep_logits(watch.pick.is_some());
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
        let best = model.advance(pools.of(batch.len()), &batch, certain - 1).to_vec();
        out.passes += 1;

        let mut accepted = 0;
        let next = loop {
            let next = match &mut watch.pick {
                // 계산하지 못한 점수에서는 뽑지 않는다.
                Some(_) if model.failure().is_some() => None,
                Some(pick) => pick(best[accepted], model.logits(accepted)),
                None => Some(best[accepted]),
            };
            let Some(next) = next else {
                out.stop = Stop::Stuck;
                return out;
            };
            if watch.ends.contains(&next) {
                out.stop = Stop::End;
                return out;
            }
            out.tokens.push(next);
            (watch.heard)(next);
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
        let kept = model.truncate(past + certain + accepted);
        debug_assert_eq!(kept, past + certain + accepted);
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

/// 한도에 닿은 글에서 처음으로 되풀이한 곳. 되풀이하다가 조금씩 달라지는 글은 끝만 보아서는 찾지 못한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Loop {
    /// 되풀이하는 묶음이 처음 나온 자리.
    first: usize,
    block: usize,
    /// 똑같이 되풀이한 부분의 끝.
    end: usize,
}

impl Loop {
    fn find(tokens: &[u32]) -> Option<Self> {
        let (found, block) = (AT_THE_LIMIT.least..=tokens.len())
            .find_map(|end| repeating_block(&tokens[..end], &AT_THE_LIMIT).map(|block| (end, block)))?;
        let same = |at: usize| tokens[at] == tokens[at - block];
        let first = (block..found).rev().find(|&at| !same(at)).map_or(0, |at| at + 1 - block);
        let end = (found..tokens.len()).find(|&at| !same(at)).unwrap_or(tokens.len());
        Some(Self { first, block, end })
    }

    /// 글에 있는 되풀이를 앞에서부터 모두 찾는다.
    fn find_all(tokens: &[u32]) -> Vec<Self> {
        let mut all: Vec<Self> = Vec::new();
        while let from = all.last().map_or(0, |last| last.end)
            && let Some(Self { first, block, end }) = Self::find(&tokens[from..])
        {
            all.push(Self { first: from + first, block, end: from + end });
        }
        all
    }

    /// 모델이 빠져나오지 못한 되풀이와, 그 앞에서 스스로 끝낸 되풀이. 되풀이하지 않던 말이 뒤에 이어지면 스스로 끝낸 것이다. 조금씩
    /// 달라지며 되풀이하는 것에는 같은 말만 이어진다.
    fn find_stuck(tokens: &[u32]) -> Option<(Vec<Self>, Self)> {
        let all = Self::find_all(tokens);
        let goes_on = |index: usize| {
            let (own, until) = (&all[index], all.get(index + 1).map_or(tokens.len(), |next| next.first));
            has_other_words(&tokens[own.end..until], &tokens[own.first..own.end])
        };
        let stuck = (0..all.len()).find(|&index| !goes_on(index)).unwrap_or(0);
        all.get(stuck).map(|found| (all[..stuck].to_vec(), *found))
    }

    /// `tokens`의 되풀이마다 묶음을 하나만 남긴다. 묶음의 가운데에서 끝난 것은 말하던 데까지 남긴다.
    fn once(tokens: &[u32], loops: &[Self]) -> Vec<u32> {
        let (mut text, mut from) = (Vec::new(), 0);
        for Self { first, block, end } in loops {
            let once = first + block;
            text.extend(&tokens[from..once]);
            from = end - (end - once) % block;
        }
        text.extend(&tokens[from..]);
        text
    }
}

/// 되풀이하던 말 `said`가 아닌 말이 `tokens`에 있는지 여부. 조금 달라진 되풀이에는 다른 토큰이 하나쯤 섞이므로 두 가지부터 센다.
fn has_other_words(tokens: &[u32], said: &[u32]) -> bool {
    let mut others = tokens.iter().filter(|token| !said.contains(token));
    others.next().is_some_and(|first| others.any(|other| other != first))
}

/// 되풀이를 떠나 다시 쓰는 횟수의 한도.
const ESCAPES: usize = 2;

/// 되풀이에 빠져 한도에 닿은 글을 고친다. `start`는 글을 쓰기 전에 모델의 상태에 있던 토큰의 수이고, 글을 쓴 뒤에 바로 부른다.
///
/// 되풀이하는 동안에도 모델은 음성을 따라가므로, 되풀이한 말이 끝난 곳에서는 뒤에 이어지는 말의 점수가 되풀이하는 말에 가까워진다. 가장 가까운
/// 자리로 돌아가 그 말을 고르고 이어 쓴다. 되풀이한 묶음은 하나만 남긴다. 그래도 글을 끝내지 못하면 또 되풀이하기
/// 전까지 남긴다. 되풀이하던 말만 다시 나왔으면 그것도 버린다.
///
/// 되풀이한 횟수는 알 수 없어 이어진 숫자는 틀릴 수 있으므로, 끝까지 썼어도 [`Stop::Repeated`]로 끝난 글이다.
pub fn leave_repeats(
    model: &mut dyn Model,
    pools: &mut Pools,
    mut start: usize,
    limits: Limits,
    generated: &mut Generated,
    aborted: &dyn Fn() -> bool,
) {
    let Some((mut before, mut found)) = Loop::find_stuck(&generated.tokens).filter(|_| generated.stop == Stop::Limit)
    else {
        return;
    };
    let room = limits.tokens - start;
    let said = generated.tokens[found.first..found.end].to_vec();
    let mut tokens = std::mem::take(&mut generated.tokens);
    generated.stop = Stop::Repeated;
    generated.tokens = Loop::once(&tokens[..found.first + found.block], &before);
    let sure = generated.tokens.len();
    // 되풀이를 떠난 자리까지의 글.
    let mut text = Vec::new();
    for _ in 0..ESCAPES {
        let (at, next) = way_out(model, pools, start, &tokens, found, &mut generated.passes);
        if next == model.end() {
            // 뒤에 한 말이 정말 없는지는 알 수 없다.
            break;
        }
        before.push(Loop { end: at, ..found });
        text.extend(Loop::once(&tokens[..at], &before));
        start = model.truncate(start + at);
        let limits = Limits { tokens: start + 1 + room, ..limits };
        let more = generate(model, pools, &[next], &mut Previous::new(&[]), limits, aborted);
        generated.passes += more.passes;
        if more.stop == Stop::Aborted {
            generated.stop = Stop::Aborted;
            break;
        }
        tokens = [&[next], &more.tokens[..]].concat();
        let all = Loop::find_all(&tokens);
        if more.stop == Stop::End && all.is_empty() {
            generated.tokens = [text, tokens].concat();
            return;
        }
        let Some(again) = Loop::find_stuck(&tokens).filter(|_| more.stop == Stop::Limit) else {
            generated.tokens = [text, Loop::once(&tokens, &all)].concat();
            break;
        };
        (before, found) = again;
        generated.tokens = [&text[..], &Loop::once(&tokens[..found.first + found.block], &before)].concat();
    }
    if !has_other_words(&generated.tokens[sure..], &said) {
        generated.tokens.truncate(sure);
    }
}

/// 되풀이하는 말이 아닌 토큰의 점수가 가장 가까운 자리와 그 토큰.
fn way_out(
    model: &mut dyn Model,
    pools: &mut Pools,
    start: usize,
    tokens: &[u32],
    found: Loop,
    passes: &mut usize,
) -> (usize, u32) {
    // 앞의 토큰까지 넣은 뒤에 다음 토큰의 점수가 나온다.
    let mut at = found.first + found.block;
    model.truncate(start + at - 1);
    let mut best = (f32::INFINITY, at, tokens[at]);
    for part in tokens[at - 1..found.end - 1].chunks(SCORED) {
        model.advance(pools.of(part.len()), part, 0);
        *passes += 1;
        for index in 0..part.len() {
            let (logits, said) = (model.logits(index), tokens[at]);
            let others = (0..).zip(logits).filter(|(token, _)| *token != said);
            let (other, score) = others.max_by(|a, b| a.1.total_cmp(b.1)).expect("the vocabulary has many tokens");
            let gap = logits[said as usize] - score;
            if gap < best.0 {
                best = (gap, at, other);
            }
            at += 1;
        }
    }
    (best.1, best.2)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::quote::Quote;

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
    fn a_loop_is_found_where_it_starts_and_leaves_one_copy() {
        let same = [&[1, 2, 3][..], &[7, 8].repeat(40)].concat();
        assert_eq!(Loop::find(&same), Some(Loop { first: 3, block: 2, end: 83 }));
        // 되풀이가 도중에 달라져 끝에서는 보이지 않는 글.
        let changed = [&[1, 2, 3][..], &[7, 8].repeat(20), &[9, 7, 8, 8, 9, 7]].concat();
        assert!(repeating_block(&changed, &AT_THE_LIMIT).is_none());
        let found = Loop::find(&changed).unwrap();
        assert_eq!(found, Loop { first: 3, block: 2, end: 43 });
        let leave = |at: usize| Loop::once(&changed[..at], &[Loop { end: at, ..found }]);
        assert_eq!(leave(5), [1, 2, 3, 7, 8]);
        assert_eq!(leave(21), [1, 2, 3, 7, 8]);
        // 묶음의 가운데에서 떠나면 말하던 데까지 남긴다.
        assert_eq!(leave(22), [1, 2, 3, 7, 8, 7]);
        assert_eq!(Loop::find(&[5].repeat(40)), Some(Loop { first: 0, block: 1, end: 40 }));
        assert_eq!(Loop::find(&(0..100).collect::<Vec<_>>()), None);
    }

    #[test]
    fn a_loop_that_ended_with_other_words_is_not_the_stuck_one() {
        let two = [&[1, 2][..], &[9].repeat(40), &[3, 4], &[8].repeat(50)].concat();
        let [nines, eights] = [Loop { first: 2, block: 1, end: 42 }, Loop { first: 44, block: 1, end: 94 }];
        assert_eq!(Loop::find_all(&two), [nines, eights]);
        assert_eq!(Loop::find_stuck(&two), Some((vec![nines], eights)));
        assert_eq!(Loop::once(&two, &[nines, eights]), [1, 2, 9, 3, 4, 8]);
        assert!(has_other_words(&[7, 3, 4], &[7, 8]) && !has_other_words(&[7, 3, 3, 8], &[7, 8]));
        // 묶음이 조금 달라져도 같은 말을 되풀이하고 있으면 처음 것에서 빠져나와야 한다.
        let changed = [&[7, 8].repeat(20)[..], &[8, 7, 7], &[8, 7, 7].repeat(20)].concat();
        assert_eq!(Loop::find_stuck(&changed).map(|(before, found)| (before.len(), found.first)), Some((0, 0)));
    }

    /// 정해 둔 점수를 내는 모델. 지금까지 넣은 토큰을 받아 첫째와 둘째로 고를 토큰을 돌려주는 함수와, 두 점수의 차이다.
    pub(crate) struct Stuck {
        next: fn(&[u32]) -> (u32, u32, f32),
        fed: Vec<u32>,
        logits: Vec<Vec<f32>>,
        best: Vec<u32>,
    }

    impl Stuck {
        pub(crate) fn new(next: fn(&[u32]) -> (u32, u32, f32)) -> Self {
            Self { next, fed: Vec::new(), logits: Vec::new(), best: Vec::new() }
        }
    }

    impl Model for Stuck {
        fn advance(&mut self, _: &mut Pool, tokens: &[u32], from: usize) -> &[u32] {
            self.logits.clear();
            for &token in tokens {
                self.fed.push(token);
                let (first, second, gap) = (self.next)(&self.fed);
                let mut logits = vec![0.0; VOCAB];
                (logits[second as usize], logits[first as usize]) = (9.0 - gap, 9.0);
                self.logits.push(logits);
            }
            self.logits.drain(..from);
            let best = |logits: &Vec<f32>| (0..VOCAB).max_by(|&a, &b| logits[a].total_cmp(&logits[b])).unwrap() as u32;
            self.best = self.logits.iter().map(best).collect();
            &self.best
        }
        fn truncate(&mut self, len: usize) -> usize {
            self.fed.truncate(len);
            self.fed.len()
        }
        fn rewind(&self) -> usize {
            usize::MAX
        }
        fn len(&self) -> usize {
            self.fed.len()
        }
        fn max_tokens(&self) -> usize {
            500
        }
        fn end(&self) -> u32 {
            0
        }
        fn logits(&self, index: usize) -> &[f32] {
            &self.logits[index]
        }
        fn save_state(&self, _: &mut Vec<u8>) {}
        fn load_state(&mut self, _: usize, _: &mut Saved) -> Option<()> {
            None
        }
        fn trim(&mut self) {}
        fn memory(&self) -> Vec<(&'static str, usize)> {
            Vec::new()
        }
    }

    const VOCAB: usize = 600;

    /// `next`가 쓴 글을 `leave_repeats`로 고친다.
    fn leave(next: fn(&[u32]) -> (u32, u32, f32), aborted: &dyn Fn() -> bool) -> (Vec<u32>, Stop) {
        let mut model = Stuck::new(next);
        let (mut pools, limits) = (Pools::new(1), Limits { tokens: 100, stop_repeats: false });
        let mut out = generate(&mut model, &mut pools, &[7], &mut Previous::new(&[]), limits, &|| false);
        assert_eq!((out.stop, out.tokens.len()), (Stop::Limit, 99));
        leave_repeats(&mut model, &mut pools, 1, limits, &mut out, aborted);
        (out.tokens, out.stop)
    }

    /// 끝에 `token`이 이어진 수.
    fn run(fed: &[u32], token: u32) -> usize {
        fed.iter().rev().take_while(|&&fed| fed == token).count()
    }

    /// 21번 말한 곳에서 `other`가 가장 가까워지는, 빠져나오지 못하는 되풀이.
    fn stuck(fed: &[u32], token: u32, other: u32) -> (u32, u32, f32) {
        (token, other, 1.0 + run(fed, token).abs_diff(21) as f32 / 100.0)
    }

    /// 앞의 글을 옮겨 적다가 가끔 다른 말을 하는 모델이 쓴 글은, 초안이 있어도 없어도 같다.
    #[test]
    fn quoting_what_was_said_does_not_change_the_text() {
        let next = |fed: &[u32]| match fed.len() {
            200 => (0, 1, 1.0),
            len if len % 23 < 3 => (300 + (len * len) as u32 % 250, 1, 1.0),
            len => (fed[len - 20 - len / 60], 1, 1.0),
        };
        let source: Vec<u32> = (100..140).collect();
        let write = |draft: &mut dyn Draft| {
            let mut model = Stuck { next, fed: source[..39].to_vec(), logits: Vec::new(), best: Vec::new() };
            let limits = Limits { tokens: 400, stop_repeats: false };
            let watch = Watch { aborted: &|| false, ends: &[0], pick: None, heard: &mut |_| {} };
            generate_with(&mut model, &mut Pools::new(1), &source[39..], draft, limits, watch)
        };
        let (plain, quoted) = (write(&mut Previous::new(&[])), write(&mut Quote::new(&source)));
        assert_eq!((plain.stop, plain.tokens.len(), plain.passes), (Stop::End, 160, 161));
        assert_eq!((quoted.stop, &quoted.tokens), (Stop::End, &plain.tokens));
        assert!(quoted.passes < 80, "{}", quoted.passes);
    }

    /// 고를 수 있는 것을 제한해도 초안이 있을 때와 없을 때의 글이 같고, 고를 것이 없으면 거기에서 멈춘다.
    #[test]
    fn a_limited_choice_does_not_depend_on_the_draft() {
        // 세 번에 한 번은 쓸 수 없는 599를 가장 높게 본다.
        let next: fn(&[u32]) -> (u32, u32, f32) = |fed| match fed.len() {
            len if len % 3 == 0 => (599, 100 + len as u32, 1.0),
            len => (100 + len as u32, 1, 1.0),
        };
        let source: Vec<u32> = (100..160).collect();
        let write = |draft: &mut dyn Draft, stuck: usize| {
            let (mut asked, mut heard) = (0, Vec::new());
            let mut pick = |best: u32, logits: &[f32]| {
                asked += 1;
                let allowed = (0..599).max_by(|&a, &b| logits[a as usize].total_cmp(&logits[b as usize]));
                if asked == stuck { None } else { Some(best).filter(|best| *best != 599).or(allowed) }
            };
            let limits = Limits { tokens: 50, stop_repeats: false };
            let mut hear = |token| heard.push(token);
            let watch = Watch { aborted: &|| false, ends: &[0], pick: Some(&mut pick), heard: &mut hear };
            let (mut model, mut pools) = (Stuck::new(next), Pools::new(1));
            let out = generate_with(&mut model, &mut pools, &[100], draft, limits, watch);
            assert_eq!(out.tokens, heard);
            out
        };
        let plain = write(&mut Previous::new(&[]), 0);
        let quoted = write(&mut Quote::new(&source), 0);
        assert_eq!((plain.stop, plain.passes, &plain.tokens[..]), (Stop::Limit, 49, &source[1..50]));
        assert_eq!((quoted.stop, &quoted.tokens), (Stop::Limit, &plain.tokens));
        assert!(quoted.passes < 10, "{}", quoted.passes);
        for draft in [&mut Previous::new(&[]) as &mut dyn Draft, &mut Quote::new(&source)] {
            let out = write(draft, 21);
            assert_eq!((out.stop, &out.tokens[..]), (Stop::Stuck, &source[1..21]));
        }
    }

    #[test]
    fn words_after_a_loop_are_written() {
        let with_more = |fed: &[u32]| match fed.last().unwrap() {
            7 => (1, 0, 5.0),
            1 => (2, 0, 5.0),
            3 => (4, 0, 5.0),
            4 => (0, 1, 5.0),
            _ => stuck(fed, 9, 3),
        };
        assert_eq!(leave(with_more, &|| false), (vec![1, 2, 9, 3, 4], Stop::Repeated));
        assert_eq!(leave(with_more, &|| true), (vec![1, 2, 9], Stop::Aborted));
        let nothing_more = |fed: &[u32]| match fed.last().unwrap() {
            7 => (1, 0, 5.0),
            1 => (2, 0, 5.0),
            _ => stuck(fed, 9, 0),
        };
        assert_eq!(leave(nothing_more, &|| false), (vec![1, 2, 9], Stop::Repeated));
    }

    #[test]
    fn words_between_two_loops_are_kept() {
        // 모델이 9를 40번 쓰고 스스로 3 4로 넘어간 뒤 8에서 빠져나오지 못하고, 뒤에 한 말은 없다.
        let ended = |fed: &[u32]| match fed.last().unwrap() {
            7 => (1, 0, 5.0),
            1 => (2, 0, 5.0),
            3 => (4, 0, 5.0),
            4 | 8 => stuck(fed, 8, 0),
            _ if run(fed, 9) == 40 => (3, 9, 5.0),
            _ => (9, 0, 0.5),
        };
        assert_eq!(leave(ended, &|| false), (vec![1, 2, 9, 3, 4, 8], Stop::Repeated));
        // 9에서 빠져나온 뒤 8에서 다시 빠져나오지 못한다.
        let twice = |fed: &[u32]| match fed.last().unwrap() {
            7 => (1, 0, 5.0),
            1 => (2, 0, 5.0),
            3 => (4, 0, 5.0),
            4 | 8 => stuck(fed, 8, 0),
            _ => stuck(fed, 9, 3),
        };
        assert_eq!(leave(twice, &|| false), (vec![1, 2, 9, 3, 4, 8], Stop::Repeated));
    }

    #[test]
    fn rewritten_words_are_kept_however_the_text_ends() {
        // 다시 쓴 글에 되풀이가 있지만 모델이 스스로 끝냈다.
        let ends = |fed: &[u32]| match fed.last().unwrap() {
            7 => (1, 0, 5.0),
            1 => (2, 0, 5.0),
            3 => (8, 0, 5.0),
            8 if run(fed, 8) == 40 => (5, 8, 5.0),
            8 => (8, 0, 5.0),
            5 => (0, 1, 5.0),
            _ => stuck(fed, 9, 3),
        };
        assert_eq!(leave(ends, &|| false), (vec![1, 2, 9, 3, 8, 5], Stop::Repeated));
        // 다시 쓴 글이 되풀이 없이 한도에 닿았다.
        let goes_on = |fed: &[u32]| match *fed.last().unwrap() {
            7 => (1, 0, 5.0),
            1 => (2, 0, 5.0),
            token @ 10.. => (token + 1, 0, 5.0),
            _ => stuck(fed, 9, 10),
        };
        let (text, stop) = leave(goes_on, &|| false);
        assert_eq!((&text[..5], text.len(), stop), (&[1, 2, 9, 10, 11][..], 3 + 100, Stop::Repeated));
        // 빠져나왔지만 하던 말만 조금 다르게 되풀이한다.
        let same = |fed: &[u32]| match fed.last().unwrap() {
            7 => (1, 0, 5.0),
            1 => (2, 0, 5.0),
            3 => stuck(fed, 3, 9),
            _ => stuck(fed, 9, 3),
        };
        assert_eq!(leave(same, &|| false), (vec![1, 2, 9], Stop::Repeated));
        // 빠져나온 곳마다 다시 되풀이해서 횟수를 다 썼다.
        let again = |fed: &[u32]| match fed.last().unwrap() {
            7 => (1, 0, 5.0),
            1 => (2, 0, 5.0),
            3 => stuck(fed, 3, 4),
            4 => stuck(fed, 4, 5),
            5 => stuck(fed, 5, 6),
            _ => stuck(fed, 9, 3),
        };
        assert_eq!(leave(again, &|| false), (vec![1, 2, 9, 3, 4], Stop::Repeated));
    }
}
