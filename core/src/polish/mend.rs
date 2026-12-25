//! 뒤에 값만 말해 고친 문장을 고친다. "분리수거는 수요일이야. 아니 목요일."을 "분리수거는 목요일이야."로 바꾼다.
//!
//! 언어 모델도 이렇게 고치지만, "목요일이야"는 말한 글에 없던 낱말이라 확인([`check`](super::check))이 버린다. 확인을 느슨하게 하면 값을
//! 틀리게 바꾼 답도 들어오므로, 모양이 분명한 것만 규칙으로 고친다. 조금이라도 다르게 읽히면 그대로 둔다.

use std::ops::Range;

use super::{
    facts::trim,
    marks::is_question,
    parts::{Part, parts},
};
use crate::{
    guard::guard,
    refine::{
        Rules, refine,
        words::{fit_josa, has_hangul, same_josa},
    },
    rewrite::{
        check::{denies, kind},
        facts::{Value, facts, words},
    },
};

/// 고쳐 말한다는 신호. 사과만 하는 말은 그 자체가 할 말일 수 있어 넣지 않는다. 긴 것이 앞에 있다.
#[rustfmt::skip]
const CUES: [&[&str]; 20] = [
    &["아니", "죄송합니다"], &["아니", "죄송해요"], &["아니", "미안"], &["아니", "미안해"], &["아니", "아니"], &["아니", "참"], &["아", "아니다"], &["아", "아니"],
    &["아니다"], &["아니지"], &["아니"], &["아", "정정할게요"], &["정정할게요"], &["정정합니다"], &["정정"], &["잘못", "말했어요"], &["잘못", "말했습니다"], &["잘못", "말했네요"],
    &["잘못", "말했다"], &["잘못", "말했네"],
];

/// 이어 붙인 글에서 값만 다시 말해 고친 곳과, 하던 말을 버리고 다시 시작한 곳을 고친 글. 고칠 것이 없거나 분명하지 않으면 `None`이다.
///
/// 규칙은 구간마다 따로 적용되므로, 쉬었다가 고쳐 말한 것은 두 구간을 이은 글에서만 알 수 있다.
///
/// 말할 때마다 부른다. 도중에 panic이 나면 고치지 않는다.
pub fn mend(text: &str) -> Option<String> {
    guard(|| mend_all(text)).flatten()
}

fn mend_all(text: &str) -> Option<String> {
    // "수요일이야. 아니 목요일. 아니 금요일."
    let mut mended = None;
    for _ in 0..5 {
        let Some(next) = once(mended.as_deref().unwrap_or(text)) else { break };
        mended = Some(next);
    }
    trim(mended.as_deref().unwrap_or(text)).or(mended)
}

/// 글에서 고칠 곳. 자리는 바이트로 센다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// 앞 값의 자리와, 거기에 넣을 말. 뒤의 부호는 들어 있지 않다.
    pub value: Range<usize>,
    pub text: String,
    /// 앞 문장의 마지막 낱말 뒤에 있는 부호와, 바꿀 부호.
    pub mark: Range<usize>,
    pub stop: String,
    /// 지울 신호와 뒤의 값.
    pub cut: Range<usize>,
}

fn once(text: &str) -> Option<String> {
    let Fix { value, text: new, mark, stop, cut } = find(text)?;
    let rest = text[cut.end..].trim_start();
    let gap = if rest.is_empty() { "" } else { " " };
    Some([&text[..value.start], &new, &text[value.end..mark.start], &stop, gap, rest].concat())
}

/// 글이 값만으로 되어 있는지 여부. 뒤에 "이야", "로"가 붙은 것까지 본다. "3월 5일이요."
pub fn is_only_value(text: &str) -> bool {
    // "삼월 오일"은 "3월 5일"로 적어야 값으로 읽힌다. 글의 처음에 있는 "네 개"의 "네"는 대답으로 읽히므로 앞에 다른 말을 둔다.
    let text = refine(&format!("그건 {text}"), &[], None, Rules { notation: true, ..Rules::NONE }).text;
    let parts = parts(&text);
    let covers = |values: Vec<Said>| values.iter().map(|said| said.parts.len()).sum::<usize>() == parts.len() - 1;
    parts.len() > 1 && values(&text, &parts, 1..parts.len()).is_some_and(covers)
}

/// 글에서 처음으로 고칠 곳. 여러 번 고쳐 말했으면 고친 뒤에 다시 찾는다.
pub fn find(text: &str) -> Option<Fix> {
    // 여러 줄인 글은 목록이나 편지다. 어느 줄을 고쳤는지 알 수 없다.
    if super::is_long(text) || text.contains('\n') || !has_hangul(text) {
        return None;
    }
    let parts = parts(text);
    (1..parts.len()).find_map(|at| {
        let len = CUES.iter().find(|cue| {
            parts
                .get(at..at + cue.len())
                .is_some_and(|parts| parts.iter().zip(**cue).all(|(part, word)| part.key == *word))
        })?;
        // "아니 아니 목요일"의 뒤의 "아니"부터 보지 않는다.
        let first = !["아", "아니"].contains(&parts[at - 1].key.as_str());
        first.then(|| fix(text, &parts, at, at + len.len()))?
    })
}

/// 값 하나. 앞의 "오전"까지 든다.
#[derive(Debug)]
struct Said<'a> {
    parts: Range<usize>,
    value: &'a Value,
    /// 값을 적은 글과 그 뒤에 붙은 말. "수요일"과 "이야"
    written: &'a str,
    tail: &'a str,
    /// "오전", "저녁"이 앞에 있는지 여부.
    half: bool,
}

fn value_of<'a>(part: &'a Part) -> Option<&'a Value> {
    part.value.as_ref().or(part.date.as_ref())
}

const HALVES: [&str; 8] = ["오전", "오후", "아침", "새벽", "점심", "저녁", "낮", "밤"];

/// `range`에 있는 값을 모두 찾는다.
fn values<'a>(text: &'a str, parts: &'a [Part], range: Range<usize>) -> Option<Vec<Said<'a>>> {
    let mut found: Vec<Said> = Vec::new();
    for at in range.clone() {
        let Some(value) = value_of(&parts[at]) else { continue };
        let half = at > range.start && HALVES.contains(&parts[at - 1].key.as_str());
        let start = if half { at - 1 } else { at };
        let raw = &text[parts[at].start..parts[at].end];
        // 값으로 읽었지만 어디까지가 값인지 모르면 견줄 수 없다.
        // "4일"은 뒤에 "에"가 있을 때와 없을 때, 앞에 달이 있을 때 날짜나 기간으로 다르게 읽히므로 수만 견준다.
        let ends = raw.char_indices().map(|(i, c)| i + c.len_utf8());
        let is_value = |end: &usize| {
            let words = words(&raw[..*end]);
            let facts = facts(&words);
            matches!(&facts[..], [fact] if is_alike(&fact.value, value) && fact.from == 0 && fact.to == words.len())
        };
        let end = parts[at].start + ends.into_iter().find(is_value)?;
        let tail = text[end..parts[at].end].trim_end_matches(|c: char| !c.is_alphanumeric());
        found.push(Said { parts: start..at + 1, value, written: &text[parts[start].start..end], tail, half });
    }
    Some(found)
}

/// `at`부터 `after` 앞까지가 신호일 때, 앞 문장의 값을 뒤의 값으로 바꾼다.
fn fix(text: &str, parts: &[Part], at: usize, after: usize) -> Option<Fix> {
    let last = &parts[at - 1];
    let from = parts[..at - 1].iter().rposition(|part| part.ends).map_or(0, |end| end + 1);
    let end = parts[after..].iter().position(|part| part.ends).map_or(parts.len(), |end| after + end + 1);
    let sentence = &text[parts[from].start..last.end];
    if !has_hangul(sentence)
        || last.asks
        || parts.get(end - 1)?.asks
        || is_question(sentence)
        || is_open(parts, from, at)
    {
        return None;
    }
    // 신호 뒤에는 값만 있어야 한다. "아니 목요일 저녁", "아니 목요일은 쉬어"는 아니다.
    let new = values(text, parts, after..end)?;
    let covered: usize = new.iter().map(|said| said.parts.len()).sum();
    if new.is_empty() || covered != end - after || new[..new.len() - 1].iter().any(|said| !said.tail.is_empty()) {
        return None;
    }
    let old = values(text, parts, from..at)?;
    let place = target(&old, &new)?;
    let was = &old[place.clone()];
    // "만 원"처럼 값으로 읽기 애매해 뺀 것도 센다. "오늘 만 원 쓰고 어제 이만 원 썼어. 아니 삼만 원."은 어느 것인지 알 수 없다.
    let list = words(sentence);
    let seen = facts(&list);
    let alone = |new: &Said| match swaps_day(was[0].value, new.value) {
        true => {
            seen.iter().filter(|fact| matches!(fact.value, Value::Day(_)) || sort(&fact.value) == "일").count() == 1
        }
        false => seen.iter().filter(|fact| sort(&fact.value) == sort(new.value)).count() == 1,
    };
    if !new.iter().all(alone) {
        return None;
    }
    // 끊지 않고 이어 말했으면 값 바로 뒤에서 고쳤을 때만 분명하다. "저는 수요일에 아니 목요일에"
    let (tail, told) = (was.last()?.tail, new.last()?.tail);
    let beside = was.last()?.parts.end == at && !tail.is_empty() && same_josa(tail) == same_josa(told);
    let firm = beside && !matches!(same_josa(tail), "가" | "를" | "는");
    if !last.paused && !firm || !fits(tail, told) {
        return None;
    }
    // 이어서 같은 종류의 값을 또 말했으면 어디까지 고친 것인지 알 수 없다. "아니 3시. 3시 반."
    let next = parts.get(end..parts.len().min(end + 2)).unwrap_or_default();
    if next.iter().any(|part| value_of(part).is_some_and(|value| sort(value) == sort(new.last().unwrap().value))) {
        return None;
    }
    let written = &text[parts[after].start..parts[after].start + (end_of(text, new.last()?) - parts[after].start)];
    // "화요일, 아니 수요일이에요."의 끝말은 뒤에만 있다.
    // "제출일은 17일. 아니 18일입니다."도 그렇다. "로", "요"는 고친 말에만 필요한 것이므로 쓰지 않는다.
    let closes = ["입니다", "이에요", "예요", "이야", "야"].contains(&told);
    let bare = tail.is_empty() && (!last.ends || closes) && was.last()?.parts.end == at;
    let near = matches!(new.last()?.value, Value::Day(day) if is_near(day));
    let shaped = if bare {
        told.to_owned()
    } else if near && tail.starts_with('에') && swaps_day(was[0].value, new[0].value) {
        // "수요일에 봐. 아니 내일."은 "내일 봐."다. "에는", "에도"는 견주는 말이라 그대로 둔다.
        if tail != "에" {
            return None;
        }
        String::new()
    } else if tail.is_empty() {
        String::new()
    } else {
        fit_josa(written, tail).unwrap_or_else(|| tail.to_owned())
    };
    // 새 시각에 오전과 오후가 없으면 앞의 것을 남긴다.
    let kept = |(a, b): (&Said, &Said)| a.half && !b.half;
    if was.iter().zip(&new).skip(1).any(kept) {
        return None;
    }
    let first = if kept((&was[0], &new[0])) { was[0].parts.end - 1 } else { was[0].parts.start };
    let (start, stop) = (parts[first].start, end_of(text, was.last()?) + tail.len());
    // "나는 수요일, 아니 목요일."의 쉼표는 문장의 끝이 된다.
    let letters = text[stop..last.end].trim_end_matches(|c: char| !c.is_alphanumeric()).len();
    let mark = stop + letters..last.end;
    let mut close = text[mark.clone()].to_owned();
    if !last.ends {
        close.truncate(close.trim_end_matches([',', '.', ' ']).len());
        let new = &text[parts[end - 1].start..parts[end - 1].end];
        close.extend(new.chars().last().filter(|c| ['.', '!'].contains(c)));
    }
    Some(Fix {
        value: start..stop,
        text: format!("{written}{shaped}"),
        mark,
        stop: close,
        cut: last.end..parts[end - 1].end,
    })
}

/// 오전인지 말하지 않은 것과 날짜와 기간의 구별을 빼면 같은 값인지 여부.
fn is_alike(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number { value: x, .. }, Value::Number { value: y, .. }) => x == y && sort(a) == sort(b),
        (Value::Time { minutes: x, .. }, Value::Time { minutes: y, .. }) => x % 720 == y % 720,
        _ => a == b,
    }
}

/// 값의 종류. "5일"만 말하면 날짜인지 기간인지 알 수 없으므로 같은 것으로 본다. 앞의 값이 어느 것인지 알려 준다.
fn sort(value: &Value) -> String {
    match kind(value) {
        name if ["일간", "날짜"].contains(&name.as_str()) => "일".to_owned(),
        name => name,
    }
}

/// 값을 적은 글의 끝.
fn end_of(text: &str, said: &Said) -> usize {
    said.written.as_ptr() as usize - text.as_ptr() as usize + said.written.len()
}

/// 오늘을 기준으로 하루를 가리키는 말인지 여부. 뒤에 "에"를 붙이지 않는다.
fn is_near(day: &str) -> bool {
    ["그저께", "어제", "오늘", "내일", "모레", "글피"].contains(&day)
}

/// "내일"을 요일로, 요일을 "내일"로 고쳤는지 여부. "다음 주에 봐. 아니 목요일."은 다음 주 목요일일 수 있으므로 하루를 가리키는 말만 본다.
fn swaps_day(old: &Value, new: &Value) -> bool {
    let (Value::Day(old), Value::Day(new)) = (old, new) else { return false };
    is_near(old) && new.ends_with("요일") || old.ends_with("요일") && is_near(new)
}

/// 새로 말한 값이 가리키는, 앞 문장의 값. 하나로 정해지지 않으면 `None`이다.
fn target(old: &[Said], new: &[Said]) -> Option<Range<usize>> {
    let same = |a: &Said, b: &Said| {
        let unit = !matches!(b.value, Value::Number { unit, .. } if unit.is_empty());
        let plain = matches!(b.value, Value::Number { .. } | Value::Time { .. } | Value::Day(_));
        plain && unit && (sort(a.value) == sort(b.value) || new.len() == 1 && swaps_day(a.value, b.value))
    };
    let places: Vec<usize> = (0..old.len())
        .filter(|&at| new.iter().enumerate().all(|(i, b)| old.get(at + i).is_some_and(|a| same(a, b))))
        .collect();
    let [at] = places[..] else { return None };
    let place = at..at + new.len();
    // 같은 종류의 값이 앞 문장에 하나씩만 있어야 한다.
    let alone = new.iter().all(|b| old.iter().filter(|a| same(a, b)).count() == 1);
    // "3월 4일", "다음 주 월요일"처럼 이어진 값의 가운데만 고치면 뜻이 달라질 수 있다. 뒤에 시각만 있으면 괜찮다.
    let joined = old[at + new.len()..]
        .iter()
        .zip(old[at + new.len() - 1..].iter())
        .take_while(|(next, before)| next.parts.start == before.parts.end && before.tail.is_empty())
        .any(|(next, _)| !matches!(next.value, Value::Time { .. }));
    // "다음 주 월요일"의 "월요일"을 "내일"로 바꾸면 "다음 주 내일"이 된다.
    let named = |said: &Said| matches!(said.value, Value::Day(day) if !day.ends_with("요일"));
    let led = at > 0 && old[at - 1].parts.end == old[at].parts.start && old[at - 1].tail.is_empty() && named(&new[0]);
    // "3월 4일 수요일"은 날짜와 요일이 서로를 정하므로 하나만 바꾸면 맞지 않는다.
    let weekday = |said: &Said| matches!(said.value, Value::Day(day) if day.ends_with("요일"));
    let dated = old.iter().any(weekday) && old.iter().any(|said| sort(said.value) == "일");
    if dated && new.iter().any(|said| weekday(said) || ["월", "일"].contains(&sort(said.value).as_str())) {
        return None;
    }
    let hours = old[place.clone()].iter().zip(new).all(|(a, b)| keeps_half(a, b));
    let changed = old[place.clone()].iter().zip(new).any(|(a, b)| a.value != b.value);
    // "3월 14일. 아니 4월 5일."은 달까지 다시 말했으므로 날의 자릿수를 보지 않아도 된다.
    let dates = new.len() > 1 && new.iter().all(|said| ["월", "일"].contains(&sort(said.value).as_str()));
    let whole = old[place.clone()]
        .iter()
        .zip(new)
        .all(|(a, b)| has_every_unit(a.value, b.value) && (dates || !is_smaller(a.value, b.value)));
    // "2년 3개월. 아니 4개월."도 두 단위로 말한 값이다. "3월 4일. 아니 5일."은 날짜이므로 달이 그대로다.
    let split = at > 0
        && old[at - 1].parts.end == old[at].parts.start
        && old[at - 1].tail.is_empty()
        && matches!((old[at - 1].value, old[at].value), (Value::Number { .. }, Value::Number { .. }))
        && !(sort(old[at - 1].value) == "월" && sort(old[at].value) == "일");
    (alone && !joined && !led && !split && hours && changed && whole).then_some(place)
}

/// 앞 값을 두 단위 이상으로 말했을 때, 새 값도 그 단위를 모두 갖췄는지 여부. "2만 5천 원. 아니 3만 원."은 3만 5천 원일 수도 있고 "3시
/// 반. 아니 4시."는 4시 반일 수도 있다.
fn has_every_unit(old: &Value, new: &Value) -> bool {
    let units = |value: &Value| -> Vec<bool> {
        match value {
            Value::Time { minutes, .. } => vec![true, minutes % 60 != 0],
            Value::Number { value, unit } if unit == "초" => {
                let seconds = value / 1000;
                vec![seconds >= 3600, seconds % 3600 >= 60, seconds % 60 != 0]
            }
            // 억, 만, 천, 그 아래
            Value::Number { value, .. } => {
                let count = value / 1000;
                vec![count >= 100_000_000, count % 100_000_000 >= 10_000, count % 10_000 >= 1000, count % 1000 != 0]
            }
            _ => Vec::new(),
        }
    };
    let (old, new) = (units(old), units(new));
    old.iter().filter(|said| **said).count() < 2 || old.iter().zip(&new).all(|(old, new)| !old || *new)
}

/// 금액이나 수를 `old`에서 `new`로 고쳤을 때, 어디까지 다시 말한 것인지 알 수 없는지 여부.
pub fn is_partial(old: f64, new: f64) -> bool {
    let [old, new] = [old, new].map(|value| Value::Number { value: (value * 1000.0) as i64, unit: "원".to_owned() });
    is_unsure(&old, &new)
}

/// 값을 `old`에서 `new`로 고쳤을 때, 어디까지 다시 말한 것인지 알 수 없는지 여부. 언어 모델이 고친 답도 같은 기준으로 가른다.
pub fn is_unsure(old: &Value, new: &Value) -> bool {
    !has_every_unit(old, new) || is_smaller(old, new)
}

/// 새 값의 자릿수가 앞 값보다 적은지 여부. 그러면 아랫자리만 다시 말한 것일 수 있다. "2만 5천 원. 아니 6천 원."은 2만 6천 원일 수도,
/// "120만 원. 아니 30만 원."은 130만 원일 수도 있다.
///
/// "1만 원. 아니 5천 원."처럼 분명한 것도 있지만 가려내지 않는다. 묻지 않고 금액을 바꾸므로 규칙이 단순해야 믿을 수 있다.
fn is_smaller(old: &Value, new: &Value) -> bool {
    let (Value::Number { value: old, unit }, Value::Number { value: new, .. }) = (old, new) else { return false };
    let digits = |value: i64| value.checked_ilog10().unwrap_or(0);
    // 걸리는 시간은 초로 담겨 있으므로 말한 단위로 견준다. 시간으로 말했는지 분으로 말했는지도 같아야 한다.
    let spoken = |value: i64| match value / 1000 {
        seconds if seconds >= 3600 => (2, seconds / 3600),
        seconds if seconds >= 60 => (1, seconds / 60),
        seconds => (0, seconds),
    };
    if unit == "초" {
        let (old, new) = (spoken(*old), spoken(*new));
        return old.0 != new.0 || digits(new.1) < digits(old.1);
    }
    digits(*new) < digits(*old)
}

/// 새 시각에 오전과 오후를 말하지 않았을 때, 앞의 것을 그대로 써도 되는지 여부. "오전 11시"를 "1시"로 고치면 오후 1시일 수 있다.
fn keeps_half(old: &Said, new: &Said) -> bool {
    match (old.value, new.value) {
        (Value::Time { minutes: a, .. }, Value::Time { minutes: b, .. }) if old.half && !new.half => {
            a % 720 < b % 720 && a % 720 >= 60
        }
        _ => true,
    }
}

/// 새 값에 붙은 말이 앞의 것과 어긋나지 않는지 여부. "3시부터 해. 아니 4시까지"는 고쳐 말한 것이 아니다.
fn fits(old: &str, new: &str) -> bool {
    #[rustfmt::skip]
    const PLAIN: [&str; 16] = [
        "", "요", "이요", "로", "으로", "야", "이야", "예요", "이에요", "입니다", "이다", "다", "로요", "으로요", "라고", "이라고",
    ];
    PLAIN.contains(&new) || same_josa(old) == same_josa(new)
}

/// 앞 문장이 고쳐 말할 수 있는 모양이 아닌지 여부. 묻거나 부정하거나 고르는 말이면 뒤의 "아니"가 대답일 수 있다.
fn is_open(parts: &[Part], from: usize, at: usize) -> bool {
    #[rustfmt::skip]
    const OPEN: [&str; 30] = [
        "맞", "그래", "그럼", "고민", "모르", "몰라", "헷갈", "고르", "골라", "정해", "선택", "상관", "둘", "어느", "아무", "왜", "기억", "궁금", "언제", "혹시", "아마", "각각",
        "하나씩", "또는", "아니면", "말고", "원래", "처음", "어쩌면", "만약",
    ];
    // "까", "나요"로 묻는 말은 `is_question`이 본다.
    const ENDS: [&str; 9] = ["지", "죠", "니", "냐", "래", "대", "대요", "래요", "며"];
    let wonders =
        |key: &str| key.ends_with('나') && !["만나", "떠나", "끝나", "하나"].iter().any(|end| key.ends_with(end));
    const ALSO: [&str; 5] = ["도", "만", "이나", "라도", "마다"];
    let sentence = &parts[from..at];
    let last = &sentence[sentence.len() - 1];
    let raw: Vec<String> = sentence.iter().map(|part| part.key.clone()).collect();
    let joined = raw.join(" ");
    let list = words(&joined);
    // "다들 7시라고 하더라. 아니 8시."는 다른 사람의 말을 바로잡은 것일 수 있다.
    let retells =
        sentence.iter().any(|part| ["라고", "다고", "라던데", "다던데"].iter().any(|end| part.key.ends_with(end)));
    retells
        || (0..list.len()).any(|at| denies(&list, at))
        || sentence.iter().any(|part| OPEN.iter().any(|word| part.key.starts_with(word)))
        || sentence.iter().any(|part| value_of(part).is_some() && ALSO.iter().any(|end| part.key.ends_with(end)))
        || value_of(last).is_none() && (wonders(&last.key) || ENDS.iter().any(|end| last.key.ends_with(end)))
        || value_of(last).is_some()
            && ["지", "죠", "나요", "까", "인가", "인가요", "래", "래요"].iter().any(|end| last.key.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_said_again_replaces_the_one_before_it() {
        let cases = [
            ("분리수거는 수요일이야. 아니 목요일.", "분리수거는 목요일이야."),
            ("화요일에 보자. 아니 수요일.", "수요일에 보자."),
            ("2시에 출발해. 아니 3시.", "3시에 출발해."),
            ("회비는 8천 원이에요. 아니 9천 원이에요.", "회비는 9천 원이에요."),
            ("회의는 3월 4일이야. 아니 3월 5일.", "회의는 3월 5일이야."),
            ("회의는 3월 4일이야. 아니 5일.", "회의는 3월 5일이야."),
            ("내일 갈게. 아니 모레.", "모레 갈게."),
            ("마감은 내일이야. 아니 모레.", "마감은 모레야."),
            ("마감은 모레야. 아니 내일.", "마감은 내일이야."),
            ("내일 봐요. 아니 목요일.", "목요일 봐요."),
            ("마감은 내일이야. 아니 목요일.", "마감은 목요일이야."),
            ("수요일에 만나자. 아니 내일.", "내일 만나자."),
            ("다음 주 월요일에 만나요. 정정할게요. 화요일이요.", "다음 주 화요일에 만나요."),
            ("월요일 3시에 만나요. 아니 화요일.", "화요일 3시에 만나요."),
            ("월요일 3시에 만나요. 아니 4시.", "월요일 4시에 만나요."),
            ("사과 두 개 사 와. 아니 세 개.", "사과 세 개 사 와."),
            ("오전 9시에 시작해. 아니 10시.", "오전 10시에 시작해."),
            ("9시에 시작해. 아니 오후 2시.", "오후 2시에 시작해."),
            ("분리수거는 수요일이야. 아니 목요일. 아니 금요일.", "분리수거는 금요일이야."),
            (
                "안녕하세요. 회의는 3시입니다. 아니 4시입니다. 늦지 마세요.",
                "안녕하세요. 회의는 4시입니다. 늦지 마세요.",
            ),
            ("나는 수요일, 아니 목요일.", "나는 목요일."),
            ("제출일은 17일. 아니 18일입니다.", "제출일은 18일입니다."),
            ("분리수거는 수요일. 아니 목요일이에요. 늦지 마세요.", "분리수거는 목요일이에요. 늦지 마세요."),
            ("분리수거는 수요일. 아니 목요일로.", "분리수거는 목요일."),
            ("저는 수요일에 아니 목요일에", "저는 목요일에"),
            ("3시까지 와. 아니 4시까지.", "4시까지 와."),
            ("3층으로 와. 아니 5층으로.", "5층으로 와."),
            ("회의는 화요일, 아니 수요일이에요.", "회의는 수요일이에요."),
            ("참석자는 5명, 정정합니다, 6명입니다.", "참석자는 6명입니다."),
            ("3월 4일까지 내세요. 아니 3월 5일.", "3월 5일까지 내세요."),
            ("120만 원 보냈어. 아니 130만 원.", "130만 원 보냈어."),
            ("300만 원 들었어. 아니 250만 원.", "250만 원 들었어."),
            ("3월 14일에 봐. 아니 4월 5일.", "4월 5일에 봐."),
            ("12만 원이에요. 아니 15만 원.", "15만 원이에요."),
            ("3시 20분에 봐. 아니 4시 30분.", "4시 30분에 봐."),
            ("3시에 봐. 아니 4시 반.", "4시 반에 봐."),
            ("요금은 2만 5천 원입니다. 아니 2만 6천 원.", "요금은 2만 6천 원입니다."),
            ("1시간 20분 걸려. 아니 1시간 40분.", "1시간 40분 걸려."),
            ("30분 걸려. 아니 20분.", "20분 걸려."),
        ];
        let wrong: Vec<_> = cases
            .into_iter()
            .map(|(said, mended)| (said, mend(said), mended))
            .filter(|(_, got, mended)| got.as_deref() != Some(*mended))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_doubtful_correction_is_left_alone() {
        let cases = [
            // 묻고 대답한 것
            "수요일이야? 아니 목요일.",
            "수요일이지. 아니 목요일.",
            "수요일 맞아. 아니 목요일.",
            "언제 와. 아니 3시.",
            "수요일에 갈까. 아니 목요일.",
            "3시에 와. 아니 4시?",
            // 부정하거나 견준 것
            "수요일이 아니라 목요일.",
            "수요일은 안 돼. 아니 목요일.",
            "수요일 말고 다른 날. 아니 목요일.",
            "수요일도 좋아. 아니 목요일.",
            "수요일에 못 가. 아니 목요일.",
            // 어느 값인지 알 수 없는 것
            "수요일이랑 목요일에 가. 아니 금요일.",
            "3시부터 5시까지야. 아니 6시.",
            "회의는 3시야. 점심은 12시고 저녁은 6시야. 아니 7시.",
            "3월 4일에 봐. 아니 4월.",
            "다음 주 월요일에 봐. 아니 내일.",
            "오전 11시에 봐. 아니 1시.",
            "오전 9시에 봐. 아니 8시.",
            "3시부터 해. 아니 4시까지.",
            // 값만 말한 것이 아닌 것
            "수요일이야. 아니 목요일은 쉬어.",
            "수요일이야. 아니 진짜.",
            "엄마가 온대. 아니 아빠.",
            "화요일에 보자. 아니 수요일 저녁.",
            "수요일에 와. 아니 그냥 목요일.",
            // 종류나 단위가 다른 것
            "3시에 와. 아니 3명.",
            "수요일이야. 아니 3시.",
            "사과 두 개 사 와. 아니 세 봉지.",
            "두 명이 와. 아니 셋.",
            // 고친 것이 아닌 것
            "수요일이야. 아니 수요일.",
            "오늘 못 가. 죄송합니다. 내일.",
            "3시에 와. 아니 4시. 4시 반.",
            "아니 목요일.",
            "수요일이야. 목요일.",
            "",
            "화요일에 봐.\n아니 수요일.",
            "아침 먹었어. 아니 점심.",
            // 어느 날인지 갈리는 것
            "다음 주에 봐. 아니 목요일.",
            "이번 주말에 봐. 아니 목요일.",
            "내일 수요일이야. 아니 목요일.",
            "내일이나 모레 봐. 아니 목요일.",
            "3월 4일에 봐. 아니 목요일.",
            "3월 4일에 내고 내일 봐. 아니 목요일.",
            "수요일에는 돼. 아니 내일.",
            // 아랫자리만 다시 말한 것일 수 있는 것
            "요금은 2만 5천 원입니다. 아니 6천 원.",
            "1시간 20분 걸려. 아니 40분.",
            "5만 3천 원 냈어. 아니 4천 원.",
            "계약금은 1억 2천만 원입니다. 아니 3천만 원.",
            "요금은 25,000원입니다. 아니 6천 원.",
            "스물다섯 명이야. 아니 여섯 명.",
            "12만 원이에요. 아니 3만 원.",
            "120만 원 보냈어. 아니 30만 원.",
            "150만 원 빌렸어. 아니 60만 원.",
            "350만 원 들었어. 아니 60만 원.",
            "월세 35만 원이야. 아니 8만 원.",
            "35분 걸려. 아니 8분.",
            "120명이 와. 아니 30명.",
            "12명이 와. 아니 8명.",
            "1만 원 냈어. 아니 5천 원.",
            "2시간 걸려. 아니 40분.",
            "30분 걸려. 아니 1시간.",
            "3월 14일에 봐. 아니 5일.",
            "120명이 와. 아니 30명.",
            "다들 7시라고 하더라. 아니 8시.",
            // 두 단위로 말한 값의 하나만 다시 말한 것
            "요금은 2만 5천 원입니다. 아니 3만 원.",
            "1시간 20분 걸려. 아니 2시간.",
            "3시 반에 봐. 아니 4시.",
            "3시 20분에 봐. 아니 4시.",
            "3시 20분에 봐. 아니 30분.",
            "2년 3개월 살았어. 아니 4개월.",
            "요금은 2만 5천 원입니다. 아니 6천.",
            "사과 두 상자 사 와. 아니 세 개.",
            "3월 4일 수요일에 만나자. 아니 목요일.",
            "3월 4일 수요일에 만나자. 아니 5일.",
            "It opens at 5:30 pm. 아니 3시.",
            "오늘 만 원 쓰고 어제 이만 원 썼어요. 아 아니다, 삼만 원.",
            "월요일 오전 9시에 봐. 아니 화요일 10시.",
            "수요일에 가나. 아니 목요일.",
            "3시에 온대. 아니 4시.",
            "수요일에 온다며. 아니 목요일.",
        ];
        let changed: Vec<_> = cases.into_iter().filter_map(|said| Some((said, mend(said)?))).collect();
        assert!(changed.is_empty(), "{changed:#?}");
    }

    /// 값, 뒤에 붙는 말, 신호를 조합한 글에서 바꾼 것은 모두 맞아야 한다. 그대로 둔 것은 괜찮다.
    #[test]
    fn whatever_is_mended_is_right() {
        const VALUES: [(&str, &str); 15] = [
            ("월요일", "목요일"),
            ("내일", "모레"),
            ("모레", "내일"),
            ("3월 4일", "3월 5일"),
            ("3월 4일", "4월 10일"),
            ("3시", "4시"),
            ("3시", "5시 반"),
            ("오전 9시", "오후 2시"),
            ("8천 원", "9천 원"),
            ("2만 원", "3만 5천 원"),
            ("3만 5천 원", "4만 2천 원"),
            ("두 명", "세 명"),
            ("2명", "10명"),
            ("3층", "5층"),
            ("세 개", "네 개"),
        ];
        // 앞 문장과, 받침이 있을 때와 없을 때의 꼬리
        const SHAPES: [(&str, &str, &str); 12] = [
            ("그건 {}야.", "이", ""),
            ("그건 {}.", "이에요", "예요"),
            ("그건 {}입니다.", "", ""),
            ("{}에 해 줘.", "", ""),
            ("{}로 해 줘.", "으", ""),
            ("{}까지 해 줘.", "", ""),
            ("{} 좋겠어.", "이", "가"),
            ("{} 말했어.", "을", "를"),
            ("{} 부탁해.", "", ""),
            ("네, 알겠어요. {}부터 할게요.", "", ""),
            ("여기는 조용하고 그건 {}야.", "이", ""),
            ("영수는 {}쯤 온다고 했어.", "", ""),
        ];
        let closed = |word: &str| {
            let last = word.chars().last().unwrap();
            (last as u32 - 0xac00) % 28
        };
        let (mut wrong, mut mended, mut all) = (Vec::new(), 0, 0);
        for (old, new) in VALUES {
            for (shape, shut, open) in SHAPES {
                // "일로"처럼 ㄹ 받침 뒤에는 "로"가 온다.
                let fill = |value: &str| {
                    let tail = match closed(value) {
                        0 => open,
                        8 if shut == "으" => "",
                        _ => shut,
                    };
                    let spaced = ["이", "을"].contains(&shut) && shape.starts_with("{} ");
                    if shape.contains("{}.") || spaced || shape.contains("{}야") || shut == "으" {
                        shape.replace("{}", &format!("{value}{tail}"))
                    } else {
                        shape.replace("{}", value)
                    }
                };
                for cue in ["아니", "아니,", "아, 아니", "아니다", "정정할게요.", "잘못 말했어요.", "아니 죄송합니다"]
                {
                    for tail in ["", "요", "로"] {
                        for rest in ["", " 고마워."] {
                            let tail = if tail == "로" && ![0, 8].contains(&closed(new)) { "으로" } else { tail };
                            let said = format!("{} {cue} {new}{tail}.{rest}", fill(old));
                            let wanted = format!("{}{rest}", fill(new));
                            all += 1;
                            // 규칙을 모두 거쳐도 맞게 고친 글이거나 고치지 않은 글이고, 다시 보아도 그대로다. 오래 걸리므로 다섯에 하나만 본다.
                            if all % 5 == 0 {
                                let plain = Rules { repairs: false, ..Rules::ALL };
                                let [right, left] = [&wanted, &said].map(|text| refine(text, &[], None, plain).text);
                                let ruled = refine(&said, &[], None, Rules::ALL).text;
                                let again = mend(&ruled).unwrap_or_else(|| ruled.clone());
                                let written = refine(&ruled, &[], None, plain).text;
                                if written != right && written != left || again != ruled {
                                    wrong.push((said.clone(), format!("{ruled} / {again}"), right));
                                }
                            }
                            if let Some(got) = mend(&said) {
                                mended += 1;
                                if got != wanted {
                                    wrong.push((said, got, wanted));
                                }
                            }
                        }
                    }
                }
            }
        }
        println!("{mended} of {all} mended");
        wrong.sort();
        assert!(
            wrong.is_empty(),
            "{} wrong: {:#?}",
            wrong.len(),
            wrong.iter().step_by(1 + wrong.len() / 25).collect::<Vec<_>>()
        );
        assert!(mended * 10 > all * 6, "{mended} of {all} mended");
    }

    /// 두 단위로 말한 값의 결과를 손으로 적은 것. 셋째 칸이 비어 있으면 그대로 둔다.
    #[test]
    fn every_unit_must_be_said_again() {
        for (old, new, mends) in [
            ("2만 5천 원", "2만 6천 원", true),
            ("2만 5천 원", "3만 원", false),
            ("2만 5천 원", "6천 원", false),
            ("3만 원", "2만 5천 원", true),
            ("1억 2천만 원", "3천만 원", false),
            ("1억 2천만 원", "2억 원", false),
            ("1억 2천만 원", "1억 3천만 원", true),
            ("1시간 20분", "1시간 40분", true),
            ("1시간 20분", "2시간", false),
            ("1시간 20분", "40분", false),
            ("2시간", "3시간", true),
            ("2시간", "1시간 30분", true),
            ("35분", "8분", false),
            ("35분", "40분", true),
        ] {
            let said = format!("그건 {old} 들어. 아니 {new}.");
            assert_eq!(mend(&said), mends.then(|| format!("그건 {new} 들어.")), "{said}");
        }
        for (old, new, mends) in [
            ("3시 20분", "4시 30분", true),
            ("3시 20분", "4시", false),
            ("3시 20분", "30분", false),
            ("3시 반", "4시", false),
            ("3시", "4시 반", true),
            ("12시", "3시", true),
        ] {
            let said = format!("그건 {old}에 해. 아니 {new}.");
            assert_eq!(mend(&said), mends.then(|| format!("그건 {new}에 해.")), "{said}");
        }
    }

    /// 1부터 9,999까지의 수를 한자어로 읽은 글. "이백오십"
    fn read_aloud(number: u32) -> String {
        const DIGITS: [&str; 10] = ["", "일", "이", "삼", "사", "오", "육", "칠", "팔", "구"];
        let places = [(1000, "천"), (100, "백"), (10, "십"), (1, "")];
        let read = places.into_iter().map(|(place, name)| match number / place % 10 {
            0 => String::new(),
            1 if place > 1 => name.to_owned(),
            digit => format!("{}{name}", DIGITS[digit as usize]),
        });
        read.collect()
    }

    /// 아무 수 둘을 뽑아, 새 수의 자릿수가 적으면 언제나 그대로 두고 고쳤으면 맞게 고쳤는지 본다. 자리의 목록을 쓰지 않으므로 빠지는 자리가 없다.
    #[test]
    fn a_smaller_number_never_replaces_a_larger_one() {
        let mut seed = 20_261_224_u32;
        let mut pick = |digits: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let low = 10_u32.pow(digits - 1);
            low + (seed >> 8) % (9 * low)
        };
        let (mut mended, mut smaller) = (0, 0);
        for round in 0..12 {
            for (a, b) in (1..5).flat_map(|a| (1..5).map(move |b| (a, b))) {
                let (old, new) = (pick(a), pick(b));
                for unit in ["원", "만 원", "명", "만 명", "개", "킬로"] {
                    for spoken in [false, true] {
                        let write = |number: u32| if spoken { read_aloud(number) } else { number.to_string() };
                        let said = |number: u32| format!("그건 {}{unit} 정도야.", write(number));
                        let text = format!("{} 아니 {}{unit}.", said(old), write(new));
                        // 규칙을 거친 글과 거치지 않은 글
                        let refined = crate::refine::refine(&text, &[], None, crate::refine::Rules::ALL).text;
                        for text in [text, refined] {
                            let got = mend(&text);
                            if new < old && b < a {
                                smaller += 1;
                                assert_eq!(got, None, "{round}: {text}");
                            }
                            let Some(got) = got else { continue };
                            mended += 1;
                            let first = text.split(". 아니 ").next().unwrap();
                            let value = text.split(". 아니 ").nth(1).unwrap().trim_end_matches('.');
                            let tail = first.rfind(" 정도야").map(|at| &first[at..]).unwrap();
                            assert_eq!(got, format!("그건 {value}{tail}."), "{text}");
                        }
                    }
                }
            }
        }
        println!("{smaller} smaller, {mended} mended");
        assert!(smaller > 1000 && mended > 500, "{smaller} smaller, {mended} mended");
    }
}
