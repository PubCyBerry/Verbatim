//! 화자의 이름과, 그 화자가 사용자인지를 정하는 패널의 내용.

use verbatim_core::tokens::S3;
use verbatim_core::{
    ipc::Command,
    moves::Reach,
    record::speaker_name,
    say::{self, terms},
    speaker::Cast,
};

use super::Body;
use crate::{
    avatar::Avatar,
    data::Data,
    item::{Act, Id, Item, Keys, Look, Order},
    page::Room,
    stage::Time,
    widgets::{Button, Input, Kind, LABEL, Living, Row, Stack, flip},
};

/// 줄의 번호. 합칠 화자의 줄은 그 화자의 번호를 쓰며, 0보다 크다.
const OWN: u64 = 0;
const MERGE: u64 = u64::MAX;

pub struct Naming {
    record: u64,
    speaker: i32,
    draft: String,
    /// 적은 이름을 이미 쓰는 다른 화자.
    twin: Option<i32>,
    /// 누구와 합칠지 고르는 중인지 여부.
    merging: bool,
    living: Living,
}

impl Naming {
    pub fn new(record: u64, speaker: i32, data: &Data) -> Self {
        let given = data.source(record).1.iter().find(|(number, _)| *number == speaker);
        let draft = given.map(|(_, name)| name.clone()).unwrap_or_default();
        Self { record, speaker, draft, twin: None, merging: false, living: Living::default() }
    }

    /// 기록에 나오는 화자.
    fn speakers(&self, data: &Data) -> Vec<i32> {
        let mut speakers: Vec<i32> =
            Cast::of(data.source(self.record).0).shares().iter().map(|(speaker, _)| *speaker).collect();
        speakers.sort_unstable();
        speakers
    }

    fn twin(&self, speakers: &[i32], data: &Data) -> Option<i32> {
        let names = data.source(self.record).1;
        let same = |&speaker: &i32| speaker != self.speaker && speaker_name(names, speaker) == self.draft.trim();
        speakers.contains(&self.speaker).then(|| speakers.iter().copied().find(same)).flatten()
    }

    fn join(&self, other: i32, name: &str) -> Vec<Act> {
        let record = self.record;
        let command = Command::MoveSpeaker { record, from: Some(self.speaker), to: Some(other), reach: Reach::All };
        let text = say::sheets::merged_into(name);
        let notice = Act::Notice { text, undo: Some(Command::UndoMoveSpeaker(record)) };
        vec![Act::Do(Order::Ask(command)), Act::Back, notice]
    }

    fn save(&self) -> Vec<Act> {
        let (record, speaker, name) = (self.record, self.speaker, self.draft.clone());
        vec![Act::Do(Order::Ask(Command::NameSpeaker { record, speaker, name })), Act::Back]
    }
}

impl Body for Naming {
    fn title(&self, data: &Data) -> String {
        if self.merging {
            return say::sheets::merge_with_whom(&speaker_name(data.source(self.record).1, self.speaker));
        }
        say::sheets::speaker_name().to_owned()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        let (speakers, names) = (self.speakers(data), data.source(self.record).1);
        if self.merging {
            let others = speakers.iter().copied().filter(|&other| other != self.speaker);
            let row =
                |other: i32| Row::new(other as u64, speaker_name(names, other)).opens(Act::Own("into", other as u64));
            stack.space(8.0, room);
            stack.block(others.map(row).collect(), &mut self.living, room);
            return (stack.items, stack.y);
        }
        stack.space(16.0, room);
        // 적는 동안 그림의 글자도 함께 바뀐다.
        let draft = [(self.speaker, self.draft.clone())];
        let shown = if self.draft.trim().is_empty() { &[][..] } else { &draft[..] };
        let avatar = Avatar::new(self.speaker, shown, &speakers, room);
        let (size, hint) = (Avatar::size(room), speaker_name(&[], self.speaker));
        let left = size + room.dp(S3);
        let input = Input {
            name: say::sheets::name(),
            hint: &hint,
            value: &self.draft,
            keys: Keys::Done,
            opens: false,
            private: false,
        };
        let input = input.place(Id::one("name"), 0, (left, stack.y, width - left), room);
        let height = input[0].rect.h.max(size);
        let look = Look::paint(|painter| avatar.draw(painter, (0.0, 0.0)));
        let at = verbatim_core::paint::Rect::new(0.0, stack.y + (input[0].rect.h - size) / 2.0, size, size);
        stack.items.push(Item::new(Id::one("avatar"), at, look));
        stack.items.extend(input);
        stack.y += height;
        self.twin = self.twin(&speakers, data);
        if self.twin.is_some() {
            // 이름이 같은 다른 사람일 수도 있다.
            stack.space(8.0, room);
            stack.words(Id::one("twin"), say::sheets::name_taken(), LABEL, room.colors.ink_2, room);
            stack.space(16.0, room);
            let join = Button::new(Id::one("join"), say::sheets::merge_into_one(), Act::Own("join", 0));
            stack.button(join.kind(Kind::Primary), room);
            stack.space(8.0, room);
            stack.button(Button::new(Id::one("save"), say::sheets::only_name(), Act::Own("save", 0)), room);
            return (stack.items, stack.y);
        }
        // 화자가 한 명이면 말풍선이 아니라 글로 보이고, 합칠 사람도 없다.
        if speakers.len() > 1 && speakers.contains(&self.speaker) {
            let own = data.me(self.record) == Some(self.speaker);
            let own = Row::new(OWN, say::sheets::mark_as_me()).detail(say::sheets::mark_as_me_note()).switch(own);
            let merge = Row::new(MERGE, say::sheets::merge()).opens(Act::Own("merge", 0));
            stack.space(16.0, room);
            stack.block(vec![own, merge], &mut self.living, room);
        }
        stack.space(16.0, room);
        stack.button(Button::new(Id::one("save"), terms::save(), Act::Own("save", 0)).kind(Kind::Primary), room);
        (stack.items, stack.y)
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        match name {
            "switch" => {
                let on = data.me(self.record) != Some(self.speaker);
                flip(on, Command::MarkOwn { record: self.record, speaker: on.then_some(self.speaker) })
            }
            "merge" => {
                self.merging = true;
                Vec::new()
            }
            "into" => self.join(number as i32, &speaker_name(data.source(self.record).1, number as i32)),
            "join" => self.twin.map_or_else(|| self.save(), |twin| self.join(twin, self.draft.trim())),
            _ => self.save(),
        }
    }

    fn typed(&mut self, _: Id, text: &str) {
        text.clone_into(&mut self.draft);
    }

    fn submitted(&mut self, _: Id) -> Vec<Act> {
        // 합칠지 이름만 붙일지는 버튼으로 고른다.
        if self.twin.is_some() { Vec::new() } else { self.save() }
    }
}
