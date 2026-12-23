//! 화면 사이의 이동과 뒤로 가기.

use leptos::prelude::*;
use verbatim_core::ipc::Command;

use crate::bridge;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    History,
    Dictionary,
    Settings,
    Models,
    /// 설정의 "고급".
    Tuning,
    /// 받아쓰고 있거나 방금 받아쓴 글.
    Dictation,
    /// 목록에서 연 기록.
    Record,
}

impl Page {
    /// 아래 막대에 표시할 탭.
    pub fn tab(self) -> Self {
        match self {
            Self::Models | Self::Tuning => Self::Settings,
            Self::Record | Self::Dictation => Self::History,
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
}

/// 화면이 바뀌는 방향. 돌아갈 때는 연 방향을 거꾸로 밟는다.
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
    /// 이 기록의 줄이 펼쳐진 화면.
    Unfold(u64),
    Fold(u64),
    /// 보던 것을 버리고 돌아간다.
    Drop,
}

impl Turn {
    fn back(self) -> Self {
        match self {
            Self::Side(right) => Self::Side(!right),
            Self::Rise => Self::Sink,
            Self::Unfold(record) => Self::Fold(record),
            _ => Self::Shallower,
        }
    }

    /// 새 화면이 지금 화면 위로 오는지 여부. 아니면 지금 화면이 걷히면서 아래의 화면이 드러난다.
    pub fn covers(self) -> bool {
        matches!(self, Self::Side(_) | Self::Deeper | Self::Rise | Self::Unfold(_))
    }
}

/// 지나온 화면 하나.
#[derive(Clone, Copy)]
struct Step {
    page: Page,
    /// 이 화면을 연 방향.
    turn: Turn,
    /// 이 화면을 떠날 때 스크롤한 위치. 돌아오면 그 위치를 보여 준다.
    scroll: i32,
}

/// 지금 보고 있는 화면.
#[derive(Clone, Copy)]
pub struct Nav {
    /// 지나온 화면. 끝이 지금 화면이고 처음은 항상 홈이다.
    path: RwSignal<Vec<Step>>,
    /// 마지막으로 화면이 바뀐 방향.
    turn: StoredValue<Turn>,
    /// 화면을 나가기 전에 먼저 닫을 것. 끝이 가장 나중에 연 것이다.
    layers: StoredValue<Vec<RwSignal<bool>>>,
}

impl Nav {
    pub fn new() -> Self {
        let home = Step { page: Page::Home, turn: Turn::Side(false), scroll: 0 };
        Self {
            path: RwSignal::new(vec![home]),
            turn: StoredValue::new(Turn::Side(false)),
            layers: StoredValue::default(),
        }
    }

    pub fn page(self) -> Page {
        self.path.with(|path| path.last().expect("home is always there").page)
    }

    /// 마지막으로 화면이 바뀐 방향.
    pub fn turn(self) -> Turn {
        self.turn.get_value()
    }

    /// `page`를 연다. 탭은 홈 바로 위에 열고 나머지는 지금 화면 위에 연다.
    pub fn open(self, page: Page) {
        self.go(page, if page == Page::Dictation { Turn::Rise } else { Turn::Deeper });
    }

    /// 목록의 줄을 눌러 그 기록을 `page`에 연다.
    pub fn unfold(self, page: Page, record: u64) {
        self.go(page, Turn::Unfold(record));
    }

    fn go(self, page: Page, turn: Turn) {
        let now = self.path.with_untracked(|path| *path.last().expect("home is always there"));
        if now.page == page {
            return;
        }
        let turn = match () {
            () if page.tab() != page => turn,
            // 하위 화면에서 그 화면이 속한 탭을 누르면 돌아가는 것이다.
            () if now.page.tab() == page => now.turn.back(),
            () => Turn::Side(page.index() > now.page.index()),
        };
        self.turn.set_value(turn);
        self.path.update(|path| {
            if page.tab() == page {
                path.truncate(1);
            }
            if path.last().is_none_or(|step| step.page != page) {
                path.push(Step { page, turn, scroll: 0 });
            }
        });
    }

    /// 앞 화면으로 돌아간다.
    pub fn back(self) {
        self.leave(Turn::back);
    }

    /// 보던 것을 버리고 앞 화면으로 돌아간다.
    pub fn drop_back(self) {
        self.leave(|_| Turn::Drop);
    }

    fn leave(self, turn: impl Fn(Turn) -> Turn) {
        if self.path.with_untracked(Vec::len) > 1 {
            self.path.update(|path| {
                if let Some(left) = path.pop() {
                    self.turn.set_value(turn(left.turn));
                }
            });
        }
    }

    /// 떠난 화면에서 스크롤한 위치를 적어 둔다. 화면이 바뀐 뒤에 부른다.
    pub fn remember(self, scroll: i32) {
        // 적어 둔 위치는 화면을 다시 열 때만 읽으므로 알리지 않는다.
        self.path.update_untracked(|path| {
            if let (true, [.., left, _]) = (self.turn().covers(), &mut path[..]) {
                left.scroll = scroll;
            }
        });
    }

    /// 지금 화면을 전에 떠날 때 스크롤한 위치.
    pub fn scroll(self) -> i32 {
        self.path.with_untracked(|path| path.last().map_or(0, |step| step.scroll))
    }

    /// 지금 컴포넌트가 화면에 있는 동안, `open`이 켜져 있을 때 뒤로 가기를 누르면 화면을 나가지 않고 `open`을 끈다.
    pub fn close_first(self, open: RwSignal<bool>) {
        self.layers.update_value(|layers| layers.push(open));
        on_cleanup(move || self.layers.update_value(|layers| layers.retain(|&layer| layer != open)));
    }

    /// 기기의 뒤로 가기. 홈에서는 앱을 끝내지 않고 홈 화면으로 나간다.
    pub fn press_back(self) {
        let layer = self.layers.with_value(|layers| layers.iter().rev().find(|open| open.get_untracked()).copied());
        if let Some(open) = layer {
            open.set(false);
        } else if self.path.with_untracked(Vec::len) > 1 {
            self.back();
        } else {
            bridge::send(Command::Leave);
        }
    }
}

pub fn nav() -> Nav {
    expect_context()
}
