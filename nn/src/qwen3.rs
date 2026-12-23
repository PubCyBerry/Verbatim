//! Qwen3 언어 모델.

use crate::{
    Result,
    chat::{Format, MAX_TOKENS, Opened, Sampling, Turn},
    decoder::{Decoder, DecoderConfig, Names},
    gguf::Gguf,
    kernels::Pool,
    text::ByteTokenizer,
};

/// GGUF의 `general.architecture`.
pub const ARCHITECTURE: &str = "qwen3";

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

/// 생각을 도중에 끝낼 때 덧붙이는 말. Qwen의 문서가 권하는 문장이다.
const CLOSING: &str =
    "\n\nConsidering the limited time by the user, I have to give the solution based on the thinking directly now.\n";

/// 가중치와 tokenizer를 읽는다. `max_tokens`는 한 번에 다루는 토큰 수의 한도다.
pub(crate) fn load(gguf: &Gguf, max_tokens: usize, pool: &mut Pool) -> Result<(Decoder, ByteTokenizer)> {
    if gguf.text("general.architecture")? != ARCHITECTURE {
        return Err("not a Qwen3 model".into());
    }
    let size = |name: &str| gguf.size(&format!("qwen3.{name}"));
    let &[width, vocab] = gguf.tensor("token_embd.weight")?.shape.as_slice() else {
        return Err("unexpected shape of the embedding".into());
    };
    if gguf.tensor("output.weight").is_ok() {
        return Err("a model with a separate output matrix is not supported".into());
    }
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
        max_tokens: size("context_length")?.min(max_tokens),
        end: gguf.id("tokenizer.ggml.eos_token_id")?,
    };
    let tokenizer = ByteTokenizer::load(gguf)?;
    tokenizer.check(vocab)?;
    Ok((Decoder::load(gguf, &config, &NAMES, pool)?, tokenizer))
}

pub fn open(gguf: &Gguf, pool: &mut Pool) -> Result<Opened> {
    let (decoder, tokenizer) = load(gguf, MAX_TOKENS, pool)?;
    let format = ChatMl {
        turn: [tokenizer.control("<|im_start|>")?, tokenizer.control("<|im_end|>")?],
        think: [tokenizer.control("<think>")?, tokenizer.control("</think>")?],
        ends: [tokenizer.control("<|im_end|>")?, tokenizer.control("<|endoftext|>")?],
        tokenizer,
    };
    Ok(Opened { model: Box::new(decoder), format: Box::new(format) })
}

struct ChatMl {
    tokenizer: ByteTokenizer,
    turn: [u32; 2],
    think: [u32; 2],
    ends: [u32; 2],
}

impl ChatMl {
    fn text(&self, text: &str, out: &mut Vec<u32>) {
        out.extend(self.tokenizer.encode(text));
    }
}

impl Format for ChatMl {
    /// 앞 차례의 생각은 읽지 않고, 보기로 넣은 답의 생각만 읽는다.
    fn write(&self, turns: &[Turn], first: bool, _thinking: bool, out: &mut Vec<u32>) {
        for turn in turns {
            if let Turn::Assistant { thought, text } = turn
                && first
                && !thought.is_empty()
            {
                out.push(self.turn[0]);
                self.text("assistant\n", out);
                out.push(self.think[0]);
                self.text(&format!("\n{thought}\n"), out);
                out.push(self.think[1]);
                self.text(&format!("\n\n{text}"), out);
                out.push(self.turn[1]);
                self.text("\n", out);
                continue;
            }
            let (role, text) = match turn {
                Turn::System(text) => ("system", text),
                Turn::User(text) => ("user", text),
                Turn::Assistant { text, .. } => ("assistant", text),
            };
            out.push(self.turn[0]);
            self.text(&format!("{role}\n{text}"), out);
            out.push(self.turn[1]);
            self.text("\n", out);
        }
    }

    fn open(&self, thinking: bool, out: &mut Vec<u32>) {
        out.push(self.turn[0]);
        self.text("assistant\n", out);
        out.push(self.think[0]);
        if thinking {
            self.text("\n", out);
        } else {
            self.text("\n\n", out);
            self.close(false, out);
        }
    }

    fn close(&self, cut: bool, out: &mut Vec<u32>) {
        if cut {
            self.text(CLOSING, out);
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

    /// 모델 카드가 권하는 값.
    fn sampling(&self, thinking: bool) -> Sampling {
        let (temperature, top_p) = if thinking { (0.6, 0.95) } else { (0.7, 0.8) };
        Sampling { temperature, top_k: 20, top_p, ..Sampling::GREEDY }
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
