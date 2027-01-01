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
    polish::{self, Tongue},
    rewrite::{self, Ask, Writer as Kind},
    say,
    settings::Change,
    state::{Ready, Second, State},
    writer::{Done, Failure, Reply, Status, Step},
};
use verbatim_engine::{
    asr::Unsaved,
    error, info,
    writer::{Keep, Large, OpenError, Unfit, Writer, check_large, evict},
};

use super::{Controller, choosing::Doubted, session, spawn, transfers::FREE_SPACE_MARGIN};
use crate::{
    platform,
    prefs::{WriterCheck, code_of},
};

/// 마지막으로 쓴 뒤 이만큼 지나면 닫는다.
const CLOSE_AFTER: Duration = Duration::from_secs(60);

/// 열려 있는 동안 남은 메모리를 확인하는 간격.
const CHECK_EVERY: Duration = Duration::from_secs(5);

/// 말하는 언어의 지시문을 읽다가 전사하느라 멈췄을 때 이어서 읽을 수 있는지 확인하는 간격.
const RESUME_EVERY: Duration = Duration::from_millis(20);

/// 말하는 언어를 정하는 데 쓰는 가장 짧은 글(글자). 말하기 시작한 때의 중간 결과는 다른 언어로 나오는 일이 있다.
const LEAST_HEARD: usize = 10;

/// 언어 모델을 연 뒤에도 남아 있어야 하는 메모리.
pub(super) const SPARE_MEMORY: u64 = 512 << 20;

/// 언어 모델의 파일에서 열 때 확인하지 않는 부분을 확인하는 간격.
const CHECK_FILE_EVERY: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// 그 확인을 멈췄거나 깨진 것으로 보이는 파일을 연 뒤 다시 할 때까지 쉬는 시간. 짧게 끊어 계속 말하면 읽다가 멈추기를 되풀이한다.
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
    /// 저절로 다듬을 말의 구간이 마지막으로 끝난 때.
    heard: Mutex<Instant>,
    /// 음성 키보드로 마지막에 말한 언어. 아직 모르면 `None`.
    spoken: Mutex<Option<Tongue>>,
    /// 다듬는 지시문을 아직 읽지 못한 언어.
    unread: Mutex<Vec<Unread>>,
    /// 저절로 다듬을 때 모델 대신 쓰는 답.
    script: Mutex<Option<Script>>,
    /// 음성 모델이 헷갈린 낱말.
    pub(super) doubted: Doubted,
    /// 받은 파일을 작은 파일로 바꾸는 중인지 여부. 한 번에 하나만 한다.
    pub(super) converting: AtomicBool,
    /// 파일을 확인하는 중인지 여부.
    checking: AtomicBool,
    /// 마지막으로 확인한 모델과, 다시 확인하지 않고 쉬는 때의 끝.
    resting: Mutex<Option<(Model, Instant)>>,
    /// 깨진 것으로 읽혔지만 지우지 않은 모델과, 다시 열어 보지 않는 때의 끝.
    spoiled: Mutex<Option<(Model, Instant)>>,
    /// 바꾸지 못한 모델.
    given_up: Mutex<Option<Model>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unread {
    tongue: Tongue,
    /// 지금 이 언어로 말하고 있어 말이 끝나기 전에 읽어야 하는지 여부. 아니면 받아쓰지 않는 동안 읽는다.
    now: bool,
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
        tongue: Tongue,
    },
    /// 정리를 마친 글에서 음성 모델이 헷갈린 낱말을 고른다.
    Choose {
        said: String,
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
    /// 다 받아쓴 기록에서 음성 모델이 헷갈린 낱말을 고른다.
    Mend,
    /// 모델을 닫고 알린다.
    Close(Option<Sender<()>>),
    /// 앞의 일이 끝났음을 알린다.
    #[cfg(test)]
    Barrier(Sender<()>),
}

/// 열려 있는 언어 모델.
pub(super) struct Open {
    model: Model,
    writer: Writer,
    used: Instant,
}

impl Open {
    fn kind(&self) -> Kind {
        self.model.writer.expect("only language models are opened here").kind
    }

    pub(super) fn weigh(&mut self, texts: &[&str], aborted: &dyn Fn() -> bool) -> Option<Vec<(f64, usize)>> {
        self.writer.weigh(texts, aborted)
    }

    /// 이 언어를 다듬는 지시문을 읽어 두지도 저장해 두지도 않았는지 여부.
    fn is_unread(&self, tongue: Tongue) -> bool {
        !self.writer.is_prepared(&polish::opening(self.kind(), tongue), false)
    }
}

impl Desk {
    /// lock을 잡은 채 panic이 나서 더 쓸 수 없는지 여부. 새 lock을 더하면 여기에도 넣는다.
    pub(super) fn is_broken(&self) -> bool {
        self.asked.is_poisoned()
            || self.heard.is_poisoned()
            || self.spoken.is_poisoned()
            || self.unread.is_poisoned()
            || self.script.is_poisoned()
            || self.resting.is_poisoned()
            || self.spoiled.is_poisoned()
            || self.given_up.is_poisoned()
            || self.doubted.is_broken()
    }

    pub(super) fn new() -> (Self, Receiver<Job>) {
        let (jobs, queue) = mpsc::channel();
        let desk = Self {
            jobs,
            asked: Mutex::default(),
            next: AtomicU64::new(1),
            waiting: AtomicUsize::default(),
            heard: Mutex::new(Instant::now()),
            spoken: Mutex::default(),
            unread: Mutex::default(),
            script: Mutex::default(),
            doubted: Doubted::default(),
            converting: AtomicBool::new(false),
            checking: AtomicBool::new(false),
            resting: Mutex::default(),
            spoiled: Mutex::default(),
            given_up: Mutex::default(),
        };
        (desk, queue)
    }

    pub(super) fn send(&self, job: Job) {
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

    /// 맡긴 일이 기다리고 있는지 여부.
    pub(super) fn is_waited(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) > 0
    }

    pub(super) fn busy(&self) -> bool {
        self.asked.lock().unwrap().is_some()
    }

    /// `used`에 마지막으로 쓴 모델을 `now`에 닫아도 되는지 여부.
    fn is_idle(&self, used: Instant, now: Instant) -> bool {
        now.saturating_duration_since(used.max(*self.heard.lock().unwrap())) >= CLOSE_AFTER
    }

    /// 이 언어의 지시문을 읽게 한다. 새로 맡겼거나 서두르게 했으면 true.
    fn want(&self, tongue: Tongue, now: bool) -> bool {
        let mut unread = self.unread.lock().unwrap();
        match unread.iter_mut().find(|unread| unread.tongue == tongue) {
            Some(unread) if now && !unread.now => unread.now = true,
            Some(_) => return false,
            None => unread.push(Unread { tongue, now }),
        }
        true
    }

    /// 다음에 읽을 지시문. 말하고 있는 언어를 먼저 읽는다.
    fn next_unread(&self) -> Option<Unread> {
        let unread = self.unread.lock().unwrap();
        unread.iter().find(|unread| unread.now).or(unread.first()).copied()
    }

    fn forget_unread(&self, tongue: Tongue) {
        self.unread.lock().unwrap().retain(|unread| unread.tongue != tongue);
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
    /// 지시문을 처음 읽는 일은 오래 걸리고 전사와 CPU를 다투므로, 저장해 둔 것이 없으면 받아쓰지 않는 동안 읽는다. 그 언어로 말하고 있으면
    /// 기다리지 않고 전사하는 틈에 읽는다([`Self::hear_tongue`]).
    pub fn prepare_tidier(&self) {
        if self.writer.script.lock().unwrap().is_none() {
            self.writer.send(Job::Prepare(What::Tidy));
        }
    }

    /// 저절로 다듬을 말의 구간이 끝났음을 알린다. 고칠 것이 없는 말을 길게 하는 동안 모델이 닫히면, 말이 끝나고 글 전체를 물을 때 처음부터
    /// 다시 열어야 한다.
    pub(super) fn hold_writer(&self) {
        if self.view.read(State::tidies) && !self.field.lock().unwrap().phrase {
            *self.writer.heard.lock().unwrap() = Instant::now();
        }
    }

    /// 쓰는 언어의 지시문을 이 앱과 모델로 읽은 적이 없으면, 받아쓰지 않는 동안 한 번 읽어 저장한다. 하지 않으면 처음 하는 말을 다듬지
    /// 못한다.
    pub fn save_instruction(&self) {
        let model = self.view.settings().writer;
        let unread = |tongue| !self.prefs.has_read_instruction(model, tongue);
        if self.view.read(State::tidies) && self.usual_tongue().is_some_and(unread) {
            self.prepare_tidier();
        }
    }

    /// 받은 직후에 하는 준비(작은 파일로 바꾸기, 지시문 읽기)를 마치기 전에 앱이 꺼졌으면 다시 한다. 앱을 켤 때 부른다.
    #[cfg_attr(not(windows), expect(dead_code, reason = "the phone does it when its keyboard opens"))]
    pub fn finish_readying(&self) {
        let model = self.view.settings().writer;
        if self.view.read(State::tidies) && !self.files.bundled(model) {
            self.prepare_tidier();
        }
        self.save_instruction();
    }

    /// 고른 언어 모델을 처음 쓸 수 있게 준비하고 있는지 여부.
    #[cfg_attr(not(windows), expect(dead_code, reason = "only the tray menu of Windows shows it"))]
    pub fn is_readying(&self) -> bool {
        self.writer.converting.load(Ordering::Relaxed) || self.writer.next_unread().is_some()
    }

    /// 다음에 말할 것으로 보는 언어. 설정에서 정한 언어이고, 자동이면 마지막으로 말한 언어다. 다듬지 않는 언어를 정했으면 `None`.
    fn usual_tongue(&self) -> Option<Tongue> {
        match self.view.settings().language.as_deref() {
            Some(code) => Tongue::ALL.into_iter().find(|&tongue| code_of(tongue) == code),
            None => {
                let mut spoken = self.writer.spoken.lock().unwrap();
                *spoken = spoken.or_else(|| {
                    let code = self.prefs.spoken()?;
                    Tongue::ALL.into_iter().find(|&tongue| code_of(tongue) == code)
                });
                Some(spoken.unwrap_or(Tongue::Korean))
            }
        }
    }

    /// 음성 키보드로 말한 글 `said`에서 언어를 알아 둔다. 그 언어의 지시문을 읽은 적이 없으면 말하는 동안 읽기 시작한다. 검색창처럼
    /// 다듬지 않는 칸에 말할 때는 모델을 열지 않으려고 읽지 않는다.
    pub(super) fn hear_tongue(&self, said: &str, code: Option<&str>) {
        if said.chars().count() < LEAST_HEARD || !self.view.read(State::tidies) {
            return;
        }
        let Some(tongue) = Tongue::of(said, code) else { return };
        if self.writer.spoken.lock().unwrap().replace(tongue) != Some(tongue) {
            self.prefs.note_spoken(code_of(tongue));
        }
        let model = self.view.settings().writer;
        let unread = !self.field.lock().unwrap().phrase && !self.prefs.has_read_instruction(model, tongue);
        if unread && self.writer.want(tongue, true) {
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
        let tongue = Tongue::of(said, code)?;
        let script = self.writer.script.lock().unwrap().clone();
        let query = match script {
            Some(script) => Query::Scripted { answer: script.answer(said), after: script.after },
            None if self.can_tidy() => Query::Tidy { said: said.to_owned(), tongue },
            None => return None,
        };
        self.ask_quietly(query, reply)
    }

    /// 정리를 마친 글 `said`에서 음성 모델이 헷갈린 낱말을 고르게 하고 물음의 번호를 돌려준다. 바꿀 것이 있으면 바꾼 글을, 없으면 `None`을
    /// 넘긴다. 나머지는 [`Self::ask_tidier`]와 같다.
    pub fn ask_chooser(&self, said: &str, reply: impl FnOnce(Option<String>) + Send + 'static) -> Option<u64> {
        if !self.has_doubts() {
            return None;
        }
        self.ask_quietly(Query::Choose { said: said.to_owned() }, reply)
    }

    fn ask_quietly(&self, query: Query, reply: impl FnOnce(Option<String>) + Send + 'static) -> Option<u64> {
        self.yield_import();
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
        self.yield_import();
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
        self.delete_file(model);
        self.close_writer();
        // 그 사이에 열린 모델이 지시문을 읽었다고 적었을 수 있으므로 닫은 뒤에 지운다.
        self.prefs.forget_instruction(model);
        self.prefs.forget_writer_check(model);
        *self.writer.spoiled.lock().unwrap() = None;
    }

    /// 모델을 닫은 뒤에 파일을 지운다. 고른 모델이었으면 기기에 있는 다른 언어 모델을 고른다.
    pub(super) fn delete_writer(&'static self, model: Model) {
        self.close_and_delete(model);
        self.writer.given_up.lock().unwrap().take_if(|given_up| *given_up == model);
        self.view.update(|s| self.refresh_models(s));
        self.choose_installed_writer();
    }

    /// 고른 언어 모델이 기기에 없으면 받아 둔 다른 것을 고른다. 없으면 그대로 둔다.
    pub(super) fn choose_installed_writer(&'static self) {
        if self.view.read(|s| s.writer_model().is_none())
            && let Some(other) = catalog::WRITERS.into_iter().find(|&other| self.files.installed(other))
        {
            self.change([Change::Writer(other)]);
        }
    }

    pub(super) fn run_writer(&'static self, queue: Receiver<Job>) {
        let mut open: Option<Open> = None;
        loop {
            let next = if open.is_some() {
                let hurries = self.writer.next_unread().is_some_and(|unread| unread.now);
                queue.recv_timeout(if hurries { RESUME_EVERY } else { CHECK_EVERY })
            } else {
                queue.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            let job = match next {
                Ok(job) => {
                    self.writer.waiting.fetch_sub(1, Ordering::Relaxed);
                    job
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(open) = &mut open {
                        self.read_unread(open);
                    }
                    let idle = open.as_ref().is_some_and(|open| self.writer.is_idle(open.used, Instant::now()));
                    let short = platform::available_memory() < SPARE_MEMORY;
                    // 언어 모델보다 다시 받아쓰는 모델을 먼저 닫는다.
                    if short && !idle && self.give_up_second(Second::Short, None) {
                        continue;
                    }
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
                Job::Prepare(What::Tidy) => self.open_tidier(&mut open),
                Job::Mend => {
                    self.mend_records(&mut open);
                    self.show_writer(if open.is_some() { Status::Ready } else { Status::Closed });
                }
                Job::Ask { id, query, since, stop, mut reply } => {
                    let last = self.reply_to(&mut open, &query, since, &stop, &mut reply);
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

    /// 저절로 다듬는 데 쓸 모델을 열고 쓰는 언어의 저장해 둔 지시문을 올린다. 저장해 둔 것이 없으면 읽을 것으로 적어 둔다.
    fn open_tidier(&'static self, open: &mut Option<Open>) {
        if !self.view.read(State::tidies) {
            return;
        }
        let tongue = self.usual_tongue();
        if tongue.is_none() && self.writer.next_unread().is_none() {
            return;
        }
        self.show_writer(Status::Opening);
        match self.open_writer(open) {
            Ok(open) => {
                if let Some(tongue) = tongue {
                    self.load_tidier(open, tongue);
                }
            }
            Err(failure) => self.tell_unopened(&failure),
        }
        self.show_writer(if open.is_some() { Status::Ready } else { Status::Closed });
    }

    /// 저장해 둔 지시문을 올린다. 금방 끝나므로 받아쓰는 동안에도 한다. 저장해 둔 것이 없으면 읽을 것으로 적어 둔다.
    fn load_tidier(&self, open: &mut Open, tongue: Tongue) {
        // 저장해 둔 파일이 깨졌으면 올리지 못한다.
        if open.is_unread(tongue) || !self.read_tidier(open, Unread { tongue, now: false }) {
            self.writer.want(tongue, false);
        }
    }

    /// 읽을 것으로 적어 둔 지시문을 할 수 있는 만큼 읽어 저장한다.
    fn read_unread(&self, open: &mut Open) {
        if self.writer.next_unread().is_none() {
            return;
        }
        if !self.view.read(State::tidies) {
            return self.writer.unread.lock().unwrap().clear();
        }
        // 다른 모델을 골랐으면 곧 닫힌다. 여기서 읽으면 새 모델로 읽을 것을 잊는다.
        if open.model != self.view.settings().writer {
            return;
        }
        while let Some(unread) = self.writer.next_unread() {
            if self.must_wait(unread) || !self.read_tidier(open, unread) {
                return;
            }
        }
        // 마지막에 읽은 것이 모델에 남으므로 다음에 쓸 것을 올려 둔다.
        if let Some(tongue) = self.usual_tongue().filter(|&tongue| !open.is_unread(tongue)) {
            self.read_tidier(open, Unread { tongue, now: false });
        }
    }

    /// 지시문을 읽지 않고 기다려야 하는지 여부. 말하는 언어의 지시문은 받아쓰는 동안에도 전사하지 않는 틈에 읽는다.
    fn must_wait(&self, unread: Unread) -> bool {
        self.writer.is_waited() || self.is_comparing() || if unread.now { self.transcribing() } else { self.busy() }
    }

    /// 다듬는 지시문을 읽어 저장하거나 저장해 둔 것을 올린다. 도중에 멈추면 false이고, 다시 부르면 이어서 읽는다. 더 읽지 않아도 되면 true.
    fn read_tidier(&self, open: &mut Open, unread: Unread) -> bool {
        let Unread { tongue, now } = unread;
        let (started, first) = (Instant::now(), open.is_unread(tongue));
        let opening = polish::opening(open.kind(), tongue);
        let read = open.writer.prepare(&opening, false, &|| self.must_wait(unread));
        open.used = Instant::now();
        let took = started.elapsed().as_millis();
        match read {
            Ok(true) => {
                info!("Verbatim", "writer prepared for tidying {tongue:?} in {took}ms: first={first} now={now}");
                self.prefs.note_instruction(open.model, tongue);
                self.view.update(|s| self.refresh_models(s));
            }
            Ok(false) => return false,
            // 같은 오류가 날 것이므로 다시 맡길 때까지 하지 않는다.
            Err(e) => error!("Verbatim", "could not read the instruction for tidying: {e}"),
        }
        self.writer.forget_unread(tongue);
        true
    }

    fn prepare(&'static self, open: &mut Option<Open>) {
        if self.view.read(|s| s.writer_model().is_none()) {
            return;
        }
        self.show_writer(Status::Opening);
        let prepared = self.open_writer(open).inspect_err(|failure| self.tell_unopened(failure)).and_then(|open| {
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
        if let Query::Choose { said } = query {
            let open = open.as_mut().filter(|open| open.model == chosen);
            let was_open = open.is_some();
            let text = self.choose_words(open, said, since, stop);
            if was_open {
                // 확률을 재느라 사라진 지시문을, 답한 뒤에 다시 올려 둔다.
                self.prepare_tidier();
            }
            let done = |text| Done { text, again: false, cut: false, thinking_ms: 0, total_ms: 0 };
            return text.map_or(Reply::Failed(Failure::Stopped), |text| Reply::Done(done(text)));
        }
        if open.as_ref().is_none_or(|open| open.model != chosen) && self.files.installed(chosen) {
            self.show_writer(Status::Opening);
            reply(Reply::Step(Step::Opening));
        }
        let open = match self.open_writer(open) {
            Ok(open) => open,
            Err(failure) => {
                match query {
                    // 저절로 다듬는 쪽은 까닭을 보여 주지 않는다.
                    Query::Tidy { .. } => self.tell_unopened(&failure),
                    _ => error!("Verbatim", "could not open the writer: {failure:?}"),
                }
                return Reply::Failed(failure);
            }
        };
        if let Query::Tidy { tongue, .. } = query
            && open.is_unread(*tongue)
        {
            // 지시문을 처음부터 읽으면 글을 확정할 때까지 답할 수 없다. 다음에 다듬을 수 있도록 읽어 둔다.
            self.writer.want(*tongue, false);
            return Reply::Failed(Failure::Stopped);
        }
        self.show_writer(Status::Busy);
        let waited_ms = since.elapsed().as_millis();
        let answer = match query {
            Query::Tidy { said, tongue } => {
                let kind = open.kind();
                open.writer.tidy(&polish::opening(kind, *tongue), &polish::order(kind, said, *tongue), said, &stopped)
            }
            Query::Fix(ask) => open.writer.answer(ask, &stopped, &mut |step| reply(Reply::Step(step))),
            Query::Choose { .. } | Query::Scripted { .. } => unreachable!("it was answered above"),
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

    /// 답을 기다리는 곳이 없을 때 열지 못했다. 파일을 지웠으면 알리고, 아니면 로그에만 적는다.
    fn tell_unopened(&self, failure: &Failure) {
        error!("Verbatim", "could not open the writer: {failure:?}");
        if *failure == Failure::Damaged {
            self.view.notice(failure.text());
        }
    }

    /// `model`을 열 메모리가 남아 있는지 본다. 모자라면 다시 받아쓰는 모델을 닫고 다시 본다.
    fn make_room(&self, model: Model) -> Result<(), Failure> {
        let bundled = self.files.bundled(model);
        let needed = SPARE_MEMORY + model.writer.map_or(model.size_bytes, |writer| writer.needed_bytes(bundled));
        let enough = || platform::available_memory() >= needed;
        if enough() || self.give_up_second(Second::Short, None) && enough() {
            return Ok(());
        }
        let (available, needed) = (platform::available_memory() >> 20, needed >> 20);
        info!(
            "Verbatim",
            "no memory for the writer: available={available}MB needed={needed}MB bundled={bundled} beside={}",
            self.transcriber_label()
        );
        Err(Failure::NoMemory)
    }

    /// 로그에 적을, 열려 있는 음성 모델과 그것을 실행하는 장치. NPU로 연 모델은 앱의 메모리에 보이지 않는 메모리를 몇 GB까지 쓴다.
    fn transcriber_label(&self) -> String {
        let label = |ready: &Ready| format!("{} on {}", ready.model.id, ready.device.label());
        self.view.read(|s| s.ready().map_or_else(|| "none".to_owned(), label))
    }

    /// 고른 언어 모델이 열려 있게 한다.
    pub(super) fn open_writer<'a>(&'static self, open: &'a mut Option<Open>) -> Result<&'a mut Open, Failure> {
        let settings = self.view.settings();
        let model = settings.writer;
        open.take_if(|open| open.model != model);
        if open.is_none() {
            if !self.files.installed(model) {
                return Err(Failure::NoModel);
            }
            let waits = |&(spoiled, until): &(Model, Instant)| spoiled == model && Instant::now() < until;
            if self.writer.spoiled.lock().unwrap().as_ref().is_some_and(waits) {
                return Err(Failure::Suspect);
            }
            self.make_room(model)?;
            let started = Instant::now();
            let threads = settings.threads.min(MAX_THREADS);
            let path = self.files.path(model);
            let opened = self.open_file(model, &path, threads).or_else(|e| {
                // 여는 사이에 바꾸기가 끝나 받은 파일이 지워졌으면 바꾼 파일로 연다.
                let now = self.files.path(model);
                if now == path { Err(e) } else { self.open_file(model, &now, threads) }
            });
            let opened = match opened {
                Err(OpenError::Unfit(Unfit::Damaged)) => self.open_again(model, threads)?,
                opened => opened,
            };
            let writer = opened.map_err(|e| match e {
                OpenError::Unfit(Unfit::Newer) => Failure::Newer,
                OpenError::Unfit(Unfit::Outdated) => Failure::Outdated,
                OpenError::Unfit(Unfit::Damaged) => Failure::Damaged,
                OpenError::Other(e) => Failure::Broken(e),
            })?;
            info!(
                "Verbatim",
                "writer opened: model={} threads={threads} in {}ms, rss={}MB available={}MB beside={}",
                model.id,
                started.elapsed().as_millis(),
                platform::rss_bytes() >> 20,
                platform::available_memory() >> 20,
                self.transcriber_label()
            );
            *open = Some(Open { model, writer, used: Instant::now() });
        }
        Ok(open.as_mut().expect("the model was just opened"))
    }

    /// 깨진 것으로 읽힌 파일을 저장 장치에서 다시 읽어 연다. 메모리에 있던 사본만 상했을 수 있기 때문이다. 또 깨진 것으로 읽히면 지운다.
    ///
    /// 메모리에서 비우지 못했으면 같은 사본을 다시 읽은 것일 수 있으므로 지우지 않고, 상했을 수 있다고 한 번 알린다.
    fn open_again(&'static self, model: Model, threads: usize) -> Result<Result<Writer, OpenError>, Failure> {
        let path = self.files.bundle(model);
        let evicted = evict(&path).unwrap_or_else(|e| {
            error!("Verbatim", "could not evict the file of {}: {e}", model.id);
            false
        });
        let opened = self.open_file(model, &path, threads);
        let damaged = matches!(opened, Err(OpenError::Unfit(Unfit::Damaged)));
        error!("Verbatim", "the file of {} was read as damaged: evicted={evicted} again={damaged}", model.id);
        if damaged && !evicted {
            // 다음에 열리면 답한 뒤에 바로 확인해서 알린 것을 지운다.
            self.suspect(model, 0);
            *self.writer.spoiled.lock().unwrap() = Some((model, Instant::now() + REST));
            return Err(Failure::Suspect);
        }
        if damaged {
            self.delete_file(model);
            self.prefs.forget_instruction(model);
            self.prefs.forget_writer_check(model);
            self.view.update(|s| self.refresh_models(s));
            self.choose_installed_writer();
        }
        Ok(opened)
    }

    /// 파일이 상한 것으로 보인다고 `at`에 적고, 전에 알리지 않았으면 알린다.
    fn suspect(&self, model: Model, at: u64) {
        let told = self.prefs.writer_check(model).is_some_and(|check| check.suspect);
        self.prefs.note_writer_check(model, WriterCheck { at, suspect: true });
        self.view.update(|s| self.refresh_models(s));
        if !told {
            self.view.notice(say::models::writer_suspect());
        }
    }

    /// `path`의 파일로 연다. 받은 파일이면 열면서 작은 파일로 바꾸기 시작한다. 공간이 모자라면 이번에는 바꾸지 않는다.
    fn open_file(&'static self, model: Model, path: &Path, threads: usize) -> Result<Writer, OpenError> {
        let (bundle, prefixes) = (self.files.bundle(model), self.files.packed_dir(model));
        let (size, rough) = model.writer.map_or((0, 0), |writer| (writer.bundle_bytes, writer.rough_bytes));
        let space = self.spare_space();
        let converts = path != bundle
            && *self.writer.given_up.lock().unwrap() != Some(model)
            && space >= size + FREE_SPACE_MARGIN
            && !self.writer.converting.swap(true, Ordering::Relaxed);
        let taken = if converts { size } else { 0 };
        let keep = Keep {
            origin: Some(model.origin()),
            bundle: converts.then_some(&*bundle),
            prefixes: Some(&prefixes),
            rough: space >= taken + rough + FREE_SPACE_MARGIN,
        };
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
        self.suspect(model, session::now());
        Ok(true)
    }

    /// 전사하고 있거나, 전사 모델을 여닫는 중인지 여부.
    fn transcribing(&self) -> bool {
        self.engine.try_read().map_or(true, |engine| engine.as_ref().is_some_and(|engine| !engine.worker.is_idle()))
    }

    /// 받아쓰지도, 언어 모델에 묻지도, 저장 장치를 많이 읽는 다른 일을 하지도 않고 있는지 여부.
    fn is_quiet(&self) -> bool {
        !self.busy()
            && !self.is_comparing()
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
    use verbatim_core::{ipc::Event, keyboard::Field, record::Source, rewrite::Order};
    use verbatim_engine::asr;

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
    fn the_model_stays_open_while_the_user_keeps_talking() {
        let (desk, _queue) = Desk::new();
        let used = *desk.heard.lock().unwrap();
        let second = Duration::from_secs(1);
        assert!(!desk.is_idle(used, used + CLOSE_AFTER - second));
        assert!(desk.is_idle(used, used + CLOSE_AFTER));
        // 묻지 않았어도 말하는 구간이 끝났으면 그때부터 센다.
        let heard = used + CLOSE_AFTER - second;
        *desk.heard.lock().unwrap() = heard;
        assert!(!desk.is_idle(used, used + CLOSE_AFTER));
        assert!(desk.is_idle(used, heard + CLOSE_AFTER));
        // 그 뒤에 물었으면 물은 때부터 센다.
        assert!(!desk.is_idle(heard + second, heard + CLOSE_AFTER));
    }

    #[test]
    fn the_language_being_spoken_is_read_first() {
        let (desk, _queue) = Desk::new();
        assert!(desk.want(Tongue::Korean, false) && !desk.want(Tongue::Korean, false));
        assert!(desk.want(Tongue::English, false));
        assert_eq!(desk.next_unread(), Some(Unread { tongue: Tongue::Korean, now: false }));
        // 말하기 시작하면 먼저 읽는다. 같은 것을 두 번 맡기지는 않는다.
        assert!(desk.want(Tongue::English, true) && !desk.want(Tongue::English, true));
        assert!(!desk.want(Tongue::English, false));
        assert_eq!(desk.next_unread(), Some(Unread { tongue: Tongue::English, now: true }));
        desk.forget_unread(Tongue::English);
        assert_eq!(desk.next_unread(), Some(Unread { tongue: Tongue::Korean, now: false }));
        desk.forget_unread(Tongue::Korean);
        assert_eq!(desk.next_unread(), None);
    }

    /// 크기와 머리만 맞고 봉인이 틀린 파일을 언어 모델의 자리에 둔 제어부와, 화면이 받는 알림.
    fn start_damaged() -> (&'static Controller, TempDir, Arc<Mutex<Vec<String>>>) {
        let model = catalog::DEFAULT_WRITER;
        let (controller, temp) = start(&[]);
        pretend_received(controller, model);
        controller.change([Change::Writer(model)]);
        assert!(controller.can_tidy());
        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink = notices.clone();
        controller.view.attach(Box::new(move |event| {
            if let Event::Notice(text) = event {
                sink.lock().unwrap().push(text);
            }
        }));
        controller.set_visible(true);
        (controller, temp, notices)
    }

    /// 크기와 머리만 맞는 파일을 둔다. 받은 것으로 보이지만 열리지는 않는다.
    fn pretend_received(controller: &Controller, model: Model) {
        let start = [&b"VERBMODL"[..], &[0; 16], &64u64.to_le_bytes(), &model.origin()].concat();
        fs::write(controller.files.bundle(model), start).unwrap();
        controller.view.update(|s| controller.refresh_models(s));
    }

    #[test]
    fn any_model_on_the_device_tidies_and_takes_the_place_of_a_missing_one() {
        let (controller, _temp) = start(&[]);
        // 다듬지 않는 언어로 두면 고르는 것만으로 모델을 열지 않는다.
        controller.change([Change::Language(Some("de".to_owned()))]);
        controller.choose_installed_writer();
        assert_eq!(controller.view.settings().writer, catalog::DEFAULT_WRITER);
        assert!(!controller.can_tidy());
        let [_, first, second, _] = catalog::WRITERS;
        for model in [first, second] {
            pretend_received(controller, model);
        }
        controller.choose_installed_writer();
        assert_eq!(controller.view.settings().writer, first);
        assert!(controller.can_tidy());
        // 고른 것이 있으면 바꾸지 않는다.
        controller.change([Change::Writer(second)]);
        controller.choose_installed_writer();
        assert_eq!(controller.view.settings().writer, second);
        controller.delete_writer(second);
        assert_eq!(controller.view.settings().writer, first);
        controller.delete_writer(first);
        assert!(!controller.can_tidy());
    }

    /// 앞에서 맡긴 일이 끝날 때까지 기다린다.
    fn finish_jobs(controller: &Controller) {
        let (done, finished) = mpsc::channel();
        controller.writer.send(Job::Barrier(done));
        finished.recv().unwrap();
    }

    #[test]
    fn a_damaged_model_is_deleted_and_told_once() {
        let ways: [fn(&'static Controller); 3] = [
            |controller| controller.prepare_tidier(),
            |controller| controller.prepare_writer(),
            |controller| assert_eq!(tidy(controller, "음 네 시에 봐요.").1.iter().collect::<Vec<_>>(), [None]),
        ];
        for open in ways {
            let (controller, _temp, notices) = start_damaged();
            open(controller);
            controller.prepare_writer();
            finish_jobs(controller);
            assert_eq!(*notices.lock().unwrap(), [Failure::Damaged.text()]);
            assert!(!controller.files.bundle(catalog::DEFAULT_WRITER).exists() && !controller.can_tidy());
            assert_eq!(controller.view.read(|s| s.writer), Status::Closed);
        }
        // 연필로 물었으면 답으로 알리므로 따로 알리지 않는다.
        let (controller, _temp, notices) = start_damaged();
        let (_, replies) = ask(controller, &order(false));
        assert_eq!(replies.iter().last(), Some(Reply::Failed(Failure::Damaged)));
        assert!(notices.lock().unwrap().is_empty() && !controller.files.installed(catalog::DEFAULT_WRITER));
    }

    /// 파일이 메모리에 남아 있으면 저장 장치에서 다시 읽은 것이 아니다.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_model_that_may_be_damaged_only_in_memory_is_kept() {
        let model = catalog::DEFAULT_WRITER;
        let (controller, _temp, notices) = start_damaged();
        let bundle = controller.files.bundle(model);
        // 메모리에만 있는 파일이라 비워지지 않는다.
        let memory = tempfile::tempdir_in("/dev/shm").unwrap();
        let kept = memory.path().join("model.bundle");
        fs::copy(&bundle, &kept).unwrap();
        fs::remove_file(&bundle).unwrap();
        std::os::unix::fs::symlink(&kept, &bundle).unwrap();
        for _ in 0..2 {
            controller.prepare_tidier();
            finish_jobs(controller);
            assert_eq!(*notices.lock().unwrap(), [say::models::writer_suspect()]);
            assert!(bundle.exists() && controller.view.read(|s| s.model(model).file.suspect));
        }
        // 말할 때마다 다시 읽지 않는다.
        let until = *controller.writer.spoiled.lock().unwrap();
        let (_, replies) = ask(controller, &order(false));
        assert_eq!(replies.iter().last(), Some(Reply::Failed(Failure::Suspect)));
        assert!(until.is_some() && *controller.writer.spoiled.lock().unwrap() == until);
        // 지우고 다시 받으면 바로 연다.
        controller.delete_writer(model);
        assert!(controller.writer.spoiled.lock().unwrap().is_none() && !bundle.exists());
    }

    #[test]
    fn words_that_will_not_be_tidied_neither_open_nor_hold_the_model() {
        let model = catalog::DEFAULT_WRITER;
        let (controller, _temp) = start(&[]);
        pretend_received(controller, model);
        controller.change([Change::Writer(model), Change::Language(None)]);
        assert!(controller.can_tidy());
        let heard = || *controller.writer.heard.lock().unwrap();
        let before = heard();
        let speak = |field: Field| {
            controller.type_into(field);
            controller.hold_writer();
            controller.hear_tongue("The meeting is on Monday.", Some("en"));
            (heard() > before, controller.writer.next_unread())
        };
        assert_eq!(speak(Field { phrase: true, ..Field::default() }), (false, None));
        // 말한 언어는 안다.
        assert_eq!(controller.usual_tongue(), Some(Tongue::English));
        assert_eq!(speak(Field::default()), (true, Some(Unread { tongue: Tongue::English, now: true })));
    }

    #[test]
    fn the_usual_language_is_the_chosen_or_the_last_spoken_one() {
        let (controller, _temp) = start(&[]);
        let choose = |code: Option<&str>| controller.change([Change::Language(code.map(str::to_owned))]);
        assert_eq!(controller.usual_tongue(), Some(Tongue::Korean));
        choose(Some("en"));
        assert_eq!(controller.usual_tongue(), Some(Tongue::English));
        // 다듬지 않는 언어를 정했으면 읽을 지시문이 없다.
        choose(Some("de"));
        assert_eq!(controller.usual_tongue(), None);
        choose(None);
        assert_eq!(controller.usual_tongue(), Some(Tongue::Korean));
        // 앱을 다시 시작해도 마지막에 말한 언어를 안다.
        *controller.writer.spoken.lock().unwrap() = None;
        controller.prefs.note_spoken("ja");
        assert_eq!(controller.usual_tongue(), Some(Tongue::Japanese));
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
        let (model, other, now) = (catalog::DEFAULT_WRITER, catalog::WRITERS[1], session::now());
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
        let model = catalog::DEFAULT_WRITER;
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
        assert_eq!(*notices.lock().unwrap(), [say::models::writer_suspect()]);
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
        let model = catalog::DEFAULT_WRITER;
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

    /// 헷갈린 낱말을 문맥으로 고르고, 그 뒤에도 바로 다듬을 수 있다. 걸린 시간을 적는다.
    #[test]
    #[ignore = "needs model files"]
    fn a_doubted_word_is_chosen_by_the_context() {
        let model = catalog::DEFAULT_WRITER;
        let (controller, _temp) = start(&[(model, &format!("gemma-4-E2B-gguf/{}", model.file_name))]);
        controller.change([Change::Writer(model)]);
        let choose = |said: &str| {
            let (sender, answers) = mpsc::channel();
            let id = controller.ask_chooser(said, move |answer| sender.send(answer).unwrap());
            id.map(|_| answers.recv().unwrap())
        };
        let doubt = |said: &str, word: &str, other: &str| {
            let start = said.find(word).unwrap();
            let others = vec![asr::Other { text: other.to_owned(), gap: 1.0, known: false }];
            controller.writer.doubted.expect(0, 1, Source::Keyboard);
            controller.tell_doubts(0, said, vec![asr::Doubt { range: start..start + word.len(), margin: 1.0, others }]);
        };
        let (said, right) = ("저는 소티라서 올해 운세가 좋대요.", "저는 소띠라서 올해 운세가 좋대요.");
        assert_eq!(choose(said), None);
        // 이것만 하려고 모델을 열지는 않는다.
        doubt(said, "소티라서", "소띠라서");
        assert_eq!(choose(said), Some(None));
        assert_eq!(controller.view.read(|s| s.writer), Status::Closed);

        controller.prepare_tidier();
        while !controller.prefs.has_read_instruction(model, Tongue::Korean) {
            thread::sleep(Duration::from_millis(10));
        }
        for (said, word, other, answer) in
            [(said, "소티라서", "소띠라서", Some(right)), ("어제 새로 산 소파에 앉았어요.", "소파에", "소바에", None)]
        {
            doubt(said, word, other);
            let started = Instant::now();
            assert_eq!(choose(said).unwrap().as_deref(), answer);
            println!("chosen in {:?}", started.elapsed());
            let started = Instant::now();
            let (_, answers) = tidy(controller, "음 내일 회의는 세 시에 본관에서 해요.");
            assert!(answers.recv().unwrap().is_some());
            println!("tidied after it in {:?}", started.elapsed());
        }
        assert_eq!(choose(right), None);
    }

    /// 앱에서 받아쓴 기록은 다 받아쓴 뒤 저절로 모델을 열어 낱말을 고른다.
    #[test]
    #[ignore = "needs model files"]
    fn a_finished_record_is_mended_by_itself() {
        let model = catalog::DEFAULT_WRITER;
        let (controller, _temp) = start(&[(model, &format!("gemma-4-E2B-gguf/{}", model.file_name))]);
        controller.change([Change::Writer(model)]);
        let said = "음 저는 소티라서 올해 운세가 좋대요.";
        let id = session::tests::start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        controller.writer.doubted.expect(0, id, Source::App);
        session::tests::finish(controller, 0, said);
        let start = said.find("소티라서").unwrap();
        let others = vec![asr::Other { text: "소띠라서".to_owned(), gap: 1.0, known: false }];
        let range = start..start + "소티라서".len();
        controller.tell_doubts(0, said, vec![asr::Doubt { range, margin: 1.0, others }]);
        // 받아쓰는 동안에는 하지 않는다.
        thread::sleep(Duration::from_millis(500));
        assert_eq!(controller.view.read(|s| s.writer), Status::Closed);
        let started = Instant::now();
        session::tests::stop(controller);
        let text = || controller.finished_text(id, 0).ok().flatten();
        while text().as_deref() != Some("저는 소띠라서 올해 운세가 좋대요.") {
            assert!(started.elapsed() < Duration::from_secs(60), "{:?}", text());
            thread::sleep(Duration::from_millis(20));
        }
        println!("mended in {:?}", started.elapsed());
    }

    /// 처음 말하는 언어의 지시문은 받아쓰는 동안 읽고, 언어를 바꿔도 읽어 둔 것을 다시 읽지 않는다. 읽는 시간과 파일의 크기를 적는다.
    #[test]
    #[ignore = "needs model files"]
    fn a_new_language_is_read_while_it_is_spoken() {
        let model = catalog::DEFAULT_WRITER;
        let (controller, _temp) = start(&[(model, &format!("gemma-4-E2B-gguf/{}", model.file_name))]);
        controller.change([Change::Writer(model), Change::Language(None)]);
        controller.prepare_tidier();
        // 마이크가 켜져 있는 것과 같다. 한국어로 말할지 모르므로 아직 읽지 않는다.
        controller.begin(false, Source::Keyboard, false, 0);
        assert!(controller.busy());
        thread::sleep(CHECK_EVERY * 2);
        assert_eq!(controller.writer.next_unread(), Some(Unread { tongue: Tongue::Korean, now: false }));
        // 언어를 알기에는 짧다.
        controller.hear_tongue("Hello.", Some("en"));
        assert_eq!(controller.usual_tongue(), Some(Tongue::Korean));

        let read = |tongue| controller.prefs.has_read_instruction(model, tongue);
        let spoken = [
            (Tongue::English, "en", "The meeting is on Monday, no, on Friday."),
            (Tongue::Japanese, "ja", "えーと、明日の会議は三時からです。"),
            (Tongue::Korean, "ko", "음 내일 회의는 세 시에 본관에서 해요."),
        ];
        for (tongue, code, said) in spoken {
            let started = Instant::now();
            controller.hear_tongue(said, Some(code));
            while !read(tongue) {
                assert!(started.elapsed() < Duration::from_secs(60), "{tongue:?} was not read");
                thread::sleep(Duration::from_millis(10));
            }
            println!("{tongue:?} was read in {:?}", started.elapsed());
            assert_eq!(controller.usual_tongue(), Some(tongue));
        }
        assert_eq!(controller.writer.next_unread(), None);
        // 연필의 지시문 둘을 읽어도 남아 있다.
        for think in [true, false] {
            controller.change([Change::Thinks(model, think)]);
            controller.prepare_writer();
            // 준비할 때의 설정을 따르므로 끝난 뒤에 바꾼다.
            let (done, prepared) = mpsc::channel();
            controller.writer.send(Job::Barrier(done));
            prepared.recv().unwrap();
        }
        for (tongue, code, said) in spoken {
            let (sender, answers) = mpsc::channel();
            let started = Instant::now();
            controller.ask_tidier(said, Some(code), move |answer| sender.send(answer).unwrap()).unwrap();
            println!("{tongue:?}: {:?} in {:?}", answers.recv().unwrap().unwrap(), started.elapsed());
        }
        assert_eq!(controller.writer.next_unread(), None);
        let files = controller.files.packed_dir(model).read_dir().unwrap().flatten();
        let mut sizes: Vec<_> = files.map(|file| file.metadata().unwrap().len()).collect();
        sizes.sort_unstable();
        println!("the saved instructions take {sizes:?} bytes");
        assert_eq!(sizes.len(), 5);
    }

    /// 모델을 바꾸면 새 모델로 지시문을 읽어 그 모델로 다듬고, 앞의 모델로 돌아오면 읽어 둔 것을 쓴다.
    #[test]
    #[ignore = "needs model files"]
    fn each_model_reads_its_own_instruction_and_keeps_it() {
        let [_, lfm3, qwen3, raon1] = catalog::WRITERS;
        let files = [(lfm3, "lfm3"), (qwen3, "qwen3-1.7b-gguf"), (raon1, "raon-1-nano-gguf")]
            .map(|(model, folder)| (model, format!("{folder}/{}", model.file_name)));
        let (controller, _temp) = start(&files.each_ref().map(|(model, file)| (*model, file.as_str())));
        // 처음 고른 Gemma 4가 없으므로 받아 둔 첫째 모델을 고른다.
        assert_eq!(controller.view.settings().writer, lfm3);
        let is_read = |model| controller.prefs.has_read_instruction(model, Tongue::Korean);
        for model in [lfm3, qwen3, raon1, lfm3] {
            let (known, started) = (is_read(model), Instant::now());
            assert_eq!(known, model == lfm3 && is_read(raon1));
            controller.change([Change::Writer(model)]);
            controller.prepare_tidier();
            while !is_read(model) {
                assert!(started.elapsed() < Duration::from_secs(300), "{} was not read", model.id);
                thread::sleep(Duration::from_millis(100));
            }
            let (_, answers) = tidy(controller, "열쇠는 음 열쇠는 책상 위에 있어요.");
            let answer = answers.recv().unwrap().expect("the instruction was read");
            println!("{}: known={known} {answer:?} after {:?}", model.id, started.elapsed());
        }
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
            let keep = Keep { origin: Some(model.origin()), bundle: Some(&bundle), ..Keep::default() };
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
        controller.prefs.note_instruction(model, Tongue::Korean);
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
        assert!(!controller.prefs.has_read_instruction(model, Tongue::Korean));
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
