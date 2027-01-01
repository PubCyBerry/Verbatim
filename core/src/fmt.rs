//! 화면과 로그에 적는 값의 형식.

use crate::say::common;

/// 파일 크기와 메모리. Hugging Face의 표기와 같게 10진 단위로 적는다.
pub fn bytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

/// 받는 속도. 느려도 0으로 보이지 않게 1 MB/초보다 느리면 KB로 적는다.
pub fn transfer_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec < 1_000_000 {
        common::each_second(&format!("{} KB", bytes_per_sec.div_ceil(1000)))
    } else {
        common::each_second(&bytes(bytes_per_sec))
    }
}

/// 다 받을 때까지 남은 시간. 어림한 값이므로 분까지만 적는다.
pub fn time_left(seconds: u64) -> String {
    match seconds.div_ceil(60) {
        0 | 1 => common::ends_soon().to_owned(),
        minutes => common::time_left(&duration(minutes * 60_000)),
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
    common::decimal_seconds(secs(ms))
}

/// 사람이 읽는 시간의 길이. 1분이 넘으면 초를, 1시간이 넘으면 분을 함께 적는다. 같은 길이를 [`clock`]으로도 적으므로 둘 다 남는 것을 버린다.
pub fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => common::seconds(seconds),
        (0, minutes, 0) => common::minutes(minutes),
        (0, minutes, seconds) => common::minutes_seconds(minutes, seconds),
        (hours, 0, _) => common::hours(hours),
        (hours, minutes, _) => common::hours_minutes(hours, minutes),
    }
}

/// 시계처럼 적은 시간의 길이. 예: "0:24", "1:02:03"
pub fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

/// 세 자리마다 쉼표를 넣은 수.
pub fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// ms를 초로 바꾼다.
pub fn secs(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

/// RTFx. 음성 길이를 처리 시간으로 나눈 값으로, 클수록 빠르다. 처리한 것이 없으면 0.
pub fn rtfx(audio_ms: u64, wall_ms: u64) -> f64 {
    if wall_ms == 0 { 0.0 } else { audio_ms as f64 / wall_ms as f64 }
}

/// 화면에 보여 주는 RTFx. 10보다 작으면 소수 첫째 자리, 1보다 작으면 둘째 자리까지 적는다. 전사한 것이 없으면 0이다.
pub fn speed(audio_ms: u64, wall_ms: u64) -> String {
    let rtfx = rtfx(audio_ms, wall_ms);
    if rtfx == 0.0 {
        return "0".to_owned();
    }
    let digits = if rtfx < 0.995 { 2 } else { usize::from(rtfx < 9.95) };
    format!("{rtfx:.digits$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_decimal_units() {
        assert_eq!(bytes(2_352_361_856), "2.35 GB");
        assert_eq!(bytes(108_664_384), "109 MB");
        let speeds = [1, 120_400, 999_001, 1_400_000, 12_345_678].map(transfer_speed);
        assert_eq!(speeds, ["1 KB/초", "121 KB/초", "1000 KB/초", "1 MB/초", "12 MB/초"]);
        let left = [0, 60, 61, 300, 3600, 3900, 7201].map(time_left);
        let expected = [
            "1분 안에 끝남",
            "1분 안에 끝남",
            "2분 남음",
            "5분 남음",
            "1시간 남음",
            "1시간 5분 남음",
            "2시간 1분 남음",
        ];
        assert_eq!(left, expected);
        assert_eq!(params(2_147_302_279), "2.15B");
        assert_eq!(params(99_259_800), "99M");
    }

    #[test]
    fn lengths_of_time_are_written_for_people() {
        let written = [400, 4_400, 60_000, 72_000, 3_600_000, 3_780_000].map(duration);
        assert_eq!(written, ["0초", "4초", "1분", "1분 12초", "1시간", "1시간 3분"]);
        assert_eq!([24_900, 3_723_000].map(clock), ["0:24", "1:02:03"]);
        assert_eq!([0, 999, 1_000, 11_240, 1_234_567].map(count), ["0", "999", "1,000", "11,240", "1,234,567"]);
    }

    /// 한 화면에서 같은 길이를 두 모양으로 적는다.
    #[test]
    fn both_ways_to_write_a_length_agree() {
        for ms in [0, 499, 500, 999, 4_500, 4_999, 5_000, 59_999] {
            let seconds = ms / 1000;
            assert_eq!((duration(ms), clock(ms)), (format!("{seconds}초"), format!("0:{seconds:02}")));
        }
        assert_eq!((duration(119_999), clock(119_999)), ("1분 59초".to_owned(), "1:59".to_owned()));
        assert_eq!((duration(3_599_999), clock(3_599_999)), ("59분 59초".to_owned(), "59:59".to_owned()));
    }

    #[test]
    fn lengths_of_time_follow_the_language() {
        use crate::say::{Locale, within};
        let lengths = [4_400, 60_000, 72_000, 3_600_000, 3_780_000];
        let written = |locale| within(locale, || lengths.map(duration));
        assert_eq!(written(Locale::English), ["4 s", "1 min", "1 min 12 s", "1 h", "1 h 3 min"]);
        assert_eq!(written(Locale::Japanese), ["4秒", "1分", "1分12秒", "1時間", "1時間3分"]);
        assert_eq!(written(Locale::Chinese), ["4秒", "1分钟", "1分12秒", "1小时", "1小时3分"]);
        within(Locale::English, || {
            assert_eq!([transfer_speed(120_400), transfer_speed(12_345_678)], ["121 KB/s", "12 MB/s"]);
            assert_eq!(seconds(5432), "5.4 s");
        });
    }

    #[test]
    fn times_are_in_seconds() {
        assert_eq!(seconds(5432), "5.4초");
        assert_eq!(rtfx(5400, 2700), 2.0);
        assert_eq!(rtfx(100, 0), 0.0);
        assert_eq!([speed(5400, 2700), speed(21_500, 2161), speed(21_500, 560)], ["2.0", "9.9", "38"]);
        assert_eq!([speed(2400, 17_143), speed(100, 2500), speed(996, 1000)], ["0.14", "0.04", "1.0"]);
        assert_eq!(speed(0, 0), "0");
    }
}
