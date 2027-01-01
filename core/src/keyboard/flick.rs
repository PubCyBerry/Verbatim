//! 휴대폰을 쥔 손목을 빠르게 한 번 돌렸다가 되돌린 것을 자이로로 알아낸다.
//!
//! 아래팔은 휴대폰과 비스듬히 만나므로 도는 축은 쥔 모양마다 다르다. 축을 정하지 않고, 돌았던 축으로 되돌아왔는지를 본다. 중력의 방향은 보지
//! 않으므로 누워서도 같다.
//!
//! 누르거나 고쳐 쥘 때는 느리거나 되돌아오지 않는다.

use crate::keys::Side;

/// 돌린 것으로 보는 가장 느린 빠르기(rad/s).
const FAST: f32 = 4.0;
/// 돌린 각도(rad). 이보다 적게 돌면 부딪힌 것이고, 많이 돌면 고쳐 쥔 것이다.
const LEAST: f32 = 0.45;
const MOST: f32 = 3.2;
/// 한쪽으로 도는 데 걸리는 가장 긴 시간과, 되돌아오기를 기다리는 시간(ms). 손목만이 아니라 팔이 함께 돌아 길다.
const SWING: u64 = 600;
const RETURN: u64 = 600;
/// 되돌아온 것으로 보는 빠르기와 각도. 돌린 것에 대한 비율이다.
const BACK: f32 = 0.4;
/// 되돌아온 축이 돌린 축과 얼마나 반대여야 하는지. 똑바로 반대면 1이다.
const OPPOSITE: f32 = 0.8;
/// 화면의 세로축으로 돈 몫이 이보다 작으면 눕히거나 앞뒤로 젖힌 것이다.
const UPRIGHT: f32 = 0.5;
/// 돌리기 바로 앞의 이만큼(ms)은 조용해야 한다. 반대쪽으로 살짝 젖혔다가 돌리는 것은 받는다.
const BEFORE: u64 = 300;
const WINDUP: f32 = 0.5;
/// 이보다 느리면 돌지 않는 것이다(rad/s). 이만큼(ms) 이어지면 한 번 돈 것이 끝난다.
const NOISE: f32 = 0.5;
const STILL: u64 = 40;
/// 값이 이만큼(ms) 넘게 오지 않았으면 그사이의 일을 모르므로 새로 돈 것으로 본다. 이보다 짧으면 늦게 온 것이고 멈춘 것이 아니다. 그동안 돈
/// 각도는 [`LATE`]만큼만 센다.
const LOST: u64 = 200;
const LATE: u64 = 60;
/// 알아낸 뒤 이보다 느린 것이 이만큼(ms) 이어져야 다시 본다.
const QUIET: f32 = 1.5;
const REST: u64 = 250;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// 한 방향으로 이어서 돈 것.
#[derive(Clone, Copy, Debug, Default)]
struct Turn {
    from: u64,
    to: u64,
    /// 가장 빠른 값.
    peak: f32,
    /// 축마다 돈 각도.
    angle: [f32; 3],
}

impl Turn {
    /// 돌린 것이면 휴대폰을 쥔 손. 아래팔은 손바닥이 몸의 안쪽을 보는 쪽으로만 편하게 돈다. 왼손이면 화면이 오른쪽을 향한다.
    fn hand(&self, before: &Self) -> Option<Side> {
        let angle = length(self.angle);
        let calm = before.to + BEFORE < self.from || before.peak < WINDUP * self.peak;
        let swings = self.peak >= FAST && (LEAST..=MOST).contains(&angle) && self.to - self.from <= SWING;
        let upright = self.angle[1].abs() >= UPRIGHT * angle;
        (swings && upright && calm).then_some(if self.angle[1] > 0.0 { Side::Left } else { Side::Right })
    }

    fn returns(&self, swing: &Self) -> bool {
        let (back, out) = (length(self.angle), length(swing.angle));
        self.peak >= BACK * swing.peak
            && back >= BACK * out
            && dot(self.angle, swing.angle) <= -OPPOSITE * back * out
            && self.to - swing.to <= RETURN
    }
}

/// 자이로의 값을 차례로 받는다.
#[derive(Clone, Debug, Default)]
pub struct Flicks {
    now: Turn,
    /// 바로 앞과 그 앞에 돈 것.
    last: Turn,
    before: Turn,
    /// 돌지 않기 시작한 시각.
    still: Option<u64>,
    /// 알아낸 뒤 마지막으로 빠르게 움직인 시각. 조용해지면 `None`이 된다.
    moved: Option<u64>,
}

impl Flicks {
    /// `at`은 잰 때(ms), `turning`은 [`upright`]로 화면에 맞춘 값(rad/s)이다. 돌렸다가 되돌아온 순간에 휴대폰을 쥔 손을 돌려준다.
    pub fn feed(&mut self, at: u64, turning: [f32; 3]) -> Option<Side> {
        let speed = length(turning);
        if let Some(moved) = &mut self.moved {
            if speed > QUIET {
                *moved = at;
            } else if at.saturating_sub(*moved) >= REST {
                *self = Self::default();
            }
            return None;
        }
        // 가만히 있던 시간은 도는 데 걸린 시간에 넣지 않는다.
        if speed <= NOISE {
            self.still.get_or_insert(at);
            return None;
        }
        let rested = self.still.take().is_some_and(|since| at.saturating_sub(since) >= STILL);
        let lost = at.saturating_sub(self.now.to) > LOST;
        if dot(turning, self.now.angle) <= 0.0 || rested || lost {
            (self.before, self.last) = (self.last, self.now);
            self.now = Turn { from: at, to: at, ..Turn::default() };
        }
        let now = &mut self.now;
        // 처음 받은 값으로도 어느 쪽으로 도는지 정해야 다음 값과 견줄 수 있다.
        let seconds = at.saturating_sub(now.to).clamp(1, LATE) as f32 / 1000.0;
        now.angle = std::array::from_fn(|i| now.angle[i] + turning[i] * seconds);
        (now.to, now.peak) = (at, now.peak.max(speed));
        let hand = self.last.hand(&self.before).filter(|_| self.now.returns(&self.last))?;
        self.moved = Some(at);
        Some(hand)
    }
}

/// 기기의 축으로 잰 값을 지금 보이는 화면의 가로, 세로, 앞의 축에 맞춘다. `rotation`은 Android의 `Surface.ROTATION_*`다.
pub fn upright(rotation: i32, [x, y, z]: [f32; 3]) -> [f32; 3] {
    match rotation {
        1 => [-y, x, z],
        2 => [-x, -y, z],
        3 => [y, -x, z],
        _ => [x, y, z],
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;

    /// 10 ms마다 받은 값.
    struct Hand {
        flicks: Flicks,
        at: u64,
        found: Vec<Side>,
    }

    impl Hand {
        fn new() -> Self {
            let mut hand = Self { flicks: Flicks::default(), at: 1000, found: Vec::new() };
            hand.rest(500);
            hand
        }

        fn feed(&mut self, turning: [f32; 3]) {
            self.at += 10;
            self.found.extend(self.flicks.feed(self.at, turning));
        }

        fn rest(&mut self, ms: u64) {
            for i in 0..ms / 10 {
                self.feed([0.1, if i % 2 == 0 { 0.2 } else { -0.2 }, 0.0]);
            }
        }

        /// `ms` 동안 부드럽게 돈다. `tilt`는 다른 축으로도 도는 비율이다.
        fn turn(&mut self, peak: f32, ms: u64, tilt: f32) {
            self.spin([tilt, 1.0, 0.0], peak, ms);
        }

        /// `axis`로 돈다.
        fn spin(&mut self, axis: [f32; 3], peak: f32, ms: u64) {
            for i in 0..ms / 10 {
                let speed = peak * ((i as f32 + 0.5) / (ms / 10) as f32 * PI).sin();
                self.feed(axis.map(|part| part * speed));
            }
        }
    }

    #[test]
    fn a_quick_turn_and_back_tells_the_hand() {
        for (peak, side) in [(5.0, Side::Left), (-5.0, Side::Right)] {
            // 아래팔은 휴대폰과 45도까지 비스듬하다.
            for (ms, tilt) in [(150, 0.0), (200, 0.6), (400, 1.0)] {
                let mut hand = Hand::new();
                hand.turn(peak, ms, tilt);
                assert_eq!(hand.found, [], "it has not come back yet");
                hand.turn(-peak * 0.7, ms * 4 / 3, tilt);
                hand.rest(600);
                assert_eq!(hand.found, [side], "{peak} {ms} {tilt}");
            }
        }
    }

    #[test]
    fn values_that_come_late_do_not_split_the_turn() {
        // 바쁜 기기에서는 값이 띄엄띄엄 온다.
        for every in [20, 50] {
            let (mut flicks, mut found) = (Flicks::default(), Vec::new());
            for at in (1000..2500).step_by(every) {
                let y = match at {
                    1500..1700 => 10.0 * ((at - 1500) as f32 / 200.0 * PI).sin(),
                    1700..1960 => -7.0 * ((at - 1700) as f32 / 260.0 * PI).sin(),
                    _ => 0.1,
                };
                found.extend(flicks.feed(at as u64, [0.1, y, 0.0]));
            }
            assert_eq!(found, [Side::Left], "{every}");
        }
    }

    #[test]
    fn a_small_windup_does_not_hide_the_turn() {
        let mut hand = Hand::new();
        hand.turn(-3.0, 120, 0.2);
        hand.turn(10.0, 120, 0.2);
        hand.turn(-7.0, 150, 0.2);
        assert_eq!(hand.found, [Side::Left]);
    }

    #[test]
    fn shaking_back_and_forth_counts_once() {
        let mut hand = Hand::new();
        for _ in 0..4 {
            hand.turn(9.0, 120, 0.0);
            hand.turn(-9.0, 120, 0.0);
        }
        assert_eq!(hand.found, [Side::Left]);
        hand.rest(500);
        hand.turn(-9.0, 120, 0.0);
        hand.turn(9.0, 120, 0.0);
        assert_eq!(hand.found, [Side::Left, Side::Right]);
    }

    /// 이름과 움직임.
    type Case = (&'static str, fn(&mut Hand));

    #[test]
    fn everyday_movements_are_not_turns() {
        let cases: [Case; 8] = [
            ("누르기", |hand| (hand.turn(2.7, 250, 0.3), hand.turn(-2.0, 300, 0.3)).1),
            ("손 바꾸기", |hand| (hand.turn(5.4, 250, 0.4), hand.rest(100), hand.turn(1.0, 300, 0.4)).2),
            ("집어 들기", |hand| (hand.turn(9.0, 250, 0.9), hand.turn(-7.0, 260, -1.0)).1),
            ("눕혔다가 세우기", |hand| {
                (hand.spin([0.2, 0.3, 1.0], 6.0, 200), hand.spin([0.2, 0.3, 1.0], -5.0, 240)).1
            }),
            ("앞뒤로 젖히기", |hand| {
                (hand.spin([1.0, 0.3, 0.1], 6.0, 200), hand.spin([1.0, 0.3, 0.1], -5.0, 240)).1
            }),
            ("돌린 채로 두기", |hand| (hand.turn(9.0, 200, 0.1), hand.rest(600)).1),
            ("천천히 돌렸다가 되돌리기", |hand| {
                hand.turn(3.5, 500, 0.1);
                hand.turn(-3.5, 500, 0.1);
            }),
            ("걷기", |hand| {
                for _ in 0..20 {
                    hand.turn(1.5, 260, 0.8);
                    hand.turn(-1.5, 260, 0.8);
                }
            }),
        ];
        for (name, moves) in cases {
            let mut hand = Hand::new();
            moves(&mut hand);
            hand.rest(500);
            assert_eq!(hand.found, [], "{name}");
        }
    }

    #[test]
    fn the_side_is_that_of_the_screen_however_it_is_turned() {
        // 기기를 반시계 방향으로 돌려 들면(ROTATION_90) 기기의 오른쪽이 화면의 위다.
        assert_eq!(upright(0, [1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
        assert_eq!(upright(1, [1.0, 2.0, 3.0]), [-2.0, 1.0, 3.0]);
        assert_eq!(upright(2, [1.0, 2.0, 3.0]), [-1.0, -2.0, 3.0]);
        assert_eq!(upright(3, [1.0, 2.0, 3.0]), [2.0, -1.0, 3.0]);
    }
}
