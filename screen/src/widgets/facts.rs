//! 값과 그 이름을 적는 칸. 세 칸이 한 줄이고, 글자가 커서 낱말이 들어가지 않으면 한 줄의 칸을 줄인다.

use std::rc::Rc;
use verbatim_core::tokens::{HAIR, S1, S3, S4};

use verbatim_core::paint::{Colors, Painter, Rect};

use super::{CAPTION, NUMBER, REACH, Rolling, Side, Words, narrowest};
use crate::{
    item::{Act, Id, Item, Look, Press, Role},
    page::Room,
};

const COLUMNS: usize = 3;

/// 칸 하나.
#[derive(Clone)]
pub struct Fact {
    label: String,
    value: String,
    /// 값을 누르면 하는 일.
    act: Option<Act>,
    /// 값을 대신 그리는 것.
    rolling: Option<Rc<Rolling>>,
}

impl Fact {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self { label: label.into(), value: value.into(), act: None, rolling: None }
    }

    /// 누르면 다른 곳이 열리는 칸.
    pub fn opens(self, act: Act) -> Self {
        Self { act: Some(act), ..self }
    }

    /// 바뀐 숫자만 움직이는 값. 글꼴은 [`NUMBER`]여야 한다. [`Facts::items`]에만 쓴다.
    pub fn rolls(self, rolling: Rc<Rolling>) -> Self {
        Self { rolling: Some(rolling), ..self }
    }
}

struct Cell {
    fact: Fact,
    value: Words,
    label: Words,
    /// 전체의 왼쪽 위에서 잰 자리. 높이는 그 줄의 높이다.
    rect: Rect,
}

/// 폭에 맞춰 배치한 칸.
pub struct Facts {
    cells: Vec<Cell>,
    /// 둘째 칸부터 왼쪽에 비우는 폭과, 칸 사이의 선의 굵기.
    pad: f32,
    thin: f32,
    height: f32,
}

impl Facts {
    /// 글이 길면 칸 안에서 줄을 나눈다.
    pub fn new(facts: Vec<Fact>, width: f32, room: &mut Room) -> Self {
        let (pad, thin, spare) = (room.dp(S4), room.dp(HAIR).max(1.0), room.dp(S1));
        let longest = facts.iter().fold(0.0, |longest: f32, fact| {
            longest.max(narrowest(&fact.value, NUMBER, room)).max(narrowest(&fact.label, CAPTION, room))
        });
        // 양옆의 글이 서로 닿지 않게 오른쪽도 조금 비운다.
        let inner = |columns: usize| (width / columns as f32).floor() - pad - spare;
        let columns = (2..=COLUMNS).rev().find(|&columns| inner(columns) >= longest).unwrap_or(1);
        let column = (width / columns as f32).floor();
        let mut cells: Vec<Cell> = Vec::new();
        let mut y = 0.0;
        for (row, facts) in facts.chunks(columns).enumerate() {
            y += if row > 0 { room.dp(S3) } else { 0.0 };
            let first = cells.len();
            for (i, fact) in facts.iter().enumerate() {
                let inner = column - spare - if i > 0 { pad } else { 0.0 };
                let value = Words::new(&fact.value, NUMBER, inner, room);
                let label = Words::new(&fact.label, CAPTION, inner, room);
                let rect = Rect::new(column * i as f32, y, column, value.height() + label.height());
                cells.push(Cell { fact: fact.clone(), value, label, rect });
            }
            let tall = cells[first..].iter().map(|cell| cell.rect.h).fold(0.0, f32::max);
            cells[first..].iter_mut().for_each(|cell| cell.rect.h = tall);
            y += tall;
        }
        Self { cells, pad, thin, height: y }
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    fn draw_cell(&self, cell: &Cell, painter: &mut dyn Painter, at: (f32, f32), colors: &Colors) {
        let Cell { fact, value, label, rect } = cell;
        let mut left = at.0;
        if rect.x > 0.0 {
            painter.fill(Rect::new(left, at.1, self.thin, rect.h), 0.0, colors.line);
            left += self.pad;
        }
        let ink = if fact.act.is_some() { colors.accent } else { colors.ink };
        if fact.rolling.is_none() {
            value.draw(painter, (left, at.1), rect.w, Side::Start, ink);
        }
        label.draw(painter, (left, at.1 + value.height()), rect.w, Side::Start, colors.ink_3);
    }

    /// 다른 항목의 안에 그린다. 목록의 줄에서 쓴다.
    pub fn draw(&self, painter: &mut dyn Painter, at: (f32, f32), colors: &Colors) {
        for cell in &self.cells {
            self.draw_cell(cell, painter, (at.0 + cell.rect.x, at.1 + cell.rect.y), colors);
        }
    }

    /// 화면 낭독기가 읽을 글. 예: "용량 1.2 GB, 글자 오류율 3.10%".
    pub fn read(&self) -> String {
        let facts = self.cells.iter().map(|cell| format!("{} {}", cell.fact.label, cell.fact.value));
        facts.collect::<Vec<_>>().join(", ")
    }

    /// 칸마다 항목을 만든다. `number`는 페이지 안에서 이 줄을 가리킨다.
    pub fn items(&self, number: u64, at: (f32, f32), room: &Room) -> Vec<Item> {
        let colors = room.colors;
        let item = |(index, cell): (usize, &Cell)| {
            let Cell { fact, rect, .. } = cell;
            let out = if fact.act.is_some() { ((room.dp(REACH) - rect.h) / 2.0).max(0.0).ceil() } else { 0.0 };
            let look = Look::paint(|painter| self.draw_cell(cell, painter, (0.0, out), &colors));
            let rect = Rect::new(at.0 + rect.x, at.1 + rect.y - out, rect.w, rect.h + out * 2.0);
            let item = Item::new(Id("fact", number << 8 | index as u64), rect, look);
            match &fact.act {
                Some(act) => {
                    let name = format!("{}, {}", fact.value, fact.label);
                    item.act(act.clone(), Press::Small).node(Role::Link, name)
                }
                None => item.node(Role::Text, format!("{} {}", fact.label, fact.value)),
            }
        };
        let rolling = |(index, cell): (usize, &Cell)| {
            let x = at.0 + cell.rect.x + if cell.rect.x > 0.0 { self.pad } else { 0.0 };
            let id = Id("fact-value", number << 8 | index as u64);
            cell.fact.rolling.clone().map(|rolling| rolling.place(id, (x, at.1 + cell.rect.y)))
        };
        let cells = || self.cells.iter().enumerate();
        cells().map(item).chain(cells().filter_map(rolling)).collect()
    }
}
