//! 화자에게 이름을 붙이는 패널의 내용.

use verbatim_core::{ipc::Command, moves::Reach, record::speaker_name, speaker::Cast};

use super::Body;
use crate::{
    data::Data,
    item::{Act, Id, Item, Keys, Order},
    page::Room,
    stage::Time,
    widgets::{Button, Input, Kind, LABEL, Stack},
};

const TITLE: &str = "화자의 이름";

pub struct Naming {
    record: u64,
    speaker: i32,
    draft: String,
    /// 적은 이름을 이미 쓰는 다른 화자.
    twin: Option<i32>,
}

impl Naming {
    pub fn new(record: u64, speaker: i32, data: &Data) -> Self {
        let given = data.source(record).1.iter().find(|(number, _)| *number == speaker);
        Self { record, speaker, draft: given.map(|(_, name)| name.clone()).unwrap_or_default(), twin: None }
    }

    fn twin(&self, data: &Data) -> Option<i32> {
        let (segments, names) = data.source(self.record);
        let speakers: Vec<i32> = Cast::of(segments).shares().iter().map(|(speaker, _)| *speaker).collect();
        let same = |&speaker: &i32| speaker != self.speaker && speaker_name(names, speaker) == self.draft.trim();
        speakers.contains(&self.speaker).then(|| speakers.iter().copied().find(same)).flatten()
    }

    fn join(&self, twin: i32) -> Vec<Act> {
        let (record, name) = (self.record, self.draft.trim());
        let command = Command::MoveSpeaker { record, from: Some(self.speaker), to: Some(twin), reach: Reach::All };
        let text = format!("{name}의 글로 합쳤습니다");
        let notice = Act::Notice { text, undo: Some(Command::UndoMoveSpeaker(record)) };
        vec![Act::Do(Order::Ask(command)), Act::Back, notice]
    }

    fn save(&self) -> Vec<Act> {
        let (record, speaker, name) = (self.record, self.speaker, self.draft.clone());
        vec![Act::Do(Order::Ask(Command::NameSpeaker { record, speaker, name })), Act::Back]
    }
}

impl Body for Naming {
    fn title(&self, _: &Data) -> String {
        TITLE.to_owned()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        stack.space(16.0, room);
        let hint = speaker_name(&[], self.speaker);
        let input =
            Input { name: TITLE, hint: &hint, value: &self.draft, keys: Keys::Done, opens: true, private: false };
        let input = input.place(Id::one("name"), 0, (0.0, stack.y, width), room);
        stack.y += input[0].rect.h;
        stack.items.extend(input);
        self.twin = self.twin(data);
        if self.twin.is_some() {
            // 이름이 같은 다른 사람일 수도 있다.
            stack.space(8.0, room);
            stack.words(Id::one("twin"), "이 이름을 쓰는 화자가 이미 있습니다", LABEL, room.colors.ink_2, room);
            stack.space(16.0, room);
            let join = Button::new(Id::one("join"), "한 사람으로 합치기", Act::Own("join", 0));
            stack.button(join.kind(Kind::Primary), room);
            stack.space(8.0, room);
            stack.button(Button::new(Id::one("save"), "이름만 붙이기", Act::Own("save", 0)), room);
            return (stack.items, stack.y);
        }
        stack.space(16.0, room);
        stack.button(Button::new(Id::one("save"), "저장", Act::Own("save", 0)).kind(Kind::Primary), room);
        (stack.items, stack.y)
    }

    fn act(&mut self, name: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        self.twin.filter(|_| name == "join").map_or_else(|| self.save(), |twin| self.join(twin))
    }

    fn typed(&mut self, _: Id, text: &str) {
        text.clone_into(&mut self.draft);
    }

    fn submitted(&mut self, _: Id) -> Vec<Act> {
        // 합칠지 이름만 붙일지는 버튼으로 고른다.
        if self.twin.is_some() { Vec::new() } else { self.save() }
    }
}
