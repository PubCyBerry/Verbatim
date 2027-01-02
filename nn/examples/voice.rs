//! 목소리를 벡터로 바꾸고 걸리는 시간을 잰다.
//!
//! ```text
//! voice <model.gguf> <threads> <pcm.f32>...
//! ```
//!
//! 파일은 16 kHz 음성의 little-endian f32다. 표준 출력에 파일마다 벡터를 한 줄로 적는다.

use std::{env, fs, path::Path, time::Instant};

use verbatim_nn::{Result, gguf::Gguf, kernels::Pool, voice::Voice};

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [model, threads, files @ ..] = &args[..] else {
        return Err("usage: voice <model.gguf> <threads> <pcm.f32>...".into());
    };
    let mut pool = Pool::new(threads.parse()?);
    let started = Instant::now();
    let mut voice = Voice::load(&Gguf::open(Path::new(model))?, &mut pool)?;
    eprintln!("load: {} ms", started.elapsed().as_millis());
    for file in files {
        let pcm: Vec<f32> = fs::read(file)?.as_chunks().0.iter().map(|x| f32::from_le_bytes(*x)).collect();
        let mut times = Vec::new();
        let mut vector = None;
        for _ in 0..10 {
            let started = Instant::now();
            vector = voice.of(&mut pool, &pcm);
            times.push(started.elapsed().as_secs_f32() * 1e3);
        }
        times.sort_by(f32::total_cmp);
        let (low, mid, high) = (times[0], times[5], times[9]);
        eprintln!("{:.1} s: {mid:.1} ms ({low:.1}..{high:.1})", pcm.len() as f32 / 16_000.0);
        let values = vector.ok_or("the sound is too short")?.map(|x| x.to_string());
        println!("{}", values.join(" "));
    }
    Ok(())
}
