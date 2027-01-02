//! 화자의 이름과, 그 화자가 사용자인지를 정하는 패널의 내용.

use verbatim_core::tokens::S3;
use verbatim_core::{
    ipc::Command,
    moves::Reach,
    people::Known,
    record::speaker_name,
    say::{self, terms},
    speaker::Cast,
};

use super::Body;
use crate::{
    avatar::{Avatar, Folk, Size},
    data::Data,
    item::{Act, Id, Item, Keys, Look, Order},
    page::Room,
    stage::Time,
    widgets::{Button, Input, Kind, LABEL, Living, Row, Stack, flip, pills, shortened},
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
    /// 고를 수 있게 보인, 목소리를 아는 사람의 이름.
    known: Vec<String>,
}

/// 한 번에 보이는 아는 사람의 수.
const MOST_KNOWN: usize = 6;

impl Naming {
    pub fn new(record: u64, speaker: i32, data: &Data) -> Self {
        let given = data.source(record).1.iter().find(|(number, _)| *number == speaker);
        let draft = given.map(|(_, name)| name.clone()).unwrap_or_default();
        Self { record, speaker, draft, twin: None, merging: false, living: Living::default(), known: Vec::new() }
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

    /// 이 화자일 수 있는 아는 사람. 적은 글자로 시작하는 이름만 남기고, 많이 대화한 사람부터 둔다. 이 기록의 다른 화자가 쓰는 이름은 뺀다.
    fn choices(&self, data: &Data) -> Vec<String> {
        let (names, draft) = (data.source(self.record).1, self.draft.trim().to_lowercase());
        let used = |name: &str| names.iter().any(|(other, given)| *other != self.speaker && given == name);
        let fits = |known: &&Known| {
            let name = known.name.to_lowercase();
            name.starts_with(&draft) && name != draft && !used(&known.name)
        };
        let mut known: Vec<&Known> = data.people.iter().filter(fits).collect();
        known.sort_by_key(|known| std::cmp::Reverse(known.talks));
        known.into_iter().take(MOST_KNOWN).map(|known| known.name.clone()).collect()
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

/// 이름이 길면 줄여 적는다. 버튼이 창의 폭을 다 채우지 않아 여럿 가운데 하나로 보인다.
fn fitted(name: &str, width: f32, room: &mut Room) -> String {
    String::from_utf16_lossy(shortened(name, LABEL, width * 0.75, room).letters.units())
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
        let me = data.me(self.record);
        // 적는 동안 그림의 글자도 함께 바뀐다.
        let draft = [(self.speaker, self.draft.clone())];
        let shown = if self.draft.trim().is_empty() { &[][..] } else { &draft[..] };
        let avatar = Avatar::new(self.speaker, Folk { names: shown, speakers: &speakers, me }, Size::L, room);
        let (size, hint) = (Size::L.of(room), speaker_name(&[], self.speaker));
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
        self.known = self.choices(data);
        if !self.known.is_empty() {
            stack.space(8.0, room);
            let names: Vec<String> = self.known.iter().map(|name| fitted(name, width, room)).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let (items, height) = pills("known", &names, usize::MAX, (0.0, stack.y), width, room);
            stack.items.extend(items);
            stack.y += height;
        }
        // 화자가 한 명이면 말풍선이 아니라 글로 보이고, 합칠 사람도 없다.
        if speakers.len() > 1 && speakers.contains(&self.speaker) {
            let own = data.me(self.record) == Some(self.speaker);
            let own = Row::new(OWN, say::sheets::mark_as_me()).switch(own);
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
            "known" => {
                self.known.get(number as usize).cloned().into_iter().for_each(|name| self.draft = name);
                self.save()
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
