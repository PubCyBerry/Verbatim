//! 앱이 보낸 상태. 값이 바뀌면 그 값을 쓰는 부분만 다시 그린다.

use std::collections::HashMap;

use leptos::prelude::*;
use verbatim_core::{
    dictionary::Entry,
    ipc::{Event, Look},
    record::{Record, Summary, Usage},
    settings::Settings,
    state::{Segment, State},
};

use crate::{bridge, meter::Meter};

#[derive(Clone, Copy)]
pub struct Store {
    state: RwSignal<State>,
    /// 지금 받아쓰고 있거나 방금 받아쓴 기록의 구간. 오래된 것부터 차례로.
    pub pieces: RwSignal<Vec<Piece>>,
    pub meter: Meter,
    pub records: RwSignal<Vec<Summary>>,
    pub usage: RwSignal<Vec<Usage>>,
    pub dictionary: RwSignal<Vec<Entry>>,
    /// 목록에서 연 기록.
    pub record: RwSignal<Option<Record>>,
    /// 찾은 기록의 번호. 찾고 있지 않으면 `None`.
    pub found: RwSignal<Option<Vec<u64>>>,
    pub toast: RwSignal<Option<Toast>>,
    /// 화면 위에 열려 있는 창. 끝이 맨 위의 것이다.
    pub windows: RwSignal<Vec<RwSignal<bool>>>,
    pub look: RwSignal<Look>,
    /// 홈에서 마지막으로 보여 준 값. 다시 열었을 때 달라진 값만 움직인다.
    pub shown: StoredValue<Shown>,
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
    /// 지운 기록을 되돌리는 버튼을 함께 보여 줄지 여부.
    pub undo: bool,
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
            record: RwSignal::default(),
            found: RwSignal::default(),
            toast: RwSignal::default(),
            windows: RwSignal::default(),
            look: RwSignal::default(),
            shown: StoredValue::default(),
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
                let pieces = segments.into_iter().map(|segment| {
                    let known = self.known(segment.id);
                    known.inspect(|p| p.segment.set(segment.clone())).unwrap_or_else(|| segment.into())
                });
                self.pieces.set(pieces.collect());
            }
            Event::Segment(segment) => match self.known(segment.id) {
                Some(piece) => piece.segment.set(*segment),
                None => self.pieces.update(|pieces| pieces.push((*segment).into())),
            },
            Event::Dropped(id) => self.pieces.update(|pieces| pieces.retain(|p| p.id != id)),
            Event::Level(level) => self.meter.push(level),
            Event::Records(records) => self.records.set(records),
            Event::Usage(usage) => self.usage.set(usage),
            Event::Record(record) => self.record.set(Some(*record)),
            Event::Found(found) => self.found.set(Some(found)),
            Event::Dictionary(dictionary) => self.dictionary.set(dictionary),
            Event::Notice(text) => self.toast.set(Some(Toast { text, undo: false })),
            Event::Look(look) => self.look.set(look),
            Event::Back => bridge::press_back(),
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

    pub fn settings<T>(self, read: impl Fn(&Settings) -> T + Send + Sync + 'static) -> Memo<T>
    where
        T: PartialEq + Send + Sync + 'static,
    {
        self.watch(move |s| read(&s.settings))
    }
}

/// 지금 화면의 [`Store`].
pub fn store() -> Store {
    expect_context()
}
