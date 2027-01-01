//! 한 손으로 치고 있는지와 그 손을 알아낸다.
//!
//! 엄지 하나로 치면 자판의 먼 키로 건너갈 때 가까운 키보다 뚜렷하게 오래 걸린다. 두 엄지로 치면 먼 키는 다른 엄지가 누르므로 차이가 없다.
//! 어느 손인지는 넓어서 어디를 눌러도 되는 띄어쓰기 키의 어느 쪽을 누르는지로 안다. 센서를 쓰지 않고, 누른 글자는 남기지 않는다.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::keys::Side;

/// 사용자가 끌어다 둔 버튼의 자리.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    /// 버튼을 둔 쪽. 가운데면 `None`이다.
    pub side: Option<Side>,
    /// 그때 쓰던 손. 끈 뒤에 처음 알아낸 손이고, 아직 모르면 `None`이다.
    hand: Option<Side>,
}

/// 버튼을 둘 쪽을 정하는 것. 키보드를 닫아도 남는다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seat {
    /// 알아낸 손.
    hand: Option<Side>,
    /// 끌어다 둔 자리. 쓰는 손이 바뀌면 없어진다.
    placed: Option<Placed>,
}

impl Seat {
    pub fn hand(self) -> Option<Side> {
        self.hand
    }

    pub fn placed(self) -> Option<Placed> {
        self.placed
    }

    /// 사용자가 버튼을 끌어 `side`에 두었다.
    pub fn place(&mut self, side: Option<Side>) {
        *self = Self { hand: None, placed: Some(Placed { side, hand: None }) };
    }

    /// 사용자가 휴대폰을 돌려 `side`의 손으로 쓴다고 알렸다. 누르는 모양으로 다른 손을 알아낼 때까지 그대로 둔다.
    pub fn tell(&mut self, side: Side) {
        *self = Self { hand: Some(side), placed: Some(Placed { side: Some(side), hand: Some(side) }) };
    }

    /// 끌어다 둔 자리를 버린다.
    pub fn forget_place(&mut self) {
        self.placed = None;
    }

    /// `found`가 지금 쓰는 손이면 버튼을 둘 곳. 끌어다 둔 자리는 다른 손으로 바뀐 것이 분명할 때만 버린다. 두 손이거나 모르면 그대로 둔다.
    pub fn follow(self, found: Option<Side>) -> Self {
        match (self.placed, found) {
            (None, _) => Self { hand: found, placed: None },
            (Some(placed), Some(hand)) if placed.hand.is_none() => {
                Self { hand: found, placed: Some(Placed { hand: Some(hand), ..placed }) }
            }
            (Some(placed), Some(_)) if placed.hand != found => Self { hand: found, placed: None },
            _ => self,
        }
    }
}

/// 판단에 쓰는 최근의 횟수.
const RECENT: usize = 8;
/// 이만큼 모이기 전에는 판단하지 않는다.
const ENOUGH: usize = 4;
/// 이보다 오래 걸렸으면 생각하느라 쉰 것이다(ms).
const REST: u64 = 900;
/// 가까운 키와 먼 키의 거리. 판의 폭이 1이다.
const NEAR: f32 = 0.25;
const FAR: f32 = 0.4;
/// 같은 키를 거듭 누른 것으로 보는 거리.
const SAME: f32 = 0.03;
/// 먼 키가 가까운 키보다 이만큼 오래 걸리면 한 손이고, 이보다 덜 걸리면 두 손이다. 그 사이에서는 앞의 판단을 지킨다.
const ONE: f32 = 1.2;
const TWO: f32 = 1.05;
/// 띄어쓰기 키의 가운데에서 이만큼 벗어나야 그쪽 손으로 본다. 키의 폭의 반이 1이다.
const OFF: f32 = 0.12;

/// 최근에 누른 자리와 걸린 시간.
#[derive(Clone, Debug, Default)]
pub struct Hands {
    near: VecDeque<f32>,
    far: VecDeque<f32>,
    spaces: VecDeque<f32>,
    last: Option<(f32, u64)>,
    single: bool,
    /// 앞서 알아낸 손. 모자라서 판단하지 못하는 동안 쓴다.
    known: Option<Side>,
}

fn push(values: &mut VecDeque<f32>, value: f32) {
    if values.len() == RECENT {
        values.pop_front();
    }
    values.push_back(value);
}

/// 가운데 값. 어쩌다 늦게 누른 것에 흔들리지 않는다.
fn middle(values: &VecDeque<f32>) -> Option<f32> {
    let mut sorted: Vec<f32> = values.iter().copied().collect();
    sorted.sort_by(f32::total_cmp);
    (sorted.len() >= ENOUGH).then(|| sorted[sorted.len() / 2])
}

impl Hands {
    /// 글자 키를 눌렀다. `x`는 판에서의 자리(0~1)다.
    pub fn letter(&mut self, x: f32, now: u64) {
        if let Some((from, since)) = self.last.replace((x, now)) {
            let (away, took) = ((x - from).abs(), now.saturating_sub(since));
            if took <= REST {
                if (SAME..NEAR).contains(&away) {
                    push(&mut self.near, took as f32);
                } else if away >= FAR {
                    push(&mut self.far, took as f32);
                }
            }
        }
        if let (Some(near), Some(far)) = (middle(&self.near), middle(&self.far)) {
            self.single = far > near * if self.single { TWO } else { ONE };
        }
    }

    /// 띄어쓰기를 눌렀다. `at`은 키의 왼쪽 끝이 -1, 오른쪽 끝이 1이다.
    pub fn space(&mut self, at: f32) {
        push(&mut self.spaces, at);
        // 띄어쓰기는 다른 줄에 있어 그 앞뒤의 시간은 견주지 않는다.
        self.last = None;
    }

    /// 다른 키를 눌러 이어 친 것이 끊겼다.
    pub fn pause(&mut self) {
        self.last = None;
    }

    /// 판단에 쓴 값. 가까운 키와 먼 키의 시간(ms), 띄어쓰기를 누른 자리다. 누른 글자는 들어 있지 않다.
    pub fn measures(&self) -> [Option<f32>; 3] {
        [middle(&self.near), middle(&self.far), middle(&self.spaces)]
    }

    /// 앞서 알아낸 손에서 시작한다.
    pub fn recall(&mut self, side: Option<Side>) {
        *self = Self { known: side, ..Self::default() };
    }

    /// 한 손으로 치고 있으면 그 손. 두 손이거나 확실하지 않으면 `None`이다.
    pub fn side(&self) -> Option<Side> {
        if [&self.near, &self.far, &self.spaces].iter().any(|values| values.len() < ENOUGH) {
            return self.known;
        }
        let at = middle(&self.spaces).filter(|_| self.single)?;
        match at {
            at if at > OFF => Some(Side::Right),
            at if at < -OFF => Some(Side::Left),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 글자를 `far`와 `near`의 간격으로 치고 낱말마다 띄어쓰기의 `at`을 누른다.
    fn type_words(hands: &mut Hands, words: u64, near: u64, far: u64, at: f32) {
        let mut now = 0;
        for _ in 0..words {
            for (x, took) in [(0.1, 300), (0.25, near), (0.85, far), (0.7, near), (0.15, far)] {
                now += took;
                hands.letter(x, now);
            }
            now += 250;
            hands.space(at);
        }
    }

    #[test]
    fn a_single_thumb_is_slow_to_cross_the_board() {
        for (at, side) in [(0.4, Some(Side::Right)), (-0.4, Some(Side::Left)), (0.0, None)] {
            let mut hands = Hands::default();
            type_words(&mut hands, 8, 200, 300, at);
            assert_eq!(hands.side(), side);
        }
    }

    #[test]
    fn two_thumbs_are_not_taken_for_one() {
        // 두 엄지로 치며 띄어쓰기는 늘 오른손 엄지로 누른다.
        for far in [140, 180, 210] {
            let mut hands = Hands::default();
            type_words(&mut hands, 8, 190, far, 0.5);
            assert_eq!(hands.side(), None, "{far}");
        }
    }

    #[test]
    fn it_follows_when_the_grip_changes() {
        let mut hands = Hands::default();
        type_words(&mut hands, 8, 200, 300, 0.4);
        type_words(&mut hands, 8, 200, 300, -0.4);
        assert_eq!(hands.side(), Some(Side::Left));
        type_words(&mut hands, 8, 200, 170, -0.4);
        assert_eq!(hands.side(), None);
    }

    #[test]
    fn a_few_taps_and_long_rests_decide_nothing() {
        let mut hands = Hands::default();
        type_words(&mut hands, 2, 200, 300, 0.4);
        assert_eq!(hands.side(), None);
        let mut hands = Hands::default();
        type_words(&mut hands, 8, 200, 1500, 0.4);
        assert_eq!(hands.side(), None);
    }
}
