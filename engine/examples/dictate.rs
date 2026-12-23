//! 받아쓰기처럼 음성의 앞부분을 조금씩 늘려 가며 전사하고 단계마다 걸린 시간을 잰다.
//!
//! ```text
//! dictate <model.gguf> <cpu|NPU directory> <threads> [step in ms] [old]
//! ```
//!
//! `old`를 붙이면 모델 구조와 상관없이 transcribe.cpp로 실행한다. 앱에 넣은 음성마다 중간 결과를 차례로 만들고, 마지막에
//! 전체를 단어 타임스탬프와 함께 전사한다. 시간은 표준 오류에, 글과 단어는 표준 출력에 쓰므로 표준 출력끼리 비교할 수 있다.

use std::{env, error::Error, path::Path};

use verbatim_core::{audio::SAMPLE_RATE, sample::Sample};
use verbatim_engine::{
    asr::{Asr, AsrOptions, Placement},
    npu, runtime, samples,
};

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, place, threads, rest @ ..] = arguments.as_slice() else {
        return Err("usage: dictate <model.gguf> <cpu|NPU directory> <threads> [step in ms] [old]".into());
    };
    let step = rest.first().map_or(Ok(1000), |step| step.parse::<usize>())? * SAMPLE_RATE / 1000;
    let (model, threads) = (Path::new(model), threads.parse()?);
    runtime::init()?;
    let open = if rest.get(1).is_some_and(|word| word == "old") { Asr::open_cpp } else { Asr::open };
    let mut asr = match place.as_str() {
        "cpu" => open(model, threads, Placement::Cpu)?,
        directory => {
            eprintln!("{}", npu::init(&env::current_dir()?)?);
            open(model, threads, Placement::Npu(Path::new(directory)))?
        }
    };
    for &sample in Sample::ALL.iter() {
        let language = &sample.key()[..2];
        let pcm = samples::pcm(sample);
        let ends: Vec<usize> = (step..pcm.len()).step_by(step).chain([pcm.len()]).collect();
        let mut sums = [0.0; 4];
        for &end in &ends {
            let last = end == pcm.len();
            let options =
                AsrOptions { language: Some(language.to_owned()), clean: true, words: last, ..AsrOptions::default() };
            let result = asr.transcribe(&pcm[..end], &options);
            if !result.usable() {
                return Err(format!("{}: {}", sample.key(), result.status_text()).into());
            }
            let times = [result.wall_ms as f32, result.mel_ms, result.encode_ms, result.decode_ms];
            println!("{} {end} {}", sample.key(), result.text);
            // 음성이 길어져 NPU의 그래프가 바뀌는 단계에서 시간이 튀는지 볼 수 있게 단계마다 적는다.
            eprintln!("{} {end}: encoder {:.0}, decoder {:.0} ms", sample.key(), times[2], times[3]);
            if last {
                eprintln!(
                    "{} final: total {:.0}, mel {:.1}, encoder {:.0}, decoder {:.0} ms",
                    sample.key(),
                    times[0],
                    times[1],
                    times[2],
                    times[3]
                );
                result.words.iter().for_each(|word| println!("{} {} {}", word.start_ms, word.end_ms, word.text));
            } else {
                sums.iter_mut().zip(times).for_each(|(sum, time)| *sum += time);
            }
        }
        let [total, mel, encoder, decoder] = sums.map(|sum| sum / (ends.len() - 1).max(1) as f32);
        eprintln!(
            "{} partials: mean of {}: total {total:.0}, mel {mel:.1}, encoder {encoder:.0}, decoder {decoder:.0} ms",
            sample.key(),
            ends.len() - 1
        );
    }
    Ok(())
}
