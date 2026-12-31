//! TinyASR 모델로 음성 파일들을 전사하고 걸린 시간을 잰다.
//!
//! ```text
//! tiny <model.tzf> <threads> <list.txt | audio.wav>...
//! ```
//!
//! `list.txt`에는 음성 파일의 경로가 한 줄에 하나씩 있다. 파일마다 이름, 음성의 길이(ms), 걸린 시간(ms), 글을 탭으로 나눠 적는다.

use std::{env, fs, sync::atomic::AtomicBool, time::Instant};

use verbatim_nn::{Result, kernels::cpu, tiny::Session};

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, threads, files @ ..] = &arguments[..] else {
        return Err("usage: tiny <model.tzf> <threads> <list.txt | audio.wav>...".into());
    };
    let started = Instant::now();
    let mut session = Session::new(fs::read(model)?, threads.parse()?)?;
    let (opened, size) = (started.elapsed().as_millis(), session.size() >> 20);
    eprintln!("opened in {opened} ms, {size} MB of weights, {} kernels", cpu().name);
    let stop = AtomicBool::new(false);
    for file in files {
        let list = if file.ends_with(".txt") { fs::read_to_string(file)? } else { file.clone() };
        for wav in list.lines() {
            let pcm = read_wav(&fs::read(wav)?)?;
            let started = Instant::now();
            let out = session.transcribe(&pcm, &stop)?;
            let ms = started.elapsed().as_millis();
            println!("{wav}\t{}\t{ms}\t{}", pcm.len() / 16, out.text);
            let times =
                [out.times.mel, out.times.encoder, out.times.decoder].map(|time| time.as_micros() as f32 / 1000.0);
            if out.unwritten {
                eprintln!("  speech without a text: {wav}");
            }
            eprintln!("  mel {:.1}, encoder {:.1}, decoder {:.1} ms", times[0], times[1], times[2]);
        }
    }
    Ok(())
}

/// 16 kHz mono 16-bit WAV의 샘플.
fn read_wav(bytes: &[u8]) -> Result<Vec<f32>> {
    let at = bytes.windows(4).position(|name| name == b"data").ok_or("the WAV file has no data")? + 8;
    let samples = bytes.get(at..).ok_or("the WAV file has no data")?.as_chunks().0;
    Ok(samples.iter().map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0).collect())
}
