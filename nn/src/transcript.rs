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
    /// 다른 방법으로 이어서 했거나 결과의 일부를 비운 실패. 글은 쓸 수 있다.
    pub failures: Vec<String>,
}

/// 단계마다 걸린 시간.
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    pub mel: Duration,
    pub encoder: Duration,
    pub decoder: Duration,
    /// 단어 타임스탬프.
    pub words: Duration,
}
