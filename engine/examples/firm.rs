//! 말한 낱말이 쓰던 칸에 적히기까지 걸리는 시간을 잰다. 중간 결과를 앱처럼 되풀이해 뽑고, 굳었다고 보는 규칙마다 견준다.
//!
//! ```text
//! firm <model.gguf> <threads>
//! ```
//!
//! 낱말이 끝난 때는 전체를 전사한 결과의 단어 타임스탬프다. 전사하는 동안에도 말이 이어지는 것으로 보고, 다음 중간 결과는 앞의 것이
//! 나온 뒤에, 앞의 것을 시작한 때로부터 0.6초가 지나야 뽑는다.

use std::{env, error::Error, path::Path};

use verbatim_core::{audio::SAMPLE_RATE, sample::Sample};
use verbatim_engine::{
    asr::{Asr, AsrOptions, Placement},
    samples,
};

const INTERVAL_MS: usize = 600;
const LONGEST_MS: usize = 15_000;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, threads] = arguments.as_slice() else { return Err("usage: firm <model.gguf> <threads>".into()) };
    let mut asr = Asr::open(Path::new(model), threads.parse()?, Placement::Cpu)?;
    for &sample in Sample::ALL {
        let mut pcm = samples::pcm(sample);
        pcm.truncate(LONGEST_MS * SAMPLE_RATE / 1000);
        let language = Some(sample.key()[..2].to_owned());
        let options = AsrOptions { language, clean: true, ..AsrOptions::default() };
        let whole = asr.transcribe(&pcm, &AsrOptions { words: true, ..options.clone() });
        let last: Vec<&str> = whole.text.split_whitespace().collect();
        // 결과가 나온 때와 그 글.
        let mut heard: Vec<(usize, Vec<String>)> = Vec::new();
        let mut at = 800;
        while at * SAMPLE_RATE / 1000 < pcm.len() {
            let result = asr.transcribe(&pcm[..at * SAMPLE_RATE / 1000], &options);
            let ready = at + result.wall_ms as usize;
            heard.push((ready, result.text.split_whitespace().map(str::to_owned).collect()));
            at = ready.max(at + INTERVAL_MS);
        }
        println!("{}: {} words, {} partial results", sample.key(), last.len(), heard.len());
        if whole.words.len() != last.len() {
            println!("  {} timestamps for {} words", whole.words.len(), last.len());
        }
        for (name, times, dropped) in
            [("twice without the last word", 2, 1), ("twice", 2, 0), ("once without two words", 1, 2)]
        {
            let (mut waits, mut kept, mut typed) = (Vec::new(), Vec::new(), 0);
            for i in times - 1..heard.len() {
                let (ready, now) = &heard[i];
                let same = (0..now.len())
                    .take_while(|&word| heard[i + 1 - times..i].iter().all(|(_, old)| old.get(word) == now.get(word)))
                    .count();
                let firm = same.saturating_sub(dropped).max(typed);
                for (word, text) in now.iter().enumerate().take(firm).skip(typed) {
                    kept.push(text.as_str());
                    if let Some(end) = whole.words.get(word).map(|word| word.end_ms as usize) {
                        waits.push(ready.saturating_sub(end));
                    }
                }
                typed = firm;
            }
            waits.sort_unstable();
            let wrong = kept.len() - common(&kept, &last);
            let part = |percent: usize| waits.get(waits.len() * percent / 100).copied().unwrap_or(0);
            println!(
                "  {name}: typed {typed} of {}, middle {} ms, 90% {} ms, {wrong} changed later",
                last.len(),
                part(50),
                part(90)
            );
        }
    }
    Ok(())
}

/// 차례를 지키며 두 글에 모두 있는 낱말의 가장 많은 수. 앞에 낱말이 하나 끼어도 뒤의 낱말을 틀린 것으로 세지 않는다.
fn common(a: &[&str], b: &[&str]) -> usize {
    let mut row = vec![0; b.len() + 1];
    for a in a {
        let mut corner = 0;
        for (i, b) in b.iter().enumerate() {
            let above = row[i + 1];
            row[i + 1] = if a == b { corner + 1 } else { above.max(row[i]) };
            corner = above;
        }
    }
    row[b.len()]
}
