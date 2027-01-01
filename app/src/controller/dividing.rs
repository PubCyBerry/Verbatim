//! 저장한 녹음에서 화자를 다시 나누기.
//!
//! 글은 그대로 두고 화자만 바꾼다. 음성 파일의 화자를 구하는 것과 같은 방법으로, 자르지 않은 녹음을 처음부터 끝까지 듣는다.

use std::{sync::atomic::Ordering, time::Instant};

use verbatim_core::{
    audio::samples_to_ms,
    catalog,
    import::{Importing, Step},
    ipc::Event,
    say,
};
use verbatim_engine::{
    diarizer::{Diarizer, Span},
    error,
    followup::Found,
    info,
};

use super::{Controller, again::Recorded, engine::millis, import::AFTER_SPEECH, spawn, writer::SPARE_MEMORY};
use crate::{
    platform,
    sound::{Ended, SoundSource, Step as Read},
};

/// 소리를 듣고 누가 말했는지 구하는 것. 시험에서는 모델 없이 순서만 본다.
pub(super) trait Ear {
    fn listen(&mut self, sound: &[f32]) -> Result<(), String>;
    fn speakers(&mut self, spans: &[Span]) -> Found;
}

impl Ear for Diarizer {
    fn listen(&mut self, sound: &[f32]) -> Result<(), String> {
        self.listen(sound)
    }

    fn speakers(&mut self, spans: &[Span]) -> Found {
        self.speakers(spans)
    }
}

/// 화자를 다 구하지 못한 까닭.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Halt {
    Stopped,
    Failed(&'static str),
}

impl Controller {
    /// 기록 `id`의 화자를 녹음에서 다시 구한다. 음성 파일을 받아쓰는 것과 한 번에 하나만 한다.
    pub(super) fn divide_again(&'static self, id: u64) {
        if self.importer.taken.swap(true, Ordering::SeqCst) {
            return self.view.notice(say::app::file_busy());
        }
        self.importer.stopped.store(false, Ordering::SeqCst);
        // 저절로 나누려고 기다리거나 쉬고 있었으면 그만둔다.
        self.redivider.drop(id);
        let source = {
            let records = self.records.lock().unwrap();
            records.tape(id).and_then(|path| Recorded::open(&path, records.tape_samples(id)).ok())
        };
        let Some(source) = source else {
            self.release_import();
            return self.view.notice(say::app::unread_tape());
        };
        let total_ms = source.length_ms().unwrap_or(0);
        let importing = Importing { record: id, step: Step::Writing, total_ms, dividing: true, ..Importing::default() };
        self.view.update(|s| s.importing = Some(importing));
        spawn("verbatim-divide", move || {
            let started = Instant::now();
            let heard = self.another_diarizer().map_err(Halt::Failed);
            match heard.and_then(|mut ear| self.listen_through(id, source, &mut ear)) {
                Ok(found) => {
                    info!("Verbatim", "divided again: audio={total_ms}ms wall={}ms", millis(started));
                    let people = self.put_speakers(id, &found);
                    self.release_import();
                    if let Some(people) = people {
                        self.view.answer(Event::Divided { record: id, people });
                    }
                }
                Err(Halt::Stopped) => {
                    self.release_import();
                    // 기록을 지워서 멈춘 것이면 화자를 말할 것이 없다.
                    if !self.segments_of(id).is_empty() {
                        self.view.notice(say::app::divide_stopped());
                    }
                }
                Err(Halt::Failed(why)) => {
                    self.release_import();
                    self.view.notice(why);
                }
            }
            self.redivide();
        });
    }

    /// 화자를 나누고 있는 기록을 지우면 그만 듣는다.
    pub(super) fn stop_dividing(&self, deleted: impl Fn(u64) -> bool) {
        let dividing = |file: &Importing| file.dividing && deleted(file.record);
        if self.view.read(|s| s.importing.as_ref().is_some_and(dividing)) {
            self.importer.stopped.store(true, Ordering::SeqCst);
        }
    }

    /// 녹음을 처음부터 끝까지 듣는다. 말하는 동안에는 쉬었다가 이어 듣고, 어디까지 들었는지 화면에 알린다.
    fn listen_through(&self, id: u64, source: impl SoundSource, ear: &mut dyn Ear) -> Result<Found, Halt> {
        let mut shown = Step::Writing;
        self.listen_to_all(id, source, ear, &mut |heard| {
            let done_ms = samples_to_ms(heard);
            // 진행은 1%마다만 알린다.
            self.view.update(|s| {
                if let Some(file) = &mut s.importing {
                    let next = Importing { done_ms, ..file.clone() };
                    if next.percent() != file.percent() {
                        *file = next;
                    }
                }
            });
            loop {
                if self.importer.stopped.load(Ordering::SeqCst) {
                    return Err(Halt::Stopped);
                }
                let step = if self.may_divide() { Step::Writing } else { Step::Resting };
                if std::mem::replace(&mut shown, step) != step {
                    self.show_import(step);
                }
                if step == Step::Writing {
                    return Ok(());
                }
                self.await_change(super::import::GLANCE);
            }
        })
    }

    /// 녹음을 처음부터 끝까지 듣고 기록 `id`의 구간마다 누가 말했는지 구한다. 소리를 읽기 전마다 지금까지 들은 샘플의 수로 `wait`를
    /// 부른다. 쉬어야 하면 그 안에서 기다리고, 그만두려면 까닭을 돌려준다.
    pub(super) fn listen_to_all(
        &self,
        id: u64,
        mut source: impl SoundSource,
        ear: &mut dyn Ear,
        wait: &mut dyn FnMut(usize) -> Result<(), Halt>,
    ) -> Result<Found, Halt> {
        let (mut sound, mut heard) = (Vec::new(), 0);
        loop {
            wait(heard)?;
            sound.clear();
            let step = source.read(&mut sound);
            heard += sound.len();
            ear.listen(&sound).map_err(|e| {
                error!("Verbatim", "{e}");
                Halt::Failed(say::app::divide_failed())
            })?;
            match step {
                Read::More => {}
                Read::Done(Ended::Whole) => break,
                Read::Done(_) => return Err(Halt::Failed(say::app::tape_cut())),
            }
        }
        // 듣는 동안 이어 말한 구간은 들은 녹음에 없다.
        let end = samples_to_ms(heard);
        let spans: Vec<Span> = self
            .segments_of(id)
            .into_iter()
            .filter_map(|segment| Some((segment.id, segment.at_ms?, segment.audio_ms)))
            .filter(|&(_, at, length)| at + length <= end)
            .collect();
        Ok(ear.speakers(&spans))
    }

    /// 지금 들어도 되는지 여부. 말하는 글과 언어 모델이 먼저다.
    pub(super) fn may_divide(&self) -> bool {
        let spoke = *self.released.lock().unwrap();
        spoke.is_none_or(|at| at.elapsed() >= AFTER_SPEECH)
            && !self.is_dictating()
            && !self.is_comparing()
            && !self.writer.busy()
    }

    /// 화자를 따로 기억하는 화자 구분 모델. 열려 있으면 가중치를 함께 쓰고, 화자 구분을 꺼 두었으면 새로 연다.
    pub(super) fn another_diarizer(&self) -> Result<Diarizer, &'static str> {
        if platform::available_memory() < SPARE_MEMORY {
            return Err(say::app::divide_low_memory());
        }
        let threads = (self.view.settings().threads / 2).max(1);
        let weights = self.diarizer_weights.lock().unwrap().clone();
        let opened = match weights {
            Some(weights) => Ok(Diarizer::sharing(&weights, threads)),
            None => Diarizer::open(&self.files.path(catalog::DIARIZER), threads),
        };
        opened.map(Diarizer::listening).map_err(|e| {
            error!("Verbatim", "{e}");
            say::app::speakers_failed()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use verbatim_core::{
        audio::SAMPLE_RATE,
        ipc::Command,
        record::{Record, Source},
        speaker::SpeakerTurn,
        state::{Segment, SegmentState},
    };

    use super::*;
    use crate::controller::session::tests::{controller, start};

    const RECORD: u64 = 7;

    /// `left`초짜리 녹음을 1초씩 낸다.
    struct Seconds {
        left: usize,
        ended: Ended,
    }

    impl SoundSource for Seconds {
        fn length_ms(&self) -> Option<u64> {
            None
        }

        fn read(&mut self, out: &mut Vec<f32>) -> Read {
            out.resize(SAMPLE_RATE, 0.0);
            self.left -= 1;
            if self.left == 0 { Read::Done(self.ended) } else { Read::More }
        }
    }

    fn seconds(left: usize) -> Seconds {
        Seconds { left, ended: Ended::Whole }
    }

    /// 1초를 들을 때마다 `then`을 하고, 구간마다 차례로 다른 사람이라고 답한다.
    struct Counting<F> {
        heard: usize,
        then: F,
    }

    impl<F: FnMut(usize)> Ear for Counting<F> {
        fn listen(&mut self, _: &[f32]) -> Result<(), String> {
            self.heard += 1;
            (self.then)(self.heard);
            Ok(())
        }

        fn speakers(&mut self, spans: &[Span]) -> Found {
            let turn = |speaker, length: u64| SpeakerTurn { speaker, start_ms: 0, end_ms: length as i64 };
            (1..).zip(spans).map(|(speaker, &(id, _, length))| (id, vec![turn(speaker, length)])).collect()
        }
    }

    fn ear<F: FnMut(usize)>(then: F) -> Counting<F> {
        Counting { heard: 0, then }
    }

    /// 한 사람이 1초씩 세 번 말한 것으로 나온 기록을 저장하고, 그 화자를 나누는 중으로 둔다.
    fn dividing(controller: &Controller) {
        let segment = |id: i32| Segment {
            id,
            state: SegmentState::Done,
            text: format!("{id}번."),
            audio_ms: 1000,
            at_ms: Some(id as u64 * 1000),
            turns: vec![SpeakerTurn { speaker: 1, start_ms: 0, end_ms: 1000 }],
            ..Segment::default()
        };
        let record = Record { id: RECORD, segments: (0..3).map(segment).collect(), ..Record::default() };
        controller.records.lock().unwrap().save(&record).unwrap();
        let importing = Importing { record: RECORD, step: Step::Writing, dividing: true, ..Importing::default() };
        controller.view.update(|s| s.importing = Some(importing));
    }

    fn speakers(controller: &Controller) -> Vec<i32> {
        controller.segments_of(RECORD).iter().map(|segment| segment.turns[0].speaker).collect()
    }

    #[test]
    fn a_divided_record_goes_back_to_its_speakers() {
        let (controller, _dir) = controller();
        dividing(controller);
        let found = controller.listen_through(RECORD, seconds(3), &mut ear(|_| ())).unwrap();
        assert_eq!(controller.put_speakers(RECORD, &found), Some(Some((1, 3))));
        // 셋이 똑같이 겹치므로 누가 1번을 잇는지는 보지 않는다.
        let mut divided = speakers(controller);
        divided.sort_unstable();
        assert_eq!(divided, [1, 2, 3]);
        // 같은 답이면 바꾸지 않고, 되돌릴 것도 그대로다.
        assert_eq!(controller.put_speakers(RECORD, &found), Some(None));
        controller.act(Command::UndoDivide(RECORD));
        assert_eq!(speakers(controller), [1, 1, 1]);
    }

    #[test]
    fn only_what_was_heard_is_divided() {
        let (controller, _dir) = controller();
        dividing(controller);
        let found = controller.listen_through(RECORD, seconds(2), &mut ear(|_| ())).unwrap();
        assert_eq!(found.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [0, 1]);
        let cut = Seconds { left: 2, ended: Ended::Cut };
        let halted = controller.listen_through(RECORD, cut, &mut ear(|_| ()));
        assert_eq!(halted, Err(Halt::Failed("녹음을 끝까지 읽지 못했습니다")));
    }

    #[test]
    fn dividing_stops_when_it_is_told_to_or_its_record_is_deleted() {
        for deleted in [false, true] {
            let (controller, _dir) = controller();
            dividing(controller);
            let mut ear = ear(|heard| match (heard, deleted) {
                (2, true) => controller.act(Command::DeleteRecord(RECORD)),
                (2, false) => controller.stop_import(),
                _ => (),
            });
            assert_eq!(controller.listen_through(RECORD, seconds(9), &mut ear), Err(Halt::Stopped));
            assert_eq!(ear.heard, 2);
            let left: &[i32] = if deleted { &[] } else { &[1, 1, 1] };
            assert_eq!(speakers(controller), left);
        }
    }

    #[test]
    fn dividing_rests_while_someone_dictates() {
        let (controller, _dir) = controller();
        dividing(controller);
        let step = || controller.view.read(|s| s.importing.as_ref().unwrap().step);
        let mut ear = ear(|heard| {
            if heard == 2 {
                start(controller, false, Source::App, false, 100);
            }
        });
        thread::scope(|scope| {
            let listening = scope.spawn(|| controller.listen_through(RECORD, seconds(4), &mut ear));
            controller.view.wait(|s, _| s.importing.as_ref().unwrap().step == Step::Resting);
            thread::sleep(super::super::import::GLANCE);
            assert!(!listening.is_finished() && step() == Step::Resting);
            controller.view.update(|s| s.recording = false);
            controller.end();
            assert_eq!(listening.join().unwrap().unwrap().len(), 3);
        });
        assert_eq!((ear.heard, step()), (4, Step::Writing));
    }
}
