//! 목록에서 연 기록.

use verbatim_core::ipc::Event;

use crate::{
    data::Data,
    item::{Act, Drag, Id},
    page::{Page, Plan, Room},
    pages::{dictation::Paper, sound},
    reading::Source,
    stage::Time,
};

pub struct Record {
    id: u64,
    paper: Paper,
}

impl Record {
    pub fn new(id: u64) -> Self {
        Self { id, paper: Paper::new(false) }
    }

    /// 아직 받지 못했거나 다른 기록이면 비어 있다.
    fn source(id: u64, data: &Data) -> Source<'_> {
        let record = data.record.as_ref().filter(|record| record.id == id);
        let (segments, names) = record.map_or((&[][..], &[][..]), |record| (&record.segments, &record.names));
        Source { record: id, segments, names, live: false, unheard: None }
    }
}

impl Page for Record {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        // 아래에 탭이 있는 막대가 있다.
        let foot = room.insets[2] + room.dp(64.0 + 20.0);
        self.paper.ready = data.record.as_ref().is_some_and(|record| record.id == self.id);
        let sound = self.paper.ear.sound(self.id, data.tape_ms(self.id), data, room.now);
        let plan = self.paper.lay(Self::source(self.id, data), sound, foot, data, room);
        Plan { name: "기록".to_owned(), ..plan }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        sound::act(name, self.id, data).unwrap_or_else(|| self.paper.act(name, number, Self::source(self.id, data)))
    }

    fn touched(&mut self, id: Id, at: Option<(f32, f32)>) {
        self.paper.reading.touched(id, at);
    }

    fn whole_text(&self, data: &Data) -> Option<String> {
        Some(Self::source(self.id, data).whole_text(self.paper.reading.as_it_was()))
    }

    fn deselected(&mut self) {
        self.paper.reading.deselected();
    }

    fn dragged(&mut self, id: Id, drag: Drag, _: &Data, _: Time) -> Vec<Act> {
        self.paper.reading.dragged(id, drag);
        Vec::new()
    }

    fn returned(&mut self) -> Vec<Act> {
        self.paper.reading.returned();
        Vec::new()
    }

    fn changed(&mut self, event: &Event, data: &Data, now: Time) -> Vec<Act> {
        self.paper.changed(event, Self::source(self.id, data), now);
        Vec::new()
    }
}
