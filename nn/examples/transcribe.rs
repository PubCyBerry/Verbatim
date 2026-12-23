//! 음성 파일을 전사하고 단계마다 걸린 시간을 잰다.
//!
//! ```text
//! transcribe <model.gguf> <audio.wav> <language|auto> <clean|verbatim> <threads> [options]
//!   --range <start_ms> <end_ms>   transcribe a part of the file
//!   --runs <n>                    repeat and report the median (default 5)
//!   --partials <step_ms>          transcribe growing prefixes first, like the app does while listening
//!   --words                       also print the word timestamps
//! ```

use std::{env, fs, path::Path, sync::atomic::AtomicBool, time::Instant};

use verbatim_nn::{
    Result,
    cohere::{Options, Session, Style, Transcript},
    kernels::cpu,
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
    let mut pcm = read_wav(&fs::read(wav)?)?;
    if let (Some(start), Some(end)) = (value("--range", 1)?, value("--range", 2)?) {
        pcm = pcm[start * 16..(end * 16).min(pcm.len())].to_vec();
    }

    let started = Instant::now();
    let mut session = Session::open(Path::new(model), threads.parse()?, None)?;
    println!("opened in {:.0} ms, {} kernels", ms(started), cpu().name);
    let language = (language != "auto").then_some(language.as_str());
    let options = Options { language, style: if style == "clean" { Style::Clean } else { Style::Verbatim }, words };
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
    println!("{}", result.text);
    for word in &result.words {
        println!("{} {} {}", word.start_ms, word.end_ms, word.text);
    }
    Ok(())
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
