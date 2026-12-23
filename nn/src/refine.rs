//! 전사한 글을 다듬는 언어 모델(Qwen3 구조).
//!
//! 입력은 `[<|fim_prefix|> 사전의 단어] <|fim_suffix|> 원문 <|fim_middle|>`이고 이어서 다듬은 글이 나온다. 다듬은 글은 원문과
//! 거의 같으므로 원문을 초안으로 쓴다.

use std::path::Path;

use crate::{
    Result,
    decoder::{Decoder, DecoderConfig, Names},
    generate::{Draft, Limits, Pools, Stop, generate},
    gguf::Gguf,
    text::ByteTokenizer,
};

/// 사전, 원문, 다듬은 글을 합한 토큰 수의 한도.
const MAX_TOKENS: usize = 2048;

const NAMES: Names = Names {
    embedding: "token_embd",
    norm: "output_norm",
    layer: "blk.",
    self_norm: "attn_norm",
    self_attention: ["attn_q", "attn_k", "attn_v", "attn_output", "attn_q_norm", "attn_k_norm"],
    cross_attention: None,
    ff_norm: "ffn_norm",
    ff: ["ffn_gate", "ffn_up", "ffn_down"],
};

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
    pools: Pools,
    tokenizer: ByteTokenizer,
    decoder: Decoder,
    /// 상태에 들어 있는 토큰.
    fed: Vec<u32>,
    /// 토큰마다 글자나 숫자가 없는지 여부.
    marks: Vec<bool>,
    /// 사전, 원문, 다듬은 글이 시작하는 곳을 나타내는 토큰.
    sections: [u32; 3],
}

impl Refiner {
    pub fn open(path: &Path, threads: usize) -> Result<Self> {
        let gguf = Gguf::open(path)?;
        if gguf.text("general.architecture")? != "qwen3" {
            return Err("not a Qwen3 model".into());
        }
        let size = |name: &str| gguf.size(&format!("qwen3.{name}"));
        let &[width, vocab] = gguf.tensor("token_embd.weight")?.shape.as_slice() else {
            return Err("unexpected shape of the embedding".into());
        };
        let config = DecoderConfig {
            layers: size("block_count")?,
            width,
            heads: size("attention.head_count")?,
            kv_heads: size("attention.head_count_kv")?,
            head_width: size("attention.key_length")?,
            ff_width: size("feed_forward_length")?,
            eps: gguf.f32("qwen3.attention.layer_norm_rms_epsilon")?,
            rope_theta: gguf.f32("qwen3.rope.freq_base")?,
            vocab,
            max_tokens: size("context_length")?.min(MAX_TOKENS),
            end: gguf.id("tokenizer.ggml.eos_token_id")?,
        };
        let tokenizer = ByteTokenizer::load(&gguf)?;
        tokenizer.check(vocab)?;
        let mut pools = Pools::new(threads);
        Ok(Self {
            decoder: Decoder::load(&gguf, &config, &NAMES, &mut pools.many)?,
            marks: tokenizer.marks(),
            sections: [
                tokenizer.control("<|fim_prefix|>")?,
                tokenizer.control("<|fim_suffix|>")?,
                tokenizer.control("<|fim_middle|>")?,
            ],
            fed: Vec::new(),
            tokenizer,
            pools,
        })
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
        let start = [self.sections[2]];
        let limits = Limits { tokens: limit, stop_repeats: false };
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
        self.decoder.advance(self.pools.of(tokens.len()), tokens, 0).to_vec()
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
        self.decoder.truncate(same);
        let rest = &tokens[same..];
        if !rest.is_empty() {
            self.decoder.advance(self.pools.of(rest.len()), rest, rest.len());
        }
        self.fed = tokens.to_vec();
    }
}

/// 한 번에 넣는 초안의 토큰 수.
const AHEAD: usize = 16;
/// 토큰 하나로 자리를 찾을 때 보는 앞뒤의 범위.
const LOOK: usize = 16;

/// 원문을 초안으로 쓴다. 다듬은 글은 원문에서 말을 빼거나 부호를 더한 것이므로, 어긋나면 글자가 있는 토큰만으로 원문의 자리를
/// 다시 찾는다.
struct SourceDraft<'a> {
    source: &'a [u32],
    marks: &'a [bool],
    at: usize,
    /// 원문에서 부호가 아닌 토큰의 자리.
    solid: Vec<usize>,
    /// 지금까지 나온 토큰에서 부호를 뺀 마지막 세 개.
    said: Vec<u32>,
}

impl<'a> SourceDraft<'a> {
    fn new(source: &'a [u32], marks: &'a [bool]) -> Self {
        let solid = (0..source.len()).filter(|&at| !marks[source[at] as usize]).collect();
        Self { source, marks, at: 0, solid, said: Vec::new() }
    }

    /// 마지막에 나온 토큰 셋, 둘, 하나의 차례로 원문에서 같은 곳을 찾아 그다음 자리를 돌려준다.
    fn find(&self) -> Option<usize> {
        (1..=self.said.len()).rev().find_map(|size| {
            let said = &self.said[self.said.len() - size..];
            let same = |spots: &&[usize]| spots.iter().zip(said).all(|(&at, &token)| self.source[at] == token);
            let next = self.solid.windows(size).filter(same).map(|spots| spots[size - 1] + 1);
            let near = next.filter(|next| size > 1 || next.abs_diff(self.at) <= LOOK);
            near.min_by_key(|&next| (next.abs_diff(self.at), next))
        })
    }
}

impl Draft for SourceDraft<'_> {
    fn next(&self) -> &[u32] {
        &self.source[self.at..self.source.len().min(self.at + AHEAD)]
    }

    fn follow(&mut self, accepted: usize, token: u32) {
        let marks = self.marks;
        let is_mark = |token: u32| marks[token as usize];
        let taken = &self.source[self.at..self.at + accepted];
        self.said.extend(taken.iter().chain([&token]).filter(|&&token| !is_mark(token)));
        self.said.drain(..self.said.len().saturating_sub(3));
        self.at += accepted;
        let next = if is_mark(token) { self.at } else { self.at + 1 };
        self.at = self.find().unwrap_or(next).min(self.source.len());
        if is_mark(token) && self.source.get(self.at).is_some_and(|&next| is_mark(next)) {
            self.at += 1;
        }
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
