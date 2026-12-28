//! 전사 작업을 스레드 하나에서 순서대로 실행한다.
//!
//! 작업은 두 종류다.
//! - final: VAD가 닫은 구간. 들어온 순서대로 빠짐없이 실행한다.
//!   처음 모델의 글을 얻은 뒤 다른 모델로 다시 받아쓰면 그 글부터 알리고, 다른 일이 기다리면 다시 받아쓰지 않는다.
//! - partial: 말하는 중인 구간의 중간 결과. 하나만 두고, final이 들어오면 실행 중이던 partial을 중단한다.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

use verbatim_core::partial::{Cost, Pace};
use verbatim_nn::cohere::LONG;

use crate::asr::{Abort, AsrOptions, Transcript};

/// 작업의 결과. 전사 스레드에서 전달한다.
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
    /// 대기 중인 final과 실행 중인 final의 수가 바뀌었다. 작업을 넣은 스레드에서도 전달하고, worker의 lock을 잡은
    /// 채로 전달하므로 받는 쪽에서 worker의 함수를 부르면 안 된다.
    Pending(usize),
}

struct Job {
    id: i32,
    /// 말이 끊기지 않고 이어진 앞 구간의 번호.
    before: Option<i32>,
    pcm: Vec<f32>,
    options: AsrOptions,
    kind: Kind,
    submitted: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Partial,
    Final,
}

#[derive(Default)]
struct Queue {
    finals: VecDeque<Job>,
    partial: Option<Job>,
    /// 실행 중인 작업의 종류와 구간 번호.
    running: Option<(Kind, i32)>,
    /// 실행 중인 작업의 결과를 버릴지 여부.
    discard: bool,
    /// 실행 중인 final을 다시 받아쓰는 중인지 여부. 이때 중단하면 처음 글이 결과가 된다.
    rewriting: bool,
    /// 번호가 이보다 작은 구간은 다시 받아쓰지 않는다.
    plain_before: i32,
    closed: bool,
    /// 끝까지 실행한 전사에서 잰 시간.
    cost: Cost,
    partial_runs: usize,
    max_final_latency_ms: u64,
}

impl Queue {
    fn pending(&self) -> usize {
        self.finals.len() + usize::from(matches!(self.running, Some((Kind::Final, _))))
    }
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    abort: Abort,
    listener: Box<dyn Fn(AsrEvent) + Send + Sync>,
    /// 모델이 음성 길이와 무관하게 같은 시간을 쓰는지 여부.
    fixed_cost: bool,
    skip_slow_partials: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap()
    }

    /// lock을 잡은 채로 전달해야 마지막에 전달한 값이 항상 최신 값이 된다.
    fn notify_pending(&self, queue: &Queue) {
        (self.listener)(AsrEvent::Pending(queue.pending()));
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
            fixed_cost,
            skip_slow_partials: AtomicBool::new(true),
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
                    let auto = job.options.language.is_none();
                    let holds = |(id, samples, _): &&(i32, usize, String)| {
                        *id == job.id && (*samples >= LONG || job.pcm.len() < 2 * samples)
                    };
                    if auto && let Some((.., language)) = settled.as_ref().filter(holds) {
                        job.options.language = Some(language.clone());
                    }
                    let long = job.pcm.len() >= LONG;
                    let known = heard.as_ref().filter(|(id, _)| *id == job.id || Some(*id) == job.before);
                    let inherited = auto && !long && job.options.language.is_none() && known.is_some();
                    if inherited {
                        job.options.language = known.map(|(_, language)| language.clone());
                    }
                    let mut result = transcribe(&job.pcm, &job.options);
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
                        result = rewrite(result, &job.pcm, &job.options, &|said| worker.begin_rewrite(job.id, said));
                    }
                    worker.finish(job, result);
                }
            })
            .expect("a thread can be started");
        Self { shared, thread: Some(thread) }
    }

    /// `before`는 말이 끊기지 않고 이어진 앞 구간의 번호다.
    pub fn submit_final(&self, id: i32, before: Option<i32>, pcm: Vec<f32>, options: AsrOptions) {
        let mut queue = self.shared.lock();
        let options = AsrOptions { retry: true, ..options };
        queue.finals.push_back(Job { id, before, pcm, options, kind: Kind::Final, submitted: Instant::now() });
        queue.partial = None;
        if matches!(queue.running, Some((Kind::Partial, _))) {
            self.shared.abort.set(true);
        }
        self.shared.wake.notify_one();
        self.shared.notify_pending(&queue);
    }

    /// 번호가 `before`보다 작은 구간은 다시 받아쓰지 않고, 다시 받아쓰는 중이면 멈춰 처음 글로 확정한다. 나중에 넣는 구간도 같다.
    pub fn settle(&self, before: i32) {
        let mut queue = self.shared.lock();
        queue.plain_before = queue.plain_before.max(before);
        if queue.rewriting && queue.running.is_some_and(|(_, id)| id < before) {
            self.shared.abort.set(true);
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
    pub fn offer_partial(&self, id: i32, before: Option<i32>, pcm: Vec<f32>, options: AsrOptions) -> bool {
        let mut queue = self.shared.lock();
        if queue.running.is_some() || !queue.finals.is_empty() {
            return false;
        }
        let options = AsrOptions { words: false, retry: false, ..options };
        queue.partial = Some(Job { id, before, pcm, options, kind: Kind::Partial, submitted: Instant::now() });
        self.shared.wake.notify_one();
        true
    }

    pub fn is_idle(&self) -> bool {
        let queue = self.shared.lock();
        queue.running.is_none() && queue.finals.is_empty() && queue.partial.is_none()
    }

    /// 중간 결과를 뽑을 때를 정하는 값.
    pub fn pace(&self) -> Pace {
        let unlimited = !self.shared.skip_slow_partials.load(Ordering::Relaxed);
        Pace { fixed_cost: self.shared.fixed_cost, cost: self.shared.lock().cost, unlimited }
    }

    /// false로 두면 처리 시간을 따지지 않는다. 자동 시험에서 규칙이 없을 때의 지연 시간을 잰다.
    pub fn set_skip_slow_partials(&self, skip: bool) {
        self.shared.skip_slow_partials.store(skip, Ordering::Relaxed);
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

    /// final을 넣은 때부터 결과를 전달한 때까지 걸린 시간 가운데 가장 긴 것.
    pub fn max_final_latency_ms(&self) -> u64 {
        self.shared.lock().max_final_latency_ms
    }

    /// 번호가 `cancelled`에 맞는 구간의 작업을 버리고, 실행 중이면 중단한다. 버린 작업의 결과는 전달하지 않는다.
    pub fn cancel(&self, cancelled: impl Fn(i32) -> bool) {
        let mut queue = self.shared.lock();
        self.shared.discard(&mut queue, cancelled);
        self.shared.notify_pending(&queue);
    }
}

impl Shared {
    /// 다시 받아써도 되면 처음 글을 알리고 `true`를 돌려준다.
    fn begin_rewrite(&self, id: i32, said: &Transcript) -> bool {
        let mut queue = self.lock();
        // 뒤의 구간이 기다리면 말할수록 밀린다.
        if queue.discard || !queue.finals.is_empty() || id < queue.plain_before {
            return false;
        }
        queue.rewriting = true;
        drop(queue);
        (self.listener)(AsrEvent::First { id, result: said.clone() });
        true
    }

    fn discard(&self, queue: &mut Queue, cancelled: impl Fn(i32) -> bool) {
        queue.finals.retain(|job| !cancelled(job.id));
        queue.partial.take_if(|job| cancelled(job.id));
        if queue.running.is_some_and(|(_, id)| cancelled(id)) {
            queue.discard = true;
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
            if let Some(job) = queue.finals.pop_front().or_else(|| queue.partial.take()) {
                queue.running = Some((job.kind, job.id));
                (queue.discard, queue.rewriting) = (false, false);
                // running을 바꾸는 lock 안에서 신호를 꺼야, 그 직전에 partial을 중단하려던 신호가 final을 중단시키지 않는다.
                self.abort.set(false);
                return Some(job);
            }
            queue = self.wake.wait(queue).unwrap();
        }
    }

    fn finish(&self, job: Job, result: Transcript) {
        let mut queue = self.lock();
        if result.usable() && result.audio_ms > 0 {
            // 중간 결과에 걸릴 시간을 내다보는 값이다. 최종 결과에서만 하는 일의 시간은 뺀다.
            queue.cost.learn(result.audio_ms, result.wall_ms.saturating_sub(result.retry_ms));
        }
        let deliver = !queue.discard;
        match job.kind {
            Kind::Partial => queue.partial_runs += 1,
            Kind::Final if deliver => {
                let latency = job.submitted.elapsed().as_millis() as u64;
                queue.max_final_latency_ms = queue.max_final_latency_ms.max(latency);
            }
            Kind::Final => {}
        }
        drop(queue);

        if deliver {
            match job.kind {
                Kind::Partial if result.usable() => (self.listener)(AsrEvent::Partial { id: job.id, result }),
                Kind::Partial => {}
                Kind::Final => (self.listener)(AsrEvent::Final { id: job.id, result, pcm: job.pcm }),
            }
        }

        // 결과를 전달한 뒤에 running을 비워야, 남은 수가 0이면 모든 결과가 전달된 상태가 된다.
        let mut queue = self.lock();
        queue.running = None;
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
            self.started.recv_timeout(Duration::from_secs(5)).expect("a job starts").len()
        }

        fn finish(&self) {
            self.finish.send(()).unwrap();
        }

        /// 다음 이벤트를 짧은 글로 적은 것.
        fn event(&self) -> String {
            match self.events.recv_timeout(Duration::from_secs(5)).expect("an event arrives") {
                AsrEvent::Partial { id, result } => format!("partial {id} {}", result.text),
                AsrEvent::Final { id, result, pcm } => {
                    let state = if result.aborted() { "aborted" } else { &result.text };
                    format!("final {id} {state} {}", pcm.len())
                }
                AsrEvent::First { id, result } => format!("first {id} {}", result.text),
                AsrEvent::Pending(n) => format!("pending {n}"),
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
            match events.recv_timeout(Duration::from_secs(5)).expect("an event arrives") {
                AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } => return result.text,
                AsrEvent::First { .. } | AsrEvent::Pending(_) => {}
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
            while !matches!(events.recv_timeout(Duration::from_secs(5)), Ok(AsrEvent::Pending(0))) {}
            format!("{:?}", worker.pace())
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
                AsrEvent::Pending(_) => return,
            };
            event.send(told).unwrap();
        });
        (worker, finish, move || events.recv_timeout(Duration::from_secs(5)).expect("an event arrives"))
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
    fn a_segment_with_others_behind_it_is_not_written_again() {
        let (worker, finish, next) = rewriter();
        worker.submit_final(1, None, pcm(10), AsrOptions::default());
        assert_eq!(next(), "first 1 first");
        worker.submit_final(2, None, pcm(10), AsrOptions::default());
        worker.submit_final(3, None, pcm(10), AsrOptions::default());
        finish.send(()).unwrap();
        assert_eq!([next(), next(), next()], ["final 1 again", "final 2 first", "first 3 first"]);
        finish.send(()).unwrap();
        assert_eq!(next(), "final 3 again");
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
            match events.recv_timeout(Duration::from_secs(5)).expect("an event arrives") {
                AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } => return result.text,
                AsrEvent::First { .. } | AsrEvent::Pending(_) => {}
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
            match events.recv_timeout(Duration::from_secs(5)).expect("an event arrives") {
                AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } => return result.text,
                AsrEvent::First { .. } | AsrEvent::Pending(_) => {}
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
            match events.recv_timeout(Duration::from_secs(5)).expect("an event arrives") {
                AsrEvent::Partial { result, .. } | AsrEvent::Final { result, .. } => return result.text,
                AsrEvent::First { .. } | AsrEvent::Pending(_) => {}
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
        assert!(events.iter().all(|e| matches!(e, AsrEvent::Pending(_))));
    }

    #[test]
    fn a_fixed_cost_model_needs_a_measurement_before_partials() {
        let f = Fixture::new(true);
        assert!(!f.worker.pace().due(5_000, 5_000));
        f.worker.set_skip_slow_partials(false);
        assert!(f.worker.pace().due(5_000, 5_000));
        f.worker.set_skip_slow_partials(true);
        f.worker.seed(5_400, 900);
        assert!(f.worker.pace().due(5_000, 5_000));
        // 이미 잰 값이 있으면 바꾸지 않는다.
        f.worker.seed(5_400, 90_000);
        assert!(f.worker.pace().due(5_000, 5_000));
    }
}
