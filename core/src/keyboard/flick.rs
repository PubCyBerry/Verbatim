//! 휴대폰을 옆으로 빠르게 한 번 돌렸다가 되돌린 것을 자이로로 알아낸다.
//!
//! 중력의 방향은 보지 않는다. 앉아서든 누워서든 화면의 세로축을 중심으로 도는 모양은 같다. 오른쪽으로 돌리면 화면이 오른쪽을 향하고, 화면을
//! 위로 두었으면 오른쪽 끝이 내려간다.
//!
//! 누르거나 고쳐 쥘 때도 돌지만 느리고, 집어 들거나 내려놓을 때는 빠르지만 다른 축으로도 돌거나 되돌아오지 않는다.

use crate::keys::Side;

/// 돌린 것으로 보는 가장 느린 빠르기(rad/s). 1초에 한 바퀴가 조금 넘는다. 누를 때는 3, 손을 바꿔 쥘 때는 5.5를 넘지 않는다. 놓치면 다시
/// 돌리면 되지만 잘못 옮기면 누르려던 버튼이 달아나므로 높게 둔다.
const FAST: f32 = 7.0;
/// 돌린 각도(rad). 이보다 적게 돌면 부딪힌 것이고, 많이 돌면 고쳐 쥔 것이다.
const LEAST: f32 = 0.6;
const MOST: f32 = 3.2;
/// 한쪽으로 도는 데 걸리는 가장 긴 시간과, 되돌아오기를 기다리는 시간(ms). 손목만이 아니라 팔이 함께 돌아 길다.
const SWING: u64 = 600;
const RETURN: u64 = 600;
/// 되돌아온 것으로 보는 빠르기와 각도. 돌린 것에 대한 비율이다.
const BACK: f32 = 0.4;
/// 다른 축으로 돈 빠르기가 이보다 크면 옆으로 돌린 것이 아니다. 세로축으로 돈 것에 대한 비율이다.
const ACROSS: f32 = 0.6;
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

/// 세로축으로 한쪽으로 이어서 돈 것.
#[derive(Clone, Copy, Debug, Default)]
struct Turn {
    from: u64,
    to: u64,
    /// 가장 빠른 값과 돈 각도. 오른쪽이면 양수다.
    peak: f32,
    angle: f32,
    /// 그동안 다른 축으로 가장 빠르게 돈 값.
    across: f32,
}

impl Turn {
    /// 돌린 것이면 그쪽.
    fn side(&self, before: &Self) -> Option<Side> {
        let (peak, angle) = (self.peak.abs(), self.angle.abs());
        let calm = before.to + BEFORE < self.from || before.peak.abs().max(before.across) < WINDUP * peak;
        let swings = peak >= FAST && (LEAST..=MOST).contains(&angle) && self.to - self.from <= SWING;
        let level = self.across <= ACROSS * peak;
        (swings && level && calm).then_some(if self.peak > 0.0 { Side::Right } else { Side::Left })
    }

    fn returns(&self, swing: &Self) -> bool {
        self.peak * swing.peak < 0.0
            && self.peak.abs() >= BACK * swing.peak.abs()
            && self.angle.abs() >= BACK * swing.angle.abs()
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
    /// `at`은 잰 때(ms), `turning`은 [`upright`]로 화면에 맞춘 값(rad/s)이다. 돌렸다가 되돌아온 순간에 돌린 쪽을 돌려준다.
    pub fn feed(&mut self, at: u64, turning: [f32; 3]) -> Option<Side> {
        let [x, y, z] = turning;
        let across = x.hypot(z);
        if let Some(moved) = &mut self.moved {
            if across.max(y.abs()) > QUIET {
                *moved = at;
            } else if at.saturating_sub(*moved) >= REST {
                *self = Self::default();
            }
            return None;
        }
        // 가만히 있던 시간은 도는 데 걸린 시간에 넣지 않는다.
        if y.abs() <= NOISE {
            self.still.get_or_insert(at);
            return None;
        }
        let rested = self.still.take().is_some_and(|since| at.saturating_sub(since) >= STILL);
        let lost = at.saturating_sub(self.now.to) > LOST;
        if y * self.now.peak <= 0.0 || rested || lost {
            (self.before, self.last) = (self.last, self.now);
            self.now = Turn { from: at, to: at, ..Turn::default() };
        }
        let now = &mut self.now;
        if y.abs() > now.peak.abs() {
            now.peak = y;
        }
        now.angle += y * at.saturating_sub(now.to).min(LATE) as f32 / 1000.0;
        (now.to, now.across) = (at, now.across.max(across));
        let side = self.last.side(&self.before).filter(|_| self.now.returns(&self.last))?;
        self.moved = Some(at);
        Some(side)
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
            for i in 0..ms / 10 {
                let y = peak * ((i as f32 + 0.5) / (ms / 10) as f32 * PI).sin();
                self.feed([y * tilt, y, 0.0]);
            }
        }
    }

    #[test]
    fn a_quick_turn_and_back_tells_the_side() {
        for (peak, side) in [(9.0, Side::Right), (-9.0, Side::Left)] {
            for (ms, tilt) in [(120, 0.0), (200, 0.3), (500, 0.5)] {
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
            assert_eq!(found, [Side::Right], "{every}");
        }
    }

    #[test]
    fn a_small_windup_does_not_hide_the_turn() {
        let mut hand = Hand::new();
        hand.turn(-3.0, 120, 0.2);
        hand.turn(10.0, 120, 0.2);
        hand.turn(-7.0, 150, 0.2);
        assert_eq!(hand.found, [Side::Right]);
    }

    #[test]
    fn shaking_back_and_forth_counts_once() {
        let mut hand = Hand::new();
        for _ in 0..4 {
            hand.turn(9.0, 120, 0.0);
            hand.turn(-9.0, 120, 0.0);
        }
        assert_eq!(hand.found, [Side::Right]);
        hand.rest(500);
        hand.turn(-9.0, 120, 0.0);
        hand.turn(9.0, 120, 0.0);
        assert_eq!(hand.found, [Side::Right, Side::Left]);
    }

    /// 이름과 움직임.
    type Case = (&'static str, fn(&mut Hand));

    #[test]
    fn everyday_movements_are_not_turns() {
        let cases: [Case; 6] = [
            ("누르기", |hand| (hand.turn(2.7, 250, 0.3), hand.turn(-2.0, 300, 0.3)).1),
            ("손 바꾸기", |hand| (hand.turn(5.4, 110, 0.4), hand.turn(-4.0, 250, 0.4)).1),
            ("집어 들기", |hand| (hand.turn(9.0, 250, 0.9), hand.turn(-7.0, 260, 1.0)).1),
            ("돌린 채로 두기", |hand| (hand.turn(9.0, 200, 0.1), hand.rest(600)).1),
            ("천천히 돌렸다가 되돌리기", |hand| {
                hand.turn(6.0, 500, 0.1);
                hand.turn(-6.0, 500, 0.1);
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
