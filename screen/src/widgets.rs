//! 여러 페이지가 함께 쓰는 부품. 모양은 `docs/standards/design.md`의 "부품"을 따른다.
//!
//! 페이지는 [`Stack`]에 위에서부터 쌓는다. 스위치와 슬라이더처럼 스스로 움직이는 것의 지금 모습은 페이지가 갖고 있는 [`Living`]에
//! 남는다.

mod facts;
mod live;
mod rolling;
mod row;
#[cfg(test)]
mod tests;

use std::time::Duration;
use verbatim_core::tokens::{BAR, HAIR, ICON_L, S2, S3, S4, S5, S6, S10, TALL_BUTTON, TALL_ROW, TIGHT};

use verbatim_core::{
    paint::{Color, Face, Icon, Letters, Metrics, Painter, Pose, Rect, Style},
    say::terms,
    wrap::{self, wrap},
};

use crate::{
    item::{Act, Enter, Field, Id, Item, Keys, Look, Press, Role},
    page::{Line, Plan, Room},
};

pub use facts::{Fact, Facts};
pub use live::{Living, Slid, Slider, spinner};
pub use rolling::{Bars, Rolling};
pub use row::{Row, flip};

pub const BODY: Face = Face::new(Style::Body);
pub const LABEL: Face = Face::new(Style::Label);
pub const CAPTION: Face = Face::new(Style::Caption);

/// 값 칸의 값. 수가 바뀌어도 폭이 같다.
pub const NUMBER: Face = Face { even_digits: true, ..LABEL };

/// 누를 수 있는 것의 가장 작은 높이(dp).
pub use verbatim_core::tokens::REACH;

/// 목록의 줄을 눌렀을 때 드러나는 면이 글의 양옆으로 나가는 폭(dp).
pub const OUT: f32 = S3;

/// 내용의 끝에서 아래의 막대까지 비워 두는 높이(dp).
const ABOVE_DOCK: f32 = S10;

/// 한 줄로 쓴 글. `at`은 왼쪽 위다.
pub fn text(id: Id, text: &str, at: (f32, f32), face: Face, color: Color, room: &mut Room) -> Item {
    let (line, metrics) = (room.line(text, face), room.metrics(face));
    let all = 0..line.letters.units().len();
    let look = Look::paint(|painter| painter.glyphs(&line.letters, all, 0.0, metrics.baseline, face, color));
    Item::new(id, Rect::new(at.0, at.1, line.width, metrics.line), look).node(Role::Text, text)
}

/// 글을 맞추는 쪽.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Start,
    Center,
    End,
}

/// 폭에 맞춰 줄을 나눈 글.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    letters: Letters,
    lines: Vec<wrap::Line>,
    face: Face,
    metrics: Metrics,
}

impl Words {
    /// `text`에 줄바꿈 문자가 없어야 한다.
    pub fn new(text: &str, face: Face, width: f32, room: &mut Room) -> Self {
        let (whole, metrics) = (room.line(text, face), room.metrics(face));
        // 잰 폭을 그대로 넘겨받았을 때 더하고 뺀 오차로 줄이 나뉘지 않게 한다.
        let width = width + 0.5;
        let lines = if whole.width <= width {
            vec![wrap::Line { start: 0, end: whole.letters.units().len(), width: whole.width }]
        } else {
            let mut widths = Vec::new();
            room.ruler.widths(&whole.letters, face, &mut widths);
            wrap(text, &widths, width)
        };
        Self { letters: whole.letters, lines, face, metrics }
    }

    /// 줄을 나누지 않은 글.
    pub fn single(text: &str, face: Face, room: &mut Room) -> Self {
        Self::new(text, face, f32::INFINITY, room)
    }

    pub fn width(&self) -> f32 {
        self.lines.iter().map(|line| line.width).fold(0.0, f32::max)
    }

    pub fn height(&self) -> f32 {
        self.metrics.line * self.lines.len() as f32
    }

    /// 왼쪽 위가 `at`이고 폭이 `width`인 자리에 그린다.
    pub fn draw(&self, painter: &mut dyn Painter, at: (f32, f32), width: f32, side: Side, color: Color) {
        for (i, line) in self.lines.iter().enumerate() {
            let left = match side {
                Side::Start => 0.0,
                Side::Center => (width - line.width) / 2.0,
                Side::End => width - line.width,
            };
            let baseline = at.1 + self.metrics.line * i as f32 + self.metrics.baseline;
            painter.glyphs(&self.letters, line.start..line.end, at.0 + left, baseline, self.face, color);
        }
    }
}

/// 한 줄로 쓴 글. `width`보다 길면 끝을 자르고 말줄임표를 붙인다.
pub fn shortened(text: &str, face: Face, width: f32, room: &mut Room) -> Line {
    let whole = room.line(text, face);
    if whole.width <= width {
        return whole;
    }
    let mut widths = Vec::new();
    room.ruler.widths(&whole.letters, face, &mut widths);
    let space = width - room.line("…", face).width;
    let (mut unit, mut wide, mut end) = (0, 0.0, 0);
    for (at, letter) in text.char_indices() {
        // 한 덩어리로 그리는 글자는 첫 글자에만 폭이 있다. 그 가운데에서 자르지 않는다.
        if widths[unit] > 0.0 {
            end = at;
        }
        wide += widths[unit..unit + letter.len_utf16()].iter().sum::<f32>();
        if wide > space {
            break;
        }
        unit += letter.len_utf16();
    }
    room.line(&format!("{}…", text[..end].trim_end()), face)
}

/// 가장 긴 낱말의 폭. 이보다 좁으면 낱말의 가운데에서 줄이 나뉜다.
pub(crate) fn narrowest(text: &str, face: Face, room: &mut Room) -> f32 {
    text.split(|c: char| c.is_whitespace() && c != '\u{a0}').map(|word| room.line(word, face).width).fold(0.0, f32::max)
}

/// 버튼의 모양.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Normal,
    /// 화면에서 가장 중요한 동작 하나에만 쓴다.
    Primary,
    /// 바탕을 칠하지 않는다.
    Plain,
}

/// 글자가 있는 버튼.
#[derive(Clone, Debug)]
pub struct Button {
    id: Id,
    text: String,
    act: Act,
    kind: Kind,
    small: bool,
    /// 글의 양옆에 비우는 폭(dp).
    pad: f32,
    enabled: bool,
}

impl Button {
    pub fn new(id: Id, text: impl Into<String>, act: Act) -> Self {
        Self { id, text: text.into(), act, kind: Kind::Normal, small: false, pad: S5, enabled: true }
    }

    pub fn kind(self, kind: Kind) -> Self {
        Self { kind, ..self }
    }

    /// 줄 안에 두는 작은 버튼. 보이는 높이는 36 dp이고 눌리는 높이는 44 dp다.
    pub fn small(self) -> Self {
        Self { small: true, pad: S4, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    fn face(&self) -> Face {
        Face { strong: true, ..if self.small { LABEL } else { BODY } }
    }

    /// 글에 맞춘 폭과 보이는 높이. 글자가 커지면 높이도 늘어난다.
    pub fn size(&self, room: &mut Room) -> (f32, f32) {
        let (height, spare) = if self.small { (36.0, 8.0) } else { (48.0, 16.0) };
        let (line, metrics) = (room.line(&self.text, self.face()), room.metrics(self.face()));
        ((line.width + room.dp(self.pad) * 2.0).ceil(), room.dp(height).max(metrics.line + room.dp(spare)))
    }

    /// 폭이 `most`인 자리에 놓을 때의 폭과 보이는 높이. 오른쪽 끝이 자리의 끝과 조금만 다르면 어긋나 보이므로 끝까지 넓힌다.
    pub fn within(&self, most: f32, room: &mut Room) -> (f32, f32) {
        let own = self.size(room).0;
        let width = if own + room.dp(S2) > most { most } else { own };
        (width, self.height(width, room))
    }

    /// 폭이 `width`일 때의 글. 글자를 키워 한 줄에 들어가지 않으면 줄을 나눈다.
    fn words(&self, width: f32, room: &mut Room) -> Words {
        let pad = room.dp(self.pad);
        Words::new(&self.text, self.face(), width - pad * 2.0, room)
    }

    /// 폭이 `width`일 때 보이는 높이.
    pub fn height(&self, width: f32, room: &mut Room) -> f32 {
        let (one, line) = (self.size(room).1, room.metrics(self.face()).line);
        one + self.words(width, room).height() - line
    }

    /// 보이는 면의 왼쪽 위가 `at`에 오게 놓는다. `width`가 없으면 글에 맞춘다.
    pub fn place(self, at: (f32, f32), width: Option<f32>, room: &mut Room) -> Item {
        let (own, one) = self.size(room);
        let width = width.unwrap_or(own);
        let (words, height, colors) = (self.words(width, room), self.height(width, room), room.colors);
        let (back, ink) = match self.kind {
            Kind::Normal => (Some(colors.fill), colors.ink),
            Kind::Primary => (Some(colors.ink), colors.on_ink),
            Kind::Plain => (None, colors.ink),
        };
        let alpha = if self.enabled { 1.0 } else { 0.4 };
        // 버튼 전체를 흐리게 한 것과 같게 보이려면, 바탕과 밝기가 반대인 글은 흐리게 하지 않아야 한다.
        let ink = if self.kind == Kind::Primary { ink } else { ink.fade(alpha) };
        // 눌리는 곳은 위아래로 똑같이 넓힌다.
        let out = ((room.dp(REACH) - height) / 2.0).max(0.0).ceil();
        let look = Look::paint(|painter| {
            if let Some(back) = back {
                painter.fill(Rect::new(0.0, out, width, height), one / 2.0, back.fade(alpha));
            }
            let top = out + (height - words.height()) / 2.0;
            words.draw(painter, (0.0, top), width, Side::Center, ink);
        });
        let rect = Rect::new(at.0, at.1 - out, width, height + out * 2.0);
        let mut item = Item::new(self.id, rect, look).node(Role::Button, self.text);
        if self.enabled {
            item = item.act(self.act, Press::Small);
        } else if let Some(node) = &mut item.node {
            node.enabled = false;
        }
        item
    }
}

/// 나란히 놓은 두 버튼과 그 높이. `main`을 오른쪽에 둔다. 글이 반쪽에 한 줄로 들어가지 않으면 위아래로 놓고 `main`을 위에 둔다.
pub fn pair(leave: Button, main: Button, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
    let gap = room.dp(S2);
    let half = (width - gap) / 2.0;
    let beside = leave.size(room).0.max(main.size(room).0) <= half;
    let (wide, left) = if beside { (half, width - half) } else { (width, 0.0) };
    let (small, large) = (leave.height(wide, room), main.height(wide, room));
    let below = if beside { 0.0 } else { large + gap };
    let items = vec![leave.place((0.0, below), Some(wide), room), main.place((left, 0.0), Some(wide), room)];
    (items, (below + small).max(large))
}

/// 여럿 가운데 하나를 고르는 작은 버튼들과 그 높이. 폭에 다 들어가지 않으면 다음 줄로 넘긴다. 고르면 `Act::Own(kind, 차례)`를 한다.
pub fn pills(
    kind: &'static str,
    names: &[&str],
    chosen: usize,
    at: (f32, f32),
    width: f32,
    room: &mut Room,
) -> (Vec<Item>, f32) {
    let (gap, mut x, mut y, mut line) = (room.dp(S2), 0.0, 0.0, 0.0);
    let mut items = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let on = i == chosen;
        let button = Button::new(Id(kind, i as u64), *name, Act::Own(kind, i as u64)).small();
        // 사전의 넷이 폭 360의 휴대폰에서 한 줄에 들어간다.
        let button = Button { pad: S3, ..button }.kind(if on { Kind::Primary } else { Kind::Normal });
        let (wide, tall) = button.size(room);
        // 글이 짧아도 누를 수 있는 폭은 남긴다.
        let size = (wide.max(room.dp(REACH)), tall);
        if x > 0.0 && x + size.0 > width {
            (x, y) = (0.0, y + line + gap);
        }
        let mut item = button.place((at.0 + x, at.1 + y), Some(size.0), room);
        item.node.iter_mut().for_each(|node| (node.role, node.on) = (Role::Radio, Some(on)));
        // 골라 둔 것을 다시 누르면 아무 일도 하지 않는다.
        item.act = item.act.filter(|_| !on);
        items.push(item);
        (x, line) = (x + size.0 + gap, size.1);
    }
    (items, y + line)
}

/// 아이콘만 있는 버튼. `filled`면 바탕을 칠한다. `name`은 화면 낭독기가 읽는다.
pub fn icon_button(id: Id, icon: Icon, name: &str, at: (f32, f32), filled: bool, act: Act, room: &Room) -> Item {
    let (size, glyph, colors) = (room.dp(REACH), room.dp(ICON_L), room.colors);
    let look = Look::paint(|painter| {
        if filled {
            painter.fill(Rect::new(0.0, 0.0, size, size), size / 2.0, colors.surface);
        }
        painter.icon(icon, (size / 2.0, size / 2.0), glyph, 0.0, colors.ink);
    });
    Item::new(id, Rect::new(at.0, at.1, size, size), look).act(act, Press::Small).node(Role::Button, name)
}

/// 그림의 칠한 부분이 `right`에서 끝나는 그림의 가운데. 글과 면의 오른쪽 끝에 맞출 때 쓴다.
pub fn ending(icon: Icon, size: f32, right: f32) -> f32 {
    let ink = icon.ink();
    right - (ink.x + ink.w - Icon::BOX / 2.0) * size / Icon::BOX
}

/// 그림의 칠한 부분이 `left`에서 시작하는 그림의 가운데.
pub fn starting(icon: Icon, size: f32, left: f32) -> f32 {
    left + (Icon::BOX / 2.0 - icon.ink().x) * size / Icon::BOX
}

/// 양자화 수준이나 상태를 적는 작은 표지.
pub fn tag(id: Id, name: &str, on: bool, at: (f32, f32), room: &mut Room) -> Item {
    let (words, colors) = (Words::single(name, CAPTION, room), room.colors);
    let (pad_x, pad_y) = (room.dp(S2), room.dp(TIGHT));
    let (width, height) = (words.width() + pad_x * 2.0, words.height() + pad_y * 2.0);
    let (back, ink) = if on { (colors.accent_soft, colors.accent) } else { (colors.fill, colors.ink_2) };
    let look = Look::paint(|painter| {
        painter.fill(Rect::new(0.0, 0.0, width, height), height / 2.0, back);
        words.draw(painter, (pad_x, pad_y), words.width(), Side::Start, ink);
    });
    Item::new(id, Rect::new(at.0, at.1, width, height), look).node(Role::Text, name)
}

/// 누르면 다른 곳이 열리는 글. 보이는 글의 왼쪽 위가 `at`에 오고, 눌리는 곳은 위아래로 더 넓다.
pub fn link(id: Id, name: &str, at: (f32, f32), face: Face, act: Act, room: &mut Room) -> Item {
    let (words, accent) = (Words::single(name, face, room), room.colors.accent);
    let (width, height) = (words.width().max(room.dp(REACH)), words.height());
    let out = ((room.dp(REACH) - height) / 2.0).max(0.0).ceil();
    let look = Look::paint(|painter| words.draw(painter, (0.0, out), width, Side::Start, accent));
    let rect = Rect::new(at.0, at.1 - out, width, height + out * 2.0);
    Item::new(id, rect, look).act(act, Press::Small).node(Role::Link, name)
}

/// 글을 적는 칸.
/// 여러 줄을 적는 칸에 보이는 줄의 수.
const LINES: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
pub struct Input<'a> {
    /// 화면 낭독기가 읽는 이름.
    pub name: &'a str,
    /// 비어 있을 때 보이는 안내.
    pub hint: &'a str,
    pub value: &'a str,
    pub keys: Keys,
    /// 나타날 때 바로 키보드를 열지 여부.
    pub opens: bool,
    /// [`Field::private`]와 같다.
    pub private: bool,
}

impl Input<'_> {
    /// 바탕과 칸. 높이는 바탕의 `rect.h`다. `id`는 칸의 이름이고, 바탕의 이름은 `number`로 만든다.
    pub fn place(self, id: Id, number: u64, (left, top, width): (f32, f32, f32), room: &mut Room) -> [Item; 2] {
        let (metrics, pad, colors) = (room.metrics(BODY), room.dp(S4), room.colors);
        // 여러 줄을 적는 칸은 글이 위에서 시작한다.
        let lines = self.keys == Keys::Enter;
        let mut height = room.dp(TALL_BUTTON).max(metrics.line + room.dp(S4));
        if lines {
            // 가로 화면에서 키보드가 열리면 네 줄이 들어갈 자리가 없다. 창의 손잡이와 그 위를 빼고 남은 높이에 맞춘다.
            let free = room.height - room.insets[0] - room.insets[2] - room.dp(TALL_ROW);
            height = height.max((metrics.line * LINES + room.dp(S4)).min(free));
        }
        let radius = if lines { room.dp(S5) } else { height / 2.0 };
        let above = if lines { room.dp(S2) } else { (height - metrics.line) / 2.0 };
        let look = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, width, height), radius, colors.surface);
        });
        let back = Item::new(Id("field", number), Rect::new(left, top, width, height), look);
        let rect = Rect::new(left + pad, top, width - pad * 2.0, height);
        // 적고 있는 칸의 글은 시스템의 입력란이 그린다. 바로 열리는 칸은 배치한 뒤에 적는 칸이 된다.
        let editing = room.editing.map_or(self.opens, |editing| editing == id);
        let (shown, ink) = match self.value {
            "" => (self.hint, colors.ink_3),
            _ if editing => ("", colors.ink),
            value => (value, colors.ink),
        };
        let words: Vec<_> = if lines {
            shown.lines().map(|line| Words::new(line, BODY, rect.w, room)).collect()
        } else {
            vec![Words::single(shown, BODY, room)]
        };
        let look = if shown.is_empty() {
            Look::none()
        } else {
            // 칸보다 긴 글은 입력란처럼 칸의 끝에서 자른다.
            let inside = Rect::new(0.0, 0.0, rect.w, height);
            Look::paint(|painter| {
                painter.posed(Pose::default(), Some(inside), &mut |painter| {
                    let mut y = above;
                    for words in &words {
                        words.draw(painter, (0.0, y), rect.w, Side::Start, ink);
                        y += words.height();
                    }
                });
            })
        };
        let mut item = Item::new(id, rect, look).node(Role::Field, self.name);
        item.enter = Enter::None;
        let (text, name) = (self.value.to_owned(), self.name.to_owned());
        item.field = Some(Field {
            rect,
            text,
            name,
            face: BODY,
            keys: self.keys,
            private: self.private,
            above,
            opens: self.opens,
            waits: Duration::ZERO,
        });
        let item = item.on(back.id);
        [back, item]
    }
}

/// 여럿 가운데 하나를 고르는 줄. `detail`은 이름 아래에 적는 설명이고 없으면 비운다. `lined`면 아래에 선을 긋는다.
/// 눌린 면은 [`OUT`]만큼 양옆으로 나간다.
#[allow(clippy::too_many_arguments)]
pub fn choice(
    id: Id,
    name: &str,
    detail: &str,
    on: bool,
    lined: bool,
    (left, top, width): (f32, f32, f32),
    act: Act,
    room: &mut Room,
) -> Item {
    let (glyph, gap, out, colors) = (room.dp(S6), room.dp(S3), room.dp(OUT), room.colors);
    let words = Words::new(name, Face { strong: on, ..BODY }, width - glyph - gap, room);
    let below = (!detail.is_empty()).then(|| Words::new(detail, CAPTION, width - glyph - gap, room));
    let written = words.height() + below.as_ref().map_or(0.0, Words::height);
    let thin = room.dp(HAIR).max(1.0);
    let inner = room.dp(TALL_ROW).max(written + room.dp(S4) * 2.0);
    let height = inner + if lined { thin } else { 0.0 };
    let look = Look::paint(|painter| {
        let top = (inner - written) / 2.0;
        words.draw(painter, (out, top), width, Side::Start, colors.ink);
        if let Some(below) = &below {
            below.draw(painter, (out, top + words.height()), width, Side::Start, colors.ink_2);
        }
        if on {
            painter.icon(Icon::Check, (ending(Icon::Check, glyph, out + width), inner / 2.0), glyph, 0.0, colors.ink);
        }
        if lined {
            painter.fill(Rect::new(out, height - thin, width, thin), 0.0, colors.line);
        }
    });
    let rect = Rect::new(left - out, top, width + out * 2.0, height);
    let mut item = Item::new(id, rect, look).act(act, Press::Wide);
    let name = if detail.is_empty() { name.to_owned() } else { format!("{name}, {detail}") };
    item = item.node(Role::Radio, name);
    if let Some(node) = &mut item.node {
        node.on = Some(on);
    }
    item
}

/// 페이지의 내용을 위에서부터 쌓는다.
pub struct Stack {
    pub items: Vec<Item>,
    pub left: f32,
    pub width: f32,
    /// 다음 것이 놓일 높이.
    pub y: f32,
    /// 화면 낭독기가 읽는 페이지의 이름. 제목과 같다.
    name: String,
}

impl Stack {
    pub fn new(room: &mut Room) -> Self {
        let (left, width) = room.column();
        Self { items: Vec::new(), left, width, y: room.insets[0] + room.dp(S3), name: String::new() }
    }

    /// 넓으면 두 열을 놓을 수 있는 페이지.
    pub fn wide(room: &mut Room) -> Self {
        let (left, width) = room.columns();
        Self { left, width, ..Self::new(room) }
    }

    /// 내용이 여기까지면 화면에 다 보인다.
    pub fn bottom(room: &Room) -> f32 {
        room.height - room.insets[2] - room.dp(BAR + ABOVE_DOCK)
    }

    /// 창의 내용처럼 (0, 0)에서 시작하는 곳에 쌓는다.
    pub fn within(width: f32) -> Self {
        Self { items: Vec::new(), left: 0.0, width, y: 0.0, name: String::new() }
    }

    fn heading(&mut self, name: &str, left: f32, face: Face, room: &mut Room) {
        let (line, color) = (room.metrics(face).line, room.colors.ink);
        let words = Words::new(name, face, self.left + self.width - left, room);
        let above = ((room.dp(TALL_BUTTON) - line) / 2.0).max(0.0).round();
        let look = Look::paint(|painter| words.draw(painter, (0.0, 0.0), words.width(), Side::Start, color));
        let rect = Rect::new(left, self.y + above, words.width(), words.height());
        self.items.push(Item::new(Id::one("heading"), rect, look).node(Role::Heading, name));
        name.clone_into(&mut self.name);
        // 줄이 나뉘면 늘어난 만큼 아래로 넓어진다. 첫 줄의 자리는 같다.
        self.y += room.dp(TALL_BUTTON).max(line) + words.height() - line;
    }

    /// 탭의 제목.
    pub fn title(&mut self, name: &str, room: &mut Room) {
        // 옆에 놓는 버튼에 닿을 만큼 길면 하위 화면의 제목과 같은 크기로 줄인다.
        let space = self.width - room.dp(REACH + S3);
        let face = Face::new(Style::Title);
        let face = if room.line(name, face).width <= space { face } else { Face::new(Style::Head) };
        self.heading(name, self.left, face, room);
    }

    /// 하위 화면의 제목과 뒤로 가는 버튼.
    pub fn back(&mut self, name: &str, room: &mut Room) {
        let face = Face::new(Style::Head);
        let button = room.dp(REACH);
        let height = room.dp(TALL_BUTTON).max(room.metrics(face).line);
        // 목록이 옆에 있으면 돌아갈 곳이 없다. 목록의 큰 제목과 밑선을 맞춘다.
        if room.beside.is_some() {
            let base = |face: Face, room: &mut Room| room.metrics(face).baseline - room.metrics(face).line / 2.0;
            let down = (base(Face::new(Style::Title), room) - base(face, room)).round();
            self.y += down;
            self.heading(name, self.left, face, room);
            self.y -= down;
            return;
        }
        let at = (self.left, self.y + ((height - button) / 2.0).round());
        self.items.push(icon_button(Id::one("back"), Icon::Left, terms::back(), at, true, Act::Back, room));
        self.heading(name, at.0 + button + room.dp(S3), face, room);
    }

    /// 성격이 같은 줄을 묶은 것. `title`이 비어 있으면 제목 없이 묶고, 줄이 없으면 아무것도 놓지 않는다.
    pub fn group(&mut self, title: &str, rows: Vec<Row>, living: &mut Living, room: &mut Room) {
        // 묶음의 이름은 첫 줄의 번호로 만든다.
        let Some(number) = rows.first().map(Row::number) else { return };
        self.space(32.0, room);
        if !title.is_empty() {
            self.section(number, title, room);
            self.space(S2, room);
        }
        self.block(rows, living, room);
    }

    /// 묶음의 제목.
    pub fn section(&mut self, number: u64, title: &str, room: &mut Room) {
        self.words(Id("section", number), title, CAPTION, room.colors.ink_2, room);
        self.last_is_heading();
    }

    /// 방금 놓은 글을 화면 낭독기에 제목으로 알린다.
    pub fn last_is_heading(&mut self) {
        if let Some(node) = self.items.last_mut().and_then(|item| item.node.as_mut()) {
            node.role = Role::Heading;
        }
    }

    /// 제목과 위의 여백이 없는 묶음.
    pub fn block(&mut self, rows: Vec<Row>, living: &mut Living, room: &mut Room) {
        let Some(number) = rows.first().map(Row::number) else { return };
        let (top, mut lines, mut inside) = (self.y, Vec::new(), Vec::new());
        let mut above = true;
        for row in rows {
            // 고른 줄의 위아래에는 선을 긋지 않는다.
            let chosen = row.is_chosen(room);
            if !(above || chosen) {
                lines.push(self.y - top);
            }
            above = chosen;
            self.y += row.place((self.left, self.y), self.width, living, room, &mut inside);
        }
        let (size, colors) = ((self.width, self.y - top), room.colors);
        let (radius, pad, thin) = (room.dp(S5), room.dp(S4), room.dp(HAIR).max(1.0));
        let look = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, size.0, size.1), radius, colors.surface);
            for y in lines {
                painter.fill(Rect::new(pad, y, size.0 - pad * 2.0, thin), 0.0, colors.line);
            }
        });
        let mut back = Item::new(Id("group", number), Rect::new(self.left, top, size.0, size.1), look);
        back.enter = Enter::Fade;
        let face = back.id;
        self.items.push(back);
        self.items.extend(inside.into_iter().map(|item| item.on(face)));
    }

    /// 폭에 맞춰 줄을 나눈 글.
    pub fn words(&mut self, id: Id, text: &str, face: Face, color: Color, room: &mut Room) {
        let (words, width) = (Words::new(text, face, self.width, room), self.width);
        let look = Look::paint(|painter| words.draw(painter, (0.0, 0.0), width, Side::Start, color));
        let rect = Rect::new(self.left, self.y, width, words.height());
        self.items.push(Item::new(id, rect, look).node(Role::Text, text));
        self.y += words.height();
    }

    /// 목록이 비어 있을 때의 안내. `text`에 든 줄바꿈에서도 줄을 나눈다.
    pub fn empty(&mut self, text: &str, room: &mut Room) {
        self.y += (room.height * 0.28).round();
        let (pad, color) = (room.dp(S5), room.colors.ink_2);
        let width = self.width - pad * 2.0;
        let parts: Vec<_> = text.split('\n').map(|part| Words::new(part, BODY, width, room)).collect();
        let height = parts.iter().map(Words::height).sum();
        let look = Look::paint(|painter| {
            let mut y = 0.0;
            for words in &parts {
                words.draw(painter, (0.0, y), width, Side::Center, color);
                y += words.height();
            }
        });
        let rect = Rect::new(self.left + pad, self.y, width, height);
        let mut item = Item::new(Id::one("empty"), rect, look).node(Role::Text, text.replace('\n', " "));
        item.enter = Enter::Fade;
        self.items.push(item);
        self.y += height;
    }

    pub fn space(&mut self, dp: f32, room: &Room) {
        self.y += room.dp(dp);
    }

    /// 값 칸.
    pub fn facts(&mut self, number: u64, facts: Vec<Fact>, room: &mut Room) {
        let facts = Facts::new(facts, self.width, room);
        self.items.extend(facts.items(number, (self.left, self.y), room));
        self.y += facts.height();
    }

    /// 폭을 가득 채운 버튼.
    pub fn button(&mut self, button: Button, room: &mut Room) {
        let height = button.height(self.width, room);
        self.items.push(button.place((self.left, self.y), Some(self.width), room));
        self.y += height;
    }

    /// 화면 아래의 막대가 가리는 높이를 비우고 끝낸다.
    pub fn finish(self, room: &Room) -> Plan {
        let height = self.y + room.insets[2] + room.dp(BAR + ABOVE_DOCK);
        Plan { items: self.items, height, name: self.name, ..Plan::default() }
    }
}
