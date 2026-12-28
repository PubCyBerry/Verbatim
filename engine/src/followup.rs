//! 전사가 끝난 구간에 단어 타임스탬프와 화자를 붙인다.
//!
//! 둘 다 전사와 다른 스레드에서 실행하므로 전사 결과는 기다리지 않고 먼저 전달된다. 객체를 버리면 실행 중인 구간이
//! 끝날 때까지 기다린 뒤 모델을 닫는다.

use std::{sync::Arc, time::Instant};

use verbatim_core::speaker::{SpeakerTurn, Word};

use crate::{
    asr::Asr,
    background::{Background, Handle},
    diarizer::Diarizer,
    error, info,
};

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
    /// `wanted`는 구간의 결과가 아직 필요한지 실행하기 전에 묻는다. `on_words`는 구간 번호와 단어를 받는다. 정렬하지
    /// 못했으면 단어가 없다.
    pub fn new(
        mut asr: Asr,
        wanted: impl Fn(i32) -> bool + Send + 'static,
        on_words: impl Fn(i32, Vec<Word>) + Send + 'static,
    ) -> Self {
        let run = move |job: AlignJob| {
            wanted(job.id).then(|| (job.id, asr.align(&job.pcm, job.language.as_deref(), &job.text)))
        };
        Self(Background::new("verbatim-align", run, move |(id, words)| on_words(id, words)))
    }

    pub fn submit(&self, id: i32, pcm: Vec<f32>, language: Option<String>, text: String) {
        self.0.submit(AlignJob { id, pcm, language, text });
    }
}

/// 구간에서 누가 말했는지 구한다. 넣은 순서대로 처리하고, 모델은 앞선 구간의 화자를 기억한다.
pub struct SpeakerLabeler {
    jobs: Background<LabelJob>,
    waiting: Waiting,
    max_speakers: usize,
}

/// 아직 처리하지 않은 구간의 수. 구간마다 하나씩 복사해 두고, 다 처리하면 버린다.
#[derive(Default)]
struct Waiting(Arc<()>);

impl Waiting {
    fn enter(&self) -> Arc<()> {
        self.0.clone()
    }

    fn count(&self) -> usize {
        Arc::strong_count(&self.0) - 1
    }
}

enum LabelJob {
    Segment {
        id: i32,
        pcm: Vec<f32>,
        record: u64,
        known: i32,
        waiting: Arc<()>,
    },
    /// 화자를 바로 구하지 않고 넣기만 한다.
    Hear {
        id: i32,
        pcm: Vec<f32>,
        record: u64,
        waiting: Arc<()>,
    },
    /// 뒤따라 한 번 더 구한다. 구간의 결과를 먼저 전달하려고 작업을 나눴다.
    CatchUp,
    Finish {
        record: u64,
    },
}

enum Labeled {
    Speakers(Speakers),
    SecondLook(SecondLook),
}

/// 기록 하나 안에서 겹치지 않는 화자 번호. 모델은 처음부터 다시 셀 때마다 1번부터 매긴다.
#[derive(Default)]
struct Numbers {
    /// 모델이 화자를 기억하고 있는 기록. 모델을 처음부터 다시 시작해야 하면 `None`.
    record: Option<u64>,
    /// 모델이 매긴 번호에 더하는 값.
    offset: i32,
    highest: i32,
}

impl Numbers {
    /// 이 기록의 구간을 넣을 준비를 한다. 모델이 앞선 화자를 잊어야 하면 true. `known`은 기록에서 이미 쓰고 있는 가장 큰 번호.
    fn enter(&mut self, record: u64, known: i32) -> bool {
        if self.record == Some(record) {
            return false;
        }
        self.record = Some(record);
        (self.offset, self.highest) = (known, known);
        true
    }

    /// 모델이 실패해 화자를 잊었다. 여러 명이 말했으면 이미 매긴 번호를 다시 쓰지 않고, 한 명이었으면 같은 사람으로 본다.
    fn restart(&mut self) {
        self.offset = if self.highest > 1 { self.highest } else { 0 };
    }

    fn assign(&mut self, turns: &mut [SpeakerTurn]) {
        for turn in turns {
            turn.speaker += self.offset;
            self.highest = self.highest.max(turn.speaker);
        }
    }
}

/// 구간 하나의 화자.
pub struct Speakers {
    pub id: i32,
    /// 화자를 구하지 못했으면 비어 있다.
    pub turns: Vec<SpeakerTurn>,
    /// 모델을 실행하는 데 걸린 시간.
    pub wall_ms: u64,
}

/// 받아쓰기가 끝난 뒤, 기록의 구간마다 한 번 더 구한 화자.
pub struct SecondLook {
    pub record: u64,
    /// 구간 번호와 화자. 모델을 다시 연 뒤에 말한 구간만 있고, 다시 구할 것이 없었으면 비어 있다.
    ///
    /// 화자 번호는 구간마다 구한 것과 따로 매겨지므로 [`renumber`](verbatim_core::speaker::renumber)로 맞춰 쓴다.
    pub segments: Vec<(i32, Vec<SpeakerTurn>)>,
    pub wall_ms: u64,
}

impl SpeakerLabeler {
    /// `wanted`는 구간의 결과가 아직 필요한지 실행하기 전에 묻는다.
    pub fn new(
        mut diarizer: Diarizer,
        wanted: impl Fn(i32) -> bool + Send + 'static,
        on_speakers: impl Fn(Speakers) + Send + 'static,
        on_second_look: impl Fn(SecondLook) + Send + 'static,
    ) -> Self {
        let max_speakers = diarizer.max_speakers();
        let mut numbers = Numbers::default();
        let run = move |job| {
            let (id, pcm, record, known, _waiting) = match job {
                LabelJob::Segment { id, pcm, record, known, waiting } => (id, pcm, record, known, waiting),
                LabelJob::Hear { id, pcm, record, waiting: _waiting } => {
                    if wanted(id) {
                        if numbers.enter(record, 0) {
                            diarizer.reset();
                        }
                        diarizer.hear(id, &pcm).unwrap_or_else(|e| error!("Verbatim", "{e}"));
                    }
                    return None;
                }
                LabelJob::CatchUp => {
                    let started = Instant::now();
                    if let Some(left) = diarizer.catch_up() {
                        info!("Verbatim", "second look wall={}ms left={left}ms", started.elapsed().as_millis());
                    }
                    return None;
                }
                LabelJob::Finish { record } => {
                    let started = Instant::now();
                    let segments = if numbers.record == Some(record) { diarizer.second_look() } else { Vec::new() };
                    let wall_ms = started.elapsed().as_millis() as u64;
                    info!("Verbatim", "second look finished wall={wall_ms}ms segments={}", segments.len());
                    return Some(Labeled::SecondLook(SecondLook { record, segments, wall_ms }));
                }
            };
            if !wanted(id) {
                return None;
            }
            let started = Instant::now();
            if numbers.enter(record, known) {
                diarizer.reset();
            }
            let mut turns = diarizer.label(id, &pcm).unwrap_or_else(|e| {
                error!("Verbatim", "{e}");
                numbers.restart();
                Vec::new()
            });
            numbers.assign(&mut turns);
            Some(Labeled::Speakers(Speakers { id, turns, wall_ms: started.elapsed().as_millis() as u64 }))
        };
        let deliver = move |labeled| match labeled {
            Labeled::Speakers(speakers) => on_speakers(speakers),
            Labeled::SecondLook(look) => on_second_look(look),
        };
        Self { jobs: Background::new("verbatim-diar", run, deliver), waiting: Waiting::default(), max_speakers }
    }

    /// 넣었지만 아직 처리하지 않은 구간의 수. 처리하고 있는 구간도 센다. 그만큼의 음성이 메모리에 있다.
    pub fn waiting(&self) -> usize {
        self.waiting.count()
    }

    /// 모델이 구분할 수 있는 화자 수.
    pub fn max_speakers(&self) -> usize {
        self.max_speakers
    }

    /// 구간을 넣는다. 화자는 `record`가 같은 구간끼리만 이어진다. `known`은 그 기록에서 이미 쓰고 있어 새 화자에게 줄 수 없는
    /// 가장 큰 번호다. 모델을 다시 연 뒤에 같은 기록에 이어 말할 때 필요하다.
    pub fn submit(&self, id: i32, pcm: Vec<f32>, record: u64, known: i32) {
        self.jobs.submit(LabelJob::Segment { id, pcm, record, known, waiting: self.waiting.enter() });
        self.jobs.submit(LabelJob::CatchUp);
    }

    /// 음성 파일의 구간을 넣는다. 구간마다의 화자는 전달하지 않고, [`finish`](Self::finish) 뒤에 한꺼번에 전달한다. 한 기록에서
    /// [`submit`](Self::submit)과 섞어 쓰지 않는다.
    pub fn hear(&self, id: i32, pcm: Vec<f32>, record: u64) {
        self.jobs.submit(LabelJob::Hear { id, pcm, record, waiting: self.waiting.enter() });
        self.jobs.submit(LabelJob::CatchUp);
    }

    /// 받아쓰기가 끝났다. 앞에 넣은 구간을 모두 처리한 뒤 한 번 더 구한 화자를 `on_second_look`으로 반드시 한 번 전달한다. 그 전에
    /// 객체를 버리면 전달하지 않는다. 같은 기록에 이어 말하고 다시 불러도 된다.
    pub fn finish(&self, record: u64) {
        self.jobs.submit(LabelJob::Finish { record });
    }

    /// 이 객체를 갖고 있지 않은 곳에서 [`finish`](Self::finish)를 부르는 손잡이.
    pub fn finisher(&self) -> Finisher {
        Finisher(self.jobs.handle())
    }
}

/// 받아쓰기가 끝났음을 [`SpeakerLabeler`]에 알린다.
pub struct Finisher(Handle<LabelJob>);

impl Finisher {
    /// [`SpeakerLabeler::finish`]와 같다. 이미 닫아 결과를 받을 수 없으면 false.
    pub fn finish(&self, record: u64) -> bool {
        self.0.submit(LabelJob::Finish { record })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_segment_waits_until_it_is_dropped() {
        let waiting = Waiting::default();
        let (first, second) = (waiting.enter(), waiting.enter());
        assert_eq!(waiting.count(), 2);
        drop(first);
        assert_eq!(waiting.count(), 1);
        drop(second);
        assert_eq!(waiting.count(), 0);
    }

    fn assigned(numbers: &mut Numbers, speakers: &[i32]) -> Vec<i32> {
        let mut turns: Vec<_> =
            speakers.iter().map(|&speaker| SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 }).collect();
        numbers.assign(&mut turns);
        turns.iter().map(|turn| turn.speaker).collect()
    }

    #[test]
    fn speakers_are_counted_for_each_record() {
        let mut numbers = Numbers::default();
        assert!(numbers.enter(10, 0));
        assert_eq!(assigned(&mut numbers, &[1, 2]), [1, 2]);
        assert!(!numbers.enter(10, 2));
        assert_eq!(assigned(&mut numbers, &[2]), [2]);
        assert!(numbers.enter(20, 0));
        assert_eq!(assigned(&mut numbers, &[1]), [1]);
    }

    #[test]
    fn a_number_is_not_given_to_another_person_when_the_model_starts_over() {
        // 두 명이 말한 기록에 모델을 다시 연 뒤 이어 말한다.
        let mut numbers = Numbers::default();
        assert!(numbers.enter(10, 2));
        assert_eq!(assigned(&mut numbers, &[1, 2]), [3, 4]);
        numbers.restart();
        assert_eq!(assigned(&mut numbers, &[1]), [5]);
    }
}
