//! 글을 견줄 수 있는 줄로 나눈다. 띄어쓰기와 부호는 버리고, 숫자는 어떻게 적었는지와 관계없이 값으로 견준다.

use crate::{
    refine::{Rules, refine, words::split_josa},
    rewrite::facts::{Value, facts, words},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Atom {
    Letter(char),
    /// 값과 그 단위를 적은 글자. "두 사람"과 "2명"은 값이 같아도 낱말을 바꾼 것이다.
    Number(Value, String),
    /// 줄의 맨 앞에 적은 번호.
    Item(u64),
}

/// 빼거나 남기는 단위. 띄어 쓴 낱말 하나이거나, "세 시 반에"처럼 값을 나타내는 낱말 여럿이다.
#[derive(Clone, Debug)]
pub struct Part<'a> {
    pub atoms: Vec<Atom>,
    /// 글자만 모은 것.
    pub key: String,
    /// 원래 글에서의 자리.
    pub start: usize,
    pub end: usize,
    pub value: Option<Value>,
    /// 숫자로 적은 달과 날, "오전" 뒤의 시각. 앞뒤를 함께 읽어야 알 수 있어 `value`에는 없다.
    pub date: Option<Value>,
    /// 뒤에서 말이 끊겼는지 여부.
    pub paused: bool,
    /// 문장이 끝났는지 여부.
    pub ends: bool,
    pub asks: bool,
    raw: &'a str,
}

/// 맞춘 낱말과 글자의 수.
pub struct Fit {
    pub parts: usize,
    pub atoms: usize,
}

impl Part<'_> {
    pub fn stem(&self) -> &str {
        split_josa(&self.key).0
    }

    pub fn josa(&self) -> &str {
        split_josa(&self.key).1
    }

    /// 다듬은 글의 `rest`가 이 낱말로 시작하면 그 길이.
    pub fn matches(&self, rest: &[&Atom]) -> Option<Fit> {
        // 목록의 번호는 규칙이 적는다. "이번 회의"를 "2. 회의"로 적은 답은 받아들이지 않는다.
        let same = rest.len() >= self.atoms.len() && self.atoms.iter().zip(rest).all(|(a, b)| a == *b);
        same.then_some(Fit { parts: 1, atoms: self.atoms.len() })
    }
}

pub fn parts(text: &str) -> Vec<Part<'_>> {
    let words = words(text);
    let place = |raw: &str| raw.as_ptr() as usize - text.as_ptr() as usize;
    let letters =
        |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let facts = facts(&words);
    // 규칙이 숫자로 적는 글. 한 글자 수는 다른 말일 때가 많아 규칙에 물어본다.
    let noted = refine(text, &[], None, Rules { notation: true, ..Rules::NONE }).text;
    let mut out = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let fact = facts.iter().find(|fact| fact.from == at && !matches!(fact.value, Value::Trend(_)));
        let to = fact.map_or(at + 1, |fact| fact.to);
        let (first, last) = (&words[at], &words[to - 1]);
        let (start, end) = (place(first.raw), place(last.raw) + last.raw.len());
        let raw = &text[start..end];
        let key = letters(raw);
        let day = facts.iter().find(|fact| fact.from == at && matches!(fact.value, Value::Day(_)));
        let item = first.starts_line
            && first.raw.ends_with(['.', ')'])
            && first.core.len() < 3
            && first.core.chars().all(|c| c.is_ascii_digit());
        let mut value = day.map(|fact| fact.value.clone());
        let atoms = if item {
            first.core.parse().map(|number| vec![Atom::Item(number)]).unwrap_or_default()
        } else if let Some(atoms) = fact.filter(|_| day.is_none()).and_then(|fact| number(raw, &fact.value, &noted)) {
            value = fact.map(|fact| fact.value.clone());
            atoms
        } else {
            key.chars().map(Atom::Letter).collect()
        };
        let date = fact.map(|fact| fact.value.clone()).filter(|value| {
            let named = matches!(value, Value::Number { unit, .. } if ["월", "일", "날짜"].contains(&unit.as_str()))
                || matches!(value, Value::Time { .. });
            named && raw.starts_with(|c: char| c.is_ascii_digit())
        });
        out.push(Part {
            date,
            atoms,
            key,
            start,
            end,
            value,
            paused: last.paused || raw.ends_with(['-', '–', '—', '…', '、', '，', '。']),
            ends: last.raw.ends_with(['.', '!', '?']),
            asks: last.raw.ends_with('?'),
            raw,
        });
        at = to;
    }
    // 부호만 있는 것은 낱말이 아니다.
    out.retain(|part| !part.atoms.is_empty());
    out
}

/// `raw`에서 값 `value`를 적은 부분의 끝. "3시 반에"의 "3시 반"
fn value_end(raw: &str, value: &Value) -> Option<usize> {
    let is_same = |text: &str| {
        let words = words(text);
        let facts = facts(&words);
        facts.len() == 1 && facts[0].value == *value && facts[0].from == 0 && facts[0].to == words.len()
    };
    let ends = raw.char_indices().map(|(at, c)| at + c.len_utf8());
    ends.into_iter().find(|&end| is_same(&raw[..end]))
}

/// 값과 뒤에 붙은 조사나 어미로 나눈다. 값으로 읽을지 분명하지 않으면 `None`이다.
fn number(raw: &str, value: &Value, noted: &str) -> Option<Vec<Atom>> {
    let end = value_end(raw, value)?;
    let (written, tail) = raw.split_at(end);
    // "3만 5천"을 "5천 3만"으로 적어도 더한 값은 같다.
    let scale = |part: &str| if part.contains('억') { 2 } else { i32::from(part.contains('만')) };
    let scales: Vec<i32> = written.split_whitespace().map(scale).collect();
    if scales.windows(2).any(|pair| pair[0] < pair[1]) {
        return None;
    }
    // "이 분"과 "네 차"는 두 가지로 읽힌다. 규칙이 숫자로 적지 않으면 값으로 보지 않는다.
    let doubtful =
        !written.contains(|c: char| c.is_ascii_alphanumeric()) && noted.contains(raw) && !is_counted(written);
    if doubtful {
        return None;
    }
    let unit: String = written
        .chars()
        .filter(|c| {
            c.is_alphabetic()
                && !"일이삼사오육칠팔구십백천만억조영공한두세네다섯여덟아홉열스물서른마흔쉰예순반".contains(*c)
        })
        .flat_map(char::to_lowercase)
        .collect();
    let tail = tail.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).map(Atom::Letter);
    Some([Atom::Number(value.clone(), named(&unit))].into_iter().chain(tail).collect())
}

/// "두 명", "세 시"처럼 세는 말로만 읽히는지 여부. "네 개"는 너의 개일 수 있고 "한 잔"은 술을 뜻하기도 한다.
fn is_counted(written: &str) -> bool {
    const NATIVE: [&str; 12] = ["한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "열한", "열두"];
    const UNITS: [&str; 16] = [
        "시", "시간", "명", "개", "잔", "병", "권", "마리", "살", "달", "그릇", "상자", "조각", "가지", "켤레", "송이",
    ];
    let mut words = written.split_whitespace();
    let (Some(number), Some(unit), rest) = (words.next(), words.next(), words.next()) else { return false };
    let clear = match number {
        "한" => ["시", "시간", "명", "개"].contains(&unit),
        "네" => unit != "개",
        _ => true,
    };
    // "세 시 반"
    NATIVE.contains(&number) && UNITS.contains(&unit) && clear && rest.is_none_or(|rest| unit == "시" && rest == "반")
}

/// 같은 단위를 다르게 적은 것을 하나로 맞춘다. 낱말이 다른 단위("명"과 "사람")는 그대로 둔다.
fn named(unit: &str) -> String {
    const SAME: [(&str, &str); 14] = [
        ("퍼센트", ""),
        ("프로", ""),
        ("킬로그램", "kg"),
        ("킬로미터", "km"),
        ("센티미터", "cm"),
        ("센티", "cm"),
        ("밀리미터", "mm"),
        ("미터", "m"),
        ("그램", "g"),
        ("리터", "l"),
        ("달러", ""),
        ("분", ""),
        ("시분", "시"),
        ("percent", ""),
    ];
    SAME.iter().find(|(name, _)| *name == unit).map_or(unit, |(_, plain)| plain).to_owned()
}

impl Part<'_> {
    pub fn has_letters(&self) -> bool {
        self.raw.chars().any(char::is_alphabetic)
    }
}
