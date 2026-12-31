//! 숫자, 전화번호, 주소, 문장 부호의 표기를 맞춘다.

use super::{
    Piece,
    doc::{Doc, Token},
    edit::Kind,
    pair,
    range::is_beside,
    value::{
        commas, digit, english_number, is_month, is_sino, leading, measure, native, ordinal, sino, small_number,
        split_unit,
    },
    words::{is_hangul, is_value_tail, split_josa},
};

const KIND: Kind = Kind::Notation;

pub fn run(doc: &mut Doc) {
    rejoin(doc);
    doc.sweep(spell);
    commas_and_questions(doc);
    questions(doc);
    capitals(doc);
}

/// 쉬면서 말해 두 구간으로 나뉜 값의 앞 구간에 찍힌 마침표를 뺀다. "이박."과 "삼일로 가요."
///
/// "3월. 5일 동안 쉬어요"와 "세 시. 십 분 뒤에 봐요"는 값 하나가 아니므로, 뒤가 때를 말한 것이 분명할 때만 뺀다.
fn rejoin(doc: &mut Doc) {
    const PAIRS: [(&str, &str, u64); 5] =
        [("박", "일", 31), ("년", "월", 12), ("월", "일", 31), ("시", "분", 59), ("시간", "분", 59)];
    // 때를 말할 때 뒤에 붙는 말. "오 분만 기다려"와 "삼 일 동안"은 때가 아니라 길이다.
    const WHEN: [&str; 10] = ["에", "에는", "까지", "까지는", "부터", "이에요", "예요", "입니다", "이야", "이요"];
    for at in 1..doc.tokens.len() {
        let tokens = &doc.tokens;
        if tokens[at - 1].piece() == tokens[at].piece() || !matches!(&*tokens[at - 1].tail, "." | ",") {
            continue;
        }
        let ends_here = |start: &usize| measure(tokens, *start).is_some_and(|found| start + found.len == at);
        let Some(first) = (at.saturating_sub(4)..at).find(ends_here).and_then(|start| measure(tokens, start)) else {
            continue;
        };
        let Some(second) = measure(tokens, at).filter(|_| first.rest().is_empty()) else { continue };
        let pair = PAIRS.iter().any(|&(before, after, most)| {
            (first.name(), second.name()) == (before, after) && (1..=most).contains(&second.value())
        });
        let stays = first.name() != "박" || (1..=2).contains(&second.value().saturating_sub(first.value()));
        let timed = first.name() == "박" || WHEN.contains(&second.rest());
        if pair && stays && timed {
            doc.tokens[at - 1].set_tail("", KIND);
        }
    }
}

/// `at`에 있는 말의 표기를 고치고 다음에 볼 자리를 돌려준다.
fn spell(doc: &mut Doc, at: usize) -> usize {
    if doc.tokens[at].core.contains(' ') {
        respell(&mut doc.tokens[at]);
    }
    let tokens = &doc.tokens;
    let found = address(tokens, at)
        .or_else(|| korean_phone(tokens, at))
        .or_else(|| american_phone(tokens, at))
        .or_else(|| decimal(tokens, at))
        .or_else(|| stay(tokens, at))
        .or_else(|| ratio(tokens, at))
        .or_else(|| order(tokens, at))
        .or_else(|| amount(tokens, at))
        .or_else(|| code(tokens, at))
        .or_else(|| acronym(tokens, at))
        .or_else(|| english(tokens, at));
    let Some(Written { len, text, back }) = found else { return at + 1 };
    let start = at - back;
    if len > 1 || *tokens[start].core != *text {
        // "(408) 123-4567"의 앞에 있는 괄호는 새로 적는 글에 들어 있다.
        let within = text.starts_with('(') && tokens[start].tail.starts_with(')');
        let head = tokens[start].head.strip_suffix('(').filter(|_| within).map(str::to_owned);
        doc.merge(start..at + len, text, KIND);
        if let Some(head) = head {
            doc.tokens[start].set_head(head, KIND);
        }
    }
    start + 1
}

/// 고친 값을 앞의 자리에 옮기면 토큰 하나에 여러 낱말이 들어 있다.
fn respell(token: &mut Token) {
    let text = token.core.to_string();
    let mut inner = Doc::new(&[Piece { text: &text, words: &[], language: None }]);
    let mut at = 0;
    while at < inner.tokens.len() {
        if let Some(Written { len, text, .. }) = amount(&inner.tokens, at) {
            inner.merge(at..at + len, text, KIND);
        }
        at += 1;
    }
    token.set_core(inner.tokens.iter().map(|t| &*t.core).collect::<Vec<_>>().join(" "), KIND);
}

/// 새로 적은 말.
struct Written {
    /// `at`부터 차지하는 토큰의 수.
    len: usize,
    /// `at` 앞에서 함께 바뀌는 토큰의 수.
    back: usize,
    text: String,
}

fn written(len: usize, text: String) -> Option<Written> {
    Some(Written { len, back: 0, text })
}

/// 앞의 `count`개 토큰에 이런 말이 있는지 여부.
fn nearby(tokens: &[Token], at: usize, count: usize, words: &[&str]) -> bool {
    tokens[at.saturating_sub(count)..at].iter().any(|t| words.iter().any(|word| t.key.starts_with(word)))
}

/// 숫자 하나를 읽는 글자. 번호를 읽을 때는 0도 있다.
fn spoken_digit(c: char) -> Option<u64> {
    match c {
        '공' | '영' => Some(0),
        _ => digit(c).or_else(|| c.to_digit(10).map(u64::from)),
    }
}

/// 토큰의 앞에 있는 숫자들과 그 글자가 끝나는 자리.
///
/// 숫자로 적힌 수 뒤의 "이"는 조사이므로 "5678이에요"에서는 숫자만 읽는다.
fn leading_digits(core: &str) -> impl Iterator<Item = (char, usize)> {
    let written = core.starts_with(|c: char| c.is_ascii_digit());
    core.char_indices().map_while(move |(at, c)| {
        let value = spoken_digit(c).filter(|_| c.is_ascii_digit() == written)?;
        Some((char::from(b'0' + value as u8), at + c.len_utf8()))
    })
}

/// 한 자리씩 읽은 수와 그 뒤의 말. "팔이에요"의 "이"가 숫자인지 알 수 없으면 `None`.
fn spelled(core: &str) -> Option<(String, &str)> {
    let mut found: Vec<(char, usize)> = leading_digits(core).collect();
    let &(_, end) = found.last()?;
    if core[..end].ends_with('이') && found.len() > 1 {
        // 비밀번호는 흔히 네 자리나 여섯 자리다.
        found.pop();
        if core.len() == end || !matches!(found.len(), 1 | 4 | 6) {
            return None;
        }
    }
    let end = found.last()?.1;
    Some((found.into_iter().map(|(digit, _)| digit).collect(), &core[end..]))
}

/// 번호로 이어 읽은 숫자.
struct Run {
    digits: String,
    /// 숫자마다 토큰의 번호와, 그 글자가 끝나는 자리.
    at: Vec<(usize, usize)>,
}

fn digit_run(tokens: &[Token], start: usize) -> Run {
    let mut run = Run { digits: String::new(), at: Vec::new() };
    for (i, token) in tokens.iter().enumerate().skip(start) {
        // "공일공 다시 일이삼사"의 "다시"는 붙임표다.
        if i > start && token.is("다시") {
            continue;
        }
        let mut end = 0;
        for (digit, at) in leading_digits(&token.core) {
            end = at;
            run.digits.push(digit);
            run.at.push((i, end));
        }
        let rest = &token.core[end..];
        if end == 0 || !matches!(rest, "" | "에" | "다시") || token.ends() || run.digits.len() > 11 {
            break;
        }
    }
    run
}

fn korean_phone(tokens: &[Token], at: usize) -> Option<Written> {
    let first = tokens[at].core.chars().next().and_then(spoken_digit)?;
    if first > 1 {
        return None;
    }
    let run = digit_run(tokens, at);
    let digits = run.digits.as_str();
    // 번호의 길이마다 끊어 읽는 자리.
    let shapes: &[&[usize]] = if digits.starts_with("010") || digits.starts_with("070") {
        &[&[3, 4, 4]]
    } else if digits.starts_with("02") {
        &[&[2, 4, 4], &[2, 3, 4]]
    } else if digits.starts_with("01")
        || digits.starts_with("03")
        || digits.starts_with("04")
        || digits.starts_with("05")
        || digits.starts_with("06")
        || digits.starts_with("080")
    {
        &[&[3, 4, 4], &[3, 3, 4]]
    } else if ["15", "16", "18"].iter().any(|prefix| digits.starts_with(prefix))
        && nearby(tokens, at, 4, &["전화", "번호", "고객", "연락"])
    {
        &[&[4, 4]]
    } else {
        return None;
    };
    let found = shapes.iter().filter_map(|shape| {
        let length: usize = shape.iter().sum();
        let &(last, end) = run.at.get(length - 1)?;
        let rest = &tokens[last].core[end..];
        // 번호가 더 이어지면 전화번호가 아니다.
        let more = run.at.get(length).is_some_and(|(token, _)| *token != last || rest.is_empty());
        let josa = rest.strip_prefix("번").unwrap_or(rest);
        if more || !is_value_tail(josa) || tokens[at..last].iter().any(|t| t.ends()) {
            return None;
        }
        // 길이가 여럿인 번호는 끊어 말한 자리가 맞아야 한다.
        let breaks = |at: usize| run.at[at - 1].0 != run.at[at].0;
        if shapes.len() > 1 && last > at && !(breaks(shape[0]) && breaks(shape[0] + shape[1])) {
            return None;
        }
        let mut from = 0;
        let groups = shape.iter().map(|size| {
            from += size;
            &digits[from - size..from]
        });
        written(last + 1 - at, groups.collect::<Vec<_>>().join("-") + rest)
    });
    let mut found = found.collect::<Vec<_>>();
    // 두 길이로 읽히면 어느 번호인지 알 수 없다.
    found.pop().filter(|_| found.is_empty())
}

/// 미국 전화번호. 10자리 수는 다른 번호일 수 있으므로 앞에 전화 이야기가 있어야 한다.
fn american_phone(tokens: &[Token], at: usize) -> Option<Written> {
    let word = |key: &str| match key {
        "zero" | "oh" | "o" => Some(0),
        _ => small_number(key).filter(|&n| n < 10),
    };
    let starts =
        tokens[at].core.starts_with(|c: char| ('2'..='9').contains(&c)) || word(&tokens[at].key).is_some_and(|n| n > 1);
    if !starts
        || !nearby(
            tokens,
            at,
            8,
            &["phone", "call", "cell", "mobile", "text", "reach", "fax", "dial", "전화", "연락처"],
        )
        || nearby(tokens, at, 3, &["order", "account", "tracking", "invoice", "case", "ticket", "id"])
    {
        return None;
    }
    let mut digits = String::new();
    let mut end = at;
    while let Some(token) = tokens.get(end).filter(|_| digits.len() < 10) {
        if !token.key.is_empty() && token.key.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
            digits.extend(token.key.chars().filter(char::is_ascii_digit));
        } else {
            digits.push(char::from(b'0' + word(&token.key)? as u8));
        }
        end += 1;
        if token.ends() {
            break;
        }
    }
    let more = tokens.get(end).is_some_and(|t| {
        !tokens[end - 1].paused && (word(&t.key).is_some() || t.core.starts_with(|c: char| c.is_ascii_digit()))
    });
    if digits.len() != 10 || more {
        return None;
    }
    written(end - at, format!("({}) {}-{}", &digits[..3], &digits[3..6], &digits[6..]))
}

/// "영점 오 퍼센트", "삼점오 퍼센트"처럼 "점"을 붙여 적은 것. 단위가 있어야 한다. "오점"은 다른 낱말이다.
fn joined_decimal(tokens: &[Token], at: usize) -> Option<Written> {
    if is_beside(tokens, at) {
        return None;
    }
    let (whole, fraction) = tokens[at].core.split_once('점')?;
    let whole = if matches!(whole, "영" | "공") { 0 } else { sino(whole)? };
    let follows = |at: usize| tokens.get(at).filter(|_| tokens[at - 1].tail.is_empty());
    let (last, text) = if fraction.is_empty() { (at + 1, &*follows(at + 1)?.core) } else { (at, fraction) };
    let (fraction, rest) = spelled(text)?;
    let measured = |text| split_unit(text).filter(|(unit, _)| unit.divides());
    let ((unit, tail), len) = match measured(rest) {
        Some(found) => (found, last + 1 - at),
        None if rest.is_empty() => (measured(&follows(last + 1)?.core)?, last + 2 - at),
        None => return None,
    };
    written(len, format!("{whole}.{fraction}{}{tail}", unit.symbol()))
}

/// 붙여 적은 "이박삼일". 밤보다 날이 하루나 이틀 많을 때만 그렇게 읽는다.
fn stay(tokens: &[Token], at: usize) -> Option<Written> {
    let core = &*tokens[at].core;
    let (nights, days) = core.split_once('박')?;
    // "무박 이일"
    if nights == "무" && days.is_empty() {
        let next = tokens.get(at + 1).filter(|_| tokens[at].tail.is_empty())?;
        let (days, rest) = next.core.split_once('일')?;
        let days = sino(days).filter(|_| is_value_tail(rest))?;
        return written(2, format!("무박 {days}일{rest}"));
    }
    let nights = sino(nights)?;
    // 쉬면서 말해 "이박, 삼일로"로 적은 것
    if days.is_empty() && tokens[at].tail == "," {
        let (days, rest) = tokens.get(at + 1)?.core.split_once('일')?;
        let days = sino(days).filter(|&days| days == nights + 1 && is_value_tail(rest))?;
        return written(2, format!("{nights}박 {days}일{rest}"));
    }
    // "일박이일"의 앞에 있는 "일"은 날의 수가 아니라 밤의 수다.
    days.match_indices('일').find_map(|(end, _)| {
        let (days, rest) = (sino(&days[..end])?, &days[end + '일'.len_utf8()..]);
        let fits = (nights + 1..=nights + 2).contains(&days) && is_value_tail(rest);
        fits.then(|| written(1, format!("{nights}박 {days}일{rest}")))?
    })
}

/// "열두 번째". 열까지는 "세 번째"처럼 말한 대로 둔다.
fn order(tokens: &[Token], at: usize) -> Option<Written> {
    let (value, rest) = native(&tokens[at].core).filter(|(value, _)| *value > 10)?;
    let (rest, len) = match rest {
        "" => (&*tokens.get(at + 1).filter(|_| tokens[at].tail.is_empty())?.core, 2),
        rest => (rest, 1),
    };
    let tail = rest.strip_prefix("번째").filter(|tail| is_value_tail(tail) && !is_beside(tokens, at))?;
    written(len, format!("{value}번째{tail}"))
}

/// "삼 대 이로 이겼어요", "비율은 삼 대 칠이에요"
fn ratio(tokens: &[Token], at: usize) -> Option<Written> {
    #[rustfmt::skip]
    const ABOUT: [&str; 14] = [
        "이겼", "이긴", "이기", "졌", "졌어", "진", "지고", "비겼", "비긴", "비율", "스코어", "점수", "경쟁률", "확률",
    ];
    let [left, versus, right] = tokens.get(at..at + 3)? else { return None };
    if !versus.is("대") || !left.tail.is_empty() || !versus.tail.is_empty() || is_beside(tokens, at) {
        return None;
    }
    let left = sino(&left.core)?;
    let (value, rest) = leading(&right.core)?;
    let near = tokens[at + 3..].iter().take(2).any(|t| ABOUT.iter().any(|word| t.key.starts_with(word)));
    (near || left == value || nearby(tokens, at, 3, &ABOUT)).then(|| written(3, format!("{left} 대 {value}{rest}")))?
}

/// "삼 점 오 퍼센트"
fn decimal(tokens: &[Token], at: usize) -> Option<Written> {
    if let Some(found) = joined_decimal(tokens, at) {
        return Some(found);
    }
    tokens.get(at + 1).filter(|t| t.is("점") && t.tail.is_empty() && !is_beside(tokens, at))?;
    let whole = &*tokens[at].core;
    let whole = match whole {
        "영" | "공" => 0,
        _ => sino(whole).or_else(|| whole.parse().ok())?,
    };
    let last = tokens.get(at + 2)?;
    let (fraction, rest) = spelled(&last.core)?;
    let measured = |text| split_unit(text).filter(|(unit, _)| unit.divides());
    if let Some((unit, tail)) = measured(rest) {
        return written(3, format!("{whole}.{fraction}{}{tail}", unit.symbol()));
    }
    let next = tokens.get(at + 3).filter(|_| last.tail.is_empty());
    if rest.is_empty()
        && let Some((unit, tail)) = next.and_then(|t| measured(&t.core))
    {
        return written(4, format!("{whole}.{fraction}{}{tail}", unit.symbol()));
    }
    // 단위가 없으면 "구십 점 사이"처럼 점수를 말한 것일 수 있다.
    let versioned = nearby(tokens, at, 1, &["버전", "평점", "시력", "학점"]);
    (versioned && is_value_tail(rest)).then(|| written(3, format!("{whole}.{fraction}{rest}")))?
}

fn amount(tokens: &[Token], at: usize) -> Option<Written> {
    // "유월 십오 일"
    for (name, number) in [("유월", "6월"), ("시월", "10월")] {
        let Some(rest) = tokens[at].key.strip_prefix(name) else { continue };
        let next = tokens.get(at + 1).filter(|_| tokens[at].tail.is_empty());
        let day = next.is_some_and(|t| t.core.starts_with(|c: char| is_sino(c) || c.is_ascii_digit()))
            && measure(tokens, at + 1).is_some();
        let dated = day || next.is_some_and(|t| t.among(&["초", "말", "중순", "초에", "말에"]));
        if rest.is_empty() && dated || matches!(rest, "에" | "에는" | "부터" | "까지") {
            return written(1, number.to_owned() + rest);
        }
    }
    if let Some(text) = portion(tokens, at) {
        return Some(text);
    }
    // "12.5%"는 이미 적힌 표기다.
    if tokens[at].tail.starts_with('%') {
        return None;
    }
    let Some(found) = measure(tokens, at) else { return written(1, pair::first(tokens, at)?) };
    let text = found.written(tokens, at)?;
    if !found.is_written() && pair::is_half(tokens, at, &found) {
        return None;
    }
    let after = at + found.len;
    // 이어서 센 값 가운데 읽지 못한 것이 있으면 모두 말한 대로 둔다. "일 층 이 층 삼 층"
    let open = |at: usize| tokens[at - 1].tail.is_empty();
    let unread = |at: usize| {
        measure(tokens, at).is_some_and(|m| m.is_sino() && m.is_spaced() && m.written(tokens, at).is_none())
    };
    let ends_here = |start: usize| measure(tokens, start).is_some_and(|m| start + m.len == at);
    let next_unread = after < tokens.len() && open(after) && unread(after);
    let last_unread = at > 0 && open(at) && (at.saturating_sub(3)..at).any(|start| ends_here(start) && unread(start));
    if found.is_sino() && (next_unread || last_unread) {
        return None;
    }
    // "세 시 반", "한 시간 반"
    let half = tokens.get(after).filter(|_| open(after) && text.ends_with(['시', '간']));
    if let Some(rest) = half.and_then(|t| t.key.strip_prefix('반')).filter(|rest| is_value_tail(rest)) {
        return written(found.len + 1, format!("{text} 30분{rest}"));
    }
    (!found.is_short()).then(|| written(found.len, text))?
}

/// "삼 분의 일", "삼분의 일"
fn portion(tokens: &[Token], at: usize) -> Option<Written> {
    if is_beside(tokens, at) {
        return None;
    }
    let first = &tokens[at];
    let (below, len) = match first.core.strip_suffix("분의") {
        Some(number) => (sino(number)?, 1),
        None => (sino(&first.core).filter(|_| tokens.get(at + 1).is_some_and(|t| t.is("분의")))?, 2),
    };
    let last = tokens.get(at + len)?;
    let ends = last.core.char_indices().take_while(|(_, c)| is_sino(*c)).map(|(at, c)| at + c.len_utf8());
    let (above, rest) = ends.collect::<Vec<_>>().into_iter().rev().find_map(|end| {
        let (number, rest) = last.core.split_at(end);
        is_value_tail(rest).then_some((sino(number)?, rest))
    })?;
    // "이 분의 일은 제가 할게요"의 "이 분"은 사람이다.
    let person = below == 2 && len == 2 && !matches!(rest, "로" | "만" | "정도") && !rest.starts_with("쯤");
    (above < below && first.tail.is_empty() && !person)
        .then(|| written(len + 1, format!("{below}분의 {above}{rest}")))?
}

/// 비밀번호나 인증 번호처럼 한 자리씩 읽은 수.
fn code(tokens: &[Token], at: usize) -> Option<Written> {
    let core = &*tokens[at].core;
    let (digits, rest) = spelled(core)?;
    let spoken = core.starts_with(is_hangul);
    // 끊어 읽은 번호의 일부만 숫자로 적지 않는다.
    let digits_at = |i: usize| tokens.get(i).is_some_and(|t| t.core.chars().next().and_then(spoken_digit).is_some());
    if at > 0 && digits_at(at - 1) || tokens[at].tail.is_empty() && digits_at(at + 1) {
        return None;
    }
    let named = nearby(tokens, at, 4, &["번호", "비밀번호", "비번", "코드", "인증", "뒷자리", "내선", "핀"]);
    (digits.len() >= 4 && spoken && named && is_value_tail(rest)).then(|| written(1, digits + rest))?
}

/// 글자의 이름을 이어 읽은 약어. "에스에스엘"과 "SSL"
///
/// "아이티"는 나라이고 "이유"는 낱말이므로, 다른 말로 읽히지 않는 약어만 표에 둔다.
fn acronym(tokens: &[Token], at: usize) -> Option<Written> {
    #[rustfmt::skip]
    const KNOWN: [&str; 72] = [
        "SSL", "API", "URL", "USB", "CPU", "GPU", "NPU", "SNS", "PDF", "HTTPS", "HTTP", "HTML", "CSS", "SQL", "XSS", "SDK", "VPN",
        "DNS", "NFC", "LTE", "OTP", "GPS", "LED", "LCD", "OLED", "SSD", "HDD", "PPT", "OTT", "ATM", "KTX", "SRT", "SUV", "BMW", "MBTI",
        "ADHD", "VIP", "CEO", "CTO", "CFO", "KPI", "MOU", "CRM", "ERP", "DSR", "LTV", "IRP", "ISA", "ETF", "MRI", "DNA", "PCR",
        "CBC", "CRP", "BMI", "BPM", "NBA", "MIT", "KBS", "MBC", "SBS", "BTS", "UFO", "FAQ", "CCTV", "TV", "AI", "QR", "LA", "LG",
        "SK", "UN",
    ];
    let first = tokens[at].core.chars().next()?;
    if !"에비씨시디이지아제케엘엠엔오피큐알티유브더엑와".contains(first) {
        return None;
    }
    // "에이 피 아이"처럼 띄어 말한 글자는 다른 낱말일 수 있으므로 붙여 말한 것만 본다.
    let spoken = tokens[at].key.as_str();
    KNOWN.iter().find_map(|name| {
        let rest = read(spoken, name, name.len() > 2)?;
        let josa = rest.is_empty() || is_value_tail(rest) || split_josa(spoken).1 == rest;
        josa.then(|| written(1, name.to_string() + rest))?
    })
}

/// `name`의 글자를 차례로 읽고 남은 글. "시"는 "씨"와 같지만 짧은 말에서는 다른 낱말일 수 있어 `long`일 때만 읽는다.
fn read<'a>(spoken: &'a str, name: &str, long: bool) -> Option<&'a str> {
    let mut rest = spoken;
    for letter in name.chars() {
        let letter = letter.to_ascii_lowercase();
        let more: &[&str] = match letter {
            'c' if long => &["시"],
            'e' => &["이"],
            'o' => &["오"],
            'v' if name.ends_with("TV") => &["비"],
            _ => &[],
        };
        let names = LETTERS.iter().filter(|(_, value)| value.starts_with(letter)).map(|(name, _)| name);
        rest = names.chain(more).find_map(|name| rest.strip_prefix(name))?;
    }
    Some(rest)
}

fn english(tokens: &[Token], at: usize) -> Option<Written> {
    let token = &tokens[at];
    let key = token.key.as_str();
    if !token.core.is_ascii() || key.is_empty() {
        return None;
    }
    // "december twenty fifth"
    if is_month(key) && token.tail.is_empty() {
        let next = tokens.get(at + 1)?;
        let (day, len) = match ordinal(&next.key) {
            Some(day) if next.key.starts_with(|c: char| c.is_ascii_alphabetic()) => (day, 2),
            Some(_) => return None,
            None => {
                let tens = small_number(&next.key).filter(|n| matches!(n, 20 | 30) && next.tail.is_empty())?;
                (tens + ordinal(&tokens.get(at + 2)?.key).filter(|&n| n < 10)?, 3)
            }
        };
        let mut month = key.to_owned();
        month[..1].make_ascii_uppercase();
        return (day <= 31).then(|| written(len, format!("{month} {day}")))?;
    }
    // "seven thirty pm"
    if let Some(hour) = small_number(key).filter(|&hour| hour <= 12)
        && let Some([minute, clock]) = tokens.get(at + 1..at + 3)
        && let Some(minute) = small_number(&minute.key).filter(|minute| (10..60).contains(minute))
        && clock.among(&["am", "pm", "a.m", "p.m"])
    {
        return written(3, format!("{hour}:{minute} {}", clock.core));
    }
    let digits = key.bytes().all(|b| b.is_ascii_digit() || b == b',');
    let (value, len) = if digits { (key.replace(',', "").parse().ok()?, 1) } else { english_number(tokens, at)? };
    // "a hundred percent"는 정확한 수가 아니다.
    if key == "a" && len == 2 && !tokens.get(at + 2).is_some_and(|t| t.is("dollars")) {
        return None;
    }
    let next = tokens.get(at + len).filter(|_| tokens[at + len - 1].tail.is_empty());
    // "two point five percent"
    if next.is_some_and(|t| t.is("point") && t.tail.is_empty())
        && let Some(tenths) = tokens.get(at + len + 1).and_then(|t| small_number(&t.key)).filter(|&n| n < 10)
    {
        let percent = tokens.get(at + len + 2).is_some_and(|t| t.is("percent"));
        return if percent { written(len + 3, format!("{value}.{tenths}%")) } else { None };
    }
    let next_is = |keys: &[&str]| next.is_some_and(|t| t.among(keys));
    let count = if value >= 1_000_000 && value.is_multiple_of(100_000) {
        let millions = value as f64 / 1e6;
        if millions < 1e3 { format!("{millions} million") } else { format!("{} billion", millions / 1e3) }
    } else {
        commas(&value.to_string())
    };
    if next_is(&["dollars"]) && token.head.is_empty() {
        let cents = tokens.get(at + len + 1..at + len + 4).filter(|t| t[0].is("and") && t[2].is("cents"));
        let cents = cents.and_then(|t| t[1].key.parse().ok().or_else(|| small_number(&t[1].key))).filter(|&c| c < 100);
        return match cents {
            Some(cents) => written(len + 4, format!("${count}.{cents:02}")),
            None => written(len + 1, format!("${count}")),
        };
    }
    if next_is(&["percent"]) {
        return written(len + 1, format!("{value}%"));
    }
    if digits {
        return None;
    }
    if next_is(&["am", "pm", "a.m", "p.m"]) && value <= 12 {
        return written(len, value.to_string());
    }
    // 낱말 하나로 읽은 수는 말한 대로 둔다.
    let year = (1900..2100).contains(&value) && len >= 2 && !tokens[at + 1].among(&["hundred", "thousand"]);
    (len >= 2).then(|| written(len, if year { value.to_string() } else { count }))?
}

const PROVIDERS: [(&str, &str); 12] = [
    ("지메일", "gmail"),
    ("네이버", "naver"),
    ("한메일", "hanmail"),
    ("다음", "daum"),
    ("카카오", "kakao"),
    ("구글", "google"),
    ("아이클라우드", "icloud"),
    ("아웃룩", "outlook"),
    ("핫메일", "hotmail"),
    ("야후", "yahoo"),
    ("유튜브", "youtube"),
    ("깃허브", "github"),
];
/// 앞에서부터 이만큼은 이메일을 제공하는 곳이다.
const MAIL_PROVIDERS: usize = 10;
const ENDINGS: [(&str, &str); 10] = [
    ("컴", "com"),
    ("넷", "net"),
    ("케이알", "kr"),
    ("오알지", "org"),
    ("오알", "or"),
    ("씨오", "co"),
    ("에이씨", "ac"),
    ("아이오", "io"),
    ("에이아이", "ai"),
    ("지오", "go"),
];
const DOMAINS: [&str; 14] = ["com", "net", "org", "kr", "io", "ai", "edu", "gov", "co", "ac", "or", "go", "dev", "app"];
#[rustfmt::skip]
const LETTERS: [(&str, &str); 26] = [
    ("에이", "a"), ("비", "b"), ("씨", "c"), ("디", "d"), ("에프", "f"), ("지", "g"), ("에이치", "h"), ("아이", "i"),
    ("제이", "j"), ("케이", "k"), ("엘", "l"), ("엠", "m"), ("엔", "n"), ("피", "p"), ("큐", "q"), ("알", "r"),
    ("에스", "s"), ("티", "t"), ("유", "u"), ("브이", "v"), ("더블유", "w"), ("엑스", "x"), ("와이", "y"), ("제트", "z"),
    ("언더바", "_"), ("하이픈", "-"),
];

fn lookup<'a>(list: &[(&str, &'a str)], key: &str) -> Option<&'a str> {
    list.iter().find(|(name, _)| *name == key).map(|(_, value)| *value)
}

/// "점 컴", "dot com"처럼 이어지는 주소의 끝. 결과는 주소의 끝과 차지하는 토큰의 수, 뒤에 붙은 조사.
fn domain_end(tokens: &[Token], mut at: usize) -> Option<(String, usize, String)> {
    let start = at;
    let mut out = String::new();
    while let Some(ending) =
        tokens.get(at + 1).filter(|_| tokens[at].among(&["점", "쩜", "닷", "dot"]) && !tokens[at].paused)
    {
        let known = ENDINGS.iter().filter(|(name, _)| ending.key.starts_with(name)).max_by_key(|(name, _)| name.len());
        let latin = ending.key.bytes().take_while(u8::is_ascii_alphabetic).count();
        let (domain, rest) = match known {
            Some((name, domain)) => (*domain, &ending.key[name.len()..]),
            None => (&ending.key[..latin], &ending.key[latin..]),
        };
        // "점 넷이"의 "넷"은 수다.
        let counted = domain == "net" && rest == "이";
        if !DOMAINS.contains(&domain) || !is_value_tail(rest) || counted {
            return None;
        }
        out = out + "." + domain;
        at += 2;
        if !rest.is_empty() || ending.paused {
            return Some((out, at - start, rest.to_owned()));
        }
    }
    (at > start).then(|| (out, at - start, String::new()))
}

/// 말로 읽은 이메일과 웹 주소.
fn address(tokens: &[Token], at: usize) -> Option<Written> {
    let token = &tokens[at];
    let sign = token.is("골뱅이") || token.is("at");
    if sign && at > 0 && token.tail.is_empty() {
        let host = tokens.get(at + 1).filter(|t| t.tail.is_empty())?;
        let known = lookup(&PROVIDERS, &host.key).or_else(|| latin(&host.key).then_some(host.key.as_str()))?;
        let (ending, len, rest) = domain_end(tokens, at + 2)?;
        let provider = lookup_name(known);
        // "look at google dot com"은 웹 주소를 말한 것이다.
        if token.is("at")
            && !(provider && known != "google" || nearby(tokens, at, 8, &["email", "e-mail", "이메일", "메일"]))
        {
            return None;
        }
        let (name, back) = mailbox(tokens, at)?;
        return Some(Written { len: len + 2, back, text: format!("{}@{known}{ending}{rest}", name.to_lowercase()) });
    }
    // 사용자 이름을 읽지 못한 이메일은 주소도 말한 대로 둔다.
    let mailed = at > 0
        && (tokens[at - 1].is("골뱅이")
            || tokens[at - 1].is("at")
                && !token.is("google")
                && (lookup_name(&token.key) || nearby(tokens, at, 8, &["email", "e-mail", "이메일", "메일"])));
    if mailed || !token.tail.is_empty() || token.among(&["the", "a", "an", "this", "점", "dot"]) {
        return None;
    }
    let known = lookup(&PROVIDERS, &token.key).or_else(|| latin(&token.key).then_some(token.key.as_str()))?;
    // 이메일의 앞부분이면 "골뱅이"에서 함께 고친다.
    let (ending, len, rest) = domain_end(tokens, at + 1)?;
    // "dot com bubble"
    let joined = tokens.get(at + len + 1).is_some_and(|t| t.among(&["bubble", "boom", "era", "crash"]));
    (!joined).then(|| written(len + 1, format!("{known}{ending}{rest}")))?
}

fn lookup_name(key: &str) -> bool {
    PROVIDERS.iter().take(MAIL_PROVIDERS).any(|(_, name)| *name == key)
}

fn latin(key: &str) -> bool {
    key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && key.bytes().any(|b| b.is_ascii_alphabetic())
}

/// `end` 앞에 있는 이메일의 사용자 이름과 차지하는 토큰의 수. 하나로 읽히지 않으면 `None`.
fn mailbox(tokens: &[Token], end: usize) -> Option<(String, usize)> {
    let (mut name, mut start) = (String::new(), end);
    while start > 0 && tokens[start - 1].tail.is_empty() {
        let token = &tokens[start - 1];
        let key = token.key.as_str();
        let joins = |key: &str| match key {
            "dot" | "점" | "쩜" => Some("."),
            "underscore" | "언더스코어" => Some("_"),
            "dash" | "hyphen" => Some("-"),
            _ => None,
        };
        // 영어 낱말은 사이에 "dot"이 있을 때만 이어진 이름이다.
        // "minsu 공사 골뱅이"의 "공사"는 이름에 붙은 숫자다.
        let numbered = |name: &str| tokens[end].is("골뱅이") && name.starts_with(|c: char| c.is_ascii_digit());
        let after_joint = name.is_empty() || name.starts_with(['.', '_', '-']);
        let part = if let Some(joint) = joins(key).filter(|_| !name.is_empty()) {
            joint.to_owned()
        } else if let Some(letter) = lookup(&LETTERS, key) {
            letter.to_owned()
        } else if latin(key) && (after_joint || numbered(&name))
            || key.bytes().all(|b| b.is_ascii_digit()) && !key.is_empty()
        {
            key.to_owned()
        } else if key.chars().all(|c| spoken_digit(c).is_some()) && key.chars().count() >= 2 {
            key.chars().filter_map(spoken_digit).map(|n| n.to_string()).collect()
        } else if matches!(key, "이" | "오" | "일" | "삼" | "사" | "육" | "칠" | "팔" | "구" | "공") {
            // "이"는 e일 수도 있고 2일 수도 있다. 틀린 주소를 만들지 않는다.
            return None;
        } else {
            break;
        };
        name.insert_str(0, &part);
        start -= 1;
    }
    let spelled = !tokens[start..end]
        .iter()
        .any(|t| t.among(&["me", "us", "him", "her", "them", "it", "is", "look", "email", "mail"]));
    // "s park, no dot, eighty eight at"처럼 끊어 읽은 이름은 앞부분을 놓친 것일 수 있다.
    let whole = name.contains(|c: char| c.is_ascii_alphabetic()) && !name.starts_with(['.', '_', '-']);
    // "홍길동 골뱅이"의 앞부분처럼 읽지 못한 말이 바로 앞에 있으면 이름의 일부일 수 있다.
    let cut_off = start > 0
        && tokens[start - 1].tail.is_empty()
        && tokens[start - 1].key.chars().all(is_sino)
        && !tokens[start - 1].key.is_empty();
    (spelled && whole && !cut_off).then_some((name, end - start))
}

/// 물음 뒤에 덧붙여 확인하는 말. "today, just to confirm?"
const CONFIRMS: [&[&str]; 6] = [
    &["just", "to", "confirm"],
    &["just", "to", "be", "sure"],
    &["just", "to", "check"],
    &["just", "checking"],
    &["just", "curious"],
    &["just", "wondering"],
];
#[rustfmt::skip]
const ASKING: [&str; 16] = [
    "what", "what's", "when", "when's", "where", "where's", "who", "who's", "how", "how's", "why", "which", "is", "are",
    "do", "does",
];

fn commas_and_questions(doc: &mut Doc) {
    for at in 1..doc.tokens.len() {
        let previous = &doc.tokens[at - 1];
        if !previous.has_comma() || !doc.tokens[at].among(&["because", "just"]) {
            continue;
        }
        let start = doc.sentence_start(at);
        // "He didn't go, because"의 쉼표가 없으면 다른 까닭으로 갔다는 뜻이 된다.
        if doc.tokens[at].is("because") {
            let denied =
                doc.tokens[start..at].iter().any(|t| t.key.ends_with("n't") || t.among(&["not", "never", "no"]));
            if !denied {
                doc.tokens[at - 1].set_tail("", KIND);
            }
            continue;
        }
        let end = doc.sentence_end(at);
        let confirms = CONFIRMS
            .iter()
            .any(|words| words.len() == end - at && doc.tokens[at..end].iter().zip(*words).all(|(t, w)| t.is(w)));
        if confirms && doc.tokens[end - 1].asks() && doc.tokens[start].among(&ASKING) {
            doc.tokens[at - 1].set_tail("?", KIND);
            doc.tokens[at].capitalize(KIND);
            doc.tokens[end - 1].set_tail(".", KIND);
        }
    }
}

/// 말끝만으로 묻는 말인 문장의 마침표를 물음표로 적는다. "될까요.", "주시겠습니까.", "되나요."
///
/// 음성 모델이 묻는 말의 끝에 마침표를 적는 때가 있다. "있어", "올래"처럼 억양으로 묻는 말은 글만 보고 알 수 없어 그대로 둔다.
fn questions(doc: &mut Doc) {
    for token in doc.tokens.iter_mut().filter(|token| token.tail == ".") {
        if is_question_end(&token.key) {
            token.set_tail("?", KIND);
        }
    }
}

/// 묻는 말에만 쓰는 말끝인지 여부.
fn is_question_end(key: &str) -> bool {
    let last = |tail: &str| {
        let c = key.strip_suffix(tail)?.chars().last().filter(|c| is_hangul(*c))?;
        Some((c as u32 - '가' as u32) % 28)
    };
    // "뭐랄까요"는 머뭇거리는 말이고, "많으니까요"는 까닭이다.
    last("까요") == Some(8) && !key.ends_with("뭐랄까요")
        || last("니까") == Some(17)
        // "있나요", "만났나요". "열이 나요"와 "만나요"는 묻는 말이 아니고 "하나요"는 개수일 수 있다.
        || matches!(last("나요"), Some(18 | 20))
        || ["되나요", "건가요", "인가요", "던가요", "주시겠어요", "실래요"].iter().any(|end| key.ends_with(end))
}

/// 영어 문장의 첫 글자와 "I"를 대문자로 적는다.
fn capitals(doc: &mut Doc) {
    // 한국어 문장에 섞인 영어 낱말은 문장의 처음이어도 말한 대로 둔다.
    let english = |tokens: &[Token]| tokens.iter().all(|t| t.core.is_ascii() || t.core.contains('’'));
    let mut at = 0;
    while at < doc.tokens.len() {
        let end = doc.sentence_end(at);
        if english(&doc.tokens[at..end]) {
            doc.tokens[at].capitalize(KIND);
            for token in &mut doc.tokens[at..end] {
                if matches!(&*token.core, "i" | "i'm" | "i'll" | "i've" | "i'd" | "i’m" | "i’ll" | "i’ve" | "i’d")
                {
                    token.capitalize(KIND);
                }
            }
        }
        at = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_known_by_its_ending() {
        for key in [
            "될까요",
            "있을까요",
            "가능하실까요",
            "합니까",
            "주시겠습니까",
            "바쁩니까",
            "있나요",
            "없나요",
            "만났나요",
            "되나요",
            "건가요",
            "주시겠어요",
            "하실래요",
        ] {
            assert!(is_question_end(key), "{key}");
        }
        for key in [
            "나요",
            "만나요",
            "끝나요",
            "하나요",
            "일어나요",
            "가요",
            "나가요",
            "전문가요",
            "뭐랄까요",
            "많으니까",
            "추우니까",
            "따로니까",
            "수요일이라니까",
            "니까요",
            "아까",
            "피곤하시겠어요",
            "갈래요",
            "이래요",
            "까요",
            "맞죠",
            "있어요",
        ] {
            assert!(!is_question_end(key), "{key}");
        }
    }
}
