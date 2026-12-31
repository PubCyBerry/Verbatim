//! 스레드 풀.
//!
//! 계산 하나가 수십 마이크로초라서 스레드를 재우고 깨우는 시간이 계산보다 길 수 있다. 계산 사이에는 잠들지 않고
//! 지켜보며 기다리고, 다음 일이 [`SPIN`] 동안 없으면 잠든다.
//!
//! 다른 앱이 코어를 쓰거나 앱이 쓸 수 있는 코어가 줄면 스레드 하나가 몇 ms씩 멈춘다. 그런 스레드를 기다리지 않도록,
//! 단계는 스레드가 모두 왔을 때가 아니라 나눈 일이 모두 끝났을 때 넘어간다. 늦은 스레드는 이미 끝난 단계를 일 없이
//! 지나와 지금 단계에 합류한다.

use std::{
    cell::{Cell, UnsafeCell},
    marker::PhantomData,
    ops::Range,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// 잠들기 전에 다음 일을 지켜보며 기다리는 시간. 토큰과 토큰 사이보다 길고, 말이 끊긴 동안보다 짧다.
const SPIN: Duration = Duration::from_micros(200);

/// `wfe`로 멈추기 전에 값을 읽어 보는 횟수. 몇 us에 해당한다. 코어가 멈추었다 깨어나는 데는 기기의 상태에 따라 1 us 넘게 걸려,
/// 바로 멈추면 짧은 계산 사이의 barrier가 느려진다.
#[cfg(target_arch = "aarch64")]
const PEEK: usize = 200;

/// 다른 스레드의 조각이 끝나기를 지켜보며 기다리는 시간. 이보다 늦으면 그 스레드가 코어를 얻지 못한 것으로 보고 코어를 내준다.
const PATIENCE: Duration = Duration::from_micros(50);

/// `Inner::gate`의 구성: 위 32비트는 일의 번호, 그 아래는 새 스레드를 받는지, 나머지는 일하는 스레드의 수.
const OPEN: u64 = 1 << 31;
const ACTIVE: u64 = OPEN - 1;

struct Job {
    task: *const (dyn Fn(&Worker) + Sync),
    /// 일을 시작할 때의 단계.
    phase: u32,
}

/// 여러 스레드가 자주 쓰는 값. 다른 값과 cache line을 함께 쓰면 관계없는 쓰기에도 서로 기다린다.
#[repr(align(128))]
#[derive(Default)]
struct Line<T>(T);

struct Inner {
    count: usize,
    gate: Line<AtomicU64>,
    job: UnsafeCell<Job>,
    asleep: Box<[AtomicBool]>,
    stop: AtomicBool,
    /// 위 32비트는 지금 단계, 아래 32비트는 그 단계에서 아직 나눠 주지 않은 첫 번호. 한 값이라서 끝난 단계의 조각을
    /// 가져가는 스레드가 없다.
    work: Line<AtomicU64>,
    /// 지금 단계에서 끝난 양.
    done: Line<AtomicUsize>,
    /// 단계가 넘어가거나 일하는 스레드가 줄 때마다 늘어난다. 기다리는 스레드가 `work`를 지켜보면, 조각을 가져갈 때마다 그
    /// cache line을 서로 빼앗는다.
    signal: Line<AtomicU64>,
    /// 다른 스레드를 기다리다가 잠든 스레드의 수.
    sleepers: AtomicUsize,
    lock: Mutex<()>,
    changed: Condvar,
}

// SAFETY: `job`은 일하는 스레드가 없을 때 `Pool::run`만 쓰고, 다른 스레드는 `gate`에 자신을 더한 뒤에만 읽는다.
unsafe impl Sync for Inner {}
// SAFETY: `job`이 가리키는 함수는 `Sync`이고 `Pool::run`이 끝날 때까지만 쓰인다.
unsafe impl Send for Inner {}

/// 부른 스레드를 포함해 정해진 수까지의 스레드로 함수를 실행한다.
pub struct Pool {
    inner: Arc<Inner>,
    threads: Vec<JoinHandle<()>>,
}

impl Pool {
    pub fn new(threads: usize) -> Self {
        Self::with_cores(threads, &[])
    }

    /// `i`번 스레드를 `cores[i]`에 있는 코어들에서만 실행한다. 비트 하나가 코어 하나다. 0번은 부르는 스레드라서 바꾸지
    /// 않는다. 값이 없거나 0이거나 운영체제가 거절하면 운영체제가 코어를 고른다.
    pub fn with_cores(threads: usize, cores: &[u64]) -> Self {
        let count = threads.max(1);
        let inner = Arc::new(Inner {
            count,
            gate: Line::default(),
            job: UnsafeCell::new(Job { task: &|_: &Worker| {}, phase: 0 }),
            asleep: (0..count).map(|_| AtomicBool::new(false)).collect(),
            stop: AtomicBool::new(false),
            work: Line::default(),
            done: Line::default(),
            signal: Line::default(),
            sleepers: AtomicUsize::new(0),
            lock: Mutex::new(()),
            changed: Condvar::new(),
        });
        let threads = (1..count)
            .map(|index| {
                let inner = inner.clone();
                let cores = cores.get(index).copied().unwrap_or(0);
                thread::Builder::new()
                    .name(format!("nn-{index}"))
                    .spawn(move || {
                        pin(cores);
                        serve(&inner, index);
                    })
                    .expect("cannot start a worker thread")
            })
            .collect();
        Self { inner, threads }
    }

    pub fn threads(&self) -> usize {
        self.inner.count
    }

    /// 여러 스레드에서 `job`을 한 번씩 실행하고 모두 끝날 때까지 기다린다. 늦게 깨어난 스레드는 참여하지 않는다.
    ///
    /// 여러 스레드가 함께 쓰는 값은 [`Worker::chunks`]로 받은 조각 안에서만 읽고 써야 한다. 조각 밖의 코드는 다른
    /// 스레드가 몇 단계 앞서 있을 때도 실행된다.
    ///
    /// `job`에서 panic이 나면 프로세스를 끝낸다. 그 스레드의 조각이 끝나지 않으면 나머지가 끝없이 기다린다.
    pub fn run(&mut self, job: &(dyn Fn(&Worker) + Sync)) {
        let inner = &*self.inner;
        // SAFETY: 수명만 지운다. 아래에서 일하는 스레드가 없는 것을 확인한 뒤에 돌아가므로 job은 쓰이는 동안 살아 있다.
        let task = unsafe {
            std::mem::transmute::<*const (dyn Fn(&Worker) + Sync + '_), *const (dyn Fn(&Worker) + Sync)>(job)
        };
        let phase = (inner.work.0.load(Acquire) >> 32) as u32;
        // SAFETY: 앞의 일이 닫혔고 일하는 스레드가 없다.
        unsafe { *inner.job.get() = Job { task, phase } };
        let number = (inner.gate.0.load(Relaxed) >> 32) + 1;
        // 잠드는 스레드는 `asleep`을 쓴 뒤 `gate`를 읽고, 여기서는 반대로 한다. 모두 SeqCst라서 적어도 한쪽은 상대가 쓴
        // 값을 본다.
        inner.gate.0.store(number << 32 | OPEN, SeqCst);
        for (thread, asleep) in self.threads.iter().zip(&inner.asleep[1..]) {
            if asleep.load(SeqCst) {
                thread.thread().unpark();
            }
        }
        execute(inner, 0, phase, job);
        inner.gate.0.fetch_and(!OPEN, SeqCst);
        wait_until(inner, || inner.gate.0.load(SeqCst) & ACTIVE == 0);
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.inner.stop.store(true, SeqCst);
        self.inner.gate.0.fetch_add(1 << 32, SeqCst);
        for thread in self.threads.drain(..) {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn execute(inner: &Inner, index: usize, phase: u32, job: &(dyn Fn(&Worker) + Sync)) {
    struct AbortOnPanic;
    impl Drop for AbortOnPanic {
        fn drop(&mut self) {
            if thread::panicking() {
                std::process::abort();
            }
        }
    }
    let _guard = AbortOnPanic;
    let worker = Worker { inner, index, phase: Cell::new(phase), busy: Cell::new(false) };
    job(&worker);
    worker.barrier();
}

fn serve(inner: &Inner, index: usize) {
    let mut seen = 0;
    loop {
        seen = wait_for_job(inner, index, seen);
        if inner.stop.load(SeqCst) {
            return;
        }
        if !join(&inner.gate.0, seen) {
            continue;
        }
        // SAFETY: `gate`에 자신을 더했으므로 아래에서 뺄 때까지 `job`이 바뀌지 않고 함수도 살아 있다.
        unsafe {
            let job = &*inner.job.get();
            execute(inner, index, job.phase, &*job.task);
        }
        inner.gate.0.fetch_sub(1, SeqCst);
        announce(inner);
    }
}

/// 번호가 `number`인 일이 아직 새 스레드를 받으면 자신을 일하는 스레드로 더한다.
fn join(gate: &AtomicU64, number: u64) -> bool {
    let mut now = gate.load(Relaxed);
    while now >> 32 == number && now & OPEN != 0 {
        match gate.compare_exchange_weak(now, now + 1, SeqCst, Relaxed) {
            Ok(_) => return true,
            Err(changed) => now = changed,
        }
    }
    false
}

/// `seen` 다음 일이 올 때까지 기다리고 그 번호를 돌려준다.
fn wait_for_job(inner: &Inner, index: usize, seen: u64) -> u64 {
    let gate = &inner.gate.0;
    let start = Instant::now();
    let mut now = gate.load(Acquire);
    while now >> 32 == seen {
        if start.elapsed() < SPIN {
            now = watch(gate, now);
            continue;
        }
        let asleep = &inner.asleep[index];
        asleep.store(true, SeqCst);
        now = gate.load(SeqCst);
        while now >> 32 == seen {
            thread::park();
            now = gate.load(SeqCst);
        }
        asleep.store(false, Relaxed);
    }
    now >> 32
}

/// `ready`가 참이 될 때까지 기다린다. 처음에는 지켜보고, 오래 걸리면 잠든다. `ready`가 읽는 값을 바꾼 스레드는
/// [`announce`]를 부른다.
fn wait_until(inner: &Inner, ready: impl Fn() -> bool) {
    // `signal`을 먼저 읽는다. 그 뒤에 `ready`가 거짓이면 값이 바뀔 때 `signal`도 이 값에서 바뀐다.
    let mut signal = inner.signal.0.load(SeqCst);
    if ready() {
        return;
    }
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        let now = watch(&inner.signal.0, signal);
        if now != signal {
            signal = now;
            if ready() {
                return;
            }
        }
    }
    // 값을 바꾸는 스레드는 값을 쓴 뒤 `sleepers`를 읽고, 여기서는 반대로 한다. 모두 SeqCst라서 적어도 한쪽은 상대가 쓴 값을
    // 본다.
    inner.sleepers.fetch_add(1, SeqCst);
    let mut guard = inner.lock.lock().unwrap();
    while !ready() {
        guard = inner.changed.wait(guard).unwrap();
    }
    drop(guard);
    inner.sleepers.fetch_sub(1, Relaxed);
}

/// 기다리는 스레드에 값이 바뀌었음을 알린다.
fn announce(inner: &Inner) {
    inner.signal.0.fetch_add(1, SeqCst);
    if inner.sleepers.load(SeqCst) > 0 {
        // lock을 얻으면, 바뀌기 전의 값을 읽은 스레드는 이미 `wait`에 들어가 있다.
        drop(inner.lock.lock().unwrap());
        inner.changed.notify_all();
    }
}

/// 값이 `old`에서 바뀌는지 잠깐 지켜보고 지금 값을 돌려준다.
fn watch(value: &AtomicU64, old: u64) -> u64 {
    #[cfg(target_arch = "aarch64")]
    {
        for _ in 0..PEEK {
            let now = value.load(Acquire);
            if now != old {
                return now;
            }
            // `yield` 명령어는 아무것도 기다리지 않는다. `isb`는 수십 cycle을 쉬어 읽는 횟수를 줄인다.
            // SAFETY: 메모리와 레지스터를 바꾸지 않는다.
            unsafe { std::arch::asm!("isb", options(nostack, nomem, preserves_flags)) };
        }
        let now: u64;
        // SAFETY: 살아 있는 atomic을 읽기만 한다. `ldaxr`로 읽은 자리를 다른 코어가 쓰면 `wfe`가 깨어나고, 그때까지 코어는
        // 명령을 실행하지 않는다. 아무도 쓰지 않아도 운영체제의 timer event가 주기적으로 깨운다.
        unsafe {
            std::arch::asm!(
                "ldaxr {now}, [{value}]",
                "cmp {now}, {old}",
                "b.ne 2f",
                "wfe",
                "ldar {now}, [{value}]",
                "2:",
                value = in(reg) value.as_ptr(),
                old = in(reg) old,
                now = out(reg) now,
                options(nostack),
            );
        }
        now
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        for _ in 0..64 {
            let now = value.load(Acquire);
            if now != old {
                return now;
            }
            std::hint::spin_loop();
        }
        old
    }
}

/// 지금 스레드를 `cores`에 있는 코어들에서만 실행한다.
fn pin(cores: u64) {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    if cores != 0 {
        unsafe extern "C" {
            fn sched_setaffinity(pid: i32, size: usize, mask: *const u64) -> i32;
        }
        // SAFETY: mask는 `size`바이트이고 부르는 동안 살아 있다. 실패하면 아무것도 바뀌지 않는다.
        unsafe { sched_setaffinity(0, size_of::<u64>(), &cores) };
    }
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    let _ = cores;
}

/// [`Pool::run`]이 실행한 함수 안에서 자기 스레드를 가리킨다.
pub struct Worker<'a> {
    inner: &'a Inner,
    /// 스레드마다 따로 쓰는 작업 공간을 고르는 번호. 일을 나누는 데 쓰지 않는다. 실행되지 않는 번호가 있을 수 있다.
    pub index: usize,
    /// 이 스레드가 있는 단계. 다른 스레드가 앞서 있으면 `Inner::work`의 단계보다 작다.
    phase: Cell<u32>,
    /// 이 단계에서 나눌 일이 있었는지.
    busy: Cell<bool>,
}

impl Worker<'_> {
    pub fn count(&self) -> usize {
        self.inner.count
    }

    /// 이 단계에서 [`chunks`](Self::chunks)로 나눈 일이 모두 끝날 때까지 기다리고 다음 단계로 간다.
    ///
    /// 모든 스레드가 여기에 왔다는 뜻은 아니다. 조각 밖에서 한 일은 기다리지 않는다.
    pub fn barrier(&self) {
        let phase = self.phase.get();
        self.phase.set(phase.wrapping_add(1));
        if !self.busy.replace(false) {
            // 나눈 일이 없으면 먼저 온 스레드가 넘긴다. 실패하면 이미 넘어간 것이다.
            let word = u64::from(phase) << 32;
            if self.inner.work.0.compare_exchange(word, next_phase(phase), SeqCst, Relaxed).is_ok() {
                announce(self.inner);
            }
            return;
        }
        wait_until(self.inner, || (self.inner.work.0.load(SeqCst) >> 32) as u32 != phase);
    }

    /// `0..total`을 `step`씩 나눈 조각을 먼저 끝난 스레드가 더 가져간다. 코어마다 속도가 달라도 함께 끝난다.
    ///
    /// 한 단계(barrier와 barrier 사이)에서 한 번만 쓰고, 끝까지 돈 다음 [`barrier`](Self::barrier)를 부른다. 한 스레드만
    /// 할 일은 `chunks(1, 1)`로 한다.
    pub fn chunks(&self, total: usize, step: usize) -> Chunks<'_> {
        debug_assert!(!self.busy.get(), "chunks is used twice in a phase");
        assert!(total <= u32::MAX as usize && step > 0);
        self.busy.set(total > 0);
        Chunks { inner: self.inner, phase: self.phase.get(), total, step, taken: 0 }
    }

    /// `total`개를 [`chunks`](Self::chunks)로 나눌 때의 조각 크기. 느린 코어가 마지막 조각을 잡아도 오래 기다리지 않을
    /// 만큼 작고, 조각을 가져가는 비용이 드러나지 않을 만큼 크다.
    pub(super) fn step(&self, total: usize) -> usize {
        if self.count() == 1 { total.max(1) } else { (total / (self.count() * 8)).max(1) }
    }
}

const fn next_phase(phase: u32) -> u64 {
    (phase.wrapping_add(1) as u64) << 32
}

/// [`Worker::chunks`]가 나눠 주는 조각. 남은 조각이 없거나 이 값이 버려지면 가져간 조각이 모두 끝난 것으로 본다.
pub struct Chunks<'a> {
    inner: &'a Inner,
    phase: u32,
    total: usize,
    step: usize,
    /// 가져간 조각의 크기를 더한 것. 조각마다 `Inner::done`에 더하면 짧은 조각에서는 그 비용이 드러나므로 끝에서 한 번 더한다.
    taken: usize,
}

impl Chunks<'_> {
    fn finish(&mut self) {
        let taken = std::mem::take(&mut self.taken);
        if taken == 0 || self.inner.done.0.fetch_add(taken, AcqRel) + taken < self.total {
            return;
        }
        // 마지막으로 끝낸 스레드가 다음 단계를 연다. 이 단계의 조각이 남아 있지 않으므로 `done`을 쓰는 스레드가 없다.
        self.inner.done.0.store(0, Relaxed);
        self.inner.work.0.store(next_phase(self.phase), SeqCst);
        announce(self.inner);
    }
}

impl Iterator for Chunks<'_> {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Range<usize>> {
        let work = &self.inner.work.0;
        let mut word = work.load(Acquire);
        loop {
            let start = word as u32 as usize;
            if (word >> 32) as u32 != self.phase || start >= self.total {
                self.finish();
                return None;
            }
            let taken = self.step.min(self.total - start);
            match work.compare_exchange_weak(word, word + taken as u64, AcqRel, Acquire) {
                Ok(_) => {
                    self.taken += taken;
                    return Some(start..start + taken);
                }
                Err(now) => word = now,
            }
        }
    }
}

impl Drop for Chunks<'_> {
    fn drop(&mut self) {
        // panic이 난 조각은 끝난 것이 아니다. 프로세스는 `execute`에서 끝난다.
        if !thread::panicking() {
            self.finish();
        }
    }
}

/// 여러 스레드가 서로 다른 부분을 나눠 쓰는 배열.
#[derive(Clone, Copy)]
pub struct Shared<'a, T> {
    ptr: *mut T,
    len: usize,
    life: PhantomData<&'a mut [T]>,
}

// SAFETY: 부분을 꺼내는 함수가 unsafe이고, 부르는 쪽이 겹치지 않게 나눈다.
unsafe impl<T: Send> Send for Shared<'_, T> {}
// SAFETY: 위와 같다.
unsafe impl<T: Send> Sync for Shared<'_, T> {}

impl<'a, T> Shared<'a, T> {
    pub fn new(data: &'a mut [T]) -> Self {
        Self { ptr: data.as_mut_ptr(), len: data.len(), life: PhantomData }
    }

    /// 읽기만 할 배열. [`get_mut`](Self::get_mut)을 부르면 안 된다.
    pub fn read_only(data: &'a [T]) -> Self {
        Self { ptr: data.as_ptr().cast_mut(), len: data.len(), life: PhantomData }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 배열의 한 부분.
    ///
    /// # Safety
    /// 나눈 부분과 원래 배열을 함께 쓸 때도 [`get`](Self::get)과 [`get_mut`](Self::get_mut)의 조건을 지켜야 한다.
    pub unsafe fn part(&self, range: Range<usize>) -> Self {
        assert!(range.start <= range.end && range.end <= self.len);
        // SAFETY: 범위는 배열 안이다.
        Self { ptr: unsafe { self.ptr.add(range.start) }, len: range.len(), life: PhantomData }
    }

    /// `index`부터 `len`개를 커널에 넘길 포인터. 범위가 배열 안인지 확인한다.
    pub(super) fn at(&self, index: usize, len: usize) -> *mut T {
        assert!(index <= self.len && len <= self.len - index);
        self.ptr.wrapping_add(index)
    }

    /// # Safety
    /// 돌려받은 슬라이스를 쓰는 동안 이 범위에 쓰는 스레드가 없어야 한다. [`Worker::chunks`]로 받은 조각 안에서 만들고 그 안에서만
    /// 쓴다. 조각 밖에서는 다른 스레드가 다음 단계로 넘어가 같은 배열에 쓰고 있을 수 있다.
    pub unsafe fn get(&self, range: Range<usize>) -> &'a [T] {
        assert!(range.start <= range.end && range.end <= self.len);
        // SAFETY: 범위는 배열 안이고, 겹치지 않는 것은 부르는 쪽이 지킨다.
        unsafe { std::slice::from_raw_parts(self.ptr.add(range.start), range.len()) }
    }

    /// # Safety
    /// 돌려받은 슬라이스를 쓰는 동안 이 범위를 읽거나 쓰는 다른 스레드가 없어야 하고, [`get`](Self::get)과 같은 곳에서만 쓴다.
    /// [`read_only`](Self::read_only)로 만든 배열이 아니어야 한다.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn get_mut(&self, range: Range<usize>) -> &'a mut [T] {
        assert!(range.start <= range.end && range.end <= self.len);
        // SAFETY: 범위는 배열 안이고, 겹치지 않는 것은 부르는 쪽이 지킨다.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.add(range.start), range.len()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chunk_runs_once_in_each_phase() {
        for threads in [1, 3, 8] {
            let mut pool = Pool::new(threads);
            let mut data = vec![0u32; 1000];
            for _ in 0..50 {
                let shared = Shared::new(&mut data);
                pool.run(&|worker| {
                    for _ in 0..4 {
                        for range in worker.chunks(1000, 7) {
                            // SAFETY: 조각은 서로 겹치지 않는다.
                            unsafe { shared.get_mut(range) }.iter_mut().for_each(|value| *value += 1);
                        }
                        worker.barrier();
                    }
                });
            }
            assert!(data.iter().all(|&value| value == 200));
        }
    }

    #[test]
    fn a_phase_does_not_start_before_the_last_one_is_finished() {
        let mut pool = Pool::new(8);
        let mut random = crate::kernels::vec::tests::Random(1);
        for _ in 0..200 {
            let total = 1 + random.next() as usize % 60;
            let slow = random.next() as usize % total;
            let mut data = vec![0u32; total];
            let shared = Shared::new(&mut data);
            pool.run(&|worker| {
                for phase in 0..6 {
                    for index in worker.chunks(total, 1).flatten() {
                        if index == slow {
                            thread::sleep(PATIENCE * phase);
                        }
                        // SAFETY: 앞 단계가 모두 끝났으면 쓰는 스레드가 없다.
                        let before = unsafe { shared.get(index..index + 1) }[0];
                        assert_eq!(before, phase);
                        // SAFETY: 조각은 서로 겹치지 않는다.
                        let value = unsafe { shared.get_mut(index..index + 1) };
                        value[0] = phase + 1;
                    }
                    worker.barrier();
                    // 나눈 일이 없는 단계도 지나간다.
                    worker.barrier();
                }
            });
            assert!(data.iter().all(|&value| value == 6));
        }
    }

    #[test]
    fn a_late_thread_does_not_hold_the_others() {
        let mut pool = Pool::new(4);
        let (sum, finished) = (AtomicUsize::new(0), AtomicBool::new(false));
        pool.run(&|worker| {
            if worker.index != 0 {
                // 조각을 가져가지 않은 채 코어를 얻지 못한 스레드. 다른 스레드가 이것을 기다리면 끝나지 않는다.
                let start = Instant::now();
                while !finished.load(SeqCst) {
                    assert!(start.elapsed() < Duration::from_secs(60), "waited for a late thread");
                    thread::sleep(Duration::from_millis(1));
                }
            }
            for _ in 0..1000 {
                worker.chunks(16, 1).flatten().for_each(|index| _ = sum.fetch_add(index, Relaxed));
                worker.barrier();
            }
            if worker.index == 0 {
                finished.store(true, SeqCst);
            }
        });
        assert_eq!(sum.load(Relaxed), 120 * 1000);
    }

    #[test]
    fn threads_may_leave_early() {
        let mut pool = Pool::new(4);
        for _ in 0..500 {
            let (stopped, done) = (AtomicBool::new(false), AtomicUsize::new(0));
            pool.run(&|worker| {
                for phase in 0..10 {
                    worker.chunks(1, 1).for_each(|_| stopped.store(phase == 5, SeqCst));
                    worker.barrier();
                    if stopped.load(SeqCst) {
                        return;
                    }
                    worker.chunks(8, 1).for_each(|_| {
                        assert!(phase < 5);
                        done.fetch_add(1, Relaxed);
                    });
                    worker.barrier();
                }
            });
            // 멈추기 전의 일은 빠짐없이 한 번씩 했다.
            assert_eq!(done.load(Relaxed), 5 * 8);
        }
    }

    #[test]
    fn sleeping_threads_wake_up() {
        let mut pool = Pool::new(4);
        for round in 0..200 {
            // 잠들기 직전과 직후, 완전히 잠든 때를 섞는다.
            thread::sleep(SPIN / 4 * (round % 8));
            let sum = AtomicUsize::new(0);
            pool.run(&|worker| {
                worker.chunks(100, 3).flatten().for_each(|value| {
                    sum.fetch_add(value, Relaxed);
                });
            });
            assert_eq!(sum.load(Relaxed), 4950);
        }
    }
}
