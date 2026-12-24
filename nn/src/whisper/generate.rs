//! 30초 창 하나의 해독.
//!
//! 가장 그럴듯한 토큰만 고르면 같은 말을 되풀이하는 일이 있다. 압축률이 너무 높거나 평균 확률이 너무 낮으면, 확률에 따라
//! 섞어 뽑는 온도를 높여 가며 다시 만든다. OpenAI가 배포한 구현과 같은 규칙과 기준값이다.

use super::{config::Tokens, decoder::Decoder, deflate};
use crate::{
    draft::Previous,
    generate::{Draft, Generated, Pools, Stop},
    kernels::vec,
};

const TEMPERATURES: [f32; 6] = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0];
/// 압축률이 이보다 높으면 되풀이로 본다.
const REPETITIVE: f32 = 2.4;
/// 토큰의 로그 확률의 평균이 이보다 낮으면 틀린 글로 본다.
const UNLIKELY: f64 = -1.0;
/// 말이 없을 확률이 이보다 높고 글도 틀렸으면 그 창에는 말이 없는 것으로 본다.
const SILENT: f64 = 0.6;
/// 창 하나에서 만드는 토큰 수의 한도.
const MOST: usize = 256;

pub struct Window<'a> {
    pub tokens: &'a Tokens,
    pub max_tokens: usize,
    /// 앞선 글과 시작 토큰들.
    pub prompt: &'a [u32],
    /// `prompt`에서 [`Tokens::start`]가 있는 자리.
    pub start: usize,
}

/// 온도 하나로 만든 글과 그 품질.
struct Attempt {
    tokens: Vec<u32>,
    stop: Stop,
    /// 로그 확률의 평균.
    likelihood: f64,
    /// 말이 없을 확률.
    silence: f64,
}

impl Window<'_> {
    /// 만든 글과, 그 글을 믿을 수 있는지 여부. 온도를 끝까지 높여도 되풀이가 많거나 확률이 낮으면 믿을 수 없다.
    ///
    /// `draft`는 같은 음성을 앞서 전사한 토큰이다. 결과는 `draft`에 따라 달라지지 않는다.
    pub fn decode(
        &self,
        decoder: &mut Decoder,
        pools: &mut Pools,
        draft: &[u32],
        aborted: &dyn Fn() -> bool,
    ) -> (Generated, bool) {
        let mut passes = 0;
        // 같은 음성에는 같은 글이 나오도록 난수를 고정한다.
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let mut silence = 0.0;
        let mut out = Generated { tokens: Vec::new(), stop: Stop::End, passes };
        let mut good = false;
        for temperature in TEMPERATURES {
            decoder.truncate(0);
            let attempt = self.attempt(decoder, pools, draft, temperature, &mut random, &mut passes, aborted);
            if temperature == 0.0 {
                silence = attempt.silence;
            }
            // `Stop::End`이면 끝 토큰도 압축률에 넣는다.
            let ending = (attempt.stop == Stop::End).then_some(self.tokens.end);
            let whole: Vec<u32> = attempt.tokens.iter().copied().chain(ending).collect();
            let repetitive = deflate::ratio(&whole) > REPETITIVE;
            let unlikely = attempt.likelihood < UNLIKELY;
            out = Generated { tokens: attempt.tokens, stop: attempt.stop, passes };
            if out.stop == Stop::Aborted {
                break;
            }
            if silence > SILENT && unlikely {
                (out.tokens, out.stop) = (Vec::new(), Stop::End);
                break;
            }
            if !repetitive && !unlikely {
                good = true;
                break;
            }
        }
        (out, good)
    }

    #[allow(clippy::too_many_arguments)]
    fn attempt(
        &self,
        decoder: &mut Decoder,
        pools: &mut Pools,
        draft: &[u32],
        temperature: f32,
        random: &mut Random,
        passes: &mut usize,
        aborted: &dyn Fn() -> bool,
    ) -> Attempt {
        // 뽑은 토큰은 초안과 맞을 때가 드물다.
        let mut draft = Previous::new(if temperature == 0.0 { draft } else { &[] });
        let mut out = Attempt { tokens: Vec::new(), stop: Stop::Limit, likelihood: 0.0, silence: 0.0 };
        let (mut sum, mut count) = (0.0, 0usize);
        let mut batch = self.prompt.to_vec();
        let mut from = self.start;
        let mut scratch = Vec::new();
        'passes: loop {
            if aborted() {
                out.stop = Stop::Aborted;
                break;
            }
            let (past, certain) = (decoder.len(), batch.len());
            let room = self.max_tokens.saturating_sub(past + certain).min(MOST - out.tokens.len());
            batch.extend(draft.next().iter().take(room));
            decoder.advance(pools.of(batch.len()), &batch, from);
            *passes += 1;
            if out.tokens.is_empty() {
                let logits = decoder.logits(0);
                // 말이 없음을 나타내는 토큰은 `no_timestamps`의 바로 앞이다.
                out.silence = f64::from(likelihood(logits, self.tokens.no_timestamps as usize - 1, &mut scratch)).exp();
            }

            let first = certain - 1 - from;
            let mut accepted = 0;
            let next = loop {
                let logits = decoder.logits(first + accepted);
                self.forbid(logits, out.tokens.is_empty());
                let next = if temperature == 0.0 {
                    vec::argmax(logits)
                } else {
                    let next = random.pick(logits, temperature, &mut scratch);
                    // 확률을 재는 방법은 OpenAI가 배포한 구현이 아니라 Transformers를 따른다.
                    logits.iter_mut().for_each(|value| *value *= temperature);
                    next
                };
                sum += f64::from(likelihood(logits, next, &mut scratch));
                count += 1;
                let next = next as u32;
                if next == self.tokens.end {
                    out.stop = Stop::End;
                    break 'passes;
                }
                out.tokens.push(next);
                if out.tokens.len() == MOST || self.prompt.len() + out.tokens.len() > self.max_tokens {
                    break 'passes;
                }
                if batch.get(certain + accepted) != Some(&next) {
                    break next;
                }
                accepted += 1;
            };
            decoder.truncate(past + certain + accepted);
            draft.follow(accepted, next);
            batch.clear();
            batch.push(next);
            from = 0;
        }
        out.likelihood = if count > 0 { sum / count as f64 } else { 0.0 };
        out
    }

    fn forbid(&self, logits: &mut [f32], first: bool) {
        let never_first = if first { &self.tokens.never_first[..] } else { &[] };
        self.tokens.never.iter().chain(never_first).for_each(|&id| logits[id as usize] = f32::NEG_INFINITY);
    }
}

/// `logits`가 정하는 확률 분포에서 `token`의 로그 확률.
fn likelihood(logits: &[f32], token: usize, scratch: &mut Vec<f32>) -> f32 {
    let max = logits[vec::argmax(logits)];
    scratch.clear();
    scratch.extend(logits.iter().map(|value| value - max));
    vec::exp(scratch);
    let sum: f64 = scratch.chunks(1024).map(|part| f64::from(part.iter().sum::<f32>())).sum();
    logits[token] - max - sum.ln() as f32
}

/// 토큰을 뽑는 난수(xorshift64*).
struct Random(u64);

impl Random {
    /// 0 이상 1 미만.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// 확률이 `exp(logits / temperature)`에 비례하도록 하나를 뽑는다.
    fn pick(&mut self, logits: &[f32], temperature: f32, scratch: &mut Vec<f32>) -> usize {
        let best = vec::argmax(logits);
        scratch.clear();
        scratch.extend(logits.iter().map(|value| (value - logits[best]) / temperature));
        vec::exp(scratch);
        let sum: f64 = scratch.iter().map(|&value| f64::from(value)).sum();
        let mut left = self.next() * sum;
        let found = scratch.iter().position(|&value| {
            left -= f64::from(value);
            left < 0.0
        });
        found.unwrap_or(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_picked_by_their_probability() {
        let (mut random, mut scratch) = (Random(1), Vec::new());
        let logits = [1.0f32, f32::NEG_INFINITY, 2.0, 0.0];
        for temperature in [0.5, 1.0] {
            let mut counts = [0u32; 4];
            (0..20_000).for_each(|_| counts[random.pick(&logits, temperature, &mut scratch)] += 1);
            let weights = logits.map(|value| (value / temperature).exp());
            let sum: f32 = weights.iter().sum();
            for (count, weight) in counts.into_iter().zip(weights) {
                assert!((count as f32 / 20_000.0 - weight / sum).abs() < 0.015, "{counts:?}");
            }
            assert_eq!(counts[1], 0);
        }
        let own = likelihood(&logits, 2, &mut scratch);
        let exact = -(1.0 + (-1.0f32).exp() + (-2.0f32).exp()).ln();
        assert!((own - exact).abs() < 1e-6);
    }
}
