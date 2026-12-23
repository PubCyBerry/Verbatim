//! 샘플 조각의 크기. dB 값은 full scale(1.0) 기준이다.

/// 이보다 작은 값은 모두 이 값으로 적는다.
pub const FLOOR_DB: f32 = -90.0;

pub fn peak(pcm: &[f32]) -> f32 {
    pcm.iter().fold(0.0, |peak, v| peak.max(v.abs()))
}

pub fn to_db(amplitude: f32) -> f32 {
    if amplitude <= 0.0 { FLOOR_DB } else { (20.0 * amplitude.log10()).max(FLOOR_DB) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_is_the_largest_sample_in_db() {
        assert!((to_db(1.0)).abs() < 1e-4);
        assert!((to_db(0.1) + 20.0).abs() < 1e-3);
        assert_eq!(to_db(0.0), FLOOR_DB);
        assert_eq!(peak(&[0.1, -0.5, 0.3]), 0.5);
    }
}
