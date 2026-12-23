//! 손가락을 따라가다가 손을 떼면 그 속도 그대로 이어서 움직이는 것.

use std::{collections::VecDeque, time::Duration};

use leptos::prelude::queue_microtask;
use verbatim_core::spring::{Place, Spring};
use web_sys::{Animation, HtmlElement};

use crate::motion::{follow_path, reduced, when_done};

/// 손을 뗄 때의 속도를 구하는 데 쓰는 시간(ms). 길면 멈췄다가 뗀 것을 던진 것으로 본다.
const RECENT_MS: f64 = 70.0;

/// 눌린 채 이만큼 움직이면 누른 것이 아니라 끄는 것으로 본다(CSS px).
pub const SLOP: f32 = 8.0;

/// 최근에 손가락이 있던 곳. 한 축만 본다.
#[derive(Default)]
pub struct Finger {
    /// 시각(ms)과 위치(px).
    trail: VecDeque<(f64, f32)>,
    from: f32,
}

impl Finger {
    pub fn press(&mut self, time: f64, at: f32) {
        self.trail = VecDeque::from([(time, at)]);
        self.from = at;
    }

    /// 누른 곳에서 움직인 거리. 누르고 있지 않으면 `None`.
    pub fn follow(&mut self, time: f64, at: f32) -> Option<f32> {
        self.trail.back()?;
        self.trail.push_back((time, at));
        while self.trail.len() > 2 && time - self.trail[0].0 > RECENT_MS {
            self.trail.pop_front();
        }
        Some(at - self.from)
    }

    /// 손을 떼고 그때의 속도(px/s)를 돌려준다.
    pub fn lift(&mut self, time: f64) -> f32 {
        let trail = std::mem::take(&mut self.trail);
        match (trail.front(), trail.back()) {
            // 멈춘 채로 있다가 뗐으면 움직이지 않은 것이다.
            (Some(first), Some(last)) if time - last.0 < RECENT_MS && last.0 > first.0 => {
                (last.1 - first.1) / (last.0 - first.0) as f32 * 1000.0
            }
            _ => 0.0,
        }
    }
}

/// 거리에 맞춰 바뀌는 CSS 속성 하나.
pub struct Layer {
    pub element: HtmlElement,
    pub property: &'static str,
    pub draw: Box<dyn Fn(f32) -> String>,
}

/// 거리(px) 하나와, 그 거리에 맞춰 함께 움직이는 요소들.
pub struct Slider {
    layers: Vec<Layer>,
    /// 움직이고 있지 않을 때의 자리와, 다음에 출발할 때의 속도.
    rest: Place,
    run: Option<Run>,
}

/// 진행 중인 움직임.
struct Run {
    spring: Spring,
    from: Place,
    to: f32,
    animations: Vec<Animation>,
}

impl Slider {
    pub fn new(layers: Vec<Layer>) -> Self {
        Self { layers, rest: Place::default(), run: None }
    }

    /// 지금 보이는 위치와 속도.
    fn place(&self) -> Place {
        match &self.run {
            Some(run) => {
                let elapsed = run.animations.first().and_then(Animation::current_time).unwrap_or_default();
                run.spring.at(run.from, run.to, Duration::from_secs_f64(elapsed.max(0.0) / 1000.0))
            }
            None => self.rest,
        }
    }

    /// 움직이던 것을 지금 자리에 세우고 그 자리를 돌려준다.
    pub fn catch(&mut self) -> f32 {
        let place = self.place();
        self.put(place.at);
        place.at
    }

    /// 바로 `at`에 둔다.
    pub fn put(&mut self, at: f32) {
        self.rest = Place::rest(at);
        for Layer { element, property, draw } in &self.layers {
            let _ = element.style().set_property(property, &draw(at));
        }
        for animation in self.run.take().into_iter().flat_map(|run| run.animations) {
            animation.set_onfinish(None);
            animation.cancel();
        }
    }

    /// 손을 뗄 때의 속도를 준다. 이어서 보내면 그 속도로 출발한다.
    pub fn toss(&mut self, velocity: f32) -> Place {
        self.rest.velocity = velocity;
        self.rest
    }

    /// 지금 자리와 속도에서 출발해 `to`로 보낸다. 도착하면 `then`을 부른다.
    pub fn send(&mut self, to: f32, spring: Spring, then: impl FnOnce() + 'static) {
        // 1px의 절반보다 가까우면 도착한 것으로 보인다.
        let time = spring.settle(self.place(), to, 0.5);
        self.run(to, spring, time, then);
    }

    /// 화면의 끝인 `edge`를 넘어가게 보내고, 넘어가는 순간 `then`을 부른다. 끝에서 멈추게 하면 다 가려지기 직전에 느려진다.
    pub fn send_off(&mut self, edge: f32, spring: Spring, then: impl FnOnce() + 'static) {
        const BEYOND: f32 = 96.0;
        let (from, to) = (self.place(), edge + BEYOND.copysign(edge));
        let crossed = |ms: &u64| spring.at(from, to, Duration::from_millis(*ms)).at.abs() >= edge.abs();
        let time = (0..1000).step_by(8).find(crossed).unwrap_or(0);
        self.run(to, spring, Duration::from_millis(time), then);
    }

    fn run(&mut self, to: f32, spring: Spring, time: Duration, then: impl FnOnce() + 'static) {
        let from = self.place();
        self.put(to);
        if reduced() || time.is_zero() {
            // 부른 쪽이 이 Slider를 고치는 중이므로 그 뒤에 부른다.
            queue_microtask(then);
            return;
        }
        let path = spring.path(from, to, time);
        let run = |Layer { element, property, draw }: &Layer| {
            let values: Vec<_> = path.iter().map(|&at| draw(at)).collect();
            follow_path(element, property, &values, time)
        };
        let animations: Vec<_> = self.layers.iter().map(run).collect();
        when_done(animations.first(), then);
        self.run = Some(Run { spring, from, to, animations });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_comes_from_the_last_moments() {
        let mut finger = Finger::default();
        assert_eq!(finger.follow(0.0, 5.0), None);
        finger.press(0.0, 100.0);
        assert_eq!(finger.follow(100.0, 100.0), Some(0.0));
        for i in 1..=5 {
            finger.follow(100.0 + f64::from(i) * 10.0, 100.0 + i as f32 * 10.0);
        }
        assert!((finger.lift(152.0) - 1000.0).abs() < 1.0);
        assert_eq!(finger.follow(160.0, 0.0), None);
    }

    #[test]
    fn stopping_before_lifting_is_not_a_throw() {
        let mut finger = Finger::default();
        finger.press(0.0, 0.0);
        finger.follow(10.0, 50.0);
        assert_eq!(finger.lift(200.0), 0.0);
    }
}
