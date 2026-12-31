//! 화면의 모양을 정하는 Windows의 설정과 시각.

use verbatim_screen::{Calendar, Local};
use windows::{
    Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::{
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime},
        },
        UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW},
    },
    core::{BOOL, HSTRING, Result},
};

/// 사용자가 Windows의 설정에서 고른 것.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Taste {
    pub dark: bool,
    /// "애니메이션 효과"를 껐는지 여부.
    pub reduced: bool,
    /// "텍스트 크기". 보통이 1이다.
    pub text: f32,
}

impl Taste {
    pub fn read() -> Self {
        let light = number(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme");
        let text = number(r"Software\Microsoft\Accessibility", "TextScaleFactor");
        let mut moves = BOOL::from(true);
        // SAFETY: 이 설정은 `BOOL` 하나를 적고, 적을 자리는 부르는 동안 살아 있다. 읽지 못하면 처음 값이 남는다.
        let _ = unsafe {
            let place = Some((&raw mut moves).cast());
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, place, Default::default())
        };
        Self {
            dark: light == Some(0),
            reduced: !moves.as_bool(),
            text: text.map_or(1.0, |percent| percent as f32 / 100.0).clamp(1.0, 2.25),
        }
    }
}

/// 이 사용자의 레지스트리에 있는 수. 없으면 `None`.
fn number(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: 형식을 DWORD로 제한했으므로 `value`의 크기만큼만 적는다.
    let read = unsafe {
        let place = Some((&raw mut value).cast());
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_DWORD, None, place, Some(&mut size))
    };
    read.is_ok().then_some(value)
}

/// Windows의 시간대를 따르는 달력.
pub struct WindowsCalendar;

/// 1601년부터 1970년까지의 시간(ms). Windows는 1601년부터 센다.
const EPOCH: u64 = 11_644_473_600_000;
const DAY: u64 = 86_400_000;

impl WindowsCalendar {
    /// 그 시각의 날짜와, 시간대를 더한 시각(epoch ms).
    fn read(epoch_ms: u64) -> Result<(SYSTEMTIME, u64)> {
        let ticks = (epoch_ms + EPOCH) * 10_000;
        let time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let (mut world, mut here, mut shifted) = Default::default();
        // SAFETY: 읽고 적을 자리는 모두 부르는 동안 살아 있다.
        unsafe {
            FileTimeToSystemTime(&time, &mut world)?;
            SystemTimeToTzSpecificLocalTime(None, &world, &mut here)?;
            SystemTimeToFileTime(&here, &mut shifted)?;
        }
        let ticks = u64::from(shifted.dwHighDateTime) << 32 | u64::from(shifted.dwLowDateTime);
        Ok((here, (ticks / 10_000).saturating_sub(EPOCH)))
    }
}

impl Calendar for WindowsCalendar {
    fn now(&self) -> u64 {
        let since = std::time::UNIX_EPOCH.elapsed();
        since.map_or(0, |since| since.as_millis() as u64)
    }

    fn local(&self, epoch_ms: u64) -> Local {
        let (time, shifted) = Self::read(epoch_ms).unwrap_or_default();
        Local {
            year: time.wYear.into(),
            month: time.wMonth.into(),
            day: time.wDay.into(),
            hour: time.wHour.into(),
            minute: time.wMinute.into(),
            days: (shifted / DAY) as i64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_starts_at_the_midnight_of_this_time_zone() {
        // 2026년 12월 23일부터 이틀 동안 한 시간마다. 시험하는 PC의 시간대가 무엇이든 맞아야 한다.
        let hours: Vec<Local> =
            (0..48).map(|hour| WindowsCalendar.local(1_798_000_000_000 + hour * 3_600_000)).collect();
        for pair in hours.windows(2) {
            assert_eq!(pair[0].day != pair[1].day, pair[0].days != pair[1].days, "{} h", pair[1].hour);
            assert_eq!(pair[0].days != pair[1].days, pair[1].hour < pair[0].hour);
        }
        assert_eq!((hours[0].year, hours[0].month), (2026, 12));
    }
}
