//! 성능 측정에서 배터리로 잰 전력을 계산한다.

/// 한 시점의 배터리 상태.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerSample {
    /// 읽은 시각. 기기가 켜진 때부터 센 ms.
    pub time_ms: i64,
    /// 배터리 전류(µA). 방전일 때의 부호는 기기마다 다르다.
    pub micro_amps: i32,
    /// 시스템이 마지막으로 알린 배터리 전압(mV). 전류보다 드물게 바뀐다.
    pub milli_volts: i32,
    /// 배터리에 남은 전하량(µAh)
    pub micro_amp_hours: i32,
}

/// `from_ms`부터 `to_ms`까지 읽은 값의 평균 전력(mW). 그 사이에 읽은 값이 없으면 0.
pub fn mean_milli_watts(samples: &[PowerSample], from_ms: i64, to_ms: i64) -> f64 {
    let watts: Vec<f64> = samples
        .iter()
        .filter(|s| (from_ms..=to_ms).contains(&s.time_ms))
        .map(|s| f64::from(s.micro_amps).abs() / 1000.0 * f64::from(s.milli_volts) / 1000.0)
        .collect();
    if watts.is_empty() { 0.0 } else { watts.iter().sum::<f64>() / watts.len() as f64 }
}

/// 값이 앞의 것과 달라진 지점과 마지막 지점만 남긴다. 시각만 다른 값이 대부분이라 기록할 양이 크게 준다.
pub fn changes(samples: &[PowerSample]) -> Vec<PowerSample> {
    let values = |s: &PowerSample| (s.micro_amps, s.milli_volts, s.micro_amp_hours);
    let mut kept: Vec<PowerSample> = Vec::new();
    for (i, sample) in samples.iter().enumerate() {
        if i == 0 || i == samples.len() - 1 || values(&samples[i - 1]) != values(sample) {
            kept.push(*sample);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(time_ms: i64, micro_amps: i32, milli_volts: i32) -> PowerSample {
        PowerSample { time_ms, micro_amps, milli_volts, micro_amp_hours: 9 }
    }

    #[test]
    fn mean_power_is_current_times_voltage() {
        // 1 A x 4.0 V = 4000 mW, 2 A x 3.8 V = 7600 mW
        let samples = [sample(0, -1_000_000, 4000), sample(100, -2_000_000, 3800)];
        assert!((mean_milli_watts(&samples, 0, 100) - 5800.0).abs() < 0.5);
    }

    #[test]
    fn only_samples_inside_the_window_count() {
        let samples = [sample(0, -500_000, 4000), sample(100, -1_000_000, 4000), sample(200, -3_000_000, 4000)];
        assert!((mean_milli_watts(&samples, 50, 150) - 4000.0).abs() < 0.5);
    }

    #[test]
    fn the_sign_of_the_current_does_not_matter() {
        let discharge = [sample(0, -1_500_000, 3900)];
        let positive = [sample(0, 1_500_000, 3900)];
        assert_eq!(mean_milli_watts(&discharge, 0, 0), mean_milli_watts(&positive, 0, 0));
    }

    #[test]
    fn an_empty_window_gives_zero() {
        assert_eq!(mean_milli_watts(&[], 0, 100), 0.0);
        assert_eq!(mean_milli_watts(&[sample(500, -1, 4000)], 0, 100), 0.0);
    }

    #[test]
    fn changes_keeps_the_first_the_last_and_every_change() {
        let samples = [
            sample(0, -100, 4000),
            sample(100, -100, 4000),
            sample(200, -300, 4000),
            sample(300, -300, 4000),
            sample(400, -300, 3990),
            sample(500, -300, 3990),
        ];
        let times: Vec<i64> = changes(&samples).iter().map(|s| s.time_ms).collect();
        assert_eq!(times, [0, 200, 400, 500]);
    }
}
