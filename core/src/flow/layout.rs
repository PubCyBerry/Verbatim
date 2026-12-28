//! 문단의 글을 줄로 나누고 낱말마다 자리를 정한다. 자리는 문단의 왼쪽 위에서 재고, 글자는 UTF-16으로 센다.

use std::ops::Range;

use crate::{
    paint::Letter,
    words::{Token, is_item, lines},
    wrap::wrap,
};

/// 화면의 크기(px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    /// 한 줄의 폭.
    pub width: f32,
    /// 글자의 크기.
    pub em: f32,
    /// 줄의 높이.
    pub line: f32,
}

/// 목록의 항목을 들여 쓰는 폭(em). 표지는 그 안에 둔다.
const INDENT: f32 = 1.5;

/// 한 줄에 이어진 글자들의 자리.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    start: usize,
    end: usize,
    x: f32,
    line: usize,
}

/// 문단의 배치.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    runs: Vec<Run>,
    /// `sums[i]`는 `i`번째 글자의 앞까지의 폭.
    sums: Vec<f32>,
    pub lines: usize,
}

impl Layout {
    /// `spans`는 낱말마다 `text`에서의 범위. 뒤의 공백은 넣지 않는다.
    pub fn new(text: &[u16], widths: &[f32], tokens: &[&Token], spans: &[Range<usize>], size: Size) -> Self {
        let mut sums = Vec::with_capacity(text.len() + 1);
        sums.push(0.0);
        for width in &widths[..text.len()] {
            sums.push(sums[sums.len() - 1] + width);
        }
        let mut layout = Self { runs: Vec::new(), sums, lines: 0 };
        let mut first = 0;
        for line in lines(tokens) {
            let spans = &spans[first..first + line.len()];
            first += line.len();
            let (Some(start), Some(end)) = (spans.first(), spans.last()) else { continue };
            let (mut start, end) = (start.start, end.end);
            let mut x = 0.0;
            if is_item(line) {
                let mark = &spans[0];
                layout.runs.push(Run { start: mark.start, end: mark.end, x, line: layout.lines });
                // 번호가 길면 글을 그만큼 더 민다.
                (start, x) = (spans[1].start, layout.width(mark.start..spans[1].start).max(INDENT * size.em));
            }
            let letters = String::from_utf16_lossy(&text[start..end]);
            for cut in wrap(&letters, &widths[start..end], size.width - x) {
                layout.runs.push(Run { start: start + cut.start, end: start + cut.end, x, line: layout.lines });
                layout.lines += 1;
            }
            // 빈 줄을 만드는 줄바꿈. 줄 끝의 것 하나는 다음 줄로 가게 할 뿐이다.
            let breaks = line.last().map_or(0, |token| token.space().matches('\n').count());
            layout.lines += breaks.saturating_sub(1);
        }
        // 글이 없는 문단도 첫 낱말이 올 자리를 차지한다.
        layout.lines = layout.lines.max(1);
        layout
    }

    pub fn width(&self, range: Range<usize>) -> f32 {
        self.sums[range.end] - self.sums[range.start]
    }

    /// 가장 긴 줄의 폭.
    pub fn widest(&self) -> f32 {
        self.runs.iter().map(|run| run.x + self.width(run.start..run.end)).fold(0.0, f32::max)
    }

    /// 글자마다 그 앞까지의 폭.
    pub fn sums(&self) -> &[f32] {
        &self.sums
    }

    /// `at`번째 글자가 놓인 줄과 왼쪽.
    pub fn place(&self, at: usize) -> Option<(usize, f32)> {
        let run = self.run(at)?;
        Some((run.line, run.x + self.width(run.start..at)))
    }

    fn run(&self, at: usize) -> Option<&Run> {
        let after = self.runs.partition_point(|run| run.start <= at);
        self.runs[..after].last().filter(|run| at < run.end)
    }

    /// 줄 `line`의 첫 글자. 글이 없는 줄이면 그 다음 줄의 것이다.
    pub fn first_of(&self, line: usize) -> Option<usize> {
        self.runs.iter().find(|run| run.line >= line).map(|run| run.start)
    }

    /// `at`에서 새 글자가 시작하는지 여부. 앞 글자와 한 덩어리로 그리는 글자는 폭이 없다.
    fn starts(&self, at: usize) -> bool {
        self.sums[at + 1] > self.sums[at]
    }

    /// 줄 `line`의 `x`에 있는 글자. 글이 없는 줄이면 그 앞줄의 끝이다.
    pub fn letter(&self, line: usize, x: f32) -> Option<Letter> {
        let after = self.runs.partition_point(|run| run.line <= line).max(1);
        let last = self.runs.get(..after)?.last()?;
        if last.line < line && line < self.lines {
            let whole = |&at: &usize| at == last.start || self.starts(at);
            let start = (last.start..last.end).rev().find(whole)?;
            return Some(Letter { start, near: last.end, hit: false });
        }
        // 목록의 표지는 같은 줄에 따로 있다.
        let same = self.runs[..after].iter().rev().take_while(|run| run.line == last.line);
        let run = same.clone().find(|run| run.x <= x).or(same.last())?;
        let left = |at: usize| run.x + self.width(run.start..at);
        let whole = |&at: &usize| at == run.start || self.starts(at);
        let start = (run.start..run.end).filter(whole).take_while(|&at| at == run.start || left(at) <= x).last()?;
        let end = (start + 1..run.end).find(whole).unwrap_or(run.end);
        let near = if x - left(start) < left(end) - x { start } else { end };
        Some(Letter { start, near, hit: run.line == line && (run.x..=left(run.end)).contains(&x) })
    }

    /// `range`를 줄마다 나눈 것.
    pub fn pieces(&self, range: Range<usize>) -> impl Iterator<Item = Range<usize>> {
        let first = self.runs.partition_point(|run| run.end <= range.start);
        let runs = self.runs[first..].iter().take_while(move |run| run.start < range.end);
        runs.map(move |run| run.start.max(range.start)..run.end.min(range.end)).filter(|piece| !piece.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::tokens;

    const SIZE: Size = Size { width: 200.0, em: 20.0, line: 32.0 };

    /// 낱말마다 `낱말@줄,왼쪽`. 두 줄로 나뉜 낱말은 조각마다 적는다. 글자의 폭은 한글 20, 공백 5, 나머지 10.
    fn laid(text: &str) -> String {
        let tokens = tokens(text, &[]);
        let units: Vec<u16> = text.encode_utf16().collect();
        let width = |c: char| {
            if c == ' ' {
                5.0
            } else if c.is_ascii() {
                10.0
            } else {
                20.0
            }
        };
        let widths: Vec<f32> = text.chars().map(width).collect();
        let mut at = 0;
        let spans: Vec<_> = tokens
            .iter()
            .map(|token| {
                let start = at;
                at += token.text.encode_utf16().count();
                start..start + token.word().encode_utf16().count()
            })
            .collect();
        let layout = Layout::new(&units, &widths, &tokens.iter().collect::<Vec<_>>(), &spans, SIZE);
        let piece = |piece: Range<usize>| {
            let (line, x) = layout.place(piece.start).unwrap();
            format!("{}@{line},{x}", String::from_utf16_lossy(&units[piece]))
        };
        let words = spans.into_iter().flat_map(|span| layout.pieces(span).collect::<Vec<_>>()).map(piece);
        words.chain([format!("{} lines", layout.lines)]).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn words_sit_after_the_words_before_them() {
        assert_eq!(laid("오늘 회의는 세 시에"), "오늘@0,0 회의는@0,45 세@0,110 시에@0,135 1 lines");
        assert_eq!(laid("오늘 회의는 일곱 시에"), "오늘@0,0 회의는@0,45 일곱@0,110 시에@0,155 1 lines");
        assert_eq!(laid("오늘 회의는 일곱 시에요"), "오늘@0,0 회의는@0,45 일곱@0,110 시에요@1,0 2 lines");
    }

    #[test]
    fn a_word_can_take_two_lines() {
        assert_eq!(laid("on-device abcdefghijkl"), "on-device@0,0 abcdefghijkl@1,0 2 lines");
        assert_eq!(laid("가나다라마바사아자차카"), "가나다라마바사아자차@0,0 카@1,0 2 lines");
        assert_eq!(laid("abcde fghij on-devices"), "abcde@0,0 fghij@0,55 on-@0,110 devices@1,0 2 lines");
    }

    #[test]
    fn list_items_hang_after_their_marks() {
        assert_eq!(
            laid("살 것\n1. 우유 두 개와 달걀\n2. 빵\n\n끝"),
            "살@0,0 것@0,25 1.@1,0 우유@1,30 두@1,75 개와@1,100 달걀@1,145 2.@2,0 빵@2,30 끝@4,0 5 lines"
        );
        assert_eq!(laid("1. 우유 두 개와 식빵을"), "1.@0,0 우유@0,30 두@0,75 개와@0,100 식빵을@1,30 2 lines");
    }

    #[test]
    fn a_long_number_pushes_its_text() {
        assert_eq!(laid("100. 우유"), "100.@0,0 우유@0,45 1 lines");
    }
}
