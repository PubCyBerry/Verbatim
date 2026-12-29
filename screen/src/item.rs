//! 화면에 놓인 것 하나와, 그것을 누르면 하는 일.

use std::{fmt, rc::Rc, time::Duration};

use verbatim_core::{
    haptic::Haptic,
    ipc::Command,
    paint::{Color, Face, Letters, Painter, Rect, Spot},
};

use crate::{
    mark::{Mark, record},
    page::{PageName, Window},
    stage::{Next, Time},
};

/// 항목의 이름. 한 페이지 안에서 겹치지 않아야 한다.
///
/// 목록에서는 몇 번째인지가 아니라 기록이나 구간의 번호를 쓴다. 목록이 늘고 줄어도 초점과 움직임이 다른 항목으로 옮겨 가지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub &'static str, pub u64);

impl Id {
    /// 페이지에 하나뿐인 것.
    pub const fn one(kind: &'static str) -> Self {
        Self(kind, 0)
    }
}

/// 화면에 놓인 것 하나. 뒤에 적은 것이 앞에 적은 것의 위에 온다.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: Id,
    /// 누를 수 있는 곳이자, 화면 낭독기가 읽는 자리. 스크롤되는 것은 내용의 맨 위에서, [`Self::pinned`]인 것은 화면에서 잰다.
    pub rect: Rect,
    pub look: Look,
    /// 놓인 면. 카드 위의 줄, 줄 위의 스위치, 창 위의 내용처럼, 면이 움직이고 나타나고 눌리고 사라지는 대로 따라간다. `rect`는 면이
    /// 있어도 내용이나 화면에서 잰다. 면은 이 항목보다 앞에 적는다.
    pub on: Option<Id>,
    /// 스크롤해도 화면의 그 자리에 있는지 여부.
    pub pinned: bool,
    /// 그림자처럼 `rect`의 밖으로 나가는 폭.
    pub bleed: f32,
    /// 자리가 바뀌면 옮겨 가는 것을 보여 줄지 여부. 스스로 움직이는 [`Live`]는 끈다.
    pub glides: bool,
    /// 새로 생기거나 없어질 때의 모습.
    pub enter: Enter,
    /// 누를 수 없어도 뒤에 있는 것이 눌리지 않게 막을지 여부. 창과 아래 막대의 바탕에 켠다.
    pub solid: bool,
    /// 화면 낭독기로만 누를 수 있는지 여부. 손가락으로 누르는 자리가 따로 있을 때 켠다.
    pub for_reader: bool,
    pub press: Press,
    pub act: Option<Act>,
    /// 길게 누르면 하는 일.
    pub hold: Option<Act>,
    /// 떼는 순간이 아니라 닿는 순간 동작할지 여부. 말을 놓치지 않아야 하는 마이크 버튼만 켠다. 떼면 [`crate::Page::released`]로
    /// 알린다.
    pub at_once: bool,
    pub grab: Grab,
    /// 이 자리에 글을 적는다. 누르면 시스템의 입력란이 온다.
    pub field: Option<Field>,
    pub node: Option<Node>,
}

impl Item {
    /// 보이기만 하는 것.
    pub fn new(id: Id, rect: Rect, look: impl Into<Look>) -> Self {
        Self {
            id,
            rect,
            look: look.into(),
            on: None,
            pinned: false,
            bleed: 0.0,
            glides: true,
            enter: Enter::Grow,
            solid: false,
            for_reader: false,
            press: Press::None,
            act: None,
            hold: None,
            at_once: false,
            grab: Grab::None,
            field: None,
            node: None,
        }
    }

    /// `face` 위에 놓는다. 이미 다른 면 위에 있으면 그대로 둔다. 그 면이 `face` 위에 있다.
    pub fn on(self, face: Id) -> Self {
        Self { on: self.on.or(Some(face)), ..self }
    }

    pub fn act(self, act: Act, press: Press) -> Self {
        Self { act: Some(act), press, ..self }
    }

    pub fn node(self, role: Role, name: impl Into<String>) -> Self {
        Self { node: Some(Node::new(role, name)), ..self }
    }

    pub fn pinned(self) -> Self {
        Self { pinned: true, ..self }
    }
}

/// 항목의 모습. 자리는 [`Item::rect`]의 왼쪽 위에서 잰다.
#[derive(Clone)]
pub enum Look {
    /// 바뀌지 않는 그림. 앞서 그린 것과 다를 때만 다시 그린다.
    Marks(Vec<Mark>),
    /// 스스로 움직이는 것. 받아쓴 글, 파형, 마이크 막대처럼 모양이 바뀌는 것에 쓴다.
    Live(Rc<dyn Live>),
}

impl Look {
    /// 아무것도 그리지 않는다. 누르거나 읽기만 하는 자리에 쓴다.
    pub fn none() -> Self {
        Self::Marks(Vec::new())
    }

    pub fn paint(draw: impl FnOnce(&mut dyn Painter)) -> Self {
        Self::Marks(record(draw))
    }

    /// 그릴 것이 없는지 여부.
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Marks(marks) if marks.is_empty())
    }

    pub fn draw(&self, now: Time, painter: &mut dyn Painter) {
        match self {
            Self::Marks(marks) => marks.iter().for_each(|mark| mark.draw(painter)),
            Self::Live(live) => live.draw(now, painter),
        }
    }
}

impl From<Vec<Mark>> for Look {
    fn from(marks: Vec<Mark>) -> Self {
        Self::Marks(marks)
    }
}

impl fmt::Debug for Look {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Marks(marks) => marks.fmt(f),
            Self::Live(live) => write!(f, "Live({})", live.version()),
        }
    }
}

/// 시각에 따라 모습이 바뀌는 것. 어느 시각에 물어도 그때의 모습을 그려야 한다.
pub trait Live {
    /// 달라지면 [`Self::next`]와 관계없이 다시 그린다. 다른 것과 겹치지 않아야 한다.
    fn version(&self) -> u64;

    /// `now`에 그린 뒤 다음에 그릴 때.
    fn next(&self, now: Time) -> Next;

    fn draw(&self, now: Time, painter: &mut dyn Painter);

    /// 이 항목을 누르기 시작했거나(`on`) 뗐다. 모습이 바뀌면 [`Self::version`]도 달라져야 한다.
    fn pressed(&self, _on: bool, _now: Time) {}

    /// [`Item::rect`]에서 옮긴 거리와, 그 거리가 바뀌는 마지막 때. 자리만 바뀌는 동안에는 다시 그리지 않는다.
    fn shift(&self, _now: Time) -> ((f32, f32), Time) {
        ((0.0, 0.0), Time::ZERO)
    }
}

/// 항목이 나타나는 모습. 사라질 때는 거꾸로 한다. 페이지를 열거나 스크롤해서 보이게 된 것은 움직이지 않는다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Enter {
    None,
    Fade,
    /// 조금 커지며 나타난다. 목록의 줄에 쓴다.
    Grow,
    /// 이만큼 떨어진 곳에서 옮겨 온다. 패널은 패널의 높이만큼 아래에서 올라온다.
    Slide(f32, f32),
    /// 화면의 이 점을 중심으로 커지며 나타난다. 대화 상자의 항목은 모두 같은 점을 쓴다.
    Pop((f32, f32)),
}

/// 누르고 있는 동안의 모습.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    None,
    /// 버튼처럼 작은 것이 줄어든다(`spring::PRESSED`).
    Small,
    /// 줄처럼 넓은 것이 조금 줄어든다(`spring::PRESSED_WIDE`).
    Wide,
}

/// 항목을 끌 수 있는 방향. 그 방향으로 움직이면 스크롤하지 않고 [`crate::Page::dragged`]로 알린다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    None,
    Across,
    Down,
    /// 옆으로 끌거나, 움직이지 않고 누른 것. 값을 고르는 막대에 쓴다. 막대 위에서 위아래로 밀면 스크롤한다.
    Tap,
}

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
    /// 화면 아래에 잠깐 보이는 알림. `undo`가 있으면 "되돌리기"를 함께 보여 주고, 누르면 그것을 앱에
    /// 시킨다.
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
    /// 앱을 끝내지 않고 홈 화면으로 나간다.
    Leave,
}

/// 글을 적는 칸. 글과 커서는 시스템의 입력란이 그리고, 칸의 바탕과 안내 글은 화면이 그린다.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// 글이 놓이는 자리. 화면이 채운다.
    pub rect: Rect,
    pub text: String,
    /// 화면 낭독기가 읽는 이름.
    pub name: String,
    pub face: Face,
    pub keys: Keys,
    /// 주소나 계좌처럼 키보드가 배우지 않아야 하는 글인지 여부.
    pub private: bool,
    /// 여러 줄을 적는 칸에서 글의 위에 비우는 높이. 한 줄이면 가운데에 놓으므로 쓰지 않는다.
    pub above: f32,
    /// 나타날 때 바로 키보드를 열지 여부.
    pub opens: bool,
    /// 적은 글과 커서를 이만큼 뒤에 보인다. 키보드는 기다리지 않고 연다.
    pub waits: Duration,
}

/// 화면 키보드의 완료 버튼.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    Done,
    Next,
    Search,
    /// 줄을 바꾼다. 여러 줄을 적는 칸이다.
    Enter,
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

/// 화면 낭독기가 읽는 것.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub role: Role,
    pub name: String,
    /// 이름 뒤에 읽는 지금 값.
    pub value: Option<String>,
    /// 막대로 고르는 값의 처음과 끝, 지금 값.
    pub range: Option<(f32, f32, f32)>,
    /// 켜졌는지. 켜고 끄거나 고르는 것이 아니면 `None`.
    pub on: Option<bool>,
    pub enabled: bool,
    /// 바뀌면 초점이 없어도 읽을지 여부.
    pub live: bool,
}

impl Node {
    pub fn new(role: Role, name: impl Into<String>) -> Self {
        Self { role, name: name.into(), value: None, range: None, on: None, enabled: true, live: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Text,
    Heading,
    Button,
    Switch,
    /// 여럿 가운데 하나를 고르는 것.
    Radio,
    Tab,
    Field,
    Slider,
    Progress,
    Link,
}
