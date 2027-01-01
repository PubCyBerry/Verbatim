//! 화면에 놓인 것을 누르면 하는 일.

pub use verbatim_core::surface::item::{Enter, Field, Grab, Id, Keys, Live, Look, Node, Press, Role};
use verbatim_core::{
    haptic::Haptic,
    ipc::Command,
    paint::{Color, Face, Letters, Spot},
};

use crate::page::{PageName, Window};

/// 화면에 놓인 것 하나.
pub type Item = verbatim_core::surface::item::Item<Act>;

/// 끄는 동안의 손가락.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    /// 항목의 왼쪽 위에서 잰 지금 자리.
    pub at: (f32, f32),
    /// 끌기 시작한 곳에서 옮긴 거리.
    pub by: (f32, f32),
    /// 지금 속도(px/s).
    pub velocity: (f32, f32),
    /// 손을 떼었는지 여부.
    pub ended: bool,
}

/// 하는 일. 항목을 누르거나 페이지가 돌려주면 [`crate::Screen`]이 한다.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// 이 항목이 있는 페이지가 [`crate::Page::act`]에서 정한다.
    Own(&'static str, u64),
    Do(Order),
    /// 받아쓰는 화면은 아래에서 올라오고, 하위 페이지는 옆에서 온다.
    Open(PageName),
    /// 페이지를 열고 이 항목이 보이는 곳까지 스크롤해 둔다.
    OpenAt(PageName, Id),
    /// 목록의 줄 `row`를 펼쳐 페이지를 연다. 줄은 페이지에서 고정되지 않은 첫 항목의 자리로 옮겨 가고, 돌아올 때는 거꾸로 접힌다.
    Unfold {
        page: PageName,
        row: Id,
    },
    Show(Window),
    /// 기록을 읽은 뒤에 [`Window::Listed`]를 연다. 먼저 열면 내용이 뒤늦게 하나씩 들어온다.
    Offer(u64),
    /// 창이 부르면 그 창을 닫고, 페이지나 막대가 부르면 열린 창을 모두 닫고 앞 페이지로 돌아간다.
    Back,
    /// 같은 페이지나 창의 다른 칸에 글을 적는다.
    Focus(Id),
    /// 보던 것을 버리고 앞 페이지로 돌아간다.
    Drop,
    /// 화면 아래에 잠깐 보이는 알림. `undo`가 있으면 그 버튼([`Command::notice_label`])을 함께 보여 주고, 누르면
    /// 그것을 앱에 시킨다.
    Notice {
        text: String,
        undo: Option<Command>,
    },
}

/// 화면이 앱에 시키는 일.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// 제어부에 보낸다. 파일을 읽거나 다른 스레드를 기다릴 수 있으므로 UI 스레드에서 실행하지 않는다.
    Ask(Command),
    /// 다른 스레드에서 폭을 재어 [`crate::Screen::measured`]로 돌려준다.
    Measure(Vec<(Letters, Face)>),
    /// 이 자리에 시스템의 입력란을 놓거나 옮긴다. `None`이면 없앤다.
    Edit(Option<Field>),
    /// 칸이 움직이는 동안 입력란을 [`Field::rect`]에서 이만큼 옮겨 그린다. 시스템의 입력란은 층이 아니라서 스스로 따라오지 않는다.
    CarryField(f32, f32),
    /// 글 고르기를 시작하거나 끝낸다.
    Select(Option<Selection>),
    /// 고르는 동안 화면이 스크롤되었다. 고르는 글을 아래로 이만큼 옮긴다.
    SlideSelection(f32),
    Copy(String),
    Feel(Haptic),
}

/// 길게 눌러 고르기 시작한 글.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// 고를 수 있는 문단. 위에서부터 차례로.
    pub blocks: Vec<TextBlock>,
    /// 고른 곳의 처음과 끝. 문단의 차례와 그 문단의 글에서의 자리(UTF-16)다.
    pub from: (usize, usize),
    pub to: (usize, usize),
    /// 글이 보이는 곳의 위와 아래. 손잡이와 메뉴는 이 밖에서 보이지 않는다.
    pub seen: (f32, f32),
    /// 글이 창이나 말풍선처럼 불투명한 면에 있으면, 고른 곳에 덮는 색. 고른 면을 글의 아래에 깔 수 없어 위에 덮는다.
    pub veil: Option<Color>,
}

/// 고를 수 있는 문단 하나.
#[derive(Clone, Debug, PartialEq)]
pub struct TextBlock {
    pub letters: Letters,
    pub face: Face,
    /// 줄의 자리. 화면의 왼쪽 위에서 잰다.
    pub spots: Vec<Spot>,
}
