//! 음성 키보드를 SVG로 그린다. 예제 `keyboard`와 `tools/preview`가 함께 쓴다.

mod ink;

use std::fmt::Write;

use verbatim_core::keyboard::paint::{Align, Canvas, Color, Icon, Rect, Step, Type};

pub struct Svg<'a> {
    pub text: String,
    /// 파일 하나에 모은 그림들이 서로 다른 이름을 쓰게 하는 번호.
    clips: usize,
    wide: &'a dyn Fn(&str, Type) -> f32,
}

impl<'a> Svg<'a> {
    /// `clips`는 같은 파일의 다른 그림이 쓰지 않은 번호, `wide`는 글의 폭을 재는 방법.
    pub fn new(clips: usize, wide: &'a dyn Fn(&str, Type) -> f32) -> Self {
        Self { text: String::new(), clips, wide }
    }
}

fn fill(color: Color) -> String {
    format!("#{:06x}{:02x}", color.0 & 0xff_ffff, color.0 >> 24)
}

impl Canvas for Svg<'_> {
    fn round_rect(&mut self, Rect { x, y, w, h }: Rect, radius: f32, color: Color) {
        let (w, h) = (w.max(0.0), h.max(0.0));
        let radius = radius.min(w / 2.0).min(h / 2.0);
        let fill = fill(color);
        let _ = write!(self.text, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" fill="{fill}"/>"#);
    }

    fn line_icon(&mut self, icon: Icon, (x, y): (f32, f32), size: f32, line: f32, color: Color) {
        let mut path = String::new();
        for step in icon.steps() {
            let _ = match step {
                Step::Move(x, y) => write!(path, "M{x} {y}"),
                Step::Line(x, y) => write!(path, "L{x} {y}"),
                Step::Curve([a, b, c, d, e, f]) => write!(path, "C{a} {b} {c} {d} {e} {f}"),
                Step::Close => write!(path, "Z"),
            };
        }
        let (scale, half) = (size / Icon::BOX, Icon::BOX / 2.0);
        let (width, stroke) = (line / scale, fill(color));
        let _ = write!(
            self.text,
            r#"<path transform="translate({x} {y}) scale({scale}) translate(-{half} -{half})" d="{path}" fill="none" stroke="{stroke}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"/>"#,
        );
    }

    fn shape(&mut self, steps: &[Step], round: f32, color: Color) {
        let mut path = String::new();
        for step in steps {
            let _ = match step {
                Step::Move(x, y) => write!(path, "M{x} {y}"),
                Step::Line(x, y) => write!(path, "L{x} {y}"),
                Step::Curve([a, b, c, d, e, f]) => write!(path, "C{a} {b} {c} {d} {e} {f}"),
                Step::Close => write!(path, "Z"),
            };
        }
        let (fill, wide) = (format!("#{:06x}", color.0 & 0xff_ffff), 2.0 * round);
        let fade = (color.0 >> 24) as f32 / 255.0;
        let _ = write!(
            self.text,
            r#"<path d="{path}Z" fill="{fill}" stroke="{fill}" stroke-width="{wide}" stroke-linejoin="round" opacity="{fade}"/>"#,
        );
    }

    /// 찍은 화면이 없으므로 자리만 보인다.
    fn picture(&mut self, rect: Rect, radius: f32, alpha: f32) {
        self.round_rect(rect, radius, Color(0xff8a_b4f8).fade(alpha));
    }

    fn text(&mut self, text: &str, (x, y): (f32, f32), align: Align, kind: Type, color: Color) {
        let anchor = match align {
            Align::Start => "start",
            Align::Center => "middle",
            Align::End => "end",
        };
        let (y, size, weight) = (y + kind.size * 0.36, kind.size, if kind.medium { 500 } else { 400 });
        let text = text.replace('&', "&amp;").replace('<', "&lt;");
        let fill = fill(color);
        let _ = write!(
            self.text,
            r#"<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}" fill="{fill}">{text}</text>"#,
        );
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        (self.wide)(text, kind)
    }

    fn ink(&mut self, text: &str, kind: Type) -> Rect {
        let [x, y, w, h] = ink::inked(text, self.width(text, kind), kind.size);
        Rect::new(x, y, w, h)
    }

    fn clipped(&mut self, Rect { x, y, w, h }: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        self.clips += 1;
        let id = self.clips;
        let _ = write!(
            self.text,
            r#"<clipPath id="c{id}"><rect x="{x}" y="{y}" width="{w}" height="{h}"/></clipPath><g clip-path="url(#c{id})">"#
        );
        draw(self);
        self.text += "</g>";
    }
}
