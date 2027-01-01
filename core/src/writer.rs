//! 언어 모델에 묻는 쪽과 언어 모델을 실행하는 쪽이 주고받는 것.

use serde::{Deserialize, Serialize};

use crate::say::models;

/// 고른 언어 모델의 상태. 기기에 있는지는 [`State::writer_model`](crate::state::State::writer_model)로 안다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// 닫혀 있다. 물으면 연다.
    #[default]
    Closed,
    /// 열거나 지시문을 미리 읽는 중.
    Opening,
    Ready,
    /// 물은 것에 답하는 중.
    Busy,
}

/// 답을 만드는 단계.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// 모델을 여는 중. 열려 있었으면 이 단계가 없다.
    Opening,
    /// 지시문과 글을 읽는 중.
    Reading,
    Thinking,
    Answering,
}

/// 끝까지 받은 답.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    /// 생각을 뺀 답. [`Ask::answer`](crate::rewrite::Ask::answer)로 확인한 뒤에 쓴다.
    pub text: String,
    /// 한 번 더 물어서 받은 답인지 여부. 그러면 [`Ask::answer_again`](crate::rewrite::Ask::answer_again)으로 확인한다.
    pub again: bool,
    /// 답이 길이의 한도에 닿아 도중에 끝났는지 여부.
    pub cut: bool,
    pub thinking_ms: u64,
    /// 물은 때부터 걸린 시간. 모델을 연 시간도 들어 있다.
    pub total_ms: u64,
}

/// 답을 받지 못한 까닭.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// 고른 모델이 기기에 없다.
    NoModel,
    /// 모델 파일이 깨져 지웠다.
    Damaged,
    /// 모델 파일이 깨진 것으로 보이지만, 메모리의 사본만 상한 것일 수 있어 지우지 않았다.
    Suspect,
    /// 모델 파일을 더 새로운 앱이 만들었다. 지우지 않는다.
    Newer,
    /// 모델 파일에 이 앱에 필요한 것이 없다.
    Outdated,
    /// 모델을 열 메모리가 모자란다.
    NoMemory,
    /// 부르는 쪽이 멈췄거나, 받아쓰기를 시작했거나, 새로 물었거나, 모델을 바꾸거나 지웠다.
    Stopped,
    /// 글과 답이 모델이 한 번에 다룰 수 있는 길이를 넘는다.
    TooLong,
    /// 모델을 열거나 실행하지 못했다. 값은 로그에 적는 글이다.
    Broken(String),
}

impl Failure {
    /// 화면에 보여 줄 글.
    pub fn text(&self) -> &'static str {
        match self {
            Self::NoModel => models::writer_missing(),
            Self::Damaged => models::writer_damaged(),
            Self::Suspect => models::writer_suspect(),
            Self::Newer => models::writer_newer(),
            Self::Outdated => models::writer_outdated(),
            Self::NoMemory => models::writer_no_memory(),
            Self::Stopped => models::writer_stopped(),
            Self::TooLong => models::writer_too_long(),
            Self::Broken(_) => models::writer_broken(),
        }
    }
}

/// 물은 것에 대한 알림. [`Done`](Self::Done)이나 [`Failed`](Self::Failed)가 마지막에 꼭 한 번 온다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Step(Step),
    Done(Done),
    Failed(Failure),
}
