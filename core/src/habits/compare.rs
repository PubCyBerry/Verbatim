//! 지어낸 사람이 두 주 동안 쓴 글로 제안이 나아지는 것을 잰다.
//!
//! `HABITS_PEOPLE`은 사람마다 날마다의 `[칸, 말한 것인지, 글]`을 담은 JSON 파일이다. 저장소에는 두지 않는다.

use std::{collections::BTreeMap, env, fs, time::Instant};

use super::*;
use crate::keys::hangul;

type People = BTreeMap<String, Vec<Vec<(u64, bool, String)>>>;

/// `word`를 앞에서부터 두 글쇠까지 적은 글. 두 글쇠로 다 적히는 낱말이면 `None`이다.
fn begun(word: &str) -> Option<String> {
    let mut strokes = Vec::new();
    for c in word.chars() {
        if !hangul::strokes(c, |jamo| strokes.push(jamo)) {
            strokes.push(c);
        }
    }
    let [first, second, _, ..] = strokes[..] else { return None };
    let syllable = ('가'..='힣').step_by(28).find(|&c| {
        let (lead, vowel, _) = hangul::parts(c);
        (lead, vowel) == (first, second)
    });
    Some(syllable.map_or_else(|| [first, second].iter().collect(), String::from))
}

#[test]
#[ignore = "measures two weeks of invented text"]
fn suggestions_follow_an_invented_user() {
    let people: People = serde_json::from_slice(&fs::read(env::var("HABITS_PEOPLE").unwrap()).unwrap()).unwrap();
    let mut times = Vec::new();
    for (name, days) in people {
        let (habits, permit) = (Habits::default(), Permit::said_in_app());
        let (mut id, mut field, mut out) = (0, 0, Vec::with_capacity(3));
        let mut line = Vec::new();
        for day in days {
            let (mut all, mut hit) = (0, 0);
            for (at, spoken, text) in day {
                id += 1;
                if spoken {
                    habits.hear(&permit, Source::Keyboard, id, &text);
                    continue;
                }
                if at != field {
                    habits.leave();
                }
                field = at;
                let mut previous = "";
                let mut learned = Vec::new();
                for piece in text.split_whitespace() {
                    let word = piece.trim_matches(|c: char| !c.is_alphanumeric());
                    if let Some(typed) = begun(word).filter(|_| plain::learnable(word)) {
                        let started = Instant::now();
                        habits.suggest(&Own::default(), &typed, previous, &mut out);
                        times.push(started.elapsed());
                        all += 1;
                        hit += u32::from(out.iter().any(|shown| **shown == *word));
                    }
                    if is_plain(piece) {
                        learned.push((word, previous));
                    }
                    previous = if piece.ends_with(word) && is_plain(piece) { word } else { "" };
                }
                learned.into_iter().for_each(|(word, previous)| drop(habits.type_word(&permit, word, previous, true)));
                habits.send();
            }
            line.push(format!("{:.0}%", 100.0 * f64::from(hit) / f64::from(all.max(1))));
        }
        let size = serde_json::to_vec(&habits.take_changed()).unwrap().len();
        println!("{name}: {} file={size}", line.join(" "));
    }
    times.sort();
    println!("suggest: median={:?} p99={:?}", times[times.len() / 2], times[times.len() * 99 / 100]);
}
