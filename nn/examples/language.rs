//! 언어 모델에 묻고, 여는 시간과 읽고 쓰는 속도와 메모리를 잰다.
//!
//! ```text
//! language <model.gguf> <threads> <folder for weights> <instruction> <question> [thinking tokens]
//! ```
//!
//! 같은 질문에 두 번 답한다. 두 번째에는 지시문을 다시 읽지 않는다. 답은 언제나 가장 높은 점수를 골라 만든다.

use std::{env, path::Path, time::Instant};

use verbatim_nn::{
    Result,
    chat::{Chat, Listener, Question, Sampling, Turn},
};

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, threads, store, instruction, question, thinking @ ..] = arguments.as_slice() else {
        return Err("usage: language <model.gguf> <threads> <folder> <instruction> <question> [thinking tokens]".into());
    };
    let started = Instant::now();
    let mut chat = Chat::open_in(Path::new(model), threads.parse()?, Some(Path::new(store)))?;
    if let Some(unsaved) = chat.unsaved() {
        unsaved.save()?;
    }
    println!("opened in {} ms", started.elapsed().as_millis());
    let question = Question {
        turns: &[Turn::System(instruction), Turn::User(question)],
        fixed: 1,
        thinking: thinking.first().map(|tokens| tokens.parse()).transpose()?,
        source: "",
        limit: Some(256),
        sampling: Some(Sampling::GREEDY),
        seed: 0,
    };
    for _ in 0..2 {
        let answer = chat.answer(&question, &mut Listener { aborted: &|| false, piece: &mut |_| {} })?;
        let (tokens, times) = (answer.tokens, answer.times);
        let made = tokens.thinking + tokens.answering;
        let speed = made as f64 / (times.thinking + times.answering).as_secs_f64();
        println!(
            "read {} tokens in {} ms, wrote {made} tokens at {speed:.1} tokens/s",
            tokens.prompt,
            times.reading.as_millis()
        );
        println!("{}\n{}", answer.thought, answer.text);
    }
    for (name, bytes) in chat.memory() {
        println!("{name}: {} MB", bytes >> 20);
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    for line in std::fs::read_to_string("/proc/self/status")?.lines().filter(|line| line.contains("Rss")) {
        println!("{line}");
    }
    Ok(())
}
