//! 전사한 글을 다듬는 언어 모델(Qwen3 구조).
//!
//! 입력은 `[<|fim_prefix|> 사전의 단어] <|fim_suffix|> 원문 <|fim_middle|>`이고 이어서 다듬은 글이 나온다. 다듬은 글은 원문과
//! 거의 같으므로 원문을 초안으로 쓴다.

use std::path::Path;

use crate::{
    Result,
    decoder::Decoder,
    generate::{Draft, Limits, Model, Pools, Repeats, Stop, generate},
    gguf::Gguf,
    kernels::Pool,
    pace::{AHEAD, Cost, Paced},
    qwen3,
    store::{self, Unsaved},
    text::ByteTokenizer,
};

/// 사전, 원문, 다듬은 글을 합한 토큰 수의 한도.
const MAX_TOKENS: usize = 2048;

#[derive(Clone, Debug)]
pub struct Refined {
    pub text: String,
    pub stop: Stop,
    /// 만든 토큰.
    pub tokens: Vec<u32>,
    /// 모델을 실행한 횟수. 입력을 읽는 것은 세지 않는다.
    pub passes: usize,
}

pub struct Refiner {
    gguf: Gguf,
    pools: Pools,
    tokenizer: ByteTokenizer,
    decoder: Decoder,
    /// 상태에 들어 있는 토큰.
    fed: Vec<u32>,
    /// 토큰마다 글자나 숫자가 없는지 여부.
    marks: Vec<bool>,
    /// 사전, 원문, 다듬은 글이 시작하는 곳을 나타내는 토큰.
    sections: [u32; 3],
    cost: Cost,
}

impl Refiner {
    /// `store`는 다시 놓은 가중치를 두는 폴더다. 처음 열었으면 연 뒤에 [`unsaved`](Self::unsaved)로 저장을 마친다.
    pub fn open(path: &Path, threads: usize, store: Option<&Path>) -> Result<Self> {
        let gguf = Gguf::open_stored(path, store)?.save_while_loading();
        let mut pools = Pools::new(threads);
        let load = |pool: &mut Pool| qwen3::load(&gguf, MAX_TOKENS, pool);
        let (decoder, tokenizer) = gguf.part(store::DECODER, &mut pools.many, load)?;
        Ok(Self {
            decoder,
            marks: tokenizer.marks(),
            sections: [
                tokenizer.control("<|fim_prefix|>")?,
                tokenizer.control("<|fim_suffix|>")?,
                tokenizer.control("<|fim_middle|>")?,
            ],
            fed: Vec::new(),
            cost: Cost::default(),
            tokenizer,
            pools,
            gguf,
        })
    }

    /// 여는 동안 만든 가중치의 파일. 저장을 마치면 다음부터 그 파일로 연다.
    pub fn unsaved(&self) -> Option<Unsaved> {
        self.gguf.unsaved()
    }

    /// 다듬을 글의 앞부분을 미리 읽는다. 말하는 동안 부르면 나중에 [`refine`](Self::refine)이 그만큼 빨라진다.
    pub fn prepare(&mut self, dictionary: &[&str], source: &str) {
        let (mut prompt, _) = self.prompt(dictionary, source);
        // 마지막 토큰은 뒤에 이어지는 글에 따라 바뀔 수 있다.
        prompt.pop();
        self.feed(&prompt);
    }

    /// `source`를 다듬는다. `aborted`는 모델을 실행할 때마다 확인한다.
    pub fn refine(&mut self, dictionary: &[&str], source: &str, aborted: &dyn Fn() -> bool) -> Result<Refined> {
        let (prompt, source) = self.prompt(dictionary, source);
        // 다듬은 글이 원문보다 훨씬 길면 되풀이에 빠진 것이다.
        let limit = prompt.len() + source.len() * 2 + 32;
        if limit > self.decoder.max_tokens() {
            return Err(format!("the text is too long to refine: {} tokens", source.len()).into());
        }
        self.feed(&prompt);
        let mut draft = SourceDraft::new(&source, &self.marks);
        let mut draft = Paced::new(&mut draft, &mut self.cost, source.len());
        let start = [self.sections[2]];
        let limits = Limits { tokens: limit, repeats: Repeats::Keep };
        let out = generate(&mut self.decoder, &mut self.pools, &start, None, &mut draft, limits, aborted);
        Ok(Refined { text: self.tokenizer.decode(&out.tokens), stop: out.stop, tokens: out.tokens, passes: out.passes })
    }

    /// 글의 끝을 나타내는 토큰.
    pub fn end(&self) -> u32 {
        self.decoder.end()
    }

    /// `tokens`를 처음부터 한 번에 읽고 자리마다 다음 토큰을 고른다. 시험과 측정에 쓴다.
    pub fn next_tokens(&mut self, tokens: &[u32]) -> Vec<u32> {
        self.fed.clear();
        self.decoder.truncate(0);
        self.decoder.advance(self.pools.of(tokens.len()), tokens, None, 0).to_vec()
    }

    /// 원문까지의 입력과 원문의 토큰.
    pub fn prompt(&self, dictionary: &[&str], source: &str) -> (Vec<u32>, Vec<u32>) {
        let source = self.tokenizer.encode(source);
        let mut prompt = Vec::new();
        if !dictionary.is_empty() {
            prompt.push(self.sections[0]);
            prompt.extend(self.tokenizer.encode(&dictionary.join("\n")));
        }
        prompt.push(self.sections[1]);
        prompt.extend(&source);
        (prompt, source)
    }

    /// 상태를 `tokens`로 맞춘다. 앞에서 읽은 것과 같은 부분은 다시 계산하지 않는다.
    fn feed(&mut self, tokens: &[u32]) {
        let tokens = &tokens[..tokens.len().min(self.decoder.max_tokens())];
        let same = self.fed.iter().zip(tokens).take_while(|(a, b)| a == b).count();
        let kept = self.decoder.truncate(same);
        let rest = &tokens[kept..];
        if !rest.is_empty() {
            self.decoder.advance(self.pools.of(rest.len()), rest, None, rest.len());
        }
        self.fed = tokens.to_vec();
    }
}

/// 토큰 하나로 자리를 찾을 때 보는 앞뒤의 범위.
const LOOK: usize = 16;

/// 다듬은 글이 원문의 어디까지 왔는지. 다듬은 글은 원문에서 말을 빼거나 부호를 더한 것이므로, 어긋나면 글자가 있는 토큰만으로
/// 원문의 자리를 다시 찾는다.
#[derive(Clone)]
pub(crate) struct Trail<'a> {
    pub source: &'a [u32],
    pub marks: &'a [bool],
    /// 다음에 나올 것으로 보는 자리.
    pub at: usize,
    /// 지금까지 나온 토큰에서 부호를 뺀 마지막 세 개.
    said: Vec<u32>,
}

impl<'a> Trail<'a> {
    pub(crate) fn new(source: &'a [u32], marks: &'a [bool]) -> Self {
        Self { source, marks, at: 0, said: Vec::new() }
    }

    /// 마지막에 나온 토큰 셋, 둘, 하나의 차례로 원문에서 같은 곳을 찾아 그다음 자리를 돌려준다.
    fn find(&self) -> Option<usize> {
        // 원문에서 부호가 아닌 토큰의 자리.
        let solid: Vec<usize> = (0..self.source.len()).filter(|&at| !self.marks[self.source[at] as usize]).collect();
        (1..=self.said.len()).rev().find_map(|size| {
            let said = &self.said[self.said.len() - size..];
            let same = |spots: &&[usize]| spots.iter().zip(said).all(|(&at, &token)| self.source[at] == token);
            let next = solid.windows(size).filter(same).map(|spots| spots[size - 1] + 1);
            let near = next.filter(|next| size > 1 || next.abs_diff(self.at) <= LOOK);
            near.min_by_key(|&next| (next.abs_diff(self.at), next))
        })
    }

    fn say(&mut self, token: u32) {
        self.said.push(token);
        self.said.drain(..self.said.len().saturating_sub(3));
    }

    /// 다음에 `token`이 나왔다. 부호가 아니면 원문에서 찾았는지 여부를 돌려준다.
    pub(crate) fn take(&mut self, token: u32) -> Option<bool> {
        let is_mark = self.marks[token as usize];
        if !is_mark {
            self.say(token);
        }
        if self.source.get(self.at) == Some(&token) {
            self.at += 1;
            return Some(true);
        }
        let found = self.find();
        let next = if is_mark { self.at } else { self.at + 1 };
        self.at = found.unwrap_or(next).min(self.source.len());
        if is_mark && self.source.get(self.at).is_some_and(|&next| self.marks[next as usize]) {
            self.at += 1;
        }
        (!is_mark).then_some(found.is_some())
    }

    /// `at`에 있는 `token`이 나왔다.
    pub(crate) fn jump(&mut self, at: usize, token: u32) {
        self.say(token);
        self.at = at + 1;
    }
}

/// 원문을 초안으로 쓴다.
pub(crate) struct SourceDraft<'a>(Trail<'a>);

impl<'a> SourceDraft<'a> {
    pub(crate) fn new(source: &'a [u32], marks: &'a [bool]) -> Self {
        Self(Trail::new(source, marks))
    }
}

impl Draft for SourceDraft<'_> {
    fn next(&self) -> &[u32] {
        let Trail { source, at, .. } = self.0;
        &source[at..source.len().min(at + AHEAD)]
    }

    fn follow(&mut self, accepted: usize, token: u32) {
        let trail = &mut self.0;
        for at in trail.at..trail.at + accepted {
            trail.take(trail.source[at]);
        }
        trail.take(token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 원문이 `source`이고 다듬은 글이 `target`일 때 모델을 실행하는 횟수. 토큰 0부터 9까지는 부호다.
    fn passes(source: &[u32], target: &[u32]) -> usize {
        let marks: Vec<bool> = (0..100).map(|token| token < 10).collect();
        let mut draft = SourceDraft::new(source, &marks);
        let (mut done, mut passes) = (0, 0);
        while done < target.len() {
            let accepted = draft.next().iter().zip(&target[done..]).take_while(|(a, b)| a == b).count();
            passes += 1;
            done += accepted;
            if let Some(&token) = target.get(done) {
                draft.follow(accepted, token);
                done += 1;
            }
        }
        passes
    }

    #[test]
    fn the_source_is_found_again_after_an_edit() {
        let source = [11, 12, 1, 13, 14, 15, 16, 17, 18, 19];
        assert_eq!(passes(&source, &source), 1);
        // 말을 뺀 곳, 부호를 더한 곳, 부호를 바꾼 곳마다 한 번씩 더 실행한다.
        assert_eq!(passes(&source, &[11, 12, 1, 15, 16, 17, 18, 19]), 2);
        assert_eq!(passes(&source, &[11, 12, 1, 13, 14, 2, 15, 16, 17, 18, 19]), 2);
        assert_eq!(passes(&source, &[11, 12, 3, 13, 14, 15, 16, 17, 18, 19]), 2);
    }
}
