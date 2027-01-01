//! 기록의 글을 고치는 창과, 비슷하게 잘못 적힌 곳을 골라 함께 고치는 창의 내용.

use std::collections::HashSet;
use verbatim_core::tokens::{HAIR, ICON_L, S3};

use verbatim_core::{
    alike::{self, Form, Offer},
    dictionary,
    haptic::Haptic,
    ipc::Command,
    paint::{Face, Icon, Rect},
    say::{self, terms},
    spellings::Spelling,
};

use super::Body;
use crate::{
    data::Data,
    item::{Act, Id, Item, Keys, Look, Order, Press, Role},
    page::{Chosen, Room},
    stage::Time,
    widgets::{BODY, Button, CAPTION, Input, Kind, LABEL, Living, NUMBER, Row, Side, Stack, Words, pair, shortened},
};

pub struct Fixing {
    chosen: Chosen,
    /// 구간의 글.
    text: String,
    draft: String,
    /// 사전에 넣을지를 사용자가 정했으면 그 값. 정하지 않았으면 고친 낱말을 보고 정한다.
    listed: Option<bool>,
    living: Living,
}

impl Fixing {
    pub fn new(chosen: Chosen, data: &Data) -> Self {
        let segments = data.source(chosen.record).0;
        let text = segments.iter().find(|segment| segment.id == chosen.segment).map(|segment| segment.text.clone());
        let draft = chosen.old.clone();
        Self { chosen, text: text.unwrap_or_default(), draft, listed: None, living: Living::default() }
    }

    /// 사전에 넣을 낱말. 낱말 하나를 고친 것이 아니면 `None`이다.
    fn word(&self) -> Option<String> {
        alike::pair(&self.text, self.chosen.range.clone(), self.draft.trim()).map(|(_, right)| right)
    }

    fn listed(&self) -> bool {
        let word = self.word();
        word.is_some_and(|word| self.listed.unwrap_or_else(|| dictionary::is_worth_listing(&word)))
    }

    /// 고친 것이 있고 비어 있지 않은지 여부.
    fn ready(&self) -> bool {
        let draft = self.draft.trim();
        !draft.is_empty() && draft != self.chosen.old
    }

    fn save(&self) -> Vec<Act> {
        if !self.ready() {
            return Vec::new();
        }
        let Chosen { record, segment, range, old } = self.chosen.clone();
        let (start, end, text) = (range.start, range.end, self.draft.trim().to_owned());
        let command = Command::FixText { record, segment, start, end, old, text, listed: self.listed() };
        vec![Act::Do(Order::Ask(command)), Act::Back]
    }
}

impl Body for Fixing {
    fn title(&self, _: &Data) -> String {
        terms::fix().to_owned()
    }

    fn lay(&mut self, _: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        stack.space(12.0, room);
        let input = Input {
            name: say::sheets::text_to_fix(),
            hint: "",
            value: &self.draft,
            keys: Keys::Done,
            opens: true,
            private: false,
        };
        let input = input.place(Id::one("fixed"), 0, (0.0, stack.y, width), room);
        stack.y += input[0].rect.h;
        stack.items.extend(input);
        stack.space(16.0, room);
        let word = self.word();
        let row = Row::new(0, say::sheets::also_in_dictionary()).switch(self.listed()).enabled(word.is_some());
        let row = row.detail(word.unwrap_or_default());
        stack.block(vec![row], &mut self.living, room);
        stack.space(16.0, room);
        let save =
            Button::new(Id::one("save"), terms::fix(), Act::Own("save", 0)).kind(Kind::Primary).enabled(self.ready());
        stack.button(save, room);
        (stack.items, stack.y)
    }

    fn act(&mut self, name: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        match name {
            "switch" => {
                let on = !self.listed();
                self.listed = Some(on);
                vec![Act::Do(Order::Feel(if on { Haptic::On } else { Haptic::Off }))]
            }
            "save" => self.save(),
            _ => Vec::new(),
        }
    }

    fn typed(&mut self, _: Id, text: &str) {
        text.clone_into(&mut self.draft);
    }

    fn submitted(&mut self, _: Id) -> Vec<Act> {
        self.save()
    }
}

/// 비슷하게 잘못 적힌 모양의 목록.
pub struct Similar {
    offer: Offer,
    /// 고른 줄.
    chosen: HashSet<usize>,
    /// 고쳐도 사전에는 넣지 않기로 한 모양의 번호. [`Self::heard`]의 것이다.
    unlisted: HashSet<u64>,
    living: Living,
}

/// 줄의 가장 작은 높이, 위와 아래, 고른 표시의 지름과 그 왼쪽의 폭(dp).
const ROW: f32 = 60.0;
const PAD: f32 = S3;
const MARK: f32 = ICON_L;
const GAP: f32 = S3;

/// 모양 하나와 그 모양이 나온 수, 처음 나온 곳의 글을 적은 줄.
pub(super) struct Written<'a> {
    form: &'a str,
    count: usize,
    around: String,
    /// 고르고 뺄 수 있는 줄이면 골랐는지 여부.
    on: Option<bool>,
}

impl<'a> Written<'a> {
    pub fn of(Spelling { form, count, before, after, .. }: &'a Spelling, on: Option<bool>) -> Self {
        Self { form, count: *count, around: format!("{before}{form}{after}"), on }
    }

    pub fn push(self, id: Id, act: Act, lined: bool, stack: &mut Stack, room: &mut Room) {
        let Self { form, count, around, on } = self;
        let around = around.trim();
        let (pad, mark, gap, colors) = (room.dp(PAD), room.dp(MARK), room.dp(GAP), room.colors);
        let width = stack.width;
        let number = Words::single(&say::sheets::places(count), NUMBER, room);
        let beside = on.map_or(0.0, |_| mark + gap) + number.width() + gap;
        let name = Words::new(form, Face { strong: true, ..BODY }, width - beside, room);
        let below = shortened(around, CAPTION, width - beside, room);
        let (caption, thin) = (room.metrics(CAPTION), room.dp(HAIR).max(1.0));
        let written = name.height() + caption.line;
        let inner = room.dp(ROW).max(written + pad * 2.0);
        let height = inner + if lined { thin } else { 0.0 };
        let look = Look::paint(|painter| {
            let top = (inner - written) / 2.0;
            name.draw(painter, (0.0, top), width - beside, Side::Start, colors.ink);
            let baseline = top + name.height() + caption.baseline;
            painter.glyphs(&below.letters, 0..below.letters.units().len(), 0.0, baseline, CAPTION, colors.ink_2);
            let left = width - beside + gap;
            number.draw(painter, (left, (inner - number.height()) / 2.0), number.width(), Side::Start, colors.ink_2);
            if let Some(on) = on {
                let circle = Rect::new(width - mark, (inner - mark) / 2.0, mark, mark);
                painter.fill(circle, mark / 2.0, if on { colors.accent } else { colors.fill });
                if on {
                    let center = (circle.x + mark / 2.0, circle.y + mark / 2.0);
                    painter.icon(Icon::Check, center, mark * 0.7, 0.0, colors.on_ink);
                }
            }
            if lined {
                painter.fill(Rect::new(0.0, height - thin, width, thin), 0.0, colors.line);
            }
        });
        let rect = Rect::new(stack.left, stack.y, width, height);
        let role = if on.is_some() { Role::Switch } else { Role::Button };
        let mut item = Item::new(id, rect, look).act(act, Press::Wide);
        item = item.node(role, format!("{form}, {}, {around}", say::sheets::places(count)));
        if let Some(node) = &mut item.node {
            node.on = on;
        }
        stack.items.push(item);
        stack.y += height;
    }
}

impl Similar {
    pub fn new(offer: Offer) -> Self {
        let chosen = offer.forms.iter().enumerate().filter(|(_, form)| form.likely).map(|(at, _)| at).collect();
        Self { offer, chosen, unlisted: HashSet::new(), living: Living::default() }
    }

    /// 지금 고른 대로 고치면 사전의 "잘못 인식되는 표기"에 넣을 수 있는 모양과 그 번호. 고치기 전의 모양이 0번이다.
    fn heard(&self) -> Vec<(u64, &str)> {
        let Offer { wrong, listed, listable, forms, .. } = &self.offer;
        if !listed || self.chosen.is_empty() {
            return Vec::new();
        }
        let first = listable.then_some((0, wrong.as_str()));
        let chosen = forms.iter().enumerate().filter(|(at, form)| form.listable && self.chosen.contains(at));
        first.into_iter().chain(chosen.map(|(at, form)| (at as u64 + 1, form.form.as_str()))).collect()
    }

    /// 고른 모양으로 적힌 곳의 수.
    fn count(&self) -> usize {
        self.chosen.iter().map(|&at| self.offer.forms[at].count).sum()
    }
}

impl Body for Similar {
    fn title(&self, _: &Data) -> String {
        say::sheets::similar().to_owned()
    }

    fn lay(&mut self, _: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        let detail = say::sheets::fixed_together(&self.offer.right);
        stack.words(Id::one("detail"), &detail, LABEL, room.colors.ink_2, room);
        stack.space(8.0, room);
        let last = self.offer.forms.len().saturating_sub(1);
        for (at, form) in self.offer.forms.iter().enumerate() {
            let Form { form, count, before, after, .. } = form;
            let around = format!("{before}{form}{after}");
            let written = Written { form, count: *count, around, on: Some(self.chosen.contains(&at)) };
            written.push(Id("form", at as u64), Act::Own("form", at as u64), at < last, &mut stack, room);
        }
        let row = |(number, form): (u64, &str)| Row::new(number, form).switch(!self.unlisted.contains(&number));
        let rows = self.heard().into_iter().map(row).collect();
        let title = say::sheets::always_change(&self.offer.right);
        stack.group(&title, rows, &mut self.living, room);
        (stack.items, stack.y)
    }

    fn foot(&mut self, width: f32, room: &mut Room) -> Option<(Vec<Item>, f32)> {
        let count = self.count();
        let leave = Button::new(Id::one("leave"), say::sheets::leave_as_is(), Act::Back);
        let name = if count == 0 { terms::fix().to_owned() } else { say::sheets::fix_places(count) };
        let fix = Button::new(Id::one("fix"), name, Act::Own("fix", 0)).kind(Kind::Primary).enabled(count > 0);
        Some(pair(leave, fix, width, room))
    }

    fn act(&mut self, name: &'static str, number: u64, _: &Data, _: Time) -> Vec<Act> {
        match name {
            "form" => {
                let at = number as usize;
                if !self.chosen.remove(&at) && at < self.offer.forms.len() {
                    self.chosen.insert(at);
                }
                vec![Act::Do(Order::Feel(Haptic::Tick))]
            }
            "switch" => {
                let on = self.unlisted.remove(&number);
                if !on {
                    self.unlisted.insert(number);
                }
                vec![Act::Do(Order::Feel(if on { Haptic::On } else { Haptic::Off }))]
            }
            "fix" if !self.chosen.is_empty() => {
                let chosen = self.offer.forms.iter().enumerate().filter(|(at, _)| self.chosen.contains(at));
                let forms = chosen.map(|(_, form)| form.form.clone()).collect();
                let heard = self.heard().into_iter().filter(|(number, _)| !self.unlisted.contains(number));
                let listed = heard.map(|(_, form)| form.to_owned()).collect();
                let Offer { record, wrong, right, .. } = self.offer.clone();
                let command = Command::FixAlike { record, wrong, right, forms, listed };
                vec![Act::Do(Order::Ask(command)), Act::Back]
            }
            _ => Vec::new(),
        }
    }
}
