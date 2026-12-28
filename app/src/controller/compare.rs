//! 같은 말을 받은 음성 모델마다 받아써 견준다. 음성은 메모리에만 두고 모두 받아쓰면 버린다.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use verbatim_core::{
    audio::{CHUNK_SAMPLES, SAMPLE_RATE, level},
    catalog::{self, Model},
    compare::{Compare, Comparison, LONGEST, Stage},
    ipc::Level,
    settings::Settings,
    text,
};
use verbatim_engine::{
    asr::{Placement, Transcript},
    error, info,
    session::{DictationSession, Wishes},
    vad::Vad,
    worker::{AsrEvent, AsrWorker},
};

use super::{Asking, Controller, Job, session::now, spawn};
use crate::{
    audio::AudioSource,
    platform::{self, Microphone},
};

/// 전사가 끝났는지 보는 간격.
const GLANCE: Duration = Duration::from_millis(10);

/// 멈추라고 했으면 켜진다.
type Signal = Arc<AtomicBool>;

/// 듣고 있거나 받아쓰고 있는 견주기.
pub(super) struct Comparing {
    /// 그만 듣고 받아쓴다.
    done: Signal,
    /// 그만두고 버린다.
    canceled: Signal,
}

/// 견줄 음성.
pub(super) struct Heard {
    pcm: Vec<f32>,
    canceled: Signal,
}

impl Controller {
    pub(super) fn compare(&'static self, request: Compare) {
        match request {
            Compare::Listen => {
                if self.may_compare() {
                    self.ask_to_listen(Asking::Comparison);
                }
            }
            Compare::Done => {
                if let Some(comparing) = &*self.comparing.lock().unwrap() {
                    comparing.done.store(true, Ordering::SeqCst);
                }
            }
            Compare::Discard => self.stop_comparing(),
            Compare::Leave => {
                self.stop_comparing();
                self.view.update(|s| s.comparison = None);
                self.wake();
            }
        }
    }

    /// 견줄 음성 모델. 받은 것만 목록의 순서대로.
    fn comparable(&self) -> Vec<Model> {
        catalog::ALL.into_iter().filter(|&model| self.files.installed(model)).collect()
    }

    fn may_compare(&self) -> bool {
        let dictating = self.busy() || self.view.read(|s| s.recording || s.owes_words() || s.benchmarking);
        if dictating {
            self.view.notice("받아쓰기가 끝난 뒤에 견줄 수 있습니다");
        }
        !dictating && self.comparing.lock().unwrap().is_none() && self.comparable().len() > 1
    }

    /// `open`으로 연 입력을 듣는다. 시작했으면 `true`.
    pub fn compare_with<S: AudioSource>(
        &'static self,
        open: impl FnOnce() -> Result<S, String> + Send + 'static,
    ) -> bool {
        // 받아쓰기를 시작하는 쪽도 이 lock을 잡은 채로 견주기를 멈춘다.
        let _recording = self.recording.lock().unwrap();
        if !self.may_compare() {
            return false;
        }
        let (done, canceled) = (Signal::default(), Signal::default());
        *self.comparing.lock().unwrap() = Some(Comparing { done: done.clone(), canceled: canceled.clone() });
        let models = self.comparable();
        self.view.update(|s| s.comparison = Some(Comparison::new(now(), models)));
        self.yield_writer();
        spawn("verbatim-compare", move || {
            let heard = open().and_then(|source| self.hear(source, &done, &canceled));
            if canceled.load(Ordering::SeqCst) {
                return;
            }
            let problem = match heard {
                Ok(Some(pcm)) => {
                    self.view.update(|s| s.comparison.iter_mut().for_each(|comparison| comparison.listening = false));
                    return self.send(Job::Compare(Heard { pcm, canceled }));
                }
                Ok(None) => "들린 말이 없습니다".to_owned(),
                Err(e) => {
                    error!("Verbatim", "audio input failed: {e}");
                    e
                }
            };
            self.stop_comparing();
            self.view.notice(problem);
        });
        true
    }

    pub(super) fn compare_by_microphone(&'static self) {
        self.compare_with(Microphone::open);
    }

    /// 멈추라고 하거나 한도가 될 때까지 듣는다. 말소리가 없었으면 `None`.
    fn hear(
        &self,
        mut source: impl AudioSource,
        done: &AtomicBool,
        canceled: &AtomicBool,
    ) -> Result<Option<Vec<f32>>, String> {
        let (mut vad, threshold) = (Vad::new(), self.view.settings().vad_config().threshold);
        let (mut pcm, mut spoken) = (Vec::new(), false);
        while !done.load(Ordering::SeqCst) && !canceled.load(Ordering::SeqCst) && pcm.len() < LONGEST {
            let Some(chunk) = source.next(1)? else { break };
            let voice = vad.feed(&chunk)?.into_iter().any(|prob| prob >= threshold);
            spoken |= voice;
            self.view.level(Level { db: level::to_db(level::peak(&chunk)), voice });
            pcm.extend(chunk);
        }
        pcm.truncate(LONGEST);
        Ok(spoken.then_some(pcm))
    }

    /// 듣던 것이나 받아쓰던 것을 그만둔다. 기다리지 않는다. 다 받아쓴 글은 그대로 둔다.
    pub(super) fn stop_comparing(&self) {
        if let Some(comparing) = self.comparing.lock().unwrap().take() {
            comparing.canceled.store(true, Ordering::SeqCst);
            self.view.update(|s| s.comparison = None);
        }
    }

    /// 화면이 가려지면 마이크를 놓는다. 듣기를 마쳤으면 이어서 받아쓴다.
    pub(super) fn hide_comparison(&self) {
        if self.view.read(|s| s.comparison.as_ref().is_some_and(|comparison| comparison.listening)) {
            self.stop_comparing();
        }
    }

    /// 받은 음성 모델을 하나씩 열어 받아쓴다. 모델을 맡은 스레드에서 실행한다.
    ///
    /// 쓰던 모델은 닫고, 화면을 나가거나 받아쓰기를 시작할 때 다시 연다. 이어서 다시 말할 때마다 여닫지 않게 한다.
    pub(super) fn run_comparison(&'static self, heard: Heard) {
        let Heard { pcm, canceled } = heard;
        let recording = self.wait_to_swap();
        if canceled.load(Ordering::SeqCst) {
            return;
        }
        self.resting.store(false, Ordering::SeqCst);
        self.close_engine(recording);
        for model in self.comparable() {
            if canceled.load(Ordering::SeqCst) {
                break;
            }
            let show = |stage| {
                // 그만둔 뒤에 다시 듣기 시작했을 수 있다.
                self.view.update(|s| {
                    if !canceled.load(Ordering::SeqCst)
                        && let Some(comparison) = &mut s.comparison
                    {
                        comparison.set(model, stage);
                    }
                });
            };
            show(Stage::Running);
            show(self.take(model, &pcm, &canceled).unwrap_or_else(|e| {
                error!("Verbatim", "could not compare {}: {e}", model.id);
                Stage::Failed("모델을 열지 못함".to_owned())
            }));
        }
        drop(pcm);
        // 그만두는 쪽은 신호를 켠 뒤에 모델을 깨운다. 쉰다고 적은 뒤에 신호를 봐야 서로 놓치지 않는다.
        self.resting.store(true, Ordering::SeqCst);
        let mut comparing = self.comparing.lock().unwrap();
        if canceled.load(Ordering::SeqCst) {
            drop(comparing);
            self.wake();
        } else {
            *comparing = None;
        }
    }

    /// 모델 하나를 CPU로 열어 받아쓴다. 말을 나누고 사전으로 고치는 것은 보통의 받아쓰기와 같다.
    ///
    /// NPU로 열면 처음 쓰는 모델은 검증부터 해야 하고, 드라이버의 문제로 앱이 종료될 수 있다. 여는 시간까지 더하면 빠르지도 않다.
    fn take(&'static self, model: Model, pcm: &[f32], canceled: &AtomicBool) -> Result<Stage, String> {
        let settings = Settings { model, clean: false, word_timestamps: false, ..self.view.settings() };
        self.preload(model, false)?;
        let mut asr = self.open_asr(model, settings.threads, Placement::Cpu)?;
        let results = Arc::new(Mutex::new(Vec::<(i32, Transcript)>::new()));
        let (abort, sink) = (asr.abort(), results.clone());
        let worker = AsrWorker::new(
            move |pcm, options| asr.transcribe(pcm, options),
            abort,
            model.fixed_cost,
            move |event| {
                if let AsrEvent::Final { id, result, .. } = event {
                    sink.lock().unwrap().push((id, result));
                }
            },
        );
        let wishes = || Wishes { options: self.options(settings.clone(), false), partials: false };
        let mut vad = Vad::new();
        let mut session = DictationSession::new(&mut vad, &settings.vad_config(), &worker, &wishes, 0, |_| {});
        for chunk in pcm.chunks(CHUNK_SAMPLES) {
            session.feed(chunk)?;
        }
        session.finish();
        while !worker.is_idle() && !canceled.load(Ordering::SeqCst) {
            thread::sleep(GLANCE);
        }
        // 그만두었으면 남은 구간을 버리고 하던 전사를 멈춘다.
        drop(worker);
        let mut results = std::mem::take(&mut *results.lock().unwrap());
        results.sort_by_key(|&(id, _)| id);
        let wall_ms = results.iter().map(|(_, result)| result.wall_ms).sum();
        info!(
            "Verbatim",
            "compared {}: segments={} audio={:.2}s wall={wall_ms}ms rss={}MB",
            model.id,
            results.len(),
            pcm.len() as f64 / SAMPLE_RATE as f64,
            platform::rss_bytes() >> 20
        );
        if let Some(failure) = results.iter().find_map(|(_, result)| result.failure()) {
            return Ok(Stage::Failed(failure.to_owned()));
        }
        let texts: Vec<_> = results.into_iter().map(|(_, result)| self.correct(result.text, Vec::new()).0).collect();
        Ok(Stage::Done { text: text::join(texts.iter().map(String::as_str)), wall_ms })
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;
    use verbatim_core::sample::Sample;
    use verbatim_engine::samples;

    use super::*;
    use crate::{audio::Playback, platform::Dirs};

    #[test]
    fn it_listens_only_to_words_and_only_so_long() {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external) = (folder("files"), folder("external"));
        let dirs = Dirs { files, external, models: folder("models"), native_libs: folder("libs") };
        let controller = Controller::start(dirs, "1.0.0");
        let hear = |pcm: Vec<f32>, done: bool, canceled: bool| {
            let signals = (AtomicBool::new(done), AtomicBool::new(canceled));
            controller.hear(Playback::new(pcm, false), &signals.0, &signals.1).unwrap()
        };
        let said = samples::pcm(Sample::Ko26);
        let length = said.len();
        // 파일의 끝에 침묵 1초를 덧붙인다.
        assert_eq!(hear(said.clone(), false, false).unwrap().len(), length + SAMPLE_RATE);
        assert_eq!(hear([said.clone(), said.clone()].concat(), false, false).unwrap().len(), LONGEST);
        assert_eq!(hear(vec![0.0; 2 * SAMPLE_RATE], false, false), None);
        assert_eq!(hear(said.clone(), true, false), None);
        assert_eq!(hear(said, false, true), None);
        // 견줄 모델이 없으면 시작하지 않는다.
        assert!(!controller.compare_with(|| Ok(Playback::new(Vec::new(), false))));
    }
}
