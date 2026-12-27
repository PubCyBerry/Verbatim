//! 판에 놓인 키와 자리.

use serde::{Deserialize, Serialize};

use super::{Kind, hangul};

/// 판에 놓을 수 있는 키의 수.
const MOST: usize = 48;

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
            Self::Qwerty => "쿼티",
            Self::Cheonjiin => "천지인",
        }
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

    fn blank(layer: Layer, number_row: bool) -> Self {
        let row = Self::letter_row(number_row);
        let heights = match layer {
            Layer::Letters(_) | Layer::Symbols | Layer::More if number_row => [1.0 - 4.0 * row, row, row, row, row],
            // 위쪽은 화면이 그린다. 키가 있는 줄은 글자 판의 아랫줄과 같은 자리에 둔다.
            Layer::Voice => [0.5 - row, 0.5 - row, row, row, 0.0],
            Layer::Emoji => [(1.0 - row) / 3.0, (1.0 - row) / 3.0, (1.0 - row) / 3.0, row, 0.0],
            _ => [0.25, 0.25, 0.25, 0.25, 0.0],
        };
        let rows = if heights[MOST_ROWS - 1] > 0.0 { MOST_ROWS } else { MOST_ROWS - 1 };
        Self { layer, narrow: false, rows, heights, keys: [BLANK; MOST], len: 0 }
    }

    /// 줄이 시작하는 자리. 판의 높이를 1로 본다.
    fn top(&self, row: usize) -> f32 {
        self.heights[..row].iter().sum()
    }

    /// `number_row`면 글자 판과 기호 판의 맨 위에 숫자 줄을 둔다.
    pub fn new(layer: Layer, kind: Kind, number_row: bool) -> Self {
        let mut board = Self::blank(layer, number_row);
        let extra = board.rows - 4;
        let (lines, side) = match layer {
            Layer::Letters(Language::Hangul) => (HANGUL, Code::Shift),
            Layer::Letters(Language::Latin) => (LATIN, Code::Shift),
            Layer::Symbols if number_row => (SYMBOLS, Code::Layer(Layer::More)),
            Layer::Symbols => ([DIGITS, SYMBOLS[1], SYMBOLS[2]], Code::Layer(Layer::More)),
            Layer::More => (if number_row { MORE } else { MORE_LOW }, Code::Layer(Layer::Symbols)),
            Layer::Pad => {
                board.pad(kind);
                return board;
            }
            Layer::Emoji => {
                board.put(3, 0.0, 1.5, Code::Letters, &[]);
                board.put(3, 1.5, 7.0, Code::Space, &[]);
                board.put(3, 8.5, 1.5, Code::Delete, &[]);
                return board;
            }
            Layer::Voice => {
                board.voice(kind);
                return board;
            }
        };
        if extra == 1 {
            board.chars(0, DIGITS, None);
        }
        board.chars(extra, lines[0], None);
        board.chars(extra + 1, lines[1], None);
        board.chars(extra + 2, lines[2], Some(side));
        if extra == 1 && matches!(layer, Layer::Letters(_)) {
            for key in &mut board.keys[..board.len] {
                if let Code::Char(c) = key.code
                    && !hold_top(c).is_empty()
                {
                    key.hold = hold_top(c);
                }
            }
        }
        board.bottom(extra + 3, kind);
        board
    }

    /// 한글 글자 판을 천지인으로 놓은 것.
    pub fn cheonjiin(kind: Kind, number_row: bool) -> Self {
        const WIDTH: f32 = 2.7;
        const SIDE: f32 = 3.0 * WIDTH;
        const REST: f32 = COLUMNS - SIDE;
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
        let extra = usize::from(number_row);
        let layer = Layer::Letters(Language::Hangul);
        let mut board = Self::blank(layer, number_row);
        if number_row {
            board.chars(0, DIGITS, None);
        }
        for (i, (key, hold)) in KEYS.into_iter().enumerate() {
            // ㅇ은 맨 아랫줄의 가운데에 있다.
            let (row, column) = if i == 9 { (3, 1) } else { (i / 3, i % 3) };
            board.put(extra + row, column as f32 * WIDTH, WIDTH, Code::Stroke(key), hold);
        }
        board.put(extra, SIDE, REST, Code::Delete, &[]);
        board.put(extra + 1, SIDE, REST, Code::Enter, &[]);
        board.put(extra + 2, SIDE, REST / 2.0, Code::Char('.'), &[",", "?", "!", "…", "~", ":"]);
        board.put(extra + 2, SIDE + REST / 2.0, REST / 2.0, Code::Voice, &[]);
        let first = Code::Layer(if kind.numeric() { Layer::Pad } else { Layer::Symbols });
        board.put(extra + 3, 0.0, WIDTH / 2.0, first, &[]);
        board.put(extra + 3, WIDTH / 2.0, WIDTH / 2.0, Code::Language, &[]);
        board.put(extra + 3, 2.0 * WIDTH, WIDTH, Code::Space, &[]);
        board.put(extra + 3, SIDE, REST, Code::Skip, &[]);
        board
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
        let Some(space) = keys.iter().find(|key| row(key) && key.code == Code::Space).map(|key| key.rect) else {
            return self;
        };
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
    /// 이모지 판과 음성 판에서 화면이 그리는 위쪽을 누르면 `None`이다.
    pub fn at(&self, x: f32, y: f32) -> Option<&Key> {
        let row = (1..self.rows).find(|&next| y < self.top(next)).unwrap_or(self.rows) - 1;
        let y = self.top(row) + self.heights[row] / 2.0;
        let gap = |key: &Key| (key.rect.x - x).max(x - key.rect.x - key.rect.w);
        let inside = |key: &&Key| key.rect.y < y && y < key.rect.y + key.rect.h;
        self.keys().iter().filter(inside).min_by(|a, b| gap(a).total_cmp(&gap(b)))
    }

    fn put(&mut self, row: usize, x: f32, w: f32, code: Code, hold: &'static [&'static str]) {
        let rect = Rect { x: x / COLUMNS, y: self.top(row), w: w / COLUMNS, h: self.heights[row] };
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
        const STOPS: &[&str] = &["?", "!", "…", "~", ":"];
        const DOMAINS: &[&str] = &[".com", ".co.kr", ".net", ".org", ",", "_"];
        let letters = matches!(self.layer, Layer::Letters(_));
        let first = match letters {
            true if kind.numeric() => Code::Layer(Layer::Pad),
            true => Code::Layer(Layer::Symbols),
            false => Code::Letters,
        };
        let extra = match kind {
            Kind::Email => '@',
            Kind::Url => '/',
            _ => ',',
        };
        let stops = if matches!(kind, Kind::Email | Kind::Url) { DOMAINS } else { STOPS };
        self.put(row, 0.0, 1.25, first, &[]);
        self.put(row, 1.25, 1.0, Code::Language, &[]);
        self.put(row, 2.25, 1.0, Code::Char(extra), &[]);
        // 주소를 적는 칸의 기호 판에서만 띄어쓰기의 오른쪽을 나눠 쓴다.
        let domain = if kind == Kind::Url && !letters { 1.25 } else { 0.0 };
        self.put(row, 3.25, 4.5 - domain, Code::Space, &[]);
        if domain > 0.0 {
            self.put(row, 7.75 - domain, domain, Code::Domain, &[]);
        }
        self.put(row, 7.75, 1.0, Code::Char('.'), stops);
        self.put(row, 8.75, 1.25, Code::Enter, &[]);
    }

    fn voice(&mut self, kind: Kind) {
        const WIDTH: f32 = 1.7;
        for (i, c) in ".,?!~".chars().enumerate() {
            let hold: &[&str] = if c == '.' { &["…", ":"] } else { &[] };
            self.put(2, i as f32 * WIDTH, WIDTH, Code::Char(c), hold);
        }
        self.put(2, 8.5, 1.5, Code::Delete, &[]);
        self.put(3, 0.0, 1.5, if kind.numeric() { Code::Layer(Layer::Pad) } else { Code::Letters }, &[]);
        self.put(3, 1.5, 7.0, Code::Space, &[]);
        self.put(3, 8.5, 1.5, Code::Enter, &[]);
    }

    /// 숫자판. 오른쪽 줄에는 지우기, 자주 쓰는 기호, 글자 판, 엔터를 둔다.
    fn pad(&mut self, kind: Kind) {
        const WIDTH: f32 = 2.7;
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
            .chain(KINDS.into_iter().flat_map(|kind| [false, true].map(|numbers| Board::cheonjiin(kind, numbers))))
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
}
