//! 고르는 동안 화면의 글에 겹쳐 두는 시스템의 글.
//!
//! 줄은 화면이 이미 나누었으므로 줄마다 줄바꿈을 넣고, 문단 사이의 빈 자리는 그 높이의 빈 줄로 채운다. 그래서 겹친 글의 번호는 원래
//! 글의 번호와 다르고, 고른 범위를 원래 글로 되돌려야 한다.

use std::ops::Range;

use crate::item::TextBlock;

const BREAK: u16 = b'\n' as u16;
const TAB: u16 = b'\t' as u16;

/// 보이지 않고 쓰는 방향만 정하는 글자.
const TO_RIGHT: u16 = 0x200e;
const TO_LEFT: u16 = 0x200f;

/// 글에서의 자리. 문단의 차례와 그 문단에서의 UTF-16 번호.
pub type At = (usize, usize);

#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    /// 겹칠 글.
    pub units: Vec<u16>,
    pub rows: Vec<Row>,
    /// 겹칠 자리(px). 화면의 왼쪽 위에서 잰다.
    pub left: f32,
    pub top: i32,
    pub width: f32,
    parts: Vec<Part>,
}

/// 겹친 글의 한 줄.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// 줄바꿈까지 든 범위.
    pub range: Range<usize>,
    pub height: i32,
    /// 줄의 앞을 비우는 폭. 오른쪽에서 왼쪽으로 쓰는 줄에서는 오른쪽이 앞이다.
    pub indent: i32,
    /// 오른쪽에서 왼쪽으로 쓰는 줄인지 여부.
    pub leftward: bool,
    /// 목록의 표지 뒤에 글이 시작하는 자리. 줄의 첫 글자에서 잰다.
    pub tab: Option<i32>,
}

/// 겹친 글의 `at`부터 놓인 원래 글.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    at: usize,
    block: usize,
    range: Range<usize>,
}

impl Cover {
    /// 글이 없으면 `None`.
    pub fn new(blocks: &[TextBlock]) -> Option<Self> {
        let spots = || blocks.iter().flat_map(|block| &block.spots);
        let left = spots().map(|spot| spot.rect.x).reduce(f32::min)?;
        let right = spots().map(|spot| spot.rect.x + spot.rect.w).fold(left, f32::max);
        let top = spots().map(|spot| spot.rect.y).reduce(f32::min)?.round() as i32;
        let (mut units, mut rows, mut parts) = (Vec::new(), Vec::new(), Vec::new());
        let mut y = top;
        for (index, block) in blocks.iter().enumerate() {
            for line in block.spots.chunk_by(|a, b| a.line == b.line) {
                let (first, last) = (&line[0], &line[line.len() - 1]);
                let start = first.rect.y.round() as i32;
                let end = (first.rect.y + first.rect.h).round() as i32;
                if start > y {
                    let at = units.len();
                    units.push(BREAK);
                    rows.push(Row { range: at..at + 1, height: start - y, indent: 0, leftward: false, tab: None });
                }
                // 오른쪽에서 왼쪽으로 쓰는 글은 자리의 차례가 글의 차례와 다르다.
                let from = line.iter().map(|spot| spot.range.start).min().unwrap_or_default();
                let to = line.iter().map(|spot| spot.range.end).max().unwrap_or_default();
                let (row, leftward) = (units.len(), block.letters.leftward_at(from));
                if block.letters.by_system() {
                    // 겹친 글에서는 줄마다 다른 문단이다. 줄의 첫 글자와 상관없이 원래 문단의 방향을 따르게 한다.
                    units.push(if leftward { TO_LEFT } else { TO_RIGHT });
                }
                let at = units.len();
                units.extend_from_slice(&block.letters.units()[from..to]);
                let mut tab = None;
                // 시스템이 줄을 나누는 글에서 자리가 여럿인 것은 쓰는 방향이 섞였기 때문이다.
                if !block.letters.by_system() && line.len() > 1 && last.range.start > first.range.end {
                    // 표지와 글 사이의 공백을 탭으로 바꿔 글의 자리를 맞춘다. 글자의 수는 그대로다.
                    units[at + last.range.start - from - 1] = TAB;
                    tab = Some((last.rect.x - first.rect.x).round() as i32);
                }
                units.push(BREAK);
                parts.push(Part { at, block: index, range: from..to });
                let near = line.iter().map(|spot| spot.rect.x).fold(f32::MAX, f32::min);
                let far = line.iter().map(|spot| spot.rect.x + spot.rect.w).fold(f32::MIN, f32::max);
                rows.push(Row {
                    range: row..units.len(),
                    height: end - start.max(y),
                    indent: if leftward { right - far } else { near - left }.round() as i32,
                    leftward,
                    tab,
                });
                y = end;
            }
        }
        // 마지막에 줄바꿈이 있으면 빈 줄이 하나 더 생긴다.
        units.pop();
        if let Some(row) = rows.last_mut() {
            row.range.end -= 1;
        }
        Some(Self { units, rows, left, top, width: right - left, parts })
    }

    pub fn height(&self) -> i32 {
        self.rows.iter().map(|row| row.height).sum()
    }

    /// 원래 글의 자리가 겹친 글에서 몇 번째인지. 줄 끝의 공백처럼 겹치지 않은 것은 가장 가까운 앞의 글자로 본다.
    pub fn place(&self, (block, unit): At) -> usize {
        let after = self.parts.partition_point(|part| (part.block, part.range.start) <= (block, unit));
        let Some(part) = after.checked_sub(1).map(|last| &self.parts[last]) else { return 0 };
        let within = if part.block == block { unit.min(part.range.end) } else { part.range.end };
        part.at + within - part.range.start
    }

    /// 겹친 글의 범위에 든 원래 글의 처음과 끝. 글자가 없으면 `None`이다.
    pub fn ends(&self, range: Range<usize>) -> Option<(At, At)> {
        let within = |part: &&Part| part.at.max(range.start) < (part.at + part.range.len()).min(range.end);
        let (first, last) = (self.parts.iter().find(within)?, self.parts.iter().rev().find(within)?);
        let from = first.range.start + range.start.saturating_sub(first.at);
        let to = last.range.start + (range.end - last.at).min(last.range.len());
        Some(((first.block, from), (last.block, to)))
    }

    /// 겹친 글의 범위에 든 원래 글. 화면에서 나뉜 줄은 이어 붙이고 문단은 줄바꿈으로 나눈다.
    pub fn text(&self, blocks: &[TextBlock], range: Range<usize>) -> String {
        let mut found: Vec<(usize, Range<usize>)> = Vec::new();
        for part in &self.parts {
            let end = part.at + part.range.len();
            let (from, to) = (range.start.max(part.at), range.end.min(end));
            if from >= to {
                continue;
            }
            let (from, to) = (from - part.at + part.range.start, to - part.at + part.range.start);
            match found.last_mut().filter(|(block, _)| *block == part.block) {
                Some((_, last)) => last.end = to,
                None => found.push((part.block, from..to)),
            }
        }
        let text =
            |(block, range): (usize, Range<usize>)| String::from_utf16_lossy(&blocks[block].letters.units()[range]);
        found.into_iter().map(text).collect::<Vec<_>>().join("\n")
    }
}
