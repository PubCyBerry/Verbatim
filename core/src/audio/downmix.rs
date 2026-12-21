/// 찾을 시간차의 최댓값(샘플). 16 kHz에서 8 샘플은 음파가 17 cm를 가는 시간이다.
pub const MAX_LAG: usize = 8;

/// 앞 조각의 끝부분을 이만큼 남겨 둔다. 양쪽 방향의 시간차를 모두 맞추려면 [`MAX_LAG`]의 두 배가 필요하다.
const HISTORY: usize = 2 * MAX_LAG;

const PRE_EMPHASIS: f32 = 0.9;

/// 조각(32 ms) 하나가 지날 때마다 누적값에 곱하는 값. 약 0.3초 동안의 입력이 시간차를 정한다.
const DECAY: f32 = 0.9;
const SWITCH_RATIO: f32 = 1.15;

/// 마이크 두 개로 받은 스테레오 입력을 mono로 합친다.
///
/// 두 마이크는 떨어져 있어서 같은 소리가 서로 다른 시각에 도착한다. 그대로 평균하면 그 시간차의 두 배가
/// 한 주기인 주파수부터 상쇄된다(마이크 간격 15 cm면 약 1.1 kHz). 그래서 두 채널의 시간차를 추정해
/// 맞춘 다음 평균한다. 시간차는 두 채널의 상호상관이 가장 큰 지점이며, 조각마다 다시 추정한다.
///
/// 출력은 입력보다 [`MAX_LAG`] 샘플 늦다.
#[derive(Debug)]
pub struct StereoDownmix {
    lag: i32,
    peaks: [f32; 2],
    // 아래 네 개는 [앞 조각의 끝 HISTORY개][이번 조각] 순서로 담는다.
    left: Vec<f32>,
    right: Vec<f32>,
    edge_left: Vec<f32>,
    edge_right: Vec<f32>,
    last: [f32; 2],
    /// 시간차 후보별 상호상관. 최근 조각일수록 크게 반영한 누적값이다.
    score: [f32; 2 * MAX_LAG + 1],
}

impl Default for StereoDownmix {
    fn default() -> Self {
        Self {
            lag: 0,
            peaks: [0.0; 2],
            left: vec![0.0; HISTORY],
            right: vec![0.0; HISTORY],
            edge_left: vec![0.0; HISTORY],
            edge_right: vec![0.0; HISTORY],
            last: [0.0; 2],
            score: [0.0; 2 * MAX_LAG + 1],
        }
    }
}

impl StereoDownmix {
    /// 오른쪽 채널이 왼쪽 채널보다 늦는 샘플 수. 음수면 왼쪽이 늦다.
    pub fn lag(&self) -> i32 {
        self.lag
    }

    /// 마지막 조각의 왼쪽, 오른쪽 채널 peak.
    pub fn peaks(&self) -> [f32; 2] {
        self.peaks
    }

    /// 왼쪽, 오른쪽 순서로 번갈아 담긴 샘플을 mono로 합친다.
    pub fn process(&mut self, interleaved: &[f32]) -> Vec<f32> {
        let frames = interleaved.len() / 2;
        if frames == 0 {
            return Vec::new();
        }
        self.peaks = [0.0; 2];
        for &[l, r] in interleaved.as_chunks().0 {
            self.left.push(l);
            self.right.push(r);
            // 저음이 강한 음성은 상호상관의 봉우리가 완만해서 시간차가 흐려진다. 고음을 키운 신호로 상관을 구한다.
            self.edge_left.push(l - PRE_EMPHASIS * self.last[0]);
            self.edge_right.push(r - PRE_EMPHASIS * self.last[1]);
            self.last = [l, r];
            self.peaks = [self.peaks[0].max(l.abs()), self.peaks[1].max(r.abs())];
        }

        let previous = self.lag;
        self.lag = self.estimate_lag(frames);

        // 왼쪽의 MAX_LAG + i번째 샘플과, 그보다 lag만큼 뒤에 있는 오른쪽 샘플이 같은 소리다.
        let mix = |i: usize, lag: i32| 0.5 * (self.left[MAX_LAG + i] + self.right[i + (MAX_LAG as i32 + lag) as usize]);
        let out = (0..frames)
            .map(|i| {
                if self.lag == previous {
                    return mix(i, self.lag);
                }
                // 시간차가 바뀐 조각에서는 앞의 값에서 새 값으로 서서히 넘어가 끊기는 소리를 막는다.
                let w = (i + 1) as f32 / frames as f32;
                (1.0 - w) * mix(i, previous) + w * mix(i, self.lag)
            })
            .collect();

        for samples in [&mut self.left, &mut self.right, &mut self.edge_left, &mut self.edge_right] {
            samples.drain(..frames);
        }
        out
    }

    fn estimate_lag(&mut self, frames: usize) -> i32 {
        let base = &self.edge_left[MAX_LAG..MAX_LAG + frames];
        for (k, score) in self.score.iter_mut().enumerate() {
            // k번째 후보의 시간차는 k - MAX_LAG이다.
            let sum: f32 = base.iter().zip(&self.edge_right[k..]).map(|(l, r)| l * r).sum();
            *score = DECAY * *score + sum;
        }
        let current = (self.lag + MAX_LAG as i32) as usize;
        let mut best = current;
        for k in 0..self.score.len() {
            if self.score[k] > self.score[best] {
                best = k;
            }
        }
        // 비슷한 후보 사이를 오가지 않도록, 지금 값보다 뚜렷하게 나을 때만 바꾼다.
        let better = self.score[best] > 0.0 && self.score[best] > self.score[current].max(0.0) * SWITCH_RATIO;
        if better { best as i32 - MAX_LAG as i32 } else { self.lag }
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;
    use crate::audio::level;

    const CHUNK: usize = 512;

    /// 음성처럼 저음이 강한 잡음. 균등 분포 열두 개를 더해 정규 분포를 흉내 낸다.
    fn voice_like(n: usize, seed: u64) -> Vec<f32> {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut uniform = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut low = 0.0;
        (0..n)
            .map(|_| {
                let noise: f32 = (0..12).map(|_| uniform()).sum::<f32>() - 6.0;
                low = 0.9 * low + 0.1 * noise;
                low
            })
            .collect()
    }

    fn delayed(x: &[f32], delay: usize, gain: f32) -> Vec<f32> {
        (0..x.len()).map(|i| if i >= delay { x[i - delay] * gain } else { 0.0 }).collect()
    }

    /// 두 채널을 조각 단위로 넣고 출력 전체를 이어 붙여 돌려준다.
    fn run(downmix: &mut StereoDownmix, left: &[f32], right: &[f32]) -> Vec<f32> {
        let interleaved: Vec<f32> = left.iter().zip(right).flat_map(|(&l, &r)| [l, r]).collect();
        interleaved.chunks(CHUNK * 2).flat_map(|chunk| downmix.process(chunk)).collect()
    }

    fn assert_close(a: f32, b: f32, tolerance: f32) {
        assert!((a - b).abs() <= tolerance, "{a} != {b}");
    }

    #[test]
    fn identical_channels_come_out_unchanged_after_the_fixed_delay() {
        let x = voice_like(CHUNK * 8, 1);
        let mut downmix = StereoDownmix::default();
        let out = run(&mut downmix, &x, &x);
        assert_eq!(downmix.lag(), 0);
        for i in MAX_LAG..x.len() {
            assert_close(x[i - MAX_LAG], out[i], 1e-6);
        }
    }

    #[test]
    fn finds_the_delay_of_the_right_channel_and_lines_it_up() {
        let x = voice_like(CHUNK * 20, 1);
        let mut downmix = StereoDownmix::default();
        let out = run(&mut downmix, &x, &delayed(&x, 5, 0.7));
        assert_eq!(downmix.lag(), 5);
        // 시간차를 맞추면 두 채널이 같은 파형이 되므로 출력은 0.5 * (1 + 0.7) 배의 원래 신호다.
        for i in CHUNK * 10..x.len() {
            assert_close(0.85 * x[i - MAX_LAG], out[i], 1e-5);
        }
    }

    #[test]
    fn finds_the_delay_of_the_left_channel() {
        let x = voice_like(CHUNK * 20, 7);
        let mut downmix = StereoDownmix::default();
        let out = run(&mut downmix, &delayed(&x, 3, 1.0), &x);
        assert_eq!(downmix.lag(), -3);
        // 기준인 왼쪽 채널이 3 샘플 늦은 신호이므로 출력도 그만큼 더 늦다.
        for i in CHUNK * 10..x.len() {
            assert_close(x[i - MAX_LAG - 3], out[i], 1e-5);
        }
    }

    #[test]
    fn keeps_a_tone_that_a_plain_average_would_cancel() {
        // 1 kHz는 16 kHz에서 한 주기가 16 샘플이다. 8 샘플 늦은 채널은 위상이 반대라서 그대로 평균하면 0이 된다.
        let x: Vec<f32> =
            (0..CHUNK * 20).map(|i| (2.0 * PI * 1000.0 * i as f64 / 16000.0).sin() as f32 * 0.5).collect();
        let right = delayed(&x, 8, 1.0);
        let plain: Vec<f32> = x.iter().zip(&right).map(|(l, r)| 0.5 * (l + r)).collect();
        let out = run(&mut StereoDownmix::default(), &x, &right);
        let from = CHUNK * 10;
        assert!(level::rms(&plain[from..]) < 1e-3);
        assert_close(level::rms(&x[from..]), level::rms(&out[from..]), 0.01);
    }

    #[test]
    fn follows_a_delay_that_changes_without_a_jump_in_the_output() {
        let x = voice_like(CHUNK * 40, 3);
        let right: Vec<f32> = (0..x.len())
            .map(|i| {
                let delay = if i < CHUNK * 20 { 2 } else { 6 };
                if i >= delay { x[i - delay] } else { 0.0 }
            })
            .collect();
        let mut downmix = StereoDownmix::default();
        let out = run(&mut downmix, &x, &right);
        assert_eq!(downmix.lag(), 6);
        // 입력에서 이웃한 샘플의 차이보다 출력의 차이가 크게 벌어지는 곳이 없어야 한다.
        let max_step = |s: &[f32]| s[CHUNK * 15..].windows(2).fold(0f32, |step, w| step.max((w[1] - w[0]).abs()));
        assert!(max_step(&out) <= max_step(&x) * 1.5, "output step {}, input step {}", max_step(&out), max_step(&x));
    }

    #[test]
    fn silence_does_not_move_the_delay() {
        let x = voice_like(CHUNK * 20, 1);
        let mut downmix = StereoDownmix::default();
        run(&mut downmix, &x, &delayed(&x, 4, 1.0));
        assert_eq!(downmix.lag(), 4);
        run(&mut downmix, &vec![0.0; CHUNK * 40], &vec![0.0; CHUNK * 40]);
        assert_eq!(downmix.lag(), 4);
    }

    #[test]
    fn reports_the_peak_of_each_channel() {
        let mut downmix = StereoDownmix::default();
        downmix.process(&[0.1, -0.4, -0.3, 0.2]);
        assert_eq!(downmix.peaks(), [0.3, 0.4]);
    }
}
