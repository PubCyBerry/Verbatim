//! 읽은 지시대로 글을 바꾼다.

use std::ops::Range;

use super::{
    find::{Tail, find, written},
    list,
    read::Instruction,
};
use crate::refine::{
    value::{Rank, values},
    words::{fit_josa, is_josas, may_end_clause, split_josa},
};

/// 앞뒤의 말을 잇는 조사. "하고"는 "공부하고"처럼 어미일 수 있어 넣지 않는다.
pub const LINKS: [&str; 4] = ["랑", "이랑", "와", "과"];

/// 고친 글과 바뀐 곳.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub text: String,
    /// 앞에서부터 순서대로 있고 겹치지 않는다.
    pub parts: Vec<Part>,
}

/// 바뀐 곳 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// 바뀌기 전의 말.
    pub was: String,
    /// 고친 글에서의 자리(UTF-8 바이트). 뺀 말이면 비어 있다.
    pub now: Range<usize>,
}

/// `target`을 고친다. 찾는 말이 없거나 고쳐도 같은 글이면 `None`이다. 되돌리기는 글만 보고는 할 수 없으므로 `None`이다.
pub fn apply(target: &str, instruction: &Instruction) -> Option<Change> {
    let change = match instruction {
        Instruction::Replace { from, to } => replace(target, from, to),
        Instruction::Remove(what) => remove(target, what),
        Instruction::Each(all) => each(target, all)?,
        Instruction::Clear => Change { text: String::new(), parts: vec![Part { was: target.to_owned(), now: 0..0 }] },
        Instruction::Undo => return None,
    };
    (!change.parts.is_empty() && change.text != target).then_some(change)
}

/// 차례로 바꾼다. 앞에서 바뀐 곳의 자리는 뒤에서 바꾼 만큼 밀린다.
fn each(target: &str, all: &[Instruction]) -> Option<Change> {
    let mut change = Change { text: target.to_owned(), parts: Vec::new() };
    for one in all {
        let next = apply(&change.text, one)?;
        for part in &mut change.parts {
            for new in &next.parts {
                if new.now.start <= part.now.start {
                    let moved = |at: usize| at + new.now.len() - new.was.len();
                    part.now = moved(part.now.start)..moved(part.now.end);
                }
            }
        }
        change.text = next.text;
        change.parts.extend(next.parts);
        change.parts.sort_by_key(|part| part.now.start);
    }
    Some(change)
}

fn replace(target: &str, from: &str, to: &str) -> Change {
    let mut change = Change::default();
    let mut at = 0;
    for place in find(target, from, Tail::Any) {
        let to = &written(to, from, &target[place.clone()]);
        let Range { start, end } = narrowed(target, place, to);
        change.text += &target[at..start];
        let rest = &target[end..];
        let tail = &rest[..rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())];
        let calls = matches!(tail, "아" | "야") && !rest[tail.len()..].starts_with(' ');
        let fitted = if calls { Some(called(to, tail)) } else { fit_josa(to, tail) }.filter(|fitted| fitted != tail);
        at = end + fitted.as_ref().map_or(0, |_| tail.len());
        let begin = change.text.len();
        change.text += to;
        change.text += fitted.as_deref().unwrap_or_default();
        change.parts.push(Part { was: target[start..at].to_owned(), now: begin..change.text.len() });
    }
    change.text += &target[at..];
    change
}

/// 사람을 부르는 조사 `tail`을 `name`에 맞춘 것. "민지야", "수진아"
fn called(name: &str, tail: &str) -> String {
    match fit_josa(name, "을").as_deref() {
        Some("을") => "아".to_owned(),
        Some(_) => "야".to_owned(),
        None => tail.to_owned(),
    }
}

/// 찾은 자리 `place`에서 `to`로 바꿀 부분. 둘 다 때나 수를 말했으면 종류가 같은 값만 바꾼다.
///
/// "내일 오후 3시"를 "4시"로 바꾸면 "내일 오후"는 남아야 한다.
fn narrowed(target: &str, place: Range<usize>, to: &str) -> Range<usize> {
    let new = values(to);
    let whole = new.first().is_some_and(|(_, first)| first.start == 0)
        && new.last().is_some_and(|(_, last)| last.end == to.len())
        && new.windows(2).all(|pair| to[pair[0].1.end..pair[1].1.start].trim().is_empty());
    if !whole {
        return place;
    }
    let old = values(&target[place.clone()]);
    let same = |rank| old.iter().filter(|(other, _)| *other == rank).count();
    let mut found = old.iter().filter(|(rank, _)| new.iter().any(|(other, _)| other == rank));
    let Some((_, first)) = found.next() else { return place };
    let mut last = found.next_back().map_or(first, |(_, last)| last);
    // "두 시 반"을 "세 시"로 바꾸면 "반"도 없어진다.
    if new.iter().any(|(rank, _)| *rank == Rank::Hour)
        && let Some((_, minute)) = old.iter().find(|(rank, value)| *rank == Rank::Minute && value.start >= last.end)
    {
        last = minute;
    }
    // 같은 종류가 둘이면 어느 것인지 알 수 없다.
    if new.iter().any(|(rank, _)| same(*rank) > 1) {
        return place;
    }
    // "두 시간 반"
    let half = target[place.start + last.end..place.end].trim() == "반";
    place.start + first.start..if half { place.end } else { place.start + last.end }
}

/// "박민재, 이서연, 최도윤입니다"에서 `place`에 있는 끝의 이름을 빼는 방법. 뺄 범위가 시작하는 자리와, 앞의 이름에 맞춘 뒷말이다.
///
/// 앞에 이름 둘이 쉼표로 이어져 있지 않으면 `None`이다. "지금, 회의가"의 "지금"처럼 하나만으로는 이름인지 알 수 없다.
/// "월요일과 수요일에"처럼 종류가 같은 값이면 하나만 이어져 있어도 안다. "민수랑 밥 먹자"의 "민수"와 "밥"은 이은 것이 아니다.
pub fn last_of_list(target: &str, place: &Range<usize>, tail: &str) -> Option<(usize, String)> {
    let fitted = |name: &str| fit_josa(name, tail).unwrap_or_else(|| tail.to_owned());
    let head = target[..place.start].trim_end_matches(' ');
    let stem = head.strip_suffix(',').unwrap_or_else(|| {
        let word = head.rsplit(char::is_whitespace).next().unwrap_or_default();
        let (stem, josa) = split_josa(word);
        &head[..head.len() - if LINKS.contains(&josa) { word.len() - stem.len() } else { 0 }]
    });
    if stem.len() < head.len()
        && let Some((rank, value)) = values(stem).pop()
        && value.end == stem.len()
        && matches!(&values(&target[place.clone()])[..], [(other, whole)] if *other == rank && whole.len() == place.len())
    {
        return Some((stem.len(), fitted(&stem[value])));
    }
    let before = target[..place.start].trim_end().strip_suffix(',')?;
    let name = before.rsplit(|c: char| c.is_whitespace() || c == ',').next().filter(|name| !name.is_empty())?;
    let more = before.strip_suffix(name)?.trim_end().ends_with(',');
    let listed = more && split_josa(name).1.is_empty() && !may_end_clause(name);
    (listed && !tail.is_empty()).then(|| (before.len(), fitted(name)))
}

fn remove(target: &str, what: &str) -> Change {
    let mut change = Change::default();
    let mut at = 0;
    if let [place] = &find(target, what, Tail::Josa)[..]
        && list::is_whole(target, place)
        && let Some(change) = list::without(target, place)
    {
        return change;
    }
    if let [place] = &find(target, what, Tail::Any)[..] {
        let rest = &target[place.end..];
        let tail = &rest[..rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())];
        if let Some((start, fitted)) = last_of_list(target, place, tail) {
            change.text = format!("{}{fitted}{}", &target[..start], &rest[tail.len()..]);
            change.parts.push(Part { was: target[start..place.end].to_owned(), now: start..start });
            return change;
        }
    }
    for Range { start, end } in find(target, what, Tail::Josa) {
        let rest = &target[end..];
        let josa = &rest[..rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())];
        let end = end + if is_josas(josa) { josa.len() } else { 0 };
        change.text += &target[at..start];
        at = end + join(&mut change.text, &target[end..]);
        change.parts.push(Part { was: target[start..end].to_owned(), now: change.text.len()..change.text.len() });
    }
    change.text += &target[at..];
    // 뺀 말이 글의 끝에 있었으면 그 앞의 공백이 끝에 남는다.
    for part in &mut change.parts {
        part.now = part.now.start.min(change.text.len())..part.now.end.min(change.text.len());
    }
    change
}

/// 말을 뺀 자리의 앞 `left`와 뒤 `right`에서 남는 공백과 문장 부호를 뺀다. `right`에서 뺄 길이를 돌려준다.
fn join(left: &mut String, right: &str) -> usize {
    let blank = |c: char| matches!(c, ' ' | '\t');
    let stop = |c: char| matches!(c, '.' | '?' | '!' | '…' | '。');
    let mark = |c: char| stop(c) || matches!(c, ',' | '、');
    let spaced = left.ends_with(blank);
    let kept = left.trim_end_matches(blank).len();
    let fresh = kept == 0 || left[..kept].ends_with(|c: char| stop(c) || c == '\n');
    let marks = right.len() - right.trim_start_matches(mark).len();
    let skipped = if fresh { marks } else { 0 };
    if marks > skipped && left[..kept].ends_with([',', '、']) {
        left.truncate(kept);
        left.pop();
        return 0;
    }
    let rest = &right[skipped..];
    if rest.is_empty() || rest.starts_with('\n') || !fresh && marks > 0 {
        left.truncate(kept);
        // "사과, 배, 포도"의 끝을 뺐다.
        if marks == 0 && left.ends_with([',', '、']) {
            left.pop();
        }
        return skipped;
    }
    let start = kept == 0 || left.ends_with('\n') || spaced;
    skipped + if start { rest.len() - rest.trim_start_matches(blank).len() } else { 0 }
}
