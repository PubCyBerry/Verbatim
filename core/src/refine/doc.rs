//! 다듬는 동안의 글. 띄어 쓴 토큰의 목록이고, 토큰마다 원래 글에서의 위치를 갖고 있다.

use std::{borrow::Cow, ops::Range};

use crate::speaker::locate;

use super::{
    Piece, Refined,
    edit::{Edit, Kind, follow},
    words,
};

/// 토큰 앞에서 줄을 나누는 방법.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Break {
    #[default]
    None,
    Line,
    /// 빈 줄을 하나 둔다.
    Blank,
}

pub struct Token<'a> {
    piece: usize,
    start: usize,
    end: usize,
    /// 글자 앞의 부호.
    pub head: Cow<'a, str>,
    pub core: Cow<'a, str>,
    /// 글자 뒤의 부호.
    pub tail: Cow<'a, str>,
    /// 비교에 쓰는 글자. 소문자이고 작은따옴표의 모양이 하나다.
    pub key: String,
    pub lead: Break,
    /// 뒤에서 말이 끊겼는지 여부. 부호가 있거나 간투어를 뺀 자리다.
    pub paused: bool,
    /// 다음 말까지 소리가 없던 시간(ms). [`Doc::hear`]로 채우고, 모르면 0이다.
    pub silence_ms: i64,
    /// 따옴표 안에 있는지 여부. 남의 말이나 낱말 자체를 가리키므로 빼지 않는다.
    pub quoted: bool,
    /// 뒤의 마침표가 줄임말의 것인지 여부.
    shortened: bool,
    changed: Option<Kind>,
}

impl<'a> Token<'a> {
    fn new(piece: usize, start: usize, text: &'a str) -> Self {
        let core = text.trim_matches(|c: char| !words::is_hangul(c) && !c.is_alphanumeric());
        let at = if core.is_empty() { 0 } else { core.as_ptr() as usize - text.as_ptr() as usize };
        // 부호만 있는 토큰은 앞 토큰의 끝에 붙은 부호처럼 본다.
        let (head, tail) = (&text[..at], &text[at + core.len()..]);
        let key = key(core);
        // 부호가 붙은 토큰만 줄임말일 수 있다.
        let shortened = !tail.is_empty() && words::is_short(&key);
        Self {
            piece,
            start,
            end: start + text.len(),
            head: head.into(),
            core: core.into(),
            tail: tail.into(),
            key,
            lead: Break::None,
            silence_ms: 0,
            quoted: false,
            shortened,
            paused: tail.contains(is_pause) && !(tail == "." && shortened),
            changed: None,
        }
    }

    /// 부호를 뺀 글자의 원래 글에서의 자리. 고치지 않은 토큰에만 쓴다.
    pub fn span(&self) -> Range<usize> {
        self.start + self.head.len()..self.end - self.tail.len()
    }

    /// 이 말이 있는 구간의 번호.
    pub fn piece(&self) -> usize {
        self.piece
    }

    /// 구간의 첫 낱말인지 여부.
    pub fn opens_piece(&self) -> bool {
        self.start == 0
    }

    fn text(&self) -> String {
        [&*self.head, &*self.core, &*self.tail].concat()
    }

    pub fn is(&self, key: &str) -> bool {
        self.key == key
    }

    pub fn among(&self, keys: &[&str]) -> bool {
        keys.contains(&self.key.as_str())
    }

    /// 여기에서 문장이 끝나는지 여부. 말줄임표는 끝으로 보지 않는다.
    pub fn ends(&self) -> bool {
        self.tail.contains(['.', '?', '!', '。', '？', '！']) && !self.tail.contains("..") && !self.shortened
    }

    pub fn asks(&self) -> bool {
        self.tail.contains(['?', '？'])
    }

    pub fn has_comma(&self) -> bool {
        self.tail.contains(',')
    }

    pub fn set_core(&mut self, core: impl Into<Cow<'a, str>>, kind: Kind) {
        self.core = core.into();
        self.key = key(&self.core);
        self.changed.get_or_insert(kind);
    }

    /// 다른 규칙이 먼저 고친 토큰이라도 `kind`로 고친 것으로 본다.
    pub fn mark(&mut self, kind: Kind) {
        self.changed = Some(kind);
    }

    pub fn set_tail(&mut self, tail: impl Into<Cow<'a, str>>, kind: Kind) {
        let tail = tail.into();
        if tail != self.tail {
            self.tail = tail;
            self.changed.get_or_insert(kind);
        }
    }

    pub fn set_head(&mut self, head: String, kind: Kind) {
        self.head = head.into();
        self.changed.get_or_insert(kind);
    }

    /// 첫 글자를 대문자로 적는다. 대문자가 섞인 이름(iPhone)과 모음이 없는 줄임말(npm)은 그대로 둔다.
    pub fn capitalize(&mut self, kind: Kind) {
        let word = self.core.chars().all(|c| c.is_ascii_lowercase() || c == '\'' || c == '’');
        if word && self.core.contains(['a', 'e', 'i', 'o', 'u', 'y']) {
            let mut core = self.core.to_string();
            core[..1].make_ascii_uppercase();
            self.core = core.into();
            self.changed.get_or_insert(kind);
        }
    }
}

fn key(core: &str) -> String {
    // 한글뿐인 말은 그대로 쓴다. 소문자로 바꾸는 표를 글자마다 찾으면 오래 걸린다.
    if core.chars().all(words::is_hangul) {
        return core.to_owned();
    }
    core.chars().map(|c| if c == '’' { '\'' } else { c }).flat_map(char::to_lowercase).collect()
}

fn is_pause(c: char) -> bool {
    matches!(c, ',' | '.' | '?' | '!' | '…' | '-' | '~' | ';' | ':' | '。' | '、' | '？' | '！')
}

/// 글에서 뺀 토큰.
struct Gone {
    piece: usize,
    start: usize,
    end: usize,
    kind: Kind,
}

/// [`Doc::sweep`]에서 앞뒤로 볼 수 있는 토큰의 수와 한 번에 더 펼치는 토큰의 수.
const AROUND: usize = 96;
const BLOCK: usize = 64;

pub struct Doc<'a> {
    /// 남아 있는 토큰.
    pub tokens: Vec<Token<'a>>,
    gone: Vec<Gone>,
}

impl<'a> Doc<'a> {
    pub fn new(pieces: &[Piece<'a>]) -> Self {
        let mut tokens: Vec<Token> = Vec::new();
        for (piece, &Piece { text, .. }) in pieces.iter().enumerate() {
            let start = |part: &str| part.as_ptr() as usize - text.as_ptr() as usize;
            tokens.extend(text.split_whitespace().map(|part| Token::new(piece, start(part), part)));
        }
        let mut open = false;
        for token in &mut tokens {
            let marks = |text: &str| !text.is_empty() && text.matches(['"', '“', '”', '「', '」']).count() % 2 == 1;
            let (opens, closes) = (marks(&token.head), marks(&token.tail));
            token.quoted = open || opens;
            open ^= opens ^ closes;
        }
        // "3 p.m. on Monday"의 마침표는 문장의 끝이 아니다.
        for i in 1..tokens.len() {
            let goes_on = tokens[i].core.starts_with(|c: char| c.is_ascii_lowercase());
            let clock = &mut tokens[i - 1];
            clock.shortened |= goes_on && clock.tail == "." && matches!(clock.key.as_str(), "a.m" | "p.m");
        }
        Self { tokens, gone: Vec::new() }
    }

    /// 낱말의 시각을 보고 말마다 뒤의 쉼을 적는다. 시각이 없거나 글과 맞지 않는 구간은 그대로 둔다.
    pub fn hear(&mut self, pieces: &[Piece]) {
        let mut tokens = &mut self.tokens[..];
        for (piece, source) in pieces.iter().enumerate() {
            let (here, rest) = tokens.split_at_mut(tokens.partition_point(|t| t.piece == piece));
            tokens = rest;
            let Some(starts) = locate(source.text, source.words) else { continue };
            for token in here {
                // 이 말 뒤에서 시작하는 첫 낱말.
                let next = starts.partition_point(|&start| start < token.end);
                if let (Some(last), Some(word)) = (next.checked_sub(1), source.words.get(next))
                    && starts[last] >= token.start
                {
                    token.silence_ms = word.start_ms - source.words[last].end_ms;
                }
            }
        }
    }

    /// 표가 있는 언어의 글인지 여부. 언어를 모르면 한글이나 영어에만 있는 낱말로 판단한다.
    pub fn speaks(text: &str, language: Option<&str>) -> bool {
        if let Some(code) = language {
            return matches!(code, "ko" | "en");
        }
        let core = |word: &str| key(word.trim_matches(|c: char| !c.is_alphanumeric()));
        let latin = |c: char| c.is_ascii() || matches!(c, '’' | '‘' | '“' | '”' | '…');
        words::has_hangul(text)
            || text.chars().all(latin) && text.split_whitespace().any(|word| words::is_english_only(&core(word)))
    }

    /// `at`이 문장의 처음인지 여부.
    pub fn starts_sentence(&self, at: usize) -> bool {
        at == 0 || self.tokens[at - 1].ends()
    }

    /// `at`이 있는 문장이 시작하는 곳.
    pub fn sentence_start(&self, at: usize) -> usize {
        (0..at).rev().find(|&i| self.tokens[i].ends()).map_or(0, |i| i + 1)
    }

    /// `at`이 있는 문장이 끝난 다음.
    pub fn sentence_end(&self, at: usize) -> usize {
        (at..self.tokens.len()).find(|&i| self.tokens[i].ends()).map_or(self.tokens.len(), |i| i + 1)
    }

    /// 앞에서부터 한 곳씩 보며 고친다. `step`은 지금 볼 자리를 받아 고치고, 다음에 볼 자리를 돌려준다.
    ///
    /// 토큰을 빼면 뒤의 토큰을 모두 당겨야 하므로, 글 전체를 펼쳐 두면 시간이 길이의 제곱으로 늘어난다. 그래서 지금 자리의 앞뒤만
    /// `tokens`에 둔다. `step`은 앞뒤로 [`AROUND`]개까지만 볼 수 있고, 문장이 그보다 길면 거기에서 끝난 것으로 보인다.
    pub fn sweep(&mut self, mut step: impl FnMut(&mut Self, usize) -> usize) {
        let mut ahead = std::mem::take(&mut self.tokens).into_iter();
        let mut behind = Vec::with_capacity(ahead.len());
        let mut at = 0;
        loop {
            if self.tokens.len() < at + AROUND {
                self.tokens.extend(ahead.by_ref().take(BLOCK));
            }
            if at >= self.tokens.len() {
                break;
            }
            if at >= AROUND + BLOCK {
                behind.extend(self.tokens.drain(..at - AROUND));
                at = AROUND;
            }
            at = step(self, at);
        }
        behind.append(&mut self.tokens);
        self.tokens = behind;
    }

    pub fn cut(&mut self, range: Range<usize>, kind: Kind) {
        let gone = self.tokens.drain(range);
        self.gone.extend(gone.map(|t| Gone { piece: t.piece, start: t.start, end: t.end, kind }));
    }

    /// 토큰들을 `core` 하나로 바꾼다. 뒤의 부호는 마지막 토큰의 것을 쓴다.
    pub fn merge(&mut self, range: Range<usize>, core: String, kind: Kind) {
        let (first, last) = (range.start, range.end - 1);
        let (tail, paused) = (self.tokens[last].tail.clone(), self.tokens[last].paused);
        let piece = self.tokens[first].piece;
        let within = (first..range.end).take_while(|&i| self.tokens[i].piece == piece).last().unwrap_or(first);
        let end = self.tokens[within].end;
        self.tokens.drain(first + 1..=within);
        self.cut(first + 1..range.end - (within - first), kind);
        let token = &mut self.tokens[first];
        (token.end, token.paused) = (end, paused);
        token.set_core(core, kind);
        token.set_tail(tail, kind);
    }

    /// `range`에 있는 토큰을 이은 글과, 토큰마다의 자리.
    pub fn written(&self, range: Range<usize>) -> (String, Vec<Range<usize>>) {
        let mut text = String::new();
        let places = self.tokens[range].iter().map(|token| {
            if !text.is_empty() {
                text.push(' ');
            }
            let start = text.len();
            text += &token.text();
            start..text.len()
        });
        let places = places.collect();
        (text, places)
    }

    /// 구간마다 다듬은 글과 고친 곳을 만든다.
    pub fn finish(mut self, pieces: &[Piece]) -> Vec<Refined> {
        self.gone.sort_unstable_by_key(|g| (g.piece, g.start));
        let (mut tokens, mut gone) = (&self.tokens[..], &self.gone[..]);
        let refined = pieces.iter().enumerate().map(|(piece, source)| {
            let here = tokens.partition_point(|t| t.piece == piece);
            let there = gone.partition_point(|g| g.piece == piece);
            let edits = edits(source.text, &tokens[..here], &gone[..there]);
            (tokens, gone) = (&tokens[here..], &gone[there..]);
            Refined { text: super::apply(source.text, &edits), words: follow(source.text, source.words, &edits), edits }
        });
        refined.collect()
    }
}

fn edits(source: &str, tokens: &[Token], mut gone: &[Gone]) -> Vec<Edit> {
    let mut edits: Vec<Edit> = Vec::new();
    let mut push = |start: usize, end: usize, kind: Kind, text: &str| {
        // 앞뒤의 같은 글자는 고친 것이 아니다.
        let old = &source[start..end];
        let same = |(a, b): &(char, char)| a == b;
        let front: usize = old.chars().zip(text.chars()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
        let (old, text) = (&old[front..], &text[front..]);
        let back: usize = old.chars().rev().zip(text.chars().rev()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
        let (start, end, text) = (start + front, end - back, &text[..text.len() - back]);
        if start == end && text.is_empty() {
            return;
        }
        match edits.last_mut().filter(|last| last.end == start && last.kind == kind) {
            Some(last) => {
                last.end = end;
                last.text += text;
            }
            None => edits.push(Edit { start, end, kind, text: text.to_owned() }),
        }
    };
    let mut before: Option<usize> = None;
    for token in tokens {
        let count = gone.partition_point(|g| g.start < token.start);
        let (cut, rest) = gone.split_at(count);
        gone = rest;
        let gap_end = cut.first().map_or(token.start, |g| g.start);
        let lead = match token.lead {
            Break::None => None,
            Break::Line => Some("\n"),
            Break::Blank => Some("\n\n"),
        };
        if let Some(lead) = lead {
            push(before.unwrap_or(0), gap_end, Kind::Layout, lead);
        }
        for (i, g) in cut.iter().enumerate() {
            push(g.start, cut.get(i + 1).map_or(token.start, |next| next.start), g.kind, "");
        }
        if let Some(kind) = token.changed {
            push(token.start, token.end, kind, &token.text());
        }
        before = Some(token.end);
        // 합친 토큰의 안쪽에서 앞서 뺀 말은 합친 것에 들어 있다.
        gone = &gone[gone.partition_point(|g| g.start < token.end)..];
    }
    // 끝에서 뺀 말은 그 앞의 띄어쓰기도 함께 뺀다.
    let mut start = before.unwrap_or(0);
    for (i, g) in gone.iter().enumerate() {
        let end = gone.get(i + 1).map_or(g.end, |next| next.start);
        push(start, end, g.kind, "");
        start = end;
    }
    edits
}
