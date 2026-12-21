//! 앱이 보낸 상태. 값이 바뀌면 그 값을 쓰는 부분만 다시 그린다.

use std::collections::VecDeque;

use leptos::prelude::*;
use verbatim_core::{
    ipc::{Event, Look, Meter},
    settings::Settings,
    state::{Segment, State},
};

/// 입력 크기 막대의 수. 막대 하나가 입력 조각 하나(32 ms)이다.
pub const LEVELS: usize = 120;

/// 입력 크기 막대의 높이가 0이 되는 크기(dB). 0 dB이면 높이가 1이다.
const QUIET_DB: f32 = 70.0;

#[derive(Clone, Copy)]
pub struct Store {
    state: RwSignal<State>,
    /// 오래된 것부터 차례로.
    pub messages: RwSignal<Vec<Message>>,
    pub meter: RwSignal<Meter>,
    /// 최근 입력 조각의 크기(0~1)와 VAD가 음성으로 보았는지 여부. 끝이 가장 새것이다.
    pub levels: RwSignal<VecDeque<(f32, bool)>>,
    pub notice: RwSignal<Option<String>>,
    pub look: RwSignal<Look>,
}

/// 구간 하나를 보여 주는 메시지.
#[derive(Clone)]
pub struct Message {
    pub id: i32,
    pub segment: ArcRwSignal<Segment>,
}

impl Message {
    fn new(segment: Segment) -> Self {
        Self { id: segment.id, segment: ArcRwSignal::new(segment) }
    }
}

impl Store {
    pub fn new() -> Self {
        Self {
            state: RwSignal::new(State::new(Settings::default())),
            messages: RwSignal::default(),
            meter: RwSignal::default(),
            levels: RwSignal::default(),
            notice: RwSignal::default(),
            look: RwSignal::default(),
        }
    }

    pub fn apply(self, event: Event) {
        match event {
            Event::State(state) => {
                if !state.recording && self.levels.with_untracked(|levels| !levels.is_empty()) {
                    self.levels.update(VecDeque::clear);
                    self.meter.set(Meter::default());
                }
                self.state.set(*state);
            }
            Event::Segments(segments) => {
                let messages = segments.into_iter().map(|segment| {
                    let known = self.known(segment.id);
                    known.inspect(|m| m.segment.set(segment.clone())).unwrap_or_else(|| Message::new(segment))
                });
                self.messages.set(messages.collect());
            }
            Event::Segment(segment) => match self.known(segment.id) {
                Some(message) => message.segment.set(*segment),
                None => self.messages.update(|m| m.push(Message::new(*segment))),
            },
            Event::Dropped(id) => self.messages.update(|m| m.retain(|m| m.id != id)),
            Event::Meters(meters) => {
                self.levels.update(|levels| {
                    levels.extend(meters.iter().map(|m| ((m.input_db / QUIET_DB + 1.0).clamp(0.0, 1.0), m.in_speech)));
                    levels.drain(..levels.len().saturating_sub(LEVELS));
                });
                if let Some(last) = meters.last() {
                    self.meter.set(*last);
                }
            }
            Event::Notice(text) => self.notice.set(Some(text)),
            Event::Look(look) => self.look.set(look),
        }
    }

    /// 이미 보여 주고 있는 메시지. 화면은 처음 받은 signal을 계속 보므로 내용이 바뀌면 이 메시지의 signal을 고쳐야 한다.
    fn known(self, id: i32) -> Option<Message> {
        self.messages.with_untracked(|messages| messages.iter().rfind(|m| m.id == id).cloned())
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
