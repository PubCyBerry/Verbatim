//! 앱이 보낸 상태. 값이 바뀌면 그 값을 쓰는 부분만 다시 그린다.

use std::{collections::HashMap, time::Duration};

use js_sys::Date;
use leptos::prelude::*;
use verbatim_core::{
    dictionary::Entry,
    ipc::{Command, Event, Look},
    phrases::Phrase,
    record::{Record, Summary, Usage},
    settings::Settings,
    state::{Segment, State},
};

use crate::{bridge, meter::Meter, shuffle::near_segments};

/// 잇달아 오는 구간을 모으는 시간. 말하는 동안 글이 늦게 보이지 않을 만큼 짧다.
const GATHER: Duration = Duration::from_millis(12);

/// 구간이 계속 와도 이만큼 기다렸으면 모은 것을 보여 준다(ms).
const LONGEST_MS: f64 = 150.0;

/// 한 번에 바꾸는, 화면에 보이지 않는 구간의 수.
const SLICE: usize = 8;

#[derive(Clone, Copy)]
pub struct Store {
    state: RwSignal<State>,
    /// 지금 받아쓰고 있거나 방금 받아쓴 기록의 구간. 오래된 것부터 차례로.
    pub pieces: RwSignal<Vec<Piece>>,
    pub meter: Meter,
    pub records: RwSignal<Vec<Summary>>,
    pub usage: RwSignal<Vec<Usage>>,
    pub dictionary: RwSignal<Vec<Entry>>,
    pub phrases: RwSignal<Vec<Phrase>>,
    /// 목록에서 연 기록.
    pub record: RwSignal<Option<Record>>,
    /// 찾은 기록의 번호. 찾고 있지 않으면 `None`.
    pub found: RwSignal<Option<Vec<u64>>>,
    /// 찾을 글이 적혀 있는지 여부.
    pub asks: StoredValue<bool>,
    pub toast: RwSignal<Option<Toast>>,
    /// 되돌린 글을 보여 주려고 받아쓰는 화면을 다시 연 횟수.
    pub reopened: RwSignal<u32>,
    /// 시스템의 키보드 설정에서 앱의 설정을 연 횟수.
    pub settings_opened: RwSignal<u32>,
    /// 화면 위에 열려 있는 창. 끝이 맨 위의 것이다.
    pub windows: RwSignal<Vec<RwSignal<bool>>>,
    pub look: RwSignal<Look>,
    /// 홈에서 마지막으로 보여 준 값. 다시 열었을 때 달라진 값만 움직인다.
    pub shown: StoredValue<Shown>,
    /// 받았지만 아직 보여 주지 않은 구간.
    waiting: StoredValue<Vec<Segment>>,
    /// 모으기 시작한 시각(epoch ms)과, 모은 구간을 보여 줄 타이머.
    gathering: StoredValue<Option<(f64, TimeoutHandle)>>,
}

#[derive(Clone, Default)]
pub struct Shown {
    pub texts: HashMap<&'static str, String>,
    /// 날마다 받아쓴 시간을 나타내는 막대의 높이. 0~1.
    pub bars: Vec<f64>,
}

/// 구간 하나와 그 내용이 바뀌는 것을 알리는 signal.
#[derive(Clone)]
pub struct Piece {
    pub id: i32,
    pub segment: ArcRwSignal<Segment>,
}

impl From<Segment> for Piece {
    fn from(segment: Segment) -> Self {
        Self { id: segment.id, segment: ArcRwSignal::new(segment) }
    }
}

/// 화면 아래에 잠깐 보이는 알림.
#[derive(Clone, PartialEq)]
pub struct Toast {
    pub text: String,
    /// 있으면 "되돌리기"를 함께 보여 주고, 누르면 이것을 앱에 보낸다.
    pub undo: Option<Command>,
}

impl Store {
    pub fn new() -> Self {
        Self {
            state: RwSignal::new(State::new(Settings::default())),
            pieces: RwSignal::default(),
            meter: Meter::new(),
            records: RwSignal::default(),
            usage: RwSignal::default(),
            dictionary: RwSignal::default(),
            phrases: RwSignal::default(),
            record: RwSignal::default(),
            found: RwSignal::default(),
            asks: StoredValue::default(),
            toast: RwSignal::default(),
            reopened: RwSignal::default(),
            settings_opened: RwSignal::default(),
            windows: RwSignal::default(),
            look: RwSignal::default(),
            shown: StoredValue::default(),
            waiting: StoredValue::default(),
            gathering: StoredValue::default(),
        }
    }

    pub fn apply(self, event: Event) {
        match event {
            Event::State(state) => {
                // 듣기가 끝난 뒤에도 막대가 사라지는 동안에는 파형을 보여 준다.
                if state.recording && !self.state.with_untracked(|before| before.recording) {
                    self.meter.clear();
                }
                self.state.set(*state);
            }
            Event::Segments(segments) => {
                self.waiting.update_value(Vec::clear);
                let pieces = segments.into_iter().map(|segment| {
                    let known = self.known(segment.id);
                    known.inspect(|p| p.segment.set(segment.clone())).unwrap_or_else(|| segment.into())
                });
                self.pieces.set(pieces.collect());
            }
            Event::Segment(segment) if self.known(segment.id).is_some() => self.wait(*segment),
            Event::Segment(segment) => self.pieces.update(|pieces| pieces.push((*segment).into())),
            Event::Level(level) => self.meter.push(level),
            Event::Dropped(id) => {
                self.waiting.update_value(|waiting| waiting.retain(|s| s.id != id));
                self.pieces.update(|pieces| pieces.retain(|p| p.id != id));
            }
            Event::Records(records) => self.records.set(records),
            Event::Usage(usage) => self.usage.set(usage),
            Event::Record(record) => self.record.set(Some(*record)),
            // 찾기를 닫은 뒤에 뒤늦게 올 수 있다.
            Event::Found(found) if self.asks.get_value() => self.found.set(Some(found)),
            // 글을 고치거나 다시 정리하는 것과 음성 파일을 받아쓰는 것은 새 화면에만 있다.
            Event::Found(_)
            | Event::Alike(_)
            | Event::Spellings { .. }
            | Event::SpellingsFixed(_)
            | Event::Fixed { .. }
            | Event::Trimmed { .. }
            | Event::Tidied { .. }
            | Event::Divided { .. }
            | Event::Written { .. } => {}
            Event::Dictionary(dictionary) => self.dictionary.set(dictionary),
            Event::Phrases(phrases) => self.phrases.set(phrases),
            Event::Notice(text) => self.toast.set(Some(Toast { text, undo: None })),
            Event::Look(look) => self.look.set(look),
            Event::Back => bridge::press_back(),
            Event::Reopen => self.reopened.update(|count| *count += 1),
            Event::OpenSettings => self.settings_opened.update(|count| *count += 1),
        }
    }

    /// 바뀐 구간을 잠깐 모은다. 받아쓰기가 끝나면 앱이 다시 다듬은 구간을 하나씩 잇달아 보내는데, 올 때마다 보여 주면 그때마다
    /// 문단을 다시 나누고 글 전체를 다시 배치한다.
    fn wait(self, segment: Segment) {
        self.waiting.update_value(|waiting| gather(waiting, segment));
        // 뒤따라오는 구간이 있으면 조금 더 기다린다. 화면이 바쁘면 구간이 오는 간격도 길어진다.
        let now = Date::now();
        let since = match self.gathering.try_update_value(Option::take).flatten() {
            Some((since, timer)) if now - since >= LONGEST_MS => {
                return self.gathering.set_value(Some((since, timer)));
            }
            Some((since, timer)) => {
                timer.clear();
                since
            }
            None => now,
        };
        self.show_later(since);
    }

    fn show_later(self, since: f64) {
        let show = move || {
            self.gathering.set_value(None);
            self.show_waiting();
        };
        self.gathering.set_value(set_timeout_with_handle(show, GATHER).ok().map(|timer| (since, timer)));
    }

    /// 모은 구간을 보여 준다. 많으면 화면에 보이는 것부터 보여 주고, 나머지는 화면이 멈추지 않게 나눠서 바꾼다.
    fn show_waiting(self) {
        let mut waiting = self.waiting.try_update_value(std::mem::take).unwrap_or_default();
        let now = if waiting.len() <= SLICE || document().hidden() {
            std::mem::take(&mut waiting)
        } else {
            let near = near_segments();
            let (shown, rest): (Vec<_>, _) = waiting.into_iter().partition(|segment| near.contains(&segment.id));
            waiting = rest;
            // 받아쓰는 화면은 끝을 보여 주므로 뒤의 구간이 먼저 보일 것이다.
            if shown.is_empty() { waiting.split_off(waiting.len() - SLICE) } else { shown }
        };
        for segment in now {
            if let Some(piece) = self.known(segment.id) {
                piece.segment.set(segment);
            }
        }
        if !waiting.is_empty() {
            self.waiting.set_value(waiting);
            self.show_later(Date::now());
        }
    }

    /// 이미 보여 주고 있는 구간. 화면은 처음 받은 signal을 계속 보므로 내용이 바뀌면 이 구간의 signal을 고쳐야 한다.
    fn known(self, id: i32) -> Option<Piece> {
        self.pieces.with_untracked(|pieces| pieces.iter().rfind(|p| p.id == id).cloned())
    }

    /// 상태에서 `read`로 읽은 값. 이 값이 달라질 때만 다시 그린다.
    pub fn watch<T>(self, read: impl Fn(&State) -> T + Send + Sync + 'static) -> Memo<T>
    where
        T: PartialEq + Send + Sync + 'static,
    {
        Memo::new(move |_| self.state.with(&read))
    }

    /// 지금의 상태에서 한 번만 읽는다.
    pub fn read<T>(self, read: impl FnOnce(&State) -> T) -> T {
        self.state.with_untracked(read)
    }

    pub fn settings<T>(self, read: impl Fn(&Settings) -> T + Send + Sync + 'static) -> Memo<T>
    where
        T: PartialEq + Send + Sync + 'static,
    {
        self.watch(move |s| read(&s.settings))
    }
}

/// 모으는 구간에 넣는다. 같은 구간이 이미 있으면 새 내용만 남긴다.
fn gather(waiting: &mut Vec<Segment>, segment: Segment) {
    match waiting.iter_mut().find(|s| s.id == segment.id) {
        Some(older) => *older = segment,
        None => waiting.push(segment),
    }
}

/// 지금 화면의 [`Store`].
pub fn store() -> Store {
    expect_context()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_text_of_each_segment_is_shown() {
        let mut waiting = Vec::new();
        for (id, text) in [(1, "내일"), (2, "세 시"), (1, "내일 만나"), (3, "네"), (2, "3시"), (1, "내일 만나요.")]
        {
            gather(&mut waiting, Segment { id, text: text.to_owned(), ..Segment::default() });
        }
        let shown: Vec<_> = waiting.iter().map(|s| (s.id, s.text.as_str())).collect();
        assert_eq!(shown, [(1, "내일 만나요."), (2, "3시"), (3, "네")]);
    }
}
