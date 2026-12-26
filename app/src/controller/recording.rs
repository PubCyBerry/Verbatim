//! 녹음과 전사 결과.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use verbatim_core::{
    dictionary, fmt,
    keyboard::Field,
    record::Source,
    refine::{Refined, refine},
    settings::Settings,
    speaker::Word,
    state::SegmentState,
};
use verbatim_engine::{
    asr::{AsrOptions, Transcript},
    error,
    followup::Speakers,
    info,
    session::{DictationSession, SessionEvent, Wishes},
    worker::{AsrEvent, AsrWorker},
};

use super::{
    Controller,
    session::{Owner, now},
    spawn,
};
use crate::{
    audio::{AudioSource, HIDDEN_CHUNKS, Playback},
    platform::{self, Microphone, Permission},
};

/// 들리지 않는 까닭이 있는지 보는 간격.
const CHECK: Duration = Duration::from_secs(1);

/// 진행 중이거나 끝난 녹음 한 번.
pub struct Recording {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Recording {
    /// 녹음을 멈추고 마지막 구간을 전사 대기열에 넣을 때까지 기다린다.
    pub fn finish(self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.join();
    }
}

/// 녹음 한 번을 시작하는 방법.
struct Take {
    /// 방금 끝난 기록에 이어 쓸지 여부.
    resume: bool,
    source: Source,
    /// 마이크 대신 음성 파일을 넣는지 여부.
    replaying: bool,
    /// 기록으로 남길지 여부.
    saved: bool,
}

impl Controller {
    /// 마이크 받아쓰기를 시작한다. 필요한 권한이 없으면 먼저 요청한다. `resume`이면 방금 끝난 기록에 이어 쓴다.
    pub(super) fn start_microphone(&'static self, resume: bool) {
        let mut missing = Vec::new();
        if !platform::allowed(Permission::Microphone) {
            missing.push(Permission::Microphone);
        }
        if self.wants_notifications() {
            missing.push(Permission::Notifications);
        }
        if missing.is_empty() {
            return self.listen(resume);
        }
        *self.asking.lock().unwrap() = Some(resume);
        platform::ask_for(missing);
    }

    /// 알림 권한을 요청해야 하는지 여부. 거부해도 앱이 가려진 동안 하던 일은 이어 가므로 한 번만 묻는다.
    pub(super) fn wants_notifications(&self) -> bool {
        !platform::allowed(Permission::Notifications) && self.prefs.first_notification_request()
    }

    fn listen(&'static self, resume: bool) {
        self.record(Take { resume, source: Source::App, replaying: false, saved: true }, Microphone::open);
    }

    /// 음성 키보드로 글을 적을 입력란을 정한다. 입력란에 따라 글을 다듬는 정도가 다르다.
    pub fn type_into(&self, field: Field) {
        *self.field.lock().unwrap() = field;
    }

    /// 음성 키보드로 받아쓰기 시작한다. 시작했으면 첫 구간이 받을 번호를 돌려준다. `saved`면 기록으로 남긴다. `sample`이 있으면 마이크 대신 넣는다.
    pub fn listen_for_keyboard(&'static self, saved: bool, sample: Option<Playback>) -> Option<i32> {
        let take = Take { resume: false, source: Source::Keyboard, replaying: sample.is_some(), saved };
        match sample {
            Some(playback) => self.record(take, move || Ok(playback)),
            None => self.record(take, Microphone::open),
        }
    }

    /// 앱이 다시 앞으로 나왔을 때 부른다. 녹음 권한을 요청한 뒤라면 사용자가 답한 것이다.
    pub fn on_resumed(&'static self) {
        if self.asking_for_images.swap(false, Ordering::SeqCst) {
            self.refresh_images();
            if platform::allowed(Permission::Images) {
                platform::skip_screenshots();
            } else {
                self.view.notice("모든 사진을 허용해야 스크린샷을 넣을 수 있습니다");
                platform::on_denied(Permission::Images);
            }
        }
        let Some(resume) = self.asking.lock().unwrap().take() else { return };
        if platform::allowed(Permission::Microphone) {
            self.listen(resume);
        } else {
            self.view.notice("마이크 권한이 없어 받아쓰기를 시작할 수 없습니다");
            platform::on_denied(Permission::Microphone);
        }
    }

    /// 음성 파일을 마이크 입력 대신 흘려보낸다. 시작했으면 true. `saved`면 기록으로 남긴다.
    pub fn play(&'static self, playback: Playback, resume: bool, saved: bool) -> bool {
        self.record(Take { resume, source: Source::App, replaying: true, saved }, move || Ok(playback)).is_some()
    }

    pub fn stop(&self) {
        if let Some(recording) = &*self.recording.lock().unwrap() {
            recording.stop.store(true, Ordering::Relaxed);
        }
    }

    /// 음성 키보드로 받아쓰고 있으면 멈춘다. 앱에서 하는 받아쓰기는 그대로 둔다.
    pub fn stop_typing(&self) {
        let recording = self.recording.lock().unwrap();
        if let Some(recording) = recording.as_ref().filter(|_| self.view.read(|s| s.recording && s.typing())) {
            recording.stop.store(true, Ordering::Relaxed);
        }
    }

    /// 글을 남기면 안 되는 입력란으로 옮겼을 때 부른다. 음성 키보드의 받아쓰기가 끝나지 않았으면 멈추고 버린다.
    ///
    /// 옮긴 뒤 이 함수를 부르기까지의 시간은 앱과 시스템이 정한다. 그 사이에 말한 비밀번호가 이미 확정된 구간에 들어 있을 수 있어,
    /// 확정된 구간도 남기지 않는다. 이미 끝난 받아쓰기의 기록은 그대로 둔다.
    pub fn abandon_typing(&self) {
        if self.is_typing() {
            self.discard(Source::Keyboard);
        }
    }

    /// 음성 키보드로 듣고 있거나, 들은 것의 전사를 기다리는지 여부.
    pub fn is_typing(&self) -> bool {
        let recording = self.view.read(|s| s.typing() && s.recording);
        recording || self.view.typed().iter().any(|segment| segment.pending())
    }

    /// 음성 키보드의 받아쓰기에서 다음에 열릴 구간의 번호.
    pub fn next_typed(&self) -> i32 {
        let last = self.view.typed().iter().map(|segment| segment.id).max();
        // next_segment는 녹음을 멈출 때 고쳐지므로, 듣는 동안에는 이미 열린 구간의 번호가 더 앞선다.
        self.next_segment.load(Ordering::Relaxed).max(last.map_or(0, |id| id + 1))
    }

    /// 녹음을 시작한다. 시작했으면 첫 구간이 받을 번호를 돌려준다.
    fn record<S: AudioSource>(
        &'static self,
        take: Take,
        open: impl FnOnce() -> Result<S, String> + Send + 'static,
    ) -> Option<i32> {
        let mut current = self.recording.lock().unwrap();
        if self.engine.read().unwrap().is_none() {
            self.view.notice("모델이 준비되지 않았습니다");
            return None;
        }
        if let Some(recording) = current.take_if(|recording| recording.thread.is_finished() || !self.listening()) {
            // 녹음은 끝났고 스레드가 곧 끝난다. 여기에서 거절하면 멈추자마자 누른 것이 무시된다.
            recording.finish();
        } else if current.is_some() {
            return None;
        }
        let first = self.next_segment.load(Ordering::Relaxed);
        // begin은 이 값을 보고 다 적은 글을 지울지 정한다.
        self.view.update(|s| s.replaying = take.replaying);
        self.begin(take.resume, take.source, take.saved, first);
        self.view.update(|s| (s.recording, s.recording_since, s.replaying) = (true, now(), take.replaying));
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = spawn("verbatim-audio", move || {
            if let Err(e) = self.dictate(open, take.source, &stopped) {
                error!("Verbatim", "audio input failed: {e}");
                self.view.notice(e);
            }
            // 화면이 다시 시작할 수 있다고 보여 주기 전에 끝나 있어야 한다.
            self.end();
            self.view.update(|s| (s.recording, s.replaying, s.unheard) = (false, false, None));
        });
        *current = Some(Recording { stop, thread });
        Some(first)
    }

    /// 입력이 끝나거나 `stop`이 켜질 때까지 받아쓴다.
    fn dictate<S: AudioSource>(
        &self,
        open: impl FnOnce() -> Result<S, String>,
        kind: Source,
        stop: &AtomicBool,
    ) -> Result<(), String> {
        let mut source = open()?;
        self.yield_writer();
        let engine = self.engine.read().unwrap();
        let engine = engine.as_ref().ok_or("모델이 준비되지 않았습니다")?;
        let mut vad = engine.vad.lock().unwrap();
        let typing = kind == Source::Keyboard;
        let wishes = || {
            let settings = self.view.settings();
            // 말한 글이 나오는 곳을 보고 있지 않으면 중간 결과를 볼 사람이 없다.
            let partials = settings.partials && self.view.watches(kind);
            Wishes { partials, options: self.options(settings, typing) }
        };
        let vad_config = self.view.settings().vad_config();
        let first_id = self.next_segment.load(Ordering::Relaxed);
        let mut session = DictationSession::new(&mut vad, &vad_config, &engine.worker, &wishes, first_id, |event| {
            if typing && matches!(event, SessionEvent::Closed { .. }) {
                self.hold_writer();
            }
            self.on_session(event);
        });
        let (mut checked, mut last) = (Instant::now(), None);
        let mut listen = || {
            while !stop.load(Ordering::Relaxed) {
                if checked.elapsed() >= CHECK {
                    checked = Instant::now();
                    let unheard = source.unheard();
                    if unheard != last {
                        last = unheard;
                        self.view.update(|s| s.unheard = unheard);
                    }
                }
                let chunks = if self.view.watches(kind) { 1 } else { HIDDEN_CHUNKS };
                match source.next(chunks)? {
                    Some(chunk) => session.feed(&chunk)?,
                    None => break,
                }
            }
            Ok(())
        };
        let result = listen();
        // 말하는 중에 멈췄다면 그때까지의 음성을 마지막 구간으로 전사한다.
        self.next_segment.store(session.finish(), Ordering::Relaxed);
        result
    }

    fn on_session(&self, event: SessionEvent) {
        match event {
            SessionEvent::Audio(level) => self.view.level(level),
            SessionEvent::Started(id) => self.start_segment(id),
            SessionEvent::Closed { id, audio_ms, language } => self.edit(id, |s| {
                (s.state, s.language) = (SegmentState::Queued, language);
                s.audio_ms = audio_ms;
            }),
            SessionEvent::Discarded(id) => self.drop_segment(id),
        }
    }

    pub(super) fn on_asr(&self, event: AsrEvent) {
        match event {
            AsrEvent::Pending(count) => self.view.update(|s| s.pending_finals = count),
            AsrEvent::Partial { id, result } => {
                info!(
                    "Verbatim",
                    "partial #{id} audio={:.2}s wall={:.2}s text={}",
                    fmt::secs(result.audio_ms),
                    fmt::secs(result.wall_ms),
                    self.loggable(&result.text)
                );
                // 다듬는 것은 구간이 확정된 뒤에 한다. 화면이 빠지는 말을 보여 주려면 그 말이 먼저 화면에 있어야 한다.
                let (text, _) = self.correct(result.text, Vec::new());
                if self.owner(id).is_some_and(|owner| owner.source == Source::Keyboard) {
                    self.hear_tongue(&text, result.language.as_deref());
                }
                self.edit(id, |s| {
                    // 이미 확정된 구간의 늦은 중간 결과는 버린다.
                    if s.pending() {
                        // 말이 끝나지 않은 음성에도 모델이 마침표를 붙이므로 중간 결과에서는 뗀다.
                        s.text = text.trim_end_matches(['.', '。']).to_owned();
                    }
                });
            }
            AsrEvent::Final { id, result, pcm } => self.on_final(id, result, pcm),
        }
    }

    fn on_final(&self, id: i32, result: Transcript, pcm: Vec<f32>) {
        info!(
            "Verbatim",
            "segment #{id} status={} audio={:.2}s wall={:.2}s rtfx={:.1} (mel {:.0}, enc {:.0}, dec {:.0} ms) text={}",
            result.status(),
            fmt::secs(result.audio_ms),
            fmt::secs(result.wall_ms),
            result.rtfx(),
            result.mel_ms,
            result.encode_ms,
            result.decode_ms,
            self.loggable(&result.text)
        );
        let (failure, truncated) = (result.failure(), result.truncated());
        let has_words = !result.words.is_empty();
        let (audio_ms, wall_ms) = (result.audio_ms, result.wall_ms);
        let (said, words) = self.correct(result.text, result.words);
        // 그 사이에 버리거나 지운 구간이면 결과를 쓰지 않는다.
        let Some(mut owner) = self.owner(id) else { return };
        if result.language.is_some() {
            owner.language = result.language;
        }
        let refined = self.refine(&said, &words, &owner);
        if owner.source == Source::Keyboard {
            self.hear_tongue(&refined.text, owner.language.as_deref());
        }
        // 간투어만 말한 구간은 다듬으면 글이 남지 않는다.
        let (state, note) = if failure.is_some() {
            (SegmentState::Failed, failure)
        } else if refined.text.is_empty() {
            (SegmentState::Empty, None)
        } else {
            (SegmentState::Done, truncated.then_some("출력이 중간에 끊김"))
        };
        if state == SegmentState::Failed {
            self.view.notice(format!("전사하지 못한 구간이 있습니다: {}", note.unwrap_or_default()));
        }
        let done = state == SegmentState::Done;
        let settings = self.view.settings();
        let (engine, labeler) = (self.engine.read().unwrap(), self.labeler.read().unwrap());
        // 입력란에 적는 글에는 단어의 시각도 화자도 쓰지 않는다.
        let done_here = done && owner.source != Source::Keyboard;
        // 모델이 단어 타임스탬프를 내지 않았으면 정렬 모델에 맡긴다. 글은 지금 보여 주고 단어 시각은 나중에 채운다.
        let wants_words = done_here && settings.word_timestamps && !has_words;
        let aligner = engine.as_ref().and_then(|e| e.aligner.as_ref()).filter(|_| wants_words);
        // 글이 나온 구간만 화자 구분 모델에 넣는다. 전사는 구간 순서대로 끝나므로 넣는 순서도 말한 순서와 같다.
        let labeler = labeler.as_ref().filter(|_| done_here && settings.diarize);
        self.edit(id, |s| {
            s.state = state;
            s.note = note.map(str::to_owned);
            (s.text, s.words) = (said.clone(), words);
            s.set_refined(refined);
            (s.audio_ms, s.wall_ms) = (audio_ms, wall_ms);
            s.language.clone_from(&owner.language);
            (s.aligning, s.labeling) = (aligner.is_some(), labeler.is_some());
        });
        let memory_bytes = platform::rss_bytes();
        self.view.update(|s| s.memory_bytes = memory_bytes);
        if let Some(labeler) = labeler {
            labeler.submit(id, pcm.clone(), owner.record, owner.speakers);
        }
        if let Some(aligner) = aligner {
            aligner.submit(id, pcm, owner.language, said);
        }
    }

    pub(super) fn on_words(&self, id: i32, words: Vec<Word>) {
        info!("Verbatim", "aligned #{id} words={}", words.len());
        self.edit(id, |s| {
            s.set_words(words);
            s.aligning = false;
        });
    }

    pub(super) fn on_speakers(&self, speakers: Speakers) {
        let Speakers { id, turns, wall_ms } = speakers;
        let described: Vec<String> = turns
            .iter()
            .map(|t| format!("S{}@{:.2}-{:.2}", t.speaker, t.start_ms as f64 / 1e3, t.end_ms as f64 / 1e3))
            .collect();
        info!("Verbatim", "speakers #{id} wall={wall_ms}ms {}", described.join(" "));
        self.edit(id, |s| {
            s.turns = turns;
            s.labeling = false;
        });
    }

    /// 지금 설정과 사전으로 전사를 요청하는 값.
    fn options(&self, settings: Settings, typing: bool) -> AsrOptions {
        let vocabulary = self.records.lock().unwrap().dictionary.iter().map(|entry| entry.word.clone()).collect();
        let candidates = self.view.read(|s| s.candidates.clone());
        let Settings { language, clean, word_timestamps, .. } = settings;
        AsrOptions { language, candidates, clean, words: word_timestamps && !typing, vocabulary, retry: false }
    }

    /// 로그에 적을 글. 사용자가 말한 글은 적지 않고 시험용 음성의 글만 적는다.
    fn loggable<'a>(&self, text: &'a str) -> &'a str {
        if self.view.read(|s| s.replaying) { text } else { "-" }
    }

    /// 사전의 단어로 고친다.
    fn correct(&self, text: String, words: Vec<Word>) -> (String, Vec<Word>) {
        let records = self.records.lock().unwrap();
        dictionary::correct(&text, &words, &records.dictionary).unwrap_or((text, words))
    }

    /// 확정된 구간 하나의 글을 다듬는다. 언어는 그 사이에 바뀌었을 수 있으므로 설정이 아니라 구간에 적어 둔 것을 쓴다.
    fn refine(&self, text: &str, words: &[Word], owner: &Owner) -> Refined {
        let rules = self.view.settings().rules();
        let rules = match owner.source {
            Source::Keyboard => rules.for_field(*self.field.lock().unwrap()),
            Source::App => rules.for_segment(),
        };
        refine(text, words, owner.language.as_deref(), rules)
    }

    /// 열려 있는 모델의 전사 스레드로 `run`을 실행한다. 모델이 없으면 `None`.
    pub fn with_worker<R>(&self, run: impl FnOnce(&AsrWorker) -> R) -> Option<R> {
        self.engine.read().unwrap().as_ref().map(|engine| run(&engine.worker))
    }

    /// 받아쓰기를 거치지 않고 바로 전사한다. 모델이 없으면 `None`.
    pub fn transcribe(&self, pcm: &[f32], options: &AsrOptions) -> Option<Transcript> {
        let engine = self.engine.read().unwrap();
        Some(self.run_asr(&engine.as_ref()?.asr, pcm, options))
    }

    /// 화자 구분 모델이 열려 있는지 여부.
    pub fn labels_speakers(&self) -> bool {
        self.labeler.read().unwrap().is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, thread, time::Duration};

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::{autotest::hears_sample, platform::Dirs};

    fn controller() -> (&'static Controller, TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external) = (folder("files"), folder("external"));
        let dirs = Dirs { files, external, models: folder("models"), native_libs: folder("libs") };
        (Controller::start(dirs, "1.0.0"), dir)
    }

    /// 마이크를 켜고 `texts`를 차례로 말한다. 모두 전사했고 마이크는 켜져 있다. 멈추면 [`Controller::record`]의 스레드처럼 끝난다.
    fn dictate(controller: &'static Controller, source: Source, first: i32, texts: &[&str]) {
        controller.begin(first > 0, source, true, first);
        controller.view.update(|s| s.recording = true);
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let thread = spawn("test", move || {
            while !signal.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(1));
            }
            controller.end();
            controller.view.update(|s| s.recording = false);
        });
        *controller.recording.lock().unwrap() = Some(Recording { stop, thread });
        for (id, text) in (first..).zip(texts) {
            controller.start_segment(id);
            controller.edit(id, |s| (s.state, s.text) = (SegmentState::Done, (*text).to_owned()));
        }
    }

    #[test]
    fn nothing_is_learned_from_words_discarded_while_listening() {
        type Discard = fn(&Controller);
        let ways: [(Source, Discard); 3] = [
            (Source::App, |controller| controller.discard(Source::App)),
            (Source::Keyboard, |controller| controller.discard(Source::Keyboard)),
            (Source::Keyboard, Controller::abandon_typing),
        ];
        for (source, discard) in ways {
            let (controller, dir) = controller();
            let learned = || fs::read_to_string(dir.path().join("files/learned.json")).unwrap_or_default();
            dictate(controller, source, 0, &["버리는 참새"]);
            discard(controller);
            assert!(controller.saved_records().is_empty() && !controller.busy(), "{source:?}");
            assert!(!learned().contains("참새") && !controller.learned.memory.has_words(), "{source:?}: {}", learned());

            // 버린 뒤에 말한 글은 전처럼 저장하고 배운다.
            dictate(controller, source, 0, &["남기는 제비"]);
            controller.recording.lock().unwrap().take().unwrap().finish();
            assert_eq!(controller.saved_records().len(), 1, "{source:?}");
            assert!(learned().contains("제비"), "{source:?}: {}", learned());
        }
    }

    #[test]
    fn earlier_words_stay_when_what_was_said_after_them_is_discarded() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, &["남기는 제비"]);
        controller.recording.lock().unwrap().take().unwrap().finish();
        dictate(controller, Source::App, 1, &["버리는 참새"]);
        controller.discard(Source::App);
        let records = controller.saved_records();
        let texts: Vec<_> = records.iter().flat_map(|record| &record.segments).map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["남기는 제비"]);
        let learned = fs::read_to_string(dir.path().join("files/learned.json")).unwrap();
        assert!(learned.contains("제비") && !learned.contains("참새"), "{learned}");
        assert!(!controller.busy());
    }

    #[test]
    fn an_automatic_test_waits_until_the_keyboard_is_recording() {
        let (controller, _dir) = controller();
        // 녹음을 시작하는 [`Controller::record`]의 차례다. 받아쓰기를 여는 동안에는 아직 녹음하지 않는다.
        controller.view.update(|s| s.replaying = true);
        controller.begin(false, Source::Keyboard, false, 0);
        assert!(!controller.view.read(hears_sample));
        controller.view.update(|s| s.recording = true);
        assert!(controller.view.read(hears_sample));
    }

    #[test]
    fn closing_the_keyboard_stops_only_what_it_started() {
        let (controller, _dir) = controller();
        for (source, stopped) in [(Source::App, false), (Source::Keyboard, true)] {
            let stop = Arc::new(AtomicBool::new(false));
            let signal = stop.clone();
            let thread = spawn("test", move || {
                while !signal.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(1));
                }
            });
            *controller.recording.lock().unwrap() = Some(Recording { stop: stop.clone(), thread });
            controller.begin(false, source, true, 0);
            controller.view.update(|s| s.recording = true);
            controller.stop_typing();
            assert_eq!(stop.load(Ordering::Relaxed), stopped);
            controller.discard(source);
            controller.view.update(|s| s.recording = false);
        }
    }
}
