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
    /// 설정의 "제스처 및 피드백".
    Gestures,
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
            Self::Models | Self::Gestures | Self::Tuning => Self::Settings,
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

/// 지나온 화면과 마지막으로 옮겨 간 방법.
struct Path {
    /// 끝이 지금 화면이고 처음은 항상 홈이다.
    steps: Vec<Step>,
    /// 마지막으로 화면이 바뀐 방향.
    turn: Turn,
    /// 바뀌기 전의 화면.
    left: Page,
}

impl Path {
    fn new() -> Self {
        let turn = Turn::Side(false);
        Self { steps: vec![Step { page: Page::Home, turn, scroll: 0 }], turn, left: Page::Home }
    }

    fn now(&self) -> Step {
        *self.steps.last().expect("home is always there")
    }

    /// 탭은 홈 바로 위에 열고 나머지는 지금 화면 위에 연다. 이미 보고 있는 화면이면 `false`.
    fn open(&mut self, page: Page, turn: Turn) -> bool {
        let now = self.now();
        if now.page == page {
            return false;
        }
        self.left = now.page;
        self.turn = match () {
            () if page.tab() != page => turn,
            // 하위 화면에서 그 화면이 속한 탭을 누르면 돌아가는 것이다.
            () if now.page.tab() == page => now.turn.back(),
            () => Turn::Side(page.index() > now.page.index()),
        };
        if page.tab() == page {
            self.steps.truncate(1);
        }
        if self.now().page != page {
            self.steps.push(Step { page, turn: self.turn, scroll: 0 });
        }
        true
    }

    /// 앞 화면으로 돌아간다. 홈이면 `false`.
    fn leave(&mut self, turn: impl Fn(Turn) -> Turn) -> bool {
        let [.., _, now] = self.steps[..] else { return false };
        (self.left, self.turn) = (now.page, turn(now.turn));
        self.steps.pop();
        true
    }

    /// 떠난 화면이 아래에 남아 있으면 그 화면에서 스크롤한 위치를 적어 둔다. 탭을 옮기면 떠난 화면은 남지 않는다.
    fn remember(&mut self, scroll: i32) {
        if let Some((_, below)) = self.steps.split_last_mut()
            && let Some(step) = below.iter_mut().rfind(|step| step.page == self.left)
        {
            step.scroll = scroll;
        }
    }
}

/// 지금 보고 있는 화면.
#[derive(Clone, Copy)]
pub struct Nav {
    path: RwSignal<Path>,
    /// 화면을 나가기 전에 먼저 닫을 것. 끝이 가장 나중에 연 것이다.
    layers: StoredValue<Vec<RwSignal<bool>>>,
    /// 다음에 여는 화면에서 보일 곳까지 스크롤할 요소의 id.
    seek: StoredValue<Option<&'static str>>,
}

impl Nav {
    pub fn new() -> Self {
        Self { path: RwSignal::new(Path::new()), layers: StoredValue::default(), seek: StoredValue::default() }
    }

    pub fn page(self) -> Page {
        self.path.with(|path| path.now().page)
    }

    /// 마지막으로 화면이 바뀐 방향.
    pub fn turn(self) -> Turn {
        self.path.with_untracked(|path| path.turn)
    }

    /// `page`를 연다.
    pub fn open(self, page: Page) {
        self.go(page, if page == Page::Dictation { Turn::Rise } else { Turn::Deeper });
    }

    /// `page`를 열고 `id`인 요소가 보이는 곳까지 스크롤해 둔다.
    pub fn open_at(self, page: Page, id: &'static str) {
        self.seek.set_value(Some(id));
        self.open(page);
    }

    /// [`Self::open_at`]에서 정한 요소의 id. 한 번만 준다.
    pub fn sought(self) -> Option<&'static str> {
        self.seek.try_update_value(Option::take).flatten()
    }

    /// 목록의 줄을 눌러 그 기록을 `page`에 연다.
    pub fn unfold(self, page: Page, record: u64) {
        self.go(page, Turn::Unfold(record));
    }

    fn go(self, page: Page, turn: Turn) {
        self.path.maybe_update(|path| path.open(page, turn));
    }

    /// 앞 화면으로 돌아간다.
    pub fn back(self) {
        self.path.maybe_update(|path| path.leave(Turn::back));
    }

    /// 보던 것을 버리고 앞 화면으로 돌아간다.
    pub fn drop_back(self) {
        self.path.maybe_update(|path| path.leave(|_| Turn::Drop));
    }

    /// 떠난 화면에서 스크롤한 위치를 적어 둔다. 화면이 바뀐 뒤에 부른다.
    pub fn remember(self, scroll: i32) {
        // 적어 둔 위치는 화면을 다시 열 때만 읽으므로 알리지 않는다.
        self.path.update_untracked(|path| path.remember(scroll));
    }

    /// 지금 화면을 전에 떠날 때 스크롤한 위치.
    pub fn scroll(self) -> i32 {
        self.path.with_untracked(|path| path.now().scroll)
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
        } else if self.path.with_untracked(|path| path.steps.len()) > 1 {
            self.back();
        } else {
            bridge::send(Command::Leave);
        }
    }
}

pub fn nav() -> Nav {
    expect_context()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 화면을 옮기고, 떠난 화면을 `scroll`만큼 스크롤했던 것으로 적는다. 결과는 옮긴 화면을 보여 줄 위치.
    fn open(path: &mut Path, page: Page, scroll: i32) -> i32 {
        assert!(path.open(page, Turn::Deeper));
        path.remember(scroll);
        path.now().scroll
    }

    fn back(path: &mut Path, scroll: i32) -> i32 {
        assert!(path.leave(Turn::back));
        path.remember(scroll);
        path.now().scroll
    }

    #[test]
    fn home_opens_where_it_was_left_after_visiting_other_tabs() {
        let mut path = Path::new();
        assert_eq!(open(&mut path, Page::History, 120), 0);
        assert_eq!(open(&mut path, Page::Dictionary, 900), 0);
        assert_eq!(open(&mut path, Page::Settings, 40), 0);
        assert_eq!(open(&mut path, Page::Home, 7), 120);
    }

    #[test]
    fn a_page_opens_where_it_was_left_when_coming_back() {
        let mut path = Path::new();
        open(&mut path, Page::Settings, 0);
        assert_eq!(open(&mut path, Page::Models, 300), 0);
        assert_eq!(back(&mut path, 80), 300);
        assert_eq!(back(&mut path, 310), 0);
        assert!(!path.leave(Turn::back));
    }

    #[test]
    fn pressing_the_tab_of_an_open_record_starts_the_tab_over() {
        let mut path = Path::new();
        open(&mut path, Page::History, 0);
        open(&mut path, Page::Record, 500);
        assert_eq!(open(&mut path, Page::History, 60), 0);
        assert!(!path.open(Page::History, Turn::Deeper));
        assert_eq!(path.steps.len(), 2);
    }
}
