//! 목록에서 연 기록.

use verbatim_core::{
    import::Origin,
    ipc::{Command, Event},
    say,
};

use crate::{
    cover::At,
    data::Data,
    item::{Act, Drag, Id, Order},
    page::{Chosen, Page, Plan, Room},
    pages::{
        dictation::Paper,
        sound::{self, Sound},
    },
    reading::Source,
    stage::Time,
};

/// 아래의 버튼과 그 아래의 빈 곳의 높이(dp).
const FOOT: f32 = 84.0;

pub struct Record {
    id: u64,
    paper: Paper,
    /// 이 기록의 음성 파일을 받아쓰고 있었는지 여부.
    working: bool,
    /// 받아쓰는 동안 앱이 알림을 보냈거나 사용자가 멈췄는지 여부. 글이 없는 까닭을 이미 안다.
    told: bool,
}

impl Record {
    pub fn new(id: u64) -> Self {
        Self { id, paper: Paper::new(false), working: false, told: false }
    }

    /// 아직 받지 못했거나 다른 기록이면 비어 있다.
    fn source(id: u64, data: &Data) -> Source<'_> {
        let record = data.record.as_ref().filter(|record| record.id == id);
        let (segments, names) = record.map_or((&[][..], &[][..]), |record| (&record.segments, &record.names));
        Source { record: id, segments, names, me: data.me(id), live: false, unheard: None, heard: None }
    }
}

impl Page for Record {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        // 아래에 탭이 있는 막대가 있다.
        let foot = room.insets[2] + room.dp(FOOT);
        self.paper.ready = data.record.as_ref().is_some_and(|record| record.id == self.id);
        let record = data.record.as_ref().filter(|record| record.id == self.id);
        let file: Option<&Origin> = record.and_then(|record| record.file.as_ref());
        let tape_ms = record.map_or(0, |record| record.tape_ms);
        let sound = self.paper.ear.sound(self.id, file, tape_ms, data, room.now);
        let sound = sound.or_else(|| record.map(sound::missing));
        self.working |= matches!(sound, Some(Sound::Importing { .. }));
        let plan = self.paper.lay(Self::source(self.id, data), sound, foot, data, room);
        Plan { name: say::common::transcript().to_owned(), ..plan }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        self.told |= name == "stop-import";
        sound::act(name, self.id, data).unwrap_or_else(|| self.paper.act(name, number, Self::source(self.id, data)))
    }

    fn touched(&mut self, id: Id, at: Option<(f32, f32)>) {
        self.paper.reading.touched(id, at);
    }

    fn chosen(&self, from: At, to: At, data: &Data) -> Option<Result<Chosen, &'static str>> {
        Some(self.paper.reading.chosen(Self::source(self.id, data), from, to))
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
        // 위에 다른 기록이 열렸다가 닫혔을 수 있다. 앱이 보낸 기록은 한 번에 하나만 두므로 다시 부른다.
        vec![Act::Do(Order::Ask(Command::OpenRecord(self.id)))]
    }

    fn changed(&mut self, event: &Event, data: &Data, now: Time) -> Vec<Act> {
        self.paper.changed(event, Self::source(self.id, data), now);
        let working = data.state.importing.as_ref().is_some_and(|file| file.record == self.id);
        let was = std::mem::replace(&mut self.working, working);
        self.told = matches!(event, Event::Notice(_)) || self.told && was;
        let silent = data.record.as_ref().is_some_and(|record| {
            record.id == self.id && record.segments.iter().all(|segment| segment.text.trim().is_empty())
        });
        if was && !working && silent {
            let notice = Act::Notice { text: say::records::nothing_heard().to_owned(), undo: None };
            // 글이 없으면 앱이 기록을 남기지 않는다. 글이 없던 녹음을 받아쓴 것이면 녹음은 남는다.
            let gone = data.record.as_ref().is_none_or(|record| record.tape_ms == 0);
            return (!self.told).then_some(notice).into_iter().chain(gone.then_some(Act::Back)).collect();
        }
        Vec::new()
    }
}
