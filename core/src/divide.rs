//! 기록의 화자를 녹음에서 다시 구해 바꾸고, 바꾸기 전으로 되돌린다.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    moves::{HAND, Move},
    record::{Record, Source},
    speaker::{self, SpeakerTurn},
    state::Segment,
};

/// 앱이 저절로 화자를 다시 나눌 때, 녹음이 이보다 길면(ms) 충전하는 동안에만 한다. Galaxy S25에서 걸리는 시간을 재기 전에 어림으로 정했다.
pub const SHORT_MS: u64 = 30 * 60_000;

/// 충전하지 않을 때 배터리가 이보다 적으면(%) 미룬다.
pub const LOW_BATTERY: u8 = 20;

/// 기기가 뜨거운 정도가 이 이상이면 충전 중에도 미룬다. Android의 `THERMAL_STATUS_MODERATE`다.
pub const HOT: i32 = 2;

/// 기기의 전원과 온도.
#[derive(Clone, Copy, Debug)]
pub struct Power {
    pub plugged: bool,
    /// 남은 배터리(%). 모르면 `None`.
    pub percent: Option<u8>,
    /// 기기가 발열 때문에 성능을 낮춘 정도. 모르면 음수.
    pub heat: i32,
}

impl Power {
    /// 식을 때까지 기다려야 하는지 여부.
    pub fn is_hot(self) -> bool {
        self.heat >= HOT
    }
}

/// 앱이 `length_ms`짜리 녹음의 화자를 지금 저절로 다시 나눠도 되는지 여부.
pub fn may_start(length_ms: u64, power: Power) -> bool {
    let charged = power.percent.is_none_or(|percent| percent >= LOW_BATTERY);
    !power.is_hot() && (power.plugged || length_ms <= SHORT_MS && charged)
}

/// 화자를 다시 나누기 전의 화자.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Divided {
    /// 구간의 번호와 모델이 구한 화자.
    heard: Vec<(i32, Vec<SpeakerTurn>)>,
    names: Vec<(i32, String)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    guessed: Vec<(i32, String)>,
    own: Option<i32>,
    moves: Vec<Move>,
}

impl Record {
    /// 말을 마친 뒤 앱이 저절로 화자를 다시 나눠도 되는 기록인지 여부.
    ///
    /// 말하는 동안에는 짧은 구간마다 구하므로 한 사람이 둘로 나뉘기도 한다. 음성 파일의 기록은 처음부터 녹음 전체에서 구했다. 사용자가
    /// 이름을 붙였거나 화자를 고쳤거나, 다시 나눈 것을 되돌렸으면 건드리지 않는다.
    pub fn divides_by_itself(&self) -> bool {
        let untouched = self.names.is_empty() && self.own.is_none() && self.moves.is_empty();
        self.source == Source::App && self.file.is_none() && untouched && !self.undivided && self.summary().speakers > 1
    }

    /// 녹음에서 다시 구한 화자를 넣는다. 사람 수가 몇 명에서 몇 명이 되었는지 돌려주고, 바뀐 것이 없으면 `None`이다.
    ///
    /// 번호는 가장 많이 겹치는 사람의 것을 따르므로 이름과 "나"가 이어진다. 짝이 없는 사람의 이름과, 그 사람의 말로 손수 바꾼
    /// 것은 없어진다. 없어진 것은 [`undo_divide`](Self::undo_divide)로 돌아온다.
    pub fn divide(&mut self, found: Vec<(i32, Vec<SpeakerTurn>)>) -> Option<(usize, usize)> {
        let mut record = self.clone();
        let place = |id: i32| record.segments.iter().position(|segment| segment.id == id);
        let (places, mut turns): (Vec<usize>, Vec<_>) =
            found.into_iter().filter_map(|(id, turns)| Some((place(id)?, turns))).unzip();
        if turns.iter().all(Vec::is_empty) {
            return None;
        }
        let before: Vec<&[SpeakerTurn]> = places.iter().map(|&index| record.segments[index].heard()).collect();
        let moved = record
            .moves
            .iter()
            .flat_map(|moved| moved.spots.iter().map(|spot| spot.speaker).chain([moved.from, moved.to]));
        let chosen: Vec<i32> =
            record.names.iter().map(|(speaker, _)| *speaker).chain(record.own).chain(moved).collect();
        let used = record.segments.iter().flat_map(Segment::heard).map(|turn| turn.speaker).max().unwrap_or(0);
        speaker::renumber(&before, &mut turns, &chosen, used);
        let old = Divided {
            heard: record.segments.iter().map(|segment| (segment.id, segment.heard().to_vec())).collect(),
            names: record.names.clone(),
            guessed: record.guessed.clone(),
            own: record.own,
            moves: record.moves.clone(),
        };
        for (index, turns) in places.into_iter().zip(turns) {
            record.segments[index].hear(turns);
        }
        let heard: BTreeSet<i32> = record.segments.iter().flat_map(Segment::heard).map(|turn| turn.speaker).collect();
        // 사용자가 만든 화자는 모델이 구한 것에 없는 것이 맞다.
        let lost = |speaker: i32| speaker <= HAND && !heard.contains(&speaker);
        for moved in &mut record.moves {
            moved.spots.retain(|spot| !lost(spot.speaker));
            moved.seen.retain(|&speaker| !lost(speaker));
        }
        record.moves.retain(|moved| !lost(moved.to) || !moved.spots.is_empty());
        record.place_all();
        let shown: BTreeSet<i32> =
            record.segments.iter().flat_map(|segment| &segment.turns).map(|turn| turn.speaker).collect();
        record.names.retain(|(speaker, _)| shown.contains(speaker));
        record.guessed.retain(|(speaker, _)| shown.contains(speaker));
        record.own = record.own.filter(|&speaker| !lost(speaker));
        let same = |(old, new): (&Segment, &Segment)| old.turns == new.turns;
        if self.segments.iter().zip(&record.segments).all(same) {
            return None;
        }
        let people = |record: &Record| record.summary().speakers.max(1);
        let counts = (people(self), people(&record));
        (record.divided, record.undivided) = (Some(Box::new(old)), false);
        *self = record;
        Some(counts)
    }

    /// 앱이 저절로 구한 화자를 넣고, 바뀌었는지 돌려준다.
    ///
    /// 앞서 나눈 기록에 이어 말한 것이면, 되돌렸을 때 앞서 나눈 화자가 아니라 말하는 동안 구한 화자로 돌아가게 한다.
    pub fn divide_by_itself(&mut self, found: Vec<(i32, Vec<SpeakerTurn>)>) -> bool {
        let first = self.divided.clone();
        if !self.divides_by_itself() || self.divide(found).is_none() {
            return false;
        }
        if let Some(mut first) = first
            && let Some(last) = self.divided.take()
        {
            let later = last.heard.into_iter().filter(|(id, _)| first.heard.iter().all(|(known, _)| known != id));
            let later: Vec<_> = later.collect();
            first.heard.extend(later);
            self.divided = Some(first);
        }
        true
    }

    /// 화자를 다시 나누기 전으로 되돌린다. 나눈 뒤에 붙인 이름과 손수 바꾼 화자도 그전으로 돌아간다. 되돌릴 것이 없으면 false.
    pub fn undo_divide(&mut self) -> bool {
        let Some(old) = self.divided.take() else { return false };
        for (id, turns) in old.heard {
            if let Some(segment) = self.segments.iter_mut().find(|segment| segment.id == id) {
                segment.hear(turns);
            }
        }
        (self.names, self.guessed) = (old.names, old.guessed);
        (self.own, self.moves) = (old.own, old.moves);
        self.undivided = true;
        self.place_all();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SegmentState;

    fn turn(speaker: i32) -> Vec<SpeakerTurn> {
        vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 5_000 }]
    }

    fn record(speakers: &[i32]) -> Record {
        let segment = |(id, speaker): (usize, &i32)| Segment {
            id: id as i32,
            state: SegmentState::Done,
            text: "네, 좋아요.".to_owned(),
            audio_ms: 5_000,
            turns: turn(*speaker),
            ..Segment::default()
        };
        Record { segments: speakers.iter().enumerate().map(segment).collect(), ..Record::default() }
    }

    fn found(speakers: &[i32]) -> Vec<(i32, Vec<SpeakerTurn>)> {
        speakers.iter().enumerate().map(|(id, speaker)| (id as i32, turn(*speaker))).collect()
    }

    fn speakers(record: &Record) -> Vec<i32> {
        record.segments.iter().map(|segment| segment.turns[0].speaker).collect()
    }

    #[test]
    fn a_long_recording_waits_for_the_charger() {
        let on = |plugged, percent, heat| Power { plugged, percent, heat };
        for (length_ms, power, may) in [
            (SHORT_MS, on(false, Some(80), 0), true),
            (SHORT_MS + 1, on(false, Some(80), 0), false),
            (SHORT_MS + 1, on(true, Some(5), 1), true),
            (60_000, on(false, Some(LOW_BATTERY - 1), 0), false),
            (60_000, on(false, None, -1), true),
            (60_000, on(true, Some(100), HOT), false),
        ] {
            assert_eq!(may_start(length_ms, power), may, "{length_ms} {power:?}");
        }
    }

    #[test]
    fn only_an_untouched_talk_of_several_people_is_divided_by_itself() {
        let talk = record(&[1, 2, 1]);
        assert!(talk.divides_by_itself());
        assert!(!record(&[1, 1]).divides_by_itself());
        assert!(!Record { names: vec![(1, "지은".to_owned())], ..talk.clone() }.divides_by_itself());
        // 앱이 붙인 이름은 사용자가 고친 것이 아니다.
        assert!(Record { guessed: vec![(1, "지은".to_owned())], ..talk.clone() }.divides_by_itself());
        assert!(!Record { own: Some(1), ..talk.clone() }.divides_by_itself());
        assert!(!Record { undivided: true, ..talk.clone() }.divides_by_itself());
        assert!(!Record { source: Source::Keyboard, ..talk.clone() }.divides_by_itself());
        assert!(!Record { file: Some(crate::import::Origin::default()), ..talk }.divides_by_itself());
    }

    #[test]
    fn guessed_names_follow_their_speakers_and_come_back() {
        let mut talk = record(&[1, 2, 1, 3]);
        let guessed: Vec<_> = [(1, "지은"), (3, "서준")].map(|(speaker, name)| (speaker, name.to_owned())).into();
        talk.guessed = guessed.clone();
        assert!(talk.divide_by_itself(found(&[1, 2, 1, 1])));
        assert_eq!(talk.guessed, guessed[..1]);
        assert!(talk.undo_divide());
        assert_eq!(talk.guessed, guessed);
    }

    #[test]
    fn undoing_goes_back_to_what_was_heard_while_talking() {
        let mut talk = record(&[1, 2, 1, 3]);
        assert!(talk.divide_by_itself(found(&[1, 2, 1, 1])));
        assert_eq!(speakers(&talk), [1, 2, 1, 1]);
        // 이어 말한 구간도 둘로 나뉘었다.
        let later = record(&[1, 1, 1, 1, 2, 4]).segments.split_off(4);
        talk.segments.extend(later);
        assert!(talk.divide_by_itself(found(&[1, 2, 1, 1, 2, 2])));
        assert_eq!(speakers(&talk), [1, 2, 1, 1, 2, 2]);
        assert!(talk.undo_divide());
        assert_eq!(speakers(&talk), [1, 2, 1, 3, 2, 4]);
        assert!(!talk.divide_by_itself(found(&[1, 2, 1, 1, 2, 2])));
    }

    #[test]
    fn a_person_who_was_split_becomes_one_and_keeps_the_name() {
        let mut record = record(&[1, 2, 1, 3, 1, 2]);
        (record.names, record.own) = (vec![(1, "지은".to_owned())], Some(2));
        let before = record.clone();
        // 모델은 번호를 처음부터 다시 매긴다. 2와 3은 한 사람이었다.
        assert_eq!(record.divide(found(&[2, 1, 2, 1, 2, 1])), Some((3, 2)));
        assert_eq!(speakers(&record), [1, 2, 1, 2, 1, 2]);
        assert_eq!((&record.names, record.own), (&vec![(1, "지은".to_owned())], Some(2)));
        assert!(record.undo_divide());
        assert_eq!(record, Record { undivided: true, ..before });
        assert!(!record.undo_divide());
    }

    #[test]
    fn a_name_without_its_person_comes_back_only_by_undoing() {
        let mut record = record(&[1, 1, 1, 1, 2]);
        record.names = vec![(1, "지은".to_owned()), (2, "서준".to_owned())];
        let before = record.clone();
        // 2의 말이 1의 말로 합쳐졌다.
        assert_eq!(record.divide(found(&[1, 1, 1, 1, 1])), Some((2, 1)));
        assert_eq!(record.names, [(1, "지은".to_owned())]);
        record.undo_divide();
        assert_eq!(record, Record { undivided: true, ..before });
    }

    #[test]
    fn nothing_is_kept_when_nothing_changed() {
        let mut record = record(&[1, 2, 1]);
        let before = record.clone();
        assert_eq!(record.divide(found(&[1, 2, 1])), None);
        assert_eq!(record.divide(Vec::new()), None);
        assert_eq!(record, before);
    }

    #[test]
    fn what_was_moved_by_hand_stays_if_its_people_do() {
        let mut record = record(&[1, 2, 1, 2]);
        record.moves = vec![Move {
            from: 2,
            to: 1,
            spots: vec![crate::moves::Spot { segment: 1, speaker: 1, time: None }],
            ..Move::default()
        }];
        record.place_all();
        assert_eq!(speakers(&record), [1, 1, 1, 2]);
        // 셋째 말도 2의 것이었다. 손수 바꾼 둘째 말은 그대로다.
        assert!(record.divide(found(&[1, 2, 2, 2])).is_some());
        assert_eq!(speakers(&record), [1, 1, 2, 2]);
    }
}
