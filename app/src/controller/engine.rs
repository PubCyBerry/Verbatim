//! NPU를 찾고 모델을 열고 닫는다. 모두 모델을 맡은 스레드에서 실행한다.

use std::{
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    catalog::{self, Model, NpuSpec},
    check::{CLIPS, DeviceCheck},
    device::Device,
    fmt,
    lessons::Past,
    say,
    settings::{Change, Settings},
    state::{self, Ready, Segment, WordSource},
};
use verbatim_engine::{
    asr::{Abort, Asr, AsrOptions, FirstRun, Placement, Transcript, Unsaved},
    check,
    diarizer::Diarizer,
    error,
    followup::{SpeakerLabeler, WordAligner},
    info, npu,
    vad::Vad,
    worker::AsrWorker,
};

use super::{
    Controller,
    recording::Recording,
    second::{Opened, Transcriber},
    spawn,
};
use crate::{
    driver::{self, DriverCall, Verdict},
    files, platform,
    prefs::Prefs,
};

/// 가중치를 저장한 뒤에도 남아 있어야 하는 공간. 여는 시간을 줄이려고 저장하는 것이므로 사용자가 쓸 공간을 넉넉히 남긴다.
pub(super) const ROOM_AFTER_SAVING: u64 = 1 << 30;

/// 확인을 통과한 모델을 NPU로 잇달아 이만큼 열지 못하면 실패로 저장하고 더 시도하지 않는다.
const MOST_MISSES: u32 = 3;

/// 시험에서 모델을 늦게 여는 시간(ms).
static OPENS_AFTER: AtomicU64 = AtomicU64::new(0);

/// 이제부터 모델을 이만큼 늦게 연다. 여는 데 오래 걸리는 PC를 흉내 낸다. 제어부를 만들기 전에 부른다.
#[cfg(windows)]
pub fn open_later(wait: Duration) {
    OPENS_AFTER.store(wait.as_millis() as u64, Ordering::Relaxed);
}

/// 열려 있는 전사 모델과 그 모델로 받아쓰는 데 필요한 것.
///
/// 전사 스레드가 모델을 쓰고 있으므로 `worker`를 먼저 정리해야 한다. 필드는 적은 순서대로 정리된다.
pub struct Engine {
    pub model: Model,
    pub worker: AsrWorker,
    /// 전사 모델이 단어 타임스탬프를 내지 못할 때 대신 구하는 정렬 모델.
    pub aligner: Option<WordAligner>,
    /// 전사 스레드와 성능 측정이 쓴다.
    pub asr: Arc<Mutex<Asr>>,
    pub vad: Mutex<Vad>,
    pub supports_words: bool,
}

/// 그래프를 처음 실행하는 동안 드라이버 코드를 실행하고 있음을 적어 둔다.
struct Recorded {
    prefs: &'static Prefs,
    model: Model,
}

impl Recorded {
    fn call(&self, which: u32) -> DriverCall {
        DriverCall::FirstRun(self.model.id.to_owned(), which)
    }
}

impl FirstRun for Recorded {
    fn enter(&self, which: u32) {
        self.prefs.enter(&self.call(which));
    }

    fn exit(&self, which: u32) {
        self.prefs.exit(&self.call(which));
    }
}

impl Controller {
    /// 이 기기의 NPU에서 모델의 encoder를 실행하는 파일.
    pub(super) fn npu_of(&self, model: Model) -> Option<&'static NpuSpec> {
        self.view.read(|s| s.npu_of(model))
    }

    /// NPU를 찾는다. 모델을 열기 전에 해야 한다.
    pub(super) fn init_runtime(&self) {
        self.recover();
        let npu_blocked = self.prefs.npu_blocked();
        let mut found = None;
        if !npu_blocked {
            self.prefs.enter(&DriverCall::Probe);
            match npu::init(&self.dirs.native_libs) {
                Ok(npu) => found = Some(npu.clone()),
                Err(e) => info!("Verbatim", "no NPU: {e}"),
            }
            self.prefs.exit(&DriverCall::Probe);
        }
        if let Some(npu) = &found {
            info!("Verbatim", "compute device: NPU ({})", npu.name);
        }
        self.view.update(|s| {
            // 드라이버가 세대를 알려 주지 않으면 v79로 본다. 다른 세대이면 encoder가 열리지 않아 CPU로 실행한다.
            let hexagon = found.as_ref().map(|npu| npu.hexagon).filter(|&hexagon| hexagon > 0);
            if let Some(hexagon) = hexagon.filter(|&hexagon| hexagon != s.hexagon) {
                s.use_hexagon(hexagon);
                self.refresh_models(s);
            }
            (s.npu, s.npu_blocked) = (found.map(|npu| npu.name), npu_blocked);
        });
    }

    /// 지난 실행이 NPU의 드라이버 코드 때문에 끝났다면 같은 일을 되풀이하지 않게 한다.
    fn recover(&self) {
        let panicked = self.prefs.take_panicked();
        let Some(unfinished) = self.prefs.take_unfinished() else { return };
        let exit = unfinished.exit(&panicked, platform::last_exit);
        let verdict = driver::judge(&unfinished.call, exit, self.prefs.interrupted());
        info!("Verbatim", "previous run ended during {:?}: exit={exit:?} {verdict:?}", unfinished.call);
        if let Verdict::Retry(interrupted) = verdict {
            return self.prefs.set_interrupted(interrupted);
        }
        self.prefs.set_interrupted(None);
        match unfinished.call {
            DriverCall::Probe => {
                self.prefs.block_npu(true);
                self.view.notice(say::app::npu_search_crashed());
            }
            DriverCall::FindGpu(_) => {
                self.gpus.checks.go_blind();
                self.view.notice(say::app::gpu_crashed());
            }
            DriverCall::Gpu { model, gpu, driver } => {
                let Some(model) = Model::by_id(&model) else { return };
                self.block_gpu(model, gpu, driver);
            }
            DriverCall::Open(id) | DriverCall::FirstRun(id, _) => {
                let Some(model) = Model::by_id(&id) else { return };
                self.save_check(model, DeviceCheck::failed(say::app::crashed()));
                self.view.notice(say::app::npu_run_crashed());
            }
        }
    }

    /// NPU를 막아 둔 상태를 푼다. NPU는 앱을 시작할 때 한 번만 찾으므로 앱을 다시 시작해야 적용된다.
    pub(super) fn unblock_npu(&self) {
        self.prefs.block_npu(false);
        self.view.update(|s| s.npu_blocked = false);
        self.view.notice(say::app::npu_after_restart());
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
        if let Some(npu) = self.npu_of(model)
            && self.prefs.note_npu_files(model, self.files.npu_stamp(npu))
        {
            self.view.update(|s| self.refresh_models(s));
        }
        let cpu_only = self.cpu_only.load(Ordering::Relaxed);
        let on_npu = self.view.update(|s| {
            s.engine = state::Engine::Loading { model, checking: false };
            !cpu_only && s.npu.is_some() && s.model(model).fits_npu()
        });
        thread::sleep(Duration::from_millis(OPENS_AFTER.load(Ordering::Relaxed)));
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
                let asr = engine.asr.clone();
                *self.engine.write().unwrap() = Some(engine);
                // 여는 동안 입력란을 떠났으면 모아 둔 말을 다시 받아쓰지 않는다.
                self.stop_rewriting(self.plain_before.load(Ordering::SeqCst));
                self.view.update(|s| {
                    s.engine = state::Engine::Ready(ready);
                    // 가중치는 처음 전사할 때 메모리에 올라오므로 그 전의 값은 보여 주지 않는다.
                    s.memory_bytes = 0;
                    (s.total_audio_ms, s.total_wall_ms) = (0, 0);
                });
                self.save_weights(&asr);
                self.sync_second();
                self.look_for_work();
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

    /// 열려 있는 모델로 전사한다. 도중에 NPU가 실패해 모델이 CPU로 이어서 계산했으면 화면과 스레드 수를 거기에 맞춘다.
    ///
    /// 화면에 적은 모델의 것만 여기로 넣는다. CPU로 연 다른 모델을 넣으면 NPU를 잃은 것으로 보고 검증 결과까지 지운다.
    pub(super) fn run_asr(&self, asr: &Mutex<impl Transcriber>, pcm: &[f32], options: &AsrOptions) -> Transcript {
        let options = &self.with_corrected(options, true);
        self.run_locked(&mut *asr.lock().unwrap(), pcm, options)
    }

    fn run_locked(&self, asr: &mut impl Transcriber, pcm: &[f32], options: &AsrOptions) -> Transcript {
        let result = asr.transcribe(pcm, options);
        self.follow_device(asr);
        result
    }

    /// 전사하는 도중에 NPU나 GPU가 실패해 CPU로 바뀌었으면 화면과 스레드 수를 맞춘다.
    fn follow_device(&self, asr: &mut impl Transcriber) {
        if !asr.on_npu()
            && let Some(threads) = self.lose_npu()
        {
            asr.set_threads(threads);
        }
        if !asr.on_gpu()
            && let Some(threads) = self.lose_gpu()
        {
            asr.set_threads(threads);
        }
    }

    /// 받아쓰기를 거치지 않고 바로 전사한다. `abort`가 켜지면 그만둔다. 모델이 없으면 `None`.
    pub fn transcribe(&self, abort: &Abort, pcm: &[f32], options: &AsrOptions) -> Option<Transcript> {
        let engine = self.engine.read().unwrap();
        let mut asr = engine.as_ref()?.asr.lock().unwrap();
        let own = asr.abort();
        asr.obey(abort);
        let result = self.run_locked(&mut *asr, pcm, options);
        asr.obey(&own);
        Some(result)
    }

    /// 음성 파일이나 다시 받아쓰는 녹음의 구간을 전사할 모델. `chosen`이 없으면 전사 모델이다. 두 번째 값이 `None`이면 전사 모델이다. 쓸 모델이
    /// 열려 있지 않으면 `None`.
    fn import_model(&self, engine: &Engine, chosen: Option<Model>) -> Option<(Model, Option<Arc<Mutex<Asr>>>)> {
        let chosen = chosen.unwrap_or(engine.model);
        if engine.model == chosen { Some((chosen, None)) } else { Some((chosen, Some(self.chosen_asr()?))) }
    }

    /// 음성 파일의 구간을 전사한다. `chosen`은 [`import_model`](Self::import_model)과 같다. `abort`가 켜지면 그만둔다. 모델이 열려 있지 않으면
    /// `None`.
    ///
    /// 전사 스레드의 신호를 함께 쓰면, 말하는 글을 전사하려고 신호를 끌 때 파일을 멈추려던 것까지 꺼진다.
    pub(super) fn run_import(
        &self,
        chosen: Option<Model>,
        abort: &Abort,
        pcm: &[f32],
        options: &AsrOptions,
    ) -> Option<Transcript> {
        let engine = self.engine.read().unwrap();
        let engine = engine.as_ref()?;
        let (model, other) = self.import_model(engine, chosen)?;
        Some(self.hear_with(engine, model, other.as_deref(), abort, pcm, options))
    }

    /// 말한 구간을 전사 스레드 밖에서 다시 듣는다. `second`가 없으면 전사 모델로 듣는다. 나머지는 [`run_import`](Self::run_import)와 같다.
    pub(super) fn run_again(
        &self,
        second: Option<&Opened>,
        abort: &Abort,
        pcm: &[f32],
        options: &AsrOptions,
    ) -> Option<Transcript> {
        let engine = self.engine.read().unwrap();
        let engine = engine.as_ref()?;
        let model = second.map_or(engine.model, |second| second.model);
        Some(self.hear_with(engine, model, second.map(|second| &second.asr), abort, pcm, options))
    }

    /// `other`가 없으면 전사 모델로 듣는다.
    fn hear_with(
        &self,
        engine: &Engine,
        model: Model,
        other: Option<&Mutex<Asr>>,
        abort: &Abort,
        pcm: &[f32],
        options: &AsrOptions,
    ) -> Transcript {
        let options = &self.with_corrected(options, false);
        let first = &*engine.asr;
        let mut asr = other.unwrap_or(first).lock().unwrap();
        let own = asr.abort();
        asr.obey(abort);
        let mut result = asr.transcribe(pcm, options);
        if model.hangul_english {
            asr.find_english(pcm, &mut result, options);
        }
        asr.obey(&own);
        result.model = Some(model);
        if other.is_some() && result.usable() && !result.text.trim().is_empty() && result.words.is_empty() {
            // 낱말의 시각을 내지 못하는 모델의 글이면 전사 모델이 맞춘다. 그것도 못하면 정렬 모델이 나중에 채운다.
            result.words = first.lock().unwrap().align(pcm, result.language.as_deref(), &result.text);
        }
        if other.is_none() {
            self.follow_device(&mut *asr);
        }
        result
    }

    /// 음성 파일의 구간을 묶어 전사해도 되는지 여부. 묶음의 글은 낱말의 시각으로 나누므로, 시각을 바로 구할 수 있어야 한다.
    pub(super) fn can_pack_import(&self, chosen: Option<Model>, options: &AsrOptions) -> bool {
        let engine = self.engine.read().unwrap();
        let Some(engine) = engine.as_ref() else { return false };
        let first = &engine.asr;
        match self.import_model(engine, chosen) {
            Some((_, Some(other))) => {
                let other = other.lock().unwrap();
                let times = other.supports_words || first.lock().unwrap().can_align;
                times && other.can_pack(options)
            }
            Some((_, None)) => {
                let first = first.lock().unwrap();
                first.supports_words && first.can_pack(options)
            }
            None => false,
        }
    }

    /// 정렬 모델이 열려 있으면 낱말의 시각을 구하게 하고 true. 결과는 [`on_words`](Self::on_words)로 받는다.
    pub(super) fn align_import(&self, segment: &Segment, pcm: &[f32]) -> bool {
        let engine = self.engine.read().unwrap();
        let Some(aligner) = engine.as_ref().and_then(|engine| engine.aligner.as_ref()) else { return false };
        aligner.submit(segment.id, pcm.to_vec(), segment.language.clone(), segment.said().to_owned());
        true
    }

    /// 정렬 모델이 있는지 여부.
    pub(super) fn has_aligner(&self) -> bool {
        self.engine.read().unwrap().as_ref().is_some_and(|engine| engine.aligner.is_some())
    }

    /// 열려 있는 모델이 더는 NPU를 쓰지 않는다. 이제 쓸 CPU 스레드 수를 돌려준다. 처음부터 CPU로 열었으면 `None`.
    ///
    /// 메모리가 잠깐 모자라 실패했을 수도 있으므로 확인 결과를 실패로 적지 않고 지운다. 다음에 모델을 열 때 다시 확인한다.
    fn lose_npu(&self) -> Option<usize> {
        // 전사할 때마다 부르므로 상태를 바꾸기 전에 읽어서 확인한다.
        self.view.read(|s| s.ready().is_some_and(|ready| ready.device == Device::Npu)).then_some(())?;
        let (model, threads) = self.view.update(|s| {
            let threads = threads_on(Device::Cpu, &s.settings, s.hexagon);
            let state::Engine::Ready(ready) = &mut s.engine else { return None };
            (ready.device, ready.threads) = (Device::Cpu, threads);
            Some((ready.model, threads))
        })?;
        error!(
            "Verbatim",
            "the NPU failed while transcribing: model={} continues on the CPU, threads={threads}", model.id
        );
        self.prefs.doubt_check(model);
        self.view.update(|s| self.refresh_models(s));
        Some(threads)
    }

    /// 모델을 열고 여는 데 걸린 시간(ms)도 돌려준다. NPU나 GPU로 열지 못하거나 결과가 틀리면 CPU로 연다.
    fn open_model(&'static self, settings: &Settings, on_npu: bool) -> Result<(Asr, u64), String> {
        let model = settings.model;
        let mut started = Instant::now();
        if on_npu {
            self.preload(model, true)?;
            match self.open_on_npu(model, threads_on(Device::Npu, settings, self.view.read(|s| s.hexagon))) {
                Ok(mut asr) => {
                    let load_ms = millis(started);
                    if self.verify(model, &mut asr) {
                        return Ok((asr, load_ms));
                    }
                    self.view.notice(say::app::npu_wrong());
                }
                Err(e) => {
                    error!("Verbatim", "could not load on the NPU, falling back to CPU: {e}");
                    self.miss_npu(model);
                }
            }
            started = Instant::now();
        }
        if let Some(opened) = self.open_on_gpu(settings) {
            return Ok(opened);
        }
        self.preload(model, false)?;
        let asr = self.open_asr(model, settings.threads, Placement::Cpu)?;
        Ok((asr, millis(started)))
    }

    /// NPU로 모델을 열지 못했다. 확인을 통과한 적이 있으면 메모리가 잠깐 모자랐거나 NPU가 다시 시작했을 수 있으므로, 잇달아
    /// [`MOST_MISSES`]번이 되기 전에는 실패로 저장하지 않고 다음에 열 때 다시 시도한다. 처음과 실패로 저장할 때만 알린다.
    fn miss_npu(&self, model: Model) {
        let count = self.prefs.count_miss(model);
        info!("Verbatim", "could not open {} on the NPU: {count:?} in a row, of {MOST_MISSES}", model.id);
        if count.is_none_or(|count| count >= MOST_MISSES) {
            self.save_check(model, DeviceCheck::failed(say::app::cannot_open()));
        }
        self.view.notice(match count {
            None => say::app::npu_failed(),
            Some(1) => say::app::npu_failed_once(),
            Some(MOST_MISSES) => say::app::npu_given_up(),
            Some(_) => return,
        });
    }

    pub(super) fn open_asr(&'static self, model: Model, threads: usize, placement: Placement) -> Result<Asr, String> {
        let store = self.files.packed_dir(model);
        let mut asr = Asr::open_stored(&self.files.path(model), threads, placement, Some(&store))?;
        let learned = &self.learned;
        let past = |wrong: &str, right: &str| learned.lessons(|all| all.past(wrong, right, &learned.key));
        asr.left = Some(Box::new(move |wrong, right| past(wrong, right) == Past::Left));
        Ok(asr)
    }

    /// CPU로 여는 데 필요한 가중치가 모두 파일로 저장되어 있는지 여부.
    pub(super) fn is_stored(&self, model: Model) -> bool {
        Asr::is_saved(&self.files.path(model), &self.files.packed_dir(model), false)
    }

    /// 모델 파일을 미리 읽는다. 다시 놓은 가중치가 파일로 있으면 모델 파일은 거의 쓰지 않는다.
    pub(super) fn preload(&self, model: Model, on_npu: bool) -> Result<(), String> {
        let path = self.files.path(model);
        if Asr::is_saved(&path, &self.files.packed_dir(model), on_npu) {
            return Ok(());
        }
        files::preload(&path).map_err(|e| e.to_string())
    }

    /// 다시 놓은 가중치를 파일로 저장하고, 모델이 메모리 대신 그 파일을 쓰게 한다.
    ///
    /// 파일에서 읽은 메모리는 시스템이 모자랄 때 비울 수 있고, 다음에 모델을 여는 시간도 줄어든다. 저장하는 동안에도 받아쓸 수
    /// 있도록 따로 실행한다. 실패하면 메모리에 있는 것을 계속 쓴다.
    pub(super) fn save_weights(&'static self, asr: &Arc<Mutex<Asr>>) {
        let Some(unsaved) = asr.lock().unwrap().unsaved() else { return };
        let asr = Arc::as_ptr(asr) as usize;
        self.save(unsaved, move || {
            // 저장하는 사이에 다른 모델을 열었을 수 있다. engine의 lock을 잡고 있는 동안에는 모델이 닫히지 않는다.
            let engine = self.engine.read().unwrap();
            let Some(engine) = engine.as_ref().filter(|engine| Arc::as_ptr(&engine.asr) as usize == asr) else {
                return;
            };
            if let Err(e) = engine.asr.lock().unwrap().reopen() {
                error!("Verbatim", "could not use the saved weights: {e}");
            }
        });
    }

    pub(super) fn save(&'static self, unsaved: Unsaved, then: impl FnOnce() + Send + 'static) {
        if self.may_save(&unsaved) {
            spawn("verbatim-store", move || self.store(unsaved, then));
        }
    }

    /// 저장한 뒤에도 공간이 넉넉한지 여부.
    pub(super) fn may_save(&self, unsaved: &Unsaved) -> bool {
        let bytes = unsaved.bytes();
        // 여는 동안 다 썼으면 이름만 바꾸면 된다.
        let fits = bytes == 0 || self.spare_space() >= bytes + ROOM_AFTER_SAVING;
        if !fits {
            info!("Verbatim", "no room to save {}MB of weights", bytes >> 20);
        }
        fits
    }

    /// 가중치를 파일로 저장하고 `then`을 부른다. 다 쓸 때까지 기다린다.
    pub(super) fn store(&self, unsaved: Unsaved, then: impl FnOnce()) {
        let (started, bytes) = (Instant::now(), unsaved.bytes());
        match unsaved.save() {
            Ok(()) => {
                let saved = millis(started);
                then();
                self.view.update(|s| self.refresh_models(s));
                info!(
                    "Verbatim",
                    "weights saved: {}MB in {saved}ms, rss={}MB",
                    bytes >> 20,
                    platform::rss_bytes() >> 20
                );
            }
            Err(e) => error!("Verbatim", "could not save the weights: {e}"),
        }
    }

    /// encoder를 NPU에서 실행하도록 연다. 드라이버 안에서 앱이 종료되면 다음 실행의 [`recover`](Self::recover)가 처리한다.
    fn open_on_npu(&'static self, model: Model, threads: usize) -> Result<Asr, String> {
        let npu = self.npu_of(model).ok_or("no NPU encoder for this model")?;
        let open = DriverCall::Open(model.id.to_owned());
        self.prefs.enter(&open);
        let opened = self.open_asr(model, threads, Placement::Npu(&self.files.npu_dir(npu)));
        self.prefs.exit(&open);
        let mut asr = opened?;
        asr.first_run = Some(Box::new(Recorded { prefs: &self.prefs, model }));
        Ok(asr)
    }

    /// NPU로 연 모델이 올바른 결과를 내는지 확인한다. 통과한 적이 있으면 다시 확인하지 않는다.
    fn verify(&self, model: Model, asr: &mut Asr) -> bool {
        if self.prefs.check(model).is_some_and(|check| check.passed()) {
            self.prefs.clear_misses(model);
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
        let vad = Mutex::new(Vad::new());
        let aligner = self.open_aligner(settings, asr.supports_words);
        let device = match (asr.on_npu(), asr.on_gpu()) {
            (true, _) => Device::Npu,
            (_, true) => Device::Gpu,
            _ => Device::Cpu,
        };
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
            threads: threads_on(device, settings, self.view.read(|s| s.hexagon)),
            supports_style: asr.supports_style,
            words,
        };
        let (abort, supports_words) = (asr.abort(), asr.supports_words);
        let asr = Arc::new(Mutex::new(asr));
        let (transcriber, signal) = (asr.clone(), abort.clone());
        let first = asr.clone();
        let worker = AsrWorker::rewriting(
            move |pcm, options| {
                let mut result = self.run_asr(&transcriber, pcm, options);
                result.model = Some(model);
                result
            },
            move |said, pcm, options, begin| self.rewrite_segment(&first, &signal, said, pcm, options, begin),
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
        Ok((Engine { model, worker, aligner, asr, vad, supports_words }, ready))
    }

    /// 전사 모델이 단어 타임스탬프를 내지 못하면 정렬 모델을 연다. 정렬은 전사 뒤에 따로 실행하므로 CPU에 올린다.
    /// 필요하지 않거나 정렬 모델 파일이 기기에 없으면 `None`.
    fn open_aligner(&'static self, settings: &Settings, supports_words: bool) -> Option<WordAligner> {
        if !settings.word_timestamps || supports_words || !self.files.installed(catalog::ALIGNER) {
            return None;
        }
        // 정렬은 다음 구간의 전사와 겹쳐 실행될 수 있으므로 스레드를 절반만 쓴다.
        let threads = (settings.threads / 2).max(1);
        self.open_asr(catalog::ALIGNER, threads, Placement::Cpu)
            .inspect(|asr| {
                // 정렬 모델은 다음에 열 때부터 파일을 쓴다.
                if let Some(unsaved) = asr.unsaved() {
                    self.save(unsaved, || {});
                }
            })
            .map(|asr| WordAligner::new(asr, |id| self.owner(id).is_some(), |id, words| self.on_words(id, words)))
            .inspect_err(|e| error!("Verbatim", "could not open the aligner: {e}"))
            .ok()
    }

    /// 전사 모델을 닫는다. `recording`은 하는 받아쓰기가 없음을 확인하고 잡은 lock이다. 녹음을 시작하는 쪽도 이 lock을 잡으므로,
    /// 모델이 사라지는 사이에 녹음이 끼어들지 못한다.
    pub(super) fn close_engine(&self, recording: MutexGuard<Option<Recording>>) {
        let engine = self.engine.write().unwrap().take();
        // 다시 열 때까지 한 말은 모아 두므로, 녹음을 시작할 수 있기 전에 바꾼다.
        self.view.update(|s| s.engine = state::Engine::Loading { model: s.settings.model, checking: false });
        drop(recording);
        drop(engine);
        self.finish_second();
    }

    pub(super) fn sync_labeler(&'static self, reopen: bool) {
        let settings = self.view.settings();
        let wanted = settings.diarize && self.files.installed(catalog::DIARIZER);
        if !wanted {
            self.close_labeler();
        } else if reopen {
            // 기다리는 구간의 화자를 모두 구한 뒤에 닫는다.
            let _recording = self.wait_to_swap();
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
                *self.diarizer_weights.lock().unwrap() = Some(diarizer.weights());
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
                self.view.notice(say::app::speakers_failed());
            }
        }
    }

    pub(super) fn close_labeler(&self) {
        // 쓰기 lock을 놓은 뒤에 정리해야 한다. 정리하는 동안 끝난 구간의 결과가 이 lock을 읽을 수 있다.
        let labeler = self.labeler.write().unwrap().take();
        *self.diarizer_weights.lock().unwrap() = None;
        drop(labeler);
        self.stop_labeling();
    }
}

/// 전사 모델이 쓰는 CPU 스레드 수. encoder를 NPU가 맡으면 모델마다 정해 둔 수까지만 쓴다.
fn threads_on(device: Device, settings: &Settings, hexagon: u32) -> usize {
    let limit = settings.model.npu(hexagon).and_then(|npu| npu.max_threads).filter(|_| device == Device::Npu);
    limit.map_or(settings.threads, |limit| settings.threads.min(limit))
}

pub(super) fn millis(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

#[cfg(test)]
mod tests {
    use std::{fs, mem};

    use tempfile::tempdir;
    use verbatim_core::ipc::Event;

    use super::*;
    use crate::platform::Dirs;

    #[test]
    fn a_model_on_the_npu_uses_no_more_threads_than_its_limit() {
        let mut limited = 0;
        for model in catalog::ALL {
            let hexagon = catalog::HEXAGON_V79;
            let limit = model.npu(hexagon).and_then(|npu| npu.max_threads);
            limited += usize::from(limit.is_some());
            for threads in 1..=8 {
                let settings = Settings { model, threads, ..Settings::default() };
                assert_eq!(threads_on(Device::Cpu, &settings, hexagon), threads, "{}", model.id);
                // 사용자가 한도보다 적게 정했으면 그대로 쓴다.
                let expected = limit.map_or(threads, |limit| if threads > limit { limit } else { threads });
                assert_eq!(threads_on(Device::Npu, &settings, hexagon), expected, "{}", model.id);
            }
        }
        assert!(limited > 0, "no model has a limit");
    }

    #[test]
    fn a_checked_model_is_tried_on_the_npu_again_until_it_fails_in_a_row() {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external, models) = (folder("files"), folder("external"), folder("models"));
        fs::create_dir_all(&models).unwrap();
        let controller = Controller::start(Dirs { files, external, models, native_libs: folder("libs") }, "1.0.0");
        controller.settle();
        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink = notices.clone();
        controller.view.attach(Box::new(move |event| {
            if let Event::Notice(text) = event {
                sink.lock().unwrap().push(text);
            }
        }));
        controller.set_visible(true);
        controller.settle();
        let told = || mem::take(&mut *notices.lock().unwrap()).len();
        let model = catalog::DEFAULT;
        let settings = Settings { model, ..Settings::default() };
        // 읽을 수 없는 파일이라 NPU로도 CPU로도 열지 못한다.
        fs::write(controller.files.path(model), b"not a model").unwrap();
        let open = || assert!(controller.open_model(&settings, true).is_err());
        let passed = || controller.prefs.check(model).map(|check| check.passed());
        told();

        controller.save_check(model, DeviceCheck::default());
        let tries: Vec<_> = (0..MOST_MISSES).map(|_| (open(), passed(), told())).collect();
        assert_eq!(tries, [((), Some(true), 1), ((), Some(true), 0), ((), Some(false), 1)]);
        let listed = controller.view.read(|s| s.model(model).npu.as_ref().unwrap().check.clone());
        assert!(!listed.unwrap().passed());

        // 전사하다가 실패해 결과를 지운 모델도 통과한 적이 있는 모델이다.
        controller.save_check(model, DeviceCheck::default());
        controller.prefs.doubt_check(model);
        let tries: Vec<_> = (0..MOST_MISSES).map(|_| (open(), passed(), told())).collect();
        assert_eq!(tries, [((), None, 1), ((), None, 0), ((), Some(false), 1)]);

        // 통과한 적이 없는 모델은 바로 실패로 저장한다. "다시 검증"을 눌러도 같다.
        controller.prefs.remove_check(model);
        open();
        assert_eq!((passed(), told()), (Some(false), 1));
    }

    #[test]
    fn a_model_that_loses_the_npu_goes_on_with_the_cpu() {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external) = (folder("files"), folder("external"));
        let dirs = Dirs { files: files.clone(), external, models: folder("models"), native_libs: folder("libs") };
        let controller = Controller::start(dirs, "1.0.0");
        controller.settle();
        let model = catalog::DEFAULT;
        let other = catalog::ALL.into_iter().find(|&other| other != model).unwrap();
        [model, other].into_iter().for_each(|model| controller.save_check(model, DeviceCheck::default()));
        let ready = |device, threads| {
            let (description, words) = (String::new(), WordSource::Model);
            Ready { model, description, device, load_ms: 1, threads, supports_style: true, words }
        };
        let threads = controller.view.update(|s| {
            s.settings.threads = 6;
            s.engine = state::Engine::Ready(ready(Device::Npu, threads_on(Device::Npu, &s.settings, s.hexagon)));
            s.ready().unwrap().threads
        });
        assert_eq!(threads, 4);

        assert_eq!(controller.lose_npu(), Some(6));
        assert_eq!(controller.view.read(|s| s.ready().cloned()), Some(ready(Device::Cpu, 6)));
        // 실패로 적으면 다음에도 NPU를 쓰지 않는다. 다른 모델의 결과는 그대로다.
        let checks = |prefs: &Prefs| (prefs.check(model), prefs.check(other).is_some());
        assert_eq!(checks(&controller.prefs), (None, true));
        assert_eq!(checks(&Prefs::open(&files, &folder("libs"), "1.0.0")), (None, true));
        assert!(controller.view.read(|s| s.model(model).npu.as_ref().unwrap().check.is_none()));

        // 그다음 전사와, 처음부터 CPU로 연 모델에서는 할 일이 없다.
        controller.save_check(model, DeviceCheck::failed("wrong"));
        assert_eq!(controller.lose_npu(), None);
        assert!(controller.prefs.check(model).is_some());
    }
}
