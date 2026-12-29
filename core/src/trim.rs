//! 끝난 것으로 본 때의 앞까지만 기록에 남기고, 되돌린다.

use serde::{Deserialize, Serialize};

use crate::{
    record::Record,
    state::{Segment, SegmentState},
};

/// 마지막 말의 뒤에 남기는 소리(ms). 말끝이 잘려 들리지 않게 한다.
const TAIL: u64 = 500;

/// 뒤에 남은 소리가 이보다 짧으면 자를 것이 없다고 본다.
const WORTH: u64 = 10_000;

/// 잘라 낸 뒷부분. 되돌릴 수 있는 동안에만 있다.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rest {
    /// [`Record::ended`]였던 때.
    pub ended: u64,
    pub segments: Vec<Segment>,
    /// 녹음에서 남길 길이. 녹음은 되돌릴 수 없게 된 뒤에 자른다. 자를 녹음이 없으면 `None`.
    pub tape_ms: Option<u64>,
}

/// 남길 구간의 수와 녹음의 길이. 남길 말이 없으면 `None`.
fn place(segments: &[Segment], ended: u64) -> Option<(usize, Option<u64>)> {
    let kept = segments.iter().position(|segment| segment.started_at >= ended).unwrap_or(segments.len());
    let last = segments[..kept].iter().rfind(|segment| segment.state == SegmentState::Done)?;
    let next = segments[kept..].iter().find_map(|segment| segment.at_ms).unwrap_or(u64::MAX);
    // 말끝과 끝난 것으로 본 때 가운데 뒤의 것까지 남기되, 잘라 낸 말은 들리지 않게 한다.
    let length = (last.audio_ms + TAIL).max(ended.saturating_sub(last.started_at));
    Some((kept, last.at_ms.map(|at| (at + length).min(next))))
}

/// 끝난 것으로 본 때의 뒤에 있는 글이나 소리의 길이. 자를 것이 없으면 `None`. `tape_ms`는 녹음의 길이다.
pub fn rest_ms(segments: &[Segment], ended: Option<u64>, tape_ms: u64) -> Option<u64> {
    let ended = ended?;
    let (kept, length) = place(segments, ended)?;
    let last = segments[kept..].iter().rfind(|segment| segment.state == SegmentState::Done);
    let said = last.map(|last| last.started_at + last.audio_ms - ended);
    let taped = length.and_then(|length| tape_ms.checked_sub(length));
    said.max(taped.filter(|&taped| said.is_some() || taped > WORTH))
}

impl Record {
    /// 끝난 것으로 본 때의 뒤를 [`Self::rest`]로 옮긴다. 자를 것이 없으면 false.
    pub fn trim(&mut self) -> bool {
        let Some(ended) = self.ended.filter(|_| rest_ms(&self.segments, self.ended, self.tape_ms).is_some()) else {
            return false;
        };
        let Some((kept, length)) = place(&self.segments, ended) else { return false };
        let segments = self.segments.split_off(kept);
        let tape_ms = length.filter(|&length| length < self.tape_ms);
        (self.ended, self.rest) = (None, Some(Rest { ended, segments, tape_ms }));
        true
    }

    /// 녹음이 `tape_ms`만큼 있을 때 이 기록에서 들을 길이. 자른 녹음은 되돌릴 수 있는 동안 파일에 그대로 있다.
    pub fn heard_ms(&self, tape_ms: u64) -> u64 {
        self.rest.as_ref().and_then(|rest| rest.tape_ms).map_or(tape_ms, |cut| cut.min(tape_ms))
    }

    /// [`Self::trim`]을 되돌린다. 되돌릴 것이 없으면 false.
    pub fn untrim(&mut self) -> bool {
        let Some(Rest { ended, segments, .. }) = self.rest.take() else { return false };
        self.segments.extend(segments);
        self.ended = Some(ended);
        // 그사이에 바꾼 화자를 되돌린 글에도 적용한다.
        self.place_all();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10초마다 5초씩 말한 기록.
    fn record(count: u64, tape_ms: u64) -> Record {
        let segment = |i: u64| Segment {
            id: i as i32,
            state: SegmentState::Done,
            text: format!("{i}"),
            audio_ms: 5_000,
            started_at: 1_000_000 + i * 10_000,
            at_ms: (tape_ms > 0).then_some(i * 10_000),
            ..Segment::default()
        };
        Record { id: 1_000_000, tape_ms, segments: (0..count).map(segment).collect(), ..Record::default() }
    }

    #[test]
    fn what_came_after_the_end_is_cut_and_put_back() {
        let mut whole = record(6, 60_000);
        assert!(!whole.trim(), "nobody said that it ended");
        // 넷째 말의 도중에 걷기 시작했다. 그 말은 끝까지 남긴다.
        whole.ended = Some(1_032_000);
        let before = whole.clone();
        assert_eq!(rest_ms(&whole.segments, whole.ended, whole.tape_ms), Some(24_500));
        assert_eq!(rest_ms(&whole.segments, whole.ended, 0), Some(23_000));
        assert!(whole.trim());
        assert_eq!((whole.segments.len(), whole.ended), (4, None));
        let rest = whole.rest.clone().unwrap();
        assert_eq!((rest.segments.len(), rest.tape_ms), (2, Some(35_500)));
        assert!(!whole.trim(), "it is cut once");
        assert!(whole.untrim() && whole == before);
        assert!(!whole.untrim());
        // 쉬는 동안에 걷기 시작했으면 그때까지의 소리를 남긴다.
        whole.ended = Some(1_039_000);
        assert!(whole.trim());
        assert_eq!(whole.rest.unwrap().tape_ms, Some(39_000));
    }

    #[test]
    fn a_long_silence_is_worth_cutting_only_from_a_recording() {
        let ended = |tape_ms| Record { ended: Some(1_015_600), ..record(2, tape_ms) };
        let mut silent = ended(300_000);
        assert!(silent.trim() && silent.segments.len() == 2);
        assert_eq!(silent.rest.unwrap().tape_ms, Some(15_600));
        for tape_ms in [0, 20_000] {
            assert!(!ended(tape_ms).trim(), "{tape_ms}");
        }
        // 남길 말이 없으면 자르지 않는다.
        let mut early = Record { ended: Some(900_000), ..record(2, 300_000) };
        assert!(!early.trim() && early.segments.len() == 2);
    }

    #[test]
    fn a_record_without_a_recording_is_cut_too() {
        let mut plain = Record { ended: Some(1_015_600), ..record(4, 0) };
        assert!(plain.trim());
        assert_eq!((plain.segments.len(), plain.rest.unwrap().tape_ms), (2, None));
    }
}
