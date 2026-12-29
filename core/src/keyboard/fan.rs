//! 음성 판에서 마이크 버튼을 둘러싼 버튼의 모양과 자리.
//!
//! 버튼은 따로 나누지 않고 고른 두께의 띠 하나에 놓는다. 두 손으로 쓸 때는 가운데의 원을 띠가 둘러싼다. 한 손으로 쓸 때는 중심이 화면의 옆면으로 가고 띠가 반으로 접혀, 버튼이 엄지가 돌아가는 길을
//! 따라 놓인다. 두 모양의 사이는 중심, 각도, 반지름을 이어서 잇는다.

use super::{
    draw::mix,
    paint::{Rect, Step},
};

/// 버튼의 수.
pub const PIECES: usize = 6;

/// 고리의 바깥쪽 반지름에 대한 띠의 두께.
const THICK: f32 = 0.38;

/// 듣는 동안 띠의 끝을 남은 버튼의 가운데에서 이만큼 더 남긴다(도).
const SPARE: f32 = 9.0;

/// 4분의 1 원을 3차 곡선으로 그릴 때 조절점까지의 거리. 반지름이 1이다.
const QUARTER: f32 = 0.552_28;

#[derive(Clone, Copy, Debug)]
pub struct Fan {
    /// 중심. 옆면에 붙으면 그 옆면 위에 있다.
    center: (f32, f32),
    /// 첫 버튼이 시작하는 각도와 마지막 버튼이 끝나는 각도(도). 오른쪽이 0이고 위가 90이다.
    from: f32,
    to: f32,
    /// 고리의 안쪽과 바깥쪽 반지름. 안쪽은 마이크 버튼과의 틈의 가운데다.
    inner: f32,
    outer: f32,
    /// 가로로 늘린 정도.
    wide: f32,
    /// 마이크 버튼과 고리의 틈.
    gap: f32,
    /// 마이크 버튼의 자리.
    disc: Rect,
}

impl Fan {
    /// `room`의 가운데에 놓는다. `lean`은 옆면에 붙은 정도로, -1이면 왼쪽이고 1이면 오른쪽이다. `most`는 가장 큰 반지름이다.
    pub fn new(room: Rect, lean: f32, most: f32, wide: f32, gap: f32) -> Self {
        let aside = lean.abs().min(1.0);
        let (cx, cy) = room.center();
        let outer = (room.h / 2.0).min(most);
        let inner = outer * (1.0 - THICK) - gap / 2.0;
        let half = (outer * (1.0 - THICK) - gap) * wide;
        let (left, right) = (cx - half, cx + half);
        let (left, right) = match lean < 0.0 {
            true => (mix(left, room.x, aside), mix(right, room.x + half, aside)),
            false => (mix(left, room.x + room.w - half, aside), mix(right, room.x + room.w, aside)),
        };
        Self {
            center: (cx + room.w / 2.0 * lean.clamp(-1.0, 1.0), cy),
            from: 270.0 - 180.0 * (-lean).clamp(0.0, 1.0),
            to: -90.0 + 180.0 * lean.clamp(0.0, 1.0),
            inner,
            outer,
            wide,
            gap,
            disc: Rect::new(left, cy - half / wide, right - left, 2.0 * half / wide),
        }
    }

    pub fn disc(&self) -> Rect {
        self.disc
    }

    /// 고리가 차지하는 자리.
    pub fn area(&self) -> Rect {
        let ((x, y), w) = (self.center, self.outer * self.wide);
        Rect::new(x - w, y - self.outer, 2.0 * w, 2.0 * self.outer)
    }

    fn point(&self, radius: f32, angle: f32) -> (f32, f32) {
        let (sin, cos) = angle.to_radians().sin_cos();
        (self.center.0 + radius * self.wide * cos, self.center.1 - radius * sin)
    }

    fn slice(&self, index: usize) -> (f32, f32) {
        let each = (self.from - self.to) / PIECES as f32;
        (self.from - each * index as f32, self.from - each * (index + 1) as f32)
    }

    /// 버튼의 그림을 놓는 자리. 화면 낭독기에는 이 자리를 알린다.
    pub fn spot(&self, index: usize) -> Rect {
        let (a, b) = self.slice(index);
        let (x, y) = self.point(self.middle(), (a + b) / 2.0);
        let size = 2.0 * self.round();
        Rect::new(x - size / 2.0, y - size / 2.0, size, size)
    }

    /// 고리의 바깥에 따로 두는 둥근 버튼. 한쪽에 붙어 있으면 빈 쪽의 위에 있다.
    pub fn moon(&self, size: f32) -> Rect {
        let angle = mix(40.0, 140.0, (self.to + 90.0) / 180.0);
        let (sin, cos) = angle.to_radians().sin_cos();
        let away = self.outer + self.gap + size / 2.0;
        let (x, y) = (self.center.0 + (away + self.outer * (self.wide - 1.0)) * cos, self.center.1 - away * sin);
        Rect::new(x - size / 2.0, y - size / 2.0, size, size)
    }

    /// 점에 있는 버튼. 틈을 누르면 가까운 버튼이다.
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let (dx, dy) = ((x - self.center.0) / self.wide, self.center.1 - y);
        let radius = dx.hypot(dy);
        if !(self.inner..=self.outer + self.gap).contains(&radius) {
            return None;
        }
        let mut angle = dy.atan2(dx).to_degrees();
        if angle < self.to {
            angle += 360.0;
        }
        let each = (self.from - self.to) / PIECES as f32;
        let index = (self.from - angle) / each;
        // 옆면에 붙었을 때 옆면의 바로 바깥은 끝의 버튼이다.
        (-0.5..PIECES as f32 + 0.5).contains(&index).then(|| (index.max(0.0) as usize).min(PIECES - 1))
    }

    /// 마이크 버튼을 누른 것인지 여부.
    pub fn is_disc(&self, x: f32, y: f32) -> bool {
        let (dx, dy) = ((x - self.center.0) / self.wide, y - self.center.1);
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

    /// 띠의 가운데를 따라 갔다가 되돌아오는 선. `folded`가 1이면 처음과 마지막 버튼의 둘레만 남는다. 양 끝이 이어져 있으면 하나이고, 옆면에
    /// 붙어 끊겼으면 둘이다. `grown`은 중심에서 본 크기의 배율이다.
    pub fn band(&self, folded: f32, grown: f32) -> Vec<Vec<Step>> {
        let (half, each) = ((self.from - self.to) / 2.0, (self.from - self.to) / PIECES as f32);
        let kept = mix(half, (each / 2.0 + SPARE).min(half), folded);
        // 옆면에 붙었을 때 둥근 끝이 옆면을 넘지 않게 한다.
        let open = (360.0 - self.from + self.to) / 180.0;
        let end = (self.round() / self.middle()).asin().to_degrees() * open.clamp(0.0, 1.0);
        let (from, to) = (self.from - end, self.to + end);
        let radius = self.middle() * grown;
        if folded <= 0.0 {
            return vec![self.line(radius, from, to)];
        }
        if open <= 0.0 {
            return vec![self.line(radius, to + kept, to - kept)];
        }
        let kept = kept.max(end);
        vec![self.line(radius, from, self.from - kept), self.line(radius, self.to + kept, to)]
    }

    /// 누른 버튼이 차지하는 띠의 부분.
    pub fn part(&self, index: usize) -> Vec<Step> {
        let (a, b) = self.slice(index);
        let end = (self.round() / self.middle()).asin().to_degrees().min((a - b) / 2.0);
        self.line(self.middle(), a - end, b + end)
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
            (-radius * self.wide * sin * reach, -radius * cos * reach)
        };
        let ((ax, ay), (bx, by)) = (along(a), along(b));
        Step::Curve([x1 + ax, y1 + ay, x2 - bx, y2 - by, x2, y2])
    }
}

/// 마이크 버튼의 윤곽. 알약이나 원이다가 옆면에 붙으면 그쪽의 모서리만 `corner`로 둥근 반원이 된다.
pub fn bulb(rect: Rect, lean: f32, corner: f32) -> [Step; 9] {
    let aside = lean.abs().min(1.0);
    let round = rect.w.min(rect.h) / 2.0;
    let flat = (mix(round, corner.min(round), aside), mix(round, corner.min(round), aside));
    let full = (mix(round, (rect.w - corner).max(round), aside), mix(round, rect.h / 2.0, aside));
    let (left, right) = if lean < 0.0 { (flat, full) } else { (full, flat) };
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
        Fan::new(ROOM, lean, 110.0, 1.0, 5.0)
    }

    #[test]
    fn each_button_is_pressed_where_it_is_drawn() {
        for lean in [-1.0, -0.6, 0.0, 0.3, 1.0] {
            let fan = fan(lean);
            for index in 0..PIECES {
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
        for lean in [-1.0, 0.0, 1.0] {
            let fan = fan(lean);
            let round = fan.round() - 0.01;
            for step in [0.0, 0.5, 1.0].into_iter().flat_map(|folded| fan.band(folded, 1.0)).flatten() {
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
    fn a_single_hand_reaches_every_button() {
        for (lean, edge) in [(-1.0, ROOM.x), (1.0, ROOM.x + ROOM.w)] {
            for index in 0..PIECES {
                assert!((fan(lean).spot(index).center().0 - edge).abs() < 130.0);
            }
        }
    }
}
