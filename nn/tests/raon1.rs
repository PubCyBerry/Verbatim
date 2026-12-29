//! Raon-1 nano의 모델 파일로 하는 시험. 모델이 저장소 밖에 있어서 따로 실행한다.
//!
//! 기준값은 제작사의 PyTorch 구현에 같은 GGUF의 가중치를 풀어 넣어 만든 것이다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test raon1 -- --ignored --nocapture
//! ```

use std::{cell::Cell, path::PathBuf};

use serde_json::Value;
use verbatim_nn::{
    chat::{Answer, Chat, Listener, Question, Sampling, Turn},
    generate::{Model, Stop},
    gguf::Gguf,
    kernels::Pool,
    raon1::{self, Config, Raon1},
    text::ByteTokenizer,
};

fn models(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../models").join(name)
}

fn open(pool: &mut Pool) -> (ByteTokenizer, Raon1) {
    let gguf = Gguf::open(&models("raon-1-nano-gguf/raon-1-nano-Q4_K_M.gguf")).unwrap();
    let config = Config::load(&gguf, 1536).unwrap();
    let tokenizer = ByteTokenizer::load(&gguf).unwrap();
    tokenizer.check(config.vocab).unwrap();
    (tokenizer, Raon1::load(&gguf, &config, pool).unwrap())
}

fn reference() -> Value {
    serde_json::from_slice(&std::fs::read(models("npu-raon1-ref/gguf.json")).unwrap()).unwrap()
}

fn ids(value: &Value) -> Vec<u32> {
    value.as_array().unwrap().iter().map(|id| id.as_u64().unwrap() as u32).collect()
}

fn floats(value: &Value) -> Vec<f64> {
    value.as_array().unwrap().iter().map(|value| value.as_f64().unwrap()).collect()
}

/// `token`의 확률의 로그에 -1을 곱한 값.
fn loss(logits: &[f32], token: u32) -> f64 {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum: f64 = logits.iter().map(|value| f64::from(value - max).exp()).sum();
    sum.ln() - f64::from(logits[token as usize] - max)
}

/// 글을 나눈 토큰이 Hugging Face tokenizers와 같다.
#[test]
#[ignore = "needs model files"]
fn texts_have_the_same_tokens_as_the_original() {
    let tokenizer =
        ByteTokenizer::load(&Gguf::open(&models("raon-1-nano-gguf/raon-1-nano-Q4_K_M.gguf")).unwrap()).unwrap();
    let cases: Value = serde_json::from_slice(&std::fs::read(models("npu-raon1-ref/tokens.json")).unwrap()).unwrap();
    for case in cases.as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        assert_eq!(tokenizer.encode(text), ids(&case["ids"]), "{text}");
    }
}

/// 대화를 바꾼 토큰이 제작사의 템플릿이 만드는 토큰과 같다.
#[test]
#[ignore = "needs model files"]
fn chats_have_the_same_tokens_as_the_template() {
    let gguf = Gguf::open(&models("raon-1-nano-gguf/raon-1-nano-Q4_K_M.gguf")).unwrap();
    let format = raon1::open(&gguf, &mut Pool::new(4)).unwrap().format;
    let cases: Value = serde_json::from_slice(&std::fs::read(models("npu-raon1-ref/chats.json")).unwrap()).unwrap();
    for case in cases.as_array().unwrap() {
        let texts: Vec<Vec<&str>> = case["turns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|turn| turn.as_array().unwrap().iter().map(|text| text.as_str().unwrap()).collect())
            .collect();
        let turns: Vec<Turn> = texts
            .iter()
            .map(|turn| match turn[..] {
                ["system", text] => Turn::System(text),
                ["user", text] => Turn::User(text),
                ["assistant", thought, text] => Turn::Assistant { thought, text },
                _ => panic!("unexpected turn: {turn:?}"),
            })
            .collect();
        let thinking = case["thinking"].as_bool().unwrap();
        for split in 0..turns.len() {
            let mut tokens = Vec::new();
            format.write(&turns[..split], true, thinking, &mut tokens);
            format.write(&turns[split..], split == 0, thinking, &mut tokens);
            format.open(thinking, &mut tokens);
            assert_eq!(tokens, ids(&case["ids"]), "{turns:?}");
        }
    }
}

/// 글마다 토큰, 토큰마다의 loss, 고른 토큰이 제작사의 구현과 같다.
#[test]
#[ignore = "needs model files"]
fn texts_have_the_same_loss_as_the_original() {
    let mut pool = Pool::new(4);
    let (tokenizer, mut model) = open(&mut pool);
    for case in reference()["texts"].as_array().unwrap() {
        let tokens = ids(&case["ids"]);
        assert_eq!(tokenizer.encode(case["text"].as_str().unwrap()), tokens);
        model.truncate(0);
        let (mut losses, mut best) = (Vec::new(), Vec::new());
        for part in tokens.chunks(16) {
            best.extend_from_slice(model.advance(&mut pool, part, None, 0));
            for index in 0..part.len() {
                if let Some(&next) = tokens.get(losses.len() + 1) {
                    losses.push(loss(model.logits(index), next));
                }
            }
        }
        let expected = floats(&case["nll"]);
        let mean = losses.iter().sum::<f64>() / losses.len() as f64;
        let furthest = losses.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        println!("{} tokens: loss {mean:.4}, original {:.4}, furthest {furthest:.4}", tokens.len(), case["loss"]);
        for (at, ((mine, original), gap)) in best.iter().zip(ids(&case["best"])).zip(floats(&case["gap"])).enumerate() {
            if *mine != original {
                println!("  token {at}: {mine} instead of {original}, whose score was higher by {gap:.4}");
                assert!(gap < 0.3);
            }
        }
        assert!((mean - case["loss"].as_f64().unwrap()).abs() < 0.02);
    }
}

/// 질문의 답이 제작사의 구현과 토큰까지 같다. 두 토큰의 점수가 거의 같은 자리에서만 갈릴 수 있다.
#[test]
#[ignore = "needs model files"]
fn answers_have_the_same_tokens_as_the_original() {
    let mut pool = Pool::new(4);
    let (tokenizer, mut model) = open(&mut pool);
    for case in reference()["chats"].as_array().unwrap() {
        let (prompt, expected, gaps) = (ids(&case["prompt"]), ids(&case["answer"]), floats(&case["gap"]));
        model.truncate(0);
        let mut next = model.advance(&mut pool, &prompt, None, prompt.len() - 1)[0];
        let mut answer = vec![next];
        while answer.len() < expected.len() && next != model.end() {
            next = model.advance(&mut pool, &[next], None, 0)[0];
            answer.push(next);
        }
        println!("{}", tokenizer.decode(&answer));
        if let Some(at) = answer.iter().zip(&expected).position(|(a, b)| a != b) {
            println!("  token {at} differs, where the scores differed by {:.4}", gaps[at]);
            assert!(gaps[at] < 0.3);
        }
    }
}

/// 한 번에 넣는 토큰의 수, 되돌리기, 저장해 둔 자리는 결과를 바꾸지 않는다.
#[test]
#[ignore = "needs model files"]
fn every_way_to_reach_a_token_gives_the_same_bits() {
    let mut pool = Pool::new(4);
    let (_, mut model) = open(&mut pool);
    let tokens: Vec<u32> = (0..300).map(|index| 1000 + index * 7919 % 90_000).collect();
    let (marked, start) = (250, 260);

    let whole = model.advance(&mut pool, &tokens, None, 0).to_vec();
    let last = model.logits(tokens.len() % 32 % 16 - 1).to_vec();
    assert_eq!(model.truncate(0), 0);

    model.advance(&mut pool, &tokens[..marked], None, marked);
    model.mark();
    model.advance(&mut pool, &tokens[marked..start], None, start - marked);
    for at in start..tokens.len() {
        // 틀린 초안을 넣었다가 두 번에 나눠 되돌린다.
        let wrong = vec![5; model.rewind()];
        model.advance(&mut pool, &wrong, None, wrong.len());
        assert_eq!((model.truncate(at + 3), model.truncate(at)), (at + 3, at));
        assert_eq!(model.advance(&mut pool, &tokens[at..=at], None, 0), [whole[at]], "token {at}");
    }
    assert!(model.logits(0) == last);

    assert_eq!(model.truncate(marked + 1), marked);
    model.advance(&mut pool, &tokens[marked..], None, tokens.len() - marked - 1);
    assert!(model.logits(0) == last);
}

/// 생각에 초안을 써도, 토큰을 하나씩 만든 것과 같은 생각이 나온다.
#[test]
#[ignore = "needs model files"]
fn a_drafted_thought_is_the_same_as_one_written_token_by_token() {
    let source = "다음 주 목요일 오후 3시에 2층 회의실에서 만나기로 했어. 늦을 것 같으면 미리 전화해 주고, 주차는 건물 뒤쪽에 하면 돼.";
    let users = ["목요일을 금요일로 바꿔 줘", "존댓말로 바꿔 줘"].map(|order| format!("글: {source}\n지시: {order}"));
    let turns = users.each_ref().map(|user| [Turn::System("Edit the Korean text."), Turn::User(user)]);
    let mut chat = Chat::open_in(&models("raon-1-nano-gguf/raon-1-nano-Q4_K_M.gguf"), 4, None).unwrap();
    let drafted = turns.each_ref().map(|turns| {
        let sampling = Some(Sampling::GREEDY);
        let question = Question { turns, fixed: 1, thinking: Some(200), source, limit: None, sampling, seed: 0 };
        let answer = chat.answer(&question, &mut Listener { aborted: &|| false, piece: &mut |_| {} }).unwrap();
        println!("{} tokens in {} passes", answer.tokens.thinking + answer.tokens.answering, answer.passes);
        assert!(answer.tokens.thinking > 20);
        (chat.prompt(turns, true), answer)
    });
    drop(chat);
    let mut pool = Pool::new(4);
    let (tokenizer, mut model) = open(&mut pool);
    for (prompt, answer) in drafted {
        model.truncate(0);
        let mut tokens = vec![model.advance(&mut pool, &prompt, None, prompt.len() - 1)[0]];
        while tokens.len() < answer.tokens.thinking {
            let last = tokens[tokens.len() - 1];
            tokens.push(model.advance(&mut pool, &[last], None, 0)[0]);
        }
        assert_eq!(tokenizer.decode(&tokens).trim(), answer.thought);
    }
}

/// 4비트로 먼저 어림해도 점수를 모두 구한 것과 같은 토큰을 고른다.
#[test]
#[ignore = "needs model files"]
fn rough_scores_choose_the_same_tokens() {
    let mut pool = Pool::new(4);
    let (tokenizer, mut model) = open(&mut pool);
    let text = "다음 주 목요일 오후 3시에 2층 회의실에서 만나기로 했어. We need to change the day only. 늦을 것 같으면 미리 전화해 줘. ";
    let tokens: Vec<u32> = tokenizer.encode(&text.repeat(8)).into_iter().take(400).collect();
    let mut best = |keep: bool| {
        model.truncate(0);
        model.keep_logits(keep);
        tokens.chunks(7).flat_map(|part| model.advance(&mut pool, part, None, 0).to_vec()).collect::<Vec<_>>()
    };
    let expected = best(true);
    assert!(expected.len() > 200 && best(false) == expected);
}

/// 앞의 질문이 남긴 상태와 도중에 멈춘 답은 다음 답을 바꾸지 않는다.
#[test]
#[ignore = "needs model files"]
fn an_answer_does_not_depend_on_the_questions_before_it() {
    let source = "내일 오전 10시에 3층에서 만나자. 우산은 꼭 챙겨 와.";
    let users = ["오전을 오후로 바꿔 줘", "존댓말로 바꿔 줘"].map(|order| format!("글: {source}\n지시: {order}"));
    let mut chat = Chat::open_in(&models("raon-1-nano-gguf/raon-1-nano-Q4_K_M.gguf"), 4, None).unwrap();
    let ask = |chat: &mut Chat, user: usize, thinking: Option<usize>, aborted: &dyn Fn() -> bool| -> Answer {
        let turns = [Turn::System("Edit the Korean text. Output only the edited text."), Turn::User(&users[user])];
        let question = Question { turns: &turns, fixed: 1, thinking, source, limit: None, sampling: None, seed: 1 };
        chat.answer(&question, &mut Listener { aborted, piece: &mut |_| {} }).unwrap()
    };
    let mut fresh = Vec::new();
    for (user, thinking) in [(0, None), (1, None), (0, Some(24))] {
        chat.trim();
        let answer = ask(&mut chat, user, thinking, &|| false);
        println!("{answer:?}");
        assert!(!answer.text.is_empty());
        fresh.push((user, thinking, answer));
    }
    for (user, thinking, expected) in fresh.iter().chain(fresh.iter().rev()) {
        // 읽는 동안과 쓰는 동안 모두에서 멈춰 본다.
        for stop in [1, 3, 5] {
            let count = Cell::new(0);
            let stopped = ask(&mut chat, *user, *thinking, &|| count.replace(count.get() + 1) == stop);
            assert!(stopped.stop == Stop::Aborted || count.get() <= stop);
            let answer = ask(&mut chat, *user, *thinking, &|| false);
            assert_eq!(
                (&answer.text, &answer.thought, answer.stop),
                (&expected.text, &expected.thought, expected.stop)
            );
        }
    }
}
