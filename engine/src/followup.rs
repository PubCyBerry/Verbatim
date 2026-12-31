//! 전사가 끝난 구간에 단어 타임스탬프와 화자를 붙인다.
//!
//! 둘 다 전사와 다른 스레드에서 실행하므로 전사 결과는 기다리지 않고 먼저 전달된다. 객체를 버리면 실행 중인 구간이
//! 끝날 때까지 기다린 뒤 모델을 닫는다.

use std::{sync::Arc, time::Instant};

use verbatim_core::speaker::{SpeakerTurn, Word};

use crate::{
    asr::Asr,
    background::{Background, Handle},
    diarizer::{Diarizer, Span},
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

struct LabelJob {
    id: i32,
    pcm: Vec<f32>,
    record: u64,
    known: i32,
    _waiting: Arc<()>,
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

impl SpeakerLabeler {
    /// `wanted`는 구간의 결과가 아직 필요한지 실행하기 전에 묻는다.
    pub fn new(
        mut diarizer: Diarizer,
        wanted: impl Fn(i32) -> bool + Send + 'static,
        on_speakers: impl Fn(Speakers) + Send + 'static,
    ) -> Self {
        let max_speakers = diarizer.max_speakers();
        let mut numbers = Numbers::default();
        let run = move |job| {
            let LabelJob { id, pcm, record, known, _waiting } = job;
            if !wanted(id) {
                return None;
            }
            let started = Instant::now();
            if numbers.enter(record, known) {
                diarizer.reset();
            }
            let mut turns = diarizer.label(&pcm).unwrap_or_else(|e| {
                error!("Verbatim", "{e}");
                numbers.restart();
                Vec::new()
            });
            numbers.assign(&mut turns);
            Some(Speakers { id, turns, wall_ms: started.elapsed().as_millis() as u64 })
        };
        Self { jobs: Background::new("verbatim-diar", run, on_speakers), waiting: Waiting::default(), max_speakers }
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
        self.jobs.submit(LabelJob { id, pcm, record, known, _waiting: self.waiting.enter() });
    }
}

/// 구간으로 자르지 않은 소리를 처음부터 끝까지 듣고 누가 말했는지 구한다.
///
/// 말소리가 있는 구간만 이어 넣으면 모델이 말과 말 사이의 쉼을 듣지 못해, 한 사람을 둘로 나누는 일이 잦다.
pub struct SoundListener {
    jobs: Background<SoundJob>,
    waiting: Waiting,
}

enum SoundJob {
    Sound(Vec<f32>, Arc<()>),
    Finish(Vec<Span>),
}

/// 구간마다의 화자. 듣지 못했으면 비어 있다.
///
/// 화자 번호는 구간마다 따로 구한 것과 다르게 매겨지므로 [`renumber`](verbatim_core::speaker::renumber)로 맞춰 쓴다.
pub type Found = Vec<(i32, Vec<SpeakerTurn>)>;

impl SoundListener {
    /// `diarizer`는 [`Diarizer::listening`]으로 만든 것이다. `on_found`는 [`Finisher::finish`]를 부를 때마다 한 번 불린다.
    pub fn new(mut diarizer: Diarizer, on_found: impl Fn(Found) + Send + 'static) -> Self {
        let run = move |job| match job {
            SoundJob::Sound(pcm, _waiting) => {
                diarizer.listen(&pcm).unwrap_or_else(|e| error!("Verbatim", "{e}"));
                None
            }
            SoundJob::Finish(spans) => {
                let started = Instant::now();
                let found = diarizer.speakers(&spans);
                info!(
                    "Verbatim",
                    "speakers of the sound: {} segments, last step {}ms",
                    found.len(),
                    started.elapsed().as_millis()
                );
                Some(found)
            }
        };
        Self { jobs: Background::new("verbatim-diar", run, on_found), waiting: Waiting::default() }
    }

    /// 넣었지만 아직 듣지 않은 조각의 수. 그만큼의 소리가 메모리에 있다.
    pub fn waiting(&self) -> usize {
        self.waiting.count()
    }

    /// 소리를 이어 넣는다.
    pub fn hear(&self, pcm: Vec<f32>) {
        self.jobs.submit(SoundJob::Sound(pcm, self.waiting.enter()));
    }

    /// 이 객체를 갖고 있지 않은 곳에서 끝났음을 알리는 손잡이.
    pub fn finisher(&self) -> Finisher {
        Finisher(self.jobs.handle())
    }
}

/// 소리가 끝났음을 [`SoundListener`]에 알린다.
pub struct Finisher(Handle<SoundJob>);

impl Finisher {
    /// 앞에 넣은 소리를 모두 들은 뒤 `spans`의 화자를 전달하게 한다. 이미 닫아 결과를 받을 수 없으면 false.
    pub fn finish(&self, spans: Vec<Span>) -> bool {
        self.0.submit(SoundJob::Finish(spans))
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
