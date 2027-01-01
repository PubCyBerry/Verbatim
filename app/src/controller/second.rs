//! 말이 끝난 구간을 다른 전사 모델로 다시 받아써 확정한다.
//!
//! 말하는 동안에는 빠른 모델로 보여 주고, 확정할 때만 느리지만 덜 틀리는 모델을 쓴다. 이 모델이 없어도 받아쓰기는 되므로, 열지 못했거나
//! 메모리가 모자라면 기다리지 않고 처음 글로 확정한다.

use std::{
    cell::Cell,
    sync::{Mutex, MutexGuard, atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::SAMPLE_RATE,
    catalog::{self, Model},
    partial::Cost,
    speaker::Word,
    state::{self, State},
};
use verbatim_engine::{
    asr::{Abort, Asr, AsrOptions, Placement, Transcript, may_have_english},
    error, info,
};

use super::{Controller, engine::millis, session::Owner, spawn};
use crate::platform;

/// 다른 앱이 쓸 수 있는 메모리가 이보다 적으면 열지 않는다. 가중치는 파일에서 읽은 것이라 시스템이 비울 수 있지만, 비우면 다시 읽느라 느려진다.
pub(super) const ROOM_TO_OPEN: u64 = 1 << 30;

/// 다시 받아쓰는 데 이만큼에 음성 길이의 절반을 더한 시간이 걸리면 그만두고 닫는다. 메모리에서 빠진 가중치를 되풀이해 읽고 있는 것이다.
const PATIENCE: Duration = Duration::from_secs(6);

/// 말소리가 있었는데 글이 나오지 않았을 때 다시 받아쓰는 모델. 고르지 않았어도 받아 두었으면 쓴다. 저장한 가중치로 0.1초 안에 열린다
/// (docs/benchmarks/2026-12-24-s25-packed-weights.md).
const RESCUER: Model = catalog::DEFAULT;

/// 한글로 적힌 영어를 찾는 데 이만큼에 음성 길이의 4분의 1을 더한 시간이 걸리면 그만두고 바꾸지 않은 글을 쓴다. PC의 CPU에서 가장 오래 걸린
/// 것은 1.3초였다.
const ENGLISH_PATIENCE: Duration = Duration::from_secs(3);

/// 다시 받아쓰는 모델의 속도를 재기 전에, 앞에 한 말까지 합쳐 함께 듣는 길이.
const FIRST_JOINED_MS: u64 = 5_000;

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

/// 말이 끝난 구간을 다시 받아쓰는 모델은 쓸 때마다 열고 다 쓰면 닫는다. 저장한 가중치로 열면 오래 걸리지 않고, 열어 두는 동안 차지할 메모리를 다른
/// 앱과 언어 모델이 쓸 수 있다.
#[derive(Default)]
pub(super) struct Second {
    /// 큰 모델 두 개가 함께 메모리에 놓이지 않게, 열어 쓰는 동안 잡는다. 안에는 마지막으로 쓴 모델이 전사하는 데 걸린 시간이 있다. 앞에 한 말을 얼마나
    /// 함께 들을지 정하는 데 쓴다.
    one: Mutex<Option<(Model, Cost)>>,
}

impl Second {
    pub fn is_broken(&self) -> bool {
        self.one.is_poisoned()
    }
}

/// 한 번 쓰려고 연 모델. 버리면 닫힌다.
pub(super) struct Opened {
    pub model: Model,
    /// `cost`보다 먼저 버려야, 닫힌 뒤에 다른 모델을 열 수 있다.
    pub asr: Mutex<Asr>,
    cost: MutexGuard<'static, Option<(Model, Cost)>>,
}

impl Controller {
    /// 설정이 바뀌었거나 전사 모델을 열었을 때 부른다. 다시 받아쓸 모델의 가중치를 저장해 둔 것이 없으면 뒤에서 만든다. 처음 만들 때는 몇 초가
    /// 걸려, 말이 끝난 뒤에 하면 글이 늦는다.
    pub(super) fn sync_second(&'static self) {
        let model = self.view.read(|s| s.second_model());
        self.show_second(if model.is_some() { state::Second::Ready } else { state::Second::Closed });
        let Some(model) = model.filter(|&model| !self.is_stored(model)) else { return };
        spawn("verbatim-second", move || {
            let _one = self.second.one.lock().unwrap();
            // 기다리는 사이에 설정을 바꿨거나 다른 곳에서 만들었을 수 있다.
            if self.view.read(|s| s.second_model()) != Some(model) || self.is_stored(model) || self.holds_chosen() {
                return;
            }
            match self.open_beside(model).map(|asr| asr.and_then(|asr| asr.unsaved())) {
                Ok(Some(unsaved)) if self.may_save(&unsaved) => self.store(unsaved, || {}),
                Ok(_) => {}
                Err(e) => {
                    error!("Verbatim", "could not open the second model: model={} {e}", model.id);
                    self.show_second(state::Second::Failed);
                }
            }
        });
    }

    /// 다시 받아쓰려고 연 모델이 닫힐 때까지 기다린다. 큰 모델을 열거나 파일을 지우기 전에 부른다.
    pub(super) fn finish_second(&self) {
        drop(self.second.one.lock().unwrap());
    }

    fn show_second(&self, second: state::Second) {
        self.view.update(|s| s.second = second);
    }

    /// 전사 모델을 둔 채 `model`을 CPU로 연다. 메모리가 모자라면 `None`.
    fn open_beside(&'static self, model: Model) -> Result<Option<Asr>, String> {
        let started = Instant::now();
        let saved = self.is_stored(model);
        let available = platform::available_memory();
        // 가중치를 처음 다시 놓을 때는 모두 메모리에 만든다.
        if available < if saved { 0 } else { model.size_bytes } + ROOM_TO_OPEN {
            info!("Verbatim", "no memory for the second model: model={} available={}MB", model.id, available >> 20);
            return Ok(None);
        }
        let threads = self.view.settings().threads;
        let asr = self.preload(model, false).and_then(|()| self.open_asr(model, threads, Placement::Cpu))?;
        info!(
            "Verbatim",
            "second model opened: model={} load={}ms saved={saved} available={}MB",
            model.id,
            millis(started),
            available >> 20
        );
        Ok(Some(asr))
    }

    /// `model`을 한 번 쓰려고 연다. 다른 일이 모델을 열어 쓰고 있거나 메모리가 모자라면 기다리지 않고 `None`을 돌려준다.
    pub(super) fn open_second(&'static self, model: Model) -> Option<Opened> {
        let cost = self.second.one.try_lock().ok()?;
        // 녹음을 다시 받아쓰려고 고른 모델이 열려 있으면 큰 모델 세 개가 함께 메모리에 놓인다.
        if !self.files.installed(model) || self.holds_chosen() {
            return None;
        }
        let chosen = self.view.read(|s| s.second_model()) == Some(model);
        let opened = self.open_beside(model).unwrap_or_else(|e| {
            error!("Verbatim", "could not open the second model: model={} {e}", model.id);
            if chosen {
                self.show_second(state::Second::Failed);
            }
            None
        });
        if chosen && self.view.read(|s| s.second != state::Second::Failed) {
            self.show_second(if opened.is_some() { state::Second::Ready } else { state::Second::Short });
        }
        opened.map(|asr| Opened { model, asr: Mutex::new(asr), cost })
    }

    /// 다시 받아쓸 모델. 너무 오래 걸렸거나 열지 못했으면, 설정을 바꾸거나 전사 모델을 다시 열 때까지 쓰지 않는다.
    pub(super) fn usable_second(&self) -> Option<Model> {
        let given_up = |s: &State| matches!(s.second, state::Second::Slow | state::Second::Failed);
        self.view.read(|s| s.second_model().filter(|_| !given_up(s)))
    }

    /// 전사 스레드가 끝난 구간의 글을 얻은 뒤에 부른다. [`write_again`](Self::write_again)으로 글을 바꾸고, 한글로 적힌 영어를 찾는다.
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
        let (mut result, writer) = self.write_again(first, abort, said, pcm, options, &begin);
        let wanted = result.model.is_some_and(|model| model.hangul_english);
        if !wanted || !may_have_english(pcm, &result, options) || !begin(&result) || abort.is_set() {
            return result;
        }
        let writer = writer.as_ref().map_or(first, |second| &second.asr);
        find_english(writer, abort, pcm, &mut result, options, ENGLISH_PATIENCE);
        result
    }

    /// 다시 받아쓸 모델을 골라 두었으면 열어서 그 글로 바꾼다. 고르지 않았어도 말소리에서 글이 나오지 않았으면 [`RESCUER`]를 쓴다. 바꿨으면 그
    /// 모델도 돌려준다.
    fn write_again(
        &'static self,
        first: &Mutex<Asr>,
        abort: &Abort,
        said: Transcript,
        pcm: &[f32],
        options: &AsrOptions,
        begin: &dyn Fn(&Transcript) -> bool,
    ) -> (Transcript, Option<Opened>) {
        if !said.unwritten && !worth_rewriting(&said, options) {
            return (said, None);
        }
        let Some(model) = self.usable_second().or(said.unwritten.then_some(RESCUER)) else { return (said, None) };
        if !self.files.installed(model) || !begin(&said) {
            return (said, None);
        }
        let started = Instant::now();
        let Some(mut second) = self.open_second(model) else { return (said, None) };
        // 가중치를 저장할 공간이 없거나 메모리에서 자꾸 밀려나는 기기에서는 여는 데도 오래 걸린다.
        let opened_late = started.elapsed() > PATIENCE;
        let mut options = self.with_corrected(options, true).into_owned();
        if said.unwritten {
            // 한 언어만 받아쓰는 모델이 놓친 말은 그 언어로 한 말로 본다. 뚜렷하게 다른 언어로 한 말은 다시 받아쓰는 모델이 그 언어로 적는다.
            options.language = said.language.clone().or(options.language);
        }
        let options = &options;
        let blank = self.leaves_nothing();
        let cost = second.cost.take().filter(|(used, _)| *used == model).map(|(_, cost)| cost).unwrap_or_default();
        let cost = Mutex::new(cost);
        let (result, slow) = rewrite(model, said, first, &second.asr, &cost, abort, pcm, options, PATIENCE, &blank);
        *second.cost = Some((model, cost.into_inner().unwrap()));
        if (slow || opened_late) && self.usable_second() == Some(model) {
            self.show_second(state::Second::Slow);
        }
        // 저장해 두면 다음에는 바로 열린다. 저장하는 동안에는 가중치가 메모리에 남는다.
        if let Some(unsaved) = second.asr.lock().unwrap().unsaved() {
            self.save(unsaved, || {});
        }
        let used = result.model == Some(model);
        (result, used.then_some(second))
    }

    /// 다시 받아쓰는 구간에서, 다듬으면 글이 남지 않는 글인지 여부.
    fn leaves_nothing(&self) -> impl Fn(&str) -> bool {
        let owner = self.owner(self.rewriting.load(Ordering::SeqCst));
        move |text| {
            let text = self.correct(text.to_owned(), Vec::new()).0;
            let refined = |owner: &Owner| self.refine(&text, &[], owner.source, owner.language.as_deref());
            owner.as_ref().is_some_and(|owner| refined(owner).text.is_empty())
        }
    }
}

/// 언어를 알 수 없는데 두 언어를 섞어 말한 것 같으면 다시 받아쓰지 않는다. 한 언어로 받아쓰면 나머지가 빠진다.
fn worth_rewriting(said: &Transcript, options: &AsrOptions) -> bool {
    let unknown = options.language.is_none() && said.language.is_none();
    said.may_be_rewritten() && !(unknown && said.mixes_scripts())
}

/// `said`를 `second`로 다시 받아쓴다. 너무 오래 걸려 그만두었는지 여부도 돌려준다.
///
/// 전사 모델이 고른 언어를 넘겨 확정할 때 글의 언어가 바뀌지 않게 한다.
#[allow(clippy::too_many_arguments)]
fn rewrite(
    model: Model,
    said: Transcript,
    first: &Mutex<impl Transcriber>,
    second: &Mutex<impl Transcriber>,
    cost: &Mutex<Cost>,
    abort: &Abort,
    pcm: &[f32],
    options: &AsrOptions,
    patience: Duration,
    blank: &dyn Fn(&str) -> bool,
) -> (Transcript, bool) {
    let started = Instant::now();
    let language = options.language.clone().or_else(|| said.language.clone());
    // 처음 모델의 속도로 정한 길이는 느린 모델에 맞지 않는다.
    let joined_ms = cost.lock().unwrap().joined_ms().unwrap_or(FIRST_JOINED_MS);
    let affordable = joined_ms as usize * SAMPLE_RATE / 1_000;
    let asked = AsrOptions { language: language.clone(), split: false, affordable, ..options.clone() };
    let limit = patience + Duration::from_millis(said.audio_ms / 2);
    let (mut again, slow) = {
        let mut second = second.lock().unwrap();
        // 전사 모델을 다시 열면 멈추는 신호도 새것이 된다.
        second.obey(abort);
        within(limit, abort, || second.transcribe(pcm, &asked))
    };
    if again.usable() {
        let spent_ms = again.wall_ms.saturating_sub(again.retry_ms);
        cost.lock().unwrap().learn(again.before_ms + again.audio_ms, spent_ms);
    }
    // "음" 같은 말만 남은 글로 바꾸면, 이미 보여 준 처음 글까지 없어진다.
    if blank(&again.text) {
        again.text.clear();
    }
    if options.words && again.usable() && !again.text.is_empty() && again.words.is_empty() {
        // 단어의 시각을 내지 못하는 모델의 글이면 전사 모델이 맞춘다. 그것도 못하면 정렬 모델이 나중에 채운다.
        again.words = first.lock().unwrap().align(pcm, language.as_deref(), &again.text);
    }
    again.model = Some(model);
    let (first_ms, second_ms, status) = (said.wall_ms, again.wall_ms, again.status());
    let same = again.text.trim() == said.text.trim();
    let (result, used) = said.rewritten(again, millis(started));
    info!(
        "Verbatim",
        "second pass: model={} audio={}ms first={first_ms}ms second={second_ms}ms status={status} used={used} \
         same={same} slow={slow}",
        model.id,
        result.audio_ms
    );
    (result, slow)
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
        state::{Ready, WordSource},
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
        affordable: usize,
        aligned: Vec<String>,
        threads: Option<usize>,
    }

    fn fake(text: &str, npu: bool) -> Fake {
        let answer = Transcript::written(text, 2_000, 100);
        let (abort, asked, aligned) = (Abort::default(), Vec::new(), Vec::new());
        Fake { answer, npu, gpu: false, stuck: false, abort, asked, affordable: 0, aligned, threads: None }
    }

    impl Transcriber for Fake {
        fn transcribe(&mut self, _: &[f32], options: &AsrOptions) -> Transcript {
            self.asked.push((options.language.clone(), options.split));
            self.affordable = options.affordable;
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
        let (result, _) = rewrite(
            catalog::DEFAULT,
            said,
            &first,
            &second,
            &Mutex::default(),
            &abort,
            &[0.0; 32_000],
            options,
            PATIENCE,
            &|text| text == "음.",
        );
        (result, first.into_inner().unwrap(), second.into_inner().unwrap())
    }

    #[test]
    fn a_second_model_on_the_cpu_does_not_take_the_npu_from_the_first() {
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
        // 정해 둔 언어가 있으면 그대로다.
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
        let (_, slow) = rewrite(
            catalog::DEFAULT,
            said,
            &first,
            &second,
            &Mutex::default(),
            &abort,
            &[0.0; 320],
            &options,
            Duration::from_millis(20),
            &|_| false,
        );
        assert!(slow && abort.is_set());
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
    fn the_second_model_hears_as_much_as_its_own_speed_allows() {
        // 1초에 0.2초가 걸리는 모델. 처음 모델은 빨라 끝까지 들어도 된다.
        let mut answer = Transcript::written("글", 2_000, 1_000);
        answer.before_ms = 3_000;
        let second = Mutex::new(Fake { answer, ..fake("", false) });
        let (first, cost, abort) = (Mutex::new(fake("글", true)), Mutex::default(), Abort::default());
        let options = AsrOptions { affordable: usize::MAX, ..AsrOptions::default() };
        let run = || {
            let said = Transcript::written("글", 2_000, 100);
            rewrite(catalog::DEFAULT, said, &first, &second, &cost, &abort, &[0.0; 320], &options, PATIENCE, &|_| {
                false
            });
            second.lock().unwrap().affordable
        };
        assert_eq!(run(), 5 * SAMPLE_RATE);
        let known = run();
        assert!((5 * SAMPLE_RATE..8 * SAMPLE_RATE).contains(&known), "{known}");
    }

    #[test]
    fn a_text_with_nothing_but_fillers_does_not_erase_the_first() {
        let (controller, _dir) = controller();
        let options = AsrOptions { words: true, ..AsrOptions::default() };
        let (result, first, _) = finish(controller, fake("네 그렇게 해요", true), fake("음.", false), &options);
        assert_eq!((result.text.as_str(), first.aligned.len()), ("네 그렇게 해요", 0));
    }

    #[test]
    fn a_mix_of_languages_is_written_again_only_in_a_known_language() {
        let said = Transcript::written("오늘은 여기까지 하고 Let's meet again tomorrow.", 1, 1);
        let mut known = said.clone();
        known.language = Some("ko".to_owned());
        let options =
            |language: Option<&str>| AsrOptions { language: language.map(str::to_owned), ..Default::default() };
        assert!(!worth_rewriting(&said, &options(None)));
        assert!(worth_rewriting(&known, &options(None)) && worth_rewriting(&said, &options(Some("ko"))));
    }

    #[test]
    fn nothing_is_opened_without_a_model() {
        let (controller, _dir) = controller();
        let other = catalog::ALL[1];
        let second = || controller.view.read(|s| s.second);
        controller.change([Change::Second(Some(other))]);
        assert_eq!((second(), controller.usable_second()), (state::Second::Closed, None));
        assert!(controller.open_second(other).is_none());
        assert_eq!(second(), state::Second::Closed);
    }

    /// 받은 것으로 보이지만 열 수 없는 모델을 고른다.
    fn choose_broken(controller: &'static Controller) -> Model {
        let other = catalog::ALL[1];
        fs::File::create(controller.files.path(other)).unwrap().set_len(other.size_bytes).unwrap();
        controller.view.update(|s| {
            controller.refresh_models(s);
            (s.settings.second, s.second) = (Some(other), state::Second::Ready);
        });
        other
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_told_and_not_tried_again() {
        let (controller, _dir) = controller();
        let other = choose_broken(controller);
        assert_eq!(controller.usable_second(), Some(other));
        assert!(controller.open_second(other).is_none());
        assert_eq!((controller.view.read(|s| s.second), controller.usable_second()), (state::Second::Failed, None));
        // 너무 오래 걸린 모델도 쓰지 않는다. 메모리가 모자랐던 것은 다음에 다시 연다.
        for (state, usable) in [(state::Second::Slow, None), (state::Second::Short, Some(other))] {
            controller.show_second(state);
            assert_eq!(controller.usable_second(), usable);
        }
    }

    #[test]
    fn two_models_are_not_opened_together() {
        let (controller, _dir) = controller();
        let other = choose_broken(controller);
        let one = controller.second.one.lock().unwrap();
        // 말한 사람을 기다리게 하지 않는다. 열어 보지 않았으므로 상태도 그대로다.
        assert!(controller.open_second(other).is_none());
        assert_eq!(controller.view.read(|s| s.second), state::Second::Ready);
        // 지우거나 다른 모델을 열려면 닫힐 때까지 기다린다.
        let waiting = thread::spawn(|| controller.finish_second());
        thread::sleep(Duration::from_millis(50));
        assert!(!waiting.is_finished());
        drop(one);
        waiting.join().unwrap();
    }

    /// 실제 모델로 연 뒤 확정한 글이 고른 모델의 글인지 본다. 저장소의 `models`에 있는 것만 쓴다.
    #[cfg(unix)]
    #[test]
    #[ignore = "needs model files"]
    fn a_segment_is_settled_with_the_text_of_the_second_model() {
        let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../models").canonicalize().unwrap();
        let (controller, _dir) = controller();
        let link = |model: Model| {
            let found = [models.join(model.file_name), models.join("npu-2b").join(model.file_name)];
            let from = found.iter().find(|path| path.exists());
            from.map(|from| std::os::unix::fs::symlink(from, controller.files.path(model)).unwrap()).is_some()
        };
        let first = catalog::ALIGNER;
        assert!(link(first), "the first model is missing");
        // Whisper는 PC의 CPU에서 너무 오래 걸려 그만두게 된다.
        let seconds = catalog::ALL.into_iter().filter(|model| *model != first && !model.fixed_cost);
        let seconds: Vec<_> = seconds.filter(|&model| link(model)).collect();
        assert!(!seconds.is_empty(), "no second model");
        controller.view.update(|s| controller.refresh_models(s));
        controller.change([Change::Threads(4), Change::Model(first)]);
        controller.reload();
        controller.settle();
        let pcm = verbatim_engine::samples::pcm(verbatim_core::sample::Sample::Ko10);
        let said = |language: Option<&str>, retry| {
            let candidates = ["ko", "en"].map(str::to_owned).to_vec();
            let language = language.map(str::to_owned);
            let options = AsrOptions { language, candidates, clean: true, words: true, retry, ..Default::default() };
            let engine = controller.engine.read().unwrap();
            let engine = engine.as_ref().expect("the first model is open");
            let said = controller.run_asr(&engine.asr, &pcm, &options);
            if !retry {
                return said;
            }
            controller.rewrite_segment(&engine.asr, &Abort::default(), said, &pcm, &options, &|_| true)
        };
        println!("first: {}", said(None, true).text);
        for model in seconds {
            controller.change([Change::Second(Some(model))]);
            // 가중치를 뒤에서 만들어 둘 때까지 기다린다.
            while !controller.is_stored(model) {
                thread::sleep(Duration::from_millis(50));
            }
            controller.finish_second();
            // 중간 결과는 처음 모델의 글이다.
            let partial = said(None, false);
            for language in [None, Some("ko")] {
                let settled = said(language, true);
                println!(
                    "{} {language:?}: {}ms, of which {}ms again: {}\n  {:?}",
                    model.id,
                    settled.wall_ms,
                    settled.retry_ms,
                    settled.text,
                    settled.words.iter().map(|word| (word.text.as_str(), word.start_ms)).collect::<Vec<_>>()
                );
                assert_eq!((settled.language.as_deref(), settled.model), (Some("ko"), Some(model)));
                assert!(controller.second.one.try_lock().is_ok(), "the model is closed");
                assert!(settled.retry_ms > 0 && !settled.words.is_empty() && !settled.text.is_empty());
                assert_eq!(partial.retry_ms, 0);
            }
        }
        controller.change([Change::Second(None)]);
        assert_eq!((controller.view.read(|s| s.second), said(None, true).retry_ms), (state::Second::Closed, 0));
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
            assert_eq!(
                (controller.second.one.try_lock().is_ok(), controller.view.read(|s| s.second)),
                (true, state::Second::Closed)
            );
            controller.settle();
        }
    }
}
