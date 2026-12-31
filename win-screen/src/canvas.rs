//! 화면이 그리는 것을 층마다 적어 두었다가([`Mark`]) 프레임마다 한꺼번에 그린다.

use std::{collections::HashMap, ops::Range};

use verbatim_core::paint::{Bounds, Color, Face, LayerId, Letter, Letters, Metrics, Painter, Pose, Ruler, Spot};
use verbatim_screen::{Mark, ROOT, Stage, record};
use windows::{Win32::Graphics::Direct2D::ID2D1Bitmap1, core::Result};

use crate::{
    fonts::Fonts,
    gpu::{Gpu, Sheet},
    pen::{Pen, Tools},
};

/// 층 하나.
#[derive(Default)]
pub(crate) struct Kept {
    pub size: (f32, f32),
    pub bleed: f32,
    /// 그린 것. 아직 그리지 않았으면 `None`.
    pub marks: Option<Vec<Mark>>,
    pub pose: Pose,
}

/// 화면이 그리는 곳. 만든 스레드에서만 쓴다.
pub struct Canvas {
    fonts: Fonts,
    tools: Tools,
    layers: HashMap<LayerId, Kept>,
}

const MEASURED: &str = "DirectWrite can measure text";

impl Canvas {
    /// `family`는 글꼴의 이름, `density`는 1 dp의 px, `text`는 글자 크기 설정이다.
    pub fn new(gpu: Gpu, family: &str, density: f32, text: f32) -> Result<Self> {
        Ok(Self {
            fonts: Fonts::new(family, density * text)?,
            tools: Tools::new(gpu, density)?,
            layers: HashMap::new(),
        })
    }

    pub fn gpu(&self) -> &Gpu {
        &self.tools.gpu
    }

    /// 화면의 배율이나 글자 크기 설정이 바뀌었다.
    pub fn rescale(&mut self, density: f32, text: f32) {
        self.fonts.resize(density * text);
        self.tools.density = density;
    }

    /// 놓인 층을 모두 `sheet`에 그린다.
    pub fn show(&mut self, sheet: &Sheet, background: Color) -> Result<()> {
        self.paint(&sheet.bitmap, background)
    }

    pub(crate) fn paint(&mut self, target: &ID2D1Bitmap1, background: Color) -> Result<()> {
        self.fonts.turn();
        Pen::draw(&mut self.tools, &mut self.fonts, &self.layers, target, background, |pen| pen.layer(ROOT))
    }
}

impl Ruler for Canvas {
    fn metrics(&mut self, face: Face) -> Metrics {
        self.fonts.metrics(face).expect(MEASURED)
    }

    fn widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>) {
        self.fonts.widths(text, face, out).expect(MEASURED);
    }

    fn block(&mut self, text: &Letters, width: f32, face: Face) -> Bounds {
        self.fonts.bounds(text, width, face).expect(MEASURED)
    }

    fn block_letter(&mut self, text: &Letters, width: f32, face: Face, at: (f32, f32)) -> Letter {
        self.fonts.letter(text, width, face, at).expect(MEASURED)
    }

    fn block_spots(&mut self, text: &Letters, width: f32, face: Face, range: Range<usize>, out: &mut Vec<Spot>) {
        self.fonts.spots(text, width, face, range, out).expect(MEASURED);
    }
}

impl Stage for Canvas {
    fn draw(&mut self, id: LayerId, size: (f32, f32), bleed: f32, draw: &mut dyn FnMut(&mut dyn Painter)) {
        let marks = record(|painter| draw(painter));
        let kept = self.layers.entry(id).or_default();
        (kept.size, kept.bleed, kept.marks) = (size, bleed, Some(marks));
    }

    fn place(&mut self, id: LayerId, pose: Pose) {
        self.layers.entry(id).or_default().pose = pose;
    }

    // 프레임마다 처음부터 그리므로 합쳐 둘 것이 없다.
    fn flatten(&mut self, _: LayerId, _: bool) {}

    fn holds(&mut self, id: LayerId) -> bool {
        self.layers.get(&id).is_some_and(|kept| kept.marks.is_some())
    }

    fn remove(&mut self, id: LayerId) {
        self.layers.remove(&id);
    }
}
