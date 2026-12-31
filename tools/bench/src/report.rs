//! 조합별 측정값을 표와 그림으로 정리하고, 속도와 전성비와 전사 정확도의 Pareto frontier를 구한다.

use std::{collections::HashMap, fs, path::Path};

use anyhow::{Context, Result, ensure};
use verbatim_core::{
    catalog::Model,
    device::Device,
    say::{self, Locale},
};

use crate::{
    charging_allowed,
    chart::{self, Bar, Panel, Point},
    condition::Condition,
    measurement::{Measurement, Run},
};

/// 모델의 id와 이름표에 쓰는 이름, transcribe.cpp의 `catalog/`에 실린 Q8_0 GGUF의 FLEURS 한국어 글자 오류율(%).
const MODELS: [(&str, &str, Option<f64>); 6] = [
    ("nano-q8_0", "Nano", Some(4.77)),
    ("2b-q8_0", "Cohere Transcribe 2 Q8_0", Some(4.05)),
    ("2b-q4_k_m", "Cohere Transcribe 2 Q4_K_M", None),
    ("whisper-large-v3-turbo-q8_0", "Whisper", Some(5.24)),
    ("qwen3-asr-0.6b-q8_0", "Qwen3-ASR 0.6B", Some(5.82)),
    ("qwen3-asr-1.7b-q8_0", "Qwen3-ASR 1.7B", Some(4.60)),
];

/// 조합 하나의 측정값. 여러 번 쟀으면 속도와 전력은 측정별 값의 평균이다.
struct Row {
    model: Model,
    device: Device,
    /// 이름표에 쓰는 이름.
    label: String,
    times: usize,
    /// 음성 1분 전사 시간(초).
    seconds: f64,
    /// 음성 1분당 에너지(J). 쉴 때의 전력을 뺀 값과 포함한 값.
    joules: f64,
    gross_joules: f64,
    work_watts: f64,
    idle_watts: f64,
    load_ms: f64,
    peak_rss_mb: f64,
    /// 음성별로 전사 시간이 중앙값인 전사.
    clips: Vec<Run>,
    /// 측정을 시작할 때와 끝낼 때의 표면 온도(도).
    skin: Vec<[Option<f64>; 2]>,
    error_rate: f64,
    catalog_error_rate: Option<f64>,
}

/// 휴대폰에 있는 실행 장치.
const PHONE: [Device; 2] = [Device::Cpu, Device::Npu];

/// 결과를 쓸 수 없는 조합과 그 이유.
type Missing = (Model, Device, &'static str);

pub fn report(results: &[&str], figures: &Path) -> Result<()> {
    let folders = results.iter().map(|dir| Folder::open(Path::new(dir))).collect::<Result<Vec<_>>>()?;
    let mut rows = Vec::new();
    let mut missing: Vec<Missing> = Vec::new();
    for (id, name, catalog_error_rate) in MODELS {
        let model = Model::by_id(id).context("the model is not in the catalog")?;
        let found: [(Device, Vec<Combination>); 2] =
            PHONE.map(|device| (device, folders.iter().filter_map(|folder| folder.combination(id, device)).collect()));
        if found.iter().all(|(_, combinations)| combinations.is_empty()) {
            continue;
        }
        for (device, combinations) in found {
            let label = format!("{name} / {}", device.label());
            match Row::new(model, device, label, &combinations) {
                Ok(row) => rows.push(Row { catalog_error_rate, ..row }),
                Err(reason) => missing.push((model, device, reason)),
            }
        }
    }
    ensure!(!rows.is_empty(), "no usable result");

    print_conditions(&rows);
    print_results(&rows, &missing);
    let front = frontier(&rows, |row| Some([row.seconds, row.joules, row.error_rate]));
    print_frontier(&rows, &front);
    fs::create_dir_all(figures)?;
    draw(&rows, &missing, &front, figures)
}

/// `run`이 결과를 남긴 폴더 하나.
struct Folder<'a> {
    dir: &'a Path,
    index: String,
}

/// 조합 하나를 한 번 잰 결과.
struct Combination {
    /// 끝내지 못했으면 그 이유.
    measured: Result<Measurement, String>,
    skin: [Option<f64>; 2],
}

impl<'a> Folder<'a> {
    fn open(dir: &'a Path) -> Result<Self> {
        let path = dir.join("index.txt");
        Ok(Self { dir, index: fs::read_to_string(&path).with_context(|| path.display().to_string())? })
    }

    /// 재지 않은 조합이면 `None`.
    fn combination(&self, model: &str, device: Device) -> Option<Combination> {
        let lines: HashMap<&str, &str> = self
            .index
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter(|(tag, _)| tag.split_once("__") == Some((model, device.key())))
            .flat_map(|(tag, rest)| [("tag", tag), rest.split_once(' ').unwrap_or_default()])
            .collect();
        let path = self.dir.join(lines.get("tag")?);
        let end = lines.get("end").copied().unwrap_or("result=unfinished status=");
        let measured = Measurement::read(&path).ok_or_else(|| {
            // 실패한 까닭은 run이 놓쳤어도 로그에 남아 있다.
            let log = fs::read_to_string(path.with_added_extension("log")).unwrap_or_default();
            log.lines().rfind(|line| line.contains("AUTOTEST_FAIL")).unwrap_or(end).to_owned()
        });
        let skin = [lines.get("start")?, end].map(|line| Condition::parse(line).skin);
        Some(Combination { measured, skin })
    }
}

/// NPU 결과 검증에서 끝까지 실행하지 못했다고 앱이 적었는지 여부. 앱은 화면의 언어로 적는다. "backend error"는 v0.6.1까지의 앱이 적던 것이다.
fn did_not_run(failure: &str) -> bool {
    let reasons =
        |locale| say::within(locale, || [say::app::cannot_run(), say::app::cannot_open(), say::app::npu_error()]);
    failure.contains("backend error") || Locale::ALL.into_iter().flat_map(reasons).any(|why| failure.contains(why))
}

impl Row {
    /// 쓸 수 있는 측정이 없으면 이유를 돌려준다. 실패한 측정은 성공한 측정이 있으면 뺀다.
    fn new(
        model: Model,
        device: Device,
        label: String,
        combinations: &[Combination],
    ) -> std::result::Result<Self, &'static str> {
        let used: Vec<(&Measurement, _)> =
            combinations.iter().filter_map(|c| Some((c.measured.as_ref().ok()?, c.skin))).collect();
        let measured: Vec<&Measurement> = used.iter().map(|(measured, _)| *measured).collect();
        if measured.is_empty() {
            return Err(match combinations.first().map(|c| c.measured.as_ref().err()) {
                None => "측정하지 않음",
                Some(Some(failure)) if !failure.contains("opened on CPU") => "실행하지 못함",
                Some(Some(failure)) if did_not_run(failure) => "실행 오류",
                _ => "결과가 틀려 쓰지 않음",
            });
        }
        if measured.iter().any(|m| m.plugged) && !charging_allowed() {
            return Err("충전 중이라 쓰지 않음");
        }
        if measured.iter().any(|m| m.backend != device.label() || !m.correct()) {
            return Err("결과가 틀려 쓰지 않음");
        }
        let average = |value: &dyn Fn(&Measurement) -> f64| {
            measured.iter().map(|m| value(m)).sum::<f64>() / measured.len() as f64
        };
        let runs: Vec<&Run> = measured.iter().flat_map(|m| &m.runs).collect();
        Ok(Self {
            model,
            device,
            label,
            times: measured.len(),
            seconds: average(&Measurement::seconds),
            joules: average(&|m| m.joules(false)),
            gross_joules: average(&|m| m.joules(true)),
            work_watts: average(&|m| m.work_watts),
            idle_watts: average(&|m| m.idle_watts),
            load_ms: average(&|m| m.load_ms),
            peak_rss_mb: measured.iter().map(|m| m.peak_rss_mb).fold(0.0, f64::max),
            clips: (0..).map_while(|clip| median(&runs, clip)).collect(),
            skin: used.iter().map(|(_, skin)| *skin).collect(),
            error_rate: model.error_rate.into(),
            catalog_error_rate: None,
        })
    }
}

/// `clip`번째 음성을 전사한 것 가운데 걸린 시간이 중앙값인 것.
fn median(runs: &[&Run], clip: usize) -> Option<Run> {
    let mut runs: Vec<&Run> = runs.iter().filter(|run| run.clip == clip).copied().collect();
    runs.sort_by(|a, b| a.wall_sec.total_cmp(&b.wall_sec));
    runs.get(runs.len() / 2).map(|&run| run.clone())
}

/// 다른 조합보다 모든 축에서 나쁘거나 같고 한 축 이상에서 나쁜 조합을 뺀 나머지의 순번.
/// `axes`가 `None`을 돌려주는 조합은 비교에서 뺀다. 값은 작을수록 좋다.
fn frontier(rows: &[Row], axes: impl Fn(&Row) -> Option<[f64; 3]>) -> Vec<usize> {
    let points: Vec<_> = rows.iter().map(axes).collect();
    let dominates = |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).all(|(a, b)| a <= b) && a != b;
    let kept = |p: &[f64; 3]| !points.iter().flatten().any(|q| dominates(q, p));
    (0..rows.len()).filter(|&i| points[i].as_ref().is_some_and(kept)).collect()
}

/// 같은 모델의 다른 실행 장치보다 `value`가 작은지 여부.
fn best(rows: &[Row], row: &Row, value: impl Fn(&Row) -> f64) -> bool {
    rows.iter().filter(|other| other.model == row.model).all(|other| value(row) <= value(other))
}

/// 세 자리마다 쉼표를 넣은 수.
fn thousands(value: f64) -> String {
    let digits = format!("{value:.0}");
    let head = digits.len() % 3;
    let groups = digits.as_bytes()[head..].chunks(3).map(|group| String::from_utf8_lossy(group).into_owned());
    let head = (head > 0).then(|| digits[..head].to_owned());
    head.into_iter().chain(groups).collect::<Vec<_>>().join(",")
}

fn print_conditions(rows: &[Row]) {
    println!("## 측정 조건\n");
    println!("| 모델 | 실행 장치 | 횟수 | 로드 | 최대 메모리 | 5.4초 음성 | 21.5초 음성 | 유사도 | 표면 온도 |");
    println!("|---|---|---:|---:|---:|---:|---:|---|---|");
    for row in rows {
        let time = |clip: usize| row.clips.get(clip).map(|run| format!("{:.2}초", run.wall_sec)).unwrap_or_default();
        let similar: Vec<String> = row.clips.iter().map(|run| format!("{:.2}", run.similarity)).collect();
        let degrees = |skin: Option<f64>| skin.map_or("-".to_owned(), |skin| format!("{skin:.1}"));
        let skin: Vec<String> =
            row.skin.iter().map(|&[start, end]| format!("{}~{}도", degrees(start), degrees(end))).collect();
        println!(
            "| {} | {} | {} | {:.0} ms | {:.0} MB | {} | {} | {} | {} |",
            row.model.title(),
            row.device.label(),
            row.times,
            row.load_ms,
            row.peak_rss_mb,
            time(0),
            time(1),
            similar.join(", "),
            skin.join(", ")
        );
    }
}

fn print_results(rows: &[Row], missing: &[Missing]) {
    println!("\n## 속도와 전성비\n");
    println!(
        "| 모델 | 실행 장치 | 음성 1분 전사 시간 | RTFx | 전사 중 전력 | 쉴 때 전력 | 음성 1분당 에너지 \
         | 쉴 때 전력 포함 | 21.5초 음성의 encoder, decoder 시간 |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|---:|---:|");
    for (id, ..) in MODELS {
        for device in PHONE {
            if let Some(row) = rows.iter().find(|row| row.model.id == id && row.device == device) {
                let (encode, decode) = row.clips.get(1).map_or((0.0, 0.0), |run| (run.encode_ms, run.decode_ms));
                println!(
                    "| {} | {} | {:.1}초 | {:.1} | {:.2} W | {:.2} W | {:.1} J | {:.1} J | {} ms, {} ms |",
                    row.model.title(),
                    device.label(),
                    row.seconds,
                    60.0 / row.seconds,
                    row.work_watts,
                    row.idle_watts,
                    row.joules,
                    row.gross_joules,
                    thousands(encode),
                    thousands(decode)
                );
            } else if let Some((model, _, reason)) = missing.iter().find(|m| m.0.id == id && m.1 == device) {
                println!("| {} | {} | {reason} | | | | | | |", model.title(), device.label());
            }
        }
    }
}

fn print_frontier(rows: &[Row], front: &[usize]) {
    let names = |indices: &[usize]| indices.iter().map(|&i| rows[i].label.as_str()).collect::<Vec<_>>().join(", ");
    let catalog = frontier(rows, |row| Some([row.seconds, row.joules, row.catalog_error_rate?]));
    println!("\n## Pareto frontier\n");
    println!("- 모델 카드의 글자 오류율 기준: {}", names(front));
    println!("- catalog의 글자 오류율 기준(값이 없는 모델 제외): {}\n", names(&catalog));
    println!(
        "| 모델 | 가장 빠른 실행 장치 | 음성 1분 전사 시간 | 음성 1분당 에너지 | 글자 오류율(모델 카드) \
         | 글자 오류율(catalog) | frontier |"
    );
    println!("|---|---|---:|---:|---:|---:|---|");
    let mut fastest: Vec<(usize, &Row)> =
        rows.iter().enumerate().filter(|(_, row)| best(rows, row, |r| r.seconds)).collect();
    fastest.sort_by(|(_, a), (_, b)| a.seconds.total_cmp(&b.seconds));
    for (i, row) in fastest {
        println!(
            "| {} | {}{} | {:.1}초 | {:.1} J | {:.2}% | {} | {} |",
            row.model.title(),
            row.device.label(),
            if best(rows, row, |r| r.joules) { "" } else { " (에너지는 다른 장치가 적음)" },
            row.seconds,
            row.joules,
            row.error_rate,
            row.catalog_error_rate.map_or("값 없음".to_owned(), |rate| format!("{rate:.2}%")),
            if front.contains(&i) { "O" } else { "" }
        );
    }
}

fn draw(rows: &[Row], missing: &[Missing], front: &[usize], dir: &Path) -> Result<()> {
    let panels = |value: fn(&Row) -> f64, unit: &str| {
        let panel = |id: &str| {
            let bars = PHONE.into_iter().filter_map(|device| {
                let row = rows.iter().find(|row| row.model.id == id && row.device == device);
                let reason = missing.iter().find(|m| m.0.id == id && m.1 == device).map(|m| m.2);
                Some(match row {
                    Some(row) => {
                        let (value, best) = (value(row), best(rows, row, value));
                        let text =
                            if value < 100.0 { format!("{value:.1}{unit}") } else { format!("{value:.0}{unit}") };
                        Bar { name: device.label().to_owned(), value: Some(value), text, highlighted: best }
                    }
                    None => Bar {
                        name: device.label().to_owned(),
                        value: None,
                        text: reason?.to_owned(),
                        highlighted: false,
                    },
                })
            });
            Panel { title: Model::by_id(id).map(|m| m.title()).unwrap_or_default(), bars: bars.collect() }
        };
        MODELS.iter().map(|(id, ..)| panel(id)).filter(|panel| !panel.bars.is_empty()).collect::<Vec<_>>()
    };
    chart::bars(
        &dir.join("bench-speed.png"),
        "Galaxy S25에서 음성 1분을 전사하는 데 걸리는 시간",
        "막대가 짧을수록 빠름. 파란 막대는 그 모델에서 가장 빠른 실행 장치. 막대 길이의 눈금은 모델마다 다름.",
        &panels(|row| row.seconds, "초"),
    )?;
    chart::bars(
        &dir.join("bench-energy.png"),
        "Galaxy S25에서 음성 1분을 전사하는 데 쓰는 에너지",
        "쉴 때의 전력을 뺀 값. 막대가 짧을수록 전성비가 좋음. 파란 막대는 그 모델에서 에너지를 가장 적게 쓰는 실행 장치. \
         눈금은 모델마다 다름.",
        &panels(|row| row.joules, " J"),
    )?;
    let points: Vec<Point> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| Point {
            x: row.seconds,
            y: row.joules,
            label: best(rows, row, |r| r.seconds).then(|| format!("{} ({:.2}%)", row.label, row.error_rate)),
            highlighted: front.contains(&i),
        })
        .collect();
    chart::scatter(
        &dir.join("bench-pareto.png"),
        "속도, 전성비, 전사 정확도의 Pareto frontier",
        &[
            "왼쪽 아래일수록 빠르고 에너지를 적게 씀. 파란 점은 세 축 모두에서 더 나은 조합이 없는 조합. 괄호는 모델 카드의 \
             한국어 글자 오류율.",
            "이름을 붙인 점은 모델마다 가장 빠른 실행 장치로 실행한 조합. 이름이 없는 작은 점은 그 밖의 조합.",
        ],
        ["음성 1분을 전사하는 데 걸리는 시간(초, log 눈금)", "음성 1분을 전사하는 데 쓰는 에너지(J, log 눈금)"],
        &points,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(seconds: f64, joules: f64, error_rate: f64) -> Row {
        let (model, label) = (Model::by_id("nano-q8_0").unwrap(), String::new());
        let clips = Vec::new();
        Row {
            model,
            device: Device::Cpu,
            label,
            times: 1,
            seconds,
            joules,
            gross_joules: joules,
            work_watts: 0.0,
            idle_watts: 0.0,
            load_ms: 0.0,
            peak_rss_mb: 0.0,
            clips,
            skin: Vec::new(),
            error_rate,
            catalog_error_rate: None,
        }
    }

    #[test]
    fn a_combination_worse_on_every_axis_is_not_on_the_frontier() {
        let rows = [row(1.0, 5.0, 3.0), row(2.0, 6.0, 3.0), row(2.0, 6.0, 2.0), row(1.0, 5.0, 3.0)];
        assert_eq!(frontier(&rows, |r| Some([r.seconds, r.joules, r.error_rate])), [0, 2, 3]);
        assert!(frontier(&rows, |r| Some([r.seconds, r.joules, r.catalog_error_rate?])).is_empty());
    }

    #[test]
    fn a_model_that_did_not_run_is_not_called_wrong() {
        let reason = |failure: &str| {
            let failure = format!("AUTOTEST_FAIL model=nano-q8_0 opened on CPU instead of the NPU {failure}");
            let failed = [Combination { measured: Err(failure), skin: [None; 2] }];
            Row::new(Model::by_id("nano-q8_0").unwrap(), Device::Npu, String::new(), &failed).err()
        };
        for failure in [
            "모델을 실행하지 못함",
            "모델을 열지 못함",
            "실행 오류 (NPU)",
            "실행 오류 (backend error)",
            "Couldn't run the model",
        ] {
            assert_eq!(reason(failure), Some("실행 오류"), "{failure}");
        }
        assert_eq!(reason("결과가 기준과 다름: \"다른 글\""), Some("결과가 틀려 쓰지 않음"));
    }

    #[test]
    fn large_numbers_are_grouped() {
        assert_eq!([7.0, 849.0, 14_673.0, 1_000_000.0].map(thousands), ["7", "849", "14,673", "1,000,000"]);
    }
}
