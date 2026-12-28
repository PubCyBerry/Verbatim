//! 같은 말을 음성 모델마다 받아써 견준다.

use serde::{Deserialize, Serialize};

use crate::{audio::SAMPLE_RATE, catalog::Model, state::Unheard};

/// 한 번에 듣는 길이의 한도(샘플 수).
pub const LONGEST: usize = 30 * SAMPLE_RATE;

/// 화면이 앱에 보내는 요청.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Compare {
    /// 듣기 시작한다. 앞에서 받아쓴 글은 지운다.
    Listen,
    /// 듣기를 멈추고 받아쓴다.
    Done,
    /// 듣던 것을 버린다.
    Discard,
    /// 화면을 나간다. 하던 것을 멈추고 쓰던 모델을 다시 연다.
    Leave,
}

/// 견주고 있거나 마지막으로 견준 말.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    pub listening: bool,
    /// 첫 소리가 들어온 시각(epoch ms).
    pub since: u64,
    /// 듣고 있지만 소리가 들어오지 않는 까닭.
    pub unheard: Option<Unheard>,
    /// 받아쓰는 순서대로.
    pub takes: Vec<Take>,
}

/// 모델 하나가 받아쓴 것.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Take {
    pub model: Model,
    pub stage: Stage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Waiting,
    /// 모델을 열거나 받아쓰는 중이다.
    Running,
    /// 받아쓴 글과 걸린 시간. 모델을 여는 시간은 넣지 않는다. 들린 말이 없으면 글이 비어 있다.
    Done {
        text: String,
        wall_ms: u64,
    },
    /// 받아쓰지 못한 까닭.
    Failed(String),
}

impl Comparison {
    pub fn new(since: u64, models: impl IntoIterator<Item = Model>) -> Self {
        let takes = models.into_iter().map(|model| Take { model, stage: Stage::Waiting }).collect();
        Self { listening: true, since, unheard: Some(Unheard::Opening), takes }
    }

    pub fn stage(&self, model: Model) -> Option<&Stage> {
        self.takes.iter().find(|take| take.model == model).map(|take| &take.stage)
    }

    pub fn set(&mut self, model: Model, stage: Stage) {
        if let Some(take) = self.takes.iter_mut().find(|take| take.model == model) {
            take.stage = stage;
        }
    }

    /// 듣기를 마쳤고 아직 받아쓰지 않은 모델이 있는지 여부.
    pub fn running(&self) -> bool {
        !self.listening && self.takes.iter().any(|take| matches!(take.stage, Stage::Waiting | Stage::Running))
    }

    pub fn finished(&self) -> bool {
        !self.listening && !self.running()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ALL;

    #[test]
    fn it_is_finished_when_every_model_has_answered() {
        let mut comparison = Comparison::new(0, ALL[..2].iter().copied());
        assert!(!comparison.running() && !comparison.finished());
        comparison.listening = false;
        assert!(comparison.running());
        comparison.set(ALL[0], Stage::Done { text: "네.".to_owned(), wall_ms: 300 });
        assert!(comparison.running());
        comparison.set(ALL[1], Stage::Failed("모델을 실행하지 못함".to_owned()));
        assert!(comparison.finished());
        assert_eq!(comparison.stage(ALL[2]), None);
    }
}
