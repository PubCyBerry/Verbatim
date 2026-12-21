use super::{SAMPLE_RATE, level};

/// 자동 증폭의 최댓값(dB).
pub const MAX_GAIN_DB: f32 = 30.0;

const TARGET_PEAK: f32 = 0.5;
const HALF_LIFE_MS: u32 = 3_000;
const CEILING: f32 = 0.99;

/// 작은 입력을 키우는 자동 증폭.
///
/// 휴대폰의 음성 인식용 마이크 입력은 증폭 없이 들어와서, 조용히 말하면 peak가 -50 dBFS 아래로 내려간다.
/// Silero VAD는 이 크기에서 음성을 놓치므로 VAD와 전사 모델에 넣기 전에 크기를 맞춘다.
///
/// 최근 입력의 peak를 따라가는 envelope를 두고, envelope가 목표 peak(0.5)이 되도록 gain을 정한다.
/// envelope는 큰 소리에는 바로 올라가고 조용해지면 3초마다 절반으로 내려간다.
/// gain은 1배(줄이지는 않음)와 최댓값 사이로 제한하므로 침묵 구간의 잡음이 음성 크기까지 커지지는 않는다.
///
/// 처음에는 gain을 최대로 두고 시작한다. 그래야 첫 발화의 첫 조각에서 gain이 그 발화의 크기에 맞게 정해지고,
/// 발화가 이어지는 동안에는 거의 바뀌지 않는다. gain이 발화 도중에 계속 바뀌면 전사 결과가 달라진다.
#[derive(Debug)]
pub struct AutoGain {
    max_gain: f32,
    min_envelope: f32,
    half_life_samples: f64,
    envelope: f32,
    gain: f32,
}

impl Default for AutoGain {
    fn default() -> Self {
        Self::new(HALF_LIFE_MS)
    }
}

impl AutoGain {
    fn new(half_life_ms: u32) -> Self {
        let max_gain = level::from_db(MAX_GAIN_DB);
        let min_envelope = TARGET_PEAK / max_gain;
        Self {
            max_gain,
            min_envelope,
            half_life_samples: f64::from(half_life_ms) * SAMPLE_RATE as f64 / 1000.0,
            envelope: min_envelope,
            gain: max_gain,
        }
    }

    /// 직전 조각의 끝에서 쓰인 gain(배율).
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// `chunk`를 증폭한 새 조각을 돌려준다.
    pub fn process(&mut self, chunk: &[f32]) -> Vec<f32> {
        let n = chunk.len();
        if n == 0 {
            return Vec::new();
        }
        let peak = level::peak(chunk);
        let decay = (-std::f64::consts::LN_2 * n as f64 / self.half_life_samples).exp() as f32;
        self.envelope = peak.max(self.envelope * decay).max(self.min_envelope);
        let next = (TARGET_PEAK / self.envelope).clamp(1.0, self.max_gain);

        let mut start = self.gain;
        if next < start && peak > 0.0 {
            // 조용하다가 큰 소리가 들어온 조각. 이전 gain에서 출발하면 잘리므로 이 조각이 잘리지 않는 값에서 출발한다.
            start = start.min(CEILING / peak).max(next);
        }
        let step = (next - start) / n as f32;
        self.gain = next;
        chunk.iter().enumerate().map(|(i, v)| (v * (start + step * i as f32)).clamp(-1.0, 1.0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    const FRAME: usize = 512;

    /// peak가 `amplitude`인 440 Hz 사인파 한 조각.
    fn tone(amplitude: f32, index: usize) -> Vec<f32> {
        (0..FRAME)
            .map(|i| amplitude * (2.0 * PI * 440.0 * (index * FRAME + i) as f64 / SAMPLE_RATE as f64).sin() as f32)
            .collect()
    }

    fn feed(gain: &mut AutoGain, amplitude: f32, frames: usize) -> Vec<f32> {
        (0..frames).map(|i| gain.process(&tone(amplitude, i))).last().unwrap_or_default()
    }

    #[test]
    fn loud_input_passes_through_unchanged() {
        let mut gain = AutoGain::default();
        // 첫 조각에서 gain이 1로 내려오고 그다음 조각부터는 입력 그대로 나간다.
        gain.process(&tone(0.8, 0));
        assert_eq!(gain.gain(), 1.0);
        let input = tone(0.8, 1);
        assert_eq!(gain.process(&input), input);
    }

    #[test]
    fn quiet_input_is_raised_to_the_target_peak_from_the_first_chunk() {
        let mut gain = AutoGain::default();
        // peak 0.05 (-26 dBFS)를 0.5로 올리려면 10배.
        gain.process(&tone(0.05, 0));
        assert!((gain.gain() - 10.0).abs() < 0.01);
        let out = gain.process(&tone(0.05, 1));
        assert!((level::peak(&out) - 0.5).abs() < 0.01);
    }

    #[test]
    fn gain_stays_put_while_speech_continues_at_the_same_level() {
        let mut gain = AutoGain::default();
        gain.process(&tone(0.05, 0));
        let first = gain.gain();
        feed(&mut gain, 0.05, 20 * SAMPLE_RATE / FRAME);
        assert!((gain.gain() - first).abs() < 0.02);
    }

    #[test]
    fn gain_never_exceeds_the_maximum() {
        let mut gain = AutoGain::default();
        // 60초 동안 아주 작은 잡음만 들어온다.
        let out = feed(&mut gain, 0.0005, 60 * SAMPLE_RATE / FRAME);
        assert!((level::to_db(gain.gain()) - 30.0).abs() < 0.01);
        assert!((level::peak(&out) - 0.0005 * level::from_db(30.0)).abs() < 1e-4);
    }

    #[test]
    fn sudden_loud_input_after_silence_is_not_clipped() {
        let mut gain = AutoGain::default();
        feed(&mut gain, 0.0005, 60 * SAMPLE_RATE / FRAME);
        let loud = tone(0.6, 0);
        let out = gain.process(&loud);
        assert!(level::peak(&out) <= 0.99 + 1e-4, "peak {}", level::peak(&out));
        // 잘리지 않았다면 모든 샘플이 입력에 양수 배율을 곱한 값이다.
        for (o, i) in out.iter().zip(&loud).filter(|(_, i)| i.abs() > 1e-3) {
            assert!((1.0..=0.99 / 0.6 + 1e-3).contains(&(o / i)));
        }
        assert_eq!(gain.gain(), 1.0);
    }

    #[test]
    fn gain_changes_smoothly_inside_a_chunk() {
        let mut gain = AutoGain::new(100);
        gain.process(&tone(0.5, 0));
        assert_eq!(gain.gain(), 1.0);
        // 반감기가 짧아 조각 하나 사이에 gain이 크게 오른다. 조각 안에서는 직선으로 이어져야 한다.
        let input = vec![0.01; FRAME];
        let out = gain.process(&input);
        assert!((out[0] / input[0] - 1.0).abs() < 1e-3);
        assert!(out[FRAME - 1] > out[0]);
        assert!(out.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn starts_from_the_maximum_gain() {
        assert!((level::to_db(AutoGain::default().gain()) - 30.0).abs() < 0.01);
    }
}
