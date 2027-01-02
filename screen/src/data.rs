//! 앱이 보낸 것. 페이지는 이것만 읽고 배치한다.

use verbatim_core::{
    dictionary::Entry,
    ending::stops_note,
    fmt,
    ipc::{Event, Level},
    lessons::Lesson,
    people::Known,
    phrases::Phrase,
    record::{Keep, Record, Source, Summary, Usage},
    say,
    settings::Settings,
    state::{Segment, State},
    trim::rest_ms,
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

/// 기억해 두는 기록의 수.
const SEEN: usize = 2;

pub struct Data {
    pub state: State,
    /// 지금 받아쓰고 있거나 방금 받아쓴 기록의 구간. 오래된 것부터 차례로.
    pub segments: Vec<Segment>,
    pub level: Level,
    /// 새것부터 차례로.
    pub records: Vec<Summary>,
    pub usage: Vec<Usage>,
    pub dictionary: Vec<Entry>,
    /// 사용자가 고친 낱말에서 배운 말.
    pub lessons: Vec<Lesson>,
    pub phrases: Vec<Phrase>,
    /// 목소리를 아는 사람.
    pub people: Vec<Known>,
    /// 목록에서 연 기록.
    pub record: Option<Record>,
    /// 그 앞에 열었던 기록. 새것이 뒤에 있다. 돌아왔을 때 앱의 답을 기다리는 동안 보여 준다.
    seen: Vec<Record>,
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
            lessons: Vec::new(),
            phrases: Vec::new(),
            people: Vec::new(),
            record: None,
            seen: Vec::new(),
            found: None,
            calendar,
        }
    }

    fn open(&mut self, record: Record) {
        self.seen.retain(|seen| seen.id != record.id);
        if let Some(before) = self.record.replace(record).filter(|before| !self.is_open(before.id)) {
            self.seen.push(before);
            // 견주는 두 기록과 그 앞의 하나면 충분하다.
            self.seen.drain(..self.seen.len().saturating_sub(SEEN));
        }
    }

    /// 앱이 보낸 기록 `id`. 보고 있는 사이에 앱이 다른 기록을 고쳐 보내면 [`Self::record`]가 그것으로 바뀌므로, 앞에 받은 것에서도
    /// 찾는다.
    pub fn known(&self, id: u64) -> Option<&Record> {
        self.record.iter().chain(&self.seen).find(|record| record.id == id)
    }

    fn is_open(&self, id: u64) -> bool {
        self.record.as_ref().is_some_and(|record| record.id == id)
    }

    /// 열었던 기록 `id`를 앱이 다시 보내기 전에 먼저 보인다.
    pub fn recall(&mut self, id: u64) {
        if let Some(at) = self.seen.iter().position(|seen| seen.id == id) {
            let record = self.seen.remove(at);
            self.open(record);
        }
    }

    /// 기록 `id`의 구간과 화자의 이름. 받아쓰고 있거나 방금 받아쓴 기록, 목록에서 연 기록이 아니면 비어 있다.
    pub fn source(&self, id: u64) -> (&[Segment], &[(i32, String)]) {
        if let Some(session) = self.state.session.as_ref().filter(|session| session.record == id) {
            return (&self.segments, &session.names);
        }
        let record = self.known(id);
        record.map_or((&[], &[]), |record| (&record.segments, &record.names))
    }

    /// 기록 `id`에서 사용자라고 표시한 화자.
    pub fn me(&self, id: u64) -> Option<i32> {
        match self.state.session.as_ref().filter(|session| session.record == id) {
            Some(session) => session.me,
            None => self.known(id)?.me(),
        }
    }

    /// 기록 `id`와 함께 둔 소리의 길이. 소리가 없거나 지금 적고 있으면 0이다.
    pub fn tape_ms(&self, id: u64) -> u64 {
        if let Some(session) = self.state.session.as_ref().filter(|session| session.record == id) {
            return if self.state.dictating() || self.state.taping { 0 } else { session.tape_ms };
        }
        self.known(id).map_or(0, |record| record.tape_ms)
    }

    /// 기록 `id`에서 끝난 것으로 본 때와, 그 뒤에 있는 글이나 소리의 길이(ms). 자를 것이 없거나 아직 듣고 있으면 `None`.
    pub fn cut_at(&self, id: u64) -> Option<(u64, u64)> {
        let session = self.state.session.as_ref().filter(|session| session.record == id);
        let record = self.known(id);
        let ended = match session {
            Some(session) => session.ended.filter(|_| !self.state.dictating() && !self.state.transcribing()),
            None => record?.ended,
        };
        Some((ended?, rest_ms(self.source(id).0, ended, self.tape_ms(id))?))
    }

    /// [`Self::cut_at`]을 적는 글. 예: "15:20", "43분을"
    pub fn cut(&self, id: u64) -> Option<(String, String)> {
        const MINUTE: u64 = 60_000;
        let (at, ms) = self.cut_at(id)?;
        let long = if ms < MINUTE { ms.min(MINUTE - 1_000) } else { (ms + MINUTE / 2) / MINUTE * MINUTE };
        Some((self.clock(at), fmt::duration(long)))
    }

    /// 녹음을 끝낼지 물은 것에 답이 없으면 언제 멈추는지. 예: "오후 3:24 종료 예정"
    pub fn stops_note(&self) -> Option<String> {
        let at = self.calendar.local(self.state.asks_end?.stops_at);
        Some(stops_note(at.hour, at.minute))
    }

    /// 기록 `id`를 어디에서 받아썼는지.
    pub fn kind(&self, id: u64) -> Source {
        let session = self.state.session.as_ref().filter(|session| session.record == id).map(|session| session.source);
        let record = self.known(id).map(|record| record.source);
        session.or(record).unwrap_or_default()
    }

    /// 기록 `id`를 다른 앱으로 보낼 때의 이름과 맨 위에 적는 줄. 음성 파일을 받아쓴 기록이면 파일의 이름이고, 아니면 말한 때다.
    pub fn heading(&self, id: u64) -> (String, String) {
        let record = self.known(id);
        let file = record.and_then(|record| record.file.as_ref());
        let spoken = self.source(id).0.iter().map(|segment| segment.audio_ms).sum();
        let length = [self.tape_ms(id), file.map_or(0, |file| file.done_ms), spoken].into_iter().find(|&ms| ms > 0);
        let length = fmt::duration(length.unwrap_or(0));
        if let Some(file) = file.filter(|file| !file.name.trim().is_empty()) {
            let stem = file.name.rsplit_once('.').map_or(&*file.name, |(stem, _)| stem);
            return (stem.to_owned(), format!("{}, {length}", file.name));
        }
        let Local { year, month, day, hour, minute, .. } = self.calendar.local(id);
        // 받는 앱에서 이름의 차례가 날짜의 차례가 되게 한다.
        let name = format!("{year}-{month:02}-{day:02} {hour:02}-{minute:02}");
        (name, say::records::heading(&say::records::date_of(year, month, day), &format!("{hour}:{minute:02}"), &length))
    }

    /// 예: "21:40"
    pub fn clock(&self, epoch_ms: u64) -> String {
        let Local { hour, minute, .. } = self.calendar.local(epoch_ms);
        format!("{hour}:{minute:02}")
    }

    /// 예: "12월 28일 월요일". 올해가 아니면 연도도 적는다.
    pub fn whole_day(&self, epoch_ms: u64) -> String {
        let (date, today) = (self.calendar.local(epoch_ms), self.calendar.local(self.calendar.now()));
        // 1970년 1월 1일은 목요일이다.
        let weekday = (date.days + 4).rem_euclid(7) as usize;
        say::records::on_weekday(&Self::date(&date, &today), weekday)
    }

    /// 예: "오늘", "어제", "12월 20일". 올해가 아니면 연도도 적는다.
    pub fn day_name(&self, epoch_ms: u64) -> String {
        let (date, today) = (self.calendar.local(epoch_ms), self.calendar.local(self.calendar.now()));
        match today.days - date.days {
            0 => say::records::today().to_owned(),
            1 => say::records::yesterday().to_owned(),
            _ => Self::date(&date, &today),
        }
    }

    /// 올해가 아니면 연도도 적은 날짜.
    fn date(date: &Local, today: &Local) -> String {
        if date.year == today.year {
            say::records::date(date.month, date.day)
        } else {
            say::records::date_of(date.year, date.month, date.day)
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
            Event::Records(records) => {
                self.records.clone_from(records);
                // 지운 기록의 글을 남겨 두지 않는다.
                self.seen.retain(|seen| records.iter().any(|record| record.id == seen.id));
            }
            Event::Usage(usage) => self.usage.clone_from(usage),
            Event::Record(record) => self.open((**record).clone()),
            Event::Written { record, segments } => {
                if let Some(open) = self.record.iter_mut().chain(&mut self.seen).find(|open| open.id == *record) {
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
            Event::Lessons(lessons) => self.lessons.clone_from(lessons),
            Event::Phrases(phrases) => self.phrases.clone_from(phrases),
            Event::People(people) => self.people.clone_from(people),
            // 화면의 모양은 `Screen::resize`가, 알림은 `Screen`이 받는다.
            Event::Alike(_)
            | Event::Trimmed { .. }
            | Event::Fixed { .. }
            | Event::Spellings { .. }
            | Event::SpellingsFixed(_)
            | Event::Tidied { .. }
            | Event::Divided { .. }
            | Event::CostsData(_)
            | Event::AsksToNotify(_)
            | Event::Notice(_)
            | Event::Denied(_)
            | Event::Reopen
            | Event::OpenSettings => {}
        }
    }
}
