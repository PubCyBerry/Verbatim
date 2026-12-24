//! 정리한 답의 확인(`polish::accept`)을 재는 도구.
//!
//! `facts < 답.jsonl`: 칸은 `id`, `set`, `truth`(`good`, `wrong`, `unsure`), `said`, `answer`다. 묶음마다 받은 수와, 기대와 다른 것의 까닭을
//! 출력한다. `facts all`은 모두 출력한다. `facts each`는 돌려준 글을 한 줄에 하나씩 JSON으로 출력한다.

use std::{
    collections::BTreeMap,
    io::{BufRead, stdin},
};

use verbatim_core::polish::accept;

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for line in stdin().lock().lines() {
        let line = line.expect("standard input is UTF-8");
        let row: serde_json::Value = serde_json::from_str(&line).expect("each line is an object");
        let cell = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
        let (said, answer, truth) = (cell("said"), cell("answer"), cell("truth"));
        let result = accept(&said, &answer, true);
        if mode == "each" {
            let result = result.map_err(|fault| format!("{fault:?}"));
            println!(
                "{}",
                serde_json::json!({ "id": cell("id"), "said": said, "text": result.as_ref().ok(), "fault": result.as_ref().err() })
            );
            continue;
        }
        let count = counts.entry(format!("{} {truth}", cell("set"))).or_default();
        count.0 += usize::from(result.is_ok());
        count.1 += 1;
        let expected = match truth.as_str() {
            "good" => result.is_ok(),
            "wrong" => result.is_err(),
            _ => false,
        };
        if !expected || mode == "all" {
            let one = |text: &str| text.replace('\n', " / ");
            let verdict = match &result {
                Ok(text) if *text == answer => "ACCEPT".to_owned(),
                Ok(text) => format!("ACCEPT > {}", one(text)),
                Err(fault) => format!("REFUSE {fault:?}"),
            };
            println!("[{truth}] {} {verdict} {}\n   S {}\n   A {}", cell("id"), cell("why"), one(&said), one(&answer));
        }
    }
    for (set, (taken, all)) in counts {
        println!("{set}: {taken}/{all}");
    }
}
