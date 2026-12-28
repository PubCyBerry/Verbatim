//! 화자 구분 모델(Nemotron 3 Diarization).

use std::{path::Path, sync::Arc};

use verbatim_core::{
    audio::{SAMPLE_RATE, samples_to_ms},
    speaker::{SpeakerTurn, clean_turns},
};
use verbatim_nn::{diar, gguf::Gguf, kernels::Pool};

use crate::Result;

/// 구간마다 뒤에 붙이는 침묵. 모델은 80 ms마다 결과를 내고 mel 계산은 창의 절반을 남겨 두므로, 침묵이 없으면 구간의
/// 마지막 100 ms가 다음 구간과 함께 처리된다.
const PAD_SAMPLES: usize = SAMPLE_RATE / 5;

/// 화자 구분 모델의 가중치. 스레드도 계산용 메모리도 없다.
#[derive(Clone)]
pub struct DiarizerWeights(Arc<diar::Diarizer>);

/// 구간을 말한 순서대로 넣으면 앞선 구간의 화자를 기억해 같은 사람에게 같은 번호를 준다.
/// 번호는 처음 말한 순서대로 1부터 붙는다.
pub struct Diarizer {
    model: diar::Diarizer,
    pool: Pool,
    scratch: Vec<f32>,
    /// 모델이 기억하는 구간의 번호와, 넣은 음성에서의 시작과 길이(ms).
    heard: Vec<(i32, i64, i64)>,
}

impl Diarizer {
    pub fn open(path: &Path, threads: usize) -> Result<Self> {
        let mut pool = Pool::new(threads);
        let model = Gguf::open(path).and_then(|gguf| diar::Diarizer::load(&gguf, &mut pool));
        let model = model.map_err(|e| format!("diarization model load failed: {e}"))?;
        Ok(Self { model, pool, scratch: Vec::new(), heard: Vec::new() })
    }

    /// `weights`의 가중치를 함께 쓰면서 화자는 따로 기억하는 것을 만든다.
    pub fn sharing(weights: &DiarizerWeights, threads: usize) -> Self {
        Self { model: weights.0.another(), pool: Pool::new(threads), scratch: Vec::new(), heard: Vec::new() }
    }

    /// 이 모델의 가중치. 이것이 남아 있으면 모델을 닫아도 가중치는 메모리에 남는다.
    pub fn weights(&self) -> DiarizerWeights {
        DiarizerWeights(Arc::new(self.model.another()))
    }

    /// 말하는 동안 뒤따라 한 번 더 구해, 끝난 뒤에 [`second_look`](Self::second_look)으로 받을 수 있게 한다.
    pub fn looking_twice(mut self) -> Self {
        self.model.look_twice();
        self
    }

    /// 모델이 구분할 수 있는 화자 수.
    pub fn max_speakers(&self) -> usize {
        self.model.max_speakers()
    }

    /// 구간 하나에서 누가 말했는지 구한다. 모델이 화자를 정하지 못하면 비어 있다.
    ///
    /// 실패하면 화자 번호가 처음부터 다시 매겨진다.
    pub fn label(&mut self, id: i32, pcm: &[f32]) -> Result<Vec<SpeakerTurn>> {
        self.pad(pcm);
        let start = samples_to_ms(self.model.fed()) as i64;
        let length = samples_to_ms(pcm.len()) as i64;
        let turns = self.model.feed(&mut self.pool, &self.scratch).map_err(|e| {
            self.model.reset();
            self.heard.clear();
            format!("diarization failed: {e}")
        })?;
        self.heard.push((id, start, length));
        Ok(within(&turns, start, length))
    }

    /// 구간을 넣기만 한다. 화자는 끝난 뒤에 [`second_look`](Self::second_look)으로만 받는다.
    pub fn hear(&mut self, id: i32, pcm: &[f32]) -> Result<()> {
        self.pad(pcm);
        let start = samples_to_ms(self.model.fed()) as i64;
        self.model.hear(&mut self.pool, &self.scratch).map_err(|e| {
            self.reset();
            format!("diarization failed: {e}")
        })?;
        self.heard.push((id, start, samples_to_ms(pcm.len()) as i64));
        Ok(())
    }

    fn pad(&mut self, pcm: &[f32]) {
        self.scratch.clear();
        self.scratch.extend_from_slice(pcm);
        self.scratch.resize(pcm.len() + PAD_SAMPLES, 0.0);
    }

    /// 모델이 한 번에 듣는 만큼 모였으면 뒤따라 한 번 더 구한다. 결과는 끝난 뒤에 받는다. 모델을 실행했으면 아직 한 번 더 구하지 않은
    /// 음성의 길이(ms)를 돌려준다.
    pub fn catch_up(&mut self) -> Option<usize> {
        self.model.catch_up(&mut self.pool).map(|left| left * diar::FRAME_MS)
    }

    /// 모델이 기억하는 구간마다 한 번 더 구한 화자. 다시 구할 것이 없으면 비어 있다.
    ///
    /// 화자 번호는 [`label`](Self::label)이 준 것과 따로 매겨진다.
    pub fn second_look(&mut self) -> Vec<(i32, Vec<SpeakerTurn>)> {
        let Some(turns) = self.model.second_look(&mut self.pool) else { return Vec::new() };
        self.heard.iter().map(|&(id, start, length)| (id, within(&turns, start, length))).collect()
    }

    /// 지금까지의 화자를 잊는다. 다음에 처음 말하는 화자가 다시 1번이 된다.
    pub fn reset(&mut self) {
        self.model.reset();
        self.heard.clear();
    }
}

/// `start`에서 시작해 `length`만큼 이어지는 구간에 있는 발화. 시각은 구간의 처음부터 센다.
fn within(turns: &[diar::Turn], start: i64, length: i64) -> Vec<SpeakerTurn> {
    let at = |frame: usize| ((frame * diar::FRAME_MS) as i64 - start).clamp(0, length);
    let turns = turns.iter().map(|turn| SpeakerTurn {
        speaker: turn.speaker as i32 + 1,
        start_ms: at(turn.start),
        end_ms: at(turn.end),
    });
    clean_turns(turns.collect())
}
