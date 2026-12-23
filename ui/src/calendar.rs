//! 이 기기의 시간대로 읽은 날짜와 시각.

use js_sys::Date;
use wasm_bindgen::JsValue;

const WEEKDAYS: [&str; 7] = ["일", "월", "화", "수", "목", "금", "토"];

fn date(epoch_ms: u64) -> Date {
    Date::new(&JsValue::from_f64(epoch_ms as f64))
}

pub fn now() -> u64 {
    Date::now() as u64
}

/// 1970년 1월 1일부터 센 날의 번호.
pub fn day(epoch_ms: u64) -> i64 {
    let offset_ms = date(epoch_ms).get_timezone_offset() * 60_000.0;
    ((epoch_ms as f64 - offset_ms) / 86_400_000.0).floor() as i64
}

/// 날의 번호가 `day`인 날의 요일.
pub fn weekday(day: i64) -> &'static str {
    // 1970년 1월 1일은 목요일이다.
    WEEKDAYS[(day + 4).rem_euclid(7) as usize]
}

/// 예: "21:40"
pub fn time(epoch_ms: u64) -> String {
    let date = date(epoch_ms);
    format!("{}:{:02}", date.get_hours(), date.get_minutes())
}

/// 예: "오늘", "어제", "12월 20일". 올해가 아니면 연도도 적는다.
pub fn day_name(epoch_ms: u64) -> String {
    let (date, today) = (date(epoch_ms), date(now()));
    match day(now()) - day(epoch_ms) {
        0 => "오늘".to_owned(),
        1 => "어제".to_owned(),
        _ => {
            let year = date.get_full_year();
            let year = if year == today.get_full_year() { String::new() } else { format!("{year}년 ") };
            format!("{year}{}월 {}일", date.get_month() + 1, date.get_date())
        }
    }
}
