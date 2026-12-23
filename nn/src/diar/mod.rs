//! 누가 언제 말했는지 구하는 모델(Nemotron 3 Diarization).
//!
//! 구간을 말한 순서대로 넣으면 앞선 구간의 화자를 기억해 같은 사람에게 같은 번호를 준다.

mod encoder;
mod memory;

use self::{
    encoder::Encoder,
    memory::{ACTIVE, Memory, MemoryConfig},
};
use crate::{
    Result,
    audio::{Mel, MelConfig},
    gguf::Gguf,
    kernels::Pool,
};

/// 한 번에 확률을 내는 프레임과, 그 뒤에 이어서 듣는 프레임의 수의 한도.
struct Step {
    chunk: usize,
    ahead: usize,
}

/// 발화 시간을 세는 단위(ms).
pub const FRAME_MS: usize = 10;

/// 화자 한 명이 이어서 말한 시간. 단위는 [`FRAME_MS`]이고 [`Diarizer::reset`] 뒤에 넣은 음성의 처음부터 센다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// 0부터 센다.
    pub speaker: usize,
    pub start: usize,
    pub end: usize,
}

pub struct Diarizer {
    encoder: Encoder,
    memory: Memory,
    step: Step,
    mel: Mel,
    hop: usize,
    /// 프레임을 확정하기 전에 기다리는 샘플 수. 창의 절반보다 길어야 한다.
    margin: usize,
    /// 아직 확률을 내지 않은 프레임에 필요한 샘플.
    pcm: Vec<f32>,
    /// `pcm`의 첫 샘플이 있는 프레임과, 지금까지 확률을 낸 프레임의 수.
    from: usize,
    done: usize,
    features: Vec<f32>,
}

/// 첫 프레임의 창과 pre-emphasis에 필요한 앞쪽 프레임의 수.
const BEFORE: usize = 2;

impl Diarizer {
    pub fn load(gguf: &Gguf, pool: &mut Pool) -> Result<Self> {
        let encoder = Encoder::load(gguf, pool)?;
        let width = encoder.config().width;
        let size = |name: &str| gguf.size(&format!("stt.nemotron3_diar.stream.{name}"));
        let step = Step { chunk: size("chunk_len")?, ahead: size("chunk_right_context")? };
        let mel = MelConfig::read(gguf)?;
        if step.chunk == 0
            || mel.n_mels != encoder.config().mels
            || mel.n_fft > 2 * BEFORE * mel.hop
            || mel.hop != 16 * FRAME_MS
        {
            return Err("unsupported diarization frontend".into());
        }
        Ok(Self {
            memory: Memory::new(MemoryConfig::read(gguf, width)?, gguf.floats("diar.sil_emb", &[width])?.to_vec()),
            encoder,
            step,
            hop: mel.hop,
            margin: mel.n_fft / 2,
            mel: Mel::new(mel)?,
            pcm: Vec::new(),
            from: 0,
            done: 0,
            features: Vec::new(),
        })
    }

    /// 모델이 구분할 수 있는 화자 수.
    pub fn max_speakers(&self) -> usize {
        self.encoder.config().speakers
    }

    /// [`reset`](Self::reset) 뒤에 넣은 샘플 수.
    pub fn fed(&self) -> usize {
        self.from * self.hop + self.pcm.len()
    }

    /// 지금까지의 음성과 화자를 잊는다.
    pub fn reset(&mut self) {
        self.memory.clear();
        self.pcm.clear();
        (self.from, self.done) = (0, 0);
    }

    /// 음성을 이어 넣고, 확정할 수 있는 데까지 누가 말했는지 구한다.
    ///
    /// 80 ms 단위로 확정하고 남은 음성은 다음에 계산하므로, 끝까지 알고 싶으면 뒤에 침묵을 붙여 넣는다.
    pub fn feed(&mut self, pool: &mut Pool, pcm: &[f32]) -> Result<Vec<Turn>> {
        if !pcm.iter().all(|x| x.is_finite()) {
            return Err("the audio has a value that is not finite".into());
        }
        self.pcm.extend_from_slice(pcm);
        let (stack, mels) = (self.encoder.config().stack, self.encoder.config().mels);
        let fed = self.fed();
        let settled = if fed < self.margin { 0 } else { (fed / self.hop).min((fed - self.margin) / self.hop + 1) };
        let end = self.done + settled.saturating_sub(self.done) / stack * stack;
        if end == self.done {
            return Ok(Vec::new());
        }
        self.mel.reset();
        self.mel.compute(&self.pcm, 0, &mut self.features)?;

        let mut turns = Turns::new(self.max_speakers(), self.done);
        while self.done < end {
            let next = end.min(self.done + self.step.chunk * stack);
            let ahead = end.min(next + self.step.ahead * stack);
            let mel = &self.features[(self.done - self.from) * mels..(ahead - self.from) * mels];
            turns.add(self.run(pool, mel.to_vec(), (next - self.done) / stack));
            self.done = next;
        }
        let from = self.done.saturating_sub(BEFORE);
        self.pcm.drain(..(from - self.from) * self.hop);
        self.from = from;
        Ok(turns.finish())
    }

    /// `mel`의 앞 `chunk`개 묶음의 확률을 구하고 기억에 넣는다.
    fn run(&mut self, pool: &mut Pool, mel: Vec<f32>, chunk: usize) -> Vec<f32> {
        let (width, stack, speakers) = {
            let c = self.encoder.config();
            (c.width, c.stack, c.speakers)
        };
        let (old, skip) = (self.memory.len(), self.memory.settled());
        let out = self.encoder.run(pool, &self.memory.values(), &mel, skip);
        // 기억에는 묶음마다의 평균을 넣는다.
        let end = (old - skip + chunk) * stack * speakers;
        let probs = &out.probs[..end];
        let mean =
            |group: &[f32], speaker: usize| group.iter().skip(speaker).step_by(speakers).sum::<f32>() / stack as f32;
        let means: Vec<f32> = probs
            .chunks_exact(stack * speakers)
            .flat_map(|group| (0..speakers).map(move |speaker| mean(group, speaker)))
            .collect();
        let fresh = probs[(old - skip) * stack * speakers..].to_vec();
        self.memory.push(&out.embedded[..chunk * width], &means);
        fresh
    }
}

/// 프레임마다의 확률을 발화 시간으로 묶는다.
struct Turns {
    open: Vec<Option<usize>>,
    at: usize,
    turns: Vec<Turn>,
}

impl Turns {
    fn new(speakers: usize, at: usize) -> Self {
        Self { open: vec![None; speakers], at, turns: Vec::new() }
    }

    fn add(&mut self, probs: Vec<f32>) {
        for probs in probs.chunks_exact(self.open.len()) {
            for (speaker, (open, &p)) in self.open.iter_mut().zip(probs).enumerate() {
                if p > ACTIVE {
                    open.get_or_insert(self.at);
                } else if let Some(start) = open.take() {
                    self.turns.push(Turn { speaker, start, end: self.at });
                }
            }
            self.at += 1;
        }
    }

    /// 발화 시간을 시작한 순서로 돌려준다.
    fn finish(mut self) -> Vec<Turn> {
        let end = self.at;
        let open = self.open.iter().enumerate();
        self.turns.extend(open.filter_map(|(speaker, start)| start.map(|start| Turn { speaker, start, end })));
        self.turns.sort_by_key(|turn| (turn.start, turn.speaker));
        self.turns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probabilities_become_turns() {
        let mut turns = Turns::new(2, 100);
        turns.add(vec![0.9, 0.1, 0.9, 0.6, 0.2, 0.7]);
        turns.add(vec![0.0, 0.8, 0.9, 0.5]);
        let turn = |speaker, start, end| Turn { speaker, start, end };
        assert_eq!(turns.finish(), [turn(0, 100, 102), turn(1, 101, 104), turn(0, 104, 105)]);
    }
}
