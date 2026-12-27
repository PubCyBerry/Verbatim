//! 화면이 그리는 것을 Chrome의 canvas로 받는다.
//!
//! 층마다 그린 것을 적어 두었다가([`Mark`]) [`Canvas::show`]에서 한꺼번에 그린다. Android의 RenderNode처럼 층의 밖으로 나간 그림은
//! 자르고, 어디에도 놓이지 않은 층의 내용은 지운다. 기기에서만 드러날 잘못을 여기에서 먼저 보기 위해서다.

use std::{
    collections::{HashMap, HashSet},
    f64::consts::PI,
    ops::Range,
};

use js_sys::{Array, Intl, Object, Reflect};
use verbatim_core::paint::{
    Bounds, Color, Face, Han, Icon, LayerId, Letter, Letters, Metrics, Painter, Pose, Rect, Ruler, Run, Shadow, Spot,
    Step, Tint,
};
use verbatim_screen::{Mark, ROOT, Stage, record};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

/// 층 하나.
#[derive(Default)]
struct Kept {
    size: (f32, f32),
    bleed: f32,
    /// 그린 것. 지워졌으면 `None`.
    marks: Option<Vec<Mark>>,
    pose: Pose,
}

pub struct Canvas {
    element: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    layers: HashMap<LayerId, Kept>,
    /// 1 dp의 px.
    density: f32,
    /// 글자 크기 설정.
    text: f32,
    /// 글자 크기가 바뀔 때마다 늘린다.
    fonts: u32,
    segmenter: Intl::Segmenter,
    metrics: HashMap<Face, Metrics>,
    widths: HashMap<Face, HashMap<String, f32>>,
    /// 화면이 약속을 어긴 것. 같은 것은 한 번만 적는다.
    faults: HashSet<String>,
    new_faults: Vec<String>,
}

impl Canvas {
    pub fn new(element: HtmlCanvasElement, density: f32) -> Self {
        let context = context(&element);
        let options = Object::new();
        set(&options, "granularity", "grapheme");
        Self {
            element,
            context,
            layers: HashMap::new(),
            density,
            text: 1.0,
            fonts: 0,
            segmenter: Intl::Segmenter::new(&Array::of1(&"ko".into()), &options),
            metrics: HashMap::new(),
            widths: HashMap::new(),
            faults: HashSet::new(),
            new_faults: Vec::new(),
        }
    }

    /// 화면의 크기(px)와 글자 크기 설정을 바꾼다.
    pub fn resize(&mut self, width: f32, height: f32, text: f32) {
        self.element.set_width(width as u32);
        self.element.set_height(height as u32);
        if self.text != text {
            self.text = text;
            self.fonts += 1;
            self.metrics.clear();
            self.widths.clear();
        }
    }

    /// 놓인 층을 모두 그린다. `outlines`는 그 위에 두르는 선이다.
    pub fn show(&mut self, background: Color, outlines: &[(Rect, Color)]) {
        let mut seen = HashSet::new();
        let (width, height) = (self.element.width(), self.element.height());
        let mut brush = Brush {
            context: self.context.clone(),
            size: (width, height),
            layers: &self.layers,
            density: self.density,
            text: self.text,
            at: (1.0, 0.0, 0.0),
            seen: &mut seen,
            faults: &mut self.new_faults,
        };
        brush.apply();
        self.context.set_fill_style_str(&css(background));
        self.context.fill_rect(0.0, 0.0, width.into(), height.into());
        brush.layer(ROOT);
        for &(rect, color) in outlines {
            self.context.set_stroke_style_str(&css(color));
            self.context.set_line_width(self.density.into());
            self.context.stroke_rect(rect.x.into(), rect.y.into(), rect.w.into(), rect.h.into());
        }
        for (id, kept) in &mut self.layers {
            if !seen.contains(id) {
                kept.marks = None;
            }
        }
    }

    /// 앞서 돌려준 뒤에 새로 찾은 잘못.
    pub fn take_faults(&mut self) -> Vec<String> {
        let found = std::mem::take(&mut self.new_faults);
        found.into_iter().filter(|fault| self.faults.insert(fault.clone())).collect()
    }

    fn use_face(&self, face: Face) {
        use_face(&self.context, face, self.density * self.text);
    }

    fn measure(&self, text: &str) -> f32 {
        self.context.measure_text(text).map_or(0.0, |metrics| metrics.width() as f32)
    }

    /// 한 덩어리로 그리는 글자들.
    fn clusters(&self, text: &str) -> Vec<String> {
        let segments = js_sys::try_iter(&self.segmenter.segment(text)).ok().flatten().expect("segments can be read");
        let text = |segment: JsValue| Reflect::get(&segment, &"segment".into()).ok()?.as_string();
        segments.filter_map(|segment| text(segment.ok()?)).collect()
    }

    /// 오른쪽에서 왼쪽으로 쓰는 글을 띄어쓰기에서 나눈 줄과 그 폭.
    fn rows(&self, text: &Letters, width: f32, face: Face) -> Vec<(Range<usize>, f32)> {
        self.use_face(face);
        let units = text.units();
        let long = |range: Range<usize>| self.measure(&string(&units[range]));
        let mut rows = Vec::new();
        let (mut start, mut at) = (0, 0);
        while at < units.len() {
            let word = units[at..].iter().position(|unit| matches!(unit, 0x20 | 0x0a)).map_or(units.len(), |n| at + n);
            if at > start && long(start..word) > width {
                rows.push(start..at);
                start = at;
            }
            at = (word + 1).min(units.len());
            if units.get(word) == Some(&0x0a) {
                rows.push(start..at);
                start = at;
            }
        }
        if start < units.len() || rows.is_empty() {
            rows.push(start..units.len());
        }
        rows.into_iter().map(|row| (row.clone(), long(row))).collect()
    }
}

impl Ruler for Canvas {
    fn metrics(&mut self, face: Face) -> Metrics {
        if let Some(known) = self.metrics.get(&face) {
            return *known;
        }
        let kind = face.style.value();
        let scale = self.density * self.text;
        let (em, line) = (kind.size * scale, (kind.line * scale).round());
        // Roboto의 높이. PC의 글꼴로 정하면 기기에서는 들어가는 글자의 끝이 잘려 보인다.
        const UP: f32 = 0.928;
        const DOWN: f32 = 0.244;
        let baseline = ((line + (UP - DOWN) * em) / 2.0).round();
        let metrics = Metrics { em, line, baseline, fonts: self.fonts };
        self.metrics.insert(face, metrics);
        metrics
    }

    fn widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>) {
        self.use_face(face);
        if text.by_system() {
            // 이어 쓰는 글자는 앞뒤의 글자에 따라 폭이 다르다. 기기처럼 이어진 채로 잰다.
            let (mut done, mut before) = (String::new(), 0.0);
            for cluster in self.clusters(&string(text.units())) {
                done += &cluster;
                let after = self.measure(&done);
                out.push(after - before);
                out.extend(std::iter::repeat_n(0.0, cluster.encode_utf16().count() - 1));
                before = after;
            }
            return;
        }
        let mut known = self.widths.remove(&face).unwrap_or_default();
        for cluster in self.clusters(&string(text.units())) {
            let units = cluster.encode_utf16().count();
            let width = *known.entry(cluster).or_insert_with_key(|cluster| self.measure(cluster));
            out.push(width);
            out.extend(std::iter::repeat_n(0.0, units - 1));
        }
        self.widths.insert(face, known);
    }

    fn block(&mut self, text: &Letters, width: f32, face: Face) -> Bounds {
        let (rows, line) = (self.rows(text, width, face), self.metrics(face).line);
        let last = rows.last().map_or(0.0, |(_, long)| *long);
        let end = if text.leftward() { width - last } else { last };
        Bounds { height: rows.len() as f32 * line, end: (end, (rows.len() - 1) as f32 * line) }
    }

    fn block_letter(&mut self, text: &Letters, width: f32, face: Face, at: (f32, f32)) -> Letter {
        let line = self.metrics(face).line;
        let rows = self.rows(text, width, face);
        let row = ((at.1 / line).max(0.0) as usize).min(rows.len() - 1);
        let (range, long) = rows[row].clone();
        // 줄이 시작하는 쪽에서 잰 거리.
        let along = if text.leftward() { width - at.0 } else { at.0 };
        let (mut start, mut before) = (range.start, 0.0);
        for cluster in self.clusters(&string(&text.units()[range.clone()])) {
            let end = start + cluster.encode_utf16().count();
            let after = self.measure(&string(&text.units()[range.start..end]));
            if along < after || end == range.end {
                let near = if along < (before + after) / 2.0 { start } else { end };
                return Letter { start, near, hit: (0.0..long).contains(&along) };
            }
            (start, before) = (end, after);
        }
        Letter { start, near: start, hit: false }
    }

    fn block_spots(&mut self, text: &Letters, width: f32, face: Face, range: Range<usize>, out: &mut Vec<Spot>) {
        let (rows, high) = (self.rows(text, width, face), self.metrics(face).line);
        for (line, (row, _)) in rows.into_iter().enumerate() {
            let part = range.start.max(row.start)..range.end.min(row.end);
            if part.is_empty() {
                continue;
            }
            let upto = |end: usize| self.measure(&string(&text.units()[row.start..end]));
            let (from, to) = (upto(part.start), upto(part.end));
            let left = if text.leftward() { width - to } else { from };
            out.push(Spot { range: part, line, rect: Rect::new(left, line as f32 * high, to - from, high) });
        }
    }
}

impl Stage for Canvas {
    fn draw(&mut self, id: LayerId, size: (f32, f32), bleed: f32, draw: &mut dyn FnMut(&mut dyn Painter)) {
        let marks = record(|painter| draw(painter));
        // 줄은 여기에서 나눠 둔다. 그릴 때는 재지 않는다.
        let marks = marks.into_iter().flat_map(|mark| self.break_block(mark)).collect();
        let kept = self.layers.entry(id).or_default();
        (kept.size, kept.bleed, kept.marks) = (size, bleed, Some(marks));
    }

    fn place(&mut self, id: LayerId, pose: Pose) {
        self.layers.entry(id).or_default().pose = pose;
    }

    // 언제나 처음부터 그리므로 합쳐 둘 것이 없다.
    fn flatten(&mut self, _: LayerId, _: bool) {}

    fn holds(&mut self, id: LayerId) -> bool {
        self.layers.get(&id).is_some_and(|kept| kept.marks.is_some())
    }

    fn remove(&mut self, id: LayerId) {
        self.layers.remove(&id);
    }
}

impl Canvas {
    /// 시스템이 줄을 나누는 글을, 줄과 색마다 그 자리만 남기고 자른 것으로 바꾼다.
    fn break_block(&mut self, mark: Mark) -> Vec<Mark> {
        let (text, width, at, face, tints) = match mark {
            Mark::Block { text, width, at, face, tints } => (text, width, at, face, tints),
            Mark::Posed { pose, clip, marks } => {
                let marks = marks.into_iter().flat_map(|mark| self.break_block(mark)).collect();
                return vec![Mark::Posed { pose, clip, marks }];
            }
            other => return vec![other],
        };
        let (rows, Metrics { em, baseline, .. }) = (self.rows(&text, width, face), self.metrics(face));
        let mut out = Vec::new();
        for Tint { range, color, strike } in tints {
            let mut spots = Vec::new();
            self.block_spots(&text, width, face, range, &mut spots);
            for Spot { line, rect, .. } in spots {
                let (mut row, _) = rows[line].clone();
                // 끝의 공백까지 그리면 Chrome이 오른쪽에서 쓰는 줄의 첫 글자를 빠뜨릴 때가 있다.
                while row.len() > 1 && matches!(text.units()[row.end - 1], 0x20 | 0x0a) {
                    row.end -= 1;
                }
                self.use_face(face);
                let long = self.measure(&string(&text.units()[row.clone()]));
                let rect = rect.shifted(at.0, at.1);
                let left = at.0 + if text.leftward() { width - long } else { 0.0 };
                let base = rect.y + baseline;
                let mut marks =
                    vec![Mark::Glyphs { text: text.clone(), range: row, left, baseline: base, face, color }];
                if strike {
                    let line = Rect::new(rect.x, base - em * 0.3, rect.w, (em / 16.0).max(1.0));
                    marks.push(Mark::Fill { rect: line, radius: 0.0, color });
                }
                out.push(Mark::Posed { pose: Pose::default(), clip: Some(rect), marks });
            }
        }
        out
    }
}

/// canvas에 그리는 것.
struct Brush<'a> {
    context: CanvasRenderingContext2d,
    size: (u32, u32),
    layers: &'a HashMap<LayerId, Kept>,
    density: f32,
    text: f32,
    /// 지금 그리는 것의 크기와 자리.
    at: (f32, f32, f32),
    seen: &'a mut HashSet<LayerId>,
    faults: &'a mut Vec<String>,
}

impl Brush<'_> {
    fn apply(&self) {
        let (scale, x, y) = self.at;
        let _ = self.context.set_transform(scale.into(), 0.0, 0.0, scale.into(), x.into(), y.into());
    }

    fn outline(&self, rect: Rect, radius: f32) {
        let Rect { x, y, w, h } = rect;
        let radius = radius.min(w / 2.0).min(h / 2.0).max(0.0);
        self.context.begin_path();
        let _ = self.context.round_rect_with_f64(x.into(), y.into(), w.into(), h.into(), radius.into());
    }

    /// 투명해서 그리지 않는 것 안에 놓인 층을 센다. 보이지 않아도 놓인 층의 내용은 남는다.
    fn pass(&mut self, marks: &[Mark]) {
        for mark in marks {
            match mark {
                Mark::Posed { marks, .. } => self.pass(marks),
                Mark::Layer(id) if self.seen.insert(*id) => {
                    if let Some(marks) = self.layers.get(id).and_then(|kept| kept.marks.as_ref()) {
                        self.pass(marks);
                    }
                }
                _ => {}
            }
        }
    }

    /// `draw`가 그린 것에 `pose`를 적용한다. 흐리게 할 때는 따로 그린 뒤 한 번에 얹어, 겹친 것이 비쳐 보이지 않게 한다.
    fn group(&mut self, pose: Pose, clip: Option<Rect>, draw: &mut dyn FnMut(&mut Brush)) {
        let (outer, (scale, x, y)) = (self.at, self.at);
        self.context.save();
        if let Some(rect) = clip {
            self.outline(rect, 0.0);
            self.context.clip();
        }
        let shift = |by: f32, pivot: f32| by + pivot * (1.0 - pose.scale);
        self.at =
            (scale * pose.scale, x + scale * shift(pose.x, pose.pivot.0), y + scale * shift(pose.y, pose.pivot.1));
        if pose.alpha < 1.0 {
            let document = web_sys::window().and_then(|window| window.document()).expect("this runs in a page");
            let sheet: HtmlCanvasElement =
                document.create_element("canvas").expect("a canvas can be made").unchecked_into();
            sheet.set_width(self.size.0);
            sheet.set_height(self.size.1);
            let main = std::mem::replace(&mut self.context, context(&sheet));
            self.apply();
            draw(self);
            self.context = main;
            let _ = self.context.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
            self.context.set_global_alpha(pose.alpha.into());
            let _ = self.context.draw_image_with_html_canvas_element(&sheet, 0.0, 0.0);
        } else {
            self.apply();
            draw(self);
        }
        self.context.restore();
        self.at = outer;
    }
}

impl Painter for Brush<'_> {
    fn fill(&mut self, rect: Rect, radius: f32, color: Color) {
        self.context.set_fill_style_str(&css(color));
        self.outline(rect, radius);
        self.context.fill();
    }

    fn raised(&mut self, rect: Rect, radius: f32, color: Color, shadow: Shadow) {
        let unit = f64::from(self.density * self.at.0);
        self.context.save();
        self.context.set_shadow_color(&css(shadow.color));
        self.context.set_shadow_blur(f64::from(shadow.blur) * unit);
        self.context.set_shadow_offset_y(f64::from(shadow.drop) * unit);
        self.fill(rect, radius, color);
        self.context.restore();
        if shadow.edge.0 >> 24 != 0 {
            self.context.set_stroke_style_str(&css(shadow.edge));
            self.context.set_line_width(self.density.into());
            self.outline(rect.inset(self.density / 2.0), radius - self.density / 2.0);
            self.context.stroke();
        }
    }

    fn shade(&mut self, rect: Rect, across: bool, from: Color, to: Color) {
        let Rect { x, y, w, h } = rect;
        let end = if across { (x + w, y) } else { (x, y + h) };
        let gradient = self.context.create_linear_gradient(x.into(), y.into(), end.0.into(), end.1.into());
        let _ = gradient.add_color_stop(0.0, &css(from));
        let _ = gradient.add_color_stop(1.0, &css(to));
        self.context.set_fill_style_canvas_gradient(&gradient);
        self.context.fill_rect(x.into(), y.into(), w.into(), h.into());
    }

    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, turn: f32, color: Color) {
        let context = self.context.clone();
        context.save();
        let _ = context.translate(center.0.into(), center.1.into());
        let _ = context.rotate(f64::from(turn) * PI / 180.0);
        let scale = f64::from(size / Icon::BOX);
        let _ = context.scale(scale, scale);
        let _ = context.translate(f64::from(-Icon::BOX) / 2.0, f64::from(-Icon::BOX) / 2.0);
        // 24 dp에서 1.8, 18 dp에서 2. `ui/style.css`의 `.icon`과 같다.
        let small = ((Icon::BOX - size / self.density) / 6.0).clamp(0.0, 1.0);
        context.set_line_width((Icon::STROKE + 0.2 * small).into());
        context.set_line_cap("round");
        context.set_line_join("round");
        context.set_stroke_style_str(&css(color));
        context.begin_path();
        for step in icon.steps() {
            match *step {
                Step::Move(x, y) => context.move_to(x.into(), y.into()),
                Step::Line(x, y) => context.line_to(x.into(), y.into()),
                Step::Curve(points) => {
                    let [a, b, c, d, e, f] = points.map(f64::from);
                    context.bezier_curve_to(a, b, c, d, e, f);
                }
                Step::Close => context.close_path(),
            }
        }
        context.stroke();
        context.restore();
    }

    fn glyphs(&mut self, text: &Letters, range: Range<usize>, left: f32, baseline: f32, face: Face, color: Color) {
        use_face(&self.context, face, self.density * self.text);
        self.context.set_fill_style_str(&css(color));
        self.context.set_text_align("left");
        let mut left = f64::from(left);
        for Run { range, backwards } in text.runs(range) {
            set(&self.context, "direction", if backwards { "rtl" } else { "ltr" });
            let run = string(&text.units()[range]);
            let (whole, shown) = (run.trim_end_matches('\n'), run.trim_end());
            if !text.by_system() {
                let _ = self.context.fill_text(whole, left, baseline.into());
                continue;
            }
            let wide = |text: &str| self.context.measure_text(text).map_or(0.0, |metrics| metrics.width());
            // 끝의 공백까지 그리면 Chrome이 오른쪽에서 쓰는 줄의 첫 글자를 빠뜨릴 때가 있다.
            let space = if backwards { wide(whole) - wide(shown) } else { 0.0 };
            let _ = self.context.fill_text(shown, left + space, baseline.into());
            left += wide(whole);
        }
    }

    fn block(&mut self, _: &Letters, _: f32, _: (f32, f32), _: Face, _: &[Tint]) {
        unreachable!("Canvas::draw breaks blocks into lines");
    }

    fn posed(&mut self, pose: Pose, clip: Option<Rect>, draw: &mut dyn FnMut(&mut dyn Painter)) {
        if pose.alpha <= 0.0 {
            return self.pass(&record(|painter| draw(painter)));
        }
        self.group(pose, clip, &mut |brush| draw(brush));
    }

    fn layer(&mut self, id: LayerId) {
        let Some((kept, marks)) = self.layers.get(&id).and_then(|kept| Some((kept, kept.marks.as_ref()?))) else {
            return self.faults.push(format!("{id:?}: 내용이 없는 층을 놓음"));
        };
        if !self.seen.insert(id) {
            return self.faults.push(format!("{id:?}: 같은 층을 두 번 놓음"));
        }
        if kept.pose.alpha <= 0.0 {
            return self.pass(marks);
        }
        let room = Rect::new(0.0, 0.0, kept.size.0, kept.size.1).inset(-kept.bleed);
        self.group(kept.pose, None, &mut |brush| {
            brush.group(Pose::default(), Some(room), &mut |brush| marks.iter().for_each(|mark| mark.draw(brush)));
        });
    }
}

fn context(element: &HtmlCanvasElement) -> CanvasRenderingContext2d {
    element.get_context("2d").ok().flatten().expect("Chrome has a 2D canvas").unchecked_into()
}

/// 앱의 화면(`ui/style.css`)과 같은 글꼴을 쓴다. 기기의 글꼴과는 폭이 다를 수 있다.
fn use_face(context: &CanvasRenderingContext2d, face: Face, scale: f32) {
    let kind = face.style.value();
    let size = kind.size * scale;
    context.set_font(&format!("{} {size}px system-ui, sans-serif", face.weight()));
    let lang = match face.han {
        Han::System | Han::Korean => "ko",
        Han::Japanese => "ja",
        Han::Chinese => "zh-CN",
    };
    set(context, "lang", lang);
    set(context, "letterSpacing", &format!("{}px", kind.spacing * size));
    // 글자마다 잰 폭의 합과 한 줄로 그린 폭이 같아야 한다.
    set(context, "fontKerning", "none");
    set(context, "textRendering", "optimizeSpeed");
}

fn css(Color(color): Color) -> String {
    let [alpha, red, green, blue] = color.to_be_bytes();
    format!("rgb({red} {green} {blue} / {})", f32::from(alpha) / 255.0)
}

fn string(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn set(object: &JsValue, name: &str, value: &str) {
    let _ = Reflect::set(object, &name.into(), &value.into());
}
