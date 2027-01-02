//! 언어 모델에 묻고 답을 받는 시험. 모델이 저장소 밖에 있어서 따로 실행한다. 파일이 없는 모델이 있으면 실패한다.
//!
//! 대화 형식의 기준 토큰은 `nn/tests/chat/<모델>.json`에 있고, 제작사의 chat template을 transformers 5.27.1로 실행한 것이다.
//! Qwen3의 마지막 대화만은 공식 형식이 지우는 보기의 생각을 남겨 만들었다.
//!
//! 답의 기준값은 `models/nn-ref/`에 있고, GGUF의 가중치를 f32로 되돌려 transformers로 계산한 것이다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test chat -- --ignored --nocapture --test-threads 1
//! ```

use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use serde_json::Value;
use verbatim_nn::{
    chat::{Answer, Chat, Listener, Piece, Question, Rule, Sampling, Turn},
    generate::Stop,
    gguf::Gguf,
    kernels::Pool,
    lfm3, qwen3,
};

const MODELS: [(&str, &str); 2] =
    [("qwen3", "qwen3-1.7b-gguf/Qwen3-1.7B-Q4_K_M.gguf"), ("lfm3", "lfm3/LFM3-1.7B-QAD-Q4_0.gguf")];

const SYSTEM: Turn = Turn::System("Edit the Korean text as the user asks. Output only the edited text, once.");
const FIXED: [Turn; 3] = [
    SYSTEM,
    Turn::User("글: 화요일에 만나자.\n지시: 수요일로 바꿔 줘"),
    Turn::Assistant { thought: "", text: "수요일에 만나자." },
];
const SOURCE: &str = "내일 오전 10시에 3층에서 만나자. 우산은 꼭 챙겨 와.";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn open(file: &str, store: Option<&Path>) -> Chat {
    Chat::open_in(&root().join("models").join(file), 4, store).unwrap()
}

/// 답과, 알려 준 조각을 이은 생각과 답.
fn ask(chat: &mut Chat, question: &Question, aborted: &dyn Fn() -> bool) -> (Answer, String, String) {
    let (mut thought, mut text) = (String::new(), String::new());
    let mut piece = |piece: Piece| match piece {
        Piece::Thought(part) => thought.push_str(part),
        Piece::Answer(part) => text.push_str(part),
        Piece::Restart => thought.push_str(&std::mem::take(&mut text)),
    };
    let answer = chat.answer(question, &mut Listener { aborted, piece: &mut piece }).unwrap();
    (answer, thought, text)
}

#[test]
#[ignore = "needs model files"]
fn conversations_become_the_same_tokens_as_the_official_templates() {
    for (name, file) in MODELS {
        let chat = open(file, None);
        let cases = fs::read_to_string(root().join(format!("nn/tests/chat/{name}.json"))).unwrap();
        let cases: Vec<Value> = serde_json::from_str(&cases).unwrap();
        for case in &cases {
            let turns: Vec<Turn> = case["turns"].as_array().unwrap().iter().map(turn).collect();
            let tokens = chat.prompt(&turns, case["thinking"].as_bool().unwrap());
            assert_eq!(serde_json::json!(tokens), case["tokens"], "{name}: {turns:?}");
        }
        println!("{name}: {} conversations", cases.len());
    }
}

fn turn(value: &Value) -> Turn<'_> {
    let text = value[1].as_str().unwrap();
    match value[0].as_str().unwrap() {
        "system" => Turn::System(text),
        "user" => Turn::User(text),
        _ => Turn::Assistant { thought: value[2].as_str().unwrap_or_default(), text },
    }
}

/// transformers가 만든 답을 그대로 넣고 자리마다 고르는 토큰을 비교한다.
///
/// 이 엔진은 입력을 8비트로 양자화하므로 점수가 조금 다르다. 입력을 양자화하지 않고 계산하면 차이가 세 배쯤 줄어드는 것을
/// 확인했다. 자리에 따라서는 1위와 2위의 차이가 3까지 달라지므로 자리마다가 아니라 전체로 판단한다.
#[test]
#[ignore = "needs model files"]
fn the_models_pick_the_same_tokens_as_transformers() {
    let read = |path: &str| fs::read_to_string(root().join("models/nn-ref").join(path)).expect("no reference values");
    let json = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    let qwen: Vec<Value> = read("chat/qwen3.jsonl").lines().map(json).collect();
    let lfm = json(&read("lfm3/reference.json"));
    for (index, cases) in [&qwen, lfm["cases"].as_array().unwrap()].into_iter().enumerate() {
        let (name, file) = MODELS[index];
        let gguf = Gguf::open(&root().join("models").join(file)).unwrap();
        let mut pool = Pool::new(4);
        let open = [qwen3::open, lfm3::open][index];
        let opened = open(&gguf, &mut pool).unwrap();
        for case in lfm["tokenizer"].as_array().unwrap().iter().filter(|_| name == "lfm3") {
            assert_eq!(opened.format.encode(case["text"].as_str().unwrap()), ids(&case["ids"]), "{case}");
        }
        let mut model = opened.model;
        let (mut count, mut same, mut squares) = (0, 0, 0.0);
        for case in cases {
            let (prompt, made) = (ids(&case["prompt_ids"]), ids(&case["made_ids"]));
            let last = prompt.len() - 1;
            model.truncate(0);
            model.advance(&mut pool, &prompt[..last], last);
            // 토큰을 넣고 고르는 것이 다음 자리의 답이다.
            let fed = [&prompt[last..], &made[..made.len() - 1]].concat();
            let tops = case["top2"].as_array().unwrap();
            for (part, tops) in fed.chunks(16).zip(tops.chunks(16)) {
                let picked = model.advance(&mut pool, part, 0).to_vec();
                for (index, (own, top)) in picked.into_iter().zip(tops).enumerate() {
                    let [first, second] = [0, 1].map(|rank| top[rank][0].as_u64().unwrap() as usize);
                    let logits = model.logits(index);
                    let gap = top[0][1].as_f64().unwrap() - top[1][1].as_f64().unwrap();
                    squares += (f64::from(logits[first] - logits[second]) - gap).powi(2);
                    same += usize::from(own as usize == first);
                    count += 1;
                }
            }
        }
        let rms = (squares / count as f64).sqrt();
        println!("{name}: {same} of {count} tokens, rms error of the gap between the best two {rms:.3}");
        assert!(same * 1000 >= count * 985 && rms < 0.4);
    }
}

fn ids(value: &Value) -> Vec<u32> {
    value.as_array().unwrap().iter().map(|id| id.as_u64().unwrap() as u32).collect()
}

/// 초안, 앞의 질문, 도중에 멈춘 것, 저장한 가중치는 답을 바꾸지 않는다.
#[test]
#[ignore = "needs model files"]
fn the_answer_depends_only_on_the_question() {
    for (name, file) in MODELS {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-weights"));
        let _ = fs::remove_dir_all(&dir);
        let mut chat = open(file, None);
        let warm = Sampling { temperature: 0.8, top_k: 20, top_p: 0.95, penalty: 1.1, presence: 0.5 };
        let users = ["오전을 오후로 바꿔 줘", "존댓말로 바꿔 줘"].map(|order| format!("글: {SOURCE}\n지시: {order}"));
        let turns = users.each_ref().map(|user| [&FIXED[..], &[Turn::User(user)]].concat());
        let question = |user: usize, thinking, sampling| Question {
            turns: &turns[user],
            fixed: FIXED.len(),
            thinking,
            source: SOURCE,
            limit: None,
            sampling: Some(sampling),
            seed: 5,
        };
        let questions = [
            question(0, None, Sampling::GREEDY),
            question(1, None, Sampling::GREEDY),
            question(1, None, warm),
            question(0, Some(24), Sampling::GREEDY),
            question(0, Some(24), warm),
        ];
        let never = || false;
        let expected = questions.each_ref().map(|question| {
            chat.trim();
            let (answer, thought, text) = ask(&mut chat, question, &never);
            println!("{name}: {:?}\n  {:?} {:?}", answer.text, answer.tokens, answer.times);
            assert_eq!((answer.thought.as_str(), answer.text.as_str()), (thought.trim(), text.trim()));
            assert!(!answer.text.is_empty());
            answer
        });
        let same = |chat: &mut Chat, index: usize, question: &Question| {
            let answer = ask(chat, question, &never).0;
            let expected = &expected[index];
            assert_eq!((&answer.thought, &answer.text), (&expected.thought, &expected.text), "{name} {index}");
            assert_eq!((answer.stop, answer.cut), (expected.stop, expected.cut));
        };
        for (index, question) in questions.iter().enumerate().chain(questions.iter().enumerate().rev()) {
            // 멈춘 뒤에도, 초안이 없어도 같은 답이 나온다.
            for calls in [0, 1, 2, 5] {
                let count = Cell::new(0);
                let (stopped, ..) = ask(&mut chat, question, &|| count.replace(count.get() + 1) == calls);
                assert!(stopped.stop == Stop::Aborted || count.get() <= calls);
            }
            same(&mut chat, index, question);
            same(&mut chat, index, &Question { source: "", limit: Some(80), ..*question });
        }
        drop(chat);
        // 저장하면서, 그리고 저장한 것으로 연다.
        for first in [true, false] {
            let mut chat = open(file, Some(&dir));
            let unsaved = chat.unsaved();
            assert_eq!(unsaved.is_some(), first);
            if let Some(unsaved) = unsaved {
                unsaved.save().unwrap();
            }
            assert!(chat.prepare(&FIXED, false, &never).unwrap());
            same(&mut chat, 0, &questions[0]);
            same(&mut chat, 4, &questions[4]);
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}

const EVERY_MODEL: [(&str, &str); 4] = [
    MODELS[0],
    MODELS[1],
    ("gemma4", "gemma-4-E2B-gguf/gemma-4-E2B_q4_0-it.gguf"),
    ("raon1", "raon-1-nano-gguf/raon-1-nano-Q4_K_M.gguf"),
];

/// 저장해 둔 지시문의 상태로 시작한 답은 지시문을 처음부터 읽은 답과 같다.
#[test]
#[ignore = "needs model files"]
fn a_saved_instruction_gives_the_same_answers() {
    // 창 attention이 읽는 것보다 긴 지시문.
    let long = "Keep every name, number and date exactly as it is written. ".repeat(60);
    let fixed = [Turn::System(&long), FIXED[1], FIXED[2]];
    let user = format!("글: {SOURCE}\n지시: 존댓말로 바꿔 줘");
    let turns = [&fixed[..], &[Turn::User(&user)]].concat();
    let never = || false;
    for (name, file) in EVERY_MODEL {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-prefix"));
        let _ = fs::remove_dir_all(&dir);
        let prefixes = || {
            let files = fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().path());
            files.filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("prefix-")).collect::<Vec<_>>()
        };
        let answers = |chat: &mut Chat| {
            [None, Some(24)].map(|thinking| {
                let started = Instant::now();
                assert!(chat.prepare(&fixed, thinking.is_some(), &never).unwrap());
                let prepared = started.elapsed().as_millis();
                let sampling = Some(Sampling::GREEDY);
                let question = Question {
                    turns: &turns,
                    fixed: fixed.len(),
                    thinking,
                    source: SOURCE,
                    limit: None,
                    sampling,
                    seed: 0,
                };
                let (answer, ..) = ask(chat, &question, &never);
                println!(
                    "{name}: prepared in {prepared} ms, {} prompt tokens, {:?}",
                    answer.tokens.prompt, answer.text
                );
                (answer.thought, answer.text, answer.stop)
            })
        };
        let expected = answers(&mut open(file, None));
        let mut chat = open(file, Some(&dir));
        if let Some(unsaved) = chat.unsaved() {
            unsaved.save().unwrap();
        }
        assert_eq!(answers(&mut chat), expected);
        drop(chat);
        let saved = prefixes();
        println!("{name}: {:?} bytes", saved.iter().map(|path| path.metadata().unwrap().len()).collect::<Vec<_>>());
        assert!(!saved.is_empty());
        let times = |paths: &[PathBuf]| {
            paths.iter().map(|path| path.metadata().unwrap().modified().unwrap()).collect::<Vec<_>>()
        };
        let before = times(&saved);

        // 다시 열면 저장한 것을 올린다. 메모리를 돌려준 뒤에도 그렇다.
        let mut chat = open(file, Some(&dir));
        assert_eq!(answers(&mut chat), expected);
        chat.trim();
        assert_eq!(answers(&mut chat), expected);
        assert!(times(&saved).iter().zip(&before).all(|(now, before)| now > before), "the files were not used");
        chat.trim();

        // 깨진 파일은 쓰지 않고 다시 만든다.
        for path in &saved {
            let mut bytes = fs::read(path).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            fs::write(path, bytes).unwrap();
        }
        assert_eq!(answers(&mut chat), expected);
        assert_eq!(prefixes().len(), saved.len());
        drop(chat);
        fs::remove_dir_all(&dir).unwrap();
    }
}

/// 무엇이든 적어도 된다.
struct Anything;

impl Rule for Anything {
    fn fits(&self, _: &[u8]) -> bool {
        true
    }
    fn take(&mut self, _: &[u8]) {}
    fn may_end(&self) -> bool {
        true
    }
}

/// `words`를 차례로 적거나 건너뛰기만 한다. 낱말의 앞에는 빈칸이 하나 있고, 글의 맨 앞에서는 없어도 된다.
struct Copies {
    words: Vec<String>,
    /// 지금 있을 수 있는 자리. 낱말의 번호와 그 안에서 적은 바이트의 수다. 아직 아무것도 적지 않았으면 비어 있다.
    places: Vec<(usize, usize)>,
}

impl Copies {
    fn new(source: &str) -> Self {
        let words = source.split_whitespace().map(|word| format!(" {word}")).collect();
        Self { words, places: Vec::new() }
    }

    fn after(&self, bytes: &[u8]) -> Vec<(usize, usize)> {
        let mut places = self.places.clone();
        if places.is_empty() {
            places = (0..self.words.len()).flat_map(|word| [(word, 0), (word, 1)]).collect();
        }
        for &byte in bytes {
            let step = |(word, at): (usize, usize)| {
                let ended = at == self.words[word].len();
                let next =
                    if ended { (word + 1..self.words.len()).map(|word| (word, 0)).collect() } else { vec![(word, at)] };
                next.into_iter()
                    .filter(|&(word, at)| self.words[word].as_bytes()[at] == byte)
                    .map(|(word, at)| (word, at + 1))
            };
            places = places.into_iter().flat_map(step).collect();
            places.sort_unstable();
            places.dedup();
        }
        places
    }
}

impl Rule for Copies {
    fn fits(&self, bytes: &[u8]) -> bool {
        !self.after(bytes).is_empty()
    }
    fn take(&mut self, bytes: &[u8]) {
        self.places = self.after(bytes);
    }
    fn may_end(&self) -> bool {
        self.places.iter().any(|&(word, at)| at == self.words[word].len())
    }
}

/// 모두 허락하면 규칙이 없을 때와 답이 같다. 옮겨 적기만 허락하면 다른 낱말을 적지 않는다.
#[test]
#[ignore = "needs model files"]
fn an_answer_keeps_to_the_rule() {
    let source = "음 그 회의는 어 월요일 아니 화요일 오후 두 시에 2층에서 하고요 자료는 그 제가 어 미리 보내 드릴게요.";
    let fixed = [
        Turn::System("Remove filler words and words the speaker took back. Output only the cleaned text."),
        Turn::User("음 사과를 어 세 개 아니 네 개 샀어요."),
        Turn::Assistant { thought: "", text: "사과를 네 개 샀어요." },
    ];
    let turns = [&fixed[..], &[Turn::User(source)]].concat();
    let models = MODELS.into_iter().chain([("gemma4", "gemma-4-E2B-gguf/gemma-4-E2B_q4_0-it.gguf")]);
    for (name, file) in models {
        let mut chat = open(file, None);
        let sampling = Some(Sampling::GREEDY);
        let question =
            Question { turns: &turns, fixed: fixed.len(), thinking: None, source, limit: None, sampling, seed: 1 };
        let mut ask = |rule: Option<&mut dyn Rule>| {
            let mut listener = Listener { aborted: &|| false, piece: &mut |_| {} };
            let answer = match rule {
                Some(rule) => chat.answer_within(&question, &mut listener, rule),
                None => chat.answer(&question, &mut listener),
            };
            let answer = answer.unwrap();
            println!(
                "{name}: answer {:.1?}, {} tokens in {} passes, {:?}\n  {}",
                answer.times.answering, answer.tokens.answering, answer.passes, answer.stop, answer.text
            );
            answer
        };
        for _ in 0..3 {
            let (free, same) = (ask(None), ask(Some(&mut Anything)));
            assert_eq!((&same.text, same.stop, same.tokens.answering), (&free.text, free.stop, free.tokens.answering));
            let mut rule = Copies::new(source);
            let copied = ask(Some(&mut rule));
            assert_eq!(copied.stop, Stop::End, "{name}");
            let mut said = source.split(' ');
            assert!(copied.text.split(' ').all(|word| said.any(|said| said == word)), "{name}: {}", copied.text);
        }
    }
}
