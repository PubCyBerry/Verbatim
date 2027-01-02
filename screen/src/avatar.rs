//! 사람을 나타내는 원. 그 사람의 색을 칠하고 이름의 첫 글자를 적는다. 화자의 색은 여기에만 쓴다.

use verbatim_core::tokens::{PERSON_L, PERSON_M, PERSON_S, S2, S4, S6, Tone};
use verbatim_core::{
    moves::HAND,
    paint::{Colors, Face, Painter, Rect, Style},
    record::speaker_name,
    say,
};

use crate::{
    page::Room,
    widgets::{Side, Words},
};

/// 원의 크기. 이름의 옆, 말풍선의 옆, 사람을 늘어놓는 줄에 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    S,
    M,
    L,
}

impl Size {
    /// 지름. 글자가 커지면 함께 커진다.
    pub fn of(self, room: &mut Room) -> f32 {
        let (size, spare) = match self {
            Self::S => (PERSON_S, S2),
            Self::M => (PERSON_M, S4),
            Self::L => (PERSON_L, S6),
        };
        room.dp(size).max(room.metrics(self.face()).line + room.dp(spare))
    }

    fn face(self) -> Face {
        let style = match self {
            Self::S => Style::Caption,
            Self::M => Style::Label,
            Self::L => Style::Head,
        };
        Face { strong: true, ..Face::new(style) }
    }
}

/// 한 기록에 나오는 사람들.
#[derive(Clone, Copy)]
pub struct Folk<'a> {
    pub names: &'a [(i32, String)],
    pub speakers: &'a [i32],
    /// 사용자라고 표시한 화자.
    pub me: Option<i32>,
}

impl Folk<'_> {
    /// 화자의 색. 사용자는 강조색이다.
    fn tone(&self, speaker: i32, colors: &Colors) -> Tone {
        if self.me == Some(speaker) {
            return Tone { back: colors.accent_soft, ink: colors.accent };
        }
        colors.speakers[hue(speaker, self.speakers)]
    }

    /// 보여 줄 이름. 이름을 붙이지 않은 사용자는 "나"다.
    pub fn name(&self, speaker: i32) -> String {
        let named = self.names.iter().any(|(known, _)| *known == speaker);
        if self.me == Some(speaker) && !named {
            return say::records::me().to_owned();
        }
        speaker_name(self.names, speaker)
    }

    /// 이름을 붙이지 않은 화자의 번호. 사용자와 손으로 만든 화자는 번호로 부르지 않는다.
    pub fn number(&self, speaker: i32) -> Option<String> {
        let named = self.names.iter().any(|(known, _)| *known == speaker);
        (!named && self.me != Some(speaker) && speaker <= HAND).then(|| self.letter(speaker))
    }

    /// 원 안에 적는 글자. 붙인 이름의 첫 글자이고, 이름을 붙이지 않았으면 화자의 번호다.
    fn letter(&self, speaker: i32) -> String {
        if self.me == Some(speaker) {
            return say::records::me().chars().take(1).collect();
        }
        let given = self.names.iter().find(|(number, _)| *number == speaker);
        if let Some(first) = given.and_then(|(_, name)| name.trim().chars().next()) {
            return first.to_uppercase().collect();
        }
        let name = speaker_name(self.names, speaker);
        let number: String = name.chars().filter(char::is_ascii_digit).collect();
        if number.is_empty() { name.chars().take(1).collect() } else { number }
    }
}

/// `speakers`가 함께 나오는 기록에서 `speaker`의 색의 차례. 모델이 구분하는 화자보다 색이 적으면 되풀이한다.
///
/// 사용자가 만든 화자는 아무도 쓰지 않는 첫 색을 쓴다. 번호로 정하면 다른 화자와 같은 색이 된다.
fn hue(speaker: i32, speakers: &[i32]) -> usize {
    let count = Colors::LIGHT.speakers.len();
    let own = |speaker: i32| (speaker - 1).rem_euclid(count as i32) as usize;
    if speaker <= HAND {
        return own(speaker);
    }
    let mut used: Vec<usize> = speakers.iter().filter(|&&known| known <= HAND).map(|&known| own(known)).collect();
    let made = speakers.iter().copied().filter(|&known| known > HAND && known < speaker);
    let free = |used: &[usize], speaker: i32| (0..count).find(|hue| !used.contains(hue)).unwrap_or(own(speaker));
    for known in made {
        used.push(free(&used, known));
    }
    free(&used, speaker)
}

pub struct Avatar {
    letter: Words,
    size: f32,
    pub tone: Tone,
}

impl Avatar {
    pub fn new(speaker: i32, folk: Folk, size: Size, room: &mut Room) -> Self {
        let letter = Words::single(&folk.letter(speaker), size.face(), room);
        Self { letter, size: size.of(room), tone: folk.tone(speaker, &room.colors) }
    }

    /// 왼쪽 위가 `at`에 오게 그린다.
    pub fn draw(&self, painter: &mut dyn Painter, (x, y): (f32, f32)) {
        painter.fill(Rect::new(x, y, self.size, self.size), self.size / 2.0, self.tone.back);
        let top = y + (self.size - self.letter.height()) / 2.0;
        self.letter.draw(painter, (x, top), self.size, Side::Center, self.tone.ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_core::paint::Color;

    /// 빨강, 초록, 파랑의 밝기. 0~1이다.
    fn light(color: Color) -> [f32; 3] {
        [16, 8, 0].map(|shift| {
            let value = (color.0 >> shift & 0xff) as f32 / 255.0;
            if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        })
    }

    fn times(matrix: [[f32; 3]; 3], [a, b, c]: [f32; 3]) -> [f32; 3] {
        matrix.map(|row| row[0] * a + row[1] * b + row[2] * c)
    }

    /// WCAG의 명암비.
    fn contrast(a: Color, b: Color) -> f32 {
        let [a, b] = [a, b].map(|color| {
            let [r, g, b] = light(color);
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        });
        a.max(b) / a.min(b)
    }

    /// 색각이 보통인 사람, 적색맹, 녹색맹에게 보이는 색의 차이 가운데 가장 작은 것. OKLab에서 잰 거리의 100배다.
    fn apart(a: Color, b: Color) -> f32 {
        // Machado, Oliveira, Fernandes(2009)의 정도 1.0.
        let eyes = [
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            [
                [0.152_286, 1.052_583, -0.204_868],
                [0.114_503, 0.786_281, 0.099_216],
                [-0.003_882, -0.048_116, 1.051_998],
            ],
            [[0.367_322, 0.860_646, -0.227_968], [0.280_085, 0.672_501, 0.047_413], [-0.011_82, 0.042_94, 0.968_881]],
        ];
        let lab = |color: [f32; 3]| {
            let cones = [
                [0.412_221_47, 0.536_332_55, 0.051_445_995],
                [0.211_903_5, 0.680_699_5, 0.107_396_96],
                [0.088_302_46, 0.281_718_85, 0.629_978_7],
            ];
            let lab = [
                [0.210_454_26, 0.793_617_8, -0.004_072_047],
                [1.977_998_5, -2.428_592_2, 0.450_593_7],
                [0.025_904_037, 0.078_271_77, -0.808_675_77],
            ];
            times(lab, times(cones, color.map(|part| part.clamp(0.0, 1.0))).map(f32::cbrt))
        };
        let seen = |eye| {
            let (a, b) = (lab(times(eye, light(a))), lab(times(eye, light(b))));
            100.0 * a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt()
        };
        eyes.map(seen).into_iter().fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn the_letter_can_be_read_on_every_color() {
        for colors in [Colors::LIGHT, Colors::DARK] {
            let me = Tone { back: colors.accent_soft, ink: colors.accent };
            for tone in colors.speakers.into_iter().chain([me]) {
                assert!(contrast(tone.ink, tone.back) >= 4.5, "{tone:?}");
            }
            for (ink, back) in [
                (colors.ink, colors.bubble),
                (colors.ink_2, colors.bubble),
                (colors.ink_3, colors.bubble),
                (colors.ink, colors.accent_soft),
                (colors.ink_2, colors.accent_soft),
            ] {
                assert!(contrast(ink, back) >= 4.5, "{ink:?} on {back:?}");
            }
        }
    }

    /// 원 안에 글자가 있고 옆에 이름이 있어 5면 넉넉하다. 더 벌리면 진한 원과 옅은 원의 무게가 달라 보인다.
    #[test]
    fn colors_side_by_side_can_be_told_apart_without_red_or_green() {
        for colors in [Colors::LIGHT, Colors::DARK] {
            for pair in colors.speakers.windows(2) {
                let apart = apart(pair[0].back, pair[1].back);
                assert!(apart >= 5.0, "{pair:?} {apart}");
            }
        }
    }

    #[test]
    fn a_speaker_made_by_hand_does_not_take_a_color_in_use() {
        let (new, newer) = (HAND + 1, HAND + 2);
        assert_eq!([1, 2, new].map(|speaker| hue(speaker, &[1, 2, new])), [0, 1, 2]);
        assert_eq!([2, 3, new, newer].map(|speaker| hue(speaker, &[2, 3, new, newer])), [1, 2, 0, 3]);
        // 색이 모자라면 되풀이한다.
        let all: Vec<i32> = (1..=8).chain([new]).collect();
        assert_eq!(hue(new, &all), 0);
    }

    #[test]
    fn the_letter_comes_from_the_name_or_the_number() {
        let names = [(1, "민지".to_owned()), (2, " chris".to_owned()), (4, "서연".to_owned())];
        let folk = Folk { names: &names, speakers: &[1, 2, 3, 4, 12], me: Some(4) };
        assert_eq!([1, 2, 3, 4, 12].map(|speaker| folk.letter(speaker)), ["민", "C", "3", "나", "12"]);
        assert_eq!(folk.name(4), "서연");
        assert_eq!(Folk { me: Some(3), ..folk }.name(3), "나");
    }
}
