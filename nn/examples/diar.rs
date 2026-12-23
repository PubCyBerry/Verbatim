//! 음성을 구간마다 넣어 누가 언제 말했는지 구하고 걸리는 시간을 잰다.
//!
//! ```text
//! diar <model.gguf> <threads> <folder>
//! ```
//!
//! 폴더에는 16 kHz 16-bit WAV인 `audio.wav`와, 줄마다 구간 하나의 시작과 끝 샘플을 적은 `segments.txt`가 있다. 표준 출력에
//! 줄마다 구간 번호, 화자, 구간의 처음부터 센 발화의 시작과 끝(ms)을 적는다.

use std::{env, path::Path, time::Instant};

use verbatim_nn::{Result, diar::Diarizer, gguf::Gguf, kernels::Pool};

#[path = "../tests/common/speech.rs"]
mod speech;

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [model, threads, folder] = &args[..] else {
        return Err("usage: diar <model.gguf> <threads> <folder>".into());
    };
    let mut pool = Pool::new(threads.parse()?);
    let started = Instant::now();
    let mut diarizer = Diarizer::load(&Gguf::open(Path::new(model))?, &mut pool)?;
    eprintln!("load: {} ms", started.elapsed().as_millis());
    for (index, segment) in speech::segments(Path::new(folder)).iter().enumerate() {
        let started = Instant::now();
        let turns = speech::label(&mut diarizer, &mut pool, segment);
        eprintln!("segment {index} {} ms audio: {} ms", segment.len() / 16, started.elapsed().as_millis());
        for (speaker, from, to) in turns {
            println!("{index} {speaker} {from} {to}");
        }
    }
    Ok(())
}
