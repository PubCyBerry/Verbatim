//! 프레임별 음성 확률로 발화 구간을 나눈다.

use std::collections::VecDeque;

use crate::audio::{CHUNK_SAMPLES, SAMPLE_RATE};

/// 구간 분할 설정.
///
/// [`max_speech_ms`](Self::max_speech_ms)는 모델이 한 번에 처리하는 길이보다 짧게 둔다. NPU용 encoder의 그래프는 30초, Cohere
/// Transcribe 2는 35초다.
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
    /// [`max_speech_ms`](Self::max_speech_ms)에서는 [`soft_max_silence_ms`](Self::soft_max_silence_ms)만 있으면 닫힌다. 그렇게 닫을
    /// 쉼의 뒤에 이어진 말이 [`min_speech_ms`](Self::min_speech_ms)보다 짧으면 버리지 않고 앞의 구간에 넣는다.
    pub soft_max_speech_ms: u32,
    pub soft_max_silence_ms: u32,
    /// 쉼이 없어도 이 길이에서 구간을 강제로 나눈다. 나누는 자리는 그 앞의 조용한 곳이다.
    pub max_speech_ms: u32,
    /// 모델이 모르는 속삭임도 [`Whispers`]로 찾는지 여부. 둘레의 소리도 구간이 되므로 가까이 대고 말할 때만 켠다.
    pub whispers: bool,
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
            max_speech_ms: 29_000,
            whispers: false,
        }
    }
}

/// 강제로 나눌 자리를 찾는 범위. 지금부터 [`SEARCH_MS`] 전까지 보되, 나눈 뒤의 구간이 [`REST_MS`]보다 짧아지지 않게 한다. 짧은
/// 구간에서는 말하지 않은 글이 나온다.
const SEARCH_MS: u32 = 3_000;
const REST_MS: u32 = 1_000;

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
    /// [`VadConfig::min_speech_ms`]보다 짧아서 버려졌다. 오디오 범위는 `start`부터 `end` 앞까지.
    Discard { id: i32, start: u64, end: u64 },
}

/// 둘레의 소음보다 이만큼(dB) 크면 소리가 난 것이다.
const LOUD_DB: f32 = 4.5;

/// 이보다 작은 소리(dBFS)는 모두 같게 본다. 마이크가 막혔을 때의 무음과 견주면 방의 소음도 크다.
const SILENT_DB: f32 = -70.0;

/// 둘레의 소음과 속삭인 양을 보는 시간. 소음은 그동안의 가장 작은 소리다.
const LOOK_MS: u32 = 5_000;

/// 속삭임 같은 소리가 [`LOOK_MS`] 동안 이만큼 쌓여야 속삭임으로 본다. 말 사이의 숨소리 하나는 0.6초를 넘지 않는다.
const ENOUGH_MS: u32 = 800;

/// 이웃한 샘플이 닮지 않은 정도가 이보다 크면 성대가 울리지 않는 소리다. 둘레에서 남이 말하는 소리와 콧노래는 이보다 작다.
const BREATHY: f32 = 0.2;

/// 숨이 마이크에 부딪히는 낮은 소리를 걷어 내는 필터의 계수. 155 Hz쯤부터 아래를 줄인다.
const LOW_CUT: f32 = 0.94;

/// 속삭임으로 본 프레임의 확률. [`VadConfig::threshold`]보다 커야 한다.
const WHISPERED: f32 = 0.5;

/// 말 찾기 모델이 모르는 속삭임을 찾는다.
///
/// 속삭임은 성대가 울리지 않아 모델이 말로 보지 않는 사람이 많다. 둘레의 소음보다 크고 성대가 울리지 않는 소리를 속삭임으로 본다. 자판이나 종이
/// 소리도 그렇지만, 음성 모델은 그런 구간에서 글을 적지 않는다. 크기만 보면 둘레에서 남이 말하는 소리까지 받아쓴다.
#[derive(Debug, Default)]
pub struct Whispers {
    /// 낮은 소리를 걷어 내는 필터 둘의 앞 입력과 앞 출력.
    filters: [(f32, f32); 2],
    /// 고르게 한 크기(dBFS).
    level: Option<f32>,
    /// 지난 [`LOOK_MS`] 동안의 `level`과, 그 프레임이 속삭임 같았는지 여부.
    recent: VecDeque<(f32, bool)>,
    /// 최근에 난 소리의 세기와, 이웃한 샘플끼리 곱한 것. 성대가 울리는 소리는 이웃한 샘플이 닮아 둘이 거의 같다.
    sound: (f32, f32),
    /// `recent`에서 속삭임 같은 프레임의 샘플 수.
    breathed: u64,
}

impl Whispers {
    /// 프레임 하나와 모델의 확률을 받아, 말일 확률을 돌려준다.
    pub fn accept(&mut self, frame: &[f32], prob: f32) -> f32 {
        let (mut power, mut alike, mut last) = (0.0, 0.0, self.filters[1].1);
        for &x in frame {
            let y = self.filters.iter_mut().fold(x, |x, (input, output)| {
                *output = x - *input + LOW_CUT * *output;
                *input = x;
                *output
            });
            (power, alike, last) = (power + y * y, alike + y * last, y);
        }
        let now = (10.0 * (power / frame.len() as f32).log10()).max(SILENT_DB);
        let level = self.level.map_or(now, |level| level + 0.35 * (now - level));
        self.level = Some(level);
        let floor = self.recent.iter().map(|(level, _)| *level).fold(level, f32::min);
        // 소리가 끝난 뒤에도 `level`은 천천히 내려온다. 그때의 소음은 세지 않는다.
        if now - floor >= LOUD_DB {
            self.sound.0 += 0.05 * (power - self.sound.0);
            self.sound.1 += 0.05 * (alike - self.sound.1);
        }
        // 속삭이는 말에도 낮은 숨소리가 섞이므로, 조용해질 때까지는 이어 본다.
        let was = self.recent.back().is_some_and(|(_, breathy)| *breathy);
        let breathy = level - floor >= LOUD_DB && (was || self.is_unvoiced());
        let samples = frame.len() as u64;
        self.recent.push_back((level, breathy));
        self.breathed += if breathy { samples } else { 0 };
        if self.recent.len() as u64 * samples > ms_to_samples(LOOK_MS)
            && let Some((_, true)) = self.recent.pop_front()
        {
            self.breathed -= samples;
        }
        if breathy && self.whispering() { prob.max(WHISPERED) } else { prob }
    }

    /// 구간이 열렸다. 그 전에 쉰 숨으로 구간을 속삭임으로 보지 않도록 소리를 새로 본다.
    pub fn open(&mut self) {
        self.sound = (0.0, 0.0);
    }

    /// 최근에 난 소리에서 성대가 울리지 않았는지 여부. 보통 말에도 "스"처럼 숨소리가 있지만 모음이 훨씬 세다.
    pub fn is_unvoiced(&self) -> bool {
        self.sound.0 - self.sound.1 > BREATHY * self.sound.0
    }

    /// 지금 속삭이는 중인지 여부. 숨소리 하나는 속삭임으로 보지 않는다.
    pub fn whispering(&self) -> bool {
        self.is_unvoiced() && self.breathed >= ms_to_samples(ENOUGH_MS)
    }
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
    /// 여기서 나눠도 되는 쉼이 시작된 위치와, 그 뒤에 말이 이어진 위치.
    pause: Option<(u64, u64)>,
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
    /// 지난 [`SEARCH_MS`] 동안의 음성 확률. 마지막이 지금 프레임이다.
    recent: VecDeque<f32>,
}

impl VadSegmenter {
    pub fn new(config: &VadConfig) -> Self {
        assert!(config.neg_threshold <= config.threshold, "neg_threshold must not exceed threshold");
        assert!(
            config.soft_max_speech_ms < config.max_speech_ms,
            "soft_max_speech_ms must be shorter than max_speech_ms"
        );
        assert!(config.max_speech_ms >= 2 * SEARCH_MS, "max_speech_ms must leave room to look for a quiet place");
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
            recent: VecDeque::new(),
        }
    }

    pub fn in_speech(&self) -> bool {
        self.open.is_some()
    }

    /// 말하는 중인지 여부. 구간이 열려 있어도 [`VadConfig::post_roll_ms`]만큼 조용했으면 false.
    pub fn talking(&self) -> bool {
        self.open.is_some_and(|open| open.silence_start.is_none_or(|at| self.processed - at < self.post_roll))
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
        self.recent.push_back(prob);
        if self.recent.len() as u64 * self.frame_samples > ms_to_samples(SEARCH_MS) {
            self.recent.pop_front();
        }

        let required = self.open.map_or(0, |open| self.required_silence(frame_start - open.start));
        let Some(open) = &mut self.open else {
            if prob < self.threshold {
                return Vec::new();
            }
            let start = frame_start.saturating_sub(self.pre_roll).max(self.last_end);
            return vec![self.open(frame_start, start)];
        };

        if prob >= self.threshold {
            if let Some(silence) = open.silence_start.take() {
                let length = frame_start - open.start;
                if frame_start - silence >= required || length >= self.hard_max {
                    open.pause = Some((silence, frame_start));
                }
            }
        } else if prob < self.neg_threshold && open.silence_start.is_none() {
            open.silence_start = Some(frame_start);
        }

        let open = *open;
        let length = frame_end - open.start;
        // 쉼이나 짧은 말이 끝나기를 기다릴 수 있는 길이.
        let full = length >= self.hard_max + self.min_speech;
        match (open.silence_start, open.pause) {
            (Some(silence), _) if full || frame_end - silence >= self.min_silence => {
                vec![self.close(open, silence, frame_end, full)]
            }
            // 앞의 쉼에서 닫는다. 이어진 말이 짧게 끝날 수 있는 동안에는 기다린다.
            (None, Some((silence, onset))) if full || frame_end - onset >= self.min_speech => {
                let end = self.close(open, silence, onset, length >= self.hard_max);
                vec![end, self.open(onset, onset.saturating_sub(self.pre_roll).max(self.last_end))]
            }
            // 쉼 없이 말이 이어지는 경우: 조금 전의 조용한 곳에서 자르고 거기서 다음 구간을 연다.
            (None, None) if length >= self.hard_max => {
                let at = self.quietest();
                self.last_end = at;
                self.last_speech_end = Some(at);
                let end = VadEvent::End { id: open.id, start: open.start, end: at, forced: true };
                vec![end, self.open(at, at)]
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

    /// 길이가 `length`인 구간을 나누는 데 필요한 침묵 길이. 긴 구간일수록 짧아진다.
    fn required_silence(&self, length: u64) -> u64 {
        let range = self.hard_max - self.soft_max;
        let over = length.saturating_sub(self.soft_max).min(range);
        self.min_silence - (self.min_silence - self.soft_max_silence) * over / range
    }

    /// 강제로 나눌 자리. 음성 확률이 가장 낮은 프레임의 시작이고, 같으면 가장 늦은 것이다.
    fn quietest(&self) -> u64 {
        let rest = ms_to_samples(REST_MS).div_ceil(self.frame_samples) as usize;
        // 끝에서부터 센 자리. 지금 프레임이 1이다.
        let frames = self.recent.iter().rev().zip(1..).skip(rest - 1);
        let (_, back) = frames.min_by(|a, b| a.0.total_cmp(b.0)).expect("the segment is longer than the search");
        self.processed - back * self.frame_samples
    }

    fn open(&mut self, onset: u64, start: u64) -> VadEvent {
        let id = self.next_id;
        self.next_id += 1;
        self.open = Some(Open { id, start, onset, silence_start: None, pause: None });
        let follows = self.last_speech_end.is_some_and(|end| onset - end < self.min_silence);
        VadEvent::Start { id, start, follows }
    }

    fn close(&mut self, open: Open, speech_end: u64, now: u64, forced: bool) -> VadEvent {
        self.open = None;
        let end = (speech_end + self.post_roll).min(now);
        if speech_end.saturating_sub(open.onset) < self.min_speech {
            return VadEvent::Discard { id: open.id, start: open.start, end };
        }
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
        assert!(matches!(run.events[..], [VadEvent::Start { id: 0, .. }, VadEvent::Discard { id: 0, .. }]));
    }

    #[test]
    fn talking_ends_once_the_post_roll_is_quiet() {
        let mut run = Run::new();
        assert!(!run.segmenter.talking());
        run.feed(0.9, 20);
        assert!(run.segmenter.talking());
        // 낱말 사이의 짧은 쉼은 아직 말하는 중이다.
        let quiet = ms_to_samples(run.config.post_roll_ms).div_ceil(FRAME);
        run.feed(0.0, quiet - 1);
        assert!(run.segmenter.talking());
        run.feed(0.0, 1);
        assert!(!run.segmenter.talking() && run.segmenter.in_speech(), "the segment is still open");
        run.feed(0.9, 1);
        assert!(run.segmenter.talking());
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
        // 확률이 모두 같으면 다음 구간에 1초를 남기는 가장 늦은 자리에서 나뉜다.
        let rest = ms_to_samples(REST_MS).div_ceil(FRAME);
        assert_eq!(ends[0], (0, (max.div_ceil(FRAME) - rest) * FRAME, true));
        // 다음 구간은 앞 구간이 끝난 자리에서 바로 시작한다.
        assert_eq!(ends[0].1, ends[1].0);
        assert_eq!(ends[1].1, ends[2].0);
        assert_eq!((ends[2].1, ends[2].2), (total * FRAME, false));
        assert!(ends.iter().all(|(start, end, _)| end - start < max + FRAME));
    }

    #[test]
    fn continuous_speech_is_split_at_the_quietest_frame() {
        let limit = ms_to_samples(VadConfig::default().max_speech_ms).div_ceil(FRAME);
        // 끝에서부터 센 자리와 그 프레임의 확률. 나뉘는 자리는 1초 전부터 3초 전까지에서 가장 조용한 프레임이다.
        for (quiet, expected) in [
            (&[(62, 0.5)][..], 62),
            (&[(80, 0.6), (50, 0.5), (40, 0.55)], 50),
            (&[(70, 0.5), (45, 0.5)], 45),
            // 1초보다 가깝거나 3초보다 먼 곳은 보지 않는다.
            (&[(20, 0.4), (90, 0.8)], 90),
            (&[(120, 0.4), (33, 0.8)], 33),
        ] {
            let mut run = Run::new();
            for back in (1..=limit).rev() {
                let prob = quiet.iter().find(|(at, _)| *at == back).map_or(0.9, |(_, prob)| *prob);
                run.feed(prob, 1);
            }
            let at = (limit - expected) * FRAME;
            assert_eq!(run.ends(), [(0, at, true)], "{quiet:?}");
            assert_eq!(run.events.last(), Some(&VadEvent::Start { id: 1, start: at, follows: true }));
        }
    }

    #[test]
    fn speech_that_ends_right_after_a_split_leaves_more_than_a_second() {
        let limit = ms_to_samples(VadConfig::default().max_speech_ms).div_ceil(FRAME);
        for more in [0, 1, 8, 16] {
            let mut run = Run::new();
            run.feed(0.9, limit + more);
            run.feed(0.0, 40);
            let ends = run.ends();
            assert_eq!(ends.len(), 2, "{more}");
            assert_eq!(ends[1].0, ends[0].1);
            assert!(ends[1].1 - ends[1].0 > ms_to_samples(1_000));
        }
    }

    #[test]
    fn no_segment_is_longer_than_the_models_take_at_once() {
        // 되풀이되는 확률의 모양. 소리가 작은 말, 짧은 쉼, 앞에 침묵이 있는 말을 섞는다.
        let mut seed = 7_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        for case in 0..60 {
            let mut run = Run::new();
            run.feed(0.0, case % 12);
            let floor = [0.0, 0.2, 0.34, 0.36, 0.5][case as usize % 5];
            for _ in 0..frames(100_000) {
                let prob = if random() < 0.1 { floor + (1.0 - floor) * random() } else { 0.9 };
                run.feed(prob, 1);
            }
            run.flush(run.segmenter.processed_samples());
            let ends = run.ends();
            assert!(ends.len() > 2);
            for (index, (start, end, _)) in ends.iter().enumerate() {
                // NPU용 encoder는 mel 프레임(160샘플) 3,000개까지 받는다.
                assert!(end - start <= 472_000, "{case} {index}: {}", end - start);
                assert!(index == 0 || *start >= ends[index - 1].1);
            }
        }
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
        // 최대 길이 1초 전에는 평소의 절반보다 짧은 침묵에서도 나뉜다. 이어진 말이 버릴 만큼 짧지 않은 것을 보고 닫는다.
        run.feed(0.0, frames(run.config.min_silence_ms) / 2);
        run.feed(0.9, frames(run.config.min_speech_ms));
        assert!(run.ends().is_empty());
        run.feed(0.9, 1);

        assert_eq!(run.segmenter.current().map(|(id, _)| id), Some(1));
        let (start, end, forced) = run.ends()[0];
        assert!(!forced);
        assert!(end - start < ms_to_samples(run.config.max_speech_ms));
    }

    #[test]
    fn a_short_word_after_a_short_pause_stays_in_the_long_segment() {
        let config = VadConfig::default();
        // 말의 길이, 쉼, 짧은 말. 마지막 둘은 최대 길이에 닿을 때 쉬고 있거나 짧은 말을 하고 있다.
        for (speech, pause, word) in
            [(22_000, 384, 224), (28_000, 200, 100), (28_800, 224, 64), (28_600, 300, 224), (28_900, 160, 96)]
        {
            for stopped in [false, true] {
                let mut run = Run::new();
                let (speech, pause, word) = (frames(speech), frames(pause), frames(word));
                run.feed(0.9, speech);
                run.feed(0.0, pause);
                run.feed(0.9, word);
                let said = (speech + pause + word) * FRAME;
                if stopped {
                    run.flush(said);
                } else {
                    run.feed(0.0, 40);
                }
                let ends = run.ends();
                assert_eq!(ends.len(), 1, "{speech} {pause} {word}");
                assert!(ends[0].1 >= said, "{speech} {pause} {word}");
                assert!(!run.events.iter().any(|event| matches!(event, VadEvent::Discard { .. })));
                assert!(ends[0].1 <= ms_to_samples(config.max_speech_ms + config.min_speech_ms) + FRAME);
            }
        }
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

    /// `ms`마다 성대가 울리는 소리(`voiced`)나 숨소리를 그 크기(dBFS)로 내고, 모델의 확률이 `prob`일 때의 구간(ms).
    fn whispered(sounds: &[(u32, f32, bool)], prob: impl Fn(u64) -> f32) -> Vec<(u64, u64)> {
        let (mut run, mut whispers, mut seed, mut at) = (Run::new(), Whispers::default(), 1_u32, 0_u32);
        for &(ms, db, voiced) in sounds {
            let loud = 10_f32.powf(db / 20.0);
            for _ in 0..frames(ms) {
                let sample = |_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    at += 1;
                    let noise = (seed >> 8) as f32 / (1 << 23) as f32 - 1.0;
                    let voice = (at as f32 * 300.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin();
                    // 실효값을 같게 한다.
                    loud * if voiced { voice * 2_f32.sqrt() } else { noise * 3_f32.sqrt() }
                };
                let frame: Vec<f32> = (0..CHUNK_SAMPLES).map(sample).collect();
                let prob = whispers.accept(&frame, prob(run.segmenter.processed_samples()));
                run.feed(prob, 1);
            }
        }
        run.flush(run.segmenter.processed_samples());
        run.ends().into_iter().map(|(start, end, _)| (start / 16, end / 16)).collect()
    }

    #[test]
    fn a_whisper_the_model_does_not_know_is_found() {
        // 조용한 방에서 12 dB 큰 속삭임. 보통 목소리보다 20 dB쯤 작다.
        let said = [(2_000, -58.0), (1_500, -46.0), (1_500, -58.0), (2_000, -45.0), (1_500, -58.0)];
        let found = whispered(&said.map(|(ms, db)| (ms, db, false)), |_| 0.02);
        assert_eq!(found.len(), 2, "{found:?}");
        let (first, second) = (found[0], found[1]);
        // 처음에는 충분히 들은 뒤에 열린다. 앞부분은 세션이 음성 모델에 함께 들려준다.
        assert!(first.0 < 3_000 && first.1 > 3_400 && second.0 < 5_300 && second.1 > 6_900, "{found:?}");
    }

    #[test]
    fn steady_sounds_and_voices_around_are_not_whispers() {
        // 조용한 방, 선풍기, 막힌 마이크, 조금씩 커지는 소음, 둘레에서 남이 말하는 소리, 말 사이의 숨소리.
        let louder: Vec<(u32, f32, bool)> = (0..20).map(|i| (1_000, -58.0 + i as f32 * 0.8, false)).collect();
        let around = [(2_000, -58.0, false), (1_500, -40.0, true), (1_500, -58.0, false), (2_000, -35.0, true)];
        let breaths = [
            (2_000, -58.0, false),
            (500, -40.0, false),
            (5_000, -58.0, false),
            (600, -40.0, false),
            (2_000, -58.0, false),
        ];
        for sounds in [
            &[(20_000, -60.0, false)][..],
            &[(20_000, -35.0, false)],
            &[(5_000, -200.0, false)],
            &louder,
            &around,
            &breaths,
        ] {
            assert_eq!(whispered(sounds, |_| 0.02), [], "{sounds:?}");
        }
    }

    #[test]
    fn a_voice_the_model_knows_is_cut_by_the_model_alone() {
        // 말끝의 울림이 커도 모델이 말이 끝났다고 보면 닫는다.
        let said = [(1_000, -58.0, false), (2_000, -25.0, true), (900, -40.0, true), (3_000, -58.0, false)];
        let found = whispered(&said, |at| if (16_000..48_000).contains(&at) { 0.95 } else { 0.01 });
        assert!(found.len() == 1 && found[0].1 < 3_300, "{found:?}");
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
