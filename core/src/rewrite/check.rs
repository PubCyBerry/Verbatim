//! 자동 정리가 답을 확인할 때 낱말과 문장에서 보는 것.

use super::facts::{Value, Word};
use crate::refine::words::is_hangul;

pub(crate) fn kind(value: &Value) -> String {
    match value {
        Value::Number { unit, .. } => unit.clone(),
        Value::Time { .. } => "시각".to_owned(),
        Value::Pair(sign, ..) => sign.to_string(),
        Value::Code(_) | Value::Address(_) => "번호".to_owned(),
        Value::Day(day) => if day.ends_with("요일") { "요일" } else { "날" }.to_owned(),
    }
}

/// 부정하는 말인지 여부. 앞뒤의 낱말을 함께 본다.
pub(crate) fn denies(words: &[Word], at: usize) -> bool {
    let key = words[at].core.as_str();
    let next = words.get(at + 1).map_or("", |word| word.core.as_str());
    let before = at.checked_sub(1).map_or("", |i| words[i].core.as_str());
    if matches!(key, "no" | "not" | "never" | "cannot" | "none" | "without" | "nobody" | "nothing")
        || key.ends_with("n't")
        || key.ends_with("n’t")
    {
        // "No, 4 is fine"의 "no"는 대답이다.
        return !(key == "no" && words[at].paused);
    }
    // "주시면 안 될까요?", "~하지 않을까요?"는 부탁하거나 짐작하는 말이고, "다름이 아니라"는 말머리다.
    let asks = |key: &str| ["될까", "될까요", "되나요", "돼", "되겠"].iter().any(|word| key.starts_with(word));
    if key == "안"
        && before.ends_with('면')
        && (next.starts_with("될까") || words[at + 1..].first().is_some_and(|w| w.raw.contains('?') && asks(&w.core)))
    {
        return false;
    }
    if key.starts_with("않을까")
        || key.starts_with("없을까")
        || before == "다름이"
        || before.ends_with("밖에") && key.starts_with('없')
    {
        return false;
    }
    // "이유가 아니라"는 부정이지만 "아니면", "아니,"는 고르거나 말을 잇는 말이다.
    if key.starts_with("아니면")
        || key == "아니" && (words[at].paused || at == 0 || ["근데", "그게", "그", "뭐"].contains(&next))
    {
        return false;
    }
    #[rustfmt::skip]
    const STARTS: [&str; 22] = [
        "않", "없", "아니", "아닌", "아닙", "아닐", "못", "모르", "모릅", "몰라", "몰랐", "금지", "불가", "삼가", "거절", "사절", "불참", "어렵", "어려",
        "힘들",  "말아", "말고",
    ];
    const INSIDE: [&str; 9] = ["지마", "지말", "않", "없", "못하", "못합", "못했", "못해", "불가능"];
    // "걱정 마"
    let stops =
        (before.ends_with('지') || before == "걱정") && (key == "마" || key.starts_with("마") || key.starts_with('말'));
    // 붙여 쓴 "안해도", "안돼"
    let joined = key
        .strip_prefix('안')
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| "해했하할한되돼됐될된됩가갔갈와왔먹봤줘줬써썼샀".contains(c));
    let banned = key.starts_with("안")
        && ["안에", "안내", "안녕", "안전", "안건", "안쪽", "안경", "안심", "안정", "안부"]
            .iter()
            .any(|word| key.starts_with(word));
    !banned
        && (key == "안"
            || joined
            || stops
            || STARTS.iter().any(|word| key.starts_with(word))
            || INSIDE.iter().any(|word| key.contains(word)))
        && !(key.starts_with("어려")
            && !["어려우", "어려워", "어려운", "어려울", "어려웠", "어려움"].iter().any(|word| key.starts_with(word)))
        && !key.starts_with("없이는")
        && !(key == "말고" && !before.ends_with('지') && before.is_empty())
}

/// 한글을 자모로 푼 글자들.
pub(crate) fn jamo(text: &str) -> Vec<u32> {
    let split = |c: char| {
        let code = c as u32;
        if !is_hangul(c) {
            return vec![code];
        }
        let index = code - 0xac00;
        let mut parts = vec![index / 588 + 0x1100, index % 588 / 28 + 0x1161];
        if !index.is_multiple_of(28) {
            parts.push(index % 28 + 0x11a7);
        }
        parts
    };
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).flat_map(split).collect()
}

/// 글자를 몇 번 바꾸고 빼고 넣어야 같아지는지.
pub(crate) fn distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

/// 문장마다 끝의 부호를 뺀 것과, 그 부호.
pub(crate) fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(['.', '!', '?', '\n']).map(str::trim).filter(|line| line.contains(char::is_alphanumeric))
}

fn ending(sentence: &str) -> &str {
    sentence.split_whitespace().next_back().unwrap_or_default().trim_end_matches(|c: char| !c.is_alphanumeric())
}

/// 물음표가 없어도 묻는 말로 끝나는지 여부.
pub(crate) fn asking(sentence: &str) -> bool {
    let end = ending(sentence);
    // "만나요", "끝나요"의 "나요"는 묻는 말이 아니다.
    const VERBS: [&str; 8] = ["만나요", "떠나요", "끝나요", "지나요", "어나요", "아나요", "타나요", "빛나요"];
    let before = |tail: &str| end.strip_suffix(tail).and_then(|rest| rest.chars().last());
    let closed = |c: char, last: u32| is_hangul(c) && (c as u32 - 0xac00) % 28 == last;
    // "안 되니까요"는 까닭이고 "됩니까"는 물음이다.
    let because =
        end.trim_end_matches('요').strip_suffix("니까").is_some_and(|rest| !rest.ends_with(|c| closed(c, 17)));
    ["까", "까요", "는지요"].iter().any(|tail| end.ends_with(tail)) && !because
        || before("나요").is_some() && !VERBS.iter().any(|verb| end.ends_with(verb))
        // "인가요", "한가요". "가요"만 있으면 간다는 말이다.
        || before("가요").is_some_and(|c| closed(c, 4))
}
