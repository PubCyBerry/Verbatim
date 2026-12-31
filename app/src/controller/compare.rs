//! 같은 말을 받은 음성 모델마다 받아써 견준다. 음성은 메모리에만 두고 모두 받아쓰면 버린다.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::{CHUNK_SAMPLES, SAMPLE_RATE, level},
    catalog::{self, Model},
    compare::{Compare, Comparison, LONGEST, Stage},
    ipc::Level,
    record::Source,
    say,
    settings::Settings,
    state::Unheard,
    text,
    vad::{VadConfig, VadSegmenter},
};
use verbatim_engine::{
    asr::{Placement, Transcript, Unsaved},
    error, info,
    session::{DictationSession, Wishes},
    vad::Vad,
    worker::{AsrEvent, AsrWorker},
};

use super::{
    Asking, Controller, Job,
    recording::{CHECK, SLOW, TAIL, ZEROS_MOST},
    session::now,
    spawn,
    writer::SPARE_MEMORY,
};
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
    /// 화면이 가려져 있어도 듣는, 자동 시험이 시작한 것인지 여부.
    unseen: bool,
}

/// 견줄 음성.
pub(super) struct Heard {
    pcm: Vec<f32>,
    /// 화면에 보인 모델. 받아쓰는 순서대로다.
    models: Vec<Model>,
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

    /// 견줄 말을 듣고 있거나 받아쓰고 있는지 여부.
    pub(super) fn is_comparing(&self) -> bool {
        self.comparing.lock().unwrap().is_some()
    }

    /// 견줄 음성 모델. 받은 것만 목록의 순서대로.
    fn comparable(&self) -> Vec<Model> {
        catalog::ALL.into_iter().filter(|&model| self.files.installed(model)).collect()
    }

    fn may_compare(&self) -> bool {
        let dictating = self.busy() || self.view.read(|s| s.recording || s.owes_words() || s.benchmarking);
        if dictating {
            self.view.notice(say::app::compare_later());
        }
        !dictating && !self.is_comparing() && self.comparable().len() > 1
    }

    /// `open`으로 연 입력을 듣는다. 시작했으면 `true`. `unseen`이면 앱의 화면이 가려져 있어도 듣는다.
    pub fn compare_with<S: AudioSource>(
        &'static self,
        open: impl FnOnce() -> Result<S, String> + Send + 'static,
        unseen: bool,
    ) -> bool {
        // 받아쓰기를 시작하는 쪽도 이 lock을 잡은 채로 견주기를 멈춘다.
        let _recording = self.recording.lock().unwrap();
        if !self.may_compare() {
            return false;
        }
        let (done, canceled) = (Signal::default(), Signal::default());
        *self.comparing.lock().unwrap() = Some(Comparing { done: done.clone(), canceled: canceled.clone(), unseen });
        let models = self.comparable();
        let since = now();
        self.view.update(|s| s.comparison = Some(Comparison::new(since, models.iter().copied())));
        // 누르자마자 화면을 가렸으면 가리는 쪽은 멈출 것을 찾지 못했다. 가리는 쪽은 가려졌다고 적은 뒤에 찾으므로, 여기에서는 견주기를 적은
        // 뒤에 본다.
        if !unseen && !self.view.watches(Source::App) {
            self.stop_comparing();
            return false;
        }
        self.yield_writer();
        self.hush();
        let waiting = canceled.clone();
        spawn("verbatim-slow", move || {
            thread::sleep(SLOW);
            // 그대로면 바꾸지 않는다. 첫 소리가 들어왔으면 까닭이 없다.
            self.edit_comparison(&waiting, |comparison| {
                if comparison.unheard == Some(Unheard::Opening) {
                    comparison.unheard = Some(Unheard::Slow);
                }
            });
        });
        spawn("verbatim-compare", move || {
            let heard = open().and_then(|source| self.hear(source, &done, &canceled));
            if canceled.load(Ordering::SeqCst) {
                return;
            }
            let problem = match heard {
                Ok(Some(pcm)) => {
                    self.edit_comparison(&canceled, |comparison| {
                        (comparison.listening, comparison.unheard) = (false, None);
                    });
                    return self.send(Job::Compare(Heard { pcm, models, canceled }));
                }
                Ok(None) => say::app::heard_nothing().to_owned(),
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
        self.compare_with(Microphone::open, false);
    }

    /// 멈추라고 하거나 한도가 될 때까지 듣는다. 받아쓰기처럼 첫 소리가 들어온 뒤에 듣는 중으로 보이고, 말하는 중에 멈추면 말끝까지 듣는다.
    /// 말소리가 없었으면 `None`.
    fn hear(
        &self,
        mut source: impl AudioSource,
        done: &AtomicBool,
        canceled: &AtomicBool,
    ) -> Result<Option<Vec<f32>>, String> {
        let mut vad = Vad::new();
        let config = VadConfig { frame_samples: vad.frame_samples(), ..self.view.settings().vad_config() };
        let mut segmenter = VadSegmenter::new(&config);
        let (mut pcm, mut spoken) = (Vec::new(), false);
        // 첫 소리가 들어오기 전에 들어온 0의 수. 들어왔으면 `None`.
        let mut zeros = Some(0);
        let mut checked = Instant::now();
        // 멈췄을 때까지 들은 샘플의 수.
        let mut stopped = None;
        while !canceled.load(Ordering::SeqCst) && pcm.len() < LONGEST {
            if stopped.is_none() && done.load(Ordering::SeqCst) {
                stopped = Some(pcm.len());
                self.edit_comparison(canceled, |comparison| comparison.listening = false);
            }
            if stopped.is_some_and(|at| !segmenter.talking() || pcm.len() - at >= TAIL) {
                break;
            }
            if zeros.is_none() && checked.elapsed() >= CHECK {
                checked = Instant::now();
                let unheard = source.unheard();
                self.edit_comparison(canceled, |comparison| comparison.unheard = unheard);
            }
            let Some(chunk) = source.next(1)? else { break };
            if let Some(count) = &mut zeros {
                *count += chunk.len();
                if *count >= ZEROS_MOST || chunk.iter().any(|sample| *sample != 0.0) {
                    zeros = None;
                    self.edit_comparison(canceled, |comparison| (comparison.since, comparison.unheard) = (now(), None));
                }
            }
            for prob in vad.feed(&chunk)? {
                segmenter.accept(prob);
                spoken |= segmenter.in_speech();
            }
            self.view.level(Level { db: level::to_db(level::peak(&chunk)), voice: segmenter.in_speech() });
            pcm.extend(chunk);
        }
        pcm.truncate(LONGEST);
        Ok(spoken.then_some(pcm))
    }

    /// 그만두지 않았으면 화면의 견주기를 고친다. 그만둔 뒤에 새로 시작한 것을 고치지 않는다.
    fn edit_comparison(&self, canceled: &AtomicBool, edit: impl FnOnce(&mut Comparison)) {
        self.view.update(|s| {
            if !canceled.load(Ordering::SeqCst)
                && let Some(comparison) = &mut s.comparison
            {
                edit(comparison);
            }
        });
    }

    /// 듣던 것이나 받아쓰던 것을 그만둔다. 기다리지 않는다. 다 받아쓴 글은 그대로 둔다.
    pub(super) fn stop_comparing(&self) {
        if let Some(comparing) = self.comparing.lock().unwrap().take() {
            comparing.canceled.store(true, Ordering::SeqCst);
            self.view.update(|s| s.comparison = None);
        }
    }

    /// 자동 시험이 시작한 견주기만 그만둔다.
    pub fn leave_unseen_comparison(&'static self) {
        if self.comparing.lock().unwrap().as_ref().is_some_and(|comparing| comparing.unseen) {
            self.compare(Compare::Leave);
        }
    }

    /// 화면이 가려지면 마이크를 놓는다. 듣기를 마쳤으면 이어서 받아쓴다.
    pub(super) fn hide_comparison(&self) {
        if self.view.read(|s| s.comparison.as_ref().is_some_and(|comparison| comparison.listening)) {
            self.stop_comparing();
        }
    }

    /// 정해 둔 음성 모델을 하나씩 열어 받아쓴다. 모델을 맡은 스레드에서 실행한다.
    ///
    /// 쓰던 모델은 닫고, 화면을 나가거나 받아쓰기를 시작할 때 다시 연다. 이어서 다시 말할 때마다 여닫지 않게 한다.
    pub(super) fn run_comparison(&'static self, heard: Heard) {
        let Heard { pcm, models, canceled } = heard;
        let recording = self.wait_to_swap();
        if canceled.load(Ordering::SeqCst) {
            return;
        }
        self.resting.store(false, Ordering::SeqCst);
        self.close_engine(recording);
        // 큰 모델을 차례로 여는 동안 언어 모델까지 열려 있으면 메모리가 모자랄 수 있다.
        self.close_writer();
        for model in models {
            if canceled.load(Ordering::SeqCst) {
                break;
            }
            self.edit_comparison(&canceled, |comparison| comparison.set(model, Stage::Running));
            let (stage, unsaved) = self.take(model, &pcm, &canceled).unwrap_or_else(|e| {
                error!("Verbatim", "could not compare {}: {e}", model.id);
                (Stage::Failed(say::app::cannot_open().to_owned()), None)
            });
            self.edit_comparison(&canceled, |comparison| comparison.set(model, stage));
            // 다시 말할 때는 이 파일로 연다. 다음 모델과 함께 메모리에 있지 않도록 여기에서 저장한다.
            if let Some(unsaved) = unsaved.filter(|unsaved| self.may_save(unsaved)) {
                self.store(unsaved, || {});
            }
        }
        drop(pcm);
        // 그만두는 쪽은 신호를 켠 뒤에 모델을 깨운다. 쉰다고 적은 뒤에 신호를 봐야 서로 놓치지 않는다.
        self.resting.store(true, Ordering::SeqCst);
        let mut comparing = self.comparing.lock().unwrap();
        let canceled = canceled.load(Ordering::SeqCst);
        if !canceled {
            *comparing = None;
        }
        drop(comparing);
        // 그사이에 다른 앱에서 음성 키보드를 열었으면 말하기 전에 열어 둔다.
        if canceled || !self.view.watches(Source::App) && self.view.watches(Source::Keyboard) {
            self.wake();
        }
    }

    /// 모델 하나를 CPU로 열어 받아쓴다. 말을 나누고 사전으로 고치는 것은 보통의 받아쓰기와 같다.
    ///
    /// NPU로 열면 처음 쓰는 모델은 검증부터 해야 하고, 드라이버의 문제로 앱이 종료될 수 있다. 여는 시간까지 더하면 빠르지도 않다.
    ///
    /// 파일에 없는 가중치가 있으면 함께 돌려준다.
    fn take(
        &'static self,
        model: Model,
        pcm: &[f32],
        canceled: &AtomicBool,
    ) -> Result<(Stage, Option<Unsaved>), String> {
        let failed = |why: &str| Ok((Stage::Failed(why.to_owned()), None));
        // 듣는 사이에 지웠을 수 있다.
        if !self.files.installed(model) {
            return failed(say::app::deleted_model());
        }
        // 저장해 둔 가중치는 시스템이 모자랄 때 비울 수 있다.
        let needed = if self.is_stored(model) { 0 } else { model.size_bytes };
        let available = platform::available_memory();
        if available < needed + SPARE_MEMORY {
            info!("Verbatim", "no memory to compare {}: {}MB available", model.id, available >> 20);
            return failed(say::app::low_memory());
        }
        let settings = Settings { model, clean: false, word_timestamps: false, ..self.view.settings() };
        self.preload(model, false)?;
        if canceled.load(Ordering::SeqCst) {
            return failed(say::app::interrupted());
        }
        let asr = Arc::new(Mutex::new(self.open_asr(model, settings.threads, Placement::Cpu)?));
        let results = Arc::new(Mutex::new(Vec::<(i32, Transcript)>::new()));
        let (abort, sink, transcriber) = (asr.lock().unwrap().abort(), results.clone(), asr.clone());
        let worker = AsrWorker::new(
            move |pcm, options| transcriber.lock().unwrap().transcribe(pcm, options),
            abort,
            model.fixed_cost,
            move |event| {
                if let AsrEvent::Final { id, result, .. } = event {
                    sink.lock().unwrap().push((id, result));
                }
            },
        );
        let wishes = || Wishes { options: self.options(settings.clone(), false), partials: false, early: false };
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
        let unsaved = asr.lock().unwrap().unsaved();
        drop(asr);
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
            return Ok((Stage::Failed(failure.to_owned()), unsaved));
        }
        let texts: Vec<_> = results.into_iter().map(|(_, result)| self.correct(result.text, Vec::new()).0).collect();
        Ok((Stage::Done { text: text::join(texts.iter().map(String::as_str)), wall_ms }, unsaved))
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use tempfile::{TempDir, tempdir};
    use verbatim_core::sample::Sample;
    use verbatim_engine::samples;

    use super::*;
    use crate::{audio::Playback, platform::Dirs};

    fn controller() -> (&'static Controller, TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external) = (folder("files"), folder("external"));
        let dirs = Dirs { files, external, models: folder("models"), native_libs: folder("libs") };
        (Controller::start(dirs, "1.0.0"), dir)
    }

    /// 이만큼 들려준 뒤에 멈추라고 하는 입력.
    struct Until<'a> {
        source: Playback,
        left: usize,
        done: &'a AtomicBool,
        /// 조각을 낼 때마다 부른다.
        seen: &'a dyn Fn(),
    }

    impl AudioSource for Until<'_> {
        fn next(&mut self, chunks: usize) -> Result<Option<Vec<f32>>, String> {
            (self.seen)();
            let chunk = self.source.next(chunks)?;
            self.left = self.left.saturating_sub(chunk.as_ref().map_or(0, Vec::len));
            if self.left == 0 {
                self.done.store(true, Ordering::SeqCst);
            }
            Ok(chunk)
        }
    }

    #[test]
    fn it_listens_only_to_words_and_only_so_long() {
        let (controller, _dir) = controller();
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
        assert!(!controller.compare_with(|| Ok(Playback::new(Vec::new(), false)), true));
    }

    #[test]
    fn it_hears_the_end_of_the_word_that_was_being_said() {
        let (controller, _dir) = controller();
        let hear = |left: usize| {
            let (done, canceled) = (AtomicBool::new(false), AtomicBool::new(false));
            let source = Playback::new(samples::pcm(Sample::Ko10), false);
            let source = Until { source, left, done: &done, seen: &|| {} };
            controller.hear(source, &done, &canceled).unwrap().unwrap().len()
        };
        // 말은 1.75초부터 6.5초까지다. 읽던 조각까지는 늘 듣는다.
        let extra = |seconds: usize| hear(seconds * SAMPLE_RATE) - seconds * SAMPLE_RATE;
        assert!((TAIL..TAIL + 2 * CHUNK_SAMPLES).contains(&extra(4)), "{}", extra(4));
        assert!(extra(8) < CHUNK_SAMPLES, "{}", extra(8));
    }

    #[test]
    fn it_says_that_it_is_listening_once_there_is_a_sound() {
        let (controller, _dir) = controller();
        controller.view.update(|s| s.comparison = Some(Comparison::new(0, catalog::ALL)));
        let seen = Mutex::new(Vec::new());
        let see = || {
            let shown = controller.view.read(|s| s.comparison.clone()).unwrap();
            seen.lock().unwrap().push((shown.unheard, shown.since > 0));
        };
        let (done, canceled) = (AtomicBool::new(false), AtomicBool::new(false));
        let pcm = [vec![0.0; 2 * CHUNK_SAMPLES], vec![0.1; CHUNK_SAMPLES]].concat();
        let source = Until { source: Playback::new(pcm, false), left: usize::MAX, done: &done, seen: &see };
        controller.hear(source, &done, &canceled).unwrap();
        let seen = seen.into_inner().unwrap();
        assert_eq!(
            seen[..4],
            [(Some(Unheard::Opening), false); 3].into_iter().chain([(None, true)]).collect::<Vec<_>>()
        );
    }

    #[test]
    fn it_does_not_listen_behind_a_hidden_screen() {
        let (controller, dir) = controller();
        // 파일의 크기만 맞으면 받은 것으로 본다.
        for model in &catalog::ALL[..2] {
            let file = File::create(dir.path().join("models").join(model.file_name)).unwrap();
            file.set_len(model.size_bytes).unwrap();
        }
        let opened = Arc::new(AtomicBool::new(false));
        let open = || {
            let opened = opened.clone();
            move || {
                opened.store(true, Ordering::SeqCst);
                Ok(Playback::new(vec![0.0; SAMPLE_RATE], true))
            }
        };
        assert!(!controller.compare_with(open(), false));
        assert!(!opened.load(Ordering::SeqCst) && !controller.is_comparing());
        assert_eq!(controller.view.read(|s| s.comparison.clone()), None);

        // 자동 시험을 멈추면 시험이 시작한 것만 그만둔다.
        assert!(controller.compare_with(open(), true));
        controller.leave_unseen_comparison();
        assert!(!controller.is_comparing());

        // 보이면 듣고, 듣는 중에 가리면 멈춘다.
        controller.view.set_visible(true);
        assert!(controller.compare_with(open(), false));
        controller.leave_unseen_comparison();
        assert!(controller.is_comparing(), "the user started it");
        controller.set_visible(false);
        assert!(!controller.is_comparing());
        assert_eq!(controller.view.read(|s| s.comparison.clone()), None);
    }

    #[test]
    fn a_model_deleted_meanwhile_does_not_keep_it_running() {
        let (controller, _dir) = controller();
        controller.settle();
        let models = catalog::ALL[..2].to_vec();
        let canceled = Signal::default();
        *controller.comparing.lock().unwrap() =
            Some(Comparing { done: Signal::default(), canceled: canceled.clone(), unseen: false });
        let shown = Comparison { listening: false, ..Comparison::new(0, models.iter().copied()) };
        controller.view.update(|s| s.comparison = Some(shown));
        controller.send(Job::Compare(Heard { pcm: vec![0.0; SAMPLE_RATE], models, canceled }));
        controller.settle();
        let shown = controller.view.read(|s| s.comparison.clone()).unwrap();
        assert!(shown.finished() && !controller.is_comparing());
        assert!(shown.takes.iter().all(|take| take.stage == Stage::Failed("지운 모델".to_owned())), "{shown:?}");
    }
}
