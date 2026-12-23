//! 그림을 적어 둔 것. 적어 두면 달라졌는지 견주고, 나중에 그리고, 시험에서 읽을 수 있다.

use std::ops::Range;

use verbatim_core::paint::{Color, Face, Icon, LayerId, Letters, Painter, Pose, Rect, Shadow, Tint};

/// [`Painter`]의 함수를 한 번 부른 것.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Fill { rect: Rect, radius: f32, color: Color },
    Raised { rect: Rect, radius: f32, color: Color, shadow: Shadow },
    Shade { rect: Rect, across: bool, from: Color, to: Color },
    Icon { icon: Icon, center: (f32, f32), size: f32, turn: f32, color: Color },
    Glyphs { text: Letters, range: Range<usize>, left: f32, baseline: f32, face: Face, color: Color },
    Block { text: Letters, width: f32, at: (f32, f32), face: Face, tints: Vec<Tint> },
    Posed { pose: Pose, clip: Option<Rect>, marks: Vec<Mark> },
    Layer(LayerId),
}

impl Mark {
    pub fn draw(&self, painter: &mut dyn Painter) {
        match self {
            &Self::Fill { rect, radius, color } => painter.fill(rect, radius, color),
            &Self::Raised { rect, radius, color, shadow } => painter.raised(rect, radius, color, shadow),
            &Self::Shade { rect, across, from, to } => painter.shade(rect, across, from, to),
            &Self::Icon { icon, center, size, turn, color } => painter.icon(icon, center, size, turn, color),
            Self::Glyphs { text, range, left, baseline, face, color } => {
                painter.glyphs(text, range.clone(), *left, *baseline, *face, *color);
            }
            Self::Block { text, width, at, face, tints } => painter.block(text, *width, *at, *face, tints),
            Self::Posed { pose, clip, marks } => {
                painter.posed(*pose, *clip, &mut |painter| marks.iter().for_each(|mark| mark.draw(painter)));
            }
            Self::Layer(id) => painter.layer(*id),
        }
    }
}

/// `draw`가 그린 것을 적는다.
pub fn record(draw: impl FnOnce(&mut dyn Painter)) -> Vec<Mark> {
    let mut marks = Recorder::default();
    draw(&mut marks);
    marks.0
}

#[derive(Default)]
struct Recorder(Vec<Mark>);

impl Painter for Recorder {
    fn fill(&mut self, rect: Rect, radius: f32, color: Color) {
        self.0.push(Mark::Fill { rect, radius, color });
    }

    fn raised(&mut self, rect: Rect, radius: f32, color: Color, shadow: Shadow) {
        self.0.push(Mark::Raised { rect, radius, color, shadow });
    }

    fn shade(&mut self, rect: Rect, across: bool, from: Color, to: Color) {
        self.0.push(Mark::Shade { rect, across, from, to });
    }

    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, turn: f32, color: Color) {
        self.0.push(Mark::Icon { icon, center, size, turn, color });
    }

    fn glyphs(&mut self, text: &Letters, range: Range<usize>, left: f32, baseline: f32, face: Face, color: Color) {
        self.0.push(Mark::Glyphs { text: text.clone(), range, left, baseline, face, color });
    }

    fn block(&mut self, text: &Letters, width: f32, at: (f32, f32), face: Face, tints: &[Tint]) {
        self.0.push(Mark::Block { text: text.clone(), width, at, face, tints: tints.to_vec() });
    }

    fn posed(&mut self, pose: Pose, clip: Option<Rect>, draw: &mut dyn FnMut(&mut dyn Painter)) {
        self.0.push(Mark::Posed { pose, clip, marks: record(|painter| draw(painter)) });
    }

    fn layer(&mut self, id: LayerId) {
        self.0.push(Mark::Layer(id));
    }
}
