//! 기록을 고치는 유일한 길.
//!
//! 기록은 받아쓰는 동안과 저장을 마치기 전에는 메모리([`Dictation`](super::session::Dictation))에 있고, 그 뒤에는 파일에만 있다. 어디에 있는지는
//! [`Controller::read_record`]와 [`Controller::put_record`]만 본다. 고치는 쪽은 기록의 사본을 바꾸기만 한다.

use verbatim_core::{
    ipc::Event,
    record::{Keep, Record},
    say,
    state::{Segment, SegmentState},
};

use super::{Controller, session::Refining};

/// 기록을 고친 결과.
pub(super) enum Edited {
    /// 고치기 전과 뒤의 구간.
    Done { before: Vec<Segment>, after: Vec<Segment> },
    /// 고칠 것이 없다.
    Same,
    /// 기록이 없거나, 저장하지 못했거나, 아직 받아쓰고 있다.
    Failed,
}

/// 저장하지 못했을 때 알릴 것과 할 일. [`Controller::cannot_save`]에 넘긴다.
type Unsaved = (&'static str, &'static str);

enum Put {
    Done,
    /// 그사이에 기록이 바뀌었다.
    Stale,
    Failed,
}

impl Controller {
    /// 기록 `id`와, 아직 받아쓰고 있는지 여부. 지웠으면 `None`이다.
    pub(super) fn read_record(&self, id: u64) -> Option<(Record, bool)> {
        let open = self.sessions.lock().unwrap().find(id).map(|d| (d.record.clone(), d.busy()));
        open.or_else(|| Some((self.records.lock().unwrap().load(id)?, false)))
    }

    /// 기록 `id`를 `edit`로 고친다. 고칠 것이 없으면 `edit`가 false를 돌려준다.
    ///
    /// 고치는 데 오래 걸릴 수 있어 사본을 고친 뒤에 넣는다. 그사이에 기록이 바뀌었으면 바뀐 것으로 다시 하므로 `edit`를 여러 번 부를 수 있다.
    /// 횟수에 한도가 없으므로, 받아쓰는 기록도 고치는 것은 구간이 오는 간격보다 짧게 끝나야 한다.
    /// `finished`면 아직 받아쓰는 기록은 고치지 않고 알린다.
    pub(super) fn edit_record(
        &self,
        id: u64,
        finished: bool,
        unsaved: Unsaved,
        mut edit: impl FnMut(&mut Record) -> bool,
    ) -> Edited {
        loop {
            let Some((before, busy)) = self.read_record(id) else { return Edited::Failed };
            if finished && busy {
                self.view.notice_on_screen(say::app::press_later());
                return Edited::Failed;
            }
            let mut after = before.clone();
            if !edit(&mut after) {
                return Edited::Same;
            }
            match self.put_record(&before, &after, unsaved) {
                Put::Done => return Edited::Done { before: before.segments, after: after.segments },
                Put::Stale => {}
                Put::Failed => return Edited::Failed,
            }
        }
    }

    /// `before`에서 바뀌지 않았으면 `after`로 바꾼다.
    fn put_record(&self, before: &Record, after: &Record, (what, retry): Unsaved) -> Put {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        let live = sessions.is_live(before.id);
        let Some(dictation) = sessions.find_mut(before.id) else {
            let mut same = false;
            let written = self.records.lock().unwrap().edit(before.id, |record| {
                same = record == before;
                if same {
                    record.clone_from(after);
                }
            });
            drop(sessions);
            return match written {
                Ok(Some(record)) if same => {
                    self.view.answer(Event::Record(Box::new(record.for_screen())));
                    self.show_records();
                    Put::Done
                }
                Ok(Some(_)) => Put::Stale,
                // 그사이에 지웠다.
                Ok(None) => Put::Failed,
                Err(e) => {
                    self.cannot_save(what, retry, &e);
                    Put::Failed
                }
            };
        };
        if dictation.record != *before {
            return Put::Stale;
        }
        dictation.record.clone_from(after);
        dictation.changed = true;
        if matches!(dictation.refining, Refining::Running(_)) {
            // 다듬고 있는 사본에는 이 변경이 없다.
            dictation.refining = Refining::Needed;
        }
        let changed: Vec<&Segment> =
            after.segments.iter().zip(&before.segments).filter(|(new, old)| new != old).map(|(new, _)| new).collect();
        if dictation.saved && dictation.busy() && keep != Keep::Never {
            // 받아쓰는 도중에 앱이 종료되어도 고친 것이 남는다.
            let mut records = self.records.lock().unwrap();
            let written = changed.iter().try_for_each(|segment| records.append(after, segment));
            let written = written.and_then(|()| records.append_head(after));
            drop(records);
            written.unwrap_or_else(|e| self.warn(dictation, &e));
        }
        if !live {
            // 화면에는 목록에서 연 기록으로 보인다.
            let mut shown = after.clone();
            shown.segments.retain(|segment| segment.state == SegmentState::Done);
            self.view.answer(Event::Record(Box::new(shown.for_screen())));
        } else if after.segments.len() == before.segments.len() {
            for segment in changed {
                self.view.edit_segment(segment.id, |known| known.clone_from(segment));
            }
            let session = dictation.session();
            self.view.update(|s| s.session = Some(session));
        } else {
            self.show(&mut sessions, after.source);
        }
        self.finish(sessions);
        Put::Done
    }

    /// `edited`의 결과를 알려도 되는지 여부. 고쳤지만 저장하지 못했으면 그 알림을 덮지 않는다.
    pub(super) fn is_answered(&self, id: u64, edited: &Edited) -> bool {
        let unsaved = || self.sessions.lock().unwrap().find(id).is_some_and(|d| d.changed && d.warned);
        match edited {
            Edited::Done { .. } => !unsaved(),
            Edited::Same => true,
            Edited::Failed => false,
        }
    }
}

/// 구간을 그 자리의 것으로 바꾼다. 바꿀 것이 없으면 false.
pub(super) fn put_segments(record: &mut Record, changed: Vec<(usize, Segment)>) -> bool {
    let any = !changed.is_empty();
    changed.into_iter().for_each(|(index, segment)| record.segments[index] = segment);
    any
}

#[cfg(test)]
mod tests {
    use verbatim_core::{moves::Reach, record::Source, speaker::SpeakerTurn, state::Said};

    use super::{super::session::tests, *};

    /// 두 사람이 번갈아 말한 기록 하나를 화면에 둔 것과, 같은 기록이 파일에만 있는 것.
    fn twins() -> [(&'static Controller, tempfile::TempDir); 2] {
        let (open, kept) = (tests::controller(), tests::controller());
        tests::start(open.0, false, Source::App, true, 0);
        for id in 0..6 {
            open.0.start_segment(id, 0);
            open.0.edit(id, |segment| {
                let text = if id % 2 == 0 { "음 내일 회의해요." } else { "네 좋아요." };
                let turns = vec![SpeakerTurn { speaker: 1 + id % 2, start_ms: 0, end_ms: 4000 }];
                *segment = Segment {
                    state: SegmentState::Done,
                    text: text.to_owned(),
                    audio_ms: 4000,
                    turns,
                    ..segment.clone()
                };
                let said = Said { text: format!("어 {text}"), ..Said::default() };
                segment.said = Some(said);
            });
        }
        tests::stop(open.0);
        let record = open.0.saved_records().remove(0);
        kept.0.records.lock().unwrap().save(&record).unwrap();
        [open, kept]
    }

    /// 화면에 보이는 기록과 파일에만 있는 기록을 똑같이 고치면 결과가 같다.
    #[test]
    fn an_open_record_and_a_saved_one_change_alike() {
        let mut seed = 1_u64;
        let mut pick = |count: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % count
        };
        let mut changed = 0;
        for _ in 0..40 {
            let pair = twins();
            let id = pair[0].0.saved_records()[0].id;
            assert!(pair[0].0.sessions.lock().unwrap().find(id).is_some());
            assert!(pair[1].0.sessions.lock().unwrap().find(id).is_none());
            let mut log = Vec::new();
            for _ in 0..12 {
                let (kind, segment, speaker, flag) = (pick(9), pick(6) as i32, 1 + pick(2) as i32, pick(2) == 0);
                log.push((kind, segment, speaker, flag));
                let before = pair[1].0.read_record(id);
                for (controller, _) in &pair {
                    match kind {
                        0 => controller.name_speaker(id, speaker, if flag { "지수" } else { "" }),
                        1 => controller.mark_own(id, flag.then_some(speaker)),
                        2 => controller.move_speaker(id, |record| {
                            record.move_speaker(Some(speaker), Some(3 - speaker), Reach::Onward { segment, run: 0 })
                        }),
                        3 => controller.move_speaker(id, Record::undo_move),
                        4 => controller.use_said(id, segment, flag),
                        5 => controller.keep_apart(id, |apart| apart.push(vec![format!("{segment}"), "말".to_owned()])),
                        6 => controller.tidy(id),
                        7 => controller.undo_tidy(id),
                        _ => controller.fix_text(id, segment, 0..3, (if flag { "음" } else { "네" }, "그"), false),
                    }
                }
                let [open, kept] = [&pair[0].0, &pair[1].0].map(|c| c.records.lock().unwrap().load(id).unwrap());
                assert_eq!(open, kept, "{log:?}");
                let [open_usage, kept_usage] =
                    [&pair[0].0, &pair[1].0].map(|c| c.records.lock().unwrap().usage.clone());
                assert_eq!(open_usage, kept_usage, "{log:?}");
                changed += usize::from(before.unwrap().0 != kept);
                assert_eq!(pair[0].0.read_record(id).unwrap(), (kept, false), "{log:?}");
                assert_eq!(pair[0].0.view.segments(), open.segments, "{log:?}");
            }
        }
        assert!(changed > 100, "{changed}");
    }

    /// 고치는 사이에 기록이 바뀌었으면 바뀐 것 위에 다시 고친다.
    #[test]
    fn an_edit_is_done_again_when_the_record_changed_meanwhile() {
        for (controller, _dir) in twins() {
            let id = controller.records.lock().unwrap().summaries()[0].id;
            let mut times = 0;
            let edited = controller.edit_record(id, true, ("", ""), |record| {
                times += 1;
                if times == 1 {
                    controller.name_speaker(id, 1, "지수");
                }
                record.own = Some(2);
                true
            });
            assert!(matches!(edited, Edited::Done { .. }) && times == 2);
            let record = controller.records.lock().unwrap().load(id).unwrap();
            assert_eq!((record.own, record.names), (Some(2), vec![(1, "지수".to_owned())]));
        }
    }
}
