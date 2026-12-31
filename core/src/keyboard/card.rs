//! 언어 모델이 고친 글을 판에 보여 주는 카드.

use std::ops::Range;

use crate::{
    rewrite::{Change, Part},
    say,
};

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

impl Card {
    pub fn new(change: &Change) -> Self {
        Self { text: change.text.clone(), parts: change.parts.clone(), note: None }
    }

    pub fn with_note(self, note: Option<String>) -> Self {
        Self { note, ..self }
    }

    /// 화면 낭독기가 읽을 글.
    pub fn label(&self) -> String {
        match &self.note {
            Some(note) => say::keyboard::edited_with_note(note, &self.text),
            None => say::keyboard::edited(&self.text),
        }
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
                // 바꾸면서 낱말이 줄었으면 빠진 말이 있을 수 있으므로 바꾸기 전의 말도 보인다.
                if words(&part.was) > words(&self.text[part.now.clone()]) {
                    pieces.extend([(part.was.trim_end(), Ink::Gone), (" ", Ink::Same)]);
                }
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

fn words(text: &str) -> usize {
    text.split_whitespace().count()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn card(text: &str, parts: &[(&str, Range<usize>)]) -> Card {
        let parts = parts.iter().map(|(was, now)| Part { was: (*was).to_owned(), now: now.clone() }).collect();
        Card { text: text.to_owned(), parts, note: None }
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
