//! 말을 마친 기록의 화자를 앱이 저절로 다시 나누기.
//!
//! 말하는 동안에는 짧은 구간마다 화자를 구하므로 한 사람이 둘로 나뉘기도 한다. 말을 마치면 녹음 전체를 다시 들어 고친다. 할 일은 기록의
//! [`Record::owed`]에 있다. 사용자가 시킨 것이 아니므로 알림을 띄우지 않고, [`Turn`](super::turn::Turn)도 갖지 않는다. 사용자가 시킨 일이
//! 시작되면 그만두고 나중에 처음부터 한다.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::SAMPLE_RATE,
    catalog,
    divide::{Power, may_start},
    record::{Record, Source},
    say,
};
use verbatim_engine::{error, followup::Found, info};

use super::{
    Controller,
    again::Recorded,
    dividing::{Ear, Halt},
    editing::Edited,
    engine::millis,
    import::GLANCE,
    recognizing::{Due, Old, may_hear},
    spawn,
};
use crate::platform;

/// 한 기록을 나누다가 앱이 이만큼 끝났으면 그만둔다. 앱이 끝난 까닭이 그 녹음일 수 있다.
const MOST_TRIES: u8 = 3;

/// 충전하거나 식기를 기다리는 동안 이 간격으로 본다.
const LOOK_EVERY: Duration = if cfg!(test) { Duration::from_millis(5) } else { Duration::from_secs(30) };

/// 이만큼(샘플) 들을 때마다 계속해도 되는지 본다. 모델은 30.4초마다 실행된다.
const CHECK_EVERY: usize = 30 * SAMPLE_RATE;

/// 기다리는 기록 가운데 지금 할 것.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Divide(u64),
    /// 사용자가 이름을 붙인 화자의 목소리를 듣는다.
    Hear(Due),
    Old(Old),
    /// 말을 마치거나, 하던 일이 끝나거나, 충전하거나, 식기를 기다린다.
    Wait,
    Nothing,
}

impl Controller {
    /// 기다리는 기록이 있으면 나누기 시작한다. 이미 하고 있으면 그대로 둔다.
    pub(super) fn divide_owed(&'static self) {
        if !self.autotests.is_idle() || std::mem::replace(&mut *self.redividing.lock().unwrap(), true) {
            return;
        }
        spawn("verbatim-redivide", move || {
            // 저장하지 못한 것을 되풀이하지 않는다.
            let mut tried = HashSet::new();
            loop {
                // 할 것이 없음을 보고 끝내는 사이에 새로 생긴 것을 놓치지 않게, 잡은 채로 본다.
                let mut running = self.redividing.lock().unwrap();
                let next = match self.next_owed(power(), &tried) {
                    // 앱이 가려지면 시스템이 멈출 수 있다. 다시 보일 때 부른다.
                    Next::Wait if self.view.visible() => {
                        drop(running);
                        self.await_change(LOOK_EVERY);
                        continue;
                    }
                    Next::Wait | Next::Nothing => {
                        *running = false;
                        return;
                    }
                    next => next,
                };
                drop(running);
                match next {
                    Next::Hear(due) => self.hear_due(&due),
                    Next::Old(old) => {
                        if self.hear_old(old, &power) {
                            tried.insert(old.record());
                        }
                    }
                    Next::Divide(id) => match self.another_diarizer() {
                        Ok(ear) => self.divide_one_owed(id, ear, &power),
                        // 다시 해도 같을 수 있다. 하고 있는 것으로 남겨 두어, 앱을 다시 켤 때까지 시작하지 않는다.
                        Err(_) => return,
                    },
                    Next::Wait | Next::Nothing => {}
                }
            }
        });
    }

    fn next_owed(&self, power: Power, tried: &HashSet<u64>) -> Next {
        if !self.view.read(|s| s.settings.diarize) || !self.files.installed(catalog::DIARIZER) {
            return Next::Nothing;
        }
        if let Some(due) = self.next_due() {
            return if self.is_in_the_way() { Next::Wait } else { Next::Hear(due) };
        }
        match self.next_of(self.owing(), power) {
            Next::Nothing => match self.next_old(tried) {
                Some(old) if may_hear(power) && !self.is_in_the_way() => Next::Old(old),
                Some(_) => Next::Wait,
                None => Next::Nothing,
            },
            next => next,
        }
    }

    fn next_of(&self, owing: Vec<(u64, u8)>, power: Power) -> Next {
        // 말한 글이 다 확정되고 화자가 정해진 뒤에야 할 기록인지 안다.
        if !owing.is_empty() && self.is_in_the_way() {
            return Next::Wait;
        }
        let mut next = Next::Nothing;
        for (id, tries) in owing {
            let length_ms = self.records.lock().unwrap().tape_ms(id);
            if tries >= MOST_TRIES || length_ms == 0 || !self.suits_dividing(id) {
                self.owe(id, None);
            } else if may_start(length_ms, power) {
                return Next::Divide(id);
            } else {
                next = Next::Wait;
            }
        }
        next
    }

    /// 사용자가 하는 일이 있는지 여부. 말하거나, 음성 키보드를 열어 두었거나, 뒤에서 하는 일을 시켰거나, 앱을 업데이트하고 있다.
    pub(super) fn is_in_the_way(&self) -> bool {
        self.is_installing()
            || self.is_taken()
            || self.view.watches(Source::Keyboard)
            || self.is_dictating()
            || !self.may_work()
    }

    /// 사용자가 그사이에 이름을 붙이거나 지웠으면 하지 않는다.
    fn suits_dividing(&self, id: u64) -> bool {
        self.read_record(id).is_some_and(|(record, _)| record.owed.is_some() && record.divides_by_itself())
    }

    /// 기록 `id`의 화자를 다시 나눈다. 끝내지 못하면 기다리는 것으로 남는다.
    pub(super) fn divide_one_owed(&self, id: u64, mut ear: impl Ear, power: &dyn Fn() -> Power) {
        let source = {
            let records = self.records.lock().unwrap();
            records.tape(id).and_then(|path| Recorded::open(&path, records.tape_samples(id)).ok())
        };
        let tries = self.read_record(id).and_then(|(record, _)| record.owed);
        let (Some(source), Some(tries)) = (source, tries) else { return self.owe(id, None) };
        let tape_ms = || self.records.lock().unwrap().tape_ms(id);
        let (started, length_ms, mut check_at) = (Instant::now(), tape_ms(), 0);
        self.owe(id, Some(tries + 1));
        self.view.update(|s| s.redividing = Some(id));
        let found = self.listen_to_all(id, source, &mut ear, &mut |heard| {
            loop {
                if self.is_taken() {
                    // 모델을 더 여는 일이다. 들고 쉬면 메모리가 모자라므로 닫고, 나중에 처음부터 한다.
                    return Err(Halt::Stopped);
                }
                if self.is_in_the_way() {
                    // 같은 기록에 이어 말하면 녹음이 길어진다. 다 말한 뒤에 처음부터 한다.
                    if self.is_open_again(id) {
                        return Err(Halt::Stopped);
                    }
                    self.await_change(GLANCE);
                    continue;
                }
                if heard < check_at {
                    return Ok(());
                }
                if !self.suits_dividing(id) {
                    return Err(Halt::Stopped);
                }
                let power = power();
                if power.is_hot() {
                    // 이 계산이 데운 것일 수 있다. 처음부터 다시 하면 또 데워지므로, 들은 데까지 두고 식기를 기다린다.
                    self.await_change(LOOK_EVERY);
                    continue;
                }
                if !may_start(length_ms, power) {
                    return Err(Halt::Stopped);
                }
                check_at = heard + CHECK_EVERY;
                return Ok(());
            }
        });
        // 창이 닫히기를 오래 기다릴 수 있으므로 모델을 먼저 닫는다.
        drop(ear);
        let ended = match &found {
            Ok(found) => {
                let wall_ms = millis(started);
                let changed = self.put_found(id, found);
                info!("Verbatim", "divided by itself: audio={length_ms}ms wall={wall_ms}ms changed={changed}");
                true
            }
            // 사용자의 잘못이 아니고 하던 일도 아니므로 알리지 않는다.
            Err(Halt::Failed(why)) => {
                error!("Verbatim", "could not divide {id} by itself: {why}");
                true
            }
            Err(Halt::Stopped) => {
                // 사용자가 다른 일을 시켰거나 충전기를 뺀 것이지 잘못된 것이 아니다. 시작할 때 센 것을 되돌린다.
                self.owe(id, Some(tries));
                false
            }
        };
        // 그사이에 이어 말해 녹음이 길어졌으면 처음부터 다시 한다.
        if ended && tape_ms() == length_ms {
            self.owe(id, None);
        }
        self.view.update(|s| s.redividing = None);
    }

    /// 기록 `id`에 이어서 말하고 있는지 여부.
    fn is_open_again(&self, id: u64) -> bool {
        self.view.read(|s| s.recording && s.session.as_ref().is_some_and(|session| session.record == id))
    }

    /// 구한 화자를 넣고, 바뀌었는지 돌려준다. 듣는 사이에 사용자가 이름을 붙이거나 화자를 고치거나 직접 다시 나눴으면 넣지 않는다.
    fn put_found(&self, id: u64, found: &Found) -> bool {
        let voices = self.ears().and_then(|ears| {
            let (mut divided, _) = self.read_record(id)?;
            divided.divide_by_itself(found.clone());
            // 그사이에 말하기 시작하면 쉬었다가 이어 듣는다. 이 기록에 이어 말하면 다 말한 뒤에 처음부터 다시 나눈다.
            let go_on = || {
                while self.is_in_the_way() && !self.is_open_again(id) {
                    self.await_change(GLANCE);
                }
                !self.is_open_again(id)
            };
            let heard = self.hear_tape(&divided, &*ears, |_| true, &go_on).ok()?;
            Some((ears, divided, heard))
        });
        // 창을 연 채로 화자의 번호가 바뀌면, 거기에 적은 이름이 붙을 곳이 없어진다. 만지는 동안에는 누르려던 것이 움직인다.
        while self.view.is_busy() {
            self.await_change(GLANCE);
        }
        if let Some((ears, divided, heard)) = voices {
            return self.put_names(id, &divided, Some(found), &heard, &*ears);
        }
        let edit = |record: &mut Record| record.owed.is_some() && record.divide_by_itself(found.clone());
        let unsaved = (say::app::the_changed_speaker(), say::app::then_change());
        matches!(self.edit_record(id, false, unsaved, edit), Edited::Done { .. })
    }
}

fn power() -> Power {
    let battery = platform::battery_status();
    Power { plugged: battery.plugged, percent: battery.percent, heat: platform::thermal_status() }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs, path::Path, sync::Arc, thread};

    use tempfile::TempDir;
    use verbatim_core::{
        audio::{encode_pcm, wav_header},
        divide::HOT,
        ipc::Command,
        speaker::SpeakerTurn,
        state::{Segment, SegmentState},
    };
    use verbatim_engine::diarizer::Span;

    use super::*;
    use crate::{
        controller::session::tests::{controller, start},
        records::Records,
    };

    const RECORD: u64 = 7;

    fn full() -> Power {
        Power { plugged: true, percent: Some(100), heat: 0 }
    }

    /// 처음부터 끝까지 한 사람이라고 답한다. 1초를 들을 때마다 `then`을 한다.
    struct Same<F> {
        heard: usize,
        then: F,
    }

    impl<F: FnMut(usize)> Ear for Same<F> {
        fn listen(&mut self, _: &[f32]) -> Result<(), String> {
            self.heard += 1;
            (self.then)(self.heard);
            Ok(())
        }

        fn speakers(&mut self, spans: &[Span]) -> Found {
            let turn = |length: u64| SpeakerTurn { speaker: 1, start_ms: 0, end_ms: length as i64 };
            spans.iter().map(|&(id, _, length)| (id, vec![turn(length)])).collect()
        }
    }

    /// 다 들은 뒤에 몇 번 들었는지 보려고 빌려준다.
    impl<T: Ear> Ear for &mut T {
        fn listen(&mut self, sound: &[f32]) -> Result<(), String> {
            (**self).listen(sound)
        }

        fn speakers(&mut self, spans: &[Span]) -> Found {
            (**self).speakers(spans)
        }
    }

    fn same<F: FnMut(usize)>(then: F) -> Same<F> {
        Same { heard: 0, then }
    }

    fn write_tape(path: &Path, seconds: usize) {
        let mut bytes = wav_header((seconds * SAMPLE_RATE) as u64).to_vec();
        encode_pcm(&vec![0.0; seconds * SAMPLE_RATE], &mut bytes);
        fs::write(path, bytes).unwrap();
    }

    /// 말하는 동안 한 사람이 둘로 나뉜, 4초짜리 녹음이 있는 기록이 기다리고 있다.
    fn waiting() -> (&'static Controller, TempDir) {
        let (controller, dir) = controller();
        let segment = |id: i32| Segment {
            id,
            state: SegmentState::Done,
            text: format!("{id}번."),
            audio_ms: 1000,
            at_ms: Some(id as u64 * 1000),
            turns: vec![SpeakerTurn { speaker: id % 2 + 1, start_ms: 0, end_ms: 1000 }],
            ..Segment::default()
        };
        let segments = (0..4).map(segment).collect();
        let record = Record { id: RECORD, owed: Some(0), segments, ..Record::default() };
        let mut records = controller.records.lock().unwrap();
        write_tape(&records.make_tape(RECORD).unwrap(), 4);
        records.save(&record).unwrap();
        drop(records);
        (controller, dir)
    }

    fn load(controller: &Controller) -> Record {
        controller.records.lock().unwrap().load(RECORD).unwrap()
    }

    fn speakers(controller: &Controller) -> Vec<i32> {
        load(controller).segments.iter().map(|segment| segment.turns[0].speaker).collect()
    }

    fn next(controller: &Controller, power: Power) -> Next {
        controller.next_of(controller.owing(), power)
    }

    /// 설치가 끝나면 프로세스도 끝난다. 그사이에 나누기 시작하면 나누던 것을 잃는다.
    #[test]
    fn nothing_is_divided_while_the_app_is_installed() {
        let (controller, _dir) = waiting();
        let next = || controller.next_of(vec![(RECORD, 0)], full());
        assert!(matches!(next(), Next::Divide(RECORD)));
        // 다시 누르면 앞의 것이 끝나기 전에 둘이 될 수 있다.
        let (first, second) = (controller.hold_work(), controller.hold_work());
        drop(first);
        assert!(matches!(next(), Next::Wait));
        // 나누고 있으면 설치하지 않는다.
        assert!(!controller.would_lose_work());
        controller.view.update(|s| s.redividing = Some(RECORD));
        assert!(controller.would_lose_work());
        controller.view.update(|s| s.redividing = None);
        drop(second);
        assert!(matches!(next(), Next::Divide(RECORD)));
    }

    /// 앱이 꺼진 채 저절로 설치를 기다리는 사이에 앱을 열면, 그 뒤에 그만두어도 새 제어부의 일이 막히지 않는다.
    #[test]
    fn an_app_opened_while_it_is_installed_goes_on_working() {
        let before: Option<&'static Controller> = None;
        let held = before.map(Controller::hold_work);
        let (controller, _dir) = waiting();
        drop(held);
        assert!(!controller.is_installing());
        assert!(matches!(controller.next_of(vec![(RECORD, 0)], full()), Next::Divide(RECORD)));
        // 그 뒤에 사용자가 시킨 설치도 제대로 세고 푼다.
        let held = controller.hold_work();
        assert!(controller.is_installing());
        drop(held);
        assert!(!controller.is_installing());
    }

    #[test]
    fn a_split_person_becomes_one_without_a_word_and_can_be_put_back() {
        let (controller, _dir) = waiting();
        let before = load(controller);
        assert_eq!(next(controller, full()), Next::Divide(RECORD));
        let mut ear = same(|_| {
            assert_eq!(controller.view.read(|s| s.redividing), Some(RECORD));
            // 알림을 띄우는 일로 세지 않는다.
            assert!(controller.view.work().idle());
        });
        controller.divide_one_owed(RECORD, &mut ear, &full);
        assert_eq!((speakers(controller), controller.view.read(|s| s.redividing)), (vec![1; 4], None));
        assert_eq!((load(controller).owed, next(controller, full())), (None, Next::Nothing));
        let texts = |record: &Record| record.segments.iter().map(|s| s.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts(&load(controller)), texts(&before));
        controller.act(Command::UndoDivide(RECORD));
        assert_eq!(speakers(controller), [1, 2, 1, 2]);
        // 되돌린 기록은 이어 말해도 그대로 둔다.
        controller.records.lock().unwrap().edit(RECORD, |record| record.owed = Some(0)).unwrap();
        assert_eq!((next(controller, full()), load(controller).owed), (Next::Nothing, None));
    }

    #[test]
    fn what_the_user_did_in_the_meantime_is_left_alone() {
        for divides in [false, true] {
            let (controller, _dir) = waiting();
            let mut ear = same(|heard| match heard {
                2 if divides => controller.owe(RECORD, None),
                2 => controller.name_speaker(RECORD, 2, "지은"),
                _ => (),
            });
            controller.divide_one_owed(RECORD, &mut ear, &full);
            assert_eq!((speakers(controller), load(controller).owed), (vec![1, 2, 1, 2], None), "{divides}");
        }
    }

    #[test]
    fn a_name_typed_while_it_finishes_is_kept() {
        for named in [true, false] {
            let (controller, _dir) = waiting();
            controller.act(Command::Busy(true));
            let open = Arc::new(());
            let model = open.clone();
            let ear = same(move |_| assert_eq!(Arc::strong_count(&model), 2));
            let dividing = thread::spawn(move || controller.divide_one_owed(RECORD, ear, &full));
            // 창을 연 채 앱을 가려도 기다린다. 기다리는 동안에는 모델을 닫아 둔다.
            controller.set_visible(false);
            let started = Instant::now();
            while Arc::strong_count(&open) > 1 {
                assert!(started.elapsed() < Duration::from_secs(60), "the model is closed while it waits");
                thread::sleep(Duration::from_millis(2));
            }
            thread::sleep(Duration::from_millis(50));
            assert!(!dividing.is_finished() && speakers(controller) == [1, 2, 1, 2], "a window is open");
            if named {
                let name = "지은".to_owned();
                controller.act(Command::NameSpeaker { record: RECORD, speaker: 2, name });
            }
            controller.act(Command::Busy(false));
            dividing.join().unwrap();
            assert_eq!(speakers(controller), if named { vec![1, 2, 1, 2] } else { vec![1; 4] });
            assert_eq!(load(controller).names, if named { vec![(2, "지은".to_owned())] } else { vec![] });
        }
    }

    #[test]
    fn it_steps_aside_while_someone_dictates_or_uses_the_keyboard() {
        let (controller, _dir) = waiting();
        let mut ear = same(|heard| match heard {
            1 => drop(start(controller, false, Source::App, false, 100)),
            2 => controller.view.set_keyboard(Some(Box::new(|_| {}))),
            _ => (),
        });
        thread::scope(|scope| {
            let working = scope.spawn(|| controller.divide_one_owed(RECORD, &mut ear, &full));
            controller.view.wait(|s, _| s.recording);
            thread::sleep(GLANCE);
            assert!(!working.is_finished() && controller.is_in_the_way());
            controller.view.update(|s| s.recording = false);
            controller.end();
            while !controller.view.watches(Source::Keyboard) {
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(GLANCE);
            assert!(!working.is_finished() && controller.is_in_the_way());
            controller.view.set_keyboard(None);
            working.join().unwrap();
        });
        assert_eq!((ear.heard, speakers(controller)), (4, vec![1; 4]));
    }

    #[test]
    fn what_the_user_asks_for_stops_it_without_a_try() {
        let (controller, _dir) = waiting();
        let turn = Cell::new(None);
        let mut ear = same(|heard| {
            if heard == 2 {
                turn.set(controller.take_turn());
            }
        });
        controller.divide_one_owed(RECORD, &mut ear, &full);
        assert_eq!((ear.heard, load(controller).owed, next(controller, full())), (2, Some(0), Next::Wait));
        turn.take().unwrap().give_up();
        assert_eq!(next(controller, full()), Next::Divide(RECORD));
    }

    #[test]
    fn a_hot_phone_waits_without_starting_over_and_an_unplugged_one_tries_later() {
        let (controller, _dir) = waiting();
        let looks = Cell::new(0);
        let hot_at_first = || {
            looks.set(looks.get() + 1);
            Power { heat: if looks.get() <= 3 { HOT } else { 0 }, ..full() }
        };
        let mut ear = same(|_| {});
        controller.divide_one_owed(RECORD, &mut ear, &hot_at_first);
        assert_eq!((ear.heard, looks.get(), speakers(controller)), (4, 4, vec![1; 4]));

        let (controller, _dir) = waiting();
        let low = || Power { plugged: false, percent: Some(1), heat: 0 };
        assert_eq!(next(controller, low()), Next::Wait);
        for _ in 0..=MOST_TRIES {
            controller.divide_one_owed(RECORD, &mut ear, &low);
            assert_eq!((load(controller).owed, next(controller, full())), (Some(0), Next::Divide(RECORD)));
        }
        assert_eq!(ear.heard, 4, "it listens to nothing until it may");
    }

    #[test]
    fn a_record_that_ends_the_app_every_time_is_given_up() {
        for tries in 1..=MOST_TRIES {
            let (controller, dir) = waiting();
            controller.owe(RECORD, Some(tries - 1));
            // 듣는 동안 앱이 끝나면 이만큼 센 것이 파일에 남는다.
            let mut ear = same(|_| {
                let reopened = Records::open(&dir.path().join("files"));
                assert_eq!(reopened.owing().collect::<Vec<_>>(), [(RECORD, tries)]);
            });
            controller.divide_one_owed(RECORD, &mut ear, &full);
            assert_eq!(ear.heard, 4);
        }
        let (controller, _dir) = waiting();
        controller.owe(RECORD, Some(MOST_TRIES));
        assert_eq!((next(controller, full()), load(controller).owed), (Next::Nothing, None));
    }

    #[test]
    fn what_was_said_near_the_end_gets_its_own_turn() {
        let (controller, _dir) = waiting();
        let mut ear = same(|heard| {
            if heard == 4 {
                // 끝날 즈음 1초를 이어 말했다.
                write_tape(&controller.records.lock().unwrap().tape(RECORD).unwrap(), 5);
                controller.owe(RECORD, Some(0));
            }
        });
        controller.divide_one_owed(RECORD, &mut ear, &full);
        assert_eq!(load(controller).owed, Some(0));
    }
}
