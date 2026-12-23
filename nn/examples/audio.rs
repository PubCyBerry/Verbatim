//! 음성 신호 처리의 결과를 파일로 내고 걸리는 시간을 잰다. `pcm`은 f32 샘플만 있는 파일이다.
//!
//! ```text
//! audio run <model.gguf> <pcm> <out>       VAD 모델이면 앱에 넣은 가중치로 구한 음성 확률, 아니면 log-mel([프레임][n_mels])
//! audio bench <model.gguf> <pcm>           쉬지 않고 계산할 때 걸리는 시간
//! audio pace <vad.gguf> <pcm> <frames>     마이크처럼 시간에 맞춰 넣을 때 VAD에 걸리는 시간
//! ```

use std::{
    env, fs,
    hint::black_box,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use verbatim_nn::{
    Result,
    audio::{Mel, MelConfig, Vad, vad::FRAME},
    gguf::Gguf,
};

enum Model {
    Vad(Box<Vad>),
    /// 음성을 늘려 받는 모델이면 그 길이가 함께 있다.
    Mel(Box<Mel>, usize),
}

fn open(path: &str) -> Result<Model> {
    let gguf = Gguf::open(Path::new(path))?;
    let architecture = gguf.text("general.architecture")?;
    if architecture == "silero_vad" {
        return Ok(Model::Vad(Box::new(Vad::new())));
    }
    let length = if architecture == "whisper" { gguf.size("stt.frontend.n_samples")? } else { 0 };
    Ok(Model::Mel(Box::new(Mel::new(MelConfig::read(&gguf)?)?), length))
}

fn read(path: &str) -> Result<Vec<f32>> {
    Ok(fs::read(path)?.as_chunks::<4>().0.iter().map(|&b| f32::from_le_bytes(b)).collect())
}

fn run(model: Model, pcm: &[f32]) -> Result<Vec<f32>> {
    let mut out = Vec::new();
    match model {
        Model::Vad(mut vad) => vad.feed(pcm, |p| out.push(p))?,
        Model::Mel(mut mel, length) => _ = mel.compute(pcm, length, &mut out)?,
    }
    Ok(out)
}

/// `run`을 여러 번 실행해 가장 짧은 시간(us)을 잰다.
fn fastest(times: usize, mut run: impl FnMut()) -> f64 {
    let once = |_| {
        let started = Instant::now();
        run();
        started.elapsed().as_secs_f64() * 1e6
    };
    (0..times).map(once).fold(f64::INFINITY, f64::min)
}

fn bench(model: Model, pcm: &[f32]) {
    let seconds = pcm.len() as f64 / 16_000.0;
    match model {
        Model::Vad(mut vad) => {
            let us = fastest(30, || {
                vad.reset();
                vad.feed(pcm, |p| _ = black_box(p)).unwrap();
            });
            let frames = (pcm.len() / FRAME) as f64;
            println!("{:.2} us per frame, {:.1} us per second of audio", us / frames, us / seconds);
        }
        Model::Mel(mut mel, length) => {
            let mut out = Vec::new();
            let whole = fastest(30, || {
                mel.reset();
                mel.compute(pcm, length, &mut out).unwrap();
            });
            println!("{whole:.0} us at once, {:.1} us per second of audio", whole / seconds);
            let mut last = 0.0;
            let growing = fastest(30, || {
                mel.reset();
                for end in (9_600..=pcm.len()).step_by(9_600) {
                    last = fastest(1, || _ = mel.compute(&pcm[..end], length, &mut out).unwrap());
                }
            });
            println!("{growing:.0} us in steps of 600 ms, {last:.0} us for the last step");
        }
    }
}

/// 프레임을 `count`개씩 모아 실제 시간에 맞춰 넣는다. 쉬는 동안 캐시가 비고 CPU의 속도가 내려간 상태를 잰다.
fn pace(mut vad: Vad, pcm: &[f32], count: usize) -> Result<()> {
    let (started, mut busy) = (Instant::now(), 0.0);
    let chunks = pcm.chunks_exact(count * FRAME);
    let frames = chunks.len() * count;
    for (i, chunk) in chunks.enumerate() {
        let due = Duration::from_micros(((i + 1) * count * 32_000) as u64);
        thread::sleep(due.saturating_sub(started.elapsed()));
        let from = Instant::now();
        vad.feed(chunk, |p| _ = black_box(p))?;
        busy += from.elapsed().as_secs_f64() * 1e6;
    }
    println!("{:.1} us per frame, {count} frames at a time", busy / frames as f64);
    Ok(())
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["run", model, pcm, to] => {
            let out = run(open(model)?, &read(pcm)?)?;
            fs::write(to, out.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>())?;
        }
        ["bench", model, pcm] => bench(open(model)?, &read(pcm)?),
        ["pace", model, pcm, count] => match open(model)? {
            Model::Vad(vad) => pace(*vad, &read(pcm)?, count.parse()?)?,
            Model::Mel(..) => return Err("not a VAD model".into()),
        },
        _ => return Err("usage: audio run|bench|pace <model.gguf> <pcm> ...".into()),
    }
    Ok(())
}
