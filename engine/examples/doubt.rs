//! 폴더의 음성을 전사하고, 모델이 헷갈린 낱말과 그 자리에 쓸 뻔한 말을 적는다.
//!
//! ```text
//! doubt <model.gguf> <cpu|NPU directory> <wav folder> <threads>
//! ```
//!
//! 음성마다 JSON 한 줄을 표준 출력에, 걸린 시간의 합을 표준 오류에 쓴다. `from`과 `to`는 글자의 자리다.

use std::{env, error::Error, fs, path::Path, time::Instant};

use serde_json::json;
use verbatim_core::audio::SAMPLE_RATE;
use verbatim_engine::{
    asr::{Asr, AsrOptions, Placement},
    npu,
};

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, place, folder, threads] = arguments.as_slice() else {
        return Err("usage: doubt <model.gguf> <cpu|NPU directory> <wav folder> <threads>".into());
    };
    let (model, threads) = (Path::new(model), threads.parse()?);
    let mut asr = match place.as_str() {
        "cpu" => Asr::open(model, threads, Placement::Cpu)?,
        directory => {
            eprintln!("{}", npu::init(&env::current_dir()?)?.name);
            Asr::open(model, threads, Placement::Npu(Path::new(directory)))?
        }
    };
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, words: true, ..AsrOptions::default() };
    let mut files: Vec<_> =
        fs::read_dir(folder)?.map(|file| file.map(|file| file.path())).collect::<std::io::Result<_>>()?;
    files.retain(|file| file.extension().is_some_and(|extension| extension == "wav"));
    files.sort();
    let (mut writing, mut decoding, mut doubting, mut samples, mut found) = (0.0, 0.0, 0.0, 0, 0);
    let (mut sure, mut wasted) = (0, 0.0);
    for file in &files {
        let pcm = read_wav(&fs::read(file)?)?;
        let started = Instant::now();
        let result = asr.transcribe(&pcm, &options);
        if !result.usable() {
            return Err(format!("{}: {}", file.display(), result.status()).into());
        }
        writing += started.elapsed().as_secs_f64();
        let started = Instant::now();
        let doubts = asr.doubts(&result.text, &|_| Vec::new());
        let spent = started.elapsed().as_secs_f64();
        doubting += spent;
        if doubts.is_empty() {
            (sure, wasted) = (sure + 1, wasted + spent);
        }
        decoding += f64::from(result.decode_ms) / 1e3;
        samples += pcm.len();
        found += doubts.len();
        let place = |byte: usize| result.text[..byte].chars().count();
        let spots: Vec<_> = doubts
            .iter()
            .map(|doubt| {
                let others = doubt.others.iter().map(|other| json!({ "word": other.text, "score": -other.gap }));
                json!({
                    "from": place(doubt.range.start),
                    "to": place(doubt.range.end),
                    "word": &result.text[doubt.range.clone()],
                    "margin": doubt.margin,
                    "others": others.collect::<Vec<_>>(),
                })
            })
            .collect();
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        println!("{}", json!({ "name": name, "text": result.text, "spots": spots }));
    }
    let seconds = samples as f64 / SAMPLE_RATE as f64;
    eprintln!(
        "{} files, {seconds:.0} s of speech: transcribed in {writing:.1} s (decoder {decoding:.1} s), {found} doubts in {doubting:.1} s ({wasted:.2} s for {sure} files without any)",
        files.len()
    );
    Ok(())
}

fn read_wav(bytes: &[u8]) -> Result<Vec<f32>, Box<dyn Error>> {
    let at = bytes.windows(4).position(|part| part == b"data").ok_or("no samples")? + 8;
    let samples = bytes[at..].as_chunks().0.iter().map(|&two| f32::from(i16::from_le_bytes(two)) / 32768.0);
    Ok(samples.collect())
}
