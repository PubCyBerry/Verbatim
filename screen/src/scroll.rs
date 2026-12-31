//! 손가락으로 미는 내용. 손을 떼면 시스템의 목록(`OverScroller`)과 같은 식으로 느려진다.

use std::{collections::VecDeque, time::Duration};

use crate::stage::Time;

/// 손을 뗄 때의 속도를 구하는 데 쓰는 시간. 길면 멈췄다가 뗀 것을 던진 것으로 본다.
const RECENT: Duration = Duration::from_millis(70);

/// 이보다 느리면 던진 것으로 보지 않고, 이보다 빠르면 이 속도로 본다(dp/s). `ViewConfiguration`의 값이다.
const SLOWEST: f32 = 50.0;
const FASTEST: f32 = 8_000.0;

/// 최근에 손가락이 있던 곳.
#[derive(Clone, Debug, Default)]
pub struct Trail(VecDeque<(Time, (f32, f32))>);

impl Trail {
    pub fn start(at: Time, place: (f32, f32)) -> Self {
        Self(VecDeque::from([(at, place)]))
    }

    pub fn push(&mut self, at: Time, place: (f32, f32)) {
        self.0.push_back((at, place));
        while self.0.len() > 2 && at.saturating_sub(self.0[0].0) > RECENT {
            self.0.pop_front();
        }
    }

    /// `at`의 속도(px/s). 멈춘 채로 있다가 뗐으면 0이다.
    pub fn velocity(&self, at: Time) -> (f32, f32) {
        let (Some(first), Some(last)) = (self.0.front(), self.0.back()) else { return (0.0, 0.0) };
        let seconds = last.0.saturating_sub(first.0).as_secs_f32();
        if seconds == 0.0 || at.saturating_sub(last.0) > RECENT {
            return (0.0, 0.0);
        }
        ((last.1.0 - first.1.0) / seconds, (last.1.1 - first.1.1) / seconds)
    }
}

#[derive(Clone, Copy, Debug)]
struct Fling {
    from: f32,
    far: f32,
    start: Time,
    length: Duration,
}

/// 정한 빠르기로 계속 가는 것. 빠르기가 바뀌면 앞의 빠르기에서 부드럽게 옮겨 간다.
#[derive(Clone, Copy, Debug)]
struct Run {
    from: f32,
    start: Time,
    /// 시작할 때와 옮겨 갈 빠르기(px/s).
    was: f32,
    to: f32,
}

impl Run {
    /// 빠르기의 차이가 1/e로 줄어드는 시간(초).
    const EASE: f32 = 0.08;

    fn left(&self, now: Time) -> f32 {
        (-now.saturating_sub(self.start).as_secs_f32() / Self::EASE).exp()
    }

    fn velocity(&self, now: Time) -> f32 {
        self.to + (self.was - self.to) * self.left(now)
    }

    fn at(&self, now: Time) -> f32 {
        let seconds = now.saturating_sub(self.start).as_secs_f32();
        self.from + self.to * seconds + (self.was - self.to) * Self::EASE * (1.0 - self.left(now))
    }
}

/// 내용의 맨 위에서 화면의 맨 위까지의 거리.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scroll {
    at: f32,
    /// 끝까지 밀었을 때의 자리.
    last: f32,
    fling: Option<Fling>,
    run: Option<Run>,
}

impl Scroll {
    pub fn set_last(&mut self, last: f32) {
        self.last = last.max(0.0);
        self.at = self.at.clamp(0.0, self.last);
    }

    pub fn at(&self, now: Time) -> f32 {
        if let Some(run) = &self.run {
            return run.at(now).clamp(0.0, self.last);
        }
        let at = self.fling.map_or(self.at, |fling| {
            let part = now.saturating_sub(fling.start).as_secs_f32() / fling.length.as_secs_f32();
            fling.from + fling.far * slide(part)
        });
        at.clamp(0.0, self.last)
    }

    pub fn at_end(&self, now: Time) -> bool {
        self.at(now) >= self.last - 1.0
    }

    pub fn moves(&self, now: Time) -> bool {
        /// 이보다 느리면 멈춘 것으로 본다(px/s).
        const STILL: f32 = 1.0;
        if let Some(run) = &self.run {
            let velocity = run.velocity(now);
            // 방향을 바꾸는 순간에는 빠르기가 0이지만 이어서 간다.
            let heading = if run.to == 0.0 { velocity } else { run.to };
            let inside = if heading > 0.0 { self.at(now) < self.last } else { self.at(now) > 0.0 };
            return heading.abs() > STILL && inside;
        }
        self.fling.is_some_and(|fling| {
            let inside = if fling.far > 0.0 { self.at(now) < self.last } else { self.at(now) > 0.0 };
            now < fling.start + fling.length && inside
        })
    }

    /// 미끄러지던 것을 그 자리에 세운다. 움직이고 있었으면 `true`.
    pub fn stop(&mut self, now: Time) -> bool {
        let moved = self.moves(now);
        (self.at, self.fling, self.run) = (self.at(now), None, None);
        moved
    }

    /// `velocity`(px/s)로 계속 간다. 0이면 부드럽게 선다.
    pub fn run(&mut self, velocity: f32, now: Time) {
        let was = self.run.filter(|_| self.moves(now)).map_or(0.0, |run| run.velocity(now));
        if self.run.is_some_and(|run| run.to == velocity) || self.run.is_none() && velocity == 0.0 {
            return;
        }
        self.stop(now);
        self.run = Some(Run { from: self.at, start: now, was, to: velocity });
    }

    /// 손가락을 따라간다. 끝을 넘지 않는다.
    pub fn pull(&mut self, by: f32, now: Time) {
        self.stop(now);
        self.at = (self.at + by).clamp(0.0, self.last);
    }

    /// 내용이 바뀌어 보던 것이 옮겨 간 만큼 따라간다. 미끄러지는 중이면 이어서 미끄러진다.
    pub fn follow(&mut self, by: f32) {
        self.at += by;
        if let Some(fling) = &mut self.fling {
            fling.from += by;
        }
        if let Some(run) = &mut self.run {
            run.from += by;
        }
    }

    /// `by`만큼 더 갈 수 있는지 여부.
    pub fn goes(&self, by: f32, now: Time) -> bool {
        let at = self.at(now);
        if by > 0.0 { at < self.last - 1.0 } else { at > 1.0 }
    }

    /// `by`만큼 부드럽게 옮긴다.
    pub fn glide(&mut self, by: f32, now: Time) -> bool {
        self.stop(now);
        self.fling = Some(Fling { from: self.at, far: by, start: now, length: Duration::from_millis(400) });
        true
    }

    /// 마우스 휠로 `by`만큼 옮긴다. 앞에서 굴린 것이 아직 가는 중이면 남은 거리에 더한다.
    pub fn wheel(&mut self, by: f32, now: Time) {
        const LENGTH: Duration = Duration::from_millis(180);
        let left = self.fling.filter(|_| self.moves(now)).map_or(0.0, |fling| fling.from + fling.far - self.at(now));
        self.stop(now);
        // 방향을 바꾸면 가던 것은 그만둔다.
        let far = if left * by > 0.0 { left + by } else { by };
        let far = (self.at + far).clamp(0.0, self.last) - self.at;
        self.fling = (far != 0.0).then_some(Fling { from: self.at, far, start: now, length: LENGTH });
    }

    pub fn jump(&mut self, to: f32) {
        (self.at, self.fling, self.run) = (to.clamp(0.0, self.last), None, None);
    }

    /// `velocity`(px/s)로 던진다.
    pub fn throw(&mut self, velocity: f32, density: f32, now: Time) {
        self.stop(now);
        let velocity = velocity.clamp(-FASTEST * density, FASTEST * density);
        if velocity.abs() < SLOWEST * density {
            return;
        }
        // 마찰이 있는 면에서 미끄러지는 물체로 본다. 값은 `OverScroller`의 것이고 단위는 m/s²를 px로 바꾼 것이다.
        const FRICTION: f32 = 0.015;
        const GRAVITY: f32 = 9.80665;
        const INCHES: f32 = 39.37;
        const DP_PER_INCH: f32 = 160.0;
        const TUNING: f32 = 0.84;
        let slow = FRICTION * GRAVITY * INCHES * DP_PER_INCH * density * TUNING;
        let rate = 0.78_f32.ln() / 0.9_f32.ln();
        let push = (INFLEXION * velocity.abs() / slow).ln();
        let length = Duration::from_secs_f32((push / (rate - 1.0)).exp());
        let far = (slow * (rate / (rate - 1.0) * push).exp()).copysign(velocity);
        self.fling = Some(Fling { from: self.at, far, start: now, length });
    }
}

/// 느려지기 시작하는 곳. 전체 거리에 대한 비율이다.
const INFLEXION: f32 = 0.35;

/// 미끄러지는 시간의 `part`(0~1)가 지났을 때 간 거리의 비율.
fn slide(part: f32) -> f32 {
    if part >= 1.0 {
        return 1.0;
    }
    const START: f32 = 0.5;
    const END: f32 = 1.0;
    let (a, b) = (START * INFLEXION, 1.0 - END * (1.0 - INFLEXION));
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..20 {
        let x = (low + high) / 2.0;
        let time = 3.0 * x * (1.0 - x) * ((1.0 - x) * a + x * b) + x * x * x;
        if time < part { low = x } else { high = x }
    }
    let x = (low + high) / 2.0;
    3.0 * x * (1.0 - x) * ((1.0 - x) * START + x * END) + x * x * x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Time {
        Time::from_millis(ms)
    }

    fn list() -> Scroll {
        let mut list = Scroll::default();
        list.set_last(100_000.0);
        list.jump(1_000.0);
        list
    }

    #[test]
    fn turning_the_wheel_again_adds_to_what_is_left() {
        let mut list = list();
        list.wheel(100.0, ms(0));
        assert!((list.at(ms(0)) - 1_000.0).abs() < 0.01);
        list.wheel(100.0, ms(60));
        assert!((list.at(ms(1_000)) - 1_200.0).abs() < 0.5, "{}", list.at(ms(1_000)));
        assert!(!list.moves(ms(1_000)));
        // 반대로 굴리면 가던 것을 마저 가지 않는다.
        list.wheel(300.0, ms(1_000));
        let turned = list.at(ms(1_050));
        list.wheel(-100.0, ms(1_050));
        assert!((list.at(ms(2_000)) - (turned - 100.0)).abs() < 0.5);
    }

    #[test]
    fn the_wheel_stops_at_the_ends() {
        let mut list = list();
        list.wheel(-5_000.0, ms(0));
        assert_eq!(list.at(ms(1_000)), 0.0);
        list.wheel(-100.0, ms(1_000));
        assert!(!list.moves(ms(1_000)));
    }

    #[test]
    fn a_throw_starts_at_the_speed_of_the_finger_and_slows_down() {
        let mut list = list();
        list.throw(3_000.0, 1.0, ms(0));
        // 느려지는 곡선의 첫 기울기가 손가락의 속도와 같다. 표를 쓰는 시스템과 달리 바로 계산하므로 조금만 다르다.
        let first = (list.at(ms(10)) - 1_000.0) / 0.01;
        assert!((2_400.0..3_300.0).contains(&first), "{first}");
        let mut last = f32::MAX;
        for at in (0..3_000).step_by(16) {
            let step = list.at(ms(at + 16)) - list.at(ms(at));
            assert!((0.0..=last + 0.5).contains(&step), "{step} after {last} at {at} ms");
            last = step;
        }
        assert!(!list.moves(ms(5_000)));
    }

    #[test]
    fn a_throw_goes_as_far_as_the_system_does() {
        // 배율 1에서 초당 2,000 px로 던지면 `OverScroller`의 식으로 0.93초 동안 647 px을 간다.
        for velocity in [2_000.0, -2_000.0] {
            let mut list = list();
            list.throw(velocity, 1.0, ms(0));
            let far = list.at(ms(9_000)) - 1_000.0;
            assert!((far.abs() - 647.0).abs() < 1.0 && far * velocity > 0.0, "{far}");
            assert!(list.moves(ms(920)) && !list.moves(ms(935)));
        }
    }

    #[test]
    fn it_stops_at_the_ends_and_under_a_finger() {
        let mut list = list();
        list.pull(-5_000.0, ms(0));
        assert_eq!(list.at(ms(0)), 0.0);
        list.throw(4_000.0, 1.0, ms(0));
        assert!(list.stop(ms(100)));
        assert_eq!(list.at(ms(100)), list.at(ms(900)));
        assert!(!list.stop(ms(900)));
        list.jump(99_990.0);
        list.throw(4_000.0, 1.0, ms(1_000));
        assert!(!list.moves(ms(1_100)) && list.at(ms(1_100)) == 100_000.0);
    }

    #[test]
    fn a_change_above_does_not_disturb_a_throw() {
        let mut list = list();
        list.throw(3_000.0, 1.0, ms(0));
        let before = list.at(ms(200));
        list.follow(-300.0);
        assert!((list.at(ms(200)) - (before - 300.0)).abs() < 0.01 && list.moves(ms(200)));
    }

    #[test]
    fn a_run_changes_its_speed_smoothly_and_stops_at_the_ends() {
        let mut list = list();
        let mut last = (0.0_f32, 1_000.0);
        // 한 프레임에 빠르기가 정한 값의 4분의 1보다 많이 바뀌지 않는다.
        for at in (0..2_000).step_by(16) {
            match at {
                0 => list.run(500.0, ms(at)),
                480 => list.run(1_000.0, ms(at)),
                960 => list.run(-1_000.0, ms(at)),
                1_440 => list.run(0.0, ms(at)),
                _ => {}
            }
            let there = list.at(ms(at + 16));
            let step = there - last.1;
            let most = if (960..1_440).contains(&at) { 2_000.0 } else { 1_000.0 } * 0.016 / 4.0;
            assert!((step - last.0).abs() <= most, "{step} after {} at {at} ms", last.0);
            last = (step, there);
        }
        assert!(!list.moves(ms(2_400)));
        assert!((list.at(ms(2_400)) - list.at(ms(9_000))).abs() < 0.1);
        // 같은 빠르기를 거듭 정해도 처음부터 다시 빨라지지 않는다.
        list.jump(0.0);
        (0..100).for_each(|i| list.run(1_000.0, ms(10_000 + i * 16)));
        assert!((list.at(ms(12_000)) - 1_920.0).abs() < 1.0);
        list.jump(99_950.0);
        list.run(1_000.0, ms(20_000));
        assert!(list.moves(ms(20_050)) && !list.moves(ms(21_000)) && list.at(ms(21_000)) == 100_000.0);
        list.run(-1_000.0, ms(22_000));
        assert!(list.at(ms(23_000)) < 99_100.0);
        // 방향을 바꾸는 동안에도 움직이는 것으로 본다. 아니면 다음 프레임을 그리지 않아 그 자리에 선다.
        list.jump(1_000.0);
        list.run(-20.0, ms(30_000));
        list.run(20.0, ms(31_000));
        assert!((31_000..31_400).all(|at| list.moves(ms(at))));
    }

    #[test]
    fn speed_comes_from_the_last_moments() {
        let mut trail = Trail::start(ms(0), (0.0, 0.0));
        (1..=10).for_each(|i| trail.push(ms(i * 10), (0.0, i as f32 * 10.0)));
        assert!((trail.velocity(ms(100)).1 - 1_000.0).abs() < 1.0);
        assert_eq!(trail.velocity(ms(300)), (0.0, 0.0));
    }
}
