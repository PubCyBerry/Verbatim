//! 층에 적어 둔 것을 Direct2D로 그린다.

use std::{collections::HashMap, f32::consts::PI, mem::ManuallyDrop, ops::Range};

use verbatim_core::paint::{Color, Face, Icon, LayerId, Letters, Painter, Pose, Rect, Shadow, Step, Tint};
use windows::{
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::{
            DWRITE_COLOR_F, DWRITE_COLOR_GLYPH_RUN, DWRITE_GLYPH_RUN, DWRITE_MEASURING_MODE_NATURAL,
            IDWriteColorGlyphRunEnumerator, IDWriteFactory2,
        },
    },
    core::{Error, Interface, Result},
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::{
    canvas::Kept,
    fonts::{FieldFont, Font, Fonts},
    gpu::Gpu,
};

/// 색 글꼴의 색 번호가 이 값이면 글의 색으로 그린다.
const OWN_COLOR: u16 = 0xffff;
/// 화면보다 넉넉히 먼 곳.
const FAR: f32 = 1.0e6;

/// 그릴 때마다 다시 쓰는 것.
pub(crate) struct Tools {
    pub gpu: Gpu,
    /// 1 dp의 px.
    pub density: f32,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle1,
    shadow: ID2D1Effect,
    icons: Vec<(Icon, ID2D1PathGeometry1)>,
}

impl Tools {
    pub fn new(gpu: Gpu, density: f32) -> Result<Self> {
        let kind = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        };
        // SAFETY: 넘긴 값은 부르는 동안 살아 있고, 받은 것은 참조를 세는 COM 객체다.
        let (brush, round, shadow) = unsafe {
            (
                gpu.context.CreateSolidColorBrush(&tone(Color(0)), None)?,
                gpu.factory.CreateStrokeStyle(&kind, None)?,
                gpu.context.CreateEffect(&CLSID_D2D1Shadow)?,
            )
        };
        Ok(Self { gpu, density, brush, round, shadow, icons: Vec::new() })
    }

    fn icon(&mut self, icon: Icon) -> Result<ID2D1PathGeometry1> {
        if let Some((_, known)) = self.icons.iter().find(|(known, _)| *known == icon) {
            return Ok(known.clone());
        }
        // SAFETY: 받은 것은 참조를 세는 COM 객체다. 시작한 선은 다음 선을 시작하거나 닫기 전에 끝낸다.
        let shape = unsafe {
            let shape = self.gpu.factory.CreatePathGeometry()?;
            let sink = shape.Open()?;
            let mut open = false;
            for step in icon.steps() {
                match *step {
                    Step::Move(x, y) => {
                        if std::mem::replace(&mut open, true) {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(point(x, y), D2D1_FIGURE_BEGIN_HOLLOW);
                    }
                    Step::Line(x, y) => sink.AddLine(point(x, y)),
                    Step::Curve([a, b, c, d, e, f]) => {
                        let bezier =
                            D2D1_BEZIER_SEGMENT { point1: point(a, b), point2: point(c, d), point3: point(e, f) };
                        sink.AddBezier(&bezier);
                    }
                    Step::Close => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            shape
        };
        self.icons.push((icon, shape.clone()));
        Ok(shape)
    }
}

/// 층들을 그리는 것. [`Painter`]의 함수는 오류를 돌려줄 수 없어 처음 난 것을 적어 둔다.
pub struct Pen<'a> {
    context: ID2D1DeviceContext,
    tools: &'a mut Tools,
    fonts: &'a mut Fonts,
    layers: &'a HashMap<LayerId, Kept>,
    /// 지금 그리는 것의 크기와 자리.
    at: (f32, f32, f32),
    failed: Option<Error>,
}

impl<'a> Pen<'a> {
    pub(crate) fn draw(
        tools: &'a mut Tools,
        fonts: &'a mut Fonts,
        layers: &'a HashMap<LayerId, Kept>,
        target: &ID2D1Bitmap1,
        background: Color,
        draw: impl FnOnce(&mut Self),
    ) -> Result<()> {
        let context = tools.gpu.context.clone();
        let mut pen = Self { context: context.clone(), tools, fonts, layers, at: (1.0, 0.0, 0.0), failed: None };
        // SAFETY: `BeginDraw`와 `EndDraw`가 짝을 이루고, 그 사이에 넣은 자르기와 층은 `group`이 모두 뺀다.
        unsafe {
            context.SetTarget(target);
            context.BeginDraw();
            // 색이 있는 테두리가 생기는 ClearType은 흐려지는 층의 글과 섞이면 달라 보인다.
            context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            pen.apply();
            context.Clear(Some(&tone(background)));
            draw(&mut pen);
            let ended = context.EndDraw(None, None);
            context.SetTarget(None);
            ended?;
        }
        pen.failed.map_or(Ok(()), Err)
    }

    fn apply(&self) {
        let (scale, x, y) = self.at;
        let transform = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: x, M32: y };
        // SAFETY: 넘긴 값은 부르는 동안 살아 있다.
        unsafe { self.context.SetTransform(&transform) };
    }

    fn note<T>(&mut self, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.failed.get_or_insert(error);
                None
            }
        }
    }

    fn brush(&self, color: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: 넘긴 값은 부르는 동안 살아 있다.
        unsafe { self.tools.brush.SetColor(&tone(color)) };
        &self.tools.brush
    }

    /// `draw`가 그린 것에 `pose`를 적용한다. 흐리게 할 때는 따로 그린 뒤 한 번에 얹어, 겹친 것이 비쳐 보이지 않게 한다. `room`은
    /// `draw`가 그리는 자리다.
    fn group(&mut self, pose: Pose, clip: Option<Rect>, room: Option<Rect>, draw: &mut dyn FnMut(&mut Self)) {
        let (outer, (scale, x, y)) = (self.at, self.at);
        let context = self.context.clone();
        let faint = pose.alpha < 1.0;
        // SAFETY: 넣은 자르기와 층은 이 함수의 끝에서 거꾸로 뺀다.
        unsafe {
            if let Some(rect) = clip {
                context.PushAxisAlignedClip(&edges(rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
            let shift = |by: f32, pivot: f32| by + pivot * (1.0 - pose.scale);
            self.at =
                (scale * pose.scale, x + scale * shift(pose.x, pose.pivot.0), y + scale * shift(pose.y, pose.pivot.1));
            self.apply();
            if faint {
                let sheet = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: edges(room.unwrap_or(Rect::new(-FAR, -FAR, 2.0 * FAR, 2.0 * FAR))),
                    geometricMask: ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: pose.alpha,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                context.PushLayer(&sheet, None);
            }
            draw(self);
            if faint {
                context.PopLayer();
            }
            if clip.is_some() {
                context.PopAxisAlignedClip();
            }
        }
        self.at = outer;
        self.apply();
    }

    /// 그림자. 면의 모양을 따로 그려 흐린다.
    fn shadow(&self, rect: Rect, radius: f32, shadow: Shadow) -> Result<()> {
        let Tools { gpu, brush, shadow: effect, density, .. } = &*self.tools;
        let D2D1_COLOR_F { r, g, b, a } = tone(shadow.color);
        let color: Vec<u8> = [r, g, b, a].into_iter().flat_map(f32::to_ne_bytes).collect();
        // CSS의 흐린 폭은 표준 편차의 두 배다.
        let blur = (shadow.blur * density / 2.0).to_ne_bytes();
        let drop = Vector2 { X: 0.0, Y: shadow.drop * density };
        // SAFETY: 받은 것은 참조를 세는 COM 객체이고, 넘긴 값은 부르는 동안 살아 있다. 모양은 다른 context에 그려, 그리던 것을
        // 멈추지 않는다.
        unsafe {
            let shape = gpu.aside.CreateCommandList()?;
            gpu.aside.SetTarget(&shape);
            gpu.aside.BeginDraw();
            brush.SetColor(&tone(Color(0xff00_0000)));
            gpu.aside.FillRoundedRectangle(&rounded(rect, radius), brush);
            let ended = gpu.aside.EndDraw(None, None);
            gpu.aside.SetTarget(None);
            ended?;
            shape.Close()?;
            effect.SetInput(0, &shape, true);
            let deviation = D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32;
            effect.SetValue(deviation, D2D1_PROPERTY_TYPE_FLOAT, &blur)?;
            effect.SetValue(D2D1_SHADOW_PROP_COLOR.0 as u32, D2D1_PROPERTY_TYPE_VECTOR4, &color)?;
            let (smooth, over) = (D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            self.context.DrawImage(&effect.GetOutput()?, Some(&drop), None, smooth, over);
            effect.SetInput(0, None, true);
        }
        Ok(())
    }

    /// 글리프들을 그린다. 이모지처럼 색이 있는 글리프는 색마다 나눠 그린다.
    fn run(&mut self, run: &DWRITE_GLYPH_RUN, origin: Vector2, color: Color) {
        if let Some(layers) = colored(&self.fonts.factory, run, origin) {
            let drawn = self.layered(&layers, color);
            self.note(drawn);
            return;
        }
        // SAFETY: 글리프의 배열은 부르는 동안 살아 있다.
        unsafe { self.context.DrawGlyphRun(origin, run, None, self.brush(color), DWRITE_MEASURING_MODE_NATURAL) };
    }

    fn layered(&self, layers: &IDWriteColorGlyphRunEnumerator, color: Color) -> Result<()> {
        // SAFETY: `GetCurrentRun`이 준 것은 다음 `MoveNext`까지 살아 있다.
        unsafe {
            while layers.MoveNext()?.as_bool() {
                let DWRITE_COLOR_GLYPH_RUN {
                    glyphRun, baselineOriginX, baselineOriginY, runColor, paletteIndex, ..
                } = &*layers.GetCurrentRun()?;
                let brush = self.brush(color);
                if *paletteIndex != OWN_COLOR {
                    let DWRITE_COLOR_F { r, g, b, a } = *runColor;
                    brush.SetColor(&D2D1_COLOR_F { r, g, b, a: a * tone(color).a });
                }
                let origin = point(*baselineOriginX, *baselineOriginY);
                self.context.DrawGlyphRun(origin, glyphRun, None, brush, DWRITE_MEASURING_MODE_NATURAL);
            }
        }
        Ok(())
    }

    fn lines(&mut self, text: &Letters, width: f32, at: (f32, f32), face: Face, tints: &[Tint]) -> Result<()> {
        let layout = self.fonts.lines(text, width, face)?;
        // SAFETY: 넘긴 값은 부르는 동안 살아 있고, 받은 것은 참조를 세는 COM 객체다.
        unsafe {
            Fonts::tint(&layout, tints, |tint| self.context.CreateSolidColorBrush(&tone(tint.color), None)?.cast())?;
            let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            self.context.DrawTextLayout(point(at.0, at.1), &layout, self.brush(Color(0xff00_0000)), options);
        }
        Ok(())
    }

    /// 다른 앱의 칸의 글꼴로 한 줄을 그린다. 자리는 [`Fonts::extent`]로 잰다.
    pub fn field_text(&mut self, text: &Letters, left: f32, baseline: f32, field: &FieldFont, color: Color) {
        let font = self.fonts.field(field);
        if let Some(font) = self.note(font) {
            self.line(text, 0..text.units().len(), (left, baseline), &font, color);
        }
    }

    fn line(
        &mut self,
        text: &Letters,
        range: Range<usize>,
        (mut left, baseline): (f32, f32),
        font: &Font,
        color: Color,
    ) {
        let pieces = self.fonts.pieces(text, font);
        let Some(pieces) = self.note(pieces) else { return };
        for run in text.runs(range) {
            let mut found: Vec<_> = pieces.iter().filter(|piece| !piece.shared(&run.range).is_empty()).collect();
            if run.backwards {
                found.reverse();
            }
            for piece in found {
                piece.draw(piece.shared(&run.range), |glyphs, width| {
                    // 오른쪽에서 왼쪽으로 쓰는 글리프는 오른쪽 끝에서 시작한다.
                    let start = if piece.backwards() { left + width } else { left };
                    self.run(glyphs, point(start, baseline), color);
                    left += width;
                });
            }
        }
    }

    fn gradient(&self, line: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, colors: [Color; 2]) -> Result<ID2D1Brush> {
        let [from, to] = colors.map(tone);
        let stops =
            [D2D1_GRADIENT_STOP { position: 0.0, color: from }, D2D1_GRADIENT_STOP { position: 1.0, color: to }];
        let target: ID2D1RenderTarget = self.context.cast()?;
        // SAFETY: 넘긴 값은 부르는 동안 살아 있고, 받은 것은 참조를 세는 COM 객체다.
        unsafe {
            let stops = target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            target.CreateLinearGradientBrush(&line, None, &stops)?.cast()
        }
    }
}

impl Painter for Pen<'_> {
    fn fill(&mut self, rect: Rect, radius: f32, color: Color) {
        let brush = self.brush(color);
        // SAFETY: 넘긴 값은 부르는 동안 살아 있다.
        unsafe {
            if radius > 0.0 {
                self.context.FillRoundedRectangle(&rounded(rect, radius), brush);
            } else {
                self.context.FillRectangle(&edges(rect), brush);
            }
        }
    }

    fn raised(&mut self, rect: Rect, radius: f32, color: Color, shadow: Shadow) {
        let drawn = self.shadow(rect, radius, shadow);
        self.note(drawn);
        self.fill(rect, radius, color);
        if shadow.edge.0 >> 24 != 0 {
            let line = self.tools.density;
            let shape = rounded(rect.inset(line / 2.0), radius - line / 2.0);
            // SAFETY: 넘긴 값은 부르는 동안 살아 있다.
            unsafe { self.context.DrawRoundedRectangle(&shape, self.brush(shadow.edge), line, None) };
        }
    }

    fn shade(&mut self, rect: Rect, across: bool, from: Color, to: Color) {
        let D2D_RECT_F { left, top, right, bottom } = edges(rect);
        let end = if across { point(right, top) } else { point(left, bottom) };
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: point(left, top), endPoint: end };
        let brush = self.gradient(line, [from, to]);
        if let Some(brush) = self.note(brush) {
            // SAFETY: 넘긴 값은 부르는 동안 살아 있다.
            unsafe { self.context.FillRectangle(&edges(rect), &brush) };
        }
    }

    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, turn: f32, color: Color) {
        let shape = self.tools.icon(icon);
        let Some(shape) = self.note(shape) else { return };
        let (scale, x, y) = self.at;
        let (sin, cos) = (turn * PI / 180.0).sin_cos();
        let (long, half) = (scale * size / Icon::BOX, Icon::BOX / 2.0);
        let (a, b) = (cos * long, sin * long);
        let place = Matrix3x2 {
            M11: a,
            M12: b,
            M21: -b,
            M22: a,
            M31: x + scale * center.0 - half * (a - b),
            M32: y + scale * center.1 - half * (a + b),
        };
        // 24 dp에서 1.8, 18 dp에서 2. `ui/style.css`의 `.icon`과 같다.
        let small = ((Icon::BOX - size / self.tools.density) / 6.0).clamp(0.0, 1.0);
        let width = Icon::STROKE + 0.2 * small;
        // SAFETY: 넘긴 값은 부르는 동안 살아 있다.
        unsafe {
            self.context.SetTransform(&place);
            self.context.DrawGeometry(&shape, self.brush(color), width, &self.tools.round);
        }
        self.apply();
    }

    fn glyphs(&mut self, text: &Letters, range: Range<usize>, left: f32, baseline: f32, face: Face, color: Color) {
        let font = self.fonts.font(face);
        if let Some(font) = self.note(font) {
            self.line(text, range, (left, baseline), &font, color);
        }
    }

    fn block(&mut self, text: &Letters, width: f32, at: (f32, f32), face: Face, tints: &[Tint]) {
        let drawn = self.lines(text, width, at, face, tints);
        self.note(drawn);
    }

    fn posed(&mut self, pose: Pose, clip: Option<Rect>, draw: &mut dyn FnMut(&mut dyn Painter)) {
        if pose.alpha > 0.0 {
            self.group(pose, clip, None, &mut |pen| draw(pen));
        }
    }

    fn layer(&mut self, id: LayerId) {
        let layers = self.layers;
        let Some(kept) = layers.get(&id).filter(|kept| kept.pose.alpha > 0.0) else { return };
        let Some(marks) = &kept.marks else { return };
        let room = Rect::new(0.0, 0.0, kept.size.0, kept.size.1).inset(-kept.bleed);
        self.group(kept.pose, None, Some(room), &mut |pen| {
            pen.group(Pose::default(), Some(room), None, &mut |pen| marks.iter().for_each(|mark| mark.draw(pen)));
        });
    }
}

/// 색이 있는 글리프면 색마다 나눈 것.
fn colored(
    factory: &IDWriteFactory2,
    run: &DWRITE_GLYPH_RUN,
    origin: Vector2,
) -> Option<IDWriteColorGlyphRunEnumerator> {
    let mode = DWRITE_MEASURING_MODE_NATURAL;
    // SAFETY: 글리프의 배열은 부르는 동안 살아 있다. 색이 없으면 오류를 돌려준다.
    unsafe { factory.TranslateColorGlyphRun(origin.X, origin.Y, run, None, mode, None, 0).ok() }
}

fn tone(Color(color): Color) -> D2D1_COLOR_F {
    let [a, r, g, b] = color.to_be_bytes().map(|part| f32::from(part) / 255.0);
    D2D1_COLOR_F { r, g, b, a }
}

fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn edges(rect: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: rect.x, top: rect.y, right: rect.x + rect.w, bottom: rect.y + rect.h }
}

fn rounded(rect: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    let radius = radius.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
    D2D1_ROUNDED_RECT { rect: edges(rect), radiusX: radius, radiusY: radius }
}
