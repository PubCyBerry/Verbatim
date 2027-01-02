//! 행렬곱, 음성 모델, 언어 모델의 차례로 작은 것부터 실행한다.

use std::{
    env,
    io::stdin,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

use verbatim_core::{
    audio::SAMPLE_RATE,
    catalog,
    check::similarity,
    polish::{self, Tongue},
    rewrite::Writer as Kind,
    sample::Sample,
};
use verbatim_engine::{
    asr::{Asr, AsrOptions, Placement},
    check,
    gpu::{self, Gpu},
    samples,
    writer::{Keep, Writer},
};
use verbatim_nn::{
    gpu::{D3d12, Gpu as _, Inputs, Matrix, find, unfit},
    kernels::{self, Pool, Shared, Source, cores, cpu},
};

use crate::report::{Report, name};

/// 행렬 하나를 되풀이해 곱하는 수.
const REPEATS: usize = 9;
/// 행렬곱의 차이가 가장 큰 값의 이만큼을 넘으면 틀린 것으로 본다. 반올림의 차이는 이보다 훨씬 작다.
const WRONG: f32 = 1e-3;
const MIB: u64 = 1 << 20;
/// 받아쓴 글처럼 정리하게 하는 글. 토큰의 점수를 모두 읽어 와 고르므로 [`check::writer`]와 다른 길로 실행된다.
const SPOKEN: [&str; 10] = [
    "음 내일 회의는 세 시, 아니 네 시에 해요.",
    "그 보고서 그 보고서 금요일까지 보내 줘.",
    "마트에서 우유랑 계란이랑 두부 그리고 대파 좀 사 와 줘.",
    "창문은 닫지 말고 불은 꺼 주세요.",
    "은행에 들러 줘. 은행은 벌써 닫았겠다. 우체국에 들러 줘.",
    "세탁기가 자꾸 세탁기에서 물이 새는데 언제 오실 수 있나요?",
    "먼저 전원을 끄고 그다음에 뚜껑을 열고 마지막으로 필터를 꺼내세요.",
    "약은 하루에 두 번 아침이랑 저녁에 먹어야 돼.",
    "표는 어른 두 장이랑 아이 한 장이요. 아 잠깐만요, 아이 두 장이요.",
    "저기 이번 달에는 뭐 외식을 좀 줄이려고 하는데 혹시 도시락 같이 쌀 사람 있어요?",
];

/// 한 곳에서 전사한 결과. 글은 CPU의 것과 견주기만 하고 적지 않는다.
struct Heard {
    text: String,
    ms: u128,
}

pub fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let waits = !arguments.iter().any(|argument| argument == "--no-wait");
    let given = arguments.iter().find(|argument| !argument.starts_with("--")).map(PathBuf::from);
    let here = env::current_exe().ok().and_then(|path| Some(path.parent()?.to_owned()));
    let app = env::var_os("LOCALAPPDATA").map(|folder| PathBuf::from(folder).join("Verbatim"));
    let models: Vec<PathBuf> =
        given.into_iter().chain(here.clone()).chain(app.iter().map(|app| app.join("models"))).collect();
    let places: Vec<PathBuf> = here.into_iter().chain([env::temp_dir()]).collect();
    let hidden: Vec<PathBuf> = models.iter().cloned().chain(places.iter().cloned()).chain(env::home_dir()).collect();

    println!("이 PC의 GPU로 모델을 실행해 봅니다. 몇 분 걸립니다. 그동안 다른 프로그램은 닫아 두는 것이 좋습니다.\n");
    match Report::create(&places, &hidden) {
        Some(mut report) => {
            run(&mut report, &models);
            println!("\n결과를 적은 파일: {}", report.path.display());
            println!("PC와 GPU의 이름, 속도, 맞는지 여부만 들어 있습니다. 말한 글과 폴더의 경로는 없습니다.");
        }
        None => println!("결과를 적을 파일을 만들지 못했습니다. 실행 파일을 쓸 수 있는 폴더로 옮겨 주세요."),
    }
    if waits {
        println!("\nEnter를 누르면 닫힙니다.");
        _ = stdin().read_line(&mut String::new());
    }
}

fn run(report: &mut Report, models: &[PathBuf]) {
    report.line(format!("Verbatim GPU check {}", option_env!("VERBATIM_VERSION").unwrap_or("dev")));
    report.line(format!("Windows {}", windows().unwrap_or_else(|| "unknown".to_owned())));
    let processor = env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
    report.line(format!("CPU: {processor}, {} cores, {}", cores(), cpu().name));

    let found = part(report, "find the GPUs", |_| gpu::list()).unwrap_or_default();
    for (name, why) in unfit().unwrap_or_default() {
        report.line(format!("GPU not used: {name}: {why}"));
    }
    if found.is_empty() {
        report.line("No GPU can run the models");
        println!("이 PC에는 모델을 실행할 수 있는 GPU가 없습니다. 앱은 CPU로 받아씁니다.");
        return;
    }
    let path = |name: &str| models.iter().map(|folder| folder.join(name)).find(|path| path.is_file());
    // 작은 것부터 한다.
    let mut speech: Vec<_> = catalog::ALL.iter().filter(|model| model.fits_gpu()).collect();
    speech.sort_by_key(|model| model.size_bytes);
    let speech: Vec<PathBuf> = speech.into_iter().filter_map(|model| path(model.file_name)).collect();
    // 앱이 만든 파일이 있으면 그것을 쓴다.
    let writer = catalog::DEFAULT_WRITER.file_name;
    let writer = path(&format!("{writer}.bundle")).or_else(|| path(writer));
    if speech.is_empty() {
        report.line("No speech model was found. Only the multiplications are checked");
        println!("앱에서 음성 모델을 받은 뒤에 다시 실행하면 모델도 확인합니다.");
    }

    // 작은 것이 모두 끝난 뒤에 큰 것을 한다.
    for gpu in &found {
        describe(report, gpu);
        part(report, "multiply", |report| multiply(report, gpu));
    }
    for model in &speech {
        report.line(format!("\n[{}]", name(model)));
        let expected = part(report, "CPU", |report| hear(report, model, Placement::Cpu, None).map(|(_, heard)| heard));
        for gpu in &found {
            let expected = expected.as_ref();
            part(report, &gpu.name, |report| hear(report, model, Placement::Gpu(&gpu.id), expected).map(drop));
        }
    }
    if let Some(writer) = &writer {
        report.line(format!("\n[{}]", name(writer)));
        let tidied = part(report, "CPU", |report| edit(report, writer, None, None));
        for gpu in &found {
            let (speech, tidied) = (speech.last().map(|path| &**path), tidied.as_ref());
            part(report, &gpu.name, |report| edit_next_to(report, writer, speech, gpu, tidied));
        }
    }
    report.line("\nFinished");
}

/// `work`를 하고, 오류나 panic이면 까닭을 적는다. 시작할 때도 적어 PC가 멈추면 무엇을 하다 멈췄는지 남는다.
fn part<T>(report: &mut Report, what: &str, work: impl FnOnce(&mut Report) -> Result<T, String>) -> Option<T> {
    report.line(format!("- {what}"));
    match catch_unwind(AssertUnwindSafe(|| work(report))) {
        Ok(Ok(done)) => Some(done),
        Ok(Err(e)) => {
            report.line(format!("  FAILED: {e}"));
            None
        }
        Err(_) => {
            report.line("  FAILED: panicked");
            None
        }
    }
}

/// Windows의 버전. `ver`의 답은 언어마다 다르므로 숫자만 읽는다.
fn windows() -> Option<String> {
    let said = Command::new("cmd").args(["/c", "ver"]).output().ok()?.stdout;
    let said = String::from_utf8_lossy(&said).into_owned();
    said.split(|c: char| !c.is_ascii_digit() && c != '.').find(|part| part.matches('.').count() > 1).map(str::to_owned)
}

fn describe(report: &mut Report, gpu: &Gpu) {
    let kind = if gpu.integrated { "integrated" } else { "discrete" };
    report.line(format!("\nGPU: {} ({kind}), driver {}, id {}", gpu.name, gpu.driver, gpu.id));
    let room = gpu::room(&gpu.id).map_or_else(|e| e, |room| format!("{} MiB free", room / MIB));
    report.line(format!("  memory: {} MiB, {room}", gpu.memory / MIB));
}

/// 모델에서 가장 큰 행렬과 같은 크기를 곱해 CPU와 견준다.
fn multiply(report: &mut Report, gpu: &Gpu) -> Result<(), String> {
    let mut work = || -> verbatim_nn::Result<()> {
        let mut device = D3d12::new(&find(&gpu.id)?.ok_or("the GPU is gone")?)?;
        let mut pool = Pool::new(cores().min(8));
        for (four, rows, cols) in [(false, 3840, 1280), (true, 12288, 1536)] {
            let (block, bits) = if four { (16, 4) } else { (32, 8) };
            // 배율은 2의 -10제곱이다.
            let data: Vec<u8> = (0..rows * cols / 32)
                .flat_map(|i| [0x00, 0x14].into_iter().chain((0..block).map(move |k| (i * 7 + k * 13) as u8)))
                .collect();
            let sources = [(rows, if four { Source::Q4_0(&data) } else { Source::Q8_0(&data) })];
            let on_cpu = kernels::Matrix::pack(&mut pool, cols, &sources)?;
            let on_gpu = Matrix::load(&mut device, &mut pool, cols, &sources)?;
            for n in [1, 32, 325] {
                let mut x: Vec<f32> = (0..n * cols).map(|i| (i as f32 * 0.37).sin()).collect();
                let bytes: Vec<u8> = x.iter().flat_map(|value| value.to_le_bytes()).collect();
                let (from, out) = (device.buffer(bytes.len())?, device.buffer(n * rows * 4)?);
                let quantized = Inputs::new(&mut device, n * cols)?;
                let (mut expected, mut scratch) = (vec![0f32; n * rows], vec![0u8; on_cpu.scratch(n)]);
                let mut got = vec![0u8; n * rows * 4];
                let (mut cpu_times, mut gpu_times) = (Vec::new(), Vec::new());
                for _ in 0..REPEATS {
                    let start = Instant::now();
                    let (x, to, scratch) = (Shared::new(&mut x), Shared::new(&mut expected), Shared::new(&mut scratch));
                    // SAFETY: 배열은 이 함수에서만 쓰고 한 번에 한 행렬만 곱한다.
                    pool.run(&|worker| unsafe { on_cpu.mul(worker, x, n, to, scratch) });
                    cpu_times.push(start.elapsed().as_secs_f64() * 1e3);
                    device.upload(&from, 0, &bytes)?;
                    device.read(&from, 0, &mut [0; 4])?;
                    let start = Instant::now();
                    on_gpu.quantize(&mut device, &from, n, &quantized)?;
                    on_gpu.mul(&mut device, &quantized, n, &out)?;
                    device.read(&out, 0, &mut [0; 4])?;
                    gpu_times.push(start.elapsed().as_secs_f64() * 1e3);
                }
                device.read(&out, 0, &mut got)?;
                let got = got.as_chunks().0.iter().map(|bytes| f32::from_le_bytes(*bytes));
                let error = difference(&expected, got);
                let verdict = if error <= WRONG { "right" } else { "WRONG" };
                report.line(format!(
                    "  {bits}-bit {cols} x {rows}, {n} rows: {verdict} (difference {error:.1e}), CPU {:.2} ms, GPU {:.2} ms",
                    middle(cpu_times),
                    middle(gpu_times),
                ));
            }
        }
        Ok(())
    };
    work().map_err(|e| e.to_string())
}

/// 가장 큰 차이를 가장 큰 값으로 나눈 것. 수가 아닌 값이 있으면 무한대다.
fn difference(expected: &[f32], got: impl Iterator<Item = f32>) -> f32 {
    let largest = expected.iter().fold(f32::MIN_POSITIVE, |most, value| most.max(value.abs()));
    let error = |(a, b): (&f32, f32)| if b.is_finite() { (a - b).abs() / largest } else { f32::INFINITY };
    expected.iter().zip(got).map(error).fold(0.0, f32::max)
}

fn middle(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

/// 음성 모델을 열어 확인하고 26초 음성을 세 번 받아쓴다. 쉬게 한 뒤에도 한 번 더 한다.
fn hear(report: &mut Report, model: &Path, place: Placement, expected: Option<&Heard>) -> Result<(Asr, Heard), String> {
    let id = if let Placement::Gpu(id) = place { Some(id) } else { None };
    let start = Instant::now();
    let mut asr = Asr::open(model, cores().min(8), place)?;
    report.line(format!("  opened in {} ms", start.elapsed().as_millis()));
    if let Some(id) = id {
        report.line(format!("  {}", left(id)));
    }
    let result = check::run(&mut asr);
    let verdict = result.failure.map_or_else(|| "right".to_owned(), |why| format!("WRONG: {why}"));
    report.line(format!("  check: {verdict}, {} ms", result.wall_ms));

    let pcm = samples::pcm(Sample::Ko26);
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, ..AsrOptions::default() };
    let mut times = Vec::new();
    let mut text = String::new();
    for turn in 0..4 {
        if turn == 3 {
            asr.trim();
        }
        // 바로 앞과 같은 음성이면 계산한 것을 다시 쓰므로, 앞을 10 ms씩 더 잘라 다르게 한다.
        let pcm = &pcm[turn * SAMPLE_RATE / 100..];
        let start = Instant::now();
        let said = asr.transcribe(pcm, &options);
        times.push(start.elapsed().as_millis());
        if !said.usable() {
            return Err("the transcription failed".to_owned());
        }
        // CPU와 같은 음성으로 견준다.
        if turn == 0 {
            text = said.text;
        }
    }
    let mut line = format!("  26 s of speech: {} ms, {} ms after resting", times[..3].iter().min().unwrap(), times[3]);
    if let Some(expected) = expected {
        let same = similarity(&text, &expected.text) * 100.0;
        line += &format!(", CPU {} ms, {same:.1}% the same as the CPU", expected.ms);
    }
    report.line(line);
    if id.is_some() && !asr.on_gpu() {
        return Err("the GPU failed and the CPU took over".to_owned());
    }
    let ms = times[..3].iter().copied().min().unwrap();
    Ok((asr, Heard { text, ms }))
}

/// 자리가 있으면 음성 모델을 올려 둔 채 언어 모델도 올린다. 없으면 언어 모델만 올려 본다.
fn edit_next_to(
    report: &mut Report,
    writer: &Path,
    speech: Option<&Path>,
    gpu: &Gpu,
    expected: Option<&Tidied>,
) -> Result<(), String> {
    let mut asr = speech.map(|path| Asr::open(path, cores().min(8), Placement::Gpu(&gpu.id))).transpose()?;
    let room = gpu::room(&gpu.id).ok();
    let both = gpu::fits_writer(room);
    report.line(format!("  room next to the speech model: {both}, {}", left(&gpu.id)));
    if !both {
        asr = None;
    }
    edit(report, writer, Some(&gpu.id), expected)?;
    if let Some(asr) = &mut asr {
        let result = check::run(asr);
        let right = result.passed() && asr.on_gpu();
        report.line(format!("  the speech model afterwards: {}", if right { "right" } else { "WRONG" }));
    }
    Ok(())
}

/// 언어 모델을 열어 짧은 글을 고치게 하고, 받아쓴 글을 정리하게 한다. 고치는 것은 쉬게 한 뒤에 한 번 더 한다. `expected`는 CPU가 정리한
/// 것이다.
fn edit(report: &mut Report, model: &Path, id: Option<&str>, expected: Option<&Tidied>) -> Result<Tidied, String> {
    let (start, threads) = (Instant::now(), cores().min(8));
    let mut writer = match id {
        Some(id) => Writer::open_on_gpu(model, threads, id)?,
        None => Writer::open(model, threads, &Keep::default()).map_err(|e| format!("{e:?}"))?,
    };
    report.line(format!("  opened in {} ms", start.elapsed().as_millis()));
    if let Some(id) = id {
        report.line(format!("  {}", left(id)));
    }
    for when in ["", " after resting"] {
        let result = check::writer(&mut writer);
        let verdict = result.failure.map_or_else(|| "right".to_owned(), |why| format!("WRONG: {why}"));
        report.line(format!("  two edits{when}: {verdict}, {} ms", result.wall_ms));
        writer.trim();
    }
    let found = tidy(&mut writer)?;
    let mut line =
        format!("  {} dictations tidied: {} ms, {} ms the longest", found.texts.len(), found.ms, found.longest);
    if let Some(expected) = expected {
        let same = found.texts.iter().zip(&expected.texts).filter(|(one, other)| one == other).count();
        line += &format!(", CPU {} ms, {same} of {} the same as the CPU", expected.ms, expected.texts.len());
    }
    report.line(line);
    if id.is_some() && !writer.on_gpu() {
        return Err("the GPU failed and the CPU took over".to_owned());
    }
    Ok(found)
}

/// 정리한 글과 걸린 시간. 글은 CPU의 것과 견주기만 하고 적지 않는다.
struct Tidied {
    texts: Vec<String>,
    ms: u128,
    longest: u128,
}

/// [`SPOKEN`]을 앱처럼 정리한다. 지시문을 읽는 시간은 넣지 않는다.
fn tidy(writer: &mut Writer) -> Result<Tidied, String> {
    let opening = polish::opening(Kind::Gemma4, Tongue::Korean);
    writer.prepare(&opening, &|| false)?;
    let mut found = Tidied { texts: Vec::new(), ms: 0, longest: 0 };
    for said in SPOKEN {
        let start = Instant::now();
        let order = polish::order(Kind::Gemma4, said, Tongue::Korean);
        let done = writer.tidy(&opening, &order, said, &|| false).map_err(|e| format!("{e:?}"))?;
        let ms = start.elapsed().as_millis();
        found.texts.push(done.map_or_else(String::new, |done| done.text));
        found.ms += ms;
        found.longest = found.longest.max(ms);
    }
    Ok(found)
}

fn left(id: &str) -> String {
    gpu::room(id).map_or_else(|e| e, |room| format!("{} MiB free", room / MIB))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_numbers_are_wrong() {
        let expected = [1.0, -4.0];
        assert_eq!(difference(&expected, [1.0, -4.0].into_iter()), 0.0);
        assert_eq!(difference(&expected, [1.0, -3.0].into_iter()), 0.25);
        assert!(difference(&expected, [f32::NAN, -4.0].into_iter()) > WRONG);
        assert!(difference(&expected, [0.0, 0.0].into_iter()) > WRONG);
    }
}
