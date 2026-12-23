//! 점수에서 다음 토큰을 뽑는다.

use crate::kernels::vec::argmax;

/// 뽑는 방법.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sampling {
    /// 0이면 언제나 점수가 가장 높은 토큰을 고른다. 클수록 점수가 낮은 토큰도 자주 나온다.
    pub temperature: f32,
    /// 점수가 높은 순서로 이만큼에서만 뽑는다. 0이면 제한하지 않는다.
    pub top_k: usize,
    /// 확률이 높은 순서로 더해 이 값에 닿을 때까지의 토큰에서만 뽑는다. 1이면 제한하지 않는다.
    pub top_p: f32,
    /// 마지막 64개에 나온 토큰의 점수를 이 값으로 깎는다. 1이면 깎지 않는다.
    pub penalty: f32,
    /// 이번에 만든 생각과 답에 한 번이라도 나온 토큰의 점수에서 뺀다. 0이면 빼지 않는다.
    pub presence: f32,
}

impl Sampling {
    pub const GREEDY: Self = Self { temperature: 0.0, top_k: 0, top_p: 1.0, penalty: 1.0, presence: 0.0 };
}

/// 되풀이로 보는 범위.
const RECENT: usize = 64;
/// 온도로 나눈 점수가 가장 높은 것보다 이만큼 낮으면 뽑힐 일이 없다고 본다. 확률의 비가 10억분의 2다.
const FAR: f32 = 20.0;

pub(super) struct Sampler {
    sampling: Sampling,
    state: u64,
    recent: Vec<u32>,
    /// 지금까지 만든 토큰. 같은 것은 한 번만 적는다.
    made: Vec<u32>,
    scores: Vec<f32>,
    /// 뽑을 수 있는 토큰과 그 확률의 비.
    candidates: Vec<(f32, u32)>,
}

impl Sampler {
    /// `prompt`의 끝도 되풀이를 볼 때 센다.
    pub fn new(sampling: Sampling, seed: u64, prompt: &[u32]) -> Self {
        let recent = prompt[prompt.len().saturating_sub(RECENT)..].to_vec();
        Self { sampling, state: seed, recent, made: Vec::new(), scores: Vec::new(), candidates: Vec::new() }
    }

    /// 점수가 가장 높은 토큰을 그대로 쓰면 되는지 여부.
    pub fn is_greedy(&self) -> bool {
        self.sampling.temperature <= 0.0 && self.sampling.penalty == 1.0 && self.sampling.presence == 0.0
    }

    /// 토큰 하나를 뽑고 나온 것으로 센다.
    pub fn pick(&mut self, logits: &[f32]) -> u32 {
        let token = self.choose(logits);
        if self.recent.len() == RECENT {
            self.recent.remove(0);
        }
        self.recent.push(token);
        if !self.made.contains(&token) {
            self.made.push(token);
        }
        token
    }

    fn choose(&mut self, logits: &[f32]) -> u32 {
        let Sampling { temperature, top_k, top_p, penalty, presence } = self.sampling;
        self.scores.clear();
        self.scores.extend_from_slice(logits);
        if penalty != 1.0 {
            // 여러 번 나왔어도 한 번만 깎으려고 원래 점수에서 구한다.
            for &token in &self.recent {
                let score = logits[token as usize];
                self.scores[token as usize] = if score < 0.0 { score * penalty } else { score / penalty };
            }
        }
        for &token in &self.made {
            self.scores[token as usize] -= presence;
        }
        let best = argmax(&self.scores);
        if temperature <= 0.0 {
            return best as u32;
        }
        let max = self.scores[best];
        let scaled = self.scores.iter().map(|score| (score - max) / temperature).zip(0..);
        self.candidates.clear();
        self.candidates.extend(scaled.filter(|(score, _)| *score > -FAR));
        // 점수가 같으면 번호가 작은 토큰이 먼저다.
        self.candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        if top_k > 0 {
            self.candidates.truncate(top_k);
        }
        self.candidates.iter_mut().for_each(|(score, _)| *score = score.exp());
        if top_p < 1.0 {
            let (enough, mut seen) = (total(&self.candidates) * top_p, 0.0);
            let reached = self.candidates.iter().position(|(share, _)| {
                seen += share;
                seen >= enough
            });
            self.candidates.truncate(reached.map_or(usize::MAX, |at| at + 1));
        }
        let mut left = self.random() * total(&self.candidates);
        let picked = self.candidates.iter().find(|(share, _)| {
            left -= share;
            left < 0.0
        });
        picked.or(self.candidates.last()).map_or(best as u32, |(_, token)| *token)
    }

    /// 0 이상 1 미만의 수(SplitMix64).
    fn random(&mut self) -> f32 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.state;
        x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((x ^ x >> 31) >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn total(candidates: &[(f32, u32)]) -> f32 {
    candidates.iter().map(|(share, _)| share).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(sampling: Sampling, logits: &[f32]) -> Vec<usize> {
        let mut counts = vec![0; logits.len()];
        let mut sampler = Sampler::new(sampling, 7, &[]);
        for _ in 0..20_000 {
            counts[sampler.choose(logits) as usize] += 1;
        }
        counts
    }

    #[test]
    fn tokens_come_out_as_often_as_their_probability() {
        let logits = [0.5f32, 0.3, 0.15, 0.05].map(f32::ln);
        let all = Sampling { temperature: 1.0, ..Sampling::GREEDY };
        for (count, expected) in counts(all, &logits).into_iter().zip([10_000, 6000, 3000, 1000]) {
            assert!(count.abs_diff(expected) < 300, "{count} {expected}");
        }
        assert_eq!(counts(Sampling { top_k: 2, ..all }, &logits)[2..], [0, 0]);
        // 0.5와 0.3을 더해야 0.6을 넘는다.
        let few = counts(Sampling { top_p: 0.6, ..all }, &logits);
        assert!(few[1] > 7000 && few[2..] == [0, 0], "{few:?}");
        // 온도가 0.5이면 확률의 제곱에 비례한다.
        let cold = counts(Sampling { temperature: 0.5, ..all }, &logits);
        assert!(cold[0].abs_diff(13_699) < 300, "{cold:?}");
    }

    #[test]
    fn recent_tokens_are_penalized_once_and_forgotten() {
        let sampling = Sampling { penalty: 1.5, ..Sampling::GREEDY };
        let mut sampler = Sampler::new(sampling, 0, &[0, 0]);
        assert!(!sampler.is_greedy());
        assert_eq!(sampler.pick(&[3.0, 2.1, -1.0]), 1);
        // 둘 다 깎이면 2.0과 1.4다.
        assert_eq!(sampler.pick(&[3.0, 2.1, -1.0]), 0);
        for _ in 0..RECENT {
            sampler.pick(&[-9.0, -9.0, 1.0]);
        }
        assert_eq!(sampler.pick(&[3.0, 2.1, -1.0]), 0);
    }

    #[test]
    fn made_tokens_lose_the_presence_penalty_once() {
        let sampling = Sampling { presence: 1.5, ..Sampling::GREEDY };
        // prompt에 나온 토큰은 세지 않는다.
        let mut sampler = Sampler::new(sampling, 0, &[0, 0]);
        assert!(!sampler.is_greedy());
        assert_eq!(sampler.pick(&[3.0, 2.0, -1.0]), 0);
        assert_eq!(sampler.pick(&[3.0, 2.0, -1.0]), 1);
        assert_eq!(sampler.pick(&[3.0, 1.0, -1.0]), 0);
        // 여러 번 나오거나 오래 지나도 한 번 뺀 그대로다.
        for _ in 0..2 * RECENT {
            assert_eq!(sampler.pick(&[3.0, 1.4, 1.4]), 0);
        }
        assert_eq!(sampler.pick(&[3.0, 1.4, 1.6]), 2);
    }

    #[test]
    fn the_same_seed_gives_the_same_tokens() {
        let sampling = Sampling { temperature: 0.6, top_k: 20, top_p: 0.95, penalty: 1.1, presence: 0.5 };
        let logits: Vec<f32> = (0..100).map(|i| (i as f32 * 0.7).sin() * 3.0).collect();
        let run = |seed| {
            let mut sampler = Sampler::new(sampling, seed, &[1, 2]);
            (0..50).map(|_| sampler.pick(&logits)).collect::<Vec<_>>()
        };
        assert_eq!(run(3), run(3));
        assert_ne!(run(3), run(4));
    }
}
