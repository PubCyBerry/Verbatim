//! 녹음과 전사 결과.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{SystemTime, UNIX_EPOCH},
};

use verbatim_core::{
    fmt,
    speaker::Word,
    state::{Segment, SegmentState},
};
use verbatim_engine::{
    asr::{AsrOptions, Transcript},
    error,
    followup::Speakers,
    info,
    session::{DictationSession, SessionEvent},
    worker::{AsrEvent, AsrWorker},
};

use super::{Controller, spawn};
use crate::{
    audio::{AudioSource, Playback},
    platform::{self, Microphone, Permission},
};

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

impl Controller {
    /// 마이크 받아쓰기를 시작한다. 필요한 권한이 없으면 먼저 요청한다.
    pub(super) fn start_microphone(&'static self) {
        let mut missing = Vec::new();
        if !platform::allowed(Permission::Microphone) {
            missing.push(Permission::Microphone);
        }
        if self.wants_notifications() {
            missing.push(Permission::Notifications);
        }
        if missing.is_empty() {
            return self.listen();
        }
        self.asking.store(true, Ordering::Relaxed);
        platform::ask_for(missing);
    }

    /// 알림 권한을 요청해야 하는지 여부. 거부해도 앱이 가려진 동안 하던 일은 이어 가므로 한 번만 묻는다.
    pub(super) fn wants_notifications(&self) -> bool {
        !platform::allowed(Permission::Notifications) && self.prefs.first_notification_request()
    }

    fn listen(&'static self) {
        let stereo = self.view.settings().stereo;
        self.record(false, move || Microphone::open(stereo, &|text| self.view.notice(text)));
    }

    /// 앱이 다시 앞으로 나왔을 때 부른다. 녹음 권한을 요청한 뒤라면 사용자가 답한 것이다.
    pub fn on_resumed(&'static self) {
        if !self.asking.swap(false, Ordering::Relaxed) {
            return;
        }
        if platform::allowed(Permission::Microphone) {
            self.listen();
        } else {
            self.view.notice("마이크 권한이 없어 받아쓰기를 시작할 수 없습니다");
        }
    }

    /// 음성 파일을 마이크 입력 대신 흘려보낸다. 시작했으면 true.
    pub fn play(&'static self, playback: Playback) -> bool {
        self.record(true, move || Ok(playback))
    }

    pub fn stop(&self) {
        if let Some(recording) = &*self.recording.lock().unwrap() {
            recording.stop.store(true, Ordering::Relaxed);
        }
    }

    fn record<S: AudioSource>(
        &'static self,
        replaying: bool,
        open: impl FnOnce() -> Result<S, String> + Send + 'static,
    ) -> bool {
        let mut current = self.recording.lock().unwrap();
        if self.engine.read().unwrap().is_none() {
            self.view.notice("모델이 준비되지 않았습니다");
            return false;
        }
        if current.as_ref().is_some_and(|recording| !recording.thread.is_finished()) {
            return false;
        }
        self.view.update(|s| (s.recording, s.replaying) = (true, replaying));
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = spawn("verbatim-audio", move || {
            if let Err(e) = self.dictate(open, &stopped) {
                error!("Verbatim", "audio input failed: {e}");
                self.view.notice(e);
            }
            self.view.update(|s| (s.recording, s.replaying) = (false, false));
        });
        *current = Some(Recording { stop, thread });
        true
    }

    /// 입력이 끝나거나 `stop`이 켜질 때까지 받아쓴다.
    fn dictate<S: AudioSource>(
        &self,
        open: impl FnOnce() -> Result<S, String>,
        stop: &AtomicBool,
    ) -> Result<(), String> {
        let mut source = open()?;
        let engine = self.engine.read().unwrap();
        let engine = engine.as_ref().ok_or("모델이 준비되지 않았습니다")?;
        let mut vad = engine.vad.lock().unwrap();
        let settings = || {
            let mut settings = self.view.settings();
            // 화면이 가려져 있으면 중간 결과를 볼 사람이 없다.
            settings.partials &= self.view.visible();
            settings
        };
        let first_id = self.next_segment.load(Ordering::Relaxed);
        let mut session =
            DictationSession::new(&mut vad, &engine.worker, &settings, first_id, |event| self.on_session(event));
        let mut listen = || {
            while !stop.load(Ordering::Relaxed) {
                match source.next()? {
                    Some(chunk) => session.feed(chunk)?,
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
            SessionEvent::Audio(meter) => self.view.meter(meter),
            SessionEvent::Started(id) => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
                self.view.add_segment(Segment { id, started_at: now.as_millis() as u64, ..Segment::default() });
            }
            SessionEvent::Closed { id, audio_ms } => self.view.edit_segment(id, |s| {
                s.state = SegmentState::Queued;
                s.audio_ms = audio_ms;
            }),
            SessionEvent::Discarded(id) => self.view.drop_segment(id),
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
                    result.text
                );
                self.view.edit_segment(id, |s| {
                    // 이미 확정된 구간의 늦은 중간 결과는 버린다.
                    if s.pending() {
                        // 말이 끝나지 않은 음성에도 모델이 마침표를 붙이므로 중간 결과에서는 뗀다.
                        s.text = result.text.trim_end_matches(['.', '。']).to_owned();
                    }
                });
            }
            AsrEvent::Final { id, result, pcm } => self.on_final(id, result, pcm),
        }
    }

    fn on_final(&self, id: i32, result: Transcript, pcm: Vec<f32>) {
        info!(
            "Verbatim",
            "segment #{id} status={} audio={:.2}s wall={:.2}s rtf={:.2} (mel {:.0}, enc {:.0}, dec {:.0} ms) text={}",
            result.status_code(),
            fmt::secs(result.audio_ms),
            fmt::secs(result.wall_ms),
            result.rtf(),
            result.mel_ms,
            result.encode_ms,
            result.decode_ms,
            result.text
        );
        let (state, note) = if !result.usable() {
            (SegmentState::Failed, Some(result.status_text()))
        } else if result.text.is_empty() {
            (SegmentState::Empty, None)
        } else {
            (SegmentState::Done, result.truncated().then_some("출력이 중간에 끊김"))
        };
        let done = state == SegmentState::Done;
        let settings = self.view.settings();
        let (engine, labeler) = (self.engine.read().unwrap(), self.labeler.read().unwrap());
        // 모델이 단어 타임스탬프를 내지 않았으면 정렬 모델에 맡긴다. 글은 지금 보여 주고 단어 시각은 나중에 채운다.
        let wants_words = done && settings.word_timestamps && result.words.is_empty();
        let aligner = engine.as_ref().and_then(|e| e.aligner.as_ref()).filter(|_| wants_words);
        // 글이 나온 구간만 화자 구분 모델에 넣는다. 전사는 구간 순서대로 끝나므로 넣는 순서도 말한 순서와 같다.
        let labeler = labeler.as_ref().filter(|_| done && settings.diarize);
        self.view.edit_segment(id, |s| {
            s.state = state;
            s.note = note.map(str::to_owned);
            s.text = result.text.clone();
            s.words = result.words;
            (s.audio_ms, s.wall_ms) = (result.audio_ms, result.wall_ms);
            (s.aligning, s.labeling) = (aligner.is_some(), labeler.is_some());
        });
        let memory_bytes = platform::rss_bytes();
        self.view.update(|s| {
            s.total_audio_ms += result.audio_ms;
            s.total_wall_ms += result.wall_ms;
            s.memory_bytes = memory_bytes;
        });
        if let Some(labeler) = labeler {
            labeler.submit(id, pcm.clone());
        }
        if let Some(aligner) = aligner {
            aligner.submit(id, pcm, settings.language, result.text);
        }
    }

    pub(super) fn on_words(&self, id: i32, words: Vec<Word>) {
        info!("Verbatim", "aligned #{id} words={}", words.len());
        self.view.edit_segment(id, |s| {
            s.words = words;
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
        self.view.edit_segment(id, |s| {
            s.speaker_unknown = turns.is_empty();
            s.turns = turns;
            s.labeling = false;
        });
    }

    /// 열려 있는 모델의 전사 스레드로 `run`을 실행한다. 모델이 없으면 `None`.
    pub fn with_worker<R>(&self, run: impl FnOnce(&AsrWorker) -> R) -> Option<R> {
        self.engine.read().unwrap().as_ref().map(|engine| run(&engine.worker))
    }

    /// 받아쓰기를 거치지 않고 바로 전사한다. 모델이 없으면 `None`.
    pub fn transcribe(&self, pcm: &[f32], options: &AsrOptions) -> Option<Transcript> {
        let engine = self.engine.read().unwrap();
        Some(engine.as_ref()?.asr.lock().unwrap().transcribe(pcm, options))
    }

    /// 화자 구분 모델이 열려 있는지 여부.
    pub fn labels_speakers(&self) -> bool {
        self.labeler.read().unwrap().is_some()
    }
}
