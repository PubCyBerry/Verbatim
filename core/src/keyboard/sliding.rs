//! 자판의 위의 줄에서 버튼을 모은 쪽이 바뀔 때, 버튼이 새 자리로 가는 것.
//!
//! 쪽마다 버튼의 차례가 달라, 모두 미끄러지면 서로 엇갈리며 가린다. 그래서 마이크 버튼만 미끄러지고, 나머지는 있던 자리에서 먼저
//! 사라졌다가 마이크 버튼이 지나간 뒤에 새 자리에 나타난다. 나눈 자판에서는 아무것도 미끄러지지 않는다. 마이크 버튼이 늘 바깥쪽 끝에 있어, 있다가 없어지는 것만 옅어지고 나타난다.
//!
//! 누르는 자리는 바로 바뀌고 그림만 뒤따라간다.

use super::{
    paint::{Canvas, Rect},
    scene::Scene,
};
use crate::tokens::S3;

/// 마이크 버튼이 미끄러지는 시간(ms). 천천히 출발해 천천히 멈춘다.
const SLIDES: f32 = 320.0;

/// 버튼이 있던 자리에서 사라지고 새 자리에 나타나는 시간(ms).
const OUT: f32 = 60.0;
const IN: f32 = 130.0;

/// 0으로 줄어드는 거리. 도중에 새로 출발하면 그때의 빠르기를 이어받는다.
#[derive(Clone, Copy, Debug)]
struct Away {
    from: f32,
    /// 출발할 때의 빠르기(ms마다).
    speed: f32,
    since: u64,
}

impl Away {
    const NONE: Self = Self { from: 0.0, speed: 0.0, since: 0 };

    fn part(&self, now: u64) -> f32 {
        (now.saturating_sub(self.since) as f32 / SLIDES).min(1.0)
    }

    fn at(&self, now: u64) -> f32 {
        let t = self.part(now);
        let left = 1.0 - t;
        left * left * (self.from * (1.0 + 2.0 * t) + self.speed * SLIDES * t)
    }

    fn speed(&self, now: u64) -> f32 {
        let t = self.part(now);
        (1.0 - t) * (self.speed * (1.0 - 3.0 * t) - 6.0 * self.from * t / SLIDES)
    }

    fn moves(&self, now: u64) -> bool {
        self.part(now) < 1.0 && (self.from != 0.0 || self.speed != 0.0)
    }
}

/// 자리를 옮길 때 사라졌다가 나타나는 버튼.
#[derive(Clone, Copy, Debug)]
struct Hop {
    /// 그림이 있는 자리와 그 자리의 쪽.
    seat: Rect,
    side: &'static str,
    shown: f32,
}

impl Hop {
    /// 있던 자리에서 아직 사라지는 중인지 여부.
    fn leaves(&self, seat: Rect, side: &str) -> bool {
        self.side != side && self.seat != seat && self.shown > 0.0
    }

    /// `passed`(ms)만큼 지나 `side`의 `seat`로 간다. `waits`면 다른 버튼이 아직 사라지는 중이라 나타나지 않는다.
    fn step(&mut self, seat: Rect, side: &'static str, passed: f32, waits: bool) {
        if self.leaves(seat, side) {
            self.shown = (self.shown - passed / OUT).max(0.0);
            return;
        }
        (self.side, self.seat) = (side, seat);
        self.shown = (self.shown + if waits { 0.0 } else { passed / IN }).min(1.0);
    }

    fn rests(&self, side: &str) -> bool {
        self.side == side && self.shown >= 1.0
    }
}

/// 마지막으로 그린 것.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sliding {
    side: &'static str,
    /// 화면의 폭. 달라지면 줄이 이어지지 않는다.
    width: f32,
    at: u64,
    /// 음성 키보드, 이모지 버튼.
    hops: [Hop; 2],
    /// 마이크 버튼이 누르는 자리에서 떨어진 거리와 더 넓은 폭.
    off: [Away; 2],
    mic: Rect,
}

impl Sliding {
    pub(super) fn moves(&self, now: u64) -> bool {
        self.off.iter().any(|value| value.moves(now)) || self.hops.iter().any(|hop| !hop.rests(self.side))
    }
}

impl Scene {
    /// 음성 키보드, 이모지, 마이크 버튼을 그릴 자리와 보이는 정도.
    pub(super) fn slide(&self, now: u64) -> [(Rect, f32); 3] {
        let (mic, side) = (self.mic_drawn(now), self.strip_name());
        let seats = [self.first(), self.emojis_button()];
        if self.mic_outside() {
            self.slid.set(None);
            return [seats[0], seats[1], mic].map(|seat| (seat, 1.0));
        }
        let width = self.shape.width;
        // 줄이 그대로 이어질 때만 움직인다.
        let last = self.slid.get().filter(|last| last.width == width && !self.is_still() && !self.emojis_open());
        let mut next = last.unwrap_or_else(|| Sliding {
            side,
            width,
            at: now,
            hops: seats.map(|seat| Hop { seat, side, shown: 1.0 }),
            off: [Away::NONE; 2],
            mic,
        });
        // 멈춰 있는 동안에는 그리지 않는다. 쉰 시간은 지난 것으로 세지 않는다.
        let passed = if next.moves(next.at) { now.saturating_sub(next.at) as f32 } else { 0.0 };
        if next.side != side {
            // 그림이 지금 있는 자리에서 빠르기를 이어받아 새 자리로 간다.
            for (off, away) in next.off.iter_mut().zip([next.mic.x - mic.x, next.mic.w - mic.w]) {
                *off = Away { from: away, speed: off.speed(now), since: now };
            }
        }
        (next.side, next.at) = (side, now);
        let [x, w] = next.off.map(|off| off.at(now));
        let drawn = Rect { x: mic.x + x, w: mic.w + w, ..mic };
        next.mic = drawn;
        // 마이크 버튼이 앞으로 지나갈 자리의 버튼은 지나간 뒤에 나타난다. 먼저 나타나면 곧 가려진다.
        let (from, to) = (drawn.x.min(mic.x), (drawn.x + drawn.w).max(mic.x + mic.w));
        // 판에 마이크 키가 있으면 줄에는 지나갈 것이 없다.
        let passes = self.mic_above();
        let ahead = |seat: Rect| passes && seat.x + 0.5 < to && from + 0.5 < seat.x + seat.w;
        let waits = next.hops.iter().zip(seats).any(|(hop, seat)| hop.leaves(seat, side));
        for (hop, seat) in next.hops.iter_mut().zip(seats) {
            hop.step(seat, side, passed, waits || ahead(seat));
        }
        self.slid.set(Some(next));
        // 마이크 버튼이 덮은 버튼은 그리지 않는다. 그림의 양옆에는 빈 곳이 있어 `S3`만큼 들어올 때까지는 닿지 않는다.
        let clear = |seat: Rect| {
            let over = (seat.x + seat.w).min(drawn.x + drawn.w) - seat.x.max(drawn.x);
            if passes { 1.0 - (over / self.dp(S3)).clamp(0.0, 1.0) } else { 1.0 }
        };
        let [voice, emojis] = next.hops.map(|hop| (hop.seat, hop.shown.min(clear(hop.seat))));
        [voice, emojis, (drawn, 1.0)]
    }

    /// 미끄러지는 마이크 버튼의 뒤를 바탕으로 덮는다. 지나가는 자리의 글과 겹쳐 보이지 않는다.
    pub(super) fn cover(&self, canvas: &mut dyn Canvas, button: Rect, now: u64) {
        if self.slid.get().is_some_and(|sliding| sliding.off.iter().any(|value| value.moves(now))) {
            canvas.round_rect(button, 0.0, self.theme.canvas);
        }
    }
}
