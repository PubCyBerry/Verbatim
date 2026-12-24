//! 말로 시킨 대로 글을 고치는 언어 모델을 여닫고, 물은 것에 답한다.
//!
//! 언어 모델은 전사 모델만큼 메모리를 쓰므로 쓸 때만 연다. 여닫기와 답하기는 스레드 하나가 순서대로 한다.

use std::{
    fs::File,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use verbatim_core::{
    catalog::{self, Model},
    inflate::sha256,
    rewrite::{self, Ask},
    settings::Change,
    writer::{Failure, Reply, Status, Step},
};
use verbatim_engine::{
    asr::Unsaved,
    error, info,
    writer::{Keep, OpenError, Unfit, Writer},
};

use super::{Controller, spawn, transfers::FREE_SPACE_MARGIN};
use crate::platform;

/// 마지막으로 쓴 뒤 이만큼 지나면 닫는다.
const CLOSE_AFTER: Duration = Duration::from_secs(60);

/// 열려 있는 동안 남은 메모리를 확인하는 간격.
const CHECK_EVERY: Duration = Duration::from_secs(5);

/// 언어 모델을 연 뒤에도 남아 있어야 하는 메모리.
const SPARE_MEMORY: u64 = 512 << 20;

/// 언어 모델이 쓰는 스레드 수의 상한. Galaxy S25에서 잰 시간은 모두 이 값으로 잰 것이다.
const MAX_THREADS: usize = 6;

/// 답을 받는 함수.
type OnReply = Box<dyn FnMut(Reply) + Send>;

/// 언어 모델을 맡은 스레드에 일을 넘기는 곳.
pub(super) struct Desk {
    jobs: Sender<Job>,
    /// 답을 기다리는 물음. 새로 물으면 앞의 것은 멈춘다.
    asked: Mutex<Option<Asked>>,
    next: AtomicU64,
    /// 받은 파일을 작은 파일로 바꾸는 중인지 여부. 한 번에 하나만 한다.
    pub(super) converting: AtomicBool,
    /// 바꾸지 못한 모델.
    given_up: Mutex<Option<Model>>,
}

struct Asked {
    id: u64,
    stop: Arc<AtomicBool>,
}

pub(super) enum Job {
    /// 모델을 열고 지시문을 미리 읽는다.
    Prepare,
    Ask {
        id: u64,
        ask: Box<Ask>,
        since: Instant,
        stop: Arc<AtomicBool>,
        reply: OnReply,
    },
    /// 모델을 닫고 알린다.
    Close(Option<Sender<()>>),
}

/// 열려 있는 언어 모델.
struct Open {
    model: Model,
    writer: Writer,
    used: Instant,
}

impl Desk {
    pub(super) fn new() -> (Self, Receiver<Job>) {
        let (jobs, queue) = mpsc::channel();
        let desk = Self {
            jobs,
            asked: Mutex::default(),
            next: AtomicU64::new(1),
            converting: AtomicBool::new(false),
            given_up: Mutex::default(),
        };
        (desk, queue)
    }

    fn send(&self, job: Job) {
        self.jobs.send(job).expect("the writer thread never ends");
    }

    /// `which`에 맞는 물음을 멈춘다.
    fn stop(&self, which: impl FnOnce(u64) -> bool) {
        if let Some(asked) = &*self.asked.lock().unwrap()
            && which(asked.id)
        {
            asked.stop.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.asked.lock().unwrap().is_some()
    }

    fn finish(&self, id: u64) {
        self.asked.lock().unwrap().take_if(|asked| asked.id == id);
    }
}

impl Controller {
    /// 곧 물을 것이므로 고른 언어 모델을 열고 지시문을 미리 읽는다. 이미 했거나 모델이 기기에 없으면 아무 일도 하지 않는다.
    pub fn prepare_writer(&self) {
        self.writer.send(Job::Prepare);
    }

    /// 고른 언어 모델에 묻고 물음의 번호를 돌려준다. 앞서 물은 것이 끝나지 않았으면 멈춘다.
    ///
    /// `reply`는 언제나 언어 모델의 스레드에서 부른다.
    pub fn ask_writer(&self, ask: &Ask, reply: impl FnMut(Reply) + Send + 'static) -> u64 {
        let stop = Arc::new(AtomicBool::new(false));
        let mut asked = self.writer.asked.lock().unwrap();
        let id = self.writer.next.fetch_add(1, Ordering::Relaxed);
        if let Some(before) = asked.replace(Asked { id, stop: stop.clone() }) {
            before.stop.store(true, Ordering::Relaxed);
        }
        // lock을 잡은 채로 넘겨야 동시에 물어도 번호의 순서대로 답한다.
        let ask = Box::new(ask.clone());
        self.writer.send(Job::Ask { id, ask, since: Instant::now(), stop, reply: Box::new(reply) });
        id
    }

    /// 이 번호의 물음을 멈춘다. 이미 끝났거나 새로 물었으면 아무 일도 하지 않는다.
    pub fn stop_writer(&self, id: u64) {
        self.writer.stop(|asked| asked == id);
    }

    /// 받아쓰기가 CPU를 쓸 수 있도록 답하던 것을 멈춘다. 모델은 열어 둔다.
    pub(super) fn yield_writer(&self) {
        self.writer.stop(|_| true);
    }

    /// 답하던 것을 멈추고 모델을 닫는다. 기다리지 않는다.
    pub(super) fn retire_writer(&self) {
        self.writer.stop(|_| true);
        self.writer.send(Job::Close(None));
    }

    /// 답하던 것을 멈추고 모델이 닫힐 때까지 기다린다.
    pub(super) fn close_writer(&self) {
        let (done, closed) = mpsc::channel();
        self.writer.stop(|_| true);
        self.writer.send(Job::Close(Some(done)));
        let _ = closed.recv();
    }

    /// 모델을 닫고 파일을 지운다. 닫은 뒤 지우기 전에 기다리던 물음이 다시 열었을 수 있어, 지운 뒤에 한 번 더 닫는다.
    fn close_and_delete(&self, model: Model) {
        self.close_writer();
        self.files.delete(model);
        self.close_writer();
    }

    /// 모델을 닫은 뒤에 파일을 지운다. 고른 모델이었으면 기기에 있는 다른 언어 모델을 고른다.
    pub(super) fn delete_writer(&self, model: Model) {
        self.close_and_delete(model);
        self.writer.given_up.lock().unwrap().take_if(|given_up| *given_up == model);
        self.view.update(|s| self.refresh_models(s));
        if self.view.settings().writer == model
            && let Some(other) = catalog::WRITERS.into_iter().find(|&other| self.files.installed(other))
        {
            self.change([Change::Writer(other)]);
        }
    }

    pub(super) fn run_writer(&'static self, queue: Receiver<Job>) {
        let mut open: Option<Open> = None;
        loop {
            let next = if open.is_some() {
                queue.recv_timeout(CHECK_EVERY)
            } else {
                queue.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            let job = match next {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => {
                    let idle = open.as_ref().is_some_and(|open| open.used.elapsed() >= CLOSE_AFTER);
                    let short = platform::available_memory() < SPARE_MEMORY;
                    if idle || short {
                        info!("Verbatim", "closing the writer: idle={idle} short={short}");
                        self.close(&mut open);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match job {
                Job::Prepare => self.prepare(&mut open),
                Job::Ask { id, ask, since, stop, mut reply } => {
                    let last = self.reply_to(&mut open, &ask, since, &stop, &mut reply);
                    if let Some(open) = &mut open {
                        open.used = Instant::now();
                    }
                    self.writer.finish(id);
                    self.show_writer(if open.is_some() { Status::Ready } else { Status::Closed });
                    reply(last);
                }
                Job::Close(done) => {
                    self.close(&mut open);
                    if let Some(done) = done {
                        let _ = done.send(());
                    }
                }
            }
        }
    }

    fn show_writer(&self, status: Status) {
        self.view.update(|s| s.writer = status);
    }

    fn close(&self, open: &mut Option<Open>) {
        if open.take().is_some() {
            self.show_writer(Status::Closed);
        }
    }

    fn prepare(&'static self, open: &mut Option<Open>) {
        if self.view.read(|s| s.writer_model().is_none()) {
            return;
        }
        self.show_writer(Status::Opening);
        let prepared = self.open_writer(open).and_then(|open| {
            let started = Instant::now();
            let think = self.view.settings().thinks(open.model);
            let opening = open.model.writer.map(|writer| rewrite::opening(writer.kind, think)).unwrap_or_default();
            open.writer.prepare(&opening, think, &|| false).map_err(Failure::Broken)?;
            open.used = Instant::now();
            info!("Verbatim", "writer prepared in {}ms", started.elapsed().as_millis());
            // 읽어 둔 지시문을 저장해 크기가 늘었을 수 있다.
            self.view.update(|s| self.refresh_models(s));
            Ok(())
        });
        if let Err(e) = prepared {
            error!("Verbatim", "could not prepare the writer: {e:?}");
        }
        self.show_writer(if open.is_some() { Status::Ready } else { Status::Closed });
    }

    /// 물은 것에 답하고 마지막 알림을 돌려준다.
    fn reply_to(
        &'static self,
        open: &mut Option<Open>,
        ask: &Ask,
        since: Instant,
        stop: &AtomicBool,
        reply: &mut OnReply,
    ) -> Reply {
        let stopped = || stop.load(Ordering::Relaxed);
        if stopped() {
            return Reply::Failed(Failure::Stopped);
        }
        let chosen = self.view.settings().writer;
        if open.as_ref().is_none_or(|open| open.model != chosen) && self.files.installed(chosen) {
            self.show_writer(Status::Opening);
            reply(Reply::Step(Step::Opening));
        }
        let open = match self.open_writer(open) {
            Ok(open) => open,
            Err(failure) => {
                error!("Verbatim", "could not open the writer: {failure:?}");
                return Reply::Failed(failure);
            }
        };
        self.show_writer(Status::Busy);
        match open.writer.answer(ask, &stopped, &mut |step| reply(Reply::Step(step))) {
            Ok(Some(mut done)) => {
                let answered_ms = done.total_ms;
                done.total_ms = since.elapsed().as_millis() as u64;
                info!(
                    "Verbatim",
                    "writer answered: model={} thinking={}ms answered={answered_ms}ms total={}ms cut={} rss={}MB",
                    open.model.id,
                    done.thinking_ms,
                    done.total_ms,
                    done.cut,
                    platform::rss_bytes() >> 20
                );
                Reply::Done(done)
            }
            Ok(None) => Reply::Failed(Failure::Stopped),
            Err(failure) => {
                error!("Verbatim", "the writer could not answer: {failure:?}");
                Reply::Failed(failure)
            }
        }
    }

    /// 고른 언어 모델이 열려 있게 한다.
    fn open_writer<'a>(&'static self, open: &'a mut Option<Open>) -> Result<&'a mut Open, Failure> {
        let settings = self.view.settings();
        let model = settings.writer;
        open.take_if(|open| open.model != model);
        if open.is_none() {
            if !self.files.installed(model) {
                return Err(Failure::NoModel);
            }
            let needed = model.writer.map_or(model.size_bytes, |writer| writer.working_bytes);
            if platform::available_memory() < needed + SPARE_MEMORY {
                return Err(Failure::NoMemory);
            }
            let started = Instant::now();
            let threads = settings.threads.min(MAX_THREADS);
            let path = self.files.path(model);
            let opened = self.open_file(model, &path, threads).or_else(|e| {
                // 여는 사이에 바꾸기가 끝나 받은 파일이 지워졌으면 바꾼 파일로 연다.
                let now = self.files.path(model);
                if now == path { Err(e) } else { self.open_file(model, &now, threads) }
            });
            let writer = opened.map_err(|e| match e {
                OpenError::Unfit(Unfit::Newer) => Failure::Newer,
                OpenError::Unfit(Unfit::Outdated) => Failure::Outdated,
                OpenError::Unfit(Unfit::Damaged) => {
                    self.files.delete(model);
                    self.view.update(|s| self.refresh_models(s));
                    Failure::Damaged
                }
                OpenError::Other(e) => Failure::Broken(e),
            })?;
            info!(
                "Verbatim",
                "writer opened: model={} threads={threads} in {}ms, rss={}MB",
                model.id,
                started.elapsed().as_millis(),
                platform::rss_bytes() >> 20
            );
            *open = Some(Open { model, writer, used: Instant::now() });
        }
        Ok(open.as_mut().expect("the model was just opened"))
    }

    /// `path`의 파일로 연다. 받은 파일이면 열면서 작은 파일로 바꾸기 시작한다. 공간이 모자라면 이번에는 바꾸지 않는다.
    fn open_file(&'static self, model: Model, path: &Path, threads: usize) -> Result<Writer, OpenError> {
        let (bundle, prefixes) = (self.files.bundle(model), self.files.packed_dir(model));
        let size = model.writer.map_or(0, |writer| writer.bundle_bytes);
        let converts = path != bundle
            && *self.writer.given_up.lock().unwrap() != Some(model)
            && self.spare_space() >= size + FREE_SPACE_MARGIN
            && !self.writer.converting.swap(true, Ordering::Relaxed);
        let keep =
            Keep { origin: Some(model.origin()), bundle: converts.then_some(&*bundle), prefixes: Some(&prefixes) };
        let opened = Writer::open(path, threads, &keep);
        match opened.as_ref().ok().and_then(Writer::unsaved) {
            Some(unsaved) => self.convert(model, unsaved),
            None if converts => self.writer.converting.store(false, Ordering::Relaxed),
            None => {}
        }
        opened
    }

    /// 작은 파일을 마저 만들고 받은 파일을 지운다. 그동안에도 묻고 답할 수 있다. 실패하면 앱을 다시 시작한 뒤에 다시 만든다.
    fn convert(&'static self, model: Model, unsaved: Unsaved) {
        spawn("verbatim-convert", move || {
            // 몇 GB를 읽고 쓰므로 받아쓰는 동안에는 시작하지 않는다.
            drop(self.wait_for_dictation());
            let (bytes, started) = (unsaved.bytes(), Instant::now());
            // 받은 파일을 지우면 되돌릴 수 없으므로, 받은 뒤에 상하지 않았는지 먼저 확인한다. 상한 파일로 만든 것은 겉으로 멀쩡해 보인다.
            let sum = File::open(self.files.received(model)).and_then(|file| sha256(file, || Ok(())));
            let checked = started.elapsed().as_millis();
            match sum {
                Ok(sum) if sum == model.sha256 => match unsaved.save() {
                    Ok(()) => {
                        self.files.drop_received(model);
                        let (id, ms) = (model.id, started.elapsed().as_millis());
                        let last = bytes >> 20;
                        info!(
                            "Verbatim",
                            "writer converted: model={id} last {last}MB in {ms}ms, checked in {checked}ms"
                        );
                    }
                    Err(e) => self.give_up(model, &e.to_string()),
                },
                Ok(_) => {
                    error!("Verbatim", "the received file of {} is damaged", model.id);
                    drop(unsaved);
                    self.close_and_delete(model);
                    self.view.notice(Failure::Damaged.text());
                }
                Err(e) => self.give_up(model, &e.to_string()),
            }
            self.writer.converting.store(false, Ordering::Relaxed);
            self.view.update(|s| self.refresh_models(s));
        });
    }

    /// 열 때마다 몇 GB를 다시 쓰지 않도록, 앱을 다시 시작하거나 모델을 지울 때까지 바꾸지 않는다.
    fn give_up(&self, model: Model, reason: &str) {
        error!("Verbatim", "could not convert the writer: {reason}");
        // 바꾸는 사이에 모델을 지운 것이면, 다시 받았을 때 바꿀 수 있어야 한다.
        if !self.files.received(model).exists() {
            return;
        }
        *self.writer.given_up.lock().unwrap() = Some(model);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        io::{Seek, SeekFrom, Write},
        path::PathBuf,
    };

    use tempfile::TempDir;
    use verbatim_core::rewrite::{Order, Writer as Kind};

    use super::*;
    use crate::platform::Dirs;

    fn original(file: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../models").join(file)
    }

    /// 저장소의 `models/<file>`을 언어 모델의 자리에 둔 제어부.
    fn start(models: &[(Model, &str)]) -> (&'static Controller, TempDir) {
        // 모델 파일을 hard link로 가져올 수 있도록 저장소와 같은 드라이브에 만든다.
        let temp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../target")).unwrap();
        let folder = |name: &str| temp.path().join(name);
        let dirs = Dirs {
            files: folder("files"),
            external: folder("external"),
            models: folder("models"),
            native_libs: folder("libs"),
        };
        fs::create_dir_all(&dirs.files).unwrap();
        fs::create_dir_all(&dirs.models).unwrap();
        for (model, file) in models {
            fs::hard_link(original(file), dirs.models.join(model.file_name)).expect("the model has been downloaded");
        }
        (Controller::start(dirs, "1.0.0"), temp)
    }

    fn order(think: bool) -> Ask {
        rewrite::ask(Order {
            target: "내일 세 시에 회의실에서 봐. 자료는 내가 가져갈게.",
            said: "더 공손하게 바꿔 줘",
            before: &[],
            dictionary: &[],
            writer: Kind::Lfm3,
            think,
            masks: false,
        })
        .unwrap()
    }

    fn ask(controller: &'static Controller, ask: &Ask) -> (u64, Receiver<Reply>) {
        let (sender, replies) = mpsc::channel();
        let id = controller.ask_writer(ask, move |reply| {
            let _ = sender.send(reply);
        });
        (id, replies)
    }

    #[test]
    fn a_question_without_a_model_fails_once() {
        let (controller, _temp) = start(&[]);
        controller.prepare_writer();
        let (_, replies) = ask(controller, &order(false));
        assert_eq!(replies.iter().collect::<Vec<_>>(), [Reply::Failed(Failure::NoModel)]);
        assert!(!controller.writer.busy());
        assert_eq!(controller.view.read(|s| s.writer), Status::Closed);
    }

    /// 바꿀 공간이 있는지 볼 때 쓰는 크기가 실제로 만드는 파일의 크기와 같다.
    #[test]
    #[ignore = "needs model files"]
    fn converted_files_have_the_expected_sizes() {
        let folders = ["gemma-4-E2B-gguf", "lfm3", "qwen3-1.7b-gguf", "raon-1-nano-gguf"];
        for (model, folder) in catalog::WRITERS.into_iter().zip(folders) {
            let temp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../target")).unwrap();
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models").join(folder).join(model.file_name);
            let bundle = temp.path().join("model.bundle");
            let keep = Keep { origin: Some(model.origin()), bundle: Some(&bundle), prefixes: None };
            let writer = Writer::open(&path, 4, &keep).unwrap();
            writer.unsaved().unwrap().save().unwrap();
            assert_eq!(fs::metadata(&bundle).unwrap().len(), model.writer.unwrap().bundle_bytes, "{}", model.id);
        }
    }

    #[test]
    #[ignore = "needs model files"]
    fn a_writer_is_opened_asked_stopped_and_deleted() {
        let model = Model::writer_by_id("lfm3-1.7b-q4_0").unwrap();
        let (controller, _temp) = start(&[(model, "lfm3/LFM3-1.7B-QAD-Q4_0.gguf")]);
        controller.change([Change::Writer(model)]);
        let (_, replies) = ask(controller, &order(false));
        let replies: Vec<_> = replies.iter().collect();
        let steps = [Step::Opening, Step::Reading, Step::Answering].map(Reply::Step);
        assert_eq!(replies[..3], steps);
        let [Reply::Done(done)] = &replies[3..] else { panic!("{replies:?}") };
        assert!(done.text.contains("자료") && !done.cut && done.thinking_ms == 0, "{done:?}");

        // 새로 물으면 앞의 것이 멈추고, 멈춘 물음은 뒤의 것에 영향을 주지 않는다.
        let (first, stopped) = ask(controller, &order(true));
        assert_eq!(stopped.recv(), Ok(Reply::Step(Step::Reading)));
        let (second, replies) = ask(controller, &order(true));
        assert_eq!(stopped.iter().last(), Some(Reply::Failed(Failure::Stopped)));
        controller.stop_writer(first);
        while replies.recv().unwrap() != Reply::Step(Step::Thinking) {}
        assert_eq!(controller.view.read(|s| s.writer), Status::Busy);
        controller.stop_writer(second);
        assert_eq!(replies.iter().collect::<Vec<_>>(), [Reply::Failed(Failure::Stopped)]);

        // 여는 동안 만든 파일만 남고, 다음에는 그 파일로 연다.
        let small = model.writer.unwrap().bundle_bytes;
        assert!(controller.view.wait_within(Duration::from_secs(120), |s| s.model(model).file.own_bytes == small));
        assert!(controller.files.bundled(model) && !controller.files.received(model).exists());
        controller.close_writer();
        let (_, replies) = ask(controller, &order(false));
        let Some(Reply::Done(again)) = replies.iter().last() else { panic!("no answer from the small file") };
        assert_eq!(again.text, done.text);

        // 깨진 파일은 지우고 알린다.
        controller.close_writer();
        let bundle = controller.files.bundle(model);
        let mut file = fs::File::options().write(true).open(&bundle).unwrap();
        file.seek(SeekFrom::Start(1 << 20)).unwrap();
        file.write_all(&[0xa5; 64]).unwrap();
        drop(file);
        let (_, replies) = ask(controller, &order(false));
        assert_eq!(replies.iter().last(), Some(Reply::Failed(Failure::Damaged)));
        assert!(!controller.files.installed(model) && !bundle.exists());
        fs::hard_link(original("lfm3/LFM3-1.7B-QAD-Q4_0.gguf"), controller.files.received(model)).unwrap();
        controller.view.update(|s| controller.refresh_models(s));

        controller.prepare_writer();
        controller.act(verbatim_core::ipc::Command::Delete(model));
        controller.settle();
        assert_eq!(controller.view.read(|s| (s.writer, s.writer_model())), (Status::Closed, None));
        // 만드는 중에 지웠어도 만든 것이 남지 않는다.
        while controller.writer.converting.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!controller.files.installed(model) && !controller.files.packed_dir(model).exists());
        assert!(controller.writer.given_up.lock().unwrap().is_none());
        assert_eq!(fs::read_dir(controller.files.dir()).unwrap().count(), 0);
    }

    /// 받은 뒤에 상한 파일로 만든 것은 쓰지 않고, 둘 다 지운 뒤 알린다.
    #[test]
    #[ignore = "needs model files"]
    fn a_received_file_that_went_bad_is_not_converted() {
        let model = Model::writer_by_id("lfm3-1.7b-q4_0").unwrap();
        let (controller, _temp) = start(&[]);
        let path = controller.files.received(model);
        fs::copy(original("lfm3/LFM3-1.7B-QAD-Q4_0.gguf"), &path).unwrap();
        let mut file = fs::File::options().write(true).open(&path).unwrap();
        file.seek(SeekFrom::End(-1000)).unwrap();
        file.write_all(&[0x11; 4]).unwrap();
        drop(file);
        controller.view.update(|s| controller.refresh_models(s));
        controller.change([Change::Writer(model)]);
        controller.prepare_writer();
        assert!(controller.view.wait_within(Duration::from_secs(120), |s| !s.model(model).file.installed));
        while controller.writer.converting.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(fs::read_dir(controller.files.dir()).unwrap().count(), 0);
        let (_, replies) = ask(controller, &order(false));
        assert_eq!(replies.iter().last(), Some(Reply::Failed(Failure::NoModel)));
    }
}
