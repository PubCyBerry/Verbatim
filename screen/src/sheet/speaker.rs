//! 누구의 말인지를 바꾸는 패널의 내용. 먼저 사람을 고르고, 이어서 어디까지 바꿀지 고른다.

use verbatim_core::tokens::{HAIR, ICON_S, S2, S3, S4, TALL_ROW};
use verbatim_core::{
    haptic::Haptic,
    ipc::Command,
    moves::Reach,
    paint::{Color, Icon, Rect},
    prose::{self, Paragraph},
    record::speaker_name,
    say::{self, terms},
    speaker::Cast,
};

use super::Body;
use crate::{
    data::Data,
    item::{Act, Id, Item, Look, Order, Press, Role},
    page::Room,
    reading::tint,
    stage::Time,
    widgets::{BODY, CAPTION, LABEL, OUT, Side, Stack, Words, starting},
};

/// 바꿀 글이 있는 곳.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spoken {
    pub segment: i32,
    pub run: usize,
    /// 문단이 아니라 구간을 눌러 열었는지 여부. 문단의 가운데일 수 있으므로 여기부터 바꾼다.
    pub inside: bool,
}

pub struct Moving {
    record: u64,
    place: Spoken,
    /// 바꾸기 전의 화자. 화자가 한 명이라 이름을 보여 주지 않으면 `None`.
    from: Option<i32>,
    /// 고른 사람. 새 화자면 안쪽이 `None`.
    to: Option<Option<i32>>,
    /// 사람을 고른 때에 고를 수 있던 범위. 그 뒤에 글이 늘어도 줄의 차례가 바뀌지 않게 그대로 둔다.
    choices: Vec<Choice>,
}

/// 어디까지 바꿀지 고르는 줄.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    reach: Reach,
    name: String,
    /// 바뀌는 문단의 수. 하나뿐이면 적지 않는다.
    count: Option<usize>,
}

impl Moving {
    pub fn new(record: u64, place: Spoken, data: &Data) -> Self {
        let segments = data.source(record).0;
        let cast = Cast::of(segments);
        let paragraphs = prose::paragraphs(segments, &cast);
        // 말한 그대로의 글에서는 구간을 나눈 조각의 수가 다를 수 있다.
        let within = |run: Option<usize>| {
            let part = |paragraph: &Paragraph| {
                let same = |part: &&prose::Part| part.segment == place.segment && run.is_none_or(|run| part.run == run);
                paragraph.parts.iter().find(same).map(|part| (part.run, paragraph.speaker))
            };
            paragraphs.iter().find_map(part)
        };
        let (run, from) = within(Some(place.run)).or_else(|| within(None)).unwrap_or((place.run, None));
        // 화자가 한 명이면 고를 사람이 새 화자뿐이다.
        let to = cast.is_empty().then_some(None);
        let mut moving = Self { record, place: Spoken { run, ..place }, from, to, choices: Vec::new() };
        if let Some(to) = to {
            moving.choices = moving.choices(to, data);
        }
        moving
    }

    fn choices(&self, to: Option<i32>, data: &Data) -> Vec<Choice> {
        let (segments, names) = data.source(self.record);
        let paragraphs = prose::paragraphs(segments, &Cast::of(segments));
        let Spoken { segment, run, inside } = self.place;
        let here = |part: &prose::Part| (part.segment, part.run) == (segment, run);
        let Some(paragraph) = paragraphs.iter().find(|paragraph| paragraph.parts.iter().any(here)) else {
            return Vec::new();
        };
        let ahead = Reach::Onward { segment, run };
        let (all, onward) = (Reach::All.count(segments, self.from), ahead.count(segments, self.from));
        let first = paragraph.parts.first().is_some_and(here);
        let last = paragraph.parts.last().is_some_and(here);
        let many = |count: usize| (count > 1).then_some(count);

        let (reach, name) = if inside {
            (Reach::Part { segment, run }, say::sheets::only_part())
        } else {
            (Reach::Paragraph { segment, run }, say::sheets::only_paragraph())
        };
        let mut choices = vec![Choice { reach, name: name.to_owned(), count: None }];
        // 새 화자로 모두 바꾸면 번호만 달라진다.
        let whole = to.is_some();
        // 처음부터 바꾸는 것은 모두 바꾸는 것과 같다.
        let same = whole && onward == all && first;
        if !same && (onward > 1 || inside && !last) {
            choices.push(Choice { reach: ahead, name: say::sheets::onward().to_owned(), count: many(onward) });
        }
        if let Some(from) = self.from.filter(|_| whole) {
            let name = say::sheets::all_of(&speaker_name(names, from));
            // 글이 이것뿐이어도 묻는다. 모두 바꾸면 앞으로 이어 말할 글도 바뀐다.
            choices.push(Choice { reach: Reach::All, name, count: many(all) });
        }
        choices
    }

    fn send(&self, to: Option<i32>, reach: Reach, data: &Data) -> Vec<Act> {
        let (record, from) = (self.record, self.from);
        let name = to.map_or_else(|| terms::new_speaker().to_owned(), |to| speaker_name(data.source(record).1, to));
        let text = say::sheets::changed_to(&name);
        vec![
            Act::Do(Order::Feel(Haptic::Tick)),
            Act::Do(Order::Ask(Command::MoveSpeaker { record, from, to, reach })),
            Act::Back,
            Act::Notice { text, undo: Some(Command::UndoMoveSpeaker(record)) },
        ]
    }
}

impl Body for Moving {
    fn title(&self, _: &Data) -> String {
        if self.to.is_some() { say::sheets::how_far() } else { say::sheets::whose() }.to_owned()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let (segments, names) = data.source(self.record);
        let cast = Cast::of(segments);
        let mut stack = Stack::within(width);
        let ink = room.colors.ink_2;
        let name = |speaker: Option<i32>| {
            speaker.map_or_else(|| terms::new_speaker().to_owned(), |speaker| speaker_name(names, speaker))
        };
        let Some(to) = self.to else {
            if let Some(from) = self.from {
                let text = say::sheets::now_of(&speaker_name(names, from));
                stack.words(Id::one("now"), &text, LABEL, ink, room);
            }
            stack.space(8.0, room);
            let speakers: Vec<i32> = cast.shares().iter().map(|(speaker, _)| *speaker).collect();
            for (speaker, share) in cast.shares().into_iter().filter(|(speaker, _)| Some(*speaker) != self.from) {
                let line = Line {
                    id: Id("who", speaker as u64),
                    mark: Mark::Dot(tint(speaker, &speakers, &room.colors)),
                    name: name(Some(speaker)),
                    value: format!("{share}%"),
                    lined: true,
                    act: Act::Own("who", speaker as u64),
                };
                line.push(&mut stack, room);
            }
            let line = Line {
                id: Id::one("new"),
                mark: Mark::Plus,
                name: terms::new_speaker().to_owned(),
                value: String::new(),
                lined: false,
                act: Act::Own("who", 0),
            };
            line.push(&mut stack, room);
            return (stack.items, stack.y);
        };

        let text = match self.from {
            Some(from) => format!("{} → {}", speaker_name(names, from), name(to)),
            None => say::sheets::change_to_new().to_owned(),
        };
        stack.words(Id::one("change"), &text, LABEL, ink, room);
        stack.space(8.0, room);
        let last = self.choices.len().saturating_sub(1);
        for (i, Choice { name, count, .. }) in self.choices.iter().enumerate() {
            let line = Line {
                id: Id("reach", i as u64),
                mark: Mark::None,
                name: name.clone(),
                value: count.map(say::sheets::paragraphs).unwrap_or_default(),
                lined: i < last,
                act: Act::Own("reach", i as u64),
            };
            line.push(&mut stack, room);
        }
        (stack.items, stack.y)
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        if name == "who" {
            let to = (number > 0).then_some(number as i32);
            (self.to, self.choices) = (Some(to), self.choices(to, data));
            // 고를 것이 하나뿐이면 묻지 않는다. 되돌릴 수 있다.
            return match &self.choices[..] {
                [only] => self.send(to, only.reach, data),
                // 그사이에 글이 없어졌다.
                [] => vec![Act::Back],
                _ => vec![Act::Do(Order::Feel(Haptic::Tick))],
            };
        }
        let Some(to) = self.to else { return Vec::new() };
        let chosen = self.choices.get(number as usize);
        chosen.map(|choice| self.send(to, choice.reach, data)).unwrap_or_default()
    }
}

/// 줄의 맨 앞에 놓는 것.
#[derive(Clone, Copy)]
pub(super) enum Mark {
    None,
    /// 화자의 색.
    Dot(Color),
    Plus,
    Icon(Icon),
}

/// 누르면 바로 정해지는 줄. 이름은 왼쪽에, 값은 오른쪽에 적는다.
pub(super) struct Line {
    pub id: Id,
    pub mark: Mark,
    pub name: String,
    pub value: String,
    /// 아래에 선을 그을지 여부.
    pub lined: bool,
    pub act: Act,
}

impl Line {
    pub fn push(self, stack: &mut Stack, room: &mut Room) {
        let (dot, gap, out, colors) = (room.dp(S2), room.dp(S3), room.dp(OUT), room.colors);
        let value = Words::single(&self.value, CAPTION, room);
        let left = if matches!(self.mark, Mark::None) { 0.0 } else { dot + gap };
        let right = if self.value.is_empty() { 0.0 } else { value.width() + gap };
        let name = Words::new(&self.name, BODY, stack.width - left - right, room);
        let thin = room.dp(HAIR).max(1.0);
        let inner = room.dp(TALL_ROW).max(name.height() + room.dp(S4) * 2.0);
        let height = inner + if self.lined { thin } else { 0.0 };
        let (width, mark, lined, plus) = (stack.width, self.mark, self.lined, room.dp(ICON_S));
        let look = Look::paint(|painter| {
            match mark {
                Mark::None => {}
                Mark::Dot(color) => painter.fill(Rect::new(out, (inner - dot) / 2.0, dot, dot), dot / 2.0, color),
                Mark::Plus => {
                    painter.icon(Icon::Plus, (starting(Icon::Plus, plus, out), inner / 2.0), plus, 0.0, colors.ink_2)
                }
                Mark::Icon(icon) => painter.icon(icon, (out + dot / 2.0, inner / 2.0), plus, 0.0, colors.ink),
            }
            name.draw(painter, (out + left, (inner - name.height()) / 2.0), width, Side::Start, colors.ink);
            value.draw(painter, (out, (inner - value.height()) / 2.0), width, Side::End, colors.ink_3);
            if lined {
                painter.fill(Rect::new(out, height - thin, width, thin), 0.0, colors.line);
            }
        });
        let rect = Rect::new(stack.left - out, stack.y, width + out * 2.0, height);
        let mut item = Item::new(self.id, rect, look).act(self.act, Press::Wide).node(Role::Button, self.name);
        if let Some(node) = item.node.as_mut().filter(|_| !self.value.is_empty()) {
            node.value = Some(self.value);
        }
        stack.items.push(item);
        stack.y += height;
    }
}
