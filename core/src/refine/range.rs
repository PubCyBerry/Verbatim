//! 음성 모델이 띄어 적은 수. 나란한 두 수로 말한 어림수 "두 세 개"는 "두세 개"로, 한 수인 "스물 다섯 명"은 "스물다섯 명"으로 붙인다.
//!
//! 띄어 둔 채로 다른 규칙에 넘기면 뒤의 수만 읽어 "두 3개", "이 십 1만 원"이 된다. 어떻게 읽을지 갈리지 않으면 붙이지 않고, 그때는
//! [`is_beside`]가 뒤의 수도 읽지 못하게 막아 말한 글이 그대로 남는다. 한자어 수는 [`measure`](super::value::measure)가 띄어 적힌
//! 채로 이어 읽는다.

use std::ops::Range;

use super::{
    doc::{Doc, Token},
    edit::Kind,
    value::{digit, is_sino, native, sino, tells_time},
    words::{is_value_tail, split_josa},
};

/// 붙여 적는 고유어 수.
#[rustfmt::skip]
const NATIVE: [(&str, &str); 9] = [
    ("한", "두"), ("두", "세"), ("세", "네"), ("서", "너"), ("네", "다섯"), ("대", "여섯"), ("여섯", "일곱"), ("일곱", "여덟"),
    ("여덟", "아홉"),
];

const TENS: [&str; 9] = ["열", "스물", "서른", "마흔", "쉰", "예순", "일흔", "여든", "아흔"];

/// 고유어 수로 세는 말. 이름이 다른 이름으로 시작하면 그보다 앞에 둔다.
#[rustfmt::skip]
const COUNTERS: [&str; 61] = [
    "시간", "시", "번째", "번", "개", "명", "분", "사람", "마리", "살", "잔", "병", "권", "장", "대", "배", "통", "줄", "달", "주", "해",
    "가지", "군데", "곳", "건", "편", "컵", "모", "자루", "켤레", "벌", "채", "척", "그릇", "접시", "조각", "봉지", "봉", "송이", "다발",
    "포기", "판", "팩", "캔", "상자", "박스", "묶음", "세트", "스푼", "숟가락", "숟갈", "큰술", "끼", "근", "그루", "바퀴", "정거장", "차례",
    "방울", "알", "쪽",
];

/// 앞의 수와 붙여 적었어도 다른 낱말이 되지 않는 [`COUNTERS`]. "두 세대", "두 세상"의 "세"는 수가 아니다.
const COUNTERS_JOINED: [&str; 11] = ["시간", "시", "번", "개", "명", "살", "잔", "병", "권", "마리", "달"];

/// 한자어 수로 크기를 말하는 단위. "이 삼 번", "칠 팔 월"처럼 차례나 이름을 말하는 단위는 어림수인지 알 수 없어 넣지 않는다.
#[rustfmt::skip]
const UNITS: [&str; 41] = [
    "퍼센트포인트", "퍼센트", "프로", "밀리미터", "센티미터", "킬로미터", "킬로그램", "밀리그램", "킬로와트", "킬로바이트", "메가바이트",
    "기가바이트", "테라바이트", "밀리리터", "센티", "킬로", "기가", "메가", "리터", "와트", "포인트", "미터", "그램", "페이지", "개월", "인분", "인치",
    "주일", "달러", "유로", "위안", "원", "분", "초", "년", "일", "주", "회", "배", "평", "도",
];

/// 앞의 수와 붙여 적었어도 다른 낱말이 되지 않는 [`UNITS`]. "사 오세요", "사 오시면"의 "오"는 수가 아니다.
#[rustfmt::skip]
const UNITS_JOINED: [&str; 15] = [
    "퍼센트", "프로", "미터", "킬로미터", "킬로그램", "킬로", "리터", "개월", "인분", "주일", "분", "초", "년", "일", "회",
];

/// 열이 넘는 수라야 한자어 수로 세는 단위. "이삼십 명"
#[rustfmt::skip]
const LARGE: [&str; 20] = [
    "시간", "명", "사람", "개", "마리", "살", "세", "점", "잔", "병", "권", "장", "대", "통", "줄", "번", "건", "곳", "가지", "쪽",
];

/// 단위가 없어도 앞의 수가 어림수임을 알려 주는 말. "이삼 억 정도"
const ABOUT: [&str; 5] = ["정도", "이상", "가량", "안팎", "넘"];

/// "이십 일 층"처럼 앞의 "일"이 날이 아니라 수임을 알려 주는 말.
#[rustfmt::skip]
const AFTER_ONE: [&str; 38] = [
    "퍼센트포인트", "퍼센트", "밀리미터", "센티미터", "킬로미터", "킬로그램", "밀리그램", "킬로와트", "킬로바이트", "메가바이트", "기가바이트",
    "테라바이트", "밀리리터", "센티", "킬로", "리터", "미터", "그램", "페이지", "개월", "호선", "인분", "학년", "교시", "분기", "층", "번지",
    "번", "호", "쪽", "년", "월", "명", "개", "초", "세기", "세대", "평",
];

/// 앞의 "일"이 날인지 수인지 알 수 없는 말. "이십 일 분"은 21분일 수도 있고 20일 치일 수도 있다.
#[rustfmt::skip]
const AFTER_EITHER: [&str; 26] = [
    "분", "시", "회", "대", "장", "권", "잔", "세", "병", "통", "마리", "건", "곳", "조각", "판", "팩", "주", "프로", "점", "원", "가구", "배", "살", "줄", "도", "가지",
];

/// 십, 백, 천 뒤에 떨어져 있는 "일"의 뜻.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum One {
    Day,
    Number,
    Either,
}

/// 띄어 적힌 수를 붙인다.
pub fn run(doc: &mut Doc) {
    doc.sweep(|doc, at| {
        let Some(range) = approximate(doc, at).or_else(|| tens_range(&doc.tokens, at)) else { return at + 1 };
        let (start, text) = (range.start, doc.tokens[range.clone()].iter().map(|t| &*t.core).collect());
        doc.merge(range, text, Kind::Notation);
        start + 1
    });
}

/// `text`가 이 가운데 하나와 그 뒤의 조사인지 여부.
fn is_unit(text: &str, names: &[&str]) -> bool {
    names.iter().any(|name| text.strip_prefix(name).is_some_and(is_value_tail))
}

/// 바로 뒤에 이어 말했는지 여부.
fn follows(tokens: &[Token], at: usize) -> bool {
    at > 0 && tokens[at - 1].tail.is_empty() && tokens[at].head.is_empty()
}

/// `at`에서 시작하는 어림수. 세는 말은 들어 있지 않다.
fn approximate(doc: &Doc, at: usize) -> Option<Range<usize>> {
    let tokens = &doc.tokens;
    tokens.get(at + 1).filter(|_| follows(tokens, at + 1))?;
    native_range(doc, at).or_else(|| sino_range(doc, at))
}

fn native_range(doc: &Doc, at: usize) -> Option<Range<usize>> {
    let tokens = &doc.tokens;
    let (whole, second) = (&*tokens[at].core, &*tokens[at + 1].core);
    // "열두 세 명"의 앞의 수
    let first = TENS.iter().find_map(|tens| whole.strip_prefix(tens)).filter(|ones| !ones.is_empty()).unwrap_or(whole);
    let &(_, name) = NATIVE.iter().find(|(a, b)| *a == first && second.starts_with(b))?;
    let joined = &second[name.len()..];
    let unit = match joined {
        "" => &*tokens.get(at + 2).filter(|_| follows(tokens, at + 2))?.core,
        _ => joined,
    };
    if !is_unit(unit, if joined.is_empty() { &COUNTERS } else { &COUNTERS_JOINED }) {
        return None;
    }
    let timed = unit.starts_with('시') && !unit.starts_with("시간");
    if timed && !joined.is_empty() && !tells_time(&unit["시".len()..], None) {
        return None;
    }
    // "한 두 시"는 "약 두 시"일 수도 있고, "한 두 번째"는 "두 번째쯤"일 수도 있다.
    if whole == "한" && (unit.starts_with('시') || unit.starts_with("번째")) {
        return None;
    }
    // "네 다섯 명이요"의 "네"는 대답일 수 있다.
    if whole == "네" && doc.starts_sentence(at) {
        return None;
    }
    let before = at.checked_sub(1).filter(|_| follows(tokens, at)).map(|i| &*tokens[i].core);
    match before {
        // "열 두 세 명"
        Some(tens) if TENS.contains(&tens) => Some(at - 1..at + 2),
        // "차 두 대 여섯 명"
        Some(number) if is_bare(number) && (first == "대" || !matches!(number, "한" | "이" | "일")) => None,
        _ => Some(at..at + 2),
    }
}

/// "스물 다섯 명"처럼 십의 자리와 일의 자리를 띄어 적은 고유어 수.
fn tens_range(tokens: &[Token], at: usize) -> Option<Range<usize>> {
    let tens = TENS.iter().find(|tens| tokens[at].core == **tens)?;
    let second = &*tokens.get(at + 1).filter(|_| follows(tokens, at + 1))?.core;
    let (ones, joined) = native(second).filter(|&(value, _)| value < 10)?;
    let (unit, names) = match joined {
        "" => (&*tokens.get(at + 2).filter(|_| follows(tokens, at + 2))?.core, &COUNTERS[..]),
        _ => (joined, &COUNTERS_JOINED[..]),
    };
    // "백 스물 다섯 명"
    if is_beside(tokens, at) {
        return None;
    }
    // "열"은 몸의 열일 수 있다. "열 세 시간 동안 났어"
    let timed = unit.starts_with('시') || unit.starts_with('번');
    let fever = *tens == "열" && timed && (!unit.starts_with('시') || unit.starts_with("시간") || ones > 2);
    (is_unit(unit, names) && !fever).then_some(at..at + 2)
}

fn sino_range(doc: &Doc, at: usize) -> Option<Range<usize>> {
    let tokens = &doc.tokens;
    let low = lone_digit(&tokens[at].core)?;
    let second = &*tokens[at + 1].core;
    let high = second.chars().next()?;
    if digit(high)? != low + 1 {
        return None;
    }
    // "일 이 삼 사 번"은 차례로 읽은 수다.
    if follows(tokens, at) && is_bare(&tokens[at - 1].core) && !matches!(&*tokens[at - 1].core, "한" | "네") {
        return None;
    }
    // "삼 사 백만 원"처럼 자릿수를 띄어 적은 것까지 읽는다.
    let is_place = |c: char| is_sino(c) && digit(c).is_none();
    let rest = &second[high.len_utf8()..];
    let places = rest.len() - rest.trim_start_matches(is_place).len();
    let mut number = second[..high.len_utf8() + places].to_owned();
    let mut joined = &rest[places..];
    let mut end = at + 2;
    while joined.is_empty()
        && let Some(token) = tokens.get(end).filter(|_| follows(tokens, end))
        && token.core.starts_with(is_place)
    {
        joined = token.core.trim_start_matches(is_place);
        number += &token.core[..token.core.len() - joined.len()];
        end += 1;
    }
    sino(&number)?;
    let large = number.len() > high.len_utf8();
    let next = tokens.get(end).filter(|_| joined.is_empty() && follows(tokens, end)).map(|t| &*t.core);
    let fits = match next {
        None if joined.is_empty() => false,
        None if large => is_unit(joined, &UNITS) || is_unit(joined, &LARGE),
        None => is_unit(joined, &UNITS_JOINED),
        Some(next) if large => {
            is_unit(next, &UNITS) || is_unit(next, &LARGE) || ABOUT.iter().any(|about| next.starts_with(about))
        }
        Some(next) => is_unit(next, &UNITS),
    };
    let unit = next.unwrap_or(joined);
    // "이 삼 분의 일"은 분수이고, "오 육 일까지"는 두 날짜다.
    let other = unit == "분의" || !large && ["일에", "일까지", "일부터"].iter().any(|day| unit.starts_with(day));
    // "이 삼십 분이 중요해요"의 "이"는 가리키는 말일 수 있다.
    let pointed = low == 2 && ["이", "은", "을", "가", "는", "를", "의"].contains(&split_josa(unit).1);
    if !fits || other || pointed || low == 1 && (unit.starts_with('일') || !counts_one(doc, at)) {
        return None;
    }
    Some(at..end)
}

/// `at`의 "일"이 하는 일이 아니라 수인지 여부. "회사 일 이 주 안에 끝나요"
fn counts_one(doc: &Doc, at: usize) -> bool {
    let tokens = &doc.tokens;
    doc.starts_sentence(at) || !follows(tokens, at) || {
        let before = &tokens[at - 1];
        let josa = split_josa(&before.key).1;
        !josa.is_empty() && josa != "의" || before.among(&["한", "약", "앞으로", "최근", "딱"])
    }
}

/// 한자어 숫자 하나인 말의 값.
fn lone_digit(text: &str) -> Option<u64> {
    let mut chars = text.chars();
    let value = digit(chars.next()?)?;
    chars.next().is_none().then_some(value)
}

/// 세는 말 없이 수만 있는 말인지 여부.
fn is_bare(text: &str) -> bool {
    native(text).is_some_and(|(_, rest)| rest.is_empty()) || sino(text).is_some()
}

/// `start`에서 시작해 십, 백, 천으로 끝난 수의 뒤에 있는 `at`의 "일"을 뒤의 말로 가린다. "이십 일 층", "이십 일 회의"
pub fn one(tokens: &[Token], start: usize, at: usize) -> One {
    let Some(next) = tokens.get(at + 1).filter(|_| follows(tokens, at + 1)) else { return One::Day };
    let twice = next.core.starts_with('일') && is_unit(&next.core, &["일"]);
    // "삼월 이십 일 명단"은 달의 뒤이고, "이십 일 쪽지"의 "쪽"은 단위가 아니다.
    let dated = follows(tokens, start) && tokens[start - 1].core.ends_with('월');
    let word = next.core.ends_with('지') && next.core != "번지" && !next.core.ends_with("이지");
    if (dated || word) && !twice {
        return One::Day;
    }
    let after = tokens.get(at + 2).filter(|_| follows(tokens, at + 2));
    if twice || is_unit(&next.core, &AFTER_ONE) {
        return One::Number;
    }
    let other = match &*next.core {
        // "이십 일 세 시"의 "세"는 다음 수이고, "이십 일 장 봐", "이십 일 살 거야", "이십 일 가지 마"의 말은 단위가 아니다.
        "세" => after.is_some_and(|t| is_unit(&t.core, &COUNTERS)),
        "장" => after.is_some_and(|t| t.core.starts_with(['보', '봐', '봤'])),
        "살" | "줄" | "도" | "가지" | "가지고" => true,
        // "이십 일 회의", "이십 일 배로 가"
        core => core.ends_with('의') || core.ends_with('로') && core != "프로" && !core.ends_with("으로"),
    };
    if !other && is_unit(&next.core, &AFTER_EITHER) { One::Either } else { One::Day }
}

/// "이삼"처럼 붙여 적은 어림수인지 여부.
fn is_range(text: &str) -> bool {
    let digits: Option<Vec<u64>> = text.chars().map(digit).collect();
    digits.is_some_and(|digits| matches!(digits[..], [low, high] if low + 1 == high))
}

/// 한글로 적힌 수의 값. 수가 아니면 `None`이고, "두세", "이삼"처럼 값이 하나가 아니면 `Some(None)`이다.
pub fn number_word(text: &str) -> Option<Option<u64>> {
    const NAMES: [(&str, u64); 4] = [("하나", 1), ("둘", 2), ("셋", 3), ("넷", 4)];
    if let Some((_, value)) = NAMES.iter().find(|(name, _)| *name == text) {
        return Some(Some(*value));
    }
    let ones = TENS.iter().find_map(|tens| text.strip_prefix(tens)).unwrap_or(text);
    let places = text.trim_end_matches(|c| is_sino(c) && digit(c).is_none());
    if NATIVE.iter().any(|(a, b)| ones.strip_prefix(a) == Some(b)) || is_range(places) {
        return Some(None);
    }
    sino(text).or_else(|| native(text).filter(|(_, rest)| rest.is_empty()).map(|(value, _)| value)).map(Some)
}

/// `at`의 수가 바로 앞에 떨어져 있는 수에 이어지는지 여부. 그러면 뒤의 수만 따로 읽을 수 없다. "삼 사 분기", "이 십 만 원"
pub fn is_beside(tokens: &[Token], at: usize) -> bool {
    let Some(before) = at.checked_sub(1).map(|i| &tokens[i]).filter(|_| tokens[at].head.is_empty()) else {
        return false;
    };
    let (last, now) = (&*before.core, &*tokens[at].core);
    let paused = match &*before.tail {
        "" => false,
        "," => true,
        _ => return false,
    };
    if let Some((value, _)) = native(now) {
        // "백 스물다섯 명", "백스물 다섯 명"
        let ones = last.trim_start_matches(|c| is_sino(c) && digit(c).is_none());
        if !paused && ones.len() < last.len() && last != "만" && (ones.is_empty() || TENS.contains(&ones)) {
            return true;
        }
        let Some((other, "")) = native(last) else {
            return last == "대" && now.starts_with("여섯") && !counted(tokens, at - 1);
        };
        let next = other + 1 == value;
        return match last {
            // "네, 다섯 개요"의 "네"는 대답이고, "한 세 시"의 "한"은 어림의 말이다.
            "네" => next && !paused,
            "한" => next,
            _ => next || !paused,
        };
    }
    let Some(start) = now.chars().next().filter(|c| is_sino(*c)) else { return false };
    // "구이 이인분"의 "구이"는 수가 아니다.
    if sino(last).is_none() && !is_range(last) {
        return false;
    }
    let Some(value) = digit(start) else {
        // "이 십 만 원"의 "만 원"만 읽지 않는다.
        let word = match last {
            "일" => has_owner(tokens, at - 1),
            // "만 십구 세"의 "만"은 수가 아니다.
            "만" => !is_beside(tokens, at - 1),
            _ => last == "조",
        };
        return !paused && !word;
    };
    let next = lone_digit(last).is_some_and(|other| other + 1 == value);
    match last {
        // 하는 일, 가리키는 말, 감탄하는 말, 나이의 "만"일 수 있다.
        "일" => next && !has_owner(tokens, at - 1),
        "만" => is_beside(tokens, at - 1),
        "이" | "오" | "조" => next,
        _ => next || !paused,
    }
}

/// `at`의 "일"이 앞의 말이 꾸미는, 하는 일인지 여부. "할 일 이십 개"
pub fn has_owner(tokens: &[Token], at: usize) -> bool {
    #[rustfmt::skip]
    const OWNERS: [&str; 17] = [
        "할", "한", "하는", "하던", "했던", "볼", "맡은", "시킨", "남은", "그", "이", "저", "내", "제", "우리", "회사", "집안",
    ];
    follows(tokens, at) && tokens[at - 1].among(&OWNERS)
}

/// `at`의 "대"가 앞의 수를 세는 말인지 여부. "차 두 대 여섯 명". "한 대 여섯 명"은 "대여섯 명쯤"일 수도 있어 아니라고 본다.
fn counted(tokens: &[Token], at: usize) -> bool {
    follows(tokens, at) && is_bare(&tokens[at - 1].core) && !tokens[at - 1].is("한")
}
