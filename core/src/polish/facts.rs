//! 정리한 답에서 말한 사실이 바뀌거나 사라지거나 새로 생겼는지 본다. 그 밖의 고침은 모두 받아들인다.
//!
//! 두 글을 어간의 줄로 바꿔 차례대로 맞춘다. 말한 글에만 있는 것은 군말, 되풀이, 늘어놓는 말일 때만, 답에만 있는 것은 내용이 없는
//! 말일 때만 괜찮다. 맞춘 자리마다 부정, 때, 부탁, 조건, 조사의 구실이 그대로인지 본다.
//!
//! 마음을 바꾼 말은 마지막에 정한 것만 남긴 줄을 규칙으로 먼저 만들고([`turns`]), 답이 그 가운데 하나와 맞는지 본다. 모델이 고른 것을 믿지
//! 않으므로, 잊은 일을 더한 말을 지운 답은 받아들이지 않는다.
//!
//! 한 줄이나 한 문장만 걸렸으면 답을 버리지 않고 그것만 말한 글로 되돌린다([`restore`]).

use std::collections::HashSet;

use crate::rewrite::facts::Value;

mod align;
mod later;
mod mirror;
mod reason;
mod restore;
mod spans;
mod spare;
pub(super) mod stem;
mod tok;
mod turn;
mod unsure;
mod why;

use super::{
    Fault,
    marks::{is_question, same_signs},
    scope,
};
use align::{judge, view};
use reason::restated;
use tok::{Tok, read};
use turn::{keeps_both, turns};

pub use later::later;
pub use spans::{brings_back, relink, trim};
pub(super) use tok::item;
pub use unsure::{Unsure, same_letters, unsure};

/// 입력란에 넣을 글. 말한 사실이 답과 다르면 그 까닭이다. `lines`는 줄을 나눌 수 있는 칸인지 여부다.
///
/// 걸린 줄이나 문장은 말한 글로 되돌리고, 맺지 않은 항목처럼 작은 것은 고쳐서 돌려준다.
pub fn accept(said: &str, answer: &str, lines: bool) -> Result<String, Fault> {
    let text = settle(said, answer, lines)?;
    if spans::pauses(said, &text).or_else(|| spans::recalls(said, &text)).is_some() {
        Err(Fault::Mind)
    } else {
        Ok(text)
    }
}

/// "잠깐" 앞에서 맺은 말이나 "말고"로 다시 부른 말이 빠진 것 말고는 조용히 넣어도 되는 답이면, 넣을 글과 뺀 말.
pub fn paused(said: &str, answer: &str, lines: bool) -> Option<Unsure> {
    let text = settle(said, answer, lines).ok()?;
    let (dropped, both) = spans::pauses(said, &text).or_else(|| spans::recalls(said, &text))?;
    (!both).then_some(Unsure { text, dropped })
}

/// 말한 사실이 그대로인 답. "잠깐" 앞의 맺은 말이나 "말고"로 다시 부른 말은 빠졌을 수 있다.
fn settle(said: &str, answer: &str, lines: bool) -> Result<String, Fault> {
    // 규칙이 "어 어"를 모두 뺀 글
    if read(said).is_empty() {
        return Err(Fault::Empty);
    }
    let text = match taken(said, answer, lines) {
        // 걸린 문장을 되돌리면서 물음표가 마침표가 된 것
        Ok(text) if text.ends_with('.') && answer.trim().ends_with('?') && !said.contains('?') => {
            Some(remarked(&text)).filter(|marked| !loses_contrast(&read(said), &read(marked))).unwrap_or(text)
        }
        Ok(text) => text,
        Err(fault) => unasked(said, answer, lines).ok_or(fault)?,
    };
    if let Some(order) = drops_order(&read(said), &read(&text)) {
        return Err(Fault::Removed(order));
    }
    if let Some(word) = spans::cuts_word(said, &text) {
        return Err(Fault::Removed(word));
    }
    if spans::drops_other(said, &text) {
        return Err(Fault::Removed("앞의 말".to_owned()));
    }
    if spans::splices(said, &text) {
        return Err(Fault::Removed("두 문장".to_owned()));
    }
    if let Some(name) = joins_names(&read(said), &read(&text)) {
        return Err(Fault::Added(name));
    }
    if spans::drops_owner(said, &text) {
        return Err(Fault::Removed("앞의 말".to_owned()));
    }
    if spans::drops_doer(said, &text) {
        return Err(Fault::Removed("제가".to_owned()));
    }
    // 차례를 센 말을 빼서 두 항목이 같아졌으면 그 말에 뜻이 있었던 것이다.
    let mut items = HashSet::new();
    if !text.lines().filter_map(tok::item).all(|item| items.insert(item)) {
        return Err(Fault::Layout);
    }
    let held = spans::hold(said.trim(), &text).map_err(Fault::Removed)?.filter(|text| scope::check(said, text).is_ok());
    let text = held.unwrap_or(text);
    Ok(spans::unpaired(said, answer, &text).unwrap_or(text))
}

/// 머뭇거리며 끼운 낱말인지 여부. "음", "뭐지"
///
/// "그리고", "또", "이렇게"처럼 앞뒤의 말을 잇는 것은 아니다. "아"는 "아 참"처럼 뒤의 말과 함께 뜻을 갖는다.
pub(super) fn is_said_in_vain(word: &str) -> bool {
    const PAUSES: [&str; 13] =
        ["음", "어", "흠", "저기", "뭐지", "뭐냐", "그니까", "그러니까", "그", "좀", "um", "uh", "hmm"];
    let toks = read(word);
    !toks.is_empty() && toks.iter().all(|tok| tok.is(&PAUSES))
}

/// 다음 할 일로 이어지는 동사인지 여부. "닦고"
pub(super) fn goes_on(word: &str) -> bool {
    read(word).last().is_some_and(|tok| tok.is_verb() && tok.ends_in(&["고"]))
}

/// 부탁으로 맺은 낱말인지 여부. "줘", "주세요"
pub(super) fn is_request(word: &str) -> bool {
    read(word).last().is_some_and(Tok::requests)
}

/// 물음표를 붙여서 받지 않은 답이면 끝의 물음표를 떼고 다시 본 글.
fn unasked(said: &str, answer: &str, lines: bool) -> Option<String> {
    let bare = answer.trim().strip_suffix('?').filter(|_| !said.contains('?'))?;
    let text = remarked(&taken(said, &format!("{bare}."), lines).ok()?);
    // 묻는 말에서 견준 말이 빠졌는지는 물음표가 있어야 안다.
    (!loses_contrast(&read(said), &read(&text))).then_some(text)
}

/// 모델이 끝에 물음표를 붙인 글 `text`의 끝을 고친 글. "가 줄 수 있어"처럼 묻는 말로 읽히면 물음표를 둔다. 모르면 끝의 부호를 적지 않는다.
/// 물음에 마침표를 붙이면 대답으로 읽힌다.
fn remarked(text: &str) -> String {
    #[rustfmt::skip]
    const WHICH: [&str; 18] = [
        "언제", "어디", "어디서", "어디로", "몇", "얼마", "얼마나", "누가", "왜", "무슨", "어느", "어떻게", "뭐", "뭘", "무엇", "누구", "어때", "어떤",
    ];
    #[rustfmt::skip]
    const ASKS: [&str; 17] = [
        "줄 수 있어", "주실 수 있어요", "줄 수 있어요", "줄래", "주실래요", "뭐야", "뭐예요", "누구야", "누구예요", "어디야", "어디예요", "언제야", "언제예요", "얼마야", "얼마예요", "몇 시야", "몇 시예요",
    ];
    let last = text.trim_end_matches('.');
    let from = last.rfind(['.', '?', '!', '\n']).map_or(0, |at| at + 1);
    let asks = is_question(&last[from..]) || ASKS.iter().any(|end| last.ends_with(end))
        // 모델이 물음표를 붙였고 묻는 낱말이 있으면 묻는 말이다. "전등이 나갔는데 언제 와요"
        || last[from..].split_whitespace().any(|word| WHICH.contains(&word));
    if asks { format!("{last}?") } else { last.to_owned() }
}

/// 말한 사실이 그대로인 답. 대답이나 힘주어 한 말이 빠졌을 수 있다.
fn taken(said: &str, answer: &str, lines: bool) -> Result<String, Fault> {
    let (said, answer) = (said.trim(), answer.trim());
    if answer.is_empty() {
        return Err(Fault::Empty);
    }
    if super::is_long(said) || super::is_long(answer) {
        return Err(Fault::TooLong);
    }
    if said == answer {
        return Ok(answer.to_owned());
    }
    if !lines && answer.lines().count() > said.lines().count() {
        return Err(Fault::Layout);
    }
    // 일본어는 낱말을 띄어 쓰지 않아 이 방법으로 견줄 수 없다.
    if said.contains(|c| ('ぁ'..='ヿ').contains(&c)) {
        return super::check_wide(said, answer).map(|()| answer.to_owned());
    }
    // 번호는 1부터 차례대로여야 한다.
    let numbers = answer.lines().filter_map(|line| line.split_once(". ")?.0.trim().parse::<usize>().ok());
    let numbers: Vec<usize> = numbers.collect();
    let follows = |at: usize| numbers[at] == 1 || at > 0 && numbers[at] == numbers[at - 1] + 1;
    let ordered = (0..numbers.len()).all(follows);
    let marked = answer.lines().any(|line| line.trim_start().starts_with(['#', '>', '*', '|', '`']));
    if marked || !ordered {
        return Err(Fault::Layout);
    }
    let bare = |text: &str| {
        text.lines()
            .map(|line| tok::item(line).unwrap_or(line))
            .collect::<Vec<_>>()
            .join(" ")
            .replace(": ", " ")
            // 덧붙인 말을 괄호로 묶을 수 있다.
            .replace(['(', ')'], "")
            .trim_end_matches(':')
            .to_owned()
    };
    if !same_signs(&bare(said), &bare(answer)) {
        return Err(Fault::Symbol);
    }
    let (old, new) = (read(said), read(answer));
    if new.is_empty() {
        return Err(Fault::Empty);
    }
    // 차례대로 할 일이 아닌 것에 번호를 붙이면 시킨 차례로 읽힌다.
    let headed = answer.lines().next().is_some_and(|line| tok::item(line).is_none());
    if !numbers.is_empty() && !headed && narrates(&old) {
        return Err(Fault::Layout);
    }
    let first = match judge(&view(&old, &new)) {
        Ok(()) if keeps_both(&old, &new) || sighs(&old, &new) => return Err(Fault::Mind),
        Ok(()) => return settled(said, finish(answer, &old)),
        Err(fault) => fault,
    };
    // 항목 하나만 되돌리면 "와"만 있는 항목이 된다.
    if matches!(first, Fault::Meaning("이어진 일", ..)) {
        return Err(first);
    }
    if loses_contrast(&old, &new) || sighs(&old, &new) {
        return Err(first);
    }
    let (asked, mut kept) = (asked_first(&old, &new), turns(&old));
    kept.extend(restated(&old));
    kept.extend(mirror::reasoned(&old));
    // 같은 말을 여러 번 되풀이한 글에서는 같은 글이 여럿 나온다.
    let mut seen = HashSet::new();
    kept.retain(|kept| seen.insert(kept.iter().map(|tok| tok.raw.clone()).collect::<Vec<_>>()));
    kept.retain(|kept| why::is_clear(&old, kept));
    let mut views = Vec::new();
    for kept in asked.iter().chain(&kept) {
        let view = view(kept, &new);
        if judge(&view).is_ok() {
            return settled(said, finish(answer, &old));
        }
        views.push(view);
    }
    if spans::moves_late(said, answer) {
        return Ok(answer.to_owned());
    }
    // 낱말을 빼기만 한 답은 까닭 없이 빠진 말만 되살린다.
    if let Some(text) = spans::revive(said, answer)
        && !keeps_both(&old, &read(&text))
        && let Ok(text) = settled(said, finish(&text, &old))
    {
        return Ok(text);
    }
    let turned = views.split_off(usize::from(asked.is_some()));
    let mended = restore::restore(&view(&old, &new), views.first(), &turned, answer, &[]).ok_or(first)?;
    settled(said, finish(&mended, &old))
}

/// 나누는 자리가 달라지지 않았는지 마지막으로 본 답. 걸린 줄이 분명하면 그 줄만 말한 글로 되돌려 다시 본다.
fn settled(said: &str, answer: String) -> Result<String, Fault> {
    let answer = mended(said, answer)?;
    if splits_choice(&read(said), &read(&answer)) { Err(Fault::Scope("고르는 말")) } else { Ok(answer) }
}

/// 걸린 줄이 있으면 말한 글로 되돌린 답.
fn mended(said: &str, answer: String) -> Result<String, Fault> {
    let caught = scope::caught(said, &answer);
    let Some(first) = caught.first() else { return Ok(answer) };
    let fault = Fault::Scope(first.why);
    // 이름만 남은 줄은 되돌려도 다음 줄에 있는 서술어가 붙지 않는다.
    let lines: Option<Vec<usize>> =
        caught.iter().map(|caught| caught.line.filter(|_| caught.why != "이어진 이름")).collect();
    let Some(lines) = lines else { return Err(fault) };
    let (old, new) = (read(said), read(&answer));
    let Some(mended) = restore::restore(&view(&old, &new), None, &[], &answer, &lines) else { return Err(fault) };
    let mended = finish(&mended, &old);
    if scope::check(said, &mended).is_ok() { Ok(mended) } else { Err(fault) }
}

/// 지난 일을 이야기했거나, 문장마다 다른 것을 하자고 한 말인지 여부. "늦잠 잤어. 버스를 놓쳤어.", "첫 화는 짧게 가자. 마지막 화는 나누자."
fn narrates(old: &[Tok]) -> bool {
    let ends: Vec<&Tok> = old.iter().filter(|tok| tok.closes()).collect();
    !ends.is_empty() && ends.iter().all(|tok| tok.past()) || ends.iter().filter(|tok| tok.ends_in(&["자"])).count() > 1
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

/// 못마땅해하며 말을 돌린 "에이"만 빼고 앞뒤를 모두 남겼는지 여부. "큰 거로 하나, 에이, 작은 거로 세 개 가져와."에서 "에이"가 빠지면 둘 다 가져오라는
/// 말이 된다.
fn sighs(old: &[Tok], new: &[Tok]) -> bool {
    let sigh = |tok: &Tok| tok.is(&["에이", "에잇"]);
    // "무거우니까 에이 그냥 휴지로 하자"의 "에이"는 까닭 뒤에서 한 말이다.
    let inner = old.windows(3).any(|near| sigh(&near[1]) && !near[0].is_verb() && !near[0].is_surely_verb());
    inner && !new.iter().any(sigh)
}

/// "오늘 말고 내일 가도 되나요?"처럼 묻는 말에서 견준 말이 빠졌는지 여부. 빠지면 무엇 대신인지 묻는 뜻이 사라진다.
fn loses_contrast(old: &[Tok], new: &[Tok]) -> bool {
    let kept = new.iter().any(|tok| tok.is(&["말고", "대신"]));
    !kept
        && (1..old.len()).any(|at| {
            let end = &old[align::sentence(old, at).end - 1];
            let asked = end.mark == Some('?') || new.iter().any(|tok| tok.core == end.core && tok.mark == Some('?'));
            old[at].is(&["말고"]) && !old[at].closes() && asked
        })
}

/// "계란이나 식빵"처럼 둘 가운데 하나를 고르라는 말이 둘 다 하라는 말이 됐는지 여부.
fn splits_choice(old: &[Tok], new: &[Tok]) -> bool {
    // "유나", "하나"처럼 짧은 말의 "나"는 이름의 끝일 때가 많다.
    let choice = |tok: &Tok| {
        const SHORT: [&str; 6] = ["차나", "배나", "무나", "파나", "게나", "초나"];
        let long = tok.core.chars().count() > 2 && tok.core.ends_with('나') || tok.is(&SHORT);
        (long || tok.core.ends_with("이나"))
            && !tok.is_verb()
            // "금요일이구나"
            && !tok.core.ends_with("구나")
                        && !tok.is(&["바나나", "언제나", "누구나", "어디나", "어디에나", "얼마나", "하나나"])
            && !matches!(tok.value, Some(crate::rewrite::facts::Value::Number { .. }))
    };
    let stem = |tok: &Tok| {
        let core = tok.core.strip_suffix('나').unwrap_or(&tok.core);
        core.strip_suffix('이').filter(|stem| !stem.is_empty()).unwrap_or(core).to_owned()
    };
    old.windows(2).filter(|two| choice(&two[0]) && !two[0].closes() && !two[1].is_verb()).any(|two| {
        let first = stem(&two[0]);
        let whole = |at: usize| {
            let joined =
                new[at].core == two[0].core || new.get(at + 1).is_some_and(|tok| tok.is(&["또는", "아니면", "혹은"]));
            joined && !new[at].last && !new[at].closes()
        };
        let here: Vec<usize> = (0..new.len()).filter(|&at| new[at].core.starts_with(&first)).collect();
        !here.is_empty() && !here.into_iter().any(whole)
    })
}

/// 끝에서 한 부탁을 머리글로 옮겨 적은 목록과 견줄 글. "휴지랑 세제 사다 줘"와 "사다 줘: / - 휴지 / - 세제"
fn asked_first(old: &[Tok], new: &[Tok]) -> Option<Vec<Tok>> {
    let first = new.iter().find(|tok| tok.item)?;
    let at = old.iter().position(|tok| align::same(tok, first))?;
    let verb = |tok: &Tok| tok.is_verb() || tok.denies() || tok.is(&["사", "사다", "갖다"]);
    let asks = |tok: &Tok| tok.requests() || tok.denies() || tok.is(&["사기", "오기", "주문하기"]);
    // 부탁 뒤에 다른 말을 더 했을 수 있다. "... 하나만 사다 줘 돈은 이따 줄게"
    let end = (at..old.len()).find(|&i| old[i].closes() && asks(&old[i])).map(|i| i + 1)?;
    let tail = old[..end].iter().rposition(|tok| !verb(tok)).map_or(0, |last| last + 1);
    // 다음 문장의 부탁은 이 목록의 것이 아니다. "식빵 사와. 문 닫아 줘."
    // "참치마요"도 끝만 보면 맺은 말이다.
    let ends = |tok: &Tok| {
        tok.mark.is_some_and(|mark| ".?!".contains(mark)) || tok.closes() && (asks(tok) || tok.ends_in(&["와"]))
    };
    let apart = at < tail && old[at..tail].iter().any(ends);
    (at < tail && tail < end && !apart).then(|| [&old[..at], &old[tail..end], &old[at..tail], &old[end..]].concat())
}

/// 받아들인 답을 다듬는다.
fn finish(answer: &str, said: &[Tok]) -> String {
    let mut lines: Vec<String> = answer.lines().map(|line| line.trim_end().to_owned()).collect();
    let items: Vec<usize> = (0..lines.len()).filter(|&i| tok::item(&lines[i]).is_some()).collect();
    // 다른 항목을 "~기"로 맺었는데 "사고"로 끝난 항목.
    let ends = |line: &str, tail: char| line.trim_end_matches(['.', ',']).ends_with(tail);
    if items.iter().any(|&i| ends(&lines[i], '기')) {
        for &i in &items {
            let word = lines[i].split_whitespace().next_back().unwrap_or_default().trim_end_matches([',', '.']);
            let verb = (0..said.len()).any(|at| {
                let before = at.checked_sub(1).map(|at| &said[at]);
                let deed = !restore::is_noun(word) || restore::acts(before, word);
                said[at].core == word && said[at].ends_in(&["고"]) && deed
            });
            if verb && ends(&lines[i], '고') {
                let kept = lines[i].trim_end_matches(['.', ',']).trim_end_matches('고').len();
                lines[i].truncate(kept);
                lines[i].push('기');
            }
        }
    }
    // 명사만 늘어놓은 목록의 마지막 항목에 붙은 부탁은 목록 아래로 내린다. "양파 두 개 사 와."
    if let [others @ .., last] = &items[..]
        && !others.is_empty()
        && last + 1 == lines.len()
    {
        let words = |i: usize| read(&lines[i]);
        // "메모지"처럼 동사의 끝과 겹치는 명사가 있으므로, 한 낱말이면 맺음말이 분명할 때만 동사로 본다.
        let nouns = others.iter().all(|&i| {
            let words = words(i);
            let ends = |tok: &Tok| tok.is_verb() && (words.len() > 1 || tok.ends_in(&["고", "하기", "함"]));
            words.last().is_some_and(|tok| !ends(tok))
        });
        let end = words(*last);
        let asks = end.iter().position(|tok| tok.is_verb());
        // "사 와"의 "사"는 혼자서는 동사로 보이지 않는다.
        let asks = asks.map(|at| if at > 1 && end[at - 1].is(&["사"]) { at - 1 } else { at });
        // "별도로 넣어 줘", "같이 주문해 주세요", "멀미하는 친구들은 멀미약 꼭 챙겨 주세요"의 부탁은 그 항목에만 걸린다.
        let counts = |tok: &Tok| tok.value.is_some() || tok.josa().is_empty() && !tok.is(&["같이", "따로", "꼭"]);
        let own = |at: usize| {
            !counts(&end[at - 1])
                || end[at - 1].ends_in(&["겨", "여", "해", "워", "려"])
                || end[..at].iter().any(|tok| matches!(tok.josa(), "은" | "는" | "도"))
        };
        let tail = |at: usize| end[at..].iter().any(|tok| tok.requests()) && end[at..].len() < 4;
        if let Some(at) = asks.filter(|&at| nouns && at > 0 && tail(at) && !own(at))
            && let Some(cut) =
                lines[*last].rfind(&end[at..].iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>().join(" "))
        {
            let below = lines[*last][cut..].to_owned();
            lines[*last].truncate(cut);
            lines[*last] = lines[*last].trim_end().to_owned();
            lines.push(below);
        }
    }
    // 반말로 한 말에 붙은 "다음과 같아요"
    if let Some(head) = lines.first_mut()
        && let Some(at) = head.find(" 다음과 같")
    {
        let polite = said.iter().any(|tok| tok.level() == Some(true));
        let has = head.trim_end_matches([':', '.']).ends_with(['요', '다']);
        if has && !polite {
            let kept = head[..at].trim_end_matches(['은', '는']).to_owned();
            *head = kept + ":";
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_taken_only_when_the_facts_stay() {
        let mut wrong = Vec::new();
        for line in include_str!("../../tests/polish-facts.tsv").lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let cells: Vec<String> = line.split('\t').map(|cell| cell.replace("\\n", "\n")).collect();
            let [verdict, said, answer, rest @ ..] = &cells[..] else { panic!("three columns: {line}") };
            let result = accept(said, answer, true);
            let right = match (verdict.as_str(), &result) {
                ("고침", Ok(text)) => rest.first() == Some(text),
                ("받음", Ok(text)) => text == answer,
                ("둠", Err(_)) => true,
                ("알림", Err(_)) => unsure(said, answer, true)
                    .or_else(|| paused(said, answer, true))
                    .is_some_and(|told| told.text == *answer),
                _ => false,
            };
            if !right {
                wrong.push(format!("{line}\n  {result:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    fn put(said: &str, answer: &str) -> String {
        accept(said, answer, true).unwrap()
    }

    #[test]
    fn small_slips_are_mended() {
        assert_eq!(
            put(
                "오늘 할 일은 세탁소 들르고 감기약 사고 엄마한테 전화하는 거야.",
                "오늘 할 일:\n1. 세탁소 들르기\n2. 감기약 사고\n3. 엄마한테 전화하기",
            ),
            "오늘 할 일:\n1. 세탁소 들르기\n2. 감기약 사기\n3. 엄마한테 전화하기",
        );
        assert_eq!(
            put("장 볼 거 우유랑 식빵 그리고 양파 두 개 사 와.", "장 볼 거:\n- 우유\n- 식빵\n- 양파 두 개 사 와."),
            "장 볼 거:\n- 우유\n- 식빵\n- 양파 두 개\n사 와.",
        );
        assert_eq!(
            put(
                "회의 때 쓸 거 물이랑 컵이랑 메모지 그리고 볼펜 열 자루 준비해 주세요.",
                "회의 때 쓸 거:\n- 물\n- 컵\n- 메모지\n- 볼펜 열 자루 준비해 주세요.",
            ),
            "회의 때 쓸 거:\n- 물\n- 컵\n- 메모지\n- 볼펜 열 자루\n준비해 주세요.",
        );
        // 반말로 한 말에 높임말이 붙지 않게 한다.
        assert_eq!(
            put(
                "이번 달 지출은 월세 60만 원 식비 40만 원 정도야.",
                "이번 달 지출은 다음과 같아요:\n- 월세 60만 원\n- 식비 40만 원 정도"
            ),
            "이번 달 지출:\n- 월세 60만 원\n- 식비 40만 원 정도",
        );
    }

    #[test]
    fn a_field_without_lines_takes_only_one_line() {
        let (said, answer) = ("살 거 우유랑 식빵이랑 계란.", "살 거:\n- 우유\n- 식빵\n- 계란");
        assert!(accept(said, answer, true).is_ok());
        assert_eq!(accept(said, answer, false), Err(Fault::Layout));
        assert!(accept("음 내일 봐요.", "내일 봐요.", false).is_ok());
    }

    /// 확인은 답이 올 때마다 한다. 고쳐 말한 곳이 많은 긴 글도 오래 걸리지 않아야 한다.
    #[test]
    fn a_long_text_is_checked_quickly() {
        let said = "내일은 회의실에서 자료를 확인하고 민수한테 보내고 아니다 지수한테 보내 줘. ".repeat(8);
        let started = std::time::Instant::now();
        let _ = accept(&said, &said.replace("회의실", "강의실"), true);
        // 최적화하지 않은 빌드를 다른 시험과 함께 돌리면 몇 초가 걸린다. 경우의 수가 곱으로 늘어난 것만 잡는다.
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
    }
}
