//! 기록의 화자를 녹음에서 다시 구해 바꾸고, 바꾸기 전으로 되돌린다.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    moves::{HAND, Move},
    record::Record,
    speaker::{self, SpeakerTurn},
    state::Segment,
};

/// 화자를 다시 나누기 전의 화자.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Divided {
    /// 구간의 번호와 모델이 구한 화자.
    heard: Vec<(i32, Vec<SpeakerTurn>)>,
    names: Vec<(i32, String)>,
    own: Option<i32>,
    moves: Vec<Move>,
}

impl Record {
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
        record.own = record.own.filter(|&speaker| !lost(speaker));
        let same = |(old, new): (&Segment, &Segment)| old.turns == new.turns;
        if self.segments.iter().zip(&record.segments).all(same) {
            return None;
        }
        let people = |record: &Record| record.summary().speakers.max(1);
        let counts = (people(self), people(&record));
        record.divided = Some(Box::new(old));
        *self = record;
        Some(counts)
    }

    /// 화자를 다시 나누기 전으로 되돌린다. 나눈 뒤에 붙인 이름과 손수 바꾼 화자도 그전으로 돌아간다. 되돌릴 것이 없으면 false.
    pub fn undo_divide(&mut self) -> bool {
        let Some(old) = self.divided.take() else { return false };
        for (id, turns) in old.heard {
            if let Some(segment) = self.segments.iter_mut().find(|segment| segment.id == id) {
                segment.hear(turns);
            }
        }
        (self.names, self.own, self.moves) = (old.names, old.own, old.moves);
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
    fn a_person_who_was_split_becomes_one_and_keeps_the_name() {
        let mut record = record(&[1, 2, 1, 3, 1, 2]);
        (record.names, record.own) = (vec![(1, "지은".to_owned())], Some(2));
        let before = record.clone();
        // 모델은 번호를 처음부터 다시 매긴다. 2와 3은 한 사람이었다.
        assert_eq!(record.divide(found(&[2, 1, 2, 1, 2, 1])), Some((3, 2)));
        assert_eq!(speakers(&record), [1, 2, 1, 2, 1, 2]);
        assert_eq!((&record.names, record.own), (&vec![(1, "지은".to_owned())], Some(2)));
        assert!(record.undo_divide());
        assert_eq!(record, before);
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
        assert_eq!(record, before);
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
