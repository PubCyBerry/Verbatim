//! 앱과 음성 키보드의 시험이 함께 쓰는 화면의 크기. 앱에서는 쓰지 않으므로 빌드할 때 빠진다.

/// 화면이나 창 하나의 크기(dp).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub name: &'static str,
    pub width: f32,
    pub height: f32,
}

const fn size(name: &'static str, width: f32, height: f32) -> Size {
    Size { name, width, height }
}

/// 접는 휴대폰의 덮개와 펼친 화면, 휴대폰, 태블릿과, 그것을 가로로 들거나 둘로 나눈 것.
pub const SIZES: [Size; 20] = [
    size("덮개 화면, 좁은 것", 280.0, 653.0),
    size("덮개 화면", 344.0, 882.0),
    size("덮개 화면, 가로", 882.0, 344.0),
    size("휴대폰, 작은 것", 320.0, 640.0),
    size("휴대폰", 360.0, 780.0),
    size("휴대폰, 큰 것", 412.0, 915.0),
    size("휴대폰, 가로", 780.0, 360.0),
    size("휴대폰, 위아래로 나눔", 360.0, 380.0),
    size("펼친 화면", 673.0, 841.0),
    size("펼친 화면, 가로", 841.0, 673.0),
    size("펼친 화면, 반으로 나눔", 336.0, 841.0),
    size("8.8인치", 640.0, 1024.0),
    size("8.8인치, 가로", 1024.0, 640.0),
    size("8.8인치, 가로를 반으로 나눔", 512.0, 640.0),
    size("11인치", 800.0, 1280.0),
    size("11인치, 가로", 1280.0, 800.0),
    size("12.4인치", 824.0, 1318.0),
    size("12.4인치, 가로", 1318.0, 824.0),
    size("12.4인치, 가로를 반으로 나눔", 653.0, 824.0),
    size("가장 넓은 것", 1400.0, 876.0),
];

/// 목록에 없는 크기 하나. `seed`가 같으면 같은 크기이므로, 시험이 실패하면 씨앗을 적어 다시 해 볼 수 있다.
pub fn random(seed: u64) -> Size {
    // SplitMix64. 이어지는 씨앗에서도 값이 고르게 흩어진다.
    let mixed = |step: u64| {
        let mut value = seed.wrapping_add(step).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    };
    let between = |step: u64, from: u64, to: u64| (from + mixed(step << 32) % (to - from + 1)) as f32;
    size("무작위", between(1, 280, 1400), between(2, 340, 1400))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_always_makes_the_same_size_and_sizes_are_spread() {
        let made: Vec<Size> = (0..200).map(random).collect();
        assert_eq!(made, (0..200).map(random).collect::<Vec<_>>());
        assert!(
            made.iter().all(|size| (280.0..=1400.0).contains(&size.width) && (340.0..=1400.0).contains(&size.height))
        );
        // 휴대폰과 태블릿, 세로와 가로가 모두 나온다.
        for large in [false, true] {
            for wide in [false, true] {
                let same = |size: &&Size| {
                    (size.width.min(size.height) >= 600.0) == large && (size.width > size.height) == wide
                };
                assert!(made.iter().filter(same).count() >= 20, "{large} {wide}");
            }
        }
    }
}
