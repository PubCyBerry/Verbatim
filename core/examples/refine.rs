//! 글 다듬기의 규칙을 자료로 확인하는 도구.
//!
//! - `refine lines < 글`: 한 줄에 하나씩 다듬어 `= 그대로인 글`이나 `< 말한 글`, `> 다듬은 글`로 출력한다. ` | `는 구간을 나눈다.
//! - `refine accept [-v] 출력.jsonl...`: 모델이 낸 `output`을 문장마다 받아들일지 정하고 `refined`와 견준다. `-v`를 붙이면
//!   받아들이지 않은 문장을 모두 출력한다.
//! - `refine score [-v] 자료.jsonl...`: `spoken`을 다듬어 `refined`와 견준다. `-v`를 붙이면 어긋난 줄을 모두 출력한다.

use std::{
    collections::HashMap,
    io::{Read, stdin},
};

use verbatim_core::refine::{Edit, Fault, Kind, Piece, Rules, accept, apply, compare, refine, refine_all, verify};

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("lines") => lines(),
        Some("score") => score(args.collect()),
        Some("accept") => judge(args.collect()),
        _ => eprintln!("usage: refine lines | refine score [-v] FILE... | refine accept [-v] FILE..."),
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

/// 정답에서 숫자 하나를 바꾼 글, 다른 글의 낱말을 끼워 넣은 글, 가운데 문장 하나를 뺀 글.
fn spoil(text: &str, other: &str) -> [Option<String>; 3] {
    let digit = text.char_indices().rfind(|(_, c)| c.is_ascii_digit()).map(|(at, c)| {
        let new = (c.to_digit(10).unwrap_or(0) + 3) % 10;
        format!("{}{new}{}", &text[..at], &text[at + 1..])
    });
    let word = other.split_whitespace().rfind(|w| w.chars().count() > 3 && !text.contains(*w));
    let inserted = word.and_then(|word| text.find(' ').map(|at| format!("{} {word}{}", &text[..at], &text[at..])));
    let sentences: Vec<&str> = text.split_inclusive(". ").collect();
    let lost = (sentences.len() > 2).then(|| [&sentences[..1], &sentences[2..]].concat().concat());
    [digit, inserted, lost]
}

fn judge(args: Vec<String>) {
    let verbose = args.iter().any(|arg| arg == "-v");
    let (mut rows, mut equal, mut touched, mut refused, mut rejected_right, mut slipped) = (0, [0; 3], 0, 0, 0, 0);
    for path in args.iter().filter(|arg| *arg != "-v") {
        let text = std::fs::read_to_string(path).expect("the file can be read");
        for (line, row) in text.lines().enumerate() {
            let row: serde_json::Value = serde_json::from_str(row).expect("each line is JSON");
            let field = |name: &str| row[name].as_str().unwrap_or_default();
            let (spoken, wanted, output) = (field("spoken").trim(), field("refined"), field("output").trim());
            let language = if field("lang") == "en" { "en" } else { "ko" };
            let ruled = refine(spoken, &[], Some(language), Rules::ALL);
            let (accepted, refusals) = accept(spoken, &[], &ruled, output, &[]);
            assert_eq!(apply(spoken, &accepted.edits), accepted.text);
            rows += 1;
            for (count, text) in equal.iter_mut().zip([ruled.text.as_str(), output, &accepted.text]) {
                *count += usize::from(text == wanted);
            }
            touched += usize::from(!refusals.is_empty());
            refused += refusals.len();
            rejected_right += usize::from(output == wanted && !refusals.is_empty());
            // 정답에는 있는데 받아들인 글에서 빠진 말과, 정답에도 말한 글에도 없는 말.
            let (wanted_keys, got_keys) = (keys(wanted), keys(&accepted.text));
            let lost = beyond(&beyond(&wanted_keys, &got_keys), &beyond(&wanted_keys, &keys(spoken)));
            let new = beyond(&beyond(&got_keys, &wanted_keys), &keys(spoken));
            slipped += usize::from(!lost.is_empty());
            if verbose && (!lost.is_empty() || !new.is_empty()) {
                let text = one_line(&accepted.text);
                println!(
                    "slipped {path}:{} lost {lost:?} new {new:?}\n  < {spoken}\n  a {text}\n  w {}",
                    line + 1,
                    one_line(wanted)
                );
            }
            if verbose && !refusals.is_empty() {
                println!("{path}:{}\n  < {spoken}\n  m {}\n  w {}", line + 1, one_line(output), one_line(wanted));
                for refusal in refusals {
                    println!("  {:?} in {:?}", refusal.fault, &spoken[refusal.range]);
                }
            }
        }
    }
    let [ruled, model, accepted] = equal;
    println!("{rows} rows, equal to the answer: rules {ruled}, model {model}, accepted {accepted}");
    println!("{refused} sentences in {touched} rows put back, {rejected_right} of them in right answers");
    println!("{slipped} accepted rows lack a spoken word of the answer");
}

fn one_line(text: &str) -> String {
    text.replace('\n', "\\n")
}

fn score(args: Vec<String>) {
    let verbose = args.iter().any(|arg| arg == "-v");
    let mut totals = [0usize; 8];
    let mut caught = [(0usize, 0usize); 3];
    let mut previous = String::new();
    let mut partly = 0;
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
            let edits = compare(spoken, wanted);
            assert_eq!(apply(spoken, &edits), wanted);
            let refused = verify(spoken, wanted, &[]).err();
            // 정답을 모두 받아들인 것만 센다.
            let whole = accept(spoken, &[], &got, wanted, &[]).1.is_empty();
            partly += usize::from(!whole);
            // 정답을 일부러 망가뜨린 글을 가려내는지 본다.
            for (mark, spoiled) in caught.iter_mut().zip(spoil(wanted, &previous)) {
                if let Some(spoiled) = spoiled.filter(|_| whole) {
                    let (_, refusals) = accept(spoken, &[], &got, &spoiled, &[]);
                    *mark = (mark.0 + 1, mark.1 + usize::from(!refusals.is_empty()));
                }
            }
            previous = wanted.to_owned();
            let refused_rules = verify(spoken, &got.text, &[]).err();
            // 말한 수에서 나오지 않은 숫자.
            let odd = matches!(refused_rules, Some(Fault::Number(_)));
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
            let marks = [
                true,
                got.text == wanted,
                got_keys == wanted_keys,
                !dropped.is_empty(),
                !invented.is_empty(),
                odd,
                refused.is_some(),
                refused_rules.is_some(),
            ];
            totals.iter_mut().zip(marks).for_each(|(total, mark)| *total += usize::from(mark));
            let show = |name: &str, detail: String| {
                if verbose {
                    let got = if name == "refused" { wanted } else { &got.text };
                    let line = line + 1;
                    println!("{name} {path}:{line} {detail}\n  < {spoken}\n  > {}", got.replace('\n', "\\n"));
                }
            };
            if !dropped.is_empty() {
                show("dropped", format!("{dropped:?}\n    {}", cuts()));
            }
            if !invented.is_empty() {
                show("invented", format!("{invented:?}"));
            }
            if let Some(fault) = refused {
                show("refused", format!("{fault:?}"));
            }
            if let Some(fault) = refused_rules {
                show("refused-rules", format!("{fault:?}"));
            }
        }
    }
    let [rows, same, same_words, dropped, invented, odd, refused, refused_rules] = totals;
    println!("{rows} pairs, {same} equal, {same_words} equal but for marks and breaks");
    println!("{dropped} dropped words, {invented} new words, {odd} different numbers");
    let names = ["a changed digit", "a word from elsewhere", "a lost sentence"];
    for (name, (all, caught)) in names.iter().zip(caught) {
        println!("accept caught {caught} of {all} answers with {name}");
    }
    println!("accept put back a sentence of {partly} right answers");
    println!("{refused} right answers and {refused_rules} rule outputs refused by verify");
}
