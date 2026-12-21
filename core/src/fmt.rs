//! 화면과 로그에 적는 값의 형식.

/// 파일 크기와 메모리. Hugging Face의 표기와 같게 10진 단위로 적는다.
pub fn bytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

/// 파라미터 수. B(10억) 또는 M(100만) 단위로 적는다.
pub fn params(params: u64) -> String {
    if params >= 1_000_000_000 {
        format!("{:.2}B", params as f64 / 1e9)
    } else {
        format!("{:.0}M", params as f64 / 1e6)
    }
}

pub fn seconds(ms: u64) -> String {
    format!("{:.1}초", secs(ms))
}

/// ms를 초로 바꾼다.
pub fn secs(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

/// 처리 시간을 음성 길이로 나눈 값. 1보다 작으면 실시간보다 빠르다. 음성이 없으면 0.
pub fn rtf(wall_ms: u64, audio_ms: u64) -> f64 {
    if audio_ms > 0 { wall_ms as f64 / audio_ms as f64 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_decimal_units() {
        assert_eq!(bytes(2_352_361_856), "2.35 GB");
        assert_eq!(bytes(108_664_384), "109 MB");
        assert_eq!(params(2_147_302_279), "2.15B");
        assert_eq!(params(99_259_800), "99M");
    }

    #[test]
    fn times_are_in_seconds() {
        assert_eq!(seconds(5432), "5.4초");
        assert_eq!(rtf(2700, 5400), 0.5);
        assert_eq!(rtf(100, 0), 0.0);
    }
}
