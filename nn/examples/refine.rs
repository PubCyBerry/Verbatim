//! 글을 다듬고 걸린 시간을 잰다.
//!
//! ```text
//! refine <model.gguf> <threads> <text> [dictionary word...]
//! ```
//!
//! 토큰 1개, 4개, 17개, 50개를 한 번 넣는 시간과 글을 다듬는 시간의 중앙값을 출력한다.

use std::{env, path::Path, time::Instant};

use verbatim_nn::{Result, kernels::cpu, refine::Refiner};

const RUNS: usize = 15;

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, threads, text, dictionary @ ..] = arguments.as_slice() else {
        return Err("usage: refine <model.gguf> <threads> <text> [dictionary word...]".into());
    };
    let started = Instant::now();
    let mut refiner = Refiner::open(Path::new(model), threads.parse()?, None)?;
    println!("opened in {:.0} ms, {} kernels", started.elapsed().as_secs_f64() * 1000.0, cpu().name);
    let dictionary: Vec<&str> = dictionary.iter().map(String::as_str).collect();

    let (prompt, source) = refiner.prompt(&dictionary, text);
    for count in [1, 4, 17, 50] {
        let tokens: Vec<u32> = prompt.iter().copied().cycle().take(count).collect();
        let time = median(|| drop(refiner.next_tokens(&tokens)));
        println!("{count:3} tokens at once: {time:.2} ms");
    }
    let mut last = None;
    let time = median(|| last = Some(refiner.refine(&dictionary, text, &|| false)));
    let last = last.ok_or("nothing was refined")??;
    println!("refined in {time:.1} ms: {} tokens in {} passes", last.tokens.len(), last.passes);
    let fresh = median(|| {
        // 앞에서 읽은 입력을 다시 쓰지 못하게 다른 입력을 읽힌다.
        refiner.next_tokens(&source[..1]);
        drop(refiner.refine(&dictionary, text, &|| false));
    });
    println!("with reading {} tokens and one more pass: {fresh:.1} ms", prompt.len());
    println!("{}", last.text);
    Ok(())
}

fn median(mut run: impl FnMut()) -> f64 {
    let mut times: Vec<f64> = (0..RUNS)
        .map(|_| {
            let started = Instant::now();
            run();
            started.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[RUNS / 2]
}
