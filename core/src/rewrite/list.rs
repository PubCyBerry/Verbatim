//! 번호나 글머리표로 적은 목록에서 한 줄을 뺀다.

use std::ops::Range;

use super::change::{Change, Part};
use crate::refine::{value::native, words::is_josas};

const BULLETS: [char; 5] = ['-', '*', '•', '\u{b7}', '◦'];

/// 목록의 한 줄.
struct Item<'a> {
    /// 표지 앞의 공백.
    indent: &'a str,
    /// 번호. 글머리표면 `None`이다.
    number: Option<u64>,
    /// 번호 뒤의 글자나 글머리표.
    mark: char,
    /// 표지 뒤의 글이 줄에서 시작하는 자리.
    body: usize,
}

impl Item<'_> {
    /// 같은 목록에 있는 줄인지 여부.
    fn is_beside(&self, other: &Item) -> bool {
        self.indent == other.indent && self.mark == other.mark && self.number.is_some() == other.number.is_some()
    }
}

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

fn item(line: &str) -> Option<Item<'_>> {
    let indent = indent(line);
    let rest = &line[indent.len()..];
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    // "01"은 당긴 번호를 적는 방법을 알 수 없다.
    let read = |digits: &str| digits.parse::<u32>().ok().filter(|number| number.to_string() == digits);
    let number = if digits > 0 { Some(read(&rest[..digits])?.into()) } else { None };
    let mark = rest[digits..].chars().next()?;
    let fits = if number.is_some() { matches!(mark, '.' | ')') } else { BULLETS.contains(&mark) };
    let after = &rest[digits + mark.len_utf8()..];
    let body = line.len() - after.trim_start().len();
    (fits && after.starts_with([' ', '\t'])).then_some(Item { indent, number, mark, body })
}

/// 번호를 매긴 목록이 있는지 여부.
pub fn is_numbered(text: &str) -> bool {
    text.lines().any(|line| item(line).is_some_and(|item| item.number.is_some()))
}

/// "2번", "두 번째", "마지막 줄"처럼 차례로 가리킨 항목의 글. 목록이 하나이고 번호가 1부터 이어질 때만 안다.
pub fn pointed<'a>(target: &'a str, what: &str) -> Option<&'a str> {
    let what = [" 항목", " 줄", " 거", " 것"].iter().find_map(|end| what.strip_suffix(end)).unwrap_or(what);
    let items: Vec<_> = target.lines().filter_map(|line| Some((item(line)?, line))).collect();
    let (first, _) = items.first()?;
    let whole = |(at, (item, _)): (usize, &(Item, &str))| {
        item.is_beside(first) && item.number.is_none_or(|number| number == at as u64 + 1)
    };
    if !items.iter().enumerate().all(whole) {
        return None;
    }
    let count = |text: &str| {
        let spoken = || native(text).filter(|(_, rest)| rest.is_empty()).map(|(count, _)| count as usize);
        if text == "첫" { Some(1) } else { text.parse().ok().or_else(spoken) }
    };
    let order = if what == "마지막" {
        // 목록 뒤에 다른 글이 있으면 "마지막 줄"은 그 글일 수 있다.
        target.trim_end().lines().last().and_then(item)?;
        items.len()
    } else if let Some(number) = what.strip_suffix("번째") {
        count(number.trim_end())?
    } else {
        first.number?;
        what.strip_suffix('번')?.parse().ok()?
    };
    let (item, line) = items.get(order.checked_sub(1)?)?;
    Some(line[item.body..].trim_end())
}

/// `place`가 목록에서 한 줄의 전부인지 여부. 조사와 문장 부호가 뒤에 있어도 된다.
pub fn is_whole(target: &str, place: &Range<usize>) -> bool {
    let line = line(target, place);
    let starts = item(&target[line.clone()]).is_some_and(|item| line.start + item.body == place.start);
    let tail = target[place.end..line.end].trim_end_matches(|c: char| !c.is_alphanumeric());
    starts && (tail.is_empty() || is_josas(tail))
}

/// `place`가 있는 줄. 줄을 바꾸는 글자는 넣지 않는다.
fn line(target: &str, place: &Range<usize>) -> Range<usize> {
    let start = target[..place.start].rfind('\n').map_or(0, |at| at + 1);
    start..target[place.end..].find('\n').map_or(target.len(), |at| place.end + at)
}

/// `place`가 있는 줄을 빼고 뒤의 번호를 당긴 글. 그 줄에 딸린 글이 있으면 어디까지 뺄지 알 수 없으므로 `None`이다.
pub fn without(target: &str, place: &Range<usize>) -> Option<Change> {
    let gone = line(target, place);
    let first = item(&target[gone.clone()])?;
    // 뒤의 줄에서 바꿀 번호의 자리와 새 번호.
    let mut moved: Vec<(Range<usize>, String)> = Vec::new();
    let (mut at, mut beside, mut plain) = (gone.end, false, false);
    while at < target.len() {
        let start = at + 1;
        at = target[start..].find('\n').map_or(target.len(), |len| start + len);
        let text = &target[start..at];
        if text.trim().is_empty() {
            continue;
        }
        if indent(text).len() > first.indent.len() {
            if !beside {
                return None;
            }
            continue;
        }
        let Some(next) = item(text).filter(|next| next.is_beside(&first)) else {
            plain = true;
            continue;
        };
        if let (Some(old), Some(number)) = (first.number, next.number) {
            if number != old + 1 + moved.len() as u64 {
                break;
            }
            let from = start + next.indent.len();
            moved.push((from..from + number.to_string().len(), (number - 1).to_string()));
        }
        // 다음 항목과의 사이에 있는 글은 뺄 항목의 설명이다.
        if plain && !beside {
            return None;
        }
        beside = true;
    }
    let (before, after) = (&target[..gone.start], &target[gone.end..]);
    let blank = &after[..after.len() - after.trim_start().len()];
    let (start, end) = if blank.len() == after.len() {
        (before.trim_end().len(), gone.end)
    } else if before.trim_end_matches([' ', '\t', '\r']).is_empty() || before.ends_with("\n\n") {
        // 항목 사이에 빈 줄이 있으면 하나만 남긴다.
        (gone.start, gone.end + blank.rfind('\n').map_or(0, |at| at + 1))
    } else {
        (gone.start, gone.end + 1)
    };
    let mut change = Change { text: target[..start].to_owned(), parts: Vec::new() };
    change.parts.push(Part { was: target[start..end].to_owned(), now: start..start });
    let mut at = end;
    for (old, new) in moved {
        change.text += &target[at..old.start];
        let begin = change.text.len();
        change.text += &new;
        change.parts.push(Part { was: target[old.clone()].to_owned(), now: begin..change.text.len() });
        at = old.end;
    }
    change.text += &target[at..];
    Some(change)
}
