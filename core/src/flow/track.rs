//! 시각에 따라 바뀌는 값 하나. 기다렸다가 출발할 수 있고, 도중에 목표가 바뀌면 그때의 값과 속도에서 이어 간다.

use std::time::Duration;

use crate::spring::{Place, Spring};

/// 목표로 가는 방법.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Spring(Spring),
    /// 정해진 시간 동안 부드럽게. 투명도와 색에 쓴다.
    Ease(Duration),
}

/// 한 번의 움직임.
#[derive(Clone, Copy, Debug)]
struct Leg {
    from: Place,
    to: f32,
    way: Way,
    start: Duration,
    end: Duration,
}

impl Leg {
    fn new(from: Place, to: f32, way: Way, start: Duration) -> Self {
        let length = match way {
            // 남은 거리가 눈에 보이지 않을 만큼 작으면 멈춘다. 값은 비율이거나 px이다.
            Way::Spring(spring) => spring.settle(from, to, ((from.at - to).abs() * 0.002).max(0.002)),
            Way::Ease(length) if from.at != to => length,
            Way::Ease(_) => Duration::ZERO,
        };
        Self { from, to, way, start, end: start + length }
    }

    fn at(&self, now: Duration) -> Place {
        if now >= self.end {
            return Place::rest(self.to);
        }
        let elapsed = now.saturating_sub(self.start);
        match self.way {
            Way::Spring(spring) => spring.at(self.from, self.to, elapsed),
            Way::Ease(length) => {
                let far = self.to - self.from.at;
                let (at, slope) = ease(elapsed.as_secs_f32() / length.as_secs_f32());
                Place { at: self.from.at + far * at, velocity: far * slope / length.as_secs_f32() }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Track {
    now: Leg,
    /// 아직 출발하지 않은 움직임. 그동안은 앞의 움직임을 계속한다.
    next: Option<Leg>,
}

impl Track {
    pub fn rest(at: f32) -> Self {
        let way = Way::Ease(Duration::ZERO);
        Self { now: Leg { from: Place::rest(at), to: at, way, start: Duration::ZERO, end: Duration::ZERO }, next: None }
    }

    /// `from`에 멈춰 있다가 `start`에 `to`로 출발한다.
    pub fn new(from: f32, to: f32, way: Way, start: Duration) -> Self {
        Self { now: Self::rest(from).now, next: Some(Leg::new(Place::rest(from), to, way, start)) }
    }

    /// `from`의 자리와 속도로 바로 출발한다. 손가락이 놓은 것을 이어받는 데 쓴다.
    pub fn launch(from: Place, to: f32, way: Way, now: Duration) -> Self {
        Self { now: Leg::new(from, to, way, now), next: None }
    }

    pub fn at(&self, now: Duration) -> Place {
        match &self.next {
            Some(next) if now >= next.start => next.at(now),
            _ => self.now.at(now),
        }
    }

    /// 마지막에 멈출 값.
    pub fn target(&self) -> f32 {
        self.next.as_ref().unwrap_or(&self.now).to
    }

    /// 완전히 멈추는 시각.
    pub fn end(&self) -> Duration {
        self.next.as_ref().unwrap_or(&self.now).end
    }

    /// 기다리고 있는 움직임이 출발하는 시각.
    pub fn waits(&self, now: Duration) -> Option<Duration> {
        self.next.as_ref().map(|next| next.start).filter(|&start| start > now)
    }

    /// `start`에 `to`로 출발한다. 기다리던 움직임이 있으면 이것으로 바꾼다. 이미 그쪽으로 가고 있으면 그대로 둔다.
    pub fn go(&mut self, to: f32, way: Way, start: Duration, now: Duration) {
        if self.target() == to {
            return self.wait_until(start, now);
        }
        if self.waits(now).is_none()
            && let Some(next) = self.next.take()
        {
            self.now = next;
        }
        let start = start.max(now);
        self.next = Some(Leg::new(self.now.at(start), to, way, start));
    }

    /// 아직 출발하지 않았으면 출발을 `start`로 미룬다. 함께 움직이기로 한 것들이 따로 출발하지 않게 한다.
    pub fn wait_until(&mut self, start: Duration, now: Duration) {
        if self.waits(now).is_some_and(|waits| waits < start)
            && let Some(next) = &mut self.next
        {
            *next = Leg::new(self.now.at(start), next.to, next.way, start);
        }
    }

    /// 값의 기준을 옮긴다. 보이는 움직임은 그대로다.
    pub fn shift(&mut self, by: f32) {
        for leg in [Some(&mut self.now), self.next.as_mut()].into_iter().flatten() {
            leg.from.at += by;
            leg.to += by;
        }
    }

    pub fn shifted(mut self, by: f32) -> Self {
        self.shift(by);
        self
    }
}

/// CSS의 `ease`(`cubic-bezier(0.25, 0.1, 0.25, 1)`)의 값과 기울기. `time`은 0~1.
fn ease(time: f32) -> (f32, f32) {
    let curve = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        (
            3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s,
            3.0 * r * r * a + 6.0 * r * s * (b - a) + 3.0 * s * s * (1.0 - b),
        )
    };
    let time = time.clamp(0.0, 1.0);
    let (mut low, mut high) = (0.0, 1.0);
    let mut s = time;
    // 기울기가 0에 가까운 곳이 없어 이만큼이면 화면에서 구별되지 않는다.
    for _ in 0..12 {
        let (x, slope) = curve(0.25, 0.25, s);
        if (x - time).abs() < 1e-5 {
            break;
        }
        if x < time {
            low = s
        } else {
            high = s
        }
        let next = s - (x - time) / slope;
        s = if slope > 1e-4 && (low..=high).contains(&next) { next } else { (low + high) / 2.0 };
    }
    let ((_, dx), (y, dy)) = (curve(0.25, 0.25, s), curve(0.1, 1.0, s));
    (y, dy / dx.max(1e-3))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spring::{GLIDE, SNAP};

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn ease_matches_the_browser() {
        // Chrome에서 `ease`로 0에서 1까지 움직이며 읽은 값.
        for (time, expected) in [(0.0, 0.0), (0.25, 0.4085), (0.5, 0.8024), (0.75, 0.9604), (1.0, 1.0)] {
            assert!((ease(time).0 - expected).abs() < 1e-3, "{time}: {}", ease(time).0);
        }
    }

    #[test]
    fn waits_and_then_leaves() {
        let track = Track::new(10.0, 50.0, Way::Spring(SNAP), ms(150));
        assert_eq!(track.at(ms(0)).at, 10.0);
        assert_eq!(track.at(ms(149)).at, 10.0);
        assert!(track.at(ms(200)).at > 11.0);
        assert_eq!(track.at(track.end()), Place::rest(50.0));
    }

    #[test]
    fn a_new_target_keeps_the_place_and_the_speed() {
        for (way, start) in [(Way::Spring(GLIDE), 60), (Way::Spring(SNAP), 210), (Way::Ease(ms(110)), 60)] {
            let mut track = Track::new(0.0, 100.0, Way::Spring(SNAP), ms(0));
            let before = track;
            track.go(-40.0, way, ms(start), ms(60));
            for at in 60..=start {
                let (a, b) = (before.at(ms(at)), track.at(ms(at)));
                assert!((a.at - b.at).abs() < 1e-3, "{way:?} at {at} ms: {a:?} {b:?}");
            }
            if let Way::Spring(_) = way {
                let (a, b) = (before.at(ms(start)), track.at(ms(start)));
                assert!((a.velocity - b.velocity).abs() < 0.1, "{a:?} {b:?}");
            }
            assert_eq!(track.at(track.end()), Place::rest(-40.0));
        }
    }

    #[test]
    fn going_where_it_already_goes_changes_nothing() {
        let mut track = Track::new(0.0, 100.0, Way::Spring(SNAP), ms(0));
        let before = track;
        track.go(100.0, Way::Spring(GLIDE), ms(50), ms(50));
        assert!((0..500).all(|at| track.at(ms(at)) == before.at(ms(at))));
    }

    #[test]
    fn what_has_not_left_yet_can_be_put_off() {
        let mut track = Track::new(0.0, 100.0, Way::Spring(SNAP), ms(150));
        track.wait_until(ms(200), ms(50));
        assert_eq!((track.at(ms(199)).at, track.waits(ms(50))), (0.0, Some(ms(200))));
        track.wait_until(ms(900), ms(300));
        assert!(track.at(ms(400)).at > 50.0);
    }
}
