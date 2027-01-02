//! 글꼴과 글자의 폭. 재는 것과 그리는 것이 같은 글리프를 쓴다.
//!
//! DirectWrite가 고른 글리프를 글마다 한 번 받아 둔다. 글의 일부만 그려도 글자의 모양과 폭이 달라지지 않는다.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    mem::ManuallyDrop,
    ops::Range,
    rc::Rc,
};

use verbatim_core::{
    font::{FAMILY, FILE},
    paint::{Bounds, Face, Han, Letter, Letters, Metrics, Rect, Ruler, Spot, Tint},
    tokens::MIDDLE,
};
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{BOOL, HSTRING, IUnknown, Interface, Ref, Result, implement, w},
};

/// 오래 쓰지 않은 글을 버리기 시작하는 수와, 쓰지 않은 프레임의 수.
const MOST: usize = 512;
const UNUSED: u64 = 240;
/// 기억해 두는 다른 앱의 글꼴의 수.
const FIELDS: usize = 8;
/// 줄을 나누지 않는 글의 폭.
const ENDLESS: f32 = 1.0e6;

/// 앱의 글꼴. 앱에 담은 것을 읽지 못하면 어느 Windows에나 있는 맑은 고딕을 쓴다.
pub fn family() -> &'static str {
    if bundled().is_ok() { FAMILY } else { "Malgun Gothic" }
}

/// 앱에 담은 글꼴만 있는 모음. 설치하지 않고 이 앱에서만 쓴다.
fn bundled() -> Result<IDWriteFontCollection> {
    thread_local! {
        static FONTS: OnceCell<IDWriteFontCollection> = const { OnceCell::new() };
    }
    FONTS.with(|known| {
        if let Some(fonts) = known.get() {
            return Ok(fonts.clone());
        }
        // SAFETY: 글꼴 파일은 프로세스가 끝날 때까지 그 자리에 있고, 받은 것은 참조를 세는 COM 객체다.
        let fonts = unsafe {
            let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let loader = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&loader)?;
            // 파일의 주인을 넘기지 않으면 DirectWrite가 파일을 통째로 베낀다.
            let file =
                loader.CreateInMemoryFontFileReference(&factory, FILE.as_ptr().cast(), FILE.len() as u32, &loader)?;
            let fonts = factory.CreateFontSetBuilder()?;
            fonts.AddFontFile(&file)?;
            factory.CreateFontCollectionFromFontSet(&fonts.CreateFontSet()?)?.cast()?
        };
        Ok(known.get_or_init(|| fonts).clone())
    })
}

/// 다른 앱의 입력란이 쓰는 글꼴. 그 칸의 글에 이어 적는 글에 쓴다.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldFont {
    pub family: String,
    /// 글자의 크기(px). 화면의 배율이 들어 있다.
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
}

/// 한 줄로 쓴 글이 차지하는 크기(px).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extent {
    /// 끝의 띄어쓰기까지 더한 폭.
    pub width: f32,
    pub height: f32,
    /// 줄의 위에서 글자의 밑선까지.
    pub baseline: f32,
}

pub(crate) struct Font {
    /// 글꼴마다 다른 번호.
    serial: u32,
    format: IDWriteTextFormat,
    /// 다른 앱의 글꼴이면 그 앱처럼 처음 값을 쓴다.
    typography: Option<IDWriteTypography>,
    spacing: f32,
    metrics: Metrics,
}

/// 글꼴과 방향이 같아 한 번에 그리는 글리프들.
pub(crate) struct Piece {
    face: IDWriteFontFace,
    em: f32,
    /// 글에서의 자리(UTF-16).
    range: Range<usize>,
    /// 글자마다 그 글자의 첫 글리프.
    clusters: Vec<u16>,
    glyphs: Vec<u16>,
    advances: Vec<f32>,
    offsets: Vec<DWRITE_GLYPH_OFFSET>,
    level: u32,
}

impl Piece {
    /// `range`의 글자가 쓰는 글리프.
    fn glyphs(&self, range: Range<usize>) -> Range<usize> {
        let at = |unit: usize| {
            self.clusters.get(unit - self.range.start).map_or(self.glyphs.len(), |glyph| usize::from(*glyph))
        };
        at(range.start)..at(range.end)
    }

    /// 이 조각에서 `range`와 겹치는 글자. 겹치지 않으면 비어 있다.
    pub fn shared(&self, range: &Range<usize>) -> Range<usize> {
        range.start.max(self.range.start)..range.end.min(self.range.end)
    }

    /// `part`의 글자를 그릴 글리프들과 그 폭을 `draw`에 넘긴다. `part`는 이 조각의 안에 있어야 한다.
    pub fn draw(&self, part: Range<usize>, draw: impl FnOnce(&DWRITE_GLYPH_RUN, f32)) {
        let glyphs = self.glyphs(part);
        let advances = &self.advances[glyphs.clone()];
        let mut run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(self.face.clone())),
            fontEmSize: self.em,
            glyphCount: glyphs.len() as u32,
            glyphIndices: self.glyphs[glyphs.clone()].as_ptr(),
            glyphAdvances: advances.as_ptr(),
            glyphOffsets: self.offsets[glyphs].as_ptr(),
            isSideways: false.into(),
            bidiLevel: self.level,
        };
        draw(&run, advances.iter().sum());
        // SAFETY: 위에서 넣은 글꼴을 한 번만 놓고, 뒤에 `run`을 쓰지 않는다.
        unsafe { ManuallyDrop::drop(&mut run.fontFace) };
    }

    pub fn backwards(&self) -> bool {
        self.level % 2 == 1
    }
}

struct Kept<T> {
    value: T,
    used: u64,
}

/// 글을 재고 그릴 글리프를 고르는 것.
pub struct Fonts {
    pub(crate) factory: IDWriteFactory2,
    family: HSTRING,
    /// `family`를 찾는 곳. 없으면 시스템의 글꼴에서 찾는다.
    collection: Option<IDWriteFontCollection>,
    /// 1 sp의 px.
    scale: f32,
    generation: u32,
    fonts: HashMap<Face, Rc<Font>>,
    fields: Vec<(FieldFont, Rc<Font>)>,
    last_serial: u32,
    /// 글과 글꼴의 번호로 찾는다.
    pieces: HashMap<(u64, u32), Kept<Rc<[Piece]>>>,
    /// 폭은 소수점 아래까지 견준다.
    blocks: HashMap<(u64, u32, Face), Kept<IDWriteTextLayout>>,
    turn: u64,
}

impl Fonts {
    pub fn new(family: &str, scale: f32) -> Result<Self> {
        Ok(Self {
            // SAFETY: 받은 것은 참조를 세는 COM 객체다.
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? },
            family: family.into(),
            collection: if family == FAMILY { Some(bundled()?) } else { None },
            scale,
            generation: 0,
            fonts: HashMap::new(),
            fields: Vec::new(),
            last_serial: 0,
            pieces: HashMap::new(),
            blocks: HashMap::new(),
            turn: 0,
        })
    }

    pub(crate) fn resize(&mut self, scale: f32) {
        if self.scale != scale {
            self.scale = scale;
            self.generation += 1;
            self.fonts.clear();
            self.pieces.clear();
            self.blocks.clear();
        }
    }

    /// 프레임을 새로 시작한다. 오래 쓰지 않은 글을 버린다.
    pub(crate) fn turn(&mut self) {
        self.turn += 1;
        let old = self.turn.saturating_sub(UNUSED);
        if self.pieces.len() > MOST {
            self.pieces.retain(|_, kept| kept.used >= old);
        }
        if self.blocks.len() > MOST / 8 {
            self.blocks.retain(|_, kept| kept.used >= old);
        }
    }

    pub(crate) fn font(&mut self, face: Face) -> Result<Rc<Font>> {
        if let Some(font) = self.fonts.get(&face) {
            return Ok(font.clone());
        }
        let kind = face.style.value();
        let metrics = Metrics { fonts: self.generation, ..sizes(face, self.scale) };
        let Metrics { em, line, .. } = metrics;
        let language = match face.han {
            Han::System | Han::Korean => w!("ko-KR"),
            Han::Japanese => w!("ja-JP"),
            Han::Chinese => w!("zh-CN"),
        };
        self.last_serial += 1;
        // SAFETY: 넘기는 글은 부르는 동안 살아 있고, 받은 것은 참조를 세는 COM 객체다.
        let font = unsafe {
            let weight = DWRITE_FONT_WEIGHT(face.weight().into());
            let (style, stretch) = (DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
            let fonts = self.collection.as_ref();
            let format = self.factory.CreateTextFormat(&self.family, fonts, weight, style, stretch, em, language)?;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, metrics.baseline)?;
            let typography = self.factory.CreateTypography()?;
            // 글자마다 잰 폭의 합과 한 줄로 그린 폭이 같아야 한다.
            let kerning = DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_KERNING, parameter: 0 };
            typography.AddFontFeature(kerning)?;
            if face.even_digits {
                let digits = DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 };
                typography.AddFontFeature(digits)?;
            }
            let typography = Some(typography);
            Rc::new(Font { serial: self.last_serial, format, typography, spacing: kind.spacing * em, metrics })
        };
        self.fonts.insert(face, font.clone());
        Ok(font)
    }

    /// 다른 앱의 칸이 쓰는 글꼴. 그 이름의 글꼴이 없으면 DirectWrite가 글자마다 다른 글꼴을 찾는다.
    pub(crate) fn field(&mut self, field: &FieldFont) -> Result<Rc<Font>> {
        if let Some((_, font)) = self.fields.iter().find(|(known, _)| known == field) {
            return Ok(font.clone());
        }
        // 칸을 옮겨 다닐 때마다 늘지 않게 한다.
        if self.fields.len() >= FIELDS {
            self.fields.remove(0);
        }
        self.last_serial += 1;
        let em = field.size.max(1.0);
        // SAFETY: 넘기는 글은 부르는 동안 살아 있고, 받은 것은 참조를 세는 COM 객체다.
        let format = unsafe {
            let (family, weight) =
                (HSTRING::from(&field.family), DWRITE_FONT_WEIGHT(field.weight.clamp(1, 950).into()));
            let style = if field.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
            self.factory.CreateTextFormat(&family, None, weight, style, DWRITE_FONT_STRETCH_NORMAL, em, w!("ko-KR"))?
        };
        // 줄의 높이는 글마다 다르므로 여기에서 정하지 않는다.
        let metrics = Metrics { em, line: em, baseline: em, fonts: self.generation };
        let font = Rc::new(Font { serial: self.last_serial, format, typography: None, spacing: 0.0, metrics });
        self.fields.push((field.clone(), font.clone()));
        Ok(font)
    }

    /// `field`의 글꼴로 한 줄로 쓴 글의 크기.
    pub fn extent(&mut self, text: &Letters, field: &FieldFont) -> Result<Extent> {
        let font = self.field(field)?;
        let layout = self.layout(text, ENDLESS, &font)?;
        let (mut size, mut line, mut count) = (DWRITE_TEXT_METRICS::default(), [DWRITE_LINE_METRICS::default()], 0);
        // SAFETY: 결과를 적을 자리는 부르는 동안 살아 있다.
        unsafe {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            layout.GetMetrics(&mut size)?;
            layout.GetLineMetrics(Some(&mut line), &mut count)?;
        }
        let [DWRITE_LINE_METRICS { height, baseline, .. }] = line;
        Ok(Extent { width: size.widthIncludingTrailingWhitespace, height, baseline })
    }

    fn layout(&self, text: &Letters, width: f32, font: &Font) -> Result<IDWriteTextLayout> {
        let all = span(0..text.units().len());
        // SAFETY: 글은 부르는 동안 살아 있고 DirectWrite가 베껴 간다.
        unsafe {
            let layout = self.factory.CreateTextLayout(text.units(), &font.format, width, ENDLESS)?;
            if let Some(typography) = &font.typography {
                layout.SetTypography(typography, all)?;
            }
            layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, font.spacing, 0.0, all)?;
            Ok(layout)
        }
    }

    fn face_metrics(&mut self, face: Face) -> Result<Metrics> {
        Ok(self.font(face)?.metrics)
    }

    /// 글을 그릴 글리프들. 글의 차례대로다.
    pub(crate) fn pieces(&mut self, text: &Letters, font: &Font) -> Result<Rc<[Piece]>> {
        let (key, used) = ((text.id(), font.serial), self.turn);
        if let Some(kept) = self.pieces.get_mut(&key) {
            kept.used = used;
            return Ok(kept.value.clone());
        }
        let layout = self.layout(text, ENDLESS, font)?;
        let found = Rc::new(RefCell::new(Vec::new()));
        let taker: IDWriteTextRenderer = Taker(found.clone()).into();
        // SAFETY: `taker`는 부르는 동안에만 불리고, 받은 것을 베껴 둔다.
        unsafe {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            layout.Draw(None, &taker, 0.0, 0.0)?;
        }
        let mut found = found.take();
        found.sort_by_key(|piece| piece.range.start);
        let value: Rc<[Piece]> = found.into();
        self.pieces.insert(key, Kept { value: value.clone(), used });
        Ok(value)
    }

    fn face_widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>) -> Result<()> {
        out.resize(text.units().len(), 0.0);
        let font = self.font(face)?;
        for piece in self.pieces(text, &font)?.iter() {
            let glyph = |unit: usize| piece.clusters[unit - piece.range.start];
            let mut start = piece.range.start;
            while start < piece.range.end {
                let end = (start + 1..piece.range.end).find(|unit| glyph(*unit) != glyph(start));
                let end = end.unwrap_or(piece.range.end);
                out[start] = piece.advances[piece.glyphs(start..end)].iter().sum();
                start = end;
            }
        }
        Ok(())
    }

    /// 시스템이 줄을 나눈 글.
    pub(crate) fn lines(&mut self, text: &Letters, width: f32, face: Face) -> Result<IDWriteTextLayout> {
        let (key, used) = ((text.id(), width.to_bits(), face), self.turn);
        if let Some(kept) = self.blocks.get_mut(&key) {
            kept.used = used;
            return Ok(kept.value.clone());
        }
        let font = self.font(face)?;
        let layout = self.layout(text, width.max(0.0), &font)?;
        if text.leftward() {
            // SAFETY: 이 스레드만 쓰는 객체의 값을 바꾼다.
            unsafe { layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)? };
        }
        self.blocks.insert(key, Kept { value: layout.clone(), used });
        Ok(layout)
    }

    /// 블록의 색과 취소선을 정한다. 색은 `brush`가 만든다.
    pub(crate) fn tint(
        layout: &IDWriteTextLayout,
        tints: &[Tint],
        brush: impl Fn(&Tint) -> Result<IUnknown>,
    ) -> Result<()> {
        for tint in tints {
            let range = span(tint.range.clone());
            // SAFETY: 이 스레드만 쓰는 객체의 값을 바꾼다.
            unsafe {
                layout.SetDrawingEffect(&brush(tint)?, range)?;
                layout.SetStrikethrough(tint.strike, range)?;
            }
        }
        Ok(())
    }

    fn bounds(&mut self, text: &Letters, width: f32, face: Face) -> Result<Bounds> {
        let layout = self.lines(text, width, face)?;
        let (mut size, mut hit) = (DWRITE_TEXT_METRICS::default(), DWRITE_HIT_TEST_METRICS::default());
        let mut end = (0.0, 0.0);
        // SAFETY: 결과를 적을 자리는 부르는 동안 살아 있다.
        unsafe {
            layout.GetMetrics(&mut size)?;
            let last = text.units().len() as u32;
            layout.HitTestTextPosition(last, false, &mut end.0, &mut end.1, &mut hit)?;
        }
        Ok(Bounds { height: size.height, end: (end.0, hit.top) })
    }

    fn letter(&mut self, text: &Letters, width: f32, face: Face, at: (f32, f32)) -> Result<Letter> {
        let layout = self.lines(text, width, face)?;
        let (mut after, mut inside) = (BOOL::default(), BOOL::default());
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        // SAFETY: 결과를 적을 자리는 부르는 동안 살아 있다.
        unsafe { layout.HitTestPoint(at.0, at.1, &mut after, &mut inside, &mut hit)? };
        let start = hit.textPosition as usize;
        let near = if after.as_bool() { start + hit.length as usize } else { start };
        Ok(Letter { start, near, hit: inside.as_bool() })
    }

    fn spots(
        &mut self,
        text: &Letters,
        width: f32,
        face: Face,
        range: Range<usize>,
        out: &mut Vec<Spot>,
    ) -> Result<()> {
        let line = self.face_metrics(face)?.line;
        let layout = self.lines(text, width, face)?;
        let (from, long) = (range.start as u32, range.len() as u32);
        let mut count = 0;
        // SAFETY: 처음에는 수만 묻고, 그만큼 자리를 만들어 다시 묻는다.
        let hits = unsafe {
            let _ = layout.HitTestTextRange(from, long, 0.0, 0.0, None, &mut count);
            let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
            layout.HitTestTextRange(from, long, 0.0, 0.0, Some(&mut hits), &mut count)?;
            hits
        };
        out.extend(hits.into_iter().map(|hit| {
            let start = hit.textPosition as usize;
            Spot {
                range: start..start + hit.length as usize,
                line: (hit.top / line).round() as usize,
                rect: Rect::new(hit.left, hit.top, hit.width, hit.height),
            }
        }));
        Ok(())
    }
}

const MEASURED: &str = "DirectWrite can measure text";

/// 1 sp가 `scale` px일 때 [`Face`]가 차지하는 크기.
pub(crate) fn sizes(face: Face, scale: f32) -> Metrics {
    let kind = face.style.value();
    let (em, line) = (kind.size * scale, (kind.line * scale).round());
    Metrics { em, line, baseline: (line / 2.0 + MIDDLE * em).round(), fonts: 0 }
}

impl Ruler for Fonts {
    fn metrics(&mut self, face: Face) -> Metrics {
        self.face_metrics(face).expect(MEASURED)
    }

    fn widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>) {
        self.face_widths(text, face, out).expect(MEASURED);
    }

    fn block(&mut self, text: &Letters, width: f32, face: Face) -> Bounds {
        self.bounds(text, width, face).expect(MEASURED)
    }

    fn block_letter(&mut self, text: &Letters, width: f32, face: Face, at: (f32, f32)) -> Letter {
        self.letter(text, width, face, at).expect(MEASURED)
    }

    fn block_spots(&mut self, text: &Letters, width: f32, face: Face, range: Range<usize>, out: &mut Vec<Spot>) {
        self.spots(text, width, face, range, out).expect(MEASURED);
    }
}

fn span(range: Range<usize>) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE { startPosition: range.start as u32, length: range.len() as u32 }
}

/// DirectWrite가 그리려는 글리프를 그리지 않고 받아 두는 것.
#[implement(IDWriteTextRenderer)]
struct Taker(Rc<RefCell<Vec<Piece>>>);

type Context = *const core::ffi::c_void;

impl IDWritePixelSnapping_Impl for Taker_Impl {
    fn IsPixelSnappingDisabled(&self, _: Context) -> Result<BOOL> {
        Ok(true.into())
    }

    fn GetCurrentTransform(&self, _: Context, transform: *mut DWRITE_MATRIX) -> Result<()> {
        // SAFETY: DirectWrite가 준 결과를 적을 자리다.
        unsafe { *transform = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: Context) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Taker_Impl {
    fn DrawGlyphRun(
        &self,
        _: Context,
        _: f32,
        _: f32,
        _: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        about: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        // SAFETY: DirectWrite가 이 함수가 끝날 때까지 읽을 수 있는 배열과 그 길이를 준다. 비어 있을 수 있는 것은 따로 본다.
        unsafe {
            let (run, about) = (&*run, &*about);
            let (count, long) = (run.glyphCount as usize, about.stringLength as usize);
            let Some(face) = run.fontFace.as_ref() else { return Ok(()) };
            if count == 0 || long == 0 {
                return Ok(());
            }
            let offsets = match run.glyphOffsets.is_null() {
                true => vec![DWRITE_GLYPH_OFFSET::default(); count],
                false => std::slice::from_raw_parts(run.glyphOffsets, count).to_vec(),
            };
            let start = about.textPosition as usize;
            self.0.borrow_mut().push(Piece {
                face: face.clone(),
                em: run.fontEmSize,
                range: start..start + long,
                clusters: std::slice::from_raw_parts(about.clusterMap, long).to_vec(),
                glyphs: std::slice::from_raw_parts(run.glyphIndices, count).to_vec(),
                advances: std::slice::from_raw_parts(run.glyphAdvances, count).to_vec(),
                offsets,
                level: run.bidiLevel,
            });
        }
        Ok(())
    }

    fn DrawUnderline(&self, _: Context, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _: Context,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _: Context,
        _: f32,
        _: f32,
        _: Ref<IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::paint::Style;

    use super::*;

    #[test]
    fn the_bundled_font_is_used_at_each_weight() {
        let mut fonts = Fonts::new(family(), 100.0).unwrap();
        let mut wide = |text: &str, style: Style| {
            let (mut widths, face) = (Vec::new(), Face::new(style));
            fonts.widths(&Letters::from(text), face, &mut widths);
            let kind = style.value();
            widths.iter().sum::<f32>() / (kind.size * 100.0) - kind.spacing * widths.len() as f32
        };
        // 글꼴 파일에 적힌 폭. 한글은 굵기가 달라도 같고, 숫자는 굵을수록 넓다.
        for style in [Style::Body, Style::Label] {
            assert!((wide("가", style) - 0.864).abs() < 0.002, "{style:?}: {}", wide("가", style));
        }
        assert!((wide("0", Style::Body) - 0.596).abs() < 0.002, "{}", wide("0", Style::Body));
        assert!((wide("0", Style::Label) - 0.617).abs() < 0.002, "{}", wide("0", Style::Label));
        // 없는 글자는 시스템의 글꼴로 이어진다.
        assert!(wide("漢", Style::Body) > 0.9);
    }
}
