//! adb로 실행하는 자동 시험과 성능 측정. 결과는 logcat(tag Verbatim)에 남긴다.

mod bench;
mod power;

use std::{fmt::Display, fs, path::Path, sync::Mutex, thread, time::Instant};

use verbatim_core::{
    audio::decode_wav,
    autotest::{self, Dictation, Extras, Request, Run},
    device::CPU_ID,
    fmt,
    sample::Sample,
    settings::Change,
    speaker,
    state::{Ready, Segment, SegmentState, WordSource},
    text,
};
use verbatim_engine::{error, info, samples};

use crate::{audio::Playback, controller::Controller, platform};

impl Controller {
    /// 앱을 연 intent의 extra에 시험이 있으면 실행한다.
    pub fn run_autotest(&'static self, extras: &Extras) {
        /// 시험을 한 번에 하나만 실행한다.
        static RUNNING: Mutex<()> = Mutex::new(());
        let Some(request) = autotest::parse(extras) else { return };
        thread::spawn(move || {
            let _running = RUNNING.lock().unwrap();
            let result = match &request.run {
                Run::Dictation(run) => dictation(self, &request, run),
                Run::Bench(run) => bench::run(self, &request, run),
            };
            if let Err(e) = result {
                error!("Verbatim", "AUTOTEST_FAIL {e}");
            }
        });
    }
}

/// 샘플 음성을 받아쓰기에 넣고 결과를 적는다.
fn dictation(controller: &'static Controller, request: &Request, run: &Dictation) -> Result<(), String> {
    let pcm = load_sample(&controller.dirs.external, &run.sample)?;
    let ready = prepare(controller, request)?;
    if !run.keep {
        controller.clear();
    }
    controller.with_worker(|worker| worker.set_skip_slow_partials(run.partial_budget));
    let state = controller.view.read(Clone::clone);
    let settings = &state.settings;
    if let Some(check) = state.device_checks.get(&settings.device) {
        info!(
            "Verbatim",
            "AUTOTEST_DEVICE_CHECK device={} passed={} rtf={:.2} {}",
            settings.device,
            check.passed(),
            check.rtf(),
            check.failure.as_deref().unwrap_or_default()
        );
    }
    let replay = &run.replay;
    info!(
        "Verbatim",
        "AUTOTEST_BEGIN sample={} realtime={} model={} backend={} threads={} language={} clean={} partials={} loadMs={} \
         gainDb={:?} noiseDb={} stereoDelay={} autoGain={} vadThreshold={:?} words={} partialBudget={} diarize={}",
        run.sample,
        replay.realtime,
        ready.model.title(),
        ready.backend.label(),
        ready.threads,
        settings.language_key(),
        settings.clean,
        settings.partials,
        ready.load_ms,
        replay.gain_db,
        or_null(replay.noise_db),
        or_null(replay.stereo_delay),
        settings.auto_gain,
        settings.vad_threshold,
        word_source(ready.words),
        run.partial_budget,
        controller.labels_speakers()
    );
    let started = Instant::now();
    if !controller.play(Playback::new(pcm, replay)) {
        return Err("could not start".to_owned());
    }
    controller.view.wait(|s, segments| {
        !s.recording && s.pending_finals == 0 && !segments.iter().any(|s| s.aligning || s.labeling)
    });
    let segments = controller.view.segments();
    segments.iter().for_each(report);
    let (audio_ms, wall_ms) = controller.view.read(|s| (s.total_audio_ms, s.total_wall_ms));
    let (partial_runs, latency_ms) =
        controller.with_worker(|w| (w.partial_runs(), w.max_final_latency_ms())).unwrap_or_default();
    info!(
        "Verbatim",
        "AUTOTEST_RESULT segments={} audio={:.2}s wall={:.2}s rtf={:.2} elapsed={:.2}s rss={}MB peakRss={}MB \
         partialRuns={partial_runs} maxFinalLatency={:.2}s",
        segments.len(),
        fmt::secs(audio_ms),
        fmt::secs(wall_ms),
        fmt::rtf(wall_ms, audio_ms),
        started.elapsed().as_secs_f64(),
        platform::rss_bytes() >> 20,
        platform::peak_rss_bytes() >> 20,
        fmt::secs(latency_ms)
    );
    let texts = segments.iter().filter(|s| s.state == SegmentState::Done).map(|s| s.text.as_str());
    info!("Verbatim", "AUTOTEST_TEXT {}", text::join(texts).replace('\n', "\\n"));
    Ok(())
}

/// 구간 하나의 결과.
fn report(segment: &Segment) {
    let id = segment.id;
    info!(
        "Verbatim",
        "AUTOTEST_SEGMENT #{id} {} audio={:.2}s wall={:.2}s rtf={:.2} text={}",
        format!("{:?}", segment.state).to_uppercase(),
        fmt::secs(segment.audio_ms),
        fmt::secs(segment.wall_ms),
        segment.rtf(),
        segment.text
    );
    if !segment.words.is_empty() {
        let words: Vec<String> = segment
            .words
            .iter()
            .map(|w| format!("{}@{:.2}-{:.2}", w.text, w.start_ms as f64 / 1e3, w.end_ms as f64 / 1e3))
            .collect();
        info!("Verbatim", "AUTOTEST_WORDS #{id} n={} {}", words.len(), words.join(" "));
    }
    if !segment.turns.is_empty() {
        let runs: Vec<String> = speaker::split(&segment.text, &segment.words, &segment.turns)
            .iter()
            .map(|run| format!("[화자 {}] {}", run.speaker, run.text))
            .collect();
        info!("Verbatim", "AUTOTEST_SPEAKERS #{id} {}", runs.join(" | "));
    }
}

/// 시험에 쓸 모델을 연다. 녹음 중이면 먼저 멈춘다.
fn prepare(controller: &'static Controller, request: &Request) -> Result<Ready, String> {
    controller.stop();
    controller.view.wait(|s, _| !s.recording);
    // 장치 목록을 읽을 때까지 기다린다.
    controller.settle();
    let devices = controller.view.read(|s| s.devices.clone());
    let device = match request.device.as_deref() {
        None => None,
        Some(CPU_ID) => Some(CPU_ID.to_owned()),
        Some(key) => {
            let found = devices.iter().find(|d| d.matches(key)).map(|d| d.id.clone());
            let known: Vec<&str> = devices.iter().map(|d| d.id.as_str()).collect();
            Some(found.ok_or_else(|| format!("unknown device '{key}' ({})", known.join(", ")))?)
        }
    };
    controller.change(request.changes.iter().cloned().chain(device.map(Change::Device)));
    if request.recheck {
        let settings = controller.view.settings();
        controller.forget_check(settings.model, &settings.device);
        controller.reload();
    }
    controller.settle();
    controller.view.read(|s| s.ready().cloned().ok_or_else(|| format!("engine not ready: {:?}", s.engine)))
}

/// 내장 샘플이나, 앱 전용 외부 저장소의 `autotest` 폴더에 넣어 둔 WAV 파일(`file:<이름>`)을 읽는다.
fn load_sample(external: &Path, key: &str) -> Result<Vec<f32>, String> {
    if let Some(sample) = Sample::from_key(key) {
        return Ok(samples::pcm(sample));
    }
    let known = Sample::ALL.map(Sample::key).join(", ");
    let name = key.strip_prefix("file:").filter(|name| !name.is_empty() && !name.contains(['/', '\\']));
    let name = name.ok_or_else(|| format!("unknown sample '{key}' ({known})"))?;
    let file = external.join("autotest").join(name);
    let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    decode_wav(&bytes).map_err(|e| format!("{}: {e}", file.display()))
}

fn or_null(value: Option<impl Display>) -> String {
    value.map_or_else(|| "null".to_owned(), |v| v.to_string())
}

fn word_source(words: WordSource) -> &'static str {
    match words {
        WordSource::Off => "OFF",
        WordSource::Model => "MODEL",
        WordSource::Aligner => "ALIGNER",
        WordSource::AlignerMissing => "ALIGNER_MISSING",
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::{
        catalog::{self, Model},
        ipc::Command,
        state::Engine,
    };

    use super::*;
    use crate::platform::Dirs;

    const NO_REPLAY: autotest::Replay =
        autotest::Replay { realtime: false, gain_db: 0.0, noise_db: None, stereo_delay: None };

    /// 저장소의 `models`에 있는 모델을 시험용 폴더에서도 보이게 한다. 여기에서 지워도 원본은 남는다.
    fn link(dirs: &Dirs, model: Model) {
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models").join(model.file_name);
        fs::hard_link(&original, dirs.models.join(model.file_name)).expect("the model has been downloaded");
    }

    fn test(controller: &'static Controller, sample: &str, changes: Vec<Change>) -> Vec<Segment> {
        let run = Dictation { sample: sample.to_owned(), replay: NO_REPLAY, keep: false, partial_budget: true };
        let request = Request { run: Run::Dictation(run.clone()), device: None, recheck: false, changes };
        dictation(controller, &request, &run).unwrap();
        controller.view.segments()
    }

    /// 모델을 받지 않은 상태부터 받아쓰고, 모델을 바꾸고, 지우는 데까지 순서대로 해 본다.
    #[test]
    #[ignore = "needs model files"]
    fn the_whole_app_without_a_screen() {
        // 모델 파일을 hard link로 가져올 수 있도록 저장소와 같은 드라이브에 만든다.
        let temp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../target")).unwrap();
        let folder = |name: &str| temp.path().join(name);
        let dirs = Dirs {
            files: folder("files"),
            cache: folder("cache"),
            external: folder("external"),
            models: folder("models"),
            native_libs: folder("libs"),
        };
        fs::create_dir_all(&dirs.files).unwrap();
        let controller = Controller::start(dirs.clone(), "1.0.0");
        controller.settle();
        assert_eq!(controller.view.read(|s| s.engine.clone()), Engine::NoModel);
        assert!(!controller.play(Playback::new(Vec::new(), &NO_REPLAY)));

        // 단어 타임스탬프를 직접 내는 모델.
        link(&dirs, catalog::ALIGNER);
        let segments = test(controller, "ko-10s", vec![Change::Model(catalog::ALIGNER)]);
        assert_eq!(segments.len(), 1);
        assert!(segments[0].text.contains("콘서트에"), "{}", segments[0].text);
        assert_eq!(segments[0].words.len(), segments[0].text.split_whitespace().count());

        // 정렬 모델이 단어 시각을 구하는 모델과 화자 구분.
        let qwen = Model::by_id("qwen3-asr-0.6b-q8_0").unwrap();
        link(&dirs, qwen);
        link(&dirs, catalog::DIARIZER);
        let segments = test(controller, "ko-26s", vec![Change::Model(qwen), Change::Diarize(true)]);
        assert_eq!(segments.len(), 1);
        assert_eq!((segments[0].id, segments[0].state), (1, SegmentState::Done));
        assert!(!segments[0].words.is_empty() && !segments[0].turns.is_empty(), "{segments:?}");

        // 쓰고 있는 모델을 지우면 남은 모델로 바꾼다.
        controller.act(Command::Delete(qwen));
        controller.settle();
        controller.view.read(|s| {
            assert_eq!(s.ready().unwrap().model, catalog::ALIGNER);
            assert!(!s.model(qwen).file.installed);
        });
        controller.act(Command::Delete(catalog::ALIGNER));
        controller.settle();
        assert_eq!(controller.view.read(|s| s.engine.clone()), Engine::NoModel);
    }
}
