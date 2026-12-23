//! Gemma가 쓰는 BPE tokenizer. 글을 나누지 않고 통째로 합친다.

use super::{
    Tokenizer,
    tokenizer::{Vocabulary, byte_piece},
};
use crate::{Result, gguf::Gguf};

pub struct PieceTokenizer {
    vocabulary: Vocabulary,
    /// 어휘에 없는 글자를 UTF-8 바이트로 나타내는 토큰.
    bytes: Vec<Option<u32>>,
    unknown: u32,
    /// 토큰마다의 바이트. 제어 토큰은 비어 있다.
    texts: Vec<Box<[u8]>>,
}

impl PieceTokenizer {
    pub fn load(gguf: &Gguf) -> Result<Self> {
        if gguf.text("tokenizer.ggml.model")? != "gemma4" || gguf.flag("tokenizer.ggml.add_space_prefix")? {
            return Err("unsupported tokenizer".into());
        }
        let vocabulary = Vocabulary::load(gguf)?;
        let kinds = gguf.integers("tokenizer.ggml.token_type")?;
        if kinds.len() != vocabulary.pieces.len() {
            return Err("the tokenizer has a different number of tokens and token types".into());
        }
        let text = |(piece, kind): (&str, &i32)| match kind {
            1 => piece.replace(Tokenizer::WORD_START, " ").into_bytes().into(),
            6 => byte_piece(piece).into_iter().collect(),
            _ => Box::default(),
        };
        Ok(Self {
            texts: vocabulary.pieces.iter().map(|piece| &**piece).zip(&kinds).map(text).collect(),
            bytes: vocabulary.bytes(),
            unknown: gguf.id("tokenizer.ggml.unknown_token_id")?,
            vocabulary,
        })
    }

    /// 이름이 `piece`인 제어 토큰.
    pub fn control(&self, piece: &str) -> Result<u32> {
        self.vocabulary.id(piece).ok_or_else(|| format!("the vocabulary has no {piece}").into())
    }

    /// 글에 제어 토큰의 이름이 있어도 보통 글자로 읽는다.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        self.vocabulary.merge(self.vocabulary.symbols(text.chars(), &self.bytes, self.unknown), &mut ids);
        ids
    }

    /// 토큰의 UTF-8 바이트. 글자의 일부일 수 있다. 제어 토큰은 비어 있다.
    pub fn bytes(&self, id: u32) -> &[u8] {
        self.texts.get(id as usize).map_or(&[], |text| text)
    }

    /// 토큰의 수.
    pub fn len(&self) -> usize {
        self.texts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }
}
