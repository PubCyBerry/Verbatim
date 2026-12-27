//! 넣을 글이 정해진 뒤 마지막으로 거치는 확인. 조용히 넣을 글도, 넣고 알릴 글도 여기를 지난다.
//!
//! 어느 규칙이 글을 정했는지와 상관없이 지켜야 하는 것은 여기에 둔다. 규칙마다 따로 보면 하나를 고칠 때 빠뜨리는 길이 생긴다.

use super::{
    super::Fault,
    align::sentence,
    spans, stem,
    tok::{Tok, read},
    unsure::{answers, forgets, leaves_old, mixes, swaps_doer},
};
use crate::rewrite::facts::Value;

/// `said` 대신 `text`를 넣어도 되면 알릴 뺀 말, 조용히 넣어도 되면 `None`. `old`는 `said`를 읽은 것이다.
///
/// `dropped`는 정한 규칙이 알리기로 한 뺀 말이다. 조용히 넣으려던 글도 맺은 말이 빠졌으면 여기에서 알릴 글로 바뀐다.
pub fn check(said: &str, old: &[Tok], text: &str, dropped: Option<&str>) -> Result<Option<String>, Fault> {
    look(said, old, text, dropped, false)
}

/// [`reslot`](super::reslot)이 이은 글 `text`를 넣어도 되는지 여부. 끊긴 말과 까닭이 문장을 나누지 않으므로, 두 문장이 섞였는지와 묻는 문장이
/// 바뀌었는지는 보지 않는다.
pub fn is_joined(said: &str, old: &[Tok], text: &str, dropped: &str) -> bool {
    look(said, old, text, Some(dropped), true).is_ok()
}

fn look(said: &str, old: &[Tok], text: &str, dropped: Option<&str>, joined: bool) -> Result<Option<String>, Fault> {
    if let Some(word) = spans::cuts_word(said, text) {
        return Err(Fault::Removed(word));
    }
    if spans::drops_other(said, text) {
        return Err(Fault::Removed("앞의 말".to_owned()));
    }
    if spans::splices(said, text) {
        return Err(Fault::Removed("두 문장".to_owned()));
    }
    let new = read(text);
    if let Some(name) = joins_names(old, &new) {
        return Err(Fault::Added(name));
    }
    let paused = spans::pauses(said, text);
    if paused.as_ref().is_some_and(|(_, both)| *both) {
        return Err(Fault::Mind);
    }
    if let Some(dropped) = dropped {
        return if is_sound(old, text, dropped, joined) { Ok(Some(dropped.to_owned())) } else { Err(Fault::Mind) };
    }
    if let Some(order) = drops_order(old, &new) {
        return Err(Fault::Removed(order));
    }
    if spans::drops_owner(said, text) {
        return Err(Fault::Removed("앞의 말".to_owned()));
    }
    if spans::drops_doer(said, text) {
        return Err(Fault::Removed("제가".to_owned()));
    }
    Ok(paused.or_else(|| spans::recalls(said, text)).map(|(dropped, _)| dropped))
}

/// 넣고 알릴 글이 말하지 않은 때를 만들거나, 둘 다 하라는 표시가 있는 말에서 하나를 빼지 않았는지 여부.
fn is_sound(old: &[Tok], text: &str, dropped: &str, joined: bool) -> bool {
    // 모델이 뒤로 옮겨 적은 말이 앞의 일을 해야 하는 까닭이면 두 번 다 하라는 말이다. "연습은 목요일에 하자. 월요일은 체육관이 비어."
    // "오후 3시에도 주세요"는 앞의 때에도 달라는 말이다.
    let last = old.len().checked_sub(1).map_or(0, |at| sentence(old, at).start);
    // "점심에도 면 먹었으니까 그냥 비빔밥 먹자"의 "에도"는 까닭에 있다.
    let last =
        (last..old.len()).rev().find(|&at| old[at].ends_in(&["니까", "서", "지", "네"])).map_or(last, |at| at + 1);
    let also = old[last..].iter().any(|tok| {
        let word = tok.raw.trim_end_matches([',', '.', '!', '?']);
        ["에도", "한테도", "에게도", "께도", "로도", "서도"].iter().any(|tail| word.ends_with(tail))
    });
    // "큰 거로 하나, 에이, 작은 거로 3개"에서 "에이"만 뺀 답은 무엇을 거두었는지 알리지 못한다.
    let sighs = |dropped: &str| read(dropped).iter().all(|tok| tok.is(&["에이", "아이고", "아", "앗", "어", "음"]));
    // "아침 9시 10시에 전화 주세요"처럼 거둔 때와 새 때가 함께 남은 답
    let twice = |text: &str| {
        let time = |tok: &Tok| matches!(tok.value, Some(Value::Time { .. }));
        let pairs = |toks: &[Tok]| toks.windows(2).filter(|two| time(&two[0]) && time(&two[1])).count();
        pairs(&read(text)) > pairs(old)
    };
    // "병원은 내일 가자 … 병원은 모레 가자"를 "내일 모레 가자"로 이으면 말하지 않은 때가 된다.
    // "수요일 오전 10시로"의 "오전"은 앞의 날에 붙는다.
    let half = |tok: &Tok| tok.starts_in(&["오전", "오후", "아침", "점심", "저녁", "밤", "새벽", "낮"]);
    let days = |near: &[Tok]| near.iter().all(|tok| matches!(tok.value, Some(Value::Day(_))));
    let joins = |text: &str| {
        read(text).windows(2).any(|near| {
            let spoken = |old: &[Tok]| old[0].core == near[0].core && old[1].core == near[1].core;
            days(near) && !half(&near[1]) && !old.windows(2).any(spoken)
        })
    };
    // "우리 지금 가자 … 우리 이따 가자"의 답이 "우리 가자."이면 언제로 정했는지 사라진다. 뺀 말에 든 때는 거둔 것일 수
    // 있지만, 마지막에 말한 때이면 정한 것이다.
    let settled = |text: &str, dropped: &str| {
        let (new, gone) = (read(text), read(dropped));
        let when = |tok: &&Tok| tok.is(&["지금", "이따", "이따가", "아까", "방금", "요즘"]);
        // "지금 청소하자 … 아까 청소하자"에서 "아까"만 빠지고 뒤의 "청소하자"가 남은 답
        let hangs = gone.last().filter(when).is_some_and(|last| {
            let next = old.iter().rposition(|tok| tok.core == last.core).and_then(|at| old.get(at + 1));
            next.is_some_and(|next| new.iter().any(|tok| tok.core == next.core))
        });
        // "지금 퇴근 시간이라 막히겠다. 지하철로 갈게."의 "지금"은 까닭에 있다.
        let from = (last..old.len()).rev().find(|&at| old[at].ends_in(&["라", "라서"])).map_or(last, |at| at + 1);
        let timed = |tok: &Tok| when(&tok) || matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }));
        let decided = old[from..].iter().rfind(|tok| timed(tok)).filter(|tok| tok.is(&["지금", "이따", "이따가"]));
        let lost = decided.is_some_and(|last| !new.iter().any(|tok| tok.core == last.core));
        !hangs && !lost && old.iter().filter(when).all(|tok| new.iter().chain(&gone).any(|kept| kept.core == tok.core))
    };
    !also
        && !joins(text)
        && settled(text, dropped)
        && !sighs(dropped)
        && !twice(text)
        && !leaves_old(old, dropped)
        && (joined || !mixes(old, dropped) && !answers(old, text))
        && !swaps_doer(old, text)
        && !forgets(old, text)
}

/// 말한 글에 없던 "랑"으로 이어 둘 다라는 말로 바꿨거나, 둘 다라는 말을 범위나 고르는 말로 바꿨으면 그 낱말.
///
/// "월세를 관리비를 안 냈어"는 고쳐 말한 것일 수 있는데 "월세랑 관리비를"은 둘 다라는 말이고, "3장에서 4장"은 서너 장인데 "3장과 4장"은 일곱 장이다.
fn joins_names(old: &[Tok], new: &[Tok]) -> Option<String> {
    let joins = |tok: &Tok| {
        tok.ends_in(&["랑", "하고", "와", "과"]) && matches!(tok.josa(), "랑" | "이랑" | "하고" | "와" | "과")
    };
    let ranges = |tok: &Tok| matches!(tok.josa(), "에서" | "나" | "이나" | "부터");
    let same = |a: &Tok, b: &Tok| match (&a.value, &b.value) {
        (Some(a), Some(b)) => a == b,
        (None, None) => a.stem() == b.stem(),
        _ => false,
    };
    let changed = new.iter().enumerate().find(|(at, tok)| {
        let twins: Vec<usize> = (0..old.len()).filter(|&i| same(&old[i], tok)).collect();
        // "월요일 화요일에 쉬어"는 이틀을 말한 것이다.
        let counts = |tok: &Tok| matches!(tok.value, Some(Value::Number { .. }));
        let valued = |next: Option<&Tok>| next.is_some_and(counts);
        // "커피 아니면 차", "세 장 네 장"
        let chosen = |i: usize| {
            let next = old.get(i + 1);
            next.is_some_and(|next| next.is(&["아니면", "또는", "혹은", "내지", "or"])) || counts(tok) && valued(next)
        };
        // "하나"의 "나"는 조사가 아니다.
        let marked = |tok: &Tok| !tok.josa().is_empty() && !tok.ends_in(&["하나"]);
        let parted = |i: usize| !joins(&old[i]) && (marked(&old[i]) || chosen(i));
        // "우유랑 빵"과 "우유나 빵"
        let picks = ranges(tok) && (tok.josa() != "에서" || new.get(at + 1).is_some_and(|next| next.value.is_some()));
        !twins.is_empty()
            && (joins(tok) && twins.iter().all(|&i| parted(i)) || picks && twins.iter().all(|&i| joins(&old[i])))
    })?;
    Some(changed.1.raw.clone())
}

/// 맺은 말이 빠지고 그 동사가 조건에만 남았으면 빠진 말. "컴퓨터 꺼. 컴퓨터 끄면 자료 날아가?"
fn drops_order(old: &[Tok], new: &[Tok]) -> Option<String> {
    // "시간 돼? 시간 되시면 전화 주세요."는 묻다가 고쳐 말한 것이다.
    // "일찍 가, 일찍 가야 자리 있어"
    let orders = |tok: &Tok| tok.mark == Some(',') && (tok.requests() || spans::is_whole_verb(&tok.core));
    let ends =
        |tok: &Tok| (matches!(tok.mark, Some('.' | '!')) || orders(tok)) && !tok.supposes() && tok.value.is_none();
    // "전화 줘. 전화 줘도 못 받을 수 있어."
    let alike = |a: &Tok, b: &Tok| {
        stem::kin(&a.core, &b.core) || (a.is_verb() || a.requests()) && a.core != b.core && b.core.starts_with(&a.core)
    };
    let supposed = |tok: &Tok, next: Option<&Tok>| {
        tok.supposes()
            || tok.ends_in(&["면", "줘도", "가도", "와도", "어도", "아도", "여도", "해도", "야"])
            || next.is_some_and(|next| next.is(&["나면"]))
    };
    // "민수 와? 민수 와서 좀 도와 달라고 해."
    let asked = (0..old.len().saturating_sub(1)).find(|&at| {
        let leads = |tok: &Tok| alike(&old[at], tok) && tok.ends_in(&["서", "도", "야"]);
        let left = || new.iter().filter(|tok| alike(&old[at], tok));
        old[at].mark == Some('?')
            && old[at + 1..old.len().min(at + 5)].iter().any(leads)
            && left().count() > 0
            && left().all(leads)
    });
    if let Some(at) = asked {
        return Some(old[at].raw.clone());
    }
    let order = (0..old.len().saturating_sub(1)).find(|&at| {
        let near = &old[at + 1..old.len().min(at + 5)];
        let twin = near.iter().enumerate().any(|(i, tok)| alike(&old[at], tok) && supposed(tok, near.get(i + 1)));
        let left = || new.iter().enumerate().filter(|(_, tok)| alike(&old[at], tok));
        ends(&old[at]) && twin && left().count() > 0 && left().all(|(i, tok)| supposed(tok, new.get(i + 1)))
    })?;
    Some(old[order].raw.clone())
}
