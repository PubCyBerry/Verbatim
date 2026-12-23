//! 앱의 제어부. 화면의 요청을 받아 모델을 열고, 녹음하고, 파일을 받는다.
//!
//! 모델을 열고 닫는 일은 스레드 하나가 순서대로 한다. 나머지는 요청한 스레드에서 바로 끝나거나 따로 스레드를 만든다.

mod engine;
mod recording;
mod transfers;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use verbatim_core::{
    catalog::Model,
    ipc::Command,
    settings::Change,
    state::{self, State, WordSource},
};
use verbatim_engine::followup::SpeakerLabeler;

use self::{engine::Engine, recording::Recording};
use crate::{
    files::ModelFiles,
    platform::{self, Dirs},
    prefs::Prefs,
    view::View,
};

pub struct Controller {
    pub view: View,
    pub dirs: Dirs,
    prefs: Prefs,
    files: ModelFiles,
    jobs: Sender<Job>,
    /// [`Job::Reload`]가 기다리고 있는지 여부.
    reload_queued: AtomicBool,
    /// 쓰는 동안에는 닫히지 않는다. 쓰기 lock은 바꿔 넣을 때만 잡고, 모델을 정리하는 동안에는 잡지 않는다.
    engine: RwLock<Option<Engine>>,
    /// 전사 모델을 바꿔도 화자 번호가 이어지도록 `engine`과 따로 열고 닫는다.
    labeler: RwLock<Option<SpeakerLabeler>>,
    recording: Mutex<Option<Recording>>,
    /// 다음 구간의 번호.
    next_segment: AtomicI32,
    /// 녹음 권한을 요청하고 답을 기다리는지 여부.
    asking: AtomicBool,
    /// 자동 시험이 CPU로만 실행하도록 했는지 여부. 저장하지 않으므로 앱을 다시 시작하면 NPU를 우선으로 쓴다.
    cpu_only: AtomicBool,
    /// 받고 있는 파일과 그 작업을 멈추는 신호.
    transfers: Mutex<HashMap<&'static str, Arc<AtomicBool>>>,
}

/// 모델을 맡은 스레드가 순서대로 하는 일.
enum Job {
    /// 지금 설정으로 전사 모델을 다시 연다.
    Reload,
    /// 화자 구분 모델을 지금 설정에 맞춰 열거나 닫는다. `reopen`이면 열려 있어도 다시 연다.
    Labeler {
        reopen: bool,
    },
    Delete(Model),
    DeleteNpu(Model),
    /// 앞선 일이 모두 끝났음을 알린다.
    Barrier(Sender<()>),
}

impl Controller {
    /// 제어부를 만들고 모델을 열기 시작한다. 제어부는 프로세스가 끝날 때까지 없어지지 않는다.
    pub fn start(dirs: Dirs, app_version: &str) -> &'static Self {
        let prefs = Prefs::open(&dirs.files, app_version);
        let files = ModelFiles::open(dirs.models.clone());
        let mut state = State::new(prefs.settings());
        state.max_threads = platform::cores();
        state.settings.fit_threads(state.max_threads);
        state.models_dir = files.dir().display().to_string();
        let (jobs, queue) = mpsc::channel();
        let controller: &'static Self = Box::leak(Box::new(Self {
            view: View::new(state),
            dirs,
            prefs,
            files,
            jobs,
            reload_queued: AtomicBool::new(false),
            engine: RwLock::new(None),
            labeler: RwLock::new(None),
            recording: Mutex::new(None),
            next_segment: AtomicI32::new(0),
            asking: AtomicBool::new(false),
            cpu_only: AtomicBool::new(false),
            transfers: Mutex::default(),
        }));
        controller.view.update(|s| controller.refresh_models(s));
        controller.reload();
        controller.send(Job::Labeler { reopen: false });
        spawn("verbatim-engine", move || controller.run_jobs(queue));
        controller
    }

    fn run_jobs(&'static self, queue: Receiver<Job>) {
        self.init_runtime();
        for job in queue {
            match job {
                Job::Reload => {
                    // 여는 동안 다시 요청하면 그때의 설정으로 한 번 더 연다.
                    self.reload_queued.store(false, Ordering::SeqCst);
                    self.open_engine();
                }
                Job::Labeler { reopen } => self.sync_labeler(reopen),
                Job::Delete(model) => self.delete(model),
                Job::DeleteNpu(model) => self.delete_npu(model),
                Job::Barrier(done) => {
                    let _ = done.send(());
                }
            }
        }
    }

    fn send(&self, job: Job) {
        self.jobs.send(job).expect("the engine thread never ends");
    }

    /// 지금 설정으로 전사 모델을 다시 연다. 기다리는 요청은 시작할 때 설정을 읽으므로 하나면 된다.
    pub fn reload(&self) {
        if !self.reload_queued.swap(true, Ordering::SeqCst) {
            self.send(Job::Reload);
        }
    }

    /// 지금까지 요청한 일이 모두 끝날 때까지 기다린다.
    pub fn settle(&self) {
        let (done, settled) = mpsc::channel();
        self.send(Job::Barrier(done));
        let _ = settled.recv();
    }

    /// 화면의 요청을 처리한다.
    pub fn act(&'static self, command: Command) {
        match command {
            Command::Start => self.start_microphone(),
            Command::Stop => self.stop(),
            Command::Clear => self.clear(),
            Command::Change(change) => self.change([change]),
            Command::Download(model) => self.download(model),
            Command::CancelDownload(model) => self.cancel_transfer(model.id),
            Command::Delete(model) => self.send(Job::Delete(model)),
            Command::DownloadNpu(model) => self.download_npu(model),
            Command::CancelNpuDownload(model) => {
                if let Some(npu) = model.npu {
                    self.cancel_transfer(npu.dir_name);
                }
            }
            Command::DeleteNpu(model) => self.send(Job::DeleteNpu(model)),
            Command::RecheckNpu(model) => self.recheck_npu(model),
            Command::UnblockNpu => self.unblock_npu(),
            Command::OpenUrl(url) => platform::open_url(url),
            Command::Leave => platform::leave(),
            Command::ThemeChanged => platform::refresh_look(),
            Command::Drawn => platform::report_drawn(),
        }
    }

    /// 설정을 바꿔 저장하고, 모델을 다시 열어야 하는 설정이면 다시 연다.
    ///
    /// 언어, 모드, 중간 결과는 다음 전사부터, 입력 설정(VAD, 증폭, 스테레오)은 다음 녹음부터 적용된다.
    pub fn change(&self, changes: impl IntoIterator<Item = Change>) {
        self.apply(changes, false);
    }

    /// 설정을 바꾸고 모델을 다시 연다. `cpu_only`면 NPU가 있어도 CPU로 연다.
    pub fn reopen_with(&self, changes: impl IntoIterator<Item = Change>, cpu_only: bool) {
        let changed = self.cpu_only.swap(cpu_only, Ordering::SeqCst) != cpu_only;
        self.apply(changes, changed);
    }

    fn apply(&self, changes: impl IntoIterator<Item = Change>, reopen: bool) {
        let (before, after) = self.view.update(|s| {
            let before = s.settings.clone();
            changes.into_iter().for_each(|change| s.settings.apply(change));
            s.settings.fit_threads(s.max_threads);
            (before, s.settings.clone())
        });
        if after != before {
            self.prefs.save_settings(&after);
        }
        let threads_changed = after.threads != before.threads;
        if after.diarize != before.diarize || threads_changed {
            self.send(Job::Labeler { reopen: threads_changed });
        }
        if reopen || after.model != before.model || threads_changed {
            self.reload();
        } else if after.word_timestamps != before.word_timestamps {
            let supports_words = self.engine.read().unwrap().as_ref().is_some_and(|e| e.supports_words);
            if supports_words {
                self.view.update(|s| {
                    if let state::Engine::Ready(ready) = &mut s.engine {
                        ready.words = if after.word_timestamps { WordSource::Model } else { WordSource::Off };
                    }
                });
            } else {
                // 정렬 모델을 열거나 닫아야 한다.
                self.reload();
            }
        }
    }

    /// 메시지를 모두 지운다. 전사를 기다리던 구간도 버리고 화자 번호도 처음부터 다시 매긴다.
    pub fn clear(&self) {
        if let Some(engine) = &*self.engine.read().unwrap() {
            engine.worker.cancel_all();
            if let Some(aligner) = &engine.aligner {
                aligner.cancel_all();
            }
        }
        if let Some(labeler) = &*self.labeler.read().unwrap() {
            labeler.reset();
        }
        self.view.clear_segments();
        self.view.update(|s| (s.total_audio_ms, s.total_wall_ms) = (0, 0));
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    thread::Builder::new().name(name.to_owned()).spawn(run).expect("a thread can be started")
}
