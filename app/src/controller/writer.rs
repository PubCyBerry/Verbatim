//! 말로 시킨 대로 글을 고치고 받아쓴 글을 저절로 다듬는 언어 모델을 여닫고, 물은 것에 답한다.
//!
//! 언어 모델은 전사 모델만큼 메모리를 쓰므로 쓸 때만 연다. 여닫기와 답하기는 스레드 하나가 순서대로 한다.

use std::{
    fs::File,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    autotest::Script,
    catalog::{self, Model},
    inflate::sha256,
    polish,
    rewrite::{self, Ask, Message},
    settings::Change,
    state::State,
    writer::{Done, Failure, Reply, SUSPECT, Status, Step},
};
use verbatim_engine::{
    asr::Unsaved,
    error, info,
    writer::{Keep, Large, OpenError, Unfit, Writer, check_large},
};

use super::{Controller, session, spawn, transfers::FREE_SPACE_MARGIN};
use crate::{platform, prefs::WriterCheck};

/// 마지막으로 쓴 뒤 이만큼 지나면 닫는다.
const CLOSE_AFTER: Duration = Duration::from_secs(60);

/// 열려 있는 동안 남은 메모리를 확인하는 간격.
const CHECK_EVERY: Duration = Duration::from_secs(5);

/// 언어 모델을 연 뒤에도 남아 있어야 하는 메모리.
const SPARE_MEMORY: u64 = 512 << 20;

/// 언어 모델의 파일에서 열 때 확인하지 않는 부분을 확인하는 간격.
const CHECK_FILE_EVERY: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// 그 확인을 멈춘 뒤 다시 시작할 때까지 쉬는 시간. 짧게 끊어 계속 말하면 읽다가 멈추기를 되풀이한다.
const REST: Duration = Duration::from_secs(10 * 60);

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
    /// 넘겼지만 아직 시작하지 않은 일의 수.
    waiting: AtomicUsize,
    /// 저절로 다듬을 때 모델 대신 쓰는 답.
    script: Mutex<Option<Script>>,
    /// 받은 파일을 작은 파일로 바꾸는 중인지 여부. 한 번에 하나만 한다.
    pub(super) converting: AtomicBool,
    /// 파일을 확인하는 중인지 여부.
    checking: AtomicBool,
    /// 마지막으로 확인한 모델과, 다시 확인하지 않고 쉬는 때의 끝.
    resting: Mutex<Option<(Model, Instant)>>,
    /// 바꾸지 못한 모델.
    given_up: Mutex<Option<Model>>,
}

struct Asked {
    id: u64,
    what: What,
    stop: Arc<AtomicBool>,
}

/// 언어 모델을 쓰는 일. 미리 읽어 두는 지시문이 서로 다르다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What {
    /// 사용자가 말로 시킨 대로 고치기. 저절로 다듬기보다 먼저 한다.
    Fix,
    /// 받아쓴 글을 저절로 다듬기.
    Tidy,
}

pub(super) enum Query {
    Fix(Box<Ask>),
    Tidy {
        said: String,
        order: Message,
    },
    /// 자동 시험에서 모델 대신 정한 답을 정한 시간 뒤에 준다.
    Scripted {
        answer: String,
        after: Duration,
    },
}

pub(super) enum Job {
    /// 모델을 열고 지시문을 미리 읽는다.
    Prepare(What),
    Ask {
        id: u64,
        query: Query,
        since: Instant,
        stop: Arc<AtomicBool>,
        reply: OnReply,
    },
    /// 모델을 닫고 알린다.
    Close(Option<Sender<()>>),
    /// 앞의 일이 끝났음을 알린다.
    #[cfg(test)]
    Barrier(Sender<()>),
}

/// 열려 있는 언어 모델.
struct Open {
    model: Model,
    writer: Writer,
    used: Instant,
}

impl Open {
    /// 다듬는 지시문을 읽어 두지도 저장해 두지도 않았는지 여부.
    fn is_unread(&self) -> bool {
        !self.writer.is_prepared(&polish::opening(), false)
    }
}

impl Desk {
    pub(super) fn new() -> (Self, Receiver<Job>) {
        let (jobs, queue) = mpsc::channel();
        let desk = Self {
            jobs,
            asked: Mutex::default(),
            next: AtomicU64::new(1),
            waiting: AtomicUsize::default(),
            script: Mutex::default(),
            converting: AtomicBool::new(false),
            checking: AtomicBool::new(false),
            resting: Mutex::default(),
            given_up: Mutex::default(),
        };
        (desk, queue)
    }

    fn send(&self, job: Job) {
        self.waiting.fetch_add(1, Ordering::Relaxed);
        self.jobs.send(job).expect("the writer thread never ends");
    }

    /// 앞서 물은 것을 멈추고 새로 맡긴다. `asked`의 lock을 잡은 채로 넘겨야 동시에 물어도 번호의 순서대로 답한다.
    fn ask(&self, asked: &mut Option<Asked>, what: What, query: Query, reply: OnReply) -> u64 {
        let stop = Arc::new(AtomicBool::new(false));
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if let Some(before) = asked.replace(Asked { id, what, stop: stop.clone() }) {
            before.stop.store(true, Ordering::Relaxed);
        }
        self.send(Job::Ask { id, query, since: Instant::now(), stop, reply });
        id
    }

    /// `which`에 맞는 물음을 멈춘다.
    fn stop(&self, which: impl FnOnce(&Asked) -> bool) {
        if let Some(asked) = &*self.asked.lock().unwrap()
            && which(asked)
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
        self.writer.send(Job::Prepare(What::Fix));
    }

    /// 곧 받아쓴 글을 다듬을 것이므로 언어 모델을 열고 저장해 둔 지시문을 올린다. 저절로 다듬을 수 없으면 아무 일도 하지 않는다.
    ///
    /// 지시문을 처음 읽는 일은 오래 걸리고 전사와 CPU를 다투므로, 저장해 둔 것이 없으면 받아쓰기가 끝난 뒤에 읽는다.
    pub fn prepare_tidier(&self) {
        if self.writer.script.lock().unwrap().is_none() {
            self.writer.send(Job::Prepare(What::Tidy));
        }
    }

    /// 이 앱과 모델로 다듬는 지시문을 읽은 적이 없으면, 받아쓰지 않는 동안 한 번 읽어 저장한다. 하지 않으면 처음 하는 말을 다듬지
    /// 못한다.
    pub fn save_instruction(&self) {
        if self.view.read(State::tidies) && !self.prefs.has_read_instruction(Model::tidier()) {
            self.prepare_tidier();
        }
    }

    /// 받아쓴 글을 저절로 다듬을 수 있는지 여부.
    pub fn can_tidy(&self) -> bool {
        self.writer.script.lock().unwrap().is_some() || self.view.read(State::tidies)
    }

    /// 저절로 다듬을 때 모델 대신 쓸 답을 정한다. `None`이면 다시 모델에 묻는다.
    pub fn script_tidier(&self, script: Option<Script>) {
        *self.writer.script.lock().unwrap() = script;
    }

    /// 받아쓴 글 `said`를 다듬게 하고 물음의 번호를 돌려준다. 앞서 다듬던 글은 멈춘다. `code`는 전사한 언어의 코드다.
    ///
    /// 다듬을 수 없거나 사용자가 시킨 일을 하고 있으면 `None`이고 `reply`를 부르지 않는다. `reply`는 언어 모델의 스레드에서 한 번
    /// 부르고, 답을 끝까지 받지 못했으면 `None`을 넘긴다. 받은 답은 [`polish::check`]로 확인한 뒤에 쓴다.
    pub fn ask_tidier(
        &self,
        said: &str,
        code: Option<&str>,
        reply: impl FnOnce(Option<String>) + Send + 'static,
    ) -> Option<u64> {
        let order = polish::order(said, polish::Tongue::of(said, code)?);
        let script = self.writer.script.lock().unwrap().clone();
        let query = match script {
            Some(script) => Query::Scripted { answer: script.answer(said), after: script.after },
            None if self.can_tidy() => Query::Tidy { said: said.to_owned(), order },
            None => return None,
        };
        let mut asked = self.writer.asked.lock().unwrap();
        if asked.as_ref().is_some_and(|asked| asked.what == What::Fix && !asked.stop.load(Ordering::Relaxed)) {
            return None;
        }
        let mut reply = Some(reply);
        let on_reply = move |answer| {
            let text = match answer {
                Reply::Step(_) => return,
                Reply::Done(done) => (!done.cut).then_some(done.text),
                Reply::Failed(_) => None,
            };
            if let Some(reply) = reply.take() {
                reply(text);
            }
        };
        Some(self.writer.ask(&mut asked, What::Tidy, query, Box::new(on_reply)))
    }

    /// 고른 언어 모델에 묻고 물음의 번호를 돌려준다. 앞서 물은 것이 끝나지 않았으면 멈춘다.
    ///
    /// `reply`는 언제나 언어 모델의 스레드에서 부른다.
    pub fn ask_writer(&self, ask: &Ask, reply: impl FnMut(Reply) + Send + 'static) -> u64 {
        let mut asked = self.writer.asked.lock().unwrap();
        self.writer.ask(&mut asked, What::Fix, Query::Fix(Box::new(ask.clone())), Box::new(reply))
    }

    /// 이 번호의 물음을 멈춘다. 이미 끝났거나 새로 물었으면 아무 일도 하지 않는다.
    pub fn stop_writer(&self, id: u64) {
        self.writer.stop(|asked| asked.id == id);
    }

    /// 받아쓰기가 CPU를 쓸 수 있도록 시킨 일을 멈춘다. 모델은 열어 둔다. 저절로 다듬기는 이어 말하는 동안에도 하므로 그것을 맡긴 쪽이
    /// 멈춘다.
    pub(super) fn yield_writer(&self) {
        self.writer.stop(|asked| asked.what == What::Fix);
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
        // 그 사이에 열린 모델이 지시문을 읽었다고 적었을 수 있으므로 닫은 뒤에 지운다.
        self.prefs.forget_instruction();
        self.prefs.forget_writer_check(model);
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
        // 다듬는 지시문을 아직 읽지 못했는지 여부.
        let mut unread = false;
        loop {
            let next = if open.is_some() {
                queue.recv_timeout(CHECK_EVERY)
            } else {
                queue.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            let job = match next {
                Ok(job) => {
                    self.writer.waiting.fetch_sub(1, Ordering::Relaxed);
                    job
                }
                Err(RecvTimeoutError::Timeout) => {
                    if unread && let Some(open) = &mut open {
                        unread = !self.read_tidier(open);
                    }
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
                Job::Prepare(What::Fix) => self.prepare(&mut open),
                Job::Prepare(What::Tidy) => unread = self.open_tidier(&mut open),
                Job::Ask { id, query, since, stop, mut reply } => {
                    let last = self.reply_to(&mut open, &query, since, &stop, &mut reply);
                    unread |= matches!(query, Query::Tidy { .. }) && open.as_ref().is_some_and(Open::is_unread);
                    if let Some(open) = &mut open {
                        open.used = Instant::now();
                    }
                    self.writer.finish(id);
                    self.show_writer(if open.is_some() { Status::Ready } else { Status::Closed });
                    let answered = matches!(last, Reply::Done(_));
                    reply(last);
                    if let Some(open) = open.as_ref().filter(|_| answered) {
                        self.check_file(open.model);
                    }
                }
                #[cfg(test)]
                Job::Barrier(done) => done.send(()).unwrap(),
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

    /// 저절로 다듬는 데 쓸 모델을 열고 저장해 둔 지시문을 올린다. 저장해 둔 것이 없어 읽어야 하면 true.
    fn open_tidier(&'static self, open: &mut Option<Open>) -> bool {
        if !self.view.read(State::tidies) {
            return false;
        }
        self.show_writer(Status::Opening);
        let unread = match self.open_writer(open) {
            Ok(open) if open.is_unread() => true,
            Ok(open) => !self.read_tidier(open),
            Err(e) => {
                error!("Verbatim", "could not open the writer: {e:?}");
                false
            }
        };
        self.show_writer(if open.is_some() { Status::Ready } else { Status::Closed });
        unread
    }

    /// 받아쓰거나 다른 일이 기다리지 않는 동안 다듬는 지시문을 읽어 저장한다. 다 읽었거나 읽을 수 없으면 true.
    fn read_tidier(&self, open: &mut Open) -> bool {
        let aborted = || self.writer.waiting.load(Ordering::Relaxed) > 0 || self.busy();
        let started = Instant::now();
        // 저장해 둔 것을 올리는 일은 금방 끝나므로 받아쓰는 동안에도 한다.
        if open.is_unread() && aborted() {
            return false;
        }
        let first = open.is_unread();
        if first {
            info!("Verbatim", "reading the instruction for tidying");
        }
        let read = match open.writer.prepare(&polish::opening(), false, &aborted) {
            Ok(read) => read,
            Err(e) => {
                // 같은 오류가 날 것이므로 모델을 다시 열 때까지 하지 않는다.
                error!("Verbatim", "could not read the instruction for tidying: {e}");
                return true;
            }
        };
        open.used = Instant::now();
        let took = started.elapsed().as_millis();
        info!("Verbatim", "writer prepared for tidying in {took}ms: first={first} finished={read}");
        if read {
            self.prefs.note_instruction(open.model);
            self.view.update(|s| self.refresh_models(s));
        }
        read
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
        query: &Query,
        since: Instant,
        stop: &AtomicBool,
        reply: &mut OnReply,
    ) -> Reply {
        let stopped = || stop.load(Ordering::Relaxed);
        if stopped() {
            return Reply::Failed(Failure::Stopped);
        }
        if let Query::Scripted { answer, after } = query {
            return play_script(answer, *after, since, &stopped);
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
        if matches!(query, Query::Tidy { .. }) && open.is_unread() {
            // 지시문을 처음부터 읽으면 글을 확정할 때까지 답할 수 없다.
            return Reply::Failed(Failure::Stopped);
        }
        self.show_writer(Status::Busy);
        let waited_ms = since.elapsed().as_millis();
        let answer = match query {
            Query::Tidy { said, order } => open.writer.tidy(&polish::opening(), order, said, &stopped),
            Query::Fix(ask) => open.writer.answer(ask, &stopped, &mut |step| reply(Reply::Step(step))),
            Query::Scripted { .. } => unreachable!("it was answered without the model"),
        };
        match answer {
            Ok(Some(mut done)) => {
                let answered_ms = done.total_ms;
                done.total_ms = since.elapsed().as_millis() as u64;
                info!(
                    "Verbatim",
                    "writer answered: model={} thinking={}ms waited={waited_ms}ms answered={answered_ms}ms total={}ms \
                     cut={} rss={}MB",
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
                    self.prefs.forget_instruction();
                    self.prefs.forget_writer_check(model);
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
                        // 만든 직후에 모두 확인했다.
                        self.prefs.note_writer_check(model, WriterCheck { at: session::now(), suspect: false });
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

    /// 파일에서 열 때 확인하지 않는 부분을 확인한 지 오래되었으면 다른 스레드에서 확인한다. 도중에 받아쓰거나 물으면 멈추고, 잠시 쉰 뒤
    /// 다음에 답했을 때 처음부터 다시 한다.
    fn check_file(&'static self, model: Model) {
        let rests = |&(rested, until): &(Model, Instant)| rested == model && Instant::now() < until;
        if self.writer.resting.lock().unwrap().as_ref().is_some_and(rests)
            || !is_check_due(self.prefs.writer_check(model), session::now())
            || !self.files.bundled(model)
            || !self.is_quiet()
            || self.writer.checking.swap(true, Ordering::Relaxed)
        {
            return;
        }
        spawn("verbatim-check", move || {
            let rest = match self.run_check(model) {
                Ok(true) => CHECK_FILE_EVERY,
                Ok(false) => REST,
                // 확인하지 못하는 까닭은 금방 없어지지 않는다.
                Err(e) => {
                    error!("Verbatim", "could not check the writer: {e}");
                    CHECK_FILE_EVERY
                }
            };
            // 확인한 때를 저장하지 못했어도 답할 때마다 다시 읽지 않는다.
            *self.writer.resting.lock().unwrap() = Some((model, Instant::now() + rest));
            self.writer.checking.store(false, Ordering::Relaxed);
        });
    }

    /// 끝까지 확인했으면 true, 멈췄거나 한 번만 다르게 읽혔으면 false. 상한 것으로 보이면 알리기만 한다. 잘못 보고 지우면 몇 GB를 다시
    /// 받아야 한다.
    fn run_check(&self, model: Model) -> verbatim_engine::Result<bool> {
        let (path, started) = (self.files.bundle(model), Instant::now());
        let quiet = || self.is_quiet();
        let suspect = match check_large(&path, &quiet).map_err(|e| e.to_string())? {
            Large::Same(bytes) => {
                let (id, ms) = (model.id, started.elapsed().as_millis());
                let (size, rss) = (bytes >> 20, platform::rss_bytes() >> 20);
                info!("Verbatim", "writer checked: model={id} {size}MB in {ms}ms, rss={rss}MB");
                self.prefs.note_writer_check(model, WriterCheck { at: session::now(), suspect: false });
                // 전에 잘못 알린 것이면 모델 화면에서 지운다.
                self.view.update(|s| self.refresh_models(s));
                return Ok(true);
            }
            Large::Differs(suspect) if quiet() => suspect,
            Large::Stopped | Large::Differs(_) => {
                info!("Verbatim", "stopped checking the writer");
                return Ok(false);
            }
        };
        // 열려 있으면 메모리에 있는 것을 다시 읽게 된다.
        self.close_writer();
        let damaged = suspect.is_damaged(&quiet).map_err(|e| e.to_string())?;
        error!("Verbatim", "the file of {} was read differently: damaged={damaged:?}", model.id);
        // 확인하는 사이에 모델을 지웠으면 알릴 것이 없다.
        if damaged != Some(true) || !self.files.bundled(model) {
            return Ok(false);
        }
        let told = self.prefs.writer_check(model).is_some_and(|check| check.suspect);
        self.prefs.note_writer_check(model, WriterCheck { at: session::now(), suspect: true });
        self.view.update(|s| self.refresh_models(s));
        if !told {
            self.view.notice(SUSPECT);
        }
        Ok(true)
    }

    /// 전사하고 있거나, 전사 모델을 여닫는 중인지 여부.
    fn transcribing(&self) -> bool {
        self.engine.try_read().map_or(true, |engine| engine.as_ref().is_some_and(|engine| !engine.worker.is_idle()))
    }

    /// 받아쓰지도, 언어 모델에 묻지도, 저장 장치를 많이 읽는 다른 일을 하지도 않고 있는지 여부.
    fn is_quiet(&self) -> bool {
        !self.busy()
            && !self.transcribing()
            && !self.writer.busy()
            && self.writer.waiting.load(Ordering::Relaxed) == 0
            && !self.writer.converting.load(Ordering::Relaxed)
            && self.view.read(|s| s.writer) != Status::Opening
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

/// 파일을 다시 확인할 때가 되었는지 여부. 상한 것으로 보인 파일도 잘못 본 것일 수 있으므로 다시 확인한다. 시계를 앞으로 돌렸다가 되돌린
/// 것은 확인할 때로 본다.
fn is_check_due(last: Option<WriterCheck>, now: u64) -> bool {
    let every = CHECK_FILE_EVERY.as_millis() as u64;
    last.is_none_or(|WriterCheck { at, .. }| !(at..at.saturating_add(every)).contains(&now))
}

/// 모델 대신 정한 답을 물은 때부터 `after` 뒤에 준다.
fn play_script(answer: &str, after: Duration, since: Instant, stopped: &dyn Fn() -> bool) -> Reply {
    const STEP: Duration = Duration::from_millis(5);
    while let Some(left) = after.checked_sub(since.elapsed()) {
        if stopped() {
            return Reply::Failed(Failure::Stopped);
        }
        thread::sleep(left.min(STEP));
    }
    let total_ms = since.elapsed().as_millis() as u64;
    Reply::Done(Done { text: answer.to_owned(), again: false, cut: false, thinking_ms: 0, total_ms })
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        io::{Seek, SeekFrom, Write},
        path::PathBuf,
    };

    use tempfile::TempDir;
    use verbatim_core::{
        ipc::Event,
        record::Source,
        rewrite::{Order, Writer as Kind},
    };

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

    /// "음"을 빼고 `ms` 뒤에 답하게 한다.
    fn scripted(controller: &Controller, ms: i32) {
        controller.script_tidier(Some(Script::new("음 =>", ms)));
    }

    fn tidy(controller: &'static Controller, said: &str) -> (Option<u64>, Receiver<Option<String>>) {
        let (sender, answers) = mpsc::channel();
        let id = controller.ask_tidier(said, Some("ko"), move |answer| {
            let _ = sender.send(answer);
        });
        (id, answers)
    }

    #[test]
    fn a_text_is_tidied_once_and_only_the_last_one() {
        let (controller, _temp) = start(&[]);
        // 모델이 없으면 묻지 않는다.
        assert!(!controller.can_tidy());
        controller.prepare_tidier();
        let (id, answers) = tidy(controller, "음 네 시에 봐요.");
        assert_eq!((id, answers.iter().count()), (None, 0));

        scripted(controller, 100);
        assert!(controller.can_tidy());
        let (_, answers) = tidy(controller, "음 네 시에 봐요.");
        assert_eq!(answers.iter().collect::<Vec<_>>(), [Some("네 시에 봐요.".to_owned())]);
        // 새로 맡기면 앞의 것은 답하지 않고 끝난다.
        let (_, before) = tidy(controller, "음 네 시에 봐요.");
        let (id, answers) = tidy(controller, "음 네 시에 봐요. 음 본관에서요.");
        assert_eq!(before.iter().collect::<Vec<_>>(), [None]);
        assert_eq!(answers.iter().collect::<Vec<_>>(), [Some("네 시에 봐요. 본관에서요.".to_owned())]);
        // 끝난 물음의 번호로 멈춰도 다음 물음은 그대로다.
        let (_, answers) = tidy(controller, "고칠 것이 없어요.");
        controller.stop_writer(id.unwrap());
        assert_eq!(answers.iter().collect::<Vec<_>>(), [Some("고칠 것이 없어요.".to_owned())]);
        // 다른 언어는 묻지 않는다.
        assert_eq!(controller.ask_tidier("Guten Morgen.", Some("de"), |_| panic!("it was not asked")), None);
    }

    #[test]
    fn what_the_user_asked_comes_before_tidying() {
        let (controller, _temp) = start(&[]);
        scripted(controller, 10_000);
        let started = Instant::now();
        let (_, answers) = tidy(controller, "음 네 시에 봐요.");
        // 듣기 시작해도 다듬던 것은 이어 간다.
        controller.yield_writer();
        assert!(answers.recv_timeout(Duration::from_millis(100)).is_err());
        let mut asked = controller.writer.asked.lock().unwrap();
        // 답이 늦는 지시. 모델이 없으므로 정한 답을 쓴다.
        let slow = Query::Scripted { answer: String::new(), after: Duration::from_secs(10) };
        let fix = controller.writer.ask(&mut asked, What::Fix, slow, Box::new(|_| {}));
        drop(asked);
        assert_eq!(answers.iter().collect::<Vec<_>>(), [None]);
        assert_eq!(tidy(controller, "음 네 시에 봐요.").0, None);
        // 시킨 일을 멈췄으면 끝나기를 기다리지 않고 맡길 수 있다.
        scripted(controller, 0);
        controller.stop_writer(fix);
        let (id, answers) = tidy(controller, "음 네 시에 봐요.");
        assert!(id.is_some());
        assert_eq!(answers.iter().collect::<Vec<_>>(), [Some("네 시에 봐요.".to_owned())]);
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    fn a_file_is_checked_once_a_week() {
        let (controller, _temp) = start(&[]);
        let (model, other, now) = (Model::tidier(), catalog::WRITERS[1], session::now());
        let (prefs, week) = (&controller.prefs, 7 * 24 * 60 * 60 * 1000);
        let due = |now| is_check_due(prefs.writer_check(model), now);
        assert!(due(now));
        prefs.note_writer_check(model, WriterCheck { at: now, suspect: false });
        assert!(!due(now) && !due(now + week - 1));
        assert!(due(now + week) && due(now - 1));
        // 상한 것으로 보이면 모델 화면에 적어 두고, 잘못 본 것일 수 있으므로 다시 확인한다.
        prefs.note_writer_check(model, WriterCheck { at: now, suspect: true });
        assert!(!due(now) && due(now + week));
        let suspects = || {
            controller.view.update(|s| controller.refresh_models(s));
            [model, other].map(|model| controller.view.read(|s| s.model(model).file.suspect))
        };
        assert_eq!(suspects(), [true, false]);
        controller.delete_writer(model);
        assert!(due(now));
        assert_eq!(suspects(), [false, false]);
    }

    #[test]
    fn checking_a_file_waits_for_answers_and_dictation() {
        let (controller, _temp) = start(&[]);
        assert!(controller.is_quiet());
        scripted(controller, 200);
        let (_, answers) = tidy(controller, "음 네 시에 봐요.");
        assert!(!controller.is_quiet());
        assert!(answers.recv().unwrap().is_some());
        assert!(controller.is_quiet());
        controller.show_writer(Status::Opening);
        assert!(!controller.is_quiet());
        controller.show_writer(Status::Closed);
        controller.writer.converting.store(true, Ordering::Relaxed);
        assert!(!controller.is_quiet());
        controller.writer.converting.store(false, Ordering::Relaxed);
        controller.begin(false, Source::Keyboard, false, 0);
        assert!(!controller.is_quiet());
    }

    /// 열 때는 알지 못하는 자리가 상한 파일을 답한 뒤에 찾아 한 번 알린다. 파일은 지우지 않는다. 받아쓰는 동안에는 확인하지 않는다.
    #[test]
    #[ignore = "needs model files"]
    fn damage_that_opening_misses_is_told_after_an_answer() {
        let model = Model::tidier();
        let (controller, _temp) = start(&[(model, &format!("gemma-4-E2B-gguf/{}", model.file_name))]);
        controller.change([Change::Writer(model)]);
        let answer = || {
            let (_, replies) = ask(controller, &order(false));
            let last = replies.iter().last();
            assert!(matches!(last, Some(Reply::Done(_))), "{last:?}");
        };
        let settle = || {
            while controller.writer.checking.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(10));
            }
        };
        answer();
        assert!(controller.view.wait_within(Duration::from_secs(300), |_| controller.files.bundled(model)));
        while controller.writer.converting.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(50));
        }
        // 만들면서 확인했으므로 다시 하지 않는다.
        let made = controller.prefs.writer_check(model).unwrap();
        let long_ago = WriterCheck { at: 1, suspect: false };
        answer();
        assert!(!controller.writer.checking.load(Ordering::Relaxed));

        controller.prefs.note_writer_check(model, long_ago);
        let started = Instant::now();
        controller.check_file(model);
        assert!(controller.writer.checking.load(Ordering::Relaxed));
        settle();
        println!("the file was checked in {:?}", started.elapsed());
        assert!(controller.prefs.writer_check(model).unwrap().at >= made.at);

        // 물으면 멈추고, 확인한 것으로 적지 않는다.
        let restart = || {
            *controller.writer.resting.lock().unwrap() = None;
            controller.prefs.note_writer_check(model, long_ago);
        };
        restart();
        controller.check_file(model);
        scripted(controller, 300);
        let (_, answers) = tidy(controller, "음 네 시에 봐요.");
        settle();
        assert_eq!(controller.prefs.writer_check(model), Some(long_ago));
        assert!(answers.recv().unwrap().is_some());
        // 멈춘 뒤에는 잠시 쉰다.
        controller.check_file(model);
        assert!(!controller.writer.checking.load(Ordering::Relaxed));
        controller.script_tidier(None);

        controller.close_writer();
        restart();
        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink = notices.clone();
        controller.view.attach(Box::new(move |event| {
            if let Event::Notice(text) = event {
                sink.lock().unwrap().push(text);
            }
        }));
        controller.set_visible(true);
        let bundle = controller.files.bundle(model);
        let mut file = fs::File::options().read(true).write(true).open(&bundle).unwrap();
        file.seek(SeekFrom::End(-(300 << 20))).unwrap();
        let mut byte = [0];
        std::io::Read::read_exact(&mut file, &mut byte).unwrap();
        file.seek(SeekFrom::Current(-1)).unwrap();
        let mut write = |byte: u8| {
            file.write_all(&[byte]).unwrap();
            file.sync_all().unwrap();
            file.seek(SeekFrom::Current(-1)).unwrap();
        };
        write(byte[0] ^ 1);
        // 답은 한다. 답한 뒤에 찾고, 파일은 그대로 둔다.
        answer();
        assert!(controller.view.wait_within(Duration::from_secs(60), |s| s.model(model).file.suspect));
        settle();
        assert_eq!(*notices.lock().unwrap(), [SUSPECT]);
        assert!(bundle.exists() && controller.files.bundled(model));
        // 계속 쓸 수 있고, 다음 확인에서 또 다르게 읽혀도 다시 알리지 않는다.
        let check_again = || {
            controller.close_writer();
            *controller.writer.resting.lock().unwrap() = None;
            controller.prefs.note_writer_check(model, WriterCheck { at: 1, suspect: true });
            controller.check_file(model);
            settle();
            assert_eq!(notices.lock().unwrap().len(), 1);
            let check = controller.prefs.writer_check(model).unwrap();
            assert!(check.at > 1);
            (check.suspect, controller.view.read(|s| s.model(model).file.suspect))
        };
        answer();
        assert_eq!(check_again(), (true, true));
        // 맞게 읽히면 잘못 본 것이므로 모델 화면의 글을 지운다.
        write(byte[0]);
        assert_eq!(check_again(), (false, false));
        drop(file);
        controller.delete_writer(model);
        assert_eq!(controller.prefs.writer_check(model), None);
        assert!(!bundle.exists() && !controller.view.read(|s| s.model(model).file.suspect));
    }

    /// 두 지시문을 번갈아 읽는 데 걸리는 시간과 다듬는 시간을 적는다.
    #[test]
    #[ignore = "needs model files"]
    fn both_instructions_stay_ready() {
        let model = Model::tidier();
        let (controller, _temp) = start(&[(model, &format!("gemma-4-E2B-gguf/{}", model.file_name))]);
        controller.change([Change::Writer(model)]);
        assert!(controller.can_tidy());
        let ready = |prepare: &dyn Fn()| {
            let started = Instant::now();
            prepare();
            // 준비하는 일이 끝난 뒤에 답한다.
            let (done, closed) = mpsc::channel();
            controller.writer.send(Job::Barrier(done));
            closed.recv().unwrap();
            started.elapsed()
        };
        // 처음에는 여는 데서 끝내고 묻는 것도 거절한다. 한가해지면 읽는다.
        ready(&|| controller.prepare_tidier());
        let (_, answers) = tidy(controller, "내일 회의는 세 시. 아니 네 시에 본관에서 해요.");
        assert_eq!(answers.recv().unwrap(), None);
        // 읽는 도중에 다른 일이 오면 그만두고, 다음에 이어서 읽는다.
        let is_read = || {
            controller
                .files
                .packed_dir(model)
                .read_dir()
                .into_iter()
                .flatten()
                .flatten()
                .any(|file| file.file_name().to_string_lossy().starts_with("prefix-"))
        };
        thread::sleep(CHECK_EVERY + Duration::from_secs(1));
        println!("a job waited for {:?}", ready(&|| {}));
        assert!(!is_read());
        let started = Instant::now();
        while !is_read() {
            assert!(started.elapsed() < Duration::from_secs(60), "the instruction was not read");
            thread::sleep(Duration::from_millis(100));
        }
        println!("the instruction was read in {:?}", started.elapsed());
        for round in 0..4 {
            let tidying = ready(&|| controller.prepare_tidier());
            let (_, answers) = tidy(controller, "내일 회의는 세 시. 아니 네 시에 본관에서 해요.");
            let answer = answers.recv().unwrap().unwrap();
            assert_eq!(polish::settle("내일 회의는 세 시. 아니 네 시에 본관에서 해요.", &answer), answer);
            let fixing = ready(&|| controller.prepare_writer());
            println!("round {round}: tidying {tidying:?}, fixing {fixing:?}, {answer}");
        }

        // 받은 파일로 열어 저장한 지시문을 바꾼 파일로 열어도 그대로 쓴다. 다시 읽었으면 파일도 새로 쓰인다.
        let saved = || {
            let files = controller.files.packed_dir(model).read_dir().unwrap().flatten().map(|file| file.path());
            let mut files: Vec<_> = files.map(|path| (fs::read(&path).unwrap(), path)).collect();
            files.sort_unstable_by(|a, b| a.1.cmp(&b.1));
            files
        };
        let before = saved();
        assert!(controller.view.wait_within(Duration::from_secs(180), |_| controller.files.bundled(model)));
        while controller.writer.converting.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(50));
        }
        controller.close_writer();
        let reopened = ready(&|| controller.prepare_tidier());
        let (_, answers) = tidy(controller, "내일 회의는 세 시. 아니 네 시에 본관에서 해요.");
        assert!(answers.recv().unwrap().is_some());
        println!("reopened from the small file in {reopened:?}");
        assert!(!controller.files.received(model).exists() && saved() == before);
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
        controller.prefs.note_instruction(model);
        controller.close_writer();
        let bundle = controller.files.bundle(model);
        let mut file = fs::File::options().write(true).open(&bundle).unwrap();
        file.seek(SeekFrom::Start(1 << 20)).unwrap();
        file.write_all(&[0xa5; 64]).unwrap();
        drop(file);
        let (_, replies) = ask(controller, &order(false));
        assert_eq!(replies.iter().last(), Some(Reply::Failed(Failure::Damaged)));
        assert!(!controller.files.installed(model) && !bundle.exists());
        // 저장한 지시문도 지워졌으므로 다시 받으면 다시 읽어야 한다.
        assert!(!controller.prefs.has_read_instruction(model));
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
