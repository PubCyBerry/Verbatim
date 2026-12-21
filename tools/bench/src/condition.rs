//! 측정 앞뒤의 기기 상태.

use std::fmt::{self, Display};

use crate::{field, number};

/// 이 상태를 읽는 기기의 명령.
pub const COMMAND: &str = "dumpsys thermalservice; dumpsys battery";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Condition {
    /// 표면, 배터리, 프로세서의 온도(도). 기기가 알려 주지 않으면 `None`.
    pub skin: Option<f64>,
    battery: Option<f64>,
    processor: Option<f64>,
    /// 시스템이 정한 발열 단계. 0이면 제한이 없다.
    pub thermal: u32,
    /// 배터리 잔량(%).
    pub level: u32,
    pub plugged: bool,
}

impl Condition {
    /// [`COMMAND`]의 출력에서 읽는다. 기기와 연결이 끊겨 출력이 없으면 `None`.
    pub fn from_dumpsys(text: &str) -> Option<Self> {
        let value = |name: &str| text.lines().find_map(|line| line.trim().strip_prefix(name)).map(str::trim);
        // 저장된 값과 지금 값이 함께 나온다.
        let current = text.split("Current temperatures from HAL").nth(1).unwrap_or_default();
        let current = current.split("Current cooling").next().unwrap_or_default();
        let temperature = |name| {
            let line = current.lines().find(|line| line.contains(&format!("mName={name},")))?;
            line.split("mValue=").nth(1)?.split(',').next()?.parse().ok()
        };
        Some(Self {
            skin: temperature("SKIN"),
            battery: temperature("BAT"),
            processor: temperature("AP"),
            thermal: value("Thermal Status:").and_then(|v| v.parse().ok()).unwrap_or_default(),
            level: value("level:")?.parse().ok()?,
            plugged: ["AC", "USB", "Wireless"].iter().any(|name| value(&format!("{name} powered:")) == Some("true")),
        })
    }

    /// [`Display`]로 적은 줄에서 읽는다.
    pub fn parse(line: &str) -> Self {
        Self {
            skin: number(line, "SKIN"),
            battery: number(line, "BAT"),
            processor: number(line, "AP"),
            thermal: number(line, "status").unwrap_or_default() as u32,
            level: number(line, "level").unwrap_or_default() as u32,
            plugged: field(line, "plugged") == Some("1"),
        }
    }
}

impl Display for Condition {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "status={}", self.thermal)?;
        for (name, value) in [("AP", self.processor), ("BAT", self.battery), ("SKIN", self.skin)] {
            if let Some(value) = value {
                write!(f, " {name}={value:.1}")?;
            }
        }
        write!(f, " level={} plugged={}", self.level, u8::from(self.plugged))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = "\
Thermal Status: 1
Cached temperatures:
	Temperature{mValue=11.1, mType=3, mName=SKIN, mStatus=0}
Current temperatures from HAL:
	Temperature{mValue=37.6, mType=0, mName=AP, mStatus=0}
	Temperature{mValue=36.7, mType=2, mName=BAT, mStatus=0}
	Temperature{mValue=36.4, mType=3, mName=SKIN, mStatus=0}
Current cooling devices from HAL:
	CoolingDevice{mValue=0, mType=2, mName=SKIN, }
Current Battery Service state:
  AC powered: false
  USB powered: true
  Wireless powered: false
  level: 68
  scale: 100
";

    #[test]
    fn the_current_state_is_read_from_dumpsys() {
        let condition = Condition::from_dumpsys(DUMP).unwrap();
        assert_eq!(condition.to_string(), "status=1 AP=37.6 BAT=36.7 SKIN=36.4 level=68 plugged=1");
        assert_eq!(Condition::parse(&condition.to_string()), condition);
        assert_eq!(Condition::from_dumpsys(""), None);
    }
}
