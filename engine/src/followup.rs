//! 전사가 끝난 구간에 단어 타임스탬프와 화자를 붙인다.
//!
//! 둘 다 전사와 다른 스레드에서 실행하므로 전사 결과는 기다리지 않고 먼저 전달된다. 객체를 버리면 실행 중인 구간이
//! 끝날 때까지 기다린 뒤 모델을 닫는다.

use std::time::Instant;

use verbatim_core::speaker::{SpeakerTurn, Word};

use crate::{asr::Asr, background::Background, diarizer::Diarizer, error};

/// 단어 타임스탬프를 내지 못하는 모델의 전사 결과에 단어별 시각을 붙인다.
///
/// 정렬 모델(Cohere Transcribe 2 계열)의 encoder로 같은 음성을 다시 읽고, 다른 모델이 쓴 글을 그 출력에 맞춰 정렬한다.
pub struct WordAligner(Background<AlignJob>);

struct AlignJob {
    id: i32,
    pcm: Vec<f32>,
    language: Option<String>,
    text: String,
}

impl WordAligner {
    /// `on_words`는 구간 번호와 단어를 받는다. 정렬하지 못했으면 단어가 없다.
    pub fn new(mut asr: Asr, on_words: impl Fn(i32, Vec<Word>) + Send + 'static) -> Self {
        let run = move |job: AlignJob| Some((job.id, asr.align(&job.pcm, job.language.as_deref(), &job.text)));
        Self(Background::new("verbatim-align", run, move |(id, words)| on_words(id, words)))
    }

    pub fn submit(&self, id: i32, pcm: Vec<f32>, language: Option<String>, text: String) {
        self.0.submit(AlignJob { id, pcm, language, text });
    }

    /// 기다리는 구간을 버린다. 실행 중인 구간의 결과도 전달하지 않는다.
    pub fn cancel_all(&self) {
        self.0.cancel_all();
    }
}

/// 구간에서 누가 말했는지 구한다. 넣은 순서대로 처리하고, 모델은 앞선 구간의 화자를 기억한다.
pub struct SpeakerLabeler {
    jobs: Background<LabelJob>,
    max_speakers: usize,
}

enum LabelJob {
    Label { id: i32, pcm: Vec<f32> },
    Reset,
}

/// 구간 하나의 화자.
pub struct Speakers {
    pub id: i32,
    /// 화자를 구하지 못했으면 비어 있다.
    pub turns: Vec<SpeakerTurn>,
    /// 모델을 실행하는 데 걸린 시간.
    pub wall_ms: u64,
}

impl SpeakerLabeler {
    pub fn new(mut diarizer: Diarizer, on_speakers: impl Fn(Speakers) + Send + 'static) -> Self {
        let max_speakers = diarizer.max_speakers();
        let run = move |job| match job {
            LabelJob::Label { id, pcm } => {
                let started = Instant::now();
                let turns = diarizer.label(&pcm).unwrap_or_else(|e| {
                    error!("Verbatim", "{e}");
                    Vec::new()
                });
                Some(Speakers { id, turns, wall_ms: started.elapsed().as_millis() as u64 })
            }
            LabelJob::Reset => {
                if let Err(e) = diarizer.reset() {
                    error!("Verbatim", "diarization reset failed: {e}");
                }
                None
            }
        };
        Self { jobs: Background::new("verbatim-diar", run, on_speakers), max_speakers }
    }

    /// 모델이 구분할 수 있는 화자 수.
    pub fn max_speakers(&self) -> usize {
        self.max_speakers
    }

    pub fn submit(&self, id: i32, pcm: Vec<f32>) {
        self.jobs.submit(LabelJob::Label { id, pcm });
    }

    /// 기다리는 구간을 버리고 화자 번호를 처음부터 다시 매긴다.
    pub fn reset(&self) {
        self.jobs.cancel_all();
        self.jobs.submit(LabelJob::Reset);
    }
}
