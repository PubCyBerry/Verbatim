//! 전사한 구간을 확정하기 전에, 한글로 적힌 영어를 찾는다.

use std::{
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};

use verbatim_engine::{
    asr::{Abort, Asr, AsrOptions, Transcript, may_have_english},
    info,
};

use super::Controller;

/// 한글로 적힌 영어를 찾는 데 이만큼에 음성 길이의 4분의 1을 더한 시간이 걸리면 그만두고 바꾸지 않은 글을 쓴다. PC의 CPU에서 가장 오래 걸린
/// 것은 1.3초였다.
const ENGLISH_PATIENCE: Duration = Duration::from_secs(3);

/// 음성을 글로 바꾸는 것. 시험에서는 모델 없이 순서만 본다.
pub(super) trait Transcriber {
    fn transcribe(&mut self, pcm: &[f32], options: &AsrOptions) -> Transcript;
    fn find_english(&mut self, pcm: &[f32], said: &mut Transcript, options: &AsrOptions);
    fn on_npu(&self) -> bool;
    fn on_gpu(&self) -> bool;
    fn set_threads(&mut self, threads: usize);
    fn obey(&mut self, abort: &Abort);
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
}

impl Controller {
    /// 전사 스레드가 끝난 구간의 글을 얻은 뒤에 부른다. 한글로 적힌 영어를 찾는다. `begin`은 [`AsrWorker::rewriting`]의 것이다.
    ///
    /// [`AsrWorker::rewriting`]: verbatim_engine::worker::AsrWorker::rewriting
    pub(super) fn rewrite_segment(
        &self,
        asr: &Mutex<Asr>,
        abort: &Abort,
        mut said: Transcript,
        pcm: &[f32],
        options: &AsrOptions,
        begin: &dyn Fn(&Transcript) -> bool,
    ) -> Transcript {
        let wanted = said.model.is_some_and(|model| model.hangul_english);
        if wanted && may_have_english(pcm, &said, options) && begin(&said) && !abort.is_set() {
            find_english(asr, abort, pcm, &mut said, options, ENGLISH_PATIENCE);
        }
        said
    }
}

/// `said`에서 바꿀 영어를 찾는다. 너무 오래 걸리면 그만두고 바꾸지 않는다.
fn find_english(
    asr: &Mutex<impl Transcriber>,
    abort: &Abort,
    pcm: &[f32],
    said: &mut Transcript,
    options: &AsrOptions,
    patience: Duration,
) {
    let limit = patience + Duration::from_millis(said.audio_ms / 4);
    let mut asr = asr.lock().unwrap();
    let ((), slow) = within(limit, abort, || asr.find_english(pcm, said, options));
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
        catalog,
        check::DeviceCheck,
        device::Device,
        english::Swap,
        state::{self, Ready, WordSource},
    };

    use super::*;
    use crate::platform::Dirs;

    /// 정한 답을 내는 가짜 모델.
    struct Fake {
        answer: Transcript,
        npu: bool,
        gpu: bool,
        /// 멈추라고 할 때까지 끝내지 않는지 여부.
        stuck: bool,
        abort: Abort,
        threads: Option<usize>,
    }

    fn fake(text: &str, npu: bool) -> Fake {
        let answer = Transcript::written(text, 2_000, 100);
        Fake { answer, npu, gpu: false, stuck: false, abort: Abort::default(), threads: None }
    }

    impl Transcriber for Fake {
        fn transcribe(&mut self, _: &[f32], _: &AsrOptions) -> Transcript {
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

    /// 전사한 글과, 그 뒤의 모델.
    fn hear(controller: &Controller, asr: Fake) -> (String, Fake) {
        let asr = Mutex::new(asr);
        let said = controller.run_asr(&asr, &[0.0; 32_000], &AsrOptions::default());
        (said.text, asr.into_inner().unwrap())
    }

    #[test]
    fn a_model_that_lost_its_npu_goes_on_with_the_cpu() {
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

        let (text, asr) = hear(controller, fake("들리나", true));
        assert_eq!((text.as_str(), device(), passed(), asr.threads), ("들리나", Device::Npu, true, None));
        let (_, asr) = hear(controller, fake("들리나", false));
        assert_eq!((device(), passed(), asr.threads), (Device::Cpu, false, Some(6)));
    }

    #[test]
    fn a_model_that_lost_its_gpu_is_opened_again() {
        let (controller, _dir) = controller();
        let model = catalog::DEFAULT;
        let gpu = controller.use_gpu(model, 6);
        let (_, asr) = hear(controller, Fake { gpu: true, ..fake("들리나", false) });
        assert_eq!((asr.threads, controller.knows_gpu(model, &gpu)), (None, true));
        let (text, asr) = hear(controller, fake("들리나", false));
        // 하던 말의 글은 그대로 나온다.
        assert_eq!((text.as_str(), asr.threads), ("들리나", Some(6)));
        assert!(!controller.knows_gpu(model, &gpu), "it is checked again");
        // 기기에 모델이 없는 시험이라, 다시 열면 열려 있던 것이 없어진다.
        controller.settle_unless(|| false);
        assert!(controller.view.read(|s| s.ready().is_none()));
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
}
