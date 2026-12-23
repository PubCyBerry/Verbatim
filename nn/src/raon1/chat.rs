//! Raon-1 nano의 대화 형식.

use super::{Config, Raon1};
use crate::{
    Result,
    chat::{Format, MAX_TOKENS, Opened, Sampling, Turn},
    gguf::Gguf,
    kernels::Pool,
    text::ByteTokenizer,
};

pub fn open(gguf: &Gguf, pool: &mut Pool) -> Result<Opened> {
    let config = Config::load(gguf, MAX_TOKENS)?;
    let tokenizer = ByteTokenizer::load(gguf)?;
    tokenizer.check(config.vocab)?;
    let turn_end = tokenizer.control("<|im_end|>")?;
    let format = ChatMl {
        turn: tokenizer.control("<|im_start|>")?,
        ends: [turn_end, tokenizer.control("<|endoftext|>")?],
        think: [tokenizer.control("<think>")?, tokenizer.control("</think>")?],
        tokenizer,
    };
    Ok(Opened { model: Box::new(Raon1::load(gguf, &config, pool)?), format: Box::new(format) })
}

struct ChatMl {
    tokenizer: ByteTokenizer,
    turn: u32,
    /// 차례의 끝과 글의 끝.
    ends: [u32; 2],
    think: [u32; 2],
}

impl ChatMl {
    fn text(&self, text: &str, out: &mut Vec<u32>) {
        out.extend(self.tokenizer.encode(text));
    }

    /// 생각과, 답이 바로 이어지는 곳까지. 생각이 없으면 두 토큰을 붙여 쓴다.
    fn thought(&self, thought: &str, out: &mut Vec<u32>) {
        out.push(self.think[0]);
        if !thought.is_empty() {
            self.text(&format!("\n{thought}\n"), out);
        }
        self.close(false, out);
    }
}

impl Format for ChatMl {
    fn write(&self, turns: &[Turn], _first: bool, _thinking: bool, out: &mut Vec<u32>) {
        for turn in turns {
            out.push(self.turn);
            match turn {
                Turn::System(text) => self.text(&format!("system\n{}", text.trim()), out),
                Turn::User(text) => self.text(&format!("user\n{}", text.trim()), out),
                Turn::Assistant { thought, text } => {
                    self.text("assistant\n", out);
                    self.thought(thought.trim(), out);
                    self.text(text.trim(), out);
                }
            }
            out.push(self.ends[0]);
            self.text("\n", out);
        }
    }

    fn open(&self, thinking: bool, out: &mut Vec<u32>) {
        out.push(self.turn);
        self.text("assistant\n", out);
        if thinking {
            out.push(self.think[0]);
            self.text("\n", out);
        } else {
            self.thought("", out);
        }
    }

    fn close(&self, cut: bool, out: &mut Vec<u32>) {
        if cut {
            self.text("\n", out);
        }
        out.push(self.think[1]);
        self.text("\n\n", out);
    }

    fn thought_end(&self) -> Option<u32> {
        Some(self.think[1])
    }

    fn ends(&self) -> &[u32] {
        &self.ends
    }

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
