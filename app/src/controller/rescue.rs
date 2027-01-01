//! 전사한 구간을 확정하기 전에 한 번 더 듣는 것. 글이 나오지 않은 말을 다른 모델로 받아쓰고, 한글로 적힌 영어를 찾는다.

use std::{
    cell::Cell,
    sync::{Mutex, MutexGuard, mpsc},
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::SAMPLE_RATE,
    catalog::{self, Model},
    speaker::Word,
};
use verbatim_engine::{
    asr::{Abort, Asr, AsrOptions, Placement, Transcript, may_have_english},
    error, info,
};

use super::{Controller, engine::millis};
use crate::platform;

/// 다른 앱이 쓸 수 있는 메모리가 이보다 적으면 열지 않는다. 가중치는 파일에서 읽은 것이라 시스템이 비울 수 있지만, 비우면 다시 읽느라 느려진다.
pub(super) const ROOM_TO_OPEN: u64 = 1 << 30;

/// 다시 받아쓰는 데 이만큼에 음성 길이의 절반을 더한 시간이 걸리면 그만둔다. 메모리에서 빠진 가중치를 되풀이해 읽고 있는 것이다.
const PATIENCE: Duration = Duration::from_secs(6);

/// 말소리가 있었는데 글이 나오지 않았을 때 다시 받아쓰는 모델. 받아 두었으면 쓴다. 저장한 가중치로 0.1초 안에 열린다
/// (docs/benchmarks/2026-12-24-s25-packed-weights.md).
const RESCUER: Model = catalog::DEFAULT;

/// 한글로 적힌 영어를 찾는 데 이만큼에 음성 길이의 4분의 1을 더한 시간이 걸리면 그만두고 바꾸지 않은 글을 쓴다. PC의 CPU에서 가장 오래 걸린
/// 것은 1.3초였다.
const ENGLISH_PATIENCE: Duration = Duration::from_secs(3);

/// 다시 받아쓸 때 앞에 한 말까지 합쳐 함께 듣는 샘플 수.
const JOINED: usize = 5 * SAMPLE_RATE;

/// 음성을 글로 바꾸는 것. 시험에서는 모델 없이 순서만 본다.
pub(super) trait Transcriber {
    fn transcribe(&mut self, pcm: &[f32], options: &AsrOptions) -> Transcript;
    fn find_english(&mut self, pcm: &[f32], said: &mut Transcript, options: &AsrOptions);
    fn on_npu(&self) -> bool;
    fn on_gpu(&self) -> bool;
    fn set_threads(&mut self, threads: usize);
    fn obey(&mut self, abort: &Abort);
    fn align(&mut self, pcm: &[f32], language: Option<&str>, text: &str) -> Vec<Word>;
}

impl Transcriber for Asr {
    fn find_english(&mut self, pcm: &[f32], said: &mut Transcript, options: &AsrOptions) {
        Asr::find_english(self, pcm, said, options);
    }

    fn transcribe(&mut self, pcm: &[f32], options: &AsrOptions) -> Transcript {
        self.transcribe(pcm, options)
    }

    fn on_npu(&self) -> bool {
        self.on_npu()
    }

    fn on_gpu(&self) -> bool {
        self.on_gpu()
    }

    fn set_threads(&mut self, threads: usize) {
        self.set_threads(threads);
    }

    fn obey(&mut self, abort: &Abort) {
        self.obey(abort);
    }

    fn align(&mut self, pcm: &[f32], language: Option<&str>, text: &str) -> Vec<Word> {
        self.align(pcm, language, text)
    }
}

/// 한 번 쓰려고 연 [`RESCUER`]. 버리면 닫힌다.
struct Opened {
    asr: Mutex<Asr>,
    /// 모델 두 개를 함께 열지 않게 쥐고 있는 것. 모델보다 나중에 버린다.
    _one: MutexGuard<'static, ()>,
}

impl Controller {
    /// 한 구간을 받아쓰려고 연 모델이 닫힐 때까지 기다린다. 큰 모델을 열거나 파일을 지우기 전에 부른다.
    pub(super) fn finish_rescue(&self) {
        drop(self.rescuing.lock().unwrap());
    }

    /// 전사 모델을 둔 채 [`RESCUER`]를 CPU로 연다. 다른 일이 모델을 열어 쓰고 있거나 메모리가 모자라면 기다리지 않고 `None`을 돌려준다.
    fn open_rescuer(&'static self) -> Option<Opened> {
        let _one = self.rescuing.try_lock().ok()?;
        // 녹음을 다시 받아쓰려고 고른 모델이 열려 있으면 모델 세 개가 함께 메모리에 놓인다.
        if self.holds_chosen() {
            return None;
        }
        let started = Instant::now();
        let saved = self.is_stored(RESCUER);
        let available = platform::available_memory();
        // 가중치를 처음 다시 놓을 때는 모두 메모리에 만든다.
        if available < if saved { 0 } else { RESCUER.size_bytes } + ROOM_TO_OPEN {
            info!("Verbatim", "no memory to write a silent segment again: available={}MB", available >> 20);
            return None;
        }
        let threads = self.view.settings().threads;
        match self.preload(RESCUER, false).and_then(|()| self.open_asr(RESCUER, threads, Placement::Cpu)) {
            Ok(asr) => {
                info!("Verbatim", "opened {} for a silent segment in {}ms, saved={saved}", RESCUER.id, millis(started));
                Some(Opened { asr: Mutex::new(asr), _one })
            }
            Err(e) => {
                error!("Verbatim", "could not open {} for a silent segment: {e}", RESCUER.id);
                None
            }
        }
    }

    /// 전사 스레드가 끝난 구간의 글을 얻은 뒤에 부른다. 말소리에서 글이 나오지 않았으면 [`RESCUER`]로 다시 받아쓰고, 한글로 적힌 영어를 찾는다.
    /// `begin`은 [`AsrWorker::rewriting`]의 것이다.
    ///
    /// [`AsrWorker::rewriting`]: verbatim_engine::worker::AsrWorker::rewriting
    pub(super) fn rewrite_segment(
        &'static self,
        first: &Mutex<Asr>,
        abort: &Abort,
        said: Transcript,
        pcm: &[f32],
        options: &AsrOptions,
        begin: &dyn Fn(&Transcript) -> bool,
    ) -> Transcript {
        // 처음 글은 한 번만 알린다.
        let begun = Cell::new(None);
        let begin = |said: &Transcript| {
            let begun_now = begun.get().unwrap_or_else(|| begin(said));
            begun.set(Some(begun_now));
            begun_now
        };
        let (mut result, rescuer) = if said.unwritten && self.files.installed(RESCUER) && begin(&said) {
            self.rescue(first, abort, said, pcm, options)
        } else {
            (said, None)
        };
        let wanted = result.model.is_some_and(|model| model.hangul_english);
        if !wanted || !may_have_english(pcm, &result, options) || !begin(&result) || abort.is_set() {
            return result;
        }
        let writer = rescuer.as_ref().map_or(first, |rescuer| &rescuer.asr);
        find_english(writer, abort, pcm, &mut result, options, ENGLISH_PATIENCE);
        result
    }

    /// 글이 나오지 않은 `said`를 [`RESCUER`]로 다시 받아쓴다. 그 글을 썼으면 그 모델도 돌려준다.
    fn rescue(
        &'static self,
        first: &Mutex<Asr>,
        abort: &Abort,
        said: Transcript,
        pcm: &[f32],
        options: &AsrOptions,
    ) -> (Transcript, Option<Opened>) {
        let Some(rescuer) = self.open_rescuer() else { return (said, None) };
        let options = self.with_corrected(options, true);
        let result = rewrite(said, first, &rescuer.asr, abort, pcm, &options, PATIENCE);
        // 저장해 두면 다음에는 바로 열린다. 저장하는 동안에는 가중치가 메모리에 남는다.
        if let Some(unsaved) = rescuer.asr.lock().unwrap().unsaved() {
            self.save(unsaved, || {});
        }
        let used = result.model == Some(RESCUER);
        (result, used.then_some(rescuer))
    }
}

/// 글이 나오지 않은 `said`를 `rescuer`로 다시 받아쓴다. `patience`에 음성 길이의 절반을 더한 시간이 지나면 그만둔다.
fn rewrite(
    said: Transcript,
    first: &Mutex<impl Transcriber>,
    rescuer: &Mutex<impl Transcriber>,
    abort: &Abort,
    pcm: &[f32],
    options: &AsrOptions,
    patience: Duration,
) -> Transcript {
    let started = Instant::now();
    // 한 언어만 받아쓰는 모델이 놓친 말은 그 언어로 한 말로 본다. 뚜렷하게 다른 언어로 한 말은 `rescuer`가 그 언어로 적는다.
    let language = said.language.clone().or_else(|| options.language.clone());
    let asked = AsrOptions { language: language.clone(), split: false, affordable: JOINED, ..options.clone() };
    let limit = patience + Duration::from_millis(said.audio_ms / 2);
    let (mut again, slow) = {
        let mut rescuer = rescuer.lock().unwrap();
        // 전사 모델을 다시 열면 멈추는 신호도 새것이 된다.
        rescuer.obey(abort);
        within(limit, abort, || rescuer.transcribe(pcm, &asked))
    };
    if options.words && again.usable() && !again.text.is_empty() && again.words.is_empty() {
        // 단어의 시각을 내지 못하는 모델의 글이면 전사 모델이 맞춘다. 그것도 못하면 정렬 모델이 나중에 채운다.
        again.words = first.lock().unwrap().align(pcm, language.as_deref(), &again.text);
    }
    again.model = Some(RESCUER);
    let (first_ms, second_ms, status) = (said.wall_ms, again.wall_ms, again.status());
    let (result, used) = said.rewritten(again, millis(started));
    info!(
        "Verbatim",
        "silent segment written again: audio={}ms first={first_ms}ms second={second_ms}ms status={status} used={used} \
         slow={slow}",
        result.audio_ms
    );
    result
}

/// `said`에서 바꿀 영어를 찾는다. 너무 오래 걸리면 그만두고 바꾸지 않는다.
fn find_english(
    writer: &Mutex<impl Transcriber>,
    abort: &Abort,
    pcm: &[f32],
    said: &mut Transcript,
    options: &AsrOptions,
    patience: Duration,
) {
    let limit = patience + Duration::from_millis(said.audio_ms / 4);
    let mut writer = writer.lock().unwrap();
    let ((), slow) = within(limit, abort, || writer.find_english(pcm, said, options));
    if slow {
        info!("Verbatim", "listening in English took too long: audio={}ms", said.audio_ms);
        said.swaps.clear();
    }
}

/// `run`이 `limit` 안에 끝나지 않으면 `abort`를 켜서 그만두게 한다. 그랬는지 여부도 돌려준다.
fn within<T>(limit: Duration, abort: &Abort, run: impl FnOnce() -> T) -> (T, bool) {
    let (done, waiting) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let watch = scope.spawn(move || {
            let slow = waiting.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout);
            if slow {
                abort.set(true);
            }
            slow
        });
        let result = run();
        drop(done);
        (result, watch.join().expect("the watch only waits"))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;
    use verbatim_core::{
        check::DeviceCheck,
        device::Device,
        english::Swap,
        settings::Change,
        state::{self, Ready, WordSource},
    };

    use super::*;
    use crate::platform::Dirs;

    /// 정한 답을 내는 가짜 모델. `asked`에 받은 언어와 나눠 받아쓸지 여부를 적는다.
    struct Fake {
        answer: Transcript,
        npu: bool,
        gpu: bool,
        /// 멈추라고 할 때까지 끝내지 않는지 여부.
        stuck: bool,
        abort: Abort,
        asked: Vec<(Option<String>, bool)>,
        aligned: Vec<String>,
        threads: Option<usize>,
    }

    fn fake(text: &str, npu: bool) -> Fake {
        let answer = Transcript::written(text, 2_000, 100);
        let (abort, asked, aligned) = (Abort::default(), Vec::new(), Vec::new());
        Fake { answer, npu, gpu: false, stuck: false, abort, asked, aligned, threads: None }
    }

    impl Transcriber for Fake {
        fn transcribe(&mut self, _: &[f32], options: &AsrOptions) -> Transcript {
            self.asked.push((options.language.clone(), options.split));
            while self.stuck && !self.abort.is_set() {
                thread::sleep(Duration::from_millis(1));
            }
            self.answer.clone()
        }

        fn find_english(&mut self, _: &[f32], said: &mut Transcript, _: &AsrOptions) {
            while self.stuck && !self.abort.is_set() {
                thread::sleep(Duration::from_millis(1));
            }
            said.swaps = self.answer.swaps.clone();
        }

        fn on_npu(&self) -> bool {
            self.npu
        }

        fn on_gpu(&self) -> bool {
            self.gpu
        }

        fn set_threads(&mut self, threads: usize) {
            self.threads = Some(threads);
        }

        fn obey(&mut self, abort: &Abort) {
            self.abort = abort.clone();
        }

        fn align(&mut self, _: &[f32], _: Option<&str>, text: &str) -> Vec<Word> {
            self.aligned.push(text.to_owned());
            vec![Word { text: text.to_owned(), start_ms: 0, end_ms: 1 }]
        }
    }

    fn controller() -> (&'static Controller, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let dirs = Dirs {
            files: folder("files"),
            external: folder("external"),
            models: folder("models"),
            native_libs: folder("libs"),
        };
        fs::create_dir_all(&dirs.models).unwrap();
        let controller = Controller::start(dirs, "1.0.0");
        controller.settle();
        (controller, dir)
    }

    /// 전사하고 다시 받아쓴다. 앱과 같은 순서다.
    fn finish(controller: &Controller, first: Fake, second: Fake, options: &AsrOptions) -> (Transcript, Fake, Fake) {
        let (first, second, abort) = (Mutex::new(first), Mutex::new(second), Abort::default());
        let said = controller.run_asr(&first, &[0.0; 32_000], options);
        let result = rewrite(said, &first, &second, &abort, &[0.0; 32_000], options, PATIENCE);
        (result, first.into_inner().unwrap(), second.into_inner().unwrap())
    }

    #[test]
    fn a_rescuer_on_the_cpu_does_not_take_the_npu_from_the_first() {
        let (controller, _dir) = controller();
        let model = catalog::DEFAULT;
        controller.prefs.save_check(model.id, DeviceCheck::default());
        controller.view.update(|s| {
            s.settings.threads = 6;
            s.engine = state::Engine::Ready(Ready {
                model,
                description: String::new(),
                device: Device::Npu,
                load_ms: 1,
                threads: 4,
                supports_style: true,
                words: WordSource::Model,
            });
        });
        let device = || controller.view.read(|s| s.ready().unwrap().device);
        let passed = || controller.prefs.check(model).is_some_and(|check| check.passed());

        let (result, first, _) =
            finish(controller, fake("뚫리나", true), fake("들리나", false), &AsrOptions::default());
        assert_eq!((result.text.as_str(), device(), passed()), ("들리나", Device::Npu, true));
        assert_eq!(first.threads, None);
        // 전사 모델이 정말 NPU를 잃으면 전처럼 CPU로 바꾼다.
        let (_, first, _) = finish(controller, fake("뚫리나", false), fake("들리나", false), &AsrOptions::default());
        assert_eq!((device(), passed(), first.threads), (Device::Cpu, false, Some(6)));
    }

    #[test]
    fn a_model_that_lost_its_gpu_is_opened_again() {
        let (controller, _dir) = controller();
        let model = catalog::DEFAULT;
        let gpu = controller.use_gpu(model, 6);
        // 두 번째 모델은 늘 CPU에 있다.
        let on_gpu = || Fake { gpu: true, ..fake("뚫리나", false) };
        let (_, first, _) = finish(controller, on_gpu(), fake("들리나", false), &AsrOptions::default());
        assert_eq!((first.threads, controller.knows_gpu(model, &gpu)), (None, true));
        let (result, first, _) =
            finish(controller, fake("뚫리나", false), fake("들리나", false), &AsrOptions::default());
        // 하던 말의 글은 그대로 나온다.
        assert_eq!((result.text.as_str(), first.threads), ("들리나", Some(6)));
        assert!(!controller.knows_gpu(model, &gpu), "it is checked again");
        // 기기에 모델이 없는 시험이라, 다시 열면 열려 있던 것이 없어진다.
        controller.settle_unless(|| false);
        assert!(controller.view.read(|s| s.ready().is_none()));
    }

    #[test]
    fn the_language_the_first_model_heard_is_handed_over() {
        let (controller, _dir) = controller();
        let mut first = fake("hello", true);
        first.answer.language = Some("en".to_owned());
        let options = AsrOptions { split: true, ..AsrOptions::default() };
        let (result, first, second) = finish(controller, first, fake("Hello.", false), &options);
        assert_eq!(first.asked, [(None, true)]);
        assert_eq!(second.asked, [(Some("en".to_owned()), false)]);
        assert_eq!((result.text.as_str(), result.language.as_deref()), ("Hello.", Some("en")));
        // 처음 모델이 언어를 모르면 정해 둔 언어로 듣는다.
        let options = AsrOptions { language: Some("ko".to_owned()), ..AsrOptions::default() };
        let (.., second) = finish(controller, fake("글", true), fake("글", false), &options);
        assert_eq!(second.asked, [(Some("ko".to_owned()), false)]);
    }

    #[test]
    fn words_of_the_new_text_are_found_by_the_first_model() {
        let (controller, _dir) = controller();
        let options = AsrOptions { words: true, ..AsrOptions::default() };
        let (result, first, _) = finish(controller, fake("뚫리나", true), fake("들리나", false), &options);
        assert_eq!((first.aligned, result.words[0].text.as_str()), (vec!["들리나".to_owned()], "들리나"));
        // 스스로 내는 모델이면 그것을 쓰고, 필요하지 않으면 구하지 않는다.
        let mut second = fake("들리나", false);
        second.answer.words = vec![Word { text: "들리나".to_owned(), start_ms: 5, end_ms: 9 }];
        let (result, first, _) = finish(controller, fake("뚫리나", true), second, &options);
        assert_eq!((first.aligned.len(), result.words[0].start_ms), (0, 5));
        let (result, first, _) =
            finish(controller, fake("뚫리나", true), fake("들리나", false), &AsrOptions::default());
        assert!(first.aligned.is_empty() && result.words.is_empty());
    }

    #[test]
    fn a_model_that_takes_too_long_is_stopped_and_the_first_text_stays() {
        let slow = Fake { stuck: true, ..fake("늦은 글", false) };
        let (first, second, abort) = (Mutex::new(fake("먼저 글", true)), Mutex::new(slow), Abort::default());
        let said = Transcript::written("먼저 글", 20, 5);
        // 멈춘 전사는 글을 쓸 수 없는 결과를 낸다. 가짜 모델은 답을 내므로 멈췄는지만 본다.
        let options = AsrOptions::default();
        rewrite(said, &first, &second, &abort, &[0.0; 320], &options, Duration::from_millis(20));
        assert!(abort.is_set());
        // 제때 끝나면 멈추는 신호를 켜지 않는다.
        let abort = Abort::default();
        assert_eq!(within(Duration::from_secs(60), &abort, || 7), (7, false));
        assert!(!abort.is_set());
    }

    #[test]
    fn listening_in_english_for_too_long_changes_nothing() {
        for stuck in [false, true] {
            let abort = Abort::default();
            let mut writer = Fake { stuck, abort: abort.clone(), ..fake("", false) };
            writer.answer.swaps = vec![Swap { words: 0..1, text: "customer".to_owned() }];
            let mut said = Transcript::written("커스터머", 20, 5);
            let patience = if stuck { Duration::from_millis(20) } else { Duration::from_secs(60) };
            find_english(&Mutex::new(writer), &abort, &[0.0; 320], &mut said, &AsrOptions::default(), patience);
            assert_eq!((said.text.as_str(), said.swaps.is_empty(), abort.is_set()), ("커스터머", stuck, stuck));
        }
    }

    #[test]
    fn two_models_are_not_opened_together() {
        let (controller, _dir) = controller();
        let one = controller.rescuing.lock().unwrap();
        // 말한 사람을 기다리게 하지 않는다.
        assert!(controller.open_rescuer().is_none());
        // 지우거나 다른 모델을 열려면 닫힐 때까지 기다린다.
        let waiting = thread::spawn(|| controller.finish_rescue());
        thread::sleep(Duration::from_millis(50));
        assert!(!waiting.is_finished());
        drop(one);
        waiting.join().unwrap();
    }

    /// 말소리에서 글이 나오지 않은 구간.
    fn unwritten() -> Transcript {
        let mut said = Transcript::written("", 2_000, 100);
        said.unwritten = true;
        said
    }

    /// 고르지 않은 모델은 받아 두었을 때만 연다.
    #[test]
    #[ignore = "needs model files"]
    fn speech_without_a_text_is_written_again_only_with_a_model_at_hand() {
        let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../models");
        let (controller, _dir) = controller();
        let put = |model: Model| fs::copy(models.join(model.file_name), controller.files.path(model)).unwrap();
        let tiny = Model::by_id("tinyasr-ko").unwrap();
        put(tiny);
        controller.view.update(|s| controller.refresh_models(s));
        controller.change([Change::Threads(4), Change::Model(tiny)]);
        controller.reload();
        controller.settle();
        let pcm = verbatim_engine::samples::pcm(verbatim_core::sample::Sample::Ko10);
        let options = AsrOptions { language: Some("ko".to_owned()), clean: true, ..AsrOptions::default() };
        let run = |said: Transcript, begins: bool| {
            let engine = controller.engine.read().unwrap();
            let asked = std::cell::Cell::new(0);
            let begin = |_: &Transcript| {
                asked.set(asked.get() + 1);
                begins
            };
            let engine = engine.as_ref().expect("the first model is open");
            let result = controller.rewrite_segment(&engine.asr, &Abort::default(), said, &pcm, &options, &begin);
            (result, asked.get())
        };
        let (result, asked) = run(unwritten(), true);
        assert_eq!((result.text.as_str(), asked), ("", 0));

        put(RESCUER);
        // 그사이에 새 말이 시작됐으면 열지 않는다.
        assert_eq!(run(unwritten(), false).0.text, "");
        // 글이 비었어도 말소리가 없었으면 그대로 둔다.
        let (silent, asked) = run(Transcript::written("", 2_000, 100), true);
        assert_eq!((silent.text.as_str(), asked), ("", 0));
        for _ in 0..2 {
            let (result, asked) = run(unwritten(), true);
            println!("{}ms, of which {}ms again: {}", result.wall_ms, result.retry_ms, result.text);
            assert!(asked == 1 && result.text.contains("콘서트") && result.model == Some(RESCUER));
            assert!(controller.rescuing.try_lock().is_ok(), "the model is closed");
            controller.settle();
        }
    }
}
