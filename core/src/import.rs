//! 음성 파일을 골라 받아쓰기.

use serde::{Deserialize, Serialize};

/// 기록이 받아쓴 음성 파일. 기록 파일에도 저장하므로, 없는 필드는 기본값으로 읽는다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Origin {
    /// 다른 앱이 알려 준 파일의 이름. 화면에 보이는 데만 쓰고 경로와 로그에는 쓰지 않는다.
    pub name: String,
    /// 파일의 길이. 끝까지 풀었으면 푼 소리의 길이이고, 그 전에는 파일에 적힌 길이다. 모르면 0.
    pub length_ms: u64,
    /// 어디까지 받아썼는지. 파일의 처음부터 잰다.
    pub done_ms: u64,
    /// 끝까지 받아썼는지 여부. 도중에 멈췄거나 소리가 끊긴 파일이면 false다.
    pub done: bool,
    /// 다 받아쓴 뒤에도 소리를 남길지 여부. 시작할 때의 [`Settings::tape`](crate::settings::Settings::tape)다.
    pub keep: bool,
    /// 음성 파일이 아니라 이 번호의 기록에 있는 녹음을 다시 받아쓴 것이면 그 번호. 그 기록은 지워졌을 수 있다.
    /// 글이 없던 기록을 채우는 것이면 자기 번호다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<u64>,
}

/// 받아쓰고 있는 음성 파일의 진행.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Importing {
    /// [`Record::id`](crate::record::Record::id).
    pub record: u64,
    /// [`Origin::name`].
    pub name: String,
    pub step: Step,
    /// 받아쓴 길이. 화자만 다시 나누고 있으면 들은 길이다.
    pub done_ms: u64,
    /// 파일의 길이. 아직 모르면 0.
    pub total_ms: u64,
    /// 받아쓰지 않고, 이미 있는 기록의 화자만 녹음에서 다시 구하는지 여부.
    #[serde(default)]
    pub dividing: bool,
    /// 받아쓰지 못한 녹음을 앱이 스스로 받아쓰는지 여부. 사용자가 시작한 것이 아니므로 기록을 열지 않는다.
    #[serde(default)]
    pub by_itself: bool,
}

/// 음성 파일로 지금 하는 일.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// 파일을 앱으로 복사하는 중.
    #[default]
    Copying,
    /// 녹음을 다시 받아쓰려고 고른 음성 모델을 여는 중. 지금 쓰는 모델로 받아쓰면 거치지 않는다.
    Opening,
    Writing,
    /// 말하는 글을 먼저 받아쓰려고 쉬는 중.
    Resting,
    /// 다 받아쓰고 화자를 나누는 중. 이때 멈추면 화자만 나누지 않고, 끝까지 받아쓴 기록으로 남는다.
    Splitting,
}

impl Importing {
    /// 받아쓴 비율(%).
    pub fn percent(&self) -> u8 {
        (self.done_ms * 100).checked_div(self.total_ms).unwrap_or(0).min(100) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_percentage_is_zero_until_the_length_is_known() {
        let percent = |done_ms, total_ms| Importing { done_ms, total_ms, ..Importing::default() }.percent();
        assert_eq!([percent(500, 0), percent(345, 1000), percent(1200, 1000)], [0, 34, 100]);
    }
}
