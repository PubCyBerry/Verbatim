//! 자판의 위의 줄에서 버튼을 모은 쪽이 바뀌거나 옆에 버튼이 생기고 없어질 때, 줄에 있는 것이 새 자리로 가는 것. 옅어지는 것은 없다.
//!
//! 모두 보이는 채로 미끄러진다. 음성 키보드와 이모지 버튼은 늘 마이크보다 바깥에 있으므로, 있던 쪽의 모서리로 들어가고 가는 쪽의 모서리에서 나온다.
//! 그래서 쪽마다 하나씩 두고, 쓰지 않는 쪽의 것은 화면의 밖에 둔다. 나눈 판에서는 마이크 버튼도 쪽마다 하나씩이다. 붙여넣기, 되돌리기, 알약은 하나씩이고
//! 마이크 버튼과 엇갈리면 그 밑으로 지나간다.
//!
//! 누르는 자리는 바로 바뀌고 그림만 뒤따라간다.

use super::{
    paint::{Canvas, Rect},
    scene::Scene,
};
use crate::{keys::Side, tokens::S3};

/// 새 자리까지 가는 시간(ms). 천천히 출발해 천천히 멈춘다.
const SLIDES: f32 = 320.0;

/// [`Scene::slide`]가 돌려주는 차례. 음성 키보드, 이모지, 마이크가 왼쪽의 것부터 있고 나머지는 하나씩이다.
const ROW: usize = 9;
pub(super) const MIC_LEFT: usize = 2;
pub(super) const MIC_RIGHT: usize = 5;
pub(super) const PASTE: usize = 6;
pub(super) const UNDO: usize = 7;
const PILL: usize = 8;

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

/// 줄에 있는 것 하나가 멈춰 있을 자리. 줄에 없으면 `None`이다.
type Home = Option<Rect>;

/// 마지막으로 그린 것.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sliding {
    side: Option<Side>,
    /// 화면의 폭과 마이크 버튼이 쪽마다 있는지 여부. 달라지면 줄이 이어지지 않는다.
    board: (f32, bool),
    homes: [Home; ROW],
    /// 누르는 자리에서 떨어진 거리와 더 넓은 폭.
    off: [[Away; 2]; ROW],
    drawn: [Rect; ROW],
}

impl Sliding {
    pub(super) fn moves(&self, now: u64) -> bool {
        self.off.as_flattened().iter().any(|off| off.moves(now))
    }
}

impl Scene {
    /// 줄에 있는 것을 그릴 자리. 쓰지 않는 쪽의 버튼은 화면의 밖에 있다.
    pub(super) fn slide(&self, now: u64) -> [Rect; ROW] {
        let (side, board) = (self.strip_side(), (self.shape.width, self.mics_apart()));
        let homes = self.homes(now);
        let at = homes.map(Option::unwrap_or_default);
        // 줄이 그대로 이어질 때만 움직인다.
        let last = self.slid.get().filter(|last| last.board == board && !self.is_still() && !self.emojis_open());
        let fresh = Sliding { side, board, homes, off: [[Away::NONE; 2]; ROW], drawn: at };
        let mut next = last.unwrap_or(fresh);
        for (i, home) in at.iter().enumerate() {
            let (was, off) = (next.drawn[i], next.off[i]);
            if next.homes[i].is_none() || homes[i].is_none() {
                next.off[i] = [Away::NONE; 2];
            } else if next.side != side || [PASTE, UNDO].contains(&i) && next.homes[i] != homes[i] {
                // 그림이 지금 있는 자리에서 빠르기를 이어받아 새 자리로 간다.
                next.off[i] = [(off[0], was.x - home.x), (off[1], was.w - home.w)].map(|(off, from)| Away {
                    from,
                    speed: off.speed(now),
                    since: now,
                });
            } else if i == PILL && next.homes[i] != homes[i] {
                // 알약은 옆의 버튼이 생기거나 없어질 때 스스로 늘고 준다.
                next.off[i] = [Away::NONE; 2];
            }
            let off = next.off[i];
            next.drawn[i] = Rect { x: home.x + off[0].at(now), w: home.w + off[1].at(now), ..*home };
        }
        (next.side, next.homes) = (side, homes);
        self.slid.set(Some(next));
        self.make_way(next.drawn)
    }

    /// 새로 나온 `item`이 보이는 정도(0~1). 그 자리에서 `other`가 미끄러져 나가는 동안에는 기다린다.
    pub(super) fn cleared(&self, [item, other]: [usize; 2], now: u64) -> f32 {
        let moves = |sliding: &Sliding, item: usize| sliding.off[item].iter().any(|off| off.moves(now));
        let waits = self.slid.get().filter(|sliding| !moves(sliding, item) && moves(sliding, other));
        waits.map_or(1.0, |Sliding { drawn, .. }| {
            let (a, b) = (drawn[item], drawn[other]);
            let over = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
            1.0 - (over / self.dp(S3)).clamp(0.0, 1.0)
        })
    }

    /// 지금 줄에 있는 것이 미끄러지고 있는지 여부.
    pub(super) fn is_sliding(&self, now: u64) -> bool {
        self.slid.get().is_some_and(|sliding| sliding.moves(now))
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

    /// 멈춰 있을 자리.
    fn homes(&self, now: u64) -> [Home; ROW] {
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
        let ([a, b, c], [d, e, f]) = (left.map(Some), right.map(Some));
        let free = self.previewed().is_none();
        let paste = (free && (self.paste_shown() || self.paste_lingers())).then(|| self.paste_button());
        let undo = self.undo_shown().then(|| self.undo_button());
        let pill = (!free || self.hinted().is_some()).then(|| self.pill_button());
        [a, b, c, d, e, f, paste, undo, pill]
    }

    /// 버튼이 미끄러지는 동안 그 뒤를 바탕으로 덮는다. 지나가는 자리의 글과 겹쳐 보이지 않는다.
    pub(super) fn cover(&self, canvas: &mut dyn Canvas, button: Rect, now: u64) {
        if self.is_sliding(now) {
            canvas.round_rect(button, 0.0, self.theme.canvas);
        }
    }
}
