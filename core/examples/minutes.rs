//! 회의록에 넣을 후보를 찾아 출력한다. 한 줄에 "이름: 말"을 적은 파일과 회의의 길이(분)를 준다.
//!
//! cargo run --package verbatim-core --example minutes -- <글.txt> <분>

use std::{env, fs};

use verbatim_core::minutes::{Line, candidates};

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [path, minutes] = &arguments[..] else { panic!("minutes <text file> <minutes>") };
    let text = fs::read_to_string(path).expect("the file should be readable");
    let mut names: Vec<&str> = Vec::new();
    let mut lines = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let (name, text) = line.split_once(": ").unwrap_or(("", line));
        let speaker = names.iter().position(|known| *known == name).unwrap_or_else(|| {
            names.push(name);
            names.len() - 1
        });
        lines.push(Line { speaker: Some(speaker as i32), text });
    }
    let minutes: f64 = minutes.parse().expect("the length should be a number");
    for found in candidates(&lines, (minutes * 60_000.0) as u64) {
        let changed = found.changed.map(|(what, line)| format!("{what:?} {}", line + 1)).unwrap_or_default();
        println!("{}|{:?}|{}|{changed}|{}", found.line + 1, found.kind, found.unclear, lines[found.line].text);
    }
}
