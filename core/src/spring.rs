//! 움직임의 값과 스프링.
//!
//! 앱의 화면(CSS)과 음성 키보드(View)가 같은 느낌으로 움직이도록 응답 시간, 감쇠비, 지속 시간을 모두 여기에서 정한다.
//! 언제 어느 것을 쓰는지는 `docs/standards/design.md`의 "움직임"에 있다.

use std::{f32::consts::TAU, time::Duration};

/// 손가락이 닿아 눌릴 때와, 단계가 있는 값이 손가락을 따라갈 때.
pub const TOUCH: Spring = Spring::new(150, 1.0);

/// 손가락보다 작은 것이 제자리를 찾을 때. 목표를 살짝 지나쳤다가 돌아온다.
pub const SNAP: Spring = Spring::new(300, 0.74);

/// 화면, 패널, 목록의 줄처럼 큰 것이 옮겨 갈 때. 지나치지 않고 멈춘다.
pub const GLIDE: Spring = Spring::new(340, 1.0);

/// 마이크 버튼과 듣는 동안의 막대가 서로 바뀔 때.
pub const MORPH: Spring = Spring::new(380, 0.86);

/// 손으로 던진 것이 멈출 자리까지 미끄러져 갈 때. 손을 뗀 빠르기를 이어받고, 튕기지 않는다.
pub const SLIDE: Spring = Spring::new(460, 1.0);

/// 떠 있는 것이 점에서 커지며 나타날 때와 점으로 줄어들며 사라질 때.
pub const COME: Spring = Spring::new(420, 1.0);
pub const LEAVE: Spring = Spring::new(300, 1.0);

/// 나타날 때와 사라질 때 투명도가 바뀌는 시간. 사라지는 것은 더 볼 일이 없으므로 먼저 비켜 준다.
pub const FADE_IN: Duration = Duration::from_millis(180);
pub const FADE_OUT: Duration = Duration::from_millis(110);

/// 폭이 화면만 한 줄을 눌렀을 때 눌린 면이 드러나는 시간과 사라지는 시간. 손가락이 닿은 것은 바로 알리고, 뗀 뒤에는 어디를
/// 눌렀는지 볼 수 있게 천천히 지운다.
pub const LIT: Duration = Duration::from_millis(60);
pub const DIM: Duration = Duration::from_millis(320);

/// 중간 결과가 확정되어 글자가 진해지는 시간.
pub const INK: Duration = Duration::from_millis(280);

/// 눌린 것의 크기. 폭이 화면만 한 것은 같은 비율로 줄이면 많이 움직여 보이므로 덜 줄인다.
pub const PRESSED: f32 = 0.95;
pub const PRESSED_WIDE: f32 = 0.985;

/// 끝을 넘겨 끌 때 따라오는 거리의 한계(dp).
pub const STRETCH: f32 = 28.0;

/// 움직임이 끝난 것으로 보는 남은 거리. 움직인 거리에 대한 비율이다.
const REST: f32 = 0.002;

/// 감쇠 스프링. 시간을 넣으면 위치와 속도가 나오므로 프레임을 건너뛰거나 도중에 목표를 바꿔도 어긋나지 않는다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// 감쇠가 없을 때 한 번 오가는 시간. 짧을수록 빠르다.
    response_ms: u32,
    /// 1이면 지나치지 않고 멈추고, 작을수록 많이 지나친다.
    damping: f32,
}

/// 어느 순간의 위치와 속도(1초에 가는 거리).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub at: f32,
    pub velocity: f32,
}

impl Place {
    /// 멈춰 있는 곳.
    pub const fn rest(at: f32) -> Self {
        Self { at, velocity: 0.0 }
    }
}

impl Spring {
    pub const fn new(response_ms: u32, damping: f32) -> Self {
        assert!(response_ms > 0 && damping > 0.0 && damping <= 1.0);
        Self { response_ms, damping }
    }

    /// 1초에 도는 각도(rad).
    fn omega(self) -> f32 {
        TAU * 1000.0 / self.response_ms as f32
    }

    /// `from`에서 `to`로 출발하고 `elapsed`가 지났을 때.
    pub fn at(self, from: Place, to: f32, elapsed: Duration) -> Place {
        let (w, z, t) = (self.omega(), self.damping, elapsed.as_secs_f32());
        let (x, v) = (from.at - to, from.velocity);
        let decay = (-z * w * t).exp();
        if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let (sin, cos) = (wd * t).sin_cos();
            Place {
                at: to + decay * (x * cos + (v + z * w * x) / wd * sin),
                velocity: decay * (v * cos - (w * w * x + z * w * v) / wd * sin),
            }
        } else {
            let pull = v + w * x;
            Place { at: to + decay * (x + pull * t), velocity: decay * (v - w * pull * t) }
        }
    }

    /// `to`에서 `tolerance`보다 멀어지지 않을 때까지 걸리는 시간. 1ms 단위로 올린다.
    pub fn settle(self, from: Place, to: f32, tolerance: f32) -> Duration {
        let (w, z) = (self.omega(), self.damping);
        let (x, v) = (from.at - to, from.velocity);
        // 흔들림을 감싸는 곡선 (start + slope * t) * exp(-rate * t)가 tolerance와 만나는 때.
        let (start, slope) = if z < 1.0 {
            (x.hypot((v + z * w * x) / (w * (1.0 - z * z).sqrt())), 0.0)
        } else {
            (x.abs(), (v + w * x).abs())
        };
        let rate = z * w;
        let mut t = 0.0_f32;
        // 넉넉한 값에서 시작해 내려오면 봉우리의 왼쪽에서 멈추지 않는다.
        let mut next = ((start + slope / rate) / tolerance).max(1.0).ln() * 2.0 / rate;
        for _ in 0..24 {
            t = next;
            next = ((start + slope * t) / tolerance).max(1.0).ln() / rate;
        }
        Duration::from_millis((t.max(next) * 1000.0).ceil() as u64)
    }

    /// 멈춰 있다가 출발해 멈출 때까지 걸리는 시간. 거리와 관계없이 같다.
    pub fn duration(self) -> Duration {
        self.settle(Place::rest(0.0), 1.0, REST)
    }

    /// 멈춰 있다가 출발하는 움직임을 CSS의 `linear()`로 적은 것. [`Self::duration`]과 함께 쓴다.
    pub fn easing(self) -> String {
        let points = self.path(Place::rest(0.0), 1.0, self.duration());
        let last = points.len() - 1;
        // 끝이 정확히 1이 아니면 멈출 때 튄다.
        let points = points.iter().enumerate().map(|(i, &at)| if i == last { 1.0 } else { at });
        let points: Vec<_> = points.map(|at| ((at * 1000.0).round() / 1000.0).to_string()).collect();
        format!("linear({})", points.join(", "))
    }

    /// 출발부터 `duration`까지 같은 간격으로 나눈 위치. 점 사이를 직선으로 이어도 곡선과 구별되지 않을 만큼 촘촘하다.
    pub fn path(self, from: Place, to: f32, duration: Duration) -> Vec<f32> {
        const STEP_MS: u128 = 12;
        let steps = duration.as_millis().div_ceil(STEP_MS).max(1) as u32;
        (0..=steps).map(|i| self.at(from, to, duration * i / steps).at).collect()
    }
}

/// 끝을 `over`만큼 넘겨 끌었을 때 실제로 따라오는 거리. 멀리 끌수록 덜 따라오고 `limit`을 넘지 않는다.
pub fn stretch(over: f32, limit: f32) -> f32 {
    let over = over.max(0.0);
    limit * over / (over + 2.0 * limit)
}

/// 손을 뗀 뒤 그대로 미끄러졌을 때 멈출 자리. 짧고 빠르게 튕긴 것과 멀리 끈 것을 같은 기준으로 판단하는 데 쓴다.
pub fn throw(place: Place) -> f32 {
    const SECONDS: f32 = 0.28;
    place.at + place.velocity * SECONDS
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Spring; 4] = [TOUCH, SNAP, GLIDE, MORPH];

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn starts_where_it_is_and_keeps_its_speed() {
        for spring in ALL {
            let from = Place { at: 40.0, velocity: -900.0 };
            let start = spring.at(from, 300.0, Duration::ZERO);
            assert!((start.at - from.at).abs() < 1e-3 && (start.velocity - from.velocity).abs() < 1e-2, "{start:?}");
        }
    }

    #[test]
    fn velocity_is_the_slope_of_the_position() {
        for spring in ALL {
            let from = Place { at: -1.0, velocity: 6.0 };
            for t in [10, 60, 150, 300] {
                let slope = (spring.at(from, 2.0, ms(t + 1)).at - spring.at(from, 2.0, ms(t - 1)).at) / 0.002;
                assert!((slope - spring.at(from, 2.0, ms(t)).velocity).abs() < 0.12, "{spring:?} at {t} ms");
            }
        }
    }

    #[test]
    fn changing_the_target_midway_keeps_position_and_speed() {
        let halfway = GLIDE.at(Place::rest(0.0), 100.0, ms(80));
        let turned = GLIDE.at(halfway, 0.0, Duration::ZERO);
        assert!((halfway.at - turned.at).abs() < 1e-3 && (halfway.velocity - turned.velocity).abs() < 0.1);
        // 같은 목표로 다시 출발하면 처음부터 간 것과 같은 길이다.
        let (straight, again) = (GLIDE.at(Place::rest(0.0), 100.0, ms(200)), GLIDE.at(halfway, 100.0, ms(120)));
        assert!((straight.at - again.at).abs() < 0.01);
    }

    #[test]
    fn stays_close_after_settling() {
        for spring in ALL {
            for from in [Place::rest(0.0), Place { at: 0.0, velocity: 40.0 }, Place { at: 1.0, velocity: -8.0 }] {
                let settled = spring.settle(from, 1.0, 0.002);
                for later in 0..400 {
                    let at = spring.at(from, 1.0, settled + ms(later)).at;
                    assert!((at - 1.0).abs() < 0.0022, "{spring:?} from {from:?}: {at} at {:?}", settled + ms(later));
                }
            }
        }
        assert_eq!(SNAP.settle(Place::rest(1.0), 1.0, 0.002), Duration::ZERO);
    }

    #[test]
    fn movements_are_short_and_calm() {
        for spring in ALL {
            assert!(spring.duration() <= ms(560), "{spring:?} takes {:?}", spring.duration());
            let top = spring.path(Place::rest(0.0), 1.0, spring.duration()).into_iter().fold(0.0, f32::max);
            assert!(top < 1.05, "{spring:?} goes to {top}");
        }
        assert!(FADE_OUT < FADE_IN);
    }

    #[test]
    fn easing_runs_from_zero_to_one() {
        for spring in ALL {
            let css = spring.easing();
            assert!(css.starts_with("linear(0, 0.") && css.ends_with(", 1)"), "{css}");
        }
    }

    #[test]
    fn pulling_past_the_end_gets_harder() {
        assert_eq!(stretch(-5.0, STRETCH), 0.0);
        let steps: Vec<_> = (0..6).map(|i| stretch(i as f32 * 40.0, STRETCH)).collect();
        assert!(steps.windows(2).all(|w| w[1] > w[0]));
        assert!(steps.windows(3).all(|w| w[2] - w[1] < w[1] - w[0]));
        assert!(stretch(1e6, STRETCH) <= STRETCH);
    }
}
