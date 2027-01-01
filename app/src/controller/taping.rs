//! 앱에서 말하는 소리를 기록의 녹음 파일에 적는다.
//!
//! 마이크에서 온 조각은 모두 [`Ear::next`](super::recording)를 지나므로 거기에서만 적는다. 모델이 열리기 전에 한 말과 말끝도 들어간다. 음성
//! 키보드로 말한 소리는 적지 않는다. 비밀번호를 적는 칸으로 옮긴 것을 앱이 알기까지 시간이 걸려, 그사이에 한 말이 파일에 들어갈 수 있다.
//!
//! 소리를 받을 기록과 열린 파일은 [`Taping`] 하나에 있다. 기록을 바꾸거나 지우는 쪽은 `sessions`를 잡은 채로 받을 기록부터 바꾸고, 적는
//! 스레드는 [`Taping`]만 잡은 채로 번호를 보고 적기까지 마친다. 그래야 지운 기록의 번호로 파일을 다시 만들지 않는다.

use std::{fs, io};

use verbatim_core::{
    audio::samples_to_ms,
    record::{Keep, Record},
    say,
};
use verbatim_engine::{error, info};

use super::{Controller, spawn};
use crate::{
    platform,
    tape::{Halt, Tape},
};

/// 소리를 적는 일의 상태.
#[derive(Default)]
pub(super) struct Taping {
    /// 소리를 받을 기록. 적지 않는 받아쓰기이면 `None`.
    record: Option<u64>,
    tape: Option<Tape>,
    /// 마이크를 켠 뒤 들은 샘플의 수.
    heard: u64,
    /// 마이크를 켠 뒤 `record`의 파일에 적은 부분. 차례대로 있다.
    spans: Vec<Span>,
    /// 공간이 모자라거나 적지 못해, 마이크를 끌 때까지 더 적지 않는지 여부.
    halted: bool,
}

/// 이어서 적은 부분.
struct Span {
    /// 마이크를 켠 뒤 들은 소리에서 시작한 자리.
    heard: u64,
    /// 파일에서 시작한 자리.
    at: u64,
    len: u64,
}

impl Taping {
    /// 마이크를 켰다.
    pub fn start(&mut self) {
        self.close();
        *self = Self::default();
    }

    /// 이 뒤로 들은 소리를 기록 `record`에 적는다. 앞의 기록의 파일은 닫는다.
    pub fn aim(&mut self, record: Option<u64>) {
        self.close();
        (self.record, self.spans) = (record, Vec::new());
    }

    /// 파일을 닫는다. 돌려준 파일은 다른 스레드에서 `sync_all`한다.
    fn close(&mut self) -> Option<fs::File> {
        let tape = self.tape.take()?;
        let (seconds, slowest) = (samples_to_ms(tape.samples() as usize) / 1000, tape.slowest.as_millis());
        info!("Verbatim", "recording closed at {seconds}s, slowest write {slowest}ms");
        tape.finish().inspect_err(|e| error!("Verbatim", "could not finish the recording: {e}")).ok()
    }

    /// 마이크를 켠 뒤 들은 소리의 `heard`번째 샘플이 기록 `record`의 소리에서 있는 자리(ms). 적지 않은 소리이면 `None`.
    pub fn place(&self, record: u64, heard: u64) -> Option<u64> {
        let spans = self.spans.iter().filter(|_| self.record == Some(record));
        let span = spans.into_iter().find(|span| (span.heard..span.heard + span.len).contains(&heard))?;
        Some(samples_to_ms((span.at + heard - span.heard) as usize))
    }

    /// 마이크를 켠 뒤 기록 `record`의 파일에 처음 적은 자리(샘플). 하나도 적지 않았으면 `None`.
    pub fn since(&self, record: u64) -> Option<u64> {
        self.spans.first().filter(|_| self.record == Some(record)).map(|span| span.at)
    }
}

impl Controller {
    /// 마이크에서 온 조각을 적는다. 적지 않는 받아쓰기이거나 설정에서 껐으면 자리만 센다.
    pub(super) fn tape(&self, chunk: &[f32]) {
        let wanted = self.view.read(|s| s.settings.tape && s.settings.keep != Keep::Never);
        let mut taping = self.taping.lock().unwrap();
        let heard = taping.heard;
        taping.heard += chunk.len() as u64;
        let halt = match taping.record.filter(|_| wanted && !taping.halted) {
            Some(record) => self.write(&mut taping, record, heard, chunk).err(),
            None => {
                taping.close();
                None
            }
        };
        if let Some(halt) = halt {
            error!("Verbatim", "the recording stopped: {halt}");
            taping.close();
            taping.halted = true;
            self.view.notice(match halt {
                Halt::Full => say::app::tape_full(),
                Halt::Failed(_) => say::app::tape_failed(),
            });
        }
        let on = taping.tape.is_some();
        if self.view.read(|s| s.taping) != on {
            self.view.update(|s| s.taping = on);
        }
    }

    fn write(&self, taping: &mut Taping, record: u64, heard: u64, chunk: &[f32]) -> Result<(), Halt> {
        let tape = match &mut taping.tape {
            Some(tape) => tape,
            None => {
                let path = self.records.lock().unwrap().make_tape(record)?;
                let files = self.dirs.files.clone();
                let opened = Tape::open(&path, move || platform::free_bytes(&files)).inspect_err(|_| {
                    // 방금 만든 폴더이면 비어 있다. 소리가 있는 폴더는 지워지지 않는다.
                    let _ = path.parent().map(fs::remove_dir);
                })?;
                // 글이 나오기 전에 앱이 끝나도 이 소리를 목록에 넣을 수 있게 한다. 적지 못해도 소리는 계속 적는다.
                let _ = self.records.lock().unwrap().begin(&Record { id: record, ..Record::default() });
                taping.spans.push(Span { heard, at: opened.samples(), len: 0 });
                taping.tape.insert(opened)
            }
        };
        tape.append(chunk)?;
        taping.spans.last_mut().expect("it was added when the file was opened").len += chunk.len() as u64;
        Ok(())
    }

    /// 버리는 기록 `record`에 마이크를 켠 뒤로 적은 소리를 바로 없앤다. `taped`는 그 전에 있던 샘플의 수이고, `whole`이면 기록까지 없앤다.
    ///
    /// 듣는 스레드가 끝난 뒤에 지우면, 그 사이에 앱이 끝났을 때 버린 말이 다시 나온다. 지우지 못하면 그 뒤에 다시 지운다.
    pub(super) fn drop_take(&self, record: u64, taped: u64, whole: bool) {
        let mut taping = self.taping.lock().unwrap();
        if taping.record != Some(record) || taping.since(record).is_none() {
            return;
        }
        taping.aim(None);
        let mut records = self.records.lock().unwrap();
        let _ = match whole {
            true => records.save(&Record { id: record, ..Record::default() }),
            false => records.cut_tape(record, taped),
        };
    }

    /// 기록과 소리의 파일을 모두 지운다. 듣는 중이면 다음 조각부터 새 파일에 적는다.
    pub(super) fn clear_files(&self) -> io::Result<()> {
        // 새 기록의 소리를 이미 적기 시작했을 수 있다. 연 채로 폴더를 지우면 없어진 파일에 계속 적는다.
        let mut taping = self.taping.lock().unwrap();
        let record = taping.record;
        taping.aim(record);
        self.records.lock().unwrap().clear()
    }

    /// 마이크가 꺼졌다. 파일을 닫고, 소리를 적은 기록이 있으면 돌려준다. 화면에는 부른 쪽이 소리의 길이와 함께 알린다.
    pub(super) fn stop_taping(&self) -> Option<u64> {
        let mut taping = self.taping.lock().unwrap();
        let file = taping.close();
        if let Some(file) = file {
            // 이어서 바로 말하면 마이크의 버퍼가 찰 수 있어, 오래 걸릴 수 있는 일은 듣는 스레드에서 하지 않는다.
            spawn("verbatim-sync", move || {
                if let Err(e) = file.sync_all() {
                    error!("Verbatim", "could not sync the recording: {e}");
                }
            });
        }
        taping.record.filter(|&record| taping.since(record).is_some())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    use tempfile::{TempDir, tempdir};
    use verbatim_core::{
        audio::{decode_wav, wav_header},
        catalog,
        ipc::{Command, Event},
        record::Source,
        settings::Change,
        state::{self, Segment, SegmentState},
    };

    use super::*;
    use crate::{
        platform::{Dirs, Picked},
        records::Records,
    };

    const CHUNK: usize = 1600;

    fn controller() -> (&'static Controller, TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external) = (folder("files"), folder("external"));
        let dirs = Dirs { files, external, models: folder("models"), native_libs: folder("libs") };
        let controller = Controller::start(dirs, "1.0.0");
        controller.settle();
        (controller, dir)
    }

    fn listen(controller: &'static Controller, source: Source, resume: bool, first: i32) -> u64 {
        controller.begin(resume, source, true, first);
        controller.view.update(|s| s.recording = true);
        controller.sessions.lock().unwrap().record_of(source).unwrap()
    }

    /// 0.1초 동안 크기가 `loud`인 소리를 낸다.
    fn hear(controller: &Controller, loud: f32) {
        controller.tape(&[loud; CHUNK]);
    }

    /// 마이크를 켠 뒤 `at`번째 0.1초에 시작한 구간을 받아썼다.
    fn say(controller: &Controller, id: i32, at: usize) {
        controller.start_segment(id, (at * CHUNK) as u64);
        controller.edit(id, |s| (s.state, s.text, s.audio_ms) = (SegmentState::Done, format!("{id}번"), 100));
    }

    fn stop(controller: &Controller) {
        controller.view.update(|s| s.recording = false);
        controller.end();
    }

    fn sound(controller: &Controller, record: u64) -> Option<PathBuf> {
        controller.records.lock().unwrap().tape(record)
    }

    /// 녹음 파일을 0.1초마다의 크기로 읽는다.
    fn louds(controller: &Controller, record: u64) -> Vec<f32> {
        let Some(path) = sound(controller, record) else { return Vec::new() };
        let samples = decode_wav(&fs::read(path).unwrap()).unwrap();
        assert_eq!(samples.len() % CHUNK, 0);
        samples.chunks(CHUNK).map(|chunk| chunk[0]).collect()
    }

    /// 저장한 구간마다, 그 자리에서 들리는 소리의 크기. 자리가 없으면 `None`.
    fn heard_at(controller: &Controller, record: u64) -> Vec<Option<f32>> {
        let louds = louds(controller, record);
        let segments = controller.records.lock().unwrap().load(record).unwrap().segments;
        segments.iter().map(|s| s.at_ms.map(|at| louds[at as usize / 100])).collect()
    }

    /// 소리의 폴더는 모두 같은 이름의 글과 짝이 맞는다.
    fn assert_paired(dir: &Path) {
        let stems = |folder: &str| {
            let files = fs::read_dir(dir.join("files").join(folder)).into_iter().flatten();
            let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
            names.map(|name| name.trim_end_matches(".jsonl").to_owned()).collect::<Vec<_>>()
        };
        let texts = stems("records");
        assert!(stems("audio").iter().all(|name| texts.contains(name)), "{texts:?} {:?}", stems("audio"));
    }

    #[test]
    fn every_segment_points_at_its_own_sound() {
        let (controller, dir) = controller();
        let record = listen(controller, Source::App, false, 0);
        [0.0, 0.125, 0.0, 0.25].into_iter().for_each(|loud| hear(controller, loud));
        assert!(controller.view.read(|s| s.taping));
        say(controller, 0, 1);
        say(controller, 1, 3);
        stop(controller);
        assert!(!controller.view.read(|s| s.taping));
        assert_eq!(louds(controller, record), [0.0, 0.125, 0.0, 0.25]);
        assert_eq!(heard_at(controller, record), [Some(0.125), Some(0.25)]);
        assert_eq!(controller.view.read(|s| s.session.clone()).unwrap().tape_ms, 400);

        // 이어서 말하면 같은 파일의 뒤에 적는다. 듣는 동안의 길이는 이번에 적기 전의 것이다.
        assert_eq!(listen(controller, Source::App, true, 2), record);
        hear(controller, 0.0);
        hear(controller, 0.5);
        assert_eq!(controller.view.read(|s| s.session.clone()).unwrap().tape_ms, 400);
        say(controller, 2, 1);
        stop(controller);
        assert_eq!(heard_at(controller, record), [Some(0.125), Some(0.25), Some(0.5)]);
        assert_eq!(controller.view.read(|s| s.session.clone()).unwrap().tape_ms, 600);
        assert_paired(dir.path());
    }

    #[test]
    fn the_end_and_the_length_are_told_together() {
        let (controller, _dir) = controller();
        let states = Arc::new(Mutex::new(Vec::new()));
        let sink = states.clone();
        controller.view.attach(Box::new(move |event| {
            if let Event::State(state) = event {
                sink.lock().unwrap().push((state.taping, state.session.map_or(0, |session| session.tape_ms)));
            }
        }));
        controller.set_visible(true);
        listen(controller, Source::App, false, 0);
        hear(controller, 0.5);
        say(controller, 0, 0);
        states.lock().unwrap().clear();
        stop(controller);
        let told = states.lock().unwrap().clone();
        assert!(!told.contains(&(false, 0)) && told.last() == Some(&(false, 100)), "{told:?}");
        // 말이 없어 곧 지울 소리의 길이는 알리지 않는다.
        listen(controller, Source::App, false, 1);
        hear(controller, 0.0);
        states.lock().unwrap().clear();
        stop(controller);
        let told = states.lock().unwrap().clone();
        assert!(told.iter().all(|(_, tape_ms)| *tape_ms == 0) && told.last() == Some(&(false, 0)), "{told:?}");
    }

    #[test]
    fn a_record_remembers_that_recording_was_off() {
        let (controller, dir) = controller();
        let say_once = |source, on, id| {
            controller.change([Change::Tape(on)]);
            let record = listen(controller, source, false, id);
            hear(controller, 0.125);
            say(controller, id, 0);
            stop(controller);
            record
        };
        let on = say_once(Source::App, true, 0);
        let off = say_once(Source::App, false, 1);
        let keyboard = say_once(Source::Keyboard, false, 2);
        let read = crate::records::Records::open(&dir.path().join("files"));
        let untaped = [on, off, keyboard].map(|id| read.load(id).unwrap().untaped);
        // 음성 키보드로 말한 소리는 설정과 상관없이 저장하지 않는다.
        assert_eq!(untaped, [false, true, false]);
        assert_eq!(read.summaries().iter().map(|s| s.taped).collect::<Vec<_>>(), [false, false, true]);
    }

    #[test]
    fn what_was_not_written_has_no_place() {
        let (controller, _dir) = controller();
        let record = listen(controller, Source::App, false, 0);
        controller.change([Change::Tape(false)]);
        hear(controller, 0.125);
        controller.change([Change::Tape(true)]);
        hear(controller, 0.25);
        controller.change([Change::Tape(false)]);
        hear(controller, 0.375);
        controller.change([Change::Tape(true)]);
        hear(controller, 0.5);
        (0..4).for_each(|id| say(controller, id, id as usize));
        stop(controller);
        assert_eq!(louds(controller, record), [0.25, 0.5]);
        assert_eq!(heard_at(controller, record), [None, Some(0.25), None, Some(0.5)]);

        // 끄고 이어서 말한 뒤 버려도 앞의 녹음은 그대로다.
        controller.change([Change::Tape(false)]);
        listen(controller, Source::App, true, 4);
        hear(controller, 0.625);
        say(controller, 4, 0);
        controller.discard(Source::App);
        stop(controller);
        assert_eq!(louds(controller, record), [0.25, 0.5]);
        assert_eq!(heard_at(controller, record).len(), 4);
    }

    #[test]
    fn a_recording_that_stopped_does_not_mislead_what_is_said_later() {
        let (controller, dir) = controller();
        let record = listen(controller, Source::App, false, 0);
        hear(controller, 0.125);
        say(controller, 0, 0);
        // 더 적지 못하게 되었다. 이 뒤에 한 말은 파일의 끝보다 뒤에 있다.
        {
            let mut taping = controller.taping.lock().unwrap();
            taping.close();
            taping.halted = true;
        }
        hear(controller, 0.25);
        say(controller, 1, 1);
        stop(controller);
        listen(controller, Source::App, true, 2);
        hear(controller, 0.375);
        say(controller, 2, 0);
        stop(controller);
        assert_eq!(louds(controller, record), [0.125, 0.375]);
        assert_eq!(heard_at(controller, record), [Some(0.125), None, Some(0.375)]);

        // 기록을 남기지 않게 했다가 되돌리고 이어서 말한다. 앞의 소리는 지워졌고 새 파일은 처음부터 시작한다.
        controller.change([Change::Keep(Keep::Never)]);
        assert_eq!(sound(controller, record), None);
        controller.change([Change::Keep(Keep::Forever)]);
        assert_eq!(listen(controller, Source::App, true, 3), record);
        hear(controller, 0.5);
        say(controller, 3, 0);
        stop(controller);
        assert_eq!(heard_at(controller, record), [None, None, None, Some(0.5)]);
        assert_paired(dir.path());
    }

    #[test]
    fn a_file_that_cannot_be_written_does_not_stop_the_words() {
        let (controller, dir) = controller();
        let folder = dir.path().join("files/audio");
        fs::write(&folder, "").unwrap();
        let record = listen(controller, Source::App, false, 0);
        hear(controller, 0.125);
        assert!(controller.taping.lock().unwrap().halted && !controller.view.read(|s| s.taping));
        // 다시 적을 수 있게 되어도 이번에는 적지 않는다. 조각마다 다시 해 보고 알리지 않게 한다.
        fs::remove_file(&folder).unwrap();
        hear(controller, 0.25);
        say(controller, 0, 1);
        stop(controller);
        assert_eq!((sound(controller, record), heard_at(controller, record)), (None, vec![None]));
    }

    #[test]
    fn only_words_said_in_the_app_are_recorded() {
        let (controller, dir) = controller();
        let recorded = || fs::read_dir(dir.path().join("files/audio")).is_ok_and(|mut files| files.next().is_some());
        listen(controller, Source::Keyboard, false, 0);
        hear(controller, 0.125);
        say(controller, 0, 0);
        stop(controller);
        assert!(!recorded());
        // 자동 시험이 넣는 소리.
        controller.view.update(|s| s.replaying = true);
        listen(controller, Source::App, false, 1);
        hear(controller, 0.125);
        say(controller, 1, 0);
        stop(controller);
        controller.view.update(|s| s.replaying = false);
        assert!(!recorded());
        // 두는 기간이 "남기지 않음"이다.
        controller.change([Change::Keep(Keep::Never)]);
        listen(controller, Source::App, false, 2);
        hear(controller, 0.125);
        say(controller, 2, 0);
        stop(controller);
        assert!(!recorded());
    }

    #[test]
    fn a_sound_is_kept_when_the_app_ends_before_the_first_words() {
        let (controller, dir) = controller();
        let record = listen(controller, Source::App, false, 0);
        hear(controller, 0.5);
        controller.start_segment(0, 0);
        assert_paired(dir.path());
        // 앱이 여기에서 끝났다.
        let mut again = Records::open(&dir.path().join("files"));
        let kept: Vec<_> = again.summaries().iter().map(|summary| (summary.id, summary.audio_ms)).collect();
        assert_eq!(kept, [(record, 100)]);
        // 앞의 `controller`가 아직 파일을 열어 두고 있다.
        assert!(again.tape(record).is_some() && again.delete(record).unwrap());
    }

    #[test]
    fn nothing_is_written_for_the_keyboard_or_when_the_setting_is_off() {
        let (controller, dir) = controller();
        let left = || {
            let count = |name: &str| fs::read_dir(dir.path().join("files").join(name)).map_or(0, Iterator::count);
            (count("audio"), count("records"))
        };
        for (source, tape) in [(Source::Keyboard, true), (Source::App, false)] {
            controller.change([Change::Tape(tape)]);
            listen(controller, source, false, 0);
            hear(controller, 0.5);
            controller.leave_unread("까닭".to_owned());
            assert_eq!(left(), (0, 0));
            stop(controller);
            assert_eq!(left(), (0, 0));
        }
    }

    #[test]
    fn a_discarded_take_is_gone_before_the_microphone_is_released() {
        let (controller, dir) = controller();
        let after_crash = || {
            let records = Records::open(&dir.path().join("files"));
            records.summaries().iter().map(|summary| (summary.id, records.tape_ms(summary.id))).collect::<Vec<_>>()
        };
        let drop_take = |record: u64, whole: bool| {
            let mut sessions = controller.sessions.lock().unwrap();
            sessions.start_discarding(Source::App);
            drop(sessions);
            controller.drop_take(record, if whole { 0 } else { CHUNK as u64 }, whole);
        };
        // 처음 말한 것을 버린다. 듣는 스레드는 아직 끝나지 않았고 전사하던 글도 온다.
        let first = listen(controller, Source::App, false, 0);
        hear(controller, 0.5);
        controller.start_segment(0, 0);
        drop_take(first, true);
        hear(controller, 0.5);
        controller.edit(0, |s| (s.state, s.text) = (SegmentState::Done, "버린 말".to_owned()));
        assert_eq!(after_crash(), []);
        controller.discard(Source::App);
        stop(controller);
        assert_eq!(after_crash(), []);
        // 이어서 말한 것만 버린다.
        let record = listen(controller, Source::App, false, 1);
        hear(controller, 0.125);
        say(controller, 1, 0);
        stop(controller);
        assert_eq!(listen(controller, Source::App, true, 2), record);
        hear(controller, 0.5);
        drop_take(record, false);
        assert_eq!(after_crash(), [(record, 100)]);
        controller.discard(Source::App);
        stop(controller);
        assert_eq!(louds(controller, record), [0.125]);
        assert_paired(dir.path());
    }

    #[test]
    fn a_sound_is_kept_when_the_model_cannot_be_opened() {
        let (controller, dir) = controller();
        let record = listen(controller, Source::App, false, 0);
        assert_eq!(controller.leave_unread("까닭".to_owned()), "까닭", "nothing was recorded");
        hear(controller, 0.5);
        assert_eq!(controller.leave_unread("까닭".to_owned()), "까닭. 녹음은 기록에 남겼습니다");
        assert_eq!(controller.with_lost_tape("까닭".to_owned()), "까닭");
        stop(controller);
        assert_eq!(controller.view.read(|s| s.session.clone()).unwrap().tape_ms, 100);
        // 이어서 말한 것만 버린다.
        assert_eq!(listen(controller, Source::App, true, 0), record);
        hear(controller, 0.25);
        controller.discard(Source::App);
        stop(controller);
        assert_eq!(louds(controller, record), [0.5]);
        assert_eq!(controller.saved_records().len(), 1);
        assert_paired(dir.path());
        // 처음부터 버리면 남지 않는다.
        let record = listen(controller, Source::App, false, 0);
        hear(controller, 0.5);
        controller.leave_unread("까닭".to_owned());
        controller.discard(Source::App);
        stop(controller);
        assert_eq!(sound(controller, record), None);
        assert_paired(dir.path());
    }

    /// 글이 없는 녹음 하나를 남긴다.
    fn leave(controller: &'static Controller, id: i32) -> u64 {
        let record = listen(controller, Source::App, false, id);
        hear(controller, 0.5);
        controller.leave_unread("까닭".to_owned());
        stop(controller);
        record
    }

    /// 사용자가 고른 파일이 열리는 동안에는 글이 없는 녹음을 저절로 채우지 않는다. 먼저 시작하면 고른 파일이 거절된다.
    #[test]
    fn a_picked_file_comes_before_a_sound_without_words() {
        for opens in [true, false] {
            let (controller, dir) = controller();
            // 글이 없는 녹음 둘. 나중 것은 화면에 열려 있어 저절로 채우지 않는다.
            let waiting = leave(controller, 0);
            leave(controller, 1);
            let model = controller.view.settings().model;
            let path = controller.files.path(model);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::File::create(path).unwrap().set_len(model.size_bytes).unwrap();
            let ready = state::Ready {
                model,
                description: String::new(),
                device: verbatim_core::device::Device::Cpu,
                load_ms: 0,
                threads: 1,
                supports_style: false,
                words: state::WordSource::Off,
            };
            controller.view.update(|s| s.engine = state::Engine::Ready(ready));
            // 가져오던 파일을 멈추고 바로 다른 파일을 골랐다.
            let turn = controller.take_turn().unwrap();
            let ticket = controller.expect_import();
            drop(turn);
            assert!(!controller.is_taken(), "the picked file is still being opened");
            let sound = dir.path().join("picked.wav");
            fs::write(&sound, wav_header(0)).unwrap();
            let picked = opens.then(|| Picked { file: fs::File::open(sound).unwrap(), name: None, bytes: None });
            controller.import(ticket, picked);
            let working = controller.view.read(|s| s.importing.as_ref().map(|file| file.record));
            // 열지 못했으면 미룬 것을 한다.
            assert_eq!((controller.is_taken() || opens, working == Some(waiting)), (true, !opens));
            controller.stop_import();
        }
    }

    #[test]
    fn a_record_without_words_is_filled_from_its_own_sound() {
        let (controller, dir) = controller();
        let record = leave(controller, 0);
        let waiting = |controller: &Controller| controller.records.lock().unwrap().waiting_sound(|_| false);
        assert_eq!((waiting(controller), controller.open_records()), (Some(record), vec![record]));
        let filled = || controller.share_again(record).unwrap();
        // 들린 말이 없어도 녹음은 남고, 저절로는 다시 하지 않는다. 사용자는 다시 할 수 있다.
        for _ in 0..2 {
            assert_eq!(filled(), record);
            assert!(controller.open_records() == [record], "going on would write over the words");
            assert_eq!(waiting(controller), None);
            assert!(!controller.end_import(record, |file| file.done = true, None));
            assert_eq!(louds(controller, record), [0.5]);
        }
        assert_eq!(waiting_again(&dir), None);
        // 받아쓰는 도중에 앱이 끝나면 그때까지의 글이 남는다.
        filled();
        let segment = |text: &str| Segment {
            state: SegmentState::Done,
            text: text.to_owned(),
            audio_ms: 100,
            at_ms: Some(0),
            ..Segment::default()
        };
        assert!(controller.write_import(record, vec![segment("채운 글")], 100, Some(catalog::DEFAULT)));
        let shown = |records: &Records| -> Vec<_> {
            records.summaries().into_iter().map(|s| (s.id, s.preview, s.file, s.again)).collect()
        };
        let whole = [(record, "채운 글".to_owned(), false, false)];
        assert_eq!(shown(&Records::open(&dir.path().join("files"))), whole);
        // 다 채우면 처음부터 받아쓴 기록과 같다.
        assert!(controller.end_import(record, |file| file.done = true, None));
        assert_eq!(shown(&controller.records.lock().unwrap()), whole);
        let saved = controller.records.lock().unwrap().load(record).unwrap();
        assert_eq!((saved.file, saved.source, saved.tape_ms), (None, Source::App, 100));
        assert_eq!(controller.records.lock().unwrap().usage.len(), 1);
        // 그 뒤에는 다시 받아쓰면 새 기록이 된다.
        let again = controller.share_again(record).unwrap();
        assert_ne!(again, record);
        assert!(!controller.end_import(again, |file| file.done = true, None));
        assert_eq!((louds(controller, record), sound(controller, again)), (vec![0.5], None));
        assert_paired(dir.path());
    }

    fn waiting_again(dir: &TempDir) -> Option<u64> {
        Records::open(&dir.path().join("files")).waiting_sound(|_| false)
    }

    #[test]
    fn a_record_deleted_while_it_is_filled_does_not_come_back() {
        let (controller, dir) = controller();
        let record = leave(controller, 0);
        controller.share_again(record).unwrap();
        controller.act(Command::DeleteRecord(record));
        assert!(!controller.end_import(record, |file| file.done = true, None));
        assert!(controller.saved_records().is_empty());
        controller.act(Command::RestoreRecord);
        assert_eq!(controller.saved_records().len(), 1);
        assert_eq!(louds(controller, record), [0.5]);
        assert_paired(dir.path());
    }

    #[test]
    fn a_sound_without_words_is_not_kept() {
        let (controller, dir) = controller();
        let record = listen(controller, Source::App, false, 0);
        hear(controller, 0.0);
        assert!(sound(controller, record).is_some());
        stop(controller);
        assert_eq!(sound(controller, record), None);
        assert_paired(dir.path());
        assert!(controller.saved_records().is_empty());
        // 모든 구간을 받아쓰지 못했다. 말한 것은 녹음으로 남는다.
        let record = listen(controller, Source::App, false, 0);
        hear(controller, 0.5);
        controller.start_segment(0, 0);
        stop(controller);
        assert!(sound(controller, record).is_some(), "it is still being transcribed");
        controller.edit(0, |s| s.state = SegmentState::Failed);
        assert_eq!(louds(controller, record), [0.5]);
        assert_eq!(
            controller.saved_records().iter().map(|r| (r.id, r.segments.len())).collect::<Vec<_>>(),
            [(record, 0)]
        );
        assert_paired(dir.path());
        // 까닭을 알릴 때 녹음도 없다고 적는다. 앞에 한 말이 있으면 녹음이 남는다.
        listen(controller, Source::App, false, 1);
        assert_eq!(controller.with_lost_tape("까닭".to_owned()), "까닭");
        hear(controller, 0.5);
        assert_eq!(controller.with_lost_tape("까닭".to_owned()), "까닭. 녹음도 남지 않았습니다");
        say(controller, 1, 0);
        assert_eq!(controller.with_lost_tape("까닭".to_owned()), "까닭");
        stop(controller);
    }

    #[test]
    fn discarding_cuts_only_what_was_said_last() {
        let (controller, dir) = controller();
        let record = listen(controller, Source::App, false, 0);
        hear(controller, 0.125);
        say(controller, 0, 0);
        stop(controller);
        listen(controller, Source::App, true, 1);
        hear(controller, 0.25);
        say(controller, 1, 0);
        stop(controller);
        controller.discard(Source::App);
        assert_eq!((louds(controller, record), heard_at(controller, record)), (vec![0.125], vec![Some(0.125)]));
        // 멈춘 뒤 음성 키보드로 말하고 나서 버려도 같다.
        listen(controller, Source::App, true, 1);
        hear(controller, 0.25);
        say(controller, 1, 0);
        stop(controller);
        listen(controller, Source::Keyboard, false, 2);
        stop(controller);
        controller.discard(Source::App);
        assert_eq!((louds(controller, record), heard_at(controller, record)), (vec![0.125], vec![Some(0.125)]));
        let record = listen(controller, Source::App, false, 3);
        hear(controller, 0.5);
        say(controller, 3, 0);
        stop(controller);
        controller.discard(Source::App);
        assert_eq!(sound(controller, record), None);
        assert_paired(dir.path());
    }

    /// 화면을 열고, 화면이 받는 알림을 모은다.
    fn notices(controller: &'static Controller) -> Arc<Mutex<Vec<String>>> {
        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink = notices.clone();
        controller.view.attach(Box::new(move |event| {
            if let Event::Notice(text) = event {
                sink.lock().unwrap().push(text);
            }
        }));
        controller.set_visible(true);
        notices
    }

    #[test]
    fn a_discarded_take_that_was_transcribed_again_stays_there() {
        let (controller, _dir) = controller();
        // 처음 저장할 때 한 번 나오는 알림은 보지 않는다.
        let _ = controller.prefs.is_first(crate::prefs::TOLD_TAPE);
        let first = listen(controller, Source::App, false, 0);
        hear(controller, 0.125);
        say(controller, 0, 0);
        stop(controller);
        assert_eq!(listen(controller, Source::App, true, 1), first);
        hear(controller, 0.25);
        say(controller, 1, 0);
        stop(controller);
        let again = controller.share_again(first).unwrap();
        let segment = Segment { state: SegmentState::Done, text: "다시".to_owned(), ..Segment::default() };
        assert!(controller.write_import(again, vec![segment], 200, None));
        controller.end_import(again, |file| file.done = true, None);
        let notices = notices(controller);
        controller.discard(Source::App);
        assert_eq!(controller.records.lock().unwrap().load(first).unwrap().segments.len(), 1);
        assert_eq!(louds(controller, again), [0.125, 0.25]);
        assert_eq!(*notices.lock().unwrap(), ["이 말의 소리는 다시 받아쓴 기록과 함께 쓰는 녹음에 남아 있습니다"]);
        // 그 뒤에 새로 말한 것을 버리면 그 소리까지 없어진다.
        let next = listen(controller, Source::App, true, 2);
        hear(controller, 0.5);
        say(controller, 2, 0);
        stop(controller);
        controller.discard(Source::App);
        assert_eq!((sound(controller, next), notices.lock().unwrap().len()), (None, 2));
    }

    #[test]
    fn a_discarded_take_leaves_with_a_deleted_record_that_shared_it() {
        // 녹음 파일이 어느 쪽 폴더에 있어도 같다.
        for moved in [false, true] {
            let (controller, dir) = controller();
            let first = listen(controller, Source::App, false, 0);
            hear(controller, 0.125);
            say(controller, 0, 0);
            stop(controller);
            assert_eq!(listen(controller, Source::App, true, 1), first);
            hear(controller, 0.25);
            say(controller, 1, 0);
            stop(controller);
            let again = controller.share_again(first).unwrap();
            let segment = Segment { state: SegmentState::Done, text: "다시".to_owned(), ..Segment::default() };
            assert!(controller.write_import(again, vec![segment], 200, None));
            controller.end_import(again, |file| file.done = true, None);
            if moved {
                let file = |id: u64| dir.path().join(format!("files/audio/{id}/1.wav"));
                fs::rename(file(first), file(again)).unwrap();
            }
            controller.act(Command::DeleteRecord(again));
            controller.discard(Source::App);
            assert_eq!(louds(controller, first), [0.125], "{moved}");
            assert_paired(dir.path());
        }
    }

    #[test]
    fn a_sound_used_by_another_record_is_not_added_to() {
        let (controller, dir) = controller();
        // 처음 저장할 때 한 번 나오는 알림은 보지 않는다.
        let _ = controller.prefs.is_first(crate::prefs::TOLD_TAPE);
        let first = listen(controller, Source::App, false, 0);
        hear(controller, 0.125);
        say(controller, 0, 0);
        assert!(controller.share_again(first).is_err(), "it is still being recorded");
        stop(controller);
        let again = controller.share_again(first).unwrap();
        assert_eq!(again, first + 1);
        assert!(controller.share_again(first).is_err(), "one at a time");
        // 다시 받아쓰기를 누르자마자 이어서 말해도 새 기록에 적는다.
        let notices = notices(controller);
        let next = listen(controller, Source::App, true, 1);
        hear(controller, 0.25);
        say(controller, 1, 0);
        stop(controller);
        assert!(next > again);
        assert_eq!(*notices.lock().unwrap(), ["녹음을 함께 쓰는 기록이 있어 새 기록에 적습니다"]);
        let segment = Segment { state: SegmentState::Done, text: "다시".to_owned(), ..Segment::default() };
        assert!(controller.write_import(again, vec![segment], 100, Some(catalog::DEFAULT)));
        controller.end_import(again, |file| file.done = true, None);
        assert_eq!(controller.records.lock().unwrap().load(again).unwrap().model, Some(catalog::DEFAULT));
        assert_eq!((louds(controller, first), louds(controller, next)), (vec![0.125], vec![0.25]));
        // 다시 받아쓴 기록을 지우면 다시 이어 적는다.
        controller.records.lock().unwrap().delete(again).unwrap();
        controller.set_visible(false);
        assert_eq!(listen(controller, Source::App, true, 2), next);
        stop(controller);
        assert_eq!(louds(controller, first), [0.125]);
        assert_paired(dir.path());
    }

    #[test]
    fn deleting_while_speaking_starts_a_new_recording() {
        for clears in [false, true] {
            let (controller, dir) = controller();
            let first = listen(controller, Source::App, false, 0);
            hear(controller, 0.125);
            hear(controller, 0.25);
            say(controller, 0, 0);
            // 1번 구간은 지우는 동안에도 말하는 중이다.
            controller.start_segment(1, CHUNK as u64);
            if clears {
                controller.act(Command::ClearRecords)
            } else {
                controller.act(Command::DeleteRecord(first))
            }
            assert_eq!(sound(controller, first), None);
            hear(controller, 0.375);
            controller.edit(1, |s| (s.state, s.text) = (SegmentState::Done, "하나".to_owned()));
            say(controller, 2, 2);
            stop(controller);
            let second = controller.sessions.lock().unwrap().record_of(Source::App).unwrap();
            assert_ne!(first, second);
            assert_eq!(louds(controller, second), [0.375]);
            assert_eq!(heard_at(controller, second), [None, Some(0.375)]);
            assert_paired(dir.path());
            if !clears {
                controller.act(Command::RestoreRecord);
                assert_eq!(
                    (louds(controller, first), heard_at(controller, first)),
                    (vec![0.125, 0.25], vec![Some(0.125)])
                );
            }
            // 앱을 떠나면 되돌리려고 둔 소리도 남지 않는다.
            controller.act(Command::DeleteRecord(second));
            controller.set_visible(false);
            let left = fs::read_dir(dir.path().join("files/audio")).unwrap().count();
            assert_eq!(left, usize::from(!clears));
        }
    }

    /// 모두 지우는 사이에 새 기록의 소리를 이미 적기 시작했다.
    #[test]
    fn what_is_said_after_everything_is_deleted_is_kept() {
        let (controller, dir) = controller();
        let record = listen(controller, Source::App, false, 0);
        hear(controller, 0.125);
        controller.clear_files().unwrap();
        assert_eq!(sound(controller, record), None);
        hear(controller, 0.25);
        say(controller, 0, 0);
        say(controller, 1, 1);
        stop(controller);
        assert_eq!((louds(controller, record), heard_at(controller, record)), (vec![0.25], vec![None, Some(0.25)]));
        assert_paired(dir.path());
    }

    /// 적는 동안 다른 스레드가 지워도, 지운 기록의 번호로 소리가 다시 생기지 않고 새 기록의 소리는 남는다.
    #[test]
    fn a_deleted_recording_does_not_come_back() {
        let (controller, dir) = controller();
        for round in 0..100 {
            listen(controller, Source::App, false, round * 2);
            hear(controller, 0.5);
            say(controller, round * 2, 0);
            let done = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        hear(controller, 0.25);
                    }
                });
                scope.spawn(|| {
                    for _ in 0..4 {
                        let id = controller.sessions.lock().unwrap().record_of(Source::App).unwrap();
                        let clears = round % 2 == 0;
                        controller.act(if clears { Command::ClearRecords } else { Command::DeleteRecord(id) });
                    }
                    done.store(true, Ordering::Relaxed);
                });
            });
            // 적고 있다고 믿는 파일이 폴더에 그대로 있다.
            hear(controller, 0.5);
            let record = controller.sessions.lock().unwrap().record_of(Source::App).unwrap();
            let written = controller.taping.lock().unwrap().tape.as_ref().unwrap().samples();
            assert_eq!(controller.records.lock().unwrap().tape_ms(record), samples_to_ms(written as usize));
            stop(controller);
            assert_paired(dir.path());
        }
    }

    #[test]
    fn a_place_is_known_only_inside_what_was_written() {
        let span = |heard, at, len| Span { heard, at, len };
        let taping = Taping {
            record: Some(7),
            spans: vec![span(1600, 16_000, 1600), span(8000, 17_600, 800)],
            ..Taping::default()
        };
        let places = [0, 1599, 1600, 3199, 3200, 8000, 8799, 8800].map(|heard| taping.place(7, heard));
        assert_eq!(places, [None, None, Some(1000), Some(1099), None, Some(1100), Some(1149), None]);
        assert_eq!((taping.place(8, 1600), taping.since(7), taping.since(8)), (None, Some(16_000), None));
    }

    /// 저장, 버리기, 지우기, 되돌리기, 모두 지우기, 앱의 종료를 어느 순서로 해도, 목록에 없고 되돌릴 수도 없는 기록의 소리와 버린 말의 소리가
    /// 남지 않는다. 0.1초마다 크기를 다르게 해 어느 말의 소리인지 안다.
    #[test]
    fn no_sound_outlives_its_record_in_any_order() {
        for round in 0..40_u32 {
            let mut seed = round * 7919 + 618;
            let mut pick = |count: u32| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) % count
            };
            let (mut controller, dir) = controller();
            let (mut on, mut id, mut loud) = (false, 0, 0_u16);
            let (mut said, mut dropped, mut log) = (Vec::new(), Vec::new(), Vec::new());
            for _ in 0..60 {
                let live = || controller.sessions.lock().unwrap().record_of(Source::App);
                let step = pick(16);
                log.push(step);
                match step {
                    // 이어서 말한 뒤 버리면 녹음 파일의 뒤만 자르므로 더 자주 한다.
                    0 | 1 | 12 if !on => {
                        listen(controller, Source::App, step != 1, id);
                        (on, said) = (true, Vec::new());
                    }
                    0..=3 if on => {
                        loud += 1;
                        hear(controller, f32::from(loud) / 1024.0);
                        said.push(loud);
                    }
                    4 | 5 if on => {
                        say(controller, id, 0);
                        // 받아쓰지 못한 구간만 있는 기록은 남지 않는다.
                        if pick(3) == 0 {
                            controller.edit(id, |s| (s.state, s.text) = (SegmentState::Failed, String::new()));
                        }
                        id += 1;
                    }
                    // 녹음으로 다시 받아쓴다. 글이 없으면 새 기록은 남지 않는다.
                    14 | 15 => {
                        let listed = controller.records.lock().unwrap().summaries();
                        let from = listed.get(pick(8) as usize % listed.len().max(1)).map(|summary| summary.id);
                        let from = from.filter(|&id| controller.records.lock().unwrap().tape_ms(id) > 0);
                        if let Some((from, to)) = from.and_then(|id| Some((id, controller.share_again(id).ok()?))) {
                            if pick(3) > 0 {
                                let segment = Segment {
                                    id: 0,
                                    state: SegmentState::Done,
                                    text: "다시".to_owned(),
                                    ..Segment::default()
                                };
                                assert!(controller.write_import(to, vec![segment], 100, None));
                            }
                            controller.end_import(to, |file| file.done = true, None);
                            let shown = controller.records.lock().unwrap().tape_ms(from);
                            assert!(shown > 0, "round {round}, {log:?}: {from} lost its sound");
                        }
                    }
                    6 if on => {
                        stop(controller);
                        on = false;
                    }
                    // "버리기"는 듣는 동안에만 보인다. 듣기를 멈춘 바로 뒤에 버린다.
                    7 | 13 if on => {
                        stop(controller);
                        controller.discard(Source::App);
                        (on, dropped) = (false, [dropped, std::mem::take(&mut said)].concat());
                    }
                    8 => {
                        let listed = controller.records.lock().unwrap().summaries();
                        let all: Vec<u64> = listed.iter().map(|summary| summary.id).chain(live()).collect();
                        if let Some(&record) = all.get(pick(8) as usize % all.len().max(1)) {
                            if live() == Some(record) {
                                said.clear();
                            }
                            controller.act(Command::DeleteRecord(record));
                        }
                    }
                    9 => controller.act(Command::RestoreRecord),
                    10 if pick(3) == 0 => {
                        controller.act(Command::ClearRecords);
                        said.clear();
                    }
                    10 => controller.set_visible(false),
                    // 앱이 끝났다가 다시 열린다. 지우는 도중이라 소리만 옮겼을 수도 있다.
                    11 => {
                        let listed = controller.records.lock().unwrap().summaries();
                        let cut =
                            listed.first().map(|summary| summary.id).filter(|&id| pick(2) == 0 && live() != Some(id));
                        let audio = dir.path().join("files/audio");
                        if let Some(id) = cut.filter(|id| !audio.join(format!("{id}.trash")).exists()) {
                            let _ = fs::rename(audio.join(id.to_string()), audio.join(format!("{id}.trash")));
                        }
                        let folder = |name: &str| dir.path().join(name);
                        let (files, external) = (folder("files"), folder("external"));
                        let dirs = Dirs { files, external, models: folder("models"), native_libs: folder("libs") };
                        controller = Controller::start(dirs, "1.0.0");
                        controller.settle();
                        (on, id, said) = (false, 0, Vec::new());
                    }
                    _ => {}
                }
                let listed = controller.records.lock().unwrap().summaries();
                let live = controller.sessions.lock().unwrap().record_of(Source::App);
                for folder in fs::read_dir(dir.path().join("files/audio")).into_iter().flatten() {
                    let folder = folder.unwrap();
                    let name = folder.file_name().into_string().unwrap();
                    let kept = match name.strip_suffix(".trash") {
                        Some(id) => dir.path().join(format!("files/records/{id}.trash")).exists(),
                        None => live.iter().chain(listed.iter().map(|s| &s.id)).any(|id| id.to_string() == name),
                    };
                    assert!(kept, "round {round}, {log:?}: {name} has no record");
                    let Ok(bytes) = fs::read(folder.path().join("1.wav")) else { continue };
                    let louds = bytes[44..].chunks(CHUNK * 2).map(|c| i16::from_le_bytes([c[0], c[1]]) / 32);
                    let left: Vec<i16> = louds.filter(|&loud| dropped.contains(&(loud as u16))).collect();
                    assert!(left.is_empty(), "round {round}, {log:?}: {left:?} was discarded");
                }
            }
        }
    }
}
