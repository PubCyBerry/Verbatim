//! 음성 인식 모델의 결과.

use std::{ops::Range, time::Duration};

use crate::generate::Stop;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub start_ms: usize,
    pub end_ms: usize,
}

/// 모델이 헷갈린 낱말.
#[derive(Clone, Debug, PartialEq)]
pub struct Doubt {
    /// 글에서 낱말이 있는 바이트의 범위. 두 낱말을 하나로 쓸 뻔했으면 둘을 함께 가리키고, 그 안의 낱말을 가리키는 것이 따로 있을 수 있다.
    pub range: Range<usize>,
    /// 가장 헷갈린 자리에서 다른 토큰이 뒤진 점수. 작을수록 헷갈렸다. 헷갈리지 않았는데 아는 말이 있어 넣은 낱말은 3보다 크다.
    pub margin: f32,
    /// 그 자리에 쓸 뻔한 말과 이미 아는 말. 덜 뒤진 것부터 둔다. 맞는 말이 없을 수도 있다.
    pub others: Vec<Other>,
}

/// 쓴 낱말의 자리에 올 수 있는 다른 말.
#[derive(Clone, Debug, PartialEq)]
pub struct Other {
    pub text: String,
    /// 쓴 말보다 뒤진 점수. 쓸 뻔한 말은 갈라진 토큰 하나의 차이이고, 이미 아는 말은 낱말과 바로 뒤의 글을 쓸 로그
    /// 확률의 차이라서 서로 견줄 수 없다.
    pub gap: f32,
    /// 부르는 쪽이 준 말인지 여부. 모델이 쓸 뻔한 말이기도 하면 참이다.
    pub known: bool,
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
    /// encoder에 넣은 음성의 샘플 수. 같은 음성을 두 번 넣으면 두 번 센다. Cohere Transcribe 2만 센다.
    pub encoded: usize,
    /// 후보 가운데서 고른 언어. 부르는 쪽이 언어를 정했거나 후보를 주지 않았으면 `None`이다.
    pub chosen: Option<Chosen>,
    /// 말소리가 있었는데 글이 나오지 않았는지 여부. TinyASR만 알려 준다.
    pub unwritten: bool,
    /// 말하는 언어가 바뀐 곳에서 나눠 전사했는지 여부. 그러면 글에 여러 언어가 섞여 있다.
    pub mixed: bool,
    /// `mixed`일 때 언어가 바뀐 곳마다 시작한 시각(ms)과 언어 코드. 첫 언어는 0에서 시작한다.
    pub languages: Vec<(usize, String)>,
    /// 다른 방법으로 이어서 했거나 결과의 일부를 비운 실패. 글은 쓸 수 있다.
    pub failures: Vec<String>,
}

/// 자동으로 고른 언어. 음성이 길어서 나눴으면 첫 조각의 것이고, 말하는 언어가 바뀌어서 나눴으면 마지막 조각의 것이다.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// 언어 코드.
    pub language: String,
    /// 다른 후보 가운데 가장 높은 것과의 점수(log 확률) 차. 음수이면 점수는 낮지만 늘 쓰는 언어라서 골랐다. 견줄 후보가 없거나
    /// 언어가 바뀌었으면 `None`이다.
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
