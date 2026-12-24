//! 말로 시킨 고침을 앱과 같은 순서로 실행한다. 규칙이 고치면 거기서 끝내고, 읽지 못했거나 그 말이 글에 없으면 언어 모델에 묻고
//! 답을 확인한다.
//!
//! ```text
//! edit <model.gguf> <lines.tsv> [--think on|off|<토큰 수>] [--masks] [--seed N] [--threads N] [--store <폴더>] [--tokens]
//! ```
//!
//! 파일의 줄은 `id<탭>글<탭>지시`이고 글의 줄바꿈은 `\n`으로 적는다. 줄마다 JSON 하나를 출력한다. `--tokens`면 묻지 않고 모델에
//! 넣을 토큰만 출력한다.
//!
//! 이 폴더의 `edit.tsv`는 지시의 종류를, `edit-shapes.tsv`는 글의 모양(여러 줄, 목록, 이모지, 영어, 긴 글)을 고루 담은 것이다.
//! `edit-shapes.tsv`에서 `then-`으로 시작하는 줄은 한 번 고친 글에 다음 지시를 내린 것이다. 글은 모두 지어냈다.

use std::{env, fs, path::Path, time::Instant};

use serde_json::{Value, json};
use verbatim_core::rewrite::{self, Ask, Change, Instruction, Order, Role, Unfit, Writer};
use verbatim_nn::{
    Result,
    chat::{Chat, Listener, Question, Sampling, Turn},
    gemma4,
    gguf::Gguf,
    lfm3, qwen3, raon1,
};

struct Options {
    /// 생각할 토큰 수. 정하지 않으면 모델마다의 처음 값을 쓴다.
    think: Option<Option<usize>>,
    masks: bool,
    seed: u64,
    tokens: bool,
}

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [model, lines, rest @ ..] = &arguments[..] else {
        return Err("usage: edit <model.gguf> <lines.tsv> [options]".into());
    };
    let mut options = Options { think: None, masks: false, seed: 0, tokens: false };
    let (mut threads, mut store) = (4, None);
    let mut rest = rest.iter().map(String::as_str);
    while let Some(name) = rest.next() {
        let mut value = || rest.next().ok_or_else(|| format!("{name} needs a value"));
        match name {
            "--think" => {
                options.think = match value()? {
                    "on" => Some(Some(rewrite::THOUGHT)),
                    "off" => Some(None),
                    tokens => Some(Some(tokens.parse()?)),
                }
            }
            "--masks" => options.masks = true,
            "--seed" => options.seed = value()?.parse()?,
            "--threads" => threads = value()?.parse()?,
            "--store" => store = Some(Path::new(value()?)),
            "--tokens" => options.tokens = true,
            _ => return Err(format!("unknown option: {name}").into()),
        }
    }

    let path = Path::new(model);
    let writer = writer(path)?;
    let started = Instant::now();
    let mut chat = Chat::open_in(path, threads, store)?;
    if let Some(unsaved) = chat.unsaved() {
        unsaved.save()?;
    }
    eprintln!("{writer:?} opened in {:.1} s", started.elapsed().as_secs_f64());
    for line in fs::read_to_string(lines)?.lines().filter(|line| !line.is_empty()) {
        let [id, target, said] = line.split('\t').collect::<Vec<_>>()[..] else {
            return Err(format!("not id, text and order: {line}").into());
        };
        let target = target.replace("\\n", "\n");
        let mut out = json!({ "id": id, "target": target, "said": said });
        let found = edit(&mut chat, writer, &target, said, &options)?;
        out.as_object_mut().expect("it was made as an object").extend(found.as_object().cloned().unwrap_or_default());
        println!("{out}");
    }
    Ok(())
}

/// 파일에 든 모델.
fn writer(path: &Path) -> Result<Writer> {
    let gguf = Gguf::open(path)?;
    match gguf.text("general.architecture")? {
        lfm3::ARCHITECTURE => Ok(Writer::Lfm3),
        qwen3::ARCHITECTURE => Ok(Writer::Qwen3),
        gemma4::ARCHITECTURE => Ok(Writer::Gemma4),
        raon1::ARCHITECTURE => Ok(Writer::Raon1),
        other => Err(format!("not a model for editing: {other}").into()),
    }
}

/// 지시 하나를 앱의 순서대로 실행한다. `final`은 마지막에 입력란에 남을 글이다.
fn edit(chat: &mut Chat, writer: Writer, target: &str, said: &str, options: &Options) -> Result<Value> {
    let mut missing = false;
    if let Some(instruction) = rewrite::read(said, target).filter(|_| !options.tokens) {
        // 어느 것인지 알 수 없는 지시는 모델에 넘기지 않고 까닭을 알린다.
        let (change, miss) = match &instruction {
            Instruction::Undo => (None, Some("undo")),
            _ if rewrite::repeated(target, &instruction).is_some() => (None, Some("repeated")),
            _ => match rewrite::apply(target, &instruction) {
                // 찾는 때나 수가 글에 없으면 모델에 넘기지 않는다. 모델은 말하지 않은 다른 때나 수를 바꾼다.
                None if rewrite::is_absent(target, &instruction) => (None, Some("absent")),
                change => (change, None),
            },
        };
        // 글에 그대로 없는 말은 모델이 뜻으로 찾는다. "비밀번호 얘기는 빼 줘"
        missing = change.is_none() && miss.is_none();
        if !missing {
            let text = change.as_ref().map_or(target, |change| &change.text);
            return Ok(json!({ "by": "rules", "miss": miss, "parts": parts(change.as_ref()), "final": text }));
        }
    }
    let think = options.think.map_or(writer.thinks(), |think| think.is_some());
    let order = Order { target, said, before: &[], dictionary: &[], writer, think, masks: options.masks };
    let ask = match rewrite::ask(order) {
        Ok(ask) => ask,
        Err(Unfit::Empty) => return Ok(json!({ "by": "none", "miss": "empty", "final": target })),
        Err(Unfit::TooLong(length)) => {
            return Ok(json!({ "by": "none", "miss": format!("too long: {length}"), "final": target }));
        }
    };
    if options.tokens {
        return Ok(json!({ "tokens": chat.prompt(&turns(&ask), ask.thought.is_some()) }));
    }
    let started = Instant::now();
    let mut answer = |ask: &Ask| {
        let question = Question {
            turns: &turns(ask),
            fixed: ask.fixed,
            thinking: options.think.unwrap_or(ask.thought),
            source: target,
            limit: None,
            sampling: Some(Sampling::GREEDY),
            seed: options.seed,
        };
        chat.answer(&question, &mut Listener { aborted: &|| false, piece: &mut |_| {} })
    };
    let mut made = answer(&ask)?;
    let mut first = None;
    if let Some(again) = ask.again(&made.text) {
        let second = answer(&again)?;
        if ask.better(&made.text, &second.text) == second.text {
            first = Some(std::mem::replace(&mut made, second).text);
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let answer = if first.is_some() { ask.answer_again(&made.text) } else { ask.answer(&made.text) };
    let changed = !answer.change.parts.is_empty();
    let text = if changed && answer.refused.is_none() { &answer.change.text } else { target };
    Ok(json!({
        "by": "model",
        "miss": missing.then_some("missing"),
        "first": first,
        "answer": made.text,
        "thought": made.thought,
        "thought_tokens": made.tokens.thinking,
        "thought_cut": made.cut,
        "prompt_tokens": made.tokens.prompt,
        "answer_tokens": made.tokens.answering,
        "stop": format!("{:?}", made.stop),
        "seconds": (seconds * 100.0).round() / 100.0,
        "changed": changed,
        "refused": answer.refused.as_ref().map(|refusal| format!("{refusal:?}")),
        "reason": answer.refused.as_ref().map(rewrite::Refusal::text),
        "noted": answer.noted.as_ref().map(rewrite::Refusal::text),
        "shown": answer.change.text,
        "parts": parts(Some(&answer.change)),
        "final": text,
    }))
}

/// 모델에 넘길 대화.
fn turns(ask: &Ask) -> Vec<Turn<'_>> {
    let messages = ask.messages.iter();
    let turns = messages.map(|message| match message.role {
        Role::System => Turn::System(&message.text),
        Role::User => Turn::User(&message.text),
        Role::Assistant => Turn::Assistant { thought: message.thought, text: &message.text },
    });
    turns.collect()
}

/// 바뀐 곳마다 앞의 말과 고친 말.
fn parts(change: Option<&Change>) -> Vec<[&str; 2]> {
    let Some(change) = change else { return Vec::new() };
    change.parts.iter().map(|part| [part.was.as_str(), &change.text[part.now.clone()]]).collect()
}
