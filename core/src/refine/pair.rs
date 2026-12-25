//! "두 개에서 세 개", "십 분이나 이십 분", "이 번, 삼 번"처럼 두 수를 이어 한 덩이로 말한 것. 둘을 모두 숫자로 적거나 모두 말한 대로
//! 둔다. 따로 보면 "두 개에서 3개"처럼 반만 바뀐다.

use super::{
    doc::Token,
    range::{has_owner, number_word},
    value::{Measure, measure, sino, unit_name},
};

/// 앞의 수에 붙어 뒤의 수로 이어 주는 말. 긴 것이 앞에 있다.
const LINKS: [&str; 5] = ["에서부터", "에서", "부터", "이나", "나"];

/// 앞뒤와 띄어 두 수를 이어 주는 말.
const BETWEEN: [&str; 4] = ["내지", "또는", "혹은", "아니면"];

/// 두 수 가운데 하나.
struct Side {
    /// 어림수처럼 값이 하나가 아니면 `None`.
    value: Option<u64>,
    /// 단위를 말하지 않았으면 `None`.
    unit: Option<&'static str>,
}

/// 바로 뒤에 이어 말했는지 여부.
fn follows(tokens: &[Token], at: usize) -> bool {
    at > 0 && tokens.get(at).is_some_and(|t| t.head.is_empty()) && tokens[at - 1].tail.is_empty()
}

/// `at`의 바로 앞에서 끝나는, 한글로 남은 수와 그것을 잇는 말. 앞에서부터 고치므로 숫자로 적을 수였으면 이미 숫자다.
///
/// 쉼표로 이었으면 잇는 말이 ","이고, 그냥 이어 말했으면 비어 있다.
fn before(tokens: &[Token], at: usize) -> Option<(Side, &'static str)> {
    let mut last = at.checked_sub(1).filter(|_| tokens[at].head.is_empty())?;
    let core = &*tokens[last].core;
    let (text, link) = if tokens[last].tail == "," {
        (core, ",")
    } else if !follows(tokens, at) {
        return None;
    } else if let Some(word) = BETWEEN.iter().find(|word| core == **word) {
        last = last.checked_sub(1).filter(|_| follows(tokens, last))?;
        (&*tokens[last].core, *word)
    } else {
        // "이나 삼 분"의 "이나"는 "이"와 "나"다.
        let linked = LINKS.iter().find_map(|link| {
            let text = core.strip_suffix(link).filter(|text| !text.is_empty())?;
            Some((text, *link))
        });
        linked.unwrap_or((core, ""))
    };
    // "이 일 내지 십 일"의 "일"은 수가 아니라 단위다.
    let day = text == "일" && follows(tokens, last) && number_word(&tokens[last - 1].core).is_some();
    if let Some(value) = number_word(text).filter(|_| !day) {
        // "그 일에서 삼십 분 썼어"의 "일"은 하는 일이다. 잇는 말이 없으면 한 수를 띄어 말한 것이다.
        let number = !matches!(link, "" | ",") && (text != "일" || !has_owner(tokens, last));
        return number.then_some((Side { value, unit: None }, link));
    }
    let (number, unit) = unit_name(text)?;
    if !number.is_empty() {
        return Some((Side { value: number_word(number)?, unit: Some(unit) }, link));
    }
    let at = last.checked_sub(1).filter(|_| follows(tokens, last))?;
    let value = number_word(&tokens[at].core)?;
    // "이 만 원"처럼 띄어 적은 수는 마지막 토큰만으로 값을 알 수 없다.
    let spaced = follows(tokens, at) && number_word(&tokens[at - 1].core).is_some();
    Some((Side { value: value.filter(|_| !spaced), unit: Some(unit) }, link))
}

/// 이어 주는 말 `link`의 뒤에 온 수가 앞의 수와 한 덩이인지 여부. "십 일부터 삼 일 동안"의 "삼 일"은 끝이 아니라 길이다.
fn ends(link: &str, rest: &str) -> bool {
    !link.ends_with("부터") || rest.starts_with("까지")
}

/// 앞의 수 `low`와 뒤의 수 `high`가 `link`로 이어진 한 덩이인지 여부. 쉼표로 늘어놓은 것이 아니면, 앞의 수가 더 클 때는 "다섯 개에서 두 개
/// 빼"처럼 따로 말한 것이다.
fn joins(link: &str, low: Option<u64>, high: Option<u64>) -> bool {
    low.zip(high).is_none_or(|(low, high)| low < high || link == "," && low != high)
}

/// `at`의 값 `found`가 두 수 가운데 하나이고, 다른 하나를 숫자로 적지 않는지 여부.
pub fn is_half(tokens: &[Token], at: usize, found: &Measure) -> bool {
    let after = before(tokens, at).is_some_and(|(side, link)| {
        joins(link, side.value, Some(found.value()))
            && (!link.is_empty() || found.is_native())
            && side.unit.is_none_or(|unit| unit == found.name())
            && ends(link, found.rest())
    });
    after || is_open(tokens, at, found)
}

/// `at`의 값 `found`에 이어진 뒤의 수 가운데 숫자로 적지 않는 것이 있는지 여부.
fn is_open(tokens: &[Token], at: usize, found: &Measure) -> bool {
    next(tokens, at, found).is_some_and(|(side, link, written)| {
        !written && joins(link, Some(found.value()), side.value) && side.unit == Some(found.name())
    })
}

/// `at`의 값에 이어진 뒤의 수와, 그것을 잇는 말과, 그것을 숫자로 적는지 여부.
fn next(tokens: &[Token], at: usize, found: &Measure) -> Option<(Side, &'static str, bool)> {
    let mut next = at + found.len;
    let comma = tokens[next - 1].tail == "," && tokens.get(next).is_some_and(|t| t.head.is_empty());
    if !comma && !follows(tokens, next) {
        return None;
    }
    let link = match LINKS.iter().find(|link| found.rest() == **link) {
        _ if comma => found.rest().is_empty().then_some(",")?,
        Some(link) => *link,
        None if !found.rest().is_empty() => return None,
        None => match BETWEEN.iter().find(|word| tokens[next].core == **word) {
            Some(word) => {
                next += 1;
                follows(tokens, next).then_some(*word)?
            }
            // "십 점 만점에"의 "만점"은 이어서 센 수가 아니다.
            None => found.is_native().then_some("")?,
        },
    };
    if let Some(other) = measure(tokens, next) {
        let written = other.written(tokens, next).is_some() && !other.is_short() && !is_open(tokens, next, &other);
        let side = Side { value: Some(other.value()), unit: Some(other.name()) };
        return ends(link, other.rest()).then_some((side, link, written));
    }
    // "네다섯 개"처럼 숫자로 적지 않는 수
    let core = &*tokens[next].core;
    let (value, unit) = match number_word(core) {
        Some(value) => (value, unit_name(&tokens.get(next + 1).filter(|_| follows(tokens, next + 1))?.core)?.1),
        None => {
            let (number, unit) = unit_name(core)?;
            (number_word(number)?, unit)
        }
    };
    Some((Side { value, unit: Some(unit) }, link, false))
}

/// "십에서 십오 분"의 "십에서"처럼 단위 없이 말한 앞의 수를 숫자로 적은 것. 뒤의 수를 숫자로 적을 때만 적는다.
pub fn first(tokens: &[Token], at: usize) -> Option<String> {
    let core = &*tokens[at].core;
    let link = LINKS.iter().find(|link| core.ends_with(**link));
    let number = link.map_or(core, |link| &core[..core.len() - link.len()]);
    let next = match link {
        Some(_) => at + 1,
        None => at + 1 + usize::from(tokens.get(at + 1).is_some_and(|t| BETWEEN.iter().any(|word| t.core == *word))),
    };
    if link.is_none() && next == at + 1 || !(at + 1..=next).all(|i| follows(tokens, i)) {
        return None;
    }
    let value = sino(number)?;
    // "일에서"는 하는 일일 수 있고, "이나"는 다른 낱말일 수 있다.
    if matches!(number, "일" | "이") || link == Some(&"나") && value < 10 {
        return None;
    }
    let other = measure(tokens, next)?;
    // "삼에서 사십 분"은 삼십 분부터일 수 있고, "오에서 십만 원"은 오만 원부터다.
    let shared = value < 10 && other.value() > 10 && other.value().is_multiple_of(10);
    let fits = value < other.value() && other.value() < 1000 && !shared && !other.is_native();
    let written = other.written(tokens, next).is_some() && ends(link.map_or("", |link| link), other.rest());
    (fits && written).then(|| format!("{value}{}", link.map_or("", |link| link)))
}
