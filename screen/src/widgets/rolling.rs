//! 지난번에 보여 준 값과 달라진 만큼만 움직이는 수와 막대. 방금 받아쓴 만큼 늘어난 것이 보이게 한다.

use std::{array, ops::Range, rc::Rc, time::Duration};
use verbatim_core::tokens::{S1, S2};

use verbatim_core::{
    flow::{Track, Way},
    paint::{Color, Colors, Face, Letters, Metrics, Painter, Pose, Rect},
    record::DAYS,
    spring::{FADE_IN, FADE_OUT, SNAP},
};

use crate::{
    item::{Enter, Id, Item, Live, Look},
    page::Room,
    stage::{Next, Time},
};

/// 화면이 바뀌는 움직임이 거의 끝난 뒤에 움직인다.
const START: Duration = FADE_OUT;

/// 하나가 앞의 것보다 늦게 움직이는 시간.
const LETTER_STEP: Duration = Duration::from_millis(24);
const BAR_STEP: Duration = Duration::from_millis(12);

/// 글자가 비켜나고 올라오는 거리(글자 크기에 대한 비율).
const RISE: f32 = 0.4;

/// 막대의 가장 큰 높이와, 받아쓰지 않은 날의 높이, 막대의 모서리, 막대 사이의 폭(dp).
const BAR: f32 = 72.0;
const NO_BAR: f32 = S1;
const RADIUS: f32 = 4.0;
const GAP: f32 = S2;

/// 진하게 그리는 막대의 수. 지난 7일의 합계에 들어가는 날이다.
const STRONG: usize = 7;

fn next<'a>(tracks: impl Iterator<Item = &'a Track>, now: Time) -> Next {
    tracks
        .filter(|track| now < track.end())
        .fold(Next::Rest, |next, track| next.sooner(track.waits(now).map_or(Next::Vsync, Next::At)))
}

/// 바뀌면 달라진 글자만 굴러 올라오는 한 줄의 글.
pub struct Rolling {
    text: String,
    letters: Letters,
    face: Face,
    color: Color,
    metrics: Metrics,
    width: f32,
    /// 움직이는 동안에만 글자를 하나씩 그린다.
    cells: Vec<Cell>,
    end: Time,
    version: u64,
}

struct Cell {
    range: Range<usize>,
    x: f32,
    /// 올라온 정도와 불투명도. 바뀌지 않은 글자에는 없다.
    comes: Option<[Track; 2]>,
    goes: Option<Gone>,
}

/// 있던 글자. 오른쪽 끝을 새 글자에 맞춘다.
struct Gone {
    letters: Letters,
    x: f32,
    moves: [Track; 2],
}

impl Rolling {
    /// `slot`에 있는 것과 견주어 달라진 글자를 움직인다. 비어 있으면 움직이지 않는다.
    pub fn show(slot: &mut Option<Rc<Self>>, text: &str, face: Face, color: Color, room: &mut Room) -> Rc<Self> {
        let metrics = room.metrics(face);
        if let Some(old) = slot.as_ref().filter(|old| old.text == text)
            && (old.face, old.color, old.metrics) == (face, color, metrics)
        {
            return Rc::clone(old);
        }
        let line = room.line(text, face);
        let mut new = Self {
            text: text.to_owned(),
            letters: line.letters,
            face,
            color,
            metrics,
            width: line.width,
            cells: Vec::new(),
            end: Time::ZERO,
            version: slot.as_ref().map_or(0, |old| old.version + 1),
        };
        if let Some(old) = slot.as_ref().filter(|old| old.text != text && !room.reduced) {
            new.roll(&old.text, room);
        }
        Rc::clone(slot.insert(Rc::new(new)))
    }

    /// 오른쪽 끝을 맞춰 `old`와 견준다.
    fn roll(&mut self, old: &str, room: &mut Room) {
        let old: Vec<char> = old.chars().rev().collect();
        let mut widths = Vec::new();
        room.ruler.widths(&self.letters, self.face, &mut widths);
        let count = self.text.chars().count();
        let (mut at, mut x) = (0, 0.0);
        for (i, letter) in self.text.chars().enumerate() {
            let range = at..at + letter.len_utf16();
            let width: f32 = widths[range.clone()].iter().sum();
            let before = old.get(count - 1 - i).copied();
            let start = room.now + START + LETTER_STEP * i as u32;
            let goes = before.filter(|&before| before != letter).map(|before| {
                let line = room.line(before.encode_utf8(&mut [0; 4]), self.face);
                let moves = [(0.0, -RISE, Way::Spring(SNAP)), (1.0, 0.0, Way::Ease(FADE_OUT))];
                let moves = moves.map(|(from, to, way)| Track::new(from, to, way, start));
                Gone { letters: line.letters, x: x + width - line.width, moves }
            });
            let comes = (before != Some(letter)).then(|| {
                let moves = [(RISE, 0.0, Way::Spring(SNAP)), (0.0, 1.0, Way::Ease(FADE_IN))];
                moves.map(|(from, to, way)| Track::new(from, to, way, start))
            });
            self.cells.push(Cell { range, x, comes, goes });
            (at, x) = (at + letter.len_utf16(), x + width);
        }
        self.end = self.tracks().map(Track::end).max().unwrap_or_default();
    }

    fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.cells.iter().flat_map(|cell| {
            let goes = cell.goes.as_ref().map(|gone| &gone.moves);
            cell.comes.iter().chain(goes).flatten()
        })
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn height(&self) -> f32 {
        self.metrics.line
    }

    /// 왼쪽 위가 `at`에 오게 놓는다.
    pub fn place(self: Rc<Self>, id: Id, at: (f32, f32)) -> Item {
        let rect = Rect::new(at.0, at.1, self.width, self.metrics.line);
        // 스프링이 지나치는 만큼 넉넉히 둔다.
        let bleed = (self.metrics.em * RISE * 1.5).ceil();
        Item { bleed, ..Item::new(id, rect, Look::Live(self)) }
    }
}

impl Live for Rolling {
    fn version(&self) -> u64 {
        self.version
    }

    fn next(&self, now: Time) -> Next {
        next(self.tracks(), now)
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let (face, color, baseline) = (self.face, self.color, self.metrics.baseline);
        if now >= self.end {
            painter.glyphs(&self.letters, 0..self.letters.units().len(), 0.0, baseline, face, color);
            return;
        }
        let mut letter = |letters: &Letters, range: Range<usize>, x: f32, moves: Option<&[Track; 2]>| {
            let [y, alpha] = moves.map_or([0.0, 1.0], |moves| [0, 1].map(|i| moves[i].at(now).at));
            if alpha <= 0.0 {
                return;
            }
            let pose = Pose { y: y * self.metrics.em, alpha, ..Pose::default() };
            painter.posed(pose, None, &mut |painter| {
                painter.glyphs(letters, range.clone(), x, baseline, face, color);
            });
        };
        for cell in &self.cells {
            if let Some(gone) = &cell.goes {
                letter(&gone.letters, 0..gone.letters.units().len(), gone.x, Some(&gone.moves));
            }
            letter(&self.letters, cell.range.clone(), cell.x, cell.comes.as_ref());
        }
    }
}

/// 날마다 하나씩 세우는 막대.
#[derive(Clone)]
pub struct Bars {
    /// 막대의 높이(dp).
    heights: [Track; DAYS],
    width: f32,
    density: f32,
    colors: Colors,
    version: u64,
}

impl Bars {
    /// 막대 하나의 폭과, 다음 막대까지의 거리.
    pub fn columns(width: f32, room: &Room) -> (f32, f32) {
        let gap = room.dp(GAP);
        let column = (width - gap * (DAYS - 1) as f32) / DAYS as f32;
        (column, column + gap)
    }

    /// `slot`에 있는 높이에서 `parts`(0~1)로 움직인다. 비어 있으면 바닥에서 자란다.
    pub fn show(
        slot: &mut Option<Rc<Self>>,
        parts: [f32; DAYS],
        id: Id,
        (left, top, width): (f32, f32, f32),
        room: &Room,
    ) -> Item {
        let (density, colors) = (room.density, room.colors);
        let mut new = slot.as_deref().cloned().unwrap_or_else(|| Self {
            heights: array::from_fn(|_| Track::rest(0.0)),
            width,
            density,
            colors,
            version: 0,
        });
        let mut changed = slot.is_none() || (new.width, new.density, new.colors) != (width, density, colors);
        (new.width, new.density, new.colors) = (width, density, colors);
        for (i, (height, part)) in new.heights.iter_mut().zip(parts).enumerate() {
            let to = NO_BAR + BAR * part;
            if height.target() == to {
                continue;
            }
            changed = true;
            if room.reduced {
                *height = Track::rest(to);
            } else {
                height.go(to, Way::Spring(SNAP), room.now + START + BAR_STEP * i as u32, room.now);
            }
        }
        if changed {
            new.version += 1;
            *slot = Some(Rc::new(new));
        }
        let rect = Rect::new(left, top, width, room.dp(BAR + NO_BAR));
        let look = slot.as_ref().map_or_else(Look::none, |bars| Look::Live(Rc::clone(bars) as Rc<dyn Live>));
        // 스프링이 가장 큰 높이를 지나친다.
        Item { bleed: room.dp(BAR / 4.0), enter: Enter::Fade, ..Item::new(id, rect, look) }
    }
}

impl Live for Bars {
    fn version(&self) -> u64 {
        self.version
    }

    fn next(&self, now: Time) -> Next {
        next(self.heights.iter(), now)
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let gap = GAP * self.density;
        let (column, bottom) = ((self.width - gap * (DAYS - 1) as f32) / DAYS as f32, (BAR + NO_BAR) * self.density);
        for (i, height) in self.heights.iter().enumerate() {
            let height = height.at(now).at.max(0.0) * self.density;
            let color = if i + STRONG >= DAYS { self.colors.ink } else { self.colors.fill };
            let rect = Rect::new((column + gap) * i as f32, bottom - height, column, height);
            painter.fill(rect, (RADIUS * self.density).min(height / 2.0).min(column / 2.0), color);
        }
    }
}
