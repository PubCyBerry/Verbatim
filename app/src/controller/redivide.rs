//! 말을 마친 기록의 화자를 앱이 저절로 다시 나누기.
//!
//! 말하는 동안에는 짧은 구간마다 화자를 구하므로 한 사람이 둘로 나뉘기도 한다. 말을 마치면 녹음 전체를 다시 들어 고친다. 사용자가 시킨 것이
//! 아니므로 알림을 띄우지 않고, 말하거나 음성 키보드를 쓰거나 파일을 받아쓰면 비켜선다. 앱이 가려져 시스템이 멈추면 다시 열었을 때 이어 한다.
//!
//! 할 기록의 번호는 파일에 적어 둔다. 긴 녹음은 충전할 때까지 기다리고, 그사이에 앱이 끝날 수 있다.

use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::SAMPLE_RATE,
    catalog,
    divide::{Power, may_start},
    record::{Record, Source},
};
use verbatim_engine::{error, followup::Found, info};

use super::{
    Controller,
    again::Recorded,
    dividing::{Ear, Halt},
    engine::millis,
    import::GLANCE,
    spawn,
};
use crate::{
    platform,
    prefs::{read, write},
};

const FILE: &str = "redividing.json";

/// 한 기록에 이만큼 시작하고도 끝내지 못했으면 그만둔다. 앱이 끝난 까닭이 그 녹음일 수 있다.
const MOST_TRIES: u8 = 3;

/// 충전하거나 식기를 기다리는 동안 이 간격으로 본다.
const LOOK_EVERY: Duration = if cfg!(test) { Duration::from_millis(5) } else { Duration::from_secs(30) };

/// 이만큼(샘플) 들을 때마다 계속해도 되는지 본다. 모델은 30.4초마다 실행된다.
const CHECK_EVERY: usize = 30 * SAMPLE_RATE;

/// 기다리는 기록의 번호와 시작한 횟수. 먼저 말한 것이 앞이다.
type Waiting = Vec<(u64, u8)>;

pub(super) struct Redivider {
    path: PathBuf,
    waiting: Mutex<Waiting>,
    /// 나누는 스레드가 있는지 여부.
    running: AtomicBool,
    /// 그 스레드가 마지막으로 살펴본 뒤에 다시 불렸는지 여부. 끝나는 사이에 불린 것을 놓치지 않는다.
    asked: AtomicBool,
}

impl Redivider {
    pub(super) fn open(files: &Path) -> Self {
        let path = files.join(FILE);
        let waiting = if path.exists() { read(&path).unwrap_or_default() } else { Waiting::default() };
        Self { path, waiting: Mutex::new(waiting), running: AtomicBool::new(false), asked: AtomicBool::new(false) }
    }

    pub(super) fn is_broken(&self) -> bool {
        self.waiting.is_poisoned()
    }

    fn all(&self) -> Waiting {
        self.waiting.lock().unwrap().clone()
    }

    fn change(&self, change: impl FnOnce(&mut Waiting)) {
        let mut waiting = self.waiting.lock().unwrap();
        let before = waiting.clone();
        change(&mut waiting);
        if *waiting != before {
            // 적지 못하면 앱이 끝난 뒤에 이어 하지 못할 뿐이다.
            let _ = write(&self.path, &*waiting);
        }
    }

    /// 기록 `id`를 더 기다리지 않는다.
    pub(super) fn drop(&self, id: u64) {
        self.change(|waiting| waiting.retain(|(waits, _)| *waits != id));
    }

    fn waits(&self, id: u64) -> bool {
        self.waiting.lock().unwrap().iter().any(|(waits, _)| *waits == id)
    }

    /// 시작한 횟수를 하나 더한다.
    fn count(&self, id: u64) {
        self.change(|waiting| {
            let started = waiting.iter_mut().filter(|(waits, _)| *waits == id);
            started.for_each(|(_, tries)| *tries = tries.saturating_add(1));
        });
    }
}

/// 다음에 할 일.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// 이 기록을 나눈다.
    Divide(u64),
    /// 곧 끝날 일을 기다린다.
    Soon,
    /// 충전하거나 식기를 기다린다.
    Later,
    /// 할 것이 없거나, 지금 하는 일이 끝나면 다시 불린다.
    Rest,
}

impl Controller {
    /// 방금 녹음한 기록 `id`의 화자를 다시 나누기로 한다.
    pub(super) fn want_redivide(&self, id: u64) {
        if self.view.read(|s| s.settings.diarize) {
            self.redivider.change(|waiting| {
                waiting.retain(|(waits, _)| *waits != id);
                waiting.push((id, 0));
            });
        }
    }

    /// 기다리는 기록이 있으면 나누기 시작한다. 이미 하고 있으면 그대로 둔다.
    pub(super) fn redivide(&'static self) {
        if self.redivider.all().is_empty() || !self.autotests.is_idle() {
            return;
        }
        self.redivider.asked.store(true, Ordering::SeqCst);
        if self.redivider.running.swap(true, Ordering::SeqCst) {
            return;
        }
        spawn("verbatim-redivide", move || {
            loop {
                self.redivider.asked.store(false, Ordering::SeqCst);
                match self.next_redivide() {
                    Next::Divide(id) => {
                        let Ok(mut ear) = self.another_diarizer() else { break };
                        self.redivide_one(id, &mut ear, &power);
                    }
                    Next::Soon => self.await_change(GLANCE),
                    Next::Later if self.view.visible() => self.await_change(LOOK_EVERY),
                    Next::Later | Next::Rest => break,
                }
            }
            self.redivider.running.store(false, Ordering::SeqCst);
            if self.redivider.asked.load(Ordering::SeqCst) {
                self.redivide();
            }
        });
    }

    fn next_redivide(&self) -> Next {
        if !self.view.read(|s| s.settings.diarize) || !self.files.installed(catalog::DIARIZER) {
            return Next::Rest;
        }
        if self.gives_way() {
            return Next::Rest;
        }
        if !self.may_divide() {
            return Next::Soon;
        }
        self.next_waiting(power())
    }

    /// 기다리는 기록 가운데 지금 나눌 것. 나눌 수 없게 된 것은 차례에서 뺀다.
    fn next_waiting(&self, power: Power) -> Next {
        for (id, tries) in self.redivider.all() {
            let length_ms = self.records.lock().unwrap().tape_ms(id);
            if tries >= MOST_TRIES || length_ms == 0 || !self.suits_redivide(id) {
                self.redivider.drop(id);
            } else if may_start(length_ms, power) {
                return Next::Divide(id);
            }
        }
        if self.redivider.all().is_empty() { Next::Rest } else { Next::Later }
    }

    /// 끝나면 [`redivide`](Self::redivide)를 다시 부르는 일을 하고 있는지 여부. 말하거나, 음성 키보드를 열어 두었거나, 파일을 받아쓴다.
    fn gives_way(&self) -> bool {
        self.listening() || self.view.watches(Source::Keyboard) || self.importer.taken.load(Ordering::SeqCst)
    }

    /// 사용자가 그사이에 이름을 붙이거나 지웠으면 하지 않는다.
    fn suits_redivide(&self, id: u64) -> bool {
        self.record_of(id).is_some_and(|record| record.divides_by_itself())
    }

    /// 기록 `id`의 화자를 다시 나눈다. 끝내지 못하면 차례를 기다리는 것으로 남고, 시작한 횟수도 줄지 않는다.
    fn redivide_one(&self, id: u64, ear: &mut dyn Ear, power: &dyn Fn() -> Power) {
        let source = {
            let records = self.records.lock().unwrap();
            records.tape(id).and_then(|path| Recorded::open(&path, records.tape_samples(id)).ok())
        };
        let Some(source) = source else {
            return self.redivider.drop(id);
        };
        let tape_ms = || self.records.lock().unwrap().tape_ms(id);
        let (started, length_ms, mut check_at) = (Instant::now(), tape_ms(), 0);
        self.redivider.count(id);
        self.view.update(|s| s.redividing = Some(id));
        let found = self.listen_to_all(id, source, ear, &mut |heard| {
            loop {
                // 그사이에 사용자가 직접 다시 나누기 시작했다.
                if !self.redivider.waits(id) {
                    return Err(Halt::Stopped);
                }
                if self.gives_way() || !self.may_divide() {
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
                if !self.suits_redivide(id) {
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
        let ended = match &found {
            Ok(found) => {
                let changed = self.put_found(id, found);
                let wall_ms = millis(started);
                info!("Verbatim", "divided by itself: audio={length_ms}ms wall={wall_ms}ms changed={changed}");
                true
            }
            // 사용자의 잘못이 아니고 하던 일도 아니므로 알리지 않는다.
            Err(Halt::Failed(why)) => {
                error!("Verbatim", "could not divide {id} by itself: {why}");
                true
            }
            Err(Halt::Stopped) => false,
        };
        // 그사이에 이어 말해 녹음이 길어졌으면, 새로 넣은 차례에 처음부터 다시 한다.
        if ended && tape_ms() == length_ms {
            self.redivider.drop(id);
        }
        self.view.update(|s| s.redividing = None);
    }

    /// 기록 `id`에 이어서 말하고 있는지 여부.
    fn is_open_again(&self, id: u64) -> bool {
        self.view.read(|s| s.recording && s.session.as_ref().is_some_and(|session| session.record == id))
    }

    /// 구한 화자를 넣고, 바뀌었는지 돌려준다. 듣는 사이에 사용자가 이름을 붙이거나 화자를 고치거나 직접 다시 나눴으면 넣지 않는다.
    fn put_found(&self, id: u64, found: &Found) -> bool {
        let edit = |record: &mut Record| record.divide_by_itself(found.clone());
        self.redivider.waits(id) && self.edit_speakers(id, edit) == Some(true)
    }
}

fn power() -> Power {
    let battery = platform::battery_status();
    Power { plugged: battery.plugged, percent: battery.percent, heat: platform::thermal_status() }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs, thread};

    use verbatim_core::{
        audio::{encode_pcm, wav_header},
        divide::HOT,
        ipc::Command,
        speaker::SpeakerTurn,
        state::{Segment, SegmentState},
    };
    use verbatim_engine::diarizer::Span;

    use super::*;
    use crate::controller::session::tests::{controller, start};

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

    fn same<F: FnMut(usize)>(then: F) -> Same<F> {
        Same { heard: 0, then }
    }

    /// 말하는 동안 한 사람이 둘로 나뉜, 4초짜리 녹음이 있는 기록을 저장하고 차례를 기다리게 한다.
    fn wait_for(controller: &Controller) -> Record {
        let segment = |id: i32| Segment {
            id,
            state: SegmentState::Done,
            text: format!("{id}번."),
            audio_ms: 1000,
            at_ms: Some(id as u64 * 1000),
            turns: vec![SpeakerTurn { speaker: id % 2 + 1, start_ms: 0, end_ms: 1000 }],
            ..Segment::default()
        };
        let record = Record { id: RECORD, segments: (0..4).map(segment).collect(), ..Record::default() };
        let mut records = controller.records.lock().unwrap();
        let path = records.make_tape(RECORD).unwrap();
        let pcm = vec![0.0; 4 * SAMPLE_RATE];
        let mut bytes = wav_header(pcm.len() as u64).to_vec();
        encode_pcm(&pcm, &mut bytes);
        fs::write(path, bytes).unwrap();
        records.save(&record).unwrap();
        drop(records);
        controller.want_redivide(RECORD);
        record
    }

    fn load(controller: &Controller) -> Record {
        controller.records.lock().unwrap().load(RECORD).unwrap()
    }

    fn speakers(controller: &Controller) -> Vec<i32> {
        load(controller).segments.iter().map(|segment| segment.turns[0].speaker).collect()
    }

    #[test]
    fn a_split_person_becomes_one_without_a_word_and_can_be_put_back() {
        let (controller, dir) = controller();
        let before = wait_for(controller);
        assert!(dir.path().join("files").join(FILE).exists());
        let working = same(|_| {
            assert_eq!(controller.view.read(|s| s.redividing), Some(RECORD));
            // 알림을 띄우는 일로 세지 않는다.
            assert!(controller.view.work().idle());
        });
        controller.redivide_one(RECORD, &mut { working }, &full);
        assert_eq!((speakers(controller), controller.view.read(|s| s.redividing)), (vec![1; 4], None));
        assert!(controller.redivider.all().is_empty());
        let texts = |record: &Record| record.segments.iter().map(|s| s.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts(&load(controller)), texts(&before));
        controller.act(Command::UndoDivide(RECORD));
        assert_eq!(speakers(controller), [1, 2, 1, 2]);
        // 되돌린 기록은 이어 말해도 그대로 둔다. 파일에서 다시 읽어도 안다.
        controller.want_redivide(RECORD);
        assert!(load(controller).undivided && !controller.suits_redivide(RECORD));
    }

    #[test]
    fn what_the_user_named_in_the_meantime_is_left_alone() {
        let (controller, _dir) = controller();
        wait_for(controller);
        assert!(controller.suits_redivide(RECORD));
        let mut ear = same(|heard| {
            if heard == 2 {
                controller.name_speaker(RECORD, 2, "지은");
            }
        });
        controller.redivide_one(RECORD, &mut ear, &full);
        assert_eq!(speakers(controller), [1, 2, 1, 2]);
        assert!(controller.redivider.all().is_empty() && !controller.suits_redivide(RECORD));
    }

    #[test]
    fn a_hot_phone_waits_without_starting_over_but_an_unplugged_one_counts() {
        let (controller, _dir) = controller();
        wait_for(controller);
        let looks = Cell::new(0);
        let hot_at_first = || {
            looks.set(looks.get() + 1);
            Power { heat: if looks.get() <= 3 { HOT } else { 0 }, ..full() }
        };
        let mut ear = same(|_| {});
        controller.redivide_one(RECORD, &mut ear, &hot_at_first);
        assert_eq!((ear.heard, looks.get(), speakers(controller)), (4, 4, vec![1; 4]));

        controller.act(Command::DeleteRecord(RECORD));
        wait_for(controller);
        let low = || Power { plugged: false, percent: Some(1), heat: 0 };
        assert_eq!(controller.next_waiting(low()), Next::Later);
        for tries in 1..=MOST_TRIES {
            assert_eq!(controller.next_waiting(full()), Next::Divide(RECORD));
            controller.redivide_one(RECORD, &mut ear, &low);
            assert_eq!(controller.redivider.all(), [(RECORD, tries)]);
        }
        assert_eq!((ear.heard, controller.next_waiting(full())), (4, Next::Rest));
        assert!(controller.redivider.all().is_empty());
    }

    #[test]
    fn dividing_by_hand_stops_it_and_undoing_stays_undone() {
        let (controller, _dir) = controller();
        wait_for(controller);
        let mut ear = same(|heard| {
            if heard == 2 {
                // 손으로 나누기 시작하면 차례에서 빠진다.
                controller.redivider.drop(RECORD);
            }
        });
        controller.redivide_one(RECORD, &mut ear, &full);
        assert_eq!((ear.heard, speakers(controller)), (2, vec![1, 2, 1, 2]));
    }

    #[test]
    fn what_was_said_near_the_end_gets_its_own_turn() {
        let (controller, _dir) = controller();
        wait_for(controller);
        let mut ear = same(|heard| {
            if heard == 4 {
                // 끝날 즈음 1초를 이어 말했다.
                let path = controller.records.lock().unwrap().tape(RECORD).unwrap();
                let mut bytes = wav_header(5 * SAMPLE_RATE as u64).to_vec();
                encode_pcm(&vec![0.0; 5 * SAMPLE_RATE], &mut bytes);
                fs::write(path, bytes).unwrap();
                controller.want_redivide(RECORD);
            }
        });
        controller.redivide_one(RECORD, &mut ear, &full);
        assert_eq!(controller.redivider.all(), [(RECORD, 0)]);
    }

    #[test]
    fn it_steps_aside_while_someone_dictates_or_uses_the_keyboard() {
        let (controller, _dir) = controller();
        wait_for(controller);
        let mut ear = same(|heard| match heard {
            1 => drop(start(controller, false, Source::App, false, 100)),
            2 => controller.view.set_keyboard(Some(Box::new(|_| {}))),
            _ => (),
        });
        thread::scope(|scope| {
            let working = scope.spawn(|| controller.redivide_one(RECORD, &mut ear, &full));
            controller.view.wait(|s, _| s.recording);
            thread::sleep(GLANCE);
            assert!(!working.is_finished() && controller.gives_way());
            controller.view.update(|s| s.recording = false);
            controller.end();
            while !controller.view.watches(Source::Keyboard) {
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(GLANCE);
            assert!(!working.is_finished() && controller.gives_way());
            controller.view.set_keyboard(None);
            working.join().unwrap();
        });
        assert_eq!((ear.heard, speakers(controller)), (4, vec![1; 4]));
    }

    #[test]
    fn what_waits_is_remembered_and_given_up_after_a_few_tries() {
        let (controller, dir) = controller();
        wait_for(controller);
        let reopened = || Redivider::open(&dir.path().join("files")).all();
        for tries in 1..=MOST_TRIES {
            controller.redivider.count(RECORD);
            assert_eq!(reopened(), [(RECORD, tries)]);
        }
        // 다시 말하면 처음부터 센다.
        controller.want_redivide(RECORD);
        assert_eq!(reopened(), [(RECORD, 0)]);
        controller.act(Command::DeleteRecord(RECORD));
        assert!(!controller.suits_redivide(RECORD));
    }
}
