//! 언어 모델로 글을 고치는 데 걸리는 시간을 잰다.
//!
//! ```text
//! chat <model.gguf> <threads> <생각할 토큰 수> [반복 횟수] [가중치를 둘 폴더 | gpu:번호]
//! ```

use std::{env, path::Path, time::Instant};

use verbatim_nn::{
    Result,
    chat::{Chat, Listener, Question, Turn},
};

const SYSTEM: &str = "You are a text editor. Apply the user's instruction to the Korean text and output only the final \
                      edited Korean text, once. Do not repeat the original, the instruction, explanations, labels or \
                      bold marks. Keep every fact, number and name that the instruction does not mention.";
const EXAMPLES: [(&str, &str); 3] = [
    (
        "글: 화요일에 서점 앞에서 만나자. 가방은 안 가져와도 돼.\n지시: 화요일을 수요일로 바꿔 줘",
        "수요일에 서점 앞에서 만나자. 가방은 안 가져와도 돼.",
    ),
    (
        "글: 발표 자료는 내가 만들게. 너는 사진만 골라.\n지시: 존댓말로 바꿔 줘",
        "발표 자료는 제가 만들게요. 사진만 골라 주세요.",
    ),
    ("글: 감자랑 당근은 샀고 양파는 못 샀어.\n지시: 당근은 빼 줘", "감자는 샀고 양파는 못 샀어."),
];
/// 100자쯤의 글.
const TEXT: &str = "다음 주 목요일 오후 3시에 2층 회의실에서 만나기로 했어. 준비할 자료는 지난달 매출 표랑 새로 만든 안내문이야. 늦을 \
                    것 같으면 미리 전화해 주고, 주차는 건물 뒤쪽에 하면 돼.";

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, threads, thinking, rest @ ..] = &arguments[..] else {
        return Err("usage: chat <model.gguf> <threads> <thinking tokens> [rounds] [weight directory]".into());
    };
    let thinking = Some(thinking.parse()?).filter(|&tokens: &usize| tokens > 0);
    let rounds = rest.first().map_or(Ok(3), |rounds| rounds.parse())?;
    let started = Instant::now();
    let place = rest.get(1).map(String::as_str);
    let mut chat = match place.and_then(|place| place.strip_prefix("gpu:")) {
        Some(number) => on_gpu(Path::new(model), threads.parse()?, number.parse()?)?,
        None => Chat::open_in(Path::new(model), threads.parse()?, place.map(Path::new))?,
    };
    println!("open: {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
    if let Some(unsaved) = chat.unsaved() {
        let started = Instant::now();
        unsaved.save()?;
        println!("save the weights: {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
    }
    let mut fixed = vec![Turn::System(SYSTEM)];
    for (question, text) in &EXAMPLES {
        fixed.extend([Turn::User(question), Turn::Assistant { thought: "", text }]);
    }
    let started = Instant::now();
    chat.prepare(&fixed, thinking.is_some(), &|| false)?;
    println!("read the instruction: {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
    for seed in 0..rounds {
        for order in ["목요일을 금요일로 바꿔 줘", "존댓말로 바꿔 줘"] {
            let user = format!("글: {TEXT}\n지시: {order}");
            let turns = [&fixed[..], &[Turn::User(&user)]].concat();
            let question = Question {
                turns: &turns,
                fixed: fixed.len(),
                thinking,
                source: TEXT,
                limit: None,
                sampling: None,
                seed,
            };
            let answer = chat.answer(&question, &mut Listener { aborted: &|| false, piece: &mut |_| {} })?;
            let ms = |time: std::time::Duration| time.as_secs_f64() * 1e3;
            println!(
                "{order}: read {:.0}, think {:.0}, answer {:.0} ms; {} and {} tokens in {} passes, {:?}\n  {}",
                ms(answer.times.reading),
                ms(answer.times.thinking),
                ms(answer.times.answering),
                answer.tokens.thinking,
                answer.tokens.answering,
                answer.passes,
                answer.stop,
                answer.text
            );
        }
    }
    chat.memory().iter().for_each(|(name, bytes)| println!("{name}: {} MB", bytes / 1_000_000));
    Ok(())
}

#[cfg(windows)]
fn on_gpu(model: &Path, threads: usize, number: usize) -> Result<Chat> {
    let found = verbatim_nn::gpu::adapters()?;
    let gpu = verbatim_nn::gpu::D3d12::new(found.get(number).ok_or("no such GPU")?)?;
    Chat::open_on_gpu(model, threads, gpu)
}

#[cfg(not(windows))]
fn on_gpu(_: &Path, _: usize, _: usize) -> Result<Chat> {
    Err("GPUs are only used on Windows".into())
}
