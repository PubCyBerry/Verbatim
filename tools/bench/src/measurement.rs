//! `run`이 남긴 파일에서 읽은 측정값.
//!
//! 전력은 앱이 읽은 배터리 전류에 `run`이 읽은 전압을 곱해 시간에 대해 평균한다. 전류는 약 0.3초마다, 전압은 3초마다 바뀐다.

use std::{fs, path::Path};

use verbatim_core::check::{BENCH_CLIPS, similarity};

use crate::{field, number};

/// 쉴 때의 전력을 구하는 구간의 길이(초). 그 앞에는 모델을 연 여파가 남아 있다.
const IDLE_TAIL: f64 = 10.0;

/// 전사 결과가 맞은 것으로 보는 기준. 기준 글과 이만큼 이상 같아야 한다.
const PASS_SIMILARITY: f32 = 0.9;

/// 조합 하나를 한 번 잰 값.
#[derive(Clone, Debug)]
pub struct Measurement {
    pub backend: String,
    pub load_ms: f64,
    pub plugged: bool,
    pub peak_rss_mb: f64,
    /// 전사를 되풀이한 시간(초).
    work_sec: f64,
    /// 쉴 때와 전사하는 동안의 평균 전력(W).
    pub idle_watts: f64,
    pub work_watts: f64,
    pub runs: Vec<Run>,
}

/// 전사 한 번.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// [`BENCH_CLIPS`]의 몇 번째 음성인지.
    pub clip: usize,
    audio_sec: f64,
    pub wall_sec: f64,
    pub encode_ms: f64,
    pub decode_ms: f64,
    pub similarity: f32,
}

impl Measurement {
    /// 측정을 끝내지 못했으면 `None`.
    pub fn read(path: &Path) -> Option<Self> {
        let report = fs::read_to_string(path.with_added_extension("txt")).ok()?;
        let volts = fs::read_to_string(path.with_added_extension("pwr")).unwrap_or_default();
        Self::parse(&report, &volts)
    }

    fn parse(report: &str, volts: &str) -> Option<Self> {
        let lines = |name: &'static str| report.lines().filter_map(move |line| line.strip_prefix(name));
        let (begin, end) = (lines("BENCH_BEGIN").next()?, lines("BENCH_END").next()?);
        let seconds = |name| Some(number(end, name)? / 1000.0);
        let (boot, idle_sec, work_sec) = (seconds("bootMs")?, seconds("idleMs")?, seconds("workMs")?);

        let volts: Vec<(f64, f64)> = volts.lines().filter_map(voltage).map(|(t, v)| (t - boot, v)).collect();
        let current = lines("BENCH_SAMPLES").flat_map(|line| line.trim().split(';')).filter_map(current);
        let power: Vec<(f64, f64)> =
            current.map(|(t, amps, app_volts)| (t, amps * interpolate(&volts, t).unwrap_or(app_volts))).collect();
        Some(Self {
            backend: field(begin, "backend")?.to_owned(),
            load_ms: number(begin, "loadMs")?,
            plugged: [begin, end].iter().any(|line| field(line, "plugged") == Some("true")),
            peak_rss_mb: number(end, "peakRss")?,
            work_sec,
            idle_watts: mean(&power, (idle_sec - IDLE_TAIL).max(0.0), idle_sec),
            work_watts: mean(&power, idle_sec, idle_sec + work_sec),
            runs: lines("BENCH_RUN").filter_map(Run::parse).collect(),
        })
    }

    /// 음성 1분을 전사하는 데 걸리는 시간(초).
    pub fn seconds(&self) -> f64 {
        60.0 * self.runs.iter().map(|run| run.wall_sec).sum::<f64>() / self.audio_sec()
    }

    /// 음성 1분을 전사하는 데 쓰는 에너지(J). `idle`이 참이면 쉴 때도 쓰는 전력을 포함한다.
    pub fn joules(&self, idle: bool) -> f64 {
        let watts = if idle { self.work_watts } else { self.work_watts - self.idle_watts };
        60.0 * watts * self.work_sec / self.audio_sec()
    }

    /// 모든 전사 결과가 기준 글과 같은지 여부.
    pub fn correct(&self) -> bool {
        self.runs.iter().all(|run| run.similarity >= PASS_SIMILARITY)
    }

    fn audio_sec(&self) -> f64 {
        self.runs.iter().map(|run| run.audio_sec).sum()
    }
}

impl Run {
    fn parse(line: &str) -> Option<Self> {
        let clip = number(line, "clip")? as usize;
        let text = line.split_once(" text=")?.1;
        Some(Self {
            clip,
            audio_sec: number(line, "audio")?,
            wall_sec: number(line, "wall")?,
            encode_ms: number(line, "enc")?,
            decode_ms: number(line, "dec")?,
            similarity: similarity(text, BENCH_CLIPS.get(clip)?.reference),
        })
    }
}

/// 앱이 읽은 값 하나의 시각(초), 전류(A), 전압(V). 시각은 측정을 시작한 때부터 센다.
fn current(sample: &str) -> Option<(f64, f64, f64)> {
    let mut values = sample.split(',').map_while(|value| value.parse::<f64>().ok());
    Some((values.next()? / 1000.0, values.next()?.abs() / 1e6, values.next()? / 1000.0))
}

/// `run`이 읽은 값 하나의 시각(부팅 뒤 흐른 초)과 전압(V).
fn voltage(line: &str) -> Option<(f64, f64)> {
    let mut values = line.strip_prefix("PWR")?.split_whitespace().map_while(|value| value.parse::<f64>().ok());
    Some((values.next()?, values.next()? / 1000.0))
}

/// 값이 다음 점까지 유지된다고 보고 구한 `from`부터 `to`까지의 시간 평균.
fn mean(points: &[(f64, f64)], from: f64, to: f64) -> f64 {
    let ends = points.iter().skip(1).map(|&(t, _)| t).chain([to]);
    let total: f64 = points
        .iter()
        .zip(ends)
        .enumerate()
        .map(|(i, (&(start, value), end))| {
            let start = if i == 0 { from } else { start.max(from) };
            value * (end.min(to) - start).max(0.0)
        })
        .sum();
    total / (to - from)
}

/// 두 점 사이는 직선으로 잇고, 처음과 마지막 점의 바깥은 그 점의 값으로 본다. 점이 없으면 `None`.
fn interpolate(points: &[(f64, f64)], t: f64) -> Option<f64> {
    let after = points.partition_point(|&(time, _)| time < t);
    let (Some(&(t1, v1)), Some(&(t0, v0))) = (points.get(after), points.get(after.wrapping_sub(1))) else {
        return points.get(after).or(points.last()).map(|&(_, value)| value);
    };
    Some(v0 + (v1 - v0) * (t - t0) / (t1 - t0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "\
BENCH_BEGIN model=nano-q8_0 backend=NPU threads=8 loadMs=224 plugged=false clips=5.40,21.50
BENCH_RUN round=0 clip=0 status=0 audio=6.00s wall=1.000s mel=6 enc=600 dec=300 text=에어로 스미스는 투어 콘서트에 남아 있는 공연들을 취소했다.
BENCH_RUN round=0 clip=0 status=0 audio=6.00s wall=2.000s mel=6 enc=700 dec=400 text=모르는 말
BENCH_SAMPLES 0,-1000000,3900,9;12000,-2000000,3900,9
BENCH_SAMPLES 20000,-3000000,3900,9;24000,-3000000,3900,9
BENCH_END rounds=1 audio=12.00s wall=3.00s rtfx=4.00 idleMs=20000 workMs=4000 bootMs=100000 peakRss=912MB plugged=false
";

    #[test]
    fn time_and_energy_are_per_minute_of_audio() {
        let measured = Measurement::parse(REPORT, "PWR 100.0 4000\nPWR 124.0 4000\n").unwrap();
        assert_eq!((measured.backend.as_str(), measured.load_ms, measured.peak_rss_mb), ("NPU", 224.0, 912.0));
        assert_eq!(measured.seconds(), 15.0);
        // 쉬는 구간은 10초부터 20초까지. 2초는 1 A, 8초는 2 A.
        assert!((measured.idle_watts - 7.2).abs() < 1e-9);
        assert!((measured.work_watts - 12.0).abs() < 1e-9);
        assert!((measured.joules(true) - 12.0 * 4.0 * 5.0).abs() < 1e-9);
        assert!((measured.joules(false) - 4.8 * 4.0 * 5.0).abs() < 1e-9);
        assert!(!measured.correct());
    }

    #[test]
    fn the_voltage_the_app_read_is_used_without_the_other() {
        assert!((Measurement::parse(REPORT, "").unwrap().work_watts - 11.7).abs() < 1e-9);
    }

    #[test]
    fn an_unfinished_measurement_is_nothing() {
        assert!(Measurement::parse("BENCH_BEGIN backend=CPU", "").is_none());
    }

    #[test]
    fn voltage_is_interpolated_between_readings() {
        let points = [(0.0, 4.0), (10.0, 3.0)];
        let at = |t| interpolate(&points, t).unwrap();
        assert_eq!([at(-1.0), at(0.0), at(5.0), at(10.0), at(11.0)], [4.0, 4.0, 3.5, 3.0, 3.0]);
        assert_eq!(interpolate(&[], 1.0), None);
    }
}
