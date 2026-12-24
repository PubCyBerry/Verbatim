//! 앞의 말을 거둔 것이 분명한지 본다. "아침에 약 먹어. 아침에는 두 알이야. 저녁에 약 먹어."는 둘 다 하라는 말이다.
//!
//! 까닭만 듣고는 앞의 것을 거둔 것인지 앞의 일을 설명한 것인지 가를 수 없다. 거둔다는 신호가 있고, 바로 이어 새로 정한 말이 오고, 앞에서
//! 하려던 일이 거기에 다시 있어 빠진 것이 거둔 값뿐일 때만 거둔 것으로 본다. 하루 일과나 약 먹는 시간이 사라지는 것이 맞는 답을 버리는 것보다
//! 해롭다.

use super::{
    align::{same, sentence},
    spare::{is_filler, light},
    tok::Tok,
    turn::{cue, is_generic},
};
use crate::rewrite::facts::Value;

/// `said`에서 거둔 말을 뺀 글이 `kept`일 때, 거둔 것이 분명한지 여부.
pub fn is_clear(said: &[Tok], kept: &[Tok]) -> bool {
    let alike = |(a, b): &(&Tok, &Tok)| a.raw == b.raw;
    let head = said.iter().zip(kept).take_while(alike).count();
    let tail = said[head..].iter().rev().zip(kept[head.min(kept.len())..].iter().rev()).take_while(alike).count();
    // 바뀐 곳이 있는 문장부터 새로 정한 문장까지
    let from = sentence(said, head.min(said.len() - 1)).start;
    let to = sentence(said, (said.len() - tail).min(said.len() - 1)).end;
    let from_kept = from.min(kept.len());
    let left = &kept[from_kept..kept.len().saturating_sub(said.len() - to).max(from_kept)];
    (from + 1..to).any(|at| settles(&said[from..to], at - from, left))
}

/// 거둔다는 신호가 차지하는 낱말의 수.
fn signal(toks: &[Tok], at: usize) -> Option<usize> {
    #[rustfmt::skip]
    const TURNS: [&str; 30] = [
        "아니", "아니다", "아니야", "아니에요", "아니네", "아냐", "아니요", "아뇨", "취소", "정정", "정정할게요", "정정합니다", "됐다", "됐어", "됐고", "잠깐만", "잠깐만요", "잠깐", "잠시만요", "생각해", "보니까", "보니", "그냥",
        "wait", "actually", "no", "nope", "scratch", "thought", "instead",
    ];
    // 부탁하기 전에도 하는 말이라 값을 고쳤을 때만 본다. "물 주세요. 죄송합니다 냅킨 주세요."
    const SORRY: [&str; 5] = ["죄송해요", "죄송합니다", "미안", "미안해", "sorry"];
    let pair =
        |first: &[&str], second: &[&str]| toks[at].is(first) && toks.get(at + 1).is_some_and(|tok| tok.is(second));
    let phrase = pair(&["i"], &["mean"])
        || pair(&["never"], &["mind"])
        || pair(&["scratch"], &["that"])
        || pair(&["다시", "지금", "이제"], &["보니까", "보니"]);
    if phrase {
        return Some(2);
    }
    // "7시 말고 7시 반에", "민수한테 보내, 민수 말고 지수한테"
    let before = &toks[at - 1];
    let again = before.value.is_some() || toks[..at - 1].iter().any(|tok| tok.stem() == before.stem());
    if gives_up(toks, at) || toks[at].is(&["말고"]) && again && !toks[at].closes() {
        return Some(1);
    }
    let (range, _) = cue(toks, at)?;
    let words = &toks[range.clone()];
    let has = |list: &[&str]| words.iter().any(|tok| tok.is(list));
    // "두 판 아 세 판"처럼 같은 단위의 수를 바로 고친 것. 시각은 두 번 할 일일 수 있고, "3번 문제"의 "3번"은 수가 아니라 이름이다.
    const NAMES: [&str; 7] = ["번", "층", "호", "동", "관", "호선", "반"];
    let unit = |tok: &Tok| match &tok.value {
        Some(Value::Number { unit, .. }) if !unit.is_empty() && !NAMES.contains(&unit.as_str()) => Some(unit.clone()),
        _ => None,
    };
    let recounted = || {
        let new = toks.get(range.end).and_then(unit);
        new.is_some() && toks[..at].iter().any(|old| unit(old) == new)
    };
    let valued = || toks.get(range.end).is_some_and(|tok| tok.value.is_some());
    (has(&TURNS) || has(&SORRY) && valued() || words[0].is(&["아", "앗"]) && !has(&["맞다"]) && recounted())
        .then_some(range.len())
}

/// "버스 탈까 하다가"
fn gives_up(toks: &[Tok], at: usize) -> bool {
    toks[at].is(&["하다가", "했다가"]) && toks[at - 1].ends_in(&["까"])
}

/// `gone`의 `at`에 거둔다는 신호가 있고, 그 앞에서 빠진 것이 거둔 값뿐인지 여부. `left`는 거둔 말을 뺀 글에서 같은 자리다.
fn settles(gone: &[Tok], at: usize, left: &[Tok]) -> bool {
    let Some(len) = signal(gone, at) else { return false };
    let (old, new) = (&gone[..at], &gone[(at + len).min(gone.len())..]);
    // "7시 말고 8시 10분 거요 도착하면"의 새로 정한 말은 "거요"까지다.
    let new = match new.iter().position(Tok::closes) {
        Some(end) if gone[at].is(&["말고"]) => &new[..=end],
        _ => new,
    };
    let kept = |tok: &Tok| left.iter().any(|other| same(tok, other));
    // 신호와 새로 정한 말 사이에 다른 말이 있으면, 신호가 그 말에만 걸릴 수 있다. "앞문 잠가. 아니다 내 열쇠는 여기 있네. 뒷문 잠가."
    let empty = |tok: &Tok| light(tok) || is_filler(tok) || is_generic(tok);
    let between = new.iter().rev().skip(1).any(Tok::closes) || new.iter().any(|tok| !kept(tok) && !empty(tok));
    // 거둔 요일이나 시각을 바로 다시 부르며 한 말은 까닭이다.
    let when = |tok: &Tok| matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }));
    let lost: Vec<&Tok> = old.iter().filter(|tok| !kept(tok) && !empty(tok) && !tok.is_verb()).collect();
    let middle = new.iter().take_while(|tok| !kept(tok) || empty(tok)).chain(new.iter().take(4));
    let recalled = !lost.is_empty()
        && lost.iter().all(|tok| when(tok))
        && middle.into_iter().any(|tok| lost.iter().any(|lost| same(lost, tok)));
    // 다른 문장이 끼었으면 까닭으로 보이는 말도 받지 않는다. "목요일은 외근이라 금요일 2시로"처럼 한 문장으로 이어 말했을 때만 본다.
    let joined = !new.iter().rev().skip(1).any(|tok| tok.closes() || tok.ends_in(&["네", "네요", "구나", "겠다"]))
        && new.iter().any(|tok| tok.ends_in(&["이라", "이라서", "니까", "아서", "어서", "해서"]));
    if new.is_empty() || between && (!recalled || !joined) {
        return false;
    }
    let words = &gone[at..at + len];
    let quits = words.iter().any(|tok| tok.starts_in(&["취소", "정정"]) || tok.is(&["mind"])) || gives_up(gone, at);
    if !quits && !takes_place(old, words, new, left) {
        return false;
    }
    // "서울역에서 타고 아니 용산역에서 내려"의 "타고"가 사라지면 하는 일 하나가 빠진다. "해 줘"는 앞에서 하려던 일이다.
    let verb = |tok: &Tok| tok.is_verb() || tok.is_surely_verb();
    let deeds = old.iter().any(|tok| verb(tok) && !kept(tok) && !light(tok) && !is_generic(tok));
    let generic = left.iter().rfind(|tok| verb(tok) || tok.requests()).is_none_or(is_generic);
    // "잠깐만 초코로 하나 더 해 줘"
    let more = |toks: &[Tok]| toks.iter().any(|tok| tok.is(&["더", "또"]));
    (!deeds || generic || gives_up(gone, at)) && (!more(new) || more(old))
}

/// 새로 정한 말 `new`가 거둔 말 `old`와 같은 일을 다시 말하며 한 자리만 바꿨는지 여부.
///
/// "문 열고 아니 창문 닫아 줘"는 하는 일이 다르고, "앞주머니에 열쇠 넣고 아니 뒷주머니에 지갑 넣어"는 하는 일이 같아도 물건까지 다르다. 이런
/// 말의 "아니"는 앞의 일을 거둔 것인지 알 수 없다.
fn takes_place(old: &[Tok], words: &[Tok], new: &[Tok], left: &[Tok]) -> bool {
    // "앞문으로 들어가고 뒷문으로 나와"는 "들어가고"에서 나뉜다.
    let links = |tok: &Tok| tok.value.is_none() && tok.is_verb() && tok.ends_in(&["고", "고요"]);
    let because = |tok: &Tok| tok.ends_in(&["이라", "이라서", "니까", "아서", "어서", "해서"]);
    let end = old.iter().rposition(|tok| !is_filler(tok) || tok.is_verb()).map_or(0, |last| last + 1);
    let old = &old[..end];
    let Some(last) = old.last() else { return true };
    let linked = links(last) || because(last) || last.ends_in(&["서", "면서", "며"]) && last.is_verb();
    let verb = |tok: &Tok| tok.value.is_none() && (tok.is_verb() || tok.is_surely_verb());
    // "서울역에서 아니 용산역에서 내려"는 하는 일을 말하기 전에 고친 것이다.
    let english = last.core.is_ascii() && new.iter().all(|tok| tok.core.is_ascii());
    if !(linked || last.closes() || verb(last) || english) {
        return true;
    }
    let start =
        old[..old.len() - 1].iter().rposition(|tok| linked && links(tok) || tok.closes()).map_or(0, |at| at + 1);
    let old = &old[start..];
    let ends = |tok: &Tok| tok.closes() || linked && links(tok) || verb(last) && same(last, tok);
    let end = new.iter().position(ends).map_or(new.len(), |at| at + 1);
    // "목요일은 외근이라 금요일 2시로"의 새로 정한 말은 까닭 뒤에 있다.
    let from = new[..end].iter().rposition(because).filter(|at| at + 1 < end).map_or(0, |at| at + 1);
    let new = &new[from..end];
    if new.iter().any(Tok::denies) != old.iter().any(Tok::denies) {
        return false;
    }
    // "1층 불 껐고 아니 2층 불 꺼 줘"의 앞의 일은 이미 했다.
    if links(last) && last.past() && !new.iter().any(Tok::past) {
        return false;
    }
    if english {
        return swaps_in_english(old, new, left);
    }
    let own = |tok: &Tok| !light(tok) && !is_generic(tok) && !tok.requests();
    // "나가", "꺼", "갈아타"처럼 동사로 보이지 않는 말도 조사가 붙은 말 뒤에서 문장을 맺으면 하는 일이다.
    let ends = new.len() > 1
        && new.last().is_some_and(|tok| {
            // "나와"의 "와", "나가"의 "가", "만나"의 "나"는 조사가 아니다. 문장은 조사로 끝나지 않는다.
            let moves = matches!(tok.josa(), "와" | "가" | "나") || tok.is(&["나와", "가", "와"]);
            tok.value.is_none() && (moves || tok.josa().is_empty() && own(tok))
        });
    // "치워 주세요"
    const TAILS: [&str; 15] =
        ["워", "춰", "꿔", "쳐", "져", "켜", "려", "내", "둬", "꺼", "써", "여", "겨", "셔", "러"];
    let asked = |at: usize| new.get(at + 1).is_some_and(|next| next.requests()) && new[at].ends_in(&TAILS);
    // "형한테 돈 줘"의 "줘"는 부탁하는 말이 아니라 하는 일이다.
    let gives = |at: usize| {
        new[at].is(&["줘", "줘요", "주세요", "드려", "드려요"]) && at > 0 && !verb(&new[at - 1]) && !asked(at - 1)
    };
    // "둬야 해", "돌려줘"
    let must = |at: usize| {
        let next = new.get(at + 1).is_some_and(|next| next.starts_in(&["해", "돼", "되", "됩", "될", "할", "합"]));
        next && new[at].value.is_none() && new[at].ends_in(&["야"]) && !is_generic(&new[at])
    };
    let hands = |tok: &Tok| tok.ends_in(&["줘", "줘요"]) && tok.core.chars().count() > 2 && !is_generic(tok);
    let deeds: Vec<&Tok> = new
        .iter()
        .enumerate()
        .filter(|&(at, tok)| {
            own(tok) && (verb(tok) || asked(at)) || must(at) || hands(tok) || gives(at) || ends && at + 1 == new.len()
        })
        .map(|(_, tok)| tok)
        .collect();
    // "두 판 아 세 판 시켜 줘"의 앞말에는 하는 일이 없다.
    if last.value.is_none() && !deeds.is_empty() && !deeds.iter().any(|deed| old.iter().any(|tok| same(tok, deed))) {
        return false;
    }
    // "이 약은 식전에 먹고 아니 저 약은 식후에 먹어"
    let shown = |toks: &[Tok]| toks.iter().find(|tok| tok.is(&["이", "그", "저"])).map(|tok| tok.core.clone());
    if let (Some(was), Some(now)) = (shown(old), shown(words).or_else(|| shown(new)))
        && was != now
    {
        return false;
    }
    let slot = |tok: &&Tok| !is_filler(tok) && !verb(tok) && !light(tok) && !is_generic(tok);
    let other =
        |tok: &&Tok, side: &[Tok]| slot(tok) && !side.iter().any(|other| other.core == tok.core || same(other, tok));
    let lost: Vec<&Tok> = old.iter().filter(|tok| other(tok, new)).collect();
    let come: Vec<&Tok> =
        new.iter().filter(|tok| other(tok, old) && !deeds.iter().any(|deed| deed.core == tok.core)).collect();
    // 물건이나 화제가 다르면 다른 일이다. "로", "에서", "한테"가 붙은 곳이나 사람과 때, 수는 바꿀 수 있다.
    let aside = |tok: &&Tok| tok.value.is_some() || !matches!(tok.josa(), "" | "을" | "를" | "은" | "는" | "이" | "가");
    if linked && !lost.is_empty() && !come.iter().all(aside) {
        return false;
    }
    let valued = |toks: &[&Tok]| toks.iter().all(|tok| tok.value.is_some());
    lost.len().min(come.len()) < 2 || valued(&lost) && valued(&come)
}

/// "Meet me at two, no, at three"처럼 한 자리만 바꿨는지 여부. "Get on at Pine, no, get off at Maple"은 두 일이다.
fn swaps_in_english(old: &[Tok], new: &[Tok], left: &[Tok]) -> bool {
    const LEADS: [&str; 9] = ["let's", "let", "please", "i'll", "i", "can", "you", "we", "we'll"];
    const PARTICLES: [&str; 6] = ["on", "off", "in", "out", "up", "down"];
    const PLAIN: [&str; 12] = ["at", "on", "in", "to", "for", "by", "with", "from", "the", "a", "an", "my"];
    let act = |toks: &[Tok]| toks.iter().position(|tok| !tok.is(&LEADS) && !is_filler(tok));
    let (Some(was), Some(now)) = (act(old), act(new)) else { return true };
    let slot = |tok: &&Tok| !tok.is(&PLAIN) && !tok.is(&LEADS) && !light(tok) && !is_generic(tok);
    let differs = |tok: &&Tok, side: &[Tok]| slot(tok) && !side.iter().any(|other| same(other, tok));
    let (lost, come) =
        (old.iter().filter(|tok| differs(tok, new)).count(), new.iter().filter(|tok| differs(tok, old)).count());
    let valued = new.iter().all(|tok| tok.value.is_some() || !differs(&tok, old));
    if old[was].core == new[now].core {
        let next =
            |toks: &[Tok], at: usize| toks.get(at + 1).filter(|tok| tok.is(&PARTICLES)).map(|tok| tok.core.clone());
        return next(old, was) == next(new, now) && (lost.min(come) < 2 || valued);
    }
    let bare = new[now].is(&PLAIN) || new[now].value.is_some() || is_generic(&new[now]) || new[now..].len() == 1;
    // "Turn left no right at the bakery"는 "Turn"이 답에 남는다.
    bare || left.iter().any(|tok| tok.core == old[was].core)
}
