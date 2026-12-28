//! 받아쓰기에 넣는 소리.

use std::{
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::{CHUNK_SAMPLES, SAMPLE_RATE},
    state::Unheard,
};
use verbatim_engine::asr::Abort;

/// 보고 있는 사람이 없을 때 한 번에 읽는 조각의 수(128 ms). CPU가 깨어나는 횟수를 줄인다.
pub const HIDDEN_CHUNKS: usize = 4;

/// 16 kHz mono 샘플을 조각 단위로 내는 입력.
pub trait AudioSource {
    /// 조각 `chunks`개가 준비될 때까지 기다린다. `chunks`는 [`HIDDEN_CHUNKS`]까지다. 입력이 끝났으면 `None`.
    fn next(&mut self, chunks: usize) -> Result<Option<Vec<f32>>, String>;

    /// 시스템이 소리 대신 무음을 주고 있으면 그 까닭.
    fn unheard(&self) -> Option<Unheard> {
        None
    }
}

/// 음성 파일을 마이크처럼 흘려보내는 입력.
#[derive(Clone)]
pub struct Playback {
    audio: Vec<f32>,
    position: usize,
    /// 실제 시간에 맞춰 내보낼 때 첫 조각을 낸 시각.
    started: Option<Instant>,
    realtime: bool,
    /// 켜지면 소리가 끝난 것으로 본다.
    stop: Abort,
}

impl Playback {
    pub fn new(mut audio: Vec<f32>, realtime: bool) -> Self {
        // 마지막 발화가 VAD에서 닫히도록 끝에 침묵 1초를 덧붙인다.
        audio.resize(audio.len() + SAMPLE_RATE, 0.0);
        Self { audio, position: 0, started: None, realtime, stop: Abort::default() }
    }

    /// `stop`이 켜지면 남은 소리를 내보내지 않는다.
    pub fn until(self, stop: &Abort) -> Self {
        Self { stop: stop.clone(), ..self }
    }
}

impl AudioSource for Playback {
    fn next(&mut self, chunks: usize) -> Result<Option<Vec<f32>>, String> {
        let from = self.position;
        let to = (from + chunks * CHUNK_SAMPLES).min(self.audio.len());
        if from == to || self.stop.is_set() {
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
        while let Some(chunk) = source.next(1).unwrap() {
            samples.extend(chunk);
            chunks += 1;
        }
        assert_eq!((samples.len(), chunks), (1000 + SAMPLE_RATE, samples.len().div_ceil(CHUNK_SAMPLES)));
        assert_eq!((samples[999], samples[1000]), (0.5, 0.0));
    }

    #[test]
    fn nothing_more_is_heard_once_it_is_stopped() {
        let stop = Abort::default();
        let mut source = Playback::new(vec![0.5; 4 * CHUNK_SAMPLES], false).until(&stop);
        assert!(source.next(1).unwrap().is_some());
        stop.set(true);
        assert_eq!(source.next(1).unwrap(), None);
    }

    #[test]
    fn several_chunks_can_be_read_at_once() {
        let mut source = Playback::new(vec![0.5; 4 * CHUNK_SAMPLES], false);
        assert_eq!(source.next(HIDDEN_CHUNKS).unwrap(), Some(vec![0.5; HIDDEN_CHUNKS * CHUNK_SAMPLES]));
    }

    #[test]
    fn realtime_playback_takes_as_long_as_the_audio() {
        let started = Instant::now();
        let mut source = Playback::new(Vec::new(), true);
        for _ in 0..5 {
            source.next(1).unwrap();
        }
        assert!(started.elapsed() >= Duration::from_millis(150));
    }
}
