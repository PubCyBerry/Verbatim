//! 연산 장치를 확인하고 모델을 열고 닫는다. 모두 모델을 맡은 스레드에서 실행한다.

use std::{
    collections::BTreeMap,
    env, fs,
    sync::{Arc, Mutex},
    time::Instant,
};

use verbatim_core::{
    catalog::{self, Model},
    check::DeviceCheck,
    device::{self, Backend, CPU_ID, ComputeDevice},
    fmt,
    partial::Measured,
    settings::{Change, Settings},
    state::{self, Ready, SegmentState, WordSource},
};
use verbatim_engine::{
    asr::{Asr, FirstRun, Placement},
    check,
    diarizer::Diarizer,
    error,
    followup::{SpeakerLabeler, WordAligner},
    info, npu, runtime,
    vad::Vad,
    worker::AsrWorker,
};

use super::Controller;
use crate::{
    files, platform,
    prefs::{DriverCall, Prefs},
};

/// 열려 있는 전사 모델과 그 모델로 받아쓰는 데 필요한 것.
///
/// 전사 스레드가 모델을 쓰고 있으므로 `worker`를 먼저 정리해야 한다. 필드는 적은 순서대로 정리된다.
pub struct Engine {
    pub worker: AsrWorker,
    /// 전사 모델이 단어 타임스탬프를 내지 못할 때 대신 구하는 정렬 모델.
    pub aligner: Option<WordAligner>,
    /// 전사 스레드와 성능 측정이 쓴다.
    pub asr: Arc<Mutex<Asr>>,
    pub vad: Mutex<Vad>,
    pub supports_words: bool,
}

/// 첫 전사를 실행하는 동안 드라이버 코드를 실행하고 있음을 적어 둔다.
struct Recorded {
    prefs: &'static Prefs,
    call: DriverCall,
}

impl FirstRun for Recorded {
    fn enter(&self) {
        self.prefs.enter(&self.call);
    }

    fn exit(&self) {
        self.prefs.exit();
    }
}

impl Controller {
    /// 연산 백엔드를 등록하고 쓸 수 있는 장치를 찾는다. 다른 네이티브 호출보다 먼저 해야 한다.
    pub(super) fn init_backends(&self) {
        // OpenCL 백엔드는 컴파일한 kernel을 이 폴더에 두고 다음 실행에서 다시 쓴다.
        let kernels = self.dirs.cache.join("opencl-kernels");
        let _ = fs::create_dir_all(&kernels);
        // SAFETY: 이 변수를 읽는 코드는 아래의 runtime::init 안에서만 실행된다.
        unsafe { env::set_var("GGML_OPENCL_KERNEL_CACHE_DIR", kernels) };

        self.recover();
        let blocked = self.prefs.blocked();
        self.prefs.enter(&DriverCall::ProbeGpu);
        if let Err(e) = runtime::init(&blocked) {
            error!("Verbatim", "backend init failed: {e}");
        }
        let mut devices = runtime::gpus();
        if !blocked.contains(&Backend::Npu) {
            self.prefs.enter(&DriverCall::ProbeNpu);
            match npu::init(&self.dirs.native_libs) {
                Ok(device) => devices.push(device),
                Err(e) => info!("Verbatim", "no NPU: {e}"),
            }
        }
        self.prefs.exit();
        for device in &devices {
            let megabytes = device.memory_bytes >> 20;
            info!("Verbatim", "compute device: {} ({}), {megabytes} MB", device.id, device.description);
        }
        self.view.update(|s| {
            s.devices = devices;
            s.blocked_backends = blocked;
            s.runtime_version = runtime::version().to_owned();
        });
    }

    /// 지난 실행이 GPU나 NPU의 드라이버 코드 안에서 끝났다면 같은 일을 되풀이하지 않게 한다.
    fn recover(&self) {
        let Some(call) = self.prefs.take_unfinished() else { return };
        info!("Verbatim", "previous run ended during {call:?}");
        let mut blocked = self.prefs.blocked();
        match call {
            DriverCall::ProbeGpu => {
                // 어느 백엔드에서 종료됐는지는 알 수 없으므로 나중에 추가한 OpenCL부터 막는다.
                let next = [Backend::OpenCl, Backend::Vulkan].into_iter().find(|b| !blocked.contains(b));
                blocked.extend(next);
                self.prefs.set_blocked(&blocked);
                let labels = device::labels(blocked.iter().filter(|b| Backend::GPUS.contains(b)));
                self.view.notice(format!("GPU 장치를 확인하던 중 앱이 종료되어 {labels} 백엔드를 끕니다"));
            }
            DriverCall::ProbeNpu => {
                blocked.push(Backend::Npu);
                self.prefs.set_blocked(&blocked);
                self.view.notice("NPU를 확인하던 중 앱이 종료되어 NPU를 끕니다");
            }
            DriverCall::Model { model, device } => {
                let label = if device.starts_with(Backend::Npu.key()) { "NPU" } else { "GPU" };
                self.prefs.save_check(&model, &device, DeviceCheck::failed("실행 중 앱이 종료됨"));
                self.use_cpu();
                self.view.notice(format!("{label}로 실행하던 중 앱이 종료되어 실행 장치를 CPU로 되돌렸습니다"));
            }
        }
    }

    /// 실행 장치 설정을 CPU로 바꿔 저장한다. 모델은 다시 열지 않는다.
    fn use_cpu(&self) {
        self.set_quietly(Change::Device(CPU_ID.to_owned()));
    }

    fn set_quietly(&self, change: Change) {
        let settings = self.view.update(|s| {
            s.settings.apply(change);
            s.settings.clone()
        });
        self.prefs.save_settings(&settings);
    }

    /// 백엔드를 막아 둔 상태를 푼다. 백엔드는 프로세스에서 한 번만 등록되므로 앱을 다시 시작해야 적용된다.
    pub(super) fn unblock_devices(&self) {
        self.prefs.set_blocked(&[]);
        self.view.update(|s| s.blocked_backends.clear());
        self.view.notice("앱을 다시 시작하면 실행 장치를 다시 확인합니다");
    }

    /// 저장해 둔 확인 결과를 지운다. 그 장치를 쓰도록 설정돼 있으면 모델을 다시 열면서 다시 확인한다.
    pub(super) fn recheck(&self, device: &str) {
        let settings = self.view.settings();
        self.forget_check(settings.model, device);
        if settings.device == device {
            self.reload();
        }
    }

    /// 모델과 장치에 저장해 둔 확인 결과를 지운다.
    pub fn forget_check(&self, model: Model, device: &str) {
        self.prefs.remove_check(model, device);
        self.view.update(|s| s.device_checks = self.device_checks(s.settings.model, &s.devices));
    }

    fn device_checks(&self, model: Model, devices: &[ComputeDevice]) -> BTreeMap<String, DeviceCheck> {
        devices.iter().filter_map(|d| Some((d.id.clone(), self.prefs.check(model, &d.id)?))).collect()
    }

    /// 지금 설정의 모델을 연다. 열려 있던 모델은 먼저 닫는다.
    pub(super) fn open_engine(&'static self) {
        self.close_engine();
        let Some(settings) = self.installed_choice() else {
            return self.view.update(|s| s.engine = state::Engine::NoModel);
        };
        let model = settings.model;
        let chosen = self.view.update(|s| {
            s.engine = state::Engine::Loading { model, checking: false };
            s.device_checks = self.device_checks(model, &s.devices);
            s.devices.iter().find(|d| d.id == settings.device).cloned()
        });
        // 목록에 없는 장치(GPU를 꺼 둔 상태 등)가 설정에 남아 있으면 CPU로 연다.
        if chosen.is_none() && settings.device != CPU_ID {
            self.use_cpu();
        }
        let mut notice = chosen.as_ref().and_then(|device| self.obstacle(model, device));
        let device = chosen.filter(|_| notice.is_none());
        let opened = self
            .open_model(&settings, device.as_ref(), &mut notice)
            .and_then(|(asr, load_ms)| self.equip(asr, load_ms, &settings));
        if let Some(text) = notice {
            self.view.notice(text);
        }
        match opened {
            Ok((engine, ready)) => {
                info!(
                    "Verbatim",
                    "engine ready: {}, threads={}, load={}ms, rss={}MB",
                    ready.description,
                    ready.threads,
                    ready.load_ms,
                    platform::rss_bytes() >> 20
                );
                *self.engine.write().unwrap() = Some(engine);
                self.view.update(|s| {
                    s.engine = state::Engine::Ready(ready);
                    s.device_checks = self.device_checks(model, &s.devices);
                    // 가중치는 처음 전사할 때 메모리에 올라오므로 그 전의 값은 보여 주지 않는다.
                    s.memory_bytes = 0;
                    (s.total_audio_ms, s.total_wall_ms) = (0, 0);
                });
            }
            Err(e) => {
                error!("Verbatim", "engine load failed: {e}");
                self.view.update(|s| s.engine = state::Engine::Failed(e));
            }
        }
    }

    /// 지금 설정. 고른 모델 파일이 없으면 기기에 있는 다른 모델로 바꾼다. 받은 모델이 없으면 `None`.
    fn installed_choice(&self) -> Option<Settings> {
        if !self.files.installed(self.view.settings().model) {
            let other = catalog::ALL.into_iter().find(|&model| self.files.installed(model))?;
            self.set_quietly(Change::Model(other));
        }
        Some(self.view.settings())
    }

    /// `device`에서 이 모델을 실행할 수 없는 이유. 장치 설정은 그대로 두고 이 모델만 CPU로 연다.
    fn obstacle(&self, model: Model, device: &ComputeDevice) -> Option<String> {
        if self.prefs.check(model, &device.id).is_some_and(|check| !check.passed()) {
            return Some(format!("{} 검증에 실패한 모델이라 CPU로 열었습니다", device.backend.label()));
        }
        if !device.is_npu() {
            return None;
        }
        match model.npu {
            None => Some("NPU 실행을 지원하지 않는 모델이라 CPU로 열었습니다".to_owned()),
            Some(npu) if self.files.npu_installed(npu) => None,
            Some(_) => Some("NPU용 encoder 파일이 없어 CPU로 열었습니다".to_owned()),
        }
    }

    /// 모델을 `device`에 열고 여는 데 걸린 시간(ms)도 돌려준다. 열지 못하거나 결과가 틀리면 CPU로 열고 `notice`에
    /// 이유를 적는다.
    fn open_model(
        &'static self,
        settings: &Settings,
        device: Option<&ComputeDevice>,
        notice: &mut Option<String>,
    ) -> Result<(Asr, u64), String> {
        let model = settings.model;
        let path = self.files.path(model);
        let open_on_cpu = || Asr::open(&path, settings.threads, Placement::Cpu);
        let started = Instant::now();
        files::preload(&path).map_err(|e| e.to_string())?;
        let Some(device) = device else { return Ok((open_on_cpu()?, millis(started))) };
        let label = device.backend.label();
        let mut asr = match self.open_on(device, model, settings.threads) {
            Ok(asr) => asr,
            Err(e) => {
                error!("Verbatim", "could not load on {}, falling back to CPU: {e}", device.id);
                self.use_cpu();
                *notice = Some(format!("{label}로 모델을 열지 못해 CPU로 열었습니다"));
                return Ok((open_on_cpu()?, millis(started)));
            }
        };
        let load_ms = millis(started);
        if !asr.accelerated() || self.prefs.check(model, &device.id).is_some() {
            return Ok((asr, load_ms));
        }

        self.view.update(|s| s.engine = state::Engine::Loading { model, checking: true });
        let check = check::run(&mut asr);
        info!(
            "Verbatim",
            "device check: model={} device={} passed={} audio={:.2}s wall={:.2}s {}",
            model.id,
            device.id,
            check.passed(),
            fmt::secs(check.audio_ms),
            fmt::secs(check.wall_ms),
            check.failure.as_deref().unwrap_or_default()
        );
        let passed = check.passed();
        self.prefs.save_check(model.id, &device.id, check);
        if passed {
            return Ok((asr, load_ms));
        }
        drop(asr);
        *notice = Some(format!("{label}가 올바른 결과를 내지 못해 CPU로 열었습니다"));
        let started = Instant::now();
        Ok((open_on_cpu()?, millis(started)))
    }

    /// 모델을 GPU에 올리거나, encoder를 NPU에서 실행하도록 연다.
    /// 드라이버 안에서 앱이 죽는 경우는 다음 실행의 [`recover`](Self::recover)가 처리한다.
    fn open_on(&'static self, device: &ComputeDevice, model: Model, threads: usize) -> Result<Asr, String> {
        let npu_dir = model.npu.filter(|_| device.is_npu()).map(|npu| self.files.npu_dir(npu));
        let placement = npu_dir.as_deref().map_or(Placement::Gpu(&device.name), Placement::Npu);
        let recorded = Recorded {
            prefs: &self.prefs,
            call: DriverCall::Model { model: model.id.to_owned(), device: device.id.clone() },
        };
        recorded.enter();
        let opened = Asr::open(&self.files.path(model), threads, placement);
        recorded.exit();
        let mut asr = opened?;
        asr.first_run = Some(Box::new(recorded));
        Ok(asr)
    }

    /// 연 모델에 VAD, 전사 스레드, 정렬 모델을 붙인다.
    fn equip(&'static self, asr: Asr, load_ms: u64, settings: &Settings) -> Result<(Engine, Ready), String> {
        let model = settings.model;
        let vad = files::install_vad(&self.dirs.files).map_err(|e| e.to_string())?;
        let vad = Mutex::new(Vad::open(&vad)?);
        let aligner = self.open_aligner(settings, asr.supports_words);
        // 런타임은 GPU를 장치 이름("Vulkan0")으로 알려 준다.
        let gpu = self.view.read(|s| s.devices.iter().find(|d| d.name == asr.backend).map(|d| d.backend));
        let backend = if asr.on_npu() { Backend::Npu } else { gpu.unwrap_or(Backend::Cpu) };
        let words = match &aligner {
            _ if !settings.word_timestamps => WordSource::Off,
            _ if asr.supports_words => WordSource::Model,
            Some(_) => WordSource::Aligner,
            None => WordSource::AlignerMissing,
        };
        let ready = Ready {
            model,
            description: asr.description.clone(),
            backend,
            load_ms,
            threads: settings.threads,
            supports_style: asr.supports_style,
            words,
        };
        let (abort, supports_words) = (asr.abort(), asr.supports_words);
        let asr = Arc::new(Mutex::new(asr));
        let transcriber = asr.clone();
        let worker = AsrWorker::new(
            move |pcm, options| transcriber.lock().unwrap().transcribe(pcm, options),
            abort,
            model.fixed_cost,
            move |event| self.on_asr(event),
        );
        // 걸리는 시간이 고정된 모델은 장치를 확인할 때 잰 시간으로 첫 구간의 중간 결과 여부를 정한다.
        if model.fixed_cost
            && backend != Backend::Cpu
            && let Some(check) = self.prefs.check(model, &settings.device).filter(DeviceCheck::passed)
        {
            worker.seed(Measured { audio_ms: check.audio_ms, wall_ms: check.wall_ms });
        }
        Ok((Engine { worker, aligner, asr, vad, supports_words }, ready))
    }

    /// 전사 모델이 단어 타임스탬프를 내지 못하면 정렬 모델을 연다. 정렬은 전사 뒤에 따로 실행하므로 CPU에 올린다.
    /// 필요하지 않거나 정렬 모델 파일이 기기에 없으면 `None`.
    fn open_aligner(&'static self, settings: &Settings, supports_words: bool) -> Option<WordAligner> {
        if !settings.word_timestamps || supports_words || !self.files.installed(catalog::ALIGNER) {
            return None;
        }
        // 정렬은 다음 구간의 전사와 겹쳐 실행될 수 있으므로 스레드를 절반만 쓴다.
        let threads = (settings.threads / 2).max(1);
        Asr::open(&self.files.path(catalog::ALIGNER), threads, Placement::Cpu)
            .map(|asr| WordAligner::new(asr, |id, words| self.on_words(id, words)))
            .inspect_err(|e| error!("Verbatim", "could not open the aligner: {e}"))
            .ok()
    }

    /// 녹음을 멈추고 전사 모델을 닫는다.
    pub(super) fn close_engine(&self) {
        // 녹음을 시작하는 쪽도 이 lock을 잡으므로, 모델이 사라지는 사이에 녹음이 끼어들지 못한다.
        let mut recording = self.recording.lock().unwrap();
        if let Some(recording) = recording.take() {
            recording.finish();
        }
        let engine = self.engine.write().unwrap().take();
        drop(recording);
        if engine.is_none() {
            return;
        }
        drop(engine);
        // 닫힌 모델은 기다리던 결과를 전달하지 않는다.
        self.view.edit_segments(|s| {
            s.aligning = false;
            if s.state == SegmentState::Queued {
                s.state = SegmentState::Failed;
                s.note = Some("모델을 다시 열면서 취소됨".to_owned());
            }
        });
        self.view.update(|s| s.pending_finals = 0);
    }

    pub(super) fn sync_labeler(&'static self, reopen: bool) {
        let settings = self.view.settings();
        let wanted = settings.diarize && self.files.installed(catalog::DIARIZER);
        if !wanted || reopen {
            self.close_labeler();
        }
        if !wanted || self.labeler.read().unwrap().is_some() {
            return;
        }
        // 화자 구분은 다음 구간의 전사와 겹쳐 실행될 수 있으므로 스레드를 절반만 쓴다.
        let threads = (settings.threads / 2).max(1);
        let started = Instant::now();
        match Diarizer::open(&self.files.path(catalog::DIARIZER), threads) {
            Ok(diarizer) => {
                let labeler = SpeakerLabeler::new(diarizer, |speakers| self.on_speakers(speakers));
                info!(
                    "Verbatim",
                    "diarizer ready: threads={threads} maxSpeakers={} loadMs={}",
                    labeler.max_speakers(),
                    millis(started)
                );
                *self.labeler.write().unwrap() = Some(labeler);
            }
            Err(e) => {
                error!("Verbatim", "could not open the diarizer: {e}");
                self.view.notice("화자 구분 모델을 열지 못했습니다");
            }
        }
    }

    pub(super) fn close_labeler(&self) {
        // 쓰기 lock을 놓은 뒤에 정리해야 한다. 정리하는 동안 끝난 구간의 결과가 이 lock을 읽을 수 있다.
        let labeler = self.labeler.write().unwrap().take();
        drop(labeler);
        self.view.edit_segments(|s| s.labeling = false);
    }
}

fn millis(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}
