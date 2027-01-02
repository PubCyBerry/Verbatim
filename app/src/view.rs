//! 화면에 보여 주는 상태. 바뀐 부분만 화면에 보낸다.

use std::{
    sync::{Condvar, Mutex, MutexGuard},
    time::Duration,
};

use verbatim_core::{
    ipc::{Event, Level},
    record::Source,
    settings::Settings,
    state::{Segment, State},
    work::Work,
};

use crate::platform;

/// 입력 크기 하나로 묶어 보내는 조각의 수(128 ms). 보낼 때마다 화면을 다시 그리므로 조각마다 보내면 전력을 더 쓴다.
const CHUNKS_PER_LEVEL: usize = 4;

pub struct View {
    data: Mutex<Data>,
    changed: Condvar,
}

struct Data {
    state: State,
    /// 앱의 화면에 있는 구간.
    segments: Vec<Segment>,
    /// 음성 키보드로 말한 구간. 화면에는 보내지 않는다.
    typed: Vec<Segment>,
    /// 아직 보내지 않은 조각들의 입력 크기.
    levels: Vec<Level>,
    /// 상태에 넣지 않은 목록(기록, 사용량, 사전, 자주 쓰는 글)을 보내는 이벤트. 바뀔 때마다 목록 전체를 보낸다.
    lists: Vec<Event>,
    /// 화면이 가려진 동안 나온 답. 종류마다 마지막 것만 둔다.
    answers: Vec<Event>,
    /// 보여 줄 화면이 없는 동안 생긴 알림.
    notices: Vec<String>,
    screen: Option<Listener>,
    /// 열려 있는 음성 키보드.
    keyboard: Option<Listener>,
    /// 화면이 보이는지 여부. 가려진 동안에는 보내지 않고, 다시 보이면 모두 보낸다.
    visible: bool,
    /// 사용자가 화면을 만지고 있는지 여부. [`Command::Busy`](verbatim_core::ipc::Command::Busy)
    busy: bool,
    /// 운영체제에 알린, 화면이 가려져도 이어 가는 일.
    work: Work,
}

/// 상태를 잡은 채로 부르므로 [`View`]를 다시 부르면 안 된다.
pub type Listener = Box<dyn Fn(Event) + Send>;

impl Data {
    fn shown(&self) -> Option<&Listener> {
        self.screen.as_ref().filter(|_| self.visible)
    }

    fn send(&self, event: Event) {
        self.send_to_keyboard(event.clone());
        self.send_to_screen(event);
    }

    fn send_to_keyboard(&self, event: Event) {
        if let Some(keyboard) = &self.keyboard {
            keyboard(event);
        }
    }

    fn send_to_screen(&self, event: Event) {
        if let Some(screen) = self.shown() {
            screen(event);
        }
    }

    fn send_all(&mut self) {
        if self.shown().is_none() {
            return;
        }
        self.send_to_screen(Event::State(Box::new(self.state.clone())));
        self.send_to_screen(Event::Segments(self.segments.clone()));
        self.lists.iter().for_each(|list| self.send_to_screen(list.clone()));
        std::mem::take(&mut self.answers).into_iter().for_each(|answer| self.send_to_screen(answer));
        for text in std::mem::take(&mut self.notices) {
            self.send(Event::Notice(text));
        }
    }

    /// 하는 일이 달라졌으면 운영체제에 알린다. 화면의 언어가 바뀌었으면(`reworded`) 하는 일이 같아도 알림의 글을 다시 적게 한다.
    fn follow_work(&mut self, reworded: bool) {
        let work = Work::of(&self.state);
        if reworded || work != self.work {
            self.work = work;
            platform::set_work(work);
        }
    }
}

impl View {
    pub fn new(state: State) -> Self {
        let (segments, typed, levels, lists, answers, notices, work) = Default::default();
        let (screen, keyboard, visible, busy) = (None, None, false, false);
        let data =
            Data { state, segments, typed, levels, lists, answers, notices, screen, keyboard, visible, busy, work };
        Self { data: Mutex::new(data), changed: Condvar::new() }
    }

    /// lock을 잡은 채 panic이 나서 더 쓸 수 없는지 여부.
    pub fn is_broken(&self) -> bool {
        self.data.is_poisoned()
    }

    fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap()
    }

    /// 새로 열린 화면에 지금까지의 상태를 모두 보내고, 앞으로 바뀌는 것도 보낸다.
    pub fn attach(&self, screen: Listener) {
        let mut data = self.lock();
        (data.screen, data.busy) = (Some(screen), false);
        data.send_all();
        platform::keep_screen_on(data.state.needs_screen());
    }

    pub fn set_visible(&self, visible: bool) {
        let mut data = self.lock();
        if data.visible != visible {
            data.visible = visible;
            data.send_all();
        }
    }

    pub fn set_busy(&self, busy: bool) {
        self.lock().busy = busy;
    }

    /// 사용자가 화면을 만지고 있는지 여부. [`Command::Busy`](verbatim_core::ipc::Command::Busy)
    pub fn is_busy(&self) -> bool {
        self.lock().busy
    }

    /// 음성 키보드가 열려 있는 동안 바뀌는 것을 `listener`에 알린다. 닫혔으면 `None`을 넣는다.
    pub fn set_keyboard(&self, listener: Option<Listener>) {
        let mut data = self.lock();
        data.keyboard = listener;
        if let Some(keyboard) = &data.keyboard {
            keyboard(Event::State(Box::new(data.state.clone())));
            // 사전에 넣은 낱말은 손으로 칠 때도 제안하고, 자주 쓰는 글은 키보드가 넣는다.
            data.lists
                .iter()
                .filter(|list| matches!(list, Event::Dictionary(_) | Event::Phrases(_)))
                .for_each(|list| keyboard(list.clone()));
        }
        self.changed.notify_all();
    }

    /// 상태가 `done`이 될 때까지 기다린다. `limit`이 지나도 되지 않으면 `false`.
    pub fn wait_within(&self, limit: Duration, done: impl Fn(&State) -> bool) -> bool {
        let waits = |data: &mut Data| !done(&data.state);
        let (data, waited) = self.changed.wait_timeout_while(self.lock(), limit, waits).unwrap();
        drop(data);
        !waited.timed_out()
    }

    /// 상태는 그대로이지만, 기다리는 쪽이 보는 다른 값이 바뀌었음을 알린다.
    pub fn wake_waiters(&self) {
        // 값을 보고 잠들려는 사이에 알리면 놓치므로 lock을 잡는다.
        let _data = self.lock();
        self.changed.notify_all();
    }

    /// 음성 키보드가 열리거나 `give_up`이 참이 될 때까지 기다린다. `limit`이 지나면 `None`.
    pub fn wait_for_keyboard(&self, limit: Duration, give_up: impl Fn() -> bool) -> Option<()> {
        let closed = |data: &mut Data| data.keyboard.is_none() && !give_up();
        let (data, waited) = self.changed.wait_timeout_while(self.lock(), limit, closed).unwrap();
        drop(data);
        (!waited.timed_out()).then_some(())
    }

    /// 화면이나 음성 키보드를 사용자가 보고 있는지 여부.
    pub fn visible(&self) -> bool {
        let data = self.lock();
        data.visible || data.keyboard.is_some()
    }

    /// `source`에서 하는 받아쓰기를 사용자가 보고 있는지 여부. 앱에서 말한 글은 앱의 화면에만, 음성 키보드로 말한 글은 음성 키보드에만 나온다.
    pub fn watches(&self, source: Source) -> bool {
        let data = self.lock();
        match source {
            Source::App => data.visible,
            Source::Keyboard => data.keyboard.is_some(),
        }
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
                data.levels.clear();
            }
            data.send(Event::State(Box::new(data.state.clone())));
            let reworded = data.state.locale != before.locale;
            data.follow_work(reworded);
            self.changed.notify_all();
        }
        result
    }

    pub fn add_segment(&self, segment: Segment) {
        let mut data = self.lock();
        data.send_to_screen(Event::Segment(Box::new(segment.clone())));
        data.segments.push(segment);
        self.changed.notify_all();
    }

    /// 구간을 바꾸고 바뀐 구간을 돌려준다. 이미 지운 구간이면 아무것도 하지 않는다.
    pub fn edit_segment(&self, id: i32, edit: impl FnOnce(&mut Segment)) -> Option<Segment> {
        let mut data = self.lock();
        let segment = data.segments.iter_mut().rfind(|s| s.id == id)?;
        edit(segment);
        let segment = segment.clone();
        data.send_to_screen(Event::Segment(Box::new(segment.clone())));
        self.changed.notify_all();
        Some(segment)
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
            data.send_to_screen(Event::Segment(Box::new(segment)));
        }
        self.changed.notify_all();
    }

    pub fn drop_segment(&self, id: i32) {
        let mut data = self.lock();
        data.segments.retain(|s| s.id != id);
        data.send_to_screen(Event::Dropped(id));
        self.changed.notify_all();
    }

    /// 음성 키보드로 말한 구간이 생겼거나 바뀌었다.
    pub fn type_segment(&self, segment: Segment) {
        let mut data = self.lock();
        data.send_to_keyboard(Event::Segment(Box::new(segment.clone())));
        match data.typed.iter_mut().find(|s| s.id == segment.id) {
            Some(known) => *known = segment,
            None => data.typed.push(segment),
        }
        self.changed.notify_all();
    }

    pub fn drop_typed(&self, id: i32) {
        let mut data = self.lock();
        data.typed.retain(|s| s.id != id);
        data.send_to_keyboard(Event::Dropped(id));
        self.changed.notify_all();
    }

    /// 음성 키보드로 말한 구간을 이 목록으로 바꾼다. 키보드는 이미 적은 글을 그대로 둔다.
    pub fn set_typed(&self, typed: Vec<Segment>) {
        self.lock().typed = typed;
        self.changed.notify_all();
    }

    pub fn typed(&self) -> Vec<Segment> {
        self.lock().typed.clone()
    }

    /// 구간을 모두 이 목록으로 바꾼다.
    pub fn set_segments(&self, segments: Vec<Segment>) {
        let mut data = self.lock();
        data.segments = segments;
        data.send_to_screen(Event::Segments(data.segments.clone()));
        self.changed.notify_all();
    }

    /// 바뀐 목록을 보내고, 새로 열리는 화면에도 보낼 수 있게 갖고 있는다.
    pub fn set_list(&self, list: Event) {
        let mut data = self.lock();
        // 음성 키보드는 기록과 사용량, 목소리를 아는 사람을 쓰지 않는다. 기록이 많으면 옮기는 데에도 시간이 걸린다.
        if !matches!(list, Event::Records(_) | Event::Usage(_) | Event::People(_)) {
            data.send_to_keyboard(list.clone());
        }
        if data.shown().is_some() {
            data.send_to_screen(list.clone());
        }
        data.lists.retain(|old| std::mem::discriminant(old) != std::mem::discriminant(&list));
        data.lists.push(list);
    }

    /// 화면의 요청에 답한다. 화면이 가려졌으면 다시 보일 때 보낸다.
    pub fn answer(&self, event: Event) {
        let mut data = self.lock();
        if data.shown().is_some() {
            data.send_to_screen(event);
        } else if data.screen.is_some() {
            data.answers.retain(|old| std::mem::discriminant(old) != std::mem::discriminant(&event));
            data.answers.push(event);
        }
    }

    pub fn segments(&self) -> Vec<Segment> {
        self.lock().segments.clone()
    }

    /// `done`이 참이 될 때까지 기다린다.
    pub fn wait(&self, done: impl Fn(&State, &[Segment]) -> bool) {
        let data = self.lock();
        drop(self.changed.wait_while(data, |data| !done(&data.state, &data.segments)).unwrap());
    }

    /// 입력의 크기. 오디오 조각마다 바뀌므로 상태에 두지 않고, 여러 조각에서 가장 큰 것을 보낸다.
    pub fn level(&self, level: Level) {
        let mut data = self.lock();
        data.levels.push(level);
        if data.levels.len() == CHUNKS_PER_LEVEL {
            let levels = std::mem::take(&mut data.levels);
            let loudest = levels.iter().fold(level, |a, b| Level { db: a.db.max(b.db), voice: a.voice || b.voice });
            data.send(Event::Level(loudest));
        }
    }

    /// 잠깐 보여 주는 알림.
    pub fn notice(&self, text: impl Into<String>) {
        let mut data = self.lock();
        let text = text.into();
        if data.shown().is_some() || data.keyboard.is_some() {
            data.send(Event::Notice(text));
        } else {
            data.notices.push(text);
        }
    }

    /// 앱의 화면에만 보여 주는 알림. 열려 있는 음성 키보드에서 먼저 써 버리지 않고 화면이 열릴 때까지 남긴다.
    pub fn notice_on_screen(&self, text: impl Into<String>) {
        let mut data = self.lock();
        let text = text.into();
        if data.shown().is_some() {
            data.send_to_screen(Event::Notice(text));
        } else {
            data.notices.push(text);
        }
    }

    /// 권한이 없어 하지 못한 까닭. 화면이 [`Command::OpenAppSettings`](verbatim_core::ipc::Command::OpenAppSettings)를 시키는 버튼과 함께
    /// 보여 준다. 화면이 없으면 글만 남긴다.
    pub fn denied(&self, text: impl Into<String>) {
        let mut data = self.lock();
        let text = text.into();
        if data.shown().is_some() {
            data.send_to_screen(Event::Denied(text));
        } else {
            data.notices.push(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use verbatim_core::record::Summary;

    use super::*;

    /// 화면이 받은 이벤트를 모아 두는 것.
    fn screen() -> (Listener, Arc<Mutex<Vec<Event>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        (Box::new(move |event| sink.lock().unwrap().push(event)), events)
    }

    fn visible_view() -> View {
        let view = View::new(State::new(Settings::default()));
        view.set_visible(true);
        view
    }

    #[test]
    fn a_new_screen_receives_everything_once() {
        let view = visible_view();
        view.notice("early");
        view.add_segment(Segment { id: 3, ..Segment::default() });
        let (listener, events) = screen();
        view.attach(listener);
        let events = std::mem::take(&mut *events.lock().unwrap());
        assert!(matches!(&events[..], [Event::State(_), Event::Segments(s), Event::Notice(n)]
            if s.len() == 1 && n == "early"));
    }

    #[test]
    fn a_notice_for_the_screen_waits_even_if_the_keyboard_is_open() {
        let view = visible_view();
        let (listener, typed) = screen();
        view.set_keyboard(Some(listener));
        typed.lock().unwrap().clear();
        view.notice_on_screen("앱에서 볼 것");
        assert!(typed.lock().unwrap().is_empty());
        let (listener, events) = screen();
        view.attach(listener);
        let count = || {
            let events = events.lock().unwrap();
            events.iter().filter(|event| matches!(event, Event::Notice(text) if text == "앱에서 볼 것")).count()
        };
        assert_eq!(count(), 1);
        // 가렸다가 다시 보여도 한 번만 나온다.
        view.set_visible(false);
        view.set_visible(true);
        assert_eq!(count(), 1);
    }

    #[test]
    fn only_the_latest_lists_are_kept_for_a_new_screen() {
        let view = visible_view();
        view.set_list(Event::Records(Vec::new()));
        view.set_list(Event::Usage(Vec::new()));
        view.set_list(Event::Records(vec![Summary { id: 5, ..Summary::default() }]));
        view.answer(Event::Found(vec![5]));
        let (listener, events) = screen();
        view.attach(listener);
        let events = events.lock().unwrap();
        assert!(matches!(&events[2..], [Event::Usage(_), Event::Records(r)] if r[0].id == 5));
    }

    #[test]
    fn the_keyboard_does_not_receive_records() {
        let view = visible_view();
        let (listener, events) = screen();
        view.set_keyboard(Some(listener));
        events.lock().unwrap().clear();
        view.set_list(Event::Records(Vec::new()));
        view.set_list(Event::Usage(Vec::new()));
        view.set_list(Event::Dictionary(Vec::new()));
        assert!(matches!(&events.lock().unwrap()[..], [Event::Dictionary(_)]));
    }

    #[test]
    fn only_changes_are_sent() {
        let view = visible_view();
        view.add_segment(Segment { id: 1, ..Segment::default() });
        view.add_segment(Segment { id: 2, labeling: true, ..Segment::default() });
        let (listener, events) = screen();
        view.attach(listener);
        events.lock().unwrap().clear();

        view.update(|s| s.pending_finals = 0);
        assert_eq!(view.edit_segment(9, |s| s.text = "gone".to_owned()), None);
        assert!(events.lock().unwrap().is_empty());

        view.update(|s| s.pending_finals = 1);
        view.edit_segments(|s| s.labeling = false);
        let events = events.lock().unwrap();
        assert!(matches!(&events[..], [Event::State(s), Event::Segment(changed)]
            if s.pending_finals == 1 && changed.id == 2 && !changed.labeling));
    }

    #[test]
    fn the_loudest_of_several_chunks_is_sent() {
        let view = visible_view();
        let (listener, events) = screen();
        view.attach(listener);
        events.lock().unwrap().clear();
        for i in 0..=CHUNKS_PER_LEVEL {
            view.level(Level { db: -(i as f32), voice: i == 1 });
        }
        assert_eq!(*events.lock().unwrap(), [Event::Level(Level { db: 0.0, voice: true })]);
    }

    #[test]
    fn a_hidden_screen_catches_up_when_it_is_visible_again() {
        let view = visible_view();
        let (listener, events) = screen();
        view.attach(listener);
        events.lock().unwrap().clear();

        view.set_visible(false);
        view.update(|s| s.pending_finals = 1);
        view.add_segment(Segment { id: 4, ..Segment::default() });
        view.notice("while hidden");
        assert!(events.lock().unwrap().is_empty());

        view.set_visible(true);
        view.set_visible(true);
        let events = events.lock().unwrap();
        assert!(matches!(&events[..], [Event::State(s), Event::Segments(all), Event::Notice(n)]
            if s.pending_finals == 1 && all.len() == 1 && n == "while hidden"));
    }

    #[test]
    fn waiting_ends_when_the_state_changes_or_the_time_is_up() {
        let view = View::new(State::new(Settings::default()));
        let limit = Duration::from_millis(20);
        assert!(!view.wait_within(limit, |state| state.recording));
        view.update(|state| state.recording = true);
        assert!(view.wait_within(limit, |state| state.recording));
    }

    #[test]
    fn nobody_is_watching_until_a_screen_or_the_keyboard_opens() {
        let view = View::new(State::new(Settings::default()));
        assert!(!view.visible());
        view.set_keyboard(Some(Box::new(|_| {})));
        assert!(view.watches(Source::Keyboard) && !view.watches(Source::App));
        assert!(view.visible());
        view.set_visible(true);
        assert!(view.watches(Source::Keyboard) && view.watches(Source::App));
        view.set_visible(false);
        view.set_keyboard(None);
        assert!(!view.watches(Source::Keyboard));
        assert!(!view.visible());
    }

    #[test]
    fn what_is_typed_reaches_only_the_keyboard() {
        let view = visible_view();
        let (listener, events) = screen();
        view.attach(listener);
        let typed = Arc::new(Mutex::new(Vec::new()));
        let sink = typed.clone();
        view.set_keyboard(Some(Box::new(move |event| {
            if let Event::Segment(segment) = event {
                sink.lock().unwrap().push(segment.id);
            }
        })));
        view.add_segment(Segment { id: 0, ..Segment::default() });
        view.type_segment(Segment { id: 1, ..Segment::default() });
        view.type_segment(Segment { id: 1, text: "secret".to_owned(), ..Segment::default() });
        view.edit_segment(0, |s| s.text = "app".to_owned());
        view.set_visible(false);
        view.set_visible(true);
        assert_eq!(*typed.lock().unwrap(), [1, 1]);
        let shown = |event: &Event| match event {
            Event::Segments(all) => all.iter().any(|s| s.id == 1),
            Event::Segment(segment) => segment.id == 1,
            _ => false,
        };
        assert!(!events.lock().unwrap().iter().any(shown));
        assert_eq!((view.segments().len(), view.typed().len()), (1, 1));
    }

    #[test]
    fn an_answer_given_while_hidden_is_shown_later() {
        let view = visible_view();
        let (listener, events) = screen();
        view.attach(listener);
        view.set_visible(false);
        events.lock().unwrap().clear();
        view.answer(Event::Found(vec![1]));
        view.answer(Event::Found(vec![2]));
        assert!(events.lock().unwrap().is_empty());
        view.set_visible(true);
        let found =
            |events: &[Event]| events.iter().filter(|e| matches!(e, Event::Found(_))).cloned().collect::<Vec<_>>();
        assert_eq!(found(&events.lock().unwrap()), [Event::Found(vec![2])]);
        // 한 번만 보낸다.
        events.lock().unwrap().clear();
        view.set_visible(false);
        view.set_visible(true);
        assert!(found(&events.lock().unwrap()).is_empty());
    }

    #[test]
    fn work_follows_the_state() {
        let view = View::new(State::new(Settings::default()));
        view.update(|s| s.recording = true);
        assert!(view.work().listening);
        view.update(|s| (s.recording, s.finishing) = (false, true));
        assert!(view.work().transcribing);
        view.update(|s| s.finishing = false);
        assert!(view.work().idle());
    }
}
