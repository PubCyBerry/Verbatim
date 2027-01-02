//! 화자의 그림. 화자의 색을 옅게 칠한 원에 같은 계열의 짙은 글자로 이름의 첫 글자를 적는다.

use verbatim_core::tokens::{S4, S10};
use verbatim_core::{
    paint::{Color, Colors, Face, Painter, Rect, Style},
    record::speaker_name,
};

use crate::{
    page::Room,
    reading::tint,
    widgets::{Side, Words},
};

const FACE: Face = Face { strong: true, ..Face::new(Style::Body) };

pub struct Avatar {
    letter: Words,
    size: f32,
    color: Color,
    ink: Color,
}

impl Avatar {
    /// 원의 지름. 글자가 커지면 함께 커진다.
    pub fn size(room: &mut Room) -> f32 {
        room.dp(S10).max(room.metrics(FACE).line + room.dp(S4))
    }

    /// `speakers`는 그 기록에 나오는 화자다.
    pub fn new(speaker: i32, names: &[(i32, String)], speakers: &[i32], room: &mut Room) -> Self {
        let (color, ink) = shades(tint(speaker, speakers, &room.colors), &room.colors);
        let letter = Words::single(&letter(speaker, names), FACE, room);
        Self { letter, size: Self::size(room), color, ink }
    }

    /// 칠하는 색. 이것이 바뀌면 다시 그린다.
    pub fn shades(&self) -> (u32, u32) {
        (self.color.0, self.ink.0)
    }

    /// 왼쪽 위가 `at`에 오게 그린다.
    pub fn draw(&self, painter: &mut dyn Painter, (x, y): (f32, f32)) {
        painter.fill(Rect::new(x, y, self.size, self.size), self.size / 2.0, self.color);
        let top = y + (self.size - self.letter.height()) / 2.0;
        self.letter.draw(painter, (x, top), self.size, Side::Center, self.ink);
    }
}

/// 붙인 이름의 첫 글자. 이름을 붙이지 않았으면 화자의 번호다.
fn letter(speaker: i32, names: &[(i32, String)]) -> String {
    let given = names.iter().find(|(number, _)| *number == speaker).and_then(|(_, name)| name.trim().chars().next());
    if let Some(first) = given {
        return first.to_uppercase().collect();
    }
    let name = speaker_name(names, speaker);
    let number: String = name.chars().filter(char::is_ascii_digit).collect();
    if number.is_empty() { name.chars().take(1).collect() } else { number }
}

/// 원의 바탕과 글자의 색. 어느 화자나 같은 방법으로 섞어 한 벌로 보인다.
fn shades(color: Color, colors: &Colors) -> (Color, Color) {
    (colors.canvas.mix(color, colors.speaker_face), color.mix(colors.ink, colors.speaker_letter))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG의 명암비.
    fn contrast(a: Color, b: Color) -> f32 {
        let light = |color: Color| {
            let part = |shift: u32| {
                let value = (color.0 >> shift & 0xff) as f32 / 255.0;
                if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn the_letter_can_be_read_on_every_color() {
        for colors in [Colors::LIGHT, Colors::DARK] {
            for color in colors.speakers {
                let (face, ink) = shades(color, &colors);
                assert!(contrast(ink, face) >= 4.5, "{color:?} {}", contrast(ink, face));
                // 이름 옆의 점과 막대는 바탕과 구별된다.
                assert!(contrast(color, colors.canvas) >= 3.0, "{color:?}");
            }
            for ink in [colors.ink, colors.ink_2, colors.ink_3] {
                assert!(contrast(ink, colors.bubble) >= 4.5, "{ink:?}");
            }
            // 사용자의 말풍선.
            assert!(contrast(colors.on_ink, colors.accent) >= 4.5);
        }
    }

    #[test]
    fn the_letter_comes_from_the_name_or_the_number() {
        let names = [(1, "민지".to_owned()), (2, " chris".to_owned())];
        let letters = [1, 2, 3, 12].map(|speaker| letter(speaker, &names));
        assert_eq!(letters, ["민", "C", "3", "12"]);
    }
}
