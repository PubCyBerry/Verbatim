//! 조작에 맞춰 내는 진동.
//!
//! 진동의 세기와 길이는 기기가 종류에 맞게 정하고, 시스템에서 터치 진동을 껐으면 울리지 않는다.

use serde::{Deserialize, Serialize};

/// 진동의 종류. 이름은 느낌이 아니라 일어난 일을 나타낸다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Haptic {
    /// 값이 한 단계 바뀌었거나 여럿 가운데 하나를 골랐다.
    Tick,
    /// 여기서 손을 떼면 닫히거나 치워지는 선을 넘었다.
    Threshold,
    On,
    Off,
    /// 듣기 시작했다.
    Start,
    /// 듣기를 마쳤다.
    Done,
    /// 글이나 기록을 버렸다.
    Discard,
}

impl Haptic {
    /// Android의 `HapticFeedbackConstants`. `sdk`는 기기의 API level.
    pub fn code(self, sdk: i32) -> i32 {
        let since_34 = |new, old| if sdk >= 34 { new } else { old };
        match self {
            // SEGMENT_FREQUENT_TICK, CLOCK_TICK
            Self::Tick => since_34(27, 4),
            // GESTURE_THRESHOLD_ACTIVATE, CONTEXT_CLICK
            Self::Threshold => since_34(23, 6),
            // TOGGLE_ON, CONTEXT_CLICK
            Self::On => since_34(21, 6),
            // TOGGLE_OFF, CLOCK_TICK
            Self::Off => since_34(22, 4),
            // VIRTUAL_KEY
            Self::Start => 1,
            // CONFIRM
            Self::Done => 16,
            // REJECT
            Self::Discard => 17,
        }
    }
}
