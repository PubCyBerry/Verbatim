//! 자판의 위의 줄에서 버튼을 모은 쪽이 바뀔 때, 버튼이 새 자리로 가는 것. 옅어지는 것은 없다.
//!
//! 마이크 버튼은 보이는 채로 미끄러진다. 음성 키보드와 이모지 버튼은 늘 마이크보다 바깥에 있으므로, 있던 쪽의 모서리로 들어가고 가는 쪽의 모서리에서
//! 나온다. 그래서 쪽마다 하나씩 두고, 쓰지 않는 쪽의 것은 화면의 밖에 둔다. 나눈 판에서는 마이크 버튼도 쪽마다 하나씩이다.
//!
//! 누르는 자리는 바로 바뀌고 그림만 뒤따라간다.

use super::{
    paint::{Canvas, Rect},
    scene::Scene,
};
use crate::keys::Side;

/// 새 자리까지 가는 시간(ms). 천천히 출발해 천천히 멈춘다.
const SLIDES: f32 = 320.0;

/// [`Scene::slide`]가 돌려주는 차례. 음성 키보드, 이모지, 마이크가 왼쪽의 것부터 있다.
const ROW: usize = 6;
pub(super) const MIC_LEFT: usize = 2;
pub(super) const MIC_RIGHT: usize = 5;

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

/// 마지막으로 그린 것.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sliding {
    side: Option<Side>,
    /// 화면의 폭과 마이크 버튼이 쪽마다 있는지 여부. 달라지면 줄이 이어지지 않는다.
    board: (f32, bool),
    /// 버튼마다 누르는 자리에서 떨어진 거리와 더 넓은 폭.
    off: [[Away; 2]; ROW],
    drawn: [Rect; ROW],
}

impl Sliding {
    pub(super) fn moves(&self, now: u64) -> bool {
        self.off.as_flattened().iter().any(|off| off.moves(now))
    }
}

/// 왼쪽 끝과 오른쪽 끝.
pub(super) type Lane = (f32, f32);

/// `from`부터 `to`까지 있는 것이 `lane`에 들어가려고 밀린 거리.
pub(super) fn pushed((from, to): Lane, lane: Lane) -> f32 {
    (lane.0 - from).max(0.0) + (lane.1 - to).min(0.0)
}

impl Scene {
    /// 버튼을 그릴 자리. 쓰지 않는 것은 화면의 밖에 있다.
    pub(super) fn slide(&self, now: u64) -> [Rect; ROW] {
        let (side, apart) = (self.strip_side(), self.mics_apart());
        let homes = self.homes(now);
        let board = (self.shape.width, apart);
        // 줄이 그대로 이어질 때만 움직인다.
        let last = self.slid.get().filter(|last| last.board == board && !self.is_still() && !self.emojis_open());
        let mut next = last.unwrap_or(Sliding { side, board, off: [[Away::NONE; 2]; ROW], drawn: homes });
        if next.side != side {
            // 그림이 지금 있는 자리에서 빠르기를 이어받아 새 자리로 간다.
            for ((off, was), home) in next.off.iter_mut().zip(next.drawn).zip(homes) {
                *off = [(off[0], was.x - home.x), (off[1], was.w - home.w)].map(|(off, from)| Away {
                    from,
                    speed: off.speed(now),
                    since: now,
                });
            }
            next.side = side;
        }
        for ((drawn, off), home) in next.drawn.iter_mut().zip(next.off).zip(homes) {
            *drawn = Rect { x: home.x + off[0].at(now), w: home.w + off[1].at(now), ..home };
        }
        self.slid.set(Some(next));
        self.make_way(next.drawn)
    }

    /// 도중에 방향을 바꾸면 마이크 버튼이 조금 더 가다가 돌아온다. 그만큼 바깥의 버튼을 밀고 간다.
    fn make_way(&self, mut drawn: [Rect; ROW]) -> [Rect; ROW] {
        let edge = self.edge_width();
        if self.mic_above() {
            let inner = drawn[if self.mics_apart() { MIC_LEFT } else { MIC_RIGHT }].x - edge;
            let over = (drawn[0].x - inner).max(0.0);
            drawn[..MIC_LEFT].iter_mut().for_each(|button| button.x -= over);
            let inner = drawn[MIC_RIGHT].x + drawn[MIC_RIGHT].w + edge;
            let over = (inner - drawn[3].x - drawn[3].w).max(0.0);
            drawn[3..MIC_RIGHT].iter_mut().for_each(|button| button.x += over);
        }
        drawn
    }

    /// 버튼이 멈춰 있을 자리.
    fn homes(&self, now: u64) -> [Rect; ROW] {
        let (side, strip) = (self.strip_side(), self.strip());
        let [mut left, mut right] = [Side::Left, Side::Right].map(|side| self.seats_of(side));
        // 모두 화면의 밖으로 나가는 거리. 묶음이 함께 움직인다.
        let all = self.edge_width() + if self.mics_apart() { left[2].w } else { 0.0 };
        if side == Some(Side::Right) {
            left.iter_mut().for_each(|seat| seat.x -= strip.x + all);
        } else {
            let out = self.shape.width - strip.x - strip.w + all;
            right.iter_mut().for_each(|seat| seat.x += out);
        }
        if !self.mics_apart() {
            right[2] = self.mic_drawn(now);
        } else if side.is_none() {
            right[2] = self.mic_button();
        }
        let ([a, b, c], [d, e, f]) = (left, right);
        [a, b, c, d, e, f]
    }

    /// 지금 그린 마이크 버튼의 왼쪽과 오른쪽에서, 되돌리기와 붙여넣기 버튼이 들어갈 수 있는 곳. 나눈 판에서는 두 마이크 버튼의 사이 하나다.
    pub(super) fn lanes(&self, now: u64) -> [Lane; 2] {
        let [voice, _, twin, voice_right, _, mic] = self.slide(now);
        let edge = self.edge_width();
        let (from, to) = (voice.x + edge, voice_right.x + voice_right.w - edge);
        match (self.mic_above(), self.mics_apart()) {
            (false, _) => [(from, to); 2],
            (_, true) => [(twin.x + twin.w, mic.x); 2],
            _ => [(from, mic.x), (mic.x + mic.w, to)],
        }
    }

    /// 붙여넣을 내용이나 바꿀 말을 보여 주는 알약이 줄에 없는지 여부.
    pub(super) fn pill_free(&self) -> bool {
        self.previewed().is_none() && self.hinted().is_none()
    }

    /// 되돌리기나 붙여넣기 버튼의 자리인 `seat`가 지나가는 버튼에 밀린 거리. 둘이 나란히 있으면 함께 밀린다. 알약이 있으면 그 글의
    /// 위로 밀려 가게 되므로 제자리에 둔다.
    pub(super) fn pushed(&self, seat: Rect, now: u64) -> f32 {
        if !self.pill_free() {
            return 0.0;
        }
        let right = |seat: Rect| seat.center().0 > self.mic_button().center().0;
        let both = [(self.paste_shown(), self.paste_button()), (self.undo_shown(), self.undo_button())];
        let beside = both.into_iter().filter(|&(shown, other)| shown && right(other) == right(seat));
        let all = beside.fold(seat, |all, (_, other)| all.union(other));
        pushed((all.x, all.x + all.w), self.lanes(now)[usize::from(right(seat))])
    }

    /// 버튼이 미끄러지는 동안 그 뒤를 바탕으로 덮는다. 지나가는 자리의 글과 겹쳐 보이지 않는다.
    pub(super) fn cover(&self, canvas: &mut dyn Canvas, button: Rect, now: u64) {
        if self.slid.get().is_some_and(|sliding| sliding.moves(now)) {
            canvas.round_rect(button, 0.0, self.theme.canvas);
        }
    }
}
