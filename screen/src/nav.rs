//! 페이지가 바뀌는 방향. 돌아갈 때는 연 방향을 거꾸로 밟는다.

pub use verbatim_core::surface::Turn;

use crate::page::PageName;

impl PageName {
    /// 아래 막대에 표시할 탭.
    pub fn tab(self) -> Self {
        match self {
            Self::Models | Self::Compare | Self::Gestures | Self::Typing | Self::Shortcut => Self::Settings,
            Self::Record(_) | Self::Dictation => Self::History,
            tab => tab,
        }
    }

    /// 아래 막대에서 왼쪽부터 센 자리.
    pub fn index(self) -> usize {
        match self.tab() {
            Self::Home => 0,
            Self::History => 1,
            Self::Dictionary => 2,
            _ => 3,
        }
    }

    /// `from`에서 이 페이지를 열 때의 방향. `opened`는 `from`을 연 방향.
    pub(crate) fn turn(self, from: Self, opened: Turn) -> Turn {
        match self {
            Self::Dictation => Turn::Rise,
            _ if self.tab() != self => Turn::Deeper,
            // 하위 페이지에서 그 페이지가 속한 탭을 누르면 돌아가는 것이다.
            _ if from.tab() == self => opened.back(),
            _ => Turn::Side(self.index() > from.index()),
        }
    }
}
