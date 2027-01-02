//! 밝은 모드와 어두운 모드 가운데 어느 것을 쓸지 정한다. 앱의 화면, 음성 키보드, Windows의 창이 함께 쓴다.

use serde::{Deserialize, Serialize};

use crate::{
    paint::{Colors, Shadow},
    say::settings as say,
    tokens::Tone,
};

/// [`appearance`](crate::say::terms::appearance)에서 고르는 것.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Appearance {
    /// 운영체제의 설정을 따른다.
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => say::system_default(),
            Self::Light => say::light(),
            Self::Dark => say::dark(),
        }
    }

    /// 어두운 모드로 그릴지 여부. `system`은 운영체제가 지금 어두운 모드인지 여부다.
    pub fn is_dark(self, system: bool) -> bool {
        match self {
            Self::System => system,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

impl Colors {
    /// 밝은 모드(0)와 어두운 모드(1)의 사이. 모드를 바꾸는 동안 쓴다.
    pub fn between(part: f32) -> Self {
        let (light, dark) = (Self::LIGHT, Self::DARK);
        if part <= 0.0 || part >= 1.0 {
            return if part <= 0.0 { light } else { dark };
        }
        let length = |a: f32, b: f32| a + (b - a) * part;
        let mut speakers = light.speakers;
        speakers.iter_mut().zip(dark.speakers).for_each(|(tone, dark)| {
            *tone = Tone { back: tone.back.mix(dark.back, part), ink: tone.ink.mix(dark.ink, part) };
        });
        Self {
            canvas: light.canvas.mix(dark.canvas, part),
            surface: light.surface.mix(dark.surface, part),
            raised: light.raised.mix(dark.raised, part),
            fill: light.fill.mix(dark.fill, part),
            bubble: light.bubble.mix(dark.bubble, part),
            line: light.line.mix(dark.line, part),
            ink: light.ink.mix(dark.ink, part),
            ink_2: light.ink_2.mix(dark.ink_2, part),
            ink_3: light.ink_3.mix(dark.ink_3, part),
            on_ink: light.on_ink.mix(dark.on_ink, part),
            accent: light.accent.mix(dark.accent, part),
            accent_soft: light.accent_soft.mix(dark.accent_soft, part),
            danger: light.danger.mix(dark.danger, part),
            pill: light.pill.mix(dark.pill, part),
            pill_fill: light.pill_fill.mix(dark.pill_fill, part),
            on_pill: light.on_pill.mix(dark.on_pill, part),
            on_pill_2: light.on_pill_2.mix(dark.on_pill_2, part),
            scrim: light.scrim.mix(dark.scrim, part),
            shadow: Shadow {
                drop: length(light.shadow.drop, dark.shadow.drop),
                blur: length(light.shadow.blur, dark.shadow.blur),
                color: light.shadow.color.mix(dark.shadow.color, part),
                edge: light.shadow.edge.mix(dark.shadow.edge, part),
            },
            speakers,
        }
    }

    /// 어두운 모드에 가까운지 여부.
    pub fn is_dark(&self) -> bool {
        self.canvas.0 & 0xff < 0x80
    }

    /// 두 모드의 사이 가운데 어디인지. 색이 다르면 이 값도 다르다. 바탕은 흰색과 검은색의 사이라 단계마다 다르다.
    pub fn tone(&self) -> u8 {
        self.canvas.0 as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_choice_follows_the_system() {
        let dark = |system| Appearance::ALL.map(|appearance| appearance.is_dark(system));
        assert_eq!((dark(false), dark(true)), ([false, false, true], [true, false, true]));
    }

    #[test]
    fn every_color_goes_from_one_mode_to_the_other() {
        assert_eq!((Colors::between(0.0), Colors::between(1.0)), (Colors::LIGHT, Colors::DARK));
        // 적지 않고 빠뜨린 색이 있으면 끝에 가서 한 번에 바뀐다.
        let (near, far) = (Colors::between(0.001), Colors::between(0.999));
        let apart = |a: &Colors, b: &Colors| {
            let list = |c: &Colors| {
                let own = [c.canvas, c.surface, c.raised, c.fill, c.bubble, c.line, c.ink, c.ink_2, c.ink_3, c.on_ink];
                let rest = [c.accent, c.accent_soft, c.danger, c.pill, c.pill_fill, c.on_pill, c.on_pill_2, c.scrim];
                let all = own
                    .into_iter()
                    .chain(rest)
                    .chain([c.shadow.color, c.shadow.edge])
                    .chain(c.speakers.into_iter().flat_map(|tone| [tone.back, tone.ink]));
                all.flat_map(|color| color.0.to_be_bytes()).collect::<Vec<_>>()
            };
            list(a).into_iter().zip(list(b)).map(|(a, b)| a.abs_diff(b)).max().unwrap()
        };
        assert!(apart(&near, &Colors::LIGHT) <= 1 && apart(&far, &Colors::DARK) <= 1);
        assert!(!near.is_dark() && far.is_dark());
        let tones: std::collections::BTreeSet<_> =
            (0..=100).map(|i| Colors::between(i as f32 / 100.0).tone()).collect();
        assert_eq!(tones.len(), 101);
    }
}
