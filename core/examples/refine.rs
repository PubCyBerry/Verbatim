//! 글 다듬기의 규칙을 자료로 확인하는 도구.
//!
//! - `refine lines < 글`: 한 줄에 하나씩 다듬어 `= 그대로인 글`이나 `< 말한 글`, `> 다듬은 글`로 출력한다. ` | `는 구간을 나눈다.
//! - `refine score [-v] 자료.jsonl...`: `spoken`을 다듬어 `refined`와 견준다. `-v`를 붙이면 어긋난 줄을 모두 출력한다.

use std::{
    collections::HashMap,
    io::{Read, stdin},
};

use verbatim_core::refine::{Edit, Kind, Piece, Rules, refine, refine_all};

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("lines") => lines(),
        Some("score") => score(args.collect()),
        _ => eprintln!("usage: refine lines | refine score [-v] FILE..."),
    }
}

fn lines() {
    let mut text = String::new();
    stdin().read_to_string(&mut text).expect("standard input is UTF-8");
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let pieces: Vec<Piece> = line.split(" | ").map(|text| Piece { text, words: &[], language: None }).collect();
        let refined: Vec<String> = refine_all(&pieces, Rules::ALL).into_iter().map(|r| r.text).collect();
        let refined = refined.join(" | ").replace('\n', "\\n");
        if refined == line { println!("= {line}") } else { println!("< {line}\n> {refined}") }
    }
}

fn keys(text: &str) -> Vec<String> {
    let core = |word: &str| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    text.split_whitespace().map(core).filter(|key| !key.is_empty()).collect()
}

fn count(keys: &[String]) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    keys.iter().for_each(|key| *counts.entry(key.as_str()).or_default() += 1);
    counts
}

/// 앞의 목록에서 뒤의 목록에 있는 것을 하나씩 뺀 나머지.
fn beyond(left: &[String], right: &[String]) -> Vec<String> {
    let mut right = count(right);
    let extra = |key: &&String| match right.get_mut(key.as_str()) {
        Some(n) if *n > 0 => {
            *n -= 1;
            false
        }
        _ => true,
    };
    left.iter().filter(extra).cloned().collect()
}

fn score(args: Vec<String>) {
    let verbose = args.iter().any(|arg| arg == "-v");
    let mut totals = [0usize; 5];
    for path in args.iter().filter(|arg| *arg != "-v") {
        let text = std::fs::read_to_string(path).expect("the file can be read");
        for (line, row) in text.lines().enumerate() {
            let row: serde_json::Value = serde_json::from_str(row).expect("each line is JSON");
            let field = |name: &str| row[name].as_str().unwrap_or_default();
            let (spoken, wanted) = (field("spoken").trim(), field("refined"));
            let language = if field("lang") == "en" { "en" } else { "ko" };
            let got = refine(spoken, &[], Some(language), Rules::ALL);
            let (spoken_keys, wanted_keys, got_keys) = (keys(spoken), keys(wanted), keys(&got.text));

            // 규칙이 뺐는데 정답에는 남아 있는 말.
            let removed = got.edits.iter().filter(|e| matches!(e.kind, Kind::Filler | Kind::Repeat | Kind::Repair));
            let removed: Vec<String> = removed.flat_map(|e| keys(&spoken[e.start..e.end])).collect();
            let missing = beyond(&wanted_keys, &got_keys);
            let dropped: Vec<&String> = removed.iter().filter(|key| missing.contains(key)).collect();
            // 원문에도 정답에도 없는 말. 숫자는 따로 센다.
            let new = beyond(&beyond(&got_keys, &spoken_keys), &wanted_keys);
            let invented: Vec<&String> = new.iter().filter(|k| !k.contains(|c: char| c.is_ascii_digit())).collect();
            // 뺀 말과 그 앞뒤.
            let cuts = || {
                let near = |e: &Edit| {
                    let before: String = spoken[..e.start].chars().rev().take(12).collect();
                    let before: String = before.chars().rev().collect();
                    let after: String = spoken[e.end..].chars().take(16).collect();
                    format!("{before}[{}]{after}", &spoken[e.start..e.end])
                };
                let cut = got.edits.iter().filter(|e| matches!(e.kind, Kind::Repeat | Kind::Repair | Kind::Filler));
                cut.map(near).collect::<Vec<_>>().join("\n    ")
            };
            let marks = [true, got.text == wanted, got_keys == wanted_keys, !dropped.is_empty(), !invented.is_empty()];
            totals.iter_mut().zip(marks).for_each(|(total, mark)| *total += usize::from(mark));
            let show = |name: &str, detail: String| {
                if verbose {
                    let line = line + 1;
                    println!("{name} {path}:{line} {detail}\n  < {spoken}\n  > {}", got.text.replace('\n', "\\n"));
                }
            };
            if !dropped.is_empty() {
                show("dropped", format!("{dropped:?}\n    {}", cuts()));
            }
            if !invented.is_empty() {
                show("invented", format!("{invented:?}"));
            }
        }
    }
    let [rows, same, same_words, dropped, invented] = totals;
    println!("{rows} pairs, {same} equal, {same_words} equal but for marks and breaks");
    println!("{dropped} dropped words, {invented} new words");
}
