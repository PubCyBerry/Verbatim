//! 마음을 바꾼 말에서 마지막에 정한 것만 남긴 글을 만든다.
//!
//! "금요일 오후에 만나자. 아 잠깐만, 월요일 오전이 낫겠다."에서 앞의 정한 말, 까닭, 뒤의 정한 말을 나누고, 뒤에서 바꾼 것을 앞에서 찾아
//! 짝짓는다. 짝이 없는 앞의 내용은 남긴다. 잊은 일을 더한 말("아 맞다, 일요일에는")이면 만들지 않는다.

use std::ops::Range;

use super::{
    align::{same, sentence},
    mirror::mirrors,
    spare::{is_becoming, is_doing, is_filler, light},
    tok::Tok,
};
use crate::{
    refine::words::{has_hangul, same_josa},
    rewrite::facts::Value,
};

/// 고쳐 말한다는 신호의 세기. 약한 것은 다른 일을 더할 때도 쓴다.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd)]
pub enum Cue {
    /// "아 맞다", "아", "근데"
    Weak,
    /// "잠깐만", "생각해 보니까", "그냥"
    Middle,
    /// "아니다", "취소"
    Strong,
    /// 거둔 것을 다시 부르며 까닭을 댄 것
    Told,
}

fn is_cue(tok: &Tok) -> bool {
    cue(&[tok.clone(), Tok { core: "끝".to_owned(), ..tok.clone() }], 0).is_some()
        || tok.is(&["생각해", "보니까", "보니", "맞다"])
}

/// 신호가 차지하는 낱말과 세기.
pub fn cue(toks: &[Tok], at: usize) -> Option<(Range<usize>, Cue)> {
    // "10분 늦어서 죄송합니다"는 고쳐 말하는 것이 아니다.
    if at > 0 && toks[at - 1].ends_in(&["서"]) && toks[at].starts_in(&["죄송", "미안"]) {
        return None;
    }
    #[rustfmt::skip]
    const STRONG: [&str; 24] = [
        "아니", "아니다", "아니야", "아냐", "아니요", "취소", "죄송해요", "죄송합니다", "미안", "미안해", "정정", "no", "sorry", "scratch", "nope", "아닌데", "아니에요", "아니네", "아뇨", "정정할게요", "정정합니다", "됐다", "됐어", "됐고",
    ];
    #[rustfmt::skip]
    const MIDDLE: [&str; 9] = ["잠깐만", "잠깐만요", "잠깐", "잠시만요", "wait", "actually", "그냥", "instead", "oh"];
    const THOUGHT: [&[&str]; 6] = [
        &["다시", "생각해", "보니까"],
        &["다시", "생각해", "보니"],
        &["생각해", "보니까"],
        &["생각해", "보니"],
        &["on", "second", "thought"],
        &["아", "맞다"],
    ];
    let mut end = at;
    let mut found: Option<Cue> = None;
    while end < toks.len() {
        let tok = &toks[end];
        let phrase = THOUGHT.iter().find(|words| {
            toks[end..].len() >= words.len() && toks[end..].iter().zip(**words).all(|(tok, word)| tok.core == *word)
        });
        let (len, force) = match phrase {
            Some(words) => (words.len(), if words[0] == "아" { Cue::Weak } else { Cue::Middle }),
            None if tok.is(&STRONG) => (1, Cue::Strong),
            None if tok.is(&MIDDLE) => (1, Cue::Middle),
            None if tok.is(&["아", "앗", "음", "어", "근데", "that", "저", "참", "아이고"]) => {
                (1, Cue::Weak)
            }
            None => break,
        };
        found = Some(found.map_or(force, |before| if force > before { force } else { before }));
        end += len;
    }
    found.filter(|_| end > at && end < toks.len()).map(|force| (at..end, force))
}

/// 정하거나 부탁하는 말로 끝나는지 여부. "가자", "해 줘", "낫겠다", "바꿨어"
fn decides(toks: &[Tok]) -> bool {
    #[rustfmt::skip]
    const TAILS: [&str; 32] = [
        "자", "게", "게요", "겠다", "겠어", "겠어요", "겠네", "겠네요", "겠습니다", "줘", "줘요", "주세요", "시다", "세요", "바꿨어", "바꿨어요", "정했어", "정했어요", "나아", "나아요", "좋아", "좋아요", "드려요", "드립니다", "죠", "좋겠다", "먹어요", "먹어", "나을", "봐요", "와",
        "해",
    ];
    let Some(last) = toks.last() else { return false };
    let english = |tok: &Tok| tok.is(&["let's", "make", "do", "better", "i'll", "instead", "change", "it's"]);
    last.ends_in(&TAILS) || toks.iter().any(english) || toks.iter().any(|tok| tok.starts_in(&["충분", "낫겠", "나을"]))
}

/// 뒤의 말이 앞의 것에 더한 말인지 여부.
pub fn adds(toks: &[Tok]) -> bool {
    toks.iter().any(|tok| {
        tok.is(&["둘", "모두", "다", "전부", "합쳐서", "both", "too", "also", "더", "각각", "또", "나머지", "나머지는"])
    }) || toks.windows(2).any(|pair| pair[0].core == "as" && pair[1].core == "well")
        || toks.iter().any(|tok| matches!(tok.josa(), "도" | "에도" | "한테도" | "에게도" | "으로도" | "로도"))
}

/// 하는 일이 정해지지 않은 말. "로 하자", "가 낫겠다"
pub fn is_generic(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const WORDS: [&str; 26] = [
        "낫", "나아", "나을", "충분", "같아", "좋", "바꿔", "바꿨", "바꾸", "변경", "do", "better", "let's", "make", "instead", "it's", "is", "더", "빠르겠", "줘", "주세요", "보자", "편하겠", "넓겠", "works", "fine",
    ];
    is_doing(tok) || is_becoming(tok) || tok.starts_in(&WORDS)
}

/// "회색이요"의 "회색"
fn named(tok: &Tok) -> Option<&str> {
    ["이요", "이에요", "예요", "이야", "입니다"]
        .iter()
        .find_map(|tail| tok.core.strip_suffix(tail))
        .filter(|stem| !stem.is_empty())
}

/// 값이나 이름처럼 바꿀 수 있는 말인지 여부.
pub fn is_item(tok: &Tok) -> bool {
    (!light(tok) || tok.is(&["first", "second", "third"]))
        && !is_cue(tok)
        && !is_generic(tok)
        && !tok.denies()
        && !tok
            .is(&["이", "그", "저", "아직", "이미", "벌써", "진짜", "정말", "걸로", "다시", "i'll", "i", "we", "you"])
        && (tok.value.is_some() || !tok.is_verb() || named(tok).is_some())
}

/// 영어로 말한 시각인지 여부. "noon", "3"
fn hour(tok: &Tok) -> bool {
    let valued = matches!(tok.value, Some(Value::Number { .. } | Value::Time { .. }));
    tok.is(&["noon", "midnight"]) || tok.core.is_ascii() && valued
}

/// 같은 갈래의 것인지 여부. 때는 때끼리, 장소는 장소끼리 바꾼다.
pub fn rivals(old: &Tok, new: &Tok) -> bool {
    // "세 시부터, 아니 네 시까지"
    let ranged = |tok: &Tok| ["부터", "까지"].into_iter().find(|josa| tok.josa().ends_with(josa));
    if old.value.is_some() && ranged(old) != ranged(new) && ranged(new).is_some() {
        return false;
    }
    // "at ten"과 "at noon"

    if hour(old) && hour(new) && (old.is(&["noon", "midnight"]) || new.is(&["noon", "midnight"])) {
        return true;
    }
    match (&old.value, &new.value) {
        (Some(Value::Number { unit: a, .. }), Some(Value::Number { unit: b, .. })) => {
            a == b || a.is_empty() || b.is_empty()
        }
        (Some(Value::Day(a)), Some(Value::Day(b))) => {
            let half = |day: &str| matches!(day, "오전" | "오후");
            half(a) == half(b)
        }
        (Some(a), Some(b)) => std::mem::discriminant(a) == std::mem::discriminant(b),
        (None, None) => {
            let role = |tok: &Tok| same_josa(tok.josa()).to_owned();
            let (a, b) = (role(old), role(new));
            // "피자로 하자", "홍대가 낫겠다"는 앞에서 어떤 조사였는지와 상관없다.
            // "이 파일"은 "이하늘 대리한테"로 바꿀 수 있는 것이 아니다.
            if ["에게", "한테", "께"].contains(&b.as_str()) && a != b {
                return false;
            }
            let place = ["를", "가", "로", "에", "에서"].contains(&a.as_str());
            a == b || a.is_empty() || b.is_empty() || place && ["로", "가"].contains(&b.as_str())
        }
        _ => false,
    }
}

/// 바로 이어서 고쳐 말한 것인지 여부. 앞의 것에 조사가 없거나 뒤의 것과 같다.
fn swaps(old: &Tok, new: &Tok) -> bool {
    let role = |tok: &Tok| same_josa(tok.josa()).to_owned();
    let (a, b) = (role(old), role(new));
    let ranged = ["부터", "까지"].contains(&b.as_str());
    is_item(new) && rivals(old, new) && a != "는" && (a == b || a.is_empty() && !ranged && b != "는")
}

/// 신호 `cue`의 뒤가 고친 말인지 여부. 고르게 묻거나, 더하거나, 사과하고 다른 말을 한 것이 아니어야 한다.
fn settles(said: &[Tok], old: usize, cue: &Range<usize>) -> bool {
    let rest = &said[cue.end..sentence(said, cue.end).end];
    let asks = rest.iter().any(|tok| tok.mark == Some('?'));
    // "10분 죄송합니다. 5분 뒤에 도착해요."
    let sorry = said[cue.clone()].iter().any(|tok| tok.starts_in(&["죄송", "미안"]));
    let plain = !sorry || rest.len() < 2 || !said[old].josa().is_empty();
    !asks && !adds(rest) && plain
}

/// 마지막에 정한 것만 남긴 글들. 여러 번 바꿨으면 차례로 만든다.
pub fn turns(said: &[Tok]) -> Vec<Vec<Tok>> {
    const MOST: usize = 60;
    let mut out: Vec<Vec<Tok>> = Vec::new();
    let mut at = 0;
    let mut waiting = vec![said.to_vec()];
    while at < waiting.len() && out.len() < MOST {
        let made = [mirrors(&waiting[at]), once(&waiting[at])].concat();
        if at < 8 {
            waiting.extend(made.iter().cloned());
        }
        out.extend(made);
        at += 1;
    }
    out
}

/// "아"로 말을 돌려 값을 다시 정했는데, 답 `new`가 "아"만 빼고 두 값을 모두 남겼는지 여부.
pub fn keeps_both(said: &[Tok], new: &[Tok]) -> bool {
    // "견적서 보내고 … 아 그 견적서는 보내지 마"에서 "아"가 빠지면 보내라는 말과 보내지 말라는 말이 부딪힌다.
    let clash = (1..said.len()).any(|at| {
        let turns = said[at].is(&["아", "앗", "아차", "근데", "잠깐만", "아니"]);
        let kept = |word: &str| new.iter().filter(|tok| tok.core == word).count();
        let lost = turns && kept(&said[at].core) < said.iter().filter(|tok| tok.core == said[at].core).count();
        lost && (at + 1..said.len().min(at + 8)).any(|i| {
            let stops = said[i].ends_in(&["지"]) && said.get(i + 1).is_some_and(Tok::denies);
            let deed = |tok: &Tok| tok.is_verb() && same(tok, &said[i]) && !tok.ends_in(&["지"]);
            stops && said[..at].iter().any(deed) && new.iter().any(deed)
        })
    });
    if clash {
        return true;
    }
    const TURNS: [&str; 4] = ["아", "앗", "아차", "아이고"];
    let values = |toks: &[Tok]| toks.iter().filter(|tok| tok.value.is_some()).count();
    (1..said.len().saturating_sub(1)).any(|at| {
        if !said[at].is(&TURNS) || !said[at - 1].closes() || new.iter().any(|tok| tok.is(&TURNS)) {
            return false;
        }
        let mut kept = Vec::new();
        replace(said, sentence(said, at - 1).start..at, at + 1, Cue::Weak, &mut kept);
        kept.iter().any(|kept| values(kept) < values(said))
    })
}

fn once(said: &[Tok]) -> Vec<Vec<Tok>> {
    let mut out = Vec::new();
    let mut after_cue = 0;
    for at in 1..said.len() {
        // "영화 볼까 하다가 전시회로 정했어"
        if said[at - 1].is(&["하다가", "했는데", "했다가"]) && at > 1 && said[at - 2].ends_in(&["까"]) {
            replace(said, sentence(said, at - 1).start..at - 1, at, Cue::Strong, &mut out);
        }
        // "퀵 부를게 됐다 그냥 내가 가져다줄게", "never mind just get me a coke"
        let quits = said[at].is(&["됐다", "됐어"]) && (said[at - 1].closes() || said[at - 1].mark.is_some());
        let minds = at + 1 < said.len() && said[at].is(&["never"]) && said[at + 1].is(&["mind"]);
        if quits || minds {
            let mut from = if minds { at + 2 } else { at + 1 };
            from = from.min(said.len() - 1);
            from = cue(said, from).map_or(from, |(range, _)| range.end);
            let new = from..sentence(said, from).end;
            if decides(&said[new.clone()]) || minds {
                // "Oh wait never mind"는 그것만으로 한 문장이다.
                let here = sentence(said, at - 1).start;
                let bare = here > 0 && said[here..at].iter().all(is_cue);
                let start = if bare { sentence(said, here - 1).start } else { here };
                out.push([&said[..start], &said[new.start..]].concat());
            }
        }
        let before = &said[at - 1];
        // 하다 만 말("잡 생각해 보니까")과, 부호가 없는 영어의 "wait no"
        let broken = before.core.chars().count() == 1 && before.josa().is_empty() && before.value.is_none();
        let turned = before.core.is_ascii() && matches!(cue(said, at), Some((_, Cue::Strong)));
        let paused = before.mark.is_some() || before.closes() || before.is_verb() || broken || turned;
        // "2시 아니 2시 반에", "라면 아니 우동"
        if is_item(&said[at - 1])
            && !(at == 1 && said[0].value.is_none())
            && let Some((range, Cue::Strong)) = cue(said, at)
            && swaps(&said[at - 1], &said[range.end])
            && settles(said, at - 1, &range)
        {
            out.push([&said[..at - 1], &said[range.end..]].concat());
        }
        if paused
            && at >= after_cue
            && let Some((range, force)) = cue(said, at)
        {
            after_cue = range.end;
            let from = sentence(said, at - 1).start;
            replace(said, from..range.start, range.end, force, &mut out);
        }
        // 신호 없이 문장을 맺고 다시 정한 말. "6시에 깨워 줘. 내일 쉬는 날이네. 9시에 깨워 줘."
        if said[at - 1].closes() && cue(said, at).is_none() {
            replace(said, sentence(said, at - 1).start..at, at, Cue::Weak, &mut out);
        }
        // "민수한테 보내, 민수 말고 지수한테 보내 줘"
        if said[at].is(&["말고"]) && at + 1 < said.len() {
            let here = sentence(said, at).start;
            // "파란색으로 주문해 주세요. 파란색 말고 회색이요."
            let from = if here + 1 >= at && here > 0 { sentence(said, here - 1).start } else { here };
            let repeated = (from..at.saturating_sub(1)).any(|i| same(&said[i], &said[at - 1]));
            if repeated {
                replace(said, from..at - 1, at + 1, Cue::Strong, &mut out);
            }
        }
    }
    out
}

/// `old`에서 정한 것을 `from`부터의 말로 바꾼 글을 만든다. `from`부터의 문장이 까닭이면 그다음 문장이 새로 정한 말이다.
fn replace(said: &[Tok], old: Range<usize>, from: usize, force: Cue, out: &mut Vec<Vec<Tok>>) {
    let first = sentence(said, from);
    let first = from..first.end;
    if first.is_empty() || old.is_empty() {
        return;
    }
    let mut tries = vec![(from..from, first.clone(), false)];
    let mut told = Vec::new();
    let from_cue = from;
    // "수요일은 제가 외근이라 목요일 2시로 할게요", "the twelfth is a recital so make it the nineteenth"
    #[rustfmt::skip]
    const BECAUSE: [&str; 11] = ["고", "고요","니까", "니까요", "이라", "라서", "아서", "어서", "해서", "여서", "거든요"];
    for at in first.start..first.end - 1 {
        let ends = said[at].value.is_none() && said[at].ends_in(&BECAUSE);
        let so = said[at + 1].is(&["so"]);
        let from = if so { at + 2 } else { at + 1 };
        let from = cue(said, from.min(said.len() - 1)).map_or(from, |(range, _)| range.end);
        // 거둔 것을 다시 부르지 않는 까닭은 빼면 안 된다.
        let calls = said[first.start..=at].iter().any(|tok| {
            tok.starts_in(&["그날", "그때", "거기", "그건"])
                || said[old.clone()].iter().any(|old| is_item(old) && same(old, tok))
        });
        // "아 채원이 못 온다니까 5명"처럼 값만 다시 말했으면 까닭이 무엇이든 거둔 것이다. 신호가 분명할 때도 같다.
        let only = from < first.end && said[from..first.end].iter().all(|tok| tok.value.is_some() || light(tok));
        let turned = matches!(cue(said, at + 1), Some((_, turned)) if turned >= Cue::Middle);
        let clear = (force >= Cue::Middle || turned || old.end < from_cue)
            && said[at].ends_in(&["니까", "아서", "어서", "해서"]);
        // "이사님도 오시니까 아 4시로"의 까닭은 거두기 전에 한 말에 든다.
        let early = cue(said, at + 1).is_some() && !said[at + 1].is(&["그냥"]);
        if (ends || so) && (calls || (only || clear) && !early) && from < first.end {
            told.push(from);
            tries.push((first.start..at + 1, from..first.end, false));
        }
    }
    if first.end < said.len() {
        // "생각해 보니까 5층이 더 넓겠다. 5층으로 해 줘."
        let second = sentence(said, first.end);
        let reason = &said[first.clone()];
        let promises = tells_deed(reason);
        if reason.len() < 8 && reason.last().is_none_or(|tok| tok.mark != Some('?')) {
            // 신호가 새 문장의 앞에 한 번 더 있을 수 있다. "그냥 초밥 먹자."
            let start = cue(said, second.start).map_or(second.start, |(range, _)| range.end.min(second.end));
            tries.push((first, start..second.end, promises));
        }
    }
    for (reason, new, stays) in tries {
        let force =
            if !reason.is_empty() && reason.end <= new.start && told.contains(&new.start) && force >= Cue::Middle {
                Cue::Told
            } else {
                force
            };
        let rest = &said[new.end..];
        let next = if rest.is_empty() { rest } else { &said[sentence(said, new.end)] };
        if !adds(&said[new.clone()]) && !next.iter().take(3).any(|tok| tok.is(&["둘", "다", "모두", "전부", "both"]))
        {
            let stays = stays || !reason.is_empty() && tells_deed(&said[reason.clone()]);
            merge(said, old.clone(), reason, new, (force, stays), out);
        }
    }
}

/// 까닭이 아니라 다른 일을 말한 것인지 여부. "4시에 치과 가야 돼", "우산도 챙겨", "and bring the keys"
pub fn tells_deed(why: &[Tok]) -> bool {
    #[rustfmt::skip]
    const STATES: [&str; 22] = [
        "is", "it's", "that's", "are", "was", "were", "has", "have", "had", "got", "will", "can't", "won't", "isn't", "she's", "he's", "they're", "we're", "i'm", "there's", "closes", "needs",
    ];
    let must = |pair: &[Tok]| {
        pair[0].ends_in(&["야"]) && !pair[0].ends_in(&["이야", "거야"]) && (is_doing(&pair[1]) || is_becoming(&pair[1]))
    };
    why.iter().any(|tok| {
        tok.requests()
            || tok.is(&["챙겨", "가져와", "사와"])
            || tok.ends_in(&["게", "게요", "겠습니다", "야겠다", "야겠어", "야겠네", "야겠어요", "자"])
    }) || why.windows(2).any(must)
        || why.iter().all(|tok| tok.core.is_ascii()) && !why.iter().any(|tok| tok.is(&STATES))
}

/// 까닭 `why`가 거둔 것을 다시 부르는지 여부.
fn calls_back(before: &[Tok], why: &[Tok]) -> bool {
    why.iter().any(|tok| before.iter().any(|old| is_item(old) && same(old, tok)))
}

fn merge(
    said: &[Tok],
    old: Range<usize>,
    reason: Range<usize>,
    new: Range<usize>,
    (force, stays): (Cue, bool),
    out: &mut Vec<Vec<Tok>>,
) {
    // "해운대로 잡 생각해 보니까 … 광안리로 잡자"의 "잡"은 하다 만 말이다.
    let cut = said[old.end - 1].core.chars().count() == 1
        && !said[old.end - 1].requests()
        && said[old.end - 1].mark.is_none()
        && old.len() > 1
        && said[new.clone()].iter().any(|tok| tok.is_verb() && tok.core.starts_with(&said[old.end - 1].core));
    let whole = &said[old.clone()];
    let old = if cut { old.start..old.end - 1 } else { old };
    let (before, after) = (&said[old.clone()], &said[new.clone()]);
    // 묻고 대답한 말이거나 둘 가운데 고르게 한 말이다. "세 시에 와? 아니, 네 시에 와.", "월요일이야 아니 화요일이야?"
    let wonders = |tok: &Tok| {
        let end = tok.core.trim_end_matches('요').strip_suffix('까').and_then(|rest| rest.chars().last());
        end.is_some_and(|c| crate::refine::words::is_hangul(c) && (c as u32 - 0xac00) % 28 == 8)
    };
    let asked = |toks: &[Tok]| toks.iter().any(|tok| tok.mark == Some('?'));
    if asked(before) && !before.iter().any(wonders) && has_hangul(&before[0].core)
        || asked(after) && !asked(before)
        || after.iter().any(wonders)
    {
        return;
    }
    // 영어로 고쳐 말하는 사이에 낀 우리말은 다른 일이다. "Let's order pizza. 우산도 챙겨. Wait, let's order noodles."
    let foreign = |toks: &[Tok]| toks.iter().all(|tok| tok.core.is_ascii());
    if foreign(after) && before.iter().all(|tok| !tok.core.is_ascii()) && after.iter().any(|tok| tok.value.is_none()) {
        return;
    }
    let same_deed =
        after.iter().any(|tok| tok.is_verb() && !is_generic(tok) && before.iter().any(|old| same(old, tok)));
    // 영어는 동사를 가리지 못하므로 같은 낱말이 있는지로 본다. "Call me at ten", "Call me at noon"
    let same_deed = same_deed
        || after.iter().any(|tok| {
            tok.core.is_ascii()
                && is_item(tok)
                && !tok.is(&["me", "my"])
                && tok.value.is_none()
                && before.iter().any(|old| same(old, tok))
        });
    let short = after.iter().filter(|tok| !is_filler(tok)).count() < 4;
    let only_value = after.iter().all(|tok| tok.value.is_some() || is_filler(tok));
    // "엄마, 아니 이것 좀 봐"
    if before.len() == 1 && before[0].value.is_none() && before[0].josa().is_empty() {
        return;
    }
    let doubts = before.iter().any(wonders);
    // 이미 한 일이나 못 한다는 말은 뒤의 말로 거둔 것이 아니다. "피자 시켰어. … 치킨 시킬게."
    let done = |toks: &[Tok]| toks.iter().rfind(|tok| tok.is_verb() || tok.is_surely_verb()).is_some_and(Tok::past);
    let denied = |toks: &[Tok]| toks.iter().any(Tok::denies);
    if force < Cue::Strong && !doubts && (done(before) && !done(after) || denied(before)) {
        return;
    }
    let settled =
        decides(after) || only_value || force == Cue::Told || force == Cue::Strong && !doubts && (same_deed || short);
    let again = !settled && force != Cue::Weak && same_deed && after.iter().all(|tok| tok.core.is_ascii());
    if !settled && !again {
        return;
    }
    // 새로 정한 것마다 앞에서 바뀐 것을 찾는다.
    let items: Vec<usize> = (0..after.len()).filter(|&i| is_item(&after[i])).collect();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut extra = 0;
    for &i in items.iter().rev() {
        let tok = &after[i];
        if before.iter().any(|old| same(old, tok)) {
            continue;
        }
        // "정유나 주임한테"의 짝을 찾았으면 "정유나"의 짝도 그 앞에 있다.
        let beside = pairs.iter().find(|(_, new)| *new == i + 1).map(|(old, _)| *old).filter(|_| tok.josa().is_empty());
        let near = (0..before.len()).rev().filter(|k| beside.is_none_or(|next| k + 1 == next)).find(|&k| {
            let free = !pairs.iter().any(|(old, _)| *old == k) && !after.iter().any(|new| same(new, &before[k]));
            free && is_item(&before[k]) && rivals(&before[k], tok)
        });
        // "the bus"와 "you"처럼 자리가 다른 영어 낱말은 바꾼 것이 아니다.
        let fits = |k: usize| {
            let run =
                |toks: &[Tok], at: usize| toks[..at].iter().rposition(|tok| !is_item(tok)).map_or(0, |last| last + 1);
            let head = |toks: &[Tok], at: usize| {
                toks[..at].iter().rfind(|tok| !tok.is(&["a", "an", "the", "it", "my"])).map(|tok| tok.core.clone())
            };
            let made = after[..run(after, i)]
                .iter()
                .all(|tok| tok.is(&["make", "it", "let's", "do", "the", "a", "so", "just", "get", "on", "in", "at"]));
            let ascii = tok.core.is_ascii() && tok.value.is_none();
            !ascii
                || made
                || head(before, run(before, k)) == head(after, run(after, i))
                || pairs.iter().any(|(old, new)| (*old, *new) == (k + 1, i + 1))
        };
        match near.filter(|&k| fits(k)) {
            Some(k) => pairs.push((k, i)),
            None => extra += 1,
        }
    }
    // "배달 시킬까 했는데 그냥 나가서 먹자", "수진이한테 부탁할까? 아니다 내가 할게."
    let wondered = before.iter().any(wonders);
    let gives_up = wondered && before.iter().filter(|tok| is_item(tok)).count() < 2;
    let switches = force >= Cue::Strong && extra == 1 && decides(after);
    let contrasts = pairs.iter().any(|&(k, i)| {
        let topic = |tok: &Tok| matches!(tok.josa(), "은" | "는" | "에는" | "에서는");
        topic(&after[i]) || topic(&before[k]) && after[i].josa().is_empty()
    });
    // "on Sundays it opens at 11"처럼 다른 것을 더한 말이면 바꾼 것이 아니다.
    let hours = pairs.iter().all(|&(k, i)| hour(&before[k]) || hour(&after[i]));
    if again && (extra > 0 || !hours) {
        return;
    }
    if contrasts || pairs.is_empty() && !gives_up && !switches {
        return;
    }
    // 잊은 일이 떠올랐을 때도 쓰는 신호이면, 새 낱말 없이 값만 바꾸고 같은 일을 말할 때만 고친 것으로 본다.
    let by_name = pairs.iter().any(|&(k, _)| before[k].value.is_none());
    // "앞자리로 해 줘"처럼 바꾼 것만 말했으면 하던 일을 바꾼 것이다.
    let only_swaps = extra == 0
        && (0..after.len())
            .all(|i| pairs.iter().any(|(_, new)| *new == i) || light(&after[i]) || is_generic(&after[i]));
    let same_deed = same_deed || only_swaps;
    if force == Cue::Weak && !wondered && (extra > 0 || by_name && (reason.is_empty() || !same_deed)) {
        return;
    }
    // 다른 일을 말하면 바꾼 것이 아니다. "7시에 깨워 줘. 8시에 전화해 줘."
    let new_deed = |tok: &Tok| tok.is_verb() && !is_generic(tok) && !whole.iter().any(|old| same(old, tok));
    if force < Cue::Strong && !wondered && after.iter().any(new_deed) {
        return;
    }
    // 신호가 약하면 사이의 말이 까닭이어야 한다. "서울역에서 내려"나 "거실은 넓지"는 까닭이 아니다.
    let why = &said[reason.clone()];
    let cued = old.end < reason.start || reason.is_empty() && old.end < new.start;
    if force < Cue::Strong && !wondered && !why.is_empty() {
        #[rustfmt::skip]
        const WHYS: [&str; 22] = [
            "겠다", "겠네", "겠네요", "겠어", "겠어요", "네", "네요", "구나", "니까", "라서", "어서", "아서", "해서", "여서", "이라", "대", "대요", "데", "데요", "다네", "래", "거든",
        ];
        let plain = why.last().is_some_and(|tok| tok.ends_in(&["지", "지요", "죠"]) || tok.past());
        let explains = why.last().is_some_and(|tok| tok.ends_in(&WHYS) || tok.core.is_ascii())
            || denied(why)
            || !plain && calls_back(before, why);
        let recalls = why.iter().any(|tok| tok.ends_in(&["지", "지요", "죠", "어", "아"])) && cued;
        if !explains && !recalls {
            return;
        }
    }
    // "우유도 없지. 우유 사 와."는 우유를 더한 것이다.
    let too = why
        .iter()
        .filter(|tok| matches!(tok.josa(), "도" | "에도" | "한테도"))
        .any(|tok| after.iter().any(|new| new.stem() == tok.stem()));
    // 살 것이나 시킬 것은 바꾸지 않고 더할 때가 많다.
    let gathers = |tok: &Tok| tok.is(&["사", "와", "가져와", "챙겨", "챙겨와", "시켜", "시킬게", "주문해"]);
    let more = by_name && before.iter().any(gathers) && after.iter().any(gathers) && !calls_back(before, why);
    if force < Cue::Strong && !wondered && (too || more) {
        return;
    }
    // "10시에 전화 주세요. 2시에 전화 주세요."를 합치며 "전화 전화"를 만들지 않는다.
    let doubles = |toks: &[Tok]| toks.windows(2).filter(|two| two[0].core == two[1].core).count();
    let doubled = doubles(said);
    let mut push = |middle: Vec<Tok>| {
        if doubles(&middle) > doubled {
            return;
        }
        for keeps in [false, true] {
            if keeps && reason.is_empty() || stays && !keeps {
                continue;
            }
            for first in [true, false] {
                if !keeps && !first {
                    continue;
                }
                let kept = if keeps { &said[reason.clone()] } else { &[][..] };
                let (a, b) = if first { (kept, &middle[..]) } else { (&middle[..], kept) };
                out.push([&said[..old.start], a, b, &said[new.end..]].concat());
            }
        }
    };
    // 짝이 없는 앞의 내용은 남기고, 앞에서 하려던 일은 뒤의 말로 바꾼다.
    let asks = |toks: &[Tok]| toks.iter().any(Tok::requests);
    let covered = |k: usize| pairs.iter().any(|(old, _)| *old == k) || after.iter().any(|new| same(new, &before[k]));
    let tail = before.iter().rposition(is_item).map_or(0, |at| at + 1);
    let drops = |k: usize| {
        let tok = &before[k];
        covered(k)
            || light(tok)
            || is_generic(tok)
            || k >= tail && (tok.is_verb() || tok.is(&["사"]))
            || wondered && tok.is_verb()
            || gives_up
            || tok.core.is_ascii() && k < 3 && !is_item(tok)
            || tok.core.is_ascii() && tok.is(&["meet", "get", "have", "go"]) && !same_deed
    };
    if !asks(before) || asks(after) || gives_up || same_deed {
        let left: Vec<Tok> = (0..before.len()).filter(|&k| !drops(k)).map(|k| before[k].clone()).collect();
        let lead = after.iter().take_while(|tok| tok.is(&["make", "it", "let's", "do", "so"])).count();
        if lead > 0 {
            push([left.clone(), after[lead..].to_vec()].concat());
        }
        push([left, after.to_vec()].concat());
        // 하던 일을 그대로 두고 바꾼 것만 바꾼 것. "Let's do the retro on Wednesday at two"
        let plain: Vec<Tok> = (0..before.len()).filter(|&k| !covered(k)).map(|k| before[k].clone()).collect();
        if plain.iter().any(|tok| tok.core.is_ascii()) {
            push([plain, after.to_vec()].concat());
        }
    }
    // 앞의 말에서 바뀐 것만 새것으로 바꾼다. 뒤의 말에 남는 내용이 없어야 한다.
    let spent = |i: usize| {
        let tok = &after[i];
        pairs.iter().any(|(_, new)| *new == i)
            || light(tok)
            || is_generic(tok)
            || tok.is_verb()
                && tok.ends_in(&["자", "게", "게요", "다", "요", "줘"])
                && before.iter().any(|old| same(old, tok))
            || before.iter().any(|old| same(old, tok))
    };
    if !pairs.is_empty() && extra == 0 && (0..after.len()).all(spent) {
        let swap = |k: usize| {
            let Some(&(_, i)) = pairs.iter().find(|(old, _)| *old == k) else { return before[k].clone() };
            let (old, new) = (&before[k], &after[i]);
            // 조사와 부호는 앞의 것이다.
            let core = format!(
                "{}{}",
                if new.value.is_some() { new.stem() } else { named(new).unwrap_or(new.stem()) },
                if new.core.is_ascii() { "" } else { old.josa() }
            );
            Tok { core, mark: old.mark, last: old.last, line: old.line, ..new.clone() }
        };
        let swapped: Vec<Tok> = (0..before.len()).map(swap).collect();
        // 하려던 일을 뒤의 말로 바꾼 것. "토요일에 등산 갈래? 일요일에 가자."
        let last = after.iter().rposition(|tok| pairs.iter().any(|&(_, i)| after[i].core == tok.core)).unwrap_or(0);
        let ending = after[last + 1..].to_vec();
        // "월요일 오전에 낫겠다"는 말이 되지 않는다.
        if !ending.first().is_some_and(|tok| tok.starts_in(&["낫", "나아", "나을", "좋", "충분"])) {
            push([swapped[..tail].to_vec(), ending].concat());
        }
        push(swapped);
    }
}
