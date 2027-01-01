//! 사용자가 고르는 키의 동작과 느낌. 설정의 "제스처 및 피드백"이다.

use std::ops::RangeInclusive;

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{IntoDeserializer, value::Error},
};

use crate::say::{self, terms};

/// 지우기를 누르고 있을 때 지우는 빠르기.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pace {
    Slow,
    Normal,
    #[default]
    Fast,
}

/// 한글과 영문을 바꾸는 방법.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Switch {
    #[default]
    Both,
    /// 한/영 키만 쓴다.
    Key,
    /// 띄어쓰기를 옆으로 밀기만 쓴다. 한/영 키는 없다.
    Swipe,
}

impl Switch {
    pub const ALL: [Self; 3] = [Self::Both, Self::Key, Self::Swipe];

    pub fn label(self) -> &'static str {
        match self {
            Self::Both => say::settings::switch_both(),
            Self::Key => terms::language_key(),
            Self::Swipe => say::settings::switch_swipe(),
        }
    }

    /// 한/영 키를 두는지 여부.
    pub fn has_key(self) -> bool {
        self != Self::Swipe
    }

    /// 고른 방법에서 쓸 수 없게 되는 것.
    pub fn note(self) -> Option<&'static str> {
        (!self.has_key()).then_some(say::settings::switch_swipe_note())
    }

    /// 띄어쓰기를 옆으로 밀면 언어가 바뀌는지 여부.
    pub fn swipes(self) -> bool {
        self != Self::Key
    }
}

/// 한 손으로 칠 때 버튼을 옮기는 쪽.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Grip {
    /// 치는 모습을 보고 고른다.
    #[default]
    Auto,
    Left,
    Right,
    /// 옮기지 않는다.
    Off,
}

impl Grip {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Left, Self::Right, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => say::settings::grip_auto(),
            Self::Left => say::settings::grip_left(),
            Self::Right => say::settings::grip_right(),
            Self::Off => say::settings::grip_center(),
        }
    }
}

/// 지우기를 되풀이하는 시간(ms).
#[derive(Clone, Copy, Debug)]
pub struct Repeat {
    /// 되풀이하기 시작하는 시간.
    pub after: u64,
    /// 글자를 지우는 처음 간격과 가장 짧은 간격.
    pub first: u64,
    pub last: u64,
    /// 낱말을 지우는 간격. 읽고 멈출 수 있도록 글자보다 느리다.
    pub word: u64,
    /// 글자를 지우는 동안의 진동 간격. 이보다 자주 울리면 뭉개진다.
    pub rumble: u64,
}

impl Pace {
    pub const ALL: [Self; 3] = [Self::Slow, Self::Normal, Self::Fast];

    pub fn label(self) -> &'static str {
        match self {
            Self::Slow => say::settings::slow(),
            Self::Normal => say::settings::normal(),
            Self::Fast => say::settings::fast(),
        }
    }

    pub fn repeat(self) -> Repeat {
        match self {
            Self::Slow => Repeat { after: 500, first: 100, last: 100, word: 260, rumble: 100 },
            Self::Normal => Repeat { after: 400, first: 70, last: 35, word: 180, rumble: 80 },
            Self::Fast => Repeat { after: 300, first: 50, last: 25, word: 120, rumble: 80 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gestures {
    /// 키 위에서 옆으로 밀면 커서를 옮길지 여부.
    pub slide: bool,
    /// 길게 누른 것으로 보는 시간(ms). [`Self::HOLDS`]에서 [`Self::HOLD_STEP`]마다 고른다.
    pub hold_ms: u32,
    #[serde(deserialize_with = "known_or_default")]
    pub erase: Pace,
    #[serde(deserialize_with = "known_or_default")]
    pub switch: Switch,
    #[serde(deserialize_with = "known_or_default")]
    pub grip: Grip,
    /// 휴대폰을 옆으로 빠르게 돌리면 음성 판의 고리를 그쪽으로 옮길지 여부. `grip`이 [`Grip::Auto`]일 때만 쓴다.
    pub flick: bool,
    /// 음성 판의 고리를 끌어다 둔 높이. 고리의 아래에 두는 dp이고, 0이면 입력란을 가리지 않는 가장 낮은 곳에 둔다.
    pub height: u16,
    /// 띄어쓰기 키를 길게 누르면 커서를 옮길지 여부.
    pub space: bool,
    /// 진동의 세기. 0이면 울리지 않고 [`Self::STRONGEST`]가 가장 세다.
    pub buzz: u8,
}

impl Default for Gestures {
    fn default() -> Self {
        Self {
            slide: true,
            hold_ms: 150,
            erase: Pace::default(),
            switch: Switch::default(),
            grip: Grip::default(),
            flick: false,
            height: 0,
            space: true,
            buzz: 4,
        }
    }
}

/// 다른 버전의 앱이 저장한 이름이면 기본값으로 읽는다.
fn known_or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    let name = String::deserialize(deserializer)?;
    Ok(T::deserialize(IntoDeserializer::<Error>::into_deserializer(name)).unwrap_or_default())
}

impl Gestures {
    pub const HOLDS: RangeInclusive<u32> = 100..=500;
    pub const HOLD_STEP: u32 = 50;
    pub const STRONGEST: u8 = 5;

    /// 밀거나 길게 눌렀을 때 하는 일의 이름.
    pub fn cursor_label(on: bool) -> &'static str {
        if on { say::settings::moves_cursor() } else { say::settings::gesture_off() }
    }

    /// 예: "0.15초".
    pub fn hold_label(ms: u32) -> String {
        say::settings::hold_time(ms)
    }

    /// 예: "4단계".
    pub fn buzz_label(level: u32) -> String {
        if level == 0 { say::settings::buzz_off().to_owned() } else { say::settings::buzz_level(level) }
    }

    /// 고를 수 있는 값으로 맞춘 것.
    pub fn fitted(self) -> Self {
        let hold_ms = self.hold_ms.clamp(*Self::HOLDS.start(), *Self::HOLDS.end());
        let hold_ms = (hold_ms + Self::HOLD_STEP / 2) / Self::HOLD_STEP * Self::HOLD_STEP;
        Self { hold_ms, buzz: self.buzz.min(Self::STRONGEST), ..self }
    }
}
