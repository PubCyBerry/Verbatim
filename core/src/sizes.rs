//! 앱과 음성 키보드의 시험이 함께 쓰는 화면의 크기. 앱에서는 쓰지 않으므로 빌드할 때 빠진다.

use std::hash::{DefaultHasher, Hash, Hasher};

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

/// 휴대폰, 접는 휴대폰, 태블릿 17종의 화면(px)과 처음의 dpi.
pub const DEVICES: [(f32, f32, f32); 17] = [
    (1080.0, 2340.0, 480.0),
    (1440.0, 3120.0, 640.0),
    (1080.0, 2400.0, 420.0),
    (1080.0, 2400.0, 440.0),
    (720.0, 1600.0, 320.0),
    (1344.0, 2992.0, 480.0),
    (1812.0, 2176.0, 420.0),
    (1856.0, 2160.0, 420.0),
    (904.0, 2316.0, 420.0),
    (968.0, 2376.0, 420.0),
    (1840.0, 2208.0, 420.0),
    (1968.0, 2184.0, 420.0),
    (1752.0, 2800.0, 340.0),
    (1848.0, 2960.0, 340.0),
    (1600.0, 2560.0, 340.0),
    (1600.0, 2560.0, 320.0),
    (1200.0, 1920.0, 240.0),
];

/// 설정에서 화면의 크기를 처음의 `percent`%로 바꾼 기기에서 1 dp의 px. 딱 떨어지지 않는 수가 되어, 셈한 자리의 끝자리가 어긋난다.
pub fn density(dpi: f32, percent: u32) -> f32 {
    (dpi * percent as f32 / 100.0).trunc() / 160.0
}

/// 240에서 640 dpi 사이의 아무 배율. `seed`가 같으면 같은 배율이다.
pub fn any_density(seed: impl Hash) -> f32 {
    let mut hasher = DefaultHasher::new();
    seed.hash(&mut hasher);
    (240 + hasher.finish() % 401) as f32 / 160.0
}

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
