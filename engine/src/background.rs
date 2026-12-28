//! 작업을 넣은 순서대로 처리하는 스레드.

use std::{
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
};

pub struct Background<J> {
    jobs: Option<Arc<Sender<J>>>,
    /// 닫는 중이면 남은 작업은 실행하지 않고, 실행 중이던 작업의 결과는 전달하지 않는다.
    closing: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl<J: Send + 'static> Background<J> {
    /// `run`이 돌려준 결과를 `deliver`로 전달한다. 둘 다 새 스레드에서 부른다.
    pub fn new<R>(
        name: &str,
        mut run: impl FnMut(J) -> Option<R> + Send + 'static,
        deliver: impl Fn(R) + Send + 'static,
    ) -> Self {
        let (jobs, queue) = mpsc::channel::<J>();
        let closing = Arc::new(AtomicBool::new(false));
        let closed = closing.clone();
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                for job in queue {
                    let open = || !closed.load(Ordering::Acquire);
                    if open()
                        && let Some(result) = run(job)
                        && open()
                    {
                        deliver(result);
                    }
                }
            })
            .expect("a thread can be started");
        Self { jobs: Some(Arc::new(jobs)), closing, thread: Some(thread) }
    }

    pub fn submit(&self, job: J) {
        if let Some(jobs) = &self.jobs {
            // 스레드가 끝난 뒤라면 결과를 받을 곳도 없다.
            let _ = jobs.send(job);
        }
    }

    pub fn handle(&self) -> Handle<J> {
        Handle(self.jobs.as_ref().map(Arc::downgrade).unwrap_or_default())
    }
}

/// [`Background`]를 갖고 있지 않은 곳에서 작업을 넣는 손잡이. 갖고 있어도 [`Background`]를 닫는 것을 막지 않는다.
pub struct Handle<J>(Weak<Sender<J>>);

impl<J> Handle<J> {
    /// 이미 닫았으면 false.
    pub fn submit(&self, job: J) -> bool {
        self.0.upgrade().is_some_and(|jobs| jobs.send(job).is_ok())
    }
}

impl<J> Drop for Background<J> {
    /// 실행 중인 작업이 끝날 때까지 기다린다.
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_does_not_keep_it_open() {
        let (deliver, results) = mpsc::channel();
        let background = Background::new("test", Some, move |r: i32| deliver.send(r).unwrap());
        let handle = background.handle();
        assert!(handle.submit(1));
        assert_eq!(results.recv(), Ok(1));
        drop(background);
        assert!(!handle.submit(2) && results.recv().is_err());
    }

    #[test]
    fn jobs_run_in_order_until_it_is_closed() {
        let (started, starts) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let (deliver, results) = mpsc::channel();
        let run = move |job: i32| {
            started.send(job).unwrap();
            gate.recv().ok()?;
            Some(job * 10)
        };
        let background = Background::new("test", run, move |r| deliver.send(r).unwrap());
        background.submit(1);
        assert_eq!(starts.recv(), Ok(1));
        release.send(()).unwrap();
        assert_eq!(results.recv(), Ok(10));

        // 2는 실행 중에, 3은 기다리는 중에 닫는다.
        background.submit(2);
        background.submit(3);
        assert_eq!(starts.recv(), Ok(2));
        let closed = background.closing.clone();
        let closing = thread::spawn(move || drop(background));
        while !closed.load(Ordering::Acquire) {
            thread::yield_now();
        }
        release.send(()).unwrap();
        closing.join().unwrap();
        assert!(starts.recv().is_err() && results.recv().is_err());
    }
}
