//! 전사 작업을 스레드 하나에서 순서대로 실행한다.
//!
//! 작업은 세 종류다.
//! - final: VAD가 닫은 구간. 들어온 순서대로 빠짐없이 실행한다.
//!   처음 모델의 글을 얻은 뒤 다른 모델로 다시 받아쓰면 그 글부터 알린다. 새 말이 시작되면 그만두고 처음 글로 확정한다.
//! - partial: 말하는 중인 구간의 중간 결과. 하나만 두고, final이 들어오면 실행 중이던 partial을 중단한다.
//! - early: 말이 잠깐 멈춘 구간을 final과 같은 조건으로 미리 받아쓴 것. 뒤에 들어온 final이 음성과 조건까지 같으면 다시 받아쓰지 않고 이 결과를
//!   쓴다. 다르면 버린다. 어느 쪽이든 중간 결과로 알릴 수 있다.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

use verbatim_core::{
    audio::{SAMPLE_RATE, samples_to_ms},
    partial::{Cost, Pace},
};
use verbatim_nn::cohere::LONG;

use crate::{
    asr::{Abort, AsrOptions, Doubt, Transcript},
    before::{self, Before, Spoken},
    info,
};

/// 작업의 결과. 전사 스레드에서 전달한다. 다시 받아쓰기를 그만두게 하면 그렇게 한 스레드에서 처음 글을 `Final`로 전달한다.
pub enum AsrEvent {
    Partial {
        id: i32,
        result: Transcript,
    },
    /// 다시 받아쓰기 전에 알리는, 처음 모델의 확정할 글. 다시 받아쓴 결과는 `Final`로 온다.
    First {
        id: i32,
        result: Transcript,
    },
    /// `pcm`은 전사한 음성. 단어 타임스탬프나 화자를 따로 구할 때 쓴다.
    Final {
        id: i32,
        result: Transcript,
        pcm: Vec<f32>,
    },
    /// 결과를 기다리는 final의 수와, 남은 것이 다시 받아쓰는 구간뿐인지 여부가 바뀌었다. 작업을 넣은 스레드에서도 전달하고, worker의 lock을 잡은
    /// 채로 전달하므로 받는 쪽에서 worker의 함수를 부르면 안 된다.
    Pending(usize, bool),
}

/// 구간이 앞의 말과 어떻게 이어지는지.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// 말이 끊기지 않고 이어진 앞 구간의 번호.
    pub follows: Option<i32>,
    /// 오래 쉬지 않고 이어 말한 앞 구간의 번호. 그 구간을 함께 듣는다.
    pub near: Option<i32>,
}

impl From<Option<i32>> for Link {
    fn from(follows: Option<i32>) -> Self {
        Self { follows, near: follows }
    }
}

struct Job {
    id: i32,
    link: Link,
    pcm: Vec<f32>,
    options: AsrOptions,
    kind: Kind,
    /// 끝난 early를 중간 결과로도 알릴지 여부.
    shows: bool,
    submitted: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Partial,
    Early,
    Final,
}

/// 실행 중인 early가 받아쓰는 것.
#[derive(PartialEq)]
struct Target {
    id: i32,
    samples: usize,
    options: AsrOptions,
}

impl Target {
    fn of(job: &Job) -> Self {
        Self { id: job.id, samples: job.pcm.len(), options: job.options.clone() }
    }
}

/// 끝난 early.
struct Ready {
    id: i32,
    pcm: Vec<f32>,
    /// 요청받은 그대로의 조건.
    asked: AsrOptions,
    /// 함께 들은 앞 구간과 그 한도.
    before: Vec<Arc<Spoken>>,
    joined: usize,
    result: Transcript,
}

#[derive(Default)]
struct Queue {
    finals: VecDeque<Job>,
    partial: Option<Job>,
    early: Option<Job>,
    /// 실행 중인 작업이 early이면 그것이 받아쓰는 것과 중간 결과로 알릴지 여부.
    doing: Option<(Target, bool)>,
    ready: Option<Ready>,
    /// 실행 중인 작업의 종류와 구간 번호.
    running: Option<(Kind, i32)>,
    /// 실행 중인 작업의 결과를 버릴지 여부.
    discard: bool,
    /// 실행 중인 final을 다시 받아쓰는 중이면 그 처음 글.
    rewriting: Option<First>,
    /// 실행 중인 final의 처음 글을 결과로 전달했는지 여부. 다시 받아쓰던 결과는 버린다.
    settled: bool,
    /// 다시 받아쓰기를 그만두게 한 때.
    stopped: Option<Instant>,
    /// 다른 스레드가 처음 글을 전달하는 중인지 여부. 끝나야 다음 작업의 결과와 순서가 바뀌지 않는다.
    settling: bool,
    /// 말하는 중인지 여부. 다시 받아쓰면 그동안 중간 결과가 나오지 않는다.
    speaking: bool,
    /// 받아쓰기가 끝나 더 이어 말하지 않는지 여부.
    ended: bool,
    /// 결과를 전달한 뒤 헷갈린 낱말을 찾고 있는 구간. 다른 일이 생기면 그만둔다.
    doubting: Option<i32>,
    /// 번호가 이보다 작은 구간은 다시 받아쓰지 않는다.
    plain_before: i32,
    closed: bool,
    /// 끝까지 실행한 전사에서 잰 시간.
    cost: Cost,
    partial_runs: usize,
    early_runs: usize,
    early_used: usize,
    max_final_latency_ms: u64,
}

/// 다시 받아쓰는 동안 남겨 두는 것.
struct First {
    result: Transcript,
    pcm: Vec<f32>,
    submitted: Instant,
}

impl Queue {
    fn pending(&self) -> usize {
        self.finals.len() + usize::from(matches!(self.running, Some((Kind::Final, _))) && !self.settled)
    }

    fn note_latency(&mut self, submitted: Instant) {
        self.max_final_latency_ms = self.max_final_latency_ms.max(submitted.elapsed().as_millis() as u64);
    }
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    abort: Abort,
    listener: Box<dyn Fn(AsrEvent) + Send + Sync>,
    /// 바로 앞에 확정한 구간들.
    before: Mutex<Before>,
    /// 앞 구간까지 합쳐 함께 듣는 샘플 수. 0이면 구간마다 따로 듣는다.
    joined: AtomicUsize,
    /// 모델이 음성 길이와 무관하게 같은 시간을 쓰는지 여부.
    fixed_cost: bool,
    skip_slow_partials: AtomicBool,
    doubts: Mutex<Option<Doubts>>,
}

/// 확정한 글에서 모델이 헷갈린 낱말을 찾는 함수.
type Find = dyn FnMut(i32, &str) -> Vec<Doubt> + Send;

/// 구간의 번호, 확정한 글, 헷갈린 낱말을 받는 함수.
type Tell = dyn Fn(i32, &str, Vec<Doubt>) + Send;

/// 헷갈린 낱말을 찾는 함수와 알리는 함수.
struct Doubts {
    find: Box<Find>,
    tell: Box<Tell>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap()
    }

    /// lock을 잡은 채로 전달해야 마지막에 전달한 값이 항상 최신 값이 된다.
    fn notify_pending(&self, queue: &Queue) {
        let pending = queue.pending();
        (self.listener)(AsrEvent::Pending(pending, pending == 1 && queue.rewriting.is_some()));
    }
}

pub struct AsrWorker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl AsrWorker {
    /// `transcribe`는 전사 스레드에서만 부르고, `abort`가 켜지면 일찍 끝나야 한다.
    pub fn new(
        transcribe: impl FnMut(&[f32], &AsrOptions) -> Transcript + Send + 'static,
        abort: Abort,
        fixed_cost: bool,
        listener: impl Fn(AsrEvent) + Send + Sync + 'static,
    ) -> Self {
        Self::rewriting(transcribe, |said, _, _, _| said, abort, fixed_cost, listener)
    }

    /// final의 글을 얻은 뒤 `rewrite`로 다시 받아쓰는 worker.
    ///
    /// `rewrite`는 다시 받아쓰기 직전에 마지막 인자에 처음 글을 넣어 부른다. `false`면 다시 받아쓰지 않고 처음 글을 돌려줘야 한다. `abort`가
    /// 켜지면 일찍 끝내고 처음 글을 돌려줘야 한다.
    pub fn rewriting(
        mut transcribe: impl FnMut(&[f32], &AsrOptions) -> Transcript + Send + 'static,
        mut rewrite: impl FnMut(Transcript, &[f32], &AsrOptions, &dyn Fn(&Transcript) -> bool) -> Transcript
        + Send
        + 'static,
        abort: Abort,
        fixed_cost: bool,
        listener: impl Fn(AsrEvent) + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            abort,
            listener: Box::new(listener),
            before: Mutex::default(),
            joined: AtomicUsize::new(before::USUAL),
            fixed_cost,
            skip_slow_partials: AtomicBool::new(true),
            doubts: Mutex::default(),
        });
        let worker = shared.clone();
        let thread = thread::Builder::new()
            .name("verbatim-asr".to_owned())
            .spawn(move || {
                // 언어를 자동으로 정하다가 바꾼 구간과 그 언어. 중간 결과마다 두 번씩 전사하거나 글의 언어가 오가지 않게 한다.
                // 점수로 고른 언어는 말이 길어질수록 정확하므로 여기에 두지 않고 전사할 때마다 다시 고른다.
                // 짧은 음성에서 바꾼 것은 틀릴 수 있어, 음성이 그때의 두 배가 되면 다시 정한다.
                let mut settled: Option<(i32, usize, String)> = None;
                // 충분히 긴 음성에서 고른 언어와 그 구간. 말이 이어지는데 짧은 음성만 보고 다른 언어로 받아쓰지 않게 한다.
                let mut heard: Option<(i32, String)> = None;
                while let Some(mut job) = worker.next() {
                    let asked = job.options.clone();
                    let auto = job.options.language.is_none();
                    let holds = |(id, samples, _): &&(i32, usize, String)| {
                        *id == job.id && (*samples >= LONG || job.pcm.len() < 2 * samples)
                    };
                    if auto && let Some((.., language)) = settled.as_ref().filter(holds) {
                        job.options.language = Some(language.clone());
                    }
                    let long = job.pcm.len() >= LONG;
                    let known = heard.as_ref().filter(|(id, _)| *id == job.id || Some(*id) == job.link.follows);
                    let inherited = auto && !long && job.options.language.is_none() && known.is_some();
                    if inherited {
                        job.options.language = known.map(|(_, language)| language.clone());
                    }
                    job.options.joined = worker.joined.load(Ordering::Relaxed);
                    job.options.affordable = worker.affordable();
                    if job.options.joined > 0 {
                        job.options.before = worker.before.lock().unwrap().of(job.link.near).to_vec();
                    }
                    let ready = worker.take_ready(&job, &asked);
                    let reused = ready.is_some();
                    // 미리 받아쓸 때 언어도 정해 두었다.
                    let auto = auto && !reused;
                    let mut result = ready.unwrap_or_else(|| transcribe(&job.pcm, &job.options));
                    if auto
                        && result.keep_language
                        && let Some(language) = &result.language
                    {
                        settled = Some((job.id, job.pcm.len(), language.clone()));
                    }
                    if auto
                        && (long || inherited)
                        && result.usable()
                        && let Some(language) = &result.language
                    {
                        heard = Some((job.id, language.clone()));
                    }
                    if job.kind == Kind::Final {
                        worker.remember(&job, &result);
                        result = rewrite(result, &job.pcm, &job.options, &|said| worker.begin_rewrite(&job, said));
                        // 그사이에 처음 글로 확정했으면 그대로 둔다.
                        if !worker.lock().settled {
                            worker.before.lock().unwrap().rewrite(job.id, &result);
                        }
                    }
                    let said = (job.kind == Kind::Final && result.usable()).then(|| (job.id, result.text.clone()));
                    if job.kind == Kind::Early {
                        worker.keep(&job, asked, &result);
                    }
                    worker.finish(job, result, reused);
                    if let Some((id, text)) = said {
                        worker.doubt(id, &text);
                    }
                }
            })
            .expect("a thread can be started");
        Self { shared, thread: Some(thread) }
    }

    /// 결과를 전달한 뒤 쉴 때 그 글에서 모델이 헷갈린 낱말을 찾게 한다. 정하지 않으면 찾지 않는다.
    ///
    /// `find`는 전사 스레드에서 구간의 번호와 확정한 글을 넣어 부르고, `abort`가 켜지면 일찍 끝나야 한다. `tell`은 글이 있는 구간마다 결과를
    /// 전달한 뒤에 한 번 부른다. 찾은 것이 없거나 새 말이나 다른 작업이 들어와 그만뒀으면 빈 목록을 넘긴다.
    pub fn find_doubts(
        &self,
        find: impl FnMut(i32, &str) -> Vec<Doubt> + Send + 'static,
        tell: impl Fn(i32, &str, Vec<Doubt>) + Send + 'static,
    ) {
        *self.shared.doubts.lock().unwrap() = Some(Doubts { find: Box::new(find), tell: Box::new(tell) });
    }

    pub fn submit_final(&self, id: i32, link: impl Into<Link>, pcm: Vec<f32>, options: AsrOptions) {
        let mut queue = self.shared.lock();
        let options = AsrOptions { retry: true, ..options };
        let (link, kind, shows, submitted) = (link.into(), Kind::Final, false, Instant::now());
        let job = Job { id, link, pcm, options, kind, shows, submitted };
        // 같은 것을 미리 받아쓰는 중이면 그 결과를 기다린다.
        let same = !queue.discard && queue.doing.as_ref().is_some_and(|(target, _)| *target == Target::of(&job));
        queue.finals.push_back(job);
        (queue.partial, queue.early, queue.speaking) = (None, None, false);
        let unwanted = matches!(queue.running, Some((Kind::Partial | Kind::Early, _))) && !same;
        if unwanted || queue.doubting.is_some() {
            self.shared.abort.set(true);
        }
        self.shared.wake.notify_one();
        self.shared.notify_pending(&queue);
        self.shared.settle(queue);
    }

    /// 받아쓰기를 시작하거나(`false`) 마쳤다(`true`). 마쳤으면 남은 구간을 다 받아쓴 뒤에 함께 듣던 말을 지운다.
    pub fn dictation_ended(&self, ended: bool) {
        let mut queue = self.shared.lock();
        queue.ended = ended;
        self.shared.forget_if_done(&mut queue);
    }

    /// 새 말이 시작됐다. 다시 받아쓰던 구간은 처음 글로 확정하고, 말이 끝날 때까지 다시 받아쓰지 않는다.
    pub fn speech_started(&self) {
        let mut queue = self.shared.lock();
        queue.speaking = true;
        if queue.doubting.is_some() {
            self.shared.abort.set(true);
        }
        self.shared.settle(queue);
    }

    /// 시작된 말이 너무 짧은 소리라 버렸다.
    pub fn speech_dropped(&self) {
        self.shared.lock().speaking = false;
    }

    /// 번호가 `before`보다 작은 구간은 다시 받아쓰지 않고, 다시 받아쓰는 중이면 바로 처음 글로 확정한다. 나중에 넣는 구간도 같다.
    ///
    /// 다시 받아쓰던 모델이 멈추기를 기다리지 않으므로, 돌아왔을 때 처음 글이 이미 전달되어 있다.
    pub fn settle(&self, before: i32) {
        let mut queue = self.shared.lock();
        queue.plain_before = queue.plain_before.max(before);
        if queue.running.is_some_and(|(_, id)| id < before) {
            self.shared.settle(queue);
        }
    }

    /// 번호가 `first`부터인 구간은 [`settle`](Self::settle)을 부른 뒤라도 다시 받아쓴다. 받아쓰기를 새로 시작할 때 부른다.
    pub fn rewrite_from(&self, first: i32) {
        let queue = &mut self.shared.lock();
        queue.plain_before = queue.plain_before.min(first);
    }

    /// 엔진이 쉬고 있을 때만 받아들인다. 받아들였으면 true.
    ///
    /// 중간 결과에서는 단어 타임스탬프를 구하지 않는다.
    pub fn offer_partial(&self, id: i32, link: impl Into<Link>, pcm: Vec<f32>, options: AsrOptions) -> bool {
        let mut queue = self.shared.lock();
        if queue.running.is_some() || !queue.finals.is_empty() {
            return false;
        }
        let options = AsrOptions { words: false, retry: false, ..options };
        queue.partial = Some(Job {
            id,
            link: link.into(),
            pcm,
            options,
            kind: Kind::Partial,
            shows: true,
            submitted: Instant::now(),
        });
        if queue.doubting.is_some() {
            self.shared.abort.set(true);
        }
        self.shared.wake.notify_one();
        true
    }

    /// 말이 잠깐 멈춘 구간을 확정할 때와 같은 조건으로 미리 받아쓴다. 실행 중이던 중간 결과는 중단한다.
    ///
    /// 음성과 `options`가 같은 구간을 [`submit_final`](Self::submit_final)로 넣으면 그 결과로 확정한다. `shows`면 끝났을 때 중간 결과로도 알린다.
    pub fn offer_early(&self, id: i32, link: impl Into<Link>, pcm: Vec<f32>, options: AsrOptions, shows: bool) {
        let mut queue = self.shared.lock();
        let options = AsrOptions { retry: true, ..options };
        let (link, kind, submitted) = (link.into(), Kind::Early, Instant::now());
        queue.early = Some(Job { id, link, pcm, options, kind, shows, submitted });
        queue.partial = None;
        if matches!(queue.running, Some((Kind::Partial | Kind::Early, _))) || queue.doubting.is_some() {
            self.shared.abort.set(true);
        }
        self.shared.wake.notify_one();
    }

    /// 미리 받아쓰게 한 구간에서 다시 말했다. 중간 결과로 알릴 것이 아니면 실행 중이던 것도 중단한다.
    pub fn drop_early(&self) {
        let mut queue = self.shared.lock();
        queue.early = None;
        if queue.doing.as_ref().is_some_and(|(_, shows)| !shows) {
            queue.discard = true;
            self.shared.abort.set(true);
        }
    }

    pub fn is_idle(&self) -> bool {
        let queue = self.shared.lock();
        queue.running.is_none() && queue.finals.is_empty() && queue.partial.is_none() && queue.early.is_none()
    }

    /// 중간 결과를 뽑을 때를 정하는 값.
    ///
    /// `near`는 이 구간의 [`Link::near`], `audio_ms`는 그 구간에 쌓인 음성의 길이다.
    pub fn pace(&self, near: Option<i32>, audio_ms: u64) -> Pace {
        let unlimited = !self.shared.skip_slow_partials.load(Ordering::Relaxed);
        let room = self.shared.joined.load(Ordering::Relaxed).min(self.shared.affordable());
        let samples = usize::try_from(audio_ms).unwrap_or(usize::MAX).saturating_mul(SAMPLE_RATE / 1_000);
        let before = self.shared.before.lock().unwrap();
        let joined = before::last_length(before.of(near), samples, room);
        let before_ms = samples_to_ms(joined);
        drop(before);
        Pace { fixed_cost: self.shared.fixed_cost, cost: self.shared.lock().cost, before_ms, unlimited }
    }

    /// false로 두면 처리 시간을 따지지 않는다. 자동 시험에서 규칙이 없을 때의 지연 시간을 잰다.
    pub fn set_skip_slow_partials(&self, skip: bool) {
        self.shared.skip_slow_partials.store(skip, Ordering::Relaxed);
    }

    /// 앞 구간까지 합쳐 함께 듣는 샘플 수를 바꾼다. 0이면 구간마다 따로 듣는다. 자동 시험에서 길이마다 견준다.
    pub fn set_joined(&self, samples: usize) {
        self.shared.joined.store(samples, Ordering::Relaxed);
    }

    /// 아직 전사를 실행하지 않았을 때 [`pace`](Self::pace)가 쓸 측정값을 넣는다.
    ///
    /// 걸리는 시간이 고정된 모델은 측정값이 없으면 첫 구간의 중간 결과를 모두 건너뛰므로, 이미 잰 시간이 있으면 넘긴다.
    pub fn seed(&self, audio_ms: u64, wall_ms: u64) {
        let cost = &mut self.shared.lock().cost;
        if cost.is_unknown() {
            cost.learn(audio_ms, wall_ms);
        }
    }

    /// 실행한 중간 결과의 수.
    pub fn partial_runs(&self) -> usize {
        self.shared.lock().partial_runs
    }

    /// 미리 받아쓴 횟수와, 그 가운데 확정된 글로 쓴 횟수.
    pub fn early_runs(&self) -> (usize, usize) {
        let queue = self.shared.lock();
        (queue.early_runs, queue.early_used)
    }

    /// final을 넣은 때부터 결과를 전달한 때까지 걸린 시간 가운데 가장 긴 것.
    pub fn max_final_latency_ms(&self) -> u64 {
        self.shared.lock().max_final_latency_ms
    }

    /// 번호가 `cancelled`에 맞는 구간의 작업을 버리고, 실행 중이면 중단한다. 버린 작업의 결과는 전달하지 않는다.
    pub fn cancel(&self, cancelled: impl Fn(i32) -> bool) {
        let mut queue = self.shared.lock();
        self.shared.discard(&mut queue, &cancelled);
        // 비밀번호 칸으로 옮겨 버린 말을 남겨 두지 않는다. 실행하던 것은 `remember`가 버린 것을 보고 남기지 않는다.
        self.shared.before.lock().unwrap().forget(cancelled);
        self.shared.notify_pending(&queue);
    }
}

impl Shared {
    /// 받아쓰기가 끝났고 남은 일이 없으면 마지막에 한 말의 음성과 글을 메모리에 두지 않는다.
    fn forget_if_done(&self, queue: &mut Queue) {
        if queue.ended && queue.running.is_none() && queue.finals.is_empty() {
            (queue.early, queue.ready) = (None, None);
            self.before.lock().unwrap().clear();
        }
    }

    /// `job`을 `asked`의 조건으로 미리 받아쓴 결과. 음성, 조건, 함께 들을 앞 구간이 하나라도 다르면 `None`이다.
    fn take_ready(&self, job: &Job, asked: &AsrOptions) -> Option<Transcript> {
        if job.kind != Kind::Final {
            return None;
        }
        let mut queue = self.lock();
        let ready = queue.ready.take()?;
        let same_before = ready.joined == job.options.joined
            && ready.before.len() == job.options.before.len()
            && ready.before.iter().zip(&job.options.before).all(|(old, new)| Arc::ptr_eq(old, new));
        let same = ready.id == job.id && ready.asked == *asked && same_before && ready.pcm == job.pcm;
        queue.early_used += usize::from(same);
        same.then_some(ready.result)
    }

    /// 미리 받아쓴 결과를 구간이 닫힐 때까지 둔다. 중단했거나 실패한 것은 두지 않으므로 그때는 다시 받아쓴다.
    fn keep(&self, job: &Job, asked: AsrOptions, result: &Transcript) {
        let mut queue = self.lock();
        queue.early_runs += 1;
        queue.ready = (result.usable() && !queue.discard).then(|| Ready {
            id: job.id,
            pcm: job.pcm.clone(),
            asked,
            before: job.options.before.clone(),
            joined: job.options.joined,
            result: result.clone(),
        });
    }

    /// 확정한 글을 다음 구간이 함께 듣게 남긴다.
    fn remember(&self, job: &Job, result: &Transcript) {
        // 버리는 쪽과 같은 순서로 잠가야, 버린 구간이 뒤늦게 남지 않는다.
        let queue = self.lock();
        let mut before = self.before.lock().unwrap();
        if queue.discard { before.clear() } else { before.add(job.id, job.link.near, &job.pcm, result) }
    }

    /// 다시 받아써도 되면 처음 글을 알리고 `true`를 돌려준다.
    fn begin_rewrite(&self, job: &Job, said: &Transcript) -> bool {
        let mut queue = self.lock();
        if queue.discard || queue.speaking || !queue.finals.is_empty() || job.id < queue.plain_before {
            return false;
        }
        queue.rewriting = Some(First { result: said.clone(), pcm: job.pcm.clone(), submitted: job.submitted });
        self.notify_pending(&queue);
        drop(queue);
        (self.listener)(AsrEvent::First { id: job.id, result: said.clone() });
        true
    }

    /// 다시 받아쓰는 중이면 그만두게 하고 처음 글을 전달한다.
    fn settle(&self, mut queue: MutexGuard<'_, Queue>) {
        let Some((_, id)) = queue.running else { return };
        let Some(First { result, pcm, submitted }) = queue.rewriting.take() else { return };
        self.abort.set(true);
        (queue.settled, queue.settling, queue.stopped) = (true, true, Some(Instant::now()));
        queue.note_latency(submitted);
        drop(queue);
        (self.listener)(AsrEvent::Final { id, result, pcm });
        let mut queue = self.lock();
        queue.settling = false;
        self.wake.notify_one();
        self.notify_pending(&queue);
    }

    /// 앞 구간까지 합쳐 함께 들어도 밀리지 않는 샘플 수. 뒤에 기다리는 구간이 있으면 따라잡는 것이 먼저이므로 0이다.
    fn affordable(&self) -> usize {
        let queue = self.lock();
        if !queue.finals.is_empty() {
            return 0;
        }
        let ms = queue.cost.joined_ms().and_then(|ms| usize::try_from(ms).ok());
        ms.map_or(usize::MAX, |ms| ms * SAMPLE_RATE / 1_000)
    }

    fn discard(&self, queue: &mut Queue, cancelled: impl Fn(i32) -> bool) {
        queue.finals.retain(|job| !cancelled(job.id));
        queue.partial.take_if(|job| cancelled(job.id));
        queue.early.take_if(|job| cancelled(job.id));
        queue.ready.take_if(|ready| cancelled(ready.id));
        if queue.running.is_some_and(|(_, id)| cancelled(id)) {
            (queue.discard, queue.rewriting) = (true, None);
            self.abort.set(true);
        }
        if queue.doubting.is_some_and(cancelled) {
            self.abort.set(true);
        }
    }

    /// 다음에 실행할 작업이 생길 때까지 기다린다. worker를 닫으면 `None`.
    fn next(&self) -> Option<Job> {
        let mut queue = self.lock();
        loop {
            if queue.closed {
                return None;
            }
            if queue.settling {
                queue = self.wake.wait(queue).unwrap();
                continue;
            }
            let job = queue.finals.pop_front().or_else(|| queue.early.take()).or_else(|| queue.partial.take());
            if let Some(job) = job {
                queue.doing = (job.kind == Kind::Early).then(|| (Target::of(&job), job.shows));
                queue.running = Some((job.kind, job.id));
                (queue.discard, queue.settled) = (false, false);
                // running을 바꾸는 lock 안에서 신호를 꺼야, 그 직전에 partial을 중단하려던 신호가 final을 중단시키지 않는다.
                self.abort.set(false);
                return Some(job);
            }
            queue = self.wake.wait(queue).unwrap();
        }
    }

    /// 결과를 전달한 구간에서 헷갈린 낱말을 찾아 알린다. 할 일이 있거나 말하는 중이면 하지 않는다.
    fn doubt(&self, id: i32, text: &str) {
        let mut doubts = self.doubts.lock().unwrap();
        let Some(Doubts { find, tell }) = &mut *doubts else { return };
        let mut queue = self.lock();
        let busy = !queue.finals.is_empty()
            || queue.partial.is_some()
            || queue.early.is_some()
            || queue.speaking
            || queue.closed;
        if busy || queue.discard || queue.settled {
            drop(queue);
            return tell(id, text, Vec::new());
        }
        queue.doubting = Some(id);
        self.abort.set(false);
        drop(queue);
        let found = find(id, text);
        let mut queue = self.lock();
        queue.doubting = None;
        let stopped = self.abort.is_set();
        drop(queue);
        tell(id, text, if stopped { Vec::new() } else { found });
    }

    /// `reused`는 미리 받아쓴 결과인지 여부다. 걸린 시간은 그때 셌다.
    fn finish(&self, job: Job, result: Transcript, reused: bool) {
        let mut queue = self.lock();
        if !reused && result.usable() && result.audio_ms > 0 {
            // 중간 결과에 걸릴 시간을 내다보는 값이다. 최종 결과에서만 하는 일의 시간은 뺀다.
            queue.cost.learn(result.before_ms + result.audio_ms, result.wall_ms.saturating_sub(result.retry_ms));
        }
        // 여기에서 비워야 다른 스레드가 처음 글을 한 번 더 전달하지 않는다.
        queue.rewriting = None;
        let (stopped, speaking) = (queue.stopped.take(), queue.speaking);
        // 확정할 차례가 이미 왔으면 중간 결과를 따로 알리지 않는다.
        let deliver =
            !queue.discard && !queue.settled && (job.kind != Kind::Early || job.shows && queue.finals.is_empty());
        match job.kind {
            Kind::Partial => queue.partial_runs += 1,
            Kind::Final if deliver => queue.note_latency(job.submitted),
            Kind::Early | Kind::Final => {}
        }
        drop(queue);
        if let Some(at) = stopped {
            // 이 시간 동안에는 새 말의 중간 결과가 나오지 않는다.
            let took = at.elapsed().as_millis();
            info!(
                "Verbatim",
                "second pass stopped: #{} audio={}ms took={took}ms speaking={speaking}", job.id, result.audio_ms
            );
        }

        if deliver {
            match job.kind {
                Kind::Partial | Kind::Early if result.usable() => {
                    (self.listener)(AsrEvent::Partial { id: job.id, result })
                }
                Kind::Partial | Kind::Early => {}
                Kind::Final => (self.listener)(AsrEvent::Final { id: job.id, result, pcm: job.pcm }),
            }
        }

        // 결과를 전달한 뒤에 running을 비워야, 남은 수가 0이면 모든 결과가 전달된 상태가 된다.
        let mut queue = self.lock();
        (queue.running, queue.doing) = (None, None);
        self.forget_if_done(&mut queue);
        if job.kind == Kind::Final {
            self.notify_pending(&queue);
        }
    }
}

impl Drop for AsrWorker {
    /// 실행 중인 작업이 끝날 때까지 기다린다.
    fn drop(&mut self) {
        {
            let mut queue = self.shared.lock();
            queue.closed = true;
            self.shared.discard(&mut queue, |_| true);
            self.shared.wake.notify_one();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc::{self, Receiver, Sender},
        time::Duration,
    };

    use super::*;

    /// 오지 않으면 실패로 보는 시간. CPU를 다른 일이 쓰면 스레드 하나가 몇 초씩 밀린다.
    const PATIENCE: Duration = Duration::from_secs(60);

    /// 시험하는 쪽이 끝낼 때까지 멈춰 있는 가짜 엔진과 그 엔진을 쓰는 worker.
    struct Fixture {
        worker: AsrWorker,
        started: Receiver<Vec<f32>>,
        finish: Sender<()>,
        events: Receiver<AsrEvent>,
    }

    impl Fixture {
        fn new(fixed_cost: bool) -> Self {
            let (start, started) = mpsc::channel();
            let (finish, finished) = mpsc::channel();
            let (event, events) = mpsc::channel();
            let abort = Abort::default();
            let signal = abort.clone();
            let transcribe = move |pcm: &[f32], options: &AsrOptions| {
                start.send(pcm.to_vec()).unwrap();
                // 끝내라는 신호나 중단 신호를 기다린다.
                while !signal.is_set() && finished.recv_timeout(Duration::from_millis(1)).is_err() {}
                let text = if options.words { "words" } else { "text" };
                Transcript::fake(text, pcm.len() as u64, 10, signal.is_set())
            };
            let worker = AsrWorker::new(transcribe, abort, fixed_cost, move |e| event.send(e).unwrap());
            Self { worker, started, finish, events }
        }

        fn wait_started(&self) -> usize {
            self.started.recv_timeout(PATIENCE).expect("a job starts").len()
        }

        fn finish(&self) {
            self.finish.send(()).unwrap();
        }

        /// 다음 이벤트를 짧은 글로 적은 것.
        fn event(&self) -> String {
            match self.events.recv_timeout(PATIENCE).expect("an event arrives") {
                AsrEvent::Partial { id, result } => format!("partial {id} {}", result.text),
                AsrEvent::Final { id, result, pcm } => {
                    let state = if result.aborted() { "aborted" } else { &result.text };
                    format!("final {id} {state} {}", pcm.len())
                }
                AsrEvent::First { id, result } => format!("first {id} {}", result.text),
                AsrEvent::Pending(n, _) => format!("pending {n}"),
            }
        }
    }

    fn pcm(len: usize) -> Vec<f32> {
        vec![0.0; len]
    }

    #[test]
    fn finals_run_in_order_and_the_result_arrives_before_the_count_drops() {
        let f = Fixture::new(false);
        f.worker.submit_final(1, None, pcm(100), AsrOptions { words: true, ..Default::default() });
        assert_eq!(f.event(), "pending 1");
        assert_eq!(f.wait_started(), 100);
        f.worker.submit_final(2, None, pcm(200), AsrOptions::default());
        assert_eq!(f.event(), "pending 2");
        f.finish();
        assert_eq!(f.event(), "final 1 words 100");
        assert_eq!(f.event(), "pending 1");
        assert_eq!(f.wait_started(), 200);
        f.finish();
        assert_eq!(f.event(), "final 2 text 200");
        assert_eq!(f.event(), "pending 0");
    }

    #[test]
    fn a_partial_is_taken_only_while_idle_and_has_no_words() {
        let f = Fixture::new(false);
        assert!(f.worker.is_idle());
        assert!(f.worker.offer_partial(1, None, pcm(10), AsrOptions { words: true, ..Default::default() }));
        assert!(!f.worker.is_idle());
        assert_eq!(f.wait_started(), 10);
        assert!(!f.worker.offer_partial(1, None, pcm(20), AsrOptions::default()));
        f.finish();
        assert_eq!(f.event(), "partial 1 text");
        while !f.worker.is_idle() {
            thread::yield_now();
        }
        assert_eq!(f.worker.partial_runs(), 1);
    }

    #[test]
    fn a_final_stops_the_running_partial_without_being_stopped_itself() {
        let f = Fixture::new(false);
        assert!(f.worker.offer_partial(1, None, pcm(10), AsrOptions::default()));
        assert_eq!(f.wait_started(), 10);
        f.worker.submit_final(1, None, pcm(30), AsrOptions::default());
        assert_eq!(f.event(), "pending 1");
        // 중단된 partial의 결과는 전달하지 않고 바로 final을 실행한다.
        assert_eq!(f.wait_started(), 30);
        f.finish();
        assert_eq!(f.event(), "final 1 text 30");
        assert_eq!(f.event(), "pending 0");
    }

    #[test]
    fn only_a_final_may_be_transcribed_again() {
        let (event, events) = mpsc::channel();
        let transcribe = |_: &[f32], options: &AsrOptions| Transcript::fake(&options.retry.to_string(), 1, 1, false);
        let worker = AsrWorker::new(transcribe, Abort::default(), false, move |e| event.send(e).unwrap());
        let next = || loop {
            match events.recv_timeout(PATIENCE).expect("an event arrives") {
                AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } => return result.text,
                AsrEvent::First { .. } | AsrEvent::Pending(..) => {}
            }
        };
        assert!(worker.offer_partial(1, None, pcm(10), AsrOptions { retry: true, ..Default::default() }));
        assert_eq!(next(), "false");
        worker.submit_final(1, None, pcm(20), AsrOptions::default());
        assert_eq!(next(), "true");
    }

    #[test]
    fn time_spent_on_a_retry_does_not_slow_the_partials() {
        let paces = [0, 3_000].map(|retry_ms| {
            let (event, events) = mpsc::channel();
            let transcribe = move |pcm: &[f32], _: &AsrOptions| {
                // 다른 모델로 다시 받아쓴 것도 여기에 든다.
                let result = Transcript::fake("text", pcm.len() as u64, 1_500, false);
                result.rewritten(Transcript::fake("again", pcm.len() as u64, retry_ms, false), retry_ms).0
            };
            let worker = AsrWorker::new(transcribe, Abort::default(), false, move |e| event.send(e).unwrap());
            worker.submit_final(1, None, pcm(20_000), AsrOptions::default());
            while !matches!(events.recv_timeout(PATIENCE), Ok(AsrEvent::Pending(0, _))) {}
            format!("{:?}", worker.pace(None, 0))
        });
        assert_eq!(paces[0], paces[1]);
    }

    /// 다시 받아쓰는 worker. 끝내라고 하거나 중단할 때까지 다시 받아쓴다.
    fn rewriter() -> (AsrWorker, Sender<()>, impl Fn() -> String) {
        let (event, events) = mpsc::channel();
        let (finish, finished) = mpsc::channel::<()>();
        let abort = Abort::default();
        let signal = abort.clone();
        let transcribe = |pcm: &[f32], _: &AsrOptions| Transcript::fake("first", pcm.len() as u64, 10, false);
        let rewrite = move |said: Transcript, _: &[f32], _: &AsrOptions, begin: &dyn Fn(&Transcript) -> bool| {
            if !begin(&said) {
                return said;
            }
            while !signal.is_set() {
                if finished.recv_timeout(Duration::from_millis(1)).is_ok() {
                    return said.rewritten(Transcript::fake("again", 10, 1, false), 1).0;
                }
            }
            said
        };
        let worker = AsrWorker::rewriting(transcribe, rewrite, abort, false, move |e| {
            let told = match e {
                AsrEvent::Partial { id, result } => format!("partial {id} {}", result.text),
                AsrEvent::First { id, result } => format!("first {id} {}", result.text),
                AsrEvent::Final { id, result, .. } => format!("final {id} {}", result.text),
                AsrEvent::Pending(..) => return,
            };
            event.send(told).unwrap();
        });
        (worker, finish, move || events.recv_timeout(PATIENCE).expect("an event arrives"))
    }

    #[test]
    fn the_first_text_is_told_before_it_is_written_again() {
        let (worker, finish, next) = rewriter();
        worker.submit_final(1, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 1 first");
        assert!(!worker.is_idle());
        finish.send(()).unwrap();
        assert_eq!(next(), "final 1 again");
        // 중간 결과는 다시 받아쓰지 않는다.
        while !worker.offer_partial(2, None, pcm(10), AsrOptions::default()) {}
        assert_eq!(next(), "partial 2 first");
    }

    #[test]
    fn new_speech_settles_the_segment_that_is_being_written_again() {
        let (worker, finish, next) = rewriter();
        worker.submit_final(1, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 1 first");
        // 말이 끝나기를 기다리지 않는다. 그래야 새 말의 중간 결과가 나온다.
        worker.speech_started();
        assert_eq!(next(), "final 1 first");
        while !worker.offer_partial(2, None, pcm(10), AsrOptions::default()) {}
        assert_eq!(next(), "partial 2 first");
        worker.submit_final(2, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 2 first");
        // 말하는 동안에는 시작하지도 않는다.
        worker.speech_started();
        assert_eq!(next(), "final 2 first");
        worker.submit_final(3, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 3 first");
        worker.submit_final(4, None, pcm(10), AsrOptions::default());
        worker.speech_started();
        let told = [next(), next()];
        assert!(told == ["final 3 first", "final 4 first"] || told == ["final 3 first", "first 4 first"], "{told:?}");
        if told[1] == "first 4 first" {
            assert_eq!(next(), "final 4 first");
        }
        // 버린 소리였으면 그 뒤에 끝난 구간은 다시 받아쓴다.
        worker.speech_dropped();
        worker.submit_final(5, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 5 first");
        finish.send(()).unwrap();
        assert_eq!(next(), "final 5 again");
    }

    #[test]
    fn a_segment_is_settled_without_waiting_for_the_model_to_stop() {
        let (event, events) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        let transcribe = |pcm: &[f32], _: &AsrOptions| Transcript::fake("first", pcm.len() as u64, 10, false);
        // 멈추라고 해도 바로 멈추지 않는 모델.
        let rewrite = move |said: Transcript, _: &[f32], _: &AsrOptions, begin: &dyn Fn(&Transcript) -> bool| {
            if begin(&said) {
                stopped.recv().unwrap();
            }
            said
        };
        let worker = AsrWorker::rewriting(transcribe, rewrite, Abort::default(), false, move |e| {
            let told = match e {
                AsrEvent::Partial { .. } => return,
                AsrEvent::First { id, .. } => format!("first {id}"),
                AsrEvent::Final { id, .. } => format!("final {id}"),
                AsrEvent::Pending(count, only) => format!("pending {count} {only}"),
            };
            event.send(told).unwrap();
        });
        let next = || events.recv_timeout(PATIENCE).expect("an event arrives");
        worker.submit_final(1, None, pcm(10), AsrOptions::default());
        assert_eq!([next(), next(), next()], ["pending 1 false", "pending 1 true", "first 1"]);
        worker.settle(i32::MAX);
        // 돌아왔을 때 이미 전달했다.
        let told: Vec<_> = events.try_iter().collect();
        assert_eq!(told, ["final 1", "pending 0 false"]);
        assert!(!worker.is_idle());
        worker.submit_final(2, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "pending 1 false");
        stop.send(()).unwrap();
        // 늦게 멈춘 모델의 결과는 전달하지 않는다.
        assert_eq!([next(), next()], ["pending 1 false", "final 2"]);
        assert_eq!(next(), "pending 0 false");
    }

    #[test]
    fn leaving_settles_what_was_said_with_the_first_text() {
        let (worker, finish, next) = rewriter();
        worker.submit_final(1, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 1 first");
        worker.submit_final(2, None, pcm(10), AsrOptions::default());
        // 앞 구간만 끝내면 뒤의 구간은 다시 받아쓴다.
        worker.settle(2);
        assert_eq!([next(), next()], ["final 1 first", "first 2 first"]);
        worker.settle(i32::MAX);
        assert_eq!(next(), "final 2 first");
        // 떠난 뒤에 넣은 마지막 말도 같다.
        worker.submit_final(3, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "final 3 first");
        // 새로 시작한 받아쓰기는 다시 받아쓴다.
        worker.rewrite_from(4);
        worker.submit_final(3, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "final 3 first");
        worker.submit_final(4, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 4 first");
        finish.send(()).unwrap();
        assert_eq!(next(), "final 4 again");
        // 버리면 결과가 오지 않는다.
        worker.submit_final(5, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 5 first");
        worker.cancel(|id| id == 5);
        worker.submit_final(6, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 6 first");
    }

    #[test]
    fn doubts_are_looked_for_after_the_result_and_only_while_idle() {
        let (event, events) = mpsc::channel();
        let (told, tells) = (event.clone(), event.clone());
        let (finish, finished) = mpsc::channel::<()>();
        let abort = Abort::default();
        let signal = abort.clone();
        let transcribe = |pcm: &[f32], _: &AsrOptions| Transcript::fake("text", pcm.len() as u64, 10, false);
        let worker = AsrWorker::new(transcribe, abort, false, move |e| {
            if let AsrEvent::Final { id, .. } = e {
                event.send(format!("final {id}")).unwrap();
            }
        });
        let find = move |_: i32, text: &str| {
            told.send(format!("look {text}")).unwrap();
            while !signal.is_set() && finished.recv_timeout(Duration::from_millis(1)).is_err() {}
            vec![Doubt { range: 0..4, margin: 1.0, others: Vec::new() }]
        };
        worker.find_doubts(find, move |id, text, doubts| {
            tells.send(format!("doubt {id} {text} {}", doubts.len())).unwrap();
        });
        let next = || events.recv_timeout(Duration::from_secs(5)).expect("an event arrives");
        let submit = |id| worker.submit_final(id, None, pcm(10), AsrOptions::default());
        submit(1);
        assert_eq!([next(), next()], ["final 1", "look text"]);
        // 찾는 동안에도 쉬는 것으로 본다.
        while !worker.is_idle() {
            thread::yield_now();
        }
        finish.send(()).unwrap();
        assert_eq!(next(), "doubt 1 text 1");
        // 새 구간, 새 말, 중간 결과가 오거나 구간을 버리면 그만둔다.
        submit(2);
        assert_eq!([next(), next()], ["final 2", "look text"]);
        submit(3);
        assert_eq!([next(), next(), next()], ["doubt 2 text 0", "final 3", "look text"]);
        worker.cancel(|id| id == 3);
        submit(4);
        assert_eq!([next(), next(), next()], ["doubt 3 text 0", "final 4", "look text"]);
        while !worker.is_idle() {
            thread::yield_now();
        }
        assert!(worker.offer_partial(5, None, pcm(10), AsrOptions::default()));
        submit(5);
        assert_eq!([next(), next(), next()], ["doubt 4 text 0", "final 5", "look text"]);
        worker.speech_started();
        submit(6);
        assert_eq!([next(), next(), next()], ["doubt 5 text 0", "final 6", "look text"]);
        // 닫을 때 기다리지 않는다.
        drop(worker);
        assert_eq!(events.try_iter().collect::<Vec<_>>(), ["doubt 6 text 0"]);
    }

    #[test]
    fn what_was_just_said_is_heard_with_the_next_segment() {
        let (event, events) = mpsc::channel();
        // 함께 들은 구간의 글을 적는 엔진. 구간마다 길이를 글로 적는다.
        let transcribe = |pcm: &[f32], options: &AsrOptions| {
            let before: Vec<_> = options.before.iter().map(|spoken| spoken.text.as_str()).collect();
            let mut said = Transcript::fake(&pcm.len().to_string(), 1, 1, false);
            said.words = vec![verbatim_core::speaker::Word { text: before.join(" "), start_ms: 0, end_ms: 1 }];
            said
        };
        let rewrite = |said: Transcript, pcm: &[f32], _: &AsrOptions, begin: &dyn Fn(&Transcript) -> bool| {
            if pcm.len() == 30 && begin(&said) {
                said.rewritten(Transcript::fake("again", 1, 1, false), 1).0
            } else {
                said
            }
        };
        let worker = AsrWorker::rewriting(transcribe, rewrite, Abort::default(), false, move |e| {
            if let AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } = e {
                event.send(result.words.first().map_or("-".to_owned(), |word| word.text.clone())).unwrap();
            }
        });
        let next = || events.recv_timeout(PATIENCE).expect("an event arrives");
        let near = |near: i32| Link { follows: None, near: Some(near) };
        let run = |id: i32, link: Link, len: usize| {
            worker.submit_final(id, link, pcm(len), AsrOptions::default());
            next()
        };
        assert_eq!(run(0, Link::default(), 10), "");
        assert_eq!(run(1, near(0), 20), "10");
        // 중간 결과도 함께 듣고, 자신은 남기지 않는다.
        while !worker.offer_partial(2, near(1), pcm(5), AsrOptions::default()) {}
        assert_eq!(next(), "10 20");
        assert_eq!(run(2, near(1), 30), "-");
        // 다시 받아쓴 글이 다음 구간의 앞 글이 된다.
        assert_eq!(run(3, near(2), 40), "10 20 again");
        // 오래 쉬었으면 따로 듣는다.
        assert_eq!(run(4, Link::default(), 50), "");
        assert_eq!(run(5, near(4), 60), "50");
        // 버린 말은 남지 않는다.
        worker.cancel(|id| id == 5);
        assert_eq!(run(6, near(5), 70), "");
        worker.set_joined(0);
        assert_eq!(run(7, near(6), 80), "");
        worker.set_joined(before::USUAL);
        assert_eq!(run(8, near(7), 90), "70 80");
        // 받아쓰기를 마치면, 남은 구간까지 함께 듣고 나서 지운다.
        worker.submit_final(9, near(8), pcm(95), AsrOptions::default());
        worker.dictation_ended(true);
        assert_eq!(next(), "70 80 90");
        // 결과를 알린 뒤에 하던 일을 비우므로, 지운 것은 그 뒤에 본다.
        let rest = || {
            while !worker.is_idle() {
                thread::yield_now();
            }
        };
        rest();
        assert!(worker.shared.before.lock().unwrap().of(Some(9)).is_empty());
        worker.dictation_ended(false);
        assert_eq!(run(10, Link::default(), 99), "");
        assert_eq!(worker.shared.before.lock().unwrap().of(Some(10)).len(), 1);
        rest();
        worker.dictation_ended(true);
        assert!(worker.shared.before.lock().unwrap().of(Some(10)).is_empty());
    }

    #[test]
    fn a_slow_model_hears_less_and_a_late_one_hears_only_the_segment() {
        let (event, events) = mpsc::channel();
        let (go, gone) = mpsc::channel::<()>();
        let (length, slow) = (2 * SAMPLE_RATE, 5 * SAMPLE_RATE);
        // 함께 들을 수 있는 길이를 적고, 음성의 길이에 비례해 걸리는 엔진.
        let transcribe = move |pcm: &[f32], options: &AsrOptions| {
            let _ = gone.recv();
            event.send(options.affordable).unwrap();
            let ms = samples_to_ms(pcm.len());
            Transcript::fake("말.", ms, ms / 4, false)
        };
        let worker = AsrWorker::new(transcribe, Abort::default(), false, |_| {});
        let next = || events.recv_timeout(PATIENCE).expect("it is transcribed");
        // 재기 전에는 정한 만큼 듣는다.
        worker.submit_final(0, None, pcm(length), AsrOptions::default());
        go.send(()).unwrap();
        assert_eq!(next(), usize::MAX);
        while !worker.is_idle() {
            thread::yield_now();
        }
        worker.submit_final(1, None, pcm(slow), AsrOptions::default());
        // 2번이 기다리는 동안 1번은 이미 시작했다. 3번이 기다리면 2번은 따로 듣는다.
        worker.submit_final(2, None, pcm(length), AsrOptions::default());
        worker.submit_final(3, None, pcm(length), AsrOptions::default());
        go.send(()).unwrap();
        next();
        go.send(()).unwrap();
        assert_eq!(next(), 0);
        go.send(()).unwrap();
        // 1초에 0.25초가 걸리므로 5초쯤까지다.
        let last = next();
        assert!((4 * SAMPLE_RATE..=6 * SAMPLE_RATE).contains(&last), "{last}");
        drop(go);
    }

    #[test]
    fn a_segment_keeps_the_language_it_was_changed_to() {
        let (event, events) = mpsc::channel();
        // 언어를 정하지 않으면 한국어로 다시 전사한 엔진.
        let transcribe = |pcm: &[f32], options: &AsrOptions| {
            let asked = options.language.as_deref().unwrap_or("auto");
            let mut result = Transcript::fake(asked, pcm.len() as u64, 1, false);
            result.language = Some(options.language.clone().unwrap_or("ko".to_owned()));
            result.keep_language = options.language.is_none();
            result
        };
        let worker = AsrWorker::new(transcribe, Abort::default(), false, move |e| event.send(e).unwrap());
        let next = || loop {
            match events.recv_timeout(PATIENCE).expect("an event arrives") {
                AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } => return result.text,
                AsrEvent::First { .. } | AsrEvent::Pending(..) => {}
            }
        };
        let english = AsrOptions { language: Some("en".to_owned()), ..AsrOptions::default() };
        assert!(worker.offer_partial(1, None, pcm(10), AsrOptions::default()));
        assert_eq!(next(), "auto");
        for (id, len, options, asked) in [
            (1, 19, AsrOptions::default(), "ko"),
            // 짧은 음성에서 바꾼 언어는 음성이 두 배가 되면 다시 정한다.
            (1, 20, AsrOptions::default(), "auto"),
            (1, 39, AsrOptions::default(), "ko"),
            (1, LONG, AsrOptions::default(), "auto"),
            (1, 9 * LONG, AsrOptions::default(), "ko"),
            (2, 20, english.clone(), "en"),
            (2, 20, AsrOptions::default(), "auto"),
            (2, 20, english, "en"),
            (3, 20, AsrOptions::default(), "auto"),
        ] {
            worker.submit_final(id, None, pcm(len), options);
            assert_eq!(next(), asked, "{id} {len}");
        }
    }

    #[test]
    fn a_language_heard_in_a_short_sound_is_heard_again() {
        let (event, events) = mpsc::channel();
        // 짧은 소리는 영어로, 길어지면 한국어로 고르는 엔진.
        let transcribe = |pcm: &[f32], options: &AsrOptions| {
            let heard = if pcm.len() < 100 { "en" } else { "ko" };
            let language = options.language.as_deref().unwrap_or(heard);
            let mut result = Transcript::fake(language, pcm.len() as u64, 1, false);
            result.language = Some(language.to_owned());
            result
        };
        let worker = AsrWorker::new(transcribe, Abort::default(), false, move |e| event.send(e).unwrap());
        let next = || loop {
            match events.recv_timeout(PATIENCE).expect("an event arrives") {
                AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } => return result.text,
                AsrEvent::First { .. } | AsrEvent::Pending(..) => {}
            }
        };
        for (len, heard) in [(10, "en"), (200, "ko")] {
            worker.submit_final(1, None, pcm(len), AsrOptions::default());
            assert_eq!(next(), heard);
        }
    }

    #[test]
    fn a_short_rest_of_the_speech_follows_the_language_heard_before() {
        let (event, events) = mpsc::channel();
        // 긴 음성은 일본어로, 짧은 음성은 한국어로 고르는 엔진.
        let transcribe = |pcm: &[f32], options: &AsrOptions| {
            let heard = if pcm.len() < LONG { "ko" } else { "ja" };
            let language = options.language.as_deref().unwrap_or(heard);
            let mut result = Transcript::fake(language, pcm.len() as u64, 1, false);
            result.language = Some(language.to_owned());
            result
        };
        let worker = AsrWorker::new(transcribe, Abort::default(), false, move |e| event.send(e).unwrap());
        let next = || loop {
            match events.recv_timeout(PATIENCE).expect("an event arrives") {
                AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } => return result.text,
                AsrEvent::First { .. } | AsrEvent::Pending(..) => {}
            }
        };
        let korean = Some("ko".to_owned());
        for (id, before, len, language, heard) in [
            (1, None, 100, None, "ko"),
            // 짧은 음성에서 고른 언어는 넘기지 않는다.
            (2, Some(1), LONG, None, "ja"),
            // 같은 구간의 더 짧은 최종 결과, 이어진 구간, 그 구간에 다시 이어진 구간.
            (2, Some(1), 200, None, "ja"),
            (3, Some(2), 100, None, "ja"),
            (4, Some(3), 100, None, "ja"),
            // 정해 준 언어가 먼저다.
            (5, Some(4), 100, korean, "ko"),
            // 말이 끊긴 뒤에는 다시 고른다.
            (6, None, 100, None, "ko"),
        ] {
            let options = AsrOptions { language, ..AsrOptions::default() };
            worker.submit_final(id, before, pcm(len), options);
            assert_eq!(next(), heard, "{id}");
        }
    }

    #[test]
    fn cancelling_discards_the_running_and_waiting_jobs() {
        let f = Fixture::new(false);
        f.worker.submit_final(1, None, pcm(10), AsrOptions::default());
        f.worker.submit_final(2, None, pcm(20), AsrOptions::default());
        assert_eq!(f.wait_started(), 10);
        f.worker.cancel(|_| true);
        assert_eq!([f.event(), f.event(), f.event()], ["pending 1", "pending 2", "pending 1"]);
        assert_eq!(f.event(), "pending 0");
        // 취소한 뒤에 넣은 작업은 정상적으로 실행된다.
        f.worker.submit_final(3, None, pcm(30), AsrOptions::default());
        assert_eq!(f.event(), "pending 1");
        assert_eq!(f.wait_started(), 30);
        f.finish();
        assert_eq!(f.event(), "final 3 text 30");
    }

    #[test]
    fn cancelling_some_segments_leaves_the_others() {
        let f = Fixture::new(false);
        for id in 1..=3 {
            f.worker.submit_final(id, None, pcm(id as usize * 10), AsrOptions::default());
        }
        assert_eq!(f.wait_started(), 10);
        // 앞서 말한 1은 계속 실행하고 기다리던 2만 버린다.
        f.worker.cancel(|id| id == 2);
        f.finish();
        assert_eq!(f.wait_started(), 30);
        // 실행 중인 구간도 버릴 수 있다.
        f.worker.cancel(|id| id == 3);
        while !f.worker.is_idle() {
            thread::yield_now();
        }
        let results: Vec<String> = f
            .events
            .try_iter()
            .filter_map(|e| match e {
                AsrEvent::Final { id, .. } => Some(id.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(results, ["1"]);
    }

    #[test]
    fn closing_stops_the_running_job_and_waits_for_it() {
        let Fixture { worker, started, events, finish: _finish } = Fixture::new(false);
        worker.submit_final(1, None, pcm(10), AsrOptions::default());
        started.recv().unwrap();
        drop(worker);
        // 스레드가 끝났으므로 보내는 쪽이 모두 사라졌다. 남은 이벤트에 결과는 없다.
        assert!(started.recv().is_err());
        assert!(events.iter().all(|e| matches!(e, AsrEvent::Pending(..))));
    }

    #[test]
    fn a_fixed_cost_model_needs_a_measurement_before_partials() {
        let f = Fixture::new(true);
        assert!(!f.worker.pace(None, 5_000).due(5_000, 5_000));
        f.worker.set_skip_slow_partials(false);
        assert!(f.worker.pace(None, 5_000).due(5_000, 5_000));
        f.worker.set_skip_slow_partials(true);
        f.worker.seed(5_400, 900);
        assert!(f.worker.pace(None, 5_000).due(5_000, 5_000));
        // 이미 잰 값이 있으면 바꾸지 않는다.
        f.worker.seed(5_400, 90_000);
        assert!(f.worker.pace(None, 5_000).due(5_000, 5_000));
    }

    #[test]
    fn a_segment_with_another_waiting_behind_it_is_not_written_again() {
        let (event, events) = mpsc::channel();
        let (heard, hear) = mpsc::channel::<()>();
        let transcribe = move |pcm: &[f32], _: &AsrOptions| {
            let _ = hear.recv();
            Transcript::fake("first", pcm.len() as u64, 10, false)
        };
        let rewrite = |said: Transcript, _: &[f32], _: &AsrOptions, begin: &dyn Fn(&Transcript) -> bool| {
            if begin(&said) { said.rewritten(Transcript::fake("again", 10, 1, false), 1).0 } else { said }
        };
        let worker = AsrWorker::rewriting(transcribe, rewrite, Abort::default(), false, move |e| {
            if let AsrEvent::Final { id, result, .. } = e {
                event.send(format!("final {id} {}", result.text)).unwrap();
            }
        });
        let heard = heard;
        // 처음 모델이 1번을 받아쓰는 동안 2번이 들어온다.
        worker.submit_final(1, None, pcm(10), AsrOptions::default());
        worker.submit_final(2, None, pcm(10), AsrOptions::default());
        heard.send(()).unwrap();
        heard.send(()).unwrap();
        let next = || events.recv_timeout(PATIENCE).expect("an event arrives");
        assert_eq!([next(), next()], ["final 1 first", "final 2 again"]);
    }

    fn korean() -> AsrOptions {
        AsrOptions { language: Some("ko".to_owned()), words: true, ..AsrOptions::default() }
    }

    #[test]
    fn a_segment_written_early_is_not_written_again() {
        let f = Fixture::new(false);
        f.worker.offer_early(3, None, pcm(5), korean(), true);
        assert_eq!(f.wait_started(), 5);
        f.finish();
        // 구간이 닫히기 전에는 중간 결과로 보인다.
        assert_eq!(f.event(), "partial 3 words");
        f.worker.submit_final(3, None, pcm(5), korean());
        assert_eq!([f.event(), f.event(), f.event()], ["pending 1", "final 3 words 5", "pending 0"]);

        // 받아쓰는 도중에 닫히면 중단하지 않고 그 결과를 기다린다.
        f.worker.offer_early(4, None, pcm(6), korean(), true);
        assert_eq!(f.wait_started(), 6);
        f.worker.submit_final(4, None, pcm(6), korean());
        assert_eq!(f.event(), "pending 1");
        f.finish();
        assert_eq!([f.event(), f.event()], ["final 4 words 6", "pending 0"]);
        assert_eq!(f.worker.early_runs(), (2, 2));
        assert!(f.started.try_recv().is_err());
    }

    #[test]
    fn an_early_result_is_used_only_for_the_same_words_and_options() {
        let f = Fixture::new(false);
        let mut other = pcm(5);
        other[4] = 0.5;
        let clean = AsrOptions { clean: true, ..korean() };
        for (id, pcm_now, options) in
            [(1, pcm(7), korean()), (1, other, korean()), (1, pcm(5), clean), (2, pcm(5), korean())]
        {
            f.worker.offer_early(1, None, pcm(5), korean(), false);
            assert_eq!(f.wait_started(), 5);
            f.finish();
            while !f.worker.is_idle() {
                thread::yield_now();
            }
            let samples = pcm_now.len();
            f.worker.submit_final(id, None, pcm_now, options);
            assert_eq!(f.wait_started(), samples);
            f.finish();
            let expected = ["pending 1".to_owned(), format!("final {id} words {samples}"), "pending 0".to_owned()];
            assert_eq!([f.event(), f.event(), f.event()], expected);
        }
        assert_eq!(f.worker.early_runs(), (4, 0));
    }

    /// 언어가 자동이어도, 미리 받아쓴 것을 쓴 구간과 그 뒤의 구간은 미리 받아쓰지 않을 때와 같은 언어로 받아쓴다.
    #[test]
    fn what_was_written_early_is_rewritten_only_once_when_it_is_settled() {
        let rewrites = Arc::new(Mutex::new(Vec::new()));
        let (count, (event, events)) = (rewrites.clone(), mpsc::channel());
        let transcribe = |pcm: &[f32], _: &AsrOptions| Transcript::fake("말", pcm.len() as u64, 1, false);
        let rewrite = move |said: Transcript, pcm: &[f32], _: &AsrOptions, _: &dyn Fn(&Transcript) -> bool| {
            count.lock().unwrap().push(pcm.len());
            said
        };
        let worker = AsrWorker::rewriting(transcribe, rewrite, Abort::default(), false, move |e| {
            if let AsrEvent::Final { id, .. } = e {
                event.send(id).unwrap();
            }
        });
        let early = |length| {
            worker.offer_early(1, None, pcm(length), korean(), true);
            while !worker.is_idle() {
                thread::yield_now();
            }
        };
        // 다시 말해서 버린 것은 고치지 않는다.
        early(5);
        worker.drop_early();
        early(9);
        assert!(rewrites.lock().unwrap().is_empty());
        worker.submit_final(1, None, pcm(9), korean());
        assert_eq!(events.recv_timeout(PATIENCE), Ok(1));
        assert_eq!((rewrites.lock().unwrap().as_slice(), worker.early_runs()), (&[9][..], (2, 1)));
    }

    #[test]
    fn writing_early_does_not_change_the_languages() {
        // 긴 음성은 일본어로, 짧은 음성은 한국어로 고르고, 50보다 짧으면 영어로 바꿔 다시 전사한 엔진.
        let transcribe = |pcm: &[f32], options: &AsrOptions| {
            let heard = if pcm.len() < 50 {
                "en"
            } else if pcm.len() < LONG {
                "ko"
            } else {
                "ja"
            };
            let language = options.language.as_deref().unwrap_or(heard);
            let mut result = Transcript::fake(language, pcm.len() as u64, 1, false);
            result.language = Some(language.to_owned());
            result.keep_language = options.language.is_none() && heard == "en";
            result
        };
        let run = |early: bool| {
            let (event, events) = mpsc::channel();
            let worker = AsrWorker::new(transcribe, Abort::default(), false, move |e| {
                if let AsrEvent::Final { id, result, .. } = e {
                    event.send((id, result.text)).unwrap();
                }
            });
            let mut heard = Vec::new();
            for (id, follows, len) in [
                (1, None, 100),
                (2, Some(1), LONG),
                (3, Some(2), 100),
                (4, None, 100),
                (5, Some(4), 30),
                (6, Some(5), 60),
            ] {
                if early {
                    worker.offer_early(id, follows, pcm(len), AsrOptions::default(), true);
                    while !worker.is_idle() {
                        thread::yield_now();
                    }
                }
                worker.submit_final(id, follows, pcm(len), AsrOptions::default());
                heard.push(events.recv_timeout(PATIENCE).expect("it is written"));
            }
            (heard, worker.early_runs())
        };
        let (plain, runs) = run(false);
        let languages: Vec<_> = plain.iter().map(|(_, language)| language.as_str()).collect();
        assert_eq!((languages, runs), (vec!["ko", "ja", "ja", "ko", "en", "ko"], (0, 0)));
        assert_eq!(run(true), (plain, (6, 6)));
    }

    #[test]
    fn early_work_gives_way_when_it_is_not_needed() {
        let f = Fixture::new(false);
        // 중간 결과를 중단하고 시작하며, 다른 구간이 닫히면 중단된다.
        assert!(f.worker.offer_partial(1, None, pcm(3), korean()));
        assert_eq!(f.wait_started(), 3);
        f.worker.offer_early(1, None, pcm(4), korean(), true);
        assert_eq!(f.wait_started(), 4);
        f.worker.submit_final(1, None, pcm(9), korean());
        assert_eq!(f.wait_started(), 9);
        f.finish();
        assert_eq!([f.event(), f.event(), f.event()], ["pending 1", "final 1 words 9", "pending 0"]);

        // 다시 말하면, 보이지 않을 것은 중단하고 보일 것은 끝까지 받아쓴다.
        f.worker.offer_early(2, None, pcm(4), korean(), false);
        assert_eq!(f.wait_started(), 4);
        f.worker.drop_early();
        while !f.worker.is_idle() {
            thread::yield_now();
        }
        f.worker.offer_early(2, None, pcm(5), korean(), true);
        assert_eq!(f.wait_started(), 5);
        f.worker.drop_early();
        f.finish();
        assert_eq!(f.event(), "partial 2 words");

        // 버린 구간의 것은 남기지 않는다.
        f.worker.cancel(|id| id == 2);
        assert_eq!(f.event(), "pending 0");
        assert!(f.worker.shared.lock().ready.is_none());
    }
}
