//! SentencePiece 방식의 BPE tokenizer. Hugging Face tokenizers가 같은 파일로 내는 결과와 같다.

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

use super::unicode::{graphemes, strip};
use crate::{Result, gguf::Gguf};

struct Merge {
    rank: u32,
    id: u32,
}

/// 어휘와 합치는 규칙.
pub(super) struct Vocabulary {
    pub pieces: Vec<Box<str>>,
    ids: HashMap<Box<str>, u32>,
    merges: HashMap<(u32, u32), Merge>,
}

impl Vocabulary {
    pub fn load(gguf: &Gguf) -> Result<Self> {
        let pieces: Vec<Box<str>> = gguf.texts("tokenizer.ggml.tokens")?.into_iter().map(Box::from).collect();
        let ids: HashMap<_, _> = pieces.iter().cloned().zip(0..).collect();
        let find = |piece: &str| ids.get(piece).copied().ok_or("a merge is not in the vocabulary");
        let mut merges = HashMap::new();
        for (line, rank) in gguf.texts("tokenizer.ggml.merges")?.into_iter().zip(0..) {
            let (left, right) = line.split_once(' ').ok_or("a merge has no space")?;
            merges.insert((find(left)?, find(right)?), Merge { rank, id: find(&format!("{left}{right}"))? });
        }
        Ok(Self { pieces, ids, merges })
    }

    pub fn id(&self, piece: &str) -> Option<u32> {
        self.ids.get(piece).copied()
    }

    /// 바이트마다 그 바이트를 나타내는 토큰.
    pub fn bytes(&self) -> Vec<Option<u32>> {
        (0..=255u8).map(|byte| self.id(&format!("<0x{byte:02X}>"))).collect()
    }

    /// 글자마다의 토큰. 공백은 [`Tokenizer::WORD_START`]로 읽고, 어휘에 없는 글자는 UTF-8 바이트로 나눈다.
    pub fn symbols(&self, chars: impl Iterator<Item = char>, bytes: &[Option<u32>], unknown: u32) -> Vec<u32> {
        let mut symbols = Vec::new();
        let mut was_unknown = false;
        let mut buffer = [0; 4];
        for c in chars {
            let c = if c == ' ' { Tokenizer::WORD_START } else { c };
            let piece = &*c.encode_utf8(&mut buffer);
            let is_known = if let Some(id) = self.id(piece) {
                symbols.push(id);
                true
            } else if let Some(bytes) = piece.bytes().map(|byte| bytes[usize::from(byte)]).collect::<Option<Vec<_>>>() {
                symbols.extend(bytes);
                true
            } else {
                false
            };
            if !is_known && !was_unknown {
                symbols.push(unknown);
            }
            was_unknown = !is_known;
        }
        symbols
    }

    /// 순위가 앞선 쌍부터 합친다. 순위가 같으면 앞에 있는 쌍이 먼저다.
    pub fn merge(&self, mut symbols: Vec<u32>, ids: &mut Vec<u32>) {
        const GONE: u32 = u32::MAX;
        let count = symbols.len();
        let mut next: Vec<usize> = (1..=count).collect();
        let mut previous: Vec<Option<usize>> = (0..count).map(|index: usize| index.checked_sub(1)).collect();
        let pair = |symbols: &[u32], left: usize, right: usize| {
            let merge = self.merges.get(&(symbols[left], *symbols.get(right)?))?;
            Some(Reverse((merge.rank, left, merge.id)))
        };
        let mut queue: BinaryHeap<_> = (0..count).filter_map(|index| pair(&symbols, index, index + 1)).collect();
        while let Some(Reverse((_, at, id))) = queue.pop() {
            let right = next[at];
            if symbols[at] == GONE || pair(&symbols, at, right).is_none_or(|Reverse((_, _, now))| now != id) {
                continue;
            }
            symbols[at] = id;
            symbols[right] = GONE;
            next[at] = next[right];
            if let Some(previous) = previous.get_mut(next[at]) {
                *previous = Some(at);
            }
            queue.extend(previous[at].and_then(|before| pair(&symbols, before, at)));
            queue.extend(pair(&symbols, at, next[at]));
        }
        ids.extend(symbols.into_iter().filter(|&id| id != GONE));
    }
}

pub struct Tokenizer {
    vocabulary: Vocabulary,
    /// 제어 토큰과 `<unk>`. 글로 바꿀 때 지운다.
    special: Vec<bool>,
    /// 어휘에 없는 글자를 UTF-8 바이트로 나타내는 토큰.
    bytes: Vec<Option<u32>>,
    unknown: u32,
    charsmap: Charsmap,
}

impl Tokenizer {
    /// 낱말의 시작을 나타내는 글자.
    pub const WORD_START: char = '\u{2581}';

    pub fn load(gguf: &Gguf) -> Result<Self> {
        let vocabulary = Vocabulary::load(gguf)?;
        let kinds = gguf.integers("tokenizer.ggml.token_type")?;
        if kinds.len() != vocabulary.pieces.len() {
            return Err("the tokenizer has a different number of tokens and token types".into());
        }
        Ok(Self {
            special: kinds.iter().map(|kind| matches!(kind, 2 | 3)).collect(),
            bytes: vocabulary.bytes(),
            unknown: gguf.id("tokenizer.ggml.unknown_token_id")?,
            charsmap: Charsmap::new(gguf.bytes("tokenizer.ggml.precompiled_charsmap")?)?,
            vocabulary,
        })
    }

    pub fn len(&self) -> usize {
        self.vocabulary.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.vocabulary.pieces.is_empty()
    }

    pub fn piece(&self, id: u32) -> &str {
        self.vocabulary.pieces.get(id as usize).map_or("", |piece| piece)
    }

    pub fn id(&self, piece: &str) -> Option<u32> {
        self.vocabulary.id(piece)
    }

    pub fn is_special(&self, id: u32) -> bool {
        self.special.get(id as usize).copied().unwrap_or(false)
    }

    /// 제어 토큰을 뺀 글. 앞뒤 공백은 없다.
    pub fn decode(&self, ids: &[u32]) -> String {
        strip(&self.join(ids.iter().copied().filter(|&id| !self.is_special(id)))).to_owned()
    }

    /// 토큰을 글로 잇는다. 맨 앞의 공백 하나는 뺀다.
    pub fn join(&self, ids: impl Iterator<Item = u32>) -> String {
        let mut out = String::new();
        let mut pending = Vec::new();
        let flush = |pending: &mut Vec<u8>, out: &mut String| {
            match std::str::from_utf8(pending) {
                Ok(text) => out.push_str(text),
                Err(_) => out.extend(pending.iter().map(|_| char::REPLACEMENT_CHARACTER)),
            }
            pending.clear();
        };
        for id in ids {
            let piece = self.piece(id);
            if let Some(byte) = byte_piece(piece) {
                pending.push(byte);
                continue;
            }
            flush(&mut pending, &mut out);
            out.extend(piece.chars().map(|c| if c == Self::WORD_START { ' ' } else { c }));
        }
        flush(&mut pending, &mut out);
        if out.starts_with(' ') {
            out.remove(0);
        }
        out
    }

    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        let mut start = 0;
        let mut at = 0;
        while at < text.len() {
            // 제어 토큰은 모두 `<`로 시작한다. 그중 가장 긴 것을 고른다.
            let found = text[at..].starts_with('<').then(|| self.special_at(&text[at..])).flatten();
            if let Some(id) = found {
                self.encode_part(&text[start..at], &mut ids);
                ids.push(id);
                at += self.piece(id).len();
                start = at;
            } else {
                at += text[at..].chars().next().map_or(1, char::len_utf8);
            }
        }
        self.encode_part(&text[start..], &mut ids);
        ids
    }

    fn special_at(&self, text: &str) -> Option<u32> {
        let ends = text.char_indices().filter(|&(_, c)| c == '>').map(|(at, _)| at + 1);
        ends.filter_map(|end| self.id(&text[..end])).rfind(|&id| self.is_special(id))
    }

    fn encode_part(&self, text: &str, ids: &mut Vec<u32>) {
        let normalized = self.charsmap.normalize(text);
        if normalized.is_empty() {
            return;
        }
        let chars = std::iter::once(' ').chain(normalized.chars());
        self.vocabulary.merge(self.vocabulary.symbols(chars, &self.bytes, self.unknown), ids);
    }
}

/// `<0x41>` 모양의 토큰이 나타내는 바이트.
pub(super) fn byte_piece(piece: &str) -> Option<u8> {
    let digits = piece.strip_prefix("<0x")?.strip_suffix('>')?;
    (digits.len() == 2).then(|| u8::from_str_radix(digits, 16).ok()).flatten()
}

/// SentencePiece가 미리 만들어 둔 글자 변환표(darts-clone double array).
struct Charsmap {
    units: Vec<u32>,
    texts: String,
}

impl Charsmap {
    fn new(bytes: &[u8]) -> Result<Self> {
        let (size, rest) = bytes.split_first_chunk().ok_or("the charsmap is too short")?;
        let (units, texts) = rest.split_at_checked(u32::from_le_bytes(*size) as usize).ok_or("the charsmap is cut")?;
        let units: Vec<_> = units.as_chunks().0.iter().copied().map(u32::from_le_bytes).collect();
        if units.is_empty() {
            return Err("the charsmap is empty".into());
        }
        Ok(Self { units, texts: std::str::from_utf8(texts)?.to_owned() })
    }

    /// `text`의 앞부분과 맞는 가장 짧은 항목이 가리키는 글.
    fn find(&self, text: &str) -> Option<&str> {
        let offset = |unit: u32| ((unit >> 10) << ((unit & (1 << 9)) >> 6)) as usize;
        let mut node = offset(self.units[0]);
        for byte in text.bytes().take_while(|&byte| byte != 0) {
            node ^= usize::from(byte);
            let unit = *self.units.get(node)?;
            if unit & (1 << 31 | 0xff) != u32::from(byte) {
                return None;
            }
            node ^= offset(unit);
            if unit >> 8 & 1 == 1 {
                let start = (self.units.get(node)? & !(1 << 31)) as usize;
                return self.texts.get(start..)?.split('\0').next();
            }
        }
        None
    }

    fn normalize(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut buffer = [0; 4];
        for cluster in graphemes(text) {
            // 짧은 cluster는 맞는 항목이 앞부분뿐이어도 전체를 바꾼다. 원래 tokenizer가 이렇게 동작한다.
            if cluster.len() < 6
                && let Some(text) = self.find(cluster)
            {
                out.push_str(text);
                continue;
            }
            for c in cluster.chars() {
                let c = &*c.encode_utf8(&mut buffer);
                out.push_str(self.find(c).unwrap_or(c));
            }
        }
        out
    }
}
