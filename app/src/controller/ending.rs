//! 앱에서 받아쓰는 동안 말이 없거나 이동하면 녹음을 끝낼지 묻고, 답이 없으면 일시정지한다. 언제 묻는지는 [`Watch`]가 정한다.
//!
//! 시간은 듣는 스레드가 소리를 받을 때마다 본다. 화면이 꺼져도 그 스레드는 멈추지 않는다.

use std::{
    sync::{
        MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use verbatim_core::{
    ending::{Action, Ending, Question, Watch},
    state::Unheard,
};
use verbatim_engine::info;

use super::{Controller, session::now};
use crate::platform::{self, Motion};

/// 끝났는지 보는 간격(ms).
const LOOK: u64 = 1_000;

/// 받아쓰고 있는 회의.
pub(super) struct Meeting {
    watch: Watch,
    /// 듣기 시작한 때. `started`는 같은 때의 epoch ms이다.
    since: Instant,
    started: u64,
    /// 마지막으로 본 때.
    looked: u64,
    /// 버리면 흔들림을 그만 잰다. 기기에 가속도계가 없으면 `None`.
    _motion: Option<Motion>,
}

impl Meeting {
    fn at(&self, moment: Instant) -> u64 {
        moment.saturating_duration_since(self.since).as_millis() as u64
    }
}

impl Controller {
    fn meeting(&self) -> MutexGuard<'_, Option<Meeting>> {
        self.meeting.lock().unwrap()
    }

    /// 앱에서 마이크로 받아쓰기 시작했다.
    pub(super) fn open_meeting(&'static self) {
        self.lapsed.store(false, Ordering::SeqCst);
        if self.view.settings().ending == Ending::Never {
            return;
        }
        self.close_meeting();
        let motion = platform::watch_motion(move |moment, shake| {
            if let Some(meeting) = &mut *self.meeting() {
                let at = meeting.at(moment);
                meeting.watch.shook(at, shake);
            }
        });
        info!("Verbatim", "watching for the end of the meeting, motion={}", motion.is_some());
        let (since, started) = (Instant::now(), now());
        *self.meeting() = Some(Meeting { watch: Watch::default(), since, started, looked: 0, _motion: motion });
    }

    /// 듣기를 마쳤다.
    pub(super) fn close_meeting(&self) {
        // 재는 스레드가 끝나기를 기다리므로 lock을 놓고 버린다.
        let meeting = self.meeting().take();
        drop(meeting);
        self.ask_end(None);
    }

    /// 받아쓴 글이 있는 구간이 `at`(epoch ms)에 끝났다.
    pub(super) fn talked_until(&self, at: u64) {
        if let Some(meeting) = &mut *self.meeting() {
            meeting.watch.talked(at.saturating_sub(meeting.started));
        }
    }

    /// 듣는 스레드가 소리를 받을 때마다 부른다. 답이 없으면 알림의 일시정지를 누른 것처럼 `stop`을 켠다.
    pub(super) fn look_for_end(&self, stop: &AtomicBool) {
        if !self.meeting().as_ref().is_some_and(|meeting| meeting.at(Instant::now()) >= meeting.looked + LOOK) {
            return;
        }
        // 글이 정해지기 전에는 말인지 알 수 없으므로, 말이 없었다고 보지 않는다.
        let talking = self.sessions.lock().unwrap().is_unwritten();
        let (action, started, question) = {
            let mut meeting = self.meeting();
            let Some(meeting) = &mut *meeting else { return };
            let now = meeting.at(Instant::now());
            (meeting.looked, meeting.watch.talking) = (now, talking);
            let (deaf, ending) = self.view.read(|s| (s.unheard, s.settings.ending));
            let deaf = matches!(deaf, Some(Unheard::Taken | Unheard::Blocked));
            if deaf {
                meeting.watch.cannot_hear(now);
            }
            let action = meeting.watch.look(now, ending);
            if let Action::Pause(reason) = action {
                // 바로 뒤에 "계속 녹음"이 오면 멈춘 것을 보고 이어서 듣는다. 그 사이에 끼어들지 못하게 lock을 잡고 한다.
                platform::pause_work(reason);
                self.lapsed.store(true, Ordering::SeqCst);
                stop.store(true, Ordering::Relaxed);
            }
            let question = meeting.watch.stops_at().map(|at| Question { stops_at: meeting.started + at });
            // 마이크가 막힌 동안에는 멈출 때가 계속 밀리므로 풀린 뒤에 고쳐 적는다. lock을 놓고 하면 그 사이에 답한 것을 다시 묻게 된다.
            if action == Action::Nothing && !deaf && question.is_some() {
                self.ask_end(question);
            }
            (action, meeting.started, question)
        };
        match action {
            Action::Nothing => {}
            Action::Ask { reason, at } => {
                info!("Verbatim", "the meeting seems to be over: {reason:?} at {}s", at / 1_000);
                self.mark_ended(Some(started + at));
                self.ask_end(question);
                platform::nudge();
            }
            Action::TakeBack => {
                self.mark_ended(None);
                self.ask_end(None);
            }
            Action::Pause(reason) => {
                info!("Verbatim", "nobody answered, so the dictation pauses");
                // 알림을 꺼 두었어도 앱을 열면 까닭을 안다.
                self.view.notice(reason.stopped());
            }
        }
    }

    /// 끝나지 않았다고 답했다. 답이 없어 막 멈췄으면 같은 기록에 이어서 받아쓴다.
    pub fn go_on(&'static self) {
        let asked = {
            let mut meeting = self.meeting();
            if self.lapsed.swap(false, Ordering::SeqCst) {
                drop(meeting);
                info!("Verbatim", "the answer came just after the pause, so the dictation resumes");
                return self.start_microphone(true);
            }
            let Some(meeting) = &mut *meeting else { return };
            let (asked, now) = (meeting.watch.is_asking(), meeting.at(Instant::now()));
            meeting.watch.go_on(now);
            asked
        };
        if asked {
            self.mark_ended(None);
            self.ask_end(None);
        }
    }

    fn ask_end(&self, asks: Option<Question>) {
        if self.view.read(|s| s.asks_end) != asks {
            self.view.update(|s| s.asks_end = asks);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use verbatim_core::{settings::Change, state::SegmentState};

    use super::*;
    use crate::controller::session::tests::{controller, start};
    use verbatim_core::record::Source;

    const MINUTE: Duration = Duration::from_secs(60);

    /// 5초 동안 말하고 `past`만큼 지났다.
    fn talk(controller: &'static Controller, past: Duration) {
        controller.open_meeting();
        say(controller, 0, Duration::from_secs(5), true);
        pass(controller, past);
    }

    /// 구간 하나를 `length` 동안 듣고 바로 받아썼다. 글이 되었으면 `spoke`다.
    fn say(controller: &'static Controller, id: i32, length: Duration, spoke: bool) {
        controller.start_segment(id, 0);
        pass(controller, length);
        controller.edit(id, |s| s.state = if spoke { SegmentState::Done } else { SegmentState::Empty });
        if spoke {
            controller.talked_until(moment(controller));
        }
    }

    /// 지금(epoch ms). 시험에서 지나간 것으로 한 시간도 센다.
    fn moment(controller: &Controller) -> u64 {
        let meeting = controller.meeting();
        let meeting = meeting.as_ref().unwrap();
        meeting.started + meeting.at(Instant::now())
    }

    fn pass(controller: &Controller, past: Duration) {
        controller.meeting().as_mut().unwrap().since -= past;
    }

    fn look(controller: &Controller) -> bool {
        let stop = AtomicBool::new(false);
        controller.look_for_end(&stop);
        stop.into_inner()
    }

    #[test]
    fn a_meeting_that_fell_quiet_is_asked_about_and_pauses() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        talk(controller, MINUTE);
        assert!(!look(controller) && controller.view.read(|s| s.asks_end.is_none()));
        pass(controller, MINUTE);
        assert!(!look(controller));
        // 끝난 것으로 본 때는 물은 때가 아니라 말이 끝난 때다.
        let (asks, ended) = controller.view.read(|s| (s.asks_end, s.session.clone().unwrap().ended));
        let asked_at = controller.meeting().as_ref().unwrap().started + 125_000;
        assert!((asked_at + 60_000..asked_at + 62_000).contains(&asks.unwrap().stops_at));
        let started = controller.meeting().as_ref().unwrap().started;
        assert!((started + 5_000..started + 6_000).contains(&ended.unwrap()), "{started} {ended:?}");
        // "계속 녹음"이라고 하면 표시를 지우고 한동안 묻지 않는다.
        controller.go_on();
        let told = || controller.view.read(|s| (s.asks_end, s.session.clone().unwrap().ended));
        assert_eq!(told(), (None, None));
        pass(controller, 9 * MINUTE);
        assert!(!look(controller) && told() == (None, None));
        pass(controller, MINUTE);
        assert!(!look(controller) && told().0.is_some());
        pass(controller, MINUTE);
        assert!(!controller.lapsed.load(Ordering::SeqCst));
        assert!(look(controller), "nobody answered");
        assert!(controller.lapsed.load(Ordering::SeqCst), "going on would resume it");
        controller.close_meeting();
        assert!(told().0.is_none() && told().1.is_some());
    }

    #[test]
    fn sounds_that_become_no_text_do_not_put_off_the_end() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        talk(controller, MINUTE);
        // 자판 소리가 1분 동안 이어졌다.
        (1..=6).for_each(|id| say(controller, id, Duration::from_secs(10), false));
        assert!(!look(controller) && controller.view.read(|s| s.asks_end.is_some()));
    }

    #[test]
    fn words_that_are_still_being_written_count_as_talk() {
        // 2분 가까이 조용하다가 20초 말했고, 글은 구간이 닫히고 2초 뒤에 나온다.
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        talk(controller, Duration::from_secs(110));
        controller.start_segment(1, 0);
        pass(controller, Duration::from_secs(20));
        controller.edit(1, |s| s.state = SegmentState::Queued);
        let end = moment(controller);
        let asks = || look(controller) || controller.view.read(|s| s.asks_end.is_some());
        pass(controller, Duration::from_secs(2));
        assert!(!asks());
        controller.talked_until(end);
        controller.edit(1, |s| s.state = SegmentState::Done);
        pass(controller, MINUTE);
        assert!(!asks());
        // 묻는 동안 말하기 시작해, 멈출 때를 지나서 말을 마쳤다.
        pass(controller, MINUTE);
        assert!(asks());
        pass(controller, Duration::from_secs(50));
        controller.start_segment(2, 0);
        pass(controller, Duration::from_secs(20));
        assert!(!look(controller));
        controller.edit(2, |s| s.state = SegmentState::Queued);
        pass(controller, Duration::from_secs(2));
        assert!(!look(controller));
        controller.talked_until(moment(controller));
        controller.edit(2, |s| s.state = SegmentState::Done);
        pass(controller, Duration::from_secs(2));
        assert!(!asks());
    }

    #[test]
    fn a_call_puts_off_the_time_it_stops() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        talk(controller, 2 * MINUTE);
        assert!(!look(controller));
        let stops_at = || controller.view.read(|s| s.asks_end).map(|question| question.stops_at);
        let first = stops_at().unwrap();
        controller.view.update(|s| s.unheard = Some(Unheard::Taken));
        pass(controller, 2 * MINUTE);
        assert!(!look(controller), "nobody can answer during a call");
        assert_eq!(stops_at(), Some(first));
        controller.view.update(|s| s.unheard = None);
        pass(controller, MINUTE / 2);
        assert!(!look(controller));
        let put_off = stops_at().unwrap() - first;
        assert!((120_000..122_000).contains(&put_off), "{put_off}");
        // 답하면 다시 묻지 않는다.
        controller.go_on();
        pass(controller, MINUTE);
        assert!(!look(controller) && stops_at().is_none());
    }

    #[test]
    fn the_setting_says_how_long_it_waits_or_turns_it_off() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.change([Change::Ending(Ending::FiveMinutes)]);
        // 말을 한 번도 하지 않았다.
        controller.open_meeting();
        pass(controller, 4 * MINUTE);
        assert!(!look(controller) && controller.view.read(|s| s.asks_end.is_none()));
        pass(controller, MINUTE);
        assert!(!look(controller) && controller.view.read(|s| s.asks_end.is_some()));
        // 묻는 동안 끄면 거둔다.
        controller.change([Change::Ending(Ending::Never)]);
        pass(controller, 2 * MINUTE);
        assert!(!look(controller) && controller.view.read(|s| s.asks_end.is_none()));
        controller.open_meeting();
        controller.close_meeting();
        controller.open_meeting();
        assert!(controller.meeting().is_none());
    }
}
