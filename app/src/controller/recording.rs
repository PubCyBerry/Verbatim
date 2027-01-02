//! 녹음과 전사 결과.

use std::{
    borrow::Cow,
    cell::Cell,
    sync::{
        Arc, RwLockReadGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::{CHUNK_SAMPLES, SAMPLE_RATE, level, samples_to_ms},
    dictionary,
    english::Swap,
    fix::{self, By},
    fmt,
    ipc::{Event, Level, Notify},
    keyboard::Field,
    language,
    lessons::Past,
    partial::LONG_MS,
    record::Source,
    refine::{Refined, refine},
    say,
    settings::Settings,
    shorten::shorten,
    speaker::Word,
    state::{Engine, Segment, SegmentState, State, Unheard},
    vad::VadConfig,
    work::Work,
};
use verbatim_engine::{
    asr::{AsrOptions, Transcript},
    before::Spoken,
    error,
    followup::Speakers,
    info,
    session::{DictationSession, SessionEvent, Wishes},
    worker::{AsrEvent, AsrWorker},
};

use super::{
    Asking, Controller,
    session::{Owner, now},
    spawn,
};
use crate::{
    audio::{AudioSource, HIDDEN_CHUNKS, Playback},
    platform::{self, Microphone, Permission},
};

/// 들리지 않는 까닭이 있는지 보는 간격.
pub(super) const CHECK: Duration = Duration::from_secs(1);

/// 모델이 열리기를 기다리며 모으는 음성의 한도.
const HELD_MOST: usize = 120 * SAMPLE_RATE;

/// 말을 마친 뒤 모델이 열렸는지 보는 간격.
const GLANCE: Duration = Duration::from_millis(10);

/// 멈춘 뒤에 더 듣는 한도. 마이크에 들어온 소리는 조금 늦게 읽히고, 말끝과 함께 버튼을 누르는 일도 많다. 바로 끊으면 마지막
/// 글자가 잘려 다른 말로 받아써진다.
pub(super) const TAIL: usize = 400 * SAMPLE_RATE / 1000;

/// 첫 소리가 이보다 늦으면 마이크를 여는 중이라고 적는다.
pub(super) const SLOW: Duration = Duration::from_millis(300);

/// 음성 키보드에서 마이크를 누르고 이보다 늦게 녹음을 허용하면 쓰던 앱으로 돌아가지 않는다.
const AWAY: Duration = Duration::from_secs(60);

/// 소리가 0뿐이어도 이만큼 들어왔으면 마이크가 열린 것으로 본다. 여는 동안 0을 내는 기기가 있다.
pub(super) const ZEROS_MOST: usize = SAMPLE_RATE / 2;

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
    /// 낱말을 배워도 되는 입력란인지 여부. 앱에서 말하면 언제나 참이다.
    learns: bool,
}

/// 모은 음성에서 구간의 번호를 정해 둔 자리.
///
/// 모델이 열리기 전에는 구간도 번호도 없다. 그사이 입력란을 옮기면 옮기기 전의 말과 뒤의 말을 번호로 가를 수 있어야 하므로, 뒤에 열릴 구간이
/// 쓸 번호를 미리 정해 둔다. 가르지 않게 되더라도 번호가 비는 것뿐이다.
#[derive(Debug)]
pub struct Backlog {
    /// 이 음성의 첫 구간이 받을 번호.
    first: i32,
    /// 지금까지 모은 샘플 수.
    len: usize,
    /// 샘플 수와, 그 뒤에 열리는 구간부터 쓸 번호.
    marks: Vec<(usize, i32)>,
}

impl Backlog {
    /// 두 자리의 번호를 띄우는 수. 그 사이의 음성에서 열릴 수 있는 구간보다 많아야 한다. 음성은 [`HELD_MOST`]까지다.
    const ROOM: i32 = 1000;

    fn new(first: i32) -> Self {
        Self { first, len: 0, marks: Vec::new() }
    }

    /// 지금부터 하는 말의 구간이 받을 수 있는 가장 작은 번호.
    fn next(&mut self) -> i32 {
        let (at, last) = self.marks.last().copied().unwrap_or((0, self.first));
        if at == self.len {
            return last;
        }
        self.marks.push((self.len, last + Self::ROOM));
        last + Self::ROOM
    }

    /// `fed`개까지 넣었을 때, 다음에 열리는 구간부터 쓸 번호.
    fn due(&self, fed: usize) -> Option<i32> {
        self.marks.iter().rev().find(|(at, _)| *at <= fed).map(|(_, id)| *id)
    }
}

/// 듣고 있는 입력.
struct Ear<'a, S> {
    controller: &'a Controller,
    kind: Source,
    source: S,
    /// 들리지 않는 까닭을 마지막으로 본 때.
    checked: Instant,
    unheard: Option<Unheard>,
    /// 첫 소리를 기다리는 중이면 그 기록.
    opening: Option<Opening>,
}

/// 마이크를 켠 뒤 첫 소리가 들어오기까지의 기록.
struct Opening {
    pressed: Instant,
    /// 마이크를 여는 데 걸린 시간.
    opened: Duration,
    /// 첫 조각이 들어올 때까지 걸린 시간.
    read: Option<Duration>,
    /// 0만 들어온 샘플의 수.
    zeros: usize,
    /// 마이크를 놓았다가 다시 켤 때까지의 시간. 앱을 연 뒤 처음 켰으면 `None`.
    rested: Option<Duration>,
}

impl<S: AudioSource> Ear<'_, S> {
    /// 다음 음성. 입력이 끝났으면 `None`.
    fn next(&mut self) -> Result<Option<Vec<f32>>, String> {
        if self.checked.elapsed() >= CHECK {
            self.checked = Instant::now();
            let unheard = self.source.unheard();
            if unheard != self.unheard {
                self.unheard = unheard;
                self.controller.view.update(|s| s.unheard = unheard);
            }
        }
        let chunk = self.source.next(if self.controller.view.watches(self.kind) { 1 } else { HIDDEN_CHUNKS })?;
        if let Some(chunk) = &chunk {
            self.controller.tape(chunk);
            self.open(chunk);
        }
        Ok(chunk)
    }

    /// 첫 소리가 들어왔으면 듣는 중으로 보인다.
    fn open(&mut self, chunk: &[f32]) {
        let Some(opening) = &mut self.opening else { return };
        let read = *opening.read.get_or_insert_with(|| opening.pressed.elapsed());
        if chunk.iter().all(|sample| *sample == 0.0) {
            opening.zeros += chunk.len();
            if opening.zeros < ZEROS_MOST {
                return;
            }
        }
        let (heard, opened) = (opening.pressed.elapsed().as_millis(), opening.opened.as_millis());
        let rested = opening.rested.map_or("first".to_owned(), |rested| format!("{:.1}s", rested.as_secs_f64()));
        let (kind, read, zeros) = (self.kind, read.as_millis(), samples_to_ms(opening.zeros));
        info!(
            "Verbatim",
            "first sound for {kind:?}: opened={opened}ms read={read}ms heard={heard}ms zeros={zeros}ms rested={rested}"
        );
        self.opening = None;
        self.controller.view.update(|s| {
            s.recording_since = now();
            s.unheard = s.unheard.filter(|why| !matches!(why, Unheard::Opening | Unheard::Slow));
        });
    }
}

/// 열린 모델과, 열리는 동안 모은 음성.
struct Held<'a, S> {
    engine: RwLockReadGuard<'a, Option<super::engine::Engine>>,
    audio: Vec<f32>,
    /// 모델이 열리기 전에 말을 마쳤으면 `None`.
    ear: Option<Ear<'a, S>>,
}

impl Controller {
    /// 마이크 받아쓰기를 시작한다. 필요한 권한이 없으면 먼저 요청한다. `resume`이면 방금 끝난 기록에 이어 쓴다.
    pub(super) fn start_microphone(&'static self, resume: bool) {
        self.ask_to_listen(Asking::Dictation { resume });
    }

    /// 마이크를 켜고 `asking`을 시작한다. 필요한 권한이 없으면 먼저 요청한다.
    pub(super) fn ask_to_listen(&'static self, asking: Asking) {
        if platform::allowed(Permission::Microphone) {
            return self.listen(asking);
        }
        *self.asking.lock().unwrap() = Some(asking);
        platform::ask_for(vec![Permission::Microphone]);
    }

    /// 알림을 허용해 달라고 화면에서 까닭과 함께 묻는다. 거부해도 앱이 가려진 동안 하던 일은 이어 가므로 몇 번만 묻는다.
    pub(super) fn ask_to_notify(&self, why: Notify) {
        if !platform::allowed(Permission::Notifications) && self.prefs.may_request_notifications() {
            self.view.answer(Event::AsksToNotify(why));
        }
    }

    fn listen(&'static self, asking: Asking) {
        match asking {
            Asking::Dictation { resume } => {
                self.record(
                    Take { resume, source: Source::App, replaying: false, saved: true, learns: true },
                    Microphone::open,
                );
            }
            Asking::Comparison => self.compare_by_microphone(),
            Asking::Keyboard { pressed } if self.goes_back(pressed) => platform::step_aside(),
            Asking::Keyboard { .. } => {}
        }
    }

    /// 녹음을 허용한 뒤 쓰던 앱으로 돌아갈지 여부. 음성 모델이 없으면 앱에서 받아야 하고, 오래전에 눌렀으면 사용자가 앱을 직접 연
    /// 것이다.
    fn goes_back(&self, pressed: Option<Instant>) -> bool {
        let opens = self.view.read(|s| !matches!(s.engine, Engine::NoModel | Engine::Failed(_)));
        opens && pressed.is_some_and(|at| at.elapsed() < AWAY)
    }

    /// 음성 키보드로 글을 적을 입력란을 정한다. 입력란에 따라 글을 다듬는 정도가 다르다.
    pub fn type_into(&self, field: Field) {
        *self.field.lock().unwrap() = field;
    }

    /// 음성 키보드로 받아쓰기 시작한다. 시작했으면 첫 구간이 받을 번호를 돌려준다. `saved`면 기록으로 남긴다. `learns`면 낱말을
    /// 배운다. `sample`이 있으면 마이크 대신 넣는다.
    pub fn listen_for_keyboard(&'static self, saved: bool, learns: bool, sample: Option<Playback>) -> Option<i32> {
        let take = Take { resume: false, source: Source::Keyboard, replaying: sample.is_some(), saved, learns };
        match sample {
            Some(playback) => self.record(take, move || Ok(playback)),
            None => self.record(take, Microphone::open),
        }
    }

    /// 앱이 다시 앞으로 나왔을 때 부른다. 녹음 권한을 요청한 뒤라면 사용자가 답한 것이다.
    pub fn on_resumed(&'static self) {
        self.resume_downloads();
        if self.asking_for_images.swap(false, Ordering::SeqCst) {
            self.refresh_images();
            if platform::allowed(Permission::Images) {
                platform::skip_screenshots();
            } else {
                let text = say::app::allow_all_photos();
                self.tell_denied(Permission::Images, text, text);
            }
        }
        if self.owes_images.swap(false, Ordering::SeqCst) && !platform::allowed(Permission::Images) {
            self.asking_for_images.store(true, Ordering::SeqCst);
            return platform::ask_for(vec![Permission::Images]);
        }
        let owed = self.owes_asking.lock().unwrap().take();
        if owed.is_some() && !platform::allowed(Permission::Microphone) {
            *self.asking.lock().unwrap() = owed;
            return platform::ask_for(vec![Permission::Microphone]);
        }
        let Some(asking) = self.asking.lock().unwrap().take() else {
            // 처음 켰을 때가 아니라, 하던 일을 두고 다른 앱에 다녀와 알림의 쓸모가 생긴 뒤에 묻는다. 아직 하고 있으면 가로막지 않는다.
            if self.view.read(|s| Work::of(s).idle()) && self.owes_notifications.swap(false, Ordering::SeqCst) {
                self.ask_to_notify(Notify::Hidden);
            }
            return;
        };
        if platform::allowed(Permission::Microphone) {
            self.listen(asking);
        } else {
            let text = say::app::no_microphone();
            self.tell_denied(Permission::Microphone, text, say::keyboard::needs_microphone());
        }
    }

    /// 사용자가 허용하지 않았음을 `text`로 알린다. 시스템이 더는 묻지 않으면 `locked`를 앱의 시스템 설정을 여는 버튼과 함께 보여 준다.
    fn tell_denied(&'static self, permission: Permission, text: &'static str, locked: &'static str) {
        platform::on_denied(
            permission,
            move |silent| {
                if silent { self.view.denied(locked) } else { self.view.notice(text) }
            },
        );
    }

    /// 음성 키보드에서 녹음이나 사진 권한을 받으려고 앱을 연다. 권한은 activity만 물을 수 있으므로 앱이 앞으로 나온 뒤에 묻는다.
    /// 하던 일로 곧 돌아갈 사람이므로 이번에는 다음에 누를 것을 짚어 주지 않는다. 음성 모델이 없으면 받으러 온 것이라 짚어 준다.
    /// `speaks`는 다른 앱에서 마이크를 눌러 여는 것인지 여부다.
    pub fn ask_when_opened(&self, speaks: bool) {
        if self.view.update(|s| s.engine != Engine::NoModel && std::mem::take(&mut s.guide)) {
            self.guide_waits.store(true, Ordering::SeqCst);
        }
        let hears = platform::allowed(Permission::Microphone);
        *self.owes_asking.lock().unwrap() = (!hears).then(|| Asking::Keyboard { pressed: speaks.then(Instant::now) });
        self.owes_images.store(self.told_images.swap(false, Ordering::SeqCst) && hears, Ordering::SeqCst);
    }

    /// 마이크로 말한 것처럼 받아쓴다. 소리도 저장한다.
    #[cfg(test)]
    pub fn speak(&'static self, playback: Playback, resume: bool) -> bool {
        let take = Take { resume, source: Source::App, replaying: false, saved: true, learns: true };
        self.record(take, move || Ok(playback)).is_some()
    }

    /// 음성 파일을 마이크 입력 대신 흘려보낸다. 시작했으면 true. `saved`면 기록으로 남긴다.
    pub fn play(&'static self, playback: Playback, resume: bool, saved: bool) -> bool {
        self.record(Take { resume, source: Source::App, replaying: true, saved, learns: true }, move || Ok(playback))
            .is_some()
    }

    pub fn stop(&self) {
        // 스스로 멈춘 뒤에 완료를 눌렀으면 더 잇지 않는다.
        self.lapsed.store(false, Ordering::SeqCst);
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

    /// 음성 키보드로 듣고 있거나, 들은 것의 전사를 기다리는지 여부. 처음 글을 얻은 구간은 기다리지 않는 것으로 본다.
    pub fn is_typing(&self) -> bool {
        let rewriting = self.rewriting.load(Ordering::SeqCst);
        self.hears_typing() || self.view.typed().iter().any(|segment| segment.pending() && segment.id != rewriting)
    }

    fn hears_typing(&self) -> bool {
        self.view.read(|s| s.typing() && (s.recording || s.held))
    }

    /// 음성 키보드가 닫혔거나 입력란을 떠났을 때 부른다. 이미 한 말은 다시 받아쓰지 않고 처음 글로 바로 확정한다.
    pub fn settle_typing(&self) {
        if let Some(before) = self.end_of_typing() {
            self.stop_rewriting(before);
        }
    }

    /// 번호가 `before`보다 작은 구간은 처음 글로 확정한다.
    pub fn stop_rewriting(&self, before: i32) {
        self.plain_before.fetch_max(before, Ordering::SeqCst);
        self.with_worker(|worker| worker.settle(before));
    }

    /// 음성 키보드로 지금까지 한 말의 구간은 모두 이보다 번호가 작다. 기다리는 말이 없으면 `None`.
    pub(super) fn end_of_typing(&self) -> Option<i32> {
        if self.hears_typing() {
            // 멈춘 뒤에 끝나는 구간도 떠나기 전에 한 말이다.
            return Some(i32::MAX);
        }
        self.view.typed().iter().filter(|s| s.pending()).map(|s| s.id + 1).max()
    }

    /// 다시 받아쓰는 구간의 글을 보냈거나 손대서 `forgotten`이면, 다시 받아쓰기를 멈춘다. 그 결과는 입력란에 넣지 않는다.
    pub fn settle_forgotten(&self, forgotten: impl Fn(i32) -> bool) {
        let id = self.rewriting.load(Ordering::SeqCst);
        if id >= 0 && forgotten(id) && self.view.typed().iter().any(|s| s.id == id && s.pending()) {
            self.stop_rewriting(id + 1);
        }
    }

    /// 음성 키보드의 받아쓰기에서 다음에 열릴 구간의 번호.
    pub fn next_typed(&self) -> i32 {
        if let Some(backlog) = &mut *self.backlog.lock().unwrap() {
            return backlog.next();
        }
        let last = self.view.typed().iter().map(|segment| segment.id).max();
        // next_segment는 녹음을 멈출 때 고쳐지므로, 듣는 동안에는 이미 열린 구간의 번호가 더 앞선다.
        self.next_segment.load(Ordering::Relaxed).max(last.map_or(0, |id| id + 1))
    }

    /// 모델이 열리기 전에 한 말을 모으고 있거나, 모은 것에서 구간을 찾고 있는지 여부.
    pub fn is_catching_up(&self) -> bool {
        self.backlog.lock().unwrap().as_ref().is_some_and(|backlog| backlog.len > 0)
    }

    /// 음성 키보드로 한 말 가운데 번호가 `next`보다 작은 구간의 글이 더 나올 수 있는지 여부. `unseen`은 입력란이 아직 받지 못한 구간이다.
    pub fn owes_before(&self, next: i32, unseen: impl Fn(i32) -> bool) -> bool {
        // 모은 음성에서 구간을 다 찾은 뒤에 `backlog`가 없어지므로 이것부터 본다.
        self.backlog.lock().unwrap().is_some()
            || self
                .view
                .typed()
                .iter()
                .any(|s| s.id < next && (s.pending() || !s.text.trim().is_empty()) && unseen(s.id))
    }

    /// 녹음을 시작한다. 시작했으면 첫 구간이 받을 번호를 돌려준다.
    fn record<S: AudioSource>(
        &'static self,
        take: Take,
        open: impl FnOnce() -> Result<S, String> + Send + 'static,
    ) -> Option<i32> {
        let mut current = self.recording.lock().unwrap();
        let opening = self.view.read(|s| matches!(s.engine, Engine::Loading { .. }));
        if !opening && self.engine.read().unwrap().is_none() {
            self.view.notice(say::app::not_ready());
            return None;
        }
        // 멈춘 뒤 말끝을 듣는 중이면 [`TAIL`] 안에 끝난다. 모델이 열리기를 기다리는 중이면 언제 끝날지 모른다.
        let ending = |recording: &Recording| !opening && recording.stop.load(Ordering::Relaxed);
        if let Some(recording) =
            current.take_if(|recording| recording.thread.is_finished() || !self.listening() || ending(recording))
        {
            // 녹음은 끝났고 스레드가 곧 끝난다. 여기에서 거절하면 멈추자마자 누른 것이 무시된다.
            recording.finish();
        } else if current.is_some() {
            // 듣고 있는 마이크를 거듭 누른 것은 알리지 않는다.
            if self.view.read(|s| s.held || s.by != take.source) {
                self.view.notice(say::app::still_transcribing());
            }
            return None;
        }
        // 견주느라 닫은 모델은 멈춘 뒤에 다시 열린다. 그동안 한 말은 모아 둔다.
        self.stop_comparing();
        if take.source == Source::Keyboard {
            self.stop_rehearing();
            self.echo.lock().unwrap().start();
        }
        let first = self.next_segment.load(Ordering::Relaxed);
        self.plain_before.fetch_min(first, Ordering::SeqCst);
        self.with_worker(|worker| worker.rewrite_from(first));
        // begin은 이 값을 보고 다 적은 글을 지울지 정한다.
        self.view.update(|s| s.replaying = take.replaying);
        self.begin(take.resume, take.source, take.saved, first);
        if !take.learns {
            self.teach_nothing(take.source);
        }
        // 음성 키보드는 짧게 말하고, 자동 시험이 넣는 음성은 회의가 아니다.
        if take.source == Source::App && !take.replaying {
            self.open_meeting();
        }
        // 받아쓰기를 만든 뒤에 멈춰야, 음성 파일이 그것을 보고 쉰다.
        self.yield_import();
        // 모델을 닫는 쪽은 닫은 뒤에 받아쓰기가 있는지 본다. 받아쓰기를 만든 뒤에 깨워야 서로 놓치지 않는다.
        self.wake();
        let (pressed, since) = (Instant::now(), now());
        self.view.update(|s| {
            (s.recording, s.recording_since, s.replaying) = (true, since, take.replaying);
            s.unheard = Some(Unheard::Opening);
        });
        self.hush();
        spawn("verbatim-slow", move || {
            thread::sleep(SLOW);
            // 첫 소리가 들어왔거나 다른 받아쓰기를 시작했으면 그대로 둔다.
            let waits = |s: &State| s.unheard == Some(Unheard::Opening) && s.recording_since == since;
            if self.view.read(waits) {
                self.view.update(|s| s.unheard = if waits(s) { Some(Unheard::Slow) } else { s.unheard });
            }
        });
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = spawn("verbatim-audio", move || {
            if let Err(e) = self.dictate(open, take.source, &stopped, pressed) {
                error!("Verbatim", "audio input failed: {e}");
                self.view.notice(self.with_lost_tape(e));
            }
            *self.released.lock().unwrap() = Some(Instant::now());
            self.close_meeting();
            // 화면이 다시 시작할 수 있다고 보여 주기 전에 끝나 있어야 한다.
            self.end();
            *self.backlog.lock().unwrap() = None;
            self.view.update(|s| (s.recording, s.held, s.replaying, s.unheard) = (false, false, false, None));
            self.look_for_work();
        });
        *current = Some(Recording { stop, thread });
        Some(first)
    }

    /// 모델이 열릴 때까지 음성을 모은다. 모은 음성과, 아직 듣고 있으면 그 입력도 돌려준다. 버렸으면 `None`.
    fn hold<'a, S: AudioSource>(&'a self, ear: Ear<'a, S>, stop: &AtomicBool) -> Result<Option<Held<'a, S>>, String> {
        let (mut ear, mut audio) = (Some(ear), Vec::new());
        // 멈췄을 때까지 모은 샘플의 수.
        let mut stopped = None;
        *self.backlog.lock().unwrap() = Some(Backlog::new(self.next_segment.load(Ordering::Relaxed)));
        loop {
            let engine = self.engine.read().unwrap();
            if engine.is_some() {
                if !audio.is_empty() {
                    let (secs, listening) = (audio.len() as f64 / SAMPLE_RATE as f64, ear.is_some());
                    info!("Verbatim", "held {secs:.2}s of audio while the model opened, still listening={listening}");
                }
                return Ok(Some(Held { engine, audio, ear }));
            }
            drop(engine);
            if self.discarding() {
                return Ok(None);
            }
            let failure = self.view.read(|s| match &s.engine {
                Engine::NoModel => Some(say::app::no_model().to_owned()),
                Engine::Failed(e) => Some(say::app::model_failed(e)),
                Engine::Loading { .. } | Engine::Ready(_) => None,
            });
            if let Some(failure) = failure {
                return Err(self.leave_unread(failure));
            }
            let Some(listening) = &mut ear else {
                thread::sleep(GLANCE);
                continue;
            };
            let more = match listening.next() {
                Ok(Some(chunk)) => {
                    // 말소리인지는 모델과 함께 여는 VAD가 정한다.
                    self.view.level(Level { db: level::to_db(level::peak(&chunk)), voice: false });
                    audio.extend(chunk);
                    self.backlog.lock().unwrap().iter_mut().for_each(|backlog| backlog.len = audio.len());
                    let full = audio.len() >= HELD_MOST;
                    if full {
                        self.view.notice(say::app::opening_too_long());
                    }
                    if stopped.is_none() && stop.load(Ordering::Relaxed) {
                        stopped = Some(audio.len());
                    }
                    !full && stopped.is_none_or(|at| audio.len() - at < TAIL)
                }
                Ok(None) => false,
                Err(e) => {
                    error!("Verbatim", "audio input failed while the model was opening: {e}");
                    self.view.notice(e);
                    false
                }
            };
            if !more {
                // 마이크를 놓고, 모은 말을 받아쓰는 중으로 보인다.
                ear = None;
                self.view.update(|s| (s.recording, s.held, s.unheard) = (false, true, None));
            }
        }
    }

    /// 입력이 끝나거나 `stop`이 켜질 때까지 받아쓴다.
    fn dictate<S: AudioSource>(
        &self,
        open: impl FnOnce() -> Result<S, String>,
        kind: Source,
        stop: &AtomicBool,
        pressed: Instant,
    ) -> Result<(), String> {
        let rested = self.released.lock().unwrap().map(|at| pressed.saturating_duration_since(at));
        let source = open()?;
        let opening = Some(Opening { pressed, opened: pressed.elapsed(), read: None, zeros: 0, rested });
        let ear = Ear { controller: self, kind, source, checked: Instant::now(), unheard: None, opening };
        let Some(Held { engine, audio, ear }) = self.hold(ear, stop)? else { return Ok(()) };
        let engine = engine.as_ref().expect("it was just seen");
        let mut vad = engine.vad.lock().unwrap();
        let typing = kind == Source::Keyboard;
        // 모아 둔 음성을 넣는 중인지 여부.
        let catching_up = Cell::new(true);
        let wishes = || {
            let settings = self.view.settings();
            // 모아 둔 음성을 다 넣기 전에 뽑으면 앞부분만 전사하느라 뒤가 늦어진다. 말한 글이 나오는 곳을 보고 있지 않으면 중간
            // 결과를 볼 사람이 없다.
            let watched = !catching_up.get() && self.view.watches(kind);
            let partials = settings.partials && watched;
            Wishes { partials, options: self.options(settings, typing) }
        };
        let vad_config = vad_config(&self.view.settings(), kind);
        let first_id = self.next_segment.load(Ordering::Relaxed);
        let mut session = DictationSession::new(&mut vad, &vad_config, &engine.worker, &wishes, first_id, |event| {
            if typing && matches!(event, SessionEvent::Closed { .. }) {
                self.hold_writer();
            }
            // 모으는 동안 이미 보였다.
            if !(catching_up.get() && matches!(event, SessionEvent::Audio(_))) {
                self.on_session(event);
            }
        });
        // 음성 키보드는 짧게 말하고 입력란의 글을 보면서 말한다.
        if !typing {
            // 자동 시험은 처음부터 드물게 뽑게 할 수 있다. 사용자가 말하는 것에는 쓰지 않는다.
            let early = self.rare_partials.load(Ordering::Relaxed) && self.view.read(|s| s.replaying);
            session.ease(if early { 0 } else { LONG_MS });
        }
        let listen = || {
            let due = |fed| self.backlog.lock().unwrap().as_ref().and_then(|backlog| backlog.due(fed));
            for (i, chunk) in audio.chunks(CHUNK_SAMPLES).enumerate() {
                if self.discarding() {
                    return Ok(());
                }
                if let Some(id) = due(i * CHUNK_SAMPLES) {
                    session.skip_to(id);
                }
                session.feed(chunk)?;
            }
            // 이 뒤로는 열린 구간의 번호로 답한다. 그 전에 정한 번호까지 빠짐없이 쓴다.
            if let Some(id) = self.backlog.lock().unwrap().take().and_then(|backlog| backlog.due(audio.len())) {
                session.skip_to(id);
            }
            catching_up.set(false);
            let Some(mut ear) = ear else { return Ok(()) };
            while !stop.load(Ordering::Relaxed) {
                match ear.next()? {
                    Some(chunk) => session.feed(&chunk)?,
                    None => return Ok(()),
                }
                self.look_for_end(stop);
            }
            // 듣기를 마친 것으로 보이고, 말하던 중이었으면 말끝까지 듣는다.
            self.view.update(|s| (s.recording, s.held, s.unheard) = (false, true, None));
            let mut rest = 0;
            while rest < TAIL && session.talking() && !self.discarding() {
                let Some(chunk) = ear.next()? else { break };
                rest += chunk.len();
                session.feed(&chunk)?;
            }
            Ok(())
        };
        let result = listen();
        // 말하는 중에 멈췄다면 그때까지의 음성을 마지막 구간으로 전사한다.
        self.next_segment.store(session.finish(), Ordering::Relaxed);
        result
    }

    fn on_session(&self, event: SessionEvent) {
        self.hear_meeting(&event);
        match event {
            SessionEvent::Audio(level) => self.view.level(level),
            SessionEvent::Started { id, at } => self.start_segment(id, at),
            SessionEvent::Closed { id, audio_ms, language } => self.edit(id, |s| {
                (s.state, s.language) = (SegmentState::Queued, language);
                s.audio_ms = audio_ms;
            }),
            SessionEvent::Discarded(id) => self.drop_segment(id),
        }
    }

    pub(super) fn on_asr(&self, event: AsrEvent) {
        match event {
            AsrEvent::Pending(count, rewriting) => {
                self.view.update(|s| (s.pending_finals, s.rewriting) = (count, rewriting));
            }
            AsrEvent::Partial { id, result } => {
                info!(
                    "Verbatim",
                    "partial #{id} audio={:.2}s before={:.2}s wall={:.2}s text={}",
                    fmt::secs(result.audio_ms),
                    fmt::secs(result.before_ms),
                    fmt::secs(result.wall_ms),
                    self.loggable(&result.text)
                );
                // 다듬는 것은 구간이 확정된 뒤에 한다. 화면이 빠지는 말을 보여 주려면 그 말이 먼저 화면에 있어야 한다.
                let (text, _) = self.correct(result.text, Vec::new());
                if let Some(owner) = self.owner(id).filter(|owner| owner.source == Source::Keyboard) {
                    let language = language::of_segment(owner.language, result.language, &text);
                    self.hear_tongue(&text, language.as_deref());
                }
                self.edit(id, |s| {
                    // 이미 확정된 구간의 늦은 중간 결과는 버린다.
                    if s.pending() {
                        // 말이 끝나지 않은 음성에도 모델이 마침표를 붙이므로 중간 결과에서는 뗀다.
                        s.text = text.trim_end_matches(['.', '。']).to_owned();
                    }
                });
            }
            AsrEvent::First { id, result } => self.on_first(id, result),
            AsrEvent::Final { id, result, pcm } => self.on_final(id, result, pcm),
        }
    }

    /// 다시 받아쓰는 동안 처음 글을 보인다. 그사이에 보내거나 입력란을 떠나도 이 글은 남는다.
    fn on_first(&self, id: i32, mut result: Transcript) {
        self.rewriting.store(id, Ordering::SeqCst);
        let Some(owner) = self.owner(id) else { return };
        // 영어로 바꿀 낱말은 확정할 때 바꾼다.
        result.swaps.clear();
        let first = Segment { note: None, ..self.write_segment(result, owner.language, owner.source) };
        // 입력란에서는 이대로 보낼 수 있으므로 다듬은 글을 보인다. 앱의 화면은 빠지는 말을 확정할 때 보여 준다.
        let shown = match owner.source {
            Source::Keyboard => first.text.clone(),
            Source::App => fix::spoken(&first).map_or_else(|| first.said().to_owned(), |(text, _)| text),
        };
        let shown = shown.trim_end_matches(['.', '。']).to_owned();
        if owner.source == Source::Keyboard {
            self.hear_tongue(&first.text, first.language.as_deref());
        }
        self.edit(id, |s| {
            if s.pending() {
                s.text = shown;
            }
        });
        if first.state == SegmentState::Done {
            self.keep_first(id, |s| s.write(first));
        }
    }

    fn on_final(&self, id: i32, result: Transcript, pcm: Vec<f32>) {
        info!(
            "Verbatim",
            "segment #{id} status={} audio={:.2}s before={:.2}s wall={:.2}s rtfx={:.1} (mel {:.0}, enc {:.0}, dec {:.0} ms) text={}",
            result.status(),
            fmt::secs(result.audio_ms),
            fmt::secs(result.before_ms),
            fmt::secs(result.wall_ms),
            result.rtfx(),
            result.mel_ms,
            result.encode_ms,
            result.decode_ms,
            self.loggable(&result.text)
        );
        // 그 사이에 버리거나 지운 구간이면 결과를 쓰지 않는다.
        let Some(Owner { record, source, speakers, language }) = self.owner(id) else { return };
        let model = result.model;
        let segment = self.write_segment(result, language, source);
        if source == Source::Keyboard {
            self.hear_tongue(&segment.text, segment.language.as_deref());
            if !self.field.lock().unwrap().secret {
                self.echo.lock().unwrap().push(id, &pcm);
            }
        }
        if segment.state == SegmentState::Failed {
            self.view.notice(say::app::part_failed_because(segment.note.as_deref().unwrap_or_default()));
        }
        let done = segment.state == SegmentState::Done;
        let settings = self.view.settings();
        let labeler = self.labeler.read().unwrap();
        // 입력란에 적는 글에는 단어의 시각도 화자도 쓰지 않는다.
        let done_here = done && source != Source::Keyboard;
        // 글이 나온 구간만 화자 구분 모델에 넣는다. 전사는 구간 순서대로 끝나므로 넣는 순서도 말한 순서와 같다.
        let labeler = labeler.as_ref().filter(|_| done_here && settings.diarize);
        self.note_model(id, model.filter(|_| done));
        self.edit(id, |s| {
            s.write(segment);
            s.labeling = labeler.is_some();
        });
        let memory_bytes = platform::rss_bytes();
        self.view.update(|s| s.memory_bytes = memory_bytes);
        if let Some(labeler) = labeler {
            labeler.submit(id, pcm, record, speakers);
        }
    }

    /// 전사한 결과로 만든 구간. 사전과 사용자가 되돌린 낱말을 따르고 자동 포맷을 마친 것이다. 번호와 시각은 부르는 쪽에서 넣는다.
    ///
    /// `asked`는 전사를 요청한 언어다. 실패했으면 [`SegmentState::Failed`], 남길 글이 없으면 [`SegmentState::Empty`]다.
    pub(super) fn write_segment(&self, result: Transcript, asked: Option<String>, source: Source) -> Segment {
        let (failure, truncated) = (result.failure(), result.truncated());
        let (audio_ms, wall_ms) = (result.audio_ms, result.wall_ms);
        let (heard, swaps) = (result.text.clone(), self.wanted_english(&result.text, result.swaps));
        let (text, words) = self.correct(result.text, result.words);
        let language = language::of_segment(asked, result.language, &text);
        let refined = self.refine(&text, &words, source, language.as_deref());
        // 간투어만 말한 구간은 다듬으면 글이 남지 않는다.
        let (state, note) = if failure.is_some() {
            (SegmentState::Failed, failure)
        } else if refined.text.is_empty() {
            (SegmentState::Empty, None)
        } else {
            (SegmentState::Done, truncated.then(say::app::cut_short))
        };
        let note = note.map(str::to_owned);
        let offers = result.offers;
        let mut segment =
            Segment { state, note, text, words, language, offers, audio_ms, wall_ms, ..Segment::default() };
        fix::swap(&mut segment, &heard, swaps.iter().map(|swap| (swap.words.clone(), swap.text.as_str())), By::English);
        segment.set_refined(refined);
        self.take_chosen(&mut segment);
        segment
    }

    pub(super) fn on_speakers(&self, speakers: Speakers) {
        let Speakers { id, turns, pcm, wall_ms } = speakers;
        let described: Vec<String> = turns
            .iter()
            .map(|t| format!("S{}@{:.2}-{:.2}", t.speaker, t.start_ms as f64 / 1e3, t.end_ms as f64 / 1e3))
            .collect();
        info!("Verbatim", "speakers #{id} wall={wall_ms}ms {}", described.join(" "));
        let ears = self.ears();
        self.edit(id, |s| {
            s.hear(turns);
            // 목소리까지 들은 뒤에 끝난 것으로 본다.
            s.labeling = ears.is_some();
        });
        if let Some(ears) = ears {
            self.hear_voices(id, &pcm, &*ears);
            self.edit(id, |s| s.labeling = false);
        }
    }

    /// 지금 설정과 사전으로 전사를 요청하는 값.
    pub(super) fn options(&self, settings: Settings, typing: bool) -> AsrOptions {
        let vocabulary = self.records.lock().unwrap().dictionary.iter().map(|entry| entry.word.clone()).collect();
        let Settings { language, clean, word_timestamps, lessons, .. } = settings;
        let learned = if lessons {
            self.learned.lessons(|lessons| lessons.list().iter().map(|lesson| lesson.right.clone()).collect())
        } else {
            Vec::new()
        };
        let candidates = language::heard(language.as_deref());
        AsrOptions {
            language,
            candidates,
            // 말하는 동안에는 나누지 않는다. 빠진 말은 확정할 때 다시 듣는다.
            split: false,
            clean,
            words: word_timestamps && !typing,
            vocabulary,
            learned,
            retry: false,
            before: Vec::new(),
            joined: 0,
            affordable: 0,
            lead: 0,
        }
    }

    /// 로그에 적을 글. 사용자가 말한 글은 적지 않고 시험용 음성의 글만 적는다.
    fn loggable<'a>(&self, text: &'a str) -> &'a str {
        if self.view.read(|s| s.replaying) { text } else { "-" }
    }

    /// 음성 모델이 적은 글 `heard`의 `swaps`에서, 사용자가 되돌린 적이 있는 짝을 뺀 것.
    fn wanted_english(&self, heard: &str, mut swaps: Vec<Swap>) -> Vec<Swap> {
        if !swaps.is_empty() {
            let words: Vec<&str> = heard.split_whitespace().collect();
            let rejected = |swap: &Swap| {
                let wrong = words.get(swap.words.clone()).unwrap_or_default().join(" ");
                self.learned.lessons(|lessons| lessons.is_rejected(&wrong, &swap.text, &self.learned.key))
            };
            swaps.retain(|swap| !rejected(swap));
        }
        swaps
    }

    /// 사전의 단어로도 들린 말 가운데 사용자가 두 번 고른 짝을 바꾼다. 저절로 바꾸는 것은 이것뿐이고, 나머지는 사용자에게 보여 준다.
    fn take_chosen(&self, segment: &mut Segment) {
        for offer in segment.offers.clone() {
            let past = self.learned.lessons(|all| all.past(&offer.wrong, &offer.right, &self.learned.key));
            if past == Past::Chosen {
                fix::take(segment, &offer);
            }
        }
    }

    /// 음성 모델이 적은 글을 말한 대로 줄이고, 사전의 단어와 사용자가 고친 낱말에서 배운 말로 고친다.
    pub(super) fn correct(&self, text: String, words: Vec<Word>) -> (String, Vec<Word>) {
        let (text, words) = shorten(&text, &words).unwrap_or((text, words));
        let records = self.records.lock().unwrap();
        let learned = match self.view.read(|s| s.settings.lessons) {
            true => self.learned.lessons(|lessons| lessons.entries(&text, &records.dictionary, &self.learned.key)),
            false => Vec::new(),
        };
        let entries = [&records.dictionary[..], &learned].concat();
        let rejected =
            |wrong: &str, right: &str| self.learned.lessons(|all| all.is_rejected(wrong, right, &self.learned.key));
        dictionary::correct_but(&text, &words, &entries, &rejected).unwrap_or((text, words))
    }

    /// 함께 들을 앞 구간의 글을 사전의 단어와 사용자가 고친 말로 바꾼다. 이름이 바르게 적혀 있으면 이어지는 글에서도 바르게 적힌다.
    ///
    /// `live`는 앞 구간의 번호가 지금 받아쓰는 구간의 번호인지 여부다. 파일을 받아쓸 때는 따로 센 번호라 기록에서 찾을 수 없다. 전사할 때마다
    /// 고치므로, 말하는 도중에 사전이나 기록을 고치면 다음 전사부터 쓴다.
    pub(super) fn with_corrected<'a>(&self, options: &'a AsrOptions, live: bool) -> Cow<'a, AsrOptions> {
        let corrected = |spoken: &Arc<Spoken>| {
            let fixed = if live { self.fixed_text(spoken.id) } else { None };
            let (text, words) = fixed.unwrap_or_else(|| (spoken.text.clone(), spoken.words.clone()));
            let (text, words) = self.correct(text, words);
            let changed = text != spoken.text;
            changed.then(|| spoken.reworded(&text, words)).flatten().map(Arc::new)
        };
        let before: Vec<_> = options.before.iter().map(corrected).collect();
        if before.iter().all(Option::is_none) {
            return Cow::Borrowed(options);
        }
        let before = before.into_iter().zip(&options.before).map(|(new, old)| new.unwrap_or_else(|| old.clone()));
        Cow::Owned(AsrOptions { before: before.collect(), ..options.clone() })
    }

    /// 확정된 구간 하나의 글을 다듬는다. 언어는 그 사이에 바뀌었을 수 있으므로 설정이 아니라 구간에 적어 둔 것을 쓴다.
    pub(super) fn refine(&self, text: &str, words: &[Word], source: Source, language: Option<&str>) -> Refined {
        let rules = self.view.settings().rules();
        let rules = match source {
            Source::Keyboard => rules.for_field(*self.field.lock().unwrap()),
            Source::App => rules.for_segment(),
        };
        refine(text, words, language, rules)
    }

    /// 열려 있는 모델의 전사 스레드로 `run`을 실행한다. 모델이 없으면 `None`.
    pub fn with_worker<R>(&self, run: impl FnOnce(&AsrWorker) -> R) -> Option<R> {
        self.engine.read().unwrap().as_ref().map(|engine| run(&engine.worker))
    }

    /// 화자 구분 모델이 열려 있는지 여부.
    pub fn labels_speakers(&self) -> bool {
        self.labeler.read().unwrap().is_some()
    }
}

/// 말을 찾는 방법. 속삭임은 가까이 대고 말하는 음성 키보드에서만 찾는다. 앱은 회의처럼 둘레에 사람이 있는 곳에서도 오래 녹음한다.
fn vad_config(settings: &Settings, source: Source) -> VadConfig {
    VadConfig { whispers: source == Source::Keyboard, ..settings.vad_config() }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Mutex, thread, time::Duration};

    use tempfile::{TempDir, tempdir};
    use verbatim_core::{
        autotest::{Extra, Extras},
        dictionary::Entry,
        ipc::Event,
        keys::Keys,
        lessons,
        mishear::Offer,
        settings::Change,
    };

    use super::*;
    use crate::{autotest::hears_sample, platform::Dirs};

    #[test]
    fn only_the_keyboard_listens_for_whispers() {
        let settings = Settings::default();
        assert!(!settings.vad_config().whispers && !vad_config(&settings, Source::App).whispers);
        assert!(vad_config(&settings, Source::Keyboard).whispers);
    }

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
            controller.start_segment(id, 0);
            controller.edit(id, |s| (s.state, s.text) = (SegmentState::Done, (*text).to_owned()));
        }
    }

    #[test]
    fn the_app_steps_aside_only_for_whoever_just_pressed_the_microphone() {
        let (controller, _dir) = controller();
        // 켤 때 모델을 여는 스레드가 아래에서 바꾼 상태를 덮지 않게 기다린다.
        controller.settle();
        let now = Some(Instant::now());
        controller.view.update(|s| s.engine = Engine::NoModel);
        assert!(!controller.goes_back(now), "the model is received in the app");
        controller
            .view
            .update(|s| s.engine = Engine::Loading { model: verbatim_core::catalog::DEFAULT, checking: false });
        assert!(controller.goes_back(now));
        // 사진을 허용하러 왔거나 앱 안의 입력란에서 눌렀다.
        assert!(!controller.goes_back(None));
        assert!(!controller.goes_back(Instant::now().checked_sub(AWAY)));
    }

    #[test]
    fn whoever_comes_from_the_keyboard_is_guided_the_next_time() {
        let (controller, _dir) = controller();
        // 켤 때 모델을 여는 스레드가 아래에서 바꾼 상태를 덮지 않게 기다린다.
        controller.settle();
        let guides = || controller.view.read(|s| s.guide);
        controller.view.update(|s| (s.engine, s.guide) = (Engine::NoModel, true));
        controller.ask_when_opened(true);
        assert!(guides(), "the model is what they came for");
        controller.view.update(|s| s.engine = Engine::Failed(String::new()));
        for guide in [true, false] {
            controller.view.update(|s| s.guide = guide);
            controller.ask_when_opened(false);
            controller.set_visible(true);
            assert!(!guides());
            controller.set_visible(false);
            assert_eq!(guides(), guide, "only what was put off comes back");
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
            let learned = || fs::read_to_string(dir.path().join("files/habits.json")).unwrap_or_default();
            dictate(controller, source, 0, &["버리는 참새"]);
            discard(controller);
            assert!(controller.saved_records().is_empty() && !controller.busy(), "{source:?}");
            assert!(!learned().contains("참새") && !controller.learned.memory.has_words(), "{source:?}: {}", learned());

            // 버린 뒤에 말한 글은 전처럼 저장하고 배운다.
            dictate(controller, source, 0, &["먼저 말한 제비"]);
            controller.recording.lock().unwrap().take().unwrap().finish();
            // 한 입력란에서 다시 말한 것은 한 번 쓴 것이므로 입력란을 떠난다.
            Keys::new(controller.learned.memory.clone()).leave();
            dictate(controller, source, 0, &["남기는 제비"]);
            controller.recording.lock().unwrap().take().unwrap().finish();
            assert_eq!(controller.saved_records().len(), 2, "{source:?}");
            assert!(learned().contains("제비"), "{source:?}: {}", learned());
        }
    }

    #[test]
    fn a_word_chosen_twice_is_swapped_shown_and_can_be_put_back() {
        let [wrong, right] = ["과리고추", "꽈리고추"].map(str::to_owned);
        let offer = Offer { heard: wrong.clone(), text: right.clone(), wrong, right };
        let (controller, _dir) = controller();
        (0..2).for_each(|_| controller.tap_offer(&offer));
        // 고른 적이 없는 다른 단어가 더 잘 들려도 고른 것으로 바꾼다.
        let other = Offer { text: "콰리고추".to_owned(), right: "콰리고추".to_owned(), ..offer.clone() };
        dictate(controller, Source::App, 0, &["장을 봤어요."]);
        controller.start_segment(1, 0);
        let mut result = Transcript::written("음 과리고추 볶음이 맛있어요.", 2_000, 100);
        result.offers = vec![other, offer];
        controller.on_final(1, result, Vec::new());
        controller.recording.lock().unwrap().take().unwrap().finish();
        let id = controller.saved_records()[0].id;
        let saved = || controller.saved_records()[0].segments[1].clone();
        let segment = saved();
        assert_eq!(segment.text, "꽈리고추 볶음이 맛있어요.");
        let said = segment.said.as_ref().unwrap();
        assert_eq!((said.text.as_str(), &said.fixes[0].by), ("음 과리고추 볶음이 맛있어요.", &fix::By::Listed));
        let guess = fix::guesses(&segment).remove(0);
        let (start, end, old) = (guess.range.start, guess.range.end, segment.text[guess.range].to_owned());
        controller.act(verbatim_core::ipc::Command::RejectGuess { record: id, segment: 1, start, end, old });
        assert_eq!(saved().text, "과리고추 볶음이 맛있어요.");
        // 한 번이라도 되돌리면 다시 묻는다.
        let past = controller.learned.lessons(|all| all.past("과리고추", "꽈리고추", &controller.learned.key));
        assert_eq!(past, Past::New);
    }

    #[test]
    fn a_chosen_word_is_forgotten_when_it_is_put_back_even_if_its_particle_changed() {
        let words = [("김민수", "김민준"), ("턱바지", "턱받침")];
        let particles = [("는", "은"), ("가", "이"), ("를", "을"), ("와", "과"), ("로", "으로"), ("", "")];
        for ((a, b), (open, closed)) in words.into_iter().flat_map(|pair| particles.map(|particle| (pair, particle))) {
            // 받침이 생기는 짝과 없어지는 짝을 모두 본다.
            for ((wrong, old), (right, new)) in [((a, open), (b, closed)), ((b, closed), (a, open))] {
                let (heard, text) = (format!("{wrong}{old}"), format!("{right}{new}"));
                let offer = Offer { heard: heard.clone(), text, wrong: wrong.to_owned(), right: right.to_owned() };
                for keyboard in [false, true] {
                    let (controller, _dir) = controller();
                    (0..2).for_each(|_| controller.tap_offer(&offer));
                    dictate(controller, Source::App, 0, &["안녕하세요."]);
                    controller.start_segment(1, 0);
                    let mut result = Transcript::written(&format!("어제 {heard} 어땠어요?"), 2_000, 100);
                    result.offers = vec![offer.clone()];
                    controller.on_final(1, result, Vec::new());
                    controller.recording.lock().unwrap().take().unwrap().finish();
                    let record = controller.saved_records().remove(0);
                    let segment = &record.segments[1];
                    assert_eq!(segment.text, format!("어제 {} 어땠어요?", offer.text));
                    if keyboard {
                        let mut typing =
                            verbatim_core::keyboard::Typing::new("", verbatim_core::keyboard::Field::default(), 0);
                        typing.update(segment);
                        controller.undo_swaps(typing.swaps().cloned());
                    } else {
                        let guess = fix::guesses(segment).remove(0);
                        let (start, end, old) = (guess.range.start, guess.range.end, offer.text.clone());
                        let command =
                            verbatim_core::ipc::Command::RejectGuess { record: record.id, segment: 1, start, end, old };
                        controller.act(command);
                        assert_eq!(controller.saved_records()[0].segments[1].text, format!("어제 {heard} 어땠어요?"));
                    }
                    let past = controller.learned.lessons(|all| all.past(wrong, right, &controller.learned.key));
                    assert_eq!(past, Past::New, "{heard} {keyboard}");
                }
            }
        }
    }

    #[test]
    fn a_suggestion_is_learned_when_it_is_tapped_twice_and_left_when_it_is_passed() {
        let (controller, _dir) = controller();
        let offer = |wrong: &str, right: &str| {
            let [wrong, right] = [wrong, right].map(str::to_owned);
            Offer { heard: wrong.clone(), text: right.clone(), wrong, right }
        };
        let (name, word) = (offer("김민수", "김민서"), offer("헥사곤", "Hexagon"));
        dictate(controller, Source::Keyboard, 0, &["안녕하세요."]);
        controller.start_segment(1, 0);
        let mut result = Transcript::written("김민수 왔어요.", 2_000, 100);
        result.offers = vec![name.clone()];
        controller.on_final(1, result, Vec::new());
        // 글은 그대로 두고 음성 키보드에 알린다.
        let mut segment = Segment::default();
        controller.edit(1, |s| segment = s.clone());
        assert_eq!((segment.text.as_str(), &segment.offers[..]), ("김민수 왔어요.", std::slice::from_ref(&name)));
        controller.discard(Source::Keyboard);

        let past = |offer: &Offer| {
            controller.learned.lessons(|all| all.past(&offer.wrong, &offer.right, &controller.learned.key))
        };
        controller.tap_offer(&name);
        assert_eq!(past(&name), Past::New);
        controller.tap_offer(&name);
        assert_eq!(past(&name), Past::Chosen);
        // 저절로 바꾼 것을 글과 함께 한 번이라도 되돌리면 다시 묻는다.
        controller.undo_swaps([("김민수".to_owned(), "김민서".to_owned())]);
        assert_eq!(past(&name), Past::New);
        (0..3).for_each(|_| controller.pass_offer(&word));
        assert_eq!(past(&word), Past::Left);
        let entry = Entry { word: "이서준".to_owned(), heard: Vec::new() };
        controller.act(verbatim_core::ipc::Command::SaveWord { word: None, entry });
        assert_eq!(past(&word), Past::New);
        // 배우지 않는 설정이면 세지 않는다.
        controller.change([Change::Lessons(false)]);
        (0..3).for_each(|_| controller.pass_offer(&word));
        assert_eq!(past(&word), Past::New);
    }

    #[test]
    fn english_said_after_korean_is_recorded_as_english() {
        let (controller, _dir) = controller();
        controller.change([Change::Language(None)]);
        dictate(controller, Source::App, 0, &["만나서 반가웠어."]);
        for (id, text) in [(1, "See you tomorrow."), (2, "OK.")] {
            controller.start_segment(id, 0);
            let mut result = Transcript::written(text, 1_000, 10);
            result.language = Some("ko".to_owned());
            controller.on_final(id, result, Vec::new());
        }
        let segments = controller.view.segments();
        let languages: Vec<_> = segments[1..].iter().map(|s| s.language.as_deref()).collect();
        assert_eq!(languages, [Some("en"), Some("ko")]);
        controller.discard(Source::App);
    }

    #[test]
    fn english_swapped_for_hangul_can_be_put_back() {
        let (controller, _dir) = controller();
        controller.begin(false, Source::App, false, 0);
        controller.start_segment(0, 0);
        let mut result = Transcript::written("음 커스터머 피드백을 봐요.", 2_000, 10);
        result.swaps = vec![Swap { words: 1..2, text: "customer".to_owned() }];
        controller.on_final(0, result, Vec::new());
        let segments = controller.view.segments();
        // 자동 포맷도 함께 적용된다.
        assert_eq!(segments[0].text, "customer 피드백을 봐요.");
        let guesses = fix::guesses(&segments[0]);
        assert_eq!(guesses.iter().map(|guess| guess.said.as_str()).collect::<Vec<_>>(), ["커스터머"]);
        // 다음 구간을 받아쓸 때는 음성 모델이 적은 글을 앞의 글로 쓴다.
        assert_eq!(controller.fixed_text(0), None);
        // 되돌린 짝은 조사가 달라도 다시 바꾸지 않는다.
        let swap = || vec![Swap { words: 0..1, text: "customer가".to_owned() }];
        assert_eq!(controller.wanted_english("커스터머가 왔어요.", swap()), swap());
        controller.reject_words(&[("커스터머".to_owned(), "customer".to_owned())]);
        assert!(controller.wanted_english("커스터머가 왔어요.", swap()).is_empty());
        // 사용자가 두 번 고쳐서 배운 말은 음성 모델에 넘겨, 사전의 말처럼 바꾸지 않게 한다.
        let said = "오늘 새 디플로이멘트가 모두 끝났어요.";
        let changes = lessons::changes(said, &said.replace("이멘트", "이먼트"));
        (0..2).for_each(|_| controller.learn_fixes(&changes, None));
        assert_eq!(controller.options(controller.view.settings(), false).learned, ["디플로이먼트"]);
        controller.discard(Source::App);
    }

    #[test]
    fn earlier_words_stay_when_what_was_said_after_them_is_discarded() {
        let (controller, dir) = controller();
        for _ in 0..2 {
            dictate(controller, Source::App, 0, &["남기는 제비"]);
            controller.recording.lock().unwrap().take().unwrap().finish();
        }
        dictate(controller, Source::App, 1, &["버리는 참새"]);
        controller.discard(Source::App);
        let records = controller.saved_records();
        let texts: Vec<_> = records.iter().flat_map(|record| &record.segments).map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["남기는 제비", "남기는 제비"]);
        let learned = fs::read_to_string(dir.path().join("files/habits.json")).unwrap();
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

    /// 모델을 여는 중인 것으로 보인다. 받은 모델은 없으므로 다시 열면 [`Engine::NoModel`]이 된다.
    fn open_slowly(controller: &'static Controller) {
        controller.settle();
        let model = controller.view.settings().model;
        controller.view.update(|s| s.engine = Engine::Loading { model, checking: false });
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(60), "{what}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// 실제 시간에 맞춰 들리는 1분의 침묵.
    fn silence() -> Playback {
        Playback::new(vec![0.0; 60 * SAMPLE_RATE], true)
    }

    #[test]
    fn listening_starts_before_the_model_is_open() {
        let (controller, _dir) = controller();
        controller.settle();
        assert_eq!(controller.listen_for_keyboard(true, true, Some(silence())), None, "there is no model");
        open_slowly(controller);
        assert_eq!(controller.listen_for_keyboard(true, true, Some(silence())), Some(0));
        assert!(controller.view.read(|s| s.recording && !s.held) && controller.is_typing());

        // 열리기 전에 멈추면 받아쓰는 중으로 보이고, 한 말은 그대로 기다린다. 말끝이 잘리지 않게 조금 더 듣는다.
        let heard = || controller.backlog.lock().unwrap().as_ref().map_or(0, |backlog| backlog.len);
        until("something is heard", || heard() > 0);
        let before = heard();
        controller.stop_typing();
        until("it is held", || controller.view.read(|s| !s.recording && s.held));
        assert!(heard() >= before + TAIL, "{before} {}", heard());
        assert!(controller.is_typing() && controller.busy());

        // 여는 스레드는 받아쓰기를 기다리지 않는다. 열지 못하면 받아쓰기도 끝난다.
        controller.reload();
        controller.settle();
        until("it ends", || !controller.busy() && controller.view.read(|s| !s.held && !s.replaying));
        assert_eq!(controller.view.read(|s| s.engine.clone()), Engine::NoModel);
    }

    #[test]
    fn it_does_not_look_like_listening_before_the_first_sound() {
        let (controller, _dir) = controller();
        open_slowly(controller);
        let take = || Take { resume: false, source: Source::Keyboard, replaying: true, saved: false, learns: true };
        let (go, wait) = std::sync::mpsc::channel();
        let open = move || {
            wait.recv().unwrap();
            // 여는 동안 0을 내다가 소리가 들어온다.
            let audio = [vec![0.0; ZEROS_MOST / 2], vec![0.1; 60 * SAMPLE_RATE]].concat();
            Ok(Playback::new(audio, true))
        };
        assert!(controller.record(take(), open).is_some());
        let (unheard, pressed) = controller.view.read(|s| (s.unheard, s.recording_since));
        assert_eq!(unheard, Some(Unheard::Opening));
        assert!(controller.view.read(|s| s.recording), "it can be stopped already");
        until("it says that it is slow", || controller.view.read(|s| s.unheard == Some(Unheard::Slow)));
        go.send(()).unwrap();
        until("it is heard", || controller.view.read(|s| s.unheard.is_none()));
        let since = controller.view.read(|s| s.recording_since);
        assert!(since >= pressed + 300 + 200, "the time starts at the first sound: {pressed} {since}");
        controller.abandon_typing();

        // 0만 들어와도 언제까지나 여는 중으로 보이지는 않는다.
        assert!(controller.listen_for_keyboard(false, true, Some(silence())).is_some());
        until("it gives up waiting", || controller.view.read(|s| s.recording && s.unheard.is_none()));
        controller.abandon_typing();
    }

    #[test]
    fn words_said_before_and_after_moving_get_different_numbers() {
        let mut backlog = Backlog::new(7);
        assert_eq!((backlog.next(), backlog.due(0)), (7, None), "nothing is said yet");
        backlog.len = 100;
        assert_eq!((backlog.next(), backlog.next()), (1007, 1007));
        backlog.len = 250;
        assert_eq!(backlog.next(), 2007);
        let due: Vec<_> = [0, 99, 100, 249, 250, 900].map(|fed| backlog.due(fed)).into();
        assert_eq!(due, [None, None, Some(1007), Some(1007), Some(2007), Some(2007)]);

        let (controller, _dir) = controller();
        open_slowly(controller);
        let first = controller.listen_for_keyboard(true, true, Some(silence())).unwrap();
        until("it is moved after something is heard", || controller.next_typed() > first);
        controller.abandon_typing();
        assert_eq!(controller.next_typed(), first, "nothing is held any more");
    }

    #[test]
    fn a_model_that_cannot_be_opened_ends_the_listening() {
        let (controller, _dir) = controller();
        open_slowly(controller);
        assert!(controller.play(silence(), false, true));
        assert!(controller.view.read(|s| s.dictating()));
        controller.view.update(|s| s.engine = Engine::Failed("파일이 손상됨".to_owned()));
        until("it ends", || !controller.busy() && controller.view.read(|s| !s.recording && !s.held));
        assert!(controller.saved_records().is_empty());
    }

    #[test]
    fn words_held_for_the_model_can_be_thrown_away() {
        for stopped in [false, true] {
            let (controller, _dir) = controller();
            open_slowly(controller);
            assert!(controller.listen_for_keyboard(true, true, Some(silence())).is_some());
            if stopped {
                controller.stop_typing();
                until("it is held", || controller.view.read(|s| s.held));
            }
            // 비밀번호 칸으로 옮겼다. 모델을 기다리지 않고 바로 버린다.
            controller.abandon_typing();
            assert!(!controller.busy() && !controller.is_typing(), "{stopped}");
            assert!(controller.view.read(|s| !s.recording && !s.held), "{stopped}");
        }
    }

    #[test]
    fn stopping_an_automatic_test_discards_only_what_it_said() {
        for source in [Source::App, Source::Keyboard] {
            let (controller, _dir) = controller();
            open_slowly(controller);
            let take = |replaying| Take { resume: false, source, replaying, saved: false, learns: true };
            // 사용자가 말하는 중이다.
            assert!(controller.record(take(false), || Ok(silence())).is_some());
            controller.discard_replay(0);
            assert!(controller.view.read(|s| s.recording) && controller.listening(), "{source:?}");
            controller.discard(source);
            assert!(!controller.busy());

            assert!(controller.record(take(true), || Ok(silence())).is_some());
            controller.discard_replay(0);
            assert!(!controller.busy() && controller.view.read(|s| !s.recording && !s.held), "{source:?}");
        }
    }

    #[test]
    fn stopping_automatic_tests_leaves_what_the_user_is_saying() {
        let (controller, _dir) = controller();
        open_slowly(controller);
        let user = Take { resume: false, source: Source::App, replaying: false, saved: true, learns: true };
        assert!(controller.record(user, || Ok(silence())).is_some());
        let stop = || controller.run_autotest(&Extras::from([("stop".to_owned(), Extra::Bool(true))]));
        stop();
        thread::sleep(Duration::from_millis(100));
        assert!(controller.view.read(|s| s.recording) && controller.listening());

        // 시험은 사용자가 한 말을 다 받아쓸 때까지 기다린다. 그때 멈추면 시험만 그만둔다.
        controller.run_autotest(&Extras::from([("autotest".to_owned(), Extra::Text("ko-10s".to_owned()))]));
        until("the test waits", || controller.view.read(|s| s.held) && !controller.autotests.is_idle());
        stop();
        until("the test gives up", || controller.autotests.is_idle());
        assert!(controller.view.read(|s| s.held) && controller.busy(), "the words still wait for the model");
        controller.discard(Source::App);
    }

    #[test]
    fn stopping_an_automatic_test_keeps_the_ones_before_it() {
        let (controller, _dir) = controller();
        let say = |replaying, first, text| {
            controller.view.update(|s| s.replaying = replaying);
            dictate(controller, Source::App, first, &[text]);
        };
        let end = || controller.recording.lock().unwrap().take().unwrap().finish();
        let texts = || controller.view.segments().into_iter().map(|s| s.text).collect::<Vec<_>>();
        say(true, 0, "앞의 시험");
        end();
        controller.discard_replay(1);
        assert_eq!(texts(), ["앞의 시험"]);
        say(true, 1, "멈춘 시험");
        controller.discard_replay(1);
        assert_eq!(texts(), ["앞의 시험"]);
        // 시험의 글에 사용자가 이어 말한다.
        say(false, 2, "사용자의 말");
        controller.discard_replay(0);
        assert_eq!(texts(), ["앞의 시험", "사용자의 말"]);
        end();
    }

    #[test]
    fn a_microphone_that_cannot_listen_yet_says_why() {
        let (controller, _dir) = controller();
        let notices = Arc::new(Mutex::new(Vec::new()));
        let heard = notices.clone();
        controller.view.attach(Box::new(move |event| {
            if let Event::Notice(text) = event {
                heard.lock().unwrap().push(text);
            }
        }));
        open_slowly(controller);
        controller.view.set_visible(true);
        notices.lock().unwrap().clear();
        assert!(controller.speak(silence(), false));
        // 듣고 있는 마이크를 거듭 누른 것은 알릴 일이 아니다.
        assert!(!controller.speak(silence(), false));
        assert_eq!(notices.lock().unwrap().len(), 0);
        controller.stop();
        until("it is held", || controller.view.read(|s| s.held));
        assert_eq!(controller.listen_for_keyboard(true, true, Some(silence())), None);
        assert!(!controller.speak(silence(), false));
        assert_eq!(*notices.lock().unwrap(), [say::app::still_transcribing(); 2]);
        controller.discard(Source::App);
    }

    #[test]
    fn a_long_wait_stops_the_microphone_but_keeps_the_words() {
        let (controller, _dir) = controller();
        open_slowly(controller);
        // 한 번에 들어오는, 한도보다 긴 음성.
        assert!(controller.play(Playback::new(vec![0.0; HELD_MOST + SAMPLE_RATE], false), false, true));
        until("it is held", || controller.view.read(|s| !s.recording && s.held));
        assert!(controller.busy());
        controller.discard(Source::App);
        assert!(!controller.busy());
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
