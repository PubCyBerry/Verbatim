//! 말하는 도중에 보여 주는 중간 결과를 뽑을 때를 정한다.

/// 중간 결과를 다시 뽑는 최소 간격.
const INTERVAL_MS: u64 = 600;

/// 구간이 이만큼 쌓인 뒤부터 중간 결과를 뽑는다.
const MIN_AUDIO_MS: u64 = 800;

/// 중간 결과 하나에 쓸 수 있는 처리 시간.
const BUDGET_MS: u64 = 1500;

/// 듣는 시간 가운데 중간 결과를 전사하는 데 쓰는 시간의 한도(%).
const BUSY_PERCENT: u64 = 45;

/// 언어를 고르고 앱에서 받아쓰는 것이 이만큼 이어지면 중간 결과를 드물게 뽑는다. 회의처럼 오래 받아쓸 때는 글을 계속 들여다보지 않는데, 중간 결과에 전력이 가장
/// 많이 든다.
pub const LONG_MS: u64 = 120_000;

/// 오래 이어진 받아쓰기에서 중간 결과를 다시 뽑는 최소 간격. 이만큼 이어서 말한 구간에서만 뽑는다. 더 짧은 구간은 곧 확정된 글이 나온다.
const RARE_INTERVAL_MS: u64 = 4_000;

/// 오래 이어진 받아쓰기에서 [`BUSY_PERCENT`] 대신 쓰는 한도(%).
const RARE_PERCENT: u64 = 12;

/// 전사 한 번에 걸리는 시간. 음성 길이와 상관없이 드는 시간에, 길이에 비례해 드는 시간을 더한 것으로 본다.
///
/// 전사할 때마다 잰 값에 직선을 맞춘다. 지난 값의 비중은 점점 줄여, 발열로 느려진 속도를 따라간다.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
    weight: f64,
    audio: f64,
    wall: f64,
    audio_audio: f64,
    audio_wall: f64,
}

/// 새 값을 더할 때 지난 값들에 곱하는 비중.
const REMEMBER: f64 = 0.75;

/// 한 가지 길이만 재 보았을 때, 음성 길이와 상관없이 드는 시간을 이 길이의 음성만큼으로 본다.
const FIXED_MS: f64 = 3000.0;

impl Cost {
    pub fn is_unknown(&self) -> bool {
        self.weight == 0.0
    }

    pub fn learn(&mut self, audio_ms: u64, wall_ms: u64) {
        let (audio, wall) = (audio_ms as f64, wall_ms as f64);
        let add = |sum: &mut f64, value: f64| *sum = *sum * REMEMBER + value;
        add(&mut self.weight, 1.0);
        add(&mut self.audio, audio);
        add(&mut self.wall, wall);
        add(&mut self.audio_audio, audio * audio);
        add(&mut self.audio_wall, audio * wall);
    }

    /// 길이가 `audio_ms`인 음성을 전사하는 데 걸릴 시간(ms). 잰 적이 없으면 `None`.
    pub fn predict(&self, audio_ms: u64) -> Option<u64> {
        if self.is_unknown() {
            return None;
        }
        let (audio, wall) = (self.audio / self.weight, self.wall / self.weight);
        let spread = self.audio_audio / self.weight - audio * audio;
        let guess = wall / (audio + FIXED_MS);
        // 잰 길이가 모두 비슷하면 기울기를 알 수 없다.
        let slope = if spread > 250_000.0 { (self.audio_wall / self.weight - audio * wall) / spread } else { guess };
        let slope = slope.clamp(0.0, wall / audio.max(1.0));
        Some((wall + slope * (audio_ms as f64 - audio)).max(0.0) as u64)
    }

    /// 앞 구간까지 합쳐 함께 들어도 밀리지 않는 길이(ms). 지금 구간만으로도 오래 걸리면 0이고, 잰 적이 없으면 `None`.
    pub fn joined_ms(&self) -> Option<u64> {
        let lengths = (0..=JOINED_MOST_MS / JOINED_STEP_MS).rev().map(|step| step * JOINED_STEP_MS);
        (!self.is_unknown()).then(|| {
            lengths
                .into_iter()
                .find(|&length| self.predict(length).is_some_and(|wall_ms| wall_ms <= JOINED_MS))
                .unwrap_or(0)
        })
    }
}

/// 앞 구간까지 합쳐 함께 들을 때 전사 한 번에 쓸 수 있는 시간. 말은 2~3초에 한 구간씩 오기도 하므로 이보다 오래 걸리면 밀린다.
const JOINED_MS: u64 = 1200;

/// [`JOINED_MS`] 안에 전사할 수 있는 길이를 찾는 간격과 처음 보는 길이.
const JOINED_STEP_MS: u64 = 500;
const JOINED_MOST_MS: u64 = 28_000;

/// 중간 결과를 지금 뽑을지 정하는 값.
///
/// 중간 결과는 구간의 처음부터 다시 전사하므로 구간이 길어질수록 오래 걸린다. 전사하는 시간이 듣는 시간의
/// [`BUSY_PERCENT`]%를 넘지 않도록 간격을 늘린다.
///
/// 중간 결과의 encoder 실행은 도중에 멈출 수 없어서, 그동안 구간이 닫히면 최종 결과가 그 뒤에서 기다린다. 그래서 예측한 시간이
/// [`BUDGET_MS`]와 음성 길이의 절반을 모두 넘으면 뽑지 않는다.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// 음성 길이와 무관하게 오래 걸리는 모델인지 여부. 한 번 재기 전에는 뽑지 않는다.
    pub fixed_cost: bool,
    pub cost: Cost,
    /// 구간의 음성에 더해 함께 듣는 앞 구간의 길이.
    pub before_ms: u64,
    /// 처리 시간을 따지지 않고 최소 간격으로 뽑는다.
    pub unlimited: bool,
}

impl Pace {
    /// `audio_ms`는 구간에 쌓인 음성의 길이, `since_ms`는 그 가운데 지난 중간 결과를 요청한 뒤에 들어온 길이.
    pub fn due(self, audio_ms: u64, since_ms: u64) -> bool {
        if audio_ms < MIN_AUDIO_MS || since_ms < INTERVAL_MS {
            return false;
        }
        match self.cost.predict(self.before_ms + audio_ms) {
            _ if self.unlimited => true,
            None => !self.fixed_cost,
            Some(wall_ms) => wall_ms <= BUDGET_MS.max(audio_ms / 2) && wall_ms * 100 <= since_ms * BUSY_PERCENT,
        }
    }

    /// 말이 잠깐 멈췄을 때 확정할 글을 미리 받아써도 되는지 여부. 다시 말하면 버리는 계산이므로 오래 걸리면 하지 않는다.
    pub fn due_early(self, audio_ms: u64) -> bool {
        match self.cost.predict(self.before_ms + audio_ms) {
            None => !self.fixed_cost,
            Some(wall_ms) => wall_ms <= BUDGET_MS,
        }
    }

    /// 오래 이어진 받아쓰기에서도 뽑을지 여부. [`due`](Self::due)에 더해 본다.
    ///
    /// `since_ms`는 앞 구간에서 뽑은 것까지 쳐서 지난 중간 결과를 요청한 뒤에 들은 시간이다. 구간마다 새로 세면 구간이 짧을수록 자주 뽑는다.
    pub fn due_when_long(self, audio_ms: u64, since_ms: u64) -> bool {
        let rests = audio_ms.min(since_ms) >= RARE_INTERVAL_MS;
        let wall_ms = self.cost.predict(self.before_ms + audio_ms);
        self.unlimited || rests && wall_ms.is_none_or(|wall_ms| wall_ms * 100 <= since_ms * RARE_PERCENT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(measured: &[(u64, u64)]) -> Cost {
        let mut cost = Cost::default();
        measured.iter().for_each(|&(audio_ms, wall_ms)| cost.learn(audio_ms, wall_ms));
        cost
    }

    fn pace(fixed_cost: bool, measured: &[(u64, u64)]) -> Pace {
        Pace { fixed_cost, cost: cost(measured), before_ms: 0, unlimited: false }
    }

    #[test]
    fn the_cost_is_a_fixed_part_and_a_part_that_follows_the_length() {
        // 고정 150 ms에 1초마다 20 ms.
        let line = [800, 1500, 3000, 6000].map(|audio| (audio, 150 + audio / 50));
        let predicted = cost(&line).predict(20_000).unwrap();
        assert!((545..=555).contains(&predicted), "{predicted}");
        // 짧은 음성 하나만 쟀을 때 길이에 비례한다고 보면 4,400 ms가 된다.
        let guessed = cost(&[(800, 170)]).predict(20_000).unwrap();
        assert!((900..1200).contains(&guessed), "{guessed}");
        assert_eq!(Cost::default().predict(1000), None);
    }

    #[test]
    fn the_cost_follows_a_device_that_slows_down() {
        let slow = [(3000, 200); 3].into_iter().chain([(3000, 600); 8]).collect::<Vec<_>>();
        assert!(cost(&slow).predict(3000).unwrap() > 540);
    }

    #[test]
    fn a_segment_needs_some_new_audio() {
        let unknown = pace(false, &[]);
        assert!(!unknown.due(700, 700));
        assert!(!unknown.due(5000, 500));
        assert!(unknown.due(800, 800));
        assert!(!pace(true, &[]).due(1000, 1000));
    }

    #[test]
    fn longer_segments_are_transcribed_less_often() {
        // Galaxy S25, Cohere Transcribe 2 Nano, NPU
        let fast = pace(false, &[(5400, 260), (21_500, 560)]);
        assert!(fast.due(5000, 600));
        assert!(!fast.due(20_000, 1000));
        assert!(fast.due(20_000, 1300));
    }

    #[test]
    fn a_long_dictation_spends_little_on_them() {
        // Galaxy S25, NPU: Cohere Transcribe 2 Nano와 2.15B
        let nano = pace(false, &[(2_000, 150), (15_000, 160)]);
        let large = pace(false, &[(2_400, 1_150), (25_000, 1_200)]);
        // 짧은 구간에서는 뽑지 않고, 큰 모델은 간격을 더 늘린다.
        assert!(!nano.due_when_long(3_900, 60_000) && nano.due_when_long(4_000, 4_000));
        assert!(!nano.due_when_long(20_000, 3_900));
        assert!(!large.due_when_long(9_000, 9_000) && large.due_when_long(10_100, 10_100));
        // 앞 구간에서 뽑은 지 오래되었으면 바로 뽑는다.
        assert!(large.due_when_long(4_000, 10_100));
        assert!(Pace { unlimited: true, ..large }.due_when_long(800, 600));
    }

    #[test]
    fn what_was_said_before_is_heard_only_as_long_as_it_keeps_up() {
        assert_eq!(Cost::default().joined_ms(), None);
        // Galaxy S25, Cohere Transcribe 2 Q4_K_M, CPU: 2.3초에 0.45초, 15초에 2.6초
        let slow = cost(&[(2_300, 450), (15_000, 2_600), (2_300, 450), (15_000, 2_600)]);
        assert!((6_000..=7_000).contains(&slow.joined_ms().unwrap()), "{:?}", slow.joined_ms());
        // Nano는 NPU가 아니어도 끝까지 듣는다.
        assert_eq!(cost(&[(2_300, 50), (15_000, 410)]).joined_ms(), Some(JOINED_MOST_MS));
        assert_eq!(cost(&[(2_400, 4_000), (5_400, 4_000)]).joined_ms(), Some(0));
        // 중간 결과를 뽑을 때도 함께 듣는 길이까지 센다.
        let pace = Pace { fixed_cost: false, cost: slow, before_ms: 0, unlimited: false };
        assert!(pace.due(2_000, 1_200) && !Pace { before_ms: 5_000, ..pace }.due(2_000, 1_200));
    }

    #[test]
    fn a_slow_model_skips_them() {
        let slow = pace(false, &[(3300, 7300)]);
        assert!(!slow.due(2000, 2000));
        assert!(Pace { unlimited: true, ..slow }.due(2000, 600));
    }

    #[test]
    fn a_fixed_cost_model_skips_short_audio_and_keeps_long_audio() {
        // Whisper large-v3-turbo, CPU: 음성 길이와 무관하게 약 4초
        let slow = pace(true, &[(2400, 4000), (5400, 4000)]);
        assert!(!slow.due(3000, 3000));
        assert!(slow.due(12_000, 12_000));
        // 같은 모델이 NPU에서는 0.5초에 끝나 짧은 음성에도 중간 결과를 낸다.
        assert!(pace(true, &[(5400, 500), (6400, 500)]).due(1300, 1300));
    }
}
