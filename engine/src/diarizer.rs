//! 화자 구분 모델(Nemotron 3 Diarization).

use std::path::Path;

use verbatim_core::{
    audio::{SAMPLE_RATE, samples_to_ms},
    speaker::{SpeakerTurn, clean_turns},
};
use verbatim_nn::{diar, gguf::Gguf, kernels::Pool};

use crate::Result;

/// 구간마다 뒤에 붙이는 침묵. 모델은 80 ms마다 결과를 내고 mel 계산은 창의 절반을 남겨 두므로, 침묵이 없으면 구간의
/// 마지막 100 ms가 다음 구간과 함께 처리된다.
const PAD_SAMPLES: usize = SAMPLE_RATE / 5;

/// 구간을 말한 순서대로 넣으면 앞선 구간의 화자를 기억해 같은 사람에게 같은 번호를 준다.
/// 번호는 처음 말한 순서대로 1부터 붙는다.
pub struct Diarizer {
    model: diar::Diarizer,
    pool: Pool,
    scratch: Vec<f32>,
}

impl Diarizer {
    pub fn open(path: &Path, threads: usize) -> Result<Self> {
        let mut pool = Pool::new(threads);
        let model = Gguf::open(path).and_then(|gguf| diar::Diarizer::load(&gguf, &mut pool));
        let model = model.map_err(|e| format!("diarization model load failed: {e}"))?;
        Ok(Self { model, pool, scratch: Vec::new() })
    }

    /// 모델이 구분할 수 있는 화자 수.
    pub fn max_speakers(&self) -> usize {
        self.model.max_speakers()
    }

    /// 구간 하나에서 누가 말했는지 구한다. 모델이 화자를 정하지 못하면 비어 있다.
    ///
    /// 실패하면 화자 번호가 처음부터 다시 매겨진다.
    pub fn label(&mut self, pcm: &[f32]) -> Result<Vec<SpeakerTurn>> {
        self.scratch.clear();
        self.scratch.extend_from_slice(pcm);
        self.scratch.resize(pcm.len() + PAD_SAMPLES, 0.0);
        let start = samples_to_ms(self.model.fed()) as i64;
        let length = samples_to_ms(pcm.len()) as i64;
        let turns = self.model.feed(&mut self.pool, &self.scratch).map_err(|e| {
            self.model.reset();
            format!("diarization failed: {e}")
        })?;
        let within = |frame: usize| ((frame * diar::FRAME_MS) as i64 - start).clamp(0, length);
        let turns = turns.into_iter().map(|turn| SpeakerTurn {
            speaker: turn.speaker as i32 + 1,
            start_ms: within(turn.start),
            end_ms: within(turn.end),
        });
        Ok(clean_turns(turns.collect()))
    }

    /// 지금까지의 화자를 잊는다. 다음에 처음 말하는 화자가 다시 1번이 된다.
    pub fn reset(&mut self) {
        self.model.reset();
    }
}
