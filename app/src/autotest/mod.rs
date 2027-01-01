//! adb로 실행하는 자동 시험과 성능 측정. 결과는 logcat(tag Verbatim)에 남긴다.

mod bench;
mod power;
mod rewrite;

use std::{
    fmt::Display,
    fs::File,
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::SAMPLE_RATE,
    autotest::{self, Dictation, Extras, Request, Run},
    compare::{Comparison, Take},
    device::Device,
    fmt,
    ipc::Command,
    sample::Sample,
    speaker,
    state::{Ready, Segment, SegmentState, State, WordSource},
    text,
};
use verbatim_engine::{asr::Abort, before, error, info, samples};

use crate::{audio::Playback, controller::Controller, platform, sound};

/// 다른 앱으로 넘어가 입력란을 누를 때까지 기다리는 시간.
const KEYBOARD_WAIT: Duration = Duration::from_secs(60);

/// 받아쓰거나 고른 글이 이만큼 기다려도 없으면 커서 앞의 글을 고친다.
const FIX_NEARBY: Duration = Duration::from_secs(10);

/// 음성 키보드에 샘플을 넣고 듣기 시작할 때까지 기다리는 시간.
const KEYBOARD_START: Duration = Duration::from_secs(5);

/// 가져오던 음성 파일을 놓았는지 보는 간격.
const GLANCE: Duration = Duration::from_millis(20);

/// 시험을 차례로 실행하고, 도중에 멈춘다.
#[derive(Default)]
pub struct Runner {
    /// 시험을 요청한 순서대로 하나씩 실행한다.
    line: Mutex<Line>,
    moved: Condvar,
    /// 지금까지 요청한 시험이 함께 보는 신호. 멈출 때 켜고 새것으로 바꾼다.
    stop: Mutex<Abort>,
}

/// 차례를 기다리는 줄.
#[derive(Default)]
struct Line {
    /// 다음에 줄 번호.
    next: u64,
    /// 지금 실행하는 번호.
    now: u64,
}

/// 자기 차례. 버리면 다음 번호의 차례가 된다.
struct Turn<'a>(&'a Runner);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.line.lock().unwrap().now += 1;
        self.0.moved.notify_all();
    }
}

impl Runner {
    fn queue(&self) -> u64 {
        let mut line = self.line.lock().unwrap();
        line.next += 1;
        line.next - 1
    }

    fn wait_for(&self, number: u64) -> Turn<'_> {
        drop(self.moved.wait_while(self.line.lock().unwrap(), |line| line.now != number).unwrap());
        Turn(self)
    }

    /// 실행하거나 기다리는 시험이 없어질 때까지 기다린다.
    #[cfg(not(target_os = "android"))]
    pub fn wait_until_idle(&self) {
        drop(self.moved.wait_while(self.line.lock().unwrap(), |line| line.now != line.next).unwrap());
    }

    /// 실행하거나 기다리는 시험이 없는지 여부.
    pub fn is_idle(&self) -> bool {
        let line = self.line.lock().unwrap();
        line.now == line.next
    }
}

impl Controller {
    /// 앱을 연 intent의 extra에 시험이 있으면 실행한다. 멈추라는 값이 있으면 그 전에 요청한 시험을 모두 그만둔 뒤에 실행한다.
    pub fn run_autotest(&'static self, extras: &Extras) {
        let (stops, request, asked) = (autotest::stops(extras), autotest::parse(extras), Instant::now());
        if !stops && request.is_none() {
            return;
        }
        if stops {
            std::mem::take(&mut *self.autotests.stop.lock().unwrap()).set(true);
            self.view.wake_waiters();
        }
        let stop = self.autotests.stop.lock().unwrap().clone();
        let number = self.autotests.queue();
        thread::spawn(move || {
            let _turn = self.autotests.wait_for(number);
            if stops {
                info!("Verbatim", "AUTOTEST_STOPPED in {:.2}s", asked.elapsed().as_secs_f64());
            }
            let Some(request) = request.filter(|_| !stop.is_set()) else { return };
            let result = match &request.run {
                Run::Dictation(run) => dictation(self, &request, run, &stop),
                Run::Bench(run) => bench::run(self, &request, run, &stop),
                Run::Rewrite(run) => rewrite::run(self, &request, run, &stop),
            };
            if let Err(e) = result
                && !stop.is_set()
            {
                error!("Verbatim", "AUTOTEST_FAIL {e}");
            }
        });
    }
}

/// 시험을 멈추라고 했으면 `Err`.
fn go_on(stop: &Abort) -> Result<(), String> {
    if stop.is_set() { Err("it was stopped".to_owned()) } else { Ok(()) }
}

/// `done`이 참이 될 때까지 기다린다. 그 전에 시험을 멈추면 `Err`.
fn wait(controller: &Controller, stop: &Abort, done: impl Fn(&State, &[Segment]) -> bool) -> Result<(), String> {
    controller.view.wait(|state, segments| stop.is_set() || done(state, segments));
    go_on(stop)
}

/// 열려 있는 음성 키보드에 샘플을 넣는다. 넣는 순간에 키보드가 닫혔으면 다시 열리기를 기다린다.
fn play_on_keyboard(controller: &Controller, playback: &Playback, stop: &Abort) -> Result<(), String> {
    let since = Instant::now();
    while let Some(left) = KEYBOARD_WAIT.checked_sub(since.elapsed()) {
        let opened = controller.view.wait_for_keyboard(left, || stop.is_set());
        opened.ok_or("the voice keyboard did not open")?;
        go_on(stop)?;
        platform::play_on_keyboard(playback.clone());
        if controller.view.wait_within(KEYBOARD_START, |state| stop.is_set() || hears_sample(state)) {
            return go_on(stop);
        }
    }
    Err("the voice keyboard did not listen".to_owned())
}

/// 음성 키보드가 샘플을 듣고 있는지 여부. 받아쓰기를 여는 동안에는 `replaying`이 먼저 켜지고, 다 연 뒤에 `recording`이 켜진다.
pub fn hears_sample(state: &State) -> bool {
    state.recording && state.replaying && state.typing()
}

/// 샘플 음성을 받아쓰기에 넣고 결과를 적는다.
fn dictation(controller: &'static Controller, request: &Request, run: &Dictation, stop: &Abort) -> Result<(), String> {
    if run.import {
        return import(controller, request, run, stop);
    }
    let pcm = load_sample(&controller.dirs.external, &run.sample, stop)?;
    if run.compare {
        return compare(controller, Playback::new(pcm, run.realtime).until(stop), stop);
    }
    let ready = prepare(controller, request, stop)?;
    controller.script_tidier(run.tidy.clone());
    controller.rare_partials.store(run.rare_partials, Ordering::Relaxed);
    controller.with_worker(|worker| {
        worker.set_skip_slow_partials(run.partial_budget);
        worker.set_joined(run.joined.map_or(before::USUAL, |seconds| seconds as usize * SAMPLE_RATE));
    });
    let state = controller.view.read(Clone::clone);
    let settings = &state.settings;
    if ready.device == Device::Npu
        && let Some(check) = state.model(ready.model).npu.as_ref().and_then(|npu| npu.check.as_ref())
    {
        info!(
            "Verbatim",
            "AUTOTEST_DEVICE_CHECK device=npu passed={} rtfx={:.1} {}",
            check.passed(),
            check.rtfx(),
            check.failure.as_deref().unwrap_or_default()
        );
    }
    info!(
        "Verbatim",
        "AUTOTEST_BEGIN sample={} realtime={} model={} backend={} threads={} language={} clean={} partials={} loadMs={} \
         vadThreshold={:?} words={} partialBudget={} rarePartials={} diarize={}",
        run.sample,
        run.realtime,
        ready.model.title(),
        ready.device.label(),
        ready.threads,
        settings.language_key(),
        settings.clean,
        settings.partials,
        ready.load_ms,
        settings.vad_threshold,
        word_source(ready.words),
        run.partial_budget,
        run.rare_partials,
        controller.labels_speakers()
    );
    let from = controller.next_typed();
    let result = speak(controller, &pcm, run, stop);
    if stop.is_set() {
        controller.discard_replay(from);
    }
    result
}

/// 연 모델로 음성을 받아쓰거나, 그 음성으로 글을 고친다.
fn speak(controller: &'static Controller, pcm: &[f32], run: &Dictation, stop: &Abort) -> Result<(), String> {
    if !run.keyboard
        && let Some(order) = &run.fix
    {
        return fix(controller, pcm, run, order, stop);
    }
    let playback = Playback::new(pcm.to_vec(), run.realtime).until(stop);
    let words = || if run.keyboard { controller.view.typed() } else { controller.view.segments() };
    let last = words().iter().map(|s| s.id).max();
    if run.keyboard {
        play_on_keyboard(controller, &playback, stop)?;
    } else if !controller.play(playback, run.keep, run.save) {
        return Err("could not start".to_owned());
    }
    let started = Instant::now();
    wait(controller, stop, |s, segments| {
        !s.recording && !s.owes_words() && !segments.iter().any(|s| s.aligning || s.labeling)
    })?;
    // 이어 붙인 기록에는 사용자가 말한 글이 있을 수 있고, 그 글은 로그에 적으면 안 된다.
    let mut segments = words();
    segments.retain(|s| Some(s.id) > last);
    segments.iter().for_each(report);
    let total = |value: fn(&Segment) -> u64| segments.iter().map(value).sum::<u64>();
    let (audio_ms, wall_ms) = (total(|s| s.audio_ms), total(|s| s.wall_ms));
    let runs = controller.with_worker(|w| (w.partial_runs(), w.max_final_latency_ms()));
    let (partial_runs, latency_ms) = runs.unwrap_or_default();
    info!(
        "Verbatim",
        "AUTOTEST_RESULT segments={} audio={:.2}s wall={:.2}s rtfx={:.1} elapsed={:.2}s rss={}MB peakRss={}MB \
         partialRuns={partial_runs} maxFinalLatency={:.2}s",
        segments.len(),
        fmt::secs(audio_ms),
        fmt::secs(wall_ms),
        fmt::rtfx(audio_ms, wall_ms),
        started.elapsed().as_secs_f64(),
        platform::rss_bytes() >> 20,
        platform::peak_rss_bytes() >> 20,
        fmt::secs(latency_ms)
    );
    let texts = segments.iter().filter(|s| s.state == SegmentState::Done).map(|s| s.text.as_str());
    info!("Verbatim", "AUTOTEST_TEXT {}", text::join(texts).replace('\n', "\\n"));
    run.fix.as_ref().map_or(Ok(()), |order| fix(controller, pcm, run, order, stop))
}

/// 받은 음성 모델마다 받아쓴 글을 적는다. 견주는 화면을 열어 두면 화면에도 나온다.
fn compare(controller: &'static Controller, playback: Playback, stop: &Abort) -> Result<(), String> {
    if !controller.compare_with(move || Ok(playback), true) {
        return Err("could not start".to_owned());
    }
    let finished = |s: &State, _: &[Segment]| s.comparison.as_ref().is_none_or(Comparison::finished);
    wait(controller, stop, finished).inspect_err(|_| controller.leave_unseen_comparison())?;
    let comparison = controller.view.read(|s| s.comparison.clone()).ok_or("it was stopped")?;
    for Take { model, stage } in comparison.takes {
        info!("Verbatim", "AUTOTEST_COMPARE {} {stage:?}", model.id);
    }
    Ok(())
}

/// 음성 키보드의 고치기 버튼으로 음성을 넣고, 들은 말 대신 `order`로 글을 고친다. 고친 글은 입력란에서 확인한다.
fn fix(
    controller: &'static Controller,
    pcm: &[f32],
    run: &Dictation,
    orders: &str,
    stop: &Abort,
) -> Result<(), String> {
    let mut answers = run.answer.iter().flat_map(|answers| answers.split('|'));
    for order in orders.split('|') {
        let mut playback = Some(Playback::new(pcm.to_vec(), run.realtime).until(stop));
        let answer = answers.next();
        let started = Instant::now();
        while !platform::fix_on_keyboard(&mut playback, order, answer, started.elapsed() > FIX_NEARBY) {
            go_on(stop)?;
            if started.elapsed() > KEYBOARD_WAIT {
                return Err("there was no text to fix".to_owned());
            }
        }
        let started = Instant::now();
        wait(controller, stop, |s, _| !s.recording && !s.owes_words())?;
        info!("Verbatim", "AUTOTEST_FIX order={order} elapsed={:.2}s", started.elapsed().as_secs_f64());
    }
    Ok(())
}

/// 구간 하나의 결과.
fn report(segment: &Segment) {
    let id = segment.id;
    info!(
        "Verbatim",
        "AUTOTEST_SEGMENT #{id} {} audio={:.2}s wall={:.2}s rtfx={:.1} text={}",
        format!("{:?}", segment.state).to_uppercase(),
        fmt::secs(segment.audio_ms),
        fmt::secs(segment.wall_ms),
        segment.rtfx(),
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

/// 시험에 쓸 모델을 연다. 녹음 중이면 먼저 멈추고, 그 글이 시험의 글로 로그에 적히지 않도록 전사가 끝날 때까지 기다린다.
///
/// 여는 도중에 시험을 멈추면 기다리지 않는다. 열던 것은 이어서 연다.
fn prepare(controller: &'static Controller, request: &Request, stop: &Abort) -> Result<Ready, String> {
    let settle = || {
        controller.settle_unless(|| stop.is_set());
        go_on(stop)
    };
    controller.stop();
    wait(controller, stop, |s, _| !s.recording && !s.owes_words())?;
    // NPU를 찾을 때까지 기다린다.
    settle()?;
    let device = match request.device.as_deref() {
        None => None,
        Some(key) => Some(Device::from_key(key).ok_or_else(|| format!("unknown device '{key}' (cpu, npu, gpu)"))?),
    };
    if device == Some(Device::Npu) && controller.view.read(|s| s.npu.is_none()) {
        return Err("this device has no NPU".to_owned());
    }
    controller.reopen_with(request.changes.iter().cloned(), device == Some(Device::Cpu));
    if request.recheck {
        controller.recheck_npu(controller.view.settings().model);
    }
    settle()?;
    controller.view.read(|s| s.ready().cloned().ok_or_else(|| format!("engine not ready: {:?}", s.engine)))
}

/// 음성 파일을 앱에서 고른 것처럼 받아쓴다. `save`가 아니면 기록을 지운다.
fn import(controller: &'static Controller, request: &Request, run: &Dictation, stop: &Abort) -> Result<(), String> {
    let path = sample_file(&controller.dirs.external, &run.sample)?;
    let file = File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    prepare(controller, request, stop)?;
    controller.set_packs(run.pack);
    let started = Instant::now();
    if !controller.import_file("자동 시험".to_owned(), file) {
        return Err("another file is being transcribed".to_owned());
    }
    let ours = controller.view.read(|s| s.importing.as_ref().map(|file| file.record));
    let going = |s: &State| ours.is_some() && s.importing.as_ref().map(|file| file.record) == ours;
    if let Err(e) = wait(controller, stop, |s, _| !going(s)) {
        if controller.view.read(going) {
            controller.stop_import();
            // 놓기 전에는 다음 파일을 받아쓰지 못한다.
            while controller.view.read(going) || controller.is_taken() {
                thread::sleep(GLANCE);
            }
        }
        // 가져오는 도중에 멈췄으면 기록이 없고, 앞의 파일이 마지막이다.
        let record = controller.last_import().filter(|record| Some(record.id) == ours && !run.save);
        record.into_iter().for_each(|record| controller.act(Command::DeleteRecord(record.id)));
        return Err(e);
    }
    let elapsed = started.elapsed().as_secs_f64();
    let record = controller.last_import().ok_or("nothing was written")?;
    record.segments.iter().for_each(report);
    let file = record.file.as_ref().ok_or("the record has no file")?;
    info!(
        "Verbatim",
        "AUTOTEST_IMPORT segments={} speakers={} length={:.2}s done={:.2}s whole={} elapsed={elapsed:.2}s rss={}MB",
        record.segments.len(),
        record.summary().speakers,
        fmt::secs(file.length_ms),
        fmt::secs(file.done_ms),
        file.done,
        platform::rss_bytes() >> 20
    );
    let texts = record.segments.iter().map(|segment| segment.text.as_str());
    info!("Verbatim", "AUTOTEST_TEXT {}", text::join(texts).replace('\n', "\\n"));
    if !run.save {
        controller.act(Command::DeleteRecord(record.id));
    }
    Ok(())
}

/// `file:<이름>`이 가리키는 파일.
fn sample_file(external: &Path, key: &str) -> Result<PathBuf, String> {
    let known = Sample::ALL.iter().copied().map(Sample::key).collect::<Vec<_>>().join(", ");
    let name = key.strip_prefix("file:").filter(|name| !name.is_empty() && !name.contains(['/', '\\']));
    let name = name.ok_or_else(|| format!("unknown sample '{key}' ({known})"))?;
    Ok(external.join("autotest").join(name))
}

/// 내장 샘플이나, 앱 전용 외부 저장소의 `autotest` 폴더에 넣어 둔 음성 파일(`file:<이름>`)을 읽는다.
fn load_sample(external: &Path, key: &str, stop: &Abort) -> Result<Vec<f32>, String> {
    if let Some(sample) = Sample::from_key(key) {
        return Ok(samples::pcm(sample));
    }
    let file = sample_file(external, key)?;
    let fail = |e: &dyn Display| format!("{}: {e}", file.display());
    let started = Instant::now();
    let mut source = platform::open_sound(File::open(&file).map_err(|e| fail(&e))?).map_err(|e| fail(&e))?;
    let told = source.length_ms();
    let (pcm, ended) = sound::read_all(&mut *source, || stop.is_set());
    go_on(stop)?;
    // 형식만 다른 두 파일의 소리가 같은지 로그만 보고 알 수 있게 한다.
    let sum = pcm.iter().fold(0u64, |sum, x| sum.wrapping_mul(31).wrapping_add(u64::from(x.to_bits())));
    let (samples, ms) = (pcm.len(), started.elapsed().as_millis());
    info!("Verbatim", "AUTOTEST_SOUND {key} samples={samples} sum={sum:016x} told={told:?} ended={ended:?} ms={ms}");
    Ok(pcm)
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
    use std::fs;

    use verbatim_core::{
        audio::{decode_wav, encode_pcm, samples_to_ms, wav_header},
        autotest::Extra,
        catalog::{self, Model},
        compare::{Compare, Stage},
        record::Source,
        settings::Change,
        state::Engine,
    };
    use verbatim_engine::asr::AsrOptions;

    use super::*;
    use crate::platform::Dirs;

    /// 저장소의 `models`에 있는 모델을 시험용 폴더에서도 보이게 한다. 여기에서 지워도 원본은 남는다.
    fn link(dirs: &Dirs, model: Model) {
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models").join(model.file_name);
        fs::hard_link(&original, dirs.models.join(model.file_name)).expect("the model has been downloaded");
    }

    fn test(controller: &'static Controller, sample: &str, changes: Vec<Change>) -> Vec<Segment> {
        let run = Dictation {
            sample: sample.to_owned(),
            realtime: false,
            keep: false,
            save: false,
            partial_budget: true,
            rare_partials: false,
            joined: None,
            keyboard: false,
            compare: false,
            import: false,
            pack: true,
            fix: None,
            answer: None,
            tidy: None,
        };
        // 고른 모델의 파일이 방금 생겼을 수 있으므로 설정이 그대로여도 다시 연다.
        let request = Request { run: Run::Dictation(run.clone()), device: None, recheck: true, changes };
        dictation(controller, &request, &run, &Abort::default()).unwrap();
        controller.view.segments()
    }

    fn start(models: &[Model], changes: impl IntoIterator<Item = Change>) -> (&'static Controller, tempfile::TempDir) {
        // 모델 파일을 hard link로 가져올 수 있도록 저장소와 같은 드라이브에 만든다.
        let temp = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../target")).unwrap();
        let folder = |name: &str| temp.path().join(name);
        let dirs = Dirs {
            files: folder("files"),
            external: folder("external"),
            models: folder("models"),
            native_libs: folder("libs"),
        };
        fs::create_dir_all(&dirs.files).unwrap();
        fs::create_dir_all(&dirs.models).unwrap();
        models.iter().for_each(|&model| link(&dirs, model));
        let controller = Controller::start(dirs, "1.0.0");
        controller.change(changes);
        controller.settle();
        (controller, temp)
    }

    fn say(controller: &'static Controller, sample: Sample, resume: bool) {
        assert!(controller.play(Playback::new(samples::pcm(sample), false), resume, true));
        controller.view.wait(|s, _| !s.recording);
    }

    /// 버려진 구간을 계속 기다리면 끝나지 않으므로 시간을 제한한다.
    fn wait(controller: &Controller) {
        let started = Instant::now();
        while controller.busy() {
            assert!(started.elapsed() < Duration::from_secs(1800), "{:?}", controller.view.segments());
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// 전사가 끝나기 전에 새로 말하고, 버리고, 모델을 다시 열어도 앞서 한 말은 남는다.
    #[test]
    #[ignore = "needs model files"]
    fn a_dictation_is_finished_whatever_happens_next() {
        let qwen = Model::by_id("qwen3-asr-0.6b-q8_0").unwrap();
        let changes = [Change::Model(qwen), Change::Diarize(true), Change::WordTimestamps(true)];
        let (controller, _temp) = start(&[qwen, catalog::ALIGNER, catalog::DIARIZER], changes);
        let first = |controller: &Controller| {
            let records = controller.saved_records();
            records.into_iter().rev().find(|r| r.segments.iter().any(|s| s.text.contains("콘서트"))).unwrap()
        };

        // 음성 키보드로 새로 말하고 버린다. 앞의 글에는 단어 타임스탬프와 화자가 있다.
        say(controller, Sample::Ko10, false);
        assert!(
            controller.listen_for_keyboard(true, true, Some(Playback::new(samples::pcm(Sample::En26), true))).is_some()
        );
        assert_eq!(controller.view.read(|s| s.pending_finals), 1, "the first dictation is still being transcribed");
        controller.discard(Source::Keyboard);
        wait(controller);
        assert_eq!(controller.saved_records().len(), 1);
        let segment = first(controller).segments.remove(0);
        assert!(!segment.words.is_empty() && !segment.turns.is_empty(), "{segment:?}");

        // 말하는 도중에 모델을 다시 연다.
        let id = first(controller).id;
        assert!(controller.play(Playback::new(samples::pcm(Sample::Ko10), true), false, true));
        thread::sleep(Duration::from_secs(3));
        controller.recheck_npu(qwen);
        controller.settle();
        assert!(controller.view.read(|s| !s.recording && s.ready().is_some()) && !controller.busy());
        let record = controller.saved_records().into_iter().find(|r| r.id != id).unwrap();
        assert!(record.segments[0].text.contains("콘서트"), "{record:?}");
        assert_eq!(record.segments[0].turns.iter().map(|turn| turn.speaker).min(), Some(1));
    }

    /// 긴 음성을 한꺼번에 넣어 전사하는 중에도 1초쯤 안에 멈추고, 그 뒤의 시험은 그대로 된다.
    #[test]
    #[ignore = "needs model files"]
    fn every_test_stops_within_a_second() {
        let (first, second) = (Model::by_id("nano-q8_0").unwrap(), Model::by_id("qwen3-asr-0.6b-q8_0").unwrap());
        let (controller, _temp) = start(&[first, second], [Change::Model(first), Change::Partials(false)]);
        let folder = controller.dirs.external.join("autotest");
        fs::create_dir_all(&folder).unwrap();
        let sound = samples::pcm(Sample::Ko26).repeat(6);
        let mut bytes = wav_header(sound.len() as u64).to_vec();
        encode_pcm(&sound, &mut bytes);
        fs::write(folder.join("long.wav"), bytes).unwrap();

        let text = |key: &str, value: &str| (key.to_owned(), Extra::Text(value.to_owned()));
        let flag = |key: &str, value| (key.to_owned(), Extra::Bool(value));
        let long = || vec![text("autotest", "file:long.wav"), flag("realtime", false), text("device", "cpu")];
        let with = |more| [long(), more].concat();
        type Busy = fn(&State) -> bool;
        let transcribing: Busy = |s| s.pending_finals > 0;
        let tests: [(&str, Vec<_>, Busy); 6] = [
            ("dictation", long(), transcribing),
            ("saved", with(vec![flag("save", true)]), transcribing),
            ("realtime", vec![text("autotest", "file:long.wav")], |s| s.recording),
            ("import", with(vec![flag("import", true)]), |s| s.importing.as_ref().is_some_and(|f| f.done_ms > 0)),
            ("compare", with(vec![flag("compare", true)]), |s| s.comparison.as_ref().is_some_and(|c| !c.listening)),
            ("bench", vec![("bench".to_owned(), Extra::Int(60)), ("benchIdle".to_owned(), Extra::Int(0))], |s| {
                s.benchmarking && s.ready().is_some()
            }),
        ];
        for (name, extras, busy) in tests {
            controller.run_autotest(&extras.into_iter().collect());
            controller.view.wait(|s, _| busy(s));
            thread::sleep(Duration::from_millis(300));
            assert!(!controller.autotests.is_idle(), "{name} has ended by itself");
            let asked = Instant::now();
            controller.run_autotest(&Extras::from([flag("stop", true)]));
            while !controller.autotests.is_idle() {
                thread::sleep(Duration::from_millis(1));
            }
            println!("{name}: {:?}", asked.elapsed());
            assert!(asked.elapsed() < Duration::from_millis(1_500), "{name}: {:?}", asked.elapsed());
            assert!(controller.view.segments().is_empty() && controller.saved_records().is_empty(), "{name}");
            assert!(controller.view.read(|s| s.importing.is_none() && s.comparison.is_none() && !s.benchmarking));
        }

        // 멈추면서 부탁한 시험은 끝까지 실행한다.
        controller.run_autotest(&long().into_iter().collect());
        controller.view.wait(|s, _| s.pending_finals > 0);
        let next = [flag("stop", true), text("autotest", "ko-10s"), flag("realtime", false), flag("save", true)];
        controller.run_autotest(&Extras::from(next));
        let started = Instant::now();
        while controller.saved_records().iter().all(|record| record.segments.is_empty()) {
            assert!(started.elapsed() < Duration::from_secs(120));
            thread::sleep(Duration::from_millis(20));
        }
        assert!(controller.saved_records()[0].segments[0].text.contains("콘서트"));
    }

    /// 고른 파일을 실제 모델로 끝까지 받아쓴다. 그 사이에 말한 글은 파일을 기다리지 않는다.
    #[test]
    #[ignore = "needs model files"]
    fn a_file_is_transcribed_with_its_speakers() {
        let changes = [Change::Model(catalog::ALIGNER), Change::Language(None), Change::Diarize(true)];
        let (controller, _temp) = start(&[catalog::ALIGNER, catalog::DIARIZER], changes);
        // 두 사람이 번갈아 말한다.
        let (korean, english) = (samples::pcm(Sample::Ko26), samples::pcm(Sample::En26));
        let sound = [&korean[..], &english, &korean, &english].concat();
        let folder = controller.dirs.external.join("autotest");
        fs::create_dir_all(&folder).unwrap();
        let mut bytes = wav_header(sound.len() as u64).to_vec();
        encode_pcm(&sound, &mut bytes);
        fs::write(folder.join("two.wav"), bytes).unwrap();
        let import = |name: &str| controller.import_file(name.to_owned(), File::open(folder.join("two.wav")).unwrap());

        assert!(import("두 사람.wav") && !import("또 하나.wav"), "one file at a time");
        controller.view.wait(|s, _| s.importing.as_ref().is_some_and(|file| file.done_ms > 0));
        // 파일을 다 받아쓰기 전에 말한 글이 먼저 확정된다.
        say(controller, Sample::Ko10, false);
        controller.view.wait(|s, segments| !s.recording && !s.owes_words() && !segments.is_empty());
        assert!(controller.view.read(|s| s.importing.is_some()), "the file is not finished yet");
        assert!(controller.view.segments().iter().any(|s| s.text.contains("콘서트")));
        controller.view.wait(|s, _| s.importing.is_none());

        let record = controller.last_import().unwrap();
        record.segments.iter().for_each(|s| println!("{:?} {}", s.at_ms, s.text));
        let file = record.file.clone().unwrap();
        assert!(file.done && file.length_ms == samples_to_ms(sound.len()) && file.done_ms == file.length_ms);
        assert_eq!(record.summary().speakers, 2);
        // 빠지거나 두 번 적힌 곳이 없다.
        let half = |from: usize| record.segments.iter().filter(move |s| s.at_ms.unwrap() / 26_000 / 2 == from as u64);
        let text = |from| half(from).map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
        assert!(!text(0).is_empty() && !text(1).is_empty());
        assert!(record.segments.windows(2).all(|pair| pair[0].at_ms < pair[1].at_ms));
        assert!(record.segments.iter().all(|s| !s.words.is_empty() && !s.turns.is_empty()));
        // 푼 소리가 기록과 함께 남고, 구간의 자리가 그 소리를 가리킨다.
        assert_eq!(record.tape_ms, file.length_ms);
        let kept = controller.dirs.files.join(format!("audio/{}/1.wav", record.id));
        let kept = decode_wav(&fs::read(kept).unwrap()).unwrap();
        assert!(kept.len() == sound.len() && kept.iter().zip(&sound).all(|(a, b)| (a - b).abs() < 1e-3));
        // 같은 녹음에서 화자를 다시 나눠도 두 사람이고, 글은 그대로다.
        controller.act(Command::DivideAgain(record.id));
        assert!(controller.view.read(|s| s.importing.as_ref().is_some_and(|file| file.dividing)));
        controller.view.wait(|s, _| s.importing.is_none());
        let divided = controller.saved_records().into_iter().find(|kept| kept.id == record.id).unwrap();
        let text = |record: &verbatim_core::record::Record| {
            record.segments.iter().map(|segment| segment.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!((divided.summary().speakers, text(&divided)), (2, text(&record)));
        // 화자 구분 모델과 파일을 닫은 뒤에 사본을 지운다.
        let gone = || !controller.dirs.files.join("importing").exists();
        assert!((0..100).any(|_| gone() || (thread::sleep(Duration::from_millis(100)), false).1), "the copy is gone");
        // 파일의 글은 목록에 있고 사용량에는 없다.
        assert!(controller.saved_records().iter().any(|saved| saved.id == record.id));
    }

    /// 모델을 여는 동안 한 말도 첫마디부터 남는다.
    #[test]
    #[ignore = "needs model files"]
    fn words_said_while_the_model_opens_are_kept() {
        let (controller, _temp) = start(&[catalog::ALIGNER], [Change::Model(catalog::ALIGNER), Change::Diarize(false)]);
        // 조용한 앞부분을 떼어, 누르자마자 말한 것처럼 만든다.
        let pcm = samples::pcm(Sample::Ko10).split_off(28_000);
        for realtime in [true, false] {
            controller.recheck_npu(catalog::ALIGNER);
            controller.view.wait(|s, _| matches!(s.engine, Engine::Loading { .. }));
            assert!(controller.play(Playback::new(pcm.clone(), realtime), false, true));
            assert!(controller.view.read(|s| s.ready().is_none()), "the model is still opening");
            if !realtime {
                controller.view.wait(|s, _| !s.recording);
                assert!(
                    controller.view.read(|s| s.held && s.ready().is_none()),
                    "the words are said before it is open"
                );
            }
            wait(controller);
            let segments = controller.view.segments();
            assert!(segments[0].text.starts_with("에어로"), "{segments:?}");
            assert!(segments[0].text.contains("콘서트"), "{segments:?}");
        }
    }

    /// 말하는 중에 멈추면 말끝까지 조금 더 듣고, 그동안 다시 시작해도 앞의 말이 남는다.
    #[test]
    #[ignore = "needs model files"]
    fn the_end_of_the_speech_is_heard_after_stopping() {
        let (controller, _temp) = start(&[catalog::ALIGNER], [Change::Model(catalog::ALIGNER), Change::Diarize(false)]);
        let pcm = samples::pcm(Sample::Ko10).split_off(28_000);
        assert!(controller.play(Playback::new(pcm.clone(), true), false, true));
        let started = Instant::now();
        thread::sleep(Duration::from_secs(2));
        controller.stop();
        let stopped = started.elapsed().as_millis() as u64;
        assert!(controller.play(Playback::new(pcm, false), true, true), "it starts again at once");
        assert!(started.elapsed().as_millis() as u64 >= stopped + 300, "the first one was still being heard");
        wait(controller);
        let segments = controller.view.segments();
        assert_eq!(segments.len(), 2, "{segments:?}");
        // 떼고 남은 음성에서 말은 0.93초에 시작하고, 구간은 그보다 0.25초 앞에서 시작한다.
        assert!(segments[0].audio_ms + 680 >= stopped + 300, "{stopped} {segments:?}");
        assert!(segments[1].text.contains("콘서트"), "{segments:?}");
    }

    /// 두 사람이 말하기를 마치면 앱이 저절로 녹음 전체에서 화자를 다시 나누고, 글은 그대로다.
    #[test]
    #[ignore = "needs model files"]
    fn a_finished_talk_is_divided_again_by_itself() {
        let changes = [Change::Model(catalog::ALIGNER), Change::Language(None), Change::Diarize(true)];
        let (controller, _temp) = start(&[catalog::ALIGNER, catalog::DIARIZER], changes);
        controller.set_visible(true);
        let (korean, english) = (samples::pcm(Sample::Ko26), samples::pcm(Sample::En26));
        assert!(controller.speak(Playback::new([&korean[..], &english, &korean].concat(), false), false));
        wait(controller);
        let text = |record: &verbatim_core::record::Record| {
            record.segments.iter().map(|segment| segment.text.clone()).collect::<Vec<_>>()
        };
        let first = controller.saved_records().remove(0);
        println!("waiting={:?} speakers={}", first.owed, first.summary().speakers);
        assert!(first.summary().speakers > 1 && first.tape_ms > 60_000);
        // 시작한 것을 보지 못하고 이미 끝났을 수 있으므로, 더 기다리지 않는 것만 본다.
        let started = Instant::now();
        let ended = loop {
            let record = controller.saved_records().remove(0);
            if record.owed.is_none() && controller.view.read(|s| s.redividing.is_none()) {
                break record;
            }
            assert!(started.elapsed() < Duration::from_secs(120), "{:?}", record.owed);
            thread::sleep(GLANCE);
        };
        println!("divided={} in {:?}", ended.divided.is_some(), started.elapsed());
        assert_eq!((ended.summary().speakers, text(&ended)), (2, text(&first)));
    }

    /// 녹음을 다시 받아쓰면 새 기록이 생기고, 앞의 기록과 녹음은 그대로다. 앞의 것을 지워도 녹음은 남는다.
    #[test]
    #[ignore = "needs model files"]
    fn a_recording_is_transcribed_again_into_a_new_record() {
        let (controller, temp) = start(&[catalog::ALIGNER], [Change::Model(catalog::ALIGNER), Change::Diarize(false)]);
        assert!(controller.speak(Playback::new(samples::pcm(Sample::Ko26), false), false));
        wait(controller);
        let first = controller.saved_records().remove(0);
        controller.act(Command::TranscribeAgain { record: first.id, model: catalog::ALIGNER });
        assert_eq!(controller.view.read(|s| s.importing.clone()).unwrap().record, first.id + 1);
        // 받아쓰는 동안 또 시키면 하지 않는다.
        controller.act(Command::TranscribeAgain { record: first.id, model: catalog::ALIGNER });
        controller.view.wait(|s, _| s.importing.is_none());
        let records = controller.saved_records();
        assert_eq!(records.len(), 2, "{records:?}");
        let (again, kept) = (&records[0], &records[1]);
        assert_eq!(*kept, first);
        let file = again.file.as_ref().unwrap();
        assert_eq!((file.again, file.done, again.tape_ms), (Some(first.id), true, first.tape_ms));
        let text = |record: &verbatim_core::record::Record| {
            text::join(record.segments.iter().map(|segment| segment.text.as_str()))
        };
        assert!(
            text(again).chars().count() * 10 > text(&first).chars().count() * 9,
            "{} / {}",
            text(again),
            text(&first)
        );
        assert!(again.segments.iter().all(|segment| segment.at_ms.is_some_and(|at| at < again.tape_ms)));
        controller.act(Command::DeleteRecord(first.id));
        assert_eq!(controller.saved_records()[0].tape_ms, first.tape_ms);
        controller.act(Command::DeleteRecord(again.id));
        controller.set_visible(false);
        assert_eq!(fs::read_dir(temp.path().join("files/audio")).unwrap().count(), 0);
    }

    /// 다른 모델을 골라 다시 받아써도 설정과 열려 있는 모델은 그대로이고, 도중에 말하면 쓰던 모델로 받아쓴다. 열지 못하면 아무것도 남지 않는다.
    #[test]
    #[ignore = "needs model files"]
    fn a_recording_is_transcribed_again_by_another_model() {
        let (used, other) = (Model::by_id("nano-q8_0").unwrap(), Model::by_id("qwen3-asr-0.6b-q8_0").unwrap());
        let (controller, _temp) = start(&[used, other], [Change::Model(used), Change::Diarize(false)]);
        assert!(controller.speak(Playback::new(samples::pcm(Sample::Ko26), false), false));
        wait(controller);
        let first = controller.saved_records().remove(0);
        assert_eq!(first.model, Some(used));
        let settings = controller.view.settings();
        let again = |model| {
            controller.act(Command::TranscribeAgain { record: first.id, model });
            controller.view.wait(|s, _| s.importing.is_none());
            assert_eq!(controller.view.settings(), settings);
            assert_eq!(controller.view.read(|s| s.ready().unwrap().model), used);
            assert!(controller.chosen_is_closed());
        };
        again(other);
        let records = controller.saved_records();
        assert_eq!((records.len(), records[0].model, &records[1]), (2, Some(other), &first));
        assert!(!records[0].segments.is_empty());

        // 여는 동안 말하기 시작한다.
        controller.act(Command::TranscribeAgain { record: first.id, model: other });
        assert!(controller.speak(Playback::new(samples::pcm(Sample::Ko10), false), false));
        controller.view.wait(|s, _| s.importing.is_none());
        wait(controller);
        let records = controller.saved_records();
        assert_eq!(records.len(), 4, "{records:?}");
        assert_eq!(records.iter().filter(|record| record.model == Some(used)).count(), 2);

        // 크기만 같고 읽을 수 없는 파일.
        let path = controller.dirs.models.join(other.file_name);
        fs::remove_dir_all(controller.dirs.models.join(format!("{}.packed", other.file_name))).unwrap();
        fs::remove_file(&path).unwrap();
        fs::File::create(&path).unwrap().set_len(other.size_bytes).unwrap();
        again(other);
        assert_eq!(controller.saved_records(), records);
        // 쓰던 모델로는 그대로 받아쓴다.
        again(used);
        assert_eq!(controller.saved_records().len(), 5);
    }

    /// 구간의 자리에서 들리는 말이 그 구간의 글과 같다. 모델이 열리기 전에 한 말과 이어서 한 말도 같다.
    #[test]
    #[ignore = "needs model files"]
    fn the_recording_says_what_the_segments_say() {
        let (controller, temp) = start(&[catalog::ALIGNER], [Change::Model(catalog::ALIGNER), Change::Diarize(false)]);
        // 앞에 7초의 침묵이 있는 말과 바로 시작하는 말.
        let late = [vec![0.0; 7 * SAMPLE_RATE], samples::pcm(Sample::Ko10)].concat();
        let soon = samples::pcm(Sample::Ko10).split_off(28_000);
        assert!(controller.speak(Playback::new(late.clone(), false), false));
        wait(controller);
        controller.recheck_npu(catalog::ALIGNER);
        controller.view.wait(|s, _| matches!(s.engine, Engine::Loading { .. }));
        assert!(controller.speak(Playback::new(soon.clone(), false), true));
        assert!(controller.view.read(|s| s.ready().is_none()), "the model is still opening");
        wait(controller);
        assert!(controller.speak(Playback::new(late.clone(), false), true));
        wait(controller);

        let record = controller.saved_records().remove(0);
        assert_eq!(record.segments.len(), 3, "{record:?}");
        let path = temp.path().join(format!("files/audio/{}/1.wav", record.id));
        let sound = decode_wav(&fs::read(path).unwrap()).unwrap();
        // 말 뒤에 1초의 침묵이 붙는다. 침묵까지 그대로 적는다.
        assert_eq!(sound.len(), 2 * late.len() + soon.len() + 3 * SAMPLE_RATE);
        assert_eq!(record.tape_ms, samples_to_ms(sound.len()));
        let options = AsrOptions { language: Some("ko".to_owned()), clean: true, ..AsrOptions::default() };
        for segment in &record.segments {
            let at = |ms: u64| ms as usize * SAMPLE_RATE / 1000;
            let start = at(segment.at_ms.unwrap());
            let said = controller
                .transcribe(&Abort::default(), &sound[start..start + at(segment.audio_ms)], &options)
                .unwrap()
                .text;
            assert_eq!(said, segment.said(), "{}", segment.id);
            assert!(said.contains("콘서트"), "{said}");
        }
    }

    /// 받은 모델마다 받아쓴 글은 자동 포맷을 끄고 받아쓴 것과 같고, 나가면 쓰던 모델이 다시 열린다.
    fn compares(controller: &'static Controller, models: &[Model]) {
        let used = controller.view.settings();
        let expected = models.iter().map(|&model| {
            let segments = test(controller, "ko-26s", vec![Change::Model(model), Change::Clean(false)]);
            text::join(segments.iter().map(|segment| segment.text.as_str()))
        });
        let expected: Vec<_> = expected.collect();
        controller.change([Change::Model(used.model), Change::Clean(used.clean)]);
        controller.settle();
        let records = controller.saved_records().len();
        let sample = || Playback::new(samples::pcm(Sample::Ko26), false);
        let finished = |state: &State| state.comparison.as_ref().is_some_and(Comparison::finished);

        // 저장해 둔 가중치가 없는 모델은 받아쓴 뒤에 저장한다.
        let packed = |model: &Model| controller.dirs.models.join(format!("{}.packed", model.file_name));
        models.iter().for_each(|model| fs::remove_dir_all(packed(model)).unwrap());

        // 이어서 다시 말할 수 있다.
        for _ in 0..2 {
            assert!(controller.compare_with(move || Ok(sample()), true));
            controller.view.wait(|state, _| finished(state));
            let takes = controller.view.read(|s| s.comparison.clone()).unwrap().takes;
            let texts: Vec<_> = takes
                .iter()
                .map(|take| match &take.stage {
                    Stage::Done { text, .. } => text.clone(),
                    stage => panic!("{}: {stage:?}", take.model.id),
                })
                .collect();
            assert_eq!(texts, expected);
            controller.settle();
            assert!(models.iter().all(|model| fs::read_dir(packed(model)).unwrap().count() > 0));
        }
        controller.act(Command::Compare(Compare::Leave));
        controller.settle();
        assert_eq!(controller.view.read(|s| s.ready().map(|ready| ready.model)), Some(used.model));

        // 다시 받아쓰는 모델을 골라 두어도 글은 같다.
        if let Some(&second) = models.iter().find(|&&model| model != used.model) {
            controller.change([Change::Second(Some(second))]);
            assert!(controller.compare_with(move || Ok(sample()), true));
            controller.view.wait(|state, _| finished(state));
            let takes = controller.view.read(|s| s.comparison.clone()).unwrap().takes;
            let same =
                |(take, text): (&Take, &String)| matches!(&take.stage, Stage::Done { text: said, .. } if said == text);
            assert!(takes.iter().zip(&expected).all(same), "{takes:?}");
            controller.settle();
            controller.act(Command::Compare(Compare::Leave));
            let segments = test(controller, "ko-10s", Vec::new());
            assert!(segments[0].text.contains("콘서트"), "{segments:?}");
            controller.change([Change::Second(None)]);
        }

        // 견주는 도중에 음성 키보드로 말하면 견주기를 멈추고, 한 말은 모두 받아쓴다.
        assert!(controller.compare_with(move || Ok(sample()), true));
        controller.view.wait(|state, _| state.comparison.as_ref().is_some_and(Comparison::running));
        let playback = Playback::new(samples::pcm(Sample::Ko10), false);
        assert!(controller.listen_for_keyboard(false, true, Some(playback)).is_some());
        controller.view.wait(|state, _| !state.recording && !state.owes_words());
        assert_eq!(controller.view.read(|s| s.comparison.clone()), None);
        let typed = controller.view.typed();
        assert!(typed.iter().any(|segment| segment.text.contains("콘서트에")), "{typed:?}");
        assert_eq!(controller.saved_records().len(), records);
        controller.settle();
        assert_eq!(controller.view.read(|s| s.ready().map(|ready| ready.model)), Some(used.model));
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
            external: folder("external"),
            models: folder("models"),
            native_libs: folder("libs"),
        };
        fs::create_dir_all(&dirs.files).unwrap();
        let controller = Controller::start(dirs.clone(), "1.0.0");
        controller.settle();
        assert_eq!(controller.view.read(|s| s.engine.clone()), Engine::NoModel);
        assert!(!controller.play(Playback::new(Vec::new(), false), false, false));

        // 단어 타임스탬프를 직접 내는 모델.
        link(&dirs, catalog::ALIGNER);
        let segments = test(controller, "ko-10s", vec![Change::Model(catalog::ALIGNER), Change::Diarize(false)]);
        assert_eq!(segments.len(), 1);
        assert!(segments[0].text.contains("콘서트에"), "{}", segments[0].text);
        assert_eq!(segments[0].words.len(), segments[0].text.split_whitespace().count());

        // 정렬 모델이 단어 시각을 구하는 모델과 화자 구분.
        let qwen = Model::by_id("qwen3-asr-0.6b-q8_0").unwrap();
        link(&dirs, qwen);
        link(&dirs, catalog::DIARIZER);
        let segments = test(controller, "ko-26s", vec![Change::Model(qwen), Change::Diarize(true)]);
        compares(controller, &[catalog::ALIGNER, qwen]);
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
