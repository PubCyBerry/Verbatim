//! 누가 언제 말했는지 구하는 모델(Nemotron 3 Diarization).
//!
//! 구간을 말한 순서대로 넣으면 앞선 구간의 화자를 기억해 같은 사람에게 같은 번호를 준다.

mod encoder;
mod memory;

use self::{
    encoder::{Encoder, Fresh},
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

/// 음성이 [`Step`]만큼 모일 때마다 뒤따라 한 번 더 구하는 데 필요한 것.
///
/// 짧은 구간을 바로 구하면 모델이 앞뒤의 음성을 적게 들어, 한 사람을 둘로 나누거나 비슷한 두 사람을 합치기도 한다.
#[derive(Clone)]
struct Second {
    memory: Memory,
    /// 아직 구하지 않은 프레임의 값. 첫 층은 프레임마다 따로 계산되므로 음성을 다시 읽지 않아도 된다.
    waiting: Vec<f32>,
    turns: Turns,
    /// 처음에 구하면서 모델을 실행한 횟수와, 처음에 구하지 않고 바로 넣은 음성이 있는지.
    runs: usize,
    unseen: bool,
}

impl Second {
    /// `waiting`의 앞에서부터 한 번 실행하고, 구한 프레임을 뺀다.
    fn step(&mut self, encoder: &mut Encoder, pool: &mut Pool, step: &Step) {
        let width = encoder.config().width;
        let count = self.waiting.len() / width;
        let chunk = count.min(step.chunk);
        let fresh = Fresh::Embedded(&self.waiting[..count.min(step.chunk + step.ahead) * width]);
        self.turns.add(run(encoder, &mut self.memory, pool, fresh, chunk));
        self.waiting.drain(..chunk * width);
    }
}

pub struct Diarizer {
    second: Option<Second>,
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
            second: None,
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

    /// 가중치를 함께 쓰면서 화자는 따로 기억하는 것을 하나 더 만든다. 들은 음성과 [`look_twice`](Self::look_twice)는 옮기지 않는다.
    pub fn another(&self) -> Self {
        Self {
            second: None,
            memory: self.memory.fresh(),
            encoder: self.encoder.another(),
            step: Step { chunk: self.step.chunk, ahead: self.step.ahead },
            mel: self.mel.clone(),
            hop: self.hop,
            margin: self.margin,
            pcm: Vec::new(),
            from: 0,
            done: 0,
            features: Vec::new(),
        }
    }

    /// 모델이 구분할 수 있는 화자 수.
    pub fn max_speakers(&self) -> usize {
        self.encoder.config().speakers
    }

    /// 그대로 기억하는 최근 프레임의 수, 넘칠 때 한 번에 옮기는 프레임의 수, 화자마다 추려 두는 프레임의 수의 합을 바꾼다.
    pub fn remember(&mut self, recent: usize, moved: usize, kept: Option<usize>) {
        self.memory.resize(recent, moved, kept);
    }

    /// 지금부터 넣는 음성을 [`catch_up`](Self::catch_up)으로 뒤따라 한 번 더 구한다. 음성을 넣기 전에 부른다.
    pub fn look_twice(&mut self) {
        assert_eq!(self.fed(), 0, "the audio before this is not kept");
        let (memory, turns) = (self.memory.fresh(), Turns::new(self.max_speakers(), 0));
        self.second = Some(Second { memory, waiting: Vec::new(), turns, runs: 0, unseen: false });
    }

    /// 넣은 음성이 모델이 한 번에 듣는 만큼 모였으면 한 번 더 구한다. [`feed`](Self::feed)의 결과를 쓴 뒤에 부른다.
    ///
    /// 모델을 실행했으면 아직 한 번 더 구하지 않은 음성의 길이([`FRAME_MS`] 단위)를 돌려준다.
    pub fn catch_up(&mut self, pool: &mut Pool) -> Option<usize> {
        let second = self.second.as_mut()?;
        let (width, stack) = (self.encoder.config().width, self.encoder.config().stack);
        let before = second.waiting.len();
        while second.waiting.len() >= (self.step.chunk + self.step.ahead) * width {
            second.step(&mut self.encoder, pool, &self.step);
        }
        (second.waiting.len() < before).then(|| second.waiting.len() / width * stack)
    }

    /// 지금까지 넣은 음성에서 한 번 더 구한 결과. 음성을 한꺼번에 넣었을 때와 같다.
    ///
    /// 처음 구할 때 모델을 한 번만 실행했으면 다시 구해도 같으므로 `None`이다. 뒤에 음성을 이어 넣고 다시 불러도 된다.
    pub fn second_look(&mut self, pool: &mut Pool) -> Option<Vec<Turn>> {
        self.catch_up(pool);
        let second = self.second.as_ref().filter(|second| second.runs > 1 || second.unseen)?;
        // 남은 음성은 뒤에 이어질 음성을 듣지 못한 채로 구하므로, 이어서 말할 때를 위해 복사본에서 구한다.
        let mut second = second.clone();
        while !second.waiting.is_empty() {
            second.step(&mut self.encoder, pool, &self.step);
        }
        Some(second.turns.finish())
    }

    /// [`reset`](Self::reset) 뒤에 넣은 샘플 수.
    pub fn fed(&self) -> usize {
        self.from * self.hop + self.pcm.len()
    }

    /// 지금까지의 음성과 화자를 잊는다.
    pub fn reset(&mut self) {
        self.memory.clear();
        if let Some(second) = &mut self.second {
            second.memory.clear();
            second.waiting.clear();
            (second.turns, second.runs, second.unseen) = (Turns::new(self.encoder.config().speakers, 0), 0, false);
        }
        self.pcm.clear();
        (self.from, self.done) = (0, 0);
    }

    /// 음성을 이어 넣기만 한다. 누가 말했는지는 [`catch_up`](Self::catch_up)과 [`second_look`](Self::second_look)으로만 구한다.
    ///
    /// 말하는 동안의 결과가 필요 없는 음성 파일에 쓴다. 먼저 [`look_twice`](Self::look_twice)를 불러야 한다.
    pub fn hear(&mut self, pool: &mut Pool, pcm: &[f32]) -> Result<()> {
        let end = self.settle(pcm)?;
        if end > self.done {
            let mels = self.encoder.config().mels;
            let second = self.second.as_mut().ok_or("the audio would be heard for nothing")?;
            let mel = &self.features[(self.done - self.from) * mels..(end - self.from) * mels];
            second.waiting.extend_from_slice(self.encoder.embed(pool, mel));
            second.unseen = true;
            self.finish(end);
        }
        Ok(())
    }

    /// 음성을 이어 넣고, 확정할 수 있는 데까지 누가 말했는지 구한다.
    ///
    /// 80 ms 단위로 확정하고 남은 음성은 다음에 계산하므로, 끝까지 알고 싶으면 뒤에 침묵을 붙여 넣는다.
    pub fn feed(&mut self, pool: &mut Pool, pcm: &[f32]) -> Result<Vec<Turn>> {
        let end = self.settle(pcm)?;
        if end == self.done {
            return Ok(Vec::new());
        }
        let (stack, mels) = (self.encoder.config().stack, self.encoder.config().mels);

        let mut turns = Turns::new(self.max_speakers(), self.done);
        while self.done < end {
            let next = end.min(self.done + self.step.chunk * stack);
            let ahead = end.min(next + self.step.ahead * stack);
            let mel = &self.features[(self.done - self.from) * mels..(ahead - self.from) * mels];
            let chunk = (next - self.done) / stack;
            turns.add(run(&mut self.encoder, &mut self.memory, pool, Fresh::Mel(mel), chunk));
            if let Some(second) = &mut self.second {
                second.waiting.extend_from_slice(self.encoder.embedded(chunk));
                second.runs += 1;
            }
            self.done = next;
        }
        self.finish(end);
        Ok(turns.finish())
    }

    /// 음성을 이어 넣고, 확정할 수 있는 마지막 프레임을 구한다. 새로 확정한 것이 있으면 `features`에 `from`부터의 값이 있다.
    fn settle(&mut self, pcm: &[f32]) -> Result<usize> {
        if !pcm.iter().all(|x| x.is_finite()) {
            return Err("the audio has a value that is not finite".into());
        }
        self.pcm.extend_from_slice(pcm);
        let stack = self.encoder.config().stack;
        let fed = self.fed();
        let settled = if fed < self.margin { 0 } else { (fed / self.hop).min((fed - self.margin) / self.hop + 1) };
        let end = self.done + settled.saturating_sub(self.done) / stack * stack;
        if end > self.done {
            self.mel.reset();
            self.mel.compute(&self.pcm, 0, &mut self.features)?;
        }
        Ok(end)
    }

    /// `end`까지 쓴 음성을 버린다.
    fn finish(&mut self, end: usize) {
        self.done = end;
        let from = end.saturating_sub(BEFORE);
        self.pcm.drain(..(from - self.from) * self.hop);
        self.from = from;
    }
}

/// `fresh`의 앞 `chunk`개 묶음의 확률을 구하고 기억에 넣는다.
fn run(encoder: &mut Encoder, memory: &mut Memory, pool: &mut Pool, fresh: Fresh, chunk: usize) -> Vec<f32> {
    let (width, stack, speakers) = {
        let c = encoder.config();
        (c.width, c.stack, c.speakers)
    };
    let (old, skip) = (memory.len(), memory.settled());
    let out = encoder.run(pool, &memory.values(), fresh, skip);
    // 기억에는 묶음마다의 평균을 넣는다.
    let end = (old - skip + chunk) * stack * speakers;
    let probs = &out.probs[..end];
    let mean = |group: &[f32], speaker: usize| group.iter().skip(speaker).step_by(speakers).sum::<f32>() / stack as f32;
    let means: Vec<f32> = probs
        .chunks_exact(stack * speakers)
        .flat_map(|group| (0..speakers).map(move |speaker| mean(group, speaker)))
        .collect();
    let fresh = probs[(old - skip) * stack * speakers..].to_vec();
    memory.push(&out.embedded[..chunk * width], &means);
    fresh
}

/// 프레임마다의 확률을 발화 시간으로 묶는다.
#[derive(Clone)]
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
