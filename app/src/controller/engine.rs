//! NPU를 찾고 모델을 열고 닫는다. 모두 모델을 맡은 스레드에서 실행한다.

use std::{
    sync::{Arc, Mutex, MutexGuard, atomic::Ordering},
    time::Instant,
};

use verbatim_core::{
    catalog::{self, Model},
    check::{CLIPS, DeviceCheck},
    device::Device,
    fmt,
    settings::{Change, Settings},
    state::{self, Ready, WordSource},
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

use super::{Controller, recording::Recording};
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
    /// 런타임을 준비하고 NPU를 찾는다. 다른 네이티브 호출보다 먼저 해야 한다.
    pub(super) fn init_runtime(&self) {
        self.recover();
        if let Err(e) = runtime::init() {
            error!("Verbatim", "runtime init failed: {e}");
        }
        let npu_blocked = self.prefs.npu_blocked();
        let mut found = None;
        if !npu_blocked {
            self.prefs.enter(&DriverCall::Probe);
            match npu::init(&self.dirs.native_libs) {
                Ok(name) => found = Some(name.to_owned()),
                Err(e) => info!("Verbatim", "no NPU: {e}"),
            }
            self.prefs.exit();
        }
        if let Some(name) = &found {
            info!("Verbatim", "compute device: NPU ({name})");
        }
        self.view.update(|s| {
            (s.npu, s.npu_blocked) = (found, npu_blocked);
            s.runtime_version = runtime::version().to_owned();
        });
    }

    /// 지난 실행이 NPU의 드라이버 코드 안에서 끝났다면 같은 일을 되풀이하지 않게 한다.
    fn recover(&self) {
        let Some(call) = self.prefs.take_unfinished() else { return };
        info!("Verbatim", "previous run ended during {call:?}");
        match call {
            DriverCall::Probe => {
                self.prefs.block_npu(true);
                self.view.notice("NPU를 찾던 중 앱이 종료되어 NPU를 쓰지 않습니다");
            }
            DriverCall::Model(id) => {
                let Some(model) = Model::by_id(&id) else { return };
                self.save_check(model, DeviceCheck::failed("실행 중 앱이 종료됨"));
                self.view.notice("NPU로 실행하던 중 앱이 종료되어 모델을 CPU로 엽니다");
            }
        }
    }

    /// NPU를 막아 둔 상태를 푼다. NPU는 앱을 시작할 때 한 번만 찾으므로 앱을 다시 시작해야 적용된다.
    pub(super) fn unblock_npu(&self) {
        self.prefs.block_npu(false);
        self.view.update(|s| s.npu_blocked = false);
        self.view.notice("앱을 다시 시작하면 NPU를 다시 찾습니다");
    }

    /// 저장해 둔 확인 결과를 지운다. 지금 고른 모델이면 다시 열면서 확인한다.
    pub fn recheck_npu(&self, model: Model) {
        self.prefs.remove_check(model);
        self.view.update(|s| self.refresh_models(s));
        if self.view.settings().model == model {
            self.reload();
        }
    }

    fn save_check(&self, model: Model, check: DeviceCheck) {
        self.prefs.save_check(model.id, check);
        self.view.update(|s| self.refresh_models(s));
    }

    /// 지금 설정의 모델을 연다. 열려 있던 모델은 먼저 닫는다. `recording`은 [`close_engine`](Self::close_engine)과 같다.
    pub(super) fn open_engine(&'static self, recording: MutexGuard<Option<Recording>>) {
        self.close_engine(recording);
        let Some(settings) = self.installed_choice() else {
            return self.view.update(|s| s.engine = state::Engine::NoModel);
        };
        let model = settings.model;
        let cpu_only = self.cpu_only.load(Ordering::Relaxed);
        let on_npu = self.view.update(|s| {
            s.engine = state::Engine::Loading { model, checking: false };
            !cpu_only && s.npu.is_some() && s.model(model).fits_npu()
        });
        let opened = self.open_model(&settings, on_npu).and_then(|(asr, load_ms)| self.equip(asr, load_ms, &settings));
        match opened {
            Ok((engine, ready)) => {
                info!(
                    "Verbatim",
                    "engine ready: {} / {}, threads={}, load={}ms, rss={}MB",
                    ready.description,
                    ready.device.label(),
                    ready.threads,
                    ready.load_ms,
                    platform::rss_bytes() >> 20
                );
                *self.engine.write().unwrap() = Some(engine);
                self.view.update(|s| {
                    s.engine = state::Engine::Ready(ready);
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
            let settings = self.view.update(|s| {
                s.settings.apply(Change::Model(other));
                s.settings.clone()
            });
            self.save_settings(&settings);
        }
        Some(self.view.settings())
    }

    /// 모델을 열고 여는 데 걸린 시간(ms)도 돌려준다. NPU로 열지 못하거나 결과가 틀리면 그 사실을 저장하고 CPU로 연다.
    fn open_model(&'static self, settings: &Settings, on_npu: bool) -> Result<(Asr, u64), String> {
        let model = settings.model;
        let mut started = Instant::now();
        files::preload(&self.files.path(model)).map_err(|e| e.to_string())?;
        if on_npu {
            match self.open_on_npu(model, threads_on(Device::Npu, settings)) {
                Ok(mut asr) => {
                    let load_ms = millis(started);
                    if self.verify(model, &mut asr) {
                        return Ok((asr, load_ms));
                    }
                    self.view.notice("NPU가 올바른 결과를 내지 못해 CPU로 열었습니다");
                }
                Err(e) => {
                    error!("Verbatim", "could not load on the NPU, falling back to CPU: {e}");
                    self.save_check(model, DeviceCheck::failed("모델을 열지 못함"));
                    self.view.notice("NPU로 모델을 열지 못해 CPU로 열었습니다");
                }
            }
            started = Instant::now();
        }
        let asr = self.open_asr(model, settings.threads, Placement::Cpu)?;
        Ok((asr, millis(started)))
    }

    fn open_asr(&self, model: Model, threads: usize, placement: Placement) -> Result<Asr, String> {
        let open = if self.old_engine.load(Ordering::Relaxed) { Asr::open_cpp } else { Asr::open };
        open(&self.files.path(model), threads, placement)
    }

    /// encoder를 NPU에서 실행하도록 연다. 드라이버 안에서 앱이 종료되면 다음 실행의 [`recover`](Self::recover)가 처리한다.
    fn open_on_npu(&'static self, model: Model, threads: usize) -> Result<Asr, String> {
        let npu = model.npu.ok_or("no NPU encoder for this model")?;
        let recorded = Recorded { prefs: &self.prefs, call: DriverCall::Model(model.id.to_owned()) };
        recorded.enter();
        let opened = self.open_asr(model, threads, Placement::Npu(&self.files.npu_dir(npu)));
        recorded.exit();
        let mut asr = opened?;
        asr.first_run = Some(Box::new(recorded));
        Ok(asr)
    }

    /// NPU로 연 모델이 올바른 결과를 내는지 확인한다. 통과한 적이 있으면 다시 확인하지 않는다.
    fn verify(&self, model: Model, asr: &mut Asr) -> bool {
        if self.prefs.check(model).is_some_and(|check| check.passed()) {
            return true;
        }
        self.view.update(|s| s.engine = state::Engine::Loading { model, checking: true });
        let check = check::run(asr);
        info!(
            "Verbatim",
            "device check: model={} device=npu passed={} audio={:.2}s wall={:.2}s {}",
            model.id,
            check.passed(),
            fmt::secs(check.audio_ms),
            fmt::secs(check.wall_ms),
            check.failure.as_deref().unwrap_or_default()
        );
        let passed = check.passed();
        self.save_check(model, check);
        passed
    }

    /// 연 모델에 VAD, 전사 스레드, 정렬 모델을 붙인다.
    fn equip(&'static self, asr: Asr, load_ms: u64, settings: &Settings) -> Result<(Engine, Ready), String> {
        let model = settings.model;
        let vad = files::install_vad(&self.dirs.files).map_err(|e| e.to_string())?;
        let vad = Mutex::new(Vad::open(&vad)?);
        let aligner = self.open_aligner(settings, asr.supports_words);
        let device = if asr.on_npu() { Device::Npu } else { Device::Cpu };
        let words = match &aligner {
            _ if !settings.word_timestamps => WordSource::Off,
            _ if asr.supports_words => WordSource::Model,
            Some(_) => WordSource::Aligner,
            None => WordSource::AlignerMissing,
        };
        let ready = Ready {
            model,
            description: asr.description.clone(),
            device,
            load_ms,
            threads: threads_on(device, settings),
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
        // 걸리는 시간이 고정된 모델은 NPU를 확인할 때 잰 시간으로 첫 구간의 중간 결과 여부를 정한다.
        if model.fixed_cost
            && device == Device::Npu
            && let Some(check) = self.prefs.check(model)
        {
            // 음성 두 개를 전사한 시간의 합이므로 하나에 걸린 시간으로 나눈다.
            let clips = CLIPS.len() as u64;
            worker.seed(check.audio_ms / clips, check.wall_ms / clips);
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
            .map(|asr| WordAligner::new(asr, |id| self.owner(id).is_some(), |id, words| self.on_words(id, words)))
            .inspect_err(|e| error!("Verbatim", "could not open the aligner: {e}"))
            .ok()
    }

    /// 전사 모델을 닫는다. `recording`은 하는 받아쓰기가 없음을 확인하고 잡은 lock이다. 녹음을 시작하는 쪽도 이 lock을 잡으므로,
    /// 모델이 사라지는 사이에 녹음이 끼어들지 못한다.
    pub(super) fn close_engine(&self, recording: MutexGuard<Option<Recording>>) {
        let engine = self.engine.write().unwrap().take();
        drop(recording);
        drop(engine);
    }

    pub(super) fn sync_labeler(&'static self, reopen: bool) {
        let settings = self.view.settings();
        let wanted = settings.diarize && self.files.installed(catalog::DIARIZER);
        if !wanted {
            self.close_labeler();
        } else if reopen {
            // 기다리는 구간의 화자를 모두 구한 뒤에 닫는다.
            let _recording = self.wait_for_dictation();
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
                let labeler =
                    SpeakerLabeler::new(diarizer, |id| self.owner(id).is_some(), |speakers| self.on_speakers(speakers));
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
        self.stop_labeling();
    }
}

/// 전사 모델이 쓰는 CPU 스레드 수. encoder를 NPU가 맡으면 모델마다 정해 둔 수까지만 쓴다.
fn threads_on(device: Device, settings: &Settings) -> usize {
    let limit = settings.model.npu.and_then(|npu| npu.max_threads).filter(|_| device == Device::Npu);
    limit.map_or(settings.threads, |limit| settings.threads.min(limit))
}

fn millis(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}
