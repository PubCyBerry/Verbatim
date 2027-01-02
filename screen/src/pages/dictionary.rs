//! 사전. 직접 추가한 단어, 자동 학습된 단어, 단축어를 한 목록에 둔다.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};
use verbatim_core::tokens::{HAIR, ICON_L, ICON_S, REACH, S2, S4};

use verbatim_core::{
    dictionary::Entry,
    ipc::Command,
    paint::{Face, Icon, Rect, Style},
    say::{self, terms},
};

use super::finder::Finder;
use crate::{
    data::Data,
    item::{Act, Id, Item, Keys, Look, Order, Press, Role},
    page::{Page, Plan, Room, Window},
    stage::Time,
    widgets::{
        Button, CAPTION, Input, Kind, LABEL, OUT, Side, Stack, Words, ending, icon_button, pair, pills, shortened, text,
    },
};

const HEAD: Face = Face::new(Style::Head);

/// 줄의 위아래에 비우는 폭(dp).
const PAD: f32 = S4;

/// 사전에 있는 것의 종류.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Added,
    Learned,
    Shortcut,
}

impl Sort {
    const ALL: [Self; 3] = [Self::Added, Self::Learned, Self::Shortcut];

    fn name(self) -> &'static str {
        match self {
            Self::Added => terms::added_words(),
            Self::Learned => terms::lessons(),
            Self::Shortcut => terms::phrases(),
        }
    }

    /// 이름 옆에 작게 두는 표시. 대부분인 직접 추가한 단어에는 두지 않는다.
    fn mark(self) -> Option<Icon> {
        match self {
            Self::Added => None,
            Self::Learned => Some(Icon::Tidy),
            Self::Shortcut => Some(Icon::Paste),
        }
    }
}

/// 목록의 한 줄. `index`는 그 종류의 목록에서의 차례다.
struct Line<'a> {
    sort: Sort,
    index: usize,
    name: &'a str,
    below: String,
}

impl Line<'_> {
    fn id(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        (self.name, (self.sort == Sort::Learned).then_some(&self.below)).hash(&mut hash);
        hash.finish()
    }
}

fn lines(data: &Data) -> Vec<Line<'_>> {
    let added = data.dictionary.iter().map(|entry| (Sort::Added, entry.word.as_str(), entry.heard.join(", ")));
    let learned = data.lessons.iter().map(|lesson| (Sort::Learned, lesson.right.as_str(), lesson.wrong.clone()));
    // 여러 줄이어도 한 줄로 이어 앞부분만 보여 준다.
    let whole = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let shortcuts = data.phrases.iter().map(|phrase| (Sort::Shortcut, phrase.call.as_str(), whole(&phrase.text)));
    let line = |(index, (sort, name, below))| Line { sort, index, name, below };
    let mut lines: Vec<_> = added
        .enumerate()
        .map(line)
        .chain(learned.enumerate().map(line))
        .chain(shortcuts.enumerate().map(line))
        .collect();
    lines.sort_by_cached_key(|line| line.name.to_lowercase());
    lines
}

#[derive(Default)]
pub struct Dictionary {
    finder: Finder,
    /// 고른 종류. `None`이면 모두 보인다.
    only: Option<Sort>,
    /// 두 열로 놓은 단어가 오른쪽 열에 있는지 여부와, 열을 바꾼 횟수. 하나를 지워도 나머지가 열을 건너지 않게 기억한다.
    sides: HashMap<u64, (bool, u64)>,
    /// 고르거나 찾아서 두 열을 왼쪽부터 다시 놓아야 하는지 여부.
    again: bool,
}

impl Dictionary {
    /// 단어의 줄. 두 열이면 짧은 열의 끝에 놓아 왼쪽과 오른쪽에 번갈아 놓이고, 한 열로 줄어도 보던 단어의 가까이에 남는다.
    fn rows(&mut self, lines: &[Line], stack: &mut Stack, room: &mut Room) {
        let (left, whole, top) = (stack.left, stack.width, stack.y);
        let halves = room.halves(whole);
        let again = halves.is_some() && std::mem::take(&mut self.again);
        let (width, across) = halves.unwrap_or((whole, 0.0));
        stack.width = width;
        let tall = halves.is_some() && lines.iter().any(|line| !line.below.is_empty());
        let (mut counts, mut places) = ([0; 2], Vec::with_capacity(lines.len()));
        for line in lines {
            let mut place = self.sides.get(&line.id()).copied();
            if halves.is_some() {
                let shorter = counts[1] < counts[0];
                let (right, moved) = place.unwrap_or((shorter, 0));
                // 열을 건너는 줄은 옮겨 가지 않고 새로 나타난다.
                let to = if again { shorter } else { right };
                place = Some((to, moved + u64::from(to != right)));
                self.sides.extend(place.map(|place| (line.id(), place)));
            }
            let (right, moved) = place.unwrap_or_default();
            let right = right && halves.is_some();
            places.push((right, moved));
            counts[usize::from(right)] += 1;
        }
        let last = [false, true].map(|side| places.iter().rposition(|&(right, _)| right == side));
        let mut ends = [top; 2];
        for (i, (line, &(right, moved))) in lines.iter().zip(&places).enumerate() {
            let side = usize::from(right);
            (stack.left, stack.y) = (if right { left + across } else { left }, ends[side]);
            row(line, last[side] != Some(i), tall, moved, stack, room);
            ends[side] = stack.y;
        }
        (stack.left, stack.width, stack.y) = (left, whole, ends[0].max(ends[1]));
    }

    /// 고른 종류에서 찾는 말이 든 줄.
    fn shown<'a>(&self, data: &'a Data) -> Vec<Line<'a>> {
        let query = self.finder.query.trim().to_lowercase();
        let mut lines = lines(data);
        lines.retain(|line| {
            let found = || line.name.to_lowercase().contains(&query) || line.below.to_lowercase().contains(&query);
            self.only.is_none_or(|only| line.sort == only) && found()
        });
        lines
    }

    /// 있는 종류. 하나뿐이면 고를 것이 없다.
    fn sorts(data: &Data) -> Vec<Sort> {
        let has = [!data.dictionary.is_empty(), !data.lessons.is_empty(), !data.phrases.is_empty()];
        Sort::ALL.into_iter().zip(has).filter(|(_, has)| *has).map(|(sort, _)| sort).collect()
    }
}

impl Page for Dictionary {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::wide(room);
        let sorts = Self::sorts(data);
        // 고른 종류의 마지막 것을 지웠으면 모두 보인다.
        self.only = self.only.filter(|only| sorts.len() > 1 && sorts.contains(only));
        let add = match self.only {
            Some(Sort::Shortcut) => (Icon::Plus, say::records::add_phrase(), Act::Show(Window::Phrase(None))),
            _ => (Icon::Plus, say::records::add_word(), Act::Show(Window::Word(None))),
        };
        self.finder.head(terms::dictionary(), say::records::search_words(), Some(add), &mut stack, room);
        stack.space(S4, room);
        if sorts.len() > 1 {
            let names: Vec<_> =
                [say::records::all_words()].into_iter().chain(sorts.iter().map(|sort| sort.name())).collect();
            let chosen = self.only.and_then(|only| sorts.iter().position(|&sort| sort == only)).map_or(0, |at| at + 1);
            let (items, height) = pills("only", &names, chosen, (stack.left, stack.y), stack.width, room);
            stack.items.extend(items);
            stack.y += height;
            stack.space(S2, room);
        }
        let lines = self.shown(data);
        if sorts.is_empty() {
            stack.words(Id::one("no-words"), say::records::no_words(), LABEL, room.colors.ink_2, room);
        } else if lines.is_empty() {
            stack.empty(say::records::none_found(), room);
        }
        // 끄면 이미 배운 단어도 받아쓰기에 쓰지 않는다.
        let learned = self.only == Some(Sort::Learned) || sorts == [Sort::Learned];
        if learned && !data.state.settings.lessons {
            stack.space(S2, room);
            stack.words(Id::one("off"), say::records::learning_is_off(), LABEL, room.colors.ink_2, room);
        }
        self.rows(&lines, &mut stack, room);
        Plan { name: terms::dictionary().to_owned(), ..stack.finish(room) }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        match name {
            "search" => {
                self.finder.toggle();
                self.again = true;
            }
            "only" => {
                self.again = true;
                self.only = (number as usize).checked_sub(1).and_then(|at| Self::sorts(data).get(at).copied());
            }
            "forget" => {
                let Some(lesson) = data.lessons.get(number as usize) else { return Vec::new() };
                let forget = Command::ForgetLesson { wrong: lesson.wrong.clone(), right: lesson.right.clone() };
                let undo = Some(Command::RestoreLesson(lesson.clone()));
                let text = say::records::lesson_forgotten().to_owned();
                return vec![Act::Do(Order::Ask(forget)), Act::Notice { text, undo }];
            }
            _ => {}
        }
        Vec::new()
    }

    fn back(&mut self) -> bool {
        let open = std::mem::take(&mut self.finder).open;
        if open {
            self.again = true;
        }
        open
    }

    fn typed(&mut self, _: Id, text: &str, _: &Data) -> Vec<Act> {
        text.clone_into(&mut self.finder.query);
        self.again = true;
        Vec::new()
    }
}

/// 직접 추가한 단어와 단축어는 누르면 편집하고, 자동 학습된 단어는 오른쪽의 버튼으로 지운다. 보이지 않으면 자리만 비운다.
/// `tall`이면 아래에 적을 것이 없어도 옆의 줄과 높이를 맞춘다. `moved`가 바뀌면 다른 줄이 된다.
fn row(line: &Line, lined: bool, tall: bool, moved: u64, stack: &mut Stack, room: &mut Room) {
    let learned = line.sort == Sort::Learned;
    let (pad, out, button) = (room.dp(PAD), room.dp(OUT), room.dp(REACH));
    let (mark, gap, thin) = (room.dp(ICON_S), room.dp(S2), room.dp(HAIR).max(1.0));
    let (whole, head) = (stack.width, room.metrics(HEAD).line);
    let width = if learned { whole - button } else { whole };
    let beside = if line.sort.mark().is_some() { mark + gap } else { 0.0 };
    let name = Words::new(line.name, HEAD, width - beside, room);
    let inner = pad * 2.0 + name.height() + if tall || !line.below.is_empty() { room.metrics(LABEL).line } else { 0.0 };
    let height = inner + if lined { thin } else { 0.0 };
    let top = stack.y;
    stack.y += height;
    if !room.is_near(top, height) {
        return;
    }
    let below = shortened(&line.below, LABEL, width, room);
    let (base, colors) = (room.metrics(LABEL).baseline, room.colors);
    let look = Look::paint(|painter| {
        name.draw(painter, (out, pad), width, Side::Start, colors.ink);
        if let Some(icon) = line.sort.mark() {
            painter.icon(icon, (out + name.width() + gap + mark / 2.0, pad + head / 2.0), mark, 0.0, colors.ink_3);
        }
        let units = 0..below.letters.units().len();
        painter.glyphs(&below.letters, units, out, pad + name.height() + base, LABEL, colors.ink_2);
        if lined {
            painter.fill(Rect::new(out, height - thin, whole, thin), 0.0, colors.line);
        }
    });
    let (kind, window) = match line.sort {
        Sort::Added => ("word", Some(Window::Word(Some(line.name.to_owned())))),
        Sort::Learned => ("lesson", None),
        Sort::Shortcut => ("phrase", Some(Window::Phrase(Some(line.name.to_owned())))),
    };
    let id = line.id().wrapping_add(moved);
    let mut item = Item::new(Id(kind, id), Rect::new(stack.left - out, top, whole + out * 2.0, height), look);
    item = match window {
        Some(window) => item.act(Act::Show(window), Press::Wide).node(Role::Button, line.name),
        None => item.node(Role::Text, line.name),
    };
    // 표시는 보이기만 하므로 종류를 함께 읽는다.
    let sort = line.sort.mark().map(|_| line.sort.name());
    let shown = (!line.below.is_empty()).then(|| String::from_utf16_lossy(below.letters.units()));
    let value: Vec<_> = shown.into_iter().chain(sort.map(str::to_owned)).collect();
    item.node.iter_mut().for_each(|node| node.value = (!value.is_empty()).then(|| value.join(", ")));
    stack.items.push(item);
    if learned {
        // 그림의 칠한 부분이 줄의 오른쪽 끝에 맞게 버튼의 여백만큼 내보낸다.
        let middle = ending(Icon::Close, room.dp(ICON_L), stack.left + whole);
        let at = ((middle - button / 2.0).round(), top + ((inner - button) / 2.0).round());
        let (name, act) = (say::records::forget(line.name), Act::Own("forget", line.index as u64));
        stack.items.push(icon_button(Id("forget-lesson", id), Icon::Close, &name, at, false, act, room));
    }
}

/// 새로 추가하는 창의 위에서 단어와 단축어 가운데 고른다.
pub fn choose(chosen: usize, stack: &mut Stack, room: &mut Room) {
    let names = [say::records::word(), terms::phrases()];
    let (items, height) = pills("sort", &names, chosen, (0.0, stack.y), stack.width, room);
    stack.items.extend(items);
    stack.y += height;
    stack.space(S4, room);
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
        if new {
            choose(0, &mut stack, room);
        }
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
            ("sort", ..) if self.original.is_none() => return vec![Act::Back, Act::Show(Window::Phrase(None))],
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
