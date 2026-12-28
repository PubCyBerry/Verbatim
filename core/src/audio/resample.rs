//! 음성 파일의 소리를 16 kHz mono로 바꾸는 로직.

use std::f64::consts::PI;

use super::SAMPLE_RATE;

/// 한 번에 더하는 칸의 수. 필터의 길이는 이것의 배수다.
const LANES: usize = 16;

/// 44.1 kHz에서 필터의 길이. 다른 속도에서는 같은 시간만큼의 소리를 본다.
const TAPS_AT_44100: f64 = 256.0;

/// Kaiser 창의 모양. 막는 대역을 90 dB 넘게 줄인다.
const BETA: f64 = 9.0;

/// 들어온 소리와 나가는 소리 가운데 느린 쪽이 담을 수 있는 가장 높은 소리에서, 남기는 대역이 차지하는 비율.
const KEPT: f64 = 0.955;

/// 필터의 표에 두는 가장 많은 칸(20 MB). 48,001 Hz처럼 흔한 속도에서 조금 벗어난 것까지 들어간다.
const MOST: usize = 5_000_000;

/// 여러 채널의 소리를 평균해 `out`의 뒤에 붙인다. 채널 수에 맞지 않는 나머지는 버린다.
pub fn mix(pcm: &[f32], channels: usize, out: &mut Vec<f32>) {
    match channels {
        0 => {}
        1 => out.extend_from_slice(pcm),
        _ => out.extend(pcm.chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32)),
    }
}

/// 소리의 속도를 16 kHz로 바꾼다. 16 kHz가 담지 못하는 높은 소리는 걸러낸다. 걸러내지 않으면 말소리에 겹쳐 들린다.
///
/// 어떻게 나눠 넣어도 한 번에 넣은 것과 비트까지 같다. 나온 소리는 들어온 소리와 같은 시각에 있다.
pub struct Resampler {
    /// 나가는 샘플 `up`개가 들어온 샘플 `down`개와 같은 시간이다.
    up: usize,
    down: usize,
    taps: usize,
    /// 나가는 샘플이 들어온 샘플 사이의 어디에 놓이는지(`phase / up`)마다 `taps`개씩.
    bank: Vec<f32>,
    /// 아직 쓸 데가 있는 들어온 소리.
    held: Vec<f32>,
    phase: usize,
}

impl Resampler {
    /// `rate`는 들어올 소리의 속도(Hz)다. 0이거나, 16 kHz와 나누어떨어지지 않아 필터의 표가 지나치게 커지는 속도이면 `None`이다.
    pub fn new(rate: u32) -> Option<Self> {
        let rate = rate as usize;
        if rate == 0 {
            return None;
        }
        let shared = gcd(rate, SAMPLE_RATE);
        let (up, down) = (SAMPLE_RATE / shared, rate / shared);
        if up == down {
            return Some(Self { up, down, taps: 0, bank: Vec::new(), held: Vec::new(), phase: 0 });
        }
        let slower = rate.min(SAMPLE_RATE) as f64;
        let seconds = TAPS_AT_44100 / 44_100.0 * SAMPLE_RATE as f64 / slower;
        let taps = ((seconds * rate as f64 / LANES as f64).ceil() as usize).max(1) * LANES;
        if up.saturating_mul(taps) > MOST {
            return None;
        }
        // 들어온 샘플 하나마다 지나가는 반주기의 수.
        let cutoff = slower * KEPT / rate as f64;
        let mut bank = Vec::with_capacity(up * taps);
        for phase in 0..up {
            let weights = (0..taps).map(|tap| {
                let away = tap as f64 - (taps / 2 - 1) as f64 - phase as f64 / up as f64;
                let edge = 1.0 - (away / (taps / 2) as f64).powi(2);
                sinc(away * cutoff) * bessel(BETA * edge.max(0.0).sqrt())
            });
            let start = bank.len();
            bank.extend(weights.clone().map(|weight| weight as f32));
            // 어느 자리에서나 소리의 크기가 그대로이도록 합을 1로 맞춘다.
            let sum: f64 = weights.sum();
            bank[start..].iter_mut().for_each(|weight| *weight = (f64::from(*weight) / sum) as f32);
        }
        Some(Self { up, down, taps, bank, held: vec![0.0; taps / 2 - 1], phase: 0 })
    }

    /// 이어지는 소리를 넣고, 지금 낼 수 있는 만큼을 `out`의 뒤에 붙인다.
    pub fn feed(&mut self, pcm: &[f32], out: &mut Vec<f32>) {
        if self.taps == 0 {
            return out.extend_from_slice(pcm);
        }
        self.held.extend_from_slice(pcm);
        let mut at = 0;
        while let Some(heard) = self.held.get(at..at + self.taps) {
            out.push(dot(heard, &self.bank[self.phase * self.taps..][..self.taps]));
            self.phase += self.down;
            at += self.phase / self.up;
            self.phase %= self.up;
        }
        self.held.drain(..at);
    }

    /// 소리가 끝났다. 필터가 기다리던 나머지를 `out`의 뒤에 붙인다.
    pub fn finish(mut self, out: &mut Vec<f32>) {
        let silence = vec![0.0; self.taps / 2];
        self.feed(&silence, out);
    }
}

fn dot(heard: &[f32], weights: &[f32]) -> f32 {
    let mut sums = [0.0; LANES];
    for (heard, weights) in heard.as_chunks::<LANES>().0.iter().zip(weights.as_chunks::<LANES>().0) {
        for lane in 0..LANES {
            sums[lane] += heard[lane] * weights[lane];
        }
    }
    sums.iter().sum()
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) }
}

/// 0차 제1종 변형 Bessel 함수.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..50 {
        term *= (x / (2 * k) as f64).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [u32; 9] = [8_000, 11_025, 12_000, 22_050, 24_000, 32_000, 44_100, 48_000, 96_000];

    fn tone(hz: f64, rate: u32, samples: usize) -> Vec<f32> {
        (0..samples).map(|n| (2.0 * PI * hz * n as f64 / f64::from(rate)).sin() as f32).collect()
    }

    fn resample(pcm: &[f32], rate: u32) -> Vec<f32> {
        let (mut resampler, mut out) = (Resampler::new(rate).unwrap(), Vec::new());
        resampler.feed(pcm, &mut out);
        resampler.finish(&mut out);
        out
    }

    /// 앞뒤 0.05초를 뺀 가운데. 소리가 갑자기 시작하고 끝나는 자리에는 모든 높이의 소리가 섞인다.
    fn middle(pcm: &[f32]) -> impl Iterator<Item = (usize, f32)> {
        pcm.iter().copied().enumerate().skip(800).take(pcm.len() - 1600)
    }

    #[test]
    fn low_sounds_keep_their_size_and_time() {
        for rate in RATES {
            let highest = f64::from(rate.min(16_000)) / 2.0 * 0.875;
            for hz in [50.0, 440.0, 3_000.0, highest] {
                let (heard, same) = (resample(&tone(hz, rate, rate as usize), rate), tone(hz, 16_000, 16_000));
                // 0.1 dB는 1.2%다. 크기뿐 아니라 시각과 겹친 소리까지 함께 본다.
                let most = middle(&heard).map(|(n, x)| (x - same[n]).abs()).fold(0.0, f32::max);
                assert!(most < 0.001, "{hz} Hz at {rate} Hz is off by {most}");
            }
        }
    }

    #[test]
    fn sounds_that_do_not_fit_are_removed() {
        for rate in RATES.into_iter().filter(|&rate| rate > 16_600) {
            for hz in [8_300.0, 9_000.0, f64::from(rate) / 2.0 * 0.99] {
                let heard = resample(&tone(hz, rate, rate as usize), rate);
                let most = middle(&heard).map(|(_, x)| x.abs()).fold(0.0, f32::max);
                assert!(most < 1e-4, "{hz} Hz at {rate} Hz is left at {most}");
            }
        }
    }

    #[test]
    fn pieces_give_the_same_sound_as_the_whole() {
        for rate in RATES.into_iter().chain([16_000]) {
            let pcm = tone(1_234.5, rate, 20_011);
            let whole = resample(&pcm, rate);
            for size in [1, 7, 512, 1_152, 5_000] {
                let (mut resampler, mut out) = (Resampler::new(rate).unwrap(), Vec::new());
                pcm.chunks(size).for_each(|piece| resampler.feed(piece, &mut out));
                resampler.finish(&mut out);
                assert!(out == whole, "{rate} Hz in pieces of {size}");
            }
        }
    }

    #[test]
    fn a_rate_that_needs_a_huge_table_is_refused() {
        for rate in [0, 96_001, 767_999, u32::MAX] {
            assert!(Resampler::new(rate).is_none(), "{rate}");
        }
        for rate in [44_056, 48_001, 88_200, 192_000, 655_350, 768_000] {
            assert!(Resampler::new(rate).is_some(), "{rate}");
        }
    }

    #[test]
    fn the_length_stays_the_same() {
        for rate in RATES.into_iter().chain([16_000, 37_800]) {
            for samples in [0, 1, 100, 44_101] {
                let expected = (samples * SAMPLE_RATE).div_ceil(rate as usize);
                assert_eq!(resample(&vec![0.5; samples], rate).len(), expected, "{samples} samples at {rate} Hz");
            }
        }
    }

    #[test]
    fn sound_at_the_same_rate_is_not_touched() {
        let pcm = tone(7_900.0, 16_000, 1_000);
        assert_eq!(resample(&pcm, 16_000), pcm);
    }

    #[test]
    fn channels_are_averaged() {
        let mixed = |pcm: &[f32], channels| {
            let mut out = vec![9.0];
            mix(pcm, channels, &mut out);
            out
        };
        assert_eq!(mixed(&[0.5, -0.5], 1), [9.0, 0.5, -0.5]);
        assert_eq!(mixed(&[0.5, 0.0, -0.5, -0.5, 1.0], 2), [9.0, 0.25, -0.5]);
        assert_eq!(mixed(&[0.25; 12], 6), [9.0, 0.25, 0.25]);
        assert_eq!(mixed(&[0.25; 4], 0), [9.0]);
    }
}
