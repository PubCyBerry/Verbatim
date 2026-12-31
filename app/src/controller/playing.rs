//! 기록과 함께 둔 소리를 듣기.
//!
//! 소리를 여닫고 멈추는 일은 스레드 하나가 부탁받은 차례대로 한다. 화면은 [`State::playing`](verbatim_core::state::State::playing)으로 흐르는 자리를
//! 구하므로 상태는 시작, 멈춤, 끝에서만 바꾼다. 상태가 바뀔 때마다 화면이 글을 다시 나눈다.

use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::Duration,
};

use verbatim_core::{
    play::{Play, Playing},
    say,
    state::State,
};
use verbatim_engine::{error, info};

use super::{Controller, session::now};
use crate::platform::{Heard, Player};

/// 듣는 중에 자리를 물어보는 간격. 이어폰이 빠지면 이만큼은 스피커로 나온다.
const TICK: Duration = Duration::from_millis(100);

/// 화면이 구한 자리가 실제와 이보다 어긋나면 고친다(ms). 소리는 부탁한 뒤 조금 늦게 나오기 시작한다.
const DRIFT: u64 = 250;

/// 마이크를 켜기 전에 소리가 멈추기를 기다리는 가장 긴 시간. 파일을 여는 중이면 더 걸릴 수 있다.
const HUSH: Duration = Duration::from_millis(300);

pub(super) enum Ask {
    Play(Play),
    /// 앱이 가려졌다. 자리는 기억한다.
    Hidden,
    /// 마이크를 켠다. 멈춘 뒤에 답한다.
    Hush(Sender<()>),
    /// 기록을 지웠다. 듣던 소리가 없어졌으면 그만 듣는다.
    Deleted,
}

/// 열어 둔 소리.
struct Open {
    record: u64,
    path: PathBuf,
    player: Player,
    length_ms: u64,
    /// 멈춘 자리. 듣는 중이면 `None`.
    paused: Option<u64>,
}

impl Controller {
    /// 스레드가 없으면 앱이 끝나는 중이므로 버린다.
    pub(super) fn ask_player(&self, ask: Ask) {
        let _ = self.player.send(ask);
    }

    /// 마이크에 들어가지 않게 듣던 소리를 멈춘다. 받아쓰는 중이라고 적은 뒤에 부른다. 그래야 그 뒤에 온 부탁도 소리를 내지 않는다.
    pub(super) fn hush(&self) {
        let (done, hushed) = mpsc::channel();
        self.ask_player(Ask::Hush(done));
        let _ = hushed.recv_timeout(HUSH);
    }

    pub(super) fn run_player(&self, asks: Receiver<Ask>) {
        let mut open: Option<Open> = None;
        loop {
            let playing = open.as_ref().is_some_and(|open| open.paused.is_none());
            let ask = match playing {
                true => match asks.recv_timeout(TICK) {
                    Ok(ask) => Some(ask),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                false => match asks.recv() {
                    Ok(ask) => Some(ask),
                    Err(_) => return,
                },
            };
            let kept = match (ask, open.take()) {
                (Some(Ask::Play(Play::From { record, at_ms })), last) => {
                    // 두 소리가 겹치지 않게 앞의 것부터 닫는다.
                    drop(last);
                    self.open_tape(record).and_then(|open| match open {
                        Some(open) => self.sound(open, at_ms),
                        None => Ok(None),
                    })
                }
                (Some(Ask::Play(Play::Stop)), _) => Ok(None),
                (Some(Ask::Hush(done)), last) => {
                    drop(last);
                    self.show_playing(None);
                    let _ = done.send(());
                    Ok(None)
                }
                (_, None) => Ok(None),
                (Some(Ask::Play(Play::Resume)), Some(open)) => match open.paused {
                    Some(at_ms) => self.sound(open, at_ms),
                    None => Ok(Some(open)),
                },
                (Some(Ask::Play(Play::Pause) | Ask::Hidden), Some(open)) => self.pause(open),
                (Some(Ask::Deleted), Some(open)) => Ok(Some(open).filter(|open| open.path.exists())),
                (None, Some(open)) => self.watch(open),
            };
            open = kept.unwrap_or_else(|e| {
                error!("Verbatim", "playing: {e}");
                self.view.notice(say::app::play_failed());
                None
            });
            if open.is_none() {
                self.show_playing(None);
            }
        }
    }

    /// 기록 `record`의 소리를 연다. 듣지 않아야 할 때이거나 소리가 없으면 `None`이다.
    fn open_tape(&self, record: u64) -> Result<Option<Open>, String> {
        // 음성 파일을 받아쓰는 동안에는 푼 소리를 이 파일에 적고 있다.
        let writing = |s: &State| s.importing.as_ref().is_some_and(|file| file.record == record);
        if !self.may_play() || self.view.read(writing) {
            return Ok(None);
        }
        // 자른 뒷부분은 되돌릴 수 있는 동안 파일에 있지만 들려주지 않는다.
        let (path, kept) = {
            let records = self.records.lock().unwrap();
            (records.tape(record), records.load(record).map_or(u64::MAX, |record| record.tape_ms))
        };
        let Some(path) = path else {
            self.view.notice(say::app::no_sound());
            return Ok(None);
        };
        let player = Player::open(&path)?;
        let length_ms = player.length_ms()?.min(kept);
        Ok(Some(Open { record, path, player, length_ms, paused: Some(0) }))
    }

    /// 마이크가 켜져 있으면 소리가 말에 섞이고, 앱이 가려져 있으면 멈출 버튼이 없다. 듣기를 마친 것으로 보인 뒤에도 말끝을 녹음 파일에 적는
    /// 동안에는 그 파일을 열면 안 된다.
    fn may_play(&self) -> bool {
        let quiet = |s: &State| !s.recording && !s.taping && s.comparison.as_ref().is_none_or(|c| c.finished());
        self.view.visible() && self.view.read(quiet)
    }

    fn sound(&self, mut open: Open, at_ms: u64) -> Result<Option<Open>, String> {
        let at_ms = at_ms.min(open.length_ms);
        if !self.may_play() {
            return self.hold_place(open, at_ms);
        }
        if !open.player.play(at_ms)? {
            self.view.notice(say::app::in_call());
            return self.hold_place(open, at_ms);
        }
        // 소리의 내용은 로그에 적지 않는다.
        info!("Verbatim", "playing: from {at_ms} of {} ms", open.length_ms);
        open.paused = None;
        self.show_open(&open, at_ms);
        Ok(Some(open))
    }

    fn pause(&self, mut open: Open) -> Result<Option<Open>, String> {
        if open.paused.is_some() {
            return Ok(Some(open));
        }
        let at_ms = open.player.pause()?;
        self.hold_place(open, at_ms)
    }

    /// 멈춘 채로 둔다.
    fn hold_place(&self, mut open: Open, at_ms: u64) -> Result<Option<Open>, String> {
        open.paused = Some(at_ms);
        self.show_open(&open, at_ms);
        Ok(Some(open))
    }

    /// 듣는 중에 되풀이해 부른다.
    fn watch(&self, mut open: Open) -> Result<Option<Open>, String> {
        match open.player.now()? {
            Heard::Ended => Ok(None),
            Heard::Interrupted(_) => self.pause(open),
            Heard::At(at_ms) if at_ms >= open.length_ms => Ok(None),
            Heard::At(at_ms) => {
                let shown = self.view.read(|s| s.playing.map(|playing| playing.at(now())));
                if shown.is_none_or(|shown| shown.abs_diff(at_ms) > DRIFT) {
                    self.show_open(&open, at_ms);
                }
                Ok(Some(open))
            }
        }
    }

    fn show_open(&self, open: &Open, at_ms: u64) {
        let &Open { record, length_ms, paused, .. } = open;
        self.show_playing(Some(Playing { record, at_ms, since: paused.is_none().then(now), length_ms }));
    }

    fn show_playing(&self, playing: Option<Playing>) {
        if self.view.read(|s| s.playing != playing) {
            self.view.update(|s| s.playing = playing);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::mpsc, thread, time::Instant};

    use tempfile::{TempDir, tempdir};
    use verbatim_core::{
        audio::wav_header,
        import::Importing,
        ipc::{Command, Event},
    };

    use super::*;
    use crate::platform::Dirs;

    fn controller() -> (&'static Controller, TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let dirs = Dirs {
            files: folder("files"),
            external: folder("external"),
            models: folder("models"),
            native_libs: folder("libs"),
        };
        let controller = Controller::start(dirs, "1.0.0");
        controller.set_visible(true);
        controller.view.attach(Box::new(|_| {}));
        (controller, dir)
    }

    /// 길이가 `ms`인 녹음.
    fn tape(controller: &Controller, record: u64, ms: u64) {
        let path = controller.records.lock().unwrap().make_tape(record).unwrap();
        let samples = ms * 16;
        let mut wav = wav_header(samples).to_vec();
        wav.resize(wav.len() + samples as usize * 2, 0);
        fs::write(path, wav).unwrap();
    }

    fn until(what: &str, done: impl Fn(Option<Playing>) -> bool, controller: &Controller) -> Option<Playing> {
        let since = Instant::now();
        loop {
            let playing = controller.view.read(|s| s.playing);
            if done(playing) {
                return playing;
            }
            assert!(since.elapsed() < Duration::from_secs(60), "{what}: {playing:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn heard(playing: Option<Playing>) -> bool {
        playing.is_some_and(|playing| playing.since.is_some())
    }

    fn paused(playing: Option<Playing>) -> bool {
        playing.is_some_and(|playing| playing.since.is_none())
    }

    #[test]
    fn a_recording_is_heard_from_any_place_to_its_end() {
        let (controller, _dir) = controller();
        tape(controller, 7, 60_000);
        let ask = |play| controller.act(Command::Play(play));
        // 남은 소리가 짧아 상태를 읽는 사이에 끝날 수 있다. 바뀔 때마다 오는 것을 받는다.
        let (told, states) = mpsc::channel();
        controller.view.attach(Box::new(move |event| {
            if let Event::State(state) = event {
                let _ = told.send((state.playing, state.needs_screen()));
            }
        }));
        ask(Play::From { record: 7, at_ms: 59_300 });
        let next = |done: fn(Option<Playing>) -> bool| loop {
            let (playing, needs_screen) = states.recv_timeout(Duration::from_secs(60)).expect("it changes");
            if done(playing) {
                return (playing, needs_screen);
            }
        };
        let (playing, needs_screen) = next(heard);
        let playing = playing.unwrap();
        assert_eq!((playing.record, playing.at_ms, playing.length_ms), (7, 59_300, 60_000));
        assert!(needs_screen);
        next(|playing| playing.is_none());
        assert!(!controller.view.read(|s| s.needs_screen()));

        ask(Play::From { record: 7, at_ms: 1000 });
        until("it starts again", heard, controller);
        thread::sleep(Duration::from_millis(150));
        ask(Play::Pause);
        let at = until("it stops", paused, controller).unwrap().at_ms;
        assert!((1150..5000).contains(&at), "{at}");
        assert!(!controller.view.read(|s| s.needs_screen()));
        ask(Play::Resume);
        assert_eq!(until("it goes on", heard, controller).unwrap().at_ms, at);
        ask(Play::Stop);
        until("it is closed", |playing| playing.is_none(), controller);
        // 멈춰 둔 것이 없으면 이어 들을 것도 없다.
        ask(Play::Resume);
        ask(Play::From { record: 8, at_ms: 0 });
        thread::sleep(Duration::from_millis(50));
        assert_eq!(controller.view.read(|s| s.playing), None);
    }

    #[test]
    fn it_stops_when_the_app_is_hidden_and_does_not_start_there() {
        let (controller, _dir) = controller();
        tape(controller, 7, 60_000);
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        until("it starts", heard, controller);
        controller.set_visible(false);
        until("it stops", paused, controller);
        controller.act(Command::Play(Play::Resume));
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        until("it stays silent", |playing| playing.is_none(), controller);
    }

    #[test]
    fn nothing_is_heard_while_the_microphone_is_on() {
        let (controller, _dir) = controller();
        tape(controller, 7, 60_000);
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        until("it starts", heard, controller);
        controller.view.update(|s| s.recording = true);
        controller.hush();
        // 돌아왔으면 이미 멈춰 있다.
        assert_eq!(controller.view.read(|s| s.playing), None);
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        controller.hush();
        assert_eq!(controller.view.read(|s| s.playing), None);
        // 듣기를 마친 것으로 보인 뒤에도 말끝을 적고 있다.
        controller.view.update(|s| (s.recording, s.taping) = (false, true));
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        thread::sleep(Duration::from_millis(50));
        assert_eq!(controller.view.read(|s| s.playing), None);
        controller.view.update(|s| s.taping = false);
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        until("it starts again", heard, controller);
    }

    #[test]
    fn a_file_is_heard_after_it_is_written_down() {
        let (controller, _dir) = controller();
        [7, 8].into_iter().for_each(|record| tape(controller, record, 60_000));
        controller.view.update(|s| s.importing = Some(Importing { record: 7, ..Importing::default() }));
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        thread::sleep(Duration::from_millis(50));
        assert_eq!(controller.view.read(|s| s.playing), None);
        // 그동안 다른 기록은 들을 수 있다.
        controller.act(Command::Play(Play::From { record: 8, at_ms: 0 }));
        until("another one starts", heard, controller);
        controller.view.update(|s| s.importing = None);
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        until("it starts", |playing| playing.is_some_and(|playing| playing.record == 7), controller);
    }

    #[test]
    fn it_ends_with_its_record() {
        let (controller, _dir) = controller();
        for record in [7, 8] {
            tape(controller, record, 60_000);
        }
        controller.act(Command::Play(Play::From { record: 7, at_ms: 0 }));
        until("it starts", heard, controller);
        controller.act(Command::DeleteRecord(8));
        thread::sleep(Duration::from_millis(50));
        assert!(heard(controller.view.read(|s| s.playing)));
        controller.act(Command::DeleteRecord(7));
        until("it ends", |playing| playing.is_none(), controller);
    }
}
