//! 음성 구간을 찾는 VAD 모델(Silero VAD).

use verbatim_nn::audio::{self, vad::FRAME};

use crate::Result;

/// 16 kHz mono 음성을 임의의 크기로 넣으면 프레임마다 음성 확률을 하나씩 낸다.
pub struct Vad(audio::Vad);

impl Vad {
    #[expect(clippy::new_without_default, reason = "가중치를 읽는 일이라 기본값이 아니다")]
    pub fn new() -> Self {
        Self(audio::Vad::new())
    }

    /// 프레임 하나의 샘플 수.
    pub fn frame_samples(&self) -> usize {
        FRAME
    }

    /// 이번 호출로 완성된 프레임들의 음성 확률. 완성되지 않은 프레임은 다음 호출과 이어진다.
    pub fn feed(&mut self, pcm: &[f32]) -> Result<Vec<f32>> {
        let mut probs = Vec::new();
        self.0.feed(pcm, |prob| probs.push(prob)).map_err(|e| format!("VAD failed: {e}"))?;
        Ok(probs)
    }

    /// 앞서 넣은 음성을 잊는다.
    pub fn reset(&mut self) {
        self.0.reset();
    }
}
