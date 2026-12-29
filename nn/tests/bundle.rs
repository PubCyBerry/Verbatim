//! 언어 모델을 파일 하나로 만들어도 답이 같은지 확인하는 시험. 모델이 저장소 밖에 있어서 따로 실행한다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test bundle -- --ignored --nocapture --test-threads 1
//! ```

use std::{fs, path::Path, time::Instant};

use verbatim_nn::{
    chat::{Chat, Keep, Listener, Question, Sampling, Turn},
    gguf::Gguf,
    origin,
};

const MODELS: [&str; 4] = [
    "gemma-4-E2B-gguf/gemma-4-E2B_q4_0-it.gguf",
    "lfm3/LFM3-1.7B-QAD-Q4_0.gguf",
    "qwen3-1.7b-gguf/Qwen3-1.7B-Q4_K_M.gguf",
    "raon-1-nano-gguf/raon-1-nano-Q4_K_M.gguf",
];

fn answer(chat: &mut Chat) -> String {
    let source = "내일 오전 10시에 3층에서 만나자. 우산은 꼭 챙겨 와.";
    let user = format!("글: {source}\n지시: 존댓말로 바꿔 줘");
    let question = Question {
        turns: &[
            Turn::System("Edit the Korean text as the user asks. Output only the edited text."),
            Turn::User(&user),
        ],
        fixed: 1,
        thinking: None,
        source,
        limit: None,
        sampling: Some(Sampling::GREEDY),
        seed: 0,
    };
    chat.answer(&question, &mut Listener { aborted: &|| false, piece: &mut |_| {} }).unwrap().text
}

/// 파일에 든 것을 저장소의 목록과 비교한다.
///
/// 다르면 이미 만든 파일을 열지 못한다. GGUF는 지웠으므로 사용자가 모델을 다시 받아야 한다. 정말 필요한 변경인지 먼저 확인하고,
/// `nn/src/bundle.rs`의 설명을 따른다. `UPDATE=1`로 실행하면 목록을 새로 쓴다.
fn compare_contents(model: &str, contents: &[String]) {
    let name = Path::new(model).with_extension("txt");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bundle").join(name.file_name().unwrap());
    if std::env::var_os("UPDATE").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents.join("\n") + "\n").unwrap();
    }
    let known = fs::read_to_string(&path).unwrap();
    let known: Vec<_> = known.lines().collect();
    let missing: Vec<_> = known.iter().filter(|line| !contents.iter().any(|own| own == *line)).collect();
    let added: Vec<_> = contents.iter().filter(|line| !known.contains(&line.as_str())).collect();
    assert!(missing.is_empty() && added.is_empty(), "{model}: no longer {missing:?}, now {added:?}");
}

#[test]
#[ignore = "needs model files"]
fn a_bundle_answers_like_the_gguf() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for name in MODELS {
        let path = root.join("models").join(name);
        let dir = root.join("target").join(format!("bundle-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let bundle = dir.join("model.bundle");
        let expected = answer(&mut Chat::open(&path, 4, &Keep::default()).unwrap());

        let keep = Keep { origin: Some([1; 32]), bundle: Some(&bundle), prefixes: Some(&dir), rough: true };
        let started = Instant::now();
        let mut chat = Chat::open(&path, 4, &keep).unwrap();
        let opened = started.elapsed();
        assert_eq!(answer(&mut chat), expected, "{name}");
        let unsaved = chat.unsaved().unwrap();
        let (left, started) = (unsaved.bytes(), Instant::now());
        unsaved.save().unwrap();
        let saved = started.elapsed();
        assert_eq!(answer(&mut chat), expected, "{name}");
        drop(chat);
        assert_eq!(origin(&bundle), Some([1; 32]));
        compare_contents(name, &Gguf::open(&bundle).unwrap().contents());

        let started = Instant::now();
        let mut chat = Chat::open(&bundle, 4, &Keep { prefixes: Some(&dir), ..Keep::default() }).unwrap();
        let again = started.elapsed();
        assert_eq!(answer(&mut chat), expected, "{name}");
        println!(
            "{name}: {} -> {} bytes, opened in {opened:.1?}, wrote the other {left} bytes in {saved:.1?}, opened \
             the bundle in {again:.1?}\n  {expected}",
            fs::metadata(&path).unwrap().len(),
            fs::metadata(&bundle).unwrap().len(),
        );
        drop(chat);
        fs::remove_dir_all(&dir).unwrap();
    }
}
