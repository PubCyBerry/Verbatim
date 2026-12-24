//! 저절로 다듬은 글의 확인(`polish::check`)을 재는 도구.
//!
//! `polish < 글.tsv`: 열은 번호, 전사한 글, 다듬은 글, 기대한 글이다. 기대한 글이 전사한 글과 같으면 고칠 것이 없는 글이다. 문항마다 판정과
//! 까닭을 출력하고, 종류마다 센다.
//!
//! `polish score < 답.jsonl`: 칸은 `said`(모델에 넘긴 글), `tidied`(모델의 답), `expected`(기대한 글), `also`(그 밖에 맞는 글)이다. 글은 출력하지 않고 수만
//! 출력하므로 처음 보는 문항을 재는 데 쓴다. 끝 마침표만 다른 글은 같은 것으로 센다. `polish score show`는 틀린 문항도 출력한다.
//!
//! `polish worth < 답.jsonl`: 모델에 묻지 않는 글(`polish::worth`)의 수와, 그래서 놓치는 고침의 수를 출력한다. 언어는 `language` 칸에서 읽는다.
//! `polish worth show`는 놓치는 글과, 고칠 것이 없는데 묻는 글도 출력한다.
//!
//! `polish mend < 글.txt`: 한 줄에 하나씩 있는 글 가운데 `polish::mend`가 고친 것을 출력한다.
//!
//! 환경 변수 `WIDE`가 있으면 위의 것을 모두 넓은 확인(`polish::check_wide`)으로 잰다.
//!
//! `polish time`: 되풀이가 많은 글을 확인하는 데 걸리는 시간을 출력한다.
//!
//! `polish break < 글.txt`: 한 줄에 하나씩 있는 글의 낱말을 빼고, 바꾸고, 더한 틀린 답을 만들어, 받아들인 것을 모두 출력한다.

use std::{
    collections::BTreeMap,
    io::{Read, stdin},
};

use verbatim_core::polish::{Fault, accept, check, check_wide, mend, worth};

fn judge(said: &str, tidied: &str) -> Result<(), Fault> {
    if std::env::var_os("WIDE").is_some() { check_wide(said, tidied) } else { check(said, tidied) }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("time") {
        return timed();
    }
    let mut text = String::new();
    stdin().read_to_string(&mut text).expect("standard input is UTF-8");
    let lines = text.lines().filter(|line| !line.is_empty() && !line.starts_with('#'));
    if std::env::args().nth(1).as_deref() == Some("mend") {
        let (mut all, mut changed) = (0, 0);
        for line in lines {
            all += 1;
            if let Some(mended) = mend(line) {
                changed += 1;
                println!("  < {line}\n  > {mended}");
            }
        }
        return println!("{changed} of {all} mended");
    }
    if std::env::args().nth(1).as_deref() == Some("break") {
        return broken(&lines.map(|line| line.replace("\\n", "\n")).collect::<Vec<_>>());
    }
    if std::env::args().nth(1).as_deref() == Some("score") {
        return score(lines, std::env::args().nth(2).as_deref() == Some("show"));
    }
    if std::env::args().nth(1).as_deref() == Some("worth") {
        return asked(lines, std::env::args().nth(2).as_deref() == Some("show"));
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let letters =
        |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    for line in lines {
        let cells: Vec<String> = line.split('\t').map(|cell| cell.replace("\\n", "\n")).collect();
        let [id, said, tidied, wanted] = &cells[..] else {
            println!("skipped a line without four columns: {line}");
            continue;
        };
        let clean = said == wanted;
        let answer = if tidied == said {
            "모델이 그대로 둠"
        } else if letters(tidied) == letters(wanted) {
            "모델이 맞게 고침"
        } else {
            "모델이 다르게 고침"
        };
        let result = judge(said, tidied);
        let (what, why) = match &result {
            Ok(()) => ("받음", String::new()),
            Err(fault) => ("둠", format!("{fault:?}")),
        };
        let about = if clean { "고칠 것 없음" } else { "고칠 것 있음" };
        *counts.entry(format!("{about}, {answer}, {what}")).or_default() += 1;
        if let Err(fault) = &result {
            let name = format!("{fault:?}");
            *counts.entry(format!("까닭 {}", name.split('(').next().unwrap_or_default())).or_default() += 1;
        }
        if tidied != said {
            let show = |text: &str| text.replace('\n', "\\n");
            println!(
                "{id} {about}, {answer}, {what} {why}\n  < {}\n  > {}\n  = {}",
                show(said),
                show(tidied),
                show(wanted)
            );
        }
    }
    for (name, count) in counts {
        println!("{name}: {count}");
    }
}

fn score<'a>(lines: impl Iterator<Item = &'a str>, shows: bool) {
    const NAMES: [&str; 8] = [
        "모두",
        "규칙만으로 맞음",
        "모델의 답을 모두 넣으면 맞음",
        "확인을 거치면 맞음",
        "맞던 글을 망침",
        "틀린 답을 넣음",
        "맞는 답을 버림",
        "모델이 고친 답을 넣음",
    ];
    let mut counts = [0; NAMES.len()];
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let plain = |text: &str| text.trim().trim_end_matches(['.', '。']).to_owned();
    for line in lines {
        let row: serde_json::Value = serde_json::from_str(line).expect("each line is a JSON object");
        let text = |name: &str| row[name].as_str().unwrap_or_default().to_owned();
        let (said, tidied) = (text("said"), text("tidied"));
        let also = row["also"].as_array().into_iter().flatten().filter_map(|text| text.as_str().map(plain));
        let right: Vec<String> = also.chain([plain(&text("expected"))]).collect();
        let is_right = |text: &str| right.contains(&plain(text));
        let (result, turned) = (judge(&said, &tidied), plain(&said) != plain(&tidied));
        let kept = if result.is_ok() { &tidied } else { &said };
        let facts = [
            true,
            is_right(&said),
            is_right(&tidied),
            is_right(kept),
            is_right(&said) && !is_right(kept),
            turned && result.is_ok() && !is_right(&tidied),
            result.is_err() && is_right(&tidied) && !is_right(&said),
            turned && result.is_ok(),
        ];
        for (count, fact) in counts.iter_mut().zip(facts) {
            *count += usize::from(fact);
        }
        if let Err(fault) = &result {
            let name = format!("{fault:?}");
            *reasons.entry(name.split('(').next().unwrap_or_default().to_owned()).or_default() += 1;
        }
        if shows && (facts[4] || facts[5] || facts[6]) {
            println!("{} {result:?}\n  < {said}\n  > {tidied}\n  = {}", text("id"), text("expected"));
        }
    }
    for (name, count) in NAMES.iter().zip(counts) {
        println!("{name}: {count}");
    }
    println!("버린 까닭: {reasons:?}");
}

fn asked<'a>(lines: impl Iterator<Item = &'a str>, shows: bool) {
    let mut counts = [0; 7];
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let plain = |text: &str| text.trim().trim_end_matches(['.', '。']).to_owned();
    for line in lines {
        let row: serde_json::Value = serde_json::from_str(line).expect("each line is a JSON object");
        let text = |name: &str| row[name].as_str().unwrap_or_default().to_owned();
        let (said, tidied) = (text("said"), text("tidied"));
        let also = row["also"].as_array().into_iter().flatten().filter_map(|text| text.as_str().map(plain));
        let right: Vec<String> = also.chain([plain(&text("expected"))]).collect();
        let (clean, asks) = (right.contains(&plain(&said)), worth(&said, Some(&text("language"))));
        // 물었다면 맞게 고쳐졌을 글이다.
        let fixed = !clean && right.contains(&plain(&tidied)) && judge(&said, &tidied).is_ok();
        let facts = [true, clean, clean && !asks, !clean, !clean && !asks, fixed && !asks, fixed];
        for (count, fact) in counts.iter_mut().zip(facts) {
            *count += usize::from(fact);
        }
        if fixed && !asks {
            *kinds.entry(text("kind")).or_default() += 1;
        }
        if shows && (fixed && !asks || clean && asks) {
            println!("{} {}\n  < {said}\n  > {tidied}", if clean { "괜히 물음" } else { "놓침" }, text("id"));
        }
    }
    let [all, clean, skipped, wrong, unasked, lost, fixed] = counts;
    println!("모두 {all}");
    println!("고칠 것이 없는 글 {clean} 가운데 묻지 않음 {skipped}");
    println!("고칠 것이 있는 글 {wrong} 가운데 묻지 않음 {unasked}");
    println!("물으면 맞게 고쳐지는 글 {fixed} 가운데 놓침 {lost}: {kinds:?}");
}

fn timed() {
    let many = |word: &str, count: usize| vec![word; count].join(" ");
    for (name, word, count) in
        [("오늘", "오늘", 40), ("오늘", "오늘", 100), ("구", "저는 아니 그 음 세 시", 14), ("영어", "in the", 50)]
    {
        let said = many(word, count);
        for (what, tidied) in [("맞는 답", many(word, count / 2)), ("틀린 답", format!("{} 끝", many(word, count / 2)))]
        {
            let started = std::time::Instant::now();
            let result = judge(&said, &tidied);
            let checked = started.elapsed();
            worth(&said, Some("ko"));
            let all = started.elapsed();
            println!(
                "{name} {count}번, {what}: check {checked:.1?}, worth {:.1?}, {}",
                all - checked,
                if result.is_ok() { "받음" } else { "둠" }
            );
        }
    }
    let items: Vec<String> = (1..=23).map(|at| format!("보고서 {at}번을 쓰고")).collect();
    let said = format!("할 일은 {} 끝내는 거야.", items.join(" "));
    let turned = format!("{} 3시에 만나자.", vec!["아 잠깐만, 4시에 만나자."; 24].join(" "));
    for (name, said, tidied) in [
        ("목록", &said, format!("할 일:\n- {}\n- 끝내기", items.join("\n- ").replace("쓰고", "쓰기"))),
        ("섞은 목록", &said, format!("할 일:\n- 끝내기\n- {}", items.join("\n- ").replace("쓰고", "쓰기"))),
        ("바꾼 말", &turned, "5시에 만나자.".to_owned()),
    ] {
        let started = std::time::Instant::now();
        let result = accept(said, &tidied, true);
        println!("{name}: {:.1?}, {result:?}", started.elapsed());
    }
}

fn broken(texts: &[String]) {
    let pool: Vec<&str> = texts.iter().flat_map(|text| text.split_whitespace()).collect();
    let mut counts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (row, said) in texts.iter().enumerate() {
        let words: Vec<&str> = said.split(' ').collect();
        let mut answers: Vec<(&str, String)> = Vec::new();
        for at in 0..words.len() {
            let with = |new: &[&str]| [&words[..at], new, &words[at + 1..]].concat().join(" ");
            let other = pool[(row * 31 + at * 17 + 7) % pool.len()];
            if words.len() > 1 {
                answers.push(("뺌", with(&[])));
            }
            answers.push(("바꿈", with(&[other])));
            answers.push(("더함", with(&[words[at], other])));
            if at + 1 < words.len() {
                let mut turned = words.clone();
                turned.swap(at, at + 1);
                answers.push(("자리", turned.join(" ")));
                let mut two = words.clone();
                two.drain(at..at + 2);
                if !two.is_empty() {
                    answers.push(("둘을 뺌", two.join(" ")));
                }
            }
            // 고쳐 말한다는 신호와 그 뒤의 말을 함께 뺀다.
            const CUES: [&str; 9] = ["아니", "정정", "죄송", "미안", "잘못", "no", "wait", "sorry", "actually"];
            let word = words[at].to_lowercase();
            if at > 0 && CUES.iter().any(|cue| word.trim_matches(|c: char| !c.is_alphanumeric()).starts_with(cue)) {
                for end in at + 2..=words.len() {
                    answers.push(("신호와 뒤를 뺌", [&words[..at], &words[end..]].concat().join(" ")));
                }
            }
            if let Some(place) = words[at].find(|c: char| c.is_ascii_digit()) {
                let digit = words[at].as_bytes()[place];
                let next = char::from(b'0' + (digit - b'0' + 1) % 10);
                let new = format!("{}{next}{}", &words[at][..place], &words[at][place + 1..]);
                answers.push(("수", with(&[&new])));
            }
        }
        if said.ends_with("다.") {
            answers.push(("물음", format!("{}?", said.trim_end_matches('.'))));
        }
        for (kind, answer) in answers {
            let same = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
            if kind != "물음" && same(&answer) == same(said) {
                continue;
            }
            let count = counts.entry(kind).or_default();
            count.1 += 1;
            if judge(said, &answer).is_ok() {
                count.0 += 1;
                println!("{kind}\t{}\t{}", said.replace('\n', "\\n"), answer.replace('\n', "\\n"));
            }
        }
    }
    for (kind, (passed, all)) in counts {
        println!("{kind}: {passed} of {all} accepted");
    }
}
