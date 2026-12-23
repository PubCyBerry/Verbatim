//! 받아쓰기에 넣는 소리.

use std::{
    thread,
    time::{Duration, Instant},
};

use verbatim_core::audio::{CHUNK_SAMPLES, SAMPLE_RATE};

/// 16 kHz mono 샘플을 조각 단위로 내는 입력.
pub trait AudioSource {
    /// 다음 조각이 준비될 때까지 기다린다. 입력이 끝났으면 `None`.
    fn next(&mut self) -> Result<Option<Vec<f32>>, String>;
}

/// 음성 파일을 마이크처럼 흘려보내는 입력.
pub struct Playback {
    audio: Vec<f32>,
    position: usize,
    /// 실제 시간에 맞춰 내보낼 때 첫 조각을 낸 시각.
    started: Option<Instant>,
    realtime: bool,
}

impl Playback {
    pub fn new(mut audio: Vec<f32>, realtime: bool) -> Self {
        // 마지막 발화가 VAD에서 닫히도록 끝에 침묵 1초를 덧붙인다.
        audio.resize(audio.len() + SAMPLE_RATE, 0.0);
        Self { audio, position: 0, started: None, realtime }
    }
}

impl AudioSource for Playback {
    fn next(&mut self) -> Result<Option<Vec<f32>>, String> {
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
        Ok(Some(self.audio[from..to].to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_silence_follows_the_recording() {
        let mut source = Playback::new(vec![0.5; 1000], false);
        let (mut samples, mut chunks) = (Vec::new(), 0);
        while let Some(chunk) = source.next().unwrap() {
            samples.extend(chunk);
            chunks += 1;
        }
        assert_eq!((samples.len(), chunks), (1000 + SAMPLE_RATE, samples.len().div_ceil(CHUNK_SAMPLES)));
        assert_eq!((samples[999], samples[1000]), (0.5, 0.0));
    }

    #[test]
    fn realtime_playback_takes_as_long_as_the_audio() {
        let started = Instant::now();
        let mut source = Playback::new(Vec::new(), true);
        for _ in 0..5 {
            source.next().unwrap();
        }
        assert!(started.elapsed() >= Duration::from_millis(150));
    }
}
