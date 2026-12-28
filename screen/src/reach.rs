//! 글을 고르며 손잡이를 글의 끝까지 끌었을 때 화면이 따라가는 빠르기.

/// 글이 보이는 부분의 끝에서 이만큼(dp) 안쪽부터 움직인다. 고른 줄이 끝에 닿은 때다.
const EDGE: f32 = 24.0;

/// 끝을 이만큼(dp) 지나면 더 빨라지지 않는다.
const BEYOND: f32 = 72.0;

/// 가장 빠른 빠르기(dp/s).
const FASTEST: f32 = 1_000.0;

/// 끝에 막 닿았을 때 빨라지는 정도. 1이면 지난 만큼 고르게 빨라지고, 작을수록 깊이 끌어야 빨라진다.
const SLOW: f32 = 0.25;

/// 이만큼(dp) 끌기 전에는 움직이지 않는다. 끝에 있는 손잡이를 잡기만 해도 글이 움직이지 않게 한다.
const PULLED: f32 = 8.0;

/// 손가락이 가리키는 줄이 `y`에 있을 때의 빠르기(px/s). 아래로 가면 양수다. `held`는 잡을 때 가리키던 줄의 자리이고, `seen`은 글이 보이는
/// 부분의 위와 아래다.
pub fn reach(y: f32, held: f32, seen: (f32, f32), density: f32) -> f32 {
    let speed = |past: f32, pulled: f32| {
        let deep = ((past / density + EDGE) / (EDGE + BEYOND)).clamp(0.0, 1.0);
        if pulled < PULLED * density { 0.0 } else { FASTEST * density * deep * (SLOW + (1.0 - SLOW) * deep) }
    };
    speed(y - seen.1, y - held) - speed(seen.0 - y, held - y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEN: (f32, f32) = (200.0, 1_400.0);

    #[test]
    fn it_runs_faster_near_the_ends_and_not_in_the_middle() {
        for density in [1.0, 2.625] {
            let at = |y| reach(y, 800.0, SEEN, density);
            assert_eq!((at(300.0), at(800.0), at(1_300.0)), (0.0, 0.0, 0.0));
            let down: Vec<_> = (0..40).map(|i| at(1_400.0 + (i as f32 * 4.0 - 24.0) * density)).collect();
            assert!(down[0] == 0.0 && down.windows(2).all(|pair| pair[0] <= pair[1]));
            // 손가락이 조금 움직인 것으로 빠르기가 크게 바뀌지 않는다.
            assert!(down.windows(2).all(|pair| pair[1] - pair[0] < 100.0 * density));
            assert_eq!(*down.last().unwrap(), FASTEST * density);
            // 위아래가 같다.
            assert_eq!(at(1_400.0 + 30.0), -at(200.0 - 30.0));
        }
    }

    #[test]
    fn a_handle_held_at_the_end_waits_until_it_is_pulled_there() {
        assert_eq!(reach(1_395.0, 1_395.0, SEEN, 1.0), 0.0);
        assert!(reach(1_404.0, 1_395.0, SEEN, 1.0) > 0.0);
        // 가운데로 끌면 끝에 있어도 움직이지 않는다.
        assert_eq!(reach(1_380.0, 1_395.0, SEEN, 1.0), 0.0);
    }
}
