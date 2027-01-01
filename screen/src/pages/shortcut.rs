//! PC에서 단축키와 듣는 방법을 고르는 창.

use verbatim_core::{
    fmt,
    ipc::Command,
    paint::{Face, Painter, Rect, Style},
    say::desk,
    settings::Change,
    shortcut::{Keys, Way},
    state::{Engine, FileState},
    tokens::{S2, S3, S4, S5, S6, TALL_ROW},
};

use super::home::get_model;
use crate::{
    data::Data,
    item::{Act, Id, Item, Look, Order, Role},
    page::{Page, Plan, Room},
    stage::Time,
    widgets::{BODY, LABEL, Living, Side, Stack, Words, choice, link, text},
};

const ESC: u16 = 0x1b;

/// 고른 단축키를 적는 글.
const KEY: Face = Face { strong: true, ..Face::new(Style::Head) };
const KEY_SMALL: Face = Face { strong: true, ..LABEL };

#[derive(Default)]
pub struct Shortcut {
    /// 쓸 키를 누르기를 기다리는지 여부.
    picking: bool,
    /// 방금 누른 키를 쓸 수 없는지 여부.
    unfit: bool,
    living: Living,
}

impl Page for Shortcut {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let (keys, way) = data.state.shortcut();
        let mut stack = Stack::new(room);
        let noted = self.chosen(keys, data.state.usual_keys, &mut stack, room);

        stack.space(S5, room);
        stack.section(0, desk::way_to_listen(), room);
        for (i, name) in [desk::listen_by_pressing(), desk::listen_while_held()].into_iter().enumerate() {
            let (id, hold) = (Id("way", i as u64), i == 1);
            let item = if hold && !keys.can_hold() {
                let top = stack.y + ((room.dp(TALL_ROW) - room.metrics(BODY).line) / 2.0).round();
                text(id, name, (stack.left, top), BODY, room.colors.ink_3, room)
            } else {
                let at = (stack.left, stack.y, stack.width);
                choice(id, name, "", hold == (way == Way::Hold), false, at, Act::Own("hold", hold.into()), room)
            };
            stack.y += item.rect.h.max(room.dp(TALL_ROW));
            stack.items.push(item);
        }

        stack.space(S5, room);
        stack.section(1, desk::other_shortcuts(), room);
        // 누르고 있는 동안 듣는 방법에서는 단축키와 함께 V를 누를 수 없다.
        if way == Way::Press {
            other(0, desk::type_again(), &format!("{} + V", keys.name()), &mut stack, room);
        }
        other(1, desk::erase_and_stop(), "Esc", &mut stack, room);

        if matches!(data.state.engine, Engine::NoModel) {
            stack.space(S5, room);
            let label = |file: FileState, bytes: u64| {
                format!("{} {}", desk::download_model(), fmt::bytes(bytes.saturating_sub(file.partial_bytes)))
            };
            get_model(&data.state, label, &mut self.living, &mut stack, room);
        }
        // 창은 처음 열 때의 높이를 지킨다. 알리는 글이나 숨긴 줄이 뒤에 나와도 들어가게 비워 둔다.
        let spare = if noted { 0.0 } else { room.metrics(LABEL).line + room.dp(S3) };
        let hidden = if way == Way::Hold { room.dp(TALL_ROW) } else { 0.0 };
        let height = stack.y + spare + hidden + room.insets[2] + room.dp(S5);
        Plan { items: stack.items, height, name: desk::shortcut().to_owned(), ..Plan::default() }
    }

    fn act(&mut self, name: &'static str, number: u64, _: &Data, _: Time) -> Vec<Act> {
        let command = match name {
            "pick" => {
                (self.picking, self.unfit) = (true, false);
                Command::PickShortcut
            }
            _ => Command::Change(Change::Hold(number == 1)),
        };
        vec![Act::Do(Order::Ask(command))]
    }

    fn key(&mut self, code: u16, ctrl: bool, _: &Data) -> Option<Vec<Act>> {
        if !self.picking {
            return None;
        }
        let picked = match Keys::picked(code, ctrl) {
            _ if code == ESC => None,
            Some(Some(keys)) => Some(keys),
            other => {
                self.unfit = other.is_some();
                return Some(Vec::new());
            }
        };
        self.picking = false;
        Some(vec![Act::Do(Order::Ask(Command::PickedShortcut(picked)))])
    }
}

impl Shortcut {
    /// 고른 단축키와 바꾸는 버튼. 둘의 사이에 알리는 글도 놓았으면 `true`.
    fn chosen(&self, keys: Keys, usual: Keys, stack: &mut Stack, room: &mut Room) -> bool {
        let colors = room.colors;
        let (shown, back, ink) = match self.picking {
            true => (desk::press_key().to_owned(), colors.accent_soft, colors.accent),
            false => (keys.name(), colors.fill, colors.ink),
        };
        let (note, tone) = match (self.picking, self.unfit) {
            (true, true) => (desk::key_unfit(), colors.danger),
            (true, false) => (desk::esc_to_cancel(), colors.ink_2),
            _ if keys.is_alone() => (desk::key_taken_over(), colors.ink_2),
            _ if keys == usual && keys == Keys::CtrlWin => (desk::right_alt_is_hangul(), colors.ink_2),
            _ => ("", colors.ink_2),
        };
        let (left, top, width, pad) = (stack.left, stack.y, stack.width, room.dp(S4));
        stack.space(S6, room);
        let space = width - pad * 2.0;
        let mut inside = Vec::new();

        let words = Words::new(&shown, KEY, space - pad * 2.0, room);
        let (wide, tall) = ((words.width() + pad * 2.0).ceil(), words.height() + room.dp(S3) * 2.0);
        let look = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, wide, tall), room.dp(S3), back);
            words.draw(painter, (0.0, room.dp(S3)), wide, Side::Center, ink);
        });
        let rect = Rect::new(left + ((width - wide) / 2.0).round(), stack.y, wide, tall);
        // 창의 제목 줄에는 앱의 이름만 있으므로 여기에서 무엇을 고르는지 읽는다.
        let name = format!("{}, {shown}", desk::shortcut());
        inside.push(Item::new(Id::one("key"), rect, look).node(Role::Heading, name));
        stack.y += tall;

        if !note.is_empty() {
            stack.space(S3, room);
            let words = Words::new(note, LABEL, space, room);
            let look = Look::paint(|painter| words.draw(painter, (0.0, 0.0), space, Side::Center, tone));
            let rect = Rect::new(left + pad, stack.y, space, words.height());
            inside.push(Item::new(Id::one("note"), rect, look).node(Role::Text, note));
            stack.y += words.height();
        }
        if !self.picking {
            stack.space(S3, room);
            let name = desk::change_key();
            let at = (left + ((width - room.line(name, LABEL).width) / 2.0).round(), stack.y);
            inside.push(link(Id::one("change"), name, at, LABEL, Act::Own("pick", 0), room));
            stack.y += room.metrics(LABEL).line;
        }
        stack.space(S6, room);

        let (size, radius) = ((width, stack.y - top), room.dp(S5));
        let look = Look::paint(|painter| painter.fill(Rect::new(0.0, 0.0, size.0, size.1), radius, colors.surface));
        let card = Item::new(Id::one("card"), Rect::new(left, top, size.0, size.1), look);
        let face = card.id;
        stack.items.push(card);
        stack.items.extend(inside.into_iter().map(|item| item.on(face)));
        !note.is_empty() && !self.picking
    }
}

/// 바꿀 수 없는 단축키 한 줄.
fn other(number: u64, name: &str, keys: &str, stack: &mut Stack, room: &mut Room) {
    let (colors, pad, width) = (room.colors, room.dp(S3), stack.width);
    let keys = Words::single(keys, KEY_SMALL, room);
    let (wide, tall) = ((keys.width() + pad * 2.0).ceil(), keys.height() + room.dp(S2) * 2.0);
    let words = Words::new(name, BODY, width - wide - pad, room);
    let height = room.dp(TALL_ROW).max(words.height() + pad * 2.0);
    let look = Look::paint(|painter: &mut dyn Painter| {
        words.draw(painter, (0.0, (height - words.height()) / 2.0), width, Side::Start, colors.ink);
        let (left, top) = (width - wide, ((height - tall) / 2.0).round());
        painter.fill(Rect::new(left, top, wide, tall), pad, colors.fill);
        keys.draw(painter, (left, top + (tall - keys.height()) / 2.0), wide, Side::Center, colors.ink);
    });
    let item = Item::new(Id("other", number), Rect::new(stack.left, stack.y, width, height), look);
    stack.items.push(item.node(Role::Text, name));
    stack.y += height;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeCalendar;

    #[test]
    fn a_key_is_read_only_while_picking() {
        let (data, mut page) = (Data::new(Box::new(FakeCalendar)), Shortcut::default());
        let ask = |command| Some(vec![Act::Do(Order::Ask(command))]);
        assert_eq!(page.key(0x78, false, &data), None);
        for (code, picked) in [(0x78, Some(Keys::Function(9))), (ESC, None)] {
            assert_eq!(Some(page.act("pick", 0, &data, Time::ZERO)), ask(Command::PickShortcut));
            // 글자를 치는 키를 누르면 알리고 더 기다린다. Ctrl은 Win을 마저 누를 수 있어 기다린다.
            for (waits, unfit) in [(0x41, true), (0xa2, false)] {
                assert_eq!((page.key(waits, false, &data), page.unfit), (Some(Vec::new()), unfit));
            }
            assert_eq!(page.key(code, false, &data), ask(Command::PickedShortcut(picked)));
            assert_eq!(page.key(code, false, &data), None);
        }
    }
}
