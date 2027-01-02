//! 앱의 제어부. 화면의 요청을 받아 모델을 열고, 녹음하고, 파일을 받는다.
//!
//! 모델을 열고 닫는 일은 스레드 하나가 순서대로 한다. 나머지는 요청한 스레드에서 바로 끝나거나 따로 스레드를 만든다.

mod again;
mod compare;
mod dividing;
mod editing;
mod ending;
mod engine;
mod english;
mod gpu;
mod import;
mod picked;
mod playing;
mod recognizing;
mod recording;
mod redivide;
mod rehear;
mod sending;
mod session;
mod taping;
mod transfers;
mod turn;
mod update;
mod writer;

use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, RwLock,
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use verbatim_core::{
    catalog::{self, Model},
    fix,
    habits::TalkPermit,
    ipc::{Command, Event},
    keyboard::{Field, Setup},
    keys::Shared,
    lessons::{self, Lessons},
    manner::is_ending,
    mishear::Offer,
    people::Ears,
    record::{Keep, Record, Source},
    say,
    settings::{Change, Settings},
    state::{self, State},
    work::Work,
};
use verbatim_engine::{asr::Abort, diarizer::DiarizerWeights, error, followup::SpeakerLabeler, info};

#[cfg(target_os = "android")]
pub use self::update::Unfinished;
use self::{
    compare::{Comparing, Heard},
    engine::Engine,
    gpu::Gpus,
    import::Importer,
    recording::{Backlog, Recording},
    session::{Fixed, Sessions},
    taping::Taping,
    writer::Desk,
};
#[cfg(windows)]
pub use self::{engine::open_later, gpu::Devices};
use crate::{
    autotest::Runner,
    files::{ModelFiles, remove_old_vad},
    gpu_checks::GpuChecks,
    learned::Learned,
    people::Voices,
    platform::{self, Dirs, Permission},
    prefs::{Prefs, TOLD_MANNER},
    records::Records,
    sent,
    view::{Listener, View},
};

/// 그만 기다려도 되는지 보는 간격.
const GLANCE: Duration = Duration::from_millis(20);

/// 화면과 음성 키보드를 모두 닫은 채로 이만큼 지나면 모델을 닫는다.
const REST_AFTER: Duration = Duration::from_secs(180);

pub struct Controller {
    pub view: View,
    pub dirs: Dirs,
    prefs: Prefs,
    records: Mutex<Records>,
    learned: Learned,
    sessions: Mutex<Sessions>,
    /// `sessions`에서 기다리던 일이 끝났을 수 있음을 알린다.
    settled: Condvar,
    files: ModelFiles,
    jobs: Sender<Job>,
    /// [`Job::Reload`]가 기다리고 있는지 여부.
    reload_queued: AtomicBool,
    /// 쓰는 동안에는 닫히지 않는다. 쓰기 lock은 바꿔 넣을 때만 잡고, 모델을 정리하는 동안에는 잡지 않는다.
    engine: RwLock<Option<Engine>>,
    /// 처음 글을 얻고 다시 받아쓰기 시작한 마지막 구간의 번호.
    rewriting: AtomicI32,
    /// 번호가 이보다 작은 구간은 다시 받아쓰지 않는다. 모델이 열리기 전에 정한 것을 연 뒤에 넘긴다.
    plain_before: AtomicI32,
    /// 전사 모델을 바꿔도 화자 번호가 이어지도록 `engine`과 따로 열고 닫는다.
    labeler: RwLock<Option<SpeakerLabeler>>,
    /// `labeler`가 쓰는 가중치. 음성 파일의 화자를 구하는 모델과 함께 쓴다.
    diarizer_weights: Mutex<Option<DiarizerWeights>>,
    recording: Mutex<Option<Recording>>,
    /// 마지막으로 마이크를 놓은 때.
    released: Mutex<Option<Instant>>,
    /// 자동 시험이 넣는 음성에서는 처음부터 중간 결과를 드물게 뽑는다.
    pub rare_partials: AtomicBool,
    /// 앱에서 말하는 소리를 적는 곳.
    taping: Mutex<Taping>,
    /// 다음 구간의 번호.
    next_segment: AtomicI32,
    /// 모델이 열리기를 기다리며 모으고 있거나, 모은 것을 넣고 있는 음성.
    backlog: Mutex<Option<Backlog>>,
    /// 되돌릴 수 있는, 마지막에 고친 글.
    fixed: Mutex<Option<Fixed>>,
    /// 기록을 다시 정리하거나 되돌리는 동안 잡는다.
    tidying: Mutex<()>,
    /// 음성 모델을 견주고 있으면 멈추는 신호.
    comparing: Mutex<Option<Comparing>>,
    /// 녹음 권한을 요청하고 답을 기다리는 일.
    asking: Mutex<Option<Asking>>,
    /// 음성 키보드에서 녹음 권한이 없다는 것을 눌러 앱을 열었으면 그 일. 앱이 앞으로 나오면 묻는다.
    owes_asking: Mutex<Option<Asking>>,
    /// 음성 키보드에서 방금 사진을 볼 수 없다고 알렸는지 여부.
    told_images: AtomicBool,
    /// 그 알림을 눌러 앱을 열었는지 여부. 앱이 앞으로 나오면 묻는다.
    owes_images: AtomicBool,
    /// 받아쓰고 있는 회의.
    meeting: Mutex<Option<ending::Meeting>>,
    /// 녹음을 끝낼지 물었는데 답이 없어 스스로 멈췄는지 여부.
    lapsed: AtomicBool,
    /// 사진을 볼 수 있게 허용해 달라고 묻고 답을 기다리는지 여부.
    asking_for_images: AtomicBool,
    /// 하던 일을 두고 앱을 가려, 다시 보일 때 알림 권한을 물어야 하는지 여부.
    owes_notifications: AtomicBool,
    /// 음성 키보드를 켜는 시스템의 설정을 열었는지 여부. 켜고 돌아오면 고르는 창을 이어서 연다.
    turning_on_keyboard: AtomicBool,
    /// 음성 키보드에서 앱을 열어, 짚어 주는 것을 다음에 앱을 열 때로 미뤘는지 여부.
    guide_waits: AtomicBool,
    /// 음성 키보드가 글을 적는 입력란.
    field: Mutex<Field>,
    /// 음성 키보드로 방금 한 말의 소리.
    echo: Mutex<rehear::Echo>,
    /// 방금 한 말을 다른 언어로 다시 받아쓰고 있으면 멈추는 신호.
    rehearing: Mutex<Option<Abort>>,
    /// 오래 쓰지 않아 모델을 닫아 두었는지 여부.
    resting: AtomicBool,
    /// 자동 시험이 CPU로만 실행하도록 했는지 여부. 저장하지 않으므로 앱을 다시 시작하면 NPU를 우선으로 쓴다.
    cpu_only: AtomicBool,
    /// PC의 GPU.
    gpus: Gpus,
    /// 받고 있는 파일과 그 작업을 멈추는 신호.
    transfers: Mutex<HashMap<&'static str, transfers::Moving>>,
    /// 사용자가 시킨 앱의 업데이트.
    updating: update::Updating,
    /// 언어 모델.
    writer: Desk,
    /// 음성 파일 받아쓰기.
    importer: Importer,
    /// 말을 마친 기록의 화자를 저절로 다시 나누는 스레드가 있는지 여부.
    redividing: Mutex<bool>,
    /// 이름을 붙인 사람의 목소리.
    voices: Voices,
    /// 목소리의 특징을 구하는 모델. 없으면 사람을 알아보지 않는다.
    ears: RwLock<Option<Arc<dyn Ears>>>,
    /// 녹음을 다시 들어야 하는 일.
    hearing: Mutex<Vec<recognizing::Due>>,
    /// 소리를 듣는 스레드에 하는 부탁.
    player: Sender<playing::Ask>,
    /// 자동 시험.
    pub autotests: Runner,
}

/// 녹음 권한이 있어야 하는 일.
#[derive(Clone, Copy)]
enum Asking {
    /// 받아쓰기. `resume`이면 방금 끝난 기록에 이어 쓴다.
    Dictation { resume: bool },
    /// 음성 모델을 견줄 말.
    Comparison,
    /// 음성 키보드에서 받아쓰기. 다른 앱에서 마이크를 눌렀으면 그때를 적는다. 쓰던 앱으로 돌아가고, 듣는 것은 음성 키보드가 한다.
    Keyboard { pressed: Option<Instant> },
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
    DeletePacked(Model),
    DeleteNpu(Model),
    /// 이 음성을 받은 음성 모델마다 받아쓴다.
    Compare(Heard),
    /// 화면과 음성 키보드가 모두 닫혔다.
    Hidden,
    /// 쉬는 동안 그래픽 메모리를 내놓는다.
    YieldGpu,
    /// 앞선 일이 모두 끝났음을 알린다.
    Barrier(Sender<()>),
}

impl Controller {
    /// 제어부를 만들고 모델을 열기 시작한다. 제어부는 프로세스가 끝날 때까지 없어지지 않는다.
    pub fn start(dirs: Dirs, app_version: &str) -> &'static Self {
        let prefs = Prefs::open(&dirs.files, &dirs.native_libs, app_version);
        // panic이 앱을 끝내지 않는 PC에서 적으면 그 뒤에 난 드라이버의 오류까지 panic으로 보게 된다.
        if cfg!(target_os = "android") {
            prefs.record_panics();
        }
        let gpus = Gpus::new(GpuChecks::open(&dirs.files, app_version));
        let records = Mutex::new(Records::start(&dirs.files));
        let learned = Learned::open(&dirs.files);
        let voices = Voices::open(&dirs.files, learned.key);
        let files = ModelFiles::open(dirs.models.clone());
        remove_old_vad(&dirs.files);
        picked::drop_copy(&dirs.files);
        // 보낸 뒤 앱이 끝났으면 그때 지우지 못했다.
        sent::tidy(&dirs.external, sent::KEPT);
        let mut state = State::new(prefs.settings());
        state.max_threads = platform::cores();
        state.settings.fit_threads(state.max_threads);
        state.models_dir = files.dir().display().to_string();
        state.locale = say::pick(state.settings.locale, &platform::language_tags());
        say::choose(state.locale);
        state.reading_records = true;
        if !platform::storage_ready() || catalog::ALL.into_iter().any(|model| files.installed(model)) {
            // 모델을 열기 전에도 말할 수 있게 한다.
            state.engine = state::Engine::Loading { model: state.settings.model, checking: false };
        }
        let (jobs, queue) = mpsc::channel();
        let (writer, questions) = Desk::new();
        let (player, asks) = mpsc::channel();
        let controller: &'static Self = Box::leak(Box::new(Self {
            view: View::new(state),
            dirs,
            prefs,
            records,
            learned,
            sessions: Mutex::default(),
            settled: Condvar::new(),
            files,
            jobs,
            reload_queued: AtomicBool::new(false),
            engine: RwLock::new(None),
            rewriting: AtomicI32::new(-1),
            plain_before: AtomicI32::new(0),
            labeler: RwLock::new(None),
            diarizer_weights: Mutex::new(None),
            recording: Mutex::new(None),
            released: Mutex::new(None),
            rare_partials: AtomicBool::new(false),
            taping: Mutex::default(),
            next_segment: AtomicI32::new(0),
            backlog: Mutex::default(),
            fixed: Mutex::default(),
            tidying: Mutex::default(),
            comparing: Mutex::default(),
            asking: Mutex::default(),
            owes_asking: Mutex::default(),
            guide_waits: AtomicBool::default(),
            told_images: AtomicBool::default(),
            owes_images: AtomicBool::default(),
            meeting: Mutex::default(),
            lapsed: AtomicBool::default(),
            asking_for_images: AtomicBool::default(),
            owes_notifications: AtomicBool::default(),
            turning_on_keyboard: AtomicBool::default(),
            field: Mutex::default(),
            echo: Mutex::default(),
            rehearing: Mutex::default(),
            resting: AtomicBool::new(false),
            cpu_only: AtomicBool::new(false),
            gpus,
            transfers: Mutex::default(),
            updating: update::Updating::default(),
            writer,
            importer: Importer::default(),
            redividing: Mutex::default(),
            voices,
            ears: RwLock::new(None),
            hearing: Mutex::default(),
            player,
            autotests: Runner::default(),
        }));
        controller.view.update(|s| controller.refresh_models(s));
        controller.choose_installed_writer();
        controller.show_records();
        controller.show_dictionary();
        controller.show_phrases();
        controller.show_people();
        controller.show_lessons();
        controller.pause_learning();
        controller.save_learned();
        controller.tidy_records();
        let reading = spawn("verbatim-records", move || {
            controller.read_records();
            controller.begin_guide();
            controller.look_for_work();
        });
        if cfg!(test) {
            reading.join().expect("the records can be read");
        }
        controller.drop_copies();
        platform::schedule_updates(controller.view.settings().updates);
        spawn("verbatim-update", move || crate::update::tidy(&controller.dirs.files, crate::VERSION));
        controller.reload();
        controller.send(Job::Labeler { reopen: false });
        spawn("verbatim-engine", move || controller.run_jobs(queue));
        spawn("verbatim-writer", move || controller.run_writer(questions));
        spawn("verbatim-player", move || controller.run_player(asks));
        controller
    }

    fn run_jobs(&'static self, queue: Receiver<Job>) {
        self.init_runtime();
        self.wait_for_storage();
        loop {
            let hidden = !self.view.visible() && self.engine.read().unwrap().is_some();
            let next = if hidden {
                queue.recv_timeout(REST_AFTER)
            } else {
                queue.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            let job = match next {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => {
                    self.rest();
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match job {
                Job::Reload => {
                    let recording = self.wait_to_swap();
                    // 여는 동안 다시 요청하면 그때의 설정으로 한 번 더 연다.
                    self.reload_queued.store(false, Ordering::SeqCst);
                    self.open_engine(recording);
                }
                Job::Labeler { reopen } => self.sync_labeler(reopen),
                Job::Delete(model) => self.delete(model),
                Job::DeletePacked(model) => self.delete_packed(model),
                Job::DeleteNpu(model) => self.delete_npu(model),
                Job::Compare(heard) => self.run_comparison(heard),
                Job::Hidden => self.trim(),
                Job::YieldGpu => self.trim_gpu(),
                Job::Barrier(done) => {
                    let _ = done.send(());
                }
            }
        }
    }

    /// 모델을 둔 저장소가 연결될 때까지 기다린다. 휴대폰을 켜고 잠금을 푼 직후에는 아직 연결되지 않았을 수 있고, 그때 보면 받은 모델이 하나도
    /// 없는 것으로 보인다.
    fn wait_for_storage(&'static self) {
        if platform::storage_ready() {
            return;
        }
        let started = Instant::now();
        info!("Verbatim", "waiting for the shared storage");
        self.view.update(|s| s.engine = state::Engine::Loading { model: s.settings.model, checking: false });
        let mut pause = Duration::from_millis(100);
        while !platform::storage_ready() {
            thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_secs(1));
        }
        info!("Verbatim", "the shared storage is ready after {}ms", started.elapsed().as_millis());
        // 처음에 하지 못한 뒷정리를 한다.
        ModelFiles::open(self.dirs.models.clone());
        self.view.update(|s| self.refresh_models(s));
        self.choose_installed_writer();
    }

    fn send(&self, job: Job) {
        self.jobs.send(job).expect("the engine thread never ends");
    }

    /// 하던 받아쓰기와 전사가 끝나면 지금 설정으로 전사 모델을 다시 연다. 기다리는 요청은 시작할 때 설정을 읽으므로 하나면 된다.
    pub fn reload(&self) {
        if !self.reload_queued.swap(true, Ordering::SeqCst) {
            self.send(Job::Reload);
        }
    }

    /// 화면이 보이거나 가려졌다.
    pub fn set_visible(&'static self, visible: bool) {
        self.view.set_visible(visible);
        self.follow_user();
        if visible {
            self.follow_locale();
            self.tidy_records();
            self.look_for_work();
            self.go_on_updating();
        } else {
            if !self.view.read(|s| Work::of(s).idle()) {
                self.owes_notifications.store(true, Ordering::SeqCst);
            }
            if self.guide_waits.swap(false, Ordering::SeqCst) {
                self.view.update(|s| s.guide = true);
            }
            self.drop_trashed();
            self.voices.forget_removed();
            self.hide_comparison();
            self.ask_player(playing::Ask::Hidden);
        }
    }

    /// 화면의 글을 고른 언어나 휴대폰의 언어로 적는다. 앱을 보지 않는 동안 시스템의 설정에서 언어를 바꿨을 수 있다.
    fn follow_locale(&self) {
        let locale = say::pick(self.view.settings().locale, &platform::language_tags());
        // 상태를 받은 화면이 바로 새 언어로 글을 만든다.
        say::choose(locale);
        self.view.update(|s| s.locale = locale);
    }

    /// lock을 잡은 채 panic이 나서 더 쓸 수 없는지 여부. 그대로 두면 그 lock을 다음에 잡는 스레드에서 다시 panic이 난다.
    /// 새 lock을 더하면 여기에도 넣는다.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn is_broken(&self) -> bool {
        self.view.is_broken()
            || self.prefs.is_broken()
            || self.gpus.is_broken()
            || self.learned.is_broken()
            || self.writer.is_broken()
            || self.records.is_poisoned()
            || self.sessions.is_poisoned()
            || self.engine.is_poisoned()
            || self.importer.chosen.is_broken()
            || self.redividing.is_poisoned()
            || self.voices.is_broken()
            || self.ears.is_poisoned()
            || self.hearing.is_poisoned()
            || self.labeler.is_poisoned()
            || self.recording.is_poisoned()
            || self.released.is_poisoned()
            || self.taping.is_poisoned()
            || self.backlog.is_poisoned()
            || self.fixed.is_poisoned()
            || self.tidying.is_poisoned()
            || self.comparing.is_poisoned()
            || self.asking.is_poisoned()
            || self.meeting.is_poisoned()
            || self.field.is_poisoned()
            || self.transfers.is_poisoned()
            || self.updating.is_broken()
    }

    /// 음성 키보드가 열렸거나 닫혔다.
    pub fn set_keyboard(&'static self, listener: Option<Listener>) {
        let open = listener.is_some();
        self.view.set_keyboard(listener);
        self.follow_user();
        if open {
            self.follow_locale();
            self.tidy_records();
        } else {
            self.look_for_work();
        }
    }

    /// 화면이 없어져도 프로세스가 남아 있어야 하는지 여부. 음성 키보드는 앱과 같은 프로세스에서 실행된다.
    pub fn in_use(&self) -> bool {
        self.view.visible() || self.is_working()
    }

    /// 화면이나 음성 키보드가 닫혀도 이어 갈 일이 있는지 여부.
    pub fn is_working(&self) -> bool {
        !self.view.work().idle()
            || self.view.read(|s| s.benchmarking)
            || self.busy()
            || self.is_comparing()
            || self.writer.busy()
    }

    /// 듣고 있거나 전사, 정렬, 화자 구분이 남은 받아쓰기가 있는지 여부.
    pub fn busy(&self) -> bool {
        self.sessions.lock().unwrap().busy()
    }

    /// 받아쓰기와 그 뒤의 전사, 정렬, 화자 구분이 모두 끝날 때까지 기다린다. 돌려준 lock을 잡고 있는 동안에는 새로 시작하지 못한다.
    fn wait_for_dictation(&self) -> MutexGuard<'_, Option<Recording>> {
        self.wait_while(Sessions::busy)
    }

    /// 모델을 바꾸거나 닫기 전에, 그 모델로 하는 일이 끝날 때까지 기다린다. 모델을 맡은 스레드만 부른다.
    ///
    /// 전사 모델이 없을 때 듣고 있는 받아쓰기는 모델이 열리기를 기다리므로 빼고 기다린다. 서로 기다리면 끝나지 않는다.
    fn wait_to_swap(&self) -> MutexGuard<'_, Option<Recording>> {
        let closed = self.engine.read().unwrap().is_none();
        self.wait_while(if closed { Sessions::owes } else { Sessions::busy })
    }

    fn wait_while(&self, busy: fn(&Sessions) -> bool) -> MutexGuard<'_, Option<Recording>> {
        loop {
            let sessions = self.sessions.lock().unwrap();
            drop(self.settled.wait_while(sessions, |sessions| busy(sessions)).unwrap());
            let recording = self.recording.lock().unwrap();
            if !busy(&self.sessions.lock().unwrap()) {
                return recording;
            }
        }
    }

    fn follow_user(&self) {
        if !self.view.visible() {
            self.send(Job::Hidden);
        } else {
            self.wake();
        }
    }

    /// 오래 쓰지 않아 닫아 둔 모델을 다시 연다.
    fn wake(&self) {
        if self.resting.swap(false, Ordering::SeqCst) {
            self.reload();
            self.send(Job::Labeler { reopen: false });
        }
    }

    /// 하는 일이 없으면 모델은 열어 둔 채 계산에 쓰는 메모리만 돌려준다.
    fn trim(&'static self) {
        let _recording = self.recording.lock().unwrap();
        if !self.in_use()
            && let Some(engine) = &*self.engine.read().unwrap()
        {
            // 단어 경계 head와, NPU에서 실행하다가 CPU로 바뀐 encoder의 가중치는 연 뒤에 생긴다.
            self.save_weights(&engine.asr);
            engine.asr.lock().unwrap().trim();
        }
    }

    /// 하는 일이 없으면 모델을 닫아 메모리를 돌려준다. 사용자가 다시 열면 모델도 다시 연다.
    ///
    /// 음성 키보드는 시스템이 계속 실행해 두므로, 닫지 않으면 휴대폰을 쓰는 내내 모델이 메모리를 차지한다.
    fn rest(&self) {
        let recording = self.recording.lock().unwrap();
        if self.in_use() {
            return;
        }
        info!("Verbatim", "closing the models after {}s without use", REST_AFTER.as_secs());
        self.close_engine(recording);
        self.close_labeler();
        self.resting.store(true, Ordering::SeqCst);
        // 닫는 사이에 다시 열었거나 말하기 시작했을 수 있다.
        if self.view.visible() || self.busy() {
            self.wake();
        }
    }

    /// 처음 쓰는 사람이면 다음에 누를 것을 짚어 준다. 기록이 있으면 이미 쓰는 사람이다.
    fn begin_guide(&self) {
        if self.records.lock().unwrap().summaries().is_empty() && !self.prefs.guide_stopped() {
            self.view.update(|s| s.guide = true);
        }
    }

    /// 시스템에서 음성 키보드를 켜고 골랐는지, 녹음을 허용했는지 다시 읽는다.
    pub fn refresh_keyboard(&self) {
        let (setup, autofill) = (platform::keyboard_setup(), platform::autofill_name());
        let hears = platform::allowed(Permission::Microphone);
        self.view.update(|s| (s.keyboard, s.autofill, s.hears) = (setup, autofill, hears));
        self.refresh_images();
    }

    /// 앱의 창이 다시 초점을 얻었다. 시스템의 창에서 키보드를 켜거나 고르고 돌아왔을 수 있다.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn on_focused(&self) {
        self.refresh_keyboard();
        // 켜기만 해서는 쓸 수 없으므로 고르는 창을 이어서 연다. 켜지 않고 돌아왔으면 그만둔 것이다.
        let turned_on = self.turning_on_keyboard.swap(false, Ordering::SeqCst);
        if turned_on && self.view.read(|s| s.keyboard) == Setup::On {
            platform::set_up_keyboard();
        }
    }

    /// 찍은 화면을 알아차릴 수 있는지 다시 읽는다.
    pub(super) fn refresh_images(&self) {
        let sees = platform::allowed(Permission::Images);
        self.view.update(|s| s.sees_images = sees);
    }

    /// 사진을 볼 수 없어 찍은 화면을 붙여넣지 못한다고 음성 키보드에서 알려야 하는지 여부. 한 번만 참이다. 알린 것을 눌러 앱을 열면
    /// 시스템의 창으로 묻는다.
    pub fn tells_of_images(&self) -> bool {
        self.refresh_keyboard();
        let blind = self.view.read(|s| s.settings.screenshots && !s.sees_images && s.keyboard == Setup::Chosen);
        let tells = blind && self.prefs.first_image_notice();
        self.told_images.store(tells, Ordering::SeqCst);
        tells
    }

    /// 지금까지 요청한 일이 모두 끝날 때까지 기다린다.
    #[cfg(test)]
    pub fn settle(&self) {
        self.settle_unless(|| false);
    }

    /// 지금까지 요청한 일이 모두 끝나거나 `give_up`이 참이 될 때까지 기다린다. 그만 기다려도 요청한 일은 이어진다.
    pub fn settle_unless(&self, give_up: impl Fn() -> bool) {
        let (done, settled) = mpsc::channel();
        self.send(Job::Barrier(done));
        while settled.recv_timeout(GLANCE) == Err(RecvTimeoutError::Timeout) && !give_up() {}
    }

    /// 화면의 요청을 처리한다.
    pub fn act(&'static self, command: Command) {
        match command {
            Command::Start { resume } => self.start_microphone(resume),
            Command::Stop => self.stop(),
            Command::GoOn => self.go_on(),
            Command::Discard => self.discard(Source::App),
            Command::Change(change) => {
                if change == Change::Screenshots(true) {
                    platform::skip_screenshots();
                }
                self.change([change]);
                self.refresh_images();
            }
            // 단축키를 지켜보는 쪽이 먼저 가져간다.
            Command::PickShortcut | Command::PickedShortcut(_) => {}
            Command::Compare(request) => self.compare(request),
            Command::Busy(busy) => self.view.set_busy(busy),
            Command::OpenRecord(id) => {
                let open = self.imported(id).or_else(|| self.copying_record(id));
                if let Some(record) = open.or_else(|| self.records.lock().unwrap().load(id)) {
                    self.view.answer(Event::Record(Box::new(record.for_screen())));
                }
            }
            Command::Play(play) => self.ask_player(playing::Ask::Play(play)),
            Command::PickFile => self.pick_file(),
            Command::StopImport => self.stop_import(),
            Command::TranscribeAgain { record, model } => {
                self.transcribe_again(record, model);
            }
            Command::Send(parcel) => self.send_out(parcel),
            Command::DeleteRecord(id) => self.delete_record(id),
            Command::RestoreRecord => self.restore_record(),
            Command::TrimRecord(id) => self.trim_record(id),
            Command::UndoTrim(id) => self.undo_trim(id),
            Command::ClearRecords => {
                self.clear_records();
                self.forget_words();
            }
            Command::ForgetWords => self.forget_words(),
            Command::ForgetLesson { wrong, right } => {
                let habits = &self.learned.memory.habits;
                habits.change_manner(|manner| _ = manner.forget(&wrong, &right));
                self.change_lessons(|lessons| {
                    lessons.forget(&wrong, &right);
                    true
                });
            }
            Command::RestoreLesson(lesson) => {
                let mut ending = false;
                let habits = &self.learned.memory.habits;
                habits.change_manner(|manner| ending = manner.restore(&lesson.wrong, &lesson.right));
                self.change_lessons(|lessons| {
                    if !ending {
                        lessons.restore(lesson);
                    }
                    !ending
                });
            }
            Command::Search(query) => {
                self.records.lock().unwrap().asked = Some(query);
                self.answer_search();
            }
            Command::MarkOwn { record, speaker } => self.mark_own(record, speaker),
            Command::NameSpeaker { record, speaker, name } => self.name_speaker(record, speaker, &name),
            Command::MoveSpeaker { record, from, to, reach } => {
                self.move_speaker(record, |record| record.move_speaker(from, to, reach));
            }
            Command::UndoMoveSpeaker(record) => self.move_speaker(record, Record::undo_move),
            Command::UseSaid { record, segment, said } => self.use_said(record, segment, said),
            Command::FixText { record, segment, start, end, old, text, listed } => {
                self.fix_text(record, segment, start..end, (&old, &text), listed);
            }
            Command::RejectGuess { record, segment, start, end, old } => {
                self.reject_guess(record, segment, start..end, &old);
            }
            Command::TakeOffer { record, offer } => self.take_offer(record, &offer),
            Command::FixAlike { record, wrong, right, forms, listed } => {
                self.fix_alike(record, (&wrong, &right), &forms, &listed);
            }
            // 긴 기록에서는 낱말을 서로 견주는 데 오래 걸려, 그동안 누른 듣기나 말하기가 밀린다.
            Command::FindSpellings(id) => drop(spawn("spellings", move || self.find_spellings(id))),
            Command::FixSpellings { record, right, spellings, listed } => {
                self.fix_spellings(record, &right, &spellings, &listed);
            }
            Command::KeepApart { record, forms } => self.keep_apart(record, |apart| apart.push(forms.clone())),
            Command::UndoKeepApart(record) => self.keep_apart(record, |apart| drop(apart.pop())),
            Command::UndoFix => self.undo_fix(),
            // 한 시간이 넘는 기록도 있으므로 화면의 스레드에서 하지 않는다.
            Command::TidyRecord(id) => drop(spawn("tidy", move || self.tidy(id))),
            Command::UndoTidy(id) => drop(spawn("tidy", move || self.undo_tidy(id))),
            Command::DivideAgain(id) => self.divide_again(id),
            Command::UndoDivide(id) => self.move_speaker(id, Record::undo_divide),
            Command::SaveWord { word, entry } => {
                let saved = self.records.lock().unwrap().save_word(word.as_deref(), entry);
                saved.unwrap_or_else(|e| self.cannot_save(say::app::the_dictionary(), say::app::then_save(), &e));
                self.change_lessons(Lessons::forget_passed);
                self.show_dictionary();
            }
            Command::DeleteWord(word) => {
                let saved = self.records.lock().unwrap().delete_word(&word);
                saved.unwrap_or_else(|e| self.cannot_save(say::app::the_dictionary(), say::app::then_delete(), &e));
                self.change_lessons(Lessons::forget_passed);
                self.show_dictionary();
            }
            Command::SavePhrase { call, phrase } => {
                let saved = self.records.lock().unwrap().save_phrase(call.as_deref(), phrase);
                saved.unwrap_or_else(|e| self.cannot_save(say::app::the_phrases(), say::app::then_save(), &e));
                self.show_phrases();
            }
            Command::DeletePhrase(call) => {
                let saved = self.records.lock().unwrap().delete_phrase(&call);
                saved.unwrap_or_else(|e| self.cannot_save(say::app::the_phrases(), say::app::then_delete(), &e));
                self.show_phrases();
            }
            Command::RenamePerson { old, new } => self.rename_person(&old, &new),
            Command::RemovePerson(name) => self.remove_person(&name),
            Command::RestorePerson => self.restore_person(),
            Command::Download(model) => self.download(model, None),
            Command::DownloadOver { fetch, free_only } if fetch.npu => {
                self.download_npu(fetch.model, Some(free_only));
            }
            Command::DownloadOver { fetch, free_only } => self.download(fetch.model, Some(free_only)),
            Command::CancelDownload(model) => self.cancel_download(model),
            Command::Delete(model) => self.send(Job::Delete(model)),
            Command::DeletePacked(model) => self.send(Job::DeletePacked(model)),
            Command::DeletePart(model) => self.delete_part(model),
            Command::DownloadNpu(model) => self.download_npu(model, None),
            Command::CancelNpuDownload(model) => self.cancel_npu_download(model),
            Command::DeleteNpu(model) => self.send(Job::DeleteNpu(model)),
            Command::RecheckNpu(model) => self.recheck_npu(model),
            Command::UnblockNpu => self.unblock_npu(),
            Command::SetUpKeyboard => {
                self.turning_on_keyboard.store(platform::keyboard_setup() == Setup::Off, Ordering::SeqCst);
                platform::set_up_keyboard();
            }
            Command::OpenAutofill => platform::open_autofill(),
            Command::StopGuide => {
                self.prefs.stop_guide();
                self.view.update(|s| s.guide = false);
            }
            Command::AllowNotifications => platform::ask_for(vec![Permission::Notifications]),
            Command::AllowImages => {
                self.change([Change::Screenshots(true)]);
                self.asking_for_images.store(true, Ordering::SeqCst);
                platform::ask_for(vec![Permission::Images]);
            }
            Command::OpenUrl(url) => platform::open_url(url),
            Command::CheckUpdate => self.check_update(),
            Command::Update => self.update_app(),
            Command::CancelUpdate => self.cancel_update(),
            Command::OpenAppSettings => platform::open_app_settings(),
            Command::Feel(haptic) => platform::feel(haptic),
            Command::TryBuzz(level) => platform::try_buzz(level),
        }
    }

    /// 설정을 바꿔 저장하고, 모델을 다시 열어야 하는 설정이면 다시 연다.
    ///
    /// 언어, 모드, 중간 결과는 다음 전사부터, 음성 판정 설정은 다음 녹음부터 적용된다.
    pub fn change(&'static self, changes: impl IntoIterator<Item = Change>) {
        self.apply(changes, false);
    }

    /// 설정을 바꾸고 모델을 다시 연다. `cpu_only`면 NPU가 있어도 CPU로 연다.
    pub fn reopen_with(&'static self, changes: impl IntoIterator<Item = Change>, cpu_only: bool) {
        let device_changed = self.cpu_only.swap(cpu_only, Ordering::SeqCst) != cpu_only;
        self.apply(changes, device_changed);
    }

    fn apply(&'static self, changes: impl IntoIterator<Item = Change>, reopen: bool) {
        let (before, after) = self.view.update(|s| {
            let before = s.settings.clone();
            changes.into_iter().for_each(|change| s.settings.apply(change));
            s.settings.fit_threads(s.max_threads);
            (before, s.settings.clone())
        });
        if after != before {
            self.save_settings(&after);
        }
        if after.locale != before.locale {
            self.follow_locale();
        }
        if after.updates != before.updates {
            platform::schedule_updates(after.updates);
            // 허용하지 않으면 저절로 설치하지 못하고 새 버전이 나왔다는 알림만 온다.
            if after.updates && !platform::may_install() {
                platform::ask_to_install();
            }
        }
        if after.appearance != before.appearance {
            platform::set_appearance(after.appearance);
        }
        if after.keep != before.keep {
            self.pause_learning();
            self.tidy_records();
            if after.keep == Keep::Never {
                self.forget_words();
            }
        }
        let threads_changed = after.threads != before.threads;
        if after.writer != before.writer || after.device != before.device || threads_changed {
            self.retire_writer();
        }
        if after.writer != before.writer {
            self.save_instruction();
        }
        if after.diarize != before.diarize || threads_changed {
            self.send(Job::Labeler { reopen: threads_changed });
        }
        let reloads = reopen || after.model != before.model || after.device != before.device || threads_changed;
        if reloads {
            self.reload();
        }
    }

    /// 말한 글을 처음으로 사용자의 말투로 바꿨으면 true. 한 번만 알린다.
    #[allow(dead_code, reason = "Android의 음성 키보드만 부른다")]
    pub fn first_manner_notice(&self) -> bool {
        self.prefs.is_first(TOLD_MANNER)
    }

    /// 음성 키보드의 자판이 배운 것. 자판과 함께 쓴다.
    #[allow(dead_code, reason = "Android의 음성 키보드만 부른다")]
    pub fn learned(&self) -> Shared {
        self.learned.memory.clone()
    }

    /// 자판이 배운 것을 저장한다. 저장하지 못한 것은 다음에 다시 저장하므로 알리지 않는다.
    pub fn save_learned(&self) {
        let _ = self.learned.save();
        self.show_lessons();
    }

    fn show_learned(&self) {
        let learned = self.learned.memory.has_words() || self.learned.lessons(|lessons| !lessons.is_empty());
        self.view.update(|s| s.learned = learned);
    }

    fn show_lessons(&self) {
        let mut list = self.learned.memory.habits.manner().lessons();
        self.learned.lessons(|lessons| list.extend_from_slice(lessons.list()));
        self.view.set_list(Event::Lessons(list));
        self.show_learned();
    }

    fn change_lessons(&self, change: impl FnOnce(&mut Lessons) -> bool) {
        let changed = self.learned.change_lessons(change);
        changed.unwrap_or_else(|e| self.cannot_save(say::app::the_lessons(), say::app::then_repeat(), &e));
        self.save_learned();
    }

    /// 앱이 바꾼 말을 사용자가 되돌렸다. 바꾸기 전의 말과 바꾼 말의 짝을 적어 두고 다시 바꾸지 않는다. 배우지 않는 설정이면 적지 않는다.
    pub(super) fn reject_words(&self, pairs: &[(String, String)]) {
        if pairs.is_empty() || !self.remembers() {
            return;
        }
        self.change_lessons(|lessons| {
            let mut noted = false;
            for (wrong, right) in pairs {
                noted |= lessons.reject(wrong, right, &self.learned.key);
            }
            noted
        });
    }

    /// 제안을 눌러 바꾼 말을 사용자가 되돌렸다. 누른 수만 처음부터 다시 세고, 그 짝은 다시 제안한다.
    pub(super) fn put_back_offer(&self, (wrong, right): &(String, String)) {
        if self.remembers() {
            self.change_lessons(|lessons| lessons.put_back(wrong, right, &self.learned.key));
        }
    }

    fn remembers(&self) -> bool {
        let settings = self.view.settings();
        settings.lessons && settings.keep != Keep::Never
    }

    /// 음성 키보드에서 글을 말한 그대로 되돌렸다. 받아쓸 때 바꾼 낱말 `swaps`의 들은 말과 바꾼 말을 적어 두고, 그 글에서 또 되돌려지면 다시
    /// 바꾸지 않는다.
    #[allow(dead_code, reason = "Android의 음성 키보드만 부른다")]
    pub fn undo_swaps(&self, swaps: impl IntoIterator<Item = (String, String)>) {
        let swaps: Vec<_> = swaps.into_iter().collect();
        if !swaps.is_empty() && self.remembers() {
            self.change_lessons(|lessons| lessons.undo(&swaps, &self.learned.key));
        }
    }

    /// 받아쓴 글을 사용자가 자판으로 고쳤다. `talk`이 있으면 고친 말끝도 센다. 기록을 두지 않거나 설정에서 껐으면 배우지 않는다.
    #[allow(dead_code, reason = "Android의 음성 키보드만 부른다")]
    pub fn learn_fixes(&self, changes: &[lessons::Change], talk: Option<TalkPermit>) {
        let settings = self.view.settings();
        if changes.is_empty() || !settings.lessons || settings.keep == Keep::Never {
            return;
        }
        if let Some(talk) = talk {
            self.learned.memory.habits.fix_endings(&talk, changes);
            let _ = self.learned.save();
        }
        let known = self.records.lock().unwrap().dictionary.clone();
        let mut noted = 0;
        let saved = self.learned.change_lessons(|lessons| {
            let mut rejected = false;
            // 말끝의 표기만 바꾼 것을 낱말로 배우면 메일에도 그렇게 적는다.
            for change in changes.iter().filter(|change| !is_ending(&change.wrong, &change.right)) {
                // 사전의 단어나 배운 말로 적힌 것을 고쳤다. 앱이 그 단어로 바꿨던 것일 수 있다.
                let listed = known.iter().map(|entry| &entry.word);
                let learned = lessons.list().iter().map(|lesson| &lesson.right);
                let holds =
                    |word: &String| *word == change.wrong || word.split_whitespace().any(|one| one == change.wrong);
                if listed.chain(learned).any(holds) {
                    rejected |= lessons.reject(&change.right, &change.wrong, &self.learned.key);
                }
                noted += usize::from(lessons.note(change, &known, &self.learned.key));
            }
            rejected || noted > 0
        });
        // 고친 낱말은 로그에 적지 않는다.
        info!("Verbatim", "words fixed by hand: {} noted={noted} saved={}", changes.len(), saved.is_ok());
        self.show_lessons();
    }

    /// 음성 키보드에서 제안을 눌러 입력란의 글을 바꿨다. 그 말을 한 구간들의 기록도 바꾼다.
    #[allow(dead_code, reason = "Android의 음성 키보드만 부른다")]
    pub fn take_typed(&self, segments: &[i32], offer: &Offer) {
        self.tap_offer(offer);
        for &id in segments {
            self.edit(id, |segment| _ = fix::take(segment, offer));
        }
    }

    /// 사전의 단어로 바꾸자는 제안을 눌렀다. 같은 짝을 두 번 누르면 다음부터 저절로 바꾼다.
    pub fn tap_offer(&self, offer: &Offer) {
        if self.remembers() {
            self.change_lessons(|lessons| lessons.tap(&offer.wrong, &offer.right, &self.learned.key));
        }
    }

    /// 제안을 보고도 누르지 않았다. 거듭 지나치면 더 보이지 않는다.
    #[allow(dead_code, reason = "Android의 음성 키보드만 부른다")]
    pub fn pass_offer(&self, offer: &Offer) {
        if self.remembers() {
            self.change_lessons(|lessons| lessons.pass(&offer.wrong, &offer.right, &self.learned.key));
        }
    }

    /// 기록을 두지 않으면 낱말도 배우지 않는다.
    fn pause_learning(&self) {
        self.learned.memory.pause(self.view.settings().keep == Keep::Never);
    }

    fn forget_words(&self) {
        self.learned.memory.forget_words(session::now());
        let forgotten = self.learned.change_lessons(|lessons| {
            lessons.clear();
            true
        });
        self.show_lessons();
        if self.learned.save().is_err() || forgotten.is_err() {
            self.view.notice(say::app::not_forgotten());
        }
        self.show_learned();
    }

    fn save_settings(&self, settings: &Settings) {
        let saved = self.prefs.save_settings(settings);
        saved.unwrap_or_else(|e| self.cannot_save(say::app::the_settings(), say::app::then_change(), &e));
    }

    /// 저장하지 못했음을 알린다. `remedy`는 그 뒤에 할 수 있는 일.
    fn cannot_save(&self, what: &str, remedy: &str, error: &io::Error) {
        let full = error.kind() == io::ErrorKind::StorageFull;
        self.view.notice(if full {
            say::app::cannot_save_full(what, remedy)
        } else {
            say::app::cannot_save(what, remedy)
        });
    }

    fn cannot_remove(&self, error: &io::Error) {
        error!("Verbatim", "could not remove a record: {error}");
        self.view.notice(say::app::not_deleted());
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    thread::Builder::new().name(name.to_owned()).spawn(run).expect("a thread can be started")
}
