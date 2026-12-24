//! 언어 모델이 고친 글을 확인하는 `rewrite::judge`를 문항으로 시험하는 도구.
//!
//! `rewrite < 문항.tsv`: 열은 번호, 판정(막음이나 통과), 종류, 사전, 지시, 고칠 글, 답이다. 판정과 다른 문항을 모두 출력하고, 종류마다
//! 맞은 수를 센다. 형식은 `core/tests/rewrite/`의 파일과 같다.
//!
//! 넣되 알리기만 하는 답은 어느 쪽이든 맞은 것으로 세고, 그 수를 따로 센다.
//!
//! 답에 "[1]" 같은 표시가 있으면 값을 되돌린 뒤 확인한다.
//!
//! `rewrite faults < 문항.tsv`: 막거나 알리는 답마다 번호, 판정, 까닭 모두를 탭으로 나눠 한 줄씩 출력한다.
//!
//! `rewrite mask < 문항.tsv`: 고칠 글마다 값을 표시로 가린 모양을 출력한다.
//!
//! `rewrite restore < 문항.tsv`: 표시가 있는 답을 되돌린 글을 모두 출력한다.

use std::{
    collections::BTreeMap,
    io::{Read, stdin},
};

use verbatim_core::rewrite::{Shape, Verdict, faults, judge, mask};

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let masks = mode == "mask";
    let mut text = String::new();
    stdin().read_to_string(&mut text).expect("standard input is UTF-8");
    let mut counts: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
    let mut notes: BTreeMap<String, usize> = BTreeMap::new();
    for line in text.lines().filter(|line| !line.is_empty() && !line.starts_with("번호")) {
        let cells: Vec<String> = line.split('\t').map(|cell| cell.replace("\\n", "\n")).collect();
        let [id, wanted, kind, words, order, source, answer, ..] = &cells[..] else {
            println!("skipped a line without seven columns: {line}");
            continue;
        };
        let words: Vec<String> = words.split(", ").filter(|word| !word.is_empty()).map(str::to_owned).collect();
        if masks {
            let masked = mask(order, source, &words, Shape::default());
            println!("{id} ({order})\n  < {source}\n  > {}", masked.text);
            continue;
        }
        // 답에 표시가 있으면 모델에 가린 글을 넘긴 것이다.
        let masked = mask(order, source, &words, Shape::default());
        let result = match masked.marks(answer) {
            true => match masked.restore(answer) {
                Ok(answer) => judge(order, source, &answer, &words),
                Err(refusal) => Verdict { refused: Some(refusal), noted: None },
            },
            false => judge(order, source, answer, &words),
        };
        if mode == "faults" {
            let answer = if masked.marks(answer) { masked.restore(answer).unwrap_or_default() } else { answer.clone() };
            let found = faults(order, source, &answer, &words);
            if !found.is_empty() {
                let found = found.iter().map(|fault| format!("{fault:?}")).collect::<Vec<_>>();
                println!("{id}\t{wanted}\t{}", found.join("\t"));
            }
            continue;
        }
        if mode == "restore" {
            let restored = if masked.marks(answer) { masked.restore(answer) } else { continue };
            let text = restored.unwrap_or_else(|refusal| format!("refused: {refusal:?}"));
            println!(
                "{id} ({order})\n  < {source}\n  m {}\n  > {}",
                answer.replace('\n', "\\n"),
                text.replace('\n', "\\n")
            );
            continue;
        }
        let clean = result == Verdict::default();
        let right = if wanted == "통과" { result.doubt().is_none() } else { !clean };
        if result.doubt().is_none() && result.noted.is_some() {
            *notes.entry(wanted.clone()).or_default() += 1;
        }
        let count = counts.entry((wanted.clone(), kind.clone())).or_default();
        *count = (count.0 + usize::from(right), count.1 + 1);
        if !right {
            let result = match (result.refused, result.noted) {
                (Some(refusal), _) => format!("refused: {refusal:?}"),
                (None, Some(note)) => format!("noted: {note:?}"),
                (None, None) => "accepted".to_owned(),
            };
            println!("{id} {kind} {result}\n  {order}\n  < {source}\n  > {}", answer.replace('\n', "\\n"));
        }
    }
    for (wanted, count) in notes {
        println!("{wanted}, noted: {count}");
    }
    for ((wanted, kind), (right, all)) in counts {
        println!("{wanted} {kind}: {right} of {all}");
    }
}
