//! 마음을 바꿔 다시 말한 글에서 마지막에 정한 것만 남긴 답을 받아들일지 정한다.
//!
//! "회의실은 3층으로 잡아 줘. 생각해 보니까 5층이 더 넓겠다. 5층으로 해 줘."를 "회의실은 5층으로 잡아 줘."로 줄인 답이다. 앞의 것이 사라지는
//! 것이 맞으므로, 사라진 말이 무엇인지와 남은 것이 뒤에 말한 것인지를 본다. 답은 아래의 둘 가운데 하나여야 한다.
//!
//! - 앞 문장에서 이어진 한 덩이만 뒤 문장에서 말한 같은 구실의 말로 바꾼 것
//! - 뒤 문장 자체이거나, 앞 문장의 주제("발표는")를 뒤 문장에 붙인 것

use super::{
    Fault, is_long,
    marks::{is_question, same_signs},
    mend::is_unsure,
    parts::{Atom, Part, parts},
};
use crate::{
    refine::words::{fit_josa, has_hangul, is_hangul, same_josa},
    rewrite::{check::kind, facts::Value},
};

/// 바꾼 덩이의 가장 많은 낱말과, 앞 문장과 뒤 문장 사이의 가장 많은 말의 토막.
const LONGEST: usize = 4;
const BETWEEN: usize = 4;

pub fn check(said: &str, tidied: &str) -> Result<(), Fault> {
    if is_long(said) || is_long(tidied) {
        return Err(Fault::TooLong);
    }
    let kana = |c: char| ('ぁ'..='ヿ').contains(&c);
    if said.contains(kana) || said.contains('\n') || tidied.contains('\n') {
        return Err(Fault::Layout);
    }
    if !same_signs(said, tidied) {
        return Err(Fault::Symbol);
    }
    let (old, new) = (parts(said), parts(tidied));
    let clauses = clauses(&old);
    // 앞 문장이 어느 토막이고 뒤 문장이 어디에서 끝나는지 모두 해 본다. 그 앞과 뒤의 말은 답에 그대로 있어야 한다.
    let found = (0..clauses.len()).any(|first| {
        (first + 1..clauses.len().min(first + BETWEEN + 2)).any(|last| {
            let (before, after) = (clauses[first].0, old.len() - clauses[last].1);
            if new.len() <= before + after {
                return false;
            }
            let kept =
                same(&old[..before], &new[..before]) && same(&old[old.len() - after..], &new[new.len() - after..]);

            kept && changed(said, &old, &clauses[first..=last], &new[before..new.len() - after])
        })
    });
    let asks = tidied.contains(['?', '？']);
    if found && !asks { Ok(()) } else { Err(Fault::Mind) }
}

fn same(a: &[Part], b: &[Part]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.atoms == b.atoms)
}

/// 말이 끊긴 곳에서 나눈 토막의 자리.
fn clauses(parts: &[Part]) -> Vec<(usize, usize)> {
    let ends = parts.iter().enumerate().filter(|(at, part)| part.paused || part.ends || at + 1 == parts.len());
    let mut from = 0;
    ends.map(|(at, _)| {
        let clause = (from, at + 1);
        from = at + 1;
        clause
    })
    .collect()
}

/// 첫 토막의 말을 마지막 토막에서 바꿨다고 볼 수 있는지 여부.
fn turned(said: &str, old: &[Part], clauses: &[(usize, usize)]) -> bool {
    let (&(from, to), &(start, end)) = (&clauses[0], &clauses[clauses.len() - 1]);
    let (first, last) = (&old[from..to], &old[start..end]);
    let middle = &old[to..start];
    // 마음을 바꿨다고 알리는 말이 있어야 한다. 없으면 두 가지를 모두 하자는 말일 수 있다.
    // "국수로 할까. 비 오니까 전으로 하자."처럼 스스로 묻고 까닭을 들어 정한 말은 신호가 없어도 분명하다.
    let settles = last
        .last()
        .is_some_and(|part| ["자", "게", "게요", "죠", "줘", "주세요"].iter().any(|end| part.key.ends_with(end)));
    let decides = first.last().is_some_and(|part| part.key.ends_with('까'))
        && settles
        && last.iter().any(|part| part.key.ends_with("니까"));
    // "If you can't do Monday, wait until Tuesday."의 "wait"처럼 다른 뜻으로도 쓰는 말은 문장이 끝난 다음에 말했을 때만 신호다.
    const WEAK: [&str; 11] = ["아", "앗", "참", "아이고", "그냥", "no", "wait", "actually", "hmm", "아니", "차라리"];
    let ended = first.last().is_some_and(|part| part.ends);
    let signals = |at: usize| {
        let len = turn(old, at, end);
        // "2시에, 아 맞다, 3시에 병원 가야 돼"는 다른 일이 떠오른 것이다.
        let recalls = len == 2 && old[at + 1].key == "맞다";
        len > 1 && (ended || !recalls) || len == 1 && (ended || !WEAK.contains(&old[at].key.as_str()))
    };
    // "영희한테 부탁하자. 영희 요즘 바쁘지. 철민이한테 부탁하자."처럼 까닭을 사이에 두고 같은 틀로 다시 말했다.
    let framed = to < start
        && first.last().zip(last.last()).is_some_and(|(a, b)| a.atoms == b.atoms || first[0].atoms == last[0].atoms);
    let signaled = (to..end).any(signals);
    let turns = decides || framed || signaled;
    // "아 맞다", "잠깐만"은 잊은 일이 떠올랐을 때도 쓴다. 정하거나 부탁하는 말로 맺었을 때만 바꾼 것이다.
    let denied = (to..end).any(|at| {
        ["아니", "아냐", "아니다", "아니야", "정정", "말고", "no", "취소", "죄송해요", "죄송합니다"]
            .contains(&old[at].key.as_str())
    });
    // "Set the alarm for six"와 "Set it for seven"은 같은 말로 시작한다.
    let same_start = first[0].atoms == last[0].atoms && last.len() > 1;
    // "수민이한테 맡겨. 수민이는 늦게 오잖아. 하은이한테 맡겨."처럼 거둔 것을 다시 부르며 까닭을 대고 같은 말로 맺었다. 까닭 없이
    // "아 맞다, 수요일에 회의 있어."라고 한 것은 다른 일을 떠올린 것이다.
    let recalled = middle
        .iter()
        .any(|part| !is_light(part) && first.iter().any(|said| said.josa() != part.josa() && base(said) == base(part)));
    let same_end = recalled && last.len() > 1 && first.last().zip(last.last()).is_some_and(|(a, b)| a.atoms == b.atoms);
    let decisive = settles
        || same_start
        || same_end
        || last.last().is_some_and(|part| {
            [
                "겠습니다",
                "부탁드려요",
                "부탁드립니다",
                "부탁해요",
                "부탁해",
                "봐요",
                "봬요",
                "만나요",
                "낫겠다",
                "낫겠어",
                "낫겠네",
                "낫겠네요",
                "좋겠어요",
                "좋겠네요",
                "낫겠어요",
                "좋겠다",
                "되겠다",
                "하자",
                "이요",
                "해",
                "가",
                "와",
                "써",
                "들어",
                "instead",
                "one",
                "면",
            ]
            .iter()
            .any(|end| part.key.ends_with(end))
                || [
                    "lets", "ill", "make", "put", "book", "well", "call", "meet", "come", "send", "get", "buy",
                    "bring", "order", "give", "take", "pick", "use", "go", "start",
                ]
                .contains(&last[0].key.as_str())
                || last.iter().any(|part| ["lets", "ill", "make", "put", "book"].contains(&part.key.as_str()))
        });
    // "둘 다 와 줘"가 뒤에 있으면 앞의 것도 살아 있다.
    let both = old[end..].iter().chain(last).any(|part| {
        ["둘", "두번", "모두", "합쳐", "합쳐서", "전부", "다", "both", "either"].contains(&part.key.as_str())
    });
    let as_well = last.windows(2).any(|pair| pair[0].key == "as" && pair[1].key == "well");
    if !denied && !decisive || both || as_well {
        return false;
    }
    if is_added(first, middle, last, signaled || decides) {
        return false;
    }
    // 묻고 대답한 것일 수 있다. "Is it Tuesday? No, Wednesday."
    let answered = first.last().is_some_and(|part| part.asks && !part.key.ends_with(['까', '래']));
    if answered {
        return false;
    }
    if !turns || last.last().is_some_and(|part| part.asks) || is_question(&said[old[start].start..old[end - 1].end]) {
        return false;
    }
    let harmless = clauses[1..clauses.len() - 1].iter().all(|&(from, to)| is_reason(old, from, to, first, last));
    // 까닭에서 말한 값이 앞뒤 문장의 것이 아니면, 버렸을 때 잃는 것이 있다. "한 시간 늦게 끝난대"
    // "오전엔 수업이 있네요"의 "오전"은 까닭이다.
    let half = |part: &Part| matches!(part.value, Some(Value::Day(day)) if ["오전", "오후", "아침", "점심", "저녁", "밤", "새벽"].contains(&day));
    let known = middle
        .iter()
        .filter(|part| part.value.is_some() && !half(part))
        // "국수는 어제 먹었지"처럼 앞에서 말한 것을 두고 한 말의 "어제"는 까닭이다.
        .filter(|part| {
            !(matches!(part.value, Some(Value::Day("어제" | "그저께" | "오늘")))
                && middle
                    .iter()
                    .any(|other| first.iter().any(|said| said.value.is_none() && base(said) == base(other))))
        })
        .all(|part| first.iter().chain(last).any(|other| other.value == part.value || base(other) == base(part)));
    harmless && known
}

/// 첫 토막의 말을 마지막 토막의 말로 바꾼 것이 `new`인지 여부.
fn changed(said: &str, old: &[Part], clauses: &[(usize, usize)], new: &[Part]) -> bool {
    let (&(from, to), &(start, end)) = (&clauses[0], &clauses[clauses.len() - 1]);
    let (first, last) = (&old[from..to], &old[start..end]);
    // 답에 "아니"가 남았으면 고쳐 말한 것이 정리되지 않았다.
    let left = |at: usize| {
        let signal = turn(new, at, new.len()) > 0 || new[at].key == "맞다";
        signal && !first.iter().any(|part| part.atoms == new[at].atoms)
    };
    if !turned(said, old, clauses) || (0..new.len()).any(left) {
        return false;
    }
    let gone = |part: &Part| !new.iter().any(|kept| kept.atoms == part.atoms);
    if swapped(first, last, new) || restated(old, (from, to), (start, end), new, &gone) {
        return true;
    }
    // "급하시다고 하셨죠. 퀵으로 보내 드리겠습니다."처럼 까닭을 남긴 답
    (to..start).any(|at| {
        let kept = start - at;
        let signal = (to..at).all(|at| old[at].paused || turn(old, at, start) > 0) && turn(old, to, start) >= at - to;
        signal
            && new.len() > kept
            && same(&old[at..start], &new[..kept])
            && restated(old, (from, to), (start, end), &new[kept..], &gone)
    })
}

/// 거둔 말을 뺀 글. 마음을 바꾼 말이 없으면 비어 있다.
///
/// 앞 문장을 통째로 뺀 것과, 앞 문장에서 바뀐 자리만 뒤에 말한 것으로 바꾼 것을 만든다. 까닭은 뺀 것과 남긴 것이 모두 있다.
pub fn resolutions(said: &str) -> Vec<String> {
    let old = parts(said);
    let clauses = clauses(&old);
    let mut found = Vec::new();
    for first in 0..clauses.len() {
        for last in first + 1..clauses.len().min(first + BETWEEN + 2) {
            if !turned(said, &old, &clauses[first..=last]) {
                continue;
            }
            let ((from, to), (start, end)) = (clauses[first], clauses[last]);
            let (was, now) = (&old[from..to], &old[start..end]);
            // 까닭 없이 "아", "참"만 하고 한 말은 다른 일을 떠올린 것일 수 있다. "병원 가. 참 화요일에 은행 가."
            const HINTS: [&str; 6] = ["아", "앗", "참", "맞다", "아이고", "음"];
            let hint = |part: &Part| HINTS.contains(&part.key.as_str());
            let clear = (to..end).any(|at| turn(&old, at, end) > 0 && !hint(&old[at]));
            if !clear && old[to..start].iter().all(hint) {
                continue;
            }
            // "하지 말고"의 "말고"는 앞의 말을 거두지 않는다.
            if old[from..end].windows(2).any(|two| two[1].key == "말고" && two[0].key.ends_with('지')) {
                continue;
            }
            // 신호를 뺀 뒤 문장
            let mut begin = start;
            while begin + 1 < end && turn(&old, begin, end) > 0 {
                begin += turn(&old, begin, end);
            }
            let after = &said[old[end - 1].end..];
            let before = &said[..old[from].start];
            let mut reason = to;
            while reason < start && turn(&old, reason, start) > 0 {
                reason += turn(&old, reason, start);
            }
            let reasons = if reason < start { &said[old[reason].start..old[start].start] } else { "" };
            let mut put = |clause: &str| {
                for reason in ["", reasons] {
                    let text = [before, reason, clause, after].concat();
                    if !found.contains(&text) {
                        found.push(text);
                    }
                }
            };
            if begin < end && covers(was, &old[begin..end]) {
                let topics: String = was
                    .iter()
                    .take_while(|part| {
                        ["은", "는"].contains(&part.josa()) && !now.iter().any(|other| base(other) == base(part))
                    })
                    .map(|part| format!("{} ", &said[part.start..part.end]))
                    .collect();
                put(&format!("{topics}{}", &said[old[begin].start..old[end - 1].end]));
            }
            let mut clauses = swaps(said, was, now);
            // "토요일에 등산 갈래? … 일요일에 가자."의 "갈래" 대신 "가자"로 맺은 글도 만든다.
            let verbs = [was, now].map(|part| &part[part.len() - 1]);
            // "낫겠다"는 앞 문장을 맺는 말이 아니다.
            let settles = ["자", "게", "게요", "줘", "주세요", "겠습니다", "드려요", "드립니다"];
            let ends = settles.iter().any(|end| verbs[1].key.ends_with(end));
            let korean = verbs.iter().all(|verb| has_hangul(&verb.key) && verb.value.is_none());
            if ends && korean && verbs[0].key != verbs[1].key {
                let text = |part: &Part| &said[part.start..part.end];
                let ended = clauses.iter().filter_map(|clause| clause.strip_suffix(text(verbs[0])));
                clauses.extend(ended.map(|head| format!("{head}{}", text(verbs[1]))).collect::<Vec<_>>());
            }
            for clause in clauses {
                if !keeps_both(was, now, &parts(&clause)) {
                    put(&clause);
                }
            }
        }
    }
    found
}

/// 거둔 값이 바꾼 값과 함께 남았는지 여부. "on Friday Monday morning"
fn keeps_both(was: &[Part], now: &[Part], clause: &[Part]) -> bool {
    let noon = |part: &Part| ["morning", "afternoon", "evening", "night", "noon"].contains(&part.key.as_str());
    let has = |parts: &[Part], wanted: &Part| parts.iter().any(|part| part.atoms == wanted.atoms);
    was.iter().any(|part| {
        let rival = |new: &&Part| {
            new.atoms != part.atoms && (noon(part) && noon(new) || sort(part).is_some() && sort(part) == sort(new))
        };
        !has(now, part) && has(clause, part) && now.iter().filter(rival).any(|new| has(clause, new))
    })
}

/// 앞 문장의 말이 서술어 말고는 모두 뒤 문장에 있거나 뒤 문장의 말로 바뀌었는지 여부.
fn covers(was: &[Part], now: &[Part]) -> bool {
    let mut replaced = false;
    let explained = was.iter().enumerate().all(|(at, part)| {
        // "잡아 줘"처럼 도와주는 말로 맺었으면 그 앞의 말까지가 서술어다.
        let helped = was.last().is_some_and(|last| ["줘", "주세요", "줘요", "주실래요", "보자", "드릴게요", "드리겠습니다"].contains(&last.key.as_str()));
        if now.iter().any(|new| base(new) == base(part)) || at + 1 == was.len() && sort(part).is_none() || helped && at + 2 == was.len() || is_light(part) {
            return true;
        }
        if ["은", "는"].contains(&part.josa()) && at == 0 {
            return true;
        }
        // "내가 수요일까지 올릴게. … 목요일까지 올릴게."의 "내가"는 끝말에 드러난다.
        let promises = now
            .last()
            .is_some_and(|last| ["게", "게요", "겠습니다"].iter().any(|end| last.key.ends_with(end)));
        let myself = promises && ["내가", "제가", "나는", "저는"].contains(&part.key.as_str());
        let (_, josa) = split(part);
        let follows = was.get(at + 1);
        let role = now.iter().enumerate().any(|(at, new)| match (sort(part), sort(new)) {
            (Some(a), Some(b)) => a == b,
            (None, None) => {
                let role = split(new).1;
                same_josa(role) == same_josa(josa) && !josa.is_empty()
                    // "치킨 시키자. 그냥 피자로 하자.", "제가"와 "유나 씨가"
                    || josa.is_empty() && ["로", "으로"].contains(&role) && was.len() == 2
                    // "버스 타고"와 "택시 타고"
                    || josa.is_empty() && role.is_empty() && follows.is_some_and(|next| now.get(at + 1).is_some_and(|now| now.atoms == next.atoms))
            }
            _ => false,
        });
        replaced |= role;
        role || myself
    });
    explained && replaced && !unsure(was, now)
}

/// 앞 문장에서 이어진 한 덩이를 뒤 문장의 말로 바꾼 문장들.
fn swaps(said: &str, was: &[Part], now: &[Part]) -> Vec<String> {
    let mut found = Vec::new();
    let suffix = |part: &Part| {
        tail(part).map_or_else(|| part.key.len() - base(part).len().min(part.key.len()), |(_, rest)| rest.len())
    };
    let text = |part: &Part| said[part.start..part.end].trim_end_matches(|c: char| !c.is_alphanumeric()).to_owned();
    for x in 0..was.len() {
        for gone in 1..=3.min(was.len() - x) {
            for y in 0..now.len() {
                for come in 1..=3.min(now.len() - y) {
                    let (old_last, new_last) = (&was[x + gone - 1], &now[y + come - 1]);
                    let written = text(new_last);
                    let Some(stem) =
                        written.get(..written.len().saturating_sub(suffix(new_last))).filter(|stem| !stem.is_empty())
                    else {
                        continue;
                    };
                    let josa = split(old_last).1;
                    let last = if josa.is_empty() {
                        stem.to_owned()
                    } else {
                        fit_josa(stem, josa).unwrap_or_else(|| format!("{stem}{josa}"))
                    };
                    let lead = if come > 1 { &said[now[y].start..new_last.start] } else { "" };
                    let mark = &said[old_last.start + text(old_last).len()..old_last.end];
                    let clause = [
                        &said[was[0].start..was[x].start],
                        lead,
                        &last,
                        mark,
                        &said[old_last.end..was[was.len() - 1].end],
                    ]
                    .concat();
                    if swapped(was, now, &parts(&clause)) && !found.contains(&clause) {
                        found.push(clause);
                    }
                }
            }
        }
    }
    found
}

/// 뒤 문장이 앞 문장을 바꾼 것이 아니라 다른 일을 더한 것일 수 있는지 여부. 갈리면 참이다.
fn is_added(first: &[Part], middle: &[Part], last: &[Part], signaled: bool) -> bool {
    let has = |parts: &[Part], words: &[&str]| parts.iter().any(|part| words.contains(&part.key.as_str()));
    // "일요일에는 10시에 열어요"는 예외를 더한 말이다.
    let except = last.iter().any(|part| {
        part.value.is_some() && ["에는", "엔", "에선", "에서는", "은", "는"].iter().any(|end| part.key.ends_with(end))
    }) && !first
        .iter()
        .any(|part| part.value.is_some() && ["에는", "엔", "은", "는"].iter().any(|end| part.key.ends_with(end)));
    let topics = |parts: &[Part]| {
        let topics = parts.iter().filter(|part| ["은", "는"].contains(&split(part).1) && !describes(part));
        topics.map(base).collect::<Vec<_>>()
    };
    // "유나는 토요일에 와. 지호는 일요일에 와.", "나머지는 카드로 낼게."
    let named = topics(first);
    let other = topics(last).iter().any(|topic| !named.contains(topic));
    // "네 시에도 있죠"
    let also = middle.iter().chain(last).any(|part| {
        split(part).1.ends_with('도')
            || ["나머지", "또", "추가로", "하나더", "also", "another"].contains(&part.key.as_str())
    });
    // 이미 끝난 일은 마음을 바꿀 수 없다. "2만 원 냈어. 3만 원 냈어야 했어." 잘못 말했다고 분명히 알렸을 때만 고친 것이다.
    let done = |part: &Part| {
        let ssang = |c: char| is_hangul(c) && (c as u32 - 0xac00) % 28 == 20 && c != '겠' && c != '있';
        part.key.chars().any(ssang)
    };
    let past = first.last().is_some_and(done) || last.last().is_some_and(done);
    let denied = has(middle, &["아니", "아냐", "아니다", "아니야", "정정", "말고", "no"])
        || has(last, &["아니", "아냐", "아니다", "아니야", "말고", "no"]);
    // 영어는 끝난 일인지 알기 어려우므로, 하자거나 해 달라고 한 말이 아니면 분명히 알려야 한다.
    let english = !first.iter().any(|part| has_hangul(&part.key));
    let asks = first.first().is_some_and(|part| {
        ["lets", "ill", "put", "book", "make", "get", "set", "order", "call"].contains(&part.key.as_str())
    });
    // "Use the red marker. … Use the blue marker."처럼 같은 말로 다시 시켰다. "I sent it"과 "The meeting is"는 시킨 말이 아니다.
    const SUBJECTS: [&str; 14] =
        ["i", "we", "you", "he", "she", "it", "they", "the", "a", "my", "our", "this", "that", "theres"];
    let orders = first.first().zip(last.first()).is_some_and(|(a, b)| a.atoms == b.atoms)
        && !SUBJECTS.contains(&first[0].key.as_str())
        && !has(last, &["too", "also"]);
    // "파스타는 소스가 필요하지. 소스 만들자."는 까닭에서 새 일이 나온 것이다. "5층이 더 넓겠다"처럼 견주었을 때만 바꾼 것이다.
    let known = |part: &&Part| !is_light(part) && !first.iter().any(|said| base(said) == base(part));
    let came = last.iter().filter(known).any(|part| middle.iter().any(|said| base(said) == base(part)));
    // "거실은 넓지"는 앞의 것을 두고 한 말이다. "5층이 더 넓겠다"처럼 뒤의 것을 말했을 때만 견준 것이다.
    let latter = middle.iter().any(|part| !is_light(part) && last.iter().any(|new| base(new) == base(part)))
        || !middle.iter().any(|part| !is_light(part) && first.iter().any(|old| base(old) == base(part)));
    let compared = has(middle, &["더", "아니라", "closer", "better", "cheaper", "faster", "easier"])
        || latter
            && middle
                .iter()
                .any(|part| ["낫", "나을", "싸", "빠르", "가깝", "넓"].iter().any(|word| part.key.starts_with(word)));
    // 신호 없이 같은 틀로 다시 말한 것은, 앞의 것이 안 되는 까닭을 댔을 때만 바꾼 것이다. "2층은 좁지"는 갈린다.
    #[rustfmt::skip]
    const AGAINST: [&str; 12] = ["너무", "안", "못", "없", "바쁘", "힘들", "어렵", "늦", "막히", "비싸", "휴가", "아니라"];
    // "고깃집은 시끄럽겠다"
    let doubts = middle
        .iter()
        .any(|part| ["은", "는"].contains(&split(part).1) && first.iter().any(|said| base(said) == base(part)))
        && middle
            .last()
            .is_some_and(|part| ["겠다", "겠네", "겠어", "겠네요", "겠어요"].iter().any(|end| part.key.ends_with(end)));
    // "3층은 공사 중이네"처럼 거둔 값을 다시 부르며 알아차린 말은 그것이 안 되는 까닭이다.
    let noticed =
        middle.last().is_some_and(|part| ["네", "네요", "구나", "이다"].iter().any(|end| part.key.ends_with(end)))
            && middle.iter().any(|part| part.value.is_some() && first.iter().any(|said| said.value == part.value));
    let against = doubts || noticed || middle.iter().any(|part| AGAINST.iter().any(|word| part.key.starts_with(word)));
    other
        || except
        || also
        || past && !denied
        || english && !asks && !denied && !(signaled && orders)
        || came && !compared
        || !signaled && !against && !compared
}

/// "검은", "노란"처럼 뒤의 이름을 꾸미는 말일 수 있는지 여부. "은"이 조사인 것("발표은")은 드물다.
fn describes(part: &Part) -> bool {
    [
        "검은", "작은", "큰", "좋은", "낮은", "높은", "많은", "적은", "같은", "붉은", "넓은", "좁은", "짧은", "굵은",
        "얇은", "젊은", "밝은",
    ]
    .contains(&part.key.as_str())
}

/// `at`에서 시작하는, 마음을 바꿨다고 알리는 말의 낱말 수.
fn turn(old: &[Part], at: usize, end: usize) -> usize {
    #[rustfmt::skip]
    const TURNS: [&[&str]; 43] = [
        &["아", "잠깐만"], &["잠깐만"], &["아", "잠깐"], &["잠깐"], &["아", "아니다"], &["아", "아니"], &["아", "맞다"], &["아니다"], &["아니야"], &["아니"], &["아냐"], &["취소"],
        &["다시", "생각해", "보니까"], &["다시", "생각해", "보니"], &["생각해", "보니까"], &["생각해", "보니"], &["생각해보니까"], &["생각해보니"], &["지금", "보니까"], &["지금", "보니"], &["다시", "보니까"], &["다시", "보니"],
        &["아", "죄송해요"], &["아", "죄송합니다"], &["죄송해요"], &["아", "됐다"], &["됐다"], &["그냥"], &["차라리"], &["앗"], &["아이고"], &["참"], &["아", "참"], &["아"],
        &["actually", "wait", "no"], &["actually", "no"], &["actually"], &["oh", "wait"], &["wait", "no"], &["wait"], &["no"], &["scratch", "that"], &["hmm"],
    ];
    let found = TURNS.iter().find(|words| {
        at + words.len() <= end
            && words
                .iter()
                .zip(&old[at..])
                .all(|(word, part)| part.key == **word || part.key.strip_suffix('요') == Some(word))
    });
    let drops = old[at].key == "말고";
    found.map_or(usize::from(drops), |words| words.len())
}

/// 신호이거나, 마음을 바꾼 까닭을 말한 토막인지 여부. "우산도 챙겨"처럼 다른 일이면 버릴 수 없으므로 분명한 것만 고른다.
fn is_reason(old: &[Part], from: usize, to: usize, first: &[Part], last: &[Part]) -> bool {
    #[rustfmt::skip]
    const TASKS: [&str; 22] = ["야지", "야겠다", "야겠어", "겠습니다", "올게", 
        "줘", "주세요", "세요", "하자", "할게", "할게요", "갈게", "갈게요", "합시다", "해라", "줄래", "줄게", "줄게요", "부탁해", "부탁해요", "낼게", "낼게요",
    ];
    // "늦겠다", "막히니까", "급하시다고 하셨죠"
    const BECAUSE: [&str; 18] = [
        "지",
        "겠다",
        "겠네",
        "겠어",
        "겠네요",
        "겠어요",
        "니까",
        "보니",
        "죠",
        "이지",
        "이네",
        "라서",
        "네",
        "네요",
        "잖아",
        "잖아요",
        "구나",
        "더라",
    ];
    let mut at = from;
    while at < to && turn(old, at, to) > 0 {
        at += turn(old, at, to);
    }
    let clause = &old[at..to];
    let Some(end) = clause.last() else { return true };
    // "Hmm, that's too early", "Tom is bringing one"
    let points = clause.iter().any(|part| ["too", "one", "thats", "already"].contains(&part.key.as_str()));
    // "5층이 더 넓겠다", "수요일은 쉬는 날이다"
    let named = |part: &&Part| part.value.is_some() || !split(part).1.is_empty() && !is_light(part);
    let about = clause.iter().filter(named).any(|part| first.iter().chain(last).any(|other| base(other) == base(part)));
    let english = !clause.iter().any(|part| has_hangul(&part.key));
    // "Let's take the train. … the train takes three hours"처럼 거둔 것을 다시 불렀다.
    let about = about
        || english
            && clause
                .iter()
                .take(3)
                .any(|part| part.key.len() > 3 && first.iter().skip(1).any(|other| other.key == part.key));
    // "Wait, Ana can't eat cheese", "No, the sun will fade it". 신호 바로 뒤에서 형편을 말한 것이다. 시키는 말에는 이런 동사가 없다.
    let states = ["im", "is", "are", "will", "cant", "wont", "has", "have", "doesnt", "dont", "isnt"];
    let led = at > from || from > 0 && turn(old, from - 1, from) > 0;
    let points = points || led && clause.iter().any(|part| states.contains(&part.key.as_str()));
    // "너무 어둡다"
    let much = clause[0].key == "너무";
    let because = much || BECAUSE.iter().any(|end_| end.key.ends_with(end_)) || english && points;
    let also = clause
        .iter()
        .any(|part| part.josa() == "도" || ["그리고", "또", "and", "also", "please"].contains(&part.key.as_str()));
    (because || about) && !also && !end.asks && !TASKS.iter().any(|task| end.key.ends_with(task))
}

/// 뜻을 더하지 않고 정한 것을 알리기만 하는 말인지 여부. "5층으로 해 줘"의 "해", "줘"
fn is_light(part: &Part) -> bool {
    #[rustfmt::skip]
    const LIGHT: [&str; 50] = [
        "하자", "하죠", "하자고", "해", "해요", "할게", "할게요", "하겠습니다", "합시다", "하고", "줘", "주세요", "줘요", "낫겠다", "낫겠어", "낫겠어요", "낫겠네", "좋겠다", "좋겠어", "좋겠어요",
        "좋을까", "할까", "할까요", "되겠다", "되겠어", "되겠네", "걸로", "거로", "것으로", "더", "그냥", "부탁해", "부탁해요", "부탁드려요", "바꿔", "해주세요", "해줘", "하는", "갑시다", "가자",
        "make", "it", "the", "a", "one", "do", "lets", "instead", "ill", "i",
    ];
    LIGHT.contains(&part.key.as_str()) || part.key.strip_suffix('요').is_some_and(|key| LIGHT.contains(&key))
}

/// 조사와 "입니다"를 뺀 말과, 그 조사.
fn split<'a>(part: &'a Part) -> (String, &'a str) {
    #[rustfmt::skip]
    const ENDS: [&str; 12] = ["이면", "면", "이요", "요", "입니다", "이에요", "예요", "이야", "야", "로", "으로", "다"];
    if let Some((number, rest)) = tail(part) {
        let rest = if ENDS[..9].contains(&rest) { "" } else { rest };
        return (format!("{number:?}"), rest);
    }
    let josa = part.josa();
    if josa.is_empty()
        && let Some(noun) = ENDS[..9].iter().find_map(|end| part.key.strip_suffix(end)).filter(|noun| !noun.is_empty())
    {
        return (noun.to_owned(), "");
    }
    (part.stem().to_owned(), josa)
}

fn base(part: &Part) -> String {
    split(part).0
}

fn sort(part: &Part) -> Option<String> {
    // "네 개"는 너의 개일 수 있어 값으로 읽지 않지만, 앞에서 수를 말했으면 수다.
    if part.value.is_none()
        && let Some(unit) = part.key.strip_prefix('네')
        && ["개", "명", "장", "잔", "병", "권", "대", "번", "마리"].contains(&unit)
    {
        return Some(unit.to_owned());
    }
    part.value.as_ref().or(part.date.as_ref()).map(|value| match value {
        // "내일"을 "목요일"로 바꾸는 것은 같은 종류다.
        Value::Day(_) => "날".to_owned(),
        value => kind(value),
    })
}

/// `first`에서 이어진 한 덩이만 `last`의 말로 바꾼 것이 `new`인지 여부.
fn swapped(first: &[Part], last: &[Part], new: &[Part]) -> bool {
    // "let's meet on Monday morning instead"의 "instead"는 뒤 문장에서 온 말이다.
    let new = match new {
        [rest @ .., end] if end.key == "instead" && last.iter().any(|part| part.key == "instead") => rest,
        _ => new,
    };
    // "저는 이준호입니다. 아니 이준후입니다."처럼 이름과 끝말이 붙어 있는 것
    if let ([kept @ .., was], (rest, Some(now))) = (first, new_pair(new))
        && same(kept, rest)
    {
        let copula = |part: &Part| {
            ["입니다", "이에요", "예요", "이야", "야"]
                .into_iter()
                .find(|end| part.key.ends_with(end) && part.key.len() > end.len())
        };
        let told = last.last().is_some_and(|part| part.atoms == now.atoms);
        let others = &last[..last.len() - 1];
        let clear = others
            .iter()
            .enumerate()
            .all(|(at, part)| turn(last, at, last.len()) > 0 || kept.iter().any(|said| said.atoms == part.atoms));
        if told
            && clear
            && was.atoms != now.atoms
            && copula(was).is_some()
            && copula(was) == copula(now)
            && sort(was) == sort(now)
        {
            return !unsure(std::slice::from_ref(was), std::slice::from_ref(now));
        }
    }
    let equal = |(a, b): &(&Part, &Part)| a.atoms == b.atoms;
    let head = first.iter().zip(new).take_while(equal).count();
    let (rest, come) = (&first[head..], &new[head..]);
    let end = rest.iter().rev().zip(come.iter().rev()).take_while(equal).count();
    let (rest, come) = (&rest[..rest.len() - end], &come[..come.len() - end]);
    if rest.is_empty() || come.is_empty() || rest.len() > LONGEST || come.len() > LONGEST {
        return false;
    }
    // 서술어까지 바꾸면 다른 일이 된다. "3시에 회의하자. 아 참, 4시에 치과 가야 돼."
    if end == 0 && first.iter().any(|part| has_hangul(&part.key)) {
        return false;
    }
    // "2층 창가 자리로"를 "1층으로"로 바꾸면 창가 자리를 바란 것이 사라진다.
    let weight = |parts: &[Part]| parts.iter().filter(|part| !["the", "a", "an", "my"].contains(&&*part.key)).count();
    if weight(come) < weight(rest) || weight(come) > weight(rest) + 1 {
        return false;
    }
    let sorts = |parts: &[Part]| parts.iter().filter_map(sort).collect::<Vec<_>>();
    // "월요일에 병원"을 "화요일에 은행"으로 바꾼 것은 다른 일이다.
    let valued = rest.iter().filter(|part| sort(part).is_some()).count();
    if valued > 0
        && valued
            < rest.iter().filter(|part| !["on", "at", "the", "a", "am", "pm"].contains(&part.key.as_str())).count()
    {
        return false;
    }
    if sorts(rest) != sorts(come) || unsure(rest, come) {
        return false;
    }
    // "토마토 아 3개", "3개면 사 와"처럼 뒤 문장의 신호나 끝말이 딸려 오면 안 된다.
    let clean = |part: &Part| {
        let raw = tail(part).map_or_else(|| base(part) + split(part).1 == part.key, |(_, rest)| rest == split(part).1);
        raw && !is_light(part)
            && part.key != "말고"
            && !["아", "앗", "참", "아니", "아냐", "hmm", "oh", "no", "wait", "actually", "scratch", "that"]
                .contains(&&*part.key)
    };
    if !come.iter().all(clean)
        || come
            .iter()
            .any(|part| first[..head].iter().chain(&first[first.len() - end..]).any(|said| said.atoms == part.atoms))
    {
        return false;
    }
    // 바꾼 말의 조사는 앞의 것과 같아야 문장에서 하는 일이 같다.
    // "검은 우산"의 "은"은 조사가 아니다. "노란"과 같은 구실을 한다.
    let describes = |parts: &[Part]| {
        parts.len() == 1 && parts[0].key.chars().last().is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 4)
    };
    let looks = describes(rest)
        && describes(come)
        && !(["은", "는"].contains(&rest[0].josa()) && ["은", "는"].contains(&come[0].josa()));
    let role_of = |part: &Part| if looks { String::new() } else { split(part).1.to_owned() };
    let (was, now) = (role_of(&rest[rest.len() - 1]), role_of(&come[come.len() - 1]));
    let (was, now) = (was.as_str(), now.as_str());
    if same_josa(was) != same_josa(now) {
        return false;
    }
    let words = |parts: &[Part]| parts.iter().map(base).collect::<Vec<_>>();
    let wanted = words(come);
    // 뒤 문장에서 그 말을 찾고, 나머지는 앞 문장에 있거나 뜻을 더하지 않는 말이어야 한다.
    (0..=last.len().saturating_sub(come.len())).any(|at| {
        let place = at..at + come.len();
        let inner = come.len() - 1;
        if last.get(place.clone()).map(words).as_ref() != Some(&wanted) || !same(&last[at..at + inner], &come[..inner])
        {
            return false;
        }
        let role = role_of(&last[place.end - 1]);
        let role = role.as_str();
        let next = last.get(place.end).is_none_or(is_light);
        let follows = same_josa(role) == same_josa(was) || next && ["", "이", "가", "로", "으로"].contains(&role);
        // 조사가 달라졌으면 앞 문장의 어느 말을 바꿨는지 알 수 있어야 한다. 주제와 서술어를 뺀 말이 바뀐 덩이 하나뿐이어야 한다.
        let valued = !sorts(rest).is_empty();
        let alone = same_josa(role) == same_josa(was) && !was.is_empty()
            || valued
                && first.iter().filter_map(sort).filter(|sort| sorts(rest).contains(sort)).count() == sorts(rest).len()
            || looks
            || !valued
                && first[..head].iter().all(|part| ["은", "는"].contains(&part.josa()) || part.key.is_ascii())
                && end <= 2;
        let others = last.iter().enumerate().filter(|(at, _)| !place.contains(at));
        // 신호가 여러 낱말이면 뒤의 낱말도 신호다. "생각해 보니까"
        let mut signals = vec![false; last.len()];
        for at in 0..last.len() {
            let len = turn(last, at, last.len());
            signals[at..at + len].fill(true);
        }
        let explained = |(at, part): (usize, &Part)| {
            let drops = last.get(at + 1).is_some_and(|next| next.key == "말고")
                && rest.iter().any(|gone| base(gone) == base(part));
            drops
                || part.key == "말고"
                || is_light(part)
                || first.iter().any(|said| said.atoms == part.atoms)
                || signals[at]
        };
        // "민수한테 보내, 민수 말고 지수한테 보내 줘"를 "지수한테 보내"로 적으면 말투가 바뀐다.
        let act = &first[first.len() - 1];
        let blunt = last[place.end..]
            .iter()
            .position(|part| part.atoms == act.atoms)
            .is_some_and(|act| place.end + act + 1 < last.len());
        !blunt && follows && alone && others.into_iter().all(explained)
    })
}

/// 마지막 낱말과 그 앞의 말.
fn new_pair<'a, 'b>(new: &'a [Part<'b>]) -> (&'a [Part<'b>], Option<&'a Part<'b>>) {
    new.split_last().map_or((&[], None), |(last, rest)| (rest, Some(last)))
}

/// 값이 바뀌었는데 어디까지 다시 말한 것인지 알 수 없는지 여부. "120만 원 보냈어. 아니 30만 원."은 130만 원일 수도 있어 규칙도 고치지 않는다.
fn unsure(old: &[Part], new: &[Part]) -> bool {
    let values =
        |parts: &[Part]| parts.iter().filter_map(|part| part.value.clone().or(part.date.clone())).collect::<Vec<_>>();
    let (old, new) = (values(old), values(new));
    // "3월 14일. 아니 4월 5일."은 달까지 다시 말했다.
    let dated = |values: &[Value]| {
        values.len() > 1 && values.iter().all(|value| ["월", "일", "일간", "날짜"].contains(&kind(value).as_str()))
    };
    if dated(&old) && dated(&new) {
        return false;
    }
    let pairs = old.iter().flat_map(|old| new.iter().map(move |new| (old, new)));
    pairs.into_iter().any(|(old, new)| old != new && kind(old) == kind(new) && is_unsure(old, new))
}

/// 뒤 문장 자체이거나, 앞 문장의 주제를 뒤 문장에 붙인 것이 `new`인지 여부.
fn restated(
    old: &[Part],
    first: (usize, usize),
    last: (usize, usize),
    new: &[Part],
    gone: &dyn Fn(&Part) -> bool,
) -> bool {
    let (was, now) = (&old[first.0..first.1], &old[last.0..last.1]);
    let topics =
        was.iter().zip(new).take_while(|(a, b)| a.atoms == b.atoms && ["은", "는"].contains(&a.josa())).count();
    let body = &new[topics..];
    let Some(dropped) = now.len().checked_sub(body.len()).filter(|_| !body.is_empty()) else { return false };
    if !same(&now[dropped..], body) {
        return false;
    }
    // 앞에서 버린 것은 신호이거나 "막힐 수 있으니까" 같은 까닭이다.
    let lead = &now[..dropped];
    let because = lead
        .last()
        .is_none_or(|part| ["니까", "라서", "아서", "어서", "보니"].iter().any(|end| part.key.ends_with(end)));
    let mut at = last.0;
    while at < last.0 + dropped {
        // "민수 말고"
        let drops = at + 1 < last.0 + dropped
            && old[at + 1].key == "말고"
            && was.iter().any(|part| base(part) == base(&old[at]));
        match turn(old, at, last.0 + dropped) + usize::from(drops) {
            0 => break,
            len => at += len,
        }
    }
    if !(at == last.0 + dropped || because && lead.iter().all(|part| part.value.is_none())) {
        return false;
    }
    // 앞 문장에서 사라진 말마다, 답에 같은 구실을 하는 말이 있어야 한다.
    let roles = |part: &Part| {
        let (_, josa) = split(part);
        body.iter().any(|new| {
            let alike = match (sort(part), sort(new)) {
                (Some(a), Some(b)) => a == b,
                (None, None) => !josa.is_empty(),
                _ => false,
            };
            // "모레 갈게"와 "글피에 갈게"
            let day =
                sort(part).as_deref() == Some("날") && ["", "에"].contains(&josa) && ["", "에"].contains(&split(new).1);
            alike && (day || same_josa(split(new).1) == same_josa(josa))
        })
    };
    // "보내 드릴게요"와 "보내 드리겠습니다", "출발하는"과 "출발하자"
    let acts = |part: &Part| {
        let start = |text: &str| text.chars().take(2).collect::<String>();
        let root = start(&part.key);
        root.chars().count() == 2 && has_hangul(&root) && body.iter().any(|new| start(&new.key) == root)
    };
    // "보내 드릴게요"와 "보내 드리겠습니다"는 앞의 낱말이 같고 마지막 낱말의 첫 글자가 받침만 다르다.
    let open = |part: &Part| part.key.chars().next().filter(|c| is_hangul(*c)).map(|c| (c as u32 - 0xac00) / 28);
    let closes = |part: &Part| {
        let (Some(a), Some(b)) = (was.len().checked_sub(2), body.len().checked_sub(2)) else { return false };
        std::ptr::eq(part, &was[a + 1])
            && was[a].atoms == body[b].atoms
            && open(part).is_some()
            && open(part) == open(&body[b + 1])
    };
    let rest = &was[topics..];
    if unsure(rest, body) {
        return false;
    }
    let mut found = false;
    let explained = rest.iter().filter(|part| gone(part)).all(|part| {
        // "향수가 좋을까? 그냥 책으로 하자"
        let wished = ["이", "가"].contains(&part.josa())
            && was.last().is_some_and(is_light)
            && body.iter().any(|new| ["로", "으로"].contains(&new.josa()));
        let role = roles(part) || wished;
        found |= role;
        role || acts(part) || closes(part) || is_light(part)
    });
    explained && found
}

/// 수와 그 뒤에 붙은 말.
fn tail<'a>(part: &'a Part) -> Option<(&'a Atom, &'a str)> {
    let first = part.atoms.first().filter(|atom| matches!(atom, Atom::Number(..)))?;
    let letters: usize =
        part.atoms[1..].iter().map(|atom| if let Atom::Letter(c) = atom { c.len_utf8() } else { 0 }).sum();
    Some((first, &part.key[part.key.len() - letters..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong(cases: &[(&str, &str)], taken: bool) -> Vec<(String, Result<(), Fault>)> {
        let verdicts = cases.iter().map(|(said, answer)| (format!("{said} > {answer}"), check(said, answer)));
        verdicts.filter(|(_, verdict)| verdict.is_ok() != taken).collect()
    }

    #[test]
    fn only_the_final_decision_may_stay() {
        let wrong = wrong(
            &[
                ("금요일 오후에 만나자. 아 잠깐만, 월요일 오전이 낫겠다.", "월요일 오전에 만나자."),
                (
                    "Let's meet on Friday afternoon. Actually wait, no, let's do Monday morning instead.",
                    "Let's meet on Monday morning instead.",
                ),
                (
                    "Let's meet on Friday afternoon. Actually wait, no, let's do Monday morning instead.",
                    "Let's meet on Monday morning.",
                ),
                ("짜장면 시키자. 그냥 짬뽕으로 하자.", "짬뽕 시키자."),
                (
                    "회의실은 3층으로 잡아 줘. 생각해 보니까 5층이 더 넓겠다. 5층으로 해 줘.",
                    "회의실은 5층으로 잡아 줘.",
                ),
                ("민수한테 보내, 민수 말고 지수한테 보내 줘.", "지수한테 보내 줘."),
                ("9시에 출발하는 걸로 하고, 아냐 막힐 수 있으니까 8시 30분에 출발하자.", "8시 30분에 출발하자."),
                ("기차 타고 갈게. 지금 보니까 늦겠다. 비행기 타고 갈게.", "비행기 타고 갈게."),
                ("초록색으로 칠해 주세요. 초록색 말고 노란색이요.", "노란색으로 칠해 주세요."),
                (
                    "소개는 제가 하겠습니다. 다시 생각해 보니 수아 씨가 더 잘 아시니까 수아 씨가 해 주세요.",
                    "소개는 수아 씨가 해 주세요.",
                ),
                ("Book the 9 am flight. Hmm, that's too early. Make it the 11 am one.", "Book the 11 am flight."),
                ("저녁은 피자 먹자. 아니 그냥 치킨 먹자.", "저녁은 치킨 먹자."),
                ("저는 이준호입니다. 아니 이준후입니다.", "저는 이준후입니다."),
                ("점심은 김밥으로 할까. 비 오니까 칼국수로 하자.", "점심은 칼국수로 하자."),
                ("선물은 화분이 좋을까? 그냥 책으로 하자.", "선물은 책으로 하자."),
                ("벽은 파란색으로 할게요. 초록색이 더 어울리겠네요. 초록색으로 할게요.", "벽은 초록색으로 할게요."),
                (
                    "Let's meet at the station. Actually, the cafe is closer. Let's meet at the cafe.",
                    "Let's meet at the cafe.",
                ),
                ("큰 상자를 네가 들어. 아니야 너 팔 아프잖아. 작은 상자를 네가 들어.", "작은 상자를 네가 들어."),
                ("모레 갈게. 모레가 아니라 글피다. 글피에 갈게.", "글피에 갈게."),
                ("수진이한테 부탁하자. 수진이 요즘 바쁘지. 동호한테 부탁하자.", "동호한테 부탁하자."),
                ("검은 우산으로 주세요. 너무 어둡다. 노란 걸로 주세요.", "노란 우산으로 주세요."),
                (
                    "내일 10시에 전화 주세요. 아 오전엔 제가 수업이 있네요. 2시에 전화 주세요.",
                    "내일 2시에 전화 주세요.",
                ),
                (
                    "Put the sofa by the window. No, the sun will fade it. Put it by the door.",
                    "Put the sofa by the door.",
                ),
                (
                    "우편으로 보내 드릴게요. 앗 급하시다고 하셨죠. 퀵으로 보내 드리겠습니다.",
                    "급하시다고 하셨죠. 퀵으로 보내 드리겠습니다.",
                ),
                ("30만 원 보냈어. 아니 40만 원.", "40만 원 보냈어."),
                ("안녕하세요. 귤 5개 사 와. 아 3개면 되겠다. 고마워.", "안녕하세요. 귤 3개 사 와. 고마워."),
            ],
            true,
        );
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_change_that_loses_or_mixes_something_is_not_taken() {
        let wrong = wrong(
            &[
                // 앞의 것이 남거나 둘 다 남음
                ("금요일 오후에 만나자. 아 잠깐만, 월요일 오전이 낫겠다.", "금요일 오후에 만나자."),
                ("금요일 오후에 만나자. 아 잠깐만, 월요일 오전이 낫겠다.", "금요일 오전에 만나자."),
                (
                    "9시에 출발하는 걸로 하고, 아냐 막힐 수 있으니까 8시 30분에 출발하자.",
                    "9시에 출발하는 걸로 하고, 막힐 수 있으니까 8시 30분에 출발하자.",
                ),
                // 말투나 하는 일이 바뀜
                ("민수한테 보내, 민수 말고 지수한테 보내 줘.", "지수한테 보내."),
                ("민수한테 보내, 민수 말고 지수한테 보내 줘.", "지수가 보내 줘."),
                (
                    "소개는 제가 하겠습니다. 다시 생각해 보니 수아 씨가 더 잘 아시니까 수아 씨가 해 주세요.",
                    "소개는 제가 해 주세요.",
                ),
                // 바꾼 것이 아니라 더한 것
                ("금요일에 만나자. 월요일에도 만나자.", "월요일에도 만나자."),
                ("우유 사 와. 그리고 계란 사 와.", "계란 사 와."),
                ("민수한테 보내 줘. 지수한테 보내 줘.", "지수한테 보내 줘."),
                // 신호 뒤의 다른 일
                ("3시에 회의하자. 아 참, 4시에 치과 가야 돼.", "4시에 회의하자."),
                ("3시에 회의하자. 아 참, 4시에 치과 가야 돼.", "4시에 치과 가야 돼."),
                ("물 끄고 와. 아 맞다 불도 꺼 줘.", "불도 꺼 줘."),
                ("창가 자리로 예약해 줘. 아이고 계단 힘드시겠다. 1층으로 해 줘.", "1층으로 해 줘."),
                ("2층 창가 자리로 예약해 줘. 아이고 계단 힘드시겠다. 1층으로 해 줘.", "1층으로 예약해 줘."),
                // 사이에 있는 부탁이 사라짐
                ("3층으로 잡아 줘. 아 의자도 챙겨 줘. 5층으로 해 줘.", "5층으로 잡아 줘."),
                ("3층으로 잡아 줘. 엄마는 못 와. 생각해 보니까 5층이 더 넓겠다. 5층으로 해 줘.", "5층으로 잡아 줘."),
                ("귤 5개 사 와. 돈은 내가 낼게. 아 3개면 되겠다.", "귤 3개 사 와."),
                ("귤 5개 사 와. 아 3개면 되겠다.", "귤 3개면 사 와."),
                // 어디까지 다시 말한 금액인지 알 수 없음
                ("120만 원 보냈어. 아니 30만 원.", "30만 원 보냈어."),
                ("2만 5천 원 냈어. 아니 6천 원 냈어.", "6천 원 냈어."),
                ("요금은 3만 5천 원입니다. 아니 4만 원입니다.", "요금은 4만 원입니다."),
                ("우유 살까. 계란 사자.", "계란 사자."),
                ("7시에 깨워 줘. 쉬는 날이네. 9시에 깨워 줘.", "7시에 깨워 줘."),
                // 바꾼 것이 아니라 다른 일을 더한 것일 수 있음
                ("민아는 토요일에 와. 잠깐, 준오는 언제 오지. 준오는 일요일에 와.", "준오는 일요일에 와."),
                ("월요일에 치과 가. 월요일은 사람이 많지. 화요일에 은행 가.", "화요일에 은행 가."),
                ("동전으로 낼게. 생각해 보니까 동전이 모자라네. 나머지는 카드로 낼게.", "나머지는 카드로 낼게."),
                ("2시에 회의해요. 아 맞다 4시에도 있죠. 4시에 회의해요.", "4시에 회의해요."),
                ("2만 원 냈어. 생각해 보니까 밥값이 비싸더라. 3만 원 냈어야 했어.", "3만 원 냈어야 했어."),
                ("카레 만들자. 카레는 육수가 필요하지. 육수 만들자.", "육수 만들자."),
                ("I sent it to Mark. Actually, he already had it. I sent it to Amy.", "I sent it to Amy."),
                ("2층 청소해. 2층은 좁지. 3층 청소해.", "3층 청소해."),
                ("수진이한테 전해 줘. 회의는 3시야. 동호한테 전해 줘.", "동호한테 전해 줘."),
                ("Put the sofa by the window. Wait, bring the lamp. Put it by the door.", "Put the sofa by the door."),
                ("If you can't do Monday, wait until Tuesday.", "If you can't wait until Tuesday."),
                ("He lives in Boston, no kidding.", "He lives in no kidding."),
                ("Is it Tuesday? No, Wednesday.", "Is it Wednesday."),
                ("The meeting is at 3. Actually, 4 people are coming.", "The meeting is at 4 people are coming."),
                ("첫째는 3살, 아, 둘째는 4살이에요.", "둘째는 4살이에요."),
                ("월요일에, 아, 화요일에 시험이 있어요.", "화요일에 시험이 있어요."),
                // 물음과 부정
                ("금요일에 만날까? 아 월요일이 나을까?", "월요일에 만날까?"),
                ("금요일에 만나자. 아 월요일은 안 돼.", "월요일에 만나자."),
                ("버스 타고 갈게. 아 택시는 비싸다.", "택시 타고 갈게."),
                // 어느 말을 바꿨는지 알 수 없음
                ("3시부터 5시까지 하자. 아 잠깐만, 6시로 하자.", "6시부터 5시까지 하자."),
                ("민수가 지수를 데려와. 아 잠깐만, 영희가 낫겠다.", "민수가 영희를 데려와."),
            ],
            false,
        );
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
