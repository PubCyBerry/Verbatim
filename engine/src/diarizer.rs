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

/// 구간의 번호와, 소리의 처음부터 잰 시작과 길이(ms).
pub type Span = (i32, u64, u64);

/// 화자 구분 모델의 가중치. 스레드도 계산용 메모리도 없다.
#[derive(Clone)]
pub struct DiarizerWeights(Arc<diar::Diarizer>);

/// 구간을 말한 순서대로 넣으면 앞선 구간의 화자를 기억해 같은 사람에게 같은 번호를 준다.
/// 번호는 처음 말한 순서대로 1부터 붙는다.
pub struct Diarizer {
    model: diar::Diarizer,
    pool: Pool,
    scratch: Vec<f32>,
    /// 자르지 않은 소리를 듣다가 실패했는지 여부. 그 뒤의 자리가 맞지 않으므로 결과를 내지 않는다.
    lost: bool,
}

impl Diarizer {
    pub fn open(path: &Path, threads: usize) -> Result<Self> {
        let mut pool = Pool::new(threads);
        let model = Gguf::open(path).and_then(|gguf| diar::Diarizer::load(&gguf, &mut pool));
        let model = model.map_err(|e| format!("diarization model load failed: {e}"))?;
        Ok(Self { model, pool, scratch: Vec::new(), lost: false })
    }

    /// `weights`의 가중치를 함께 쓰면서 화자는 따로 기억하는 것을 만든다.
    pub fn sharing(weights: &DiarizerWeights, threads: usize) -> Self {
        Self { model: weights.0.another(), pool: Pool::new(threads), scratch: Vec::new(), lost: false }
    }

    /// 이 모델의 가중치. 이것이 남아 있으면 모델을 닫아도 가중치는 메모리에 남는다.
    pub fn weights(&self) -> DiarizerWeights {
        DiarizerWeights(Arc::new(self.model.another()))
    }

    /// 구간으로 자르지 않은 소리를 [`listen`](Self::listen)으로 듣게 한다. 화자는 끝난 뒤에 [`speakers`](Self::speakers)로 받는다.
    pub fn listening(mut self) -> Self {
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
    pub fn label(&mut self, pcm: &[f32]) -> Result<Vec<SpeakerTurn>> {
        self.pad(pcm);
        let start = samples_to_ms(self.model.fed()) as i64;
        let length = samples_to_ms(pcm.len()) as i64;
        let turns = self.model.feed(&mut self.pool, &self.scratch).map_err(|e| {
            self.model.reset();
            format!("diarization failed: {e}")
        })?;
        Ok(within(&turns, start, length))
    }

    /// 소리를 처음부터 빠짐없이 이어 듣는다. 말과 말 사이도 그대로 넣는다. 모델이 한 번에 듣는 만큼 모일 때마다 실행한다.
    pub fn listen(&mut self, pcm: &[f32]) -> Result<()> {
        if self.lost {
            return Ok(());
        }
        self.model.hear(&mut self.pool, pcm).map_err(|e| {
            self.lost = true;
            format!("diarization failed: {e}")
        })?;
        self.model.catch_up(&mut self.pool);
        Ok(())
    }

    /// 들은 소리의 구간마다 누가 말했는지. `spans`는 구간의 번호와, 소리에서의 시작과 길이(ms)다. 듣다가 실패했으면 비어 있다.
    pub fn speakers(&mut self, spans: &[Span]) -> Vec<(i32, Vec<SpeakerTurn>)> {
        self.pad(&[]);
        if self.lost || self.model.hear(&mut self.pool, &self.scratch).is_err() {
            return Vec::new();
        }
        let Some(turns) = self.model.second_look(&mut self.pool) else { return Vec::new() };
        spans.iter().map(|&(id, start, length)| (id, within(&turns, start as i64, length as i64))).collect()
    }

    fn pad(&mut self, pcm: &[f32]) {
        self.scratch.clear();
        self.scratch.extend_from_slice(pcm);
        self.scratch.resize(pcm.len() + PAD_SAMPLES, 0.0);
    }

    /// 지금까지의 화자를 잊는다. 다음에 처음 말하는 화자가 다시 1번이 된다.
    pub fn reset(&mut self) {
        self.model.reset();
        self.lost = false;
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
