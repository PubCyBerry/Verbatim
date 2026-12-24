//! 많은 글의 폭을 재는 스레드. UI 스레드에서 재면 그동안 화면이 멈춘다.

use std::{
    collections::HashSet,
    sync::{Mutex, OnceLock, mpsc},
    thread,
};

use jni::{JNIEnv, errors::Result as JniResult};
use verbatim_core::paint::{Face, Letters};
use verbatim_engine::error;
use verbatim_screen::Widths;

use super::{
    super::{app, describe},
    text::{Fonts, Likeness},
};

struct Job {
    number: u64,
    texts: Vec<(Letters, Face)>,
    likeness: Likeness,
}

/// 다 잰 것.
struct Done {
    number: u64,
    /// 잰 글꼴의 번호.
    generation: u32,
    /// 재지 못했으면 `None`.
    widths: Option<Vec<Widths>>,
}

static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());

/// UI 스레드가 맡긴 것 가운데 마지막 것. 앞의 것이 끝나기 전에 화면이 다시 배치되면 같은 글을 또 맡기므로 기억해 둔다.
#[derive(Default)]
pub struct Measuring {
    count: u64,
    waiting: Option<Waiting>,
}

struct Waiting {
    generation: u32,
    texts: HashSet<(Letters, Face)>,
}

impl Measuring {
    /// `fonts`로 재게 맡긴다. 이미 맡긴 글이면 아무것도 하지 않는다. 다 재면 UI 스레드를 깨운다.
    pub fn ask(&mut self, texts: Vec<(Letters, Face)>, fonts: &Fonts) {
        let likeness = fonts.likeness();
        let same = |waiting: &Waiting| {
            waiting.generation == likeness.generation && texts.iter().all(|text| waiting.texts.contains(text))
        };
        if self.waiting.as_ref().is_some_and(same) {
            return;
        }
        self.count += 1;
        self.waiting = Some(Waiting { generation: likeness.generation, texts: texts.iter().cloned().collect() });
        static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
        let jobs = JOBS.get_or_init(|| {
            let (sender, receiver) = mpsc::channel();
            let spawned = thread::Builder::new().name("verbatim-text".to_owned()).spawn(move || work(&receiver));
            spawned.expect("a thread can be started");
            sender
        });
        jobs.send(Job { number: self.count, texts, likeness }).expect("the thread runs until the process ends");
    }

    /// 다 잰 것 가운데 `fonts`로 잰 것. 재는 동안 글꼴이 바뀌었으면 버린다. 화면이 새 글꼴로 다시 맡긴다.
    pub fn take(&mut self, fonts: &Fonts) -> Vec<Vec<Widths>> {
        let done = std::mem::take(&mut *DONE.lock().unwrap());
        let mut measured = Vec::new();
        for Done { number, generation, widths } in done {
            if number == self.count {
                self.waiting = None;
            }
            measured.extend(widths.filter(|_| generation == fonts.likeness().generation));
        }
        measured
    }
}

fn work(jobs: &mpsc::Receiver<Job>) {
    let mut env = app().vm.attach_current_thread_permanently().expect("the VM is running");
    let mut fonts: Option<Fonts> = None;
    for Job { number, texts, likeness } in jobs {
        let generation = likeness.generation;
        let widths = measure(&mut env, &mut fonts, texts, likeness).inspect_err(|_| fonts = None);
        let widths = widths.map_err(|e| error!("Verbatim", "measure: {}", describe(&mut env, e))).ok();
        DONE.lock().unwrap().push(Done { number, generation, widths });
        super::wake();
    }
}

fn measure(
    env: &mut JNIEnv,
    fonts: &mut Option<Fonts>,
    texts: Vec<(Letters, Face)>,
    likeness: Likeness,
) -> JniResult<Vec<Widths>> {
    // Paint는 여러 스레드가 함께 쓸 수 없으므로 같은 글꼴을 따로 만든다.
    if fonts.as_ref().is_none_or(|fonts| fonts.likeness().generation != likeness.generation) {
        *fonts = Some(Fonts::like(env, likeness)?);
    }
    let fonts = fonts.as_mut().expect("it was just made");
    let measure = |(letters, face)| {
        let mut widths = Vec::new();
        fonts.widths(env, &letters, face, &mut widths)?;
        Ok(Widths { letters, face, widths })
    };
    let widths = texts.into_iter().map(measure).collect();
    fonts.drop_texts();
    widths
}
