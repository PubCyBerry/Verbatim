//! 음성 인식 모델의 결과.

use std::time::Duration;

use crate::generate::Stop;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub start_ms: usize,
    pub end_ms: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Transcript {
    pub text: String,
    /// 단어 타임스탬프. 구하지 않았거나 모델이 지원하지 않으면 비어 있다.
    pub words: Vec<Word>,
    pub stop: Stop,
    pub times: Times,
    /// decoder를 실행한 횟수와 만든 토큰 수.
    pub passes: usize,
    pub tokens: usize,
    /// 후보 가운데서 고른 언어. 부르는 쪽이 언어를 정했거나 후보를 주지 않았으면 `None`이다.
    pub chosen: Option<Chosen>,
    /// 다른 방법으로 이어서 했거나 결과의 일부를 비운 실패. 글은 쓸 수 있다.
    pub failures: Vec<String>,
}

/// 자동으로 고른 언어. 음성을 나눠서 전사했으면 첫 조각의 것이다.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// 언어 코드.
    pub language: String,
    /// 다른 후보 가운데 가장 높은 것과의 점수(log 확률) 차. 음수이면 점수는 낮지만 늘 쓰는 언어라서 골랐다. 견줄 후보가 없으면
    /// `None`이다.
    pub lead: Option<f32>,
}

/// 단계마다 걸린 시간.
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    pub mel: Duration,
    pub encoder: Duration,
    pub decoder: Duration,
    /// 단어 타임스탬프.
    pub words: Duration,
    /// 글이 너무 적어 나눠서 다시 전사하는 데 쓴 시간. 위의 단계들에도 들어 있다.
    pub retry: Duration,
}
