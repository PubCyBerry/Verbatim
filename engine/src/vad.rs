//! 음성 구간을 찾는 VAD 모델(Silero VAD). 모델이 모르는 속삭임은 소리의 크기로 찾는다.

use verbatim_core::{
    audio::SAMPLE_RATE,
    vad::{Whispers, ms_to_samples},
};
use verbatim_nn::audio::{self, vad::FRAME};

use crate::Result;

/// 속삭이는 구간의 앞에 붙여 음성 모델에 들려주는 소리. 말 찾기가 놓친 앞부분이 여기에 있다. 보통 목소리에는 붙이지 않는다. 둘레에서 남이 한
/// 말까지 적는다.
const LEAD_MS: u32 = 8_000;

/// 앞에 붙인 소리까지 합쳐 한 번에 들려주는 길이. NPU용 encoder의 그래프는 30초다.
const LONGEST_MS: u32 = 29_500;

/// 16 kHz mono 음성을 임의의 크기로 넣으면 프레임마다 음성 확률을 하나씩 낸다.
pub struct Vad {
    model: audio::Vad,
    /// 속삭임도 찾을 때만 있다.
    whispers: Option<Whispers>,
    /// 아직 프레임 하나가 되지 않은 음성.
    rest: Vec<f32>,
}

impl Vad {
    #[expect(clippy::new_without_default, reason = "가중치를 읽는 일이라 기본값이 아니다")]
    pub fn new() -> Self {
        Self { model: audio::Vad::new(), whispers: None, rest: Vec::new() }
    }

    /// 프레임 하나의 샘플 수.
    pub fn frame_samples(&self) -> usize {
        FRAME
    }

    /// 이번 호출로 완성된 프레임들의 음성 확률. 완성되지 않은 프레임은 다음 호출과 이어진다.
    pub fn feed(&mut self, pcm: &[f32]) -> Result<Vec<f32>> {
        let mut probs = Vec::new();
        self.model.feed(pcm, |prob| probs.push(prob)).map_err(|e| format!("VAD failed: {e}"))?;
        if let Some(whispers) = &mut self.whispers {
            self.rest.extend_from_slice(pcm);
            let done = probs.len() * FRAME;
            for (prob, frame) in probs.iter_mut().zip(self.rest[..done].as_chunks::<FRAME>().0) {
                *prob = whispers.accept(frame, *prob);
            }
            self.rest.drain(..done);
        }
        Ok(probs)
    }

    /// 음성 모델에 들려줄 수 있는, 구간보다 먼저 난 소리의 샘플 수.
    pub const LEAD: u64 = LEAD_MS as u64 * SAMPLE_RATE as u64 / 1_000;

    /// 방금 닫혔거나 열려 있는 구간(`start`부터 `end` 앞까지)을 음성 모델에 들려줄 때 시작할 자리. 앞 구간에 든 소리인지는 부르는 쪽이 본다.
    pub fn hears_from(&self, start: u64, end: u64) -> u64 {
        let lead = if self.whispers.as_ref().is_some_and(Whispers::is_unvoiced) { Self::LEAD } else { 0 };
        start.saturating_sub(lead).max(end.saturating_sub(ms_to_samples(LONGEST_MS)))
    }

    /// 구간이 열렸다. 구간마다 [`Self::hears_from`]을 부르기 전에 알린다.
    pub fn open(&mut self) {
        self.whispers.iter_mut().for_each(Whispers::open);
    }

    /// 지금 속삭이는 중인지 여부. 숨소리 하나는 속삭임으로 보지 않는다.
    pub fn whispering(&self) -> bool {
        self.whispers.as_ref().is_some_and(Whispers::whispering)
    }

    /// 앞서 넣은 음성을 잊는다. `whispers`면 이제부터 속삭임도 찾는다.
    pub fn reset(&mut self, whispers: bool) {
        self.model.reset();
        self.whispers = whispers.then(Whispers::default);
        self.rest.clear();
    }
}
