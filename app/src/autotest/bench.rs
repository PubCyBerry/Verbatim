//! 성능 측정. 내장 샘플에서 잘라 낸 짧은 음성과 긴 음성을 쉬지 않고 번갈아 전사하면서 걸린 시간과 배터리 전력을 잰다.
//!
//! VAD와 화면 갱신은 거치지 않는다. 결과는 앱 전용 외부 저장소의 `bench/last.txt`에도 남긴다.

use std::{fs, time::Duration};

use verbatim_core::{
    audio::SAMPLE_RATE,
    autotest::{Bench, Request},
    check::BENCH_CLIPS,
    device::Device,
    fmt, power,
    state::Ready,
};
use verbatim_engine::{
    asr::{Abort, AsrOptions},
    info, samples,
};

use super::{go_on, power::PowerSampler, prepare};
use crate::{controller::Controller, platform};

const MAX_ROUNDS: usize = 500;

/// logcat 한 줄에 적는 전력 값의 수.
const SAMPLES_PER_LINE: usize = 80;

pub fn run(controller: &'static Controller, request: &Request, bench: &Bench, stop: &Abort) -> Result<(), String> {
    // 모델을 여는 동안 화면이 꺼지면 화면이 꺼진 채로 전력을 재게 되므로 처음부터 화면을 켜 둔다.
    controller.view.update(|s| s.benchmarking = true);
    let result = prepare(controller, request, stop).and_then(|ready| measure(controller, request, bench, &ready, stop));
    controller.view.update(|s| s.benchmarking = false);
    result
}

/// logcat과 결과 파일에 함께 적는 줄.
#[derive(Default)]
struct Report(String);

impl Report {
    fn line(&mut self, line: String) {
        info!("Verbatim", "{line}");
        self.0 += &line;
        self.0.push('\n');
    }
}

fn measure(
    controller: &'static Controller,
    request: &Request,
    bench: &Bench,
    ready: &Ready,
    stop: &Abort,
) -> Result<(), String> {
    let model = ready.model.id;
    if request.device.as_deref() == Some(Device::Npu.key()) && ready.device == Device::Cpu {
        let failure = controller.view.read(|s| s.model(ready.model).npu.as_ref()?.check.as_ref()?.failure.clone());
        return Err(format!("model={model} opened on CPU instead of the NPU {}", failure.unwrap_or_default()));
    }
    let settings = controller.view.settings();
    let options = AsrOptions { language: settings.language.clone(), clean: settings.clean, ..AsrOptions::default() };
    let clips: Vec<Vec<f32>> = BENCH_CLIPS.iter().map(samples::clip).collect();
    let lengths: Vec<String> = clips.iter().map(|c| format!("{:.2}", c.len() as f64 / SAMPLE_RATE as f64)).collect();
    let mut report = Report::default();
    report.line(format!(
        "BENCH_BEGIN model={model} backend={} threads={} loadMs={} language={} clean={} minSec={} idleSec={} \
         plugged={} thermal={} clips={}",
        ready.device.label(),
        ready.threads,
        ready.load_ms,
        settings.language_key(),
        settings.clean,
        bench.min_sec,
        bench.idle_sec,
        platform::battery_status().plugged,
        platform::thermal_status(),
        lengths.join(",")
    ));

    let sampler = PowerSampler::start();
    let idle_start = platform::uptime_ms();
    controller.view.wait_within(Duration::from_secs(bench.idle_sec), |_| stop.is_set());
    let work_start = platform::uptime_ms();
    let (mut rounds, mut audio_ms, mut wall_ms) = (0, 0, 0);
    let mut failure = None;
    'rounds: while rounds < MAX_ROUNDS {
        for (index, pcm) in clips.iter().enumerate() {
            let Some(result) = controller.transcribe(stop, pcm, &options) else {
                failure = Some("the model was closed");
                break 'rounds;
            };
            if stop.is_set() {
                break 'rounds;
            }
            report.line(format!(
                "BENCH_RUN round={rounds} clip={index} status={} audio={:.2}s wall={:.3}s mel={:.0} enc={:.0} dec={:.0} \
                 text={}",
                result.status(),
                fmt::secs(result.audio_ms),
                fmt::secs(result.wall_ms),
                result.mel_ms,
                result.encode_ms,
                result.decode_ms,
                result.text
            ));
            if controller.view.read(|s| s.ready().is_none_or(|now| now.device != ready.device)) {
                failure = Some("the NPU failed and the model went on with the CPU");
                break 'rounds;
            }
            if !result.usable() {
                failure = Some("transcription failed");
                break 'rounds;
            }
            audio_ms += result.audio_ms;
            wall_ms += result.wall_ms;
        }
        rounds += 1;
        if platform::uptime_ms() - work_start >= bench.min_sec as i64 * 1000 {
            break;
        }
    }
    let work_end = platform::uptime_ms();
    let samples = sampler.stop();
    go_on(stop)?;
    if let Some(failure) = failure {
        return Err(failure.to_owned());
    }

    // 시각은 측정을 시작한 때부터 센 ms로 적는다.
    for part in power::changes(&samples).chunks(SAMPLES_PER_LINE) {
        let values: Vec<String> = part
            .iter()
            .map(|s| format!("{},{},{},{}", s.time_ms - idle_start, s.micro_amps, s.milli_volts, s.micro_amp_hours))
            .collect();
        report.line(format!("BENCH_SAMPLES {}", values.join(";")));
    }
    report.line(format!(
        "BENCH_END rounds={rounds} audio={:.2}s wall={:.2}s rtfx={:.2} idleMs={} workMs={} bootMs={idle_start} \
         samples={} idleMw={:.0} workMw={:.0} plugged={} thermal={} peakRss={}MB",
        fmt::secs(audio_ms),
        fmt::secs(wall_ms),
        fmt::rtfx(audio_ms, wall_ms),
        work_start - idle_start,
        work_end - work_start,
        samples.len(),
        power::mean_milli_watts(&samples, idle_start, work_start),
        power::mean_milli_watts(&samples, work_start, work_end),
        platform::battery_status().plugged,
        platform::thermal_status(),
        platform::peak_rss_bytes() >> 20
    ));
    let dir = controller.dirs.external.join("bench");
    fs::create_dir_all(&dir)
        .and_then(|()| fs::write(dir.join("last.txt"), report.0))
        .map_err(|e| format!("could not write the bench report: {e}"))
}
