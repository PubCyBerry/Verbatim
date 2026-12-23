//! 받아쓰기 한 번의 수명. 시작하고, 이어 쓰고, 버리고, 지우고, 다 끝나면 기록으로 저장한다.
//!
//! 마이크를 켤 때마다 받아쓰기가 하나 생기고, 이어서 말하면 같은 받아쓰기에 붙는다. 구간은 그 구간을 말한 받아쓰기가 갖고 있고,
//! 화면은 앱에서 말한 가장 새 받아쓰기의 사본을 보여 준다. 앞선 받아쓰기의 전사가 끝나기 전에 새로 말하기 시작하면, 앞선
//! 받아쓰기는 화면 밖에서 마저 채운 뒤 저장한다. 음성 키보드의 받아쓰기는 따로 있어 화면에 보이는 글을 바꾸지 않는다.
//!
//! 구간과 받아쓰기를 바꾸는 일은 모두 `sessions`를 잡은 채로 한다. 여러 lock이 필요하면 `recording`, `engine`, `labeler`,
//! `sessions`, `records`, `view`의 순서로 잡는다.

use std::{
    io,
    sync::MutexGuard,
    time::{SystemTime, UNIX_EPOCH},
};

use verbatim_core::{
    ipc::Event,
    record::{Keep, Record, Source},
    settings::Settings,
    speaker::Cast,
    state::{Segment, SegmentState, Session, refine_all},
};

use super::{Controller, engine::Engine};
use crate::records::set_name;

/// 받아쓰기 한 번.
struct Dictation {
    /// 전사하지 못한 구간과 아직 전사하는 구간도 들어 있다.
    record: Record,
    /// 마지막으로 마이크를 켠 뒤 처음 만든 구간의 번호.
    since: i32,
    /// 기록하지 않는 입력란에서 말했거나 자동 시험이 만든 글은 저장하지 않는다.
    saved: bool,
    /// 비밀번호처럼 남기면 안 되는 글인지 여부. 자동 시험이 만든 글은 시험이 끝난 뒤에 읽으므로 넣지 않는다.
    private: bool,
    /// 마이크가 켜져 있는지 여부.
    listening: bool,
    /// 저장한 뒤에 바뀌었는지 여부.
    changed: bool,
    /// 저장하지 못했음을 사용자에게 알렸는지 여부.
    warned: bool,
    /// 이 번호부터의 구간은 아직 낱말을 배우지 않았다. 이어서 말하거나 이름을 붙여 다시 저장할 때 같은 글을 또 배우지 않게 한다.
    unlearned: i32,
}

impl Dictation {
    /// 듣고 있거나 결과를 기다리는 구간이 있는지 여부.
    fn busy(&self) -> bool {
        self.listening || self.record.segments.iter().any(|s| s.pending() || s.aligning || s.labeling)
    }

    fn session(&self) -> Session {
        let Record { id: record, source, ref names, .. } = self.record;
        Session { record, source, names: names.clone() }
    }

    /// 전사를 마친 구간의 음성 길이와 걸린 시간의 합.
    fn totals(&self) -> (u64, u64) {
        let done = self.record.segments.iter().filter(|s| !s.pending());
        done.fold((0, 0), |(audio, wall), s| (audio + s.audio_ms, wall + s.wall_ms))
    }
}

/// 구간을 말한 받아쓰기.
pub struct Owner {
    pub record: u64,
    pub source: Source,
    /// 그 기록에서 이미 쓰고 있어 다른 사람에게 다시 줄 수 없는 화자 번호 가운데 가장 큰 것.
    pub speakers: i32,
}

/// [`Controller`]가 다루는 받아쓰기들.
#[derive(Default)]
pub struct Sessions {
    /// 앱의 화면에 보이는 받아쓰기.
    live: Option<Dictation>,
    /// 음성 키보드로 마지막에 말한 받아쓰기.
    typing: Option<Dictation>,
    /// 새 받아쓰기에 자리를 내준 뒤에도 전사나 저장이 남아 있는 받아쓰기.
    closing: Vec<Dictation>,
    /// 마지막으로 만든 기록의 번호.
    last_id: u64,
}

impl Sessions {
    fn all(&self) -> impl Iterator<Item = &Dictation> {
        self.closing.iter().chain(&self.typing).chain(&self.live)
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Dictation> {
        self.closing.iter_mut().chain(&mut self.typing).chain(&mut self.live)
    }

    /// 앱이나 음성 키보드로 마지막에 말한 받아쓰기.
    fn latest(&mut self, source: Source) -> &mut Option<Dictation> {
        match source {
            Source::App => &mut self.live,
            Source::Keyboard => &mut self.typing,
        }
    }

    /// 듣고 있거나 결과를 기다리는 받아쓰기가 있는지 여부.
    pub fn busy(&self) -> bool {
        self.all().any(Dictation::busy)
    }
}

/// 지금의 epoch ms.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

impl Controller {
    /// 새 구간을 넣을 받아쓰기를 준비한다. `resume`이면 방금 받아쓴 기록에 잇는다.
    ///
    /// 저장하는 글과 저장하지 않는 글은 한 기록에 섞지 않는다. 두는 기간이 지난 기록에 이으면 새로 말한 글도
    /// 바로 지워지므로 새 기록을 만든다.
    pub(super) fn begin(&self, resume: bool, source: Source, saved: bool, first_segment: i32) {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        let fits = |live: &Dictation| {
            let expired = keep != Keep::Never && keep.expired(live.record.id, now());
            resume && live.saved == saved && !expired
        };
        let latest = sessions.latest(source);
        if let Some(latest) = latest.as_mut().filter(|latest| fits(latest)) {
            (latest.since, latest.listening) = (first_segment, true);
        } else {
            let previous = latest.take();
            sessions.closing.extend(previous);
            self.open(&mut sessions, source, saved, first_segment, Vec::new());
        }
        self.view.update(|s| s.by = source);
        self.save_finished(&mut sessions);
        self.expire(&sessions);
    }

    /// 마이크가 켜진 새 받아쓰기를 만든다.
    fn open(&self, sessions: &mut Sessions, source: Source, saved: bool, since: i32, segments: Vec<Segment>) {
        sessions.last_id = now().max(sessions.last_id + 1);
        let record = Record { id: sessions.last_id, source, names: Vec::new(), segments };
        let private = source == Source::Keyboard && !saved && !self.view.read(|s| s.replaying);
        let (listening, changed, warned, unlearned) = (true, false, false, 0);
        let latest = Dictation { record, since, saved, private, listening, changed, warned, unlearned };
        *sessions.latest(source) = Some(latest);
        self.show(sessions, source);
    }

    /// 마지막에 말한 받아쓰기가 바뀌었음을 화면이나 음성 키보드에 알린다.
    fn show(&self, sessions: &mut Sessions, source: Source) {
        let latest = sessions.latest(source).as_ref();
        let segments = latest.map(|latest| latest.record.segments.clone()).unwrap_or_default();
        if source == Source::Keyboard {
            return self.view.set_typed(segments);
        }
        self.view.set_segments(segments);
        self.view.update(|s| {
            s.session = latest.map(Dictation::session);
            (s.total_audio_ms, s.total_wall_ms) = latest.map(Dictation::totals).unwrap_or_default();
        });
    }

    /// 마이크가 꺼지고 마지막 구간까지 전사 대기열에 들어갔다.
    pub(super) fn end(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        sessions.all_mut().for_each(|d| d.listening = false);
        self.save_finished(&mut sessions);
    }

    /// 마이크가 켜져 있는지 여부.
    pub(super) fn listening(&self) -> bool {
        self.sessions.lock().unwrap().all().any(|d| d.listening)
    }

    pub(super) fn start_segment(&self, id: i32) {
        let mut sessions = self.sessions.lock().unwrap();
        let Some(dictation) = sessions.all_mut().find(|d| d.listening) else { return };
        let segment = Segment { id, started_at: now(), ..Segment::default() };
        dictation.record.segments.push(segment.clone());
        match dictation.record.source {
            Source::App => self.view.add_segment(segment),
            Source::Keyboard => self.view.type_segment(segment),
        }
    }

    /// 말소리가 아니어서 구간을 없앤다.
    pub(super) fn drop_segment(&self, id: i32) {
        let mut sessions = self.sessions.lock().unwrap();
        sessions.all_mut().for_each(|d| d.record.segments.retain(|s| s.id != id));
        self.view.drop_segment(id);
        self.view.drop_typed(id);
        self.save_finished(&mut sessions);
    }

    /// 이 구간을 말한 받아쓰기. 버리거나 지운 구간이면 `None`.
    pub(super) fn owner(&self, id: i32) -> Option<Owner> {
        let sessions = self.sessions.lock().unwrap();
        let Record { id: record, source, segments, .. } =
            &sessions.all().find(|d| d.record.segments.iter().any(|s| s.id == id))?.record;
        // 화자가 한 명이면 번호를 다시 매겨도 같은 사람으로 본다. 그러지 않으면 혼자 말한 글에 화자가 두 명으로 나온다.
        let several = !Cast::of(segments).is_empty();
        let highest = segments.iter().flat_map(|s| &s.turns).map(|turn| turn.speaker).max();
        Some(Owner { record: *record, source: *source, speakers: highest.filter(|_| several).unwrap_or(0) })
    }

    /// 구간을 바꾼다. 버리거나 지운 구간이면 아무것도 하지 않는다.
    pub(super) fn edit(&self, id: i32, edit: impl FnOnce(&mut Segment)) {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        let id_of = |dictation: &Option<Dictation>| dictation.as_ref().map(|d| d.record.id);
        let (live, typing) = (id_of(&sessions.live), id_of(&sessions.typing));
        let owner = sessions.all_mut().find_map(|dictation| {
            let index = dictation.record.segments.iter().rposition(|s| s.id == id)?;
            Some((dictation, index))
        });
        let Some((dictation, index)) = owner else { return };
        edit(&mut dictation.record.segments[index]);
        dictation.changed = true;
        let segment = dictation.record.segments[index].clone();
        // 다 끝난 받아쓰기는 바로 아래에서 전체를 저장한다.
        if dictation.saved && dictation.busy() && !segment.pending() && keep != Keep::Never {
            let written = self.records.lock().unwrap().append(&dictation.record, &segment);
            written.unwrap_or_else(|e| self.warn(dictation, &e));
        }
        if typing == Some(dictation.record.id) {
            self.view.type_segment(segment);
        } else if live == Some(dictation.record.id) {
            let totals = dictation.totals();
            let done = !segment.pending();
            self.view.edit_segment(id, |s| *s = segment);
            if done {
                self.view.update(|s| (s.total_audio_ms, s.total_wall_ms) = totals);
            }
        }
        self.save_finished(&mut sessions);
    }

    /// 화자 구분 모델을 닫아 결과가 오지 않을 구간을 더 기다리지 않는다.
    pub(super) fn stop_labeling(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        for dictation in sessions.all_mut() {
            for segment in dictation.record.segments.iter_mut().filter(|s| s.labeling) {
                segment.labeling = false;
                dictation.changed = true;
            }
        }
        self.view.edit_segments(|s| s.labeling = false);
        self.save_finished(&mut sessions);
    }

    /// 받아쓰기와 전사가 모두 끝난 기록을 다듬어 저장한다. 저장하지 못한 기록은 두었다가 다음에 다시 저장한다.
    fn save_finished(&self, sessions: &mut Sessions) {
        let settings = self.view.settings();
        let keep = settings.keep;
        let live = sessions.live.as_ref().map(|live| live.record.id);
        let mut listed = false;
        for dictation in sessions.all_mut().filter(|d| d.changed && !d.busy()) {
            let before = dictation.record.segments.clone();
            refine(&mut dictation.record, &settings);
            if live == Some(dictation.record.id) {
                for (segment, _) in dictation.record.segments.iter().zip(&before).filter(|(new, old)| new != old) {
                    self.view.edit_segment(segment.id, |s| *s = segment.clone());
                }
            }
            if !dictation.saved {
                dictation.changed = false;
                continue;
            }
            let mut record = dictation.record.clone();
            record.segments.retain(|s| s.state == SegmentState::Done);
            let mut records = self.records.lock().unwrap();
            let written = if keep == Keep::Never { records.count(&record) } else { records.save(&record) };
            drop(records);
            match written {
                Ok(()) => {
                    (dictation.changed, dictation.warned, listed) = (false, false, true);
                    for segment in record.segments.iter().filter(|s| s.id >= dictation.unlearned) {
                        self.learned.memory.learn(&segment.text);
                    }
                    let last = record.segments.iter().map(|s| s.id).max();
                    dictation.unlearned = last.map_or(0, |id| id + 1).max(dictation.unlearned);
                }
                Err(e) => self.warn(dictation, &e),
            }
        }
        sessions.closing.retain(|d| d.changed || d.busy());
        // 남기면 안 되는 글은 입력란에 다 적은 뒤 메모리에서도 지운다.
        let forgotten = |d: &Dictation| d.private && !d.busy() && !d.record.segments.is_empty();
        if sessions.typing.take_if(|d| forgotten(d)).is_some() {
            self.show(sessions, Source::Keyboard);
        }
        if listed {
            self.show_records();
            self.save_learned();
        }
        self.settled.notify_all();
    }

    fn warn(&self, dictation: &mut Dictation, error: &io::Error) {
        if !std::mem::replace(&mut dictation.warned, true) {
            self.cannot_save("기록", "앱으로 돌아오면 다시 저장합니다", error);
        }
    }

    /// `source`에서 마지막으로 마이크를 켠 뒤에 받아쓴 글을 버린다. 그 전에 받아쓴 글이 없으면 기록도 없앤다.
    pub fn discard(&self, source: Source) {
        // 버리는 동안 새로 시작하지 못하도록 끝까지 잡고 있는다.
        let mut recording = self.recording.lock().unwrap();
        if let Some(recording) = recording.take_if(|_| self.view.read(|s| s.by == source)) {
            recording.finish();
        }
        let engine = self.engine.read().unwrap();
        let mut sessions = self.sessions.lock().unwrap();
        let slot = sessions.latest(source);
        let Some(latest) = slot else { return };
        let since = latest.since;
        let (left, said) = std::mem::take(&mut latest.record.segments).into_iter().partition(|s| s.id < since);
        latest.record.segments = left;
        cancel(engine.as_ref(), &said);
        if latest.record.segments.is_empty() {
            let id = latest.record.id;
            *slot = None;
            let removed = self.records.lock().unwrap().save(&Record { id, ..Record::default() });
            removed.unwrap_or_else(|e| self.cannot_remove(&e));
            self.show_records();
        } else {
            latest.changed = true;
        }
        self.show(&mut sessions, source);
        self.save_finished(&mut sessions);
    }

    /// 저장한 기록. 새것부터 차례로.
    #[cfg(test)]
    pub fn saved_records(&self) -> Vec<Record> {
        let records = self.records.lock().unwrap();
        records.summaries().iter().filter_map(|summary| records.load(summary.id)).collect()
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

    /// 저장하지 못한 기록을 다시 저장하고 두는 기간이 지난 기록을 지운다.
    pub(super) fn tidy_records(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        // 이번에도 저장하지 못하면 다시 알린다.
        sessions.all_mut().for_each(|d| d.warned = false);
        self.save_finished(&mut sessions);
        self.expire(&sessions);
    }

    /// 두는 기간이 지난 기록을 지운다. 아직 받아쓰고 있는 기록은 끝난 뒤에 지운다.
    fn expire(&self, sessions: &Sessions) {
        let busy: Vec<u64> = sessions.all().filter(|d| d.busy()).map(|d| d.record.id).collect();
        if self.records.lock().unwrap().expire(self.view.settings().keep, now(), &busy) {
            self.show_records();
        }
    }

    pub(super) fn delete_record(&self, id: u64) {
        let _sessions = self.forget(|record| record == id);
        let removed = self.records.lock().unwrap().delete(id);
        removed.unwrap_or_else(|e| self.cannot_remove(&e));
        self.show_records();
    }

    pub(super) fn clear_records(&self) {
        let _sessions = self.forget(|_| true);
        let removed = self.records.lock().unwrap().clear();
        removed.unwrap_or_else(|e| self.cannot_remove(&e));
        self.show_records();
    }

    /// 지우는 기록의 받아쓰기를 없애고 남은 전사를 취소한다. 지금 듣고 있으면 말하는 중인 구간부터 새 기록에 이어 받아쓴다.
    ///
    /// 돌려준 lock은 기록 파일을 지울 때까지 잡고 있어야 한다. 먼저 놓으면 새 기록에 덧붙인 글까지 지울 수 있다.
    fn forget(&self, deleted: impl Fn(u64) -> bool) -> MutexGuard<'_, Sessions> {
        let engine = self.engine.read().unwrap();
        let mut sessions = self.sessions.lock().unwrap();
        sessions.closing.retain(|d| {
            let deleted = deleted(d.record.id);
            if deleted {
                cancel(engine.as_ref(), &d.record.segments);
            }
            !deleted
        });
        for source in [Source::App, Source::Keyboard] {
            let Some(latest) = sessions.latest(source).take_if(|latest| deleted(latest.record.id)) else { continue };
            let (speaking, said): (Vec<_>, Vec<_>) = latest
                .record
                .segments
                .into_iter()
                .partition(|s| latest.listening && s.state == SegmentState::Listening);
            cancel(engine.as_ref(), &said);
            if latest.listening {
                self.open(&mut sessions, source, latest.saved, latest.since, speaking);
            } else {
                self.show(&mut sessions, source);
            }
        }
        self.settled.notify_all();
        sessions
    }

    /// 구간의 글을 말한 그대로로 바꾸거나 다시 다듬은 글로 바꾼다.
    pub(super) fn use_said(&self, id: u64, segment: i32, said: bool) {
        // 구간의 번호는 앱을 다시 시작하면 처음부터 다시 매기므로 기록도 같아야 한다.
        if self.owner(segment).is_some_and(|owner| owner.record == id) {
            return self.edit(segment, |s| s.use_said(said));
        }
        let settings = self.view.settings();
        let changed = self.records.lock().unwrap().edit(id, |record| {
            record.segments.iter_mut().filter(|s| s.id == segment).for_each(|s| s.use_said(said));
            // 이 구간에서 고친 말이 앞 구간의 글을 바꾸었을 수 있다.
            refine(record, &settings);
        });
        match changed {
            Ok(Some(record)) => {
                self.view.answer(Event::Record(Box::new(record)));
                self.show_records();
            }
            Ok(None) => {}
            Err(e) => self.cannot_save("바꾼 글", "공간을 비운 뒤 다시 바꿔 주세요", &e),
        }
    }

    pub(super) fn name_speaker(&self, id: u64, speaker: i32, name: &str) {
        let mut sessions = self.sessions.lock().unwrap();
        for dictation in sessions.all_mut().filter(|d| d.record.id == id) {
            set_name(&mut dictation.record.names, speaker, name);
            dictation.changed = true;
        }
        if let Some(live) = sessions.live.as_ref().filter(|live| live.record.id == id) {
            self.view.update(|s| s.session = Some(live.session()));
        }
        self.save_finished(&mut sessions);
        let named = self.records.lock().unwrap().name_speaker(id, speaker, name);
        match named {
            Ok(Some(record)) => self.view.answer(Event::Record(Box::new(record))),
            Ok(None) => {}
            Err(e) => self.cannot_save("화자의 이름", "공간을 비운 뒤 다시 적어 주세요", &e),
        }
    }
}

/// 글 전체를 다듬는다. 음성 키보드의 글은 입력란에 이미 넣은 글과 같아야 하므로 그대로 둔다.
fn refine(record: &mut Record, settings: &Settings) {
    if record.source == Source::App && settings.clean {
        refine_all(&mut record.segments, settings.rules());
    }
}

/// 이 구간들의 전사를 취소한다. 정렬과 화자 구분은 실행하기 전에 구간이 남아 있는지 스스로 확인한다.
fn cancel(engine: Option<&Engine>, segments: &[Segment]) {
    if let Some(engine) = engine {
        engine.worker.cancel(|id| segments.iter().any(|s| s.id == id));
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::{Arc, Mutex, mpsc},
        thread,
        time::Duration,
    };

    use tauri::ipc::{Channel, InvokeResponseBody};
    use tempfile::{TempDir, tempdir};
    use verbatim_core::{ipc::Command, settings::Change, speaker::SpeakerTurn};

    use super::*;
    use crate::{platform::Dirs, records::Records};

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

    /// 마이크를 켠다. 새로 만든 기록이나 이어 쓰는 기록의 번호를 돌려준다.
    fn start(controller: &Controller, resume: bool, source: Source, saved: bool, first: i32) -> u64 {
        controller.begin(resume, source, saved, first);
        controller.view.update(|s| s.recording = true);
        controller.sessions.lock().unwrap().latest(source).as_ref().unwrap().record.id
    }

    fn stop(controller: &Controller) {
        controller.view.update(|s| s.recording = false);
        controller.end();
    }

    fn finish(controller: &Controller, id: i32, text: &str) {
        controller.edit(id, |s| {
            (s.state, s.text, s.audio_ms) = (SegmentState::Done, text.to_owned(), 1000);
        });
    }

    /// 구간 하나를 말하고 마이크를 끈 뒤 전사까지 마친다.
    fn dictate(controller: &Controller, source: Source, id: i32, text: &str) -> u64 {
        let record = start(controller, false, source, true, id);
        controller.start_segment(id);
        stop(controller);
        finish(controller, id, text);
        record
    }

    fn saved(controller: &Controller) -> Vec<String> {
        previews(&controller.records.lock().unwrap())
    }

    fn previews(records: &Records) -> Vec<String> {
        records.summaries().into_iter().map(|s| s.preview).collect()
    }

    /// 앱을 다시 시작했을 때의 목록.
    fn after_restart(dir: &TempDir) -> Vec<String> {
        previews(&Records::open(&dir.path().join("files")))
    }

    fn shown(controller: &Controller) -> Vec<i32> {
        controller.view.segments().iter().map(|s| s.id).collect()
    }

    fn typed(controller: &Controller) -> Vec<i32> {
        controller.view.typed().iter().map(|s| s.id).collect()
    }

    /// 화면을 열고, 화면이 받는 알림을 모은다.
    fn notices(controller: &Controller) -> Arc<Mutex<Vec<String>>> {
        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink = notices.clone();
        controller.view.attach(Channel::new(move |body| {
            let InvokeResponseBody::Json(json) = body else { panic!("not JSON") };
            if let Event::Notice(text) = serde_json::from_str(&json).unwrap() {
                sink.lock().unwrap().push(text);
            }
            Ok(())
        }));
        controller.set_visible(true);
        notices
    }

    fn record_file(dir: &TempDir, id: u64, extension: &str) -> PathBuf {
        dir.path().join(format!("files/records/{id}.{extension}"))
    }

    fn exists(path: impl AsRef<Path>) -> bool {
        path.as_ref().exists()
    }

    #[test]
    fn a_dictation_is_saved_when_its_last_words_are_ready() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0);
        controller.start_segment(1);
        finish(controller, 0, "하나.");
        controller.edit(1, |s| s.state = SegmentState::Queued);
        stop(controller);
        assert!(saved(controller).is_empty());
        finish(controller, 1, "둘.");
        assert_eq!(saved(controller), ["하나. 둘."]);

        // 이어서 말하면 같은 기록에 붙는다.
        start(controller, true, Source::App, true, 2);
        controller.start_segment(2);
        finish(controller, 2, "셋.");
        stop(controller);
        assert_eq!(saved(controller), ["하나. 둘. 셋."]);
    }

    #[test]
    fn the_whole_text_is_refined_when_the_dictation_ends() {
        let (controller, _dir) = controller();
        for (source, first, wanted) in
            [(Source::App, 0, "내일 4시에 만나요."), (Source::Keyboard, 2, "내일 세 시에 만나요. 아니 네 시에 만나요.")]
        {
            start(controller, false, source, true, first);
            let words = || match source {
                Source::App => controller.view.segments(),
                Source::Keyboard => controller.view.typed(),
            };
            for (id, text) in [(first, "내일 세 시에 만나요."), (first + 1, "아니 네 시에 만나요.")] {
                controller.start_segment(id);
                finish(controller, id, text);
            }
            assert_eq!(words()[0].text, "내일 세 시에 만나요.");
            stop(controller);
            assert_eq!(saved(controller)[0], wanted);
            assert_eq!(words()[0].said(), "내일 세 시에 만나요.");
        }
        // 이어서 말하면 말한 그대로의 글에서 다시 다듬는다.
        start(controller, false, Source::App, true, 4);
        controller.start_segment(4);
        finish(controller, 4, "내일 세 시에 만나요.");
        stop(controller);
        assert_eq!(saved(controller)[0], "내일 3시에 만나요.");
        start(controller, true, Source::App, true, 5);
        controller.start_segment(5);
        finish(controller, 5, "아니 네 시에 만나요.");
        stop(controller);
        assert_eq!(saved(controller)[0], "내일 4시에 만나요.");
    }

    #[test]
    fn a_segment_put_back_as_said_is_saved_and_stays() {
        let (controller, dir) = controller();
        let id = start(controller, false, Source::App, true, 0);
        for (segment, text) in [(0, "내일 세 시에 만나요."), (1, "아니 네 시에 만나요.")] {
            controller.start_segment(segment);
            finish(controller, segment, text);
        }
        stop(controller);
        let put_back = |segment, said| controller.act(Command::UseSaid { record: id, segment, said });
        put_back(1, true);
        assert_eq!(saved(controller), ["내일 3시에 만나요. 아니 네 시에 만나요."]);
        assert_eq!(controller.view.segments()[1].text, "아니 네 시에 만나요.");
        assert_eq!(after_restart(&dir), saved(controller));

        // 다른 받아쓰기를 시작한 뒤에는 저장한 기록을 바꾼다.
        dictate(controller, Source::App, 2, "다음 글");
        put_back(1, false);
        assert_eq!(saved(controller), ["다음 글", "내일 4시에 만나요."]);
        put_back(9, true);
        controller.act(Command::UseSaid { record: 1, segment: 1, said: true });
        assert_eq!(after_restart(&dir), saved(controller));
    }

    #[test]
    fn a_new_dictation_lets_the_previous_one_finish() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0);
        stop(controller);
        start(controller, false, Source::Keyboard, true, 1);
        controller.start_segment(1);
        stop(controller);
        assert_eq!((shown(controller), typed(controller)), (vec![0], vec![1]));
        finish(controller, 0, "앞의 글");
        assert_eq!(saved(controller), ["앞의 글"]);
        finish(controller, 1, "뒤의 글");
        assert_eq!(saved(controller), ["뒤의 글", "앞의 글"]);
    }

    #[test]
    fn the_app_does_not_continue_what_was_typed_with_the_keyboard() {
        let (controller, _dir) = controller();
        let typed = dictate(controller, Source::Keyboard, 0, "입력란의 글");
        let spoken = start(controller, true, Source::App, true, 1);
        assert_ne!(spoken, typed);
        assert!(controller.view.read(|s| s.dictating()) && shown(controller).is_empty());
        stop(controller);

        // 기록하지 않는 입력란에서 말한 글에도 잇지 않는다.
        start(controller, false, Source::Keyboard, false, 1);
        controller.start_segment(1);
        finish(controller, 1, "비밀");
        stop(controller);
        start(controller, true, Source::App, true, 2);
        controller.start_segment(2);
        finish(controller, 2, "앱의 글");
        stop(controller);
        assert_eq!(saved(controller), ["앱의 글", "입력란의 글"]);
    }

    #[test]
    fn the_keyboard_leaves_the_words_in_the_app_alone() {
        let (controller, _dir) = controller();
        let spoken = dictate(controller, Source::App, 0, "앱의 글");
        let session = controller.view.read(|s| s.session.clone());
        for saved in [true, false] {
            start(controller, false, Source::Keyboard, saved, 1);
            assert!(controller.view.read(|s| s.typing() && !s.dictating()));
            controller.start_segment(1);
            stop(controller);
            finish(controller, 1, "입력란의 글");
            controller.discard(Source::Keyboard);
            assert_eq!(shown(controller), [0]);
            assert_eq!(controller.view.read(|s| s.session.clone()), session);
        }
        assert_eq!(saved(controller), ["앱의 글"]);

        // 앱에서는 하던 글에 이어 말한다.
        assert_eq!(start(controller, true, Source::App, true, 2), spoken);
        assert!(controller.view.read(|s| s.dictating()));
    }

    #[test]
    fn discarding_in_the_app_does_not_touch_what_is_being_typed() {
        let (controller, _dir) = controller();
        dictate(controller, Source::App, 0, "앱의 글");
        start(controller, false, Source::Keyboard, true, 1);
        controller.start_segment(1);
        controller.discard(Source::App);
        assert_eq!((shown(controller), typed(controller)), (vec![], vec![1]));
        finish(controller, 1, "입력란의 글");
        stop(controller);
        assert_eq!(saved(controller), ["입력란의 글"]);
    }

    #[test]
    fn discarding_removes_only_what_was_said_last() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, "남는 글");
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1);
        finish(controller, 1, "버리는 글");
        stop(controller);
        controller.discard(Source::App);
        assert_eq!(saved(controller), ["남는 글"]);

        start(controller, false, Source::App, true, 2);
        controller.start_segment(2);
        finish(controller, 2, "버리는 글");
        stop(controller);
        controller.discard(Source::App);
        assert_eq!((saved(controller), after_restart(&dir)), (vec!["남는 글".to_owned()], vec!["남는 글".to_owned()]));
        assert!(controller.view.segments().is_empty() && controller.view.read(|s| s.session.is_none()));
    }

    #[test]
    fn discarding_keeps_earlier_words_that_are_still_being_transcribed() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0);
        stop(controller);
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1);
        stop(controller);
        controller.discard(Source::App);
        assert_eq!(shown(controller), [0]);
        finish(controller, 0, "먼저 한 말");
        finish(controller, 1, "버린 말");
        assert_eq!(saved(controller), ["먼저 한 말"]);
    }

    #[test]
    fn a_record_deleted_before_its_last_words_are_ready_does_not_come_back() {
        let (controller, dir) = controller();
        let old = dictate(controller, Source::App, 0, "먼저 지운 글");
        controller.delete_record(old);
        let id = start(controller, false, Source::App, true, 1);
        controller.start_segment(1);
        finish(controller, 1, "앞 구간");
        controller.start_segment(2);
        stop(controller);
        controller.delete_record(id);
        finish(controller, 2, "늦은 구간");
        assert!(saved(controller).is_empty() && !exists(record_file(&dir, id, "jsonl")));

        // 되돌리면 방금 지운 기록이 돌아온다.
        controller.act(Command::RestoreRecord);
        assert_eq!(saved(controller), ["앞 구간"]);
        controller.delete_record(id);
        assert!(after_restart(&dir).is_empty());
    }

    #[test]
    fn undo_does_not_bring_back_another_record() {
        let (controller, _dir) = controller();
        let old = dictate(controller, Source::App, 0, "먼저 지운 글");
        controller.delete_record(old);
        // 확정된 구간이 없어 파일도 없는 기록.
        let id = start(controller, false, Source::App, true, 1);
        controller.start_segment(1);
        stop(controller);
        controller.delete_record(id);
        controller.act(Command::RestoreRecord);
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn a_record_deleted_while_it_is_being_finished_does_not_come_back() {
        let (controller, dir) = controller();
        let first = dictate(controller, Source::App, 0, "하나.");
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1);
        stop(controller);
        dictate(controller, Source::App, 2, "뒤의 글");
        controller.delete_record(first);
        finish(controller, 1, "둘.");
        assert_eq!((saved(controller), after_restart(&dir)), (vec!["뒤의 글".to_owned()], vec!["뒤의 글".to_owned()]));
    }

    #[test]
    fn what_is_said_after_clearing_the_records_is_saved() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, "지난 글");
        start(controller, false, Source::App, true, 1);
        controller.start_segment(1);
        finish(controller, 1, "지운 글");
        controller.start_segment(2);
        controller.clear_records();
        // 말하는 중인 구간만 남는다.
        assert_eq!(shown(controller), [2]);
        finish(controller, 2, "하던 말.");
        controller.start_segment(3);
        finish(controller, 3, "새 말.");
        stop(controller);
        assert_eq!(
            (saved(controller), after_restart(&dir)),
            (vec!["하던 말. 새 말.".to_owned()], vec!["하던 말. 새 말.".to_owned()])
        );

        controller.clear_records();
        assert!(saved(controller).is_empty() && shown(controller).is_empty());
        assert!(controller.view.read(|s| s.session.is_none()));
    }

    #[test]
    fn nothing_is_kept_when_the_user_or_a_test_asks_so() {
        let (controller, dir) = controller();
        start(controller, false, Source::App, false, 0);
        controller.start_segment(0);
        finish(controller, 0, "시험");
        stop(controller);
        assert!(saved(controller).is_empty() && controller.records.lock().unwrap().usage.is_empty());

        controller.change([Change::Keep(Keep::Never)]);
        let id = dictate(controller, Source::App, 1, "남기지 않는 글");
        assert!(saved(controller).is_empty() && !exists(record_file(&dir, id, "jsonl")));
        assert_eq!(controller.records.lock().unwrap().usage.len(), 1);
    }

    #[test]
    fn the_last_record_is_removed_too_when_the_user_stops_keeping_them() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, "방금 받아쓴 글");
        controller.change([Change::Keep(Keep::Never)]);
        assert!(saved(controller).is_empty());
        assert_eq!(fs::read_dir(dir.path().join("files/records")).unwrap().count(), 0);
        // 화면에는 남아 있어 이어서 말할 수 있다.
        assert_eq!(shown(controller), [0]);
    }

    #[test]
    fn records_expire_without_restarting_the_app() {
        let (controller, _dir) = controller();
        controller.change([Change::Keep(Keep::Day)]);
        let add_old = || {
            let segment = Segment { state: SegmentState::Done, text: "옛 글".to_owned(), ..Segment::default() };
            let old = Record { id: now() - 25 * 60 * 60 * 1000, segments: vec![segment], ..Record::default() };
            controller.records.lock().unwrap().save(&old).unwrap();
            assert_eq!(saved(controller), ["옛 글"]);
        };
        add_old();
        controller.set_visible(false);
        controller.set_visible(true);
        assert!(saved(controller).is_empty());
        add_old();
        start(controller, false, Source::App, true, 0);
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn a_name_given_while_talking_is_saved_with_the_record() {
        let (controller, _dir) = controller();
        let id = start(controller, false, Source::App, true, 0);
        controller.start_segment(0);
        controller.name_speaker(id, 1, "민지");
        finish(controller, 0, "글");
        stop(controller);
        let names = || controller.records.lock().unwrap().load(id).unwrap().names;
        assert_eq!(names(), [(1, "민지".to_owned())]);

        // 새로 말하기 시작한 뒤에 붙인 이름도 남는다.
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1);
        stop(controller);
        start(controller, false, Source::App, true, 2);
        controller.name_speaker(id, 1, "수아");
        finish(controller, 1, "글");
        assert_eq!(names(), [(1, "수아".to_owned())]);
        controller.delete_record(id);
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn the_last_words_are_not_lost_when_a_new_dictation_starts_at_the_same_time() {
        let (controller, dir) = controller();
        const ROUNDS: i32 = 300;
        for round in 0..ROUNDS {
            let id = round * 2;
            start(controller, false, Source::App, true, id);
            controller.start_segment(id);
            stop(controller);
            thread::scope(|scope| {
                scope.spawn(|| finish(controller, id, &format!("{round}번")));
                scope.spawn(|| start(controller, false, Source::App, true, id + 1));
            });
            stop(controller);
        }
        let expected: Vec<String> = (0..ROUNDS).rev().map(|round| format!("{round}번")).collect();
        assert_eq!(saved(controller), expected);
        assert_eq!(after_restart(&dir), expected);
    }

    #[test]
    fn the_user_is_told_when_a_record_cannot_be_saved() {
        let (controller, dir) = controller();
        let notices = notices(controller);
        let id = start(controller, false, Source::App, true, 0);
        controller.start_segment(0);
        // 같은 이름의 폴더가 있으면 파일을 쓸 수 없다.
        fs::create_dir(record_file(&dir, id, "tmp")).unwrap();
        stop(controller);
        finish(controller, 0, "글");
        assert!(saved(controller).is_empty());
        assert_eq!(notices.lock().unwrap().len(), 1, "{notices:?}");

        // 쓸 수 있게 되면 앱으로 돌아왔을 때 다시 저장한다. 그 사이에 새로 말하기 시작했어도 같다.
        start(controller, false, Source::App, true, 1);
        stop(controller);
        fs::remove_dir(record_file(&dir, id, "tmp")).unwrap();
        controller.set_visible(false);
        controller.set_visible(true);
        assert_eq!((saved(controller), after_restart(&dir)), (vec!["글".to_owned()], vec!["글".to_owned()]));
        assert_eq!(notices.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_model_is_replaced_only_after_the_last_words_are_ready() {
        for _ in 0..50 {
            let (controller, _dir) = controller();
            // 앞선 받아쓰기의 전사가 화면 밖에 남아 있을 때도 기다린다.
            start(controller, false, Source::App, true, 0);
            controller.start_segment(0);
            stop(controller);
            start(controller, false, Source::App, true, 1);
            controller.start_segment(1);
            let (sender, replaced) = mpsc::channel();
            let waiting = thread::spawn(move || {
                let _recording = controller.wait_for_dictation();
                sender.send(saved(controller)).unwrap();
            });
            stop(controller);
            finish(controller, 1, "뒤의 글");
            assert!(replaced.recv_timeout(Duration::from_millis(5)).is_err() && controller.in_use());
            finish(controller, 0, "앞의 글");
            assert_eq!(replaced.recv(), Ok(vec!["뒤의 글".to_owned(), "앞의 글".to_owned()]));
            waiting.join().unwrap();
            assert!(!controller.in_use());
        }
    }

    #[test]
    fn dictations_and_deletions_at_the_same_time_leave_nothing_behind() {
        let (controller, dir) = controller();
        for id in 0..200 {
            let record = start(controller, false, Source::App, true, id);
            controller.start_segment(id);
            stop(controller);
            thread::scope(|scope| {
                scope.spawn(|| finish(controller, id, "글"));
                scope.spawn(|| controller.delete_record(record));
            });
            assert!(saved(controller).is_empty() && !exists(record_file(&dir, record, "jsonl")));
        }
        assert!(after_restart(&dir).is_empty() && !controller.in_use());
    }

    #[test]
    fn words_are_attributed_to_the_dictation_they_were_said_in() {
        let (controller, _dir) = controller();
        let spoken = start(controller, false, Source::App, true, 0);
        controller.start_segment(0);
        stop(controller);
        let typed = start(controller, false, Source::Keyboard, true, 1);
        controller.start_segment(1);
        let owner = |id| controller.owner(id).map(|owner| (owner.record, owner.source));
        assert_eq!(owner(0), Some((spoken, Source::App)));
        assert_eq!(owner(1), Some((typed, Source::Keyboard)));
        stop(controller);
        controller.discard(Source::Keyboard);
        assert_eq!((owner(0), owner(1)), (Some((spoken, Source::App)), None));
    }

    #[test]
    fn a_speaker_number_is_reserved_only_when_several_people_spoke() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0);
        let turn = |speaker| SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 };
        controller.edit(0, |s| s.turns = vec![turn(1)]);
        assert_eq!(controller.owner(0).unwrap().speakers, 0);
        controller.edit(0, |s| s.turns = vec![turn(1), turn(2)]);
        assert_eq!(controller.owner(0).unwrap().speakers, 2);
    }

    #[test]
    fn private_words_are_forgotten_when_they_have_been_typed() {
        let (controller, _dir) = controller();
        start(controller, false, Source::Keyboard, false, 0);
        controller.start_segment(0);
        stop(controller);
        assert_eq!(typed(controller), [0]);
        finish(controller, 0, "비밀");
        assert!(typed(controller).is_empty() && controller.owner(0).is_none());

        // 말하는 동안 전사까지 끝나면 마이크가 꺼지는 때에 지운다. 녹음이 끝났다고 알리기 전에도 키보드의 것으로 남아 있어야 한다.
        start(controller, false, Source::Keyboard, false, 1);
        controller.start_segment(1);
        finish(controller, 1, "비밀");
        assert_eq!(typed(controller), [1]);
        controller.end();
        assert!(typed(controller).is_empty());
        assert!(controller.view.read(|s| s.recording && s.typing()) && controller.view.work().idle());
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn the_models_can_rest_when_only_the_keyboard_was_used() {
        let (controller, _dir) = controller();
        assert!(!controller.view.visible());
        controller.set_keyboard(Some(Box::new(|_| {})));
        assert!(controller.view.visible());
        controller.set_keyboard(None);
        assert!(!controller.view.visible());
    }

    fn learned(dir: &TempDir) -> String {
        fs::read_to_string(dir.path().join("files/learned.json")).unwrap_or_default()
    }

    /// 배운 글에서 이 낱말을 센 횟수.
    fn count(dir: &TempDir, word: &str) -> u64 {
        let saved: serde_json::Value = serde_json::from_str(&learned(dir)).unwrap();
        let words = saved["words"]["list"].as_array().unwrap();
        words.iter().find(|known| known["word"] == word).map_or(0, |known| known["count"].as_u64().unwrap())
    }

    #[test]
    fn each_segment_is_learned_once() {
        let (controller, dir) = controller();
        let record = dictate(controller, Source::App, 0, "첫번째 문장");
        assert!(controller.view.read(|s| s.learned));
        let once = count(&dir, "첫번째");
        assert!(once > 0);
        controller.act(Command::NameSpeaker { record, speaker: 1, name: "민지".to_owned() });
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1);
        stop(controller);
        finish(controller, 1, "두번째 문장");
        assert_eq!((count(&dir, "첫번째"), count(&dir, "두번째")), (once, once));
        assert_eq!(count(&dir, "문장"), once * 2);
    }

    #[test]
    fn words_that_are_not_kept_are_not_learned() {
        let (controller, dir) = controller();
        // 기록하지 않는 입력란.
        start(controller, false, Source::Keyboard, false, 0);
        controller.start_segment(0);
        stop(controller);
        finish(controller, 0, "비밀번호는 참새");
        // 버린 글.
        start(controller, false, Source::App, true, 1);
        controller.start_segment(1);
        finish(controller, 1, "버리는 문장");
        controller.discard(Source::App);
        stop(controller);
        // 기록을 두지 않는 설정으로 바꾸면 이미 배운 낱말도 지운다.
        dictate(controller, Source::App, 4, "지난 문장");
        assert!(learned(&dir).contains("지난"));
        controller.change([Change::Keep(Keep::Never)]);
        dictate(controller, Source::App, 5, "남기지 않는 문장");
        assert!(!controller.learned.memory.has_words() && !controller.view.read(|s| s.learned));
        for word in ["비밀번호는", "참새", "버리는", "지난", "남기지"] {
            assert!(!learned(&dir).contains(word), "{word}");
        }
        controller.change([Change::Keep(Keep::Forever)]);
        dictate(controller, Source::App, 6, "남기는 문장");
        assert!(learned(&dir).contains("남기는") && !learned(&dir).contains("않는"));
    }

    #[test]
    fn clearing_records_forgets_their_words() {
        for command in [Command::ClearRecords, Command::ForgetWords] {
            let (controller, dir) = controller();
            dictate(controller, Source::App, 0, "지우는 문장");
            assert!(learned(&dir).contains("지우는"));
            let kept = if command == Command::ForgetWords { 1 } else { 0 };
            controller.act(command);
            assert_eq!(saved(controller).len(), kept);
            assert!(!learned(&dir).contains("지우는") && !controller.view.read(|s| s.learned));
        }
    }

    #[test]
    fn learning_stays_off_after_a_restart() {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let open = || {
            let (external, models, native_libs) = (folder("ext"), folder("models"), folder("lib"));
            Controller::start(Dirs { files: folder("files"), external, models, native_libs }, "1.0.0")
        };
        open().change([Change::Keep(Keep::Never)]);
        let controller = open();
        controller.learned.memory.learn("배우지 않는 문장");
        assert!(!controller.learned.memory.has_words());
    }
}
