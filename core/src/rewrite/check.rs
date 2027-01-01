//! 언어 모델이 지시대로 고친 글을 입력란에 넣기 전에 확인한다.
//!
//! 글이 아닌 답만 넣지 않는다([`refuse`]). 넣은 답은 바뀐 곳을 카드에 보여 주고 한 번에 되돌릴 수 있으므로, 시킨 대로인지 추측하지 않는다.
//! 대신 눈으로 찾기 어렵고 가장 위험한 것, 말한 적이 없는 숫자나 때나 부정하는 말이 생겼으면 그것을 적는다([`added`]).

use super::facts::{Fact, Value, Word, facts, half_day, words};
use crate::refine::words::{has_hangul, is_hangul, split_josa};
use crate::say::fixing;

/// 답을 글로 볼 수 없어 넣지 않는 까닭.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    /// 고칠 글보다 지나치게 길다.
    TooLong,
    /// 생각 과정, 머리말, 지시문처럼 글이 아닌 말이 섞였다.
    Chatter(String),
    /// 시키지 않은 한자나 가나가 섞였다.
    Language(String),
    /// 시키지 않았는데 반말이 존댓말이 되는 것처럼 말투가 달라졌다. `Ask`만 쓴다.
    Tone,
}

impl Refusal {
    /// 글을 그대로 둔 까닭.
    pub fn text(&self) -> String {
        match self {
            Self::Empty => fixing::blank_answer().to_owned(),
            Self::TooLong => fixing::long_answer().to_owned(),
            Self::Language(word) => fixing::foreign_answer(word),
            Self::Tone => fixing::tone_answer().to_owned(),
            Self::Chatter(_) => fixing::chatty_answer().to_owned(),
        }
    }
}

/// `source`를 지시 `order`대로 고친 답 `answer`를 넣을 수 없으면 그 까닭.
pub fn refuse(order: &str, source: &str, answer: &str) -> Option<Refusal> {
    let length = |text: &str| text.chars().count();
    if answer.trim().is_empty() {
        return Some(Refusal::Empty);
    }
    if length(answer) * 10 > length(source) * 22 + 400 {
        return Some(Refusal::TooLong);
    }
    // 부호와 띄어쓰기만 바뀌었으면 섞인 말이 없다. "회의를 따옴표로 묶어 줘"
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    if letters(source) == letters(answer) {
        return None;
    }
    // "3월 4일(수)"의 괄호는 모델의 설명이 아니다.
    chatter(order, &weekdays(source), &weekdays(answer)).or_else(|| foreign(order, source, answer))
}

/// 시키지 않은 한자나 가나처럼 읽을 수 없는 글자가 섞였는지 본다. 로마자와 우리말은 읽을 수 있으므로 막지 않는다.
fn foreign(order: &str, source: &str, answer: &str) -> Option<Refusal> {
    // 이름의 한자를 적어 달라고 했으면 한자가 있어야 한다.
    const SCRIPTS: [&str; 7] = ["한자", "가나", "일본", "중국", "일어", "외국어", "원어"];
    if translates(order, source) || SCRIPTS.iter().any(|script| order.contains(script)) {
        return None;
    }
    let readable = |c: char| {
        !c.is_alphabetic() || c.is_ascii() || is_hangul(c) || matches!(c, 'ㄱ'..='ㅣ' | 'À'..='ɏ' | 'Ḁ'..='ỿ' | 'ℓ')
    };
    let kana = |c: char| matches!(c, 'ぁ'..='ヿ');
    let han = |c: char| matches!(c, '一'..='鿿');
    // 일본어 글에는 다른 가나와 한자를, 중국어 글에는 다른 한자를 쓸 수 있다.
    let fits =
        |c: char| !has_hangul(source) && source.contains(|old| kana(old) && (kana(c) || han(c)) || han(old) && han(c));
    let c = answer.chars().find(|&c| !readable(c) && !source.contains(c) && !fits(c))?;
    Some(Refusal::Language(c.to_string()))
}

/// 원래 글에도 지시에도 없는 숫자, 때, 금액, 주소가 답에 생겼으면 그 가운데 처음 것. 없던 부정하는 말이 생겼으면 그 말.
///
/// 빠진 것은 카드에 줄을 그은 표시로 보이고, 대부분 시킨 대로 빠진 것이라 적지 않는다. 번역한 글은 견줄 수 없어 보지 않는다.
pub fn added(order: &str, source: &str, answer: &str) -> Option<String> {
    if has_hangul(source) != has_hangul(answer) {
        return None;
    }
    // "화요일(3월 4일)에"와 "이틀뿐이라"의 값도 읽게 한다.
    let texts = [order, source, answer].map(|text| weekdays(text).replace(['(', ')'], " ").replace("뿐이", " 뿐이"));
    let [asked, old, new] = texts.each_ref().map(|text| words(text));
    let (before, after) = (facts(&old), facts(&new));
    let known =
        |fact: &Fact| before.iter().chain(&facts(&asked)).any(|old| alike(&fact.value, &old.value, &after, &before));
    let denial = |words: &[Word]| (0..words.len()).find(|&at| denies(words, at));
    // "오전 9시"가 "오후 9시"가 되었으면 "9시"만으로는 무엇이 바뀌었는지 알 수 없다.
    let written = |fact: &Fact| {
        let half = fact.from.checked_sub(1).map(|at| new[at].raw);
        let half = half.filter(|half| matches!(fact.value, Value::Time { .. }) && half_day(half).is_some());
        half.map_or_else(|| bare(&fact.text), |half| format!("{half} {}", bare(&fact.text)))
    };
    after.iter().find(|fact| !known(fact)).map(written).or_else(|| {
        let at = denial(&new).filter(|_| denial(&old).is_none() && denial(&asked).is_none())?;
        Some(new[at].core.clone())
    })
}

/// 값을 적은 말에서 조사와 맺음말과 부호를 뺀 것.
fn bare(text: &str) -> String {
    #[rustfmt::skip]
    const ENDS: [&str; 19] = [
        "이었습니다", "였습니다", "입니다", "이었어", "였어", "이에요", "예요", "이라서", "라서", "이라고", "라고", "인데요", "인데", "이고", "이면", "이야", "야", "이요", "요",
    ];
    let text = text.trim_matches(|c: char| ".,!?".contains(c));
    let text = ENDS.iter().find_map(|end| text.strip_suffix(end)).filter(|rest| !rest.is_empty()).unwrap_or(text);
    let (stem, _) = split_josa(text);
    // "50유로"의 "로"는 조사가 아니다.
    if stem.is_empty() || text.ends_with("유로") { text.to_owned() } else { stem.to_owned() }
}

/// 다른 언어로 옮기라는 지시인지 여부. "영어 시험이 있다고 해"와 "자연스러운 한국어로 고쳐 줘"는 아니다.
pub(super) fn translates(order: &str, source: &str) -> bool {
    // "번역하지 말고", "영어로 바꾸지 말고", "번역은 하지 마"
    let refuses = |rest: &str| {
        let near: String = rest.chars().filter(|c| !c.is_whitespace()).take(8).collect();
        near.starts_with("말고") || ["지말", "지마", "지않"].iter().any(|word| near.contains(word))
    };
    let into = |language: &str| {
        order.match_indices(language).any(|(at, _)| {
            let rest = &order[at + language.len()..];
            // "영어로 된 자료라고 해"
            let made = |rest: &str| rest.trim_start().starts_with(['된', '돼', '되']);
            rest.strip_prefix('로').is_some_and(|rest| !made(rest) && !refuses(rest))
        })
    };
    #[rustfmt::skip]
    const OTHERS: [&str; 10] =
        ["영어", "영문", "일본어", "일본말", "중국어", "중국말", "스페인어", "프랑스어", "독일어", "한자"];
    let asked = order.match_indices("번역").any(|(at, word)| {
        let rest = &order[at + word.len()..];
        ["해", "하", " 좀", " 부탁"].iter().any(|start| rest.starts_with(start)) && !refuses(rest)
    });
    asked
        || order.trim_end_matches(['.', '!', ' ']).ends_with("번역")
        || OTHERS.into_iter().any(into)
        || !has_hangul(source) && ["한국어", "한국말", "한글", "우리말", "국문"].into_iter().any(into)
}

/// "4일(수)"를 "4일 수요일"로 편 것.
fn weekdays(text: &str) -> String {
    let mut out = text.replace("요일(", "요일 (");
    for day in ["월", "화", "수", "목", "금", "토", "일"] {
        for short in [format!("일({day})"), format!("일 ({day})")] {
            out = out.replace(&short, &format!("일 {day}요일"));
        }
    }
    out
}

fn chatter(order: &str, source: &str, answer: &str) -> Option<Refusal> {
    #[rustfmt::skip]
    const MARKS: [&str; 33] = [
        "<think", "</think", "<|", "|>", "```", "**", "###", "고친 글", "고쳐 쓴", "고친 문장", "수정한 글", "수정한 문장", "수정된", "수정본",
        "바꾼 글", "변환한", "변환된", "요청하신 대로", "말씀하신 대로 고", "다음은", "다음과 같이 고", "아래는", "아래와 같이 고", "지시에 따라", "지시대로",
        "더 필요하시면", "필요하시면 말씀", "원하시면", "도움이 되", "표현이 필요", "생각해 보", "사용자가", "사용자의",
    ];
    // "원하면 말해 줘"를 "원하시면 말씀해 주세요"로 높였다.
    const RAISED: [(&str, &[&str]); 4] = [
        ("원하시면", &["원하면"]),
        ("필요하시면 말씀", &["필요하면"]),
        ("생각해 보", &["생각해", "생각 좀"]),
        ("도움이 되", &["도움이", "도움 됐"]),
    ];
    let raised =
        |mark: &str| RAISED.iter().any(|(name, plain)| *name == mark && plain.iter().any(|word| source.contains(word)));
    let new = |mark: &str| answer.contains(mark) && !source.contains(mark) && !raised(mark);
    if let Some(mark) = MARKS.iter().find(|mark| new(mark)) {
        return Some(Refusal::Chatter((*mark).to_owned()));
    }
    // "공손한 표현: 빠른 회신 부탁드립니다."
    let labels = answer.lines().filter_map(|line| line.split_once(':')).map(|(label, _)| label.trim());
    const LABELS: [&str; 13] =
        ["표현", "말투", "문장", "답변", "수정", "결과", "변경", "원문", "원본", "고친", "전", "후", "최종"];
    let label = labels.into_iter().find(|label| {
        LABELS.iter().any(|word| if word.chars().count() > 1 { label.contains(word) } else { label == word } && !source.contains(word))
    });
    if let Some(label) = label {
        return Some(Refusal::Chatter(label.to_owned()));
    }
    // 답을 하나가 아니라 여러 개 내놓았다.
    let either = ["또는", "혹은", " / ", "버전", "1안", "예시"].iter().find(|mark| new(mark));
    let lines: Vec<Vec<Word>> = answer.lines().filter(|line| !line.trim().is_empty()).map(words).collect();
    let alike = |a: &[Word], b: &[Word]| {
        let shared = a.iter().filter(|word| b.iter().any(|other| other.stem() == word.stem())).count();
        shared > 1 && shared * 2 >= a.len().min(b.len())
    };
    let listed = ["목록", "줄", "번호", "표", "메일", "나눠", "나누"].iter().any(|word| order.contains(word));
    let twice = !listed
        && !source.contains('\n')
        && lines.len() > 1
        && (1..lines.len()).any(|at| alike(&lines[at - 1], &lines[at]));
    if either.is_some() || twice {
        return Some(Refusal::Chatter(either.map_or("\n", |mark| *mark).to_owned()));
    }
    // 고친 일을 말하는 글. 고칠 글이 고치는 일에 대한 것이면 아니다.
    const TOLD: [&str; 6] = ["수정했습니다", "수정하였습니다", "고쳤습니다", "고치세요", "교정했습니다", "라는 뜻"];
    let about = ["수정", "고치", "고쳐", "고쳤", "고친", "교정", "뜻"].iter().any(|word| source.contains(word));
    if let Some(told) = TOLD.iter().find(|told| !about && new(told)) {
        return Some(Refusal::Chatter((*told).to_owned()));
    }
    // 고친 글을 따옴표에 넣고 "로 수정했습니다"라고 설명했다.
    if let Some(mark) = ["\"로 ", "\"으로 ", "”로 ", "”으로 ", "'로 ", "'으로 "].iter().find(|mark| new(mark))
    {
        return Some(Refusal::Chatter((*mark).to_owned()));
    }
    // 새로 붙은 괄호 안의 말은 모델의 설명일 때가 많다.
    // "지수(마케팅팀)"처럼 고칠 글에 있던 말을 넣은 것은 아니다.
    let old = words(source);
    let asked = words(order);
    let told = |text: &str| {
        let inside = text.split_once(')').map_or(text, |(inside, _)| inside);
        let inside = words(inside);
        let from = |list: &[Word], word: &Word| list.iter().any(|known| known.core.starts_with(word.stem()));
        // 목록으로 줄이면서 문장의 일부를 괄호에 넣었다. "(세 번이나 재전송 후 거래처에서 변경 요청)"
        // "(핵심만 목록으로 정리했습니다)"는 지시에 있던 말이므로 세지 않는다.
        let brief = ["목록", "정리", "요약", "핵심", "메모"].iter().any(|word| order.contains(word));
        let kept = inside.iter().filter(|word| from(&old, word)).count();
        inside.iter().all(|word| from(&old, word) || from(&asked, word))
            || brief && kept > 1 && kept * 3 >= inside.len()
    };
    if new("(") && !order.contains("괄호") && !answer.split('(').skip(1).all(told) {
        return Some(Refusal::Chatter("(".to_owned()));
    }
    let order = order.trim();
    if order.chars().count() >= 4 && new(order) {
        return Some(Refusal::Chatter(order.to_owned()));
    }
    None
}

fn alike(a: &Value, b: &Value, before: &[Fact], after: &[Fact]) -> bool {
    match (a, b) {
        // "3일"만으로는 날짜인지 기간인지 알 수 없다. "3일까지"와 "3일 동안"은 다르다.
        (Value::Number { value: x, unit: u }, Value::Number { value: y, unit: v })
            if x == y && u != v && [u, v].iter().all(|unit| ["일", "날짜", "일간"].contains(&unit.as_str())) =>
        {
            u == "일" || v == "일"
        }
        // "다섯 분이"를 "5분이"로 적으면 시간으로 읽힌다.
        (Value::Number { value: x, unit: u }, Value::Number { value: y, unit: v })
            if (u == "명" && v == "초" && x * 60 == *y) || (v == "명" && u == "초" && y * 60 == *x) =>
        {
            true
        }
        (Value::Number { value: x, unit: u }, Value::Number { value: y, unit: v }) if x == y && u != v => {
            // 단위를 바꿔 적을 수는 있지만, 그 단위가 저쪽에서도 다른 수에 쓰였으면 짝이 바뀐 것이다.
            let used = |facts: &[Fact], unit: &str| {
                facts.iter().any(|f| matches!(&f.value, Value::Number { unit: u, .. } if u == unit))
            };
            // "10%"를 "10"으로 적으면 뜻이 달라진다.
            (countable(u) && countable(v)) && !(used(after, u) && !u.is_empty()) && !(used(before, v) && !v.is_empty())
        }
        // "3대2"와 "3-2", "3:2"
        (Value::Pair(':', x, y), Value::Code(code)) | (Value::Code(code), Value::Pair(':', x, y)) => {
            code.split_once('-').is_some_and(|(a, b)| {
                a.parse::<i64>().ok().map(|n| n * 1000) == Some(*x)
                    && b.parse::<i64>().ok().map(|n| n * 1000) == Some(*y)
            })
        }
        // "절반"과 "50%"
        (Value::Pair('/', part, whole), Value::Number { value, unit })
        | (Value::Number { value, unit }, Value::Pair('/', part, whole)) => {
            unit == "%" && *whole != 0 && value * whole == part * 100_000
        }
        // 말로 읽은 번호에는 붙임표가 없다.
        (Value::Code(x), Value::Code(y)) => {
            let digits = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
            let spoken = |text: &str| text.len() >= 7 && text.bytes().all(|b| b.is_ascii_digit());
            x == y || (spoken(x) || spoken(y)) && digits(x) == digits(y)
        }
        // 오전과 오후를 말하지 않은 쪽이 있으면 시계의 바늘만 견준다.
        (Value::Time { minutes: x, half: p }, Value::Time { minutes: y, half: q }) if !(*p && *q) => {
            x.rem_euclid(720) == y.rem_euclid(720)
        }
        _ => a == b,
    }
}

/// 단위가 하는 일이 같아 바꿔 적을 수 있는지 여부. "두 알"과 "2정", "세 군데"와 "3곳"
fn countable(unit: &str) -> bool {
    const FIXED: [&str; 26] = [
        "날짜", "일간", "mm", "ml", "%", "%p", "원", "달러", "유로", "위안", "엔", "시간", "분", "초", "달", "년",
        "월", "일", "주", "도", "kg", "g", "km", "m", "cm", "길",
    ];
    !FIXED.contains(&unit)
}

pub(crate) fn kind(value: &Value) -> String {
    match value {
        Value::Number { unit, .. } => unit.clone(),
        Value::Time { .. } => "시각".to_owned(),
        Value::Pair(sign, ..) => sign.to_string(),
        Value::Code(_) | Value::Address(_) => "번호".to_owned(),
        Value::Day(day) => if day.ends_with("요일") { "요일" } else { "날" }.to_owned(),
    }
}

/// 지시에서 부탁하는 말과 꾸미는 말을 뺀 것. "바꿔 줄래?"의 "줄"은 줄이라는 말이 아니다.
pub(super) fn without_request(order: &str) -> String {
    let said = ["줄래", "줄 수", "줄 거", "조금만", "말투만"]
        .iter()
        .fold(order.to_owned(), |text, word| text.replace(word, " "));
    said.trim().to_owned()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 답을 넣지 않는지, 넣고 적는지, 카드의 표시만 남는지를 문항마다 적은 것. 열은 번호, 판정, 종류, 사전, 지시, 고칠 글, 답이다.
    ///
    /// "통과"는 맞는 답이라 넣어야 하고, 시킨 대로 바뀐 값은 적어도 된다. 나머지는 틀린 답이다.
    const CASES: &str = include_str!("../../tests/rewrite/cases.tsv");

    #[test]
    fn answers_are_refused_told_or_only_shown() {
        let mut wrong = Vec::new();
        for line in CASES.lines().filter(|line| !line.is_empty()) {
            let cells: Vec<String> = line.split('\t').map(|cell| cell.replace("\\n", "\n")).collect();
            let [id, wanted, _, _, order, source, answer, ..] = &cells[..] else { panic!("{line}") };
            let (refused, told) = (refuse(order, source, answer), added(order, source, answer));
            let right = match wanted.as_str() {
                "통과" => refused.is_none(),
                "거절" => refused.is_some(),
                "적음" => refused.is_none() && told.is_some(),
                "카드만" => refused.is_none() && told.is_none(),
                _ => panic!("{line}"),
            };
            if !right {
                wrong.push(format!("{id} {wanted}: {refused:?} {told:?}\n  {order}\n  < {source}\n  > {answer}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn only_what_nobody_said_is_told() {
        for (order, source, answer, wanted) in [
            ("더 공손하게", "회비는 3만 원이야.", "회비는 5만 원입니다.", Some("5만 원")),
            ("더 공손하게", "내일 세 시에 봐.", "내일 네 시에 봬요.", Some("네 시")),
            ("더 공손하게", "화요일에 봐.", "수요일에 봬요.", Some("수요일")),
            ("더 공손하게", "택시비는 50달러야.", "택시비는 50유로예요.", Some("50유로")),
            ("더 공손하게", "내일 봐.", "내일 세 시에 봬요.", Some("세 시")),
            ("더 공손하게", "오전 9시에 봐.", "오후 9시에 봬요.", Some("오후 9시")),
            // 계산한 값도 글이나 지시에는 없던 것이다.
            ("한 시간 미뤄 줘", "내일 세 시에 봐.", "내일 네 시에 봐.", Some("네 시")),
            ("더 공손하게", "내일 봐.", "내일 봬요.", None),
            ("짧게", "회비는 3만 원이야. 내일 봐.", "내일 봐.", None),
            ("세 시를 네 시로 바꿔", "내일 세 시에 봐.", "내일 네 시에 봐.", None),
            ("11시로 바꿔", "오전 9시에 열어요.", "오전 11시에 열어요.", None),
            // 부정하는 말이 생기면 뜻이 반대가 된다.
            ("더 공손하게", "오늘 가.", "오늘은 못 갑니다.", Some("못")),
            ("못 간다고 바꿔 줘", "오늘 가.", "오늘 못 가.", None),
            ("더 공손하게", "오늘은 못 가.", "오늘은 가기 어렵습니다.", None),
            // 적는 법만 바뀐 것
            ("더 공손하게", "다섯 분이 오세요.", "5분이 오십니다.", None),
            // "조사"는 수가 아니다.
            ("더 공손하게", "오류 원인을 찾고 있어요.", "오류 원인을 조사하고 있습니다.", None),
            ("영어로 번역해 줘", "회비는 3만 원이에요.", "The fee is 30,000 won.", None),
        ] {
            assert_eq!(refuse(order, source, answer), None, "{answer}");
            assert_eq!(added(order, source, answer).as_deref(), wanted, "{answer}");
        }
    }

    #[test]
    fn only_an_answer_that_is_not_a_text_is_left_out() {
        let source = "내일 회의실에서 봐.";
        let long = "내일 회의실에서 봬요. ".repeat(60);
        for answer in ["", "  \n", "<think>공손하게", "내일 會議室에서 봬요.", "내일 かいぎ실에서 봬요.", &long]
        {
            let refused = refuse("더 공손하게", source, answer);
            assert!(refused.is_some_and(|refusal| refusal.text().contains("수정하지 않았습니다")), "{answer}");
        }
        // 시킨 언어나 글자와, 읽을 수 있는 다른 말은 막지 않는다.
        for (order, answer) in [
            ("일본어로 번역해 줘", "明日会議室で会いましょう。"),
            ("영어로 바꿔 줘", "See you tomorrow in the meeting room."),
            ("회의실을 한자로 적어 줘", "내일 會議室에서 봐."),
            ("더 공손하게", "내일 meeting room에서 봬요."),
        ] {
            assert_eq!(refuse(order, source, answer), None, "{order}");
        }
        // 부호만 바꾼 것
        for (order, source, answer) in [
            ("회의를 따옴표로 묶어 줘", "제목은 회의로 바꿔요", "제목은 \"회의\"로 바꿔요"),
            ("쉼표를 슬래시로 바꿔 줘", "사과, 배, 감", "사과 / 배 / 감"),
            ("회의를 굵게 해 줘", "내일 회의 있어요", "내일 **회의** 있어요"),
        ] {
            assert_eq!(refuse(order, source, answer), None, "{answer}");
        }
        // 읽을 수 없는 글자. 원래 글에 다른 한자가 있어도 막는다.
        for (source, answer) in [
            (source, "내일 встреча에서 봬요."),
            (source, "내일 ｶｲｷﾞ에서 봬요."),
            (source, "내일 㐂에서 봬요."),
            ("오늘 会議 있어.", "오늘 会議 中止입니다."),
        ] {
            assert!(matches!(refuse("더 공손하게", source, answer), Some(Refusal::Language(_))), "{answer}");
        }
        assert_eq!(refuse("더 공손하게", "오늘 会議 있어.", "오늘 会議 있습니다."), None);
        assert_eq!(refuse("더 공손하게", "明日行く", "明日会議に行きます"), None);
        // 목록으로 줄이며 괄호에 넣은 말은 설명이 아니다.
        let day = "은행에 갔는데 문 닫기 10분 전에 겨우 도착했어. 서류를 두 번이나 다시 썼어.";
        let list = "- 은행 방문 (문 닫기 10분 전 도착)\n- 서류 재작성 (두 번이나 다시 작성)";
        let order = "핵심만 목록으로 정리해 줘";
        assert_eq!(refuse(order, day, list), None);
        for (source, note) in [("내일 봐요.", "(간결한 표현)"), (day, "(핵심만 목록으로 정리했습니다)")]
        {
            let refused = refuse(order, source, &format!("{source} {note}"));
            assert_eq!(refused, Some(Refusal::Chatter("(".to_owned())), "{note}");
        }
    }

    #[test]
    fn translating_is_told_from_not_translating() {
        let english = "Send me the report by Friday.";
        for order in ["번역하지 말고 더 공손하게 바꿔 줘", "한국어로 바꾸지 말고 더 공손하게"]
        {
            assert!(!translates(order, english), "{order}");
        }
        for order in ["번역해 줘", "한국말로 바꿔 줘", "한국어로"] {
            assert!(translates(order, english), "{order}");
        }
        assert!(translates("일본말로 바꿔 줘", "내일 봐요."));
    }
}
