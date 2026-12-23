//! 프레임별 음성 확률로 발화 구간을 나눈다.

use crate::audio::{CHUNK_SAMPLES, SAMPLE_RATE};

/// 구간 분할 설정.
///
/// Cohere Transcribe 2는 한 번에 35초까지 한 조각으로 처리하므로 [`max_speech_ms`](Self::max_speech_ms)는 그보다 짧게 둔다.
#[derive(Clone, Debug, PartialEq)]
pub struct VadConfig {
    pub frame_samples: usize,
    /// 이 확률 이상인 프레임에서 발화가 시작된다.
    pub threshold: f32,
    /// 발화 중 이 확률 미만인 프레임을 침묵으로 센다.
    pub neg_threshold: f32,
    /// 이보다 짧은 발화는 버린다.
    pub min_speech_ms: u32,
    /// 침묵이 이만큼 이어지면 구간을 닫는다.
    pub min_silence_ms: u32,
    /// 발화 시작점 앞에 붙이는 오디오 길이.
    pub pre_roll_ms: u32,
    /// 마지막 발화 프레임 뒤에 붙이는 오디오 길이.
    pub post_roll_ms: u32,
    /// 구간이 이 길이를 넘으면 구간을 닫는 데 필요한 침묵 길이를 줄이기 시작한다.
    /// [`max_speech_ms`](Self::max_speech_ms)에 가까워질수록 짧은 쉼에서도 닫히고,
    /// [`max_speech_ms`](Self::max_speech_ms)에서는 [`soft_max_silence_ms`](Self::soft_max_silence_ms)만 있으면 닫힌다.
    pub soft_max_speech_ms: u32,
    pub soft_max_silence_ms: u32,
    /// 쉼이 없어도 이 길이에서 구간을 강제로 나눈다.
    pub max_speech_ms: u32,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            frame_samples: CHUNK_SAMPLES,
            threshold: 0.5,
            neg_threshold: 0.35,
            min_speech_ms: 250,
            min_silence_ms: 600,
            pre_roll_ms: 250,
            post_roll_ms: 200,
            soft_max_speech_ms: 15_000,
            soft_max_silence_ms: 150,
            max_speech_ms: 30_000,
        }
    }
}

pub fn ms_to_samples(ms: u32) -> u64 {
    u64::from(ms) * SAMPLE_RATE as u64 / 1000
}

/// 구간 번호는 [`VadSegmenter`] 하나 안에서 0부터 센다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VadEvent {
    /// 발화가 시작됐다. `start`는 pre-roll을 포함한 구간 시작 위치. `follows`는 앞 구간의 말이 끊기지 않고 이어진 경우다. 말이
    /// 길어서 [`VadConfig::min_silence_ms`]보다 짧은 쉼이나 말하는 도중에 나뉘었다.
    Start { id: i32, start: u64, follows: bool },
    /// 구간이 닫혔다. 오디오 범위는 `start`부터 `end` 앞까지. `forced`는 최대 길이 때문에 나뉜 경우.
    End { id: i32, start: u64, end: u64, forced: bool },
    /// [`VadConfig::min_speech_ms`]보다 짧아서 버려졌다.
    Discard { id: i32 },
}

/// 지금 열려 있는 구간.
#[derive(Clone, Copy, Debug)]
struct Open {
    id: i32,
    /// 구간의 시작 위치(pre-roll 포함).
    start: u64,
    /// 첫 발화 프레임의 위치.
    onset: u64,
    silence_start: Option<u64>,
}

/// 프레임별 음성 확률을 받아 발화 구간을 만든다. Silero의 `get_speech_timestamps`와 같은
/// 히스테리시스(threshold / neg_threshold) 규칙을 스트리밍으로 적용하고, 받아쓰기에 맞게
/// pre-roll과 최대 길이 분할을 더했다.
///
/// 샘플 위치는 스트림 시작부터 센 절대 위치이며, n번째 프레임은 `n * frame_samples`부터 한 프레임 길이를 덮는다.
#[derive(Debug)]
pub struct VadSegmenter {
    threshold: f32,
    neg_threshold: f32,
    frame_samples: u64,
    min_speech: u64,
    min_silence: u64,
    pre_roll: u64,
    post_roll: u64,
    soft_max: u64,
    soft_max_silence: u64,
    hard_max: u64,
    processed: u64,
    next_id: i32,
    open: Option<Open>,
    last_end: u64,
    /// 마지막으로 닫은 구간에서 말이 끝난 위치.
    last_speech_end: Option<u64>,
}

impl VadSegmenter {
    pub fn new(config: &VadConfig) -> Self {
        assert!(config.neg_threshold <= config.threshold, "neg_threshold must not exceed threshold");
        assert!(
            config.soft_max_speech_ms < config.max_speech_ms,
            "soft_max_speech_ms must be shorter than max_speech_ms"
        );
        let min_silence = ms_to_samples(config.min_silence_ms);
        Self {
            threshold: config.threshold,
            neg_threshold: config.neg_threshold,
            frame_samples: config.frame_samples as u64,
            min_speech: ms_to_samples(config.min_speech_ms),
            min_silence,
            pre_roll: ms_to_samples(config.pre_roll_ms),
            post_roll: ms_to_samples(config.post_roll_ms),
            soft_max: ms_to_samples(config.soft_max_speech_ms),
            soft_max_silence: ms_to_samples(config.soft_max_silence_ms).min(min_silence),
            hard_max: ms_to_samples(config.max_speech_ms),
            processed: 0,
            next_id: 0,
            open: None,
            last_end: 0,
            last_speech_end: None,
        }
    }

    pub fn in_speech(&self) -> bool {
        self.open.is_some()
    }

    /// 열려 있는 구간의 번호와 시작 위치(pre-roll 포함).
    pub fn current(&self) -> Option<(i32, u64)> {
        self.open.map(|open| (open.id, open.start))
    }

    /// 지금까지 처리한 샘플 수.
    pub fn processed_samples(&self) -> u64 {
        self.processed
    }

    /// 다음 프레임의 음성 확률을 넣는다. 구간이 열리거나 닫히면 그 내용을 순서대로 돌려준다.
    pub fn accept(&mut self, prob: f32) -> Vec<VadEvent> {
        let frame_start = self.processed;
        let frame_end = frame_start + self.frame_samples;
        self.processed = frame_end;

        let Some(open) = &mut self.open else {
            if prob < self.threshold {
                return Vec::new();
            }
            let start = frame_start.saturating_sub(self.pre_roll).max(self.last_end);
            return vec![self.open(frame_start, start)];
        };

        if prob >= self.threshold {
            open.silence_start = None;
        } else if prob < self.neg_threshold && open.silence_start.is_none() {
            open.silence_start = Some(frame_start);
        }

        let open = *open;
        let length = frame_end - open.start;
        match open.silence_start {
            Some(silence) if frame_end - silence >= self.required_silence(length) => {
                vec![self.close(open, silence, frame_end, false)]
            }
            // 짧은 쉼 한가운데라면 그 쉼에서 닫는다.
            Some(silence) if length >= self.hard_max => vec![self.close(open, silence, frame_end, true)],
            // 쉼 없이 말이 이어지는 경우: 여기서 자르고 바로 다음 구간을 연다.
            None if length >= self.hard_max => {
                self.last_end = frame_end;
                self.last_speech_end = Some(frame_end);
                let end = VadEvent::End { id: open.id, start: open.start, end: frame_end, forced: true };
                vec![end, self.open(frame_end, frame_end)]
            }
            _ => Vec::new(),
        }
    }

    /// 입력이 끝났을 때 호출한다. 열려 있는 구간이 있으면 `total_samples`에서 닫는다.
    pub fn flush(&mut self, total_samples: u64) -> Option<VadEvent> {
        let open = self.open?;
        let end = open.silence_start.unwrap_or(total_samples);
        Some(self.close(open, end, total_samples.max(end), false))
    }

    /// 길이가 `length`인 구간을 닫는 데 필요한 침묵 길이. 긴 구간일수록 짧아진다.
    fn required_silence(&self, length: u64) -> u64 {
        let range = self.hard_max - self.soft_max;
        let over = length.saturating_sub(self.soft_max).min(range);
        self.min_silence - (self.min_silence - self.soft_max_silence) * over / range
    }

    fn open(&mut self, onset: u64, start: u64) -> VadEvent {
        let id = self.next_id;
        self.next_id += 1;
        self.open = Some(Open { id, start, onset, silence_start: None });
        let follows = self.last_speech_end.is_some_and(|end| onset - end < self.min_silence);
        VadEvent::Start { id, start, follows }
    }

    fn close(&mut self, open: Open, speech_end: u64, now: u64, forced: bool) -> VadEvent {
        self.open = None;
        if speech_end.saturating_sub(open.onset) < self.min_speech {
            return VadEvent::Discard { id: open.id };
        }
        let end = (speech_end + self.post_roll).min(now);
        self.last_end = end;
        self.last_speech_end = Some(speech_end);
        VadEvent::End { id: open.id, start: open.start, end, forced }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Run {
        config: VadConfig,
        segmenter: VadSegmenter,
        events: Vec<VadEvent>,
    }

    impl Run {
        fn new() -> Self {
            let config = VadConfig::default();
            Self { segmenter: VadSegmenter::new(&config), config, events: Vec::new() }
        }

        fn feed(&mut self, prob: f32, frames: u64) {
            for _ in 0..frames {
                self.events.extend(self.segmenter.accept(prob));
            }
        }

        fn flush(&mut self, total: u64) {
            self.events.extend(self.segmenter.flush(total));
        }

        /// 닫힌 구간의 (시작, 끝, forced).
        fn ends(&self) -> Vec<(u64, u64, bool)> {
            self.events
                .iter()
                .filter_map(|e| match *e {
                    VadEvent::End { start, end, forced, .. } => Some((start, end, forced)),
                    _ => None,
                })
                .collect()
        }
    }

    const FRAME: u64 = CHUNK_SAMPLES as u64;

    fn frames(ms: u32) -> u64 {
        ms_to_samples(ms) / FRAME
    }

    #[test]
    fn speech_between_silences_becomes_one_segment_with_padding() {
        let mut run = Run::new();
        run.feed(0.0, 10);
        run.feed(0.9, 30);
        run.feed(0.0, 30);

        let start = 10 * FRAME - ms_to_samples(run.config.pre_roll_ms);
        let end = 40 * FRAME + ms_to_samples(run.config.post_roll_ms);
        let closed = VadEvent::End { id: 0, start, end, forced: false };
        assert_eq!(run.events, [VadEvent::Start { id: 0, start, follows: false }, closed]);
        assert!(!run.segmenter.in_speech());
    }

    #[test]
    fn pre_roll_is_clamped_to_the_start_of_the_stream() {
        let mut run = Run::new();
        run.feed(0.9, 30);
        assert_eq!(run.events, [VadEvent::Start { id: 0, start: 0, follows: false }]);
        assert_eq!(run.segmenter.current(), Some((0, 0)));
    }

    #[test]
    fn segment_closes_only_after_min_silence() {
        let mut run = Run::new();
        run.feed(0.9, 30);
        let needed = ms_to_samples(run.config.min_silence_ms).div_ceil(FRAME);
        run.feed(0.0, needed - 1);
        assert!(run.segmenter.in_speech());
        run.feed(0.0, 1);
        assert!(!run.segmenter.in_speech());
    }

    #[test]
    fn short_blip_is_discarded() {
        let mut run = Run::new();
        run.feed(0.0, 10);
        run.feed(0.9, 3);
        run.feed(0.0, 40);
        assert!(matches!(run.events[..], [VadEvent::Start { id: 0, .. }, VadEvent::Discard { id: 0 }]));
    }

    #[test]
    fn pause_shorter_than_min_silence_does_not_split() {
        let mut run = Run::new();
        run.feed(0.9, 30);
        run.feed(0.0, frames(run.config.min_silence_ms) - 2);
        run.feed(0.9, 30);
        run.feed(0.0, 40);
        assert_eq!(run.ends().len(), 1);
        assert_eq!(run.ends()[0].0, 0);
    }

    #[test]
    fn probability_between_the_two_thresholds_keeps_the_segment_open() {
        let mut run = Run::new();
        run.feed(0.9, 30);
        // neg_threshold 이상이면 침묵으로 세지 않는다.
        run.feed(0.4, 100);
        assert!(run.segmenter.in_speech());
        assert_eq!(run.events.len(), 1);
    }

    #[test]
    fn probability_between_the_two_thresholds_does_not_start_a_segment() {
        let mut run = Run::new();
        run.feed(0.4, 100);
        assert!(run.events.is_empty());
    }

    #[test]
    fn continuous_speech_is_split_at_max_length_without_gaps() {
        let mut run = Run::new();
        let total = frames(70_000);
        run.feed(0.9, total);
        run.flush(run.segmenter.processed_samples());

        let max = ms_to_samples(run.config.max_speech_ms);
        let ends = run.ends();
        assert_eq!(ends.len(), 3);
        // 최대 길이를 넘긴 첫 프레임의 끝에서 나뉜다.
        assert_eq!(ends[0], (0, max.div_ceil(FRAME) * FRAME, true));
        // 다음 구간은 앞 구간이 끝난 자리에서 바로 시작한다.
        assert_eq!(ends[0].1, ends[1].0);
        assert_eq!(ends[1].1, ends[2].0);
        assert_eq!((ends[2].1, ends[2].2), (total * FRAME, false));
        assert!(ends.iter().all(|(start, end, _)| end - start < max + FRAME));
    }

    #[test]
    fn a_segment_follows_the_one_before_unless_a_full_pause_is_between() {
        let config = VadConfig::default();
        let near_max = frames(config.max_speech_ms) - frames(1_000);
        let (short, full) = (frames(config.min_silence_ms) / 2, frames(config.min_silence_ms) + 1);
        // 말하는 도중에, 짧은 쉼에서, 온전한 쉼에서 나뉜 경우.
        for (speech, pause, expected) in [(frames(31_000), 0, true), (near_max, short, true), (near_max, full, false)] {
            let mut run = Run::new();
            run.feed(0.9, speech);
            run.feed(0.0, pause);
            run.feed(0.9, 30);
            let starts = run.events.iter().filter_map(|event| match event {
                VadEvent::Start { follows, .. } => Some(*follows),
                _ => None,
            });
            assert_eq!(starts.collect::<Vec<_>>(), [false, expected], "{speech} {pause}");
        }
    }

    #[test]
    fn pause_that_is_too_short_right_after_soft_max_does_not_split() {
        let mut run = Run::new();
        run.feed(0.9, frames(run.config.soft_max_speech_ms) + 10);
        run.feed(0.0, frames(run.config.min_silence_ms) / 2);
        assert!(run.segmenter.in_speech());
    }

    #[test]
    fn long_segment_closes_on_a_short_pause_near_max_length() {
        let mut run = Run::new();
        run.feed(0.9, frames(run.config.max_speech_ms) - frames(1_000));
        // 최대 길이 1초 전에는 평소의 절반보다 짧은 침묵으로도 닫힌다.
        run.feed(0.0, frames(run.config.min_silence_ms) / 2);

        assert!(!run.segmenter.in_speech());
        let (start, end, forced) = run.ends()[0];
        assert!(!forced);
        assert!(end - start < ms_to_samples(run.config.max_speech_ms));
    }

    #[test]
    fn flush_closes_the_open_segment_at_the_given_position() {
        let mut run = Run::new();
        run.feed(0.0, 5);
        run.feed(0.9, 20);
        let total = 25 * FRAME + 100;
        run.flush(total);
        assert_eq!(run.ends()[0].1, total);
        assert!(!run.segmenter.in_speech());
    }

    #[test]
    fn flush_without_speech_emits_nothing() {
        let mut run = Run::new();
        run.feed(0.0, 50);
        run.flush(50 * FRAME);
        assert!(run.events.is_empty());
    }

    #[test]
    fn segments_never_overlap() {
        // 뒤 구간의 pre-roll이 앞 구간의 끝을 넘어가지 않아야 한다.
        let mut run = Run::new();
        run.feed(0.9, 30);
        run.feed(0.0, frames(run.config.min_silence_ms) + 1);
        run.feed(0.9, 30);
        run.feed(0.0, 40);

        let ends = run.ends();
        assert_eq!(ends.len(), 2);
        assert!(ends[1].0 >= ends[0].1);
        assert!(run.events.contains(&VadEvent::Start { id: 1, start: ends[1].0, follows: false }));
    }
}
