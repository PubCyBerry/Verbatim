//! 언어 모델이 고친 글을 판에 보여 주는 카드.

use std::ops::Range;

use crate::{
    refine::words::fit_josa,
    rewrite::{Change, Part, diff},
};

/// 알림에 다 적는, 뺀 말의 폭. 한글은 2, 로마자와 숫자는 1이다. 더 길면 가운데를 줄인다.
const TOLD: usize = 64;

/// 보여 줄 글과 바뀐 곳.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub text: String,
    pub parts: Vec<Part>,
    /// 사용자가 확인해야 할 까닭. 글의 아래에 한 줄로 보인다.
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Same,
    /// 새로 넣은 말.
    New,
    /// 뺀 말.
    Gone,
}

/// 한 줄에 이어 그리는 글 조각. `x`는 줄의 처음에서 잰 자리다.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub text: String,
    pub ink: Ink,
    pub x: f32,
    pub width: f32,
}

pub type Line = Vec<Piece>;

const TELLS: &str = "뺐습니다";

/// 뺀 말의 뒤에 붙는 조사.
fn josa(dropped: &str) -> String {
    fit_josa(dropped.trim_end_matches(['?', '!']), "을").unwrap_or("을(를)".to_owned())
}

/// 저절로 다듬으며 뺀 말을 좁은 곳에 알리는 글.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    words: Vec<String>,
    josa: String,
    /// 남은 글에 없는 낱말의 처음부터 끝까지. 줄일 때 남긴다.
    key: Range<usize>,
}

impl Told {
    /// `dropped`는 뺀 말이고 `now`는 남은 글이다.
    pub fn new(dropped: &str, now: &str) -> Self {
        let bare = |word: &str| word.trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
        let kept: Vec<String> = now.split_whitespace().map(bare).collect();
        let words: Vec<String> = dropped.split_whitespace().map(str::to_owned).collect();
        let differs = |word: &String| !kept.contains(&bare(word));
        let start = words.iter().position(differs).unwrap_or(0);
        let end = words.iter().rposition(differs).map_or(words.len().min(1), |last| last + 1);
        Self { words, josa: josa(dropped), key: start..end }
    }

    /// 줄이지 않은 글. 화면 낭독기가 읽는다.
    pub fn text(&self) -> String {
        format!("{} {TELLS}", self.part(0..self.words.len()))
    }

    fn part(&self, range: Range<usize>) -> String {
        let before = if range.start > 0 { "… " } else { "" };
        let after = if range.end < self.words.len() { " …" } else { "" };
        format!("\"{before}{}{after}\"{}", self.words[range].join(" "), self.josa)
    }

    /// 남은 글과 다른 낱말을 자르지 않고 첫 줄에 적을 수 있는지 여부.
    pub fn keeps(&self, fits: &mut dyn FnMut(&str) -> bool) -> bool {
        self.words.get(self.key.start).is_none_or(|word| self.lines(fits).0.contains(word.as_str()))
    }

    /// 두 줄로 나눈 글. 첫 줄이 `fits`에 맞을 때까지 앞에서부터, 다음에는 뒤에서부터 줄이고, 남은 글과 다른 낱말은 마지막에 줄인다.
    pub fn lines(&self, fits: &mut dyn FnMut(&str) -> bool) -> (String, &'static str) {
        let (key, count) = (self.key.clone(), self.words.len());
        let fronts = (0..=key.start).map(|start| start..count);
        let backs = (key.start + 1..count).rev().map(|end| key.start..end);
        if let Some(part) = fronts.chain(backs).map(|range| self.part(range)).find(|part| fits(part)) {
            return (part, TELLS);
        }
        // 낱말 하나와 줄임표 둘이 들어가지 않으면 줄임표 하나만 두고, 그래도 길면 그 낱말의 앞부분만 남긴다.
        let word: Vec<char> = self.words.get(key.start).map(|word| word.chars().collect()).unwrap_or_default();
        let cut = |kept: usize| format!("\"{}…\"{}", word[..kept].iter().collect::<String>(), self.josa);
        let kept = (1..=word.len()).rev().find(|&kept| fits(&cut(kept))).unwrap_or(word.len().min(1));
        (cut(kept), TELLS)
    }
}

impl Card {
    pub fn new(change: &Change) -> Self {
        Self { text: change.text.clone(), parts: change.parts.clone(), note: None }
    }

    /// 저절로 `was`를 `now`로 다듬으며 `dropped`를 뺐다고 알리는 카드.
    pub fn dropped(was: &str, now: &str, dropped: &str) -> Self {
        let note = format!("\"{}\"{} {TELLS}", shortened(dropped), josa(dropped));
        let (was, now) = (was.trim(), now.trim());
        let mut change = whole(was, now, dropped).unwrap_or_else(|| diff(was, now.to_owned()));
        // 글의 끝에서 뺀 말은 그 앞의 공백도 함께 빠졌다. 공백이 없으면 남은 글에 붙어 보인다.
        if let Some(last) = change.parts.last_mut().filter(|last| last.now.is_empty() && last.now.start == now.len())
            && !now.is_empty()
            && !last.was.starts_with(char::is_whitespace)
        {
            last.was.insert(0, ' ');
        }
        Self::new(&around(change, dropped)).with_note(Some(note))
    }

    pub fn with_note(self, note: Option<String>) -> Self {
        Self { note, ..self }
    }

    /// 화면 낭독기가 읽을 글.
    pub fn label(&self) -> String {
        let note = self.note.as_ref().map(|note| format!("{note}, ")).unwrap_or_default();
        format!("고친 글, {note}{}", self.text)
    }

    /// 폭 `room`에 맞춰 나눈 줄. 낱말의 사이에서만 나누고, 낱말 하나가 폭보다 길 때만 글자에서 나눈다.
    pub fn lines(&self, room: f32, width: &mut dyn FnMut(&str) -> f32) -> Vec<Line> {
        let mut lines = vec![Line::new()];
        let mut at = 0.0;
        for word in self.words() {
            if word.is_empty() {
                lines.push(Line::new());
                at = 0.0;
                continue;
            }
            let whole: f32 = word.iter().map(|(text, _)| width(text.trim_end())).sum();
            if at > 0.0 && at + whole > room {
                lines.push(Line::new());
                at = 0.0;
            }
            for (text, ink) in word {
                for text in fitting(text, room, at, width) {
                    let wide = width(text);
                    if at > 0.0 && at + width(text.trim_end()) > room {
                        lines.push(Line::new());
                        at = 0.0;
                    }
                    let line = lines.last_mut().expect("it starts with a line");
                    // 이어진 같은 말은 하나로 그려야 낱말 사이가 끊겨 보이지 않는다.
                    match line.last_mut().filter(|last| last.ink == ink) {
                        Some(last) => {
                            last.text += text;
                            last.width = width(&last.text);
                            at = last.x + last.width;
                        }
                        None => {
                            line.push(Piece { text: text.to_owned(), ink, x: at, width: wide });
                            at += wide;
                        }
                    }
                }
            }
        }
        lines
    }

    /// 공백에서 나눈 낱말. 낱말 하나가 바뀐 말과 그대로인 말로 되어 있을 수 있다. 줄바꿈은 빈 낱말이다.
    fn words(&self) -> Vec<Vec<(&str, Ink)>> {
        let mut pieces = Vec::new();
        let mut at = 0;
        for part in &self.parts {
            pieces.push((&self.text[at..part.now.start], Ink::Same));
            if part.now.is_empty() {
                pieces.push((part.was.as_str(), Ink::Gone));
            } else {
                pieces.push((&self.text[part.now.clone()], Ink::New));
            }
            at = part.now.end;
        }
        pieces.push((&self.text[at..], Ink::Same));

        let mut words: Vec<Vec<(&str, Ink)>> = Vec::new();
        let mut open = false;
        for (text, ink) in pieces {
            for text in text.split_inclusive([' ', '\n']) {
                let word = text.strip_suffix('\n').unwrap_or(text);
                if !word.is_empty() {
                    match words.last_mut().filter(|_| open) {
                        Some(last) => last.push((word, ink)),
                        None => words.push(vec![(word, ink)]),
                    }
                }
                open = !text.ends_with([' ', '\n']);
                if text.ends_with('\n') {
                    words.push(Vec::new());
                }
            }
        }
        words
    }
}

/// 폭보다 긴 낱말을 글자에서 나눈 것. 폭에 맞으면 그대로다.
fn fitting<'a>(text: &'a str, room: f32, at: f32, width: &mut dyn FnMut(&str) -> f32) -> Vec<&'a str> {
    if width(text.trim_end()) <= room {
        return vec![text];
    }
    let mut out = Vec::new();
    let (mut start, mut left) = (0, room - at);
    for (i, c) in text.char_indices() {
        if i > start && width(&text[start..i + c.len_utf8()]) > left {
            out.push(&text[start..i]);
            (start, left) = (i, room);
        }
    }
    out.push(&text[start..]);
    out
}

/// `count`줄까지 보여 줄 때 보일 줄. 처음 바뀐 곳이 보이고, 그 앞의 한 줄도 함께 보인다.
pub fn window(lines: &[Line], count: usize) -> Range<usize> {
    let changed = |line: &Line| line.iter().any(|piece| piece.ink != Ink::Same);
    let first = lines.iter().position(changed).unwrap_or(0);
    let start = first.saturating_sub(1).min(lines.len().saturating_sub(count));
    // 한 줄만 보일 때는 바뀐 줄이 먼저다.
    let start = if count < 2 { first } else { start };
    start..(start + count).min(lines.len())
}

/// 카드에 넣을 글이 이보다 길면(글자) 뺀 말의 둘레만 넣는다. 카드에는 몇 줄만 보이는데 그릴 때마다 모든 낱말의 폭을 잰다.
const LONGEST: usize = 600;

/// 뺀 말의 앞에 남기는 글과 뒤에 남기는 글의 길이(글자).
const BESIDE: [usize; 2] = [150, 300];

/// 글이 길면 `dropped`를 뺀 곳의 둘레만 남긴 것.
fn around(change: Change, dropped: &str) -> Change {
    let Change { text, parts } = &change;
    if text.chars().count() <= LONGEST {
        return change;
    }
    let told = parts.iter().find(|part| part.was.contains(dropped));
    let Some(told) = told.or_else(|| parts.iter().max_by_key(|part| part.was.len())) else { return change };
    let (head, tail) = (&text[..told.now.start], &text[told.now.end..]);
    let start = head.char_indices().rev().nth(BESIDE[0]).map_or(0, |(at, _)| at);
    let start = head[start..].find(char::is_whitespace).filter(|_| start > 0).map_or(start, |at| start + at + 1);
    let end = tail.char_indices().nth(BESIDE[1]).map_or(tail.len(), |(at, _)| at);
    let end = tail[..end].rfind(char::is_whitespace).filter(|_| end < tail.len()).unwrap_or(end) + told.now.end;
    // 끝에 걸친 곳은 뺀다.
    let start = parts.iter().filter(|part| part.now.start < start).map(|part| part.now.end).fold(start, usize::max);
    let end = parts.iter().filter(|part| part.now.end > end).map(|part| part.now.start).fold(end, usize::min);
    let inside = parts.iter().filter(|part| start <= part.now.start && part.now.end <= end);
    let parts = inside.map(|part| Part { was: part.was.clone(), now: part.now.start - start..part.now.end - start });
    Change { parts: parts.collect(), text: text[start..end].to_owned() }
}

/// `was`에서 알림에 적은 `dropped`나 이어진 문장들을 통째로 뺀 것으로 본 바뀐 곳. 둘 다 없으면 `None`이다.
///
/// [`diff`]는 앞뒤가 같은 글에서 "3시에 만나자. 우리 내일 저녁"처럼 두 문장에 걸친 자리를 고르기도 한다. 알림에 적은 말과 줄을 그은 곳이
/// 같아야 읽기 쉽다.
fn whole(was: &str, now: &str, dropped: &str) -> Option<Change> {
    let ends = was.match_indices([' ', '\n']).map(|(at, _)| at + 1);
    let mut starts: Vec<usize> =
        ends.filter(|&at| was[..at].trim_end().ends_with(['.', '?', '!', '。'])).chain([0, was.len()]).collect();
    starts.sort_unstable();
    let runs = starts.iter().enumerate().flat_map(|(n, &from)| starts[n + 1..].iter().map(move |&to| from..to));
    // 문장 부호 없이 말했으면 알림에 적은 말의 자리를 쓴다.
    let told = was.match_indices(dropped).map(|(at, _)| {
        let end = at + dropped.len();
        let after = was[end..].trim_start_matches(['.', '?', '!', '。', ',']).trim_start();
        at..was.len() - after.len()
    });
    // 글자와 숫자만 견준다. 빼고 남은 글을 후보마다 만들지 않고, 앞뒤에서 같은 글자의 수로 안다.
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<Vec<char>>();
    let (said, kept) = (letters(was), letters(now));
    let ahead = said.iter().zip(&kept).take_while(|(a, b)| a == b).count();
    let behind = said.iter().rev().zip(kept.iter().rev()).take_while(|(a, b)| a == b).count();
    let mut count = 0;
    let counts: Vec<usize> = was
        .char_indices()
        .flat_map(|(_, c)| {
            let before = std::iter::repeat_n(count, c.len_utf8());
            count += usize::from(c.is_alphanumeric());
            before
        })
        .collect();
    let count = |at: usize| counts.get(at).copied().unwrap_or(said.len());
    let leaves_kept = |gone: &Range<usize>| {
        let (from, to) = (count(gone.start), count(gone.end));
        said.len() - (to - from) == kept.len() && from <= ahead && said.len() - to <= behind
    };
    // 앞 문장의 동사를 이어 쓴 답은 뺀 것 말고도 다르다. "지훈이한테 열쇠 맡겨. … 수빈이한테 맡겨."를 "수빈이한테 열쇠 맡겨."로
    // 적으면 "열쇠"는 새 말이다.
    let tries = told.clone().chain(runs).map(|gone| (gone, true)).chain(told.map(|gone| (gone, false)));
    tries.into_iter().find_map(|(gone, exact)| {
        if gone.is_empty() || exact && !leaves_kept(&gone) {
            return None;
        }
        let rest = [&was[..gone.start], &was[gone.end..]].concat();
        let mut change = diff(rest.trim_end(), now.to_owned());
        // 뺀 자리의 앞에서 바뀐 문장 부호만큼 밀린다.
        let (mut at, mut before, mut old, mut new) = (gone.start, 0, 0, 0);
        for part in &change.parts {
            let start = old + part.now.start - new;
            let end = start + part.was.len();
            if end > gone.start {
                if start < gone.start {
                    return None;
                }
                break;
            }
            (old, new, before) = (end, part.now.end, before + 1);
            at = part.now.end + gone.start - end;
        }
        let at = at.min(change.text.len());
        change.parts.insert(before, Part { was: was[gone].to_owned(), now: at..at });
        Some(change)
    })
}

/// 길면 문장마다 가운데를 줄인 글. 뺀 까닭이 뒤의 문장에 있을 수 있으므로 글을 통째로 줄이지 않는다.
fn shortened(text: &str) -> String {
    if breadth(text) <= TOLD {
        return text.to_owned();
    }
    let sentences: Vec<&str> = text.split(". ").collect();
    let room = (TOLD / sentences.len()).max(16);
    sentences.iter().map(|sentence| cut(sentence, room)).collect::<Vec<_>>().join(". ")
}

fn breadth(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

/// 폭이 `room`보다 넓으면 가운데를 줄인 글.
fn cut(text: &str, room: usize) -> String {
    if breadth(text) <= room {
        return text.to_owned();
    }
    let fits = |part: &&str| breadth(part) <= room / 2;
    let ends = || text.char_indices().map(|(at, _)| at);
    let head = ends().rev().map(|at| &text[..at]).find(fits).unwrap_or_default();
    let tail = ends().map(|at| &text[at..]).find(fits).unwrap_or_default();
    format!("{} … {}", head.trim_end(), tail.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(text: &str, parts: &[(&str, Range<usize>)]) -> Card {
        let parts = parts.iter().map(|(was, now)| Part { was: (*was).to_owned(), now: now.clone() }).collect();
        Card { text: text.to_owned(), parts, note: None }
    }

    /// `count`개의 문장을 말하며 할 일 하나를 거두고 군말도 뺀 글.
    fn long(count: usize, fillers: usize) -> (String, String, &'static str) {
        const GONE: &str = "은행에 가 줘. 은행은 닫았겠다";
        let (mut was, mut now) = (String::new(), String::new());
        for n in 0..count {
            let one = format!("{n}번째 줄에는 창고에 있는 상자를 {}개 옮겼다고 적어 두었어. ", n * 7 % 90 + 2);
            was += if n % fillers == fillers / 2 { "음 " } else { "" };
            was += &one;
            now += &one;
            if n == count / 2 {
                was += &format!("{GONE}. ");
                for text in [&mut was, &mut now] {
                    text.push_str("우체국에 가 줘. ");
                }
            }
        }
        (was, now, GONE)
    }

    #[test]
    #[ignore = "measures the speed"]
    fn long_speed() {
        for (count, fillers) in [(20, 7), (150, 7), (200, 7), (360, 7), (360, 1000)] {
            let (was, now, gone) = long(count, fillers);
            let since = std::time::Instant::now();
            let card = Card::dropped(&was, &now, gone);
            println!(
                "{count} sentences, {} letters: {:?}, {} parts",
                was.chars().count(),
                since.elapsed(),
                card.parts.len()
            );
        }
    }

    #[test]
    fn a_long_text_is_shown_around_what_was_left_out() {
        for fillers in [7, 1000] {
            for count in [1, 5, 40, 360] {
                let (was, now, gone) = long(count, fillers);
                let card = Card::dropped(&was, &now, gone);
                assert_eq!(card.note.as_deref(), Some("\"은행에 가 줘. 은행은 닫았겠다\"를 뺐습니다"));
                assert!(card.text.chars().count() <= LONGEST && now.contains(&card.text), "{count} {fillers}");
                assert_eq!(card.parts.iter().filter(|part| part.was.contains(gone)).count(), 1, "{count} {fillers}");
                // 바뀐 곳을 앞의 말로 바꾸면 말한 글의 일부다.
                let mut back = card.text.clone();
                for part in card.parts.iter().rev() {
                    back.replace_range(part.now.clone(), &part.was);
                }
                assert!(was.contains(back.trim()), "{count} {fillers}: {back:?}");
            }
        }
    }

    /// 한 글자의 폭이 1일 때의 줄. 새로 넣은 말은 `[]`, 뺀 말은 `()`로 묶는다.
    fn shown(card: &Card, room: f32) -> Vec<String> {
        let lines = card.lines(room, &mut |text| text.chars().count() as f32);
        for piece in lines.iter().flatten() {
            assert!(piece.x + piece.text.trim_end().chars().count() as f32 <= room, "{piece:?}");
        }
        let piece = |piece: &Piece| match piece.ink {
            Ink::Same => piece.text.clone(),
            Ink::New => format!("[{}]", piece.text),
            Ink::Gone => format!("({})", piece.text),
        };
        lines.iter().map(|line| line.iter().map(piece).collect::<String>().trim_end().to_owned()).collect()
    }

    #[test]
    fn a_long_dropped_part_keeps_what_differs() {
        let cut = |dropped: &str, now: &str, room: usize| {
            let (said, tells) = Told::new(dropped, now).lines(&mut |text: &str| text.chars().count() <= room);
            assert_eq!(tells, "뺐습니다");
            said
        };
        let (three, five) = ("우리 내일 저녁 3시에 만나자", "우리 내일 저녁 5시에 만나자");
        for (dropped, now, room, expected) in [
            (three, five, 30, "\"우리 내일 저녁 3시에 만나자\"를"),
            // 앞에서부터 줄이고, 그래도 길면 뒤를 줄인다.
            (three, five, 15, "\"… 저녁 3시에 만나자\"를"),
            (three, five, 12, "\"… 3시에 만나자\"를"),
            ("회의는 오늘 합시다", "회의는 내일 합시다", 6, "\"오늘…\"를"),
            (three, five, 10, "\"… 3시에 …\"를"),
            ("은행에 가서 통장을 만들고 와", "우체국에 가서 통장을 만들고 와.", 16, "\"은행에 가서 통장을 …\"를"),
            // 다른 낱말이 여럿이면 앞의 것이 먼저다.
            ("월요일 아침 9시에 전화해", "화요일 아침 10시에 전화해", 9, "\"월요일 …\"를"),
            // 문장 부호만 다른 것은 같은 낱말이다.
            ("내일 봐. 3시에", "내일, 봐 5시에", 9, "\"… 3시에\"를"),
            // 다른 낱말이 없으면 앞을 남긴다.
            ("네 네 그래요 그래요", "네 그래요", 9, "\"네 네 …\"를"),
            ("아이스아메리카노 한 잔", "라떼 한 잔", 8, "\"아이스아…\"을"),
            ("은행에 가", "우체국에 가", 1, "\"은…\"를"),
        ] {
            assert_eq!(cut(dropped, now, room), expected, "{room}");
        }
        // 다른 낱말이 온전히 남는지 여부. 그리는 쪽이 글자의 크기를 정할 때 본다.
        for (room, kept) in [(5, false), (6, true), (30, true)] {
            let told = Told::new("회의는 오늘 합시다", "회의는 내일 합시다");
            assert_eq!(told.keeps(&mut |text: &str| text.chars().count() <= room), kept, "{room}");
        }
        // 뺀 말이 없어도 멈추지 않는다.
        assert!(cut("", "우체국에 가", 1).starts_with("\"…"));
    }

    #[test]
    fn a_card_tells_what_was_dropped() {
        let card = Card::dropped(" 은행에 가. 우체국에 가 줘.", " 우체국에 가 줘.", "은행에 가");
        assert_eq!(card.note.as_deref(), Some("\"은행에 가\"를 뺐습니다"));
        assert_eq!(card.text, "우체국에 가 줘.");
        let long = "토요일 2시에 우리 집 앞 놀이터에서 볼까요. 그날 할머니 댁에 다 같이 모여서 저녁 먹는 날이네";
        let note = Card::dropped(long, "일요일에 보자.", long).note.unwrap();
        assert!(
            note.starts_with("\"토요일 2시")
                && note.contains(". 그날 할")
                && note.contains(" … ")
                && note.ends_with("날이네\"를 뺐습니다"),
            "{note}"
        );
    }

    #[test]
    fn a_text_dropped_at_the_end_stands_apart() {
        let shown = |was: &str, now: &str, dropped: &str| {
            let lines = Card::dropped(was, now, dropped).lines(1000.0, &mut |text| text.chars().count() as f32);
            lines.iter().flatten().map(|piece| piece.text.as_str()).collect::<String>()
        };
        assert_eq!(shown("내일 봐. 아니다 됐어.", "내일 봐.", "아니다 됐어"), "내일 봐. 아니다 됐어.");
        assert_eq!(shown("우유 사 와. 빵도 사. 아니다 됐어.", "- 우유\n- 빵", "아니다 됐어").matches("빵 ").count(), 1);
        // 앞과 가운데에서 뺀 것은 그대로다.
        assert_eq!(shown("음 내일 봐.", "내일 봐.", "음"), "음 내일 봐.");
        assert_eq!(shown("내일 음 봐.", "내일 봐.", "음"), "내일 음 봐.");
    }

    #[test]
    fn a_dropped_sentence_is_struck_where_it_is_told() {
        let gone = |was: &str, now: &str, dropped: &str| {
            let card = Card::dropped(was, now, dropped);
            // 바뀐 곳을 앞의 말로 바꾸면 말한 글이다.
            let mut text = card.text.clone();
            for part in card.parts.iter().rev() {
                text.replace_range(part.now.clone(), &part.was);
            }
            assert_eq!(text.trim(), was.trim());
            card.parts
                .iter()
                .filter(|part| part.now.is_empty())
                .map(|part| part.was.trim().to_owned())
                .collect::<Vec<_>>()
        };
        let (first, second) = ("우리 내일 저녁 3시에 만나자.", "우리 내일 저녁 5시에 만나자.");
        assert_eq!(gone(&format!("{first} {second}"), second, "우리 내일 저녁 3시에 만나자"), [first]);
        // 까닭과 신호까지 함께 뺀 것, 앞에 남은 문장이 있는 것, 끝에 마침표를 더한 것
        let why = "내일 3시에 보자. 잠깐만 내일은 바쁘네.";
        assert_eq!(
            gone(&format!("{why} 내일 5시에 보자."), "내일 5시에 보자.", "내일 3시에 보자. 내일은 바쁘네"),
            [why]
        );
        assert_eq!(
            gone("안녕. 은행에 가 줘. 우체국에 가 줘", "안녕. 우체국에 가 줘.", "은행에 가 줘"),
            ["은행에 가 줘."]
        );
        assert_eq!(gone("은행에 가 줘 우체국에 가 줘", "우체국에 가 줘.", "은행에 가 줘"), ["은행에 가 줘"]);
        assert_eq!(
            gone(
                "지훈이한테 열쇠 맡겨. 지훈이는 늦게 오네. 수빈이한테 맡겨.",
                "수빈이한테 열쇠 맡겨.",
                "지훈이한테 열쇠 맡겨. 지훈이는 늦게 오네"
            ),
            ["지훈이한테 열쇠 맡겨. 지훈이는 늦게 오네."]
        );
        // 문장의 일부만 뺀 것은 가장 짧은 차이다.
        assert_eq!(gone("김밥 두 줄 사 와. 세 줄 사 와.", "김밥 세 줄 사 와.", "두 줄 사 와").concat(), "두 줄 사 와.");
    }

    #[test]
    fn a_dropped_text_of_two_short_sentences_is_told_whole() {
        for text in ["화요일에 회의해요. 화요일에는 보고가 있어요", "Water the front garden. The front dries out fast"]
        {
            assert!(Card::dropped(text, "", text).note.unwrap().contains(text), "{text}");
        }
    }

    #[test]
    fn a_word_is_not_split_between_what_changed_and_what_did_not() {
        // "금요일"만 바뀌었다.
        let card = card("다음 주 금요일에 봬요", &[("목요일", 11..20)]);
        assert_eq!(shown(&card, 20.0), ["다음 주 [금요일]에 봬요"]);
        assert_eq!(shown(&card, 8.0), ["다음 주", "[금요일]에 봬요"]);
        assert_eq!(shown(&card, 3.0), ["다음", "주", "[금요일]", "에", "봬요"]);
    }

    #[test]
    fn removed_words_and_lines_stay_in_their_places() {
        let removed = card("네 봬요\n고마워요", &[("내일 ", 4..4)]);
        assert_eq!(shown(&removed, 20.0), ["네 (내일 )봬요", "고마워요"]);
        assert_eq!(shown(&card("가\n\n나", &[]), 20.0), ["가", "", "나"]);
        assert_eq!(shown(&card("가나다라마바사", &[]), 3.0), ["가나다", "라마바", "사"]);
        assert_eq!(shown(&card("", &[]), 3.0), [""]);
    }

    #[test]
    fn only_the_text_around_the_change_is_shown() {
        let text = "하나 둘셋 넷다 여섯 일곱 여덟";
        let at = text.find("여섯").unwrap();
        let card = card(text, &[("육", at..at + "여섯".len())]);
        let lines = card.lines(2.0, &mut |text| text.chars().count() as f32);
        assert_eq!(lines.len(), 6);
        assert_eq!(window(&lines, 3), 2..5);
        assert_eq!(window(&lines, 1), 3..4);
        assert_eq!(window(&lines, 10), 0..6);
        assert_eq!(window(&lines[..4], 3), 1..4);
    }
}
