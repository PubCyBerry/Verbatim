//! 음성 파일을 전사하고 단계마다 걸린 시간을 잰다.
//!
//! ```text
//! transcribe <model.gguf> <audio.wav> <language|auto> <clean|verbatim> <threads> [options]
//!   --range <start_ms> <end_ms>   transcribe a part of the file
//!   --runs <n>                    repeat and report the median (default 5)
//!   --partials <step_ms>          transcribe growing prefixes first, like the app does while listening
//!   --encoded                     read the encoder output from dec.enc_out.f32 instead of running the encoder
//!   --gpu <number|software>       run the model on a GPU of this PC (see the `gpu` example), Windows only
//!   --memory                      print the size of each part and the memory of the process
//!   --store <dir>                 keep the packed weights in this folder and read them from there
//!   --cold                        drop the packed weights from the page cache before opening, not on Windows
//!   --words                       also print the word timestamps
//! ```

use std::{env, fs, path::Path, sync::atomic::AtomicBool, time::Instant};

use verbatim_nn::{
    Result,
    cohere::{External, ExternalEncoder, Options, Output, Session, Style},
    kernels::cpu,
    transcript::Transcript,
};

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, wav, language, style, threads, options @ ..] = arguments.as_slice() else {
        return Err("usage: transcribe <model> <wav> <language|auto> <clean|verbatim> <threads> [options]".into());
    };
    let value = |name: &str, index: usize| -> Result<Option<usize>> {
        let Some(at) = options.iter().position(|option| option == name) else { return Ok(None) };
        Ok(Some(options.get(at + index).ok_or("missing value")?.parse()?))
    };
    let words = options.iter().any(|option| option == "--words");
    let memory = options.iter().any(|option| option == "--memory");
    let mut pcm = read_wav(&fs::read(wav)?)?;
    if let (Some(start), Some(end)) = (value("--range", 1)?, value("--range", 2)?) {
        pcm = pcm[start * 16..(end * 16).min(pcm.len())].to_vec();
    }

    let recorded = match options.iter().any(|option| option == "--encoded") {
        true => {
            let bytes = fs::read("dec.enc_out.f32")?;
            let values = bytes.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect();
            Some(Box::new(Recorded(values)) as Box<dyn ExternalEncoder>)
        }
        false => None,
    };
    let on_gpu = options.iter().position(|option| option == "--gpu");
    let external = match on_gpu {
        Some(at) => gpu(Path::new(model), options.get(at + 1).ok_or("missing GPU")?, threads.parse()?)?,
        None => External { encoder: recorded, decoder: None },
    };
    let store = options.iter().position(|option| option == "--store").map(|at| options.get(at + 1));
    let store = store.map(|dir| dir.ok_or("missing folder")).transpose()?;
    if options.iter().any(|option| option == "--cold") {
        cool(Path::new(store.ok_or("--cold needs --store")?))?;
    }
    let started = Instant::now();
    let mut session = Session::open_on(Path::new(model), threads.parse()?, external, store.map(Path::new))?;
    println!("opened in {:.0} ms, {} kernels", ms(started), cpu().name);
    if let Some(unsaved) = session.unsaved() {
        let started = Instant::now();
        unsaved.save()?;
        let saved = ms(started);
        let started = Instant::now();
        session.reopen()?;
        println!("saved the weights in {saved:.0} ms, reopened in {:.0} ms", ms(started));
    }
    if memory {
        println!("process after opening: {}", process_memory());
    }
    let language = (language != "auto").then_some(language.as_str());
    let options = Options {
        language,
        candidates: &[],
        split: false,
        said: "",
        said_samples: 0,
        style: if style == "clean" { Style::Clean } else { Style::Verbatim },
        words,
    };
    let stop = AtomicBool::new(false);

    if let Some(step) = value("--partials", 1)? {
        let quick = Options { words: false, ..options };
        for end in (step * 16..pcm.len()).step_by(step * 16) {
            let started = Instant::now();
            let result = session.transcribe(&pcm[..end], &quick, &stop)?;
            println!("{:6} ms  {}", end / 16, report(&result, ms(started)));
        }
        let started = Instant::now();
        let result = session.transcribe(&pcm, &options, &stop)?;
        println!(" final     {}", report(&result, ms(started)));
        println!("{}", result.text);
        if memory {
            show_memory(&mut session);
            // 화면을 가렸다가 돌아와 하는 첫 전사. 메모리에서 뺀 가중치를 다시 읽는다.
            for _ in 0..2 {
                let started = Instant::now();
                let result = session.transcribe(&pcm, &options, &stop)?;
                println!(" trimmed   {}", report(&result, ms(started)));
                session.trim();
            }
        }
        return Ok(());
    }

    let mut runs = Vec::new();
    for _ in 0..value("--runs", 1)?.unwrap_or(5) {
        // 앞의 결과를 초안으로 쓰지 않도록 다른 음성을 넣는다.
        session.transcribe(&[0.0; 1600], &Options { words: false, ..options }, &stop)?;
        let started = Instant::now();
        let result = session.transcribe(&pcm, &options, &stop)?;
        runs.push((ms(started), result));
    }
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (total, result) = &runs[runs.len() / 2];
    println!("median of {} runs: {}", runs.len(), report(result, *total));
    result.failures.iter().for_each(|failure| println!("failed: {failure}"));
    println!("{}", result.text);
    for word in &result.words {
        println!("{} {} {}", word.start_ms, word.end_ms, word.text);
    }
    Ok(())
}

/// `dir`의 파일을 page cache에서 내리고, 내리기 전과 뒤에 메모리에 있는 비율을 적는다. 시스템이 이 요청을 듣지 않을 수 있다.
#[cfg(unix)]
fn cool(dir: &Path) -> Result<()> {
    use std::os::fd::AsRawFd;

    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let file = fs::File::open(&path)?;
        // 아직 저장소에 쓰지 않은 것은 내려가지 않는다.
        file.sync_all()?;
        let before = cached(&file)?;
        // SAFETY: 열려 있는 파일이고, 길이 0은 파일의 끝까지를 뜻한다.
        unsafe { libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
        println!("{}: {before:.0}% in memory, {:.0}% after dropping", path.display(), cached(&file)?);
    }
    Ok(())
}

#[cfg(not(unix))]
fn cool(_: &Path) -> Result<()> {
    Err("--cold does not work on Windows".into())
}

/// 파일에서 메모리에 있는 부분의 비율(%).
#[cfg(unix)]
fn cached(file: &fs::File) -> Result<f64> {
    // SAFETY: 재는 동안 이 파일을 고치지 않는다.
    let map = unsafe { memmap2::Mmap::map(file)? };
    // SAFETY: 늘 있는 값이다.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
    let mut pages = vec![0u8; map.len().div_ceil(page)];
    // SAFETY: 연결한 범위만 묻고, 쪽마다 한 바이트를 받을 자리가 있다.
    if unsafe { libc::mincore(map.as_ptr().cast_mut().cast(), map.len(), pages.as_mut_ptr().cast()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let present = pages.iter().filter(|page| **page & 1 == 1).count();
    Ok(present as f64 * 100.0 / pages.len() as f64)
}

#[cfg(windows)]
fn gpu(model: &Path, which: &str, threads: usize) -> Result<External> {
    use verbatim_nn::{
        cohere::load_on_gpu,
        gguf::Gguf,
        gpu::{D3d12, adapters},
        kernels::Pool,
    };
    let started = Instant::now();
    let found = if which == "software" { Vec::new() } else { adapters()? };
    let open = || match which {
        "software" => D3d12::software(),
        number => D3d12::new(found.get(number.parse::<usize>()?).ok_or("no such GPU")?),
    };
    let external = load_on_gpu(open, &Gguf::open(model)?, &mut Pool::new(threads))?;
    println!("loaded on the GPU in {:.0} ms", ms(started));
    Ok(external)
}

#[cfg(not(windows))]
fn gpu(_: &Path, _: &str, _: usize) -> Result<External> {
    Err("GPUs are only used on Windows".into())
}

/// 저장해 둔 encoder의 출력. NPU가 encoder를 맡을 때처럼 CPU용 encoder를 열지 않는다. 단어 타임스탬프는 맞지 않는다.
struct Recorded(Vec<f32>);

impl ExternalEncoder for Recorded {
    fn encode(&mut self, _mel: &[f32], _heads: bool, out: &mut Output) -> Result<bool> {
        let values = self.0.get(..out.encoded.len()).ok_or("the recording is too short")?;
        out.encoded.copy_from_slice(values);
        Ok(true)
    }
}

fn show_memory(session: &mut Session) {
    let mb = |bytes: usize| bytes as f64 / f64::from(1 << 20);
    session.memory().iter().for_each(|(name, bytes)| println!("{:8.1} MB  {name}", mb(*bytes)));
    println!("process after transcribing: {}", process_memory());
    session.trim();
    println!("process after trimming: {}", process_memory());
}

/// Linux와 Android에서만 읽을 수 있다.
fn process_memory() -> String {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak = status.lines().find(|line| line.starts_with("VmHWM:")).unwrap_or_default();
    let peak = peak.split_whitespace().collect::<Vec<_>>().join(" ");
    let rollup = fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let wanted = ["Pss:", "Private_Clean:", "Private_Dirty:"];
    let lines = rollup.lines().filter(|line| wanted.iter().any(|name| line.starts_with(name)));
    let lines = lines.map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "));
    lines.chain([peak]).collect::<Vec<_>>().join(", ")
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

fn report(result: &Transcript, total: f64) -> String {
    let times = [result.times.mel, result.times.encoder, result.times.decoder, result.times.words];
    let [mel, encoder, decoder, words] = times.map(|time| time.as_secs_f64() * 1000.0);
    format!(
        "{total:.1} ms: mel {mel:.1}, encoder {encoder:.1}, decoder {decoder:.1} ({} tokens in {} passes), words {words:.1}",
        result.tokens, result.passes
    )
}

/// 16 kHz mono 16-bit WAV의 샘플.
fn read_wav(bytes: &[u8]) -> Result<Vec<f32>> {
    let mut at = 12;
    while let Some(header) = bytes.get(at..at + 8) {
        let size = u32::from_le_bytes(header[4..].try_into()?) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        if &header[..4] == b"data" {
            return Ok(body
                .as_chunks()
                .0
                .iter()
                .map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0)
                .collect());
        }
        at += 8 + size.next_multiple_of(2);
    }
    Err("the WAV file has no data".into())
}
