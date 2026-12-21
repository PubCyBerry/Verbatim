//! 작업을 넣은 순서대로 처리하는 스레드.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
};

pub struct Background<J> {
    jobs: Option<Sender<(u32, J)>>,
    /// 취소할 때마다 올라간다. 그 전에 넣은 작업은 실행하지 않고, 실행 중이던 작업의 결과는 전달하지 않는다.
    generation: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl<J: Send + 'static> Background<J> {
    /// `run`이 돌려준 결과를 `deliver`로 전달한다. 둘 다 새 스레드에서 부른다.
    pub fn new<R>(
        name: &str,
        mut run: impl FnMut(J) -> Option<R> + Send + 'static,
        deliver: impl Fn(R) + Send + 'static,
    ) -> Self {
        let (jobs, queue) = mpsc::channel::<(u32, J)>();
        let generation = Arc::new(AtomicU32::new(0));
        let current = generation.clone();
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                for (submitted, job) in queue {
                    let is_current = || submitted == current.load(Ordering::Acquire);
                    if is_current()
                        && let Some(result) = run(job)
                        && is_current()
                    {
                        deliver(result);
                    }
                }
            })
            .expect("a thread can be started");
        Self { jobs: Some(jobs), generation, thread: Some(thread) }
    }

    pub fn submit(&self, job: J) {
        let generation = self.generation.load(Ordering::Acquire);
        if let Some(jobs) = &self.jobs {
            // 스레드가 끝난 뒤라면 결과를 받을 곳도 없다.
            let _ = jobs.send((generation, job));
        }
    }

    pub fn cancel_all(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}

impl<J> Drop for Background<J> {
    /// 실행 중인 작업이 끝날 때까지 기다린다.
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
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
    fn jobs_run_in_order_until_they_are_cancelled() {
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

        // 2는 실행 중에, 3은 기다리는 중에 취소한다.
        background.submit(2);
        background.submit(3);
        assert_eq!(starts.recv(), Ok(2));
        background.cancel_all();
        background.submit(4);
        release.send(()).unwrap();
        assert_eq!(starts.recv(), Ok(4));
        release.send(()).unwrap();
        assert_eq!(results.recv(), Ok(40));

        drop(background);
        assert!(results.recv().is_err());
    }
}
