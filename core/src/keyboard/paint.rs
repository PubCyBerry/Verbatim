//! 음성 키보드를 그리는 데 쓰는 색과 아이콘, 그리고 그리는 곳.
//!
//! 화면의 구성([`super::scene`])은 [`Canvas`]에만 그린다. 기기에서는 Android의 Canvas가, PC에서는 SVG를 쓰는 시험용 구현이 받는다.

pub use crate::tokens::Theme;

/// 32비트 ARGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    /// 불투명도에 `alpha`(0~1)를 곱한 색.
    pub fn fade(self, alpha: f32) -> Self {
        let own = (self.0 >> 24) as f32;
        let own = (own * alpha.clamp(0.0, 1.0)).round() as u32;
        Self((own << 24) | (self.0 & 0x00ff_ffff))
    }

    /// `other` 쪽으로 `part`(0~1)만큼 섞은 색.
    pub fn mix(self, other: Self, part: f32) -> Self {
        let part = part.clamp(0.0, 1.0);
        let channel = |shift: u32| {
            let (a, b) = (((self.0 >> shift) & 0xff) as f32, ((other.0 >> shift) & 0xff) as f32);
            ((a + (b - a) * part).round() as u32) << shift
        };
        Self(channel(24) | channel(16) | channel(8) | channel(0))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    pub fn center(self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// 가운데를 그대로 두고 크기에 `scale`을 곱한다.
    pub fn scaled(self, scale: f32) -> Self {
        let (w, h) = (self.w * scale, self.h * scale);
        Self { x: self.x + (self.w - w) / 2.0, y: self.y + (self.h - h) / 2.0, w, h }
    }

    /// 둘을 모두 품는 자리.
    pub fn union(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (right, bottom) = ((self.x + self.w).max(other.x + other.w), (self.y + self.h).max(other.y + other.h));
        Self { x, y, w: right - x, h: bottom - y }
    }

    /// 양옆을 `x`만큼, 위아래를 `y`만큼 줄인다.
    pub fn inset_by(self, x: f32, y: f32) -> Self {
        Self::new(self.x + x, self.y + y, self.w - 2.0 * x, self.h - 2.0 * y)
    }

    /// 네 변을 `by`만큼 안으로 옮긴다.
    pub fn inset(self, by: f32) -> Self {
        Self { x: self.x + by, y: self.y + by, w: self.w - 2.0 * by, h: self.h - 2.0 * by }
    }

    /// 둘을 모두 담는 가장 작은 것.
    pub fn around(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (end, foot) = ((self.x + self.w).max(other.x + other.w), (self.y + self.h).max(other.y + other.h));
        Self { x, y, w: end - x, h: foot - y }
    }

    pub fn shifted(self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, ..self }
    }
}

/// 글을 `x`의 어느 쪽에 맞출지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// 글자의 모양. `size`는 px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub size: f32,
    pub medium: bool,
}

/// 그리는 곳. 좌표와 크기의 단위는 px이다.
pub trait Canvas {
    fn round_rect(&mut self, rect: Rect, radius: f32, color: Color);

    /// 24 x 24로 그린 아이콘을 `center`에 `size` 크기로 그린다. `line`은 선의 굵기다.
    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, line: f32, color: Color);

    /// `steps`의 안을 칠하고 바깥으로 `round`만큼 둥글게 넓힌다.
    fn shape(&mut self, steps: &[Step], round: f32, color: Color);

    /// 찍은 화면의 작은 그림을 `rect`에 `alpha`(0~1)의 진하기로 채워 그린다. 넘치는 쪽은 가운데만 보인다. 그림이 없으면 아무것도 그리지 않는다.
    fn picture(&mut self, rect: Rect, radius: f32, alpha: f32);

    /// `y`는 글자의 세로 가운데다.
    fn text(&mut self, text: &str, at: (f32, f32), align: Align, kind: Type, color: Color);

    /// 글이 차지하는 폭.
    fn width(&mut self, text: &str, kind: Type) -> f32;

    /// 글에서 실제로 칠해지는 자리. `x`는 글의 왼쪽 끝에서, `y`는 [`Self::text`]의 `y`에서 잰다.
    fn ink(&mut self, text: &str, kind: Type) -> Rect;

    /// `rect` 안에만 그린다.
    fn clipped(&mut self, rect: Rect, draw: &mut dyn FnMut(&mut dyn Canvas));
}

/// 아이콘을 그리는 선 하나.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(f32, f32),
    Line(f32, f32),
    /// 조절점 두 개와 끝점.
    Curve([f32; 6]),
    Close,
}

/// 24 x 24에 그린 선. 굵기는 [`Icon::STROKE`]다. 앱의 화면과 음성 키보드가 함께 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Mic,
    Check,
    Close,
    Delete,
    Down,
    Enter,
    Go,
    Space,
    Keyboard,
    Shift,
    ShiftLock,
    Search,
    Next,
    Undo,
    Smile,
    /// 이 앱을 연다. 앱의 설정 탭과 같은 모양이다.
    App,
    /// 최근에 쓴 것.
    Recent,
    /// 글을 고친다.
    Fix,
    /// 앞 화면으로.
    Left,
    Right,
    Trash,
    Copy,
    Paste,
    Home,
    /// 사전.
    Book,
    Plus,
    Download,
    /// 4분의 1이 비어 있는 고리. 돌려서 기다리는 중임을 나타낸다.
    Ring,
    /// 소리를 듣는다.
    Play,
    /// 듣기를 멈춘다.
    Pause,
    /// 한 바퀴 도는 화살표 둘. 처음부터 다시 한다.
    Again,
    /// 점 셋. 할 일을 더 보여 준다.
    More,
    /// 줄과 반짝임. 글을 다시 정리한다.
    Tidy,
    /// 앞뒤로 겹친 두 사람. 화자를 나눈다.
    People,
    /// 상자에서 위로 나가는 화살표. 다른 앱으로 보낸다.
    Share,
    /// 다른 그림 위에 긋는 사선. 쓸 수 없음을 나타낸다.
    Slash,
    /// 키보드 안의 파형. 음성 판을 연다.
    Voice,
}

impl Icon {
    pub const ALL: [Self; 37] = [
        Self::Mic,
        Self::Check,
        Self::Close,
        Self::Delete,
        Self::Down,
        Self::Enter,
        Self::Go,
        Self::Space,
        Self::Keyboard,
        Self::Shift,
        Self::ShiftLock,
        Self::Search,
        Self::Next,
        Self::Undo,
        Self::Smile,
        Self::App,
        Self::Recent,
        Self::Fix,
        Self::Left,
        Self::Right,
        Self::Trash,
        Self::Copy,
        Self::Paste,
        Self::Home,
        Self::Book,
        Self::Plus,
        Self::Download,
        Self::Ring,
        Self::Play,
        Self::Pause,
        Self::Again,
        Self::More,
        Self::Tidy,
        Self::People,
        Self::Share,
        Self::Slash,
        Self::Voice,
    ];
    pub const BOX: f32 = 24.0;
    pub const STROKE: f32 = 1.8;

    /// 24 x 24에서 선의 굵기까지 넣어 실제로 칠해지는 자리. 그림마다 둘레의 빈 곳이 달라, 글이나 면의 끝에 맞출 때는 24 x 24가
    /// 아니라 이것을 맞춘다.
    pub fn ink(self) -> Rect {
        let half = Self::STROKE / 2.0;
        let mut ink: Option<Rect> = None;
        // 곡선은 끝점만 본다. 우리 그림의 곡선은 사분원이라 끝점이 가장 바깥에 있다.
        for step in self.steps() {
            let (x, y) = match *step {
                Step::Move(x, y) | Step::Line(x, y) | Step::Curve([.., x, y]) => (x, y),
                Step::Close => continue,
            };
            let dot = Rect::new(x - half, y - half, Self::STROKE, Self::STROKE);
            ink = Some(ink.map_or(dot, |ink| ink.around(dot)));
        }
        ink.unwrap_or_default()
    }

    pub fn steps(self) -> &'static [Step] {
        use Step::{Close, Curve, Line, Move};
        match self {
            Self::Mic => &[
                Move(12.0, 14.6),
                Curve([13.71, 14.6, 15.1, 13.21, 15.1, 11.5]),
                Line(15.1, 6.6),
                Curve([15.1, 4.89, 13.71, 3.5, 12.0, 3.5]),
                Curve([10.29, 3.5, 8.9, 4.89, 8.9, 6.6]),
                Line(8.9, 11.5),
                Curve([8.9, 13.21, 10.29, 14.6, 12.0, 14.6]),
                Close,
                Move(5.8, 11.6),
                Curve([5.8, 15.02, 8.58, 17.8, 12.0, 17.8]),
                Curve([15.42, 17.8, 18.2, 15.02, 18.2, 11.6]),
                Move(12.0, 17.8),
                Line(12.0, 20.8),
            ],
            // 테두리는 [`Self::Keyboard`]와 같다. 둘은 키보드를 서로 바꾸는 버튼의 앞뒤다.
            Self::Voice => &[
                Move(5.0, 6.5),
                Line(19.0, 6.5),
                Curve([19.88, 6.5, 20.6, 7.22, 20.6, 8.1]),
                Line(20.6, 15.9),
                Curve([20.6, 16.78, 19.88, 17.5, 19.0, 17.5]),
                Line(5.0, 17.5),
                Curve([4.12, 17.5, 3.4, 16.78, 3.4, 15.9]),
                Line(3.4, 8.1),
                Curve([3.4, 7.22, 4.12, 6.5, 5.0, 6.5]),
                Close,
                Move(8.4, 10.9),
                Line(8.4, 13.1),
                Move(12.0, 9.5),
                Line(12.0, 14.5),
                Move(15.6, 10.9),
                Line(15.6, 13.1),
            ],
            Self::Slash => &[Move(5.0, 4.2), Line(19.0, 19.8)],
            Self::Check => &[Move(5.6, 12.5), Line(9.8, 16.7), Line(18.4, 7.5)],
            Self::Close => &[Move(6.8, 6.8), Line(17.2, 17.2), Move(17.2, 6.8), Line(6.8, 17.2)],
            Self::Delete => &[
                Move(9.2, 6.0),
                Line(18.4, 6.0),
                Curve([19.28, 6.0, 20.0, 6.72, 20.0, 7.6]),
                Line(20.0, 16.4),
                Curve([20.0, 17.28, 19.28, 18.0, 18.4, 18.0]),
                Line(9.2, 18.0),
                Curve([8.75, 18.01, 8.31, 17.83, 8.0, 17.5]),
                Line(3.6, 12.0),
                Line(8.0, 6.5),
                Curve([8.31, 6.17, 8.75, 5.99, 9.2, 6.0]),
                Close,
                Move(11.0, 9.8),
                Line(15.4, 14.2),
                Move(15.4, 9.8),
                Line(11.0, 14.2),
            ],
            Self::Down => &[Move(7.0, 10.0), Line(12.0, 15.0), Line(17.0, 10.0)],
            Self::Enter => &[
                Move(19.0, 6.5),
                Line(19.0, 11.2),
                Curve([19.0, 12.3, 18.1, 13.2, 17.0, 13.2]),
                Line(5.8, 13.2),
                Move(9.4, 9.4),
                Line(5.6, 13.2),
                Line(9.4, 17.0),
            ],
            Self::Go => &[Move(5.0, 12.0), Line(19.0, 12.0), Move(13.2, 6.2), Line(19.0, 12.0), Line(13.2, 17.8)],
            Self::Space => &[Move(6.0, 10.5), Line(6.0, 13.9), Line(18.0, 13.9), Line(18.0, 10.5)],
            Self::Keyboard => &[
                Move(5.0, 6.5),
                Line(19.0, 6.5),
                Curve([19.88, 6.5, 20.6, 7.22, 20.6, 8.1]),
                Line(20.6, 15.9),
                Curve([20.6, 16.78, 19.88, 17.5, 19.0, 17.5]),
                Line(5.0, 17.5),
                Curve([4.12, 17.5, 3.4, 16.78, 3.4, 15.9]),
                Line(3.4, 8.1),
                Curve([3.4, 7.22, 4.12, 6.5, 5.0, 6.5]),
                Close,
                Move(7.2, 10.0),
                Line(7.21, 10.0),
                Move(10.4, 10.0),
                Line(10.41, 10.0),
                Move(13.6, 10.0),
                Line(13.61, 10.0),
                Move(16.8, 10.0),
                Line(16.81, 10.0),
                Move(8.6, 14.0),
                Line(15.4, 14.0),
            ],
            Self::Shift => &[
                Move(12.0, 4.8),
                Line(4.9, 12.2),
                Line(8.8, 12.2),
                Line(8.8, 17.8),
                Line(15.2, 17.8),
                Line(15.2, 12.2),
                Line(19.1, 12.2),
                Close,
            ],
            Self::ShiftLock => &[
                Move(12.0, 3.4),
                Line(4.9, 10.8),
                Line(8.8, 10.8),
                Line(8.8, 15.8),
                Line(15.2, 15.8),
                Line(15.2, 10.8),
                Line(19.1, 10.8),
                Close,
                Move(8.8, 19.6),
                Line(15.2, 19.6),
            ],
            Self::Search => &[
                Move(10.8, 5.2),
                Curve([7.71, 5.2, 5.2, 7.71, 5.2, 10.8]),
                Curve([5.2, 13.89, 7.71, 16.4, 10.8, 16.4]),
                Curve([13.89, 16.4, 16.4, 13.89, 16.4, 10.8]),
                Curve([16.4, 7.71, 13.89, 5.2, 10.8, 5.2]),
                Close,
                Move(15.0, 15.0),
                Line(19.2, 19.2),
            ],
            Self::Next => &[
                Move(4.6, 12.0),
                Line(15.6, 12.0),
                Move(10.4, 6.8),
                Line(15.6, 12.0),
                Line(10.4, 17.2),
                Move(19.2, 6.4),
                Line(19.2, 17.6),
            ],
            Self::Smile => &[
                Move(12.0, 4.0),
                Curve([7.58, 4.0, 4.0, 7.58, 4.0, 12.0]),
                Curve([4.0, 16.42, 7.58, 20.0, 12.0, 20.0]),
                Curve([16.42, 20.0, 20.0, 16.42, 20.0, 12.0]),
                Curve([20.0, 7.58, 16.42, 4.0, 12.0, 4.0]),
                Move(8.6, 14.2),
                Curve([10.2, 16.4, 13.8, 16.4, 15.4, 14.2]),
                Move(9.3, 9.6),
                Line(9.31, 9.6),
                Move(14.7, 9.6),
                Line(14.71, 9.6),
            ],
            Self::App => &[
                Move(4.0, 8.0),
                Line(12.6, 8.0),
                Move(17.4, 8.0),
                Line(20.0, 8.0),
                Move(4.0, 16.0),
                Line(6.6, 16.0),
                Move(11.4, 16.0),
                Line(20.0, 16.0),
                Move(15.0, 10.4),
                Curve([16.33, 10.4, 17.4, 9.33, 17.4, 8.0]),
                Curve([17.4, 6.67, 16.33, 5.6, 15.0, 5.6]),
                Curve([13.67, 5.6, 12.6, 6.67, 12.6, 8.0]),
                Curve([12.6, 9.33, 13.67, 10.4, 15.0, 10.4]),
                Close,
                Move(9.0, 18.4),
                Curve([10.33, 18.4, 11.4, 17.33, 11.4, 16.0]),
                Curve([11.4, 14.67, 10.33, 13.6, 9.0, 13.6]),
                Curve([7.67, 13.6, 6.6, 14.67, 6.6, 16.0]),
                Curve([6.6, 17.33, 7.67, 18.4, 9.0, 18.4]),
                Close,
            ],
            Self::Recent => &[
                Move(12.0, 4.0),
                Curve([7.58, 4.0, 4.0, 7.58, 4.0, 12.0]),
                Curve([4.0, 16.42, 7.58, 20.0, 12.0, 20.0]),
                Curve([16.42, 20.0, 20.0, 16.42, 20.0, 12.0]),
                Curve([20.0, 7.58, 16.42, 4.0, 12.0, 4.0]),
                Move(12.0, 7.8),
                Line(12.0, 12.2),
                Line(15.0, 14.0),
            ],
            Self::Left => &[Move(14.5, 6.0), Line(8.5, 12.0), Line(14.5, 18.0)],
            Self::Right => &[Move(9.5, 6.0), Line(15.5, 12.0), Line(9.5, 18.0)],
            Self::Home => &[
                Move(12.0, 4.6),
                Line(19.5, 10.6),
                Line(19.5, 18.2),
                Curve([19.5, 19.08, 18.78, 19.8, 17.9, 19.8]),
                Line(6.1, 19.8),
                Curve([5.22, 19.8, 4.5, 19.08, 4.5, 18.2]),
                Line(4.5, 10.6),
                Line(12.0, 4.6),
                Move(9.6, 19.6),
                Line(9.6, 14.4),
                Line(14.4, 14.4),
                Line(14.4, 19.6),
            ],
            Self::Book => &[
                Move(6.0, 18.2),
                Line(6.0, 5.8),
                Curve([6.0, 4.81, 6.81, 4.0, 7.8, 4.0]),
                Line(18.0, 4.0),
                Line(18.0, 20.0),
                Line(7.8, 20.0),
                Curve([6.81, 20.0, 6.0, 19.19, 6.0, 18.2]),
                Curve([6.0, 17.21, 6.81, 16.4, 7.8, 16.4]),
                Line(18.0, 16.4),
                Move(9.6, 8.0),
                Line(14.4, 8.0),
            ],
            Self::Play => &[Move(8.2, 5.4), Line(8.2, 18.6), Line(18.8, 12.0), Close],
            Self::Pause => &[Move(9.0, 6.0), Line(9.0, 18.0), Move(15.0, 6.0), Line(15.0, 18.0)],
            Self::Again => &[
                Move(4.0, 12.0),
                Curve([4.0, 7.58, 7.58, 4.0, 12.0, 4.0]),
                Curve([14.14, 4.0, 16.2, 4.87, 17.7, 6.4]),
                Line(20.0, 8.5),
                Move(20.0, 4.0),
                Line(20.0, 8.5),
                Line(15.5, 8.5),
                Move(20.0, 12.0),
                Curve([20.0, 16.42, 16.42, 20.0, 12.0, 20.0]),
                Curve([9.86, 20.0, 7.8, 19.13, 6.3, 17.6]),
                Line(4.0, 15.5),
                Move(4.0, 20.0),
                Line(4.0, 15.5),
                Line(8.5, 15.5),
            ],
            Self::Plus => &[Move(12.0, 5.5), Line(12.0, 18.5), Move(5.5, 12.0), Line(18.5, 12.0)],
            Self::Download => &[
                Move(12.0, 4.8),
                Line(12.0, 14.8),
                Move(7.6, 10.6),
                Line(12.0, 15.0),
                Line(16.4, 10.6),
                Move(5.4, 19.2),
                Line(18.6, 19.2),
            ],
            // 반지름이 10.66인 원. 18 dp로 그리면 선의 바깥쪽 지름이 18 dp다. 비어 있는 곳은 오른쪽이다.
            Self::Ring => &[
                Move(19.54, 19.54),
                Curve([15.37, 23.71, 8.63, 23.71, 4.46, 19.54]),
                Curve([0.29, 15.37, 0.29, 8.63, 4.46, 4.46]),
                Curve([8.63, 0.29, 15.37, 0.29, 19.54, 4.46]),
            ],
            Self::Paste => &[
                Move(9.0, 5.2),
                Line(7.2, 5.2),
                Curve([6.2, 5.2, 5.4, 6.0, 5.4, 7.0]),
                Line(5.4, 18.6),
                Curve([5.4, 19.6, 6.2, 20.4, 7.2, 20.4]),
                Line(16.8, 20.4),
                Curve([17.8, 20.4, 18.6, 19.6, 18.6, 18.6]),
                Line(18.6, 7.0),
                Curve([18.6, 6.0, 17.8, 5.2, 16.8, 5.2]),
                Line(15.0, 5.2),
                Move(10.0, 3.6),
                Line(14.0, 3.6),
                Curve([14.6, 3.6, 15.0, 4.0, 15.0, 4.6]),
                Line(15.0, 6.0),
                Curve([15.0, 6.6, 14.6, 7.0, 14.0, 7.0]),
                Line(10.0, 7.0),
                Curve([9.4, 7.0, 9.0, 6.6, 9.0, 6.0]),
                Line(9.0, 4.6),
                Curve([9.0, 4.0, 9.4, 3.6, 10.0, 3.6]),
                Close,
            ],
            Self::Copy => &[
                Move(10.4, 8.4),
                Line(17.6, 8.4),
                Curve([18.48, 8.4, 19.2, 9.12, 19.2, 10.0]),
                Line(19.2, 18.4),
                Curve([19.2, 19.28, 18.48, 20.0, 17.6, 20.0]),
                Line(10.4, 20.0),
                Curve([9.52, 20.0, 8.8, 19.28, 8.8, 18.4]),
                Line(8.8, 10.0),
                Curve([8.8, 9.12, 9.52, 8.4, 10.4, 8.4]),
                Close,
                Move(15.2, 8.4),
                Line(15.2, 5.6),
                Curve([15.2, 4.72, 14.48, 4.0, 13.6, 4.0]),
                Line(6.4, 4.0),
                Curve([5.52, 4.0, 4.8, 4.72, 4.8, 5.6]),
                Line(4.8, 14.0),
                Curve([4.8, 14.88, 5.52, 15.6, 6.4, 15.6]),
                Line(8.8, 15.6),
            ],
            Self::More => &[
                Move(4.6, 12.0),
                Curve([4.6, 11.503, 5.003, 11.1, 5.5, 11.1]),
                Curve([5.997, 11.1, 6.4, 11.503, 6.4, 12.0]),
                Curve([6.4, 12.497, 5.997, 12.9, 5.5, 12.9]),
                Curve([5.003, 12.9, 4.6, 12.497, 4.6, 12.0]),
                Close,
                Move(11.1, 12.0),
                Curve([11.1, 11.503, 11.503, 11.1, 12.0, 11.1]),
                Curve([12.497, 11.1, 12.9, 11.503, 12.9, 12.0]),
                Curve([12.9, 12.497, 12.497, 12.9, 12.0, 12.9]),
                Curve([11.503, 12.9, 11.1, 12.497, 11.1, 12.0]),
                Close,
                Move(17.6, 12.0),
                Curve([17.6, 11.503, 18.003, 11.1, 18.5, 11.1]),
                Curve([18.997, 11.1, 19.4, 11.503, 19.4, 12.0]),
                Curve([19.4, 12.497, 18.997, 12.9, 18.5, 12.9]),
                Curve([18.003, 12.9, 17.6, 12.497, 17.6, 12.0]),
                Close,
            ],
            Self::Share => &[
                Move(12.0, 14.6),
                Line(12.0, 3.8),
                Move(7.8, 8.0),
                Line(12.0, 3.8),
                Line(16.2, 8.0),
                Move(7.6, 11.2),
                Line(5.4, 11.2),
                Line(5.4, 20.0),
                Line(18.6, 20.0),
                Line(18.6, 11.2),
                Line(16.4, 11.2),
            ],
            Self::Tidy => &[
                Move(4.0, 6.0),
                Line(20.0, 6.0),
                Move(4.0, 12.0),
                Line(13.0, 12.0),
                Move(4.0, 18.0),
                Line(10.5, 18.0),
                Move(17.0, 12.6),
                Line(18.2, 15.4),
                Line(21.0, 16.6),
                Line(18.2, 17.8),
                Line(17.0, 20.6),
                Line(15.8, 17.8),
                Line(13.0, 16.6),
                Line(15.8, 15.4),
                Close,
            ],
            Self::People => &[
                Move(12.4, 8.0),
                Curve([12.4, 9.88, 10.88, 11.4, 9.0, 11.4]),
                Curve([7.12, 11.4, 5.6, 9.88, 5.6, 8.0]),
                Curve([5.6, 6.12, 7.12, 4.6, 9.0, 4.6]),
                Curve([10.88, 4.6, 12.4, 6.12, 12.4, 8.0]),
                Close,
                Move(3.0, 19.4),
                Curve([3.0, 16.2, 5.6, 14.2, 9.0, 14.2]),
                Curve([12.4, 14.2, 15.0, 16.2, 15.0, 19.4]),
                Move(15.4, 4.8),
                Curve([17.1, 5.0, 18.4, 6.3, 18.4, 8.0]),
                Curve([18.4, 9.7, 17.1, 11.0, 15.4, 11.2]),
                Move(17.4, 14.6),
                Curve([19.6, 15.2, 21.0, 16.9, 21.0, 19.4]),
            ],
            Self::Trash => &[
                Move(5.0, 7.0),
                Line(19.0, 7.0),
                Move(9.5, 7.0),
                Line(9.5, 5.4),
                Curve([9.5, 4.63, 10.13, 4.0, 10.9, 4.0]),
                Line(13.1, 4.0),
                Curve([13.87, 4.0, 14.5, 4.63, 14.5, 5.4]),
                Line(14.5, 7.0),
                Move(7.0, 7.0),
                Line(7.8, 18.4),
                Curve([7.86, 19.3, 8.6, 20.0, 9.5, 20.0]),
                Line(14.5, 20.0),
                Curve([15.4, 20.0, 16.14, 19.3, 16.2, 18.4]),
                Line(17.0, 7.0),
            ],
            Self::Undo => &[
                Move(8.6, 5.6),
                Line(4.8, 9.4),
                Line(8.6, 13.2),
                Move(5.2, 9.4),
                Line(13.8, 9.4),
                Curve([16.34, 9.4, 18.4, 11.46, 18.4, 14.0]),
                Curve([18.4, 16.54, 16.34, 18.6, 13.8, 18.6]),
                Line(10.4, 18.6),
            ],
            Self::Fix => &[
                Move(5.0, 19.0),
                Line(6.0, 14.8),
                Line(15.4, 5.4),
                Line(18.6, 8.6),
                Line(9.2, 18.0),
                Line(5.0, 19.0),
                Move(13.0, 7.8),
                Line(16.2, 11.0),
            ],
        }
    }
}

/// 그리는 것을 모두 `fade`만큼 옅게 하고, `center`에서 `scale`배로 그리는 그림판. 여럿을 한 덩어리로 나타내거나 없앤다.
pub struct Faded<'a> {
    pub canvas: &'a mut dyn Canvas,
    pub fade: f32,
    pub scale: f32,
    pub center: (f32, f32),
    /// 옮겨 그리는 거리.
    pub moved: (f32, f32),
}

impl Faded<'_> {
    fn point(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let (cx, cy) = self.center;
        let (aside, down) = self.moved;
        (cx + (x - cx) * self.scale + aside, cy + (y - cy) * self.scale + down)
    }

    fn rect(&self, rect: Rect) -> Rect {
        let (x, y) = self.point((rect.x, rect.y));
        Rect::new(x, y, rect.w * self.scale, rect.h * self.scale)
    }
}

impl Canvas for Faded<'_> {
    fn round_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.canvas.round_rect(self.rect(rect), radius * self.scale, color.fade(self.fade));
    }

    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, line: f32, color: Color) {
        let (center, scale) = (self.point(center), self.scale);
        self.canvas.icon(icon, center, size * scale, line * scale, color.fade(self.fade));
    }

    fn shape(&mut self, steps: &[Step], round: f32, color: Color) {
        let steps: Vec<Step> = steps
            .iter()
            .map(|step| match *step {
                Step::Move(x, y) => {
                    let (x, y) = self.point((x, y));
                    Step::Move(x, y)
                }
                Step::Line(x, y) => {
                    let (x, y) = self.point((x, y));
                    Step::Line(x, y)
                }
                Step::Curve([a, b, c, d, e, f]) => {
                    let [(a, b), (c, d), (e, f)] = [(a, b), (c, d), (e, f)].map(|at| self.point(at));
                    Step::Curve([a, b, c, d, e, f])
                }
                Step::Close => Step::Close,
            })
            .collect();
        self.canvas.shape(&steps, round * self.scale, color.fade(self.fade));
    }

    fn picture(&mut self, rect: Rect, radius: f32, alpha: f32) {
        self.canvas.picture(self.rect(rect), radius * self.scale, alpha * self.fade);
    }

    fn text(&mut self, text: &str, at: (f32, f32), align: Align, kind: Type, color: Color) {
        let kind = Type { size: kind.size * self.scale, ..kind };
        self.canvas.text(text, self.point(at), align, kind, color.fade(self.fade));
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        self.canvas.width(text, kind)
    }

    fn ink(&mut self, text: &str, kind: Type) -> Rect {
        self.canvas.ink(text, kind)
    }

    fn clipped(&mut self, rect: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        let (fade, scale, center, moved) = (self.fade, self.scale, self.center, self.moved);
        self.canvas.clipped(self.rect(rect), &mut |canvas| draw(&mut Faded { canvas, fade, scale, center, moved }));
    }
}
