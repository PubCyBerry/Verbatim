//! 기록과 함께 둔 소리를 듣기.

use serde::{Deserialize, Serialize};

/// 듣기에 대한 요청.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Play {
    /// 기록 `record`의 소리를 `at_ms`부터 듣는다. 듣던 것이 있으면 그것을 멈춘다.
    From { record: u64, at_ms: u64 },
    /// 듣던 자리에서 멈춘다.
    Pause,
    /// 멈춘 자리부터 이어 듣는다.
    Resume,
    /// 그만 듣는다. 듣던 자리를 잊는다.
    Stop,
}

/// 듣고 있거나 멈춰 둔 소리. 시작, 멈춤, 끝에서만 바뀐다. 흐르는 자리는 [`at`](Self::at)으로 구한다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playing {
    /// [`Record::id`](crate::record::Record::id).
    pub record: u64,
    /// `since`에 들리던 자리. 멈춰 두었으면 멈춘 자리다. 소리의 처음부터 잰다.
    pub at_ms: u64,
    /// 듣기 시작한 시각(epoch ms). 멈춰 두었으면 `None`.
    pub since: Option<u64>,
    /// 소리 전체의 길이.
    pub length_ms: u64,
}

impl Playing {
    /// `now`(epoch ms)에 들리는 자리.
    pub fn at(&self, now: u64) -> u64 {
        let past = self.since.map_or(0, |since| now.saturating_sub(since));
        (self.at_ms + past).min(self.length_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_moves_only_while_it_is_heard() {
        let playing = Playing { record: 7, at_ms: 2000, since: Some(10_000), length_ms: 5000 };
        assert_eq!([9000, 10_000, 11_500, 99_000].map(|now| playing.at(now)), [2000, 2000, 3500, 5000]);
        assert_eq!(Playing { since: None, ..playing }.at(99_000), 2000);
    }
}
