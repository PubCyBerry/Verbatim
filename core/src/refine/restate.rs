//! 뒤에 값만 말해 고친 문장을 고친다. "분리수거는 수요일이야. 아니 목요일."의 "수요일"을 "목요일"로 바꾸고 뒤의 말을 뺀다.
//!
//! 무엇을 고칠지는 [`mend`](crate::polish::mend)가 정한다. 여기에서는 고친 곳을 원래 글의 자리에 남긴다.

use super::{
    doc::{Break, Doc},
    edit::Kind,
};
use crate::polish::mend::find;

/// 신호의 앞뒤에서 함께 볼 토큰의 수. 문장이 이보다 길면 고치지 않는다.
const BEFORE: usize = 60;
const AFTER: usize = 24;

/// 신호의 첫 낱말. 신호가 없는 글이 대부분이므로 이것으로 먼저 거른다.
const FIRST: [&str; 8] = ["아", "아니", "아니다", "아니지", "정정", "정정할게요", "정정합니다", "잘못"];

pub fn run(doc: &mut Doc) {
    let mut at = 1;
    while at < doc.tokens.len() {
        // "수요일이야. 아니 목요일. 아니 금요일."은 뒤의 신호부터 고쳐지므로, 고쳤으면 앞의 신호를 다시 본다.
        at = if doc.tokens[at].among(&FIRST) && mend(doc, at) { at.saturating_sub(AFTER).max(1) } else { at + 1 };
    }
}

/// `at`에 있는 신호로 앞 문장을 고쳤는지 여부.
fn mend(doc: &mut Doc, at: usize) -> bool {
    let from = doc.sentence_start(at - 1);
    let to = doc.tokens.len().min(at + AFTER);
    if at - from > BEFORE || doc.tokens[from..to].iter().any(|token| token.lead != Break::None) {
        return false;
    }
    apply(doc, from, at, to).is_some()
}

fn apply(doc: &mut Doc, from: usize, at: usize, to: usize) -> Option<()> {
    let (text, places) = doc.written(from..to);
    let fix = find(&text)?;
    let within = |range: &std::ops::Range<usize>| {
        let first = places.iter().position(|place| place.end > range.start)?;
        let last = places.iter().rposition(|place| place.start < range.end)?;
        (first <= last).then_some(from + first..from + last + 1)
    };
    let (value, cut) = (within(&fix.value)?, within(&fix.cut)?);
    // 남의 말을 옮긴 것과, 앞에 부호가 붙은 것은 그대로 둔다.
    let touched = doc.tokens[value.start..cut.end].iter();
    if touched.clone().any(|token| token.quoted) || !doc.tokens[value.start].head.is_empty() || value.end > cut.start {
        return None;
    }
    // 이 신호로 고친 것이 아니다.
    if cut.start != at {
        return None;
    }
    doc.cut(cut.clone(), Kind::Repair);
    // "50%"의 "%"처럼 값에 든 부호는 새 값에도 있다. 남기면 두 번 적힌다.
    let rest = places[value.end - 1 - from].end.saturating_sub(fix.value.end);
    let signs = doc.tokens[value.end - 1].tail.len().saturating_sub(rest);
    // 앞 문장의 끝에 있는 부호. "20%, 아니 30%야."의 "%,"에서는 쉼표만 바꾼다. 값을 합치면 자리가 당겨지므로 먼저 고친다.
    let last = &mut doc.tokens[cut.start - 1];
    if let Some(kept) = last.tail.len().checked_sub(fix.mark.len()) {
        let tail = last.tail[..kept].to_owned() + &fix.stop;
        last.set_tail(tail, Kind::Repair);
    }
    let last = &mut doc.tokens[value.end - 1];
    let tail = last.tail[signs..].to_owned();
    last.set_tail(tail, Kind::Repair);
    doc.merge(value.clone(), fix.text, Kind::Repair);
    doc.tokens[value.start].mark(Kind::Repair);
    Some(())
}
