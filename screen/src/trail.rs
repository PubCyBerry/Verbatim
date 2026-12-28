//! 끄는 손잡이가 손가락을 그대로 따라오는지, 글자에 맞춰 서는지 가린다.
//!
//! AOSP의 손잡이는 고른 글자의 자리에 서고, One UI의 손잡이는 손가락과 같은 거리를 지키며 움직인다. 어느 쪽인지 알리는 API가 없어 끄는 동안의
//! 자리로 가린다. 세로로만 잰다. One UI는 잡은 손잡이를 크게 그리므로 가로의 거리는 잡은 뒤에 달라진다.

/// 손잡이의 창이 늦게 움직이는 것을 몇 번의 움직임까지 볼지 정한다.
const LATE: usize = 6;

#[derive(Clone, Copy, Debug)]
pub struct Trail {
    from: f32,
    /// 잡을 때의 손가락에서 손잡이까지의 거리.
    apart: f32,
    /// 최근에 손가락이 있던 자리. 가까운 것이 앞에 있다.
    recent: [f32; LATE],
    /// 손잡이가 몇 번 앞의 손가락에서 같은 거리에 있었는지. 늦는 정도가 늘 같으므로 따로 세야 우연히 맞은 것과 구별된다.
    with: [u32; LATE],
    seen: u32,
}

impl Trail {
    /// 자리는 모두 화면의 맨 위에서 잰 세로의 자리다.
    pub fn new(finger: f32, handle: f32) -> Self {
        Self { from: finger, apart: handle - finger, recent: [finger; LATE], with: [0; LATE], seen: 0 }
    }

    /// 손가락이 `finger`로 움직였고, 손잡이는 아직 `handle`에 있다.
    pub fn saw(&mut self, finger: f32, handle: f32) {
        /// 이만큼(px) 끌기 전에는 두 손잡이가 모두 제자리에 있어 가릴 수 없다.
        const MOVED: f32 = 16.0;
        /// 자리를 정수로 반올림한 만큼의 차이(px).
        const SAME: f32 = 2.0;
        /// 이만큼 셀 때마다 반으로 줄인다. 우연히 이어서 맞은 것이 오래 남지 않는다.
        const MANY: u32 = 16;
        // 늦게 움직이는 손잡이가 아직 제자리에 있을 수 있는 동안에는 세지 않는다.
        if self.recent.iter().all(|at| (at - self.from).abs() >= MOVED) {
            if self.seen >= MANY {
                self.seen /= 2;
                self.with.iter_mut().for_each(|with| *with /= 2);
            }
            self.seen += 1;
            for (with, at) in self.with.iter_mut().zip(self.recent) {
                *with += u32::from((handle - at - self.apart).abs() <= SAME);
            }
        }
        self.recent.rotate_right(1);
        self.recent[0] = finger;
    }

    /// 손잡이가 손가락을 따라오지 않고 글자에 맞춰 서는지 여부. 아직 모르면 `false`다.
    pub fn stands(&self) -> bool {
        /// 이만큼 보기 전에는 모르는 것으로 한다.
        const ENOUGH: u32 = 3;
        let (with, seen) = self.counts();
        seen >= ENOUGH && with * 3 < seen
    }

    /// 최근에 손잡이가 손가락을 따라왔던 횟수와 본 횟수.
    pub fn counts(&self) -> (u32, u32) {
        (self.with.into_iter().max().unwrap_or(0), self.seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 손가락이 `path`를 지나는 동안의 판단. 손잡이는 `late`번 늦게 `handle`이 정하는 자리로 간다.
    fn drag(path: &[f32], late: usize, handle: impl Fn(f32) -> f32) -> Trail {
        let mut trail = Trail::new(path[0], handle(path[0]));
        for i in 1..path.len() {
            trail.saw(path[i], handle(path[(i - 1).saturating_sub(late)]));
        }
        trail
    }

    fn line(from: f32, to: f32, steps: usize) -> Vec<f32> {
        (0..=steps).map(|i| from + (to - from) * i as f32 / steps as f32).collect()
    }

    /// 끝에 둔 손가락의 떨림.
    fn shake(at: f32) -> impl Iterator<Item = f32> {
        (0..40).map(move |i| at + (i * 7 % 3) as f32)
    }

    #[test]
    fn a_handle_that_keeps_its_distance_never_stands() {
        for (from, to) in [(843.0, 2_163.0), (1_150.0, 325.0), (2_000.0, 2_163.0)] {
            for steps in [1, 2, 3, 10, 60, 400] {
                for late in 0..=4 {
                    let path: Vec<_> = line(from, to, steps).into_iter().chain(shake(to)).collect();
                    for end in 1..=path.len() {
                        let trail = drag(&path[..end], late, |y| (y - 29.0).round());
                        assert!(!trail.stands(), "{from} {steps} {late} {end} {trail:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_handle_at_a_letter_stands_soon_after_it_reaches_the_end() {
        for tall in [84.0, 48.0] {
            for steps in [1, 3, 10, 25, 60, 150, 400] {
                for start in 0..20 {
                    let path = line(843.0 + start as f32 * 7.0, 2_163.0, steps);
                    let snap = |y: f32, by: f32| ((y - 74.0 + by) / tall).floor() * tall + 42.0 - by;
                    let mut trail = drag(&path, 0, |y| snap(y, 0.0));
                    // 끝에서는 글이 움직이고, 손잡이는 고른 줄과 함께 움직인다.
                    for (i, y) in shake(2_163.0).enumerate() {
                        trail.saw(y, snap(y, i as f32 * 7.0));
                    }
                    assert!(trail.stands(), "{tall} {steps} {start} {trail:?}");
                }
            }
        }
    }

    #[test]
    fn moving_along_a_line_tells_nothing() {
        // 같은 줄에서 옆으로 끌면 세로로는 두 손잡이가 모두 제자리에 있다.
        let mut path: Vec<_> = (0..200).map(|i| 843.0 + (i % 5) as f32).collect();
        let snap = |y: f32| ((y - 74.0) / 84.0).floor() * 84.0 + 42.0;
        assert_eq!(drag(&path, 0, snap).counts(), (0, 0));
        path.extend(line(847.0, 2_163.0, 60));
        assert!(drag(&path, 0, snap).stands());
        assert!(!drag(&path, 1, |y| y - 29.0).stands());
    }
}
