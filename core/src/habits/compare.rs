//! 지어낸 사람이 두 주 동안 쓴 글로 제안이 나아지는 것을 잰다.
//!
//! `HABITS_PEOPLE`은 사람마다 날마다의 `[칸, 보내는지, 말한 것인지, 글]`을 담은 JSON 파일이고, `HABITS_RESULT`는 결과를 적을 JSON 파일이다.
//! 저장소에는 두지 않는다. 결과에는 수만 있다.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    time::Instant,
};

use super::*;
use crate::keys::hangul;

type Day = Vec<(u64, bool, bool, String)>;

/// 처음 쓰는 낱말. 조사를 바꿔 가며 이어 보낸다.
#[rustfmt::skip]
const NEW: [&str; 20] = [
    "판교역", "마라탕", "방탈출", "당근마켓", "스터디", "회식비", "전기차", "단톡방", "조카", "치과", "자격증", "보드게임", "캠핑장",
    "미용실", "택배함", "발표문", "김밥집", "수영장", "동아리", "반상회",
];

/// 견줄 방법 하나.
struct Board {
    habits: Habits,
    permit: Permit,
    field: u64,
    records: Vec<String>,
}

impl Board {
    fn new() -> Self {
        Self { habits: Habits::default(), permit: Permit::said_in_app(), field: 0, records: Vec::new() }
    }

    fn hear(&mut self, id: u64, text: &str) {
        self.habits.hear(&self.permit, Source::Keyboard, id, text);
        self.records.push(text.to_owned());
        self.habits.lend(self.habits.take_back(), Lent::of(&self.records));
    }

    fn type_text(&mut self, field: u64, sends: bool, text: &str) {
        if field != self.field {
            self.habits.leave();
        }
        self.field = field;
        for (word, previous) in words(text) {
            self.habits.type_word(&self.permit, word, previous, true);
        }
        if sends {
            self.habits.send();
        }
    }

    fn suggest(&self, typed: &str, previous: &str, out: &mut Vec<Text>) {
        self.habits.suggest(&Own::default(), typed, previous, out);
    }
}

/// 세는 낱말과 그 앞의 낱말.
fn words(text: &str) -> Vec<(&str, &str)> {
    let mut previous = "";
    let mut found = Vec::new();
    for piece in text.split_whitespace() {
        let word = piece.trim_matches(|c: char| !c.is_alphanumeric());
        let plain = is_plain(piece);
        if plain && plain::learnable(word) {
            found.push((word, previous));
        }
        previous = if plain && piece.ends_with(word) { word } else { "" };
    }
    found
}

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

fn live(board: &mut Board, id: &mut u64, day: &Day, mut each: impl FnMut(&Board, &str, &str)) {
    for (field, sends, spoken, text) in day {
        *id += 1;
        if *spoken {
            board.hear(*id, text);
            continue;
        }
        words(text).into_iter().for_each(|(word, previous)| each(board, word, previous));
        board.type_text(*field, *sends, text);
    }
}

/// 이레를 쓴 뒤 한 대화에서 `word`를 이어 보낼 때, 두 글쇠만 치고 제안에 들기까지 쓴 횟수. 일곱 번 써도 들지 않으면 `None`이다.
fn uses(days: &[Day], word: &str) -> Option<usize> {
    let (mut board, mut id, mut out) = (Board::new(), 0, Vec::new());
    days[..7].iter().for_each(|day| live(&mut board, &mut id, day, |_, _, _| {}));
    let typed = begun(word)?;
    let closed = !(word.chars().next_back()? as u32 - 0xac00).is_multiple_of(28);
    let (topic, object) = if closed { ("은", "을") } else { ("는", "를") };
    for (n, josa) in ["에서", "까지", topic, "도", "에", object, "만", ""].into_iter().enumerate() {
        board.suggest(&typed, "", &mut out);
        if out.iter().any(|shown| **shown == *word) {
            return Some(n);
        }
        board.type_text(u64::MAX, true, &format!("오늘 {word}{josa}"));
    }
    None
}

#[test]
#[ignore = "measures two weeks of invented text"]
fn suggestions_follow_an_invented_user() {
    let people: BTreeMap<String, Vec<Day>> =
        serde_json::from_slice(&fs::read(env::var("HABITS_PEOPLE").unwrap()).unwrap()).unwrap();
    let (mut times, mut results) = (Vec::new(), BTreeMap::new());
    for (name, days) in people {
        let (mut board, mut id, mut out) = (Board::new(), 0, Vec::with_capacity(3));
        // 두 주 동안 치는 낱말의 앞 두 글쇠. 처음 켠 때의 제안과 견준다.
        let mut probes: BTreeMap<String, u32> = BTreeMap::new();
        for (.., text) in days.iter().flatten().filter(|(_, _, spoken, _)| !spoken) {
            words(text)
                .iter()
                .filter_map(|(word, _)| begun(word))
                .for_each(|typed| *probes.entry(typed).or_default() += 1);
        }
        let shown = |board: &Board, typed: &str| {
            let mut out = Vec::new();
            board.suggest(typed, "", &mut out);
            out.iter().map(|text| text.to_string()).collect::<BTreeSet<_>>()
        };
        let first: Vec<_> = probes.keys().map(|typed| shown(&board, typed)).collect();
        let mut lines = Vec::new();
        for day in &days {
            let (mut all, mut hit) = (0, 0);
            live(&mut board, &mut id, day, |board, word, previous| {
                let Some(typed) = begun(word) else { return };
                let started = Instant::now();
                board.suggest(&typed, previous, &mut out);
                times.push(started.elapsed());
                all += 1;
                hit += u32::from(out.iter().any(|shown| **shown == *word));
            });
            let new = |(before, (typed, count)): (&BTreeSet<_>, (&String, &u32))| {
                shown(&board, typed).difference(before).count() as u32 * count
            };
            let changed: u32 = first.iter().zip(&probes).map(new).sum();
            lines.push((hit, all, f64::from(changed) / f64::from(probes.values().sum::<u32>() * 3)));
        }
        let uses: Vec<_> = NEW.iter().map(|word| uses(&days, word)).collect();
        results.insert(name, (lines, uses));
    }
    times.sort();
    let speed = [times[times.len() / 2], times[times.len() * 99 / 100]].map(|time| time.as_micros() as u64);
    fs::write(env::var("HABITS_RESULT").unwrap(), serde_json::to_vec(&(speed, results)).unwrap()).unwrap();
}
