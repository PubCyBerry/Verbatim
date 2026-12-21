//! 받아쓰기에 넣는 소리.

use std::{
    f32::consts::TAU,
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::{AudioChunk, CHUNK_SAMPLES, SAMPLE_RATE, StereoDownmix, level},
    autotest::Replay,
};

/// 흉내 내는 스테레오 입력에서 입에서 먼 쪽 마이크의 크기.
const FAR_MIC_GAIN: f32 = 0.7;

/// 16 kHz mono 샘플을 조각 단위로 내는 입력.
pub trait AudioSource {
    /// 다음 조각이 준비될 때까지 기다린다. 입력이 끝났으면 `None`.
    fn next(&mut self) -> Result<Option<AudioChunk>, String>;
}

/// 음성 파일을 마이크처럼 흘려보내는 입력.
pub struct Playback {
    audio: Vec<f32>,
    position: usize,
    /// 실제 시간에 맞춰 내보낼 때 첫 조각을 낸 시각.
    started: Option<Instant>,
    realtime: bool,
    /// 스테레오를 흉내 낼 때 왼쪽과 오른쪽 채널이 늦는 샘플 수.
    stereo: Option<(StereoDownmix, [usize; 2])>,
}

impl Playback {
    pub fn new(pcm: Vec<f32>, how: &Replay) -> Self {
        let gain = level::from_db(how.gain_db);
        let mut audio: Vec<f32> = pcm.iter().map(|x| x * gain).collect();
        // 마지막 발화가 VAD에서 닫히도록 끝에 침묵 1초를 덧붙인다.
        audio.resize(pcm.len() + SAMPLE_RATE, 0.0);
        if let Some(noise_db) = how.noise_db {
            let sigma = level::from_db(noise_db);
            for (x, noise) in audio.iter_mut().zip(Noise::default()) {
                *x = (*x + noise * sigma).clamp(-1.0, 1.0);
            }
        }
        let stereo = how.stereo_delay.map(|delay| {
            let late = delay.unsigned_abs() as usize;
            (StereoDownmix::default(), if delay < 0 { [late, 0] } else { [0, late] })
        });
        Self { audio, position: 0, started: None, realtime: how.realtime, stereo }
    }
}

impl AudioSource for Playback {
    fn next(&mut self) -> Result<Option<AudioChunk>, String> {
        let from = self.position;
        let to = (from + CHUNK_SAMPLES).min(self.audio.len());
        if from == to {
            return Ok(None);
        }
        if self.realtime {
            // 마이크처럼 조각이 끝나는 시각에 내보낸다.
            let started = *self.started.get_or_insert_with(Instant::now);
            let due = Duration::from_secs_f64(to as f64 / SAMPLE_RATE as f64);
            thread::sleep(due.saturating_sub(started.elapsed()));
        }
        self.position = to;
        Ok(Some(match &mut self.stereo {
            None => AudioChunk { samples: self.audio[from..to].to_vec(), channel_peaks: None },
            Some((downmix, delays)) => {
                let channel = |i: usize, delay: usize| match i.checked_sub(delay) {
                    None => 0.0,
                    Some(source) if delay > 0 => self.audio[source] * FAR_MIC_GAIN,
                    Some(source) => self.audio[source],
                };
                let interleaved: Vec<f32> = (from..to).flat_map(|i| delays.map(|delay| channel(i, delay))).collect();
                let samples = downmix.process(&interleaved);
                AudioChunk { samples, channel_peaks: Some(downmix.peaks()) }
            }
        }))
    }
}

/// 표준 정규 분포를 따르는 난수. 시험을 되풀이해도 같은 값이 나온다.
#[derive(Default)]
struct Noise(u64);

impl Noise {
    /// 0보다 크고 1 이하인 난수(SplitMix64).
    fn uniform(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1 << 24) as f32 + f32::EPSILON
    }
}

impl Iterator for Noise {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        // Box-Muller 변환.
        let radius = (-2.0 * self.uniform().ln()).max(0.0).sqrt();
        Some(radius * (TAU * self.uniform()).cos())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Replay = Replay { realtime: false, gain_db: 0.0, noise_db: None, stereo_delay: None };

    fn play(pcm: Vec<f32>, how: Replay) -> (Vec<f32>, usize, Option<[f32; 2]>) {
        let mut source = Playback::new(pcm, &how);
        let (mut samples, mut chunks, mut peaks) = (Vec::new(), 0, None);
        while let Some(chunk) = source.next().unwrap() {
            samples.extend(chunk.samples);
            chunks += 1;
            peaks = peaks.or(chunk.channel_peaks);
        }
        (samples, chunks, peaks)
    }

    #[test]
    fn a_second_of_silence_follows_the_recording() {
        let (samples, chunks, peaks) = play(vec![0.5; 1000], PLAIN);
        assert_eq!(samples.len(), 1000 + SAMPLE_RATE);
        assert_eq!(chunks, samples.len().div_ceil(CHUNK_SAMPLES));
        assert_eq!((samples[999], samples[1000], peaks), (0.5, 0.0, None));
    }

    #[test]
    fn the_level_and_the_noise_are_set_in_decibels() {
        let (samples, ..) = play(vec![1.0; 1000], Replay { gain_db: -20.0, ..PLAIN });
        assert!((samples[0] - 0.1).abs() < 1e-6);
        let (samples, ..) = play(vec![0.0; 100_000], Replay { noise_db: Some(-40.0), ..PLAIN });
        assert!((level::to_db(level::rms(&samples)) + 40.0).abs() < 0.2);
    }

    #[test]
    fn the_far_microphone_is_late_and_quiet() {
        let pcm: Vec<f32> = Noise::default().take(20_000).map(|x| x * 0.1).collect();
        let (samples, _, peaks) = play(pcm, Replay { stereo_delay: Some(5), ..PLAIN });
        let [left, right] = peaks.unwrap();
        assert!(right < left, "{left} {right}");
        assert_eq!(samples.len(), 20_000 + SAMPLE_RATE);
    }

    #[test]
    fn realtime_playback_takes_as_long_as_the_audio() {
        let started = Instant::now();
        let mut source = Playback::new(Vec::new(), &Replay { realtime: true, ..PLAIN });
        for _ in 0..5 {
            source.next().unwrap();
        }
        assert!(started.elapsed() >= Duration::from_millis(150));
    }
}
