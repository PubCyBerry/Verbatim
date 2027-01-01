//! PC에서 전사 모델을 실행할 GPU를 고르고 연다. 모두 모델을 맡은 스레드에서 실행한다.
//!
//! 여는 동안에도 녹음은 시작할 수 있고, 그동안의 말은 [`backlog`](super::Controller::backlog)에 모았다가 연 뒤에 받아쓴다. GPU를 쓸 수 없으면
//! CPU로 연다.

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use verbatim_core::{catalog::Model, device::Device, fmt, say, settings::Settings, state};
use verbatim_engine::{
    asr::{Asr, Placement},
    check, error,
    gpu::{self, Choice, Gpu, SPARE},
    info,
    writer::Writer,
};

use super::{Controller, Job, engine::millis, writer};
use crate::{driver::DriverCall, gpu_checks::GpuChecks};

/// 이 PC의 GPU와 그것을 확인한 결과.
pub(super) struct Gpus {
    found: Mutex<Vec<Gpu>>,
    /// 지금 모델을 실행하는 GPU.
    used: Mutex<Option<Gpu>>,
    /// 언어 모델도 올릴 GPU. 음성 모델을 올린 직후에 자리가 남았을 때만 있다.
    writes: Mutex<Option<Gpu>>,
    /// 쓰던 GPU를 잃어 다음에 열기 전에 목록을 다시 읽어야 하는지 여부.
    stale: AtomicBool,
    pub checks: GpuChecks,
}

impl Gpus {
    pub fn new(checks: GpuChecks) -> Self {
        Self {
            found: Mutex::default(),
            used: Mutex::default(),
            writes: Mutex::default(),
            stale: AtomicBool::new(true),
            checks,
        }
    }

    pub fn is_broken(&self) -> bool {
        self.found.is_poisoned() || self.used.is_poisoned() || self.writes.is_poisoned() || self.checks.is_broken()
    }
}

/// 실행 장치를 고르는 메뉴에 보일 것.
#[cfg_attr(not(windows), expect(dead_code, reason = "only the tray menu of Windows shows it"))]
pub struct Devices {
    /// 고른 값([`Choice::key`]).
    pub chosen: String,
    pub gpus: Vec<Gpu>,
    /// 지금 모델을 실행하는 장치의 이름. 모델이 열려 있지 않으면 `None`.
    pub running: Option<String>,
}

/// `failed`가 아닌 것 가운데 `bytes` 크기의 모델을 실행할 GPU. `None`이면 CPU로 연다.
///
/// 자동일 때는 `room`으로 남은 그래픽 메모리를 보고, 모자라면 그다음 GPU를 본다. 손으로 고른 것은 남은 크기와 상관없이 열어 본다.
fn pick(
    choice: Choice,
    mut gpus: Vec<Gpu>,
    bytes: u64,
    failed: impl Fn(&Gpu) -> bool,
    room: impl Fn(&Gpu) -> Option<u64>,
) -> Option<Gpu> {
    gpus.retain(|gpu| !failed(gpu));
    loop {
        let gpu = choice.pick(&gpus, bytes)?.clone();
        if choice != Choice::Auto || room(&gpu).is_some_and(|room| room >= bytes.saturating_add(SPARE)) {
            return Some(gpu);
        }
        gpus.retain(|other| other.id != gpu.id);
    }
}

impl Controller {
    /// 실행 장치를 고르는 메뉴에 보일 것. GPU를 찾기 전이면 목록이 비어 있다.
    #[cfg_attr(not(windows), expect(dead_code, reason = "only the tray menu of Windows shows it"))]
    pub fn devices(&self) -> Devices {
        let (chosen, device) = self.view.read(|s| (s.settings.device.clone(), s.ready().map(|ready| ready.device)));
        let used = self.gpus.used.lock().unwrap().as_ref().map(|gpu| gpu.name.clone());
        let running = device.map(|device| match device {
            Device::Gpu => used.unwrap_or_else(|| device.label().to_owned()),
            Device::Cpu | Device::Npu => device.label().to_owned(),
        });
        let gpus = self.gpus.found.lock().unwrap().clone();
        Devices { chosen: Choice::from_key(&chosen).key().to_owned(), gpus, running }
    }

    /// 말이 끝나고 조금 뒤에 부른다. 하는 일이 없으면 모델은 열어 둔 채 그래픽 메모리를 다른 프로그램이 쓸 수 있게 내놓는다.
    #[cfg_attr(not(windows), expect(dead_code, reason = "models run on GPUs only on Windows"))]
    pub fn yield_gpu(&self) {
        self.send(Job::YieldGpu);
    }

    pub(super) fn trim_gpu(&self) {
        let _recording = self.recording.lock().unwrap();
        if self.busy() {
            return;
        }
        if let Some(engine) = &*self.engine.read().unwrap()
            && let Ok(mut asr) = engine.asr.try_lock()
            && asr.on_gpu()
        {
            asr.trim();
        }
        self.writer.send(writer::Job::Yield);
    }

    /// 설정에 맞는 GPU로 모델을 열고 여는 데 걸린 시간(ms)도 돌려준다. `None`이면 CPU로 열어야 한다. 앞의 모델은 이미 버렸어야 한다.
    pub(super) fn open_on_gpu(&'static self, settings: &Settings) -> Option<(Asr, u64)> {
        self.gpus.used.lock().unwrap().take();
        if !cfg!(windows) || self.cpu_only.load(Ordering::Relaxed) {
            return None;
        }
        // 음성 모델이 먼저다. 언어 모델은 음성 모델을 연 뒤에 남은 자리에 다시 연다. 올릴 GPU를 지운 뒤에 닫으므로, 이제부터 두 모델이
        // 드라이버를 함께 쓰지 않는다.
        let writes = self.gpus.writes.lock().unwrap().take();
        if writes.is_some() {
            self.close_writer();
        }
        let model = settings.model;
        // 이번에 열지 못한 GPU와 그 까닭.
        let mut missed: Vec<(Gpu, &str)> = Vec::new();
        loop {
            // 찾는 일과 고르는 일을 하나로 적는다. 따로 적으면 앞의 것이 끝날 때 뒤의 것이 되풀이된 횟수까지 지워진다.
            let search = DriverCall::FindGpu(missed.len() as u32);
            self.prefs.enter(&search);
            let gpu = self.choose_gpu(settings, &missed);
            self.prefs.exit(&search);
            let Some(gpu) = gpu else {
                // 다른 GPU로 열렸으면 CPU로 받아쓴다는 알림은 틀린 말이 되므로, 정말 CPU로 열 때 알린다.
                for (gpu, why) in &missed {
                    if self.gpus.checks.first_notice(model, gpu) {
                        self.view.notice(*why);
                    }
                }
                return None;
            };
            let (id, driver) = (gpu.id.clone(), gpu.driver.clone());
            let call = DriverCall::Gpu { model: model.id.to_owned(), gpu: id, driver };
            self.prefs.enter(&call);
            let opened = self.try_gpu(settings, &gpu);
            self.prefs.exit(&call);
            match opened {
                Ok(opened) => {
                    let room = gpu::room(&gpu.id).ok();
                    *self.gpus.writes.lock().unwrap() = gpu::fits_writer(room).then(|| gpu.clone());
                    *self.gpus.used.lock().unwrap() = Some(gpu);
                    return Some(opened);
                }
                Err(why) => missed.push((gpu, why)),
            }
        }
    }

    /// 언어 모델을 음성 모델과 같은 GPU로 연다. `None`이면 CPU로 열어야 한다.
    ///
    /// 받은 파일을 작은 파일로 바꾸기 전이면 CPU로 연다. 바꾸는 일은 그때만 한다.
    pub(super) fn open_writer_on_gpu(&self, model: Model, threads: usize) -> Option<(Writer, Gpu)> {
        let gpu = self.gpus.writes.lock().unwrap().clone()?;
        if !model.fits_gpu() || !self.files.bundled(model) || self.gpus.checks.failed(model, &gpu) {
            return None;
        }
        let call = DriverCall::Gpu { model: model.id.to_owned(), gpu: gpu.id.clone(), driver: gpu.driver.clone() };
        self.prefs.enter(&call);
        let opened = self.try_writer(model, threads, &gpu);
        self.prefs.exit(&call);
        let opened = opened.inspect_err(|e| error!("Verbatim", "the writer is opened on the CPU: {e}")).ok()?;
        Some((opened, gpu))
    }

    fn try_writer(&self, model: Model, threads: usize, gpu: &Gpu) -> Result<Writer, String> {
        let mut writer = Writer::open_on_gpu(&self.files.path(model), threads, &gpu.id)?;
        if self.gpus.checks.passed(model, gpu) {
            return Ok(writer);
        }
        let check = check::writer(&mut writer);
        info!(
            "Verbatim",
            "device check: model={} device=gpu driver={} passed={} wall={:.2}s",
            model.id,
            gpu.driver,
            check.passed(),
            fmt::secs(check.wall_ms)
        );
        if !writer.on_gpu() {
            self.gpus.checks.lose(model, gpu);
            return Err("the GPU failed during the check".to_owned());
        }
        self.gpus.checks.note(model, gpu, check.passed());
        if check.passed() { Ok(writer) } else { Err("the answers are wrong".to_owned()) }
    }

    /// 언어 모델이 답하는 도중에 GPU가 실패해 CPU가 이어받았다. 다음에 열 때 다시 확인한다.
    pub(super) fn lose_gpu_writer(&self, model: Model, gpu: &Gpu) {
        error!("Verbatim", "the GPU failed while writing: model={}", model.id);
        self.gpus.checks.lose(model, gpu);
    }

    /// 설정에 맞는 GPU. `missed`는 이번에 열지 못한 것이다.
    fn choose_gpu(&self, settings: &Settings, missed: &[(Gpu, &str)]) -> Option<Gpu> {
        if self.gpus.stale.swap(false, Ordering::SeqCst) {
            self.find_gpus();
        }
        let model = settings.model;
        let choice = Choice::from_key(&settings.device);
        if !model.fits_gpu() || choice == Choice::Cpu {
            return None;
        }
        let gpus = self.gpus.found.lock().unwrap().clone();
        let room = |gpu: &Gpu| {
            let room = gpu::room(&gpu.id).inspect_err(|e| error!("Verbatim", "the free GPU memory is unknown: {e}"));
            info!("Verbatim", "free GPU memory: {}MB", room.as_ref().map_or(0, |room| room >> 20));
            room.ok()
        };
        let failed =
            |gpu: &Gpu| missed.iter().any(|(other, _)| other.id == gpu.id) || self.gpus.checks.failed(model, gpu);
        pick(choice, gpus, model.size_bytes, failed, room)
    }

    fn try_gpu(&'static self, settings: &Settings, gpu: &Gpu) -> Result<(Asr, u64), &'static str> {
        let (model, started) = (settings.model, Instant::now());
        // 파일은 엔진이 올리기 전에 한꺼번에 읽으므로 미리 읽지 않는다.
        let opened = self.open_asr(model, settings.threads, Placement::Gpu(&gpu.id));
        let mut asr = opened.map_err(|e| {
            // 메모리가 잠깐 모자랐을 수 있으므로 확인에 실패한 것으로 적지 않는다.
            error!("Verbatim", "could not load on the GPU, falling back to CPU: {e}");
            say::app::gpu_failed()
        })?;
        let load_ms = millis(started);
        if self.gpus.checks.passed(model, gpu) {
            self.gpus.checks.note_open(model, gpu);
            return Ok((asr, load_ms));
        }
        self.view.update(|s| s.engine = state::Engine::Loading { model, checking: true });
        let check = check::run(&mut asr);
        info!(
            "Verbatim",
            "device check: model={} device=gpu driver={} passed={} audio={:.2}s wall={:.2}s {}",
            model.id,
            gpu.driver,
            check.passed(),
            fmt::secs(check.audio_ms),
            fmt::secs(check.wall_ms),
            check.failure.as_deref().unwrap_or_default()
        );
        if !asr.on_gpu() {
            // 글이 틀린 것이 아니라 도중에 실패해 CPU가 이어받았다. 드라이버가 다시 시작했을 수 있으므로 다음에 다시 확인한다.
            self.gpus.checks.lose(model, gpu);
            self.gpus.stale.store(true, Ordering::SeqCst);
            return Err(say::app::gpu_failed());
        }
        self.gpus.checks.note(model, gpu, check.passed());
        if check.passed() { Ok((asr, load_ms)) } else { Err(say::app::gpu_wrong()) }
    }

    /// 시험에서 모델이 GPU에 열려 있는 것으로 한다.
    #[cfg(test)]
    pub(super) fn use_gpu(&self, model: Model, threads: usize) -> Gpu {
        let (id, driver) = ("10de-2230".to_owned(), "31.0".to_owned());
        let gpu = Gpu { id, driver, name: "GPU".to_owned(), integrated: false, memory: 24 << 30 };
        self.gpus.checks.note(model, &gpu, true);
        *self.gpus.used.lock().unwrap() = Some(gpu.clone());
        *self.gpus.writes.lock().unwrap() = Some(gpu.clone());
        self.view.update(|s| {
            s.settings.threads = threads;
            s.engine = state::Engine::Ready(state::Ready {
                model,
                description: String::new(),
                device: Device::Gpu,
                load_ms: 1,
                threads,
                supports_style: true,
                words: state::WordSource::Model,
            });
        });
        gpu
    }

    #[cfg(test)]
    pub(super) fn knows_gpu(&self, model: Model, gpu: &Gpu) -> bool {
        self.gpus.checks.passed(model, gpu)
    }

    fn find_gpus(&self) {
        let started = Instant::now();
        // 시험의 결과가 PC에 달린 GPU에 따라 달라지면 안 된다. 찾던 중 앱이 되풀이해 종료되었으면 찾지 않는다.
        let listed = if cfg!(test) || self.gpus.checks.is_blind() { Ok(Vec::new()) } else { gpu::list() };
        let found = listed.unwrap_or_else(|e| {
            error!("Verbatim", "could not look for GPUs: {e}");
            Vec::new()
        });
        for gpu in &found {
            let kind = if gpu.integrated { "integrated" } else { "discrete" };
            info!("Verbatim", "GPU: {} ({kind}, {}MB, driver {})", gpu.name, gpu.memory >> 20, gpu.driver);
        }
        info!("Verbatim", "found {} GPUs in {}ms", found.len(), millis(started));
        *self.gpus.found.lock().unwrap() = found;
    }

    /// 지난 실행이 이 GPU의 드라이버 안에서 되풀이해 끝났다. 드라이버가 바뀔 때까지 쓰지 않는다.
    pub(super) fn block_gpu(&self, model: Model, gpu: String, driver: String) {
        let gpu = Gpu { id: gpu, driver, name: String::new(), integrated: false, memory: 0 };
        self.gpus.checks.note_crash(model, &gpu);
        if self.gpus.checks.first_notice(model, &gpu) {
            self.view.notice(say::app::gpu_crashed());
        }
    }

    /// 열려 있는 모델이 더는 GPU를 쓰지 않는다. 이제 쓸 CPU 스레드 수를 돌려준다. 처음부터 CPU로 열었으면 `None`.
    ///
    /// 하던 말은 엔진이 CPU로 이어서 끝낸다. 잃은 장치는 모델을 버려야 놓이므로, 받아쓰기가 끝나면 다시 연다.
    pub(super) fn lose_gpu(&self) -> Option<usize> {
        // 전사할 때마다 부르므로 상태를 바꾸기 전에 읽어서 확인한다.
        self.view.read(|s| s.ready().is_some_and(|ready| ready.device == Device::Gpu)).then_some(())?;
        let (model, threads) = self.view.update(|s| {
            let threads = s.settings.threads;
            let state::Engine::Ready(ready) = &mut s.engine else { return None };
            (ready.device, ready.threads) = (Device::Cpu, threads);
            Some((ready.model, threads))
        })?;
        error!("Verbatim", "the GPU failed while transcribing: model={} continues on the CPU", model.id);
        // 언어 모델이 쓰던 장치도 잃었다. 음성 모델을 다시 열 때 닫도록 `writes`는 그대로 둔다.
        if let Some(gpu) = self.gpus.used.lock().unwrap().take() {
            self.gpus.checks.lose(model, &gpu);
            if self.gpus.checks.failed(model, &gpu) && self.gpus.checks.first_notice(model, &gpu) {
                self.view.notice(say::app::gpu_failed());
            }
        }
        self.gpus.stale.store(true, Ordering::SeqCst);
        self.reload();
        Some(threads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(id: &str, gigabytes: u64) -> Gpu {
        let id = id.to_owned();
        Gpu { name: id.clone(), id, driver: "1".to_owned(), integrated: false, memory: gigabytes << 30 }
    }

    #[test]
    fn auto_skips_a_gpu_that_failed_or_is_full() {
        let picked = |choice, failed: &[&str], full: &[&str]| {
            let failed = |gpu: &Gpu| failed.contains(&&*gpu.id);
            let room = |gpu: &Gpu| Some(if full.contains(&&*gpu.id) { 3 << 30 } else { gpu.memory });
            pick(choice, vec![gpu("small", 8), gpu("large", 24)], 2 << 30, failed, room).map(|gpu| gpu.id)
        };
        assert_eq!(picked(Choice::Auto, &[], &[]).as_deref(), Some("large"));
        assert_eq!(picked(Choice::Auto, &["large"], &[]).as_deref(), Some("small"));
        assert_eq!(picked(Choice::Auto, &[], &["large"]).as_deref(), Some("small"));
        assert_eq!(picked(Choice::Auto, &["small"], &["large"]), None);
        // 손으로 고른 GPU가 실패했으면 다른 GPU가 아니라 CPU로 연다.
        assert_eq!(picked(Choice::Gpu("large"), &["large"], &[]), None);
        assert_eq!(picked(Choice::Gpu("small"), &[], &["small"]).as_deref(), Some("small"));
        assert_eq!(picked(Choice::Cpu, &[], &[]), None);
    }

    /// 잃은 장치는 그것을 쓰던 모델을 모두 버려야 다시 열린다.
    #[cfg(windows)]
    #[test]
    fn the_writer_lets_go_of_a_lost_gpu_before_the_speech_model_is_opened_again() {
        use std::{fs, sync::mpsc};

        use verbatim_core::{autotest::Script, catalog};

        let dir = tempfile::tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, models) = (folder("files"), folder("models"));
        fs::create_dir_all(&files).unwrap();
        fs::create_dir_all(&models).unwrap();
        let dirs = crate::platform::Dirs { files, external: folder("external"), models, native_libs: folder("libs") };
        let controller = Controller::start(dirs, "1.0.0");
        controller.settle_unless(|| false);
        let model = catalog::DEFAULT;
        controller.use_gpu(model, 4);
        // 언어 모델이 오래 걸리는 답을 하고 있다. 닫으면 멈춘다.
        controller.script_tidier(Some(Script::new("음 =>", i32::MAX)));
        let (sender, answer) = mpsc::channel();
        controller.ask_tidier("음 네 시에 봐요.", Some("ko"), move |answer| drop(sender.send(answer))).unwrap();
        controller.lose_gpu().unwrap();
        controller.settle_unless(|| false);
        // 시험에는 모델이 없어 다시 여는 일이 여기까지 오지 않으므로 직접 부른다.
        assert!(controller.open_on_gpu(&Settings { model, ..Settings::default() }).is_none());
        assert_eq!(answer.try_recv(), Ok(None), "the writer still holds the lost GPU");
    }

    #[test]
    fn a_gpu_whose_free_memory_is_unknown_is_not_picked_by_itself() {
        let pick = |choice| pick(choice, vec![gpu("only", 24)], 2 << 30, |_| false, |_| None);
        assert!(pick(Choice::Auto).is_none() && pick(Choice::Gpu("only")).is_some());
    }
}
