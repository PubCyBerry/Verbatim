//! transcribe.cpp로 전사하고 그 결과를 기준값으로 쓴다. verbatim-nn의 시험이 이 값과 비교한다.
//!
//! ```text
//! nn_ref <model.gguf> <audio.wav> <language|auto> <clean|verbatim> <threads> [start_ms end_ms] [--vocabulary a,b,...]
//! ```
//!
//! 환경 변수 `TRANSCRIBE_DUMP_DIR`를 정하면 라이브러리가 그 폴더에 중간 결과를 함께 남긴다. 결과는 그 폴더의
//! `result.txt`에도 쓴다. 첫 줄은 글, 나머지 줄은 단어의 시작과 끝(ms)과 글자다.

use std::{env, fmt::Write, fs, path::Path};

use verbatim_core::audio::{SAMPLE_RATE, decode_wav};
use verbatim_engine::{
    asr::{Asr, AsrOptions, Placement},
    runtime,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let vocabulary = arguments.iter().position(|argument| argument == "--vocabulary");
    let (arguments, vocabulary) = arguments.split_at(vocabulary.unwrap_or(arguments.len()));
    let [model, wav, language, style, threads, range @ ..] = arguments else {
        return Err("usage: nn_ref <model> <wav> <language|auto> <clean|verbatim> <threads> [start_ms end_ms]".into());
    };
    runtime::init()?;
    let mut pcm = decode_wav(&fs::read(wav)?)?;
    if let [start, end] = range {
        let at = |ms: &str| ms.parse::<usize>().map(|ms| ms * SAMPLE_RATE / 1000);
        pcm = pcm[at(start)?..at(end)?].to_vec();
    }
    let mut asr = Asr::open_cpp(Path::new(model), threads.parse()?, Placement::Cpu)?;
    let options = AsrOptions {
        language: (language != "auto").then(|| language.clone()),
        candidates: Vec::new(),
        clean: style == "clean",
        words: true,
        vocabulary: vocabulary.get(1).map_or_else(Vec::new, |terms| terms.split(',').map(str::to_owned).collect()),
    };
    let dump = env::var_os("TRANSCRIBE_DUMP_DIR");
    let mut result = asr.transcribe(&pcm, &options);
    if dump.is_none() {
        for _ in 0..4 {
            let next = asr.transcribe(&pcm, &options);
            if next.wall_ms < result.wall_ms {
                result = next;
            }
        }
    }
    let mut text = format!("{}\n", result.text);
    for word in &result.words {
        writeln!(text, "{} {} {}", word.start_ms, word.end_ms, word.text)?;
    }
    if let Some(dir) = dump {
        fs::write(Path::new(&dir).join("result.txt"), &text)?;
    }
    println!(
        "{} ms: mel {:.1} encoder {:.1} decoder {:.1} {}",
        result.wall_ms,
        result.mel_ms,
        result.encode_ms,
        result.decode_ms,
        result.status_text()
    );
    print!("{text}");
    Ok(())
}
