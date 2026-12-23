//! LFM3의 대화 형식.

use super::{Config, Lfm3};
use crate::{
    Result,
    chat::{Format, MAX_TOKENS, Opened, Sampling, Turn},
    gguf::Gguf,
    kernels::Pool,
    text::ByteTokenizer,
};

/// 생각을 도중에 끝낼 때 덧붙이는 말. 모델이 스스로 끝낼 때 쓰는 말이다. 없으면 답에 생각을 이어 쓸 때가 있다.
const CLOSING: &str = "\n\nI'll output that.";

pub fn open(gguf: &Gguf, pool: &mut Pool) -> Result<Opened> {
    let config = Config::load(gguf, MAX_TOKENS)?;
    let tokenizer = ByteTokenizer::load(gguf)?;
    tokenizer.check(config.vocab)?;
    let format = ChatMl {
        begin: tokenizer.control("<|startoftext|>")?,
        turn: [tokenizer.control("<|im_start|>")?, tokenizer.control("<|im_end|>")?],
        think: [tokenizer.control("<think>")?, tokenizer.control("</think>")?],
        tokenizer,
    };
    Ok(Opened { model: Box::new(Lfm3::load(gguf, &config, pool)?), format: Box::new(format) })
}

struct ChatMl {
    tokenizer: ByteTokenizer,
    begin: u32,
    turn: [u32; 2],
    think: [u32; 2],
}

impl ChatMl {
    fn text(&self, text: &str, out: &mut Vec<u32>) {
        out.extend(self.tokenizer.encode(text));
    }
}

impl Format for ChatMl {
    fn write(&self, turns: &[Turn], first: bool, _thinking: bool, out: &mut Vec<u32>) {
        out.extend(first.then_some(self.begin));
        for turn in turns {
            out.push(self.turn[0]);
            match turn {
                Turn::System(text) => self.text(&format!("system\n{text}"), out),
                Turn::User(text) => self.text(&format!("user\n{text}"), out),
                Turn::Assistant { thought, text } => {
                    self.text("assistant\n", out);
                    out.push(self.think[0]);
                    self.text(thought, out);
                    out.push(self.think[1]);
                    self.text(text, out);
                }
            }
            out.push(self.turn[1]);
            self.text("\n", out);
        }
    }

    fn open(&self, thinking: bool, out: &mut Vec<u32>) {
        out.push(self.turn[0]);
        self.text("assistant\n", out);
        out.push(self.think[0]);
        if !thinking {
            self.close(false, out);
        }
    }

    fn close(&self, cut: bool, out: &mut Vec<u32>) {
        if cut {
            self.text(CLOSING, out);
        }
        out.push(self.think[1]);
    }

    /// 생각을 끄면 글을 한 번 쓰고 이 토큰을 낸 뒤 답을 쓸 때가 있다.
    fn thought_end(&self) -> Option<u32> {
        Some(self.think[1])
    }

    fn ends(&self) -> &[u32] {
        &self.turn[1..]
    }

    /// 모델 카드는 temperature 0.1을 권하지만, 그 값에서는 가장 높은 것을 고르는 것과 거의 같다.
    fn sampling(&self, _thinking: bool) -> Sampling {
        Sampling::GREEDY
    }

    fn encode(&self, text: &str) -> Vec<u32> {
        self.tokenizer.encode(text)
    }

    fn bytes(&self, token: u32) -> &[u8] {
        self.tokenizer.bytes(token)
    }

    fn vocab(&self) -> usize {
        self.tokenizer.len()
    }
}
