//! 화자에게 이름을 붙이는 패널의 내용.

use verbatim_core::{ipc::Command, record::speaker_name};

use super::Body;
use crate::{
    data::Data,
    item::{Act, Id, Item, Keys, Order},
    page::Room,
    stage::Time,
    widgets::{Button, Input, Kind, Stack},
};

const TITLE: &str = "화자의 이름";

pub struct Naming {
    record: u64,
    speaker: i32,
    draft: String,
}

impl Naming {
    pub fn new(record: u64, speaker: i32, data: &Data) -> Self {
        let given = data.source(record).1.iter().find(|(number, _)| *number == speaker);
        Self { record, speaker, draft: given.map(|(_, name)| name.clone()).unwrap_or_default() }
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

    fn lay(&mut self, _: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        stack.space(16.0, room);
        let hint = speaker_name(&[], self.speaker);
        let input =
            Input { name: TITLE, hint: &hint, value: &self.draft, keys: Keys::Done, opens: true, private: false };
        let input = input.place(Id::one("name"), 0, (0.0, stack.y, width), room);
        stack.y += input[0].rect.h;
        stack.items.extend(input);
        stack.space(16.0, room);
        stack.button(Button::new(Id::one("save"), "저장", Act::Own("save", 0)).kind(Kind::Primary), room);
        (stack.items, stack.y)
    }

    fn act(&mut self, _: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        self.save()
    }

    fn typed(&mut self, _: Id, text: &str) {
        text.clone_into(&mut self.draft);
    }

    fn submitted(&mut self, _: Id) -> Vec<Act> {
        self.save()
    }
}
