//! 페이지가 바뀌는 방향. 돌아갈 때는 연 방향을 거꾸로 밟는다.

pub use verbatim_core::surface::Turn;

use crate::page::PageName;

/// 아래 막대의 탭. 왼쪽부터 있다.
const TABS: [PageName; 4] = [PageName::Home, PageName::History, PageName::Dictionary, PageName::Settings];

impl PageName {
    /// 아래 막대에 표시할 탭. 뒤로 가면 여기로 돌아온다. 페이지를 모두 적어, 새로 더하고 빠뜨리면 컴파일되지 않게 한다.
    pub fn tab(self) -> Self {
        match self {
            Self::Home => Self::Home,
            Self::History | Self::Record(_) | Self::Dictation => Self::History,
            Self::Dictionary => Self::Dictionary,
            Self::Settings
            | Self::Models
            | Self::Writers
            | Self::Compare
            | Self::Gestures
            | Self::Typing
            | Self::Autofill
            | Self::People
            | Self::About
            | Self::Shortcut => Self::Settings,
        }
    }

    /// 아래 막대에서 왼쪽부터 센 자리.
    pub fn index(self) -> usize {
        TABS.iter().position(|&tab| tab == self.tab()).expect("every page belongs to a tab")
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Act, Screen, Shape, Time,
        fake::{FakeCalendar, FakeStage},
        sample::pages,
    };

    /// 탭이 아닌 페이지에서 뒤로 가면 그 페이지가 속한 탭이다. 탭에 잘못 넣은 페이지는 홈으로 간다.
    #[test]
    fn going_back_leads_to_the_tab_the_page_belongs_to() {
        let shape = Shape {
            width: 360.0,
            height: 800.0,
            density: 1.0,
            insets: [24.0, 0.0, 16.0, 0.0],
            typing: false,
            dark: false,
            reduced: true,
        };
        let inside: Vec<_> = pages(7).into_iter().filter(|(.., page)| !TABS.contains(page)).collect();
        for (key, _, page) in inside {
            let tab = if matches!(page, PageName::Record(_) | PageName::Dictation) {
                PageName::History
            } else {
                PageName::Settings
            };
            let (mut screen, mut stage) = (Screen::new(Box::new(FakeCalendar), shape), FakeStage::new());
            for name in [tab, page] {
                screen.go(Act::Open(name), Time::ZERO);
                screen.frame(Time::ZERO, &mut stage);
            }
            assert_eq!(screen.page_name(), page, "{key}");
            assert!(screen.back(Time::ZERO), "{key}");
            assert_eq!(screen.page_name(), tab, "{key}");
        }
    }
}
