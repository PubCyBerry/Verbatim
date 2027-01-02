//! 판에 놓인 키와 자리.

use serde::{Deserialize, Serialize};

use crate::say::terms;

use super::{Kind, hangul};

/// 판에 놓을 수 있는 키의 수.
const MOST: usize = 60;

/// 글자를 적는 판의 언어.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Hangul,
    Latin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// 두벌식이나 QWERTY.
    Letters(Language),
    /// 숫자와 자주 쓰는 기호. 줄의 수와 키의 자리가 글자 판과 같다.
    Symbols,
    /// 나머지 기호.
    More,
    /// 숫자판.
    Pad,
    /// 이모지. 판에는 맨 아랫줄의 키만 있고, 그 위의 목록은 화면이 [`super::emoji`]로 그린다.
    Emoji,
    /// 받아쓰면서 쓰는 문장 부호와 지우기. 위의 두 줄은 비어 있고 화면이 마이크 버튼을 그린다.
    Voice,
    /// Ctrl을 누른 QWERTY. [`Shortcut`]이 있는 글자만 쓸 수 있다.
    Control,
}

/// Ctrl과 함께 누르는 글자가 하는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

impl Shortcut {
    pub const ALL: [Self; 6] = [Self::SelectAll, Self::Copy, Self::Cut, Self::Paste, Self::Undo, Self::Redo];

    pub fn letter(self) -> char {
        match self {
            Self::SelectAll => 'a',
            Self::Copy => 'c',
            Self::Cut => 'x',
            Self::Paste => 'v',
            Self::Undo => 'z',
            Self::Redo => 'y',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// 글자 하나. 한글은 호환용 자모(U+3131부터)다. shift를 적용하지 않은 글자다.
    Char(char),
    /// 천지인의 획이나 자음 묶음. ㅣ, ㆍ, ㅡ이거나 묶음의 첫 자음이다.
    Stroke(char),
    /// 천지인에서 글자를 끊는다. 조합 중인 글자가 없으면 커서를 오른쪽으로 옮긴다.
    Skip,
    Shift,
    Delete,
    /// 커서의 오른쪽 글자를 지운다. 누르고 있으면 되풀이한다.
    DeleteNext,
    Shortcut(Shortcut),
    Space,
    Enter,
    /// 이 판으로 바꾼다.
    Layer(Layer),
    /// 글자 판으로 돌아간다. 어느 언어의 판인지는 [`super::Keys::language`]에 있다.
    Letters,
    /// 한/영을 바꾼다. 길게 누르면 다른 키보드를 고른다.
    Language,
    Voice,
    /// 주소의 끝인 `.com`을 적는다.
    Domain,
    /// 커서를 왼쪽이나 오른쪽으로 옮긴다. 누르고 있으면 되풀이한다.
    Left,
    Right,
}

/// 한글을 적는 글자 판의 배열.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hangul {
    /// 두벌식.
    #[default]
    Qwerty,
    Cheonjiin,
}

impl Hangul {
    pub const ALL: [Self; 2] = [Self::Qwerty, Self::Cheonjiin];

    pub fn label(self) -> &'static str {
        match self {
            Self::Qwerty => terms::qwerty(),
            Self::Cheonjiin => terms::cheonjiin(),
        }
    }
}

/// 태블릿처럼 넓은 화면의 자판. 모든 크기는 널리 쓰이는 태블릿 자판을 12.4인치에서 재서 맞췄다(dp).
///
/// 나눈 판은 두 손의 엄지가 닿게 양쪽 끝에 여섯 칸씩 놓고, 나누지 않은 판은 열한 칸을 이어 놓는다. 키의 크기는 둘이 같다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wide {
    /// 판의 너비가 글자 키 몇 개만큼인지.
    columns: f32,
    /// 가운데를 비우고 둘로 나눴는지 여부.
    pub split: bool,
}

/// 왼쪽과 오른쪽 가운데 하나.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    #[default]
    Right,
}

impl Wide {
    /// 글자 키 하나가 차지하는 너비와, 줄 하나의 높이. 숫자 줄도 높이가 같다.
    const PITCH: f32 = 56.7;
    pub const ROW: f32 = 63.05;
    /// 나누지 않은 판의 너비(칸).
    const WHOLE: f32 = 11.0;
    /// 한쪽에 놓는 키의 너비(칸).
    const HALF: f32 = 6.0;
    /// 두 쪽과 그 사이가 겹치지 않는 가장 좁은 너비(칸).
    const LEAST: f32 = 2.0 * Self::HALF + 1.0;
    /// 나눈 판의 양옆에 두는 여백. 가로로 들면 엄지가 화면의 끝보다 안쪽에 있다.
    const EDGE: f32 = 7.5;
    const EDGE_LANDSCAPE: f32 = 58.8;

    /// 너비가 `room`(dp)인 곳에 놓을 판과 그 너비(dp).
    pub fn new(room: f32, landscape: bool, split: bool) -> (Self, f32) {
        if !split {
            return (Self { columns: Self::WHOLE, split }, room.min(Self::WHOLE * Self::PITCH));
        }
        let edge = if landscape { Self::EDGE_LANDSCAPE } else { Self::EDGE };
        let width = (room - 2.0 * edge).max(room.min(Self::LEAST * Self::PITCH));
        (Self { columns: (width / Self::PITCH).max(Self::LEAST), split }, width)
    }
}

/// 판의 너비와 높이를 각각 1로 본 사각형.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub code: Code,
    /// 키가 차지하는 자리. 이웃한 키와 맞닿으므로 화면은 안쪽으로 여백을 두고 그린다.
    pub rect: Rect,
    /// 길게 누르면 고를 수 있는 글. 첫 번째를 키에 작게 보여 준다.
    pub hold: &'static [&'static str],
}

const BLANK: Key = Key { code: Code::Space, rect: Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, hold: &[] };

/// 키보드 한 판.
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub layer: Layer,
    /// 천지인의 글자 판이거나 거기에서 연 판인지 여부. 화면이 넓으면 다른 판보다 좁게 놓는다.
    pub narrow: bool,
    /// 가운데를 비우고 양쪽 끝에 나눠 놓은 판인지 여부.
    pub split: bool,
    /// 판의 너비. 글자 키 하나가 1이다.
    columns: f32,
    /// 줄의 수.
    pub rows: usize,
    /// 줄마다의 높이. 판의 높이를 1로 본다.
    heights: [f32; MOST_ROWS],
    keys: [Key; MOST],
    len: usize,
}

/// 숫자 줄과 글자 줄의 높이(dp). 삼성 키보드를 재서 맞췄다. 손에 익은 자리를 눌러도 같은 글자가 들어간다.
const NUMBER_ROW: f32 = 46.0;
const LETTER_ROW: f32 = 52.0;
const MOST_ROWS: usize = 5;

/// 줄 하나의 너비. 글자 키 하나가 1이다.
const COLUMNS: f32 = 10.0;

/// 나눈 판에서 키의 옆으로 이만큼 벗어나도 그 키를 누른 것으로 본다. 글자 키의 너비가 1이다.
const NEAR: f32 = 0.5;

const DIGITS: &str = "1234567890";
const HANGUL: [&str; 3] = ["ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔ", "ㅁㄴㅇㄹㅎㅗㅓㅏㅣ", "ㅋㅌㅊㅍㅠㅜㅡ"];
const LATIN: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
/// 기호 판의 숫자 줄 아래. 숫자 줄이 없으면 숫자가 첫 줄을 쓰고, 여기의 첫 줄은 둘째 기호 판으로 간다.
const SYMBOLS: [&str; 3] = ["+×÷=/_<>[]", "!@#₩%^&*()", "-'\":;,?"];
/// 둘째 기호 판. 숫자 줄이 있을 때와 없을 때다. 두 기호 판을 합치면 어느 때나 같은 기호가 모두 있다.
const MORE: [&str; 3] = ["`~\\|{}€£¥$", "°•§○●□■♥★※", "√π©®™…\u{b7}"];
const MORE_LOW: [&str; 3] = [SYMBOLS[0], "~`\\|{}€£¥$", "°•§√π©®"];

impl Board {
    /// 판의 높이(dp). 숫자 줄이 있으면 숫자 줄이 없는 판도 함께 높다.
    pub const fn height(number_row: bool) -> f32 {
        4.0 * LETTER_ROW + if number_row { NUMBER_ROW } else { 0.0 }
    }

    /// 글자 줄의 높이. 판의 높이를 1로 본다.
    pub fn letter_row(number_row: bool) -> f32 {
        LETTER_ROW / Self::height(number_row)
    }

    /// `row`는 글자 줄의 높이다. 판의 높이를 1로 본다.
    fn blank(layer: Layer, number_row: bool, row: f32) -> Self {
        let heights = match layer {
            Layer::Letters(_) | Layer::Symbols | Layer::More | Layer::Control if number_row => {
                [1.0 - 4.0 * row, row, row, row, row]
            }
            // 위쪽은 화면이 그린다. 키가 있는 줄은 글자 판의 아랫줄과 같은 자리에 둔다.
            Layer::Voice => [0.5 - row, 0.5 - row, row, row, 0.0],
            Layer::Emoji => [(1.0 - row) / 3.0, (1.0 - row) / 3.0, (1.0 - row) / 3.0, row, 0.0],
            _ => [0.25, 0.25, 0.25, 0.25, 0.0],
        };
        let rows = if heights[MOST_ROWS - 1] > 0.0 { MOST_ROWS } else { MOST_ROWS - 1 };
        let (narrow, split, columns) = (false, false, COLUMNS);
        Self { layer, narrow, split, columns, rows, heights, keys: [BLANK; MOST], len: 0 }
    }

    /// 줄이 시작하는 자리. 판의 높이를 1로 본다.
    fn top(&self, row: usize) -> f32 {
        self.heights[..row].iter().sum()
    }

    /// `number_row`면 글자 판과 기호 판의 맨 위에 숫자 줄을 둔다.
    pub fn new(layer: Layer, kind: Kind, number_row: bool) -> Self {
        Self::of(layer, kind, number_row, Self::letter_row(number_row))
    }

    /// 글자 판과 기호 판의 세 줄과, 마지막 줄의 끝에 두는 키.
    fn lines(layer: Layer, number_row: bool) -> ([&'static str; 3], Code) {
        match layer {
            Layer::Letters(Language::Hangul) => (HANGUL, Code::Shift),
            Layer::Symbols if number_row => (SYMBOLS, Code::Layer(Layer::More)),
            Layer::Symbols => ([DIGITS, SYMBOLS[1], SYMBOLS[2]], Code::Layer(Layer::More)),
            Layer::More => (if number_row { MORE } else { MORE_LOW }, Code::Layer(Layer::Symbols)),
            _ => (LATIN, Code::Shift),
        }
    }

    fn of(layer: Layer, kind: Kind, number_row: bool, row: f32) -> Self {
        let mut board = Self::blank(layer, number_row, row);
        let extra = board.rows - 4;
        match layer {
            Layer::Pad => {
                board.pad(kind);
                return board;
            }
            Layer::Emoji => {
                // 양쪽 끝의 키는 글자 판의 아랫줄과 자리와 폭이 같다.
                board.put(3, 0.0, 1.25, Code::Letters, &[]);
                board.put(3, 1.25, 7.5, Code::Space, &[]);
                board.put(3, 8.75, 1.25, Code::Delete, &[]);
                return board;
            }
            Layer::Voice => {
                board.voice();
                return board;
            }
            _ => {}
        }
        let (lines, side) = Self::lines(layer, number_row);
        if extra == 1 {
            board.chars(0, DIGITS, None);
        }
        board.chars(extra, lines[0], None);
        board.chars(extra + 1, lines[1], None);
        board.chars(extra + 2, lines[2], Some(side));
        board.hint_top(extra);
        board.bottom(extra + 3, kind);
        board
    }

    /// 숫자 줄이 있으면 맨 위의 글자를 길게 눌러 고르는 것을 숫자에서 기호로 바꾼다.
    fn hint_top(&mut self, extra: usize) {
        if extra == 1 && matches!(self.layer, Layer::Letters(_)) {
            for key in &mut self.keys[..self.len] {
                if let Code::Char(c) = key.code
                    && !hold_top(c).is_empty()
                {
                    key.hold = hold_top(c);
                }
            }
        }
    }

    /// 한글 글자 판을 천지인으로 놓은 것.
    ///
    /// 숫자는 글자 키를 길게 눌러 적으므로 숫자 줄을 두지 않는다. 판의 높이는 다른 판과 같아서 그만큼 키가 높다.
    pub fn cheonjiin(kind: Kind) -> Self {
        const WIDTH: f32 = COLUMNS / 4.0;
        const SIDE: f32 = 3.0 * WIDTH;
        const REST: f32 = WIDTH;
        const KEYS: [(char, &[&str]); 10] = [
            ('ㅣ', &["1"]),
            ('ㆍ', &["2"]),
            ('ㅡ', &["3"]),
            ('ㄱ', &["4"]),
            ('ㄴ', &["5"]),
            ('ㄷ', &["6"]),
            ('ㅂ', &["7"]),
            ('ㅅ', &["8"]),
            ('ㅈ', &["9"]),
            ('ㅇ', &["0"]),
        ];
        let mut board = Self::blank(Layer::Letters(Language::Hangul), false, 0.25);
        for (i, (key, hold)) in KEYS.into_iter().enumerate() {
            // ㅇ은 맨 아랫줄의 가운데에 있다.
            let (row, column) = if i == 9 { (3, 1) } else { (i / 3, i % 3) };
            board.put(row, column as f32 * WIDTH, WIDTH, Code::Stroke(key), hold);
        }
        board.put(0, SIDE, REST, Code::Delete, &[]);
        board.put(1, SIDE, REST, Code::Enter, &[]);
        board.put(2, SIDE, REST / 2.0, Code::Char('.'), &[",", "?", "!", "…", "~", ":"]);
        board.put(2, SIDE + REST / 2.0, REST / 2.0, Code::Voice, &[]);
        let first = Code::Layer(if kind.numeric() { Layer::Pad } else { Layer::Symbols });
        board.put(3, 0.0, WIDTH / 2.0, first, &[]);
        board.put(3, WIDTH / 2.0, WIDTH / 2.0, Code::Language, &[]);
        board.put(3, 2.0 * WIDTH, WIDTH, Code::Space, &[]);
        board.put(3, SIDE, REST, Code::Skip, &[]);
        board
    }

    /// 넓은 화면에 놓는 판. 나누면 양쪽 끝에, 나누지 않으면 오른쪽 절반을 왼쪽 절반에 이어 놓는다.
    ///
    /// 키의 차례와 줄은 휴대폰의 판과 같다. 오른쪽 끝에는 지우기, 엔터, shift가 위에서부터 있다. 컴퓨터의 자판처럼 아랫줄로 갈수록 글자가 오른쪽으로
    /// 밀린다.
    pub fn wide(layer: Layer, kind: Kind, number_row: bool, wide: Wide) -> Self {
        let row = if number_row { 0.2 } else { 0.25 };
        if matches!(layer, Layer::Pad | Layer::Emoji | Layer::Voice) {
            return Self::of(layer, kind, number_row, row).doubled(wide);
        }
        let (lines, side) = Self::lines(layer, number_row);
        let mut board = Self::blank(layer, number_row, row);
        (board.split, board.columns) = (wide.split, wide.columns);
        // 오른쪽 절반이 시작하는 자리와, 왼쪽 절반의 줄마다 밀린 정도. 이어 놓은 판에서는 오른쪽도 함께 밀린다.
        let (right, stagger) = match wide.split {
            true => (wide.columns - Wide::HALF, [0.5, 1.0, 1.5]),
            false => (5.0, [0.0, 0.6, 1.0]),
        };
        let extra = board.rows - 4;
        if extra == 1 {
            board.halves(0, DIGITS, 5, [0.0, right]);
            board.put(0, right + 5.0, 1.0, Code::DeleteNext, &[]);
        }
        board.halves(extra, lines[0], 5, [stagger[0], right]);
        board.put(extra, right + 5.0, 1.0, Code::Delete, &[]);
        // 기호 판은 가운데 줄에 하나가 더 있다. 나눈 판에서는 오른쪽의 넷을 글자 판과 같은 자리에 두고, 이어 놓은 판에서는 엔터를 줄인다.
        let middle = lines[1].chars().count();
        let (start, rest) = match (wide.split, middle) {
            (true, _) => (stagger[1] + 9.0 - middle as f32, right + 0.5),
            (false, 9) => (stagger[1], right + stagger[1]),
            (false, _) => (0.0, 6.0),
        };
        board.halves(extra + 1, lines[1], middle - 4, [start, rest]);
        board.put(extra + 1, rest + 4.0, right + 6.0 - rest - 4.0, Code::Enter, &[]);
        board.put(extra + 2, 0.0, stagger[2], side, &[]);
        board.halves(extra + 2, lines[2], 4, [stagger[2], right]);
        let (comma, stops) = marks(kind);
        // 기호 판에는 쉼표가 바로 옆에 있다.
        let comma = if comma == ',' && layer == Layer::Symbols { '~' } else { comma };
        board.put(extra + 2, right + 3.0, 1.0, Code::Char(comma), hold_extra(comma));
        board.put(extra + 2, right + 4.0, 1.0, Code::Char('.'), stops);
        board.put(extra + 2, right + 5.0, 1.0, side, &[]);
        board.hint_top(extra);

        let control = if layer == Layer::Control { Code::Letters } else { Code::Layer(Layer::Control) };
        let first = if layer == Layer::Control { Code::Layer(Layer::Symbols) } else { first(layer, kind) };
        let domain = if kind == Kind::Url && matches!(layer, Layer::Symbols | Layer::More) { 1.25 } else { 0.0 };
        board.put(extra + 3, 0.0, 1.0, control, &[]);
        board.put(extra + 3, 1.0, 1.0, first, &[]);
        let space = if wide.split { right } else { 2.0 };
        if wide.split {
            board.put(extra + 3, 2.0, Wide::HALF - 2.0, Code::Space, &[]);
        }
        board.put(extra + 3, space, right + 3.0 - domain - space, Code::Space, &[]);
        if domain > 0.0 {
            board.put(extra + 3, right + 3.0 - domain, domain, Code::Domain, &[]);
        }
        board.put(extra + 3, right + 3.0, 1.0, Code::Language, &[]);
        board.put(extra + 3, right + 4.0, 1.0, Code::Left, &[]);
        board.put(extra + 3, right + 5.0, 1.0, Code::Right, &[]);
        if layer == Layer::Control {
            board.name_shortcuts();
        }
        board
    }

    /// Ctrl과 함께 쓰는 글자를 그 일로 바꾼다. 길게 눌러 고르는 것은 없다.
    fn name_shortcuts(&mut self) {
        for key in &mut self.keys[..self.len] {
            key.hold = &[];
            let named = Shortcut::ALL.into_iter().find(|shortcut| key.code == Code::Char(shortcut.letter()));
            key.code = named.map_or(key.code, Code::Shortcut);
        }
    }

    /// 앞의 `left`개를 `starts`의 첫 자리부터, 나머지를 둘째 자리부터 놓는다.
    fn halves(&mut self, row: usize, line: &str, left: usize, starts: [f32; 2]) {
        for (i, c) in line.chars().enumerate() {
            let x = if i < left { starts[0] + i as f32 } else { starts[1] + (i - left) as f32 };
            self.put(row, x, 1.0, Code::Char(c), hold(c));
        }
    }

    /// 오른쪽 끝에는 천지인을, 왼쪽 끝에는 숫자와 자주 쓰는 부호를 놓은 판.
    pub fn split_cheonjiin(kind: Kind, wide: Wide) -> Self {
        const WIDTH: f32 = Wide::HALF;
        let whole = Self::cheonjiin(kind);
        let mut board = Self { columns: wide.columns, split: true, len: 0, keys: [BLANK; MOST], ..whole.clone() };
        board.copy(&whole, wide.columns - WIDTH, WIDTH);
        board.copy(&Self::digits(), 0.0, WIDTH);
        board
    }

    /// 천지인의 옆에 두는 숫자. 키의 크기와 지우기의 자리가 천지인과 같다.
    fn digits() -> Self {
        const WIDTH: f32 = COLUMNS / 4.0;
        const HALF: f32 = WIDTH / 2.0;
        const SIDE: f32 = 3.0 * WIDTH;
        let mut board = Self::blank(Layer::Letters(Language::Hangul), false, 0.25);
        for (i, c) in DIGITS.chars().enumerate() {
            let (row, column) = if i == 9 { (3, 1) } else { (i / 3, i % 3) };
            board.put(row, column as f32 * WIDTH, WIDTH, Code::Char(c), &[]);
        }
        board.put(0, SIDE, WIDTH, Code::Delete, &[]);
        board.put(1, SIDE, HALF, Code::Char('?'), &["…"]);
        board.put(1, SIDE + HALF, HALF, Code::Char('!'), &["~"]);
        board.put(2, SIDE, HALF, Code::Char(','), &[]);
        board.put(2, SIDE + HALF, HALF, Code::Voice, &[]);
        board.put(3, 0.0, HALF, Code::Char('-'), hold('-'));
        board.put(3, HALF, HALF, Code::Char('/'), hold('/'));
        board.put(3, 2.0 * WIDTH, HALF, Code::Char('.'), &[]);
        board.put(3, 2.0 * WIDTH + HALF, HALF, Code::Char(':'), &[]);
        board.put(3, SIDE, WIDTH, Code::Space, &[]);
        board
    }

    /// 숫자판을 양쪽 끝에 하나씩 놓은 것. 어느 손으로 쥐고 있든 엄지가 닿는다. 이모지 판과 음성 판은 그대로다.
    fn doubled(self, wide: Wide) -> Self {
        const WIDTH: f32 = Wide::HALF;
        if self.layer != Layer::Pad || !wide.split {
            return self;
        }
        let mut board = Self { columns: wide.columns, split: true, len: 0, keys: [BLANK; MOST], ..self.clone() };
        for start in [0.0, wide.columns - WIDTH] {
            board.copy(&self, start, WIDTH);
        }
        board
    }

    /// `other`의 키를 `start`부터 `width`만큼의 자리에 놓는다.
    fn copy(&mut self, other: &Self, start: f32, width: f32) {
        for key in other.keys() {
            let Rect { x, w, .. } = key.rect;
            let rect = Rect { x: (start + x * width) / self.columns, w: w * width / self.columns, ..key.rect };
            self.keys[self.len] = Key { rect, ..*key };
            self.len += 1;
        }
    }

    /// 영문 자판을 쓸 때의 기호 판. `₩`와 `$`의 자리를 바꾼다.
    pub fn with_dollar(mut self) -> Self {
        for key in &mut self.keys[..self.len] {
            let swapped = match key.code {
                Code::Char('₩') => '$',
                Code::Char('$') => '₩',
                _ => continue,
            };
            (key.code, key.hold) = (Code::Char(swapped), hold(swapped));
        }
        self
    }

    /// 한/영 키를 뺀 것. 그 자리만큼 띄어쓰기를 넓힌다. 사이에 있는 키는 옆으로 옮긴다.
    ///
    /// 천지인은 사이에 있는 ㅇ을 옮기면 열이 어긋나므로 왼쪽의 키를 넓힌다.
    pub fn without_language(mut self) -> Self {
        let keys = &self.keys[..self.len];
        let Some(at) = keys.iter().position(|key| key.code == Code::Language) else { return self };
        let gone = keys[at].rect;
        let row = |key: &Key| key.rect.y == gone.y;
        let near = |rect: Rect| (rect.center().0 - gone.center().0).abs();
        let spaces = keys.iter().filter(|key| row(key) && key.code == Code::Space).map(|key| key.rect);
        let Some(space) = spaces.min_by(|a, b| near(*a).total_cmp(&near(*b))) else { return self };
        let fixed = keys.iter().any(|key| row(key) && matches!(key.code, Code::Stroke(_)));
        for key in self.keys[..self.len].iter_mut().filter(|key| row(key)) {
            let Rect { x, w, .. } = &mut key.rect;
            if fixed {
                if (*x + *w - gone.x).abs() < 1e-4 {
                    *w += gone.w;
                }
            } else if gone.x < space.x && gone.x < *x && *x <= space.x {
                *x -= gone.w;
                *w += if key.code == Code::Space { gone.w } else { 0.0 };
            } else if space.x < gone.x && space.x <= *x && *x < gone.x {
                (*x, *w) = if key.code == Code::Space { (*x, *w + gone.w) } else { (*x + gone.w, *w) };
            }
        }
        self.keys.copy_within(at + 1..self.len, at);
        self.len -= 1;
        self.keys[self.len] = BLANK;
        self
    }

    pub fn keys(&self) -> &[Key] {
        &self.keys[..self.len]
    }

    pub fn find(&self, code: Code) -> Option<&Key> {
        self.keys().iter().find(|key| key.code == code)
    }

    /// 점을 누른 키. 줄의 빈 곳이나 판의 밖을 누르면 그 줄에서 가장 가까운 키다.
    ///
    /// 이모지 판과 음성 판에서 화면이 그리는 위쪽을 누르거나, 나눈 판의 빈 곳을 누르면 `None`이다. 화면의 왼쪽 끝은 첫 글자의 것이다.
    pub fn at(&self, x: f32, y: f32) -> Option<&Key> {
        let row = (1..self.rows).find(|&next| y < self.top(next)).unwrap_or(self.rows) - 1;
        let y = self.top(row) + self.heights[row] / 2.0;
        let gap = |key: &Key| (key.rect.x - x).max(x - key.rect.x - key.rect.w);
        let inside = |key: &&Key| key.rect.y < y && y < key.rect.y + key.rect.h;
        let nearest = self.keys().iter().filter(inside).min_by(|a, b| gap(a).total_cmp(&gap(b)))?;
        // 화면의 끝에서 첫 키까지는 가운데의 빈 곳이 아니다.
        let outer = x < nearest.rect.x && nearest.rect.x * self.columns < 1.5 || x > 1.0;
        let far = self.split && !outer && gap(nearest) * self.columns > NEAR;
        (!far).then_some(nearest)
    }

    fn put(&mut self, row: usize, x: f32, w: f32, code: Code, hold: &'static [&'static str]) {
        let rect = Rect { x: x / self.columns, y: self.top(row), w: w / self.columns, h: self.heights[row] };
        self.keys[self.len] = Key { code, rect, hold };
        self.len += 1;
    }

    /// 글자를 가운데에 맞춰 놓는다. `side`가 있으면 왼쪽 끝에 그 키를, 오른쪽 끝에 지우기를 둔다.
    fn chars(&mut self, row: usize, line: &str, side: Option<Code>) {
        let margin = (COLUMNS - line.chars().count() as f32) / 2.0;
        if let Some(code) = side {
            self.put(row, 0.0, margin, code, &[]);
        }
        for (i, c) in line.chars().enumerate() {
            self.put(row, margin + i as f32, 1.0, Code::Char(c), hold(c));
        }
        if side.is_some() {
            self.put(row, COLUMNS - margin, margin, Code::Delete, &[]);
        }
    }

    /// 맨 아랫줄. 띄어쓰기의 자리는 삼성 키보드와 같다. 왼손 엄지로 누를 때 다른 키에 닿지 않게 왼쪽에는 키를 셋만 둔다.
    fn bottom(&mut self, row: usize, kind: Kind) {
        let letters = matches!(self.layer, Layer::Letters(_));
        let (extra, stops) = marks(kind);
        self.put(row, 0.0, 1.25, first(self.layer, kind), &[]);
        self.put(row, 1.25, 1.0, Code::Language, &[]);
        self.put(row, 2.25, 1.0, Code::Char(extra), hold_extra(extra));
        // 주소를 적는 칸의 기호 판에서만 띄어쓰기의 오른쪽을 나눠 쓴다.
        let domain = if kind == Kind::Url && !letters { 1.25 } else { 0.0 };
        self.put(row, 3.25, 4.5 - domain, Code::Space, &[]);
        if domain > 0.0 {
            self.put(row, 7.75 - domain, domain, Code::Domain, &[]);
        }
        self.put(row, 7.75, 1.0, Code::Char('.'), stops);
        self.put(row, 8.75, 1.25, Code::Enter, &[]);
    }

    /// 음성 판의 키. 화면이 마이크 버튼의 둘레에 그리므로 여기의 자리는 누르는 데만 쓴다.
    fn voice(&mut self) {
        self.put(2, 8.5, 1.5, Code::Delete, &[]);
        self.put(3, 1.5, 7.0, Code::Space, &[]);
        self.put(3, 8.5, 1.5, Code::Enter, &[]);
    }

    /// 숫자판. 오른쪽 줄에는 지우기, 자주 쓰는 기호, 글자 판, 엔터를 둔다.
    fn pad(&mut self, kind: Kind) {
        const WIDTH: f32 = COLUMNS / 4.0;
        const SIDE: f32 = 3.0 * WIDTH;
        let (last, sign, hold): (_, _, &[&str]) = match kind {
            Kind::Phone => ("*0#", '+', &["-", "(", ")", ",", ";"]),
            Kind::Date => (":0/", '-', &["."]),
            _ => (",0.", '-', &["+", "*", "/", "="]),
        };
        for (row, line) in ["123", "456", "789", last].into_iter().enumerate() {
            for (i, c) in line.chars().enumerate() {
                self.put(row, i as f32 * WIDTH, WIDTH, Code::Char(c), &[]);
            }
        }
        self.put(0, SIDE, COLUMNS - SIDE, Code::Delete, &[]);
        self.put(1, SIDE, COLUMNS - SIDE, Code::Char(sign), hold);
        self.put(2, SIDE, COLUMNS - SIDE, Code::Letters, &[]);
        self.put(3, SIDE, COLUMNS - SIDE, Code::Enter, &[]);
    }
}

/// 맨 아랫줄의 첫 키. 글자 판과 기호 판을 오간다.
fn first(layer: Layer, kind: Kind) -> Code {
    match layer {
        Layer::Letters(_) if kind.numeric() => Code::Layer(Layer::Pad),
        Layer::Letters(_) => Code::Layer(Layer::Symbols),
        _ => Code::Letters,
    }
}

/// 입력란에 맞춘 쉼표 자리의 글자와, 마침표를 길게 누르면 고를 수 있는 글.
fn marks(kind: Kind) -> (char, &'static [&'static str]) {
    const STOPS: &[&str] = &["?", "!", "…", "~", ":"];
    const DOMAINS: &[&str] = &[".com", ".co.kr", ".net", ".org", ",", "_"];
    match kind {
        Kind::Email => ('@', DOMAINS),
        Kind::Url => ('/', DOMAINS),
        _ => (',', STOPS),
    }
}

/// 쉼표 자리를 길게 누르면 고를 수 있는 글. 이메일과 주소의 글자에는 두지 않는다.
fn hold_extra(c: char) -> &'static [&'static str] {
    if c == ',' { hold(c) } else { &[] }
}

/// shift를 누르고 적는 글자. 바뀌지 않는 글자는 그대로다.
pub fn shifted(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        // ß처럼 대문자가 여러 글자인 것은 그대로 둔다.
        (Some(upper), None) if upper != c => upper,
        _ => hangul::doubled(c),
    }
}

/// 숫자 줄이 있을 때, 맨 위의 글자를 길게 누르면 고를 수 있는 글. 기호 판의 같은 자리에 있는 기호가 먼저다.
/// 삼성 키보드처럼 한글의 된소리와 `ㅒ`, `ㅖ`가 있는 키는 그것이 먼저이고 기호가 다음이다.
fn hold_top(c: char) -> &'static [&'static str] {
    match c {
        'q' => &["+"],
        'w' => &["×"],
        'e' => &["÷", "é", "è", "ê", "ë", "ē"],
        'r' => &["="],
        't' => &["/"],
        'y' => &["_", "ý", "ÿ"],
        'u' => &["<", "ú", "ù", "û", "ü"],
        'i' => &[">", "í", "ì", "î", "ï"],
        'o' => &["[", "ó", "ò", "ô", "ö", "õ", "ø", "œ"],
        'p' => &["]"],
        'ㅂ' => &["ㅃ", "+"],
        'ㅈ' => &["ㅉ", "×"],
        'ㄷ' => &["ㄸ", "÷"],
        'ㄱ' => &["ㄲ", "="],
        'ㅅ' => &["ㅆ", "/"],
        'ㅛ' => &["_"],
        'ㅕ' => &["<"],
        'ㅑ' => &[">"],
        'ㅐ' => &["ㅒ", "["],
        'ㅔ' => &["ㅖ", "]"],
        _ => &[],
    }
}

/// 글자를 길게 누르면 고를 수 있는 글. 두벌식과 QWERTY에서 같은 자리에는 같은 숫자와 기호를, 기호 판의 같은 자리에 있는 것으로 둔다.
fn hold(c: char) -> &'static [&'static str] {
    match c {
        'q' => &["1"],
        'w' => &["2"],
        'e' => &["3", "é", "è", "ê", "ë", "ē"],
        'r' => &["4"],
        't' => &["5"],
        'y' => &["6", "ý", "ÿ"],
        'u' => &["7", "ú", "ù", "û", "ü"],
        'i' => &["8", "í", "ì", "î", "ï"],
        'o' => &["9", "ó", "ò", "ô", "ö", "õ", "ø", "œ"],
        'p' => &["0"],
        'a' => &["!", "á", "à", "â", "ä", "ã", "å", "æ"],
        's' => &["@", "ß", "ś", "š"],
        'd' => &["#"],
        'f' => &["$"],
        'g' => &["%"],
        'h' => &["&"],
        'j' => &["*"],
        'k' => &["("],
        'l' => &[")", "ł"],
        'z' => &["-", "ž", "ź", "ż"],
        'x' => &["'"],
        'c' => &["\"", "ç", "ć", "č"],
        'v' => &[":"],
        'b' => &[";"],
        'n' => &[",", "ñ", "ń"],
        'm' => &["?"],
        'ㅂ' => &["1", "ㅃ"],
        'ㅈ' => &["2", "ㅉ"],
        'ㄷ' => &["3", "ㄸ"],
        'ㄱ' => &["4", "ㄲ"],
        'ㅅ' => &["5", "ㅆ"],
        'ㅛ' => &["6"],
        'ㅕ' => &["7"],
        'ㅑ' => &["8"],
        'ㅐ' => &["9", "ㅒ"],
        'ㅔ' => &["0", "ㅖ"],
        'ㅁ' => &["!"],
        'ㄴ' => &["@"],
        'ㅇ' => &["#"],
        'ㄹ' => &["₩"],
        'ㅎ' => &["%"],
        'ㅗ' => &["&"],
        'ㅓ' => &["*"],
        'ㅏ' => &["("],
        'ㅣ' => &[")"],
        'ㅋ' => &["-"],
        'ㅌ' => &["'"],
        'ㅊ' => &["\""],
        'ㅍ' => &[":"],
        'ㅠ' => &[";"],
        'ㅜ' => &[","],
        'ㅡ' => &["?"],
        ',' => &["!"],
        '-' => &["_", "~"],
        '+' => &["="],
        '/' => &["\\"],
        '(' => &["[", "{", "<"],
        ')' => &["]", "}", ">"],
        '₩' => &["$", "€", "¥", "£"],
        '$' => &["₩", "€", "¥", "£"],
        '"' => &["“", "”"],
        '\'' => &["‘", "’"],
        '*' => &["※", "★"],
        // 숫자 줄이 없으면 둘째 기호 판에 ™의 자리가 없다.
        '®' => &["™"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 8] =
        [Kind::Text, Kind::Email, Kind::Url, Kind::Password, Kind::Pin, Kind::Number, Kind::Phone, Kind::Date];

    fn boards() -> impl Iterator<Item = Board> {
        let layers = [
            Layer::Letters(Language::Hangul),
            Layer::Letters(Language::Latin),
            Layer::Symbols,
            Layer::More,
            Layer::Pad,
            Layer::Emoji,
            Layer::Voice,
        ];
        layers
            .into_iter()
            .flat_map(|layer| {
                KINDS.into_iter().flat_map(move |kind| [false, true].map(|numbers| Board::new(layer, kind, numbers)))
            })
            .chain(KINDS.into_iter().map(Board::cheonjiin))
    }

    #[test]
    fn keys_stay_inside_and_never_overlap() {
        for board in boards() {
            let keys = board.keys();
            for (i, key) in keys.iter().enumerate() {
                let Rect { x, y, w, h } = key.rect;
                assert!(x >= 0.0 && y >= 0.0 && x + w <= 1.0001 && y + h <= 1.0001, "{:?} {key:?}", board.layer);
                for other in &keys[..i] {
                    let o = other.rect;
                    let apart = x + w <= o.x + 1e-4 || o.x + o.w <= x + 1e-4 || y + h <= o.y + 1e-4;
                    assert!(apart || o.y + o.h <= y + 1e-4, "{key:?} {other:?}");
                    // 아랫줄의 쉼표, `/`, `@`는 글자 판과 같은 자리에 두므로 기호 판의 위의 줄에도 있을 수 있다.
                    let bottom = (key.rect.y - board.top(board.rows - 1)).abs() < 1e-4;
                    assert!(key.code != other.code || bottom && matches!(key.code, Code::Char(_)), "{key:?}");
                }
            }
        }
    }

    #[test]
    fn every_point_finds_the_nearest_key() {
        for board in boards().filter(|board| !matches!(board.layer, Layer::Emoji | Layer::Voice)) {
            for i in 0..=60 {
                for j in 0..=40 {
                    let (x, y) = (i as f32 / 60.0, j as f32 / 40.0);
                    let key = board.at(x, y).unwrap();
                    let Rect { x: left, y: top, w, h } = key.rect;
                    assert!(top - 1e-6 <= y && y <= top + h + 1e-6, "({x}, {y}) {key:?}");
                    let gap = |left: f32, w: f32| (left - x).max(x - left - w);
                    let row = board.keys().iter().filter(|other| other.rect.y == top);
                    assert!(row.map(|k| gap(k.rect.x, k.rect.w)).all(|other| gap(left, w) <= other), "({x}, {y})");
                }
            }
            for key in board.keys() {
                let (x, y) = key.rect.center();
                assert_eq!(board.at(x, y), Some(key));
            }
        }
    }

    #[test]
    fn the_margins_belong_to_the_outer_letters() {
        let board = Board::new(Layer::Letters(Language::Latin), Kind::Text, false);
        assert_eq!(board.at(0.0, 0.37).unwrap().code, Code::Char('a'));
        assert_eq!(board.at(1.0, 0.37).unwrap().code, Code::Char('l'));
        // 판의 밖으로 나간 손가락도 가장 가까운 키를 누른다.
        assert_eq!(board.at(-0.2, -0.3).unwrap().code, Code::Char('q'));
    }

    #[test]
    fn the_emoji_list_is_left_to_the_view() {
        let board = Board::new(Layer::Emoji, Kind::Text, false);
        assert_eq!(board.at(0.5, 0.4), None);
        assert_eq!(board.at(0.95, 0.9).unwrap().code, Code::Delete);
        let board = Board::new(Layer::Voice, Kind::Text, true);
        // 숫자 줄만큼 높아진 것은 마이크 버튼의 자리가 되고, 키가 있는 두 줄은 글자 판과 같은 자리에 있다.
        assert_eq!((board.rows, board.at(0.5, 0.58)), (4, None));
        assert_eq!(board.at(0.95, 0.6).unwrap().code, Code::Delete);
    }

    #[test]
    fn each_kind_of_field_has_its_keys() {
        let has = |layer, kind, c| Board::new(layer, kind, false).find(Code::Char(c)).is_some();
        let latin = Layer::Letters(Language::Latin);
        assert!(has(latin, Kind::Email, '@') && !has(latin, Kind::Text, '@'));
        assert!(has(latin, Kind::Url, '/'));
        assert!(has(Layer::Pad, Kind::Phone, '#') && has(Layer::Pad, Kind::Date, ':'));
        assert!(has(Layer::Pad, Kind::Number, '.'));
        let numbers = Board::new(latin, Kind::Password, true);
        assert_eq!((numbers.rows, numbers.find(Code::Char('7')).unwrap().rect.y), (5, 0.0));
    }

    #[test]
    fn symbols_stay_where_the_letters_are() {
        let latin = Layer::Letters(Language::Latin);
        for kind in KINDS {
            for numbers in [false, true] {
                let letters =
                    [Board::new(latin, kind, numbers), Board::new(Layer::Letters(Language::Hangul), kind, numbers)];
                for symbols in [Layer::Symbols, Layer::More].map(|layer| Board::new(layer, kind, numbers)) {
                    assert_eq!(symbols.rows, letters[0].rows);
                    // 아랫줄의 키는 하는 일이 달라도 같은 자리에 있다.
                    for code in [Code::Language, Code::Enter, Code::Char('.'), Code::Delete] {
                        assert_eq!(symbols.find(code).unwrap().rect, letters[0].find(code).unwrap().rect, "{code:?}");
                    }
                    // 글을 적는 것은 같은 글자다.
                    let bottom = |board: &Board| {
                        let y = board.top(board.rows - 1);
                        let keys = board.keys().iter().filter(|key| (key.rect.y - y).abs() < 1e-4);
                        keys.filter(|key| matches!(key.code, Code::Char(_))).copied().collect::<Vec<_>>()
                    };
                    assert_eq!(bottom(&symbols), bottom(&letters[0]));
                    let space = symbols.find(Code::Space).unwrap().rect;
                    assert_eq!(space.x, letters[0].find(Code::Space).unwrap().rect.x);
                    assert_eq!(symbols.find(Code::Domain).is_some(), kind == Kind::Url);
                }
                // 글자 키를 길게 눌러 고르는 첫 번째 기호는 기호 판의 같은 줄에 같은 순서로 있다. 가운데 줄은 글자가 하나 적어 `^`가 없다.
                for letters in &letters {
                    let symbols = Board::new(Layer::Symbols, kind, numbers);
                    let symbols = if letters.layer == latin { symbols.with_dollar() } else { symbols };
                    let row = |board: &Board, at: usize| {
                        let y = board.top(at);
                        let keys = board.keys().iter().filter(|key| (key.rect.y - y).abs() < 1e-4);
                        keys.filter(|key| matches!(key.code, Code::Char(_))).copied().collect::<Vec<_>>()
                    };
                    for at in 0..letters.rows - 1 {
                        let jamo = |text: &str| text.chars().all(hangul::is_jamo);
                        let hints: String = row(letters, at)
                            .iter()
                            .filter_map(|key| key.hold.iter().find(|text| !jamo(text)).copied())
                            .collect();
                        let faces: String = row(&symbols, at)
                            .iter()
                            .filter_map(|key| if let Code::Char(c) = key.code { Some(c) } else { None })
                            .collect();
                        if hints.is_empty() {
                            assert_eq!(faces, DIGITS);
                        } else {
                            let middle = at == letters.rows - 3;
                            assert_eq!(hints, if middle { faces.replace('^', "") } else { faces }, "{at} {numbers}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_rows_are_where_samsung_has_them() {
        // Galaxy S25에서 삼성 키보드의 줄마다 가운데가 화면 아래의 막대에서 떨어진 거리(dp). 숫자 줄부터 아래로.
        const SAMSUNG: [f32; 5] = [236.5, 187.8, 135.7, 83.4, 31.2];
        // 판의 아래에 두는 여백(dp).
        const BELOW: f32 = 5.0;
        let layers = [Layer::Letters(Language::Hangul), Layer::Letters(Language::Latin), Layer::Symbols, Layer::More];
        for layer in layers {
            for numbers in [false, true] {
                let (board, height) = (Board::new(layer, Kind::Text, numbers), Board::height(numbers));
                let rows = &SAMSUNG[usize::from(!numbers)..];
                assert_eq!(board.rows, rows.len());
                for (row, &expected) in rows.iter().enumerate() {
                    let middle = board.top(row) + board.heights[row] / 2.0;
                    let from_below = (1.0 - middle) * height + BELOW;
                    assert!((from_below - expected).abs() < 1.0, "{layer:?} {row}: {from_below} {expected}");
                }
            }
        }
    }

    #[test]
    fn the_ends_of_the_emoji_row_match_the_letters() {
        for numbers in [false, true] {
            let rect = |layer, code| Board::new(layer, Kind::Text, numbers).find(code).unwrap().rect;
            let letters = Layer::Letters(Language::Hangul);
            for (emoji, letter) in [(Code::Letters, Code::Layer(Layer::Symbols)), (Code::Delete, Code::Enter)] {
                let (emoji, letter) = (rect(Layer::Emoji, emoji), rect(letters, letter));
                let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
                assert!(near(emoji.x, letter.x) && near(emoji.w, letter.w), "{emoji:?} {letter:?}");
                assert!(near(emoji.y, letter.y) && near(emoji.h, letter.h), "{emoji:?} {letter:?}");
            }
        }
    }

    #[test]
    fn the_last_row_does_not_move_between_boards() {
        for numbers in [false, true] {
            let last = |layer| {
                let board = Board::new(layer, Kind::Text, numbers);
                (board.top(board.rows - 1), board.heights[board.rows - 1])
            };
            let letters = last(Layer::Letters(Language::Hangul));
            for layer in [Layer::Symbols, Layer::More, Layer::Voice, Layer::Emoji] {
                let (top, height) = last(layer);
                assert!((top - letters.0).abs() < 1e-4 && (height - letters.1).abs() < 1e-4, "{layer:?} {numbers}");
            }
            let voice = Board::new(Layer::Voice, Kind::Text, numbers);
            assert!((voice.top(2) - (1.0 - 2.0 * letters.1)).abs() < 1e-4);
        }
    }

    #[test]
    fn the_space_bar_is_where_samsung_has_it() {
        let layers = [Layer::Letters(Language::Hangul), Layer::Letters(Language::Latin), Layer::Symbols, Layer::More];
        for (kind, numbers) in KINDS.into_iter().flat_map(|kind| [(kind, false), (kind, true)]) {
            for board in layers.map(|layer| Board::new(layer, kind, numbers)) {
                let edges = |code| {
                    let rect = board.find(code).unwrap().rect;
                    [rect.x, rect.x + rect.w].map(|x| (x * COLUMNS * 100.0).round() / 100.0)
                };
                let extra = match kind {
                    Kind::Email => '@',
                    Kind::Url => '/',
                    _ => ',',
                };
                let right = if board.find(Code::Domain).is_some() { 6.5 } else { 7.75 };
                assert_eq!(edges(Code::Space), [3.25, right], "{kind:?} {:?}", board.layer);
                assert_eq!(edges(Code::Language), [1.25, 2.25]);
                assert_eq!((edges(Code::Char('.')), edges(Code::Enter)), ([7.75, 8.75], [8.75, 10.0]));
                // 왼쪽에는 판을 바꾸는 키와 한/영, 글자 하나만 있다. 받아쓰기를 시작하는 버튼은 위의 줄에 있다.
                let y = board.find(Code::Space).unwrap().rect.y;
                let before = board.keys().iter().filter(|key| key.rect.y == y && key.rect.x * COLUMNS < 3.25);
                let chars: Vec<Code> = before.map(|key| key.code).skip(2).collect();
                assert_eq!(chars, [Code::Char(extra)]);
                assert_eq!(board.find(Code::Voice), None);
            }
        }
    }

    #[test]
    fn holding_the_comma_gives_an_exclamation_mark() {
        let held = |board: &Board, c| board.find(Code::Char(c)).map(|key| key.hold);
        for (layer, numbers) in [Language::Hangul, Language::Latin]
            .map(Layer::Letters)
            .into_iter()
            .flat_map(|layer| [(layer, false), (layer, true)])
        {
            let text = wides().map(|wide| Board::wide(layer, Kind::Text, numbers, wide));
            for board in text.iter().chain([&Board::new(layer, Kind::Text, numbers)]) {
                assert_eq!(held(board, ','), Some(&["!"][..]));
                assert_eq!(held(board, '.').and_then(|hold| hold.first()), Some(&"?"));
            }
            for (kind, c) in [(Kind::Email, '@'), (Kind::Url, '/')] {
                assert_eq!(held(&Board::new(layer, kind, numbers), c), Some(&[][..]));
            }
        }
    }

    #[test]
    fn no_symbol_is_lost() {
        // ™는 숫자 줄이 없을 때 ®에 작게 적힌다. 나머지는 모두 키가 있다.
        const BEFORE: &str = "1234567890@#₩%&-+()/*\"':;!?~`|•√π÷×§°$€¥£_^={}\\[]<>©®™,.";
        for kind in KINDS {
            for numbers in [false, true] {
                for dollar in [false, true] {
                    let boards = [Layer::Symbols, Layer::More].map(|layer| Board::new(layer, kind, numbers));
                    let boards = boards.map(|board| if dollar { board.with_dollar() } else { board });
                    for c in BEFORE.chars() {
                        let shown = |key: &Key| {
                            key.code == Code::Char(c) || key.hold.first().is_some_and(|hint| *hint == c.to_string())
                        };
                        let found = boards.iter().any(|board| board.keys().iter().any(shown));
                        assert!(found, "{c} {kind:?} {numbers}");
                    }
                    let first = if dollar { '$' } else { '₩' };
                    assert!(boards[0].find(Code::Char(first)).is_some());
                }
            }
        }
    }

    #[test]
    fn printable_ascii_can_all_be_typed() {
        let mut found = String::from(" ");
        for board in boards() {
            for key in board.keys() {
                if let Code::Char(c) = key.code {
                    found.extend([c, shifted(c)]);
                }
            }
        }
        for c in ' '..='~' {
            assert!(found.contains(c), "{c}");
        }
    }

    #[test]
    fn shift_changes_letters_only() {
        assert_eq!(
            ['q', 'é', 'ß', 'ㄱ', 'ㅐ', 'ㅏ', '1', 'œ'].map(shifted),
            ['Q', 'É', 'ß', 'ㄲ', 'ㅒ', 'ㅏ', '1', 'Œ']
        );
    }

    const LETTERS: [Layer; 4] =
        [Layer::Letters(Language::Hangul), Layer::Letters(Language::Latin), Layer::Symbols, Layer::More];

    /// 8.8인치의 세로, 12.4인치의 세로와 가로에 나눠 놓은 것.
    fn splits() -> [Wide; 3] {
        [(634.0, false), (818.0, false), (1312.0, true)].map(|(room, landscape)| Wide::new(room, landscape, true).0)
    }

    /// 나누지 않은 것까지.
    fn wides() -> [Wide; 4] {
        let [small, tall, landscape] = splits();
        [small, tall, landscape, Wide::new(818.0, false, false).0]
    }

    fn wide_boards() -> impl Iterator<Item = Board> {
        wides().into_iter().flat_map(|wide| {
            KINDS.into_iter().flat_map(move |kind| {
                let boards = LETTERS
                    .into_iter()
                    .chain([Layer::Pad, Layer::Control])
                    .flat_map(move |layer| [false, true].map(|numbers| Board::wide(layer, kind, numbers, wide)));
                boards.chain(wide.split.then(|| Board::split_cheonjiin(kind, wide)))
            })
        })
    }

    #[test]
    fn wide_keys_stay_inside_and_never_overlap() {
        for board in wide_boards() {
            for (i, key) in board.keys().iter().enumerate() {
                let Rect { x, y, w, h } = key.rect;
                assert!(x >= -1e-4 && y >= 0.0 && x + w <= 1.0001 && y + h <= 1.0001, "{:?} {key:?}", board.layer);
                for other in &board.keys()[..i] {
                    let o = other.rect;
                    let apart = x + w <= o.x + 1e-4 || o.x + o.w <= x + 1e-4 || y + h <= o.y + 1e-4;
                    assert!(apart || o.y + o.h <= y + 1e-4, "{:?} {key:?} {other:?}", board.layer);
                }
                let (x, y) = key.rect.center();
                assert_eq!(board.at(x, y), Some(key));
            }
        }
    }

    #[test]
    fn nothing_is_pressed_between_the_halves() {
        for board in wide_boards().filter(|board| board.split) {
            for (i, j) in (0..=400).flat_map(|i| (0..=20).map(move |j| (i, j))) {
                let (x, y) = (i as f32 / 400.0, (j as f32 + 0.4) / 21.0);
                let gap = |key: &Key| (key.rect.x - x).max(x - key.rect.x - key.rect.w) * board.columns;
                // 두 줄의 경계에서는 어느 줄의 키든 괜찮다.
                let row = |key: &&Key| key.rect.y + 1e-3 < y && y < key.rect.y + key.rect.h - 1e-3;
                let nearest = board.keys().iter().filter(row).map(gap).fold(f32::MAX, f32::min);
                match board.at(x, y) {
                    // 화면의 왼쪽 끝에서 첫 글자까지는 빈 곳이 아니다.
                    Some(key) if x < key.rect.x && key.rect.x * board.columns < 1.5 => {}
                    Some(key) => {
                        assert!(gap(key) <= nearest.max(0.0) + 1e-3 && gap(key) <= NEAR + 1e-3, "({x}, {y}) {key:?}")
                    }
                    None => assert!(nearest > NEAR - 1e-3, "({x}, {y}) {nearest}"),
                }
            }
        }
        let latin = Board::wide(Layer::Letters(Language::Latin), Kind::Text, true, splits()[1]);
        assert!((0..5).all(|row| latin.at(0.5, latin.top(row) + 0.01).is_none()));
        // 화면의 왼쪽 끝을 스친 손가락은 첫 글자를 누른다.
        assert_eq!(latin.at(0.0, latin.top(2) + 0.05).unwrap().code, Code::Char('a'));
        assert_eq!(latin.at(-0.1, -0.1).unwrap().code, Code::Char('1'));
    }

    #[test]
    fn a_wide_board_keeps_every_key_and_its_order() {
        for (layer, kind, numbers) in LETTERS
            .into_iter()
            .flat_map(|layer| KINDS.into_iter().flat_map(move |kind| [(layer, kind, false), (layer, kind, true)]))
        {
            let whole = Board::new(layer, kind, numbers);
            for split in wides().map(|wide| Board::wide(layer, kind, numbers, wide)) {
                assert_eq!(split.rows, whole.rows);
                for key in whole.keys() {
                    let there = split.keys().iter().find(|other| other.code == key.code && other.hold == key.hold);
                    assert!(there.is_some(), "{layer:?} {kind:?} {key:?}");
                }
                // 글자의 줄마다 왼쪽에서 오른쪽으로 읽으면 휴대폰의 판과 차례가 같다.
                for row in 0..whole.rows - 1 {
                    let read = |board: &Board| {
                        let mut keys: Vec<&Key> =
                            board.keys().iter().filter(|key| (key.rect.y - board.top(row)).abs() < 1e-4).collect();
                        keys.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
                        let codes =
                            keys.iter().filter_map(|key| if let Code::Char(c) = key.code { Some(c) } else { None });
                        codes.collect::<Vec<char>>()
                    };
                    let (split, whole) = (read(&split), read(&whole));
                    assert_eq!(split[..whole.len()], whole, "{layer:?} {kind:?} {row}");
                }
            }
        }
    }

    #[test]
    fn wide_boards_share_the_places_of_their_keys() {
        for (split, kind, numbers) in wides()
            .into_iter()
            .flat_map(|split| KINDS.into_iter().flat_map(move |kind| [(split, kind, false), (split, kind, true)]))
        {
            let boards = LETTERS.map(|layer| Board::wide(layer, kind, numbers, split));
            for code in [Code::Delete, Code::Enter, Code::Language, Code::Left, Code::Right] {
                // 나누지 않은 기호 판은 가운데 줄에 기호가 하나 더 있어 엔터가 그만큼 좁다.
                let end = |rect: Rect| (rect.x + rect.w, if code == Code::Enter { 0.0 } else { rect.x });
                let places = boards.each_ref().map(|board| end(board.find(code).unwrap().rect));
                let near = |a: (f32, f32)| (a.0 - places[0].0).abs() < 1e-4 && (a.1 - places[0].1).abs() < 1e-4;
                assert!(places.into_iter().all(near), "{code:?}");
            }
            for board in &boards {
                let count = |code| board.keys().iter().filter(|key| key.code == code).count();
                let side = match board.layer {
                    Layer::Letters(_) => Code::Shift,
                    Layer::Symbols => Code::Layer(Layer::More),
                    _ => Code::Layer(Layer::Symbols),
                };
                assert_eq!((count(Code::Space), count(side)), (1 + usize::from(split.split), 2), "{:?}", board.layer);
            }
        }
    }

    /// 널리 쓰이는 자판을 12.4인치 태블릿에서 잰 키의 가운데(화면의 왼쪽에서 잰 dp)와 견준다. 손에 익은 자리를 눌러도 같은 글자가 들어간다.
    #[test]
    fn split_keys_are_where_hands_expect_them() {
        type Places<'a> = [(Code, usize, f32); 23];
        let hangul = |c| Code::Char(c);
        // 세로와 가로. 코드와, 같은 키가 여럿이면 왼쪽에서 몇 번째인지.
        let tall: Places = [
            (hangul('1'), 0, 38.9),
            (hangul('5'), 0, 265.9),
            (hangul('6'), 0, 502.4),
            (Code::DeleteNext, 0, 785.7),
            (hangul('ㅂ'), 0, 67.1),
            (hangul('ㅛ'), 0, 502.4),
            (Code::Delete, 0, 785.7),
            (hangul('ㅁ'), 0, 95.4),
            (hangul('ㅗ'), 0, 530.7),
            (Code::Enter, 0, 771.6),
            (Code::Shift, 0, 53.0),
            (hangul('ㅋ'), 0, 123.6),
            (hangul('ㅍ'), 0, 293.9),
            (hangul('ㅠ'), 0, 502.4),
            (hangul('.'), 0, 729.2),
            (Code::Shift, 1, 785.7),
            (Code::Layer(Layer::Control), 0, 38.9),
            (Code::Layer(Layer::Symbols), 0, 95.3),
            (Code::Space, 1, 559.1),
            (Code::Language, 0, 672.3),
            (Code::Left, 0, 729.2),
            (Code::Right, 0, 785.7),
            (hangul('ㅔ'), 0, 729.2),
        ];
        let landscape: [(Code, usize, f32); 12] = [
            (hangul('1'), 0, 90.2),
            (Code::DeleteNext, 0, 1227.6),
            (hangul('ㅂ'), 0, 118.4),
            (hangul('ㅁ'), 0, 146.7),
            (hangul('ㅗ'), 0, 973.0),
            (Code::Enter, 0, 1213.5),
            (Code::Shift, 0, 104.3),
            (hangul('ㅋ'), 0, 174.9),
            (hangul('ㅠ'), 0, 944.8),
            (Code::Layer(Layer::Control), 0, 90.2),
            (Code::Space, 1, 1001.2),
            (Code::Language, 0, 1114.7),
        ];
        for (width, turned, places) in [(824.0, false, &tall[..]), (1318.0, true, &landscape[..])] {
            // 화면은 판의 양옆에 3 dp를 먼저 비운다.
            let (wide, across) = Wide::new(width - 6.0, turned, true);
            let board = Board::wide(Layer::Letters(Language::Hangul), Kind::Text, true, wide);
            for &(code, nth, expected) in places {
                let mut keys: Vec<f32> =
                    board.keys().iter().filter(|key| key.code == code).map(|key| key.rect.center().0).collect();
                keys.sort_by(f32::total_cmp);
                let middle = (width - across) / 2.0 + keys[nth] * across;
                assert!((middle - expected).abs() < 2.0, "{code:?}: {middle} {expected}");
            }
        }
    }

    /// Ctrl을 누른 판에는 여섯 가지 일이 있고, 나머지 키는 자리가 그대로다.
    #[test]
    fn control_names_six_letters() {
        for (wide, numbers) in wides().into_iter().flat_map(|wide| [(wide, false), (wide, true)]) {
            let [latin, control] = [Layer::Letters(Language::Latin), Layer::Control]
                .map(|layer| Board::wide(layer, Kind::Text, numbers, wide));
            let rects = |board: &Board| board.keys().iter().map(|key| key.rect).collect::<Vec<_>>();
            assert_eq!(rects(&latin), rects(&control));
            for shortcut in Shortcut::ALL {
                let letter = latin.find(Code::Char(shortcut.letter())).unwrap();
                assert_eq!(control.find(Code::Shortcut(shortcut)).unwrap().rect, letter.rect);
            }
            assert!(control.keys().iter().all(|key| key.hold.is_empty()));
            let at = latin.find(Code::Layer(Layer::Control)).unwrap().rect;
            assert_eq!(control.find(Code::Letters).unwrap().rect, at);
        }
    }

    #[test]
    fn cheonjiin_has_digits_on_its_other_side() {
        for split in splits() {
            let board = Board::split_cheonjiin(Kind::Text, split);
            for c in DIGITS.chars().chain("?!,.:-/".chars()) {
                let there = |key: &&Key| key.code == Code::Char(c) && key.rect.x < 0.5;
                assert!(board.keys().iter().any(|key| there(&key)), "{c}");
            }
            for stroke in "ㅣㆍㅡㄱㄴㄷㅂㅅㅈㅇ".chars() {
                assert!(board.find(Code::Stroke(stroke)).unwrap().rect.x > 0.5, "{stroke}");
            }
            // 두 손 모두 지우고, 띄우고, 말할 수 있다.
            for code in [Code::Delete, Code::Space, Code::Voice] {
                let sides = board.keys().iter().filter(|key| key.code == code).map(|key| key.rect.x < 0.5);
                assert_eq!(sides.collect::<Vec<_>>().len(), 2, "{code:?}");
            }
        }
    }

    #[test]
    fn both_thumbs_reach_every_digit() {
        for (split, kind) in splits().into_iter().flat_map(|split| KINDS.map(|kind| (split, kind))) {
            let (whole, board) = (Board::new(Layer::Pad, kind, false), Board::wide(Layer::Pad, kind, false, split));
            assert_eq!(board.keys().len(), 2 * whole.keys().len());
            for key in whole.keys() {
                let mut twins = board.keys().iter().filter(|other| other.code == key.code && other.hold == key.hold);
                let (left, right) = (twins.next().unwrap().rect, twins.next().unwrap().rect);
                assert!(left.x + left.w < 0.5 && right.x > 0.5, "{key:?}");
                assert_eq!((left.y, left.h, right.y, right.h), (key.rect.y, key.rect.h, key.rect.y, key.rect.h));
            }
            // 가장 좁은 화면에서는 가운데의 빈 폭이 한 칸이라, 어디를 눌러도 가까운 키에 닿는다.
            assert_eq!(board.at(0.5, 0.5).is_none(), split.columns > Wide::LEAST);
        }
    }
}
