//! 폴더의 음성을 전사하고, 사전의 단어로도 들리는 자리를 되물어 바꾼 글을 적는다.
//!
//! ```text
//! recheck <model.gguf> <threads> <wav folder> <words.txt>...
//! ```
//!
//! 단어 목록은 한 줄에 단어 하나다. 목록과 음성마다 JSON 한 줄을 표준 출력에 쓴다. `set`은 목록의 파일 이름, `text`는 받아쓴 글, `put`은
//! 바꾼 글, `offers`는 저절로 바꾸지 않고 물어볼 말, `doubted`는 바꾼 뒤에도 헷갈린 낱말이다. 걸린 시간의 평균을 표준 오류에 쓴다.

use std::{env, error::Error, fs, path::Path, time::Instant};

use serde_json::json;
use verbatim_engine::asr::{Asr, AsrOptions, Placement};

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, threads, folder, lists @ ..] = arguments.as_slice() else {
        return Err("usage: recheck <model.gguf> <threads> <wav folder> <words.txt>...".into());
    };
    let mut asr = Asr::open(Path::new(model), threads.parse()?, Placement::Cpu)?;
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, words: true, ..AsrOptions::default() };
    let mut files: Vec<_> =
        fs::read_dir(folder)?.map(|file| file.map(|file| file.path())).collect::<std::io::Result<_>>()?;
    files.retain(|file| file.extension().is_some_and(|extension| extension == "wav"));
    files.sort();
    let stem = |path: &Path| path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    for list in lists.iter().map(Path::new) {
        let words = fs::read_to_string(list)?;
        let words: Vec<_> = words.lines().map(str::trim).filter(|word| !word.is_empty()).map(str::to_owned).collect();
        let (mut writing, mut putting, mut asking, mut changed) = (0.0, 0.0, 0.0, 0);
        for file in &files {
            let pcm = read_wav(&fs::read(file)?)?;
            let started = Instant::now();
            let plain = asr.transcribe(&pcm, &options);
            writing += started.elapsed().as_secs_f64();
            let started = Instant::now();
            let put = asr.transcribe(&pcm, &AsrOptions { retry: true, vocabulary: words.clone(), ..options.clone() });
            putting += started.elapsed().as_secs_f64();
            for result in [&plain, &put] {
                if !result.usable() {
                    return Err(format!("{}: {}", file.display(), result.status()).into());
                }
            }
            asking += put.retry_ms as f64 / 1e3;
            changed += usize::from(plain.text != put.text);
            // 바꾼 글에서도 나머지 헷갈린 낱말을 찾을 수 있다.
            let doubts = asr.doubts(&put.text, &[]);
            let doubted: Vec<_> = doubts.iter().map(|doubt| &put.text[doubt.range.clone()]).collect();
            let offers: Vec<_> = put.offers.iter().map(|offer| [&offer.heard, &offer.text]).collect();
            println!(
                "{}",
                json!({ "set": stem(list), "name": stem(file), "text": plain.text, "put": put.text, "offers": offers, "doubted": doubted })
            );
        }
        let ms = |seconds: f64| seconds / files.len() as f64 * 1e3;
        eprintln!(
            "{}: {} words, {} files, {changed} changed; per file: transcribe {:.1} ms, with the words {:.1} ms (asking {:.1} ms)",
            stem(list),
            words.len(),
            files.len(),
            ms(writing),
            ms(putting),
            ms(asking)
        );
    }
    Ok(())
}

fn read_wav(bytes: &[u8]) -> Result<Vec<f32>, Box<dyn Error>> {
    let at = bytes.windows(4).position(|part| part == b"data").ok_or("no samples")? + 8;
    let samples = bytes[at..].as_chunks().0.iter().map(|&two| f32::from(i16::from_le_bytes(two)) / 32768.0);
    Ok(samples.collect())
}
