//! 막대그래프와 산점도를 PNG로 그린다.

use std::{fmt::Write, path::Path};

use anyhow::{Context, Result};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{FontdbResolver, Options, Resolvers, Tree},
};

const INK: &str = "#191919";
const INK_LIGHT: &str = "#666666";
const BASELINE: &str = "#c2c2c2";
const GRID: &str = "#e7e7e7";
const ACCENT: &str = "#257de0";
const MUTED: &str = "#bdbdbd";

/// 그림의 좌표 1에 해당하는 픽셀 수.
const SCALE: f32 = 2.0;

/// 막대그래프 하나.
pub struct Panel {
    pub title: String,
    pub bars: Vec<Bar>,
}

pub struct Bar {
    pub name: String,
    /// `None`이면 막대 없이 `text`만 적는다.
    pub value: Option<f64>,
    pub text: String,
    pub highlighted: bool,
}

pub struct Point {
    pub x: f64,
    pub y: f64,
    pub label: Option<String>,
    pub highlighted: bool,
}

/// 막대그래프 여러 개를 한 줄에 세 개씩 놓는다. 막대 길이의 눈금은 그래프마다 다르다.
pub fn bars(path: &Path, title: &str, subtitle: &str, panels: &[Panel]) -> Result<()> {
    const COLUMNS: usize = 3;
    const PANEL: [f64; 2] = [308.0, 210.0];
    const ROW: f64 = 33.0;
    /// 막대가 시작하는 위치와 가장 긴 막대의 길이.
    const BASE: f64 = 102.0;
    const LONGEST: f64 = 138.0;
    const THICKNESS: f64 = 10.0;

    let mut canvas = Canvas::new(1008.0, 86.0 + PANEL[1] * panels.len().div_ceil(COLUMNS) as f64);
    canvas.heading(title, &[subtitle]);
    for (i, panel) in panels.iter().enumerate() {
        let (left, top) = (35.0 + 330.0 * (i % COLUMNS) as f64, 112.0 + PANEL[1] * (i / COLUMNS) as f64);
        canvas.text([left, top], &panel.title, Style { size: 12.8, bold: true, ..Style::default() });
        let base = left + BASE;
        let first = top + 38.0;
        let height = ROW * panel.bars.len() as f64;
        canvas.line([base, first - ROW / 2.0], [base, first - ROW / 2.0 + height], BASELINE);
        let longest = panel.bars.iter().filter_map(|bar| bar.value).fold(0.0, f64::max);
        for (k, bar) in panel.bars.iter().enumerate() {
            let middle = first + ROW * k as f64;
            canvas.text([base - 6.5, middle], &bar.name, Style { anchor: "end", ..Style::default() });
            let Some(value) = bar.value else {
                canvas.text([base + 4.0, middle], &bar.text, Style { color: INK_LIGHT, ..Style::default() });
                continue;
            };
            let length = (LONGEST * value / longest).max(1.0);
            canvas.bar([base, middle - THICKNESS / 2.0], [length, THICKNESS], bar.highlighted);
            let style = Style { bold: bar.highlighted, ..Style::default() };
            canvas.text([base + length + 6.5, middle], &bar.text, style);
        }
    }
    canvas.save(path)
}

/// 두 축이 모두 log 눈금인 산점도. 이름표가 다른 점이나 이름표와 겹치지 않는 자리를 찾아 놓는다.
pub fn scatter(path: &Path, title: &str, subtitles: &[&str], axes: [&str; 2], points: &[Point]) -> Result<()> {
    const LEFT: f64 = 76.0;
    const RIGHT: f64 = 868.0;
    const TOP: f64 = 124.0;
    const BOTTOM: f64 = 530.0;

    let range = |value: fn(&Point) -> f64| {
        let values = || points.iter().map(value);
        [values().fold(f64::INFINITY, f64::min) / 1.25, values().fold(0.0, f64::max) * 1.25]
    };
    let (xs, ys) = (range(|p| p.x), range(|p| p.y));
    let along = |[low, high]: [f64; 2], value: f64| (value / low).ln() / (high / low).ln();
    let x = |value| LEFT + (RIGHT - LEFT) * along(xs, value);
    let y = |value| BOTTOM - (BOTTOM - TOP) * along(ys, value);

    let mut canvas = Canvas::new(896.0, 592.0);
    canvas.heading(title, subtitles);
    let light = Style { color: INK_LIGHT, ..Style::default() };
    for tick in ticks(xs) {
        canvas.line([x(tick), TOP], [x(tick), BOTTOM], GRID);
        canvas.text([x(tick), BOTTOM + 11.0], &tick.to_string(), Style { anchor: "middle", ..light });
    }
    for tick in ticks(ys) {
        canvas.line([LEFT, y(tick)], [RIGHT, y(tick)], GRID);
        canvas.text([LEFT - 4.0, y(tick)], &tick.to_string(), Style { anchor: "end", ..light });
    }
    canvas.line([LEFT, TOP], [LEFT, BOTTOM], BASELINE);
    canvas.line([LEFT, BOTTOM], [RIGHT, BOTTOM], BASELINE);
    canvas.text([(LEFT + RIGHT) / 2.0, BOTTOM + 34.0], axes[0], Style { anchor: "middle", ..light });
    canvas.text([37.0, (TOP + BOTTOM) / 2.0], axes[1], Style { anchor: "middle", vertical: true, ..light });

    // 이름표가 있는 점을 나중에 그려 위에 오게 한다.
    let mut ordered: Vec<&Point> = points.iter().collect();
    ordered.sort_by_key(|p| (p.label.is_some(), p.highlighted));
    let mut taken: Vec<[f64; 4]> =
        points.iter().map(|p| [x(p.x) - 5.0, y(p.y) - 5.0, x(p.x) + 5.0, y(p.y) + 5.0]).collect();
    for point in &ordered {
        let (radius, color) = match (point.highlighted, &point.label) {
            (true, _) => (4.7, ACCENT),
            (false, Some(_)) => (4.2, INK_LIGHT),
            (false, None) => (3.4, MUTED),
        };
        canvas.dot([x(point.x), y(point.y)], radius, color);
    }
    // 강조하는 점의 이름표를 먼저 놓아 점에 가장 가까운 자리를 차지하게 한다.
    for (point, label) in ordered.iter().rev().filter_map(|p| Some((p, p.label.as_ref()?))) {
        let style = Style { size: 11.7, bold: point.highlighted, ..Style::default() };
        let (width, half) = (width(label, style.size), style.size * 0.6);
        let places = [0.0, 13.0, -13.0, 26.0, -26.0].into_iter().flat_map(|shift| {
            [(x(point.x) + 10.0, "start"), (x(point.x) - 10.0, "end")].map(|(at, side)| (at, y(point.y) + shift, side))
        });
        let area = |(at, middle, side): (f64, f64, &str)| {
            let left = if side == "end" { at - width } else { at };
            [left, middle - half, left + width, middle + half]
        };
        let free = |place: &(f64, f64, &str)| {
            let [left, top, right, bottom] = area(*place);
            let inside = left > LEFT && right < RIGHT && top > TOP && bottom < BOTTOM;
            inside && !taken.iter().any(|t| left < t[2] && t[0] < right && top < t[3] && t[1] < bottom)
        };
        let place = places.clone().find(free).or(places.clone().next()).expect("there are places to try");
        taken.push(area(place));
        canvas.text([place.0, place.1], label, Style { anchor: place.2, ..style });
    }
    canvas.save(path)
}

/// 범위 안에 있는 1, 2, 5의 10배수.
fn ticks([low, high]: [f64; 2]) -> impl Iterator<Item = f64> {
    let decades = (0..6).flat_map(|decade| [1.0, 2.0, 5.0].map(|step| step * 10f64.powi(decade)));
    decades.filter(move |tick| (low..=high).contains(tick))
}

/// 글의 대략적인 너비. 이름표가 겹치는지 볼 때 쓴다.
fn width(text: &str, size: f64) -> f64 {
    text.chars().map(|c| if c.is_ascii() { 0.58 } else { 0.95 }).sum::<f64>() * size
}

#[derive(Clone, Copy)]
struct Style {
    size: f64,
    color: &'static str,
    bold: bool,
    anchor: &'static str,
    vertical: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self { size: 11.1, color: INK, bold: false, anchor: "start", vertical: false }
    }
}

struct Canvas {
    size: [f64; 2],
    svg: String,
}

impl Canvas {
    fn new(width: f64, height: f64) -> Self {
        Self { size: [width, height], svg: String::new() }
    }

    fn heading(&mut self, title: &str, subtitles: &[&str]) {
        self.text([35.0, 34.0], title, Style { size: 16.7, bold: true, ..Style::default() });
        for (i, subtitle) in subtitles.iter().enumerate() {
            let style = Style { size: 11.7, color: INK_LIGHT, ..Style::default() };
            self.text([35.0, 61.0 + 24.0 * i as f64], subtitle, style);
        }
    }

    /// `at`은 글의 세로 가운데에 있는 점이다.
    fn text(&mut self, [x, y]: [f64; 2], text: &str, style: Style) {
        let Style { size, color, bold, anchor, vertical } = style;
        let weight = if bold { 700 } else { 400 };
        let rotate = if vertical { format!(" transform=\"rotate(-90 {x} {y})\"") } else { String::new() };
        let text = text.replace('&', "&amp;").replace('<', "&lt;");
        self.push(format_args!(
            "<text x=\"{x}\" y=\"{y}\" dy=\"0.35em\" font-size=\"{size}\" font-weight=\"{weight}\" fill=\"{color}\" \
             text-anchor=\"{anchor}\"{rotate}>{text}</text>"
        ));
    }

    fn line(&mut self, [x1, y1]: [f64; 2], [x2, y2]: [f64; 2], color: &str) {
        self.push(format_args!("<line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"{color}\"/>"));
    }

    fn dot(&mut self, [x, y]: [f64; 2], radius: f64, color: &str) {
        self.push(format_args!(
            "<circle cx=\"{x}\" cy=\"{y}\" r=\"{radius}\" fill=\"{color}\" stroke=\"white\" stroke-width=\"1.5\" \
             paint-order=\"stroke\"/>"
        ));
    }

    /// 오른쪽 끝만 둥근 막대.
    fn bar(&mut self, [x, y]: [f64; 2], [width, height]: [f64; 2], highlighted: bool) {
        let r = (width / 2.0).min(2.0);
        let (straight, side) = (width - r, height - 2.0 * r);
        let color = if highlighted { ACCENT } else { MUTED };
        self.push(format_args!(
            "<path d=\"M{x} {y}h{straight}a{r} {r} 0 0 1 {r} {r}v{side}a{r} {r} 0 0 1 -{r} {r}h-{straight}z\" \
             fill=\"{color}\"/>"
        ));
    }

    fn push(&mut self, element: std::fmt::Arguments) {
        writeln!(self.svg, "{element}").expect("writing to a string cannot fail");
    }

    fn save(&self, path: &Path) -> Result<()> {
        let [width, height] = self.size;
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
             font-family=\"Pretendard, Malgun Gothic, Noto Sans CJK KR, sans-serif\">\n\
             <rect width=\"100%\" height=\"100%\" fill=\"white\"/>\n{}</svg>\n",
            self.svg
        );
        let resolvers = Resolvers { font: &FontdbResolver::system(), ..Resolvers::default() };
        let tree = Tree::from_str(&svg, &Options::default(), &resolvers)?;
        let size = tree.size().to_int_size().scale_by(SCALE).context("the figure has no area")?;
        let mut pixels = Pixmap::new(size.width(), size.height()).context("the figure has no area")?;
        resvg::render(&tree, Transform::from_scale(SCALE, SCALE), &mut pixels.as_mut());
        pixels.save_png(path).with_context(|| path.display().to_string())?;
        println!("\n{}", path.display());
        Ok(())
    }
}
