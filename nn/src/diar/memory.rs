//! 화자마다의 목소리를 담아 두는 기억(NVIDIA NeMo의 AOSC speaker cache).
//!
//! 최근 프레임은 `recent`에 두었다가 넘치면 `kept`로 옮기고, `kept`도 넘치면 화자마다 목소리가 가장 뚜렷한 프레임만 남긴다.
//! 화자의 번호는 `kept`에 놓인 순서로 정해지므로, 모델은 앞에서 말한 사람에게 같은 번호를 준다.

use std::cmp::Ordering;

use crate::{Result, gguf::Gguf};

/// 이보다 큰 확률이면 말하는 것으로 본다.
pub const ACTIVE: f32 = 0.5;

#[derive(Clone, Debug)]
pub struct MemoryConfig {
    pub speakers: usize,
    /// 프레임 하나의 값의 수.
    pub width: usize,
    /// 남겨 두는 프레임의 수.
    kept: usize,
    recent: usize,
    /// `recent`가 넘칠 때 한 번에 옮기는 프레임의 수.
    moved: usize,
    /// 화자마다 뒤에 붙이는 침묵 프레임의 수.
    silent: usize,
    /// 로그를 구하기 전에 확률을 올리는 하한.
    floor: f32,
    /// 최근 프레임의 점수에 더하는 값.
    latest_boost: f32,
    /// 화자마다 먼저 고르는 프레임의 비율.
    strong: f32,
    weak: f32,
    /// 다른 화자와 겹치는 프레임을 버리는 데 필요한, 혼자 말한 프레임의 비율.
    alone: f32,
}

impl MemoryConfig {
    /// 파일에 있는 설정은 지연이 가장 긴 실행 방법의 값이다. 기억 옆에 두는 최근 프레임이 가장 적어 한 번 실행하는 비용이
    /// 가장 작다.
    pub fn read(gguf: &Gguf, width: usize) -> Result<Self> {
        let key = |name: &str| format!("stt.nemotron3_diar.{name}");
        let size = |name: &str| gguf.size(&key(name));
        let rate = |name: &str| gguf.f32(&key(&format!("aosc.{name}")));
        let config = Self {
            speakers: size("max_speakers")?,
            width,
            kept: size("stream.spkcache_len")?,
            recent: size("stream.fifo_len")?,
            moved: size("stream.spkcache_update_period")?,
            silent: size("aosc.spkcache_sil_frames_per_spk")?,
            floor: rate("pred_score_threshold")?,
            latest_boost: rate("scores_boost_latest")?,
            strong: rate("strong_boost_rate")?,
            weak: rate("weak_boost_rate")?,
            alone: rate("min_pos_scores_rate")?,
        };
        if config.speakers == 0 || config.kept / config.speakers <= config.silent {
            return Err("the speaker memory is too small".into());
        }
        Ok(config)
    }
}

/// 프레임의 값과 화자마다의 확률. `values`는 `[프레임][width]`, `probs`는 `[프레임][speakers]`다.
#[derive(Clone, Default)]
struct Frames {
    values: Vec<f32>,
    probs: Vec<f32>,
}

#[derive(Clone)]
pub struct Memory {
    config: MemoryConfig,
    /// 침묵을 나타내는 학습된 값.
    silence: Vec<f32>,
    kept: Frames,
    recent: Frames,
    /// `kept`를 줄인 적이 있는지. 그 뒤로는 `kept`의 확률을 다시 구하지 않는다.
    reduced: bool,
}

impl Memory {
    pub fn new(config: MemoryConfig, silence: Vec<f32>) -> Self {
        assert_eq!(silence.len(), config.width);
        Self { config, silence, kept: Frames::default(), recent: Frames::default(), reduced: false }
    }

    /// 설정이 같고 비어 있는 기억.
    pub fn fresh(&self) -> Self {
        Self::new(self.config.clone(), self.silence.clone())
    }

    pub fn resize(&mut self, recent: usize, moved: usize, kept: Option<usize>) {
        (self.config.recent, self.config.moved) = (recent, moved);
        self.config.kept = kept.unwrap_or(self.config.kept);
    }

    pub fn clear(&mut self) {
        self.kept = Frames::default();
        self.recent = Frames::default();
        self.reduced = false;
    }

    /// 기억하는 프레임의 수.
    pub fn len(&self) -> usize {
        (self.kept.values.len() + self.recent.values.len()) / self.config.width
    }

    /// 새 음성 앞에 놓을 프레임. `[프레임][width]`가 두 조각이다.
    pub fn values(&self) -> [&[f32]; 2] {
        [&self.kept.values, &self.recent.values]
    }

    /// 앞쪽 프레임 가운데 확률을 다시 구하지 않아도 되는 것의 수.
    pub fn settled(&self) -> usize {
        if self.reduced { self.kept.values.len() / self.config.width } else { 0 }
    }

    /// 새 음성의 프레임을 넣는다. `probs`는 [`settled`](Self::settled) 다음의 기억과 새 프레임의 확률이다.
    pub fn push(&mut self, values: &[f32], probs: &[f32]) {
        let (width, speakers) = (self.config.width, self.config.speakers);
        let fresh_kept = if self.reduced { 0 } else { self.kept.values.len() / width };
        let (kept, recent) = probs.split_at(fresh_kept * speakers);
        self.recent.values.extend_from_slice(values);
        self.recent.probs.clear();
        self.recent.probs.extend_from_slice(recent);
        let count = self.recent.values.len() / width;
        debug_assert_eq!(self.recent.probs.len(), count * speakers);
        if count <= self.config.recent {
            return;
        }

        let moved = self.config.moved.max(count - self.config.recent).min(count);
        if !self.reduced {
            self.kept.probs.clear();
            self.kept.probs.extend_from_slice(kept);
        }
        self.kept.values.extend(self.recent.values.drain(..moved * width));
        self.kept.probs.extend(self.recent.probs.drain(..moved * speakers));
        if self.kept.values.len() / width > self.config.kept {
            self.reduce();
            self.reduced = true;
        }
    }

    /// `kept`를 정해진 수로 줄인다.
    fn reduce(&mut self) {
        let c = &self.config;
        let picks = pick(c, &self.kept.probs);
        let mut next =
            Frames { values: Vec::with_capacity(c.kept * c.width), probs: Vec::with_capacity(c.kept * c.speakers) };
        for frame in picks {
            match frame {
                Some(frame) => {
                    next.values.extend_from_slice(&self.kept.values[frame * c.width..][..c.width]);
                    next.probs.extend_from_slice(&self.kept.probs[frame * c.speakers..][..c.speakers]);
                }
                None => {
                    next.values.extend_from_slice(&self.silence);
                    next.probs.resize(next.probs.len() + c.speakers, 0.0);
                }
            }
        }
        self.kept = next;
    }
}

/// 남길 프레임을 화자 순서로, 화자 안에서는 시간 순서로 고른다. `None`은 침묵이다. 한 프레임을 두 화자가 고를 수 있다.
fn pick(c: &MemoryConfig, probs: &[f32]) -> Vec<Option<usize>> {
    let (speakers, count) = (c.speakers, probs.len() / c.speakers);
    let share = c.kept / speakers - c.silent;
    let part = |rate: f32| (share as f32 * rate).floor() as usize;
    let mut scores = scores(c, probs, part(c.alone));
    for speaker in 0..speakers {
        for frame in c.kept..count {
            scores[speaker * count + frame] += c.latest_boost;
        }
        // 화자마다 가장 뚜렷한 프레임을 먼저 고르게 한다. 그러지 않으면 짧게 말한 화자가 사라진다.
        let scores = &mut scores[speaker * count..][..count];
        for (rate, boost) in [(c.strong, 2.0), (c.weak, 1.0)] {
            for frame in highest(scores, part(rate), |frame| frame) {
                scores[frame] += boost * std::f32::consts::LN_2;
            }
        }
    }

    // 침묵은 화자마다 반드시 들어간다.
    let mut chosen = highest(&scores, c.kept - speakers * c.silent, |at| at % count);
    chosen.retain(|&at| scores[at] > f32::NEG_INFINITY);
    chosen.sort_unstable();
    let mut picks = Vec::with_capacity(c.kept);
    let mut chosen = chosen.into_iter().peekable();
    for speaker in 0..speakers {
        while let Some(at) = chosen.next_if(|at| at / count == speaker) {
            picks.push(Some(at % count));
        }
        picks.resize(picks.len() + c.silent, None);
    }
    picks.resize(c.kept, None);
    picks
}

/// 프레임이 화자의 목소리를 얼마나 뚜렷하게 담는지. `[화자][프레임]`이고, 쓰지 않을 프레임은 `-inf`다.
fn scores(c: &MemoryConfig, probs: &[f32], alone: usize) -> Vec<f32> {
    let count = probs.len() / c.speakers;
    let mut scores = vec![f32::NEG_INFINITY; probs.len()];
    let log = |p: f32| p.max(c.floor).ln();
    for (frame, probs) in probs.chunks_exact(c.speakers).enumerate() {
        let others: f32 = probs.iter().map(|p| log(1.0 - p)).sum();
        for (speaker, &p) in probs.iter().enumerate().filter(|(_, p)| **p > ACTIVE) {
            scores[speaker * count + frame] = log(p) - log(1.0 - p) + others + std::f32::consts::LN_2;
        }
    }
    // 혼자 말한 프레임이 넉넉하면 다른 화자와 겹친 프레임은 쓰지 않는다.
    for scores in scores.chunks_exact_mut(count) {
        if scores.iter().filter(|score| **score > 0.0).count() >= alone {
            scores.iter_mut().filter(|score| **score <= 0.0).for_each(|score| *score = f32::NEG_INFINITY);
        }
    }
    scores
}

/// 점수가 높은 `count`개의 위치. 점수가 같으면 `time`이 앞선 것을, 그것도 같으면 앞의 것을 고른다.
///
/// 확률이 1에 붙은 프레임들은 점수가 같은 때가 많다.
fn highest(scores: &[f32], count: usize, time: impl Fn(usize) -> usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..scores.len()).collect();
    let compare = |a: &usize, b: &usize| -> Ordering {
        scores[*b].total_cmp(&scores[*a]).then_with(|| time(*a).cmp(&time(*b))).then(a.cmp(b))
    };
    if count < order.len() {
        if count > 0 {
            order.select_nth_unstable_by(count - 1, compare);
        }
        order.truncate(count);
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> MemoryConfig {
        MemoryConfig {
            speakers: 2,
            width: 1,
            kept: 10,
            recent: 4,
            moved: 6,
            silent: 1,
            floor: 0.25,
            latest_boost: 0.05,
            strong: 0.75,
            weak: 1.5,
            alone: 0.5,
        }
    }

    /// 번호를 값으로 갖는 프레임. `speaker`가 말하고, `None`이면 아무도 말하지 않는다.
    fn feed(memory: &mut Memory, first: usize, speakers: &[Option<usize>]) {
        let values: Vec<f32> = (first..first + speakers.len()).map(|at| at as f32).collect();
        let settled = memory.settled();
        // 기억하는 프레임의 확률은 전에 구한 것과 같다고 본다.
        let mut probs: Vec<f32> = [&memory.kept.probs[settled * 2..], &memory.recent.probs[..]].concat();
        if !memory.reduced && memory.kept.probs.len() < memory.kept.values.len() * 2 {
            unreachable!("the kept frames always have probabilities");
        }
        for speaker in speakers {
            probs.extend([0, 1].map(|at| if *speaker == Some(at) { 0.99 } else { 0.01 }));
        }
        memory.push(&values, &probs);
    }

    #[test]
    fn recent_frames_move_when_there_are_too_many() {
        let mut memory = Memory::new(config(), vec![-1.0]);
        feed(&mut memory, 0, &[Some(0); 4]);
        assert_eq!((memory.kept.values.len(), memory.recent.values.len()), (0, 4));
        feed(&mut memory, 4, &[Some(0); 3]);
        // 여섯 개를 한꺼번에 옮긴다.
        assert_eq!(memory.kept.values, [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(memory.recent.values, [6.0]);
        assert_eq!((memory.len(), memory.settled()), (7, 0));
    }

    #[test]
    fn both_speakers_stay_and_silence_is_dropped() {
        let mut memory = Memory::new(config(), vec![-1.0]);
        feed(&mut memory, 0, &[Some(0), Some(0), None, Some(0), None]);
        // 1번 화자가 오래 말해도 0번 화자의 프레임이 남는다.
        feed(&mut memory, 5, &[Some(1); 12]);
        assert!(memory.reduced);
        let kept = &memory.kept.values;
        assert_eq!(kept.len(), 10);
        assert_eq!(kept[..4], [0.0, 1.0, 3.0, -1.0]);
        // 화자 사이와 끝에 침묵이 있다.
        assert_eq!(*kept.last().unwrap(), -1.0);
        assert!(kept[4..9].iter().all(|&x| x >= 5.0) && kept[4..9].is_sorted());
        assert_eq!(memory.settled(), 10);
    }

    #[test]
    fn frames_with_the_same_score_are_taken_in_order() {
        assert_eq!(highest(&[1.0, 1.0, 1.0, 2.0], 3, |at| at).iter().sum::<usize>(), 3 + 1);
        let mut picked = highest(&[1.0; 6], 3, |at| at % 3);
        picked.sort_unstable();
        // 화자 0의 0, 1과 화자 1의 0.
        assert_eq!(picked, [0, 1, 3]);
    }
}
