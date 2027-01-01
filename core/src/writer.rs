//! 언어 모델에 묻는 쪽과 언어 모델을 실행하는 쪽이 주고받는 것.

use serde::{Deserialize, Serialize};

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

/// 글을 다듬는 언어 모델.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Writer {
    /// LFM3-1.7B
    Lfm3,
    /// Qwen3-1.7B
    Qwen3,
    /// Gemma 4 E2B
    Gemma4,
    /// Raon-1 nano
    Raon1,
}

impl Writer {
    pub const ALL: [Self; 4] = [Self::Lfm3, Self::Qwen3, Self::Gemma4, Self::Raon1];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

/// 언어 모델에 넘기는 대화의 한 차례.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    /// [`Role::Assistant`]가 답하기 전에 한 생각. 지금은 늘 비어 있다.
    pub thought: &'static str,
    pub text: String,
}

/// 끝까지 받은 답.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    /// 확인한 뒤에 쓴다.
    pub text: String,
    /// 답이 길이의 한도에 닿아 도중에 끝났는지 여부.
    pub cut: bool,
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
