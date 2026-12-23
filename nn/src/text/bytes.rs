//! Qwen, Whisper, LFM, Raon이 쓰는 byte 단위 BPE tokenizer.

use super::{
    tokenizer::Vocabulary,
    unicode::{major_class, nfc},
};
use crate::{Result, gguf::Gguf};

/// 합치기 전에 글을 나누는 규칙.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Qwen,
    /// Whisper.
    Gpt2,
    /// LFM3. `Qwen`과 같고 숫자를 세 개까지 묶는다.
    Lfm,
    /// Raon. 공백 하나로 이어진 낱말들을 나누지 않는다.
    Raon,
}

pub struct ByteTokenizer {
    rule: Rule,
    vocabulary: Vocabulary,
    /// 바이트 하나를 나타내는 토큰.
    bytes: Vec<u32>,
    /// 토큰마다의 바이트. 제어 토큰은 비어 있다.
    texts: Vec<Box<[u8]>>,
}

impl ByteTokenizer {
    pub fn load(gguf: &Gguf) -> Result<Self> {
        let rule = match gguf.text("tokenizer.ggml.pre")? {
            "qwen2" => Rule::Qwen,
            "gpt2" => Rule::Gpt2,
            "lfm2" => Rule::Lfm,
            "raon" => Rule::Raon,
            _ => return Err("unsupported tokenizer".into()),
        };
        let vocabulary = Vocabulary::load(gguf)?;
        let kinds = gguf.integers("tokenizer.ggml.token_type")?;
        if kinds.len() != vocabulary.pieces.len() {
            return Err("the tokenizer has a different number of tokens and token types".into());
        }
        let letters = letters();
        let bytes = letters.iter().map(|letter| vocabulary.id(letter.encode_utf8(&mut [0; 4])));
        let bytes = bytes.collect::<Option<Vec<_>>>().ok_or("the vocabulary does not have every byte")?;
        let byte = |c: char| letters.iter().position(|&letter| letter == c).map(|byte| byte as u8);
        let texts =
            vocabulary.pieces.iter().zip(&kinds).map(|(piece, &kind)| {
                if kind == 1 { piece.chars().filter_map(byte).collect() } else { Box::default() }
            });
        Ok(Self { rule, texts: texts.collect(), vocabulary, bytes })
    }

    /// 이름이 `piece`인 제어 토큰.
    pub fn control(&self, piece: &str) -> Result<u32> {
        self.vocabulary.id(piece).ok_or_else(|| format!("the vocabulary has no {piece}").into())
    }

    /// 글에 제어 토큰의 이름이 있어도 보통 글자로 읽는다.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        // Whisper와 LFM은 글을 정규화하지 않고 배웠다.
        let text = if matches!(self.rule, Rule::Qwen | Rule::Raon) { nfc(text) } else { text.into() };
        for part in split(&text, self.rule) {
            let symbols: Vec<u32> = part.bytes().map(|byte| self.bytes[usize::from(byte)]).collect();
            // LFM은 어휘에 있는 낱말이면 합치는 순서를 따르지 않고 그대로 쓴다.
            if self.rule == Rule::Lfm {
                let word: String = symbols.iter().map(|&id| &*self.vocabulary.pieces[id as usize]).collect();
                if let Some(id) = self.vocabulary.id(&word) {
                    ids.push(id);
                    continue;
                }
            }
            self.vocabulary.merge(symbols, &mut ids);
        }
        ids
    }

    /// 토큰의 수가 모델의 어휘와 같은지 확인한다. 다르면 모델이 고른 토큰을 글로 바꾸지 못한다.
    pub fn check(&self, vocab: usize) -> Result<()> {
        let count = self.texts.len();
        if count == vocab { Ok(()) } else { Err(format!("{count} tokens for a vocabulary of {vocab}").into()) }
    }

    /// 토큰의 수.
    pub fn len(&self) -> usize {
        self.texts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    /// 토큰의 UTF-8 바이트. 글자의 일부일 수 있다. 제어 토큰은 비어 있다.
    pub fn bytes(&self, id: u32) -> &[u8] {
        self.texts.get(id as usize).map_or(&[], |text| text)
    }

    /// 제어 토큰을 뺀 글.
    pub fn decode(&self, ids: &[u32]) -> String {
        let bytes: Vec<u8> = ids.iter().filter_map(|&id| self.texts.get(id as usize)).flatten().copied().collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// 토큰마다 글자나 숫자가 하나도 없는지 여부. 글자의 일부인 토큰은 글자로 본다.
    pub fn marks(&self) -> Vec<bool> {
        let is_word = |c| matches!(major_class(c), b'L' | b'N');
        let mark = |text: &[u8]| std::str::from_utf8(text).is_ok_and(|text| !text.contains(is_word));
        self.texts.iter().map(|text| mark(text)).collect()
    }
}

/// 바이트마다 그 바이트를 나타내는 글자. 보이지 않는 바이트는 U+0100부터 차례로 쓴다.
fn letters() -> Vec<char> {
    let mut hidden = (0x100..).filter_map(char::from_u32);
    let visible = |byte: u8| matches!(byte, b'!'..=b'~' | 0xa1..=0xac | 0xae..=0xff);
    (0..=255).filter_map(|byte| if visible(byte) { Some(char::from(byte)) } else { hidden.next() }).collect()
}

/// 글을 합치지 않을 경계에서 나눈다. 규칙마다 다음 정규식이 차례로 찾는 부분과 같다.
///
/// - `Qwen`: `(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+`
/// - `Lfm`: `Qwen`에서 `\p{N}`을 `\p{N}{1,3}`으로 바꾼 것
/// - `Gpt2`: `'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+`
/// - `Raon`: ` ?H+| ?W+(?: W+)*|\p{N}{1,3}(?=(?:\p{N}{3})*(?!\p{N}))| ?[^\s\p{L}\p{N}]+[\r\n/]*|\s*[\r\n]+|\s+(?!\S)|\s+`.
///   `H`는 한자와 가나이고, `W`는 그 밖의 글자 하나와 뒤에 붙은 `\p{M}*`이다.
fn split(text: &str, rule: Rule) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (part, after) = rest.split_at(first(rest, rule));
        parts.push(part);
        rest = after;
    }
    parts
}

/// `text`의 맨 앞에서 나눌 부분의 길이. `text`는 비어 있지 않다.
fn first(text: &str, rule: Rule) -> usize {
    let is_letter = |c: char| major_class(c) == b'L';
    let is_number = |c: char| major_class(c) == b'N';
    let is_break = |c: char| matches!(c, '\r' | '\n');
    let is_mark = |c: char| !c.is_whitespace() && !is_letter(c) && !is_number(c);
    let run = |text: &str, matches: &dyn Fn(char) -> bool| text.find(|c| !matches(c)).unwrap_or(text.len());

    if rule == Rule::Raon {
        return first_raon(text);
    }
    if let Some(rest) = text.strip_prefix('\'') {
        for ending in ["s", "t", "re", "ve", "m", "ll", "d"] {
            if rest
                .get(..ending.len())
                .is_some_and(|start| start == ending || rule != Rule::Gpt2 && start.eq_ignore_ascii_case(ending))
            {
                return 1 + ending.len();
            }
        }
    }
    if rule == Rule::Gpt2 {
        let space = usize::from(text.starts_with(' '));
        let kinds: [&dyn Fn(char) -> bool; 3] = [&is_letter, &is_number, &is_mark];
        if let Some(len) = kinds.iter().map(|kind| run(&text[space..], kind)).find(|&len| len > 0) {
            return space + len;
        }
        return blank(text);
    }
    let mut chars = text.chars();
    let c = chars.next().unwrap_or_default();
    if is_letter(c) {
        return run(text, &is_letter);
    }
    if is_number(c) {
        let most = if rule == Rule::Lfm { 3 } else { 1 };
        return text.chars().take(most).take_while(|&c| is_number(c)).map(char::len_utf8).sum();
    }
    let letters = run(chars.as_str(), &is_letter);
    if !is_break(c) && letters > 0 {
        return c.len_utf8() + letters;
    }
    let space = usize::from(c == ' ');
    let marks = run(&text[space..], &is_mark);
    if marks > 0 {
        let end = space + marks;
        return end + run(&text[end..], &is_break);
    }
    let blank = &text[..run(text, &char::is_whitespace)];
    if let Some(at) = blank.rfind(is_break) {
        return at + 1;
    }
    self::blank(text)
}

/// `Rule::Raon`에서 [`first`]가 하는 일.
fn first_raon(text: &str) -> usize {
    let is_han = |c: char| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{4e00}'..='\u{9fa5}');
    let is_letter = |c: char| major_class(c) == b'L' && !is_han(c);
    let is_number = |c: char| major_class(c) == b'N';
    let run = |text: &str, matches: &dyn Fn(char) -> bool| text.find(|c| !matches(c)).unwrap_or(text.len());
    // 결합 문자는 글자 뒤에 있을 때만 낱말에 든다.
    let word = |text: &str| match text.chars().next() {
        Some(c) if is_letter(c) => run(text, &|c| is_letter(c) || major_class(c) == b'M'),
        _ => 0,
    };

    let space = usize::from(text.starts_with(' '));
    let han = run(&text[space..], &is_han);
    if han > 0 {
        return space + han;
    }
    let mut end = space + word(&text[space..]);
    if end > space {
        while let Some(rest) = text[end..].strip_prefix(' ') {
            match word(rest) {
                0 => break,
                len => end += 1 + len,
            }
        }
        return end;
    }
    let digits = text.chars().take_while(|&c| is_number(c)).count();
    if digits > 0 {
        // 뒤에서부터 세 자리씩 나뉘도록 맨 앞에서 남는 자리를 먼저 뗀다.
        return text.chars().take((digits - 1) % 3 + 1).map(char::len_utf8).sum();
    }
    let marks = run(&text[space..], &|c| !c.is_whitespace() && !matches!(major_class(c), b'L' | b'N'));
    if marks > 0 {
        let end = space + marks;
        return end + run(&text[end..], &|c| matches!(c, '\r' | '\n' | '/'));
    }
    match text[..run(text, &char::is_whitespace)].rfind(['\r', '\n']) {
        Some(at) => at + 1,
        None => blank(text),
    }
}

/// 앞에 있는 공백의 길이. 뒤에 글이 이어지면 마지막 공백은 그 글과 함께 읽으므로 뺀다.
fn blank(text: &str) -> usize {
    let blank = &text[..text.find(|c: char| !c.is_whitespace()).unwrap_or(text.len())];
    match blank.char_indices().next_back() {
        Some((last, _)) if last > 0 && blank.len() < text.len() => last,
        _ => blank.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_the_regular_expression() {
        let cases: [(&str, &[&str]); 6] = [
            ("I'll go, OK?", &["I", "'ll", " go", ",", " OK", "?"]),
            ("a  b", &["a", " ", " b"]),
            ("값은 3.14\n\n 다음", &["값은", " ", "3", ".", "1", "4", "\n\n", " 다음"]),
            ("x \n  y  ", &["x", " \n", " ", " y", "  "]),
            ("(말) ...\n", &["(말", ")", " ...\n"]),
            ("'Tis '", &["'T", "is", " '"]),
        ];
        for (text, parts) in cases {
            assert_eq!(split(text, Rule::Qwen), parts);
        }
        assert_eq!(split("2026년 1234567", Rule::Lfm), ["202", "6", "년", " ", "123", "456", "7"]);
        let cases: [(&str, &[&str]); 6] = [
            ("다음 주에 만나자. OK?", &["다음 주에 만나자", ".", " OK", "?"]),
            ("a  b c 3", &["a", " ", " b c", " ", "3"]),
            ("1234567원 12개", &["1", "234", "567", "원", " ", "12", "개"]),
            (" 東京タワー에서 日 a", &[" 東京タワー", "에서", " 日", " a"]),
            ("e\u{301}a \u{301}b", &["e\u{301}a", " \u{301}", "b"]),
            ("(말) .../\n/x \n  y ", &["(", "말", ")", " .../\n/", "x", " \n", " ", " y", " "]),
        ];
        for (text, parts) in cases {
            assert_eq!(split(text, Rule::Raon), parts);
        }
        let cases: [(&str, &[&str]); 4] = [
            ("I'll GO'LL, 3.14", &["I", "'ll", " GO", "'", "LL", ",", " 3", ".", "14"]),
            (" 김하늘, 2026년", &[" 김하늘", ",", " 2026", "년"]),
            ("a  b\n\nc ", &["a", " ", " b", "\n", "\n", "c", " "]),
            ("(말) ...", &["(", "말", ")", " ..."]),
        ];
        for (text, parts) in cases {
            assert_eq!(split(text, Rule::Gpt2), parts);
        }
    }

    #[test]
    fn every_byte_has_its_own_letter() {
        let letters = letters();
        assert_eq!(letters.len(), 256);
        assert_eq!((letters[usize::from(b' ')], letters[usize::from(b'\n')], letters[0xe9]), ('Ġ', 'Ċ', 'é'));
    }
}
