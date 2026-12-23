//! 스레드 풀.
//!
//! 계산 하나가 수십 마이크로초라서 스레드를 재우고 깨우는 시간이 계산보다 길 수 있다. 계산 사이에는 잠들지 않고
//! 지켜보며 기다리고, 다음 일이 [`SPIN`] 동안 없으면 잠든다.

use std::{
    cell::UnsafeCell,
    marker::PhantomData,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::*},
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

type Job = *const (dyn Fn(&Worker) + Sync);

/// 여러 스레드가 자주 쓰는 값. 다른 값과 cache line을 함께 쓰면 관계없는 쓰기에도 서로 기다린다.
#[repr(align(128))]
#[derive(Default)]
struct Line<T>(T);

struct Inner {
    count: usize,
    /// 일의 번호. 바뀌면 `job`에 새 일이 있다.
    generation: Line<AtomicUsize>,
    job: UnsafeCell<Job>,
    asleep: Box<[AtomicBool]>,
    stop: AtomicBool,
    arrived: Line<AtomicUsize>,
    phase: Line<AtomicUsize>,
    /// 지금 단계에서 아직 나눠 주지 않은 첫 조각.
    next: Line<AtomicUsize>,
}

// SAFETY: `job`은 모든 스레드가 앞의 일을 끝낸 뒤에만 바뀌고, 다른 스레드는 `generation`이 바뀐 것을 본 뒤에만 읽는다.
unsafe impl Sync for Inner {}
// SAFETY: `job`이 가리키는 함수는 `Sync`이고 `Pool::run`이 끝날 때까지만 쓰인다.
unsafe impl Send for Inner {}

/// 부른 스레드를 포함해 정해진 수의 스레드로 함수를 실행한다.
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
        let nothing: &(dyn Fn(&Worker) + Sync) = &|_| {};
        let inner = Arc::new(Inner {
            count,
            generation: Line::default(),
            job: UnsafeCell::new(nothing),
            asleep: (0..count).map(|_| AtomicBool::new(false)).collect(),
            stop: AtomicBool::new(false),
            arrived: Line::default(),
            phase: Line::default(),
            next: Line::default(),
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

    /// 모든 스레드에서 `job`을 한 번씩 실행하고 모두 끝날 때까지 기다린다.
    ///
    /// `job`에서 panic이 나면 프로세스를 끝낸다. 그 스레드가 오지 않으면 나머지가 barrier에서 끝없이 기다린다.
    pub fn run(&mut self, job: &(dyn Fn(&Worker) + Sync)) {
        let inner = &*self.inner;
        // SAFETY: 수명만 지운다. 마지막 barrier를 지나면 job을 실행하는 스레드가 없으므로 job은 쓰이는 동안 살아 있다.
        let shared = unsafe { std::mem::transmute::<*const (dyn Fn(&Worker) + Sync + '_), Job>(job) };
        // SAFETY: 앞의 일은 마지막 barrier에서 끝났고, 다른 스레드는 아래에서 번호가 바뀐 뒤에 읽는다.
        unsafe { *inner.job.get() = shared };
        // 잠드는 스레드는 `asleep`을 쓴 뒤 번호를 읽고, 여기서는 번호를 쓴 뒤 `asleep`을 읽는다. 모두 SeqCst라서 적어도
        // 한쪽은 상대가 쓴 값을 본다.
        inner.generation.0.fetch_add(1, SeqCst);
        for (thread, asleep) in self.threads.iter().zip(&inner.asleep[1..]) {
            if asleep.load(SeqCst) {
                thread.thread().unpark();
            }
        }
        execute(inner, 0, job);
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.inner.stop.store(true, SeqCst);
        self.inner.generation.0.fetch_add(1, SeqCst);
        for thread in self.threads.drain(..) {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn execute(inner: &Inner, index: usize, job: &(dyn Fn(&Worker) + Sync)) {
    struct AbortOnPanic;
    impl Drop for AbortOnPanic {
        fn drop(&mut self) {
            if thread::panicking() {
                std::process::abort();
            }
        }
    }
    let _guard = AbortOnPanic;
    let worker = Worker { inner, index };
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
        // SAFETY: 번호가 바뀐 것을 보았으므로 `job`은 쓰기가 끝났고, `execute`의 barrier를 지날 때까지 살아 있다.
        execute(inner, index, unsafe { &**inner.job.get() });
    }
}

/// `seen` 다음 일이 올 때까지 기다리고 그 번호를 돌려준다.
fn wait_for_job(inner: &Inner, index: usize, seen: usize) -> usize {
    let generation = &inner.generation.0;
    let start = Instant::now();
    while start.elapsed() < SPIN {
        let now = watch(generation, seen);
        if now != seen {
            return now;
        }
    }
    let asleep = &inner.asleep[index];
    asleep.store(true, SeqCst);
    let now = loop {
        let now = generation.load(SeqCst);
        if now != seen {
            break now;
        }
        thread::park();
    };
    asleep.store(false, Relaxed);
    now
}

/// 값이 `old`에서 바뀌는지 잠깐 지켜보고 지금 값을 돌려준다.
fn watch(value: &AtomicUsize, old: usize) -> usize {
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
        let now: usize;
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
    pub index: usize,
}

impl Worker<'_> {
    pub fn count(&self) -> usize {
        self.inner.count
    }

    /// 모든 스레드가 여기에 올 때까지 기다린다. [`chunks`](Self::chunks)의 나누기도 처음으로 되돌린다.
    pub fn barrier(&self) {
        let inner = self.inner;
        if inner.count == 1 {
            inner.next.0.store(0, Relaxed);
            return;
        }
        let phase = inner.phase.0.load(Acquire);
        if inner.arrived.0.fetch_add(1, AcqRel) + 1 == inner.count {
            inner.arrived.0.store(0, Relaxed);
            inner.next.0.store(0, Relaxed);
            inner.phase.0.store(phase.wrapping_add(1), Release);
            return;
        }
        // 한 번 지켜볼 동안 오지 않은 스레드는 이 코어에서 차례를 기다리고 있을 수 있다. 운영체제는 깨운 스레드를 깨운 쪽의
        // 코어에 놓기도 한다. 양보하지 않으면 운영체제가 차례를 바꿀 때까지 몇 ms를 기다린다.
        while watch(&inner.phase.0, phase) == phase {
            thread::yield_now();
        }
    }

    /// `0..total`을 `step`씩 나눈 조각을 먼저 끝난 스레드가 더 가져간다. 코어마다 속도가 달라도 함께 끝난다.
    ///
    /// 한 단계(barrier와 barrier 사이)에서 한 번만 쓰고, 끝까지 돈 다음 [`barrier`](Self::barrier)를 부른다.
    pub fn chunks(&self, total: usize, step: usize) -> impl Iterator<Item = Range<usize>> {
        let next = &self.inner.next.0;
        std::iter::from_fn(move || {
            let start = next.fetch_add(step, Relaxed);
            (start < total).then(|| start..(start + step).min(total))
        })
    }

    /// `total`개를 [`chunks`](Self::chunks)로 나눌 때의 조각 크기. 느린 코어가 마지막 조각을 잡아도 오래 기다리지 않을
    /// 만큼 작고, 조각을 가져가는 비용이 드러나지 않을 만큼 크다.
    pub(super) fn step(&self, total: usize) -> usize {
        if self.count() == 1 { total.max(1) } else { (total / (self.count() * 8)).max(1) }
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
    /// 같은 단계에서 이 범위에 쓰는 스레드가 없어야 한다.
    pub unsafe fn get(&self, range: Range<usize>) -> &'a [T] {
        assert!(range.start <= range.end && range.end <= self.len);
        // SAFETY: 범위는 배열 안이고, 겹치지 않는 것은 부르는 쪽이 지킨다.
        unsafe { std::slice::from_raw_parts(self.ptr.add(range.start), range.len()) }
    }

    /// # Safety
    /// 같은 단계에서 이 범위를 읽거나 쓰는 다른 스레드가 없어야 한다.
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
