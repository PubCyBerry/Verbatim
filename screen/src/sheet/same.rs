//! 같은 말이 여러 가지로 적힌 것 같은 묶음을 하나씩 묻는 패널의 내용. 바른 말을 고르고, 이어서 그 말로 고칠 모양을 고른다.

use std::collections::HashSet;
use verbatim_core::tokens::{ICON_M, REACH, S3, S4, TALL_ROW};

use verbatim_core::{
    dictionary,
    haptic::Haptic,
    ipc::Command,
    paint::{Icon, Rect},
    say::{self, terms},
    spellings::{Spelling, Spellings},
};

use super::{Body, fixing::Written};
use crate::{
    data::Data,
    item::{Act, Id, Item, Keys, Look, Order, Press, Role},
    page::Room,
    stage::Time,
    widgets::{BODY, Button, Input, Kind, LABEL, Living, Row, Side, Stack, Words, pair, starting},
};

pub struct Same {
    record: u64,
    groups: Vec<Spellings>,
    /// 지금 묻는 묶음.
    at: usize,
    step: Step,
    /// 바른 말로 적은 글.
    draft: String,
    /// 고칠 모양의 자리.
    chosen: HashSet<usize>,
    /// 고쳐도 사전에는 넣지 않기로 한 모양의 자리.
    unlisted: HashSet<usize>,
    /// 바로 앞의 묶음에서 한 일. 되돌릴 수 있게 맨 위에 보여 준다.
    done: Option<Done>,
    living: Living,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// 바르게 적힌 것을 고른다.
    Pick,
    /// 바른 말을 적는다.
    Write,
    /// `draft`로 고칠 모양을 고른다. 바른 말을 적었으면 `written`이 참이다.
    Check { written: bool },
}

#[derive(Clone, Copy)]
enum Done {
    Fixed(usize),
    Apart,
}

impl Same {
    pub fn new(record: u64, groups: Vec<Spellings>) -> Self {
        Self {
            record,
            groups,
            at: 0,
            step: Step::Pick,
            draft: String::new(),
            chosen: HashSet::new(),
            unlisted: HashSet::new(),
            done: None,
            living: Living::default(),
        }
    }

    fn forms(&self) -> &[Spelling] {
        self.groups.get(self.at).map_or(&[], |group| &group.forms)
    }

    fn right(&self) -> &str {
        self.draft.trim()
    }

    /// 바른 말을 정했다. 나머지 모양을 모두 골라 둔다.
    fn check(&mut self, written: bool) -> Vec<Act> {
        if self.right().is_empty() {
            return Vec::new();
        }
        let wrong = |(at, spelling): (usize, &Spelling)| (spelling.form != self.right()).then_some(at);
        self.chosen = self.forms().iter().enumerate().filter_map(wrong).collect();
        self.unlisted.clear();
        self.step = Step::Check { written };
        vec![Act::Do(Order::Feel(Haptic::Tick))]
    }

    /// 고른 모양과 그 자리. 많이 나온 것부터다.
    fn picked(&self) -> impl Iterator<Item = (usize, &Spelling)> {
        self.forms().iter().enumerate().filter(|(at, _)| self.chosen.contains(at))
    }

    fn count(&self) -> usize {
        self.picked().map(|(_, spelling)| spelling.count).sum()
    }

    /// 고친 뒤에 사전의 "잘못 인식되는 표기"에 넣을 수 있는 모양과 그 자리.
    fn heard<'a>(&'a self, data: &'a Data) -> impl Iterator<Item = (usize, &'a str)> {
        let right = self.right();
        let worth = dictionary::is_worth_listing(right);
        let can = move |form: &str| worth && dictionary::can_be_heard(&data.dictionary, right, form);
        self.picked().map(|(at, spelling)| (at, spelling.form.as_str())).filter(move |(_, form)| can(form))
    }

    /// 다음 묶음으로 넘어간다. 마지막이었으면 창을 닫는다.
    fn next(&mut self, done: Done) -> Option<Act> {
        self.at += 1;
        (self.step, self.done) = (Step::Pick, Some(done));
        self.draft.clear();
        (self.at >= self.groups.len()).then_some(Act::Back)
    }

    /// 바로 앞의 묶음에서 한 일을 되돌리고 그 묶음을 다시 묻는다.
    fn undo(&mut self) -> Vec<Act> {
        let Some(done) = self.done.take() else { return Vec::new() };
        self.at = self.at.saturating_sub(1);
        self.step = Step::Pick;
        self.draft.clear();
        let command = match done {
            Done::Fixed(_) => Command::UndoFix,
            Done::Apart => Command::UndoKeepApart(self.record),
        };
        vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Do(Order::Ask(command))]
    }

    /// 앞에서 한 일과 되돌리는 버튼. 화면 아래의 알림은 이 창의 버튼을 가린다.
    fn told(done: Done, stack: &mut Stack, room: &mut Room) {
        let told = match done {
            Done::Fixed(count) => say::sheets::fixed_places(count),
            Done::Apart => say::sheets::kept_apart().to_owned(),
        };
        let (pad, colors) = (room.dp(S4), room.colors);
        let undo = Words::single(terms::undo(), LABEL, room);
        let inside = stack.width - pad * 2.0;
        let text = Words::new(&told, LABEL, inside - undo.width() - pad, room);
        let height = room.dp(REACH).max(text.height() + room.dp(S3) * 2.0);
        let width = stack.width;
        let look = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, width, height), pad, colors.fill);
            let top = |words: &Words| (height - words.height()) / 2.0;
            text.draw(painter, (pad, top(&text)), inside, Side::Start, colors.ink);
            undo.draw(painter, (pad, top(&undo)), inside, Side::End, colors.accent);
        });
        let rect = Rect::new(stack.left, stack.y, width, height);
        let item = Item::new(Id::one("undo"), rect, look).act(Act::Own("undo", 0), Press::Wide);
        stack.items.push(item.node(Role::Button, format!("{told}, {}", terms::undo())));
        stack.y += height;
        stack.space(16.0, room);
    }

    /// 바른 말을 직접 적는 줄.
    fn write_row(stack: &mut Stack, room: &mut Room) {
        let (glyph, gap, colors) = (room.dp(ICON_M), room.dp(S3), room.colors);
        // 위의 글과 왼쪽 끝이 같게 칠한 부분을 맞춘다.
        let (center, start) = (starting(Icon::Fix, glyph, 0.0), Icon::Fix.ink().w * glyph / Icon::BOX + gap);
        let width = stack.width;
        let name = Words::new(say::sheets::type_it(), BODY, width - start, room);
        let height = room.dp(TALL_ROW).max(name.height() + room.dp(S4) * 2.0);
        let look = Look::paint(|painter| {
            painter.icon(Icon::Fix, (center, height / 2.0), glyph, 0.0, colors.ink_2);
            let top = (height - name.height()) / 2.0;
            name.draw(painter, (start, top), width - start, Side::Start, colors.ink);
        });
        let rect = Rect::new(stack.left, stack.y, width, height);
        let item = Item::new(Id::one("write"), rect, look).act(Act::Own("write", 0), Press::Wide);
        stack.items.push(item.node(Role::Button, say::sheets::type_it()));
        stack.y += height;
    }
}

impl Body for Same {
    fn title(&self, _: &Data) -> String {
        match self.step {
            Step::Pick => say::sheets::same_word(),
            Step::Write => say::sheets::right_word(),
            Step::Check { .. } => say::sheets::similar(),
        }
        .to_owned()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        let ink = room.colors.ink_2;
        match self.step {
            Step::Pick => {
                if let Some(done) = self.done {
                    stack.space(8.0, room);
                    Self::told(done, &mut stack, room);
                }
                stack.words(
                    Id::one("detail"),
                    &say::sheets::pick_right(self.at + 1, self.groups.len()),
                    LABEL,
                    ink,
                    room,
                );
                stack.space(8.0, room);
                for (at, spelling) in self.forms().iter().enumerate() {
                    let id = Id("form", (self.at * 1_000 + at) as u64);
                    Written::of(spelling, None).push(id, Act::Own("form", at as u64), true, &mut stack, room);
                }
                Self::write_row(&mut stack, room);
            }
            Step::Write => {
                stack.space(12.0, room);
                let (hint, value) = (say::sheets::name_or_term(), self.draft.as_str());
                let input = Input {
                    name: say::sheets::right_word(),
                    hint,
                    value,
                    keys: Keys::Done,
                    opens: true,
                    private: false,
                };
                let input = input.place(Id::one("right"), 0, (0.0, stack.y, width), room);
                stack.y += input[0].rect.h;
                stack.items.extend(input);
            }
            Step::Check { .. } => {
                let detail = say::sheets::fixed_together(self.right());
                stack.words(Id::one("detail"), &detail, LABEL, ink, room);
                stack.space(8.0, room);
                let right = self.right();
                let wrong: Vec<_> = self.forms().iter().enumerate().filter(|(_, s)| s.form != right).collect();
                let last = wrong.len().saturating_sub(1);
                for (i, (at, spelling)) in wrong.into_iter().enumerate() {
                    let written = Written::of(spelling, Some(self.chosen.contains(&at)));
                    let act = Act::Own("form", at as u64);
                    written.push(Id("wrong", at as u64), act, i < last, &mut stack, room);
                }
                let row = |(at, form): (usize, &str)| Row::new(at as u64, form).switch(!self.unlisted.contains(&at));
                let rows = self.heard(data).map(row).collect();
                let title = say::sheets::always_change(self.right());
                stack.group(&title, rows, &mut self.living, room);
            }
        }
        (stack.items, stack.y)
    }

    fn foot(&mut self, width: f32, room: &mut Room) -> Option<(Vec<Item>, f32)> {
        let back = || Button::new(Id::one("step-back"), terms::back(), Act::Own("step-back", 0));
        match self.step {
            Step::Pick => {
                let apart = Button::new(Id::one("apart"), say::sheets::different_words(), Act::Own("apart", 0));
                let height = apart.height(width, room);
                Some((vec![apart.place((0.0, 0.0), Some(width), room)], height))
            }
            Step::Write => {
                let next = Button::new(Id::one("next"), say::sheets::next(), Act::Own("next", 0));
                Some(pair(back(), next.kind(Kind::Primary).enabled(!self.right().is_empty()), width, room))
            }
            Step::Check { .. } => {
                let count = self.count();
                let name = if count == 0 { terms::fix().to_owned() } else { say::sheets::fix_places(count) };
                let fix = Button::new(Id::one("fix"), name, Act::Own("fix", 0));
                Some(pair(back(), fix.kind(Kind::Primary).enabled(count > 0), width, room))
            }
        }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let at = number as usize;
        let tick = || vec![Act::Do(Order::Feel(Haptic::Tick))];
        match (name, self.step) {
            ("undo", _) => self.undo(),
            ("form", Step::Pick) => {
                let Some(spelling) = self.forms().get(at) else { return Vec::new() };
                self.draft = spelling.form.clone();
                self.check(false)
            }
            ("form", Step::Check { .. }) => {
                if !self.chosen.remove(&at) {
                    self.chosen.insert(at);
                }
                tick()
            }
            ("switch", _) => {
                let on = self.unlisted.remove(&at);
                if !on {
                    self.unlisted.insert(at);
                }
                vec![Act::Do(Order::Feel(if on { Haptic::On } else { Haptic::Off }))]
            }
            ("write", _) => {
                self.step = Step::Write;
                tick()
            }
            ("next", _) => self.check(true),
            ("step-back", step) => {
                self.step = if step == (Step::Check { written: true }) { Step::Write } else { Step::Pick };
                if self.step == Step::Pick {
                    self.draft.clear();
                }
                tick()
            }
            ("apart", _) => {
                let forms = self.forms().iter().map(|spelling| spelling.form.clone()).collect();
                let record = self.record;
                let mut acts = tick();
                acts.push(Act::Do(Order::Ask(Command::KeepApart { record, forms })));
                if let Some(close) = self.next(Done::Apart) {
                    let text = say::sheets::kept_apart().to_owned();
                    acts.extend([close, Act::Notice { text, undo: Some(Command::UndoKeepApart(record)) }]);
                }
                acts
            }
            ("fix", _) if self.count() > 0 => {
                let count = self.count();
                let spellings = self.picked().map(|(_, spelling)| spelling.clone()).collect();
                let listed = self.heard(data).filter(|(at, _)| !self.unlisted.contains(at));
                let listed = listed.map(|(_, form)| form.to_owned()).collect();
                let right = self.right().to_owned();
                let command = Command::FixSpellings { record: self.record, right, spellings, listed };
                // 마지막 묶음이면 창이 닫힌 뒤에 화면이 알린다.
                let close = self.next(Done::Fixed(count));
                [Act::Do(Order::Ask(command))].into_iter().chain(close).collect()
            }
            _ => Vec::new(),
        }
    }

    fn typed(&mut self, _: Id, text: &str) {
        text.clone_into(&mut self.draft);
    }

    fn submitted(&mut self, _: Id) -> Vec<Act> {
        self.check(true)
    }
}
