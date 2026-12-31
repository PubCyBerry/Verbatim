//! 음성 판에서 마이크 버튼을 둘러싼 버튼의 모양과 자리.
//!
//! 버튼은 따로 나누지 않고 고른 두께의 띠 하나에 놓는다. 화면의 가운데에서는 원을 띠가 둘러싼다. 한쪽 옆면으로 가면 벽에 닿은 만큼만 눌린다. 띠는
//! 벽에 닿은 곳이 벌어지고, 버튼은 남은 띠에 고르게 다시 놓인다. 다 붙으면 버튼이 엄지가 돌아가는 길을 따라 놓인다.

use super::{
    draw::mix,
    paint::{Rect, Step},
};

/// 버튼의 수.
pub const PIECES: usize = 7;

/// 고리의 바깥쪽 반지름에 대한 띠의 두께.
const THICK: f32 = 0.38;

/// 듣는 동안 띠의 끝을 남은 버튼의 가운데에서 이만큼 더 남긴다(도).
const SPARE: f32 = 9.0;

/// 4분의 1 원을 3차 곡선으로 그릴 때 조절점까지의 거리. 반지름이 1이다.
const QUARTER: f32 = 0.552_28;

/// 벽에 닿은 곳에서 이만큼(도) 안쪽에 있는 버튼은 옅어진다. 벽 속으로 들어가는 것으로 보인다.
const FADE: f32 = 12.0;

/// 오른쪽 벽에 이만큼 붙었을 때 버튼의 차례를 뒤집는다. 그 앞뒤로 [`TURNING`]만큼 옅어졌다가 새 자리에 나타난다.
const TURN: f32 = 0.3;
const TURNING: f32 = 0.2;

#[derive(Clone, Copy, Debug)]
pub struct Fan {
    /// 중심. 옆면에 다 붙으면 그 옆면 위에 있다.
    center: (f32, f32),
    /// 가까운 벽이 있는 쪽. 오른쪽이면 1, 왼쪽이면 -1이다.
    side: f32,
    /// 중심에서 그 벽까지의 거리.
    reach: f32,
    /// 고리의 안쪽과 바깥쪽 반지름. 안쪽은 마이크 버튼과의 틈의 가운데다.
    inner: f32,
    outer: f32,
    /// 마이크 버튼과 고리의 틈.
    gap: f32,
}

impl Fan {
    /// `room`의 가운데에 놓는다. `lean`은 옆면에 붙은 정도로, -1이면 왼쪽이고 1이면 오른쪽이다. `most`는 가장 큰 반지름이다.
    pub fn new(room: Rect, lean: f32, most: f32, gap: f32) -> Self {
        let lean = lean.clamp(-1.0, 1.0);
        let (cx, cy) = room.center();
        let outer = (room.h / 2.0).min(most);
        Self {
            center: (cx + room.w / 2.0 * lean, cy),
            side: if lean < 0.0 { -1.0 } else { 1.0 },
            reach: room.w / 2.0 * (1.0 - lean.abs()),
            inner: outer * (1.0 - THICK) - gap / 2.0,
            outer,
            gap,
        }
    }

    /// 마이크 버튼의 반지름.
    fn button(&self) -> f32 {
        self.outer * (1.0 - THICK) - self.gap
    }

    /// 마이크 버튼의 자리. 벽을 넘는 부분은 뺀다.
    pub fn disc(&self) -> Rect {
        let ((x, y), size) = (self.center, self.button());
        let near = size.min(self.reach);
        let left = if self.side < 0.0 { x - near } else { x - size };
        Rect::new(left, y - size, size + near, 2.0 * size)
    }

    /// 마이크 버튼이 벽에 눌린 정도. 벽에 닿기 전에는 0이고, 반이 눌리면 1이다. 왼쪽 벽이면 음수다.
    pub fn pressed(&self) -> f32 {
        self.side * (1.0 - self.reach / self.button()).clamp(0.0, 1.0)
    }

    /// 고리가 벽에 닿은 뒤로 간 정도. 닿기 전에는 0이다.
    fn landed(&self) -> f32 {
        (1.0 - self.reach / self.outer).clamp(0.0, 1.0)
    }

    /// 벽에 닿아 벌어진 각도의 반(도). 띠의 둥근 끝이 벽을 넘지 않는다.
    fn opened(&self) -> f32 {
        ((self.reach - self.round()) / self.middle()).clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// `index`번째 버튼이 벽의 아래쪽에서 몇 번째인지. 어느 벽에 붙어도 위에서부터 차례대로 놓인다. 가운데에서는 왼쪽 아래에서 시작해 돌아가므로
    /// 왼쪽 벽으로는 그대로 이어지고, 오른쪽 벽으로 갈 때는 도중에 차례가 뒤집힌다.
    fn slot(&self, index: usize) -> usize {
        if self.side < 0.0 || self.landed() >= TURN { PIECES - 1 - index } else { index }
    }

    /// 벽의 아래쪽에서 `slot`번째 자리의 각도(도). 벽이 오른쪽에 있는 것으로 보고, 벽 쪽이 0이고 위가 90이다.
    fn angle(&self, slot: usize) -> f32 {
        let (whole, half, slot) = (360.0 / PIECES as f32, 180.0 / PIECES as f32, slot as f32);
        mix(270.0 - whole * (slot + 0.5), 270.0 - half * (slot + 0.5), self.landed())
    }

    fn turned(&self, index: usize) -> f32 {
        self.angle(self.slot(index))
    }

    /// 벽이 오른쪽에 있는 것으로 본 각도를 실제 각도로.
    fn real(&self, angle: f32) -> f32 {
        if self.side < 0.0 { 180.0 - angle } else { angle }
    }

    /// 버튼이 보이는 정도. 옆면을 따라 자리를 바꾸는 버튼은 벽 속으로 들어갔다가 반대쪽에서 나온다.
    pub fn seen(&self, index: usize) -> f32 {
        let angle = self.turned(index);
        let away = if angle > 180.0 { 360.0 - angle } else { angle.abs() };
        // 다 붙으면 끝의 버튼은 띠의 둥근 끝에 있다. 거기에서는 온전히 보인다.
        let inside = ((away - self.opened() + FADE) / (FADE - 2.0)).clamp(0.0, 1.0);
        let turns = self.side > 0.0 && 2 * index + 1 != PIECES;
        inside * if turns { ((self.landed() - TURN).abs() / TURNING).min(1.0) } else { 1.0 }
    }

    /// 고리가 차지하는 자리.
    pub fn area(&self) -> Rect {
        let ((x, y), r) = (self.center, self.outer);
        Rect::new(x - r, y - r, 2.0 * r, 2.0 * r)
    }

    fn point(&self, radius: f32, angle: f32) -> (f32, f32) {
        let (sin, cos) = angle.to_radians().sin_cos();
        (self.center.0 + radius * cos, self.center.1 - radius * sin)
    }

    /// 버튼의 그림을 놓는 자리. 화면 낭독기에는 이 자리를 알린다.
    pub fn spot(&self, index: usize) -> Rect {
        let (x, y) = self.point(self.middle(), self.real(self.turned(index)));
        let size = 2.0 * self.round();
        Rect::new(x - size / 2.0, y - size / 2.0, size, size)
    }

    /// 고리의 바깥에 따로 두는 둥근 버튼. 한쪽에 붙어 있으면 빈 쪽의 위에 있다.
    pub fn moon(&self, size: f32) -> Rect {
        let angle = mix(40.0, if self.side < 0.0 { 40.0 } else { 140.0 }, self.landed());
        let (sin, cos) = angle.to_radians().sin_cos();
        let away = self.outer + self.gap + size / 2.0;
        let (x, y) = (self.center.0 + away * cos, self.center.1 - away * sin);
        Rect::new(x - size / 2.0, y - size / 2.0, size, size)
    }

    /// 점에 있는 버튼. 틈을 누르면 가까운 버튼이다.
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let (dx, dy) = (x - self.center.0, self.center.1 - y);
        let radius = dx.hypot(dy);
        if !(self.inner..=self.outer + self.gap).contains(&radius) {
            return None;
        }
        let angle = dy.atan2(dx).to_degrees();
        let apart = |index: usize| {
            let apart = (self.real(self.turned(index)) - angle).rem_euclid(360.0);
            apart.min(360.0 - apart)
        };
        let nearest = (0..PIECES).min_by(|a, b| apart(*a).total_cmp(&apart(*b)))?;
        // 버튼 하나가 차지하는 폭의 반보다 조금 더 멀면 아무것도 아니다.
        let half = mix(360.0, 180.0, self.landed()) / PIECES as f32 / 2.0;
        (apart(nearest) <= half + FADE && self.seen(nearest) > 0.5).then_some(nearest)
    }

    /// 마이크 버튼을 누른 것인지 여부.
    pub fn is_disc(&self, x: f32, y: f32) -> bool {
        let (dx, dy) = (x - self.center.0, y - self.center.1);
        dx.hypot(dy) < self.inner
    }

    /// 띠의 두께의 반. [`Self::band`]의 선을 이만큼 넓혀 칠하면 양 끝이 둥근 띠가 된다.
    pub fn round(&self) -> f32 {
        self.outer * THICK / 2.0
    }

    /// 띠의 가운데를 지나는 반지름.
    fn middle(&self) -> f32 {
        self.outer - self.round()
    }

    /// 띠의 가운데를 따라 갔다가 되돌아오는 선. `folded`가 1이면 처음과 마지막 버튼의 둘레만 남는다. 벽에 닿기 전에는 하나이고, 닿은 뒤에는
    /// 접으면 둘이다. `grown`은 중심에서 본 크기의 배율이다.
    pub fn band(&self, folded: f32, grown: f32) -> Vec<Vec<Step>> {
        let (radius, open, landed) = (self.middle() * grown, self.opened(), self.landed());
        let line = |a: f32, b: f32| self.line(radius, self.real(a), self.real(b));
        let (start, end) = if landed > 0.0 { (360.0 - open, open) } else { (270.0, -90.0) };
        if folded <= 0.0 {
            return vec![line(start, end)];
        }
        // 벽이 오른쪽에 있을 때 아래에 남는 것과 위에 남는 것.
        let [low, high] = [0, PIECES - 1].map(|slot| self.angle(slot));
        let middle = (low + high) / 2.0;
        let spread = 180.0 / PIECES as f32 * (1.0 - landed);
        let below = (mix(start, start.min(low + spread), folded), mix(middle, low - SPARE, folded));
        let above = (mix(middle, high + SPARE, folded), mix(end, end.max(high - spread), folded));
        if landed <= 0.0 {
            // 아래에서 이어져 있다.
            return vec![line(above.0, below.1 - 360.0)];
        }
        // 벽에 닿아 끊긴 조각은 바로 없어지지 않고 벽 속으로 들어간다. 다 들어간 것은 그리지 않는다.
        let sunk = (self.round() / self.middle()).asin().to_degrees() * 2.0;
        let below = Some((below.0.max(below.1), below.1)).filter(|(_, b)| b - start < sunk);
        let above = Some((above.0, above.1.min(above.0))).filter(|(a, _)| end - a < sunk);
        below.into_iter().chain(above).map(|(a, b)| line(a, b)).collect()
    }

    /// 누른 버튼이 차지하는 띠의 부분.
    pub fn part(&self, index: usize) -> Vec<Step> {
        let angle = self.turned(index);
        let cap = (self.round() / self.middle()).asin().to_degrees();
        let half = (mix(360.0, 180.0, self.landed()) / PIECES as f32 / 2.0 - cap).max(0.0);
        let (mut a, mut b) = (angle + half, angle - half);
        if self.landed() > 0.0 {
            let open = self.opened();
            (a, b) = (a.min(360.0 - open), if angle > 0.0 { b.max(open.min(a)) } else { b });
        }
        self.line(self.middle(), self.real(a), self.real(b))
    }

    fn line(&self, radius: f32, a: f32, b: f32) -> Vec<Step> {
        let count = ((a - b).abs() / 90.0).ceil().max(1.0) as usize;
        let at = |i: usize| a + (b - a) * i as f32 / count as f32;
        let (x, y) = self.point(radius, a);
        let there = (0..count).map(|i| self.arc(radius, at(i), at(i + 1)));
        let back = (0..count).rev().map(|i| self.arc(radius, at(i + 1), at(i)));
        std::iter::once(Step::Move(x, y)).chain(there).chain(back).collect()
    }

    /// `a`에서 `b`까지의 호. 90도를 넘지 않는다.
    fn arc(&self, radius: f32, a: f32, b: f32) -> Step {
        let reach = 4.0 / 3.0 * ((b - a).to_radians() / 4.0).tan();
        let ((x1, y1), (x2, y2)) = (self.point(radius, a), self.point(radius, b));
        let along = |angle: f32| {
            let (sin, cos) = angle.to_radians().sin_cos();
            (-radius * sin * reach, -radius * cos * reach)
        };
        let ((ax, ay), (bx, by)) = (along(a), along(b));
        Step::Curve([x1 + ax, y1 + ay, x2 - bx, y2 - by, x2, y2])
    }
}

/// 마이크 버튼의 윤곽. 알약이나 원이다가 벽에 눌리면 그쪽이 벽을 따라 납작해지고 모서리는 `corner`만큼 둥글다. `pressed`는 [`Fan::pressed`]다.
pub fn bulb(rect: Rect, pressed: f32, corner: f32) -> [Step; 9] {
    let aside = pressed.abs().min(1.0);
    let round = rect.w.min(rect.h) / 2.0;
    // 원을 벽에서 자른 모양. 벽까지의 거리와, 잘린 면의 길이의 반이다.
    let (away, flat) = (round.max(rect.h / 2.0) * (1.0 - aside), rect.h / 2.0 * (1.0 - (1.0 - aside).powi(2)).sqrt());
    let near = match aside > 0.0 {
        true => (away.max(corner).min(rect.w / 2.0), (rect.h / 2.0 - flat).max(corner).min(rect.h / 2.0)),
        false => (round, round),
    };
    let far = if aside > 0.0 { ((rect.w - near.0).min(rect.h / 2.0), rect.h / 2.0) } else { (round, round) };
    let (left, right) = if pressed < 0.0 { (near, far) } else { (far, near) };
    let Rect { x, y, w, h } = rect;
    let (end, foot) = (x + w, y + h);
    let k = 1.0 - QUARTER;
    [
        Step::Move(x + left.0, y),
        Step::Line(end - right.0, y),
        Step::Curve([end - right.0 * k, y, end, y + right.1 * k, end, y + right.1]),
        Step::Line(end, foot - right.1),
        Step::Curve([end, foot - right.1 * k, end - right.0 * k, foot, end - right.0, foot]),
        Step::Line(x + left.0, foot),
        Step::Curve([x + left.0 * k, foot, x, foot - left.1 * k, x, foot - left.1]),
        Step::Line(x, y + left.1),
        Step::Curve([x, y + left.1 * k, x + left.0 * k, y, x + left.0, y]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Rect = Rect { x: 6.0, y: 4.0, w: 348.0, h: 192.0 };

    fn fan(lean: f32) -> Fan {
        Fan::new(ROOM, lean, 110.0, 5.0)
    }

    #[test]
    fn each_button_is_pressed_where_it_is_drawn() {
        for lean in [-1.0, -0.6, 0.0, 0.3, 1.0] {
            let fan = fan(lean);
            for index in (0..PIECES).filter(|index| fan.seen(*index) > 0.5) {
                let (x, y) = fan.spot(index).center();
                assert_eq!(fan.at(x, y), Some(index), "{lean}");
                assert!(!fan.is_disc(x, y));
            }
            let (x, y) = fan.disc().center();
            assert!(fan.is_disc(x, y) && fan.at(x, y).is_none(), "{lean}");
        }
    }

    #[test]
    fn everything_stays_inside_the_room() {
        for lean in [-1.0, -0.9, -0.7, -0.4, 0.0, 0.4, 0.7, 0.9, 1.0] {
            let fan = fan(lean);
            let round = fan.round() - 0.01;
            // 옮겨 가거나 접히는 도중에는 끊긴 조각이 벽 속으로 들어간다.
            let folds: &[f32] = if lean.abs() < 1.0 { &[0.0] } else { &[0.0, 1.0] };
            for step in folds.iter().flat_map(|&folded| fan.band(folded, 1.0)).flatten() {
                let (x, y) = match step {
                    Step::Move(x, y) | Step::Line(x, y) | Step::Curve([.., x, y]) => (x, y),
                    Step::Close => continue,
                };
                assert!((ROOM.x + round..=ROOM.x + ROOM.w - round).contains(&x), "{lean} {x}");
                assert!((ROOM.y + round..=ROOM.y + ROOM.h - round).contains(&y), "{lean} {y}");
            }
            let disc = fan.disc();
            assert!(disc.x >= ROOM.x - 0.01 && disc.x + disc.w <= ROOM.x + ROOM.w + 0.01);
        }
    }

    #[test]
    fn the_band_is_one_piece_until_it_is_cut() {
        assert_eq!([0.0, 0.5, 1.0].map(|folded| fan(0.0).band(folded, 1.0).len()), [1, 1, 1]);
        assert_eq!([0.0, 0.5, 1.0].map(|folded| fan(1.0).band(folded, 1.0).len()), [1, 2, 2]);
    }

    #[test]
    fn the_button_is_pressed_only_by_the_wall_it_touches() {
        for (edge, side) in [(ROOM.x, -1.0), (ROOM.x + ROOM.w, 1.0)] {
            for step in 0..=100 {
                let fan = fan(side * step as f32 / 100.0);
                let (disc, whole) = (fan.disc(), 2.0 * fan.button());
                let apart = (edge - if side < 0.0 { disc.x } else { disc.x + disc.w }).abs();
                // 벽과 떨어져 있으면 온전한 원이고, 눌렸으면 벽에 붙어 있다.
                assert_eq!(fan.pressed() == 0.0, disc.w > whole - 0.01, "{step}");
                assert!(fan.pressed() == 0.0 || apart < 0.01, "{step} {apart}");
            }
            assert_eq!(fan(side).pressed(), side);
            assert!((0..PIECES).all(|index| fan(side).seen(index) == 1.0 && fan(0.0).seen(index) == 1.0));
        }
    }

    #[test]
    fn the_buttons_keep_their_order_on_both_walls() {
        let heights = |lean: f32| {
            let fan = fan(lean);
            [0; PIECES].iter().enumerate().map(|(index, _)| fan.spot(index).center().1).collect::<Vec<_>>()
        };
        let (left, right) = (heights(-1.0), heights(1.0));
        assert!(left.iter().zip(&right).all(|(a, b)| (a - b).abs() < 0.1), "{left:?} {right:?}");
        assert!(right.is_sorted());
    }

    #[test]
    fn a_single_hand_reaches_every_button() {
        for (lean, edge) in [(-1.0, ROOM.x), (1.0, ROOM.x + ROOM.w)] {
            for index in 0..PIECES {
                assert!((fan(lean).spot(index).center().0 - edge).abs() < 130.0);
            }
        }
    }
}
