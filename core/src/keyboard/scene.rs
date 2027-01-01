//! 음성 키보드의 화면. 무엇이 어디에 있고, 누르면 무슨 일을 하는지 정한다. 그리는 것은 `draw.rs`에 있다.
//!
//! 위에는 얇은 줄이, 아래에는 판이 있다. 판은 음성 판이나 자판이고, 모두 [`Keys`]의 판 위에 놓인다. 마이크 버튼은 판과 상태에
//! 따라 자리와 크기가 바뀌는 하나의 막대다. 음성 판에서는 가운데에 있고, 듣는 동안 자판을 열면 위의 줄로 올라간다.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    f32::consts::PI,
};

use super::{
    Face,
    card::Card,
    clipping::Clip,
    draw::{mix, part},
    fading::{Fades, Part},
    fan::Fan,
    moving::{Moving, Scroll, Wave},
    paint::{Rect, Theme},
    sliding::Sliding,
};
use crate::tokens::{self, S1, S2, S6, S8, S10};
use crate::{
    catalog::LANGUAGES,
    clip::Preview,
    haptic::Haptic,
    ipc::Level,
    keys::{
        self, Action, Board, Code, Cursor, Editor, Erasing, Gestures, Key, Keys, Kind, Layer, Shared, Shortcut, Side,
        Wide, emoji,
    },
    reader::Entry,
    say,
    spring::{COME, GLIDE, LEAVE, MORPH, Place, SLIDE, SNAP, STRETCH, Spring, TOUCH, stretch, throw},
};

/// 이보다 오래 누르고 있으면 누르는 동안만 받아쓰는 것으로 보고, 손을 떼는 순간 멈춘다(ms).
const HOLD: u64 = 400;

/// 제안한 낱말을 이만큼 누르고 있으면 잊는다(ms).
const FORGET: u64 = 600;

/// 휴대폰에서 판의 가장 넓은 폭(dp).
const WIDEST: f32 = 640.0;

/// 넓은 화면에서 천지인 판과 거기에서 연 판의 가장 넓은 폭(dp). 한 줄에 키가 넷뿐이라 더 넓히면 키가 옆으로 늘어진다. 가장
/// 좁은 마침표와 마이크 키가 44 dp가 되는 폭이다.
const WIDEST_CHEONJIIN: f32 = 464.0;

/// 짧은 변이 이 값(dp) 이상이면 태블릿처럼 넓은 화면이다. 새 화면과 같은 기준이다.
const LARGE: f32 = 600.0;

/// 넓은 화면에서 키보드가 차지하는 가장 큰 높이. 화면의 높이에 대한 비율이다.
const TALLEST: f32 = 0.405;

/// 판의 아래에 비워 두는 높이(dp). 넓은 화면에서는 조금 더 둔다.
const BELOW: f32 = 5.0;
const BELOW_LARGE: f32 = 7.0;

/// 키의 양옆에 두는 틈(dp).
const BESIDE: f32 = 2.5;
const BESIDE_LARGE: f32 = 4.1;

/// 말한 글을 정리하는 답을 이만큼(ms) 기다린 뒤에 기다리고 있음을 보여 준다. 답은 대개 그 전에 온다.
const PATIENT: u64 = 1000;
/// 띄어쓰기를 이만큼(dp) 밀면 다음 언어의 이름이 가운데에 온다.
const SPAN: f32 = 40.0;

/// 알림을 보여 주는 시간(ms).
const NOTICE: u64 = 4000;

/// 그 자리에 있던 것이 다른 것으로 바뀐 뒤 누른 것을 받지 않는 시간(ms). 앞의 것을 누르려던 손가락이다. 새로 나온 것을 보고
/// 누르는 데는 이보다 오래 걸린다고 본다.
const SETTLE: u64 = 300;

/// 글을 보내거나 지우거나 복사한 것을 넣는 것처럼 되돌리기 어려운 것과, 두 번 두드려 누르므로 손가락보다 늦게 오는 화면 낭독기에서의 [`SETTLE`].
/// 복사한 것은 비밀번호일 수도 있다.
const SETTLE_LONG: u64 = 1000;

/// 두 번 두드린 것으로 보는 가장 긴 사이(ms).
const TWICE: u64 = 400;
/// 다른 것을 누른 뒤 이만큼(ms) 쉬어야 빈 곳을 두드린 것으로 본다. 치다가 키보다 조금 위를 거듭 누른 것은 두드린 것이 아니다.
const PAUSE: u64 = 600;

/// 할 수 없는 일을 시킨 버튼을 어둡게 두는 시간(ms)과, 그 처음에 좌우로 흔드는 시간.
const REFUSE: u64 = 1000;
const SHAKE: u64 = 360;

/// 듣기를 시킨 뒤 앱이 답하기를 기다리는 시간(ms).
const ANSWER: u64 = 500;

/// 자판의 위의 줄에서 오른쪽 끝에 있을 때의 마이크 버튼의 폭(dp).
pub(super) const MIC: f32 = 52.0;

/// 가운데에 있을 때의 마이크 버튼의 폭(dp).
const MIC_WIDE: f32 = 120.0;
/// 손이 정해졌을 때의 마이크 버튼의 폭(dp). 치든 안 치든 그대로다. 좁은 화면에서는 글이 들어갈 자리를 남기려고 [`MIC`]까지 줄인다.
const MIC_LONG: f32 = 2.0 * S10;
/// 위의 줄의 버튼 하나의 폭(dp).
const SEAT: f32 = 44.0;

/// 음성 판에서 마이크 버튼을 둘러싼 고리의 가장 큰 반지름과 버튼 사이의 틈(dp).
const RING: f32 = 110.0;
const RING_GAP: f32 = 5.0;

/// 고리의 바깥에 두는 버튼의 크기(dp).
const MOON: f32 = 38.0;

/// 띄운 고리의 아래에 두는 높이(dp). 입력란의 자리를 알려 주지 않는 앱에서 쓴다.
const LIFT: f32 = 84.0;

/// 입력란의 자리를 알면 입력란과 고리의 사이에 두는 높이(dp). 보내기 버튼은 대개 입력란의 옆에 있다.
const ABOVE: f32 = 10.0;

/// 고리의 아래에 두는 가장 작은 높이(dp).
const LOWEST: f32 = 12.0;

/// 시스템이 뒤로 가기 손짓을 받지 않게 해 주는 가장 큰 높이(dp).
const CLAIMED: f32 = 200.0;

/// 고리를 이만큼(dp)보다 적게 옮긴 쪽은 그대로 둔 것으로 본다. 더 멀리 옮긴 쪽에 견준 비율이 [`BENT`]보다 작아도 그렇다. 엄지는 둥글게
/// 움직이므로 한쪽으로 옮겨도 다른 쪽으로 휜다.
const KEPT: f32 = 24.0;
const BENT: f32 = 0.5;

/// 입력란의 아래 끝이 자판의 위 끝에서 이만큼(dp) 안에 있으면, 앱이 자판에 맞춰 놓은 것이다.
const DOCKED: f32 = 72.0;

/// 고리를 띄운 뒤 앱이 새 자리를 알려 주기를 기다리는 시간(ms).
const SETTLING: u64 = 300;

/// 이보다 높은(dp) 입력란은 화면을 채운 것으로 보고 커서가 있는 줄만 피한다.
const TALL: f32 = 200.0;

/// 띄운 고리의 그림자가 들어가는 높이(dp).
pub(super) const SHADE: f32 = 10.0;

/// 음성 판의 맨 아래에 알릴 글을 적는 줄의 높이와, 고리를 띄웠을 때 그 글을 담는 알약의 높이(dp).
const STATUS: f32 = 30.0;
const BUBBLE: f32 = 40.0;

/// 이만큼(dp) 움직이면 고리를 끄는 것으로 본다. 마이크 버튼에서는 말하는 동안 손가락이 흔들려도 끌리지 않게 더 멀다.
const GRAB: f32 = 14.0;
const GRAB_MIC: f32 = 28.0;

/// 마이크 버튼을 누르고 이만큼(ms) 지난 뒤에 움직이면 누르고 말하는 중이다.
const GRAB_WITHIN: u64 = 1200;

/// 고리를 위아래로 끌 때 따라가는 가장 먼 거리(dp)와, 손을 뗀 빠르기를 재는 시간(ms).
const PULL: f32 = 36.0;
const TRAIL: u64 = 90;

/// 고리에 있는 버튼의 차례.
pub(super) const BOARD: usize = 0;
pub(super) const FIX: usize = 1;
pub(super) const SPEECH: usize = 2;
pub(super) const UNDO: usize = 3;
pub(super) const ERASE: usize = 4;
pub(super) const SPACE: usize = 5;
pub(super) const LAST: usize = 6;

/// 눌러서 앱을 여는 알림을 보이는 시간(ms).
const ASK: u64 = 20_000;

/// 말하는 언어의 이름 오른쪽에 있는 화살표와 여백의 폭(dp).
pub(super) const SPEECH_END: f32 = 33.0;

/// 판의 양 끝에서 이만큼 벗어난 곳까지는 끝의 키를 누른 것으로 본다. 판의 폭을 1로 본 값이고, 글자 키의 반이다.
const REACH: f32 = 0.05;

/// 전사를 기다리는 점이 한 단계 움직이는 간격(ms).
const BUSY: u64 = 120;

/// 목록을 미는 것으로 보는 거리(dp).
const SLOP: f32 = 8.0;

/// 화면 낭독기가 누를 때 쓰는 손가락의 번호. 실제 손가락의 번호는 0부터다.
const NOBODY: i32 = -1;

/// 움직임을 기억하는 키의 수. 판의 키보다 많다.
const KEYS: usize = 64;

/// 화면의 크기와 배율.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    /// 키보드의 폭(px).
    pub width: f32,
    /// 시스템의 내비게이션 막대와 화면의 파인 곳이 가리는 폭(px). 왼쪽, 오른쪽, 아래 순서.
    pub insets: [f32; 3],
    /// 1dp의 px 수.
    pub dp: f32,
    /// 사용자가 정한 글자 크기의 배율.
    pub font: f32,
    /// 화면의 높이(px).
    pub screen: f32,
    /// 화면의 위에서 상태 막대나 파인 곳이 가리는 높이(px). 시스템은 키보드의 창에 그 아래만 내준다.
    pub top: f32,
}

/// 누를 수 있는 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// 마이크 버튼. 받아쓸 수 없으면 그 이유를 보여 주고, 누르면 앱을 연다.
    Mic,
    Discard,
    Done,
    /// 나눈 판의 왼쪽에 있는 마이크 버튼과 완료. 화면 낭독기가 오른쪽의 것과 구별해 누른다. 손가락으로 누르면 [`Self::Mic`]과 [`Self::Done`]이다.
    MicLeft,
    DoneLeft,
    /// 자판에서 듣는 동안의 막대. 누르면 음성 판을 연다.
    Expand,
    /// 자판과 음성 판을 서로 바꾼다. 듣기를 시작하지는 않는다.
    Board,
    /// 이모지 판을 열고, 다시 누르면 앞의 판으로 돌아간다.
    Emojis,
    /// 말하는 언어.
    Speech,
    /// 방금 받아쓴 글을 지운다. 글을 고친 뒤에는 고친 것을 되돌린다.
    Undo,
    /// 복사한 글을 붙여넣는다.
    Paste,
    /// 받아쓴 말을 사전의 단어로 바꾼다.
    Hint,
    /// 앱을 열어야 하는 일을 알리는 글.
    Ask,
    /// 말로 시켜 글을 고친다.
    Fix,
    /// 언어 모델의 답을 기다리지 않는다.
    Cease,
    /// 언어 모델의 글을 보여 주는 카드. 누르는 것이 아니라 읽는 것이다.
    Card,
    /// 언어 목록의 칸. [`LANGUAGES`]의 순서다.
    Language(usize),
    Suggestion(usize),
    /// 이모지의 묶음. 0은 최근에 쓴 것이다.
    Group(usize),
    Emoji(usize),
    /// 판의 키.
    Key(usize),
}

impl Target {
    /// 나눈 판의 양쪽에 있는 것은 하는 일이 같은 하나로 본다.
    fn single(self) -> Self {
        match self {
            Self::MicLeft => Self::Mic,
            Self::DoneLeft => Self::Done,
            target => target,
        }
    }

    /// 목록마다 쓰는 번호의 수.
    const SPAN: i32 = 10_000;

    /// 화면 낭독기가 가리키는 번호. 0부터 시작한다. 판의 키는 판이 바뀌면 순번이 달라지므로 [`key_id`]가 정한다.
    fn id(self) -> i32 {
        let (list, index) = match self {
            // 받아쓰기를 시작하고 끝내는 버튼은 하나로 본다. 듣기 시작해도 초점이 남아 그대로 눌러 끝낼 수 있다.
            Self::Mic | Self::Done => (0, 0),
            Self::Discard => (0, 1),
            Self::MicLeft | Self::DoneLeft => (0, 20),
            Self::Expand => (0, 15),
            Self::Board => (0, 16),
            Self::Speech => (0, 4),
            Self::Undo => (0, 5),
            Self::Fix => (0, 7),
            Self::Emojis => (0, 12),
            Self::Paste => (0, 13),
            Self::Hint => (0, 21),
            Self::Ask => (0, 14),
            Self::Cease => (0, 8),
            Self::Card => (0, 9),
            Self::Language(index) => (1, index),
            Self::Suggestion(index) => (2, index),
            Self::Group(index) => (3, index),
            Self::Emoji(index) => (4, index),
            Self::Key(index) => (5, index),
        };
        list * Self::SPAN + index as i32
    }
}

/// 화면 낭독기가 `code`인 키를 가리키는 번호. 다른 판에 있어도 같은 일을 하는 키는 번호가 같다. 나눈 판에는 같은 키가 둘 있으므로
/// `nth`로 몇 번째인지 가린다.
fn key_id(code: Code, nth: usize) -> i32 {
    /// 다른 번호와 겹치지 않는 처음.
    const FIRST: i32 = 100_000;
    /// 한 자리에 두는 번호의 수. 글자의 번호는 이보다 작다.
    const SPAN: i32 = 0x1_0000;
    let own = match code {
        Code::Char(c) | Code::Stroke(c) => c as i32,
        // 글자의 번호로 쓰지 않는 제어 문자의 자리다.
        Code::Shift => 1,
        Code::Delete => 2,
        Code::Space => 3,
        Code::Enter => 4,
        Code::Letters => 5,
        Code::Language => 6,
        Code::Voice => 7,
        Code::Domain => 8,
        Code::Left => 9,
        Code::Right => 10,
        Code::Skip => 11,
        Code::Layer(Layer::Symbols) => 12,
        Code::Layer(Layer::More) => 13,
        Code::Layer(Layer::Pad) => 14,
        Code::Layer(Layer::Emoji) => 15,
        Code::Layer(Layer::Voice) => 16,
        Code::Layer(Layer::Letters(_)) => 17,
        Code::Layer(Layer::Control) => 18,
        Code::DeleteNext => 19,
        Code::Shortcut(shortcut) => 20 + shortcut as i32,
    };
    FIRST + nth as i32 * SPAN + own
}

/// 화면 낭독기에 띄어쓰기의 누르기와 따로 알리는 "한/영 전환"의 번호. 시스템이 쓰는 번호와 겹치지 않게 앱의 자원 번호 모양으로 둔다.
pub const SWITCH: i32 = 0x7f0f_0001;

/// 엔터를 누르면 하는 일.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Enter {
    #[default]
    Line,
    Go,
    Search,
    Send,
    Next,
    Done,
}

impl Enter {
    /// Android의 `EditorInfo`에 있는 `imeOptions`를 읽는다. `submits`는 [`Editor::submits`].
    pub fn from_editor(ime_options: i32, submits: bool) -> Self {
        // EditorInfo.IME_MASK_ACTION, IME_ACTION_*
        const ACTION: i32 = 0xff;
        match ime_options & ACTION {
            _ if !submits => Self::Line,
            3 => Self::Search,
            4 => Self::Send,
            5 => Self::Next,
            6 => Self::Done,
            _ => Self::Go,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Line => say::keyboard::enter_line(),
            Self::Go => say::keyboard::enter_go(),
            Self::Search => say::keyboard::enter_search(),
            Self::Send => say::keyboard::enter_send(),
            Self::Next => say::keyboard::enter_next(),
            Self::Done => say::terms::done(),
        }
    }
}

/// 누른 것의 종류. 보지 않고도 구별하도록 종류마다 진동이 다르다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    /// 글자, 숫자, 기호, 이모지처럼 글을 넣는 것.
    Letter,
    /// 띄어쓰기, 엔터, shift, 판을 바꾸는 키, 위쪽 줄의 버튼.
    Function,
    Delete,
}

impl Tap {
    fn key(code: Code) -> Self {
        match code {
            Code::Char(_) | Code::Stroke(_) | Code::Domain => Self::Letter,
            Code::Delete | Code::DeleteNext => Self::Delete,
            _ => Self::Function,
        }
    }

    fn of(target: Target) -> Self {
        if matches!(target, Target::Suggestion(_) | Target::Emoji(_)) { Self::Letter } else { Self::Function }
    }
}

/// 화면 밖에서 할 일.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Type(Action),
    Listen,
    /// 듣기를 멈춘다. 말한 것은 끝까지 전사한다.
    Stop,
    Discard,
    Undo,
    /// 글을 고치는 지시를 듣기 시작한다.
    Fix,
    /// 고친 글을 되돌린다.
    Unfix,
    /// 저절로 다듬은 글을 다듬기 전의 글로 되돌린다.
    Untidy,
    /// 알약에 보인 말을 사전의 단어로 바꾼다.
    Take,
    /// 언어 모델의 답을 기다리지 않는다.
    Cease,
    /// 앱을 연다. 마이크를 누른 것이면 참이고, 사진을 허용해 달라는 알림을 누른 것이면 거짓이다.
    OpenApp(bool),
    /// 말하는 언어를 바꾼다. [`LANGUAGES`]의 순서다.
    Language(usize),
    /// 고리를 끌어다 놓은 높이를 설정에 남긴다.
    Place(u16),
    /// 키를 눌렀을 때의 진동.
    Tap(Tap),
    Feel(Haptic),
}

/// 글을 고치는 동안 위의 줄에 보여 주는 글.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caption {
    /// 고칠 글.
    Target(String),
    /// 들은 지시.
    Said(String),
    /// 언어 모델에 맡긴 지시. `opening`은 모델을 여는 중인지 여부다.
    Thinking { said: String, opening: bool },
}

/// 화면 낭독기가 읽고 누르는 것.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// 화면 낭독기가 가리키는 번호. 판이 바뀌어도 같은 일을 하는 것은 번호가 같다.
    pub id: i32,
    pub target: Target,
    pub rect: Rect,
    pub label: String,
    /// 글을 적는 키인지 여부. 화면 낭독기가 손을 떼는 것만으로 누르게 할 수 있다.
    pub types: bool,
    /// 밀어서 언어를 바꾸는 키인지 여부. 화면 낭독기에는 누르기와 따로 [`Scene::switch_language`]를 준다.
    pub switches: bool,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: i32,
    target: Option<Target>,
    since: u64,
    y: f32,
    /// 목록을 밀고 있는지 여부.
    slides: bool,
    /// 고리의 지우기나 엔터를 눌렀으면 판에서 그 키의 가운데.
    ringed: Option<(f32, f32)>,
    /// 고리를 끌 수 있는 곳을 눌렀는지 여부와 누른 가로 자리.
    grabs: bool,
    x: f32,
    /// 이 손가락이 듣기를 시작했는지 여부.
    starts: bool,
}

/// 손가락으로 끌고 있는 고리.
struct Carry {
    id: i32,
    /// 끌기 시작한 손가락의 자리와 그때의 `lean`.
    from: (f32, f32),
    lean: f32,
    /// 그때 고리의 아래에 두던 높이.
    under: f32,
    /// 최근에 지나온 때와 자리. 손을 뗀 빠르기를 잰다.
    trail: VecDeque<(u64, f32, f32)>,
}

/// 방금까지 `rect`에 있다가 없어진 것. `rect`의 `y`는 화면의 아래에서 재어, 판이 바뀌어 키보드의 높이가 달라져도 같은 자리를 가리킨다.
#[derive(Clone, Copy, Debug)]
struct Left {
    target: Target,
    rect: Rect,
    at: u64,
    /// 받아쓰기가 저절로 끝나 없어진 완료인지 여부. 이어서 말하려고 누른 것일 수 있어 마이크를 막지 않는다.
    by_itself: bool,
}

/// 위의 줄이나 음성 판의 고리의 둘레에 지금 있는 것. 앞의 것이 있으면 뒤의 것은 없다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    /// 이모지의 묶음.
    Emojis,
    /// 듣거나, 전사하거나, 언어 모델을 기다리는 막대.
    Bar,
    /// 고칠 글이나 들은 지시.
    Fixing,
    Notice,
    /// 음성 판에서 언어 목록이나 카드가 덮고 있다.
    Covered,
    /// 자동 완성 서비스의 제안.
    Offers,
    /// 받아쓴 말을 사전의 단어로 바꾸는 알약.
    Hint,
    /// 복사한 것의 내용을 보여 주는 알약.
    Clip,
    /// 글을 치는 중이다. 낱말의 제안이 나온다.
    Words,
    /// 버튼만 있다.
    Calm,
}

/// 막대가 놓이는 곳. 자리는 늘 그곳이 정한 것을 그대로 쓰므로, 그곳이 움직이면 함께 움직인다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// 음성 판의 고리의 가운데.
    Ring,
    /// 자판의 위의 줄에서 듣는 동안의 파형.
    Wave,
    /// 자판의 위의 줄에서 글을 치지 않을 때의 마이크 버튼.
    Wide,
    /// 지금 보이는 마이크 버튼이나 마이크 키.
    Button,
}

/// 막대의 안에 보이는 것. 순서는 [`Scene::insides`]와 같다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Inside {
    Mic,
    Wave,
    Busy,
}

const INSIDES: [Inside; 3] = [Inside::Mic, Inside::Wave, Inside::Busy];

pub struct Scene {
    pub(super) keys: Keys,
    pub(super) kind: Kind,
    /// 글자 판의 맨 위에 숫자 줄을 두는 설정인지 여부.
    number_row: bool,
    /// 넓은 화면을 세로와 가로로 들었을 때 판을 둘로 나눌지 여부.
    splits: [bool; 2],
    /// 나눈 판에서 왼쪽의 마이크 버튼이나 마이크 키를 눌러 받아쓰기를 시작했는지 여부.
    pub(super) from_left: bool,
    /// 위의 줄에 막대가 있는 동안에도 양쪽 끝의 마이크 버튼이 보이는 정도.
    pub(super) offers: Moving,
    emojis: bool,
    pub(super) enter: Enter,
    pub(super) shape: Shape,
    pub(super) theme: Theme,
    /// 움직임을 줄이도록 설정한 기기인지 여부.
    pub(super) still: bool,
    pub(super) face: Face,
    pub(super) speech: &'static str,
    pub(super) suggested: Vec<keys::Text>,
    /// 말하는 언어의 목록이 열려 있는지 여부.
    picking: bool,
    /// 위쪽 줄의 버튼으로 이모지 판을 열기 전의 판.
    behind: Option<Layer>,
    /// 방금 받아쓴 글을 지울 수 있는지 여부.
    pub(super) undo: bool,
    /// 복사한 글이 있는지 여부와, 이 입력란에 붙여넣을 수 있는지 여부.
    copied: bool,
    pastes: bool,
    /// 복사한 것을 붙여넣기 전에 보여 주는 글.
    pub(super) preview: Option<Preview>,
    /// 누르면 바꿀 말과 바뀔 말. [`Preview::Swap`]만 있다.
    pub(super) hint: Option<Preview>,
    hinted: bool,
    pub(super) clip: Clip,
    /// 자동 완성 서비스의 제안이 있는지 여부.
    pub(super) has_offers: bool,
    /// 복사한 그림이 클립보드에 들어간 시각(epoch ms). 그림이 아니면 `None`이다.
    image: Option<u64>,
    /// 찍은 화면을 아직 붙여넣지 않았고, 찍은 뒤에 글자를 치지 않았는지 여부. 그동안에는 낱말의 제안보다 먼저 보인다.
    fresh: bool,
    /// 붙여넣기 버튼에 보여 줄 작은 그림이 있는지 여부.
    pub(super) pictured: bool,
    /// 보이고 있는 알림이 누를 수 있는 것인지 여부. 누르면 앱을 연다.
    asks: bool,
    /// 붙여넣기 버튼이 보였는지 여부.
    offered: bool,
    /// 말로 시켜 고칠 수 있는 입력란인지 여부. 고칠 글이 없으면 버튼을 누를 때 알린다.
    fixable: bool,
    /// 그 글이 선택한 글인지 여부. 글자 판에서는 선택했을 때만 고치기 버튼을 둔다.
    chosen: bool,
    /// 글을 고치고 있으면 보여 줄 글.
    pub(super) fixing: Option<Caption>,
    /// 방금 고친 것을 짧게 적은 글. 되돌릴 수 있는 동안만 있다.
    fixed: Option<String>,
    /// 저절로 다듬은 글이 있어, 다듬기 전의 글로 되돌릴 수 있는지 여부.
    tidied: bool,
    /// 마이크를 켠 채 쉬는 동안 정리한 글이 있는지 여부. 듣는 동안에는 이때만 되돌리기 버튼을 보인다.
    paused: bool,
    /// 정리한 글을 넣고 아직 확인하지 못했는지 여부. 되돌리기 버튼의 자리를 비워 둔다.
    landing: bool,
    /// 말이 들어갈 때까지 보내기를 미루고 있는지 여부. 그동안 엔터가 눌린 모양으로 있다.
    sending: bool,
    /// 말한 글을 정리하고 있음을 보여 주기 시작할 시각과, 보이는 정도.
    arranging: Option<u64>,
    /// 정리하는 것이 아니라 바꾼 언어로 다시 받아쓰는 중인지 여부. 표시가 사라지는 동안에도 글이 바뀌지 않게 끝나도 그대로 둔다.
    pub(super) rehears: bool,
    pub(super) arranged: Moving,
    /// 입력란을 열거나 말한 뒤로 글을 쳤는지 여부.
    typing: bool,
    /// 할 수 없는 일을 시킨 버튼과 그 시각. 어두운 정도는 `dimmed`다.
    refused: Option<(Target, u64)>,
    dimmed: Moving,
    /// 다른 버튼을 거절해 밝아지는 중인, 앞서 거절한 버튼.
    eased: Option<(Target, Moving)>,
    /// 고리의 고치기와 되돌리기가 쓸 수 없어 어두운 정도.
    idles: Cell<Option<[Moving; 2]>>,
    /// 위의 줄에서 마지막으로 그린 버튼의 자리.
    pub(super) slid: Cell<Option<Sliding>>,
    /// 마이크 버튼이 쓸 수 없는 모양인 정도.
    pub(super) muted: Moving,
    /// 막대가 자판의 마이크 버튼으로 돌아가고 있으면 다 돌아가는 시각. 그때까지는 버튼을 따로 그리지 않는다.
    lands: Option<u64>,
    /// 판이 바뀐 정도와 바뀌기 전의 판.
    pub(super) turn: Moving,
    pub(super) was: Option<Board>,
    /// 듣기를 시키고 이때까지 답을 기다린다.
    asked: Option<u64>,
    /// 자판에서 듣다가 음성 판을 열었는지 여부. 다 들으면 자판으로 돌아간다.
    visits: bool,
    /// 막대가 음성 판에 있는 정도. 위의 줄에서는 마이크 버튼의 색을 그대로 쓴다.
    pub(super) roomy: Moving,
    /// 마이크 버튼을 마지막에 가운데에 두었는지 여부.
    centered: bool,
    /// 사용자가 버튼을 둔 쪽.
    side: Option<Side>,
    /// 위의 줄의 빈 곳을 한 번 두드려 고른 자리와 시각. 자리가 `None`이면 가운데다.
    tapped: Option<(Option<Side>, u64)>,
    /// 두 번 두드려 버튼을 옮긴 시각.
    moved_at: Option<u64>,
    /// 빈 곳이 아닌 것을 마지막으로 누른 시각.
    pressed_at: Option<u64>,
    /// 버튼을 치는 손 쪽으로 모은 정도. -1이면 왼쪽, 1이면 오른쪽이다.
    lean: Cell<Moving>,
    /// 지금 그리거나 누르는 자리를 셈할 때 쓰는 `lean`의 값.
    leaning: Cell<f32>,
    /// 음성 판의 고리를 화면 위로 띄운 정도와, 자리를 셈할 때 쓰는 그 값.
    lift: Cell<Moving>,
    lifted: Cell<f32>,
    /// 고리의 아래에 두는 높이(px)와, 자리를 셈할 때 쓰는 그 값.
    under: Cell<Moving>,
    clearance: Cell<f32>,
    /// 앱의 아래 끝에서 고리가 피할 것의 위 끝까지의 높이(px). 가릴 것이 없으면 0이고, 모르면 `None`이다.
    bar_height: Option<f32>,
    /// 다음에 `bar_height`로 쓸 값과 그때.
    placing: Option<((f32, f32), u64)>,
    /// 고리를 이보다 높이 두면 위에 있는 입력란을 가린다.
    ceiling: f32,
    /// 떠 있는 카드의 높이. 줄의 수는 그릴 때 알 수 있다.
    card_tall: Cell<f32>,
    /// 키보드가 열려 나타난 정도와, 다음에 그릴 때부터 나타나게 할지 여부.
    seen: Cell<Moving>,
    arrives: Cell<bool>,
    /// 고리를 띄우지 않고 바탕을 두는지 여부.
    grounded: bool,
    /// 끌고 있는 고리와, 위아래로 끌린 거리.
    carry: Option<Carry>,
    pull: Cell<Moving>,
    pulled: Cell<f32>,
    /// 고리의 버튼을 숨기고 듣는 동안의 것만 남긴 정도.
    pub(super) folded: Moving,
    /// 언어 모델이 고친 글.
    pub(super) card: Option<Card>,
    /// 마지막으로 맞춘 키보드의 높이.
    tall: f32,
    /// 나타나거나 사라지는 것.
    pub(super) fades: RefCell<Fades>,
    /// 알리는 글을 담은 알약의 왼쪽(고리의 자리에서 잰 것)과 폭. 보이지 않으면 `None`이다.
    pub(super) pilled: Cell<Option<(&'static str, [Moving; 2])>>,
    /// 방금까지 있다가 없어진 것들.
    left: Vec<Left>,
    /// 사용자가 마지막으로 본 것과 그 자리. 바뀐 것을 여기에 견주어 [`Self::left`]에 적는다.
    known: Vec<(Target, Rect)>,
    /// 그때 받아쓰기를 듣고 있었는지 여부.
    heard: bool,
    /// 잠시 내놓지 않는 것과 다시 내놓을 시각. 그 자리에 있던 것을 거듭 누르는 손가락이 누르지 않게 한다.
    held: Vec<(Target, u64)>,
    /// 키보드의 창을 화면 전체가 아니라 필요한 만큼만 두는지 여부와, 그때 마지막으로 배치한 [`Self::headroom`].
    snug: bool,
    laid: f32,
    /// 지시를 다 말한 것으로 보고 듣기를 끝낼 시각.
    quiet: Option<u64>,
    /// 지우기를 누르고 있는 동안 다음에 울릴 시각.
    rumble: Option<u64>,
    /// 지우기를 누르고 있는 동안 마지막으로 울린 시각.
    rumbled: Option<u64>,
    /// 마지막으로 들은 것이 글을 고치는 지시인지 여부.
    ordered: bool,
    /// 남은 전사가 다시 받아쓰는 것뿐인지 여부.
    rewriting: bool,
    /// 알림과 그것을 치울 시각.
    pub(super) notice: Option<(String, u64)>,
    /// 듣는 막대나 지시에 가려, 말이 끝난 뒤에 보일 알림.
    later: Option<String>,
    /// 지금 보이는 것을 읽을 시간을 준 뒤에 보일 알림과 그 시각.
    after: Option<(String, u64)>,

    /// 막대가 놓인 곳과, 그곳으로 옮겨 온 정도. 0이면 `bar_from`에 있다.
    slot: Slot,
    bar_from: Rect,
    flown: Moving,
    /// 막대가 보이는 정도. 자판에서 듣지 않을 때는 마이크 버튼이나 마이크 키의 자리에 숨어 있다.
    pub(super) shown: Moving,
    /// 막대의 안에 있는 것이 보이는 정도.
    insides: [Moving; 3],
    /// 막대의 색이 누를 수 있는 색인 정도와 듣는 중의 색인 정도.
    pub(super) ready: Moving,
    pub(super) live: Moving,
    /// 글이 확정될 때 막대가 살짝 커졌다가 돌아오는 정도.
    pub(super) pulse: Moving,
    pub(super) wave: Wave,
    pub(super) busy: u32,
    busy_next: Option<u64>,

    pub(super) pressed: [Moving; KEYS],
    /// 띄어쓰기 키를 밀어 커서를 옮기는 동안 글자가 흐려지는 정도.
    pub(super) steer: Moving,
    /// 띄어쓰기를 밀어 언어의 이름이 옮겨진 정도. 1이면 다음 언어의 이름이 가운데에 온다. 음수면 왼쪽이다.
    pub(super) swipe: Moving,
    /// 지금 떼면 언어가 바뀌는지 여부.
    pub(super) switches: bool,
    pub(super) popup: Moving,
    /// 언어 목록이 보이는 정도.
    pub(super) list: Moving,
    /// 판의 키가 아닌 것이 눌린 정도.
    touched: Vec<(Target, Moving)>,
    pub(super) scroll: Scroll,

    fingers: Vec<Finger>,
    orders: Vec<Order>,
    dirty: bool,
    resized: bool,
    /// 화면 낭독기가 읽을 것이 바뀌었는지 여부.
    renamed: bool,
    /// 마지막으로 알린 shift.
    shift: keys::Shift,
}

/// 움직임을 줄이도록 설정했으면 바로 목표가 된다.
fn send(value: &mut Moving, to: f32, spring: Spring, still: bool, now: u64) {
    if still { value.jump(to) } else { value.go(to, spring, now) }
}

impl Scene {
    pub fn new(memory: impl Into<Shared>) -> Self {
        let none = Moving::rest(0.0);
        Self {
            keys: Keys::new(memory),
            kind: Kind::Text,
            number_row: false,
            splits: [false; 2],
            from_left: false,
            offers: Moving::rest(0.0),
            emojis: true,
            enter: Enter::Line,
            shape: Shape { width: 1.0, dp: 1.0, font: 1.0, ..Shape::default() },
            theme: Theme::LIGHT,
            still: false,
            face: Face::Ready,
            speech: LANGUAGES[1].label(),
            suggested: Vec::new(),
            picking: false,
            behind: None,
            undo: false,
            copied: false,
            pastes: false,
            preview: None,
            hint: None,
            hinted: false,
            clip: Clip::default(),
            has_offers: false,
            image: None,
            fresh: false,
            pictured: false,
            asks: false,
            offered: false,
            fixable: false,
            chosen: false,
            fixing: None,
            fixed: None,
            tidied: false,
            paused: false,
            landing: false,
            sending: false,
            arranging: None,
            rehears: false,
            typing: false,
            refused: None,
            dimmed: Moving::rest(0.0),
            eased: None,
            idles: Cell::new(None),
            slid: Cell::new(None),
            muted: Moving::rest(0.0),
            lands: None,
            turn: Moving::rest(1.0),
            was: None,
            asked: None,
            visits: false,
            roomy: Moving::rest(0.0),
            centered: false,
            side: None,
            tapped: None,
            moved_at: None,
            pressed_at: None,
            lean: Cell::new(none),
            leaning: Cell::new(0.0),
            lift: Cell::new(none),
            lifted: Cell::new(0.0),
            under: Cell::new(none),
            clearance: Cell::new(0.0),
            bar_height: None,
            placing: None,
            ceiling: f32::MAX,
            card_tall: Cell::new(0.0),
            seen: Cell::new(Moving::rest(1.0)),
            arrives: Cell::new(false),
            grounded: false,
            carry: None,
            pull: Cell::new(none),
            pulled: Cell::new(0.0),
            folded: none,
            arranged: none,
            card: None,
            tall: 0.0,
            fades: RefCell::default(),
            pilled: Cell::new(None),
            left: Vec::new(),
            known: Vec::new(),
            heard: false,
            held: Vec::new(),
            snug: false,
            laid: 0.0,
            quiet: None,
            ordered: false,
            rewriting: false,
            notice: None,
            later: None,
            after: None,
            slot: Slot::Button,
            bar_from: Rect::default(),
            flown: Moving::rest(1.0),
            shown: none,
            insides: [none; 3],
            ready: none,
            live: none,
            pulse: none,
            rumble: None,
            rumbled: None,
            wave: Wave::default(),
            busy: 0,
            busy_next: None,
            pressed: [none; KEYS],
            steer: none,
            swipe: none,
            switches: false,
            popup: none,
            list: none,
            touched: Vec::new(),
            scroll: Scroll::default(),
            fingers: Vec::new(),
            orders: Vec::new(),
            dirty: true,
            resized: false,
            renamed: false,
            shift: keys::Shift::Off,
        }
    }

    // 크기와 자리 --------------------------------------------------------------

    pub(super) fn dp(&self, value: f32) -> f32 {
        value * self.shape.dp
    }

    /// 글자 크기(px). 키보다 커지지 않도록 배율을 제한한다.
    pub(super) fn sp(&self, value: f32) -> f32 {
        value * self.shape.dp * self.shape.font.clamp(0.85, 1.3)
    }

    /// 화면이 낮아 판을 낮춰야 하는지 여부. 가로로 든 휴대폰이 여기에 든다. 낮추지 않으면 입력란이 가려진다.
    pub(super) fn low(&self) -> bool {
        self.shape.screen < self.dp(480.0)
    }

    /// 태블릿처럼 넓은 화면인지 여부. 전화기는 가로로 들어도 짧은 변이 짧아 여기에 들지 않는다.
    fn large(&self) -> bool {
        self.shape.width.min(self.shape.screen) >= self.dp(LARGE)
    }

    /// 줄이 낮아 키에 글자 하나만 들어가는지 여부.
    pub(super) fn flat(&self) -> bool {
        self.row() < self.dp(40.0)
    }

    /// 숫자 줄이 있는 높은 판인지 여부.
    fn tall(&self) -> bool {
        self.number_row || self.kind == Kind::Password
    }

    /// 글자 줄의 높이.
    fn row(&self) -> f32 {
        let rows = if self.tall() { 5.0 } else { 4.0 };
        if self.large() { self.board().h / rows } else { self.board().h * Board::letter_row(self.tall()) }
    }

    /// 판의 높이. 숫자 줄이 있으면 숫자 줄이 없는 판도 함께 높여, 판을 바꿀 때 앱의 화면이 움직이지 않게 한다.
    fn board_height(&self) -> f32 {
        if self.large() {
            let rows = if self.tall() { 5.0 } else { 4.0 };
            let room = self.shape.screen * TALLEST - self.strip_height() - self.below() - self.shape.insets[2];
            return self.dp(rows * Wide::ROW).min(room);
        }
        self.dp(match (self.low(), self.tall()) {
            (false, tall) => Board::height(tall),
            (true, false) => 156.0,
            (true, true) => 165.0,
        })
    }

    fn below(&self) -> f32 {
        self.dp(if self.large() { BELOW_LARGE } else { BELOW })
    }

    fn strip_height(&self) -> f32 {
        self.dp(if self.low() { 40.0 } else { 44.0 })
    }

    pub(super) fn strip(&self) -> Rect {
        Rect { y: 0.0, h: self.strip_height(), ..self.board() }
    }

    /// 판이 놓이는 곳. 넓은 화면에서는 손가락이 닿는 폭까지만 쓰고 가운데에 둔다.
    pub(super) fn board(&self) -> Rect {
        self.board_of(self.keys.board())
    }

    /// `board`가 놓이는 곳. 판이 바뀌는 동안 앞의 판은 그 판의 폭으로 그려야 키가 옆으로 몰리지 않는다.
    fn board_of(&self, board: &Board) -> Rect {
        let (left, room) = self.extent();
        // 고리는 나눈 판과 상관없이 손이 닿는 폭 안에 띄운다.
        let split = self.splitting() && board.layer != Layer::Voice;
        let w = match self.large() {
            true if board.narrow && !split => room.min(self.dp(WIDEST_CHEONJIIN)),
            true => self.dp(self.wide(split).1),
            false => room.min(self.dp(WIDEST)),
        };
        let h = self.board_height();
        Rect::new(left + (room - w) / 2.0, self.strip_height(), w, h)
    }

    /// 판이 놓일 수 있는 곳의 왼쪽 끝과 폭.
    fn extent(&self) -> (f32, f32) {
        let ([left, right, _], side) = (self.shape.insets, self.dp(3.0));
        (left + side, self.shape.width - left - right - 2.0 * side)
    }

    /// 넓은 화면에 판을 놓는 방법과 그 폭(dp).
    fn wide(&self, split: bool) -> (Wide, f32) {
        Wide::new(self.extent().1 / self.shape.dp, self.shape.width > self.shape.screen, split)
    }

    /// 판을 둘로 나눴는지 여부. 넓은 화면에서만 나눈다.
    fn splitting(&self) -> bool {
        self.large() && self.splits[usize::from(self.shape.width > self.shape.screen)]
    }

    /// 키보드의 높이(px).
    pub fn height(&self) -> f32 {
        let board = self.board();
        (board.y + board.h + self.below() + self.shape.insets[2]).round()
    }

    /// 판의 키가 차지하는 자리.
    pub(super) fn place(&self, rect: keys::Rect) -> Rect {
        place(self.board(), rect)
    }

    /// 키를 그리는 자리. 이웃한 키와 사이를 둔다.
    pub(super) fn cap(&self, rect: keys::Rect) -> Rect {
        self.cap_of(self.keys.board(), rect)
    }

    /// 지금의 판이 아닐 수 있는 `board`의 키를 그리는 자리.
    pub(super) fn cap_of(&self, board: &Board, rect: keys::Rect) -> Rect {
        let Rect { x, y, w, h } = place(self.board_of(board), rect);
        let (side, top) = (self.beside(), self.dp(if self.low() { 2.5 } else { 4.0 }));
        Rect::new(x + side, y + top, w - 2.0 * side, h - 2.0 * top)
    }

    /// 키의 양옆에 두는 틈.
    fn beside(&self) -> f32 {
        self.dp(if self.large() { BESIDE_LARGE } else { BESIDE })
    }

    /// 위의 줄에서 버튼의 자리에 칠하는 면. 줄의 끝에 있는 버튼이 아래 키의 끝과 맞게, 양옆은 [`Self::cap_of`]만큼만 줄인다.
    pub(super) fn pill(&self, button: Rect) -> Rect {
        button.inset_by(self.beside(), self.dp(S1))
    }

    pub(super) fn voice(&self) -> bool {
        self.keys.board().layer == Layer::Voice
    }

    pub(super) fn listening(&self) -> bool {
        matches!(self.face, Face::Listening { .. })
    }

    /// 음성 판. 위의 줄까지 모두 쓴다. 넓은 화면에서도 자판과 달리 화면의 끝까지 쓴다. 고리가 화면의 옆면에 붙어야 하기 때문이다.
    pub(super) fn stage(&self) -> Rect {
        let board = self.board();
        let ([left, right, _], side) = (self.shape.insets, self.dp(3.0));
        Rect::new(left + side, 0.0, self.shape.width - left - right - 2.0 * side, board.y + board.h)
    }

    /// 고리를 놓는 자리. 아래에는 알릴 글을 적는 줄이 있다.
    fn ring_room(&self) -> Rect {
        let (stage, side, top) = (self.stage(), self.dp(2.5), self.dp(S1));
        Rect::new(stage.x + side, top, stage.w - 2.0 * side, stage.h - top - self.dp(STATUS))
    }

    /// 고리를 다 띄웠을 때 올라가는 거리. `under`는 고리의 아래에 두는 높이다.
    fn rise(&self, under: f32) -> f32 {
        let room = self.ring_room();
        let foot = room.center().1 + (room.h / 2.0).min(self.dp(RING));
        foot - (self.foot() - under)
    }

    /// 고리의 아래에 두는 가장 큰 높이. 상태 막대의 바로 아래까지 올릴 수 있다.
    pub(super) fn most_clearance(&self) -> f32 {
        let ring = 2.0 * (self.ring_room().h / 2.0).min(self.dp(RING));
        let most = self.shape.screen - self.shape.top - self.shape.insets[2] - self.dp(SHADE) - ring;
        most.max(self.dp(LOWEST))
    }

    /// 고리의 아래에 둘 높이. 끌어다 둔 곳이 있으면 거기에 두되, 입력란을 가리지 않는 데까지만 그렇게 한다.
    fn wanted_clearance(&self) -> f32 {
        let [lowest, highest] = self.clearances();
        match self.keys.gestures().rise {
            0 => self.usual_clearance(),
            rise => {
                let share = f32::from(rise) / f32::from(Gestures::TOP);
                mix(self.dp(LOWEST), self.most_clearance(), share).clamp(lowest, highest)
            }
        }
    }

    /// 끌어다 두지 않았을 때 고리의 아래에 두는 높이. 입력란이 여러 줄로 늘어나면 그만큼 더 띄운다.
    fn usual_clearance(&self) -> f32 {
        let known = self.bar_height.map(|height| height + self.dp(ABOVE));
        known.unwrap_or(self.dp(LIFT)).clamp(self.dp(LOWEST), self.most_clearance())
    }

    /// 입력란을 가리지 않고 고리를 둘 수 있는 가장 낮은 곳과 가장 높은 곳.
    fn clearances(&self) -> [f32; 2] {
        // 입력란의 자리를 모르면 가리지 않을 만한 높이보다 낮추지 않는다.
        let lowest = self.usual_clearance();
        [lowest, self.most_clearance().min(self.ceiling).max(lowest)]
    }

    /// 앱이 알린 입력란의 위 끝과 아래 끝, 커서가 있는 줄의 위 끝과 아래 끝. 판의 위쪽을 0으로 본다.
    pub fn set_editor(&mut self, (top, bottom): (f32, f32), caret: Option<(f32, f32)>, now: u64) {
        let foot = self.foot();
        let near = self.dp(DOCKED);
        let shown = if bottom - top <= self.dp(TALL) { Some((top, bottom)) } else { caret };
        // 고리를 가장 낮게 두었을 때 가리면 그 위로 올린다. 고리의 위쪽은 둥글어 조금 겹쳐도 가리지 않는다.
        let ring = foot - self.dp(LOWEST - S6) - self.fan().area().h;
        let around = match shown {
            Some((top, bottom)) if bottom > ring => (foot - top, f32::MAX),
            // 고리보다 위에 있다. 끌어다 둔 높이가 그 입력란을 가리지 않게 한다.
            Some((_, bottom)) => (0.0, foot - self.fan().area().h - self.dp(ABOVE) - bottom),
            None => (0.0, f32::MAX),
        };
        // 자판의 바로 위에 있으면 앱이 아직 화면의 아래까지 내려오지 않은 것일 수 있다. 곧 새 자리가 오지 않으면 그 자리가 맞다.
        let early = bottom.abs() <= near && foot > 2.0 * near;
        self.placing = Some((around, if early { now + SETTLING } else { now }));
        self.place_editor(now);
    }

    fn place_editor(&mut self, now: u64) {
        if let Some(((height, ceiling), _)) = self.placing.take_if(|(_, at)| *at <= now)
            && (self.bar_height, self.ceiling) != (Some(height), ceiling)
        {
            (self.bar_height, self.ceiling) = (Some(height), ceiling);
            self.dirty = true;
        }
    }

    /// 마이크 버튼과 그것을 둘러싼 버튼의 자리.
    pub(super) fn fan(&self) -> Fan {
        let room = self.ring_room().shifted(0.0, -self.rise(self.clearance.get()) * self.lifted.get());
        let room = room.shifted(0.0, self.pulled.get());
        Fan::new(room, self.leaning.get(), self.dp(RING), self.dp(RING_GAP))
    }

    /// 키보드의 위에 비워 두는 높이(px). 여기에는 띄운 고리와 그 둘레의 알림만 그리고, 나머지는 뒤의 앱이 보인다.
    pub fn headroom(&self) -> f32 {
        if self.snug { self.laid } else { self.wanted_headroom() }
    }

    /// 창을 필요한 만큼만 둔다. 그러면 [`Self::headroom`]은 [`Self::lay`]로 배치할 때만 바뀐다.
    pub fn set_snug(&mut self, snug: bool) {
        self.snug = snug;
    }

    /// 지금 필요한 만큼 위를 비우고 배치한다.
    pub fn lay(&mut self) {
        self.laid = self.wanted_headroom();
    }

    /// 배치한 뒤에 고리를 띄우거나 다 내려, 다시 배치해야 하는지 여부.
    pub fn is_misfit(&self) -> bool {
        self.snug && self.laid != self.wanted_headroom()
    }

    fn wanted_headroom(&self) -> f32 {
        if self.snug && !self.is_raised() {
            return 0.0;
        }
        let room = self.ring_room();
        let top = room.center().1 - (room.h / 2.0).min(self.dp(RING)) - self.rise(self.most_clearance());
        (self.dp(SHADE) - top).max(0.0).ceil()
    }

    /// 앱이 쓸 수 있는 자리의 아래 끝. 고리를 띄우면 내비게이션 막대만 가린다.
    fn foot(&self) -> f32 {
        self.height() - self.shape.insets[2]
    }

    pub(super) fn leaning(&self) -> f32 {
        self.leaning.get()
    }

    /// 고리를 띄운 정도.
    pub(super) fn lifted(&self, now: u64) -> f32 {
        self.lift.get().at(now).clamp(0.0, 1.0)
    }

    /// 말하는 언어의 목록이 열려 있는지 여부.
    pub(super) fn picking(&self) -> bool {
        self.picking
    }

    /// 고리를 띄우고 있는지 여부. 그동안 앱은 화면의 맨 아래까지 쓴다.
    fn is_raised(&self) -> bool {
        self.lift.get().target() > 0.0 || self.lifted.get() > 0.0
    }

    /// 고리를 띄운 동안 손가락을 받는 자리. 고리, 듣는 동안의 파형이나 누를 수 있는 알림, 내비게이션 막대의 자리다. 나머지를 누르면 뒤의 앱이 받는다. 띄우지
    /// 않았으면 `None`이다.
    pub fn footprint(&self, now: u64) -> Option<[Rect; 3]> {
        self.arrive(now);
        let raised = self.is_raised().then(|| {
            let (ring, foot) = (self.fan().area(), self.foot());
            let wave = match self.ask_area() {
                Some(area) => area,
                None if self.card_shown().is_some() => self.card_area(),
                None if self.listening() => self.wave_pill(),
                // 고리의 바깥에 있는 붙여넣기도 눌린다.
                // 제안이 있는 동안 붙여넣기는 그 옆의 작은 버튼이다.
                None if self.hinted().is_some() && self.paste_shown() => self.pill_button().union(self.paste_button()),
                None if self.hinted().is_some() => self.pill_button(),
                None if self.paste_shown() => self.paste_button(),
                None if self.offered() => self.clip_of_ring(),
                None => ring,
            };
            [ring, wave, Rect::new(0.0, foot, self.shape.width, self.height() - foot)]
        });
        self.sway(now);
        raised
    }

    /// 옆면에서 시작한 손가락을 시스템의 뒤로 가기 대신 고리가 받아야 하는 자리. 옆면에 붙은 고리를 안쪽으로 끌면 뒤로 가기와 같은 손짓이 된다.
    /// 시스템은 옆면마다 [`CLAIMED`]까지만 받아 준다.
    pub fn claimed(&self, now: u64) -> Option<Rect> {
        self.arrive(now);
        let claimed = self.is_raised().then(|| {
            let ring = self.fan().area();
            ring.inset_by(0.0, ((ring.h - self.dp(CLAIMED)) / 2.0).max(0.0))
        });
        self.sway(now);
        claimed
    }

    /// 고리를 띄우고 듣는 동안 파형을 담는 알약. 뒤의 앱이 밝아도 파형이 보인다. 빈 쪽에 하나만 두고, 가운데에 있으면 오른쪽에 둔다.
    pub(super) fn wave_pill(&self) -> Rect {
        let (disc, stage, h, gap) = (self.fan().disc(), self.stage(), self.dp(52.0), self.dp(S2));
        let y = disc.center().1 - h / 2.0;
        let most = self.dp(132.0);
        if self.leaning.get() > 0.5 {
            let w = (disc.x - gap - stage.x).min(most);
            return Rect::new(disc.x - gap - w, y, w, h);
        }
        let from = disc.x + disc.w + gap;
        Rect::new(from, y, (stage.x + stage.w - from).min(most), h)
    }

    /// 점으로 줄어드는 것이 눈에 보이지 않게 될 때까지의 시간(ms).
    pub const LEAVING: u64 = 250;

    /// 떠 있는 고리가 보이고 있는지 여부. 그럴 때만 줄어들며 닫는다.
    pub fn is_floating(&self) -> bool {
        self.is_raised() && self.seen.get().target() > 0.0
    }

    /// 닫혀 있던 키보드가 열렸다. 다음에 그릴 때부터 서서히 나타난다.
    pub fn arrive_anew(&mut self) {
        self.arrives.set(true);
        // 글이 있는 입력란으로 돌아와도 아직 치기 전이다.
        self.typing = false;
        self.clip.begin();
        self.dirty = true;
    }

    /// 키보드를 닫는다. 점으로 줄어든 뒤([`Self::LEAVING`])에 시스템에 닫아 달라고 한다. 닫히지 않았으면 [`Self::stay`]로 되돌린다.
    pub fn fade_away(&mut self, now: u64) {
        let mut seen = self.seen.get();
        send(&mut seen, 0.0, LEAVE, self.still, now);
        self.seen.set(seen);
        self.dirty = true;
    }

    pub fn stay(&mut self, now: u64) {
        let mut seen = self.seen.get();
        send(&mut seen, 1.0, GLIDE, self.still, now);
        self.seen.set(seen);
        self.dirty = true;
    }

    /// 그리기 시작할 때 부른다. 열리는 도중에 자리를 셈할 때가 아니라 처음 보일 때부터 나타나야 한다.
    pub(super) fn begin_arriving(&self, now: u64) {
        if self.arrives.take() {
            let mut seen = Moving::rest(0.0);
            // 시스템은 처음 그린 것을 조금 뒤에야 보여 준다. 그만큼 기다리지 않으면 이미 반쯤 커진 것부터 보인다.
            send(&mut seen, 1.0, COME, self.still, now + 70);
            self.seen.set(seen);
        }
    }

    pub(super) fn seen(&self, now: u64) -> f32 {
        self.seen.get().at(now).clamp(0.0, 1.0)
    }

    /// 입력란의 자리를 알 수 없는 앱에서는 고리를 띄우지 않고 바탕을 둔다. 띄우면 적고 있는 칸을 가릴 수 있다.
    pub fn set_grounded(&mut self, grounded: bool) {
        self.grounded = grounded;
    }

    /// 고리를 끌고 있는지 여부.
    pub fn is_carried(&self) -> bool {
        self.carry.is_some()
    }

    /// 고리의 중심이 가운데에서 한쪽 옆면까지 가는 거리.
    fn span(&self) -> f32 {
        (self.stage().w / 2.0 - self.dp(2.5)).max(1.0)
    }

    /// 손가락이 고리를 끌기 시작했는지 본다. 마이크 버튼은 누르는 순간에 듣기 시작하므로, 말하기 전에 끌었을 때만 듣기를 그만두고 끈다.
    fn may_carry(&mut self, index: usize, x: f32, y: f32, now: u64) {
        let finger = self.fingers[index];
        let held = now.saturating_sub(finger.since);
        let listens = matches!(finger.target, Some(Target::Mic | Target::Fix));
        let slop = self.dp(if listens { GRAB_MIC } else { GRAB });
        let still = (x - finger.x).hypot(y - finger.y) < slop;
        // 한마디라도 들었으면 말하는 중이다. 끌면 그 말이 버려진다.
        let speaks = self.listening() && self.wave.bars().any(|(.., voice)| voice);
        let talks = finger.starts && (speaks || held > GRAB_WITHIN);
        if !finger.grabs || still || self.carry.is_some() || talks || !self.lifts() {
            return;
        }
        if let Some(target) = self.fingers[index].target.take() {
            match target {
                Target::Key(_) => self.with_keys(now, |keys| keys.cancel_finger(finger.id, now)),
                target => self.touch(target, false, now),
            }
        }
        if finger.starts {
            self.asked = None;
            self.orders.push(Order::Discard);
        }
        self.orders.push(Order::Feel(Haptic::Threshold));
        self.sway(now);
        if self.bar_height.is_none() {
            // 앞의 입력란에서 받은 것이다.
            self.ceiling = f32::MAX;
        }
        let trail = VecDeque::from([(now, x, y)]);
        let (lean, under) = (self.leaning.get(), self.clearance.get());
        self.carry = Some(Carry { id: finger.id, from: (x, y), lean, under, trail });
    }

    /// 끌고 있는 고리가 손가락을 따라간다. 둘 수 있는 곳을 위아래로 벗어나면 조금만 따라간다.
    fn carry_to(&mut self, x: f32, y: f32, now: u64) {
        let (span, [lowest, highest]) = (self.span(), self.clearances());
        let Some(carry) = &mut self.carry else { return };
        carry.trail.push_back((now, x, y));
        while carry.trail.len() > 2 && carry.trail.front().is_some_and(|(at, ..)| now.saturating_sub(*at) > TRAIL) {
            carry.trail.pop_front();
        }
        let (lean, under) = (carry.lean + (x - carry.from.0) / span, carry.under + carry.from.1 - y);
        let kept = under.clamp(lowest, highest);
        self.lean.set(Moving::rest(lean.clamp(-1.0, 1.0)));
        self.under.set(Moving::rest(kept));
        let down = kept - under;
        self.pull.set(Moving::rest(stretch(down.abs(), self.dp(PULL)).copysign(down)));
        self.dirty = true;
    }

    /// 시스템이 끌던 손가락을 취소했다. 끌기 전의 자리로 돌아간다.
    fn put_back(&mut self, now: u64) {
        if self.carry.take().is_some() {
            let mut pull = self.pull.get();
            send(&mut pull, 0.0, SLIDE, self.still, now);
            self.pull.set(pull);
            self.dirty = true;
        }
    }

    /// 고리를 놓았다. 던진 빠르기로 미끄러져 멈출 곳에서, 옆으로는 가까운 쪽이나 가운데로 가고 위아래로는 그대로 선다.
    fn let_go(&mut self, now: u64) {
        let span = self.span();
        let Some(carry) = self.carry.take() else { return };
        let ends = (carry.trail.front(), carry.trail.back());
        let ((x, y), (across, up)) = match ends {
            (Some((start, x1, y1)), Some((end, x2, y2))) if end > start && now.saturating_sub(*end) <= TRAIL => {
                let each = 1000.0 / (end - start) as f32;
                ((*x2, *y2), ((x2 - x1) * each, (y1 - y2) * each))
            }
            (_, Some((_, x, y))) => ((*x, *y), (0.0, 0.0)),
            _ => (carry.from, (0.0, 0.0)),
        };
        let (gestures, kept) = (self.keys.gestures(), self.dp(KEPT));
        // 한쪽으로 옮길 때 다른 쪽으로 휜 거리와 빠르기는 보지 않는다.
        let (dx, dy) = ((x - carry.from.0).abs(), (y - carry.from.1).abs());
        let up = if up.abs() > across.abs() { up } else { 0.0 };
        let across = if across.abs() > up.abs() { across } else { 0.0 };
        let [stays_aside, stays_high] = [dx < kept.max(BENT * dy), up == 0.0 && dy < kept.max(BENT * dx)];
        let sideways = Place { at: self.lean.get().target(), velocity: across / span };
        let upward = Place { at: self.under.get().target(), velocity: up };
        let (at, side) = match throw(sideways) {
            at if at < -0.5 => (-1.0, Some(Side::Left)),
            at if at > 0.5 => (1.0, Some(Side::Right)),
            _ => (0.0, None),
        };
        // 위아래로만 옮겼으면 옆의 자리는 그대로 둔다.
        if !stays_aside || at != self.leans_to() {
            self.side = side;
        }
        let [lowest, highest] = self.clearances();
        let rest = throw(upward).clamp(lowest, highest);
        let rise = match () {
            () if stays_high => gestures.rise,
            () if (rest - self.usual_clearance()).abs() < kept => 0,
            () => (part(rest, self.dp(LOWEST), self.most_clearance()) * f32::from(Gestures::TOP)).round() as u16,
        };
        if gestures.rise != rise {
            self.keys.set_gestures(Gestures { rise, ..gestures });
            self.orders.push(Order::Place(rise));
        }
        let (mut lean, mut under) = (self.lean.get(), self.under.get());
        if self.still {
            lean.jump(self.leans_to());
            under.jump(self.wanted_clearance());
        } else {
            lean.fling(sideways, self.leans_to(), SLIDE, now);
            under.fling(upward, self.wanted_clearance(), SLIDE, now);
        }
        self.lean.set(lean);
        self.under.set(under);
        let mut pull = self.pull.get();
        send(&mut pull, 0.0, SLIDE, self.still, now);
        self.pull.set(pull);
        (self.dirty, self.renamed) = (true, true);
        // 스스로 옮겼으므로 어디로 갔는지 안다.
        self.know(now);
    }

    /// 버튼을 모을 쪽. 손이 정해지면 글을 치든 안 치든 그대로다. 카드가 있으면 고리를 한쪽으로 붙여 남는 자리에 카드를 놓는다.
    pub(super) fn leans_to(&self) -> f32 {
        let card = self.card_shown().is_some();
        let side = match self.voice() {
            true => self.toward().or(card.then_some(Side::Right)),
            false => self.strip_side(),
        };
        side.map_or(0.0, |side| if side == Side::Left { -1.0 } else { 1.0 })
    }

    /// 자판의 위의 줄에서 버튼을 모두 모아 둘 쪽. 가로로 든 휴대폰은 두 손으로 치므로 모으지 않는다.
    pub(super) fn strip_side(&self) -> Option<Side> {
        self.toward().filter(|_| !self.low())
    }

    /// 위의 줄에서 버튼을 모은 쪽의 이름. 글은 반대쪽으로 옮기면 다른 것으로 보아, 옅어졌다가 나타난다.
    pub(super) fn strip_name(&self) -> &'static str {
        match self.strip_side() {
            None => "",
            Some(Side::Left) => "left",
            Some(Side::Right) => "right",
        }
    }

    /// 손 쪽 끝에서 `from`만큼 떨어진 곳에서 시작하는 폭 `w`의 자리.
    fn seat_from(&self, side: Side, from: f32, w: f32) -> Rect {
        let strip = self.strip();
        let x = if side == Side::Left { strip.x + from } else { strip.x + strip.w - from - w };
        Rect { x, w, ..strip }
    }

    /// 손 쪽 끝에 늘 있는 버튼의 폭. 음성 키보드, 마이크, 이모지의 차례다.
    fn kept_width(&self) -> f32 {
        self.board_width() + self.mic_width() + if self.emojis_shown() { self.dp(SEAT) } else { 0.0 }
    }

    /// 손 쪽 맨 끝에 두는 음성 키보드 버튼의 폭. 음성 판이 없는 입력란에는 없다.
    fn board_width(&self) -> f32 {
        if self.opens_voice() { self.dp(SEAT) } else { 0.0 }
    }

    /// 손이 정해졌을 때의 마이크 버튼의 폭. 판에 마이크 키가 있으면 없다. 이모지 판에서는 그 앞의 판에 있던 만큼 비워 두어, 이모지 판을 연 자리를
    /// 다시 누르면 닫힌다.
    fn mic_width(&self) -> f32 {
        let emojis = self.emojis_open() && !self.keys.board().narrow;
        if self.mic_above() || emojis { self.mic_long() } else { 0.0 }
    }

    fn mic_long(&self) -> f32 {
        // 음성 키보드와 이모지 버튼, 그리고 그 네 배의 글이 들어갈 자리를 뺀 나머지.
        (self.strip().w - self.dp(6.0 * SEAT)).clamp(self.dp(MIC), self.dp(MIC_LONG))
    }

    /// 늘 있는 버튼의 다음에 두는, 있다가 없어지는 버튼의 폭. 고치기, 붙여넣기, 되돌리기의 차례다.
    fn passing_width(&self) -> [f32; 3] {
        let paste = self.paste_shown() && self.strip_row() != Row::Clip;
        let seat = |shown: bool, w: f32| if shown { w } else { 0.0 };
        [seat(self.fix_shown(), self.dp(SEAT)), seat(paste, self.dp(SEAT)), seat(self.undo_placed(), self.undo_width())]
    }

    /// 손이 정해졌을 때 위의 줄에서 버튼이 모두 쓰는 폭. 나머지에 제안, 복사한 글, 알림이 들어간다.
    fn taken_width(&self) -> f32 {
        match self.strip_row() {
            Row::Fixing => self.board_width() + self.mic_width(),
            _ => self.kept_width() + self.passing_width().iter().sum::<f32>(),
        }
    }

    /// 사용자가 버튼을 둔 쪽. 아직 옮기지 않았으면 `None`이다. 키보드를 닫아도 남는다.
    pub fn toward(&self) -> Option<Side> {
        self.side
    }

    /// 앞서 둔 쪽. 키보드가 열리기 전에 부르므로 버튼은 처음부터 그쪽에 있다.
    pub fn recall_side(&mut self, side: Option<Side>) {
        self.side = side;
        self.lean.set(Moving::rest(self.leans_to()));
        self.dirty = true;
    }

    /// 버튼을 `side`로 옮긴다.
    pub fn move_to(&mut self, side: Option<Side>) {
        self.side = side;
        (self.dirty, self.renamed) = (true, true);
    }

    /// 위의 줄의 빈 곳이면 버튼이 그리로 올 자리. 안의 `None`은 가운데다. 낱말의 제안이나 알릴 것이 나와 있거나, 버튼을 옮길 수 없는 판이면 없다.
    pub(super) fn vacant(&self, x: f32, y: f32, now: u64) -> Option<Option<Side>> {
        let empty = match self.strip_row() {
            Row::Calm => true,
            Row::Words => self.suggested.is_empty(),
            _ => false,
        };
        let moves = self.keys.gestures().moves && self.mic_above() && !self.low();
        // 버튼이 곧 나오거나 방금 없어진 자리를 거듭 누르는 것은 두드린 것이 아니다.
        let held = self.landing || self.held.iter().any(|(_, until)| now < *until);
        let free = empty && moves && !held && self.strip().contains(x, y) && self.under(x, y, now).is_none();
        let strip = self.strip();
        // 버튼이 한쪽에 모여 있으면 빈 곳의 바깥쪽 절반은 반대쪽 끝이고, 버튼에 가까운 절반은 가운데다.
        let near = (strip.w - self.taken_width()) / 2.0;
        free.then(|| match self.side {
            None => Some(if x < strip.center().0 { Side::Left } else { Side::Right }),
            Some(Side::Left) => (x > strip.x + strip.w - near).then_some(Side::Right),
            Some(Side::Right) => (x < strip.x + near).then_some(Side::Left),
        })
    }

    /// 위의 줄의 빈 곳을 두 번 두드리면 버튼을 그 자리로 옮긴다. 옮겼는지를 돌려준다.
    fn tap_vacant(&mut self, place: Option<Option<Side>>, now: u64) -> bool {
        let last = self.tapped.take();
        let Some(side) = place.filter(|side| self.side != *side) else { return false };
        let twice = last.is_some_and(|(other, at)| other == side && now < at + TWICE);
        if twice {
            self.move_to(side);
            self.moved_at = Some(now);
            self.orders.push(Order::Feel(Haptic::Tick));
        } else {
            self.tapped = Some((side, now));
        }
        twice
    }

    /// 지금 버튼이 한쪽으로 모인 정도.
    pub(super) fn leans(&self) -> f32 {
        self.leaning.get().clamp(-1.0, 1.0)
    }

    pub(super) fn is_still(&self) -> bool {
        self.still
    }

    /// 음성 판의 바탕을 없애고 고리를 띄울지 여부. 판을 덮는 것이 있으면 띄우지 않는다.
    pub(super) fn lifts(&self) -> bool {
        // 가로로 든 휴대폰은 낮아서 카드를 띄울 자리가 없다.
        let covered = self.low() && self.card_shown().is_some();
        self.voice() && !self.grounded && !self.picking && !covered
    }

    /// 버튼을 모으거나 되돌리는 것을 지금까지 움직인다. 화면이 바뀔 때마다 다시 그리므로 그릴 때 한다.
    pub(super) fn sway(&self, now: u64) {
        let mut lean = self.lean.get();
        if self.carry.is_none() {
            // 이모지 판의 위의 줄에는 묶음이 가득 차 있어 옮겨 갈 틈이 없다. 키보드가 열릴 때는 처음부터 그 자리에 있다.
            let jumps = self.still || self.emojis_open() || self.arrives.get();
            send(&mut lean, self.leans_to(), MORPH, jumps, now);
        }
        self.lean.set(lean);
        self.pulled.set(self.pull.get().at(now));
        self.leaning.set(lean.at(now));
        let mut under = self.under.get();
        let still = self.still || self.lift.get().at(now) <= 0.0;
        if self.carry.is_none() {
            send(&mut under, self.wanted_clearance(), MORPH, still, now);
        }
        self.under.set(under);
        self.clearance.set(under.at(now));
        let mut lift = self.lift.get();
        let far = self.rise(self.clearance.get()) / self.shape.dp;
        send(&mut lift, f32::from(self.lifts()), MORPH.over(far), self.still, now);
        self.lift.set(lift);
        self.lifted.set(lift.at(now));
        self.sway_clip(now);
    }

    /// 자리를 다 움직인 뒤의 것으로 셈하게 한다. [`Self::sway`]를 부르면 지금의 자리로 돌아온다.
    fn arrive(&self, now: u64) {
        self.sway(now);
        self.leaning.set(self.lean.get().target());
        self.lifted.set(self.lift.get().target());
        self.clearance.set(self.under.get().target());
    }

    /// 위의 줄의 왼쪽 끝에 두는 버튼들의 폭.
    fn seats(&self) -> f32 {
        self.dp(SEAT) * if self.emojis_shown() { 2.0 } else { 1.0 }
    }

    /// 글을 치지 않을 때 마이크 버튼의 자리. 손이 정해지지 않았으면 가운데에 있다.
    pub(super) fn mic_home(&self) -> Rect {
        self.mic_home_of(self.strip_side())
    }

    pub(super) fn mic_home_of(&self, side: Option<Side>) -> Rect {
        if let Some(side) = side {
            return self.seat_from(side, self.board_width(), self.mic_long());
        }
        // 접는 휴대폰의 덮개처럼 좁은 화면에서는 왼쪽의 버튼에 닿지 않는 폭까지만 넓힌다.
        let strip = self.strip();
        let w = self.dp(MIC_WIDE).min(strip.w - 2.0 * self.seats());
        Rect { x: strip.x + (strip.w - w) / 2.0, w, ..strip }
    }

    /// 듣는 동안의 파형의 자리. 버리기와 완료를 뺀 나머지를 모두 쓴다. 줄의 끝까지 쓰는 쪽은 아래 키의 끝에 맞춘다.
    pub(super) fn wave_of(&self, side: Option<Side>) -> Rect {
        let (strip, seat, edge) = (self.strip(), self.dp(SEAT), self.beside());
        let (from, to) = match side {
            Some(Side::Left) => (2.0 * seat, edge),
            Some(Side::Right) => (edge, 2.0 * seat),
            None if self.paired() => (self.dp(MIC) + seat, self.dp(MIC)),
            None => (seat, seat),
        };
        Rect { x: strip.x + from, w: strip.w - from - to, ..strip }
    }

    /// 버튼을 모은 쪽이 바뀌었을 때 막대가 새 자리에 다 온 정도. 버리기와 완료는 막대가 비켜 준 뒤에 나타난다.
    pub(super) fn arrived(&self) -> f32 {
        1.0 - 2.0 * (self.leaning.get() - self.leans_to()).abs().min(0.5)
    }

    /// 버튼을 모은 쪽이 바뀌는 동안에는 두 자리의 사이를 간다.
    pub(super) fn between(&self, place: impl Fn(Option<Side>) -> Rect) -> Rect {
        let lean = self.leaning.get().clamp(-1.0, 1.0);
        let side = if lean < 0.0 { Side::Left } else { Side::Right };
        let (from, to) = (place(None), place(Some(side)));
        Rect { x: mix(from.x, to.x, lean.abs()), w: mix(from.w, to.w, lean.abs()), ..from }
    }

    /// 막대가 있어야 할 곳.
    fn slot_now(&self) -> Slot {
        match self.face {
            _ if self.voice() => Slot::Ring,
            Face::Listening { .. } => Slot::Wave,
            Face::Transcribing => Slot::Wide,
            Face::Ready if self.thinks() => Slot::Wide,
            _ => Slot::Button,
        }
    }

    /// `at`이 있으면 마이크 버튼이 그때 있는 자리로, 없으면 다 옮겨 간 뒤의 자리로 셈한다.
    fn home(&self, slot: Slot, at: Option<u64>) -> Rect {
        let strip = self.strip();
        let inside = Rect { y: strip.y + self.dp(S1), h: strip.h - self.dp(S2), ..strip };
        match slot {
            Slot::Ring => self.fan().disc(),
            Slot::Wave => Rect { y: inside.y, h: inside.h, ..self.between(|side| self.wave_of(side)) },
            Slot::Wide => self.pill(self.between(|side| self.mic_home_of(side))),
            Slot::Button if self.mic_above() => {
                let twin = self.mic_twin().filter(|_| self.from_left);
                let mic = || match at {
                    None => self.mic_button(),
                    // 돌아오는 도중에 쪽이 바뀌면 두 자리의 사이를 지나 새 자리로 간다.
                    Some(now) if self.shown.at(now) > 0.01 && !self.paired() => {
                        self.between(|side| side.map_or_else(|| self.mic_roaming(now), |_| self.mic_home_of(side)))
                    }
                    Some(now) => self.slide(now)[1],
                };
                self.pill(twin.unwrap_or_else(mic))
            }
            Slot::Button => {
                let board = self.keys.board();
                // 나눈 판에는 마이크 키가 양쪽에 있다. 누른 쪽에서 나온다.
                let mics = board.keys().iter().filter(|key| key.code == Code::Voice).map(|key| key.rect);
                let mic = match self.from_left {
                    true => mics.min_by(|a, b| a.x.total_cmp(&b.x)),
                    false => mics.max_by(|a, b| a.x.total_cmp(&b.x)),
                };
                let rect = mic.or_else(|| board.find(Code::Space).map(|key| key.rect));
                rect.map_or(inside, |rect| self.cap(rect))
            }
        }
    }

    pub(super) fn bar_home(&self) -> Rect {
        self.home(self.slot_now(), None)
    }

    /// 막대를 `slot`으로 보낸다. 지금 보이는 자리에서 이어서 간다.
    fn fly_to(&mut self, slot: Slot, still: bool, now: u64) {
        if self.slot != slot {
            (self.bar_from, self.slot) = (self.bar(now), slot);
            self.flown.jump(0.0);
        }
        let to = self.settled(now, |scene| scene.home(slot, None));
        let far = (to.y - self.bar_from.y) / self.shape.dp;
        send(&mut self.flown, 1.0, MORPH.over(far), still, now);
    }

    /// 남은 전사가 다시 받아쓰는 것뿐인지 적는다. 글은 이미 다 보이므로 마이크를 누르면 바로 듣는다.
    pub fn set_rewriting(&mut self, rewriting: bool, now: u64) {
        if self.rewriting != rewriting {
            (self.rewriting, self.renamed, self.dirty) = (rewriting, true, true);
            self.offer(now);
        }
    }

    /// 다시 받아쓰는 동안 양쪽 끝의 마이크 버튼으로 바로 이어 말할 수 있는지 여부. 가운데의 막대에는 엄지가 닿지 않는다.
    fn offers_ends(&self) -> bool {
        self.paired() && self.face == Face::Transcribing && self.can_listen()
    }

    fn offer(&mut self, now: u64) {
        let offers = f32::from(self.offers_ends());
        send(&mut self.offers, offers, GLIDE, self.still, now);
    }

    /// 마이크를 누르면 바로 들을 수 있는지 여부.
    fn can_listen(&self) -> bool {
        self.face == Face::Ready || self.face == Face::Transcribing && self.rewriting && self.fixing.is_none()
    }

    /// 듣고 있거나 전사하고 있는지 여부.
    fn hears(&self) -> bool {
        matches!(self.face, Face::Listening { .. } | Face::Transcribing)
    }

    /// 자판에서 듣고 있거나 전사하고 있어 위의 줄에 막대가 있는지 여부.
    pub(super) fn docked(&self) -> bool {
        !self.voice() && (self.hears() || self.thinks())
    }

    /// 막대의 지금 자리.
    pub(super) fn bar(&self, now: u64) -> Rect {
        self.sway(now);
        let (from, to, part) = (self.bar_from, self.home(self.slot, Some(now)), self.flown.at(now));
        let [x, y, w, h] =
            [(from.x, to.x), (from.y, to.y), (from.w, to.w), (from.h, to.h)].map(|(a, b)| mix(a, b, part));
        Rect { x, y, w, h }
    }

    pub(super) fn inside(&self, inside: Inside, now: u64) -> f32 {
        self.insides[inside as usize].at(now)
    }

    /// 막대를 누를 수 있는 자리. 위의 줄에 있는 막대는 낮아서 줄 전체의 높이로 누른다.
    fn bar_zone(&self) -> Rect {
        let bar = self.bar_home();
        if !self.docked() {
            return bar;
        }
        let whole = Rect { y: 0.0, h: self.strip_height(), ..bar };
        match self.strip_side().filter(|_| self.listening()) {
            // 파형의 앞부분까지 완료가 눌린다.
            Some(side) => {
                let taken = self.dp(SEAT) + self.end_zones()[1].w;
                Rect { y: whole.y, h: whole.h, ..self.seat_from(side, taken, self.strip().w - taken) }
            }
            None => whole,
        }
    }

    /// 버리기와 완료를 누를 수 있는 자리. 음성 판에서는 시작한 자리를 다시 누르면 완료다.
    pub(super) fn end_zones(&self) -> [Rect; 2] {
        if self.docked() {
            let Some(side) = self.strip_side() else { return [self.first(), self.slot()] };
            // 완료는 시작한 마이크 버튼의 자리에서 눌린다. 그림은 버튼 하나의 폭이고, 그 옆은 파형이 쓴다.
            let seat = self.dp(SEAT);
            let done = (self.board_width() + self.mic_width() - seat).max(seat);
            return [self.seat_from(side, 0.0, seat), self.seat_from(side, seat, done)];
        }
        let fan = self.fan();
        [fan.spot(LAST), fan.disc()]
    }

    /// 자판에서 완료의 그림을 두는 자리. 손이 정해졌으면 버리기의 옆이다.
    pub(super) fn done_mark(&self) -> Rect {
        let seat = self.dp(SEAT);
        self.strip_side().map_or_else(|| self.end_zones()[1], |side| self.seat_from(side, seat, seat))
    }

    /// 위의 줄의 왼쪽 끝에 자판과 음성 판을 서로 바꾸는 버튼을 둘지 여부. 음성 판이 없는 입력란에는 앱을 여는 버튼을 둔다.
    pub(super) fn opens_voice(&self) -> bool {
        self.kind != Kind::Password && !self.kind.numeric()
    }

    /// 음성 판의 고리에 버튼이 모두 보이는지 여부. 듣거나 생각하는 동안에는 자판으로 돌아가는 버튼과 버리기만 남긴다.
    pub(super) fn opened(&self) -> bool {
        self.voice() && !self.listening() && !self.thinks() && !self.picking
    }

    /// 자판과 음성 판을 서로 바꾸는 버튼. 자판에서는 위의 줄의 왼쪽 끝에, 음성 판에서는 고리의 처음에 있다.
    pub(super) fn first(&self) -> Rect {
        if self.voice() { self.fan().spot(BOARD) } else { self.seat_of_first() }
    }

    fn seat_of_first(&self) -> Rect {
        let (strip, w) = (self.strip(), self.dp(SEAT));
        if let Some(twin) = self.mic_twin() {
            return Rect { x: twin.x + twin.w, w, ..strip };
        }
        match self.strip_side() {
            Some(side) => self.seat_from(side, 0.0, w),
            None => Rect { w, ..strip },
        }
    }

    /// 버튼을 모은 쪽이 바뀌는 중인지 여부.
    pub(super) fn rolls(&self, now: u64) -> bool {
        // 막 시작한 프레임에는 아직 제자리에 있다.
        let lean = self.lean.get();
        lean.moves(now) && lean.at(now) != lean.at(now.saturating_sub(16))
    }

    /// 거절한 붙여넣기 버튼을 아직 그리는지 여부. 그 자리에 다른 버튼이 나왔으면 비켜 준다.
    pub(super) fn paste_lingers(&self) -> bool {
        self.refuses(Target::Paste) && !self.undo_placed() && !(self.mic_centered() && self.slot_taken())
    }

    /// 고리의 고치기(0)나 되돌리기(1)가 쓸 수 없어 어두운 정도.
    pub(super) fn ease_idle(&self, which: usize, idle: bool, now: u64) -> f32 {
        let to = f32::from(idle);
        let mut idles = self.idles.get().unwrap_or([Moving::rest(to); 2]);
        send(&mut idles[which], to, GLIDE, self.still, now);
        self.idles.set(Some(idles));
        idles[which].at(now).clamp(0.0, 1.0)
    }

    /// 위의 줄에서 글이 들어가는 자리의 왼쪽 끝.
    pub(super) fn lead(&self) -> f32 {
        match self.strip_side() {
            Some(Side::Left) => self.strip().x + self.taken_width(),
            Some(Side::Right) => self.strip().x,
            None => {
                let last = if self.emojis_shown() { self.emojis_button() } else { self.first() };
                last.x + last.w
            }
        }
    }

    pub(super) fn emojis_button(&self) -> Rect {
        let first = self.first();
        match self.strip_side() {
            Some(side) => self.seat_from(side, self.board_width() + self.mic_width(), first.w),
            None => Rect { x: first.x + first.w, ..first },
        }
    }

    /// 이모지 버튼이 있는지 여부. 설정에서 켰을 때만 있고, 비밀번호와 숫자를 적는 칸에는 두지 않는다.
    pub(super) fn emojis_shown(&self) -> bool {
        self.emojis && !self.voice() && self.kind != Kind::Password && !self.kind.numeric()
    }

    /// 위의 줄의 오른쪽 끝에 마이크 버튼을 두는 판인지 여부. 천지인처럼 판에 마이크 키가 있으면 두지 않는다.
    pub(super) fn mic_above(&self) -> bool {
        let board = self.keys.board();
        matches!(board.layer, Layer::Letters(_) | Layer::Symbols | Layer::More | Layer::Control)
            && board.find(Code::Voice).is_none()
    }

    /// 자판에서 받아쓰기를 시작하는 버튼. 엄지로 띄어쓰기를 누를 때 닿지 않게 위의 줄에 둔다. 글을 치기 전에는 가운데에 크게, 글을 치는 동안에는
    /// 제안이 나올 자리를 남기고 오른쪽 끝에 작게 둔다.
    pub(super) fn mic_button(&self) -> Rect {
        if self.mic_centered() || self.strip_side().is_some() {
            return self.mic_home();
        }
        let (strip, w) = (self.strip(), self.dp(MIC));
        Rect { x: strip.x + strip.w - w, w, ..strip }
    }

    /// 마이크 버튼이 가운데와 줄의 끝을 오가는지 여부. 손이 정해졌거나 나눈 판이면 움직이지 않는다.
    pub(super) fn mic_roams(&self) -> bool {
        self.mic_above() && !self.paired() && self.strip_side().is_none()
    }

    /// 위의 줄의 마이크 버튼이 줄의 끝에서 떨어져 있는 정도(0~1).
    pub(super) fn mic_away(&self, now: u64) -> f32 {
        if self.mic_roams() { self.clip.away(now) } else { 0.0 }
    }

    /// 마이크 버튼을 가운데에 둘지 여부. 낱말마다 자리가 바뀌면 깜박이는 것으로 보이므로, 글을 치기 시작하면 보내거나 말하거나 다른
    /// 입력란으로 옮길 때까지 오른쪽에 둔다.
    pub(super) fn mic_centered(&self) -> bool {
        self.mic_roams() && self.strip_row() == Row::Calm
    }

    /// 마이크 버튼을 위의 줄의 양쪽 끝에 하나씩 두는지 여부. 나눈 판은 두 손으로 쥐고 치므로 어느 엄지로든 누를 수 있어야 한다. 사용자가 한쪽을 골랐으면
    /// 거기에 모은다.
    pub(super) fn paired(&self) -> bool {
        self.mic_above() && self.keys.board().split && self.strip_side().is_none()
    }

    /// 양쪽에 둘 때 왼쪽의 마이크 버튼. 오른쪽의 것은 [`Self::mic_button`]이다. 듣는 동안에는 둘 다 완료가 된다.
    pub(super) fn mic_twin(&self) -> Option<Rect> {
        self.paired().then(|| Rect { w: self.dp(MIC), ..self.strip() })
    }

    /// 위의 줄은 지금 무엇인가. 음성 판에서는 고리의 둘레를 말한다. 우선순위는 여기에만 있다.
    pub(super) fn strip_row(&self) -> Row {
        let (voice, covered) = (self.voice(), self.picking || self.card_shown().is_some());
        match () {
            () if self.emojis_open() => Row::Emojis,
            () if self.hears() || self.thinks() => Row::Bar,
            () if self.fixing.is_some() => Row::Fixing,
            () if self.notice.is_some() => Row::Notice,
            () if covered => Row::Covered,
            () if self.has_offers && (voice || !self.typing && self.suggested.is_empty()) => Row::Offers,
            () if self.hint.is_some() && self.can_hint() && self.has_clip_room() => Row::Hint,
            () if self.preview.is_some() && self.can_paste() && self.has_clip_room() => Row::Clip,
            () if !voice && (self.typing || !self.suggested.is_empty()) => Row::Words,
            () => Row::Calm,
        }
    }

    /// 복사한 것을 지금 내놓을 수 있는지 여부. 적는 중인 낱말이 있으면 제안이 나올 자리이므로 비워 둔다. 음성 판에는 낱말의 제안이 나오지 않는다.
    fn can_paste(&self) -> bool {
        let free = self.suggested.is_empty() && (self.image.is_some() || !self.keys.in_word());
        self.copied && self.pastes && !self.holds(Target::Paste) && (self.voice() || self.fresh || free)
    }

    /// 바꿀 말을 지금 내놓을 수 있는지 여부. 방금 누른 버튼의 자리를 비워 두는 동안에는 기다린다.
    fn can_hint(&self) -> bool {
        let held = self.holds(Target::Paste) || self.arranging.is_some();
        self.face == Face::Ready && !held && (self.voice() || self.suggested.is_empty() && !self.keys.in_word())
    }

    /// 알약을 보일 자리가 있는지 여부. 고리의 위에 알리는 글이 있으면 그 자리를 쓴다.
    fn has_clip_room(&self) -> bool {
        match self.voice() {
            true => !(self.lifts() && self.status_side() == 0.0 && self.has_word()),
            false => !self.typing,
        }
    }

    /// 마이크 버튼이 가운데에 있을 때 오른쪽 끝의 자리. 앱 버튼과 좌우가 맞게 버튼 하나만 둔다. 되돌리기, 고른 글 고치기, 붙여넣기의 차례로
    /// 쓰고, 아무것도 없으면 고치기 버튼을 둔다.
    fn slot(&self) -> Rect {
        let (strip, w) = (self.strip(), self.dp(SEAT));
        if self.paired() {
            let x = self.tail();
            return Rect { x, w: strip.x + strip.w - x, ..strip };
        }
        Rect { x: strip.x + strip.w - w, w, ..strip }
    }

    /// 오른쪽 끝의 자리에 붙여넣기보다 먼저 둘 것이 있는지 여부.
    fn slot_taken(&self) -> bool {
        self.undo_placed() || self.chosen && self.fixable
    }

    /// 오른쪽 끝의 자리를 비워 둘지 여부. 방금 누른 버튼이 없어진 자리에 다른 버튼이 바로 나오면 거듭 누른 손가락이 그것을 누른다.
    fn slot_held(&self) -> bool {
        let arranging = self.arranging.is_some() || self.arranged.target() > 0.0;
        arranging || !self.held.is_empty() || self.refuses(Target::Paste) || self.refuses(Target::Undo)
    }

    /// 자판의 마이크 버튼으로 받아쓸 수 없는지 여부. 비밀번호는 말로 적지 않는다.
    fn is_muted(&self) -> bool {
        self.kind == Kind::Password || matches!(self.face, Face::Blocked { .. })
    }

    /// `target`이 시킨 일을 할 수 없었다. 까닭을 글로 적지 않고, 그 버튼을 잠시 어둡게 하며 좌우로 흔든다. 버튼만 보고 알 수 있을 때 쓴다.
    pub fn refuse(&mut self, target: Target, now: u64) {
        // 거듭 거절하면 어두운 채로 다시 흔든다.
        if !self.refuses(target) {
            self.eased = self.refused.map(|(last, _)| (last, self.dimmed));
            if let Some((_, dimmed)) = &mut self.eased {
                send(dimmed, 0.0, GLIDE, self.still, now);
            }
            self.dimmed.jump(0.0);
        }
        self.refused = Some((target, now));
        send(&mut self.dimmed, 1.0, TOUCH, self.still, now);
        self.orders.push(Order::Feel(Haptic::Threshold));
        (self.dirty, self.renamed) = (true, true);
    }

    pub(super) fn refuses(&self, target: Target) -> bool {
        self.refused.is_some_and(|(refused, _)| refused == target)
    }

    /// `target`의 버튼이 어두운 정도(0~1)와 옆으로 밀린 거리.
    pub(super) fn refusal(&self, target: Target, now: u64) -> (f32, f32) {
        let Some((_, since)) = self.refused.filter(|(refused, _)| *refused == target) else {
            let eased = self.eased.filter(|(last, _)| *last == target);
            return (eased.map_or(0.0, |(_, dimmed)| dimmed.at(now)), 0.0);
        };
        let passed = now.saturating_sub(since) as f32 / SHAKE as f32;
        let swing = if self.still || passed >= 1.0 { 0.0 } else { (passed * 6.0 * PI).sin() * (1.0 - passed) };
        (self.dimmed.at(now), swing * self.dp(5.0))
    }

    /// 다른 입력란으로 옮겼다. 글을 치기 전으로 본다.
    pub fn move_on(&mut self) {
        self.typing = false;
    }

    /// 마이크 버튼을 누를 수 있는지 여부. 알림이나 답을 막은 까닭이 있어도 그대로 있고, 막대가 위의 줄에 있을 때만 없다.
    pub(super) fn mic_shown(&self) -> bool {
        self.mic_above() && !self.docked()
    }

    /// 위의 줄에서 글이 들어가는 자리의 오른쪽 끝.
    pub(super) fn tail(&self) -> f32 {
        let strip = self.strip();
        let last = match self.strip_side() {
            Some(Side::Left) => 0.0,
            Some(Side::Right) => self.taken_width(),
            None if self.mic_above() => self.dp(MIC),
            None => 0.0,
        };
        strip.x + strip.w - last
    }

    /// 말하는 언어를 고르는 버튼. 언어 목록이 고리를 덮은 동안에는 위의 줄의 오른쪽 끝에 이름과 함께 있다.
    pub(super) fn speech_button(&self) -> Rect {
        if !self.picking {
            return self.fan().spot(SPEECH);
        }
        let (strip, w) = (self.strip(), self.speech_width());
        Rect { x: strip.x + strip.w - w, w, ..strip }
    }

    /// 위의 줄에서 되돌리기 버튼의 폭. 바꿀 말을 보이는 알약이 있거나 한쪽에 모은 버튼이 줄에 다 들어가지 않으면 그림만 둔다.
    fn undo_width(&self) -> f32 {
        let taken = self.kept_width() + 2.0 * self.dp(SEAT) + self.named();
        let narrow = self.strip_side().is_some() && taken > self.strip().w;
        if narrow || self.hinted().is_some() { self.dp(SEAT) } else { self.named() }
    }

    /// 받아쓴 글을 지우거나 되돌리는 버튼. 붙여넣기 버튼이 없어도 그 자리를 비워 두어, 누르려는 사이에 옮겨지지 않는다.
    pub(super) fn undo_button(&self) -> Rect {
        if self.voice() {
            return self.fan().spot(UNDO);
        }
        if let Some(side) = self.strip_side() {
            let [fix, paste, _] = self.passing_width();
            return self.seat_from(side, self.kept_width() + fix + paste, self.undo_width());
        }
        if self.mic_centered() {
            return self.slot();
        }
        if self.offered() || self.hinted().is_some() {
            let w = self.undo_width();
            return Rect { x: self.tail() - w, w, ..self.strip() };
        }
        let paste = self.paste_button();
        Rect { x: paste.x + paste.w, w: self.named(), ..paste }
    }

    /// 붙여넣기 버튼. 음성 판에서는 고리의 바깥에 있어, 있다가 없어져도 다른 버튼이 그대로 있다. 자판에서는 고치기 버튼이 들어갈 폭을 남기고, 모자라면 이름 없이
    /// 그림만 보인다.
    pub(super) fn paste_button(&self) -> Rect {
        if self.voice() {
            return if self.previewed().is_some() { self.clip_of_ring() } else { self.moon() };
        }
        if self.previewed().is_some() {
            return self.clip_in_row(self.tail() - self.reserved());
        }
        if let Some(side) = self.strip_side() {
            return self.seat_from(side, self.kept_width() + self.passing_width()[0], self.dp(SEAT));
        }
        if self.mic_centered() {
            let slot = self.slot();
            return if self.slot_taken() { Rect { x: self.lead(), ..slot } } else { slot };
        }
        let (strip, x) = (self.strip(), self.lead() + self.dp(S1));
        // 고치기 버튼은 글을 골랐을 때만, 되돌리기 버튼은 고르지 않았을 때만 있다.
        let fits = match self.undo_placed() {
            true => self.tail() - x >= 2.0 * self.named(),
            false => self.tail() - self.dp(SEAT) - x >= self.named(),
        };
        Rect { x, w: if fits { self.named() } else { self.dp(SEAT) }, ..strip }
    }

    /// 알약의 자리.
    pub(super) fn pill_button(&self) -> Rect {
        match self.hinted() {
            Some(_) if self.voice() => self.clip_of_ring(),
            Some(_) => self.clip_in_row(self.tail() - self.reserved()),
            None => self.paste_button(),
        }
    }

    /// 음성 판에서 작은 붙여넣기 버튼의 자리와, 알약의 자리.
    pub(super) fn moon(&self) -> Rect {
        self.fan().moon(self.dp(MOON))
    }

    /// 고리가 다 옮겨 간 뒤의 알약의 폭.
    pub(super) fn clip_settled(&self) -> f32 {
        let lean = self.leaning.replace(self.status_side());
        let width = self.clip_of_ring().w;
        self.leaning.set(lean);
        width
    }

    pub(super) fn clip_of_ring(&self) -> Rect {
        self.clip_afloat(self.fan().area(), self.moon(), self.leaning.get())
    }

    /// 알약이나 제안의 오른쪽에 다른 버튼을 두려고 남기는 폭.
    pub(super) fn reserved(&self) -> f32 {
        match () {
            // 버튼은 글이 들어가는 자리에 들지 않는다.
            () if self.strip_side().is_some() => 0.0,
            () if self.undo_placed() => self.undo_width(),
            () if self.chosen && self.fixable => self.dp(SEAT),
            () => 0.0,
        }
    }

    /// 자리를 다 움직인 뒤의 모습으로 셈한다.
    pub(super) fn settled<T>(&self, now: u64, run: impl FnOnce(&Self) -> T) -> T {
        self.arrive(now);
        let found = run(self);
        self.sway(now);
        found
    }

    /// 위의 줄에 보일 것이 바뀌었다.
    pub(super) fn renew(&mut self) {
        (self.dirty, self.renamed) = (true, true);
        self.suggest();
    }

    /// 가장 긴 언어의 이름이 들어가는 폭.
    fn speech_width(&self) -> f32 {
        self.dp(SPEECH_END) + self.sp(87.0)
    }

    /// 그림과 네 글자의 이름이 들어가는 버튼의 폭.
    fn named(&self) -> f32 {
        self.dp(S10) + self.sp(56.0)
    }

    pub(super) fn paste_shown(&self) -> bool {
        match self.strip_row() {
            Row::Clip => true,
            // 고리가 옆면에 붙으면 알약과 자리가 겹친다. 위의 줄에서는 두 말이 다 보이게 비켜 준다.
            Row::Hint => self.voice() && self.status_side() == 0.0 && self.can_paste(),
            Row::Words => self.can_paste(),
            Row::Calm => self.can_paste() && self.has_paste_room(),
            _ => false,
        }
    }

    /// 마이크 버튼이 가운데에 있을 때 그 왼쪽에 붙여넣기 버튼을 둘 자리가 있는지 여부. 오른쪽 끝을 다른 버튼이 쓸 때만 왼쪽에 둔다. 이모지
    /// 버튼까지 있거나 버튼을 한쪽으로 모으면 마이크 버튼과 겹친다.
    fn has_paste_room(&self) -> bool {
        let fits = || self.lead() + self.dp(SEAT) <= self.mic_button().x;
        !self.mic_centered() || !self.slot_taken() || fits()
    }

    /// 낱말의 제안을 보일지 여부. 찍은 화면을 붙여넣는 버튼이나 되돌리기 버튼이 있으면 그 자리를 내어 준다. 정리한 글을 확인하는 동안에는 되돌리기
    /// 버튼의 자리를 비워 둔다.
    pub(super) fn suggestions_shown(&self) -> bool {
        // 막대가 올라오는 동안에는 옅어지며 비켜 준다.
        matches!(self.strip_row(), Row::Words | Row::Bar)
            && !self.paste_shown()
            && !self.undo_placed()
            && !self.landing
            && !self.holds(Target::Suggestion(0))
    }

    /// 눌러서 앱을 여는 알림의 자리.
    pub(super) fn ask_area(&self) -> Option<Rect> {
        if !self.asks || self.notice_shown().is_none() {
            return None;
        }
        if self.voice() {
            let room = self.status_room();
            // 판의 맨 아래에 적은 글은 낮다. 글의 위와 판의 아래까지 눌린다.
            let more = if self.lifts() { 0.0 } else { self.below() };
            return Some(room.inset_by(0.0, -more));
        }
        let x = self.lead();
        Some(Rect { x, w: self.tail() - x, ..self.strip() })
    }

    /// 고치기 버튼. 음성 판에서는 고리에, 자판에서는 위의 줄에서 받아쓰기를 시작하는 버튼의 왼쪽에 있다.
    pub(super) fn fix_button(&self) -> Rect {
        if self.voice() {
            return self.fan().spot(FIX);
        }
        if let Some(side) = self.strip_side() {
            return self.seat_from(side, self.kept_width(), self.dp(SEAT));
        }
        if self.mic_centered() {
            return self.slot();
        }
        let w = self.dp(SEAT);
        Rect { x: self.tail() - w, w, ..self.strip() }
    }

    /// 언어 모델의 답을 기다리는지 여부.
    pub(super) fn thinks(&self) -> bool {
        matches!(self.fixing, Some(Caption::Thinking { .. }))
    }

    /// 판에 보이는 카드.
    pub(super) fn card_shown(&self) -> Option<&Card> {
        self.card.as_ref().filter(|_| self.voice() && self.face == Face::Ready && !self.thinks())
    }

    /// 카드의 자리. 고리를 한쪽으로 붙이고 남은 자리를 쓴다. 고리를 띄웠으면 그 옆에 글만큼만 놓는다.
    pub(super) fn card_area(&self) -> Rect {
        let (stage, side, gap) = (self.stage(), self.dp(2.5), self.dp(S1));
        let (now, lifted) = (self.leaning.get(), self.lifted.get());
        // 고리가 움직이는 동안에도 카드의 줄이 다시 나뉘지 않게 다 움직인 자리로 셈한다.
        self.leaning.set(self.leans_to());
        let floats = self.lifts();
        self.lifted.set(if floats { lifted } else { 0.0 });
        let ring = self.fan().area();
        self.leaning.set(now);
        self.lifted.set(lifted);
        let edge = if floats { self.dp(S2) } else { side };
        let (from, to) = match self.leans_to() < 0.0 {
            true => (ring.x + ring.w + gap, stage.x + stage.w - edge),
            false => (stage.x + edge, ring.x - gap),
        };
        if floats {
            let h = self.card_tall.get().clamp(self.dp(tokens::REACH), ring.h);
            let w = (to - from).min(self.dp(320.0));
            let x = if self.leans_to() < 0.0 { from } else { to - w };
            return Rect::new(x, ring.center().1 - h / 2.0, w, h);
        }
        // 맨 아래에는 알릴 글을 적는다.
        let room = self.ring_room();
        Rect::new(from, room.y, to - from, room.h)
    }

    /// 떠 있는 카드에 넣을 글의 높이. 고리보다 높으면 바뀐 곳의 둘레만 보인다.
    pub(super) fn fit_card(&self, tall: f32) {
        self.card_tall.set(tall);
    }

    /// 고치기 버튼이 보이는지 여부. 자판에서는 글을 골랐거나 그 자리를 쓰는 것이 없을 때만 있다.
    pub(super) fn fix_shown(&self) -> bool {
        // 듣기 시작하기 전의 한 장면에 나왔다 사라지지 않게 한다.
        let ready = self.face == Face::Ready && self.asked.is_none();
        let here = match self.strip_row() {
            Row::Emojis | Row::Bar => false,
            _ if self.voice() => !self.picking,
            Row::Fixing | Row::Notice => false,
            Row::Calm if !self.chosen => {
                self.mic_above() && !self.paste_shown() && !self.slot_held() && !self.undo_placed()
            }
            _ => self.chosen,
        };
        self.fixable && ready && here
    }

    /// 음성 판에 보이는, 방금 고친 것을 짧게 적은 글.
    pub(super) fn fixed(&self) -> Option<&str> {
        self.fixed.as_deref().filter(|_| self.voice() && self.notice_shown().is_none())
    }

    /// 말하는 언어의 버튼이 보이는지 여부.
    pub(super) fn speech_shown(&self) -> bool {
        self.opened() || self.voice() && self.picking
    }

    /// 지우기나 되돌리기 버튼이 보이는지 여부.
    pub(super) fn undo_shown(&self) -> bool {
        self.undo_placed() && !self.landing && !self.holds(Target::Undo)
    }

    /// 지우기나 되돌리기 버튼이 있거나, 되돌리기 버튼이 나올 자리를 비워 두었는지 여부.
    ///
    /// 말하는 동안에는 글이 더 늘거나 바뀌므로 받아쓰기를 마친 뒤에 보인다. 무엇을 되돌릴 수 있는지는 그 전에도 알려 둔다. 음성 판에서 쉬는 동안
    /// 정리했으면 다시 말하기 전까지 되돌리기 버튼만 보인다. 자판에서는 듣는 동안의 막대가 그 줄을 모두 쓴다.
    pub(super) fn undo_placed(&self) -> bool {
        // 되돌리기 버튼을 잠시 내놓지 않을 때도 자리는 그대로 둔다. 그 자리에서 낱말의 제안이 눌리지 않는다.
        let kept = !self.holds(Target::Undo) || self.untidies();
        match self.strip_row() {
            Row::Bar if self.listening() => self.voice() && self.paused && self.tidied && self.fixing.is_none(),
            _ if self.face == Face::Transcribing => false,
            _ if self.voice() => kept && (self.undo || self.reverts() || self.landing),
            Row::Emojis | Row::Bar | Row::Fixing | Row::Notice => false,
            // 자판에서는 저절로 다듬은 글을 되돌릴 때만 있다. 글을 치면 되돌릴 수 없게 되어 제안에 자리를 내어 준다.
            _ => kept && !self.chosen && (self.reverts() || self.landing),
        }
    }

    /// 판에 보이는 알림.
    pub(super) fn notice_shown(&self) -> Option<&str> {
        self.notice.as_ref().map(|(text, _)| text.as_str())
    }

    /// 언어 목록의 칸.
    pub(super) fn language(&self, index: usize) -> Rect {
        let columns = if self.low() { 5 } else { 3 };
        let rows = LANGUAGES.len().div_ceil(columns);
        let board = self.board();
        let (w, h) = (board.w / columns as f32, board.h / rows as f32);
        Rect::new(board.x + (index % columns) as f32 * w, board.y + (index / columns) as f32 * h, w, h)
    }

    pub(super) fn suggestion(&self, index: usize) -> Rect {
        let (strip, left) = (self.strip(), self.lead());
        let end = if self.fix_shown() && self.strip_side().is_none() { self.fix_button().x } else { self.tail() };
        let w = (end - left) / self.suggested.len().max(1) as f32;
        Rect { x: left + index as f32 * w, w, ..strip }
    }

    pub(super) fn group(&self, index: usize) -> Rect {
        let strip = self.strip();
        if !self.emojis_shown() {
            let w = strip.w / (emoji::GROUPS.len() + 1) as f32;
            return Rect { x: strip.x + index as f32 * w, w, ..strip };
        }
        // 이모지 버튼은 다시 누를 수 있게 그 자리에 두고, 최근에 쓴 것을 앱 버튼의 자리에 놓는다.
        if self.strip_side().is_some() {
            return self.group_around(index);
        }
        let left = self.lead();
        let w = (strip.x + strip.w - left) / emoji::GROUPS.len() as f32;
        match index {
            0 => self.first(),
            _ => Rect { x: left + (index - 1) as f32 * w, w, ..strip },
        }
    }

    /// 이모지 판을 닫는 버튼의 양옆을 나눠 쓰는 묶음의 자리. 버튼은 판을 연 자리에 그대로 있다.
    fn group_around(&self, index: usize) -> Rect {
        let (strip, button, count) = (self.strip(), self.emojis_button(), emoji::GROUPS.len() + 1);
        let (left, right) = (button.x - strip.x, strip.x + strip.w - button.x - button.w);
        let before = (left / (left + right) * count as f32).round() as usize;
        let (x, w, at) = match index < before {
            true => (strip.x, left / before as f32, index),
            false => (button.x + button.w, right / (count - before) as f32, index - before),
        };
        Rect { x: x + at as f32 * w, w, ..strip }
    }

    // 이모지 목록 --------------------------------------------------------------

    pub(super) fn emojis_open(&self) -> bool {
        self.keys.board().layer == Layer::Emoji
    }

    /// 이모지 목록이 보이는 곳. 판의 맨 아랫줄에는 키가 있다.
    pub(super) fn emoji_area(&self) -> Rect {
        let board = self.board();
        Rect { h: board.h - self.row(), ..board }
    }

    fn emoji_columns(&self) -> usize {
        ((self.board().w / self.dp(42.0)) as usize).max(6)
    }

    fn emoji_cell(&self) -> f32 {
        self.board().w / self.emoji_columns() as f32
    }

    /// 묶음마다 첫 번째 이모지의 번호, 줄, 이모지의 수. 첫 묶음은 최근에 쓴 것이다.
    fn sections(&self) -> impl Iterator<Item = (usize, usize, usize)> {
        let columns = self.emoji_columns();
        let recent = self.keys.recent().len();
        let lengths = std::iter::once(recent).chain(emoji::GROUPS.iter().map(|group| group.list.len()));
        lengths.scan((0, 0), move |(first, row), length| {
            let section = (*first, *row, length);
            *first += length;
            *row += length.div_ceil(columns);
            Some(section)
        })
    }

    /// 보이는 이모지의 번호와 자리.
    pub(super) fn emojis(&self, now: u64) -> impl Iterator<Item = (usize, Rect)> {
        let (columns, cell, area) = (self.emoji_columns(), self.emoji_cell(), self.emoji_area());
        let top = self.scroll.at(now);
        let first_row = (top / cell).floor().max(0.0) as usize;
        let last_row = ((top + area.h) / cell).ceil().max(0.0) as usize;
        self.sections().flat_map(move |(first, row, length)| {
            let start = first_row.saturating_sub(row) * columns;
            let end = (last_row.saturating_sub(row) * columns).min(length);
            (start..end).map(move |i| {
                let (x, y) = ((i % columns) as f32 * cell, (row + i / columns) as f32 * cell - top);
                (first + i, Rect::new(area.x + x, area.y + y, cell, cell))
            })
        })
    }

    pub(super) fn emoji(&self, index: usize) -> &str {
        let recent = self.keys.recent();
        if let Some(emoji) = recent.get(index) {
            return emoji;
        }
        let mut rest = index - recent.len();
        for group in emoji::GROUPS {
            match group.list.get(rest) {
                Some(emoji) => return emoji,
                None => rest -= group.list.len(),
            }
        }
        ""
    }

    /// 지금 보고 있는 묶음.
    pub(super) fn current_group(&self, now: u64) -> usize {
        let row = ((self.scroll.at(now) + 1.0) / self.emoji_cell()).max(0.0) as usize;
        let seen = self.sections().enumerate().filter(|(_, (_, first, length))| *first <= row && *length > 0);
        seen.last().map_or(0, |(index, _)| index)
    }

    fn measure_emojis(&mut self) {
        let columns = self.emoji_columns();
        let rows: usize = self.sections().map(|(_, _, length)| length.div_ceil(columns)).sum();
        self.scroll.set_end(rows as f32 * self.emoji_cell() - self.emoji_area().h);
    }

    // 밖에서 알리는 것 ----------------------------------------------------------

    /// 화면의 크기가 바뀌었다. 모두 움직이지 않고 새 자리에 놓인다.
    pub fn resize(&mut self, shape: Shape) {
        if self.shape != shape {
            self.shape = shape;
            // 끌던 거리는 앞의 화면에서 잰 것이다. 손가락이 더 움직이면 새 화면에서 다시 끌기 시작한다.
            self.carry = None;
            self.pull.set(Moving::rest(0.0));
            self.fit();
            self.place_bar(true, 0);
        }
    }

    /// 판의 크기에 맞춘다.
    fn fit(&mut self) {
        self.keys.set_wide(self.large().then(|| self.wide(self.splitting()).0));
        let Rect { w, h, .. } = self.board();
        // 화면에서 제자리에 있는 것은 키보드의 아래 끝이다. 움직이던 것과 옅어지던 것이 높이가 바뀐 만큼 뛰지 않게 한다.
        let (tall, last) = (self.height(), self.tall);
        let down = if last > 0.0 { tall - last } else { 0.0 };
        self.tall = tall;
        self.bar_from.y += down;
        self.fades.get_mut().sink(down);
        self.keys.resize(w / self.shape.dp, h / self.shape.dp);
        self.measure_emojis();
        self.dirty = true;
    }

    /// 색을 어두운 모드나 밝은 모드로 바꾼다. 이미 그 모드면 `false`다.
    pub fn set_theme(&mut self, dark: bool) -> bool {
        let theme = if dark { Theme::DARK } else { Theme::LIGHT };
        let changed = self.theme != theme;
        (self.theme, self.dirty) = (theme, self.dirty || changed);
        changed
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// 자판이 저절로 대문자와 마침표를 적을지 정한다. 말한 글에는 쓰지 않는다.
    pub fn set_helps(&mut self, capitals: bool, double_space: bool, now: u64) {
        let shift = self.keys.shift();
        self.keys.set_helps(capitals, double_space);
        if self.keys.shift() != shift {
            self.refresh(now);
        }
    }

    /// 키의 동작을 바꾼다. 진동의 세기는 진동을 내는 쪽이 따른다.
    pub fn set_gestures(&mut self, gestures: Gestures, now: u64) {
        let before = self.keys.board().clone();
        self.keys.set_gestures(gestures);
        self.follow(before, now);
    }

    /// 한글을 천지인으로 적을지 정한다.
    pub fn set_cheonjiin(&mut self, on: bool, now: u64) {
        let before = self.keys.board().clone();
        self.keys.set_cheonjiin(on);
        self.follow(before, now);
    }

    /// 위의 줄에 이모지 버튼을 둘지 정한다.
    pub fn set_emojis(&mut self, shown: bool) {
        if self.emojis != shown {
            (self.emojis, self.renamed, self.dirty) = (shown, true, true);
            self.place_bar(true, 0);
        }
    }

    /// 글자 판의 맨 위에 숫자 줄을 둘지 정한다.
    pub fn set_number_row(&mut self, shown: bool) {
        if self.number_row != shown {
            self.number_row = shown;
            self.keys.set_number_row(shown);
            self.pressed = [Moving::rest(0.0); KEYS];
            self.fit();
            self.place_bar(true, 0);
            self.resized = true;
        }
    }

    /// 넓은 화면을 세로와 가로로 들었을 때 판을 둘로 나눌지 정한다.
    pub fn set_split(&mut self, splits: [bool; 2]) {
        if self.splits != splits {
            self.splits = splits;
            self.pressed = [Moving::rest(0.0); KEYS];
            self.fit();
            self.place_bar(true, 0);
        }
    }

    /// 움직임을 줄이도록 설정한 기기인지 알린다.
    pub fn set_still(&mut self, still: bool) {
        self.still = still;
    }

    /// 입력란이 열렸다. `voice`면 음성 판을 먼저 연다. 비밀번호와 숫자는 말로 적기 어려우므로 자판을 연다.
    pub fn open(&mut self, editor: Editor, before: &str, cursor: Cursor, enter: Enter, voice: bool) {
        let height = self.board_height();
        (self.kind, self.enter) = (editor.kind, enter);
        self.pastes = !editor.raw;
        self.keys.open(editor, before, cursor);
        // 보내고 나면 앱이 빈 입력란을 다시 연다.
        self.typing &= !before.is_empty();
        let by_hand = editor.kind == Kind::Password || editor.kind.numeric();
        if voice && !by_hand {
            self.keys.show(Layer::Voice);
        }
        // 버튼은 입력란이 열릴 때마다 바뀌므로 누르고 있던 것을 잊는다.
        let holds = self.keys.holds();
        self.fingers.retain(|finger| holds && matches!(finger.target, Some(Target::Key(_))));
        self.keys.opened();
        self.touched.clear();
        self.behind = None;
        (self.picking, self.undo, self.notice) = (false, false, None);
        (self.asks, self.after) = (false, None);
        (self.fixable, self.fixing, self.fixed, self.quiet) = (false, None, None, None);
        // `ceiling`은 새 자리를 받을 때까지 그대로 둔다. 같은 입력란을 다시 열었을 때 고리가 뛰어올라 덮지 않는다.
        (self.bar_height, self.placing) = (None, None);
        // 키보드가 열릴 때는 이미 떠 있거나 바탕이 있어야 한다. 바탕이 보였다가 없어지면 깜박인다.
        self.lift.set(Moving::rest(f32::from(self.lifts())));
        self.under.set(Moving::rest(self.wanted_clearance()));
        // `held`는 그대로 둔다. 되돌린 글을 넣자마자 앱이 입력란을 다시 열어도 거듭 누른 손가락이 글을 지우지 않는다.
        (self.card, self.tidied, self.landing, self.sending) = (None, false, false, false);
        self.arranging = None;
        self.arranged.jump(0.0);
        (self.refused, self.asked, self.visits) = (None, None, false);
        self.eased = None;
        self.dimmed.jump(0.0);
        self.busy_next = self.busy_next.filter(|_| self.face == Face::Transcribing);
        self.ordered = false;
        if !holds {
            self.pressed = [Moving::rest(0.0); KEYS];
        }
        for value in [&mut self.list, &mut self.popup, &mut self.steer, &mut self.swipe, &mut self.pulse] {
            value.jump(0.0);
        }
        self.switches = false;
        // 새로 연 입력란에서는 앞의 입력란에 있던 것을 누르려던 것이 아니다.
        self.known.clear();
        self.suggest();
        self.renamed = true;
        self.fit();
        self.place_bar(true, 0);
        self.resized |= height != self.board_height();
    }

    /// 화면이 바뀌어 새로 만든 키보드가 앞의 키보드에서 잠시 내놓지 않던 버튼을 이어서 내놓지 않는다.
    pub fn take_after(&mut self, last: &Self, now: u64) {
        self.held = last.held.clone();
        (self.copied, self.image, self.fresh) = (last.copied, last.image, last.fresh);
        (self.preview, self.hint) = (last.preview.clone(), last.hint.clone());
        (self.later, self.after) = (last.later.clone(), last.after.clone());
        self.side = last.side;
        // 같은 입력란이 다시 열려도 있던 것이 다시 나타나지 않는다.
        self.fades = RefCell::new(last.fades.take());
        self.tall = last.tall;
        self.pilled.set(last.pilled.get());
        if last.asks {
            (self.notice, self.asks) = (last.notice.clone(), true);
        }
        self.wait_again(now);
    }

    /// 잠시 내놓지 않는 버튼이 있으면 그 시간을 지금부터 다시 센다. 입력란이 다시 열리는 동안에는 거듭 누른 것이 키보드에 닿지 않아, 열린
    /// 뒤에 처음 닿은 손가락이 새로 나온 버튼을 누를 수 있다.
    pub fn wait_again(&mut self, now: u64) {
        self.held.iter_mut().for_each(|(_, until)| *until = now + SETTLE_LONG);
        // 입력란이 열린 뒤에 어두워져야 바뀐 것이 보인다.
        self.mute(now);
    }

    /// 마이크 버튼의 모양을 쓸 수 있는지에 맞춘다.
    fn mute(&mut self, now: u64) {
        let muted = f32::from(self.is_muted());
        send(&mut self.muted, muted, GLIDE, self.still, now);
        self.dirty |= self.muted.moves(now);
    }

    /// 듣다가 자판으로 바꿨다. 치려고 돌아왔으면 말은 끝난 것이므로 말한 글을 넣는다.
    fn stop_to_type(&mut self) {
        self.visits = false;
        self.orders.extend([Order::Feel(Haptic::Done), Order::Stop]);
    }

    /// 듣다가 연 음성 판을 닫고 자판으로 돌아간다.
    fn go_back(&mut self, now: u64) {
        self.visits = false;
        if self.voice() {
            let before = self.keys.board().clone();
            let letters = Layer::Letters(self.keys.language());
            self.keys.show(if self.kind.numeric() { Layer::Pad } else { letters });
            self.follow(before, now);
        }
    }

    pub fn set_face(&mut self, face: Face, now: u64) {
        if self.face == face {
            return;
        }
        self.asked = None;
        if matches!(face, Face::Listening { .. }) {
            if self.asks {
                // 말이 끝나면 그 자리에 지우기와 되돌리기가 나온다.
                self.clear_notice();
            }
            self.wave.clear();
            self.typing = false;
            (self.undo, self.fixed, self.card) = (false, None, None);
            (self.tidied, self.paused, self.landing) = (false, false, false);
            self.held.retain(|(target, _)| *target != Target::Undo);
            self.set_arranging(false, now);
        } else {
            self.quiet = None;
        }
        self.busy_next = (face == Face::Transcribing).then_some(now + BUSY);
        if face != Face::Ready && self.picking {
            self.pick_language(false, now);
        }
        self.face = face;
        self.renamed = true;
        self.place_bar(false, now);
        self.mute(now);
        if self.visits && self.face == Face::Ready && !self.thinks() {
            self.go_back(now);
        }
        if !self.hears()
            && let Some(text) = self.later.take()
        {
            self.notify(text, now);
        }
        // 지시를 듣고 있었는지는 그때의 완료가 없어지는 데까지만 쓴다.
        self.ordered &= self.hears() || self.fixing.is_some();
    }

    pub fn face(&self) -> &Face {
        &self.face
    }

    pub fn set_speech(&mut self, label: &'static str) {
        self.dirty |= self.speech != label;
        self.renamed |= self.speech != label;
        self.speech = label;
    }

    /// 복사한 글이 있는지 알린다. 무엇을 복사했는지는 받지 않는다.
    pub fn set_copied(&mut self, copied: bool) {
        self.dirty |= self.copied != copied || self.image.is_some();
        self.renamed |= self.copied != copied || self.image.is_some();
        (self.copied, self.image, self.fresh, self.pictured) = (copied, None, false, false);
    }

    /// 이 입력란에 붙여넣을 수 있는 그림을 복사했다. `at`은 클립보드에 들어간 시각(epoch ms), `recent`는 그것이 방금인지, `pictured`는
    /// 보여 줄 작은 그림이 있는지 여부다. 같은 그림을 여러 번 알려도 된다.
    pub fn set_image(&mut self, at: u64, recent: bool, pictured: bool) {
        if self.image != Some(at) {
            (self.image, self.fresh) = (Some(at), recent);
        }
        (self.copied, self.pictured, self.dirty, self.renamed) = (true, pictured, true, true);
        self.suggest();
    }

    /// 음성 판의 알약에 적을 글이 있는지 여부. 알림은 빼고 본다.
    fn has_word(&self) -> bool {
        let blocked = matches!(self.face, Face::Blocked { .. });
        blocked || self.fixed.is_some() || self.arranged.target() > 0.0
    }

    /// 복사한 것을 붙여넣기 전에 무엇인지 보여 준다. 글을 치기 시작하면 버튼으로 줄어든다. `None`이면 버튼만 둔다.
    pub fn set_preview(&mut self, preview: Option<Preview>) {
        self.dirty |= self.preview != preview;
        self.renamed |= self.preview != preview;
        self.preview = preview;
        self.suggest();
    }

    /// 지금 보여 줄 미리 보기.
    pub(super) fn previewed(&self) -> Option<&Preview> {
        self.preview.as_ref().filter(|_| self.strip_row() == Row::Clip)
    }

    pub fn set_undo(&mut self, undo: bool) {
        self.dirty |= self.undo != undo;
        self.renamed |= self.undo != undo;
        self.undo = undo;
    }

    /// 저절로 다듬은 글을 되돌릴 수 있는지 알린다. 요약과 카드는 보이지 않고 버튼의 이름만 바뀐다.
    ///
    /// 되돌릴 수 없게 되면 같은 자리에 지우기 버튼이 나온다. 거듭 누른 손가락이 그것을 누르지 않게 잠시 비워 둔다.
    pub fn set_tidied(&mut self, tidied: bool, now: u64) {
        if self.tidied == tidied {
            return;
        }
        if !tidied {
            self.hold(&[Target::Undo], now);
        }
        self.tidied = tidied;
        (self.dirty, self.renamed) = (true, true);
    }

    /// 되돌릴 글이 마이크를 켠 채 쉬는 동안 정리한 것인지 알린다.
    pub fn set_paused(&mut self, paused: bool) {
        if self.paused != paused {
            self.paused = paused;
            (self.dirty, self.renamed) = (true, true);
        }
    }

    /// 정리한 글을 넣고 아직 확인하지 못했는지 알린다. 되돌릴 수 있게 될 때까지 버튼의 자리를 비워 둔다.
    ///
    /// 그 자리에 지우기 버튼을 두면 되돌리려던 손가락이 말한 글을 모두 지운다. 확인하지 못하고 끝나면 그 자리에 나올
    /// 지우기 버튼과 낱말의 제안을 잠시 내놓지 않는다.
    pub fn set_landing(&mut self, landing: bool, now: u64) {
        if self.landing == landing {
            return;
        }
        if !landing && !self.tidied {
            self.hold(&[Target::Undo], now);
            if !self.voice() {
                self.hold(&[Target::Suggestion(0), Target::Paste], now);
            }
        }
        self.landing = landing;
        (self.dirty, self.renamed) = (true, true);
    }

    /// 말이 들어갈 때까지 보내기를 미루는지 알린다.
    pub fn set_sending(&mut self, sending: bool, now: u64) {
        if std::mem::replace(&mut self.sending, sending) != sending {
            self.refresh(now);
        }
    }

    /// 확정한 글을 언어 모델이 정리하고 있는지 알린다. 1초가 지나도 끝나지 않으면 음성 판에서는 마이크 버튼 안에,
    /// 자판에서는 제안이 없을 때 되돌리기 버튼이 나올 자리에 작게 보인다.
    /// 누르는 자리는 바뀌지 않고 화면 낭독기도 읽지 않는다. 다시 듣기 시작하거나 다른 입력란이 열리면 저절로 사라진다.
    pub fn set_arranging(&mut self, arranging: bool, now: u64) {
        if arranging {
            self.rehears = false;
            // 이미 기다리고 있거나 보이고 있으면 그대로 둔다.
            if self.arranged.target() == 0.0 {
                self.arranging = self.arranging.or(Some(now + PATIENT));
            }
            return;
        }
        self.arranging = None;
        if self.arranged.target() > 0.0 {
            send(&mut self.arranged, 0.0, GLIDE, self.still, now);
            self.dirty = true;
        }
    }

    /// [`Self::set_arranging`]과 같은 자리에, 방금 한 말을 바꾼 언어로 다시 받아쓰고 있다고 보인다. 끝나면 `set_arranging`으로 치운다.
    pub fn show_rehearing(&mut self, now: u64) {
        self.dirty |= !self.rehears;
        self.set_arranging(true, now);
        self.rehears = true;
    }

    /// 누르면 다듬기 전의 글로 돌아가는지 여부. 연필로 고친 것이 있으면 그것부터 되돌린다.
    fn untidies(&self) -> bool {
        (self.tidied || self.landing) && self.fixed.is_none()
    }

    /// 되돌리기 버튼이면 참, 받아쓴 글을 지우는 버튼이면 거짓.
    pub(super) fn reverts(&self) -> bool {
        self.tidied || self.fixed.is_some()
    }

    /// 고칠 글이 있는지, 그것이 선택한 글인지 알린다.
    pub fn set_fixable(&mut self, fixable: bool, chosen: bool) {
        let changed = (self.fixable, self.chosen) != (fixable, chosen);
        self.dirty |= changed;
        self.renamed |= changed;
        (self.fixable, self.chosen) = (fixable, chosen);
    }

    /// 글을 고치는 지시를 듣는 동안 보여 줄 글을 정한다. 듣지 않으면 `None`이다.
    pub fn set_fixing(&mut self, fixing: Option<Caption>, now: u64) {
        let thought = self.thinks();
        self.dirty |= self.fixing != fixing;
        self.renamed |= self.fixing.is_some() != fixing.is_some();
        self.ordered |= matches!(fixing, Some(Caption::Target(_) | Caption::Said(_)));
        if self.fixing.is_some() && fixing.is_none() {
            // 답이 와서 "중지"가 저절로 사라질 때 그것을 누르던 손가락도 있다.
            self.keep_clear(now);
        }
        self.fixing = fixing;
        if self.thinks() != thought {
            // 막대의 모양과 움직이는 점은 기다리는지에 따라 정해진다. 누가 바꾸든 함께 맞춘다.
            let busy = self.thinks() || self.face == Face::Transcribing;
            self.busy_next = busy.then_some(now + BUSY);
            self.renamed = true;
            self.place_bar(false, now);
        }
    }

    /// `targets`를 지금부터 잠시 내놓지 않는다.
    fn hold(&mut self, targets: &[Target], now: u64) {
        self.held.retain(|(target, _)| !targets.contains(target));
        self.held.extend(targets.iter().map(|target| (*target, now + SETTLE_LONG)));
        (self.dirty, self.renamed) = (true, true);
    }

    fn holds(&self, target: Target) -> bool {
        self.held.iter().any(|(held, _)| *held == target)
    }

    /// 붙여넣기 버튼이 나올 자리에 있던 것이 없어졌다.
    fn keep_clear(&mut self, now: u64) {
        if self.copied && self.pastes {
            self.hold(&[Target::Paste], now);
        }
    }

    /// 언어 모델에 맡긴 지시를 보여 주고 답을 기다린다.
    pub fn think(&mut self, said: String, now: u64) {
        self.card = None;
        self.set_fixing(Some(Caption::Thinking { said, opening: false }), now);
    }

    /// 모델을 여는 중인지 알린다.
    pub fn set_opening(&mut self, value: bool) {
        if let Some(Caption::Thinking { opening, .. }) = &mut self.fixing {
            self.dirty |= *opening != value;
            *opening = value;
        }
    }

    /// 답을 기다리지 않는다.
    pub fn rest(&mut self, now: u64) {
        if self.thinks() {
            self.set_fixing(None, now);
        }
    }

    /// 언어 모델이 고친 글을 보여 준다.
    pub fn show_card(&mut self, card: Option<Card>, now: u64) {
        if self.card == card && card.is_none() {
            return;
        }
        if let Some(card) = card.as_ref().filter(|_| !self.voice()) {
            // 자판에서 시켰으면 판을 바꾸지 않는다. 고친 글은 입력란에 보이고, 확인할 것이 있을 때만 알린다.
            let note = card.note.clone();
            self.set_fixing(None, now);
            return note.into_iter().for_each(|note| self.notify(note, now));
        }
        self.card = card;
        self.set_fixing(None, now);
        self.renamed = true;
        self.place_bar(false, now);
    }

    /// 방금 고친 것을 짧게 적은 글을 정한다. 되돌릴 수 없게 되면 `None`이다.
    pub fn set_fixed(&mut self, fixed: Option<String>, now: u64) {
        if self.fixed.is_some() && fixed.is_none() {
            self.keep_clear(now);
        }
        self.dirty |= self.fixed != fixed;
        self.renamed |= self.fixed != fixed;
        self.fixed = fixed;
    }

    /// 이 시각까지 말이 없으면 듣기를 끝낸다. 누르고 있으면 손을 뗄 때 끝낸다.
    pub fn set_quiet(&mut self, quiet: Option<u64>) {
        self.quiet = quiet;
    }

    /// 보이고 있는 알림. 입력란을 다시 열면 [`Self::open`]이 치우므로 이어서 보이려면 먼저 꺼내 둔다.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take().map(|(text, _)| text)
    }

    /// 보이고 있거나 말이 끝나면 보일 알림이 있는지 여부.
    pub fn is_notifying(&self) -> bool {
        self.notice.is_some() || self.later.is_some() || self.after.is_some()
    }

    /// 앞의 알림을 치운다.
    pub fn clear_notice(&mut self) {
        self.dirty |= self.notice.is_some();
        self.renamed |= self.notice.is_some();
        (self.notice, self.asks) = (None, false);
    }

    /// 이 글을 보이고 있거나 뒤에 보일 것인지 여부.
    pub fn tells(&self, text: &str) -> bool {
        let notices = [&self.notice, &self.after].into_iter().flatten().map(|(text, _)| text);
        notices.chain(&self.later).any(|told| told == text)
    }

    /// 이 글을 알리지 않는다. 알리고 있었으면 치울 시각이고, 아직 보이지 않았으면 그 시각이 없다.
    pub fn withdraw(&mut self, text: &str) -> Option<Option<u64>> {
        let waited = self.later.take_if(|later| later == text).is_some()
            | self.after.take_if(|(after, _)| after == text).is_some();
        let shown = self.notice.take_if(|(notice, _)| notice == text).map(|(_, until)| until);
        if shown.is_some() {
            (self.dirty, self.renamed) = (true, true);
        }
        match shown {
            Some(until) => Some(Some(until)),
            None => waited.then_some(None),
        }
    }

    /// 이 글이 보이고 있으면 `until`에 치운다.
    pub fn shorten_notice(&mut self, text: &str, until: u64) {
        if let Some((_, end)) = self.notice.as_mut().filter(|(notice, _)| notice == text) {
            *end = until.min(*end);
        }
    }

    /// 누르면 앱을 여는 알림을 보인다. 글자를 치면 치운다.
    pub fn ask(&mut self, text: String, now: u64) {
        self.ask_until(text, now + ASK);
    }

    /// 입력란을 다시 열기 전에 [`Self::take_ask`]로 꺼내 둔 알림을 이어서 보인다.
    pub fn ask_until(&mut self, text: String, until: u64) {
        (self.notice, self.asks) = (Some((text, until)), true);
        (self.dirty, self.renamed) = (true, true);
    }

    /// 누를 수 있는 알림과 그것을 치울 때. 앱은 자판을 열면서 같은 입력란을 여러 번 열 수 있어, 그때마다 치우면 보기도 전에 사라진다.
    pub fn take_ask(&mut self, now: u64) -> Option<(String, u64)> {
        let asks = std::mem::take(&mut self.asks);
        self.notice.take_if(|_| asks).filter(|(_, until)| *until > now)
    }

    /// [`Self::ask`]로 보인 알림이 있는지 여부.
    pub fn is_asking(&self) -> bool {
        self.ask_area().is_some()
    }

    pub fn notify(&mut self, text: String, now: u64) {
        (self.notice, self.asks) = (Some((text, now + NOTICE)), false);
        (self.dirty, self.renamed) = (true, true);
    }

    /// 앱의 다른 곳에서 알리는 글을 보인다. 말하는 동안 가려 보이지 않으면 말이 끝난 뒤에 보인다.
    pub fn tell(&mut self, text: String, now: u64) {
        if self.hears() && (self.docked() || self.fixing.is_some()) {
            self.later = Some(text);
        } else {
            self.notify(text, now);
        }
    }

    /// 지금 보이는 알림이나 카드가 있으면 그것을 읽을 시간을 준 뒤에 보인다. 바로 보이면 그 글과 되돌리기 버튼을 가린다.
    pub fn tell_after(&mut self, text: String, now: u64) {
        let notice = self.notice.as_ref().map(|(_, until)| *until);
        match notice.or(self.card.is_some().then_some(now + NOTICE)) {
            Some(at) => self.after = Some((text, at)),
            None => self.tell(text, now),
        }
    }

    pub fn level(&mut self, level: Level, now: u64) {
        if self.listening() {
            self.wave.push(level, now);
            self.dirty = true;
        }
    }

    /// 말한 글이 확정돼 입력란에 들어갔다.
    pub fn landed(&mut self, now: u64) {
        if !self.still {
            self.pulse.kick(9.0, SNAP, now);
        }
    }

    /// 자판의 로직. 바꾼 뒤에는 [`Self::refresh`]로 화면을 맞춘다. 판은 바꾸지 않는다.
    pub fn keys(&mut self) -> &mut Keys {
        &mut self.keys
    }

    /// 음성 판이 열려 있는지 여부. 비밀번호와 숫자를 적는 곳이면 `None`이다.
    pub fn choice(&self) -> Option<bool> {
        let by_hand = self.kind == Kind::Password || self.kind.numeric();
        // 이모지 판은 잠깐 연 것이므로 그 앞의 판으로 답한다.
        (!by_hand).then(|| self.voice() && !self.visits || self.emojis_open() && self.behind == Some(Layer::Voice))
    }

    // 움직임 ------------------------------------------------------------------

    /// 막대와 그 안의 것을 지금 상태에 맞는 자리로 보낸다.
    fn place_bar(&mut self, still: bool, now: u64) {
        // 지금의 자리로 보내므로, 자리가 바뀐 것은 이 뒤의 것만 본다.
        self.centered = self.mic_centered();
        self.offer(now);
        let still = still || self.still;
        let folded = self.voice() && (self.listening() || self.thinks());
        send(&mut self.folded, f32::from(folded), GLIDE, still, now);
        self.sway(now);
        self.fly_to(self.slot_now(), still, now);
        let inside = match self.face {
            Face::Ready if self.thinks() => Inside::Busy,
            Face::Ready => Inside::Mic,
            Face::Listening { .. } => Inside::Wave,
            Face::Transcribing => Inside::Busy,
            Face::Blocked { .. } => Inside::Mic,
        };
        for (value, kind) in self.insides.iter_mut().zip(INSIDES) {
            let shown = kind == inside;
            send(value, f32::from(shown), if shown { GLIDE } else { TOUCH }, still, now);
        }
        let visible = self.voice() || self.docked();
        let roomy = f32::from(self.voice());
        if self.shown.at(now) <= 0.01 {
            self.roomy.jump(roomy)
        } else {
            send(&mut self.roomy, roomy, GLIDE, still, now)
        }
        let (ready, live) = (self.face == Face::Ready && !self.thinks(), self.listening());
        // 자판의 마이크 버튼으로 돌아갈 때는 흐려지지 않고 그 자리에 앉는다. 둘이 겹쳐 보이지 않는다.
        self.lands = (!visible && !still && self.mic_above() && self.shown.at(now) > 0.5).then_some(self.flown.until());
        if self.lands.is_none() {
            send(&mut self.shown, f32::from(visible), if visible { TOUCH } else { GLIDE }, still, now);
        }
        send(&mut self.ready, f32::from(ready), GLIDE, still, now);
        send(&mut self.live, f32::from(live), GLIDE, still, now);
        self.dirty = true;
    }

    /// 자판의 로직이 판을 바꿨으면 새 판을 보여 준다. `before`는 바뀌기 전의 판이다. 빠르게 치는 동안 키가 깜박이지 않게, 움직임 없이 바로 바꾼다.
    fn follow(&mut self, before: Board, now: u64) {
        if *self.keys.board() != before {
            if !self.emojis_open() {
                self.behind = None;
            }
            self.renamed = true;
            self.pressed = [Moving::rest(0.0); KEYS];
            if self.picking {
                self.pick_language(false, now);
            }
            let voices = (before.layer == Layer::Voice) != self.voice();
            if before.layer != Layer::Emoji && !self.emojis_open() && !self.still {
                self.turn.jump(0.0);
                send(&mut self.turn, 1.0, if voices { GLIDE } else { TOUCH }, false, now);
                self.was = Some(before);
            } else {
                self.turn.jump(1.0);
            }
            self.fit();
            self.scroll.jump(0.0);
            self.place_bar(false, now);
        }
        self.refresh(now);
    }

    /// [`Self::keys`]로 바꾼 것을 화면에 옮긴다.
    pub fn refresh(&mut self, now: u64) {
        for (key, value) in self.keys.board().keys().iter().zip(&mut self.pressed) {
            if self.keys.pressed(key) || self.sending && key.code == Code::Enter {
                // 손가락이 닿은 다음 프레임에 다 눌린 모양이 보인다.
                value.jump(1.0);
            } else {
                send(value, 0.0, SNAP, self.still, now);
            }
        }
        if self.keys.steering() && self.steer.target() == 0.0 {
            self.orders.push(Order::Feel(Haptic::Threshold));
        }
        send(&mut self.steer, f32::from(self.keys.steering()), TOUCH, self.still, now);
        match self.keys.swiping() {
            Some(swipe) => self.swipe.jump((swipe.dx / SPAN).clamp(-1.0, 1.0)),
            None => send(&mut self.swipe, 0.0, SNAP, self.still, now),
        }
        let switches = self.keys.swiping().is_some_and(|swipe| swipe.ready);
        if switches && !self.switches {
            self.orders.push(Order::Feel(Haptic::Threshold));
        }
        self.switches = switches;
        if self.keys.popup().is_none() {
            self.popup.jump(0.0);
        } else if self.popup.target() == 0.0 {
            self.popup.jump(0.4);
            send(&mut self.popup, 1.0, SNAP, self.still, now);
            self.orders.push(Order::Feel(Haptic::Threshold));
        }
        let suggested = !self.suggested.is_empty();
        self.suggest();
        if suggested && self.suggested.is_empty() {
            self.keep_clear(now);
        }
        self.dirty = true;
    }

    fn suggest(&mut self) {
        let words = self.keys.suggestions();
        let words = &words[..words.len().min(3)];
        self.renamed |= self.suggested != words || self.shift != self.keys.shift();
        self.shift = self.keys.shift();
        self.suggested.clear();
        self.suggested.extend(words);
        let offered = self.paste_shown();
        if self.offered != offered {
            (self.offered, self.renamed, self.dirty) = (offered, true, true);
        }
        let hinted = self.hinted().is_some();
        if self.hinted != hinted {
            (self.hinted, self.renamed, self.dirty) = (hinted, true, true);
        }
        let centered = self.mic_centered();
        if self.centered != centered {
            (self.centered, self.renamed, self.dirty) = (centered, true, true);
        }
    }

    fn pick_language(&mut self, open: bool, now: u64) {
        self.picking = open;
        self.renamed = true;
        send(&mut self.list, f32::from(open), if open { GLIDE } else { TOUCH }, self.still, now);
        self.dirty = true;
    }

    /// 눌린 정도(0~1).
    pub(super) fn touched(&self, target: Target, now: u64) -> f32 {
        self.touched.iter().find(|(known, _)| *known == target).map_or(0.0, |(_, value)| value.at(now))
    }

    fn touch(&mut self, target: Target, down: bool, now: u64) {
        self.touched.retain(|(known, value)| *known == target || value.target() > 0.0 || value.moves(now));
        let known = self.touched.iter().position(|(known, _)| *known == target);
        let index = known.unwrap_or_else(|| {
            self.touched.push((target, Moving::rest(0.0)));
            self.touched.len() - 1
        });
        let value = &mut self.touched[index].1;
        if down {
            value.jump(1.0)
        } else {
            send(value, 0.0, SNAP, self.still, now)
        }
        self.dirty = true;
    }

    /// 다음 프레임도 그려야 하는지 여부.
    pub fn moves(&self, now: u64) -> bool {
        if self.clip.moves(now) {
            return true;
        }
        let Self { shown, ready, live, pulse, steer, swipe, popup, list, arranged, dimmed, muted, roomy, turn, .. } =
            self;
        let mut values = [shown, ready, live, pulse, steer, swipe, popup, list, arranged, dimmed, muted, roomy, turn]
            .into_iter()
            .chain([&self.flown, &self.offers])
            .chain(&self.insides)
            .chain(&self.pressed)
            .chain(self.touched.iter().map(|(_, value)| value));
        let shakes = self.refused.is_some_and(|(_, since)| now < since + SHAKE) && !self.still;
        values.any(|value| value.moves(now))
            || self.lean.get().moves(now)
            || self.lift.get().moves(now)
            || self.pull.get().moves(now)
            || self.seen.get().moves(now)
            || self.arrives.get()
            || self.under.get().moves(now)
            || self.folded.moves(now)
            || self.scroll.moves(now)
            || self.fades.borrow().moves(now)
            || self.eased.is_some_and(|(_, dimmed)| dimmed.moves(now))
            || self.slid.get().is_some_and(|sliding| sliding.moves(now))
            || self.idles.get().is_some_and(|idles| idles.iter().any(|value| value.moves(now)))
            || self.pilled.get().is_some_and(|(_, pill)| pill.iter().any(|value| value.moves(now)))
            || shakes
    }

    /// 마지막으로 물은 뒤에 화면이 바뀌었는지 여부.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// 마지막으로 물은 뒤에 키보드의 높이가 바뀌었는지 여부.
    pub fn take_resized(&mut self) -> bool {
        std::mem::take(&mut self.resized)
    }

    /// 마지막으로 물은 뒤에 화면 낭독기가 읽을 것이 바뀌었는지 여부.
    pub fn take_renamed(&mut self, now: u64) -> bool {
        self.notice(now);
        std::mem::take(&mut self.renamed)
    }

    pub fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    /// 다음에 [`Self::tick`]을 부를 시각.
    pub fn wake(&self) -> Option<u64> {
        let words = self.fingers.iter().filter(|finger| matches!(finger.target, Some(Target::Suggestion(_))));
        let forget = words.map(|finger| finger.since + FORGET).min();
        let notice = self.notice.as_ref().map(|(_, until)| *until);
        let rumble = self.rumble;
        [
            self.keys.wake(),
            rumble,
            self.wave.wake(),
            self.busy_next,
            self.quiet,
            self.held.iter().map(|(_, until)| *until).min(),
            self.arranging,
            self.asked,
            self.lands,
            self.refused.map(|(_, since)| since + REFUSE).filter(|_| self.dimmed.target() > 0.0),
            forget,
            notice,
            self.after.as_ref().map(|(_, at)| *at),
            self.placing.map(|(_, at)| at),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn tick(&mut self, now: u64) {
        let due = |at: Option<u64>| at.is_some_and(|at| at <= now);
        if due(self.keys.wake()) {
            let erased = self.keys.erases(now);
            self.with_keys(now, |keys| keys.tick(now));
            // 낱말은 천천히 지워지므로 지울 때마다, 글자는 정한 간격으로 울린다. 앞의 진동과 너무 가까우면 늦춘다.
            if erased.is_some() && self.rumble.is_none() {
                let gap = self.keys.gestures().erase.repeat().rumble;
                self.rumble = Some(self.rumbled.map_or(now, |last| now.max(last + gap)));
            }
        }
        if due(self.rumble) {
            let erasing = self.keys.erasing();
            let next = now + self.keys.gestures().erase.repeat().rumble;
            self.rumble = (erasing == Some(Erasing::Letter)).then_some(next);
            if erasing.is_some() {
                self.rumbled = Some(now);
                self.orders.push(Order::Tap(Tap::Delete));
            }
        }
        self.place_editor(now);
        self.dirty |= self.wave.tick(now);
        if due(self.busy_next) {
            self.busy = self.busy.wrapping_add(1);
            self.busy_next = Some(now + BUSY);
            self.dirty = true;
        }
        if due(self.notice.as_ref().map(|(_, until)| *until)) {
            self.notice = None;
            (self.dirty, self.renamed) = (true, true);
        }
        if let Some((text, _)) = self.after.take_if(|(_, at)| *at <= now) {
            self.tell(text, now);
        }
        let held = self.held.len();
        self.held.retain(|(_, until)| *until > now);
        if self.held.len() != held {
            (self.dirty, self.renamed) = (true, true);
        }
        if due(self.arranging) {
            self.arranging = None;
            send(&mut self.arranged, 1.0, GLIDE, self.still, now);
            self.dirty = true;
        }
        if due(self.lands) {
            self.lands = None;
            self.shown.jump(0.0);
            self.dirty = true;
        }
        if due(self.asked) {
            self.asked = None;
            self.place_bar(false, now);
            (self.dirty, self.renamed) = (true, true);
        }
        if let Some((target, since)) = self.refused
            && since + REFUSE <= now
            && self.dimmed.target() > 0.0
        {
            // 없어진 버튼은 밝아지지 않고 그대로 사라진다.
            let stays = match target {
                // 그동안 다시 복사했으면 버튼이 그대로 있다.
                Target::Paste => self.copied,
                Target::Undo => self.voice(),
                _ => true,
            };
            self.refused = stays.then_some((target, since));
            send(&mut self.dimmed, 0.0, GLIDE, self.still, now);
            (self.dirty, self.renamed) = (true, true);
        }
        if due(self.quiet.take_if(|at| *at <= now)) && !self.fingers.iter().any(|f| f.target == Some(Target::Fix)) {
            self.orders.push(Order::Stop);
        }
        let held = self.fingers.iter_mut().find_map(|finger| match finger.target {
            Some(Target::Suggestion(index)) if finger.since + FORGET <= now => {
                finger.target = None;
                Some(index)
            }
            _ => None,
        });
        if let Some(index) = held {
            self.touch(Target::Suggestion(index), false, now);
            if let Some(word) = self.suggested.get(index).copied() {
                self.keys.forget(&word);
                self.orders.push(Order::Feel(Haptic::Discard));
                self.notify(say::keyboard::suggestion_forgotten().to_owned(), now);
                self.refresh(now);
            }
        }
    }

    // 누르기 ------------------------------------------------------------------

    /// 자판의 로직에 넘기고, 돌려받은 일을 처리한다.
    fn with_keys(&mut self, now: u64, run: impl FnOnce(&mut Keys) -> &[Action]) {
        let (before, language) = (self.keys.board().clone(), self.keys.language());
        let speaks = before.layer == Layer::Voice && self.listening();
        for action in run(&mut self.keys).to_vec() {
            match action {
                Action::Voice => self.speak(now),
                Action::VoiceEnd => self.orders.push(Order::Stop),
                action => {
                    match action {
                        Action::Submit => self.typing = false,
                        // 붙여넣기는 친 것으로 보지 않는다. 누른 자리로 마이크 버튼이 옮겨 오면 거듭 누른 손가락이 받아쓰기를 시작한다.
                        Action::Commit(_) | Action::Compose(_) => self.typing = true,
                        _ => {}
                    }
                    self.orders.push(Order::Type(action));
                    self.fresh = false;
                    if self.asks {
                        self.clear_notice();
                    }
                }
            }
        }
        if speaks && !matches!(self.keys.board().layer, Layer::Voice | Layer::Emoji) {
            self.stop_to_type();
        }
        if self.keys.language() != language && self.swipe.at(now) != 0.0 {
            // 다음 언어의 이름이 지금 있는 자리에서 가운데로 이어 온다.
            let at = self.swipe.at(now);
            self.swipe.jump(at - at.signum());
        }
        self.follow(before, now);
    }

    /// 듣는 동안의 막대와 음성 판의 마이크 버튼이 자판의 마이크 버튼에서 나오게 한다.
    fn lift_mic(&mut self, now: u64) {
        if self.mic_shown() {
            // 판을 바꾼 뒤에는 마이크 버튼의 자리를 알 수 없으므로 지금 적어 둔다.
            // 막대가 아직 돌아오는 중이면 거기에서 이어 간다.
            self.bar_from = if self.shown.at(now) > 0.5 && !self.voice() {
                self.bar(now)
            } else {
                self.home(Slot::Button, Some(now))
            };
            self.slot = Slot::Button;
            self.flown.jump(0.0);
            // 버튼이 나타나는 중이면 지금 보이는 만큼에서 이어 간다.
            let seen = self.fades.borrow().seen(Part::Mic, now).max(self.shown.at(now));
            self.shown.jump(seen);
            self.lands = None;
        }
    }

    /// 자판에서 위의 줄의 마이크 버튼을 눌렀다. 판의 마이크 키와 하는 일이 같다.
    fn speak_from_strip(&mut self, now: u64) {
        let before = self.keys.board().clone();
        if self.face != Face::Ready {
            self.orders.push(Order::Tap(Tap::Function));
        }
        if !self.is_muted() {
            self.lift_mic(now);
        }
        self.speak(now);
        let turned = self.keys.board().layer != before.layer;
        self.follow(before, now);
        if turned {
            self.know(now);
        }
    }

    /// 자판의 마이크 키를 눌렀다. 듣는 중이면 멈추고, 아니면 음성 판을 열고 듣기 시작한다.
    fn speak(&mut self, now: u64) {
        if self.listening() {
            return self.orders.push(Order::Stop);
        }
        if let Face::Blocked { reason, fix: true } = self.face {
            // 앱에서 해결할 것이 있으면 까닭을 적고, 누르면 앱을 연다.
            self.refuse(Target::Mic, now);
            return self.ask(say::keyboard::tap_to_open(reason), now);
        }
        if let Face::Blocked { reason, .. } = self.face {
            self.refuse(Target::Mic, now);
            return self.tell(reason.to_owned(), now);
        }
        if self.is_muted() {
            return self.refuse(Target::Mic, now);
        }
        if self.asked.is_some_and(|until| now < until) {
            // 거듭 눌렀다. 앞에 시킨 듣기가 곧 시작된다.
            return;
        }
        // 조합하던 글을 확정해 두어야 말한 글이 그 뒤에 이어진다. 치던 자판은 그대로 두고 위의 줄에서 듣는다.
        self.orders.extend(self.keys.finish().iter().copied().map(Order::Type));
        if self.can_listen() {
            self.orders.extend([Order::Feel(Haptic::Start), Order::Listen]);
            self.asked = Some(now + ANSWER);
        }
    }

    /// 고치기 버튼을 눌렀다. 음성 판을 열고 지시를 듣기 시작한다.
    fn fix(&mut self) {
        if !self.fix_shown() {
            return;
        }
        self.orders.extend([Order::Feel(Haptic::Start), Order::Fix]);
    }

    /// 지금 눌리는 것과 그 자리. 자판의 글자 키는 뺀다. 음성 판을 열자마자 마이크를 누를 수 있어야 한다.
    fn places(&self, now: u64) -> Vec<(Target, Rect)> {
        let nodes = self
            .nodes(now)
            .into_iter()
            .filter(|node| !node.types || self.voice())
            .map(|node| (node.target.single(), node.rect));
        // 멈추기는 막대와 버리기의 자리에서 모두 눌린다. 화면 낭독기는 하나만 읽는다.
        let stop = self.thinks().then(|| (Target::Cease, self.end_zones()[0]));
        nodes.chain(stop).map(|(target, rect)| (target, rect.shifted(0.0, -self.height()))).collect()
    }

    /// 마지막으로 본 뒤에 없어졌거나 옮겨 간 것을 적는다. 무엇이 바꿨는지는 가리지 않는다.
    fn notice(&mut self, now: u64) {
        let by_itself = self.heard;
        let before = self.know(now);
        self.left.retain(|left| now < left.at + SETTLE_LONG);
        for (target, rect) in before {
            let (x, y) = rect.center();
            if !self.known.iter().any(|(other, place)| *other == target && place.contains(x, y)) {
                self.left.push(Left { target, rect, at: now, by_itself: by_itself && target == Target::Done });
            }
        }
    }

    /// 지금 있는 것을 사용자가 아는 것으로 적고, 앞서 알던 것을 돌려준다.
    fn know(&mut self, now: u64) -> Vec<(Target, Rect)> {
        self.heard = self.listening() && !self.ordered;
        let places = self.places(now);
        std::mem::replace(&mut self.known, places)
    }

    /// 사용자가 `target`을 눌러 그것이 곧 없어진다. 판을 바꾼 것처럼 사용자가 시킨 것이면, 다른 버튼을 누르러 가던 손가락은 없으므로 이것만 적는다.
    fn leave(&mut self, target: Target, now: u64) {
        let places = self.places(now).into_iter().filter(|(other, _)| *other == target);
        self.left.extend(places.map(|(target, rect)| Left { target, rect, at: now, by_itself: false }));
    }

    /// 점에 방금까지 다른 것이 있었는지 여부. 그러면 앞의 것을 누르려던 손가락이므로 `target`을 누른 것으로 보지 않는다.
    fn was_other(&self, target: Target, (x, y): (f32, f32), now: u64) -> bool {
        let sends = matches!(target, Target::Key(index) if self.keys.board().keys().get(index).is_some_and(|key| key.code == Code::Enter));
        let wait = if sends { SETTLE_LONG } else { SETTLE };
        let words = |target| matches!(target, Target::Suggestion(_));
        self.left.iter().any(|left| {
            now < left.at + wait
                && left.target != target.single()
                && !(words(left.target) && words(target))
                && !(left.by_itself && target.single() == Target::Mic)
                && left.rect.contains(x, y - self.height())
        })
    }

    /// 점을 누르면 눌리는 것.
    fn hit(&self, x: f32, y: f32, now: u64) -> Option<Target> {
        self.under(x, y, now).filter(|target| !self.was_other(*target, (x, y), now))
    }

    /// 점에 있는 것. 판의 키는 자판의 로직이 찾으므로 여기에 들지 않는다.
    pub(super) fn under(&self, x: f32, y: f32, now: u64) -> Option<Target> {
        let on = |rect: Rect| rect.contains(x, y);
        let strip = self.strip();
        if self.voice() && !self.picking {
            return self.under_fan(x, y);
        }
        if self.docked() {
            let bar = self.bar_zone();
            let [discard, done] = self.end_zones();
            if matches!(self.face, Face::Listening { .. }) {
                if y >= strip.h {
                    return None;
                }
                if self.mic_twin().is_some_and(on) {
                    return Some(Target::Done);
                }
                let parts = [(discard, Target::Discard), (bar, Target::Expand), (done, Target::Done)];
                return parts.into_iter().find(|&(rect, _)| on(rect)).map(|(_, target)| target);
            }
            if self.thinks() && on(discard) {
                return Some(Target::Cease);
            }
            if self.offers_ends() && (on(self.mic_button()) || self.mic_twin().is_some_and(on)) {
                return self.under_mic();
            }
            if on(bar) {
                return self.under_mic();
            }
        }
        if self.fix_shown() && on(self.fix_button()) {
            return Some(Target::Fix);
        }
        if y < strip.h {
            if self.docked() {
                return None;
            }
            if self.mic_shown() && (on(self.mic_button()) || self.mic_twin().is_some_and(on)) {
                return Some(Target::Mic);
            }
            if self.picking {
                return on(self.speech_button()).then_some(Target::Speech);
            }
            if self.fixing.is_some() && !self.emojis_open() {
                return None;
            }
            if self.emojis_shown() && on(self.emojis_button()) {
                return Some(Target::Emojis);
            }
            if self.emojis_open() {
                return (0..=emoji::GROUPS.len()).find(|&i| on(self.group(i))).map(Target::Group);
            }
            if on(self.first()) {
                return self.opens_voice().then_some(Target::Board);
            }
            if self.ask_area().is_some_and(on) {
                return Some(Target::Ask);
            }
            if self.hinted().is_some() && on(self.pill_button()) {
                return Some(Target::Hint);
            }
            if self.paste_shown() && on(self.paste_button()) {
                return Some(Target::Paste);
            }
            if self.undo_shown() && on(self.undo_button()) {
                return Some(Target::Undo);
            }
            if self.voice() {
                return (self.speech_shown() && on(self.speech_button())).then_some(Target::Speech);
            }
            let suggested = if self.suggestions_shown() { self.suggested.len() } else { 0 };
            return (0..suggested).find(|&i| on(self.suggestion(i))).map(Target::Suggestion);
        }
        if self.picking {
            return (0..LANGUAGES.len()).find(|&i| on(self.language(i))).map(Target::Language);
        }
        if self.slides(y) {
            return self.emojis(now).find(|(_, rect)| on(*rect)).map(|(index, _)| Target::Emoji(index));
        }
        None
    }

    /// 듣지 않는 동안 막대나 마이크 버튼을 누르면 하는 일.
    fn under_mic(&self) -> Option<Target> {
        match self.face {
            Face::Listening { .. } => Some(Target::Done),
            Face::Ready if self.thinks() => Some(Target::Cease),
            Face::Ready | Face::Blocked { fix: true, .. } => Some(Target::Mic),
            Face::Transcribing if self.can_listen() => Some(Target::Mic),
            _ => None,
        }
    }

    /// 음성 판에서 점에 있는 것. 지우기와 엔터는 자판의 키이므로 [`Self::ringed_key`]가 찾는다.
    fn under_fan(&self, x: f32, y: f32) -> Option<Target> {
        let fan = self.fan();
        if fan.is_disc(x, y) {
            return self.under_mic();
        }
        if self.ask_area().is_some_and(|area| area.contains(x, y)) {
            return Some(Target::Ask);
        }
        if self.card_shown().is_some() && self.card_area().contains(x, y) {
            return Some(Target::Card);
        }
        if self.hinted().is_some() && self.pill_button().contains(x, y) {
            return Some(Target::Hint);
        }
        if self.paste_shown() && self.paste_button().inset(-self.dp(S1)).contains(x, y) {
            return Some(Target::Paste);
        }
        match fan.at(x, y)? {
            BOARD => Some(Target::Board),
            FIX => (self.opened() && self.fix_shown()).then_some(Target::Fix),
            SPEECH => self.opened().then_some(Target::Speech),
            UNDO => (self.undo_shown() || self.opened() && self.face == Face::Ready).then_some(Target::Undo),
            _ if self.listening() => Some(Target::Discard),
            _ if self.thinks() => Some(Target::Cease),
            _ => None,
        }
    }

    /// 음성 판의 고리에 있는 지우기, 띄어쓰기, 엔터를 누른 것이면 그 키의 가운데.
    fn ringed_key(&self, x: f32, y: f32, now: u64) -> Option<(f32, f32)> {
        let code = match self.fan().at(x, y).filter(|_| self.opened())? {
            ERASE => Code::Delete,
            SPACE => Code::Space,
            LAST => Code::Enter,
            _ => return None,
        };
        let index = self.keys.board().keys().iter().position(|key| key.code == code)?;
        let key = &self.keys.board().keys()[index];
        (!self.was_other(Target::Key(index), (x, y), now)).then(|| key.rect.center())
    }

    /// 고리에 있는 키의 자리.
    fn ringed_spot(&self, code: Code) -> Option<Rect> {
        let index = match code {
            Code::Delete => ERASE,
            Code::Space => SPACE,
            Code::Enter => LAST,
            _ => return None,
        };
        self.voice().then(|| self.fan().spot(index))
    }

    /// 음성 판에서 알릴 글을 적는 자리. 고리를 띄우면 알약에 담아, 한쪽에 붙어 있을 때는 파형의 아래에, 가운데에 있을 때는 고리의 위에 둔다.
    pub(super) fn status_room(&self) -> Rect {
        let stage = self.stage();
        let side = self.dp(S2);
        if !self.lifts() {
            let h = self.dp(STATUS);
            return Rect::new(stage.x + side, stage.h - h, stage.w - 2.0 * side, h);
        }
        let (ring, gap, h) = (self.fan().area(), self.dp(S2), self.dp(BUBBLE));
        let (lean, toward) = (self.leaning.get(), self.status_side());
        if toward == 0.0 {
            // 고리의 위에 자리가 없으면 아래에 둔다.
            let above = ring.y - gap - h;
            let fits = above >= self.dp(SHADE) - self.headroom();
            let y = if fits { above } else { ring.y + ring.h + gap };
            let w = (stage.w - 2.0 * side).min(self.dp(WIDEST));
            return Rect::new(stage.center().0 - w / 2.0, y, w, h);
        }
        // 고리가 다 붙었을 때의 폭을 쓴다. 고리가 움직이는 동안에도 글의 줄이 다시 나뉘지 않고 고리를 따라간다.
        self.leaning.set(toward);
        let settled = self.fan().area();
        self.leaning.set(lean);
        let y = ring.center().1 + self.dp(S8 + S1);
        // 고리가 아직 멀리 있어도 화면의 밖으로 나가지 않는다.
        if toward < 0.0 {
            let end = stage.x + stage.w - gap;
            let w = end - (settled.x + settled.w + gap);
            return Rect::new((ring.x + ring.w + gap).min(end - w), y, w, h);
        }
        let w = settled.x - gap - (stage.x + gap);
        Rect::new((ring.x - gap - w).max(stage.x + gap), y, w, h)
    }

    /// 알릴 글을 둘 때 고리가 있다고 보는 쪽. 고리가 옮겨 가는 도중이면 도착할 쪽이다. 도중에 자리를 바꾸면 카드가 알림으로 바뀔 때처럼 여럿이 함께
    /// 바뀔 때 글이 한 번 더 깜박인다. 끄는 동안에는 지금 있는 쪽이다.
    pub(super) fn status_side(&self) -> f32 {
        match self.leaning.get() {
            _ if self.carry.is_none() => self.leans_to(),
            lean if lean.abs() < 0.5 => 0.0,
            lean => lean.signum(),
        }
    }

    /// 알릴 글을 적는 자리의 이름. 이름이 바뀌면 글이 먼 곳으로 옮겨 가므로 이어서 움직이지 않고 옅어졌다가 새 자리에 나타난다.
    pub(super) fn status_place(&self) -> &'static str {
        match self.status_side() {
            _ if !self.lifts() => "아래",
            side if side < 0.0 => "오른쪽",
            side if side > 0.0 => "왼쪽",
            _ => "위",
        }
    }

    /// 이 높이에 밀 수 있는 목록이 있는지 여부.
    fn slides(&self, y: f32) -> bool {
        let area = self.emoji_area();
        self.emojis_open() && (area.y..area.y + area.h).contains(&y)
    }

    /// 판의 너비와 높이를 각각 1로 본 자리.
    fn on_board(&self, x: f32, y: f32) -> (f32, f32) {
        let board = self.board();
        ((x - board.x) / board.w, (y - board.y) / board.h)
    }

    pub fn down(&mut self, id: i32, x: f32, y: f32, now: u64) {
        if self.carry.is_some() || self.seen.get().target() <= 0.0 {
            // 고리를 끄는 동안 닿은 다른 손가락과, 사라지는 고리에 닿은 손가락은 받지 않는다.
            return;
        }
        // 한 번 더 두드린 손가락이 방금 그 자리로 온 버튼을 누르지 않게 한다.
        if self.moved_at.is_some_and(|at| now < at + SETTLE) && self.strip().contains(x, y) {
            return;
        }
        let rests = self.fingers.is_empty() && self.pressed_at.is_none_or(|at| now >= at + PAUSE);
        let vacant = self.vacant(x, y, now).filter(|_| rests);
        if vacant.is_none() {
            self.pressed_at = Some(now);
        }
        if self.tap_vacant(vacant, now) {
            return;
        }
        let target = self.hit(x, y, now);
        let slides = self.slides(y);
        // 되돌리기와 붙여넣기 버튼이 있는 곳을 거듭 누르고 있는지 본다.
        let near = match self.voice() {
            true => self.fan().at(x, y) == Some(UNDO),
            false => y < self.strip().h,
        };
        if near {
            self.held.iter_mut().for_each(|(_, until)| *until = now + SETTLE_LONG);
        }
        // 지우기는 누르고 있으면 되풀이해 지우므로 거기에서는 끌지 않는다.
        let fan = self.fan();
        let ring = fan.at(x, y).is_some_and(|index| index != ERASE || !self.opened());
        let grabs = self.lifts() && (fan.is_disc(x, y) || ring);
        self.fingers.retain(|finger| finger.id != id);
        self.fingers.push(Finger { id, target, since: now, y, slides: false, ringed: None, grabs, x, starts: false });
        if slides {
            self.scroll.hold(y, now);
        }
        if let Some(target) = target {
            self.touch(target, true, now);
            let known = self.orders.len();
            if target == Target::Mic {
                self.from_left = self.mic_twin().is_some_and(|twin| twin.contains(x, y));
            }
            if target == Target::Mic && self.mic_shown() {
                self.speak_from_strip(now);
            } else if target == Target::Mic && self.can_listen() {
                self.orders.extend([Order::Feel(Haptic::Start), Order::Listen]);
            } else if target == Target::Fix {
                self.fix();
            } else if !slides {
                self.orders.push(Order::Tap(Tap::of(target)));
            }
            let starts = self.orders[known..].iter().any(|order| matches!(order, Order::Listen | Order::Fix));
            self.fingers.last_mut().expect("just pushed").starts = starts;
            return;
        }
        let ringed = self.ringed_key(x, y, now);
        let above = if self.voice() { self.stage().h } else { self.strip().h };
        if slides || self.picking || y < above && ringed.is_none() {
            return;
        }
        // 고리의 키는 손가락이 움직여도 그 키를 누르고 있는 것으로 본다.
        self.fingers.last_mut().expect("just pushed").ringed = ringed;
        let (x, y) = ringed.unwrap_or_else(|| self.on_board(x, y));
        // 넓은 화면에서는 판의 양옆이 비어 있다. 기기를 쥔 손가락이 닿아도 키를 누른 것이 아니다.
        if !(-REACH..=1.0 + REACH).contains(&x) {
            return;
        }
        self.fingers.last_mut().expect("just pushed").target = Some(Target::Key(0));
        // 진동이 글자를 넣는 것을 기다리지 않게 먼저 적는다.
        let code = self.keys.board().at(x, y).map(|key| key.code);
        if code == Some(Code::Voice) {
            self.from_left = self.keys.board().split && x < 0.5;
        }
        self.orders.push(Order::Tap(code.map_or(Tap::Letter, Tap::key)));
        self.with_keys(now, |keys| keys.down(id, x, y, now));
    }

    pub fn drag(&mut self, id: i32, x: f32, y: f32, now: u64) {
        let Some(index) = self.fingers.iter().position(|finger| finger.id == id) else { return };
        self.may_carry(index, x, y, now);
        if self.carry.as_ref().is_some_and(|carry| carry.id == id) {
            return self.carry_to(x, y, now);
        }
        let finger = self.fingers[index];
        if let Some(Target::Key(_)) = finger.target {
            let (x, y) = finger.ringed.unwrap_or_else(|| self.on_board(x, y));
            let chosen = self.keys.popup().map(|popup| popup.chosen);
            let known = self.orders.len();
            self.with_keys(now, |keys| keys.drag(id, x, y, now));
            let next = self.keys.popup().map(|popup| popup.chosen);
            let new = &self.orders[known..];
            let felt = new.iter().any(|order| matches!(order, Order::Feel(_)));
            let steered = !felt && new.iter().any(|order| matches!(order, Order::Type(Action::Cursor(_))));
            if steered || chosen.is_some() && next.is_some() && chosen != next {
                self.orders.push(Order::Feel(Haptic::Tick));
            }
            return;
        }
        if self.slides(finger.y) {
            if !finger.slides && (y - finger.y).abs() > self.dp(SLOP) {
                self.fingers[index].slides = true;
                // 손가락이 처음 움직인 만큼 목록이 튀지 않게 여기에서 다시 잡는다.
                self.scroll.hold(y, now);
                if let Some(target) = self.fingers[index].target.take() {
                    self.touch(target, false, now);
                }
            }
            if self.fingers[index].slides {
                self.scroll.drag(y, self.dp(STRETCH), now);
                self.dirty = true;
            }
            return;
        }
        // 버튼의 밖으로 나가면 누르지 않은 것으로 한다. 마이크와 고치기 버튼은 누르는 순간에 이미 듣기 시작했다.
        if let Some(target) = finger.target
            && !matches!(target, Target::Mic | Target::Fix)
            && self.hit(x, y, now) != Some(target)
        {
            self.fingers[index].target = None;
            self.touch(target, false, now);
        }
    }

    pub fn up(&mut self, id: i32, x: f32, y: f32, now: u64) {
        // 아주 빠르게 밀면 움직였다는 알림 없이 다른 자리에서 손을 뗀 것으로 온다.
        self.drag(id, x, y, now);
        let Some(index) = self.fingers.iter().position(|finger| finger.id == id) else { return };
        let finger = self.fingers.remove(index);
        if self.carry.as_ref().is_some_and(|carry| carry.id == id) {
            return self.let_go(now);
        }
        if let Some(Target::Key(_)) = finger.target {
            let (x, y) = finger.ringed.unwrap_or_else(|| self.on_board(x, y));
            return self.with_keys(now, |keys| keys.up(id, x, y, now));
        }
        if self.slides(finger.y) {
            self.scroll.release(now);
            self.dirty = true;
            self.renamed |= finger.slides;
        }
        let Some(target) = finger.target else { return };
        self.touch(target, false, now);
        let listens = target == Target::Fix || target == Target::Mic && !matches!(self.face, Face::Blocked { .. });
        if !listens {
            self.fire(target, now);
        } else if now.saturating_sub(finger.since) >= HOLD {
            self.orders.push(Order::Stop);
        }
    }

    /// 시스템이 누르던 것을 모두 취소했다.
    pub fn cancel(&mut self, now: u64) {
        for finger in std::mem::take(&mut self.fingers) {
            self.give_up(finger, now);
        }
        self.scroll.release(now);
        self.with_keys(now, |keys| keys.cancel(now));
    }

    /// 키보드가 닫힌 지 오래됐다. 자판이 기억하는 입력란의 글, 제안하던 낱말, 알약에 보이던 글을 버린다.
    pub fn forget_text(&mut self) {
        self.keys.forget_text();
        self.suggested.clear();
        self.set_preview(None);
        self.set_hint(None);
        self.clip.forget();
    }

    /// 시스템이 이 손가락만 취소했다. 손바닥이 닿은 것으로 본 것이다.
    pub fn cancel_finger(&mut self, id: i32, now: u64) {
        let Some(index) = self.fingers.iter().position(|finger| finger.id == id) else { return };
        let finger = self.fingers.remove(index);
        self.give_up(finger, now);
        if self.slides(finger.y) {
            self.scroll.release(now);
        }
        self.with_keys(now, |keys| keys.cancel_finger(id, now));
    }

    fn give_up(&mut self, finger: Finger, now: u64) {
        if self.carry.as_ref().is_some_and(|carry| carry.id == finger.id) {
            self.put_back(now);
        }
        let Some(target) = finger.target else { return };
        self.touch(target, false, now);
        // 누르는 동안만 듣던 것이므로 손을 뗀 것과 같이 멈춘다.
        let listens = matches!(target, Target::Mic | Target::Fix) && self.listening();
        if listens && now.saturating_sub(finger.since) >= HOLD {
            self.orders.push(Order::Stop);
        }
    }

    /// 누른 것이 할 일을 한다.
    fn fire(&mut self, target: Target, now: u64) {
        self.leave(target.single(), now);
        self.act(target.single(), now);
        // 누른 사람은 바로 바뀐 것을 알고 다음 것을 누른다. 거듭 누른 것만 받지 않는다.
        self.know(now);
    }

    fn act(&mut self, target: Target, now: u64) {
        if matches!(target, Target::Suggestion(_) | Target::Cease | Target::Paste) {
            self.keep_clear(now);
        }
        if target == Target::Hint {
            // 같은 자리에 다음 제안이나 붙여넣기가 나온다. 거듭 누른 손가락이 그것을 누르지 않게 잠시 비워 둔다.
            self.hold(&[Target::Paste], now);
        }
        match target {
            // 위에서 바꿨다.
            Target::MicLeft | Target::DoneLeft => {}
            Target::Mic if self.mic_shown() => self.speak_from_strip(now),
            Target::Mic => match self.face {
                _ if self.can_listen() => self.orders.extend([Order::Feel(Haptic::Start), Order::Listen]),
                Face::Blocked { fix: true, .. } => self.orders.push(Order::OpenApp(true)),
                _ => {}
            },
            Target::Discard => self.orders.extend([Order::Feel(Haptic::Discard), Order::Discard]),
            Target::Done => self.orders.extend([Order::Feel(Haptic::Done), Order::Stop]),
            Target::Expand => {
                let before = self.keys.board().clone();
                self.visits = true;
                self.keys.show(Layer::Voice);
                self.follow(before, now);
            }
            Target::Board if self.voice() => {
                if self.listening() {
                    self.stop_to_type();
                }
                self.go_back(now);
            }
            Target::Board => {
                let before = self.keys.board().clone();
                self.lift_mic(now);
                // 조합하던 글자가 음성 판에서 바뀌지 않게 확정한다.
                self.orders.extend(self.keys.finish().iter().copied().map(Order::Type));
                self.keys.show(Layer::Voice);
                self.follow(before, now);
            }
            Target::Emojis => self.toggle_emojis(now),
            Target::Speech => self.pick_language(!self.picking, now),
            Target::Undo if !self.undo_shown() => {
                // 되돌린 직후에 거듭 누른 것은 받지 않는다.
                let again = self.left.iter().any(|left| left.target == Target::Undo && now < left.at + SETTLE_LONG);
                if !self.undo_placed() && !self.holds(Target::Undo) && !again {
                    self.refuse(Target::Undo, now);
                }
            }
            Target::Undo => {
                let order = match self.fixed {
                    Some(_) => Order::Unfix,
                    None if self.untidies() => Order::Untidy,
                    None => Order::Undo,
                };
                self.orders.extend([Order::Feel(Haptic::Discard), order]);
                if !self.voice() {
                    self.hold(&[Target::Suggestion(0), Target::Paste], now);
                }
            }
            Target::Hint => self.orders.extend([Order::Feel(Haptic::Start), Order::Take]),
            Target::Paste => self.with_keys(now, |keys| keys.paste()),
            Target::Ask => {
                let why = self.notice.as_ref().map(|(text, _)| text.as_str());
                let speaks = match self.face {
                    Face::Blocked { reason, .. } => why == Some(say::keyboard::tap_to_open(reason).as_str()),
                    _ => false,
                };
                self.clear_notice();
                self.orders.push(Order::OpenApp(speaks));
            }
            Target::Fix => self.fix(),
            // 다 읽었으면 눌러서 닫는다.
            Target::Card => self.show_card(None, now),
            Target::Cease => self.orders.extend([Order::Feel(Haptic::Discard), Order::Cease]),
            Target::Language(index) => {
                self.orders.push(Order::Language(index));
                self.pick_language(false, now);
            }
            Target::Suggestion(index) => self.with_keys(now, |keys| keys.pick(index)),
            Target::Group(index) => {
                let row = self.sections().nth(index).map_or(0, |(_, row, _)| row);
                let to = row as f32 * self.emoji_cell();
                if self.still {
                    self.scroll.jump(to)
                } else {
                    self.scroll.go(to, now)
                }
                self.dirty = true;
            }
            Target::Emoji(index) => {
                let emoji = self.emoji(index).to_owned();
                self.orders.push(Order::Tap(Tap::Letter));
                self.with_keys(now, |keys| keys.emoji(&emoji));
            }
            Target::Key(index) => {
                let Some(key) = self.keys.board().keys().get(index) else { return };
                let (x, y) = key.rect.center();
                self.orders.push(Order::Tap(Tap::key(key.code)));
                self.with_keys(now, |keys| keys.down(NOBODY, x, y, now));
                self.with_keys(now, |keys| keys.up(NOBODY, x, y, now));
            }
        }
    }

    fn toggle_emojis(&mut self, now: u64) {
        let before = self.keys.board().clone();
        let behind = self.behind.take();
        if self.emojis_open() {
            self.keys.show(behind.unwrap_or(Layer::Letters(self.keys.language())));
        } else {
            self.behind = Some(before.layer);
            self.keys.show(Layer::Emoji);
        }
        self.follow(before, now);
    }

    // 화면 낭독기 --------------------------------------------------------------

    /// 화면 낭독기로 눌렀다.
    pub fn press(&mut self, target: Target, now: u64) {
        if matches!(target, Target::Mic | Target::MicLeft) {
            self.from_left = target == Target::MicLeft;
        }
        self.fire(target, now);
    }

    /// 화면 낭독기로 한글과 영문을 바꾼다.
    pub fn switch_language(&mut self, now: u64) {
        self.with_keys(now, |keys| keys.switch_language(now));
    }

    /// 화면 낭독기가 `id`를 눌렀다. 이미 없어졌거나 받지 않았으면 `false`.
    pub fn press_id(&mut self, id: i32, now: u64) -> bool {
        let Some(node) = self.nodes(now).into_iter().find(|node| node.id == id) else { return false };
        // 듣기가 저절로 끝나면 완료가 있던 자리에 같은 번호로 시작이 온다.
        let late = self.left.iter().any(|left| left.target == Target::Done && now < left.at + SETTLE_LONG);
        if late && node.target.single() == Target::Mic {
            // 눌렀다고 알리면 듣고 있는 줄 안다.
            return false;
        }
        self.press(node.target, now);
        true
    }

    /// 화면 낭독기에 알릴 항목. 자리는 View의 왼쪽 위에서 잰다.
    pub fn entries(&self, now: u64) -> Vec<Entry> {
        let entry = |node: Node| Entry {
            types: node.types,
            more: node.switches.then_some((SWITCH, say::keyboard::switch_language())),
            ..Entry::button(node.id, node.rect.shifted(0.0, self.headroom()), node.label)
        };
        self.nodes(now).into_iter().map(entry).collect()
    }

    /// 지금 읽고 누를 수 있는 것. 읽는 순서대로다.
    pub fn nodes(&self, now: u64) -> Vec<Node> {
        // 움직이는 중이어도 다 움직인 자리를 알린다.
        self.arrive(now);
        let nodes = self.all_nodes(now);
        self.sway(now);
        nodes
    }

    fn all_nodes(&self, now: u64) -> Vec<Node> {
        let mut nodes = Nodes(Vec::new());
        if self.docked() {
            self.add_bar(&mut nodes);
        } else if self.emojis_open() {
            nodes.add(Target::Group(0), self.group(0), say::keyboard::recent_emoji());
            if self.emojis_shown() {
                nodes.add(Target::Emojis, self.emojis_button(), say::keyboard::close_emoji());
            }
            for (i, group) in emoji::GROUPS.iter().enumerate() {
                nodes.add(Target::Group(i + 1), self.group(i + 1), (group.name)());
            }
        } else if self.picking {
            // 목록이 판을 덮는다. 그 밑의 버튼은 누를 수 없다.
            nodes.add(Target::Speech, self.speech_button(), &say::keyboard::spoken_language(self.speech));
            for (i, language) in LANGUAGES.iter().enumerate() {
                nodes.add(Target::Language(i), self.language(i), language.label());
            }
            return nodes.0;
        } else if self.fixing.is_some() && self.voice() {
            nodes.add(Target::Board, self.first(), say::keyboard::open_keys());
        } else if self.fixing.is_none() {
            if self.opens_voice() {
                nodes.add(
                    Target::Board,
                    self.first(),
                    if self.voice() { say::keyboard::open_keys() } else { say::terms::voice_keyboard() },
                );
            }
            if self.emojis_shown() {
                nodes.add(Target::Emojis, self.emojis_button(), say::keyboard::emoji());
            }
            if let (Some(area), Some(text)) = (self.ask_area(), self.notice_shown()) {
                nodes.add(Target::Ask, area, text);
            }
            if let Some(Preview::Swap { from, to }) = self.hinted() {
                nodes.add(Target::Hint, self.pill_button(), &say::keyboard::swap_word(from, to));
            }
            if self.paste_shown() {
                nodes.add(Target::Paste, self.paste_button(), &self.clip_name());
            }
            if self.undo_shown() {
                let name = match self.fixed {
                    Some(_) => say::keyboard::undo_edit(),
                    None if self.untidies() => say::keyboard::undo_tidying(),
                    None => say::keyboard::delete_dictated(),
                };
                nodes.add(Target::Undo, self.undo_button(), name);
            }
            if self.speech_shown() {
                nodes.add(Target::Speech, self.speech_button(), &say::keyboard::spoken_language(self.speech));
            }
            for (i, word) in self.suggested.iter().enumerate().filter(|_| !self.voice() && self.suggestions_shown()) {
                nodes.add(Target::Suggestion(i), self.suggestion(i), word);
            }
        }
        if self.fix_shown() {
            nodes.add(Target::Fix, self.fix_button(), say::terms::fix_by_voice());
        }
        if self.mic_shown() {
            let name = match self.face {
                _ if self.kind == Kind::Password => say::keyboard::no_passwords(),
                Face::Blocked { reason, .. } => reason,
                _ => say::keyboard::start_dictation(),
            };
            if let Some(twin) = self.mic_twin() {
                nodes.add(Target::MicLeft, twin, name);
            }
            nodes.add(Target::Mic, self.mic_button(), name);
        }
        if !self.voice() {
            // 여기까지는 위의 줄에 있는 것뿐이다. 왼쪽부터 읽는다.
            nodes.0.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        }
        if let Some(card) = self.card_shown() {
            nodes.add(Target::Card, self.card_area(), &card.label());
        }
        if self.voice() {
            self.add_bar(&mut nodes);
        }
        if self.emojis_open() {
            // 밀면 위아래의 버튼 밑으로 들어간다. 그 자리에서는 버튼을 읽어야 한다.
            let Rect { y: top, h: height, .. } = self.emoji_area();
            for (i, rect) in self.emojis(now) {
                let (from, to) = (rect.y.max(top), (rect.y + rect.h).min(top + height));
                if from < to {
                    nodes.add_key(Target::Emoji(i), Rect { y: from, h: to - from, ..rect }, self.emoji(i));
                }
            }
        }
        let keys = self.keys.board().keys();
        let above = nodes.0.len();
        for (i, key) in keys.iter().enumerate() {
            // 음성 판의 키는 고리에 있다.
            let ringed = self.ringed_spot(key.code);
            if ringed.is_some() && !self.opened() {
                continue;
            }
            let rect = ringed.unwrap_or_else(|| self.place(key.rect));
            nodes.add_key(Target::Key(i), rect, &self.name(key));
            let node = nodes.0.last_mut().expect("just added");
            node.id = key_id(key.code, keys[..i].iter().filter(|other| other.code == key.code).count());
            node.switches = key.code == Code::Space && self.keys.swipes();
        }
        if self.keys.board().split {
            // 나눈 판은 한쪽씩 적혀 있거나 양쪽에 있는 키가 뒤에 적혀 있다. 윗줄부터, 줄마다 왼쪽부터 읽는다.
            let from = |node: &Node| (node.rect.y, node.rect.x);
            nodes.0[above..].sort_by(|a, b| from(a).partial_cmp(&from(b)).expect("places are numbers"));
        }
        nodes.0
    }

    fn add_bar(&self, nodes: &mut Nodes) {
        let bar = self.bar_zone();
        match self.face {
            Face::Ready if self.thinks() => nodes.add(Target::Cease, bar, say::keyboard::stop_thinking()),
            Face::Ready => nodes.add(Target::Mic, bar, say::keyboard::start_dictation()),
            Face::Listening { unheard, .. } => {
                let [discard, done] = self.end_zones();
                nodes.add(Target::Discard, discard, say::terms::cancel());
                if self.docked() {
                    nodes.add(Target::Expand, bar, say::keyboard::expand());
                }
                let name =
                    if self.fixing.is_some() { say::keyboard::order_done() } else { say::keyboard::dictation_done() };
                let why = unheard.filter(|why| !why.text().is_empty());
                let name = why.map_or_else(|| name.to_owned(), |why| say::keyboard::done_though(why.text(), name));
                if let Some(twin) = self.mic_twin() {
                    nodes.add(Target::DoneLeft, twin, &name);
                }
                nodes.add(Target::Done, done, &name);
            }
            Face::Transcribing if self.can_listen() => {
                // 오른쪽 끝의 버튼은 가운데의 막대와 하는 일이 같다.
                if let Some(twin) = self.mic_twin() {
                    nodes.add(Target::MicLeft, twin, say::keyboard::start_dictation());
                }
                nodes.add(Target::Mic, bar, say::keyboard::start_dictation());
            }
            Face::Transcribing => nodes.add(Target::Mic, bar, say::keyboard::transcribing()),
            Face::Blocked { reason, fix: false } => nodes.add(Target::Mic, bar, reason),
            Face::Blocked { reason, fix: true } => nodes.add(Target::Mic, bar, &say::keyboard::open_app(reason)),
        }
    }

    /// 화면 낭독기가 읽는 키의 이름.
    fn name(&self, key: &Key) -> String {
        let name = match key.code {
            Code::Char('.') => say::keyboard::period(),
            Code::Char(',') => say::keyboard::comma(),
            Code::Char('?') => say::keyboard::question_mark(),
            Code::Char('!') => say::keyboard::exclamation_mark(),
            Code::Char('~') => say::keyboard::tilde(),
            Code::Char(c) => return self.keys.face(key).unwrap_or(c).to_string(),
            Code::Shift => match self.keys.shift() {
                keys::Shift::Off => say::keyboard::shift_off(),
                keys::Shift::Auto | keys::Shift::Once => say::keyboard::shift_on(),
                keys::Shift::Locked => say::keyboard::shift_locked(),
            },
            Code::Stroke(c) => return keys::group(c).iter().collect::<String>(),
            Code::Skip => say::keyboard::to_next_letter(),
            Code::Domain => say::keyboard::dot_com(),
            Code::Delete => say::terms::delete(),
            Code::DeleteNext => say::keyboard::delete_next(),
            Code::Layer(Layer::Control) => say::keyboard::control(),
            Code::Shortcut(shortcut) => match shortcut {
                Shortcut::SelectAll => say::keyboard::select_all(),
                Shortcut::Copy => say::keyboard::copy(),
                Shortcut::Cut => say::keyboard::cut(),
                Shortcut::Paste => say::keyboard::paste(),
                Shortcut::Undo => say::terms::undo(),
                Shortcut::Redo => say::keyboard::redo(),
            },
            Code::Letters if self.keys.board().layer == Layer::Control => say::keyboard::control(),
            Code::Left => say::keyboard::cursor_left(),
            Code::Right => say::keyboard::cursor_right(),
            Code::Space => say::keyboard::space(),
            Code::Enter => self.enter.name(),
            Code::Layer(Layer::Pad) => say::keyboard::number_pad(),
            Code::Layer(Layer::More) => say::keyboard::more_symbols(),
            Code::Layer(Layer::Voice) => say::terms::voice_panel(),
            Code::Layer(_) => say::keyboard::symbols(),
            Code::Letters => say::keyboard::letters(),
            Code::Language => say::keyboard::switch_language(),
            Code::Voice => say::keyboard::start_dictation(),
        };
        name.to_owned()
    }
}

struct Nodes(Vec<Node>);

impl Nodes {
    fn add(&mut self, target: Target, rect: Rect, label: &str) {
        self.0.push(Node { id: target.id(), target, rect, label: label.to_owned(), types: false, switches: false });
    }

    fn add_key(&mut self, target: Target, rect: Rect, label: &str) {
        self.0.push(Node { id: target.id(), target, rect, label: label.to_owned(), types: true, switches: false });
    }
}

/// `board`에 놓인 판의 키가 차지하는 자리.
fn place(board: Rect, rect: keys::Rect) -> Rect {
    Rect::new(board.x + rect.x * board.w, board.y + rect.y * board.h, rect.w * board.w, rect.h * board.h)
}
