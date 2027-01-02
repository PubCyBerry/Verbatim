//! 이름을 붙인 사람의 목소리를 배우고, 다음에 말하면 알아보기.
//!
//! 말하는 동안에는 구간의 화자를 구할 때마다 그 소리에서 특징을 구해 [`Heard`]에 모으고, 아는 사람이면 이름을 보인다. 한 번 보인 이름은
//! 말하는 동안 바꾸지 않는다. 말을 마치면 이름을 한 번에 정해 기록에 적고 배운다. 화자를 다시 나눌 기록은 다시 나눈 뒤에 배운다.
//!
//! 특징을 구하는 모델([`Ears`])이 없으면 아무것도 하지 않는다. 화자는 번호로 보이고 지문도 쌓이지 않는다.

use std::{cell::RefCell, collections::HashSet, io, sync::Arc};

use verbatim_core::{
    audio::SAMPLE_RATE,
    divide::Power,
    ipc::Event,
    people::{By, Ears, Guess, Heard, Piece, alone, fresh_talk},
    record::{Keep, Record, Source},
    say,
    speaker::SpeakerTurn,
    state::Segment,
};
use verbatim_engine::{error, followup::Found, info};

use super::{Controller, again::Recorded, editing::Edited, session::Dictation};
use crate::records::set_name;

/// 녹음에서 배울 때 화자마다 이만큼(ms) 듣는다.
const ENOUGH: i64 = 120_000;

/// 크기(RMS)가 이보다 작은 소리에는 말이 없다. -60 dBFS다.
const SILENT: f32 = 0.001;

const SAMPLES_PER_MS: usize = SAMPLE_RATE / 1000;

/// 녹음을 다시 들어야 하는 일. 앱이 끝나면 잊는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Due {
    /// 음성 파일을 받아쓴 기록에서 아는 사람을 알아본다.
    Names(u64),
    /// 사용자가 이름을 붙였거나 고친 화자에서 배운다.
    Voice { record: u64, speaker: i32, name: String },
}

/// 충전하는 동안 하는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Old {
    /// 이름이 있는 지난 기록에서 처음으로 배운다.
    Learn(u64),
    /// 앞의 모델로 구한 지문을 다시 구한다.
    Renew { record: u64, talk: u64 },
}

impl Old {
    pub(super) fn record(self) -> u64 {
        match self {
            Self::Learn(record) | Self::Renew { record, .. } => record,
        }
    }
}

/// 녹음을 듣다가 그만뒀다.
pub(super) struct Stopped;

impl Controller {
    pub(super) fn ears(&self) -> Option<Arc<dyn Ears>> {
        self.ears.read().unwrap().clone()
    }

    pub(super) fn show_people(&self) {
        self.view.set_list(Event::People(self.voices.read(|people| people.known())));
    }

    /// 구간 `id`에서 혼자 말한 소리의 특징을 모으고, 아는 사람이면 이름을 보인다.
    pub(super) fn hear_voices(&self, id: i32, pcm: &[f32], ears: &dyn Ears) {
        let turns_of = |segments: &[Segment]| segments.iter().rfind(|s| s.id == id).map(|s| s.turns.clone());
        let turns = self.sessions.lock().unwrap().all().find_map(|d| turns_of(&d.record.segments));
        let Some(turns) = turns else { return };
        let hear = |turn: SpeakerTurn| {
            let end = (turn.end_ms as usize * SAMPLES_PER_MS).min(pcm.len());
            let sound = pcm.get(turn.start_ms as usize * SAMPLES_PER_MS..end)?;
            Some((turn.speaker, piece(ears, sound, turn)?))
        };
        let pieces: Vec<(i32, Piece)> = alone(&turns).into_iter().filter_map(hear).collect();
        let busy = self.view.is_busy();
        let mut sessions = self.sessions.lock().unwrap();
        // 듣는 사이에 사용자가 화자를 바꿨으면 누구의 소리인지 모른다.
        let same = |d: &&mut Dictation| turns_of(&d.record.segments).is_some_and(|now| now == turns);
        let Some(dictation) = sessions.all_mut().find(same) else { return };
        let before = dictation.heard.clone();
        pieces.into_iter().for_each(|(speaker, piece)| dictation.heard.add(speaker, piece));
        // 이름의 폭이 달라지면 누르려던 것이 움직인다.
        if busy {
            return;
        }
        let Dictation { record, heard, guessed, .. } = &*dictation;
        let kept = record.guessed_with(guessed);
        let found = self.voices.read(|people| record.recognize(&heard.due(&before), &kept, people, ears));
        if found.is_empty() {
            return;
        }
        dictation.guessed.extend(found.into_iter().map(|guess| (guess.speaker, guess.name)));
        let (record, session) = (dictation.record.id, dictation.session());
        if sessions.is_live(record) {
            self.view.update(|s| s.session = Some(session));
        }
    }

    /// 말을 마친 받아쓰기의 이름을 정하고 목소리에서 배운다. 마이크를 켤 때마다 한 번만 한다.
    pub(super) fn settle_people(&self, dictation: &mut Dictation, keep: Keep) {
        if std::mem::replace(&mut dictation.settled, true) || dictation.record.source != Source::App {
            return;
        }
        let learns = dictation.learns();
        let Dictation { record, heard, guessed, .. } = dictation;
        record.guessed = record.guessed_with(guessed);
        guessed.clear();
        let Some(ears) = self.ears() else {
            // 말하는 도중에 화자 구분을 껐다. 이 기록에서 배운 것이 없으면, 다시 켰을 때 지난 기록으로 배우게 한다.
            record.talk = record.talk.filter(|talk| self.voices.read(|people| people.has(*talk)));
            return;
        };
        let mut guesses = self.voices.read(|people| record.settle_guesses(heard, people, &*ears));
        // 곧 다시 나눌 기록은 나눈 뒤에 배운다. 남기지 않는 기록에서는 잘못 배운 것을 나중에 고칠 수 없다.
        if keep == Keep::Never || record.owed.is_some() && record.divides_by_itself() {
            guesses.clear();
        }
        if learns {
            self.learn(record, heard, &guesses, &*ears);
        }
    }

    /// 사용자가 붙인 이름과 아주 확실한 이름에서 배운다.
    fn learn(&self, record: &mut Record, heard: &Heard, guesses: &[Guess], ears: &dyn Ears) {
        let sure: Vec<&Guess> = guesses.iter().filter(|guess| guess.sure).collect();
        if record.names.is_empty() && sure.is_empty() {
            return;
        }
        let talk = *record.talk.get_or_insert_with(fresh_talk);
        let changed = self.voices.change(|people| {
            for (speaker, name) in &record.names {
                people.learn(talk, *speaker, name, heard.voice(*speaker, ears.model()));
            }
            for Guess { speaker, name, .. } in sure {
                people.name(talk, *speaker, name, By::App, heard.voice(*speaker, ears.model()));
            }
        });
        self.note_people(changed);
    }

    /// 지문을 바꾼 결과를 화면에 알린다. 저장하지 못했어도 사용자가 시킨 일은 되었으므로 로그만 남긴다.
    fn note_people<T: Default>(&self, changed: io::Result<T>) -> T {
        let changed = changed.unwrap_or_else(|e| {
            error!("Verbatim", "could not save the voices: {e}");
            T::default()
        });
        self.show_people();
        changed
    }

    pub(super) fn name_speaker(&'static self, id: u64, speaker: i32, name: &str) {
        let (ears, name) = (self.ears(), name.trim());
        let mut shown = false;
        if let Some(dictation) = self.sessions.lock().unwrap().find_mut(id) {
            shown = dictation.guessed.iter().any(|(known, _)| *known == speaker);
            dictation.guessed.retain(|(known, _)| *known != speaker);
        }
        let talk = RefCell::new(None);
        let unsaved = (say::app::the_speaker_name(), say::app::then_name());
        let edited = self.edit_record(id, false, unsaved, |record| {
            set_name(&mut record.names, speaker, name);
            // 사용자가 지우거나 고친 이름이 되살아나지 않는다.
            let guessed = shown || record.guessed.iter().any(|(known, _)| *known == speaker);
            record.guessed.retain(|(known, _)| *known != speaker);
            record.unguessed |= guessed && name.is_empty();
            if ears.is_some() && !name.is_empty() {
                record.talk.get_or_insert_with(fresh_talk);
            }
            *talk.borrow_mut() = record.talk;
            true
        });
        let Edited::Done { .. } = edited else { return };
        if !name.is_empty() {
            // 지운 사람의 이름이라도 사용자가 다시 붙였으면 배운다.
            self.note_people(self.voices.change(|people| people.welcome(name)));
        }
        let Some(talk) = talk.take() else { return };
        // 말하는 중이면 마친 뒤에 배운다. 도중에 앱이 끝난 녹음에서는 배우지 않는다.
        let voice = match self.sessions.lock().unwrap().find(id) {
            Some(dictation) if dictation.busy() || !dictation.learns() => return,
            Some(dictation) => ears.as_ref().and_then(|ears| dictation.heard.voice(speaker, ears.model())),
            None => None,
        };
        let learned = self.note_people(self.voices.change(|people| people.name(talk, speaker, name, By::User, voice)));
        if !learned && !name.is_empty() && ears.is_some() {
            self.owe_hearing(Due::Voice { record: id, speaker, name: name.to_owned() });
            self.divide_owed();
        }
    }

    /// 사용자가 기록 `id`의 화자를 바꿔 `before`가 `after`가 되었다. 배운 것도 따라 옮긴다.
    pub(super) fn follow_speakers(&'static self, id: u64, before: &Record, after: &Record) {
        let busy = self.sessions.lock().unwrap().find_mut(id).is_some_and(|dictation| {
            dictation.heard.follow(before, after);
            dictation.busy()
        });
        let Some(talk) = after.talk else { return };
        let again = self.note_people(self.voices.change(|people| people.follow(talk, before, after)));
        // 이어 말하는 중이면 마친 뒤에 이름이 있는 화자에서 모두 배운다.
        if busy || again.is_empty() || self.ears().is_none() {
            return;
        }
        for (speaker, name) in again {
            self.owe_hearing(Due::Voice { record: id, speaker, name });
        }
        self.divide_owed();
    }

    pub(super) fn rename_person(&self, old: &str, new: &str) {
        let renamed = self.voices.change(|people| people.rename(old, new));
        renamed.map(drop).unwrap_or_else(|e| self.cannot_save(say::app::the_speaker_name(), say::app::then_name(), &e));
        self.show_people();
    }

    pub(super) fn remove_person(&self, name: &str) {
        let removed = self.voices.remove(name);
        removed.unwrap_or_else(|e| self.cannot_save(say::app::the_speaker_name(), say::app::then_delete(), &e));
        self.show_people();
    }

    pub(super) fn restore_person(&self) {
        self.note_people(self.voices.restore());
    }

    pub(super) fn owe_hearing(&self, due: Due) {
        let mut waiting = self.hearing.lock().unwrap();
        if !waiting.contains(&due) {
            waiting.push(due);
        }
    }

    /// 녹음을 다시 들어야 하는 일 가운데 먼저 부탁한 것.
    pub(super) fn next_due(&self) -> Option<Due> {
        self.ears()?;
        self.hearing.lock().unwrap().first().cloned()
    }

    pub(super) fn hear_due(&self, due: &Due) {
        let (Due::Names(id) | Due::Voice { record: id, .. }) = *due;
        if let Some(ears) = self.ears()
            && let Some((record, false)) = self.read_record(id)
        {
            let wanted = |speaker: i32| !matches!(due, Due::Voice { speaker: one, .. } if *one != speaker);
            let heard = self.hear_tape(&record, &*ears, wanted, &|| !self.is_in_the_way());
            // 나중에 처음부터 다시 듣는다.
            let Ok(heard) = heard else { return };
            match due {
                Due::Names(_) => drop(self.put_names(id, &record, None, &heard, &*ears)),
                Due::Voice { speaker, name, .. } => {
                    let now = self.read_record(id).map(|(record, _)| record);
                    let same = now.filter(|now| now.names.contains(&(*speaker, name.clone())));
                    if let Some(talk) = same.and_then(|now| now.talk) {
                        let voice = heard.voice(*speaker, ears.model());
                        self.note_people(self.voices.change(|people| people.learn(talk, *speaker, name, voice)));
                        // 배우는 사이에 사용자가 이름을 지우거나 고쳤으면 도로 뺀다.
                        let now = self.read_record(id).map(|(record, _)| record);
                        if !now.is_some_and(|now| now.names.contains(&(*speaker, name.clone()))) {
                            self.note_people(self.voices.change(|people| people.unlearn(talk, *speaker, name)));
                        }
                    }
                }
            }
        }
        self.hearing.lock().unwrap().retain(|known| known != due);
    }

    /// 충전하는 동안 할 일. `tried`는 이번에 이미 해 본 기록이다.
    pub(super) fn next_old(&self, tried: &HashSet<u64>) -> Option<Old> {
        let ears = self.ears()?;
        let records = self.records.lock().unwrap();
        // 다 읽기 전에는 녹음이 남았는지 모른다.
        if records.is_reading() {
            return None;
        }
        let outdated = self.voices.read(|people| people.outdated(ears.model()));
        if outdated.iter().any(|talk| records.taped_talk(*talk).is_none()) {
            let taped = |talk| records.taped_talk(talk).is_some();
            self.note_people(self.voices.change(|people| people.drop_outdated(ears.model(), taped)));
        }
        let renew = |talk| Some(Old::Renew { record: records.taped_talk(talk)?, talk });
        let mut old = records.unheard().into_iter().map(Old::Learn).chain(outdated.into_iter().filter_map(renew));
        old.find(|old| !tried.contains(&old.record()))
    }

    /// 끝까지 해 봤으면 참. 도중에 그만뒀으면 거짓이고 나중에 다시 한다.
    pub(super) fn hear_old(&self, old: Old, power: &dyn Fn() -> Power) -> bool {
        let id = old.record();
        let (Some(ears), Some((record, false))) = (self.ears(), self.read_record(id)) else { return true };
        let wanted = |speaker: i32| match old {
            Old::Learn(_) => record.names.iter().any(|(named, _)| *named == speaker),
            Old::Renew { .. } => true,
        };
        let go_on = || !self.is_in_the_way() && may_hear(power());
        let Ok(heard) = self.hear_tape(&record, &*ears, wanted, &go_on) else { return false };
        if let Old::Renew { talk, .. } = old {
            self.note_people(self.voices.change(|people| people.renew(talk, &heard, ears.model())));
            return true;
        }
        let noted = RefCell::new(None);
        let unsaved = (say::app::the_speaker_name(), say::app::then_name());
        let edited = self.edit_record(id, false, unsaved, |now| {
            // 듣는 사이에 사용자가 고쳤으면 그때 배웠다.
            let fits = now.talk.is_none() && now.names == record.names && same_turns(now, &record);
            now.talk.get_or_insert_with(fresh_talk);
            *noted.borrow_mut() = fits.then(|| now.clone());
            true
        });
        if let (Edited::Done { .. }, Some(mut record)) = (edited, noted.take()) {
            self.learn(&mut record, &heard, &[], &*ears);
            info!("Verbatim", "learned the voices of an old record");
        }
        true
    }

    /// 기록 `id`에 다시 나눈 화자(`found`)와 알아본 이름을 한 번에 넣고 배운다. 바뀌었으면 참.
    ///
    /// `heard`는 그렇게 나눈 `divided`에서 들은 것이다. 그사이에 화자가 달라졌으면 이름은 넣지 않는다.
    pub(super) fn put_names(
        &self,
        id: u64,
        divided: &Record,
        found: Option<&Found>,
        heard: &Heard,
        ears: &dyn Ears,
    ) -> bool {
        let put = RefCell::new(None);
        let edit = |record: &mut Record| {
            if found.is_some() && !(record.owed.is_some() && record.divides_by_itself()) {
                return false;
            }
            let before = record.clone();
            if let Some(found) = found {
                record.divide_by_itself(found.clone());
            }
            if same_turns(record, divided) {
                let guesses = self.voices.read(|people| record.settle_guesses(heard, people, ears));
                // 다시 받아쓴 기록의 소리는 앞의 기록에서 이미 배웠다.
                let again = record.file.as_ref().is_some_and(|file| file.again.is_some());
                let sure: Vec<Guess> = guesses.into_iter().filter(|guess| guess.sure && !again).collect();
                if !sure.is_empty() {
                    record.talk.get_or_insert_with(fresh_talk);
                }
                *put.borrow_mut() = Some((record.talk, sure));
            }
            *record != before
        };
        let unsaved = (say::app::the_changed_speaker(), say::app::then_change());
        let edited = self.edit_record(id, false, unsaved, edit);
        if matches!(edited, Edited::Failed) {
            return false;
        }
        if let Some((talk, sure)) = put.take() {
            if let Some(dictation) = self.sessions.lock().unwrap().find_mut(id) {
                dictation.heard.clone_from(heard);
            }
            if let Some(talk) = talk.filter(|_| !sure.is_empty()) {
                self.note_people(self.voices.change(|people| {
                    for Guess { speaker, name, .. } in &sure {
                        people.name(talk, *speaker, name, By::App, heard.voice(*speaker, ears.model()));
                    }
                }));
            }
        }
        matches!(edited, Edited::Done { .. })
    }

    /// 기록의 녹음에서 `wanted`인 화자가 혼자 길게 말한 곳부터 골라 듣는다. `go_on`이 거짓이면 그만둔다.
    pub(super) fn hear_tape(
        &self,
        record: &Record,
        ears: &dyn Ears,
        wanted: impl Fn(i32) -> bool,
        go_on: &dyn Fn() -> bool,
    ) -> Result<Heard, Stopped> {
        let mut heard = Heard::default();
        let tape = {
            let records = self.records.lock().unwrap();
            let samples = records.tape_samples(record.id);
            let opened = records.tape(record.id).and_then(|path| Recorded::open(&path, samples).ok());
            opened.map(|tape| (tape, samples))
        };
        let Some((mut tape, samples)) = tape else { return Ok(heard) };
        let placed = |segment: &Segment| {
            let at = segment.at_ms? as i64;
            let place =
                move |turn: SpeakerTurn| SpeakerTurn { start_ms: at + turn.start_ms, end_ms: at + turn.end_ms, ..turn };
            Some(alone(&segment.turns).into_iter().map(place))
        };
        let mut turns: Vec<SpeakerTurn> = record.segments.iter().filter_map(placed).flatten().collect();
        turns.retain(|turn| wanted(turn.speaker));
        turns.sort_by_key(|turn| std::cmp::Reverse(turn.end_ms - turn.start_ms));
        for turn in turns {
            let left = ENOUGH - heard.ms(turn.speaker) as i64;
            if left <= 0 {
                continue;
            }
            if !go_on() {
                return Err(Stopped);
            }
            let turn = SpeakerTurn { end_ms: turn.end_ms.min(turn.start_ms + left), ..turn };
            let from = turn.start_ms as u64 * SAMPLES_PER_MS as u64;
            let count = (turn.end_ms - turn.start_ms) as usize * SAMPLES_PER_MS;
            if from + count as u64 > samples {
                continue;
            }
            match tape.part(from, count) {
                Ok(sound) => piece(ears, &sound, turn).into_iter().for_each(|piece| heard.add(turn.speaker, piece)),
                Err(e) => error!("Verbatim", "could not read the recording: {e}"),
            }
        }
        Ok(heard)
    }
}

/// 지난 기록에서 지금 배워도 되는지 여부. 급하지 않으므로 충전하는 동안에만 한다.
pub(super) fn may_hear(power: Power) -> bool {
    power.plugged && !power.is_hot()
}

/// 조각의 특징. 조용한 소리는 누구의 것이든 특징이 같아, 배우면 모르는 사람끼리 닮게 된다.
fn piece(ears: &dyn Ears, sound: &[f32], turn: SpeakerTurn) -> Option<Piece> {
    let power = sound.iter().map(|x| x * x).sum::<f32>() / sound.len().max(1) as f32;
    if power.sqrt() < SILENT {
        return None;
    }
    Some(Piece { traits: ears.hear(sound)?, ms: (turn.end_ms - turn.start_ms) as u64 })
}

fn same_turns(a: &Record, b: &Record) -> bool {
    a.segments.len() == b.segments.len()
        && a.segments.iter().zip(&b.segments).all(|(a, b)| (a.id, &a.turns) == (b.id, &b.turns))
}

#[cfg(test)]
mod tests;
