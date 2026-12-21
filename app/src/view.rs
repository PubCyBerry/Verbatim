//! 화면에 보여 주는 상태. 바뀐 부분만 화면에 보낸다.

use std::sync::{Condvar, Mutex, MutexGuard};

use tauri::ipc::Channel;
use verbatim_core::{
    ipc::{Event, Look, Meter},
    settings::Settings,
    state::{MAX_SEGMENTS, Segment, SegmentState, State},
    work::Work,
};

use crate::platform;

/// 입력 크기를 한 번에 보내는 조각의 수. 보낼 때마다 화면을 다시 그리므로 조각마다 보내면 전력을 더 쓴다.
const METERS: usize = 2;

pub struct View {
    data: Mutex<Data>,
    changed: Condvar,
}

struct Data {
    state: State,
    segments: Vec<Segment>,
    /// 아직 보내지 않은 입력 크기.
    meters: Vec<Meter>,
    look: Look,
    /// 보여 줄 화면이 없는 동안 생긴 알림.
    notices: Vec<String>,
    screen: Option<Channel<Event>>,
    /// 화면이 보이는지 여부. 가려진 동안에는 보내지 않고, 다시 보이면 모두 보낸다.
    visible: bool,
    /// 운영체제에 알린, 화면이 가려져도 이어 가는 일.
    work: Work,
}

impl Data {
    fn shown(&self) -> Option<&Channel<Event>> {
        self.screen.as_ref().filter(|_| self.visible)
    }

    fn send(&self, event: Event) {
        if let Some(screen) = self.shown() {
            // 화면이 사라졌으면 다시 열릴 때 전체 상태를 받는다.
            let _ = screen.send(event);
        }
    }

    fn send_all(&mut self) {
        if self.shown().is_none() {
            return;
        }
        self.send(Event::Look(self.look.clone()));
        self.send(Event::State(Box::new(self.state.clone())));
        self.send(Event::Segments(self.segments.clone()));
        for text in std::mem::take(&mut self.notices) {
            self.send(Event::Notice(text));
        }
    }

    /// 하는 일이 달라졌으면 운영체제에 알린다.
    fn follow_work(&mut self) {
        let work = Work::of(&self.state, &self.segments);
        if work != self.work {
            self.work = work;
            platform::set_work(work);
        }
    }
}

impl View {
    pub fn new(state: State) -> Self {
        let (segments, meters, look, notices, work) = Default::default();
        let data = Data { state, segments, meters, look, notices, screen: None, visible: true, work };
        Self { data: Mutex::new(data), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap()
    }

    /// 새로 열린 화면에 지금까지의 상태를 모두 보내고, 앞으로 바뀌는 것도 보낸다.
    pub fn attach(&self, screen: Channel<Event>) {
        let mut data = self.lock();
        data.screen = Some(screen);
        data.send_all();
        platform::keep_screen_on(data.state.needs_screen());
    }

    /// 화면이 없어졌다.
    pub fn detach(&self) {
        self.lock().screen = None;
    }

    pub fn set_visible(&self, visible: bool) {
        let mut data = self.lock();
        if data.visible != visible {
            data.visible = visible;
            data.send_all();
        }
    }

    pub fn visible(&self) -> bool {
        self.lock().visible
    }

    /// 화면이 가려져도 이어 가는 일.
    pub fn work(&self) -> Work {
        self.lock().work
    }

    pub fn read<R>(&self, read: impl FnOnce(&State) -> R) -> R {
        read(&self.lock().state)
    }

    pub fn settings(&self) -> Settings {
        self.read(|s| s.settings.clone())
    }

    /// 상태를 바꾼다. 달라진 것이 없으면 화면에 보내지 않는다.
    pub fn update<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let mut data = self.lock();
        let before = data.state.clone();
        let result = change(&mut data.state);
        if data.state != before {
            if data.state.needs_screen() != before.needs_screen() {
                platform::keep_screen_on(data.state.needs_screen());
            }
            if !data.state.recording {
                data.meters.clear();
            }
            data.send(Event::State(Box::new(data.state.clone())));
            data.follow_work();
            self.changed.notify_all();
        }
        result
    }

    /// 구간을 새로 만든다. 구간이 너무 많으면 가장 오래된 것을 지운다.
    pub fn add_segment(&self, segment: Segment) {
        let mut data = self.lock();
        data.send(Event::Segment(Box::new(segment.clone())));
        data.segments.push(segment);
        if data.segments.len() > MAX_SEGMENTS {
            let oldest = data.segments.remove(0);
            data.send(Event::Dropped(oldest.id));
        }
        self.changed.notify_all();
    }

    /// 구간을 바꾼다. 이미 지운 구간이면 아무것도 하지 않는다.
    pub fn edit_segment(&self, id: i32, edit: impl FnOnce(&mut Segment)) {
        let mut data = self.lock();
        let Some(segment) = data.segments.iter_mut().rfind(|s| s.id == id) else { return };
        edit(segment);
        let segment = segment.clone();
        data.send(Event::Segment(Box::new(segment)));
        data.follow_work();
        self.changed.notify_all();
    }

    /// 모든 구간을 바꾸고 달라진 구간만 화면에 보낸다.
    pub fn edit_segments(&self, edit: impl Fn(&mut Segment)) {
        let mut data = self.lock();
        let mut edited = Vec::new();
        for segment in &mut data.segments {
            let before = segment.clone();
            edit(segment);
            if *segment != before {
                edited.push(segment.clone());
            }
        }
        for segment in edited {
            data.send(Event::Segment(Box::new(segment)));
        }
        data.follow_work();
        self.changed.notify_all();
    }

    pub fn drop_segment(&self, id: i32) {
        let mut data = self.lock();
        data.segments.retain(|s| s.id != id);
        data.send(Event::Dropped(id));
        self.changed.notify_all();
    }

    /// 말하는 중인 구간만 남기고 모두 지운다.
    pub fn clear_segments(&self) {
        let mut data = self.lock();
        data.segments.retain(|s| s.state == SegmentState::Listening);
        data.send(Event::Segments(data.segments.clone()));
        data.follow_work();
        self.changed.notify_all();
    }

    pub fn segments(&self) -> Vec<Segment> {
        self.lock().segments.clone()
    }

    /// `done`이 참이 될 때까지 기다린다.
    pub fn wait(&self, done: impl Fn(&State, &[Segment]) -> bool) {
        let data = self.lock();
        drop(self.changed.wait_while(data, |data| !done(&data.state, &data.segments)).unwrap());
    }

    /// 입력 크기와 VAD 상태. 오디오 조각마다 바뀌므로 상태에 두지 않고 보내기만 한다.
    pub fn meter(&self, meter: Meter) {
        let mut data = self.lock();
        data.meters.push(meter);
        if data.meters.len() == METERS {
            let meters = std::mem::take(&mut data.meters);
            data.send(Event::Meters(meters));
        }
    }

    /// 잠깐 보여 주는 알림.
    pub fn notice(&self, text: impl Into<String>) {
        let mut data = self.lock();
        let text = text.into();
        match data.shown() {
            Some(_) => data.send(Event::Notice(text)),
            None => data.notices.push(text),
        }
    }

    pub fn set_look(&self, look: Look) {
        let mut data = self.lock();
        if data.look != look {
            data.look = look;
            data.send(Event::Look(data.look.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tauri::ipc::InvokeResponseBody;

    use super::*;

    /// 화면이 받은 이벤트를 모아 두는 channel.
    fn screen() -> (Channel<Event>, Arc<Mutex<Vec<Event>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let channel = Channel::new(move |body| {
            let InvokeResponseBody::Json(json) = body else { panic!("not JSON") };
            sink.lock().unwrap().push(serde_json::from_str(&json).unwrap());
            Ok(())
        });
        (channel, events)
    }

    #[test]
    fn a_new_screen_receives_everything_once() {
        let view = View::new(State::new(Settings::default()));
        view.notice("early");
        view.add_segment(Segment { id: 3, ..Segment::default() });
        let (channel, events) = screen();
        view.attach(channel);
        let events = std::mem::take(&mut *events.lock().unwrap());
        assert!(matches!(&events[..], [Event::Look(_), Event::State(_), Event::Segments(s), Event::Notice(n)]
            if s.len() == 1 && n == "early"));
    }

    #[test]
    fn the_oldest_segment_makes_room_for_a_new_one() {
        let view = View::new(State::new(Settings::default()));
        let (channel, events) = screen();
        view.attach(channel);
        for id in 0..=MAX_SEGMENTS as i32 {
            view.add_segment(Segment { id, ..Segment::default() });
        }
        assert_eq!((view.segments().len(), view.segments()[0].id), (MAX_SEGMENTS, 1));
        assert_eq!(events.lock().unwrap().last(), Some(&Event::Dropped(0)));
    }

    #[test]
    fn only_changes_are_sent() {
        let view = View::new(State::new(Settings::default()));
        view.add_segment(Segment { id: 1, ..Segment::default() });
        view.add_segment(Segment { id: 2, aligning: true, ..Segment::default() });
        let (channel, events) = screen();
        view.attach(channel);
        events.lock().unwrap().clear();

        view.update(|s| s.pending_finals = 0);
        view.edit_segment(9, |s| s.text = "gone".to_owned());
        assert!(events.lock().unwrap().is_empty());

        view.update(|s| s.pending_finals = 1);
        view.edit_segments(|s| s.aligning = false);
        let events = events.lock().unwrap();
        assert!(matches!(&events[..], [Event::State(s), Event::Segment(changed)]
            if s.pending_finals == 1 && changed.id == 2 && !changed.aligning));
    }

    #[test]
    fn input_levels_are_sent_together() {
        let view = View::new(State::new(Settings::default()));
        let (channel, events) = screen();
        view.attach(channel);
        events.lock().unwrap().clear();

        let level = |input_db| Meter { input_db, ..Meter::default() };
        for i in 0..=METERS {
            view.meter(level(i as f32));
        }
        let sent = events.lock().unwrap().clone();
        assert_eq!(sent, [Event::Meters((0..METERS).map(|i| level(i as f32)).collect())]);
    }

    #[test]
    fn a_hidden_screen_catches_up_when_it_is_visible_again() {
        let view = View::new(State::new(Settings::default()));
        let (channel, events) = screen();
        view.attach(channel);
        events.lock().unwrap().clear();

        view.set_visible(false);
        view.update(|s| s.pending_finals = 1);
        view.add_segment(Segment { id: 4, ..Segment::default() });
        view.notice("while hidden");
        assert!(events.lock().unwrap().is_empty());

        view.set_visible(true);
        view.set_visible(true);
        let events = events.lock().unwrap();
        assert!(matches!(&events[..], [Event::Look(_), Event::State(s), Event::Segments(all), Event::Notice(n)]
            if s.pending_finals == 1 && all.len() == 1 && n == "while hidden"));
    }

    #[test]
    fn work_ends_with_the_last_segment() {
        let view = View::new(State::new(Settings::default()));
        view.add_segment(Segment { id: 1, ..Segment::default() });
        view.update(|s| s.recording = true);
        assert!(view.work().listening);
        view.edit_segment(1, |s| s.labeling = true);
        view.update(|s| s.recording = false);
        assert!(view.work().transcribing);
        view.edit_segments(|s| s.labeling = false);
        assert!(view.work().idle());
    }

    #[test]
    fn clearing_keeps_the_segment_being_spoken() {
        let view = View::new(State::new(Settings::default()));
        view.add_segment(Segment { id: 1, state: SegmentState::Done, ..Segment::default() });
        view.add_segment(Segment { id: 2, ..Segment::default() });
        view.clear_segments();
        assert_eq!(view.segments().iter().map(|s| s.id).collect::<Vec<_>>(), [2]);
        view.drop_segment(2);
        assert!(view.segments().is_empty());
    }
}
