//! 굳지 않은 글을 다른 앱의 칸 위에 겹쳐 그리는 창. 누를 수 없고 입력을 빼앗지 않는다.
//!
//! 창은 화면의 폭만큼 넓고 줄 하나만큼 높다. 글이 굳어 시작하는 자리가 옮겨져도 창은 그대로이므로, 창을 옮기고 그리는 사이에 글이
//! 어긋나 보이지 않는다.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicIsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    flow::{Track, Way},
    paint::{Color, Letters},
    spring::FADE_IN,
};
use verbatim_engine::error;
use verbatim_win::float::{self, Float};
use verbatim_win_screen::{FieldFont, Glass, family};

/// 위아래로 넘치는 획이 잘리지 않게 더하는 높이(줄 높이에 대한 비율).
const SPARE: f32 = 0.3;

/// 그릴 글과 자리. 화면의 px이다.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub left: f32,
    pub baseline: f32,
    pub top: f32,
    pub bottom: f32,
    pub font: FieldFont,
    pub color: Color,
}

enum Note {
    Show(Option<Line>),
    Quit,
}

/// 겹친 창에 그릴 것을 넘기는 손잡이. 버리면 창이 닫힌다.
pub struct Ghost {
    notes: Mutex<Sender<Note>>,
    window: Arc<AtomicIsize>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Ghost {
    pub fn open() -> Self {
        let (notes, told) = mpsc::channel();
        let window = Arc::new(AtomicIsize::new(0));
        let own = Arc::clone(&window);
        let thread = thread::Builder::new().name("verbatim-ghost".into()).spawn(move || {
            if let Err(e) = run(&told, &own) {
                error!("Verbatim", "the text cannot be shown over the box: {e}");
            }
            own.store(0, Ordering::Relaxed);
        });
        Self { notes: Mutex::new(notes), window, thread: thread.ok() }
    }

    /// 창을 띄울 수 있는지 여부. 아니면 작은 창에 보여야 한다.
    pub fn works(&self) -> bool {
        self.window.load(Ordering::Relaxed) != 0
    }

    pub fn show(&self, line: Option<Line>) {
        self.send(Note::Show(line));
    }

    fn send(&self, note: Note) {
        _ = self.notes.lock().unwrap().send(note);
        float::wake(self.window.load(Ordering::Relaxed));
    }
}

impl Drop for Ghost {
    fn drop(&mut self) {
        self.send(Note::Quit);
        self.thread.take().map(thread::JoinHandle::join);
    }
}

fn run(told: &Receiver<Note>, own: &AtomicIsize) -> windows::core::Result<()> {
    let float = Float::through()?;
    let mut glass = Glass::new(float.window(), family()?, 1.0, 1.0)?;
    own.store(float.handle(), Ordering::Relaxed);
    let started = Instant::now();
    let mut line: Option<Line> = None;
    let (mut shown, mut rect, mut alpha) = (false, [0; 4], Track::rest(0.0));
    let mut wait = Some(Duration::ZERO);
    loop {
        float.wait(wait);
        let now = started.elapsed();
        let mut dirty = false;
        while let Ok(note) = told.try_recv() {
            match note {
                Note::Quit => return Ok(()),
                Note::Show(new) => {
                    dirty |= new != line;
                    line = new;
                }
            }
        }
        let Some(line) = &line else {
            // 굳은 글이 그 자리에 들어갔거나 커서가 옮겨졌다. 천천히 지우면 다른 글과 겹쳐 보인다.
            if shown {
                float.hide();
                shown = false;
            }
            wait = None;
            continue;
        };
        if dirty || !shown || now < alpha.end() {
            let spare = ((line.bottom - line.top) * SPARE).ceil();
            let (top, bottom) = ((line.top - spare) as i32, (line.bottom + spare) as i32);
            let new = float.strip(line.left as i32, top, bottom);
            if !shown || new != rect {
                // 다른 줄로 옮겼다. 앞의 그림이 새 자리에 보이지 않게 숨기고 옮긴다.
                if shown {
                    float.hide();
                }
                (shown, rect) = (false, new);
                float.put(rect);
                alpha = Track::new(0.0, 1.0, Way::Ease(FADE_IN), now);
            }
            let size = (rect[2] as u32, rect[3] as u32);
            let letters = Letters::from(line.text.as_str());
            let (left, baseline) = (line.left - rect[0] as f32, line.baseline - rect[1] as f32);
            let color = line.color.fade(alpha.at(now).at);
            let mut draw = || glass.draw(size, |pen| pen.field_text(&letters, left, baseline, &line.font, color));
            if draw().is_err() {
                draw()?;
            }
            if !shown {
                float.show();
                shown = true;
            }
        }
        wait = (started.elapsed() < alpha.end()).then_some(Duration::ZERO);
    }
}
