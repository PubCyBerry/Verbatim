//! 페이지가 바뀌는 방향. 돌아갈 때는 연 방향을 거꾸로 밟는다.

use crate::{item::Id, page::PageName};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// 옆의 탭. 오른쪽 탭으로 가면 `true`.
    Side(bool),
    /// 줄을 눌러 그 안으로.
    Deeper,
    Shallower,
    /// 마이크 버튼에서 올라온 받아쓰는 화면.
    Rise,
    Sink,
    /// 이 줄이 펼쳐진 페이지.
    Unfold(Id),
    Fold(Id),
    /// 보던 것을 버리고 돌아간다.
    Drop,
}

impl Turn {
    pub fn back(self) -> Self {
        match self {
            Self::Side(right) => Self::Side(!right),
            Self::Rise => Self::Sink,
            Self::Unfold(row) => Self::Fold(row),
            _ => Self::Shallower,
        }
    }

    /// 새 페이지가 지금 페이지 위로 오는지 여부. 아니면 지금 페이지가 걷히면서 아래의 페이지가 드러난다.
    pub fn covers(self) -> bool {
        matches!(self, Self::Side(_) | Self::Deeper | Self::Rise | Self::Unfold(_))
    }
}

impl PageName {
    /// 아래 막대에 표시할 탭.
    pub fn tab(self) -> Self {
        match self {
            Self::Models | Self::Compare | Self::Gestures | Self::Typing | Self::Tuning => Self::Settings,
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
