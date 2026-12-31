//! 말하는 동안의 작은 창. 쓰던 앱의 입력을 빼앗지 않고, 스레드 하나에서 그린다.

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
    bubble::{Bubble, Press, Show},
    ipc::Level,
    paint::Colors,
};
use verbatim_engine::error;
use verbatim_win::{
    float::{self, Float, Mouse},
    process::Look,
};
use verbatim_win_screen::{Glass, family};

/// 화면의 아래에서 띄우는 거리(dp). 그림자를 그릴 자리를 뺀 값이다.
const LIFT: f32 = 20.0;

enum Note {
    Show(Show),
    Level(Level),
    Quit,
}

/// 작은 창에 보일 것을 넘기는 손잡이. 버리면 창이 닫힌다.
pub struct Pane {
    notes: Mutex<Sender<Note>>,
    window: Arc<AtomicIsize>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Pane {
    /// `pressed`는 창의 스레드에서 부르므로 다른 스레드에 넘기기만 한다.
    pub fn open(pressed: impl Fn(Press) + Send + 'static) -> Self {
        let (notes, told) = mpsc::channel();
        let window = Arc::new(AtomicIsize::new(0));
        let own = Arc::clone(&window);
        let thread = thread::Builder::new().name("verbatim-pane".into()).spawn(move || {
            // 창을 띄우지 못해도 받아쓰기는 된다.
            if let Err(e) = run(&told, &own, pressed) {
                error!("Verbatim", "the small window cannot be shown: {e}");
            }
            own.store(0, Ordering::Relaxed);
        });
        Self { notes: Mutex::new(notes), window, thread: thread.ok() }
    }

    pub fn show(&self, show: Show) {
        self.send(Note::Show(show));
    }

    pub fn hear(&self, level: Level) {
        self.send(Note::Level(level));
    }

    fn send(&self, note: Note) {
        _ = self.notes.lock().unwrap().send(note);
        float::wake(self.window.load(Ordering::Relaxed));
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.send(Note::Quit);
        self.thread.take().map(thread::JoinHandle::join);
    }
}

fn run(told: &Receiver<Note>, own: &AtomicIsize, pressed: impl Fn(Press)) -> windows::core::Result<()> {
    let float = Float::open()?;
    own.store(float.handle(), Ordering::Relaxed);
    let started = Instant::now();
    let (mut look, mut density) = (Look::read(), float.density());
    let mut glass = Glass::new(float.window(), family()?, density, look.text)?;
    let new = |look: &Look, density| {
        let colors = if look.dark { Colors::DARK } else { Colors::LIGHT };
        Bubble::new(colors, density, look.still)
    };
    let mut bubble = new(&look, density);
    let (mut shown, mut bounds, mut down) = (false, (0, 0), None);
    // 앞에서 기다리는 동안 온 것부터 본다.
    let mut wait = Some(Duration::ZERO);
    loop {
        float.wait(wait);
        let mut dirty = false;
        while let Ok(note) = told.try_recv() {
            let now = started.elapsed();
            match note {
                Note::Quit => return Ok(()),
                Note::Level(level) => bubble.hear(level, now),
                Note::Show(show) => {
                    if bubble.is_gone(now) && show != Show::Nothing {
                        // 사라져 있는 동안 모니터나 Windows의 설정이 바뀌었을 수 있다.
                        float.follow_front();
                        (look, density) = (Look::read(), float.density());
                        glass.rescale(density, look.text);
                        bubble = new(&look, density);
                    }
                    bubble.show(show, now, glass.fonts());
                }
            }
            dirty = true;
        }
        let now = started.elapsed();
        while let Some(mouse) = float.mouse() {
            let hit = |(x, y): (i32, i32)| bubble.hit(x as f32, y as f32, bounds);
            match mouse {
                Mouse::Down(at) => {
                    down = hit(at);
                    bubble.press(down, now);
                }
                Mouse::Up(at) => {
                    if let Some(press) = down.take().filter(|&press| hit(at) == Some(press)) {
                        pressed(press);
                    }
                    bubble.press(None, now);
                }
            }
            dirty = true;
        }
        if bubble.is_gone(now) {
            if shown {
                float.hide();
                shown = false;
            }
            wait = None;
            continue;
        }
        let due = bubble.wake().is_some_and(|wake| wake <= now);
        if dirty || due || !shown || bubble.moves(now) {
            // 보이는 동안에는 줄이지 않는다. 크기를 바꾼 뒤 다시 그리기까지 한 프레임이 잘려 보인다.
            let least = if shown { bounds } else { (0, 0) };
            let new = bubble.bounds(now);
            let new = (new.0.max(least.0), new.1.max(least.1));
            if new != bounds || !shown {
                float.place(new, (LIFT * density) as i32);
                bounds = new;
            }
            // 그래픽 장치를 잃었으면 한 번 더 부를 때 새로 연다.
            if glass.draw(bounds, |pen| bubble.draw(now, bounds, pen)).is_err() {
                glass.draw(bounds, |pen| bubble.draw(now, bounds, pen))?;
            }
            if !shown {
                float.show();
                shown = true;
            }
        }
        let now = started.elapsed();
        wait = match bubble.moves(now) {
            // `draw`가 다음 프레임까지 기다린다.
            true => Some(Duration::ZERO),
            false => bubble.wake().map(|wake| wake.saturating_sub(now)),
        };
    }
}
