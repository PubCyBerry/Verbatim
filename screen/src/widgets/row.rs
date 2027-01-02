//! 묶음 안의 줄.

use verbatim_core::tokens::{ICON_S, ROUND_M, S2, S3, S4, TALL_ROW};
use verbatim_core::{
    haptic::Haptic,
    ipc::Command,
    paint::{Face, Icon, Rect},
    state::Transfer,
};

use super::{BODY, Button, CAPTION, Living, Side, Slider, Words, ending, live, narrowest};
use crate::{
    item::{Act, Id, Item, Look, Order, Press, Role},
    page::Room,
};

/// 줄의 가장 작은 높이, 안쪽의 여백, 놓인 것 사이의 폭(dp).
const HEIGHT: f32 = TALL_ROW;
const PAD_X: f32 = S4;
const PAD_Y: f32 = S3;
const GAP: f32 = S3;

/// 줄 끝의 작은 아이콘(dp).
const CHEVRON: f32 = ICON_S;

/// 스위치를 눌러 `on`이 되었을 때 하는 일.
pub fn flip(on: bool, command: Command) -> Vec<Act> {
    let feel = Order::Feel(if on { Haptic::On } else { Haptic::Off });
    vec![Act::Do(feel), Act::Do(Order::Ask(command))]
}

/// 묶음 안의 한 줄. `number`는 페이지 안에서 겹치지 않아야 한다.
#[derive(Clone, Debug)]
pub struct Row {
    number: u64,
    title: String,
    detail: String,
    /// 설명이 실패한 이유인지 여부.
    failed: bool,
    /// 제목 아래에 놓는 진행 막대.
    below: Option<Transfer>,
    value: String,
    tail: Tail,
    act: Option<Act>,
    /// 슬라이더의 값을 제목 아래에 적을지 여부.
    value_below: bool,
}

/// 줄의 오른쪽 끝에 놓는 것.
#[derive(Clone, Debug)]
enum Tail {
    None,
    /// 누르면 열린다는 표시.
    Open,
    Switch(bool),
    /// 왼쪽부터 차례로 놓는다.
    Buttons(Vec<Button>),
    Progress(Transfer),
    /// 제목의 아래에 놓는다.
    Slider(Slider),
}

impl Row {
    /// 읽기만 하는 줄.
    pub fn new(number: u64, title: impl Into<String>) -> Self {
        let (detail, value) = (String::new(), String::new());
        Self {
            number,
            title: title.into(),
            detail,
            failed: false,
            below: None,
            value,
            tail: Tail::None,
            act: None,
            value_below: false,
        }
    }

    /// 제목 아래에 적는 설명.
    pub fn detail(self, detail: impl Into<String>) -> Self {
        Self { detail: detail.into(), ..self }
    }

    /// 제목 아래에 적는 실패한 이유.
    pub fn failed(self, reason: impl Into<String>) -> Self {
        Self { detail: reason.into(), failed: true, ..self }
    }

    /// 제목 아래에 놓는 진행 상황. 오른쪽에 버튼을 함께 둘 때 쓴다.
    pub fn below(self, transfer: Transfer) -> Self {
        Self { below: Some(transfer), ..self }
    }

    /// 오른쪽에 적는 지금 값.
    pub fn value(self, value: impl Into<String>) -> Self {
        Self { value: value.into(), ..self }
    }

    /// 누르면 다른 화면이나 창이 열린다.
    pub fn opens(self, act: Act) -> Self {
        Self { tail: Tail::Open, act: Some(act), ..self }
    }

    /// 줄 전체를 눌러 켜고 끈다. 누르면 페이지가 `Act::Own("switch", number)`를 받는다.
    pub fn switch(self, on: bool) -> Self {
        let act = Some(Act::Own("switch", self.number));
        Self { tail: Tail::Switch(on), act, ..self }
    }

    /// 끌어서 값을 고른다. 페이지는 [`crate::Page::dragged`]에서 받은 것을 [`Living::drag`]에, [`crate::Page::adjusted`]에서 받은 것을
    /// [`Living::adjust`]에 넘긴다.
    pub fn slider(self, slider: Slider) -> Self {
        Self { tail: Tail::Slider(slider), ..self }
    }

    /// 고른 값을 제목의 오른쪽이 아니라 아래에 작게 적는 슬라이더.
    pub fn slider_below(self, slider: Slider) -> Self {
        Self { value_below: true, ..self.slider(slider) }
    }

    /// 줄 안의 작은 버튼. 줄은 눌리지 않는다.
    pub fn button(self, text: impl Into<String>, act: Act) -> Self {
        self.buttons([(text.into(), act)])
    }

    /// 줄 안에 나란히 놓는 작은 버튼. 셋까지 놓는다.
    pub fn buttons(self, buttons: impl IntoIterator<Item = (String, Act)>) -> Self {
        let kinds = ["button", "second-button", "third-button"];
        let buttons = kinds.into_iter().zip(buttons);
        let buttons = buttons.map(|(kind, (text, act))| Button::new(Id(kind, self.number), text, act).small());
        Self { tail: Tail::Buttons(buttons.collect()), ..self }
    }

    /// 줄 안의 버튼을 누를 수 있는지 여부.
    pub fn enabled(self, enabled: bool) -> Self {
        let tail = match self.tail {
            Tail::Buttons(buttons) => {
                Tail::Buttons(buttons.into_iter().map(|button| button.enabled(enabled)).collect())
            }
            tail => tail,
        };
        Self { tail, ..self }
    }

    /// 오른쪽에 놓는 진행 상황.
    pub fn progress(self, transfer: Transfer) -> Self {
        Self { tail: Tail::Progress(transfer), ..self }
    }

    /// 이 줄이 여는 페이지가 옆에 열려 있는지 여부.
    pub(super) fn is_chosen(&self, room: &Room) -> bool {
        matches!((&self.act, room.beside), (Some(Act::Open(page)), Some(open)) if *page == open)
    }

    pub(super) fn number(&self) -> u64 {
        self.number
    }

    /// `at`에 놓고 높이를 돌려준다. 줄 안의 것은 모두 줄 위에 놓인다.
    pub(super) fn place(
        self,
        at: (f32, f32),
        width: f32,
        living: &mut Living,
        room: &mut Room,
        items: &mut Vec<Item>,
    ) -> f32 {
        let (face, from) = (Id("row", self.number), items.len());
        let height = self.arrange(at, width, living, room, items);
        for item in items[from..].iter_mut().filter(|item| item.id != face) {
            item.on = item.on.or(Some(face));
        }
        height
    }

    fn arrange(
        mut self,
        at: (f32, f32),
        width: f32,
        living: &mut Living,
        room: &mut Room,
        items: &mut Vec<Item>,
    ) -> f32 {
        if let Tail::Slider(slider) = self.tail {
            return self.place_slider(slider, at, width, living, room, items);
        }
        let (pad_x, pad_y, gap, colors) = (room.dp(PAD_X), room.dp(PAD_Y), room.dp(GAP), room.colors);
        let inner = width - pad_x * 2.0;
        let apart = room.dp(S2);
        let across = |buttons: &[Button], room: &mut Room| {
            let wide: f32 = buttons.iter().map(|button| button.size(room).0).sum();
            wide + apart * buttons.len().saturating_sub(1) as f32
        };
        if let Tail::Buttons(buttons) = &self.tail {
            let least = narrowest(&self.title, BODY, room).max(narrowest(&self.detail, CAPTION, room));
            let whole = across(buttons, room);
            if inner - gap - whole < least {
                // 글자가 커서 제목의 낱말이 잘리면 버튼을 글의 아래에 놓는다. 나란히 놓을 수 없으면 한 줄에 하나씩 놓는다.
                let buttons = buttons.clone();
                self.tail = Tail::None;
                let mut height = self.arrange(at, width, living, room, items) - pad_y;
                let (mut left, beside) = (0.0, whole <= inner);
                for (i, button) in buttons.into_iter().enumerate() {
                    let (wide, tall) = if beside { button.size(room) } else { button.within(inner, room) };
                    if i == 0 || !beside {
                        height += apart + tall;
                    }
                    let corner = (at.0 + pad_x + left, at.1 + height - tall);
                    items.push(button.place(corner, Some(wide), room));
                    left += if beside { wide + apart } else { 0.0 };
                }
                return height + pad_y;
            }
        }
        let chevron = room.dp(CHEVRON);
        // 오른쪽 끝에 놓는 것과, 그 앞에 비우는 폭.
        let bar = (inner * 0.45).round();
        if let Tail::Progress(transfer) = self.tail
            && inner - gap - bar < narrowest(&self.title, BODY, room).max(narrowest(&self.detail, CAPTION, room))
        {
            (self.below, self.tail) = (Some(transfer), Tail::None);
        }
        let tail = match &self.tail {
            Tail::None | Tail::Slider(_) => 0.0,
            Tail::Open => (chevron * Icon::Right.ink().w / Icon::BOX).ceil() + gap,
            Tail::Switch(_) => room.dp(live::SWITCH.0) + gap,
            Tail::Buttons(buttons) => across(buttons, room) + gap,
            Tail::Progress(_) => bar + gap,
        };
        let space = inner - tail;
        // 값이 길면 제목은 가장 긴 낱말의 폭까지 줄고, 그다음에는 값이 줄을 나눈다.
        let own = if self.value.is_empty() { 0.0 } else { room.line(&self.value, BODY).width };
        let least = narrowest(&self.title, BODY, room).max(narrowest(&self.detail, CAPTION, room));
        // 글자가 커서 어느 쪽이든 낱말이 잘리면 값을 글의 아래에 놓는다.
        let stacked = own > 0.0 && least + gap + narrowest(&self.value, BODY, room) > space;
        let (value_width, title_width) = if stacked {
            (space, space)
        } else if own > 0.0 {
            // 올림한 폭이 제목의 낱말을 자르지 않게 남는 폭은 내림한다.
            let value = own.ceil().min((space - gap - least).max(space / 4.0).floor());
            (value, space - gap - value)
        } else {
            (0.0, space)
        };
        let title = Words::new(&self.title, BODY, title_width, room);
        let detail = (!self.detail.is_empty()).then(|| Words::new(&self.detail, CAPTION, title_width, room));
        let value = (own > 0.0).then(|| Words::new(&self.value, BODY, value_width, room));
        let under = self.below.map(|below| (below, room.dp(S2), Living::progress_height(below, title_width, room)));
        let left_height = title.height()
            + detail.as_ref().map_or(0.0, Words::height)
            + value.as_ref().filter(|_| stacked).map_or(0.0, Words::height)
            + under.map_or(0.0, |(_, gap, tall)| gap + tall);
        let mut tallest = left_height.max(value.as_ref().map_or(0.0, Words::height));
        if let Tail::Progress(transfer) = &self.tail {
            tallest = tallest.max(Living::progress_height(*transfer, bar, room));
        }
        let height = (tallest + pad_y * 2.0).max(room.dp(HEIGHT));

        let chosen = self.is_chosen(room);
        let opens = matches!(self.tail, Tail::Open);
        let look = Look::paint(|painter| {
            let top = (height - left_height) / 2.0;
            title.draw(painter, (pad_x, top), title_width, Side::Start, colors.ink);
            if let Some(detail) = &detail {
                let color = if self.failed { colors.danger } else { colors.ink_2 };
                detail.draw(painter, (pad_x, top + title.height()), title_width, Side::Start, color);
            }
            if let Some(value) = &value {
                let (at, side) = if stacked {
                    let above = title.height() + detail.as_ref().map_or(0.0, Words::height);
                    ((pad_x, top + above), Side::Start)
                } else {
                    ((pad_x + title_width + gap, (height - value.height()) / 2.0), Side::End)
                };
                value.draw(painter, at, value_width, side, colors.ink_2);
            }
            if opens {
                let center = (ending(Icon::Right, chevron, width - pad_x), height / 2.0);
                painter.icon(Icon::Right, center, chevron, 0.0, colors.ink_3);
            }
        });
        let role = match (&self.tail, &self.act) {
            (Tail::Switch(_), _) => Role::Switch,
            (_, Some(_)) => Role::Button,
            _ => Role::Text,
        };
        let name = if self.detail.is_empty() { self.title } else { format!("{}, {}", self.title, self.detail) };
        let mut item = Item::new(Id("row", self.number), Rect::new(at.0, at.1, width, height), look).node(role, name);
        if let Some(node) = &mut item.node {
            node.value = (!self.value.is_empty()).then_some(self.value);
            node.on = if let Tail::Switch(on) = self.tail { Some(on) } else { None };
        }
        item.back = chosen.then_some((room.dp(ROUND_M), colors.fill));
        if let Some(act) = self.act {
            item = item.act(act, Press::Wide);
        }
        let index = items.len();
        items.push(item);

        if let Some((transfer, _, tall)) = under {
            let bottom = at.1 + ((height + left_height) / 2.0).round();
            items.extend(living.progress(self.number, transfer, (at.0 + pad_x, bottom - tall), title_width, room));
        }
        let right = at.0 + width - pad_x;
        let middle = |tall: f32| at.1 + ((height - tall) / 2.0).round();
        match self.tail {
            Tail::Switch(on) => {
                let at = (right - room.dp(live::SWITCH.0), middle(room.dp(live::SWITCH.1)));
                let Look::Marks(marks) = std::mem::replace(&mut items[index].look, Look::none()) else { return height };
                let (item, look) = living.switch(self.number, on, marks, at, room);
                items[index].look = look;
                items.push(item);
            }
            Tail::Buttons(buttons) => {
                let mut left = right - across(&buttons, room);
                for button in buttons {
                    let size = button.size(room);
                    items.push(button.place((left, middle(size.1)), None, room));
                    left += size.0 + apart;
                }
            }
            Tail::Progress(transfer) => {
                let at = (right - bar, middle(Living::progress_height(transfer, bar, room)));
                items.extend(living.progress(self.number, transfer, at, bar, room));
            }
            Tail::None | Tail::Open | Tail::Slider(_) => {}
        }
        height
    }

    fn place_slider(
        &self,
        slider: Slider,
        at: (f32, f32),
        width: f32,
        living: &mut Living,
        room: &mut Room,
        items: &mut Vec<Item>,
    ) -> f32 {
        let (pad_x, pad_y, gap, colors) = (room.dp(PAD_X), room.dp(PAD_Y), room.dp(GAP), room.colors);
        let inner = width - pad_x * 2.0;
        let shown = living.shown(self.number, slider);
        let below = self.value_below;
        let value = Words::single(&shown, Face { even_digits: true, ..if below { CAPTION } else { BODY } }, room);
        let beside = if below { 0.0 } else { gap + value.width() };
        let title = Words::new(&self.title, BODY, inner - beside, room);
        let line = title.height().max(value.height());
        let head = pad_y + if below { title.height() + value.height() } else { line };
        let middle = |words: &Words| pad_y + (line - words.height()) / 2.0;
        let look = Look::paint(|painter| {
            if below {
                title.draw(painter, (pad_x, pad_y), inner, Side::Start, colors.ink);
                value.draw(painter, (pad_x, pad_y + title.height()), inner, Side::Start, colors.ink_2);
                return;
            }
            title.draw(painter, (pad_x, middle(&title)), inner, Side::Start, colors.ink);
            value.draw(painter, (pad_x, middle(&value)), inner, Side::End, colors.ink_2);
        });
        // 이름과 값은 슬라이더가 읽는다.
        items.push(Item::new(Id("row", self.number), Rect::new(at.0, at.1, width, head), look));
        let rail = Rect::new(at.0 + pad_x, at.1 + head, inner, room.dp(live::RAIL));
        items.push(living.slider(self.number, slider, &self.title, rail, room));
        head + rail.h + room.dp(S2)
    }
}
