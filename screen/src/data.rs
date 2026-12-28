//! 앱이 보낸 것. 페이지는 이것만 읽고 배치한다.

use verbatim_core::{
    dictionary::Entry,
    ipc::{Event, Level},
    phrases::Phrase,
    record::{Keep, Record, Summary, Usage},
    settings::Settings,
    state::{Segment, State},
};

/// 이 기기의 시간대로 읽은 시각.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    /// 1~12
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// 1970년 1월 1일부터 센 날의 번호. 요일과 며칠 전인지를 이것으로 구한다.
    pub days: i64,
}

/// 시각을 날짜로 바꾸는 것. 시간대는 운영체제가 안다.
pub trait Calendar {
    /// 지금(epoch ms).
    fn now(&self) -> u64;

    fn local(&self, epoch_ms: u64) -> Local;
}

pub struct Data {
    pub state: State,
    /// 지금 받아쓰고 있거나 방금 받아쓴 기록의 구간. 오래된 것부터 차례로.
    pub segments: Vec<Segment>,
    pub level: Level,
    /// 새것부터 차례로.
    pub records: Vec<Summary>,
    pub usage: Vec<Usage>,
    pub dictionary: Vec<Entry>,
    pub phrases: Vec<Phrase>,
    /// 목록에서 연 기록.
    pub record: Option<Record>,
    /// 찾은 기록의 번호. 찾고 있지 않으면 `None`.
    pub found: Option<Vec<u64>>,
    pub calendar: Box<dyn Calendar>,
}

impl Data {
    pub fn new(calendar: Box<dyn Calendar>) -> Self {
        Self {
            state: State::new(Settings::default()),
            segments: Vec::new(),
            level: Level::default(),
            records: Vec::new(),
            usage: Vec::new(),
            dictionary: Vec::new(),
            phrases: Vec::new(),
            record: None,
            found: None,
            calendar,
        }
    }

    /// 기록 `id`의 구간과 화자의 이름. 받아쓰고 있거나 방금 받아쓴 기록, 목록에서 연 기록이 아니면 비어 있다.
    pub fn source(&self, id: u64) -> (&[Segment], &[(i32, String)]) {
        if let Some(session) = self.state.session.as_ref().filter(|session| session.record == id) {
            return (&self.segments, &session.names);
        }
        let record = self.record.as_ref().filter(|record| record.id == id);
        record.map_or((&[], &[]), |record| (&record.segments, &record.names))
    }

    /// 기록 `id`와 함께 둔 소리의 길이. 소리가 없거나 지금 적고 있으면 0이다.
    pub fn tape_ms(&self, id: u64) -> u64 {
        if let Some(session) = self.state.session.as_ref().filter(|session| session.record == id) {
            return if self.state.dictating() || self.state.taping { 0 } else { session.tape_ms };
        }
        self.record.as_ref().filter(|record| record.id == id).map_or(0, |record| record.tape_ms)
    }

    /// 예: "21:40"
    pub fn clock(&self, epoch_ms: u64) -> String {
        let Local { hour, minute, .. } = self.calendar.local(epoch_ms);
        format!("{hour}:{minute:02}")
    }

    /// 예: "오늘", "어제", "12월 20일". 올해가 아니면 연도도 적는다.
    pub fn day_name(&self, epoch_ms: u64) -> String {
        let (date, today) = (self.calendar.local(epoch_ms), self.calendar.local(self.calendar.now()));
        match today.days - date.days {
            0 => "오늘".to_owned(),
            1 => "어제".to_owned(),
            _ if date.year == today.year => format!("{}월 {}일", date.month, date.day),
            _ => format!("{}년 {}월 {}일", date.year, date.month, date.day),
        }
    }

    /// 두는 기간을 이것으로 바꾸기 전에 묻는 말. [`Keep::asking`]이다.
    pub(crate) fn asking(&self, keep: Keep) -> Option<(String, String)> {
        let known = !self.state.reading_records;
        keep.asking(known.then_some(self.records.as_slice()), self.state.learned, self.calendar.now())
    }

    pub(crate) fn apply(&mut self, event: &Event) {
        match event {
            Event::State(state) => self.state = (**state).clone(),
            Event::Segments(segments) => self.segments.clone_from(segments),
            Event::Segment(segment) => match self.segments.iter_mut().find(|known| known.id == segment.id) {
                Some(known) => known.clone_from(segment),
                None => self.segments.push((**segment).clone()),
            },
            Event::Dropped(id) => self.segments.retain(|segment| segment.id != *id),
            Event::Level(level) => self.level = *level,
            Event::Records(records) => self.records.clone_from(records),
            Event::Usage(usage) => self.usage.clone_from(usage),
            Event::Record(record) => self.record = Some((**record).clone()),
            Event::Written { record, segments } => {
                if let Some(open) = self.record.as_mut().filter(|open| open.id == *record) {
                    for segment in segments {
                        match open.segments.iter_mut().find(|known| known.id == segment.id) {
                            Some(known) => known.clone_from(segment),
                            None => open.segments.push(segment.clone()),
                        }
                    }
                }
            }
            Event::Found(found) => self.found = Some(found.clone()),
            Event::Dictionary(entries) => self.dictionary.clone_from(entries),
            Event::Phrases(phrases) => self.phrases.clone_from(phrases),
            // 화면의 모양은 `Screen::resize`가, 알림과 뒤로 가기는 `Screen`이 받는다.
            Event::Notice(_) | Event::Look(_) | Event::Back | Event::Reopen => {}
        }
    }
}
