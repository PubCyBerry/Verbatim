//! 초안에서 이번에 몇 개를 넣을지 고른다.
//!
//! 토큰을 여럿 넣으면 하나만 넣는 것보다 오래 걸리고, 얼마나 더 걸리는지는 기기마다 다르다. 자주 어긋나는 글에서 많이 넣으면
//! 초안이 없는 것보다 느리다. 그래서 모델을 실행할 때마다 시간을 재고, 짐작이 맞은 정도에 견줘 토큰 하나를 가장 빨리 얻는 수를
//! 고른다. 고르는 수는 답을 바꾸지 않는다.

use std::time::Instant;

use crate::generate::{Draft, Pools};

/// 한 번에 넣는 초안의 토큰 수의 한도.
pub(crate) const AHEAD: usize = 16;
/// 초안이 모두 틀려도 원문만큼을 초안 없이 쓰는 시간에서 이만큼만 잃는다. 맞아서 번 시간은 더 걸 수 있다.
const RISK: f64 = 0.05;
/// 맞은 정도를 셀 때 토큰마다 앞의 것을 줄이는 비율.
const FADE: f64 = 0.9;

/// 실행 시간을 토큰 수의 일차식으로 본 것. 오래된 값일수록 적게 본다.
#[derive(Clone, Debug, Default)]
struct Line {
    weight: f64,
    tokens: f64,
    time: f64,
    /// 토큰 수의 제곱의 합, 토큰 수와 시간의 곱의 합.
    squares: f64,
    products: f64,
}

impl Line {
    fn add(&mut self, tokens: f64, time: f64) {
        const KEPT: f64 = 0.95;
        for (sum, new) in [
            (&mut self.weight, 1.0),
            (&mut self.tokens, tokens),
            (&mut self.time, time),
            (&mut self.squares, tokens * tokens),
            (&mut self.products, tokens * time),
        ] {
            *sum = *sum * KEPT + new;
        }
    }

    /// `growth`는 토큰이 하나 늘 때 더 걸리는 시간을 토큰 하나의 시간으로 나눈 값의 어림이다. 잰 것이 모자란 만큼 이 값을 따른다.
    fn at(&self, tokens: f64, growth: f64) -> f64 {
        const DOUBT: f64 = 4.0;
        let (middle, time) = (self.tokens / self.weight, self.time / self.weight);
        let guess = time * growth / (1.0 + growth * (middle - 1.0));
        let spread = self.squares - self.tokens * middle;
        let together = self.products - self.tokens * time;
        let slope = ((together + DOUBT * guess) / (spread + DOUBT)).max(0.0);
        (time + slope * (tokens - middle)).max(time * 0.05)
    }
}

/// 이 기기에서 이 모델을 한 번 실행하는 시간. 답할 때마다 이어서 배운다.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cost {
    /// 스레드를 적게 쓰는 실행과 많이 쓰는 실행.
    lines: [Line; 2],
}

impl Cost {
    /// 재기 전에 어림하는 [`Line::at`]의 `growth`.
    const GROWTH: [f64; 2] = [0.4, 0.2];

    /// 토큰 `tokens`개를 넣는 실행의 시간. 아직 잰 것이 없으면 하나만 넣는 실행이 1이다.
    fn at(&self, tokens: usize) -> f64 {
        let many = usize::from(tokens > Pools::FEW);
        let growth = Self::GROWTH[many];
        if self.lines[many].weight > 0.0 {
            return self.lines[many].at(tokens as f64, growth);
        }
        let other = &self.lines[1 - many];
        let one = if other.weight > 0.0 { other.at(1.0, Self::GROWTH[1 - many]) } else { 1.0 };
        one * (1.0 + growth * (tokens as f64 - 1.0))
    }

    fn add(&mut self, tokens: usize, time: f64) {
        let line = &self.lines[usize::from(tokens > Pools::FEW)];
        // 다른 일 때문에 한 번 멈춘 것은 크게 치지 않는다.
        let time = if line.weight > 0.0 { time.min(3.0 * self.at(tokens)) } else { time };
        self.lines[usize::from(tokens > Pools::FEW)].add(tokens as f64, time);
    }
}

/// `draft`에서 이득이 되는 만큼만 넣는다.
pub(crate) struct Paced<'a> {
    draft: &'a mut dyn Draft,
    cost: &'a mut Cost,
    /// 원문의 토큰 수.
    source: usize,
    /// 최근에 맞은 짐작과 틀린 짐작.
    hits: f64,
    misses: f64,
    /// 초안이 없을 때보다 지금까지 번 시간.
    saved: f64,
    /// 이번에 넣는 수.
    count: usize,
    since: Instant,
}

impl<'a> Paced<'a> {
    pub(crate) fn new(draft: &'a mut dyn Draft, cost: &'a mut Cost, source: usize) -> Self {
        let mut paced =
            Self { draft, cost, source, hits: 4.0, misses: 0.25, saved: 0.0, count: 0, since: Instant::now() };
        paced.choose();
        paced
    }

    fn choose(&mut self) {
        let one = self.cost.at(1);
        let most = self.saved + RISK * self.source as f64 * one;
        let chance = self.hits / (self.hits + self.misses);
        let (mut best, mut reached, mut tokens) = (1.0 / one, 1.0, 1.0);
        self.count = 0;
        for count in 1..=self.draft.next().len().min(AHEAD) {
            reached *= chance;
            tokens += reached;
            let time = self.cost.at(1 + count);
            if time - one <= most && tokens / time > best {
                (best, self.count) = (tokens / time, count);
            }
        }
    }

    fn learn(&mut self, accepted: usize, token: u32, time: f64) {
        self.cost.add(1 + self.count, time);
        self.saved += (accepted + 1) as f64 * self.cost.at(1) - self.cost.at(1 + self.count);
        // 넣지 않은 짐작도 하나는 맞았는지 알 수 있다.
        let last = self.draft.next().get(accepted).map(|&guess| guess == token);
        for hit in std::iter::repeat_n(true, accepted).chain(last) {
            self.hits = self.hits * FADE + f64::from(u8::from(hit));
            self.misses = self.misses * FADE + f64::from(u8::from(!hit));
        }
    }
}

impl Draft for Paced<'_> {
    fn next(&self) -> &[u32] {
        &self.draft.next()[..self.count]
    }

    fn follow(&mut self, accepted: usize, token: u32) {
        self.learn(accepted, token, self.since.elapsed().as_secs_f64());
        self.draft.follow(accepted, token);
        self.choose();
        self.since = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 원문을 차례로 짐작한다.
    struct Same<'a>(&'a [u32]);

    impl Draft for Same<'_> {
        fn next(&self) -> &[u32] {
            &self.0[..self.0.len().min(AHEAD)]
        }

        fn follow(&mut self, accepted: usize, _: u32) {
            self.0 = &self.0[(accepted + 1).min(self.0.len())..];
        }
    }

    /// 답이 `target`일 때 걸리는 시간을 초안이 없을 때의 시간으로 나눈 값.
    fn ratio(cost: &mut Cost, source: &[u32], target: &[u32], time: impl Fn(usize) -> f64) -> f64 {
        let mut same = Same(source);
        let mut paced = Paced::new(&mut same, cost, source.len());
        let (mut done, mut spent) = (0, 0.0);
        while done < target.len() {
            let accepted = paced.next().iter().zip(&target[done..]).take_while(|(a, b)| a == b).count();
            spent += time(1 + paced.count);
            done += accepted;
            if let Some(&token) = target.get(done) {
                paced.learn(accepted, token, time(1 + paced.count));
                paced.draft.follow(accepted, token);
                paced.choose();
                done += 1;
            }
        }
        spent / (time(1) * target.len() as f64)
    }

    #[test]
    fn a_wrong_draft_costs_little_and_a_right_one_saves_much() {
        let source: Vec<u32> = (0..100).collect();
        let wrong: Vec<u32> = (0..100).map(|token| token + 1000).collect();
        // 셋 가운데 하나가 어긋난다.
        let mixed: Vec<u32> = (0..100).map(|token| if token % 3 == 2 { token + 1000 } else { token }).collect();
        // 마지막은 여럿 넣어도 얻는 것이 거의 없는 기기다. 거기서는 시간을 잘못 어림한 만큼 더 잃는다.
        for (fixed, each, most) in [(30.0, 4.5, 1.06), (35.0, 20.0, 1.06), (10.0, 90.0, 1.13)] {
            let time = |tokens: usize| fixed + each * tokens as f64;
            let mut cost = Cost::default();
            for round in 0..3 {
                let name = format!("{fixed} + {each}, round {round}");
                assert!(ratio(&mut cost, &source, &wrong, time) < most, "{name}");
                assert!(ratio(&mut cost, &source, &mixed, time) < most, "{name}");
                let right = ratio(&mut cost, &source, &source, time);
                let best = time(1 + AHEAD) / (1 + AHEAD) as f64 / time(1);
                assert!(right < best * 1.1, "{name}: {right} and {best}");
            }
        }
    }

    #[test]
    fn the_time_is_learned_from_what_was_run() {
        let mut cost = Cost::default();
        assert_eq!(cost.at(1), 1.0);
        for tokens in [1, 3, 1, 2, 17, 9, 12, 1, 4, 17, 6, 2] {
            cost.add(tokens, 30.0 + 5.0 * tokens as f64);
        }
        for tokens in [1, 4, 8, 17] {
            let time = 30.0 + 5.0 * tokens as f64;
            assert!((cost.at(tokens) / time - 1.0).abs() < 0.1, "{tokens}: {}", cost.at(tokens));
        }
        // 한 번 멈춘 것에 끌려가지 않는다.
        cost.add(1, 5000.0);
        assert!(cost.at(1) < 80.0, "{}", cost.at(1));
    }
}
