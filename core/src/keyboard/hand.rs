//! 글자를 친 손을 알아낸다.
//!
//! 엄지 하나로 치면 반대쪽의 키까지 뻗어야 한다. 덜 뻗어 키의 가운데에서 제 손 쪽으로 벗어난 곳을 누르고, 엄지가 누워 닿은 자리가 커진다. 누를
//! 때마다 이 둘을 점수 하나에 더한다. 센서를 쓰지 않고, 누른 글자는 남기지 않는다.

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

    /// 사용자가 버튼을 끌거나 휴대폰을 돌려 `side`에 두었다.
    pub fn place(&mut self, side: Option<Side>) {
        *self = Self { hand: None, placed: Some(Placed { side, hand: None }) };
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

/// 한 번 누를 때마다 앞의 점수를 이만큼만 남긴다.
const KEEP: f32 = 0.8;
/// 점수가 이만큼 기울면 그 손으로 본다.
const SURE: f32 = 1.0;
/// 닿은 크기를 벗어난 거리와 견주는 무게.
const SIZE: f32 = 0.7;
/// 닿은 크기의 평균을 내는 횟수.
const USUAL: f32 = 20.0;
/// 판의 가운데에서 이만큼 안에 있는 키는 어느 손으로도 뻗지 않는다. 판의 폭의 반이 1이다.
const MIDDLE: f32 = 0.05;

/// 글자를 친 손. 점수는 왼손이면 작아지고 오른손이면 커진다.
#[derive(Clone, Debug, Default)]
pub struct Hands {
    score: f32,
    side: Option<Side>,
    /// 바로 앞에 누른 키의 자리.
    from: f32,
    /// 닿은 크기의 로그의 평균과 잰 횟수.
    usual: (f32, f32),
}

impl Hands {
    /// 글자 키를 눌렀다. `key`는 판에서 키가 있는 자리, `off`는 키 안에서 누른 자리이고 둘 다 왼쪽 끝이 -1, 오른쪽 끝이 1이다. `size`는 닿은
    /// 크기이고, 모르면 0이다.
    pub fn letter(&mut self, key: f32, off: f32, size: f32) {
        let larger = if size > 0.0 { self.compare(size.ln()) } else { 0.0 };
        let sign = off.clamp(-1.0, 1.0) + SIZE * (-key * larger * 2.0).clamp(-1.0, 1.0);
        // 같은 쪽의 키를 이어서 누르면 엄지가 건너가지 않아 어느 손인지 드러나지 않는다.
        let from = std::mem::replace(&mut self.from, key);
        if from * key >= 0.0 || key.abs() <= MIDDLE {
            return;
        }
        // 가까운 키는 어느 손으로 눌러도 비슷하므로, 그 손이 뻗어서 누른 키만 센다.
        self.score = self.score * KEEP + if sign * key < 0.0 { sign } else { 0.0 };
        if self.score.abs() >= SURE {
            self.side = Some(if self.score < 0.0 { Side::Left } else { Side::Right });
        }
    }

    /// 평소보다 얼마나 크게 닿았는지 견주고 평균에 넣는다.
    fn compare(&mut self, size: f32) -> f32 {
        let (mean, count) = self.usual;
        let larger = if count > 0.0 { size - mean } else { 0.0 };
        let count = (count + 1.0).min(USUAL);
        self.usual = (if count > 1.0 { mean + larger / count } else { size }, count);
        larger
    }

    /// 지금의 점수. 누른 글자는 들어 있지 않다.
    pub fn score(&self) -> f32 {
        self.score
    }

    /// `side`로 쓰는 것으로 보고 처음부터 다시 센다.
    pub fn recall(&mut self, side: Option<Side>) {
        (self.score, self.side) = (0.0, side);
    }

    /// 마지막으로 알아낸 손.
    pub fn side(&self) -> Option<Side> {
        self.side
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 왼쪽과 오른쪽 키를 번갈아 누르고, 몇 번째에 손을 알아냈는지 돌려준다. `press`는 키의 자리를 받아 벗어난 자리와 닿은 크기를 준다.
    fn found(hands: &mut Hands, taps: usize, side: Side, press: impl Fn(usize, f32) -> (f32, f32)) -> Option<usize> {
        (1..=taps).find(|&i| {
            let key = if i % 2 == 0 { 0.6 } else { -0.5 };
            let (off, size) = press(i, key);
            hands.letter(key, off, size);
            hands.side() == Some(side)
        })
    }

    /// 한 손으로 누르는 모양. 먼 키일수록 제 손 쪽을 누르고 크게 닿는다.
    fn reach(side: f32) -> impl Fn(usize, f32) -> (f32, f32) {
        move |_, key| if key * side < 0.0 { (0.4 * side, 11.0) } else { (0.1 * side, 7.0) }
    }

    #[test]
    fn a_reaching_thumb_is_found_within_two_words() {
        for (sign, side) in [(-1.0, Side::Left), (1.0, Side::Right)] {
            let at = found(&mut Hands::default(), 20, side, reach(sign));
            assert!(at.is_some_and(|at| at <= 8), "{side:?} {at:?}");
        }
    }

    #[test]
    fn it_follows_when_the_hand_changes_and_keeps_it_otherwise() {
        let mut hands = Hands::default();
        found(&mut hands, 20, Side::Left, reach(-1.0)).unwrap();
        let at = found(&mut hands, 20, Side::Right, reach(1.0));
        assert!(at.is_some_and(|at| at <= 10), "{at:?}");
        // 어느 손인지 드러나지 않으면 마지막 손을 지킨다.
        for i in 0..40 {
            hands.letter(if i % 2 == 0 { -0.5 } else { 0.6 }, 0.0, 8.0);
        }
        assert_eq!(hands.side(), Some(Side::Right));
        hands.recall(Some(Side::Left));
        assert_eq!((hands.side(), hands.score()), (Some(Side::Left), 0.0));
    }

    #[test]
    fn two_thumbs_do_not_look_like_one() {
        // 저마다 제 쪽의 키를 누르므로 벗어난 쪽이 고르지 않고, 먼 키라고 크게 닿지 않는다.
        let both = |i: usize, _: f32| ([0.3, 0.2, -0.3, -0.2, 0.1, -0.1][i / 2 % 6], [7.0, 8.0, 6.5][i % 3]);
        let mut hands = Hands::default();
        assert_eq!(found(&mut hands, 450, Side::Left, both), None);
        assert_eq!(hands.side(), None);
    }

    #[test]
    fn a_screen_that_does_not_tell_the_size_still_works() {
        for size in [0.0, 1.0] {
            let at = found(&mut Hands::default(), 20, Side::Right, |i, key| (reach(1.0)(i, key).0, size));
            assert!(at.is_some_and(|at| at <= 16), "{size} {at:?}");
        }
    }

    #[test]
    fn keys_on_one_side_tell_nothing() {
        // "ㅋㅋㅋ"처럼 가까운 키만 이어서 누르며 바깥쪽으로 벗어난다.
        for (key, off) in [(-0.5, 0.6), (0.5, -0.6)] {
            let mut hands = Hands::default();
            for _ in 0..50 {
                hands.letter(key, off, 9.0);
            }
            assert_eq!((hands.side(), hands.score()), (None, 0.0));
        }
    }

    #[test]
    fn a_key_in_the_middle_tells_nothing() {
        let mut hands = Hands::default();
        for _ in 0..50 {
            hands.letter(0.001, -0.9, 9.0);
        }
        assert_eq!((hands.side(), hands.score()), (None, 0.0));
    }
}
