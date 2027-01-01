//! 사전. 받아쓴 글에 다르게 적힌 말을 사전의 단어로 고친다.

use std::hash::{DefaultHasher, Hash, Hasher};
use verbatim_core::tokens::{HAIR, REACH, S2, S4};

use verbatim_core::{
    dictionary::Entry,
    ipc::Command,
    paint::{Face, Icon, Rect, Style},
    say::{self, terms},
};

use super::{lessons, phrases};
use crate::{
    data::Data,
    item::{Act, Id, Item, Keys, Look, Order, Press, Role},
    page::{Page, Plan, Room, Window},
    stage::Time,
    widgets::{Button, CAPTION, Input, Kind, LABEL, OUT, Side, Stack, Words, icon_button, pair, text},
};

const HEAD: Face = Face::new(Style::Head);

/// 줄의 위아래에 비우는 폭(dp).
const PAD: f32 = S4;

#[derive(Default)]
pub struct Dictionary;

impl Page for Dictionary {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::new(room);
        stack.title(terms::dictionary(), room);
        stack.space(S2, room);
        let add = Act::Show(Window::Word(None));
        section("words", terms::added_words(), Some((say::records::add_word(), add)), &mut stack, room);
        if data.dictionary.is_empty() {
            note(Id::one("no-words"), say::records::no_words(), &mut stack, room);
        }
        let last = data.dictionary.len().saturating_sub(1);
        for (i, Entry { word, heard }) in data.dictionary.iter().enumerate() {
            row("word", word, &heard.join(", "), Window::Word(Some(word.clone())), i < last, &mut stack, room);
        }
        lessons::lay(data, &mut stack, room);
        phrases::lay(data, &mut stack, room);
        Plan { name: terms::dictionary().to_owned(), ..stack.finish(room) }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        lessons::act(name, number, data)
    }
}

/// 묶음의 제목. `add`가 있으면 오른쪽 끝에 더하는 버튼을 둔다.
pub fn section(kind: &'static str, title: &str, add: Option<(&str, Act)>, stack: &mut Stack, room: &mut Room) {
    let (button, line) = (room.dp(REACH), room.metrics(HEAD).line);
    stack.space(S4, room);
    let height = button.max(line);
    let at = (stack.left, stack.y + ((height - line) / 2.0).round());
    stack.items.push(text(Id(kind, 0), title, at, HEAD, room.colors.ink, room).node(Role::Heading, title));
    if let Some((name, act)) = add {
        let at = (stack.left + stack.width - button, stack.y + ((height - button) / 2.0).round());
        stack.items.push(icon_button(Id(kind, 1), Icon::Plus, name, at, true, act, room));
    }
    stack.y += height;
    stack.space(8.0, room);
}

/// 묶음이 비어 있을 때의 안내.
pub fn note(id: Id, text: &str, stack: &mut Stack, room: &mut Room) {
    stack.words(id, text, LABEL, room.colors.ink_2, room);
}

/// 누르면 `window`를 여는 줄. `detail`은 이름 아래에 적고 없으면 비운다. 보이지 않으면 자리만 비운다.
pub fn row(
    kind: &'static str,
    name: &str,
    detail: &str,
    window: Window,
    lined: bool,
    stack: &mut Stack,
    room: &mut Room,
) {
    let title = Words::new(name, HEAD, stack.width, room);
    let below = (!detail.is_empty()).then(|| Words::new(detail, LABEL, stack.width, room));
    let (pad, out, thin) = (room.dp(PAD), room.dp(OUT), room.dp(HAIR).max(1.0));
    let line = if lined { thin } else { 0.0 };
    let height = pad * 2.0 + title.height() + below.as_ref().map_or(0.0, Words::height) + line;
    let top = stack.y;
    stack.y += height;
    if !room.is_near(top, height) {
        return;
    }
    let (width, colors) = (stack.width, room.colors);
    let look = Look::paint(|painter| {
        title.draw(painter, (out, pad), width, Side::Start, colors.ink);
        if let Some(below) = &below {
            below.draw(painter, (out, pad + title.height()), width, Side::Start, colors.ink_2);
        }
        if lined {
            painter.fill(Rect::new(out, height - thin, width, thin), 0.0, colors.line);
        }
    });
    let rect = Rect::new(stack.left - out, top, width + out * 2.0, height);
    let mut hash = DefaultHasher::new();
    name.hash(&mut hash);
    let mut item = Item::new(Id(kind, hash.finish()), rect, look);
    item = item.act(Act::Show(window), Press::Wide).node(Role::Button, name);
    if let Some(node) = item.node.as_mut().filter(|_| !detail.is_empty()) {
        node.value = Some(detail.to_owned());
    }
    stack.items.push(item);
}

/// 단어를 넣거나 고치거나 빼는 창의 내용. 폭을 받아 왼쪽 위 (0, 0)에서 배치한다.
pub struct WordForm {
    /// 원래 항목. 새로 넣는 단어면 `None`.
    original: Option<Entry>,
    word: String,
    heard: String,
}

const WORD: Id = Id::one("word-field");
const HEARD: Id = Id::one("heard-field");

impl WordForm {
    pub fn new(word: Option<String>, data: &Data) -> Self {
        let original = word.and_then(|word| data.dictionary.iter().find(|entry| entry.word == word)).cloned();
        let entry = original.clone().unwrap_or_default();
        Self { original, word: entry.word, heard: entry.heard.join(", ") }
    }

    pub fn title(&self) -> &'static str {
        if self.original.is_some() { say::records::edit_word() } else { say::records::add_word() }
    }

    fn entry(&self) -> Option<Entry> {
        let word = self.word.trim().to_owned();
        let heard = self.heard.split(',').map(str::trim).filter(|form| !form.is_empty()).map(str::to_owned).collect();
        (!word.is_empty()).then_some(Entry { word, heard })
    }

    /// 항목과 전체의 높이.
    pub fn lay(&self, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        let new = self.original.is_none();
        input(
            WORD,
            (say::records::word(), say::records::word_example()),
            &self.word,
            (Keys::Next, new, false),
            &mut stack,
            room,
        );
        stack.space(16.0, room);
        let hint = (say::records::heard_as(), say::records::heard_example());
        input(HEARD, hint, &self.heard, (Keys::Done, false, false), &mut stack, room);
        stack.space(16.0, room);

        saves(!new, self.entry().is_some(), &mut stack, room);
        (stack.items, stack.y)
    }

    pub fn typed(&mut self, field: Id, text: &str) {
        let value = if field == WORD { &mut self.word } else { &mut self.heard };
        text.clone_into(value);
    }

    /// 키보드의 완료 버튼. 단어를 적었으면 다음 칸으로 간다.
    pub fn submitted(&self, field: Id) -> Vec<Act> {
        if field == WORD { vec![Act::Focus(HEARD)] } else { self.act("save") }
    }

    pub fn act(&self, name: &str) -> Vec<Act> {
        let command = match (name, self.entry(), &self.original) {
            ("save", Some(entry), old) => Command::SaveWord { word: old.as_ref().map(|old| old.word.clone()), entry },
            ("delete", _, Some(entry)) => {
                let undo = Command::SaveWord { word: None, entry: entry.clone() };
                return removed(Command::DeleteWord(entry.word.clone()), say::records::word_removed(), undo);
            }
            _ => return Vec::new(),
        };
        vec![Act::Do(Order::Ask(command)), Act::Back]
    }
}

/// `delete`로 항목을 빼고 창을 닫는다. 되돌릴 수 있으므로 묻지 않고, 알림에서 되돌리면 `undo`를 시킨다.
pub fn removed(delete: Command, text: &str, undo: Command) -> Vec<Act> {
    vec![Act::Do(Order::Ask(delete)), Act::Back, Act::Notice { text: text.to_owned(), undo: Some(undo) }]
}

/// 창의 아래에 놓는 "빼기"와 "저장". 새로 넣는 것이면 "빼기"가 없다.
pub fn saves(old: bool, ready: bool, stack: &mut Stack, room: &mut Room) {
    let save = Button::new(Id::one("save"), terms::save(), Act::Own("save", 0)).kind(Kind::Primary).enabled(ready);
    if !old {
        return stack.button(save, room);
    }
    let delete = Button::new(Id::one("delete"), terms::delete(), Act::Own("delete", 0));
    let (buttons, height) = pair(delete, save, stack.width, room);
    let place = |item: Item| Item { rect: Rect { y: item.rect.y + stack.y, ..item.rect }, ..item };
    stack.items.extend(buttons.into_iter().map(place));
    stack.y += height;
}

/// 이름이 위에 있는 칸. 셋은 완료 버튼, 바로 열지 여부, [`Input::private`]다.
pub fn input(
    id: Id,
    (name, hint): (&str, &str),
    value: &str,
    (keys, opens, private): (Keys, bool, bool),
    stack: &mut Stack,
    room: &mut Room,
) {
    let (number, color) = (stack.items.len() as u64, room.colors.ink_2);
    let label = text(Id("label", number), name, (0.0, stack.y), CAPTION, color, room);
    stack.y += label.rect.h + room.dp(S2);
    stack.items.push(label);
    let input = Input { name, hint, value, keys, opens, private }.place(id, number, (0.0, stack.y, stack.width), room);
    stack.y += input[0].rect.h;
    stack.items.extend(input);
}

#[cfg(test)]
mod tests;
