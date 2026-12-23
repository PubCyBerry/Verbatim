//! 받아쓴 글을 기록으로 묶는다.
//!
//! 마이크를 켤 때마다 기록이 하나 생기고, 이어서 말하면 같은 기록에 붙는다. 화면에는 가장 새 기록의 구간이 있다. 앞선 기록의
//! 전사가 끝나기 전에 새로 말하기 시작하면, 앞선 기록은 화면 밖에서 마저 채운 뒤 저장한다.

use std::time::{SystemTime, UNIX_EPOCH};

use verbatim_core::{
    ipc::Event,
    record::{Keep, Record, Source},
    state::{Segment, SegmentState, Session},
};

use super::Controller;
use crate::records::set_name;

/// 화면에 구간이 있는 기록. 구간은 [`View`](crate::view::View)가 갖고 있고 `head`에는 없다.
pub struct Live {
    head: Record,
    /// 마지막으로 마이크를 켠 뒤 처음 만든 구간의 번호.
    since: i32,
    /// 자동 시험으로 만든 기록은 저장하지 않는다.
    saved: bool,
}

/// 화면을 새 기록에 내준 뒤에도 전사가 남아 있는 기록.
struct Closing {
    record: Record,
    saved: bool,
}

/// [`Controller`]가 다루는 기록들.
#[derive(Default)]
pub struct Sessions {
    live: Option<Live>,
    closing: Vec<Closing>,
    /// 마지막으로 만든 기록의 번호.
    last_id: u64,
}

/// 지금의 epoch ms.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn finished(segments: &[Segment]) -> bool {
    !segments.iter().any(|s| s.pending() || s.aligning || s.labeling)
}

impl Controller {
    /// 새 구간을 넣을 기록을 준비한다. `resume`이면 방금 받아쓴 기록에 잇는다.
    pub(super) fn begin(&self, resume: bool, source: Source, saved: bool, first_segment: i32) {
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(live) = sessions.live.as_mut().filter(|_| resume) {
            live.since = first_segment;
            return;
        }
        if let Some(Live { mut head, saved, .. }) = sessions.live.take() {
            head.segments = self.view.segments();
            if !finished(&head.segments) {
                sessions.closing.push(Closing { record: head, saved });
            }
        }
        sessions.last_id = now().max(sessions.last_id + 1);
        let head = Record { id: sessions.last_id, source, ..Record::default() };
        self.view.set_segments(Vec::new());
        self.view.update(|s| {
            s.session = Some(Session { record: head.id, source, names: Vec::new() });
            (s.total_audio_ms, s.total_wall_ms) = (0, 0);
        });
        sessions.live = Some(Live { head, since: first_segment, saved });
        drop(sessions);
        // 화자 번호를 처음부터 다시 매긴다. 앞선 기록의 구간은 그 전에 모두 처리된다.
        if let Some(labeler) = &*self.labeler.read().unwrap() {
            labeler.restart();
        }
    }

    pub(super) fn start_segment(&self, id: i32) {
        self.view.add_segment(Segment { id, started_at: now(), ..Segment::default() });
    }

    /// 구간을 바꾼다. 화면에 없으면 마무리하고 있는 기록에서 찾는다.
    pub(super) fn edit(&self, id: i32, edit: impl FnOnce(&mut Segment)) {
        let mut edit = Some(edit);
        let shown = self.view.edit_segment(id, |s| edit.take().expect("called once")(s));
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(segment) = shown {
            if let Some(live) = sessions.live.as_ref().filter(|live| live.saved && !segment.pending())
                && self.view.settings().keep != Keep::Never
            {
                self.records.lock().unwrap().append(&live.head, &segment);
            }
            drop(sessions);
            return self.save_finished();
        }
        let found = sessions.closing.iter_mut().flat_map(|c| &mut c.record.segments).find(|s| s.id == id);
        if let (Some(segment), Some(edit)) = (found, edit) {
            edit(segment);
        }
        drop(sessions);
        self.save_finished();
    }

    /// 화면과 마무리하고 있는 기록의 구간을 모두 바꾼다.
    pub(super) fn edit_all(&self, edit: impl Fn(&mut Segment)) {
        self.view.edit_segments(&edit);
        let mut sessions = self.sessions.lock().unwrap();
        sessions.closing.iter_mut().flat_map(|c| &mut c.record.segments).for_each(edit);
        drop(sessions);
        self.save_finished();
    }

    /// 받아쓰기와 전사가 모두 끝난 기록을 저장한다.
    pub(super) fn save_finished(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        let mut done: Vec<Record> = Vec::new();
        sessions.closing.retain(|c| {
            let finished = finished(&c.record.segments);
            if finished && c.saved {
                done.push(c.record.clone());
            }
            !finished
        });
        let recording = self.view.read(|s| s.recording);
        // 남기면 안 되는 글은 입력란에 다 적은 뒤 메모리에서도 지운다.
        if !recording && self.view.private() {
            let segments = self.view.segments();
            if !segments.is_empty() && finished(&segments) {
                sessions.live = None;
                self.view.set_segments(Vec::new());
                self.view.update(|s| s.session = None);
            }
        }
        if let Some(live) = sessions.live.as_ref().filter(|live| live.saved && !recording) {
            let segments = self.view.segments();
            if finished(&segments) {
                done.push(Record { segments, ..live.head.clone() });
            }
        }
        if done.is_empty() {
            return;
        }
        // 저장을 마칠 때까지 `sessions`를 놓지 않는다. 놓으면 그 사이에 버리거나 지운 기록을 되살릴 수 있다.
        let keep = self.view.settings().keep;
        let mut records = self.records.lock().unwrap();
        for mut record in done {
            record.segments.retain(|s| s.state == SegmentState::Done);
            if keep == Keep::Never { records.count(&record) } else { records.save(&record) }
        }
        drop((records, sessions));
        self.show_records();
    }

    /// 마지막으로 마이크를 켠 뒤에 받아쓴 글을 버린다. 그 전에 받아쓴 글이 없으면 기록도 없앤다.
    pub fn discard(&self) {
        self.finish_recording();
        if let Some(engine) = &*self.engine.read().unwrap() {
            engine.worker.cancel_all();
            if let Some(aligner) = &engine.aligner {
                aligner.cancel_all();
            }
        }
        let mut sessions = self.sessions.lock().unwrap();
        let Some(live) = &sessions.live else { return };
        let mut left = self.view.segments();
        left.retain(|s| s.id < live.since);
        for segment in &mut left {
            segment.aligning = false;
            if segment.pending() {
                segment.state = SegmentState::Failed;
            }
        }
        if left.is_empty() {
            self.records.lock().unwrap().save(&live.head);
            sessions.live = None;
        }
        let total = |value: fn(&Segment) -> u64| left.iter().map(value).sum::<u64>();
        let totals = (total(|s| s.audio_ms), total(|s| s.wall_ms));
        let session_ended = left.is_empty();
        self.view.set_segments(left);
        self.view.update(|s| {
            (s.total_audio_ms, s.total_wall_ms) = totals;
            if session_ended {
                s.session = None;
            }
        });
        drop(sessions);
        self.show_records();
        self.save_finished();
    }

    /// 저장해 둔 목록을 화면에 보낸다.
    pub(super) fn show_records(&self) {
        let records = self.records.lock().unwrap();
        self.view.set_list(Event::Records(records.summaries()));
        self.view.set_list(Event::Usage(records.usage.clone()));
    }

    pub(super) fn show_dictionary(&self) {
        self.view.set_list(Event::Dictionary(self.records.lock().unwrap().dictionary.clone()));
    }

    /// 두는 기간이 지난 기록을 지운다.
    pub(super) fn expire_records(&self) {
        let live = self.view.read(|s| s.session.as_ref().map(|session| session.record));
        if self.records.lock().unwrap().expire(self.view.settings().keep, now(), live) {
            self.show_records();
        }
    }

    pub(super) fn delete_record(&self, id: u64) {
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.live.as_ref().is_some_and(|live| live.head.id == id) {
            sessions.live = None;
            self.view.set_segments(Vec::new());
            self.view.update(|s| s.session = None);
        }
        drop(sessions);
        self.records.lock().unwrap().delete(id);
        self.show_records();
    }

    pub(super) fn clear_records(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        (sessions.live, sessions.closing) = (None, Vec::new());
        self.view.set_segments(Vec::new());
        self.view.update(|s| s.session = None);
        drop(sessions);
        self.records.lock().unwrap().clear();
        self.show_records();
    }

    pub(super) fn name_speaker(&self, id: u64, speaker: i32, name: &str) {
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(live) = sessions.live.as_mut().filter(|live| live.head.id == id) {
            set_name(&mut live.head.names, speaker, name);
            let session = Session { record: id, source: live.head.source, names: live.head.names.clone() };
            self.view.update(|s| s.session = Some(session));
        }
        drop(sessions);
        let named = self.records.lock().unwrap().name_speaker(id, speaker, name);
        if let Some(record) = named {
            self.view.answer(Event::Record(Box::new(record)));
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::{TempDir, tempdir};
    use verbatim_core::settings::Change;

    use super::*;
    use crate::platform::Dirs;

    /// 모델이 없는 제어부. 전사 결과는 시험하는 쪽이 넣는다.
    fn controller() -> (&'static Controller, TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let dirs = Dirs {
            files: folder("files"),
            external: folder("ext"),
            models: folder("models"),
            native_libs: folder("lib"),
        };
        (Controller::start(dirs, "1.0.0"), dir)
    }

    fn record(controller: &Controller, on: bool) {
        controller.view.update(|s| s.recording = on);
        controller.save_finished();
    }

    fn finish(controller: &Controller, id: i32, text: &str) {
        controller.edit(id, |s| {
            (s.state, s.text, s.audio_ms) = (SegmentState::Done, text.to_owned(), 1000);
        });
    }

    fn saved(controller: &Controller) -> Vec<String> {
        controller.records.lock().unwrap().summaries().into_iter().map(|s| s.preview).collect()
    }

    #[test]
    fn a_dictation_is_saved_when_its_last_words_are_ready() {
        let (controller, _dir) = controller();
        controller.begin(false, Source::App, true, 0);
        record(controller, true);
        controller.start_segment(0);
        controller.start_segment(1);
        finish(controller, 0, "하나.");
        controller.edit(1, |s| s.state = SegmentState::Queued);
        record(controller, false);
        assert!(saved(controller).is_empty());
        finish(controller, 1, "둘.");
        assert_eq!(saved(controller), ["하나. 둘."]);

        // 이어서 말하면 같은 기록에 붙는다.
        controller.begin(true, Source::App, true, 2);
        controller.start_segment(2);
        finish(controller, 2, "셋.");
        assert_eq!(saved(controller), ["하나. 둘. 셋."]);
    }

    #[test]
    fn a_new_dictation_lets_the_previous_one_finish() {
        let (controller, _dir) = controller();
        controller.begin(false, Source::App, true, 0);
        controller.start_segment(0);
        controller.begin(false, Source::Keyboard, true, 1);
        controller.start_segment(1);
        assert_eq!(controller.view.segments().iter().map(|s| s.id).collect::<Vec<_>>(), [1]);
        finish(controller, 0, "앞의 글");
        assert_eq!(saved(controller), ["앞의 글"]);
        finish(controller, 1, "뒤의 글");
        assert_eq!(saved(controller), ["뒤의 글", "앞의 글"]);
    }

    #[test]
    fn discarding_removes_only_what_was_said_last() {
        let (controller, _dir) = controller();
        controller.begin(false, Source::App, true, 0);
        controller.start_segment(0);
        finish(controller, 0, "남는 글");
        controller.begin(true, Source::App, true, 1);
        controller.start_segment(1);
        finish(controller, 1, "버리는 글");
        controller.discard();
        assert_eq!(saved(controller), ["남는 글"]);

        controller.begin(false, Source::App, true, 2);
        controller.start_segment(2);
        finish(controller, 2, "버리는 글");
        controller.discard();
        assert_eq!(saved(controller), ["남는 글"]);
        assert!(controller.view.segments().is_empty() && controller.view.read(|s| s.session.is_none()));
    }

    #[test]
    fn nothing_is_kept_when_the_user_or_a_test_asks_so() {
        let (controller, _dir) = controller();
        controller.begin(false, Source::App, false, 0);
        controller.start_segment(0);
        finish(controller, 0, "시험");
        assert!(saved(controller).is_empty() && controller.records.lock().unwrap().usage.is_empty());

        controller.change([Change::Keep(Keep::Never)]);
        controller.begin(false, Source::App, true, 1);
        controller.start_segment(1);
        finish(controller, 1, "남기지 않는 글");
        assert!(saved(controller).is_empty());
        assert_eq!(controller.records.lock().unwrap().usage.len(), 1);
    }

    #[test]
    fn private_words_are_forgotten_when_they_have_been_typed() {
        let (controller, _dir) = controller();
        controller.begin(false, Source::Keyboard, false, 0);
        record(controller, true);
        controller.view.set_private(true);
        controller.start_segment(0);
        controller.edit(0, |s| s.state = SegmentState::Queued);
        record(controller, false);
        assert_eq!(controller.view.segments().len(), 1);
        finish(controller, 0, "비밀");
        assert!(controller.view.segments().is_empty() && controller.view.read(|s| s.session.is_none()));
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn a_name_given_while_talking_is_saved_with_the_record() {
        let (controller, _dir) = controller();
        controller.begin(false, Source::App, true, 0);
        record(controller, true);
        controller.start_segment(0);
        let id = controller.view.read(|s| s.session.clone().unwrap().record);
        controller.name_speaker(id, 1, "민지");
        finish(controller, 0, "글");
        record(controller, false);
        assert_eq!(controller.records.lock().unwrap().load(id).unwrap().names, [(1, "민지".to_owned())]);
        controller.delete_record(id);
        assert!(saved(controller).is_empty() && controller.view.segments().is_empty());
    }
}
