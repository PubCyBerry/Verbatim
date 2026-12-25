//! [`accept`](super::accept)가 받지 않은 답 가운데, 말한 것을 거둔 것으로 보면 맞는 답을 가려낸다.
//!
//! "3시에 보자. 너무 이르겠다. 5시에 보자."를 "5시에 보자."로 줄인 답은 바꾼 말인지 더한 말인지 분명하지 않다. 이런 답은 넣고, 무엇을 뺐는지
//! 알린다. 뺀 말 말고는 [`accept`](super::accept)가 받는 답이어야 하므로, 값이나 부정이 바뀐 답은 여기에서도 받지 않는다.
//!
//! 할 일이 통째로 사라지는 것은 알림이 있어도 해롭다. 거둔다는 신호나 앞의 것이 안 되는 까닭이 있을 때만 넣는다.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use super::{
    super::scope::caught,
    accept,
    align::{same, sentence, view},
    spans::{self, brings_back},
    spare::{is_filler, light},
    tok::{Tok, read},
    turn::{Cue, adds, cue, is_generic, is_item, rivals},
};

use crate::{
    refine::words::{fit_josa, same_josa},
    rewrite::facts::Value,
};

/// 조사 "은"이 붙은 것이 아니라 뒤의 말을 꾸미는 말. "작은 걸로"
const MODIFIERS: [&str; 10] = ["작은", "큰", "검은", "같은", "좋은", "넓은", "좁은", "짧은", "얇은", "높은"];

/// 뒤의 말을 잇기만 하는 말. "그럼 6개만 시키자"
const SO: [&str; 4] = ["그럼", "그러면", "그러니까", "so"];

/// 때나 곳의 앞에 오는 영어 낱말.
const PLACES: [&str; 14] =
    ["in", "on", "at", "by", "near", "behind", "under", "over", "beside", "inside", "outside", "for", "to", "from"];

/// 앞의 말을 버리고 뒤의 말을 고른다는 말. "7시 말고 8시", "6층이 아니고 8층이요"
const SWAPS: [&str; 2] = ["말고", "아니고"];

/// 넣고 알릴 답.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsure {
    /// 입력란에 넣을 글.
    pub text: String,
    /// 말했지만 넣지 않은 말. 말한 그대로의 낱말이다.
    pub dropped: String,
}

/// `answer`가 말한 것을 거둔 답일 수 있으면 넣을 글과 뺀 말. 확실한 답이나 뜻이 바뀐 답이면 `None`이다.
pub fn unsure(said: &str, answer: &str, lines: bool) -> Option<Unsure> {
    let (said, answer) = (said.trim(), answer.trim());
    if read(said).is_empty()
        || super::super::is_long(said)
        || super::super::is_long(answer)
        || said.contains(|c| ('ぁ'..='ヿ').contains(&c))
    {
        return None;
    }
    let (old, new) = (floors(read(said)), read(answer));
    // 목록에서 빠진 항목은 거둔 것인지 잊은 것인지 알 수 없다.
    if new.iter().any(|tok| tok.item) {
        return None;
    }
    // 까닭이 새로 정한 말의 뒤에 남으면 "거긴 해가 너무 드네"의 "거긴"이 새로 정한 곳이 된다. 그대로는 넣지 않는다.
    let (bare, why) = match without_reason(&old, answer) {
        Some((bare, why)) => (bare, Some(why)),
        None => (answer.to_owned(), None),
    };
    let bare = without_aside(&old, &bare).unwrap_or(bare);
    let sound = |told: &Unsure| is_sound(said, &old, told);
    let known = why.as_ref().is_none_or(|why| withdraws(&old, why));
    let told = known.then(|| decide(said, &old, &bare, lines, why)).flatten().filter(sound);
    // "케이크는 초코로 아 아니다 딸기로 하자 애들이 좋아하니까"처럼 까닭을 뒤에 덧붙인 말은 까닭을 떼고 본다.
    let ends =
        new.last().and_then(|last| old.iter().rposition(|tok| tok.core == last.core)).map_or(old.len(), |at| at + 1);
    let added = old.last().is_some_and(|last| last.ends_in(&["니까", "니까요", "거든", "거든요", "서요"]))
        && ends > 1
        && ends < old.len()
        && !old[ends..].iter().any(|tok| tok.requests() || tok.value.is_some());
    let told = told.or_else(|| {
        let cut = added.then(|| restated(&old[..ends], &mut Judge::new(said, &bare, lines))).flatten()?;
        let dropped = format!("{}. {}", cut.dropped, as_said(&old, ends..old.len()));
        Some(Unsure { dropped, ..cut }).filter(sound)
    });
    let told =
        told.or_else(|| known.then(|| restated(&old, &mut Judge::new(said, &bare, lines))).flatten().filter(sound));
    let told = told.or_else(|| revised(&old, &mut Judge::new(said, answer, lines)).filter(sound));
    let told = told.or_else(|| evident(&old, &mut Judge::new(said, answer, lines)).filter(sound));
    let told = told.or_else(|| {
        let (text, dropped) = spans::replaced(said, answer)?;
        let sure =
            accept(said, answer, lines).is_ok_and(|text| same_letters(&text, answer) || brings_back(&text, answer));
        (!sure).then_some(Unsure { text, dropped })
    });
    told.map(|told| Unsure { dropped: exactly(said, told.dropped), ..told })
}

/// 넣고 알릴 답 `told`가 말하지 않은 때를 만들거나, 둘 다 하라는 표시가 있는 말에서 하나를 빼지 않았는지 여부.
pub fn is_sound(said: &str, old: &[Tok], told: &Unsure) -> bool {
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
    // "우리 지금 가자 … 우리 이따 가자"의 답이 "우리 가자."이면 언제로 정했는지 사라진다. 뺐다고 알리는 때는 괜찮다.
    let settled = |told: &Unsure| {
        let (new, gone) = (read(&told.text), read(&told.dropped));
        let when = |tok: &&Tok| tok.is(&["지금", "이따", "이따가", "아까", "방금", "요즘"]);
        // "지금 청소하자 … 아까 청소하자"에서 "아까"만 빠지고 뒤의 "청소하자"가 남은 답
        let hangs = gone.last().filter(when).is_some_and(|last| {
            let next = old.iter().rposition(|tok| tok.core == last.core).and_then(|at| old.get(at + 1));
            next.is_some_and(|next| new.iter().any(|tok| tok.core == next.core))
        });
        !hangs && old.iter().filter(when).all(|tok| new.iter().chain(&gone).any(|kept| kept.core == tok.core))
    };
    !also
        && !spans::drops_other(said, &told.text)
        && !joins(&told.text)
        && spans::pauses(said, &told.text).is_none_or(|(_, both)| !both)
        && !spans::splices(said, &told.text)
        && settled(told)
        && !sighs(&told.dropped)
        && !twice(&told.text)
        && !leaves_old(old, &told.dropped)
        && !mixes(old, &told.dropped)
        && !answers(old, &told.text)
        && !swaps_doer(old, &told.text)
        && !forgets(old, &told.text)
}

/// `dropped`를 말한 글에 적힌 그대로 잘라 온 것. "3시~5시"의 "~"처럼 낱말로 나누면서 사라진 부호가 남는다.
fn exactly(said: &str, dropped: String) -> String {
    let letters: Vec<(usize, char)> = said.char_indices().filter(|(_, letter)| letter.is_alphanumeric()).collect();
    let find = |part: &str| {
        let wanted: Vec<char> = part.chars().filter(|letter| letter.is_alphanumeric()).collect();
        let run = letters.windows(wanted.len().max(1)).find(|run| run.iter().map(|(_, letter)| letter).eq(&wanted))?;
        let (last, letter) = run[run.len() - 1];
        Some(said[run[0].0..last + letter.len_utf8()].to_owned())
    };
    // 이어지지 않은 두 토막은 따로 찾는다.
    let parts = || dropped.split(". ").map(|part| find(part).unwrap_or(part.to_owned())).collect::<Vec<_>>().join(". ");
    find(&dropped).unwrap_or_else(parts)
}

fn bare(text: &str) -> String {
    text.chars().filter(|letter| letter.is_alphanumeric()).collect()
}

/// `dropped`가 앞 문장의 가운데부터 이어서 뺀 말이면 그 자리.
fn cut_within(old: &[Tok], dropped: &str) -> Option<(usize, usize)> {
    let words: Vec<String> = old.iter().map(|tok| bare(&tok.raw)).collect();
    let dropped = bare(dropped);
    let found = (1..old.len()).filter(|&from| !old[from - 1].closes()).find_map(|from| {
        let mut rest = dropped.as_str();
        let mut end = from;
        while !rest.is_empty() {
            rest = rest.strip_prefix(words.get(end)?.as_str())?;
            end += 1;
        }
        Some((from, end))
    });
    found.filter(|(from, end)| from < end)
}

/// 앞 문장의 이름과 뒤 문장의 값이 섞였는지 여부. "우리 팀 이름은 별로 하자. 상대 팀 이름은 달로 하자."를 "우리 팀 이름은 달로 하자."로 줄이면
/// 누구의 것인지가 바뀐다.
///
/// 뺀 말이 앞 문장의 뒤와 뒤 문장의 앞에 걸쳤을 때, 뒤 문장에서 뺀 말은 앞 문장에서 남긴 말을 다시 부른 것이어야 한다.
fn mixes(old: &[Tok], dropped: &str) -> bool {
    let Some((from, end)) = cut_within(old, dropped) else { return false };
    let ends = |at: usize| {
        let tok = &old[at];
        tok.closes()
            || tok.is_verb()
            || tok.is_surely_verb()
            || tok.requests()
            || is_signal(old, at)
            || tok.ends_in(&["이라", "라서", "니까", "어서", "아서"])
            || at + 1 < old.len() && follows_reason(old, at + 1)
    };
    let kept = &old[sentence(old, from).start..from];
    // "상대"는 동사의 끝처럼 보인다. 뒤에 "팀 이름은"이 똑같이 이어지면 그 앞의 말이 누구의 것인지를 가른다.
    let owner = &old[end - 1];
    let other = |two: &[Tok]| old.get(end).is_some_and(|next| two[1].core == next.core) && two[0].core != owner.core;
    // "네 이름은"의 "네"는 대답이 아니다.
    let answers = is_filler(owner) && !owner.is(&["네"]);
    // "내 이름은 … 네 이름은"에서는 "이름은"부터 뺀 것일 수도 있다.
    let topic = old.get(end).is_some_and(|next| is_topic(next) && next.core == old[from].core);
    let named = if topic { &old[sentence(old, from).start..=from] } else { kept };
    if !owner.closes() && !is_signal(old, end - 1) && !answers && named.windows(2).any(other) {
        return true;
    }
    let Some(last) = (from..end).rev().find(|&at| ends(at)) else { return false };
    old[last + 1..end].iter().any(|tok| {
        is_item(tok) && !is_filler(tok) && !kept.iter().any(|was| same(was, tok) || was.stem() == tok.stem())
    })
}

/// 거둔 값이 답에 남았는지 여부. 뺀 말이 앞 절의 동사부터 시작하고, 새로 정한 말도 같은 동사로 끝난다.
///
/// "주유는 시장 옆에서 해. 거기 공사 중이더라. 다리 건너서 해."를 "주유는 시장 옆에서 해."로 줄이면 새로 정한 말이 빠지고, "토요일에 보자.
/// 그날 결혼식 있네. 일요일에 보자."를 "토요일에 일요일에 보자."로 줄이면 둘이 함께 남는다.
fn leaves_old(old: &[Tok], dropped: &str) -> bool {
    /// 새로 정한 값의 낱말 수
    const LONGEST: usize = 3;
    let Some((from, end)) = cut_within(old, dropped) else { return false };
    let words: Vec<String> = old.iter().map(|tok| bare(&tok.raw)).collect();
    let acts = |tok: &Tok| tok.closes() || tok.is_verb() || tok.is_surely_verb() || tok.requests();
    let Some(verb) = (from..end).find(|&at| acts(&old[at])).map(|at| &words[from..=at]) else { return false };
    // 뺀 말이 값부터 시작하면 앞의 값은 답에 없다.
    let same_role = |new: &Tok| {
        let was = &old[from - 1];
        let role = same_josa(was.josa());
        was.core == new.core || role == same_josa(new.josa()) && !matches!(role, "" | "는" | "도" | "의")
    };
    (0..=LONGEST).any(|size| {
        words.get(end + size..).is_some_and(|rest| rest.starts_with(verb))
            && (size == 0 || same_role(&old[end + size - 1]))
    })
}

/// 묻고 답한 말이나, 시키고 물은 말에서 앞의 말이 빠졌는지 여부. "밥 먹었어? 아니 아직 안 먹었어."
///
/// "갈까?"처럼 하자고 하는 물음은 거둘 수 있다.
fn answers(old: &[Tok], text: &str) -> bool {
    let new = read(text);
    let asked = |tok: &Tok| tok.raw.ends_with('?') && !asks(tok);
    let Some(last) = old.last() else { return false };
    let mut at = 0;
    while at < old.len() {
        let here = sentence(old, at);
        at = here.end;
        let end = &old[here.end - 1];
        // "Can you send it to Tom?", "가져다주실래요?"는 부탁이다.
        let favor = old[here.clone()].iter().any(|tok| tok.requests() || tok.is(&["can", "could", "would", "will"]))
            || end.ends_in(&["래", "래요"]);
        let gone = old[here.clone()].iter().any(|tok| is_item(tok) && !new.iter().any(|kept| same(kept, tok)));
        if here.end < old.len() && gone && (asked(end) && !favor) != asked(last) {
            return true;
        }
    }
    false
}

/// 부탁이 약속으로 바뀌었는지 여부. "수현이가 도와줘"를 "수현이가 도와줄게"로 적으면 누가 하는지가 바뀐다.
fn swaps_doer(old: &[Tok], text: &str) -> bool {
    let new = read(text);
    let promises = |tok: &Tok| tok.ends_in(&["게", "게요"]) && (tok.is_verb() || tok.is_surely_verb());
    let last = old.last().is_some_and(|tok| tok.requests() || tok.ends_in(&["줘", "주세요", "줘요"]));
    // "내가 엄마한테 물어볼게"를 "엄마한테 물어봐"로 적은 답
    let mine = old.last().is_some_and(promises) && old.iter().any(|tok| tok.is(&["내가", "제가"]));
    // "금요일 3시로 부탁드려요"를 앞에서 한 말대로 "할게요"로 맺은 답은 하는 사람이 바뀌지 않는다.
    let polite = old.last().is_some_and(|tok| tok.starts_in(&["부탁"]))
        && new.last().is_some_and(|tok| tok.is(&["할게요", "할게"]) && old.iter().any(|said| said.core == tok.core));
    last && !polite && new.last().is_some_and(|tok| promises(tok) && !tok.requests())
        || mine && new.last().is_some_and(|tok| !promises(tok) && tok.ends_in(&["봐", "줘", "해", "라", "주세요"]))
}

/// 거두었다는 분명한 말. "아니", "아니지", "정정할게요"
fn denies_it(old: &[Tok], at: usize) -> bool {
    let strong = cue(old, at).is_some_and(|(_, force)| force >= Cue::Strong);
    let start = at == 0 || old[at - 1].closes() || old[at - 1].raw.ends_with(',');
    strong || start && old[at].is(&["아니지", "아니면", "정정할게요", "정정합니다"])
}

/// 거두지 않은 말까지 빠졌는지 여부. "삼겹살로 사자. 두 근이면 되겠지. 아냐, 목살로 사자."의 "두 근"은 거두지 않았다.
///
/// 앞에서 정한 말과 거둔다는 신호의 사이에 따로 선 문장이고 까닭이 아니면, 답에 남아 있어야 한다.
fn forgets(old: &[Tok], text: &str) -> bool {
    let new = read(text);
    let Some(signal) = (1..old.len()).rev().find(|&at| old[at - 1].closes() && denies_it(old, at)) else {
        return false;
    };
    let aside = sentence(old, signal - 1);
    if aside.start == 0 {
        return false;
    }
    let words = &old[aside.clone()];
    let first = sentence(old, aside.start - 1);
    let gone = |tok: &&Tok| is_item(tok) && !new.iter().any(|kept| same(kept, tok) || kept.stem() == tok.stem());
    // "10장 다요", "두 근이면 되겠지"
    let told = words
        .iter()
        .filter(gone)
        .any(|tok| matches!(tok.value, Some(Value::Number { .. })) || tok.josa() == "도" && !averse(old, &aside))
        || words.iter().all(|tok| !tok.is_verb() && !tok.is_surely_verb()) && words.iter().any(|tok| gone(&tok));
    // "백운대까지. … 관악산으로 가자. 연주대까지."는 함께 다시 정했다.
    let redone = old[signal..].iter().filter(|tok| tok.closes()).count() > 1;
    // "근"처럼 모르는 단위는 값으로 읽지 못한다.
    let counted = words.windows(2).any(|two| {
        two[0].is(&["한", "두", "세", "네", "다섯", "여섯", "열"]) && two[1].value.is_none() && two[1].supposes()
    });
    // "봉투도 뽑을게요"는 따로 하겠다고 한 일이다.
    let task = tells_to(old, &aside) && words.iter().any(|tok| gone(&tok) && tok.josa() == "도");
    (told || counted || task) && !redone && !averse(old, &aside) && !against(old, &first, &aside)
}

/// 가운데에 낀 말은 그대로 두고 앞에서 정한 값만 바꾼 답이면 넣을 글과 뺀 말.
///
/// "환영회 장소는 고깃집으로 할게요. 인원은 열두 명이에요. 아, 장소는 횟집으로 바꿀게요."
fn revised(old: &[Tok], judge: &mut Judge) -> Option<Unsure> {
    const LONGEST: usize = 60;
    if old.len() > LONGEST {
        return None;
    }
    let count = |text: &str| text.chars().filter(|letter| letter.is_alphanumeric()).count();
    let last = sentence(old, old.len().checked_sub(1)?).start;
    // 신호만 있는 문장도 신호다. "다시 정정할게요. 2만 5천 원씩이에요."
    let mut lead = last;
    while lead > 0 {
        let before = sentence(old, lead - 1);
        let bare = before.clone().all(|at| {
            is_signal(old, at)
                || is_filler(&old[at])
                || denies_it(old, at)
                || old[at].is(&["다시", "그래", "죄송한데", "저기"])
        });
        if !bare {
            break;
        }
        lead = before.start;
    }
    if sentence(old, lead.saturating_sub(1)).start == 0 {
        return None;
    }
    let strong = (lead..old.len()).take_while(|&at| at <= last + 1).any(|at| denies_it(old, at));
    let begin = (last..old.len()).find(|&at| {
        !(is_signal(old, at) || is_filler(&old[at]) || denies_it(old, at) || old[at].is(&["다시", "그냥"]))
    })?;
    let now = &old[begin..];
    if adds(now) || order(now).is_some() {
        return None;
    }
    // "월요일 말고 수요일이요"
    let swap = now.iter().position(|tok| tok.is(&SWAPS));
    let raw = |range: Range<usize>| old[range].iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>();
    let mut end = lead;
    while end > 0 {
        let first = sentence(old, end - 1);
        end = first.start;
        let was = &old[first.clone()];
        let known = |tok: &Tok| {
            was.iter().any(|other| !other.is_verb() && !tok.stem().is_empty() && other.stem() == tok.stem())
        };
        let called = now.iter().any(|tok| (is_topic(tok) || swap.is_some()) && known(tok));
        if !(strong || called) || cares(was) && !strong || was.iter().any(did) && !strong {
            continue;
        }
        // 새 값. 다시 부른 화제와 동사를 뺀 낱말이다.
        let from = swap.map_or(0, |at| at + 1);
        let fresh: Vec<usize> = (from..now.len())
            .filter(|&at| {
                let tok = &now[at];
                let ends = ["게", "게요", "겠습니다", "자", "줘", "주세요", "래", "래요", "시다", "시죠", "해", "와"];
                let ends = at + 1 == now.len() && tok.ends_in(&ends) && tok.josa().is_empty();
                let verb = tok.value.is_none()
                    && (ends || tok.is_verb() || tok.is_surely_verb() || is_generic(tok) || tok.requests());
                !(verb || is_topic(tok) && known(tok) || tok.is(&["그냥"]))
            })
            .collect();
        let (Some(&a), Some(&b)) = (fresh.first(), fresh.last()) else { continue };
        if b - a + 1 != fresh.len() || fresh.len() > 4 {
            continue;
        }
        let value = &now[a..=b];
        let tail = raw(begin + b + 1..old.len());
        let middle = raw(first.end..lead);
        for size in 1..=4.min(was.len()) {
            for at in 0..=was.len() - size {
                let run = &was[at..at + size];
                let apart = run[..size - 1].iter().any(|tok| !tok.josa().is_empty() && tok.value.is_none());
                if apart
                    || run.iter().any(|tok| is_topic(tok) || tok.is_verb() && tok.value.is_none())
                    || !swaps_for(run, value)
                {
                    continue;
                }
                let josa = &run[size - 1];
                let mut put: Vec<String> =
                    value.iter().map(|tok| tok.raw.trim_end_matches([',', '.']).to_owned()).collect();
                let whole = put.clone();
                // "수요일이요", "2만 5천 원씩이에요"를 앞의 조사로 바꾼다.
                if let Some(last) = put.last_mut() {
                    for ending in ["이에요", "예요", "이요", "요"] {
                        if let Some(stem) = last.strip_suffix(ending) {
                            *last = stem.to_owned();
                            break;
                        }
                    }
                    if !josa.josa().is_empty() && !matches!(last.chars().last(), Some('로' | '에' | '서' | '를' | '을'))
                    {
                        let tail = fit_josa(last, josa.josa()).unwrap_or_else(|| josa.josa().to_owned());
                        last.push_str(&tail);
                    }
                }
                let front = raw(0..first.start + at).join(" ");
                let back = raw(first.start + at + size..first.end).join(" ");
                // "오늘 밤에 올릴게요"를 "내일 아침에 올리겠습니다"로 다시 말했을 때만 동사를 바꾼다.
                let rest = &was[at + size..];
                let alike = rest.len() == 1
                    && now[b + 1..].first().is_some_and(|tok| tok.core.chars().next() == rest[0].core.chars().next());
                for (value, verb) in
                    [(&put, back.clone()), (&whole, back.clone()), (&whole, tail.join(" ")), (&put, tail.join(" "))]
                {
                    if verb != back && !alike {
                        continue;
                    }
                    let verb =
                        if verb.is_empty() || verb.ends_with(['.', '?', '!']) { verb } else { format!("{verb}.") };
                    let text = [front.clone(), value.join(" "), verb, middle.join(" ")].join(" ");
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    // 값 하나만 바꾼 글이므로 길이가 답과 크게 다르면 답이 아니다. 같은 말을 되풀이한 글에서 이런 후보가 많이 나온다.
                    if count(&text).abs_diff(count(judge.answer)) > 70 {
                        continue;
                    }
                    if let Some(text) = judge.accepts(text) {
                        let dropped = raw(first.start + at..first.start + at + size).join(" ");
                        return Some(Unsure { text, dropped: dropped.trim_end_matches(['.', ',']).to_owned() });
                    }
                }
            }
        }
    }
    None
}

/// 앞의 값의 자리에 새 값이 들어갈 수 있는지 여부. 수는 수로, 때는 때로 바꾼다.
fn swaps_for(was: &[Tok], now: &[Tok]) -> bool {
    let kind = |toks: &[Tok]| {
        toks.iter().find_map(|tok| match &tok.value {
            Some(Value::Day(_) | Value::Time { .. }) => Some("때".to_owned()),
            Some(Value::Number { unit, .. }) => Some(unit.clone()),
            _ => None,
        })
    };
    let (Some(old), Some(new)) = (was.last(), now.last()) else { return false };
    // "석 달"의 "석"은 값으로 읽지 못한다.
    let counted = was.len() == 2
        && matches!(&new.value, Some(Value::Number { .. }))
        && new.core.split_whitespace().last().is_some_and(|unit| unit.starts_with(old.core.as_str()));
    if counted {
        return true;
    }
    let bare = new.ends_in(&["이요", "이에요", "예요", "요"]) || new.josa().is_empty() || old.josa().is_empty();
    kind(was) == kind(now)
        && (kind(was).is_some() || bare || same_josa(old.josa()) == same_josa(new.josa()) || {
            let place = |tok: &Tok| matches!(tok.josa(), "에" | "에서" | "로" | "으로");
            place(old) && place(new)
        })
}

/// 둘 다 시켰다는 표시가 있는지 여부. "도", "또", "더", "해 주시고요", "먼저"
fn asks_both(old: &[Tok]) -> bool {
    // "영어부터 보내자 … 수학부터 보내자"는 같은 차례를 다시 정했다.
    let starts = old.iter().filter(|tok| tok.josa() == "부터").count();
    adds(old)
        || starts == 1
        || ["먼저", "우선", "first"].iter().any(|word| old.iter().filter(|tok| tok.is(&[word])).count() == 1)
        || old.iter().enumerate().filter(|(_, tok)| !tok.raw.starts_with("하나만")).any(|(at, tok)| {
            // "버스 타고 갈게"의 "타고"는 어떻게 가는지를 말한다.
            let manner = !tok.closes() && old.get(at + 1).is_some_and(|next| next.is_verb() || next.is_surely_verb());
            let goes_on = tok.ends_in(&["고", "고요"])
                && !tok.ends_in(&["려고", "라고", "다고", "자고", "냐고", "더라고", "더라고요", "려고요"])
                && (tok.is_verb() || tok.is_surely_verb() || tok.closes());
            // "그다음 거 타고 갈게"의 "그다음"은 차례가 아니라 무엇인지를 말한다.
            let which = old.get(at + 1).is_some_and(|next| next.starts_in(&["거", "걸", "것", "차", "주", "달"]));
            goes_on && !manner
                || tok.is(&["그다음"]) && !which
                || tok.is(&["하나", "하나는", "번", "그다음에", "또", "번갈아", "each", "another", "then"])
                || tok.ends_in(&["마다"])
                || tok.starts_in(&["매일", "매주", "매달", "매년", "매번"])
        })
}

/// 앞에서 정한 말과 다시 정한 말에 둘 다 시켰다는 표시가 있는지 여부. 사이의 까닭에 있는 "도"와 "하나"는 표시가 아니다. "이모네도 부르기로
/// 했지", "냉장고 보니까 하나 남았네"
fn marks_both(old: &[Tok], first: &Range<usize>, why: &Range<usize>, next: &Range<usize>) -> bool {
    let mut said = [&old[first.clone()], &old[next.clone()]].concat();
    said.retain(|tok| !is_named_do(tok));
    asks_both(&said)
        || old[why.clone()].iter().any(|tok| tok.is(&["또", "각각", "번갈아", "둘", "모두", "그다음에", "그리고"]))
}

/// 하루에 되풀이하는 때로 바꾸었는지 여부. "아침에 … 저녁에"
fn daily(was: &[Tok], now: &[Tok]) -> bool {
    let part =
        |toks: &[Tok]| toks.iter().any(|tok| tok.starts_in(&["아침", "점심", "저녁", "오전", "오후", "밤", "새벽"]));
    part(was) && part(now)
}

/// 무엇을 할지가 바뀌었는지 여부. "파스타 만들자. … 소스 만들자."는 두 가지를 하자는 말이다.
fn lost_object(was: &[Tok]) -> bool {
    was.iter()
        .any(|tok| is_item(tok) && !tok.is_verb() && tok.value.is_none() && matches!(tok.josa(), "" | "을" | "를"))
}

/// 거둔다는 신호가 분명하고, 하는 일까지 바꾸어 온전하게 다시 말했는지 여부. "환불해 주세요. 아니에요 그냥 교환할게요."
fn replaced(old: &[Tok], first: &Range<usize>, why: &Range<usize>, next: &Range<usize>) -> bool {
    let (was, now) = (&old[first.clone()], &old[next.clone()]);
    let (Some(end), Some(last)) = (was.last(), now.last()) else { return false };
    // "불편을 드려 죄송합니다"는 신호가 아니다. 토막의 처음에 온 것만 본다.
    let opens = |at: usize| at == why.start || old[at - 1].closes() || old[at - 1].raw.ends_with(',');
    let clear = why.clone().any(|at| {
        opens(at)
            && (old[at].core.starts_with("아니") && !old[at].is(&["아니면"]) || old[at].is(&["아냐", "아뇨", "취소"]))
    }) || old[next.start].is(&["그냥"])
        || old[next.start - 1].is(&["그냥"]);
    // "3시에 염색해 줘. 아니다 4시에 해 줘."를 "4시에 해 줘."로 적으면 무엇을 하는지 빠진다.
    let thin = now.iter().all(|tok| {
        tok.value.is_some()
            || is_filler(tok)
            || tok.requests()
            || tok.core.starts_with(['해', '하', '할'])
            || tok.is(&["그냥"])
    });
    // "밥 먹었어? 아니 아직"은 대답이다.
    let asked = asks(end) || end.raw.ends_with('?') || last.raw.ends_with('?') || asks(last);
    let decides = |toks: &[Tok], tok: &Tok| {
        tok.requests()
            || tok.ends_in(&["게", "게요", "자", "겠습니다", "시다", "시죠", "하죠", "야겠다", "야겠어", "래", "래요"])
                && toks.iter().all(|tok| !tok.denies())
    };
    let done = end.past() || was.iter().any(|tok| did(tok) || tok.past() && (tok.is_verb() || tok.is_surely_verb()));
    let korean = !now.iter().all(|tok| tok.core.is_ascii());
    clear
        && !thin
        && !same_act(was, now)
        && was.iter().rev().take(2).zip(now.iter().rev()).any(|(was, now)| was.core != now.core)
        && korean
        && !asked
        && !done
        && decides(now, last)
        && !last.is(&["그래", "그래요"])
        && now.len() > 1
        && !was.iter().any(is_condition)
        && !old[why.clone()].iter().any(is_condition)
        && !cares(was)
        && !vague(was, now)
        && !marks_both(old, first, why, next)
}

/// 때를 말한 낱말인지 여부. "7시에", "저녁", "이따"
fn is_when(tok: &Tok) -> bool {
    matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }))
        || matches!(&tok.value, Some(Value::Number { unit, .. }) if ["일", "월", "날짜", "일간"].contains(&unit.as_str()))
        || tok.starts_in(&["아침", "점심", "저녁", "오전", "오후", "새벽"]) && tok.value.is_none() && tok.josa() != "은"
        || tok.is(&[
            "이달",
            "밤",
            "지금",
            "이따",
            "이따가",
            "나중에",
            "당장",
            "밤에",
            "말에",
            "초에",
            "중순에",
            "말까지",
            "초까지",
        ])
}

/// `here`에만 있는 자리의 수. "할머니 댁"처럼 이어진 이름은 한 자리이고, "토요일에 이모네"는 때와 곳의 두 자리다.
fn places_only_in(here: &[Tok], there: &[Tok]) -> usize {
    let when = |tok: &Tok| is_when(tok);
    let own = |tok: &Tok| {
        !tok.is(&["우리", "나", "저"])
            && is_item(tok)
            && !tok.is_verb()
            && !tok.is_surely_verb()
            && !is_topic(tok)
            && !there.iter().any(|other| same(tok, other))
    };
    let mut count = 0;
    let mut before: Option<&Tok> = None;
    for (at, tok) in here.iter().enumerate() {
        // "맡겨 둘게요"의 "맡겨"는 하는 일이다.
        let deed =
            tok.josa().is_empty() && here.get(at + 1).is_some_and(|next| next.starts_in(&["둘게", "놔", "둬", "놓을"]));
        if !own(tok) || deed {
            before = None;
            continue;
        }
        let joined = before.is_some_and(|last| when(last) == when(tok) && (when(tok) || last.josa().is_empty()));
        count += usize::from(!joined);
        before = Some(tok);
    }
    count
}

/// 하지 말라는 말로 앞의 부탁을 거두었는지 여부. "우유 두 개 사 와. 아 잠깐 집에 있네. 우유는 사지 마."
fn cancels(was: &[Tok], now: &[Tok]) -> bool {
    let Some((last, rest)) = now.split_last() else { return false };
    let Some(verb) = rest.last().filter(|tok| tok.core.ends_with('지')) else { return false };
    let deed = |tok: &Tok| tok.core.chars().next();
    last.is(&["마", "마요", "마세요", "말아", "말자"])
        && was.iter().rev().take(3).any(|tok| deed(tok) == deed(verb))
        && now[..now.len() - 2]
            .iter()
            .filter(|tok| is_item(tok))
            .all(|tok| was.iter().any(|other| other.stem() == tok.stem()))
}

/// 사이에 아무 말 없이 같은 말로 다시 시작해 한 자리만 바꾸었는지 여부. "커피 두 잔 주세요 커피 세 잔 주세요", "선물은 향수로 하자 선물은 목도리로
/// 하자"
///
/// "7시에 알람 맞춰 줘. 9시에 알람 맞춰 줘."는 둘 다 하라는 말이다.
fn restarts(old: &[Tok], first: &Range<usize>, next: &Range<usize>) -> bool {
    let (was, now) = (&old[first.clone()], &old[next.clone()]);
    let own = |toks: &[Tok], there: &[Tok]| -> Vec<Tok> {
        toks.iter().filter(|tok| is_item(tok) && !there.iter().any(|other| same(tok, other))).cloned().collect()
    };
    let (gone, put) = (own(was, now), own(now, was));
    let count = |toks: &[Tok]| !toks.is_empty() && toks.iter().all(is_count);
    let way = |toks: &[Tok]| toks.iter().any(|tok| matches!(tok.josa(), "로" | "으로"));
    let again = was.first().zip(now.first()).is_some_and(|(was, now)| was.core == now.core);
    // "파일 이름은 여름 휴가 계획으로 해 줘. 파일 이름은 여름 여행 계획으로 해 줘."처럼 이름의 가운데만 바꾸었다.
    let same_head = was.iter().zip(now).take_while(|(was, now)| was.core == now.core).count();
    let within = |toks: &[Tok], own: &[Tok]| {
        let end = toks.iter().rposition(|tok| matches!(tok.josa(), "로" | "으로"));
        !own.is_empty()
            && end
                .is_some_and(|end| own.iter().all(|tok| toks[same_head..=end].iter().any(|word| word.core == tok.core)))
    };
    let renamed = was[..same_head].iter().any(|tok| is_topic(tok) && is_item(tok))
        && was.iter().any(|tok| tok.stem_is(&["이름", "제목", "파일명", "별명", "주제"]))
        && within(was, &gone)
        && within(now, &put);
    let points =
        was.iter().take(3).any(|tok| tok.is(&["it", "them"])) && now.iter().take(3).any(|tok| tok.is(&["it", "them"]));
    again
        && same_act(was, now)
        && !cares(was)
        && !marks_both(old, first, &(next.start..next.start), next)
        && (count(&gone) && count(&put)
            || is_topic(&was[0]) && way(&gone) && way(&put)
            || renamed
            || points && gone.len() < 3)
}

/// 개수를 말한 낱말인지 여부. "3번", "2층", "첫째"는 어느 것인지를 가리킨다.
fn is_count(tok: &Tok) -> bool {
    const WHICH: [&str; 11] = ["번", "호", "층", "반", "동", "관", "호선", "번째", "째", "월", "일"];
    ["하나만", "둘만", "셋만"].iter().any(|only| tok.raw.starts_with(only))
        || matches!(&tok.value, Some(Value::Number { unit, .. }) if !WHICH.contains(&unit.as_str()))
            && !tok.raw.contains('째')
}

/// 사이의 말이 새로 정한 것을 더하는 말인지 여부. "민서도 기다리지. 민서한테 전화해.", "2번 말고. 3번 창문 닫아 줘."
fn brings_more(old: &[Tok], first: &Range<usize>, why: &Range<usize>, next: &Range<usize>) -> bool {
    let (was, now) = (&old[first.clone()], &old[next.clone()]);
    let words = &old[why.clone()];
    let more = |tok: &Tok| {
        let word = tok.raw.trim_end_matches(['.', ',', '?', '!']);
        !is_named_do(tok)
            && word.ends_with('도')
            && now.iter().any(|new| !new.stem().is_empty() && word.starts_with(new.stem()) && is_item(new))
    };
    let other = words.windows(2).any(|two| two[1].is(&["말고"]) && !was.iter().any(|tok| same(tok, &two[0])));
    // "비 오면 일요일에 만나자"
    let when = words.last().is_some_and(|last| is_condition(last) && !last.ends_in(&["려면"]));
    // "it's too windy"의 "too"는 너무 그렇다는 말이다.
    let too = words.iter().any(|tok| tok.is(&["also"])) || words.last().is_some_and(|last| last.is(&["too"]));
    // "음료도 있어야겠네요. 주스로 준비할게요."는 더 준비한다는 말이다. "질문도 받아야 하는구나"는 길이를 늘릴 까닭이다.
    let needs = words.iter().any(|tok| !is_named_do(tok) && tok.josa() == "도")
        && words.iter().any(|tok| tok.starts_in(&["있어야", "필요하", "사야"]))
        && !was.iter().any(is_count);
    words.iter().any(more) || other || when || too || needs
}

/// 말의 짜임만 보아 다시 정한 말인지 여부. 까닭의 뜻은 묻지 않는다.
///
/// 같은 일을 한 자리만 바꾸어 다시 말했을 때, 거둔다는 신호가 분명하면 바꾼 말이다. 신호가 없어도 화제가 같거나 스스로 하겠다고 한 말이면
/// 바꾼 말로 보되, 둘 다 시켰다는 표시("도", "또", "주시고요")가 하나라도 있으면 아니다. `rest`는 앞에서 정한 말 가운데 답에 없는 부분이다.
fn reframed(old: &[Tok], first: &Range<usize>, why: &Range<usize>, next: &Range<usize>, rest: &[Tok]) -> bool {
    let (was, now) = (&old[first.clone()], &old[next.clone()]);
    let topic =
        |toks: &[Tok]| toks.iter().any(|tok| is_topic(tok) && is_item(tok) && !tok.is_verb() && !tok.is(&MODIFIERS));
    let known = |tok: &Tok| was.iter().any(|other| other.stem() == tok.stem());
    let strange =
        now.iter().any(|tok| is_topic(tok) && is_item(tok) && !tok.is_verb() && !tok.is(&MODIFIERS) && !known(tok));
    let changed = places_only_in(rest, now);
    let exists = was.last().is_some_and(|last| last.starts_in(&["있"]));
    if strange || exists || !(1..=3).contains(&changed) || !same_act(was, now) || vague(was, now) || !covers(rest, now)
    {
        return false;
    }
    // "됐어 고마워"는 거둔다는 말이 아니다.
    let enough = |at: usize| old[at].is(&["됐다", "됐어", "됐고"]);
    let clear = (why.start..next.end)
        .filter(|&at| !enough(at))
        .any(|at| denies_it(old, at) || cues(old, at, false) || revokes(old, at))
        || now.iter().any(|tok| tok.starts_in(&["바꿀", "바꿔"]));
    // "우유 두 개 사 와. 아 맞다 계란 세 개 사 와."는 다른 것이 떠오른 말이다.
    let recalled = why.clone().any(|at| old[at].is(&["맞다", "참"]))
        && why.clone().all(|at| is_signal(old, at) || is_filler(&old[at]));
    if recalled && !topic(was) {
        return false;
    }
    let hinted = clear || why.clone().any(|at| is_signal(old, at) && !enough(at));
    let english = now.iter().all(|tok| tok.core.is_ascii());
    // "맨 앞자리에 앉을게요. … 가운데 자리에 앉을게요."처럼 스스로 하겠다고 한 것은 하나를 고른 것이다.
    let mine = |toks: &[Tok]| {
        toks.last().is_some_and(|last| {
            last.ends_in(&[
                "게",
                "게요",
                "자",
                "겠습니다",
                "시다",
                "시죠",
                "하죠",
                "야지",
                "야겠다",
                "래",
                "래요",
                "만나요",
            ])
        }) || toks.first().is_some_and(|tok| tok.is(&["let's", "i'll", "we'll", "so"]))
            || toks.iter().any(|tok| tok.is(&["me"]))
    };
    let placed = !lost_nothing(rest) || rest.iter().any(is_when);
    let person = rest.iter().any(|tok| matches!(tok.josa(), "한테" | "에게" | "께"));
    // "Meet the Lees on Friday … the Parks on Saturday"는 두 자리가 바뀐 다른 일이다.
    if cares(was) || english && changed > 1 && !clear {
        return false;
    }
    // 한 번에 하나만 하는 일. "제주도 가자. … 강릉 가자.", "거실에 놔 줘. … 방에 놔 줘."
    let once = |toks: &[Tok]| {
        toks.iter().any(|tok| {
            tok.starts_in(&[
                "가자",
                "갈게",
                "갈래",
                "시키자",
                "시킬",
                "만나자",
                "만나요",
                "만날",
                "먹자",
                "먹을",
                "먹고",
                "마실",
                "마시",
                "타고",
                "타자",
                "입을",
                "입어",
                "입고",
                "앉",
            ])
        })
    };
    // "삼촌한테 인사해. 아니 큰 소리로. 이모한테 인사해."의 신호는 어떻게 할지를 고친 것이다.
    let aside = why.clone().any(|at| denies_it(old, at))
        && old[why.clone()]
            .last()
            .is_some_and(|last| last.closes() && !last.is_verb() && !last.is_surely_verb() && !last.josa().is_empty());
    if clear && aside {
        return false;
    }
    if clear && !english {
        return topic(was) || placed && !tends(was) || mine(now) && (!lost_object(rest) || once(was) && once(now));
    }
    // "토요일에 이모네 가자. … 일요일에 할머니 댁 가자."처럼 두 자리가 다르면 둘 다 하자는 말이다.
    if marks_both(old, first, why, next)
        || daily(rest, now)
        || !english && (changed > 1 || places_only_in(now, was) > 1)
    {
        return false;
    }
    let settled = |toks: &[Tok]| {
        toks.iter().enumerate().any(|(at, tok)| {
            // "끓여 놔"의 "놔"는 두는 일이 아니다.
            let main = at == 0 || !toks[at - 1].is_verb() && !toks[at - 1].is_surely_verb();
            tok.starts_in(&["올려", "앉"]) || main && tok.starts_in(&["놔", "놓", "둬", "두자", "둘게", "세워"])
        })
    };
    // "초대장 10장 뽑아 줘. … 15장 뽑아 줘."처럼 같은 것의 수만 바꾸었다.
    let counts = |toks: &[Tok]| toks.iter().any(is_count);
    let own = |toks: &[Tok], there: &[Tok]| -> Vec<Tok> {
        toks.iter().filter(|tok| is_item(tok) && !there.iter().any(|other| same(tok, other))).cloned().collect()
    };
    let gone = own(rest, now);

    let recount = !english
        && counts(&gone)
        && now.iter().any(|tok| is_count(tok) && !was.iter().any(|other| same(tok, other)))
        && gone.iter().all(is_count);
    // "우유 한 통 사자. … 식빵 한 봉지 사자."는 물건과 개수가 모두 다르다.
    let other = gone.iter().any(is_count) && gone.iter().any(|tok| tok.value.is_none() && tok.josa().is_empty());
    if !topic(was) && other && !english {
        return false;
    }
    // "제설제는 언덕길에 뿌려 주세요. … 주차장에 뿌려 주세요."처럼 신호 없이 남에게 시킨 말은 둘 다일 때가 많다. "파란색으로 해 주세요"의
    // "로"는 하나를 고르는 말이다.
    let picks = rest.iter().any(|tok| matches!(tok.josa(), "로" | "으로"))
        && now.iter().any(|tok| matches!(tok.josa(), "로" | "으로"));
    // "3시에 데리러 와. 수업이 늦게 끝난대. 4시에 데리러 와."처럼 오라고 한 때만 바꾸었다.
    let comes = |toks: &[Tok]| {
        let end = if toks.last().is_some_and(|tok| tok.requests() && !tok.is(&["와", "와요"])) { 2 } else { 1 };
        toks.iter().rev().take(end).any(|tok| tok.is(&["와", "와요", "오세요"]))
    };
    topic(was) && (picks || settled(now))
        || recount
        || mine(was) && mine(now) && (once(now) || person)
        || settled(was) && settled(now) && (hinted || now.iter().any(|tok| tok.starts_in(&["앉"])))
        || mine(was) && mine(now) && (topic(was) || placed || english || bars(&old[why.clone()]))
        || hinted && placed && !tends(was) && !english
        || comes(was) && comes(now) && rest.iter().any(is_when)
}

/// 앞에서 정한 말을 맺은 모양.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Left {
    /// "두려고 했는데", "뽑으려다가"
    Quit,
    /// "새로 살까. 에이"
    Asked,
    /// "문 앞에 아", "두 병 아니다"
    Broken,
    /// "역 앞에서 넣어."
    Whole,
}

/// 다시 만든 글이 모델의 답인지 [`accept`]로 확인하는 것. [`accept`]는 글이 길수록 오래 걸리므로, 답일 수 없는 글을 먼저 버린다.
struct Judge<'a> {
    said: &'a str,
    answer: &'a str,
    lines: bool,
    /// 답에 있는 낱말의 첫 글자와 그 수
    words: HashMap<String, usize>,
    /// 이미 확인해 답이 아니었던 글
    tried: HashSet<String>,
}

impl<'a> Judge<'a> {
    fn new(said: &'a str, answer: &'a str, lines: bool) -> Self {
        Self { said, answer, lines, words: initials(answer), tried: HashSet::new() }
    }

    /// `text`를 답으로 볼 수 있으면 넣을 글.
    fn accepts(&mut self, text: String) -> Option<String> {
        if self.tried.contains(&text) {
            return None;
        }
        let (part, whole) = apart(&text, self.answer);
        let found = (self.resembles(&text) && (part.0 == whole.0 || self.passes(part.0, part.1).is_some()))
            .then(|| self.passes(whole.0, whole.1))
            .flatten();
        if found.is_none() {
            self.tried.insert(text);
        }
        found
    }

    fn passes(&self, text: &str, answer: &str) -> Option<String> {
        let found = accept(&ended(text.to_owned(), self.said), answer, self.lines).ok();
        found.filter(|found| stands_for(self.said, found, answer))
    }

    /// 낱말이 답과 비슷한지 여부. [`accept`]는 군말과 조사와 말끝이 다른 것만 받으므로, 첫 글자까지 다른 낱말은 거의 없다.
    fn resembles(&self, text: &str) -> bool {
        let words = initials(text);
        let gone = words.keys().filter(|word| !self.words.contains_key(*word)).count();
        let added: usize =
            self.words.iter().map(|(word, count)| count.saturating_sub(*words.get(word).unwrap_or(&0))).sum();
        // 첫 글자만 우연히 같은 낱말도 있다.
        let known = heads(self.answer);
        gone <= 1 && added <= 2 && heads(text).difference(&known).count() <= 2
    }
}

/// 빈칸과 "~"로 나눈 낱말. "4시~6시로"는 두 낱말로 읽은 것과 같다.
fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || c == '~').filter(|word| !word.is_empty())
}

/// 낱말의 처음 두 글자. 수는 빼고 본다.
fn heads(text: &str) -> HashSet<String> {
    let head = |word: &str| word.chars().filter(|letter| letter.is_alphanumeric()).take(2).collect::<String>();
    parts(text).map(head).filter(|head| head.chars().all(char::is_alphabetic)).collect()
}

/// 낱말의 첫 글자와 그 수. 수는 낱말 전체를 본다.
fn initials(text: &str) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for word in parts(text) {
        let mut letters = word.chars().filter(|letter| letter.is_alphanumeric()).flat_map(char::to_lowercase);
        let Some(first) = letters.next() else { continue };
        let word =
            if first.is_ascii_digit() { std::iter::once(first).chain(letters).collect() } else { first.to_string() };
        *counts.entry(word).or_default() += 1;
    }
    counts
}

/// 앞과 뒤에서 똑같은 문장을 뗀 두 글과, 떼지 않은 두 글.
fn apart<'a>(text: &'a str, answer: &'a str) -> ((&'a str, &'a str), (&'a str, &'a str)) {
    let whole = (text, answer);
    let closes = |at: usize| text[..at].trim_end().ends_with(['.', '?', '!']);
    let same = text.bytes().zip(answer.bytes()).take_while(|(a, b)| a == b).count();
    let from = (0..=same).rev().find(|&at| text.is_char_boundary(at) && text[at..].starts_with(' ') && closes(at));
    let (text, answer) = from.map_or(whole, |at| (&text[at..], &answer[at..]));
    let same = text.bytes().rev().zip(answer.bytes().rev()).take_while(|(a, b)| a == b).count();
    let ends = |back: &usize| {
        let at = text.len() - back;
        text.is_char_boundary(at)
            && text[at..].starts_with(' ')
            && text[..at].ends_with(['.', '?', '!'])
            && answer[..answer.len() - back].ends_with(['.', '?', '!'])
    };
    let back = (0..=same).rev().find(ends).unwrap_or(0);
    let part = (text[..text.len() - back].trim(), answer[..answer.len() - back].trim());
    if part.0.is_empty() || part.1.is_empty() { (whole, whole) } else { (part, whole) }
}

/// 답이 앞의 화제와 마지막에 정한 말의 전부일 때, 앞에서 정한 것을 거두었다고 볼 수 있으면 넣을 글과 뺀 말.
///
/// [`decide`]는 바꾼 자리를 하나씩 짝짓는다. 자리의 모양이 다르면("역 앞에서", "고가 밑에서") 짝짓지 못하므로, 여기에서는 마지막에 정한 말을
/// 하나도 잃지 않은 답만 보고, 거두었다는 근거를 더 엄하게 따진다.
fn restated(old: &[Tok], judge: &mut Judge) -> Option<Unsure> {
    let last = sentence(old, old.len().checked_sub(1)?).start;
    // 같은 말을 길게 되풀이한 전사에서 확인이 오래 걸리지 않게 한다.
    const LONGEST: usize = 40;
    if old.len() - last > LONGEST {
        return None;
    }
    // 마지막에 정한 말이 시작하는 자리
    let new = read(judge.answer);
    // 답의 끝과 똑같이 이어지는 자리. 까닭의 말끝을 몰라도 어디부터 다시 말했는지 알 수 있다.
    let same_tail = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old.core == new.core).count();
    let aligned = old.len() - same_tail.min(old.len() - 1);
    let starts = (last.max(1)..old.len())
        .rev()
        .filter(|&at| at == last || at == aligned && opens(old, at) || follows_reason(old, at));
    // "환불해"는 이름이 아니지만 거둔 일이다. "하고"는 아니다.
    // "한 숟갈"을 "반 숟갈"로 바꾸면 "한"만 없어진다.
    let number = |tok: &Tok| tok.is(&["한", "두", "세", "네"]);
    let told = |tok: &Tok| is_item(tok) || number(tok) || tok.core.chars().count() > 2 && !is_filler(tok);
    let lost = |tok: &Tok| told(tok) && !new.iter().any(|kept| same(kept, tok));
    for start in starts {
        let mut from = start;
        // 앞에서 정한 말과 까닭은 많아야 두 문장이다.
        for _ in 0..3 {
            from = if from == start {
                sentence(old, start - 1).start
            } else if from > 0 {
                sentence(old, from - 1).start
            } else {
                break;
            };
            if start - from > LONGEST {
                break;
            }
            for cut in from + 1..=start {
                let Some(left) = left(old, from, cut) else { continue };
                let (first, next) = (from..cut, start..old.len());
                let kept = old[..cut].iter().zip(&new).take_while(|(old, new)| old.core == new.core).count();
                let kept = kept.saturating_sub(from).min(first.len() - 1);
                if !gives_way(old, &first, &(cut..start), &next, left, kept) {
                    continue;
                }
                if let Some((text, head)) = rebuilt(old, &first, &next, &new, kept, judge) {
                    let dropped = as_said(old, from + head..start);
                    return (!dropped.is_empty() && read(&dropped).iter().any(lost))
                        .then_some(Unsure { text, dropped });
                }
                // 까닭을 남긴 답. "비 그쳤네. 그냥 걸어가자."
                let reason = if (cut..start).contains(&aligned) && opens(old, aligned) {
                    aligned
                } else if start == last {
                    sentence(old, last.saturating_sub(1)).start
                } else {
                    start
                };
                // "내일 보자. 아 내일은 출장이다. 모레 보자."에서 까닭만 남으면 무엇이 출장인지 알 수 없다.
                let named = old[reason..start]
                    .iter()
                    .any(|tok| old[first.clone()].iter().any(|was| is_item(was) && same(was, tok)));
                let points = old[reason].starts_in(&["거기", "거긴", "그때", "그땐", "그날"]);
                if reason >= cut
                    && reason < start
                    && !points
                    && !named
                    && let Some((text, head)) = rebuilt(old, &first, &(reason..old.len()), &new, kept, judge)
                {
                    let dropped = as_said(old, from + head..reason);
                    return (!dropped.is_empty() && read(&dropped).iter().any(lost))
                        .then_some(Unsure { text, dropped });
                }
            }
        }
    }
    None
}

/// 뺀 말을 말한 그대로 이은 글. 앞뒤 끝의 신호와 감탄만 뺀다.
fn as_said(old: &[Tok], range: Range<usize>) -> String {
    let edge = |at: &usize| {
        is_signal(old, *at) || denies_it(old, *at) || old[*at].is(&["아", "앗", "어", "음", "oh", "hmm", "ugh"])
    };
    let Some(from) = range.clone().find(|at| !edge(at)) else { return String::new() };
    let end = range.end;
    let mut to = range.rev().find(|at| !edge(at)).unwrap_or(from);
    // "No, it's too small for that."의 "that"은 신호의 일부가 아니라 말의 끝이다. 신호는 처음부터 뗀다.
    let starts =
        |at: usize| cue(old, at).is_some() && !old[at].is(&["that"]) || denies_it(old, at) || is_signal_word(&old[at]);
    while to + 1 < end && !old[to].closes() && !starts(to + 1) {
        to += 1;
    }
    let words = old[from..=to].iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>().join(" ");
    words.trim_end_matches(['.', ',', '?', '!']).to_owned()
}

/// `at`에서 새 말이 시작할 수 있는지 여부. "점심은 냉면 / 먹자"의 "먹자"는 앞의 말에 이어진다.
fn opens(old: &[Tok], at: usize) -> bool {
    let before = &old[at - 1];
    before.closes()
        || before.is_verb()
        || before.is_surely_verb()
        || before.requests()
        || follows_reason(old, at)
        || before.ends_in(&["다", "요"]) && before.josa().is_empty()
        || before.core.is_ascii() && old[at].is(&["let's", "i'll", "we'll", "set", "make", "it's"])
}

/// `at`의 앞에서 까닭이나 신호가 끝났는지 여부. "6명이니까 / 3병", "습해서 / 언덕 위로"
fn follows_reason(old: &[Tok], at: usize) -> bool {
    const ENDS: [&str; 22] = [
        "서",
        "서요",
        "니까",
        "니까요",
        "려면",
        "지",
        "구나",
        "네",
        "네요",
        "대",
        "래",
        "이래",
        "길래",
        "더라",
        "싶어",
        "겠다",
        "잖아",
        "거든",
        "라서",
        "다니까",
        "으니",
        "우니",
    ];
    let before = &old[at - 1];
    before.ends_in(&ENDS) && before.josa() != "에서"
        || before.is(&["so", "에이", "아이고", "아", "앗"])
        || before.core.is_ascii() && before.raw.ends_with(',')
        || (0..at).rev().take(4).any(|from| cue(old, from).is_some_and(|(range, _)| range.end == at))
}

/// `from..cut`이 앞에서 정한 말이면 맺은 모양.
fn left(old: &[Tok], from: usize, cut: usize) -> Option<Left> {
    let last = &old[cut - 1];
    // "이거 제가 한 거 아니에요."의 "아니에요"는 신호가 아니다.
    if old.get(cut).is_some_and(|tok| tok.raw.ends_with(['.', '?', '!']) && tok.core.starts_with("아니"))
        && !last.closes()
    {
        return None;
    }
    let signal = old.get(cut).is_some_and(|tok| tok.is(&["아", "앗", "에이", "아이고", "어", "아니지"]))
        || cue(old, cut).is_some();
    if gives_up(old, cut - 1) {
        // "닫으려다가 더워서 그냥 뒀어. 문 닫아 줘."의 뒤는 다른 일이다.
        return (sentence(old, from).end == old.len()).then_some(Left::Quit);
    }
    if signal && asks(last) {
        return Some(Left::Asked);
    }
    let verb = old[from..cut].iter().any(|tok| tok.is_verb() || tok.is_surely_verb() || tok.requests());
    if signal && !last.closes() && !verb && !last.core.is_ascii() {
        return Some(Left::Broken);
    }
    // 문장 부호 없이 이어 말한 글. "버스 타고 갈게 지금 보니까 막차 끊겼네 택시 타고 갈게"
    let parts = old.get(cut).is_some_and(|next| {
        orders(last, next)
            || last.is(&["사와", "가져와", "데려와", "다녀와"]) && !next.is_verb()
            || last.ends_in(&["게", "게요", "래", "래요", "자", "야지", "야겠다", "와"]) && last.is_verb() && !next.is_verb()
            // "Let's sit outside it's too windy let's sit inside"
            || old[from].is(&["let's", "i'll", "we'll"]) && next.is(&["it's", "that's", "there's", "but"])
            // 같은 말로 다시 시작했다. "커피 두 잔 주세요 커피 세 잔 주세요"
            || cut - from > 1 && next.core == old[from].core && !last.josa().ends_with('도')
    });
    (last.closes() || parts || signal && (verb || last.core.is_ascii())).then_some(Left::Whole)
}

/// 앞에서 정한 말(`first`)이 마지막에 정한 말(`next`)에 자리를 내주었는지 여부. `why`는 그 사이의 말이다.
fn gives_way(
    old: &[Tok],
    first: &Range<usize>,
    why: &Range<usize>,
    next: &Range<usize>,
    left: Left,
    kept: usize,
) -> bool {
    let (was, now) = (&old[first.clone()], &old[next.clone()]);
    // 답에 남은 낱말은 거둔 것이 아니다. 영어는 문장을 통째로 견준다.
    let rest = if now.iter().all(|tok| tok.core.is_ascii()) { was } else { &was[kept..] };
    let both = |tok: &Tok| {
        !is_named_do(tok) && tok.josa().ends_with('도') || tok.is(&["또", "둘", "각각", "모두", "also", "too", "both"])
    };
    let topics = |toks: &[Tok]| -> Vec<String> {
        toks.iter()
            .filter(|tok| is_topic(tok) && !tok.is_verb() && !tok.is(&MODIFIERS))
            .map(|tok| tok.stem().to_owned())
            .collect()
    };
    let mine = topics(was);
    let lost = |tok: &Tok| !now.iter().any(|other| same(other, tok));
    if why.is_empty() && !restarts(old, first, next)
        || brings_more(old, first, why, next)
        // "아침 9시 10시에 전화 주세요"
        || left == Left::Whole && kept > 0 && was[..kept].iter().any(|tok| matches!(tok.value, Some(Value::Time { .. })) && lost(tok))
            && now.iter().any(|tok| matches!(tok.value, Some(Value::Time { .. })))
        // "아침엔 죽으로 아 저녁엔 밥으로 차려 주세요."
        || now.iter().any(|tok| is_topic(tok) && is_when(tok) && lost_topic(was, tok))
        // "비 오면 택시 타자. 아니다 버스 타자."에서 조건은 거두지 않았다.
        || was.iter().any(|tok| is_condition(tok) && lost(tok))
        || tells_to(old, why)
        || now.iter().any(both)
        || now[..now.len() - 1].iter().any(Tok::closes)
        || link(was).is_some()
        || old[why.clone()].iter().any(Tok::requests)
        || now.iter().any(|tok| {
            // "아홉 시는 돼야겠다"의 "는"은 화제가 아니다.
            tok.value.is_none()
                && !topics(std::slice::from_ref(tok))
                    .iter()
                    .all(|topic| was.iter().any(|other| other.stem() == topic) || tok.value.is_none() && !is_when(tok) && is_plain_topic(tok))
        })
        || order(was).is_some() && order(was) != order(now)
        || was.iter().any(did)
    {
        return false;
    }
    // "아니지", "아니다"처럼 분명한 신호만 있고 다른 말이 없다.
    let plainly = why.clone().any(|at| denies_it(old, at) && !old[at].is(&["됐다", "됐어", "됐고"]))
        && why.clone().all(|at| {
            is_signal(old, at)
                || is_filler(&old[at])
                || denies_it(old, at)
                || old[at].is(&["다시", "그래", "그냥", "아니지", "아니면"])
        });
    let firm = plainly || (why.start..=why.end).any(|at| at < old.len() && revokes(old, at));
    if cares(was) && (!firm && left != Left::Quit || !is_same_deed(was, now)) {
        return false;
    }
    match left {
        Left::Quit | Left::Asked => {
            // "택시 탈까 하다가 그냥 걸어왔어"
            let plain = now.iter().any(|tok| tok.is(&["그냥", "원래대로", "그대로"]));
            let held = !mine.is_empty() || was.iter().any(|tok| matches!(tok.josa(), "을" | "를"));
            let deed = |tok: &&Tok| {
                tok.is_verb() || tok.is_surely_verb() || tok.ends_in(&["려고", "려", "려다가", "려다", "까"])
            };
            let again = was.iter().filter(deed).any(|tok| {
                now.iter().any(|other| other.value.is_none() && other.core.chars().next() == tok.core.chars().next())
            });
            plainly && covers(rest, now) || plain || again && !cares(was) || held && covers(rest, now)
        }
        Left::Broken => covers(rest, now),
        Left::Whole => {
            // "점심은 국수 먹자. 돈은 내가 낼게. 아 국수는 어제 먹었지. 돈가스 먹자."의 가운데에는 할 일이 있다.
            let mut parts = old[why.clone()].split_inclusive(Tok::closes).scan(why.start, |from, part| {
                let range = *from..*from + part.len();
                *from = range.end;
                Some(range)
            });
            let asked = parts.any(|part| tells_to(old, &part));
            let exists = was.last().is_some_and(|last| last.starts_in(&["있"]));
            let called = now.iter().any(|tok| tok.is(&["it", "them", "him", "her", "one"]));
            let hinted = why.clone().any(|at| cues(old, at, false));
            // "맨 앞자리에 앉을게요. 아 멀미 나겠네요. 가운데 자리에 앉을게요."처럼 스스로 하겠다고 한 것은 하나를 고른 것이다.
            let mine_to_do = |toks: &[Tok]| {
                toks.last().is_some_and(|last| last.ends_in(&["게", "게요", "자", "겠습니다", "시다", "시죠", "하죠"]))
                    || toks.first().is_some_and(|tok| tok.is(&["let's", "i'll", "we'll"]))
                    || toks.iter().any(|tok| tok.is(&["me"]))
            };
            let chosen = mine_to_do(was) && mine_to_do(now) && !marks_both(old, first, why, next) && !cares(was);
            // "1번 문제 풀어. … 2번 문제 풀어."처럼 온전히 두 번 시켰으면 둘 다 하라는 말이다. 화제를 줄였거나, 다시 불렀거나, 가는 길을
            // 고른 말만 본다.
            let way = |toks: &[Tok]| toks.iter().any(|tok| tok.josa() == "로" || tok.josa() == "으로");
            let so = old[why.clone()].last().is_some_and(|tok| tok.is(&["so"]))
                && fails_in_english(&old[why.start..why.end - 1]);
            let short = !mine.is_empty() || called || chosen || so || way(was) && way(now) && mine.is_empty();
            // 영어의 "so"와 "out"은 까닭을 잇거나 다른 낱말에 붙은 것일 수 있어 그것만으로는 싫다는 말이 아니다.
            let opposed = if now.iter().all(|tok| tok.core.is_ascii()) {
                fails_in_english(&old[why.clone()]) || bars(&old[why.clone()])
            } else {
                against(old, first, why)
            };
            (why.is_empty()
                || reframed(old, first, why, next, rest)
                || replaced(old, first, why, next)
                || cancels(was, now)
                || called_back(old, first, why, next, rest))
                && !asked
                || plainly
                    && covers(rest, now)
                    && (same_act(was, now) && !vague(was, now) || !mine.is_empty() && !lost_nothing(rest))
                || !asked
                    && !exists
                    && short
                    && !tends(was)
                    && same_act(was, now)
                    && covers(rest, now)
                    && (firm || now.iter().all(|tok| tok.core.is_ascii()) || places_only_in(rest, now) <= 1)
                    && (opposed || so || called && hinted || firm && excuses(old, why))
        }
    }
}

/// 사이에 멈추는 신호만 있고, 같은 말의 한 자리만 바꾸어 다시 말했는지 여부. "설탕 두 스푼 넣어. 아 잠깐 반 스푼만 넣어."
///
/// 앞뒤에서 같은 낱말을 떼고 남은 것만 본다. 단위나 이름을 몰라도 알 수 있다.
fn called_back(old: &[Tok], first: &Range<usize>, why: &Range<usize>, next: &Range<usize>, rest: &[Tok]) -> bool {
    const STOPS: [&str; 6] = ["잠깐", "잠깐만", "잠깐만요", "잠시만", "잠시만요", "가만"];
    /// 바꾼 자리의 낱말 수
    const LONGEST: usize = 3;
    let now = &old[next.clone()];
    let only = why.clone().all(|at| is_signal(old, at) || is_filler(&old[at]) || denies_it(old, at));
    let stops = why.clone().any(|at| old[at].is(&STOPS) || denies_it(old, at));
    let tail = rest.iter().rev().zip(now.iter().rev()).take_while(|(was, now)| was.core == now.core).count();
    let (was, new) = (&rest[..rest.len() - tail], &now[..now.len() - tail]);
    let (Some(gone), Some(put)) = (was.last(), new.last()) else { return false };
    let role = |tok: &Tok| match same_josa(tok.josa()) {
        "로" | "에" | "에서" | "한테" | "에게" | "께" => tok.josa().to_owned(),
        _ => String::new(),
    };
    // "이모네 집으로"를 "고모네 집으로"로 바꾸면 조사는 같은 낱말에 붙어 있다.
    let shared = tail > 1 && !role(&now[new.len()]).is_empty();
    let placed = !role(gone).is_empty() && same_josa(gone.josa()) == same_josa(put.josa());
    let half = new[0].core.split(' ').next().is_some_and(|word| ["반", "반만"].contains(&word))
        && new.len() <= 2
        && (was.len() == 1 && was[0].value.is_some() || was.len() == 2 && was[0].is(&["한", "두", "세", "네"]));
    // "거실 불 꺼 줘. 잠깐만 안방 불 꺼 줘."나 "2층 불 꺼 줘. 잠깐만 3층 불 꺼 줘."처럼 같은 이름을 꾸미는 말만 바꾸었다.
    let floor =
        |value: &Value| matches!(value, Value::Number { unit, .. } if ["층", "호", "호실"].contains(&unit.as_str()));
    let name = |tok: &Tok| {
        tok.value.as_ref().is_none_or(floor) && tok.josa().is_empty() && !tok.is_verb() && !tok.is_surely_verb()
    };
    let owned = tail > 1
        && was.len() == 1
        && new.len() == 1
        && name(gone)
        && name(put)
        && !now[new.len()].is_verb()
        && !now[new.len()].is_surely_verb()
        && !now[new.len()].requests();
    let inner = |toks: &[Tok]| toks[..toks.len() - 1].iter().any(|tok| !role(tok).is_empty());
    only && stops
        && tail > 0
        && was.len().max(new.len()) <= LONGEST
        && (placed || shared || half || owned)
        && !inner(was)
        && !inner(new)
        && !cares(rest)
        && !marks_both(old, first, why, next)
}

/// 앞에서 정한 것을 거두었다는 것이 말에 드러나고, 답이 새로 정한 말을 모두 남겼으면 넣을 글과 뺀 말.
///
/// "치킨 시킬까? 아니다 피자로 하자."처럼 거둔다는 신호가 있어야 한다. 하는 일의 낱말이 같은지와 까닭의 뜻은 묻지 않는다.
fn evident(old: &[Tok], judge: &mut Judge) -> Option<Unsure> {
    const LONGEST: usize = 60;
    /// 앞에서 정한 말 가운데 답에 남긴 낱말의 수
    const HEAD: usize = 5;
    let new = read(judge.answer);
    if old.len() > LONGEST || new.is_empty() {
        return None;
    }
    let is_no = |at: usize| {
        denies_it(old, at) && !old[at].is(&["아니면", "됐다", "됐어", "됐고"])
            || old[at].is(&["아니요", "아뇨", "아니에요"])
            || old[at].is(&["wait"]) && at > 0 && old[at - 1].is(&["no", "oh"])
    };
    // 새로 정한 말의 끝. 뒤에 까닭을 덧붙였으면 그 앞이다.
    let ends = (1..=old.len()).rev().filter(|&end| end == old.len() || old[end - 1].closes() || opens(old, end));
    for end in ends {
        // 답의 끝과 똑같이 끝나야 한다.
        if old[end - 1].core != new[new.len() - 1].core {
            continue;
        }
        for start in (1..end).rev() {
            if new.len() + 1 < end - start {
                break;
            }
            if !new[new.len().saturating_sub(end - start)..]
                .iter()
                .zip(&old[start..end])
                .all(|(new, old)| new.core == old.core || same(new, old))
            {
                continue;
            }
            let Some(told) = taken_back(old, start..end, &new, &is_no, judge, HEAD) else { continue };
            return Some(told);
        }
    }
    None
}

/// `next`가 새로 정한 말일 때 그 앞에서 거둔 말을 찾아 뺀 글.
fn taken_back(
    old: &[Tok],
    next: Range<usize>,
    new: &[Tok],
    is_no: &dyn Fn(usize) -> bool,
    judge: &mut Judge,
    longest: usize,
) -> Option<Unsure> {
    let raw = |range: Range<usize>| old[range].iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>();
    let kept = new.len().checked_sub(next.len())?;
    let head = old.iter().zip(new).take_while(|(old, new)| old.core == new.core).count().min(kept);
    let first = sentence(old, head.min(next.start - 1)).start;
    if head != kept || head - first.min(head) > longest {
        return None;
    }
    let decides = |toks: &[Tok]| {
        toks.iter().rev().find(|tok| !is_filler(tok) && !is_signal_word(tok)).is_some_and(|last| {
            last.is_verb() && last.ends_in(&["게", "게요", "자", "래", "래요", "시다", "시죠", "하죠", "까", "까요"])
        }) || toks[0].is(&["let's", "i'll", "we'll"])
    };
    // 앞에서 정한 말의 끝
    let cut = (head.max(first + 1)..next.start).find(|&at| is_no(at))?;
    let gap = (cut..next.start)
        .filter(|&at| !(is_no(at) || is_signal(old, at) || is_filler(&old[at]) || is_signal_word(&old[at])));
    let gap: Vec<Tok> = gap.map(|at| old[at].clone()).collect();
    let (was, why, now) = (&old[first..cut], &old[cut..next.start], &old[next.clone()]);
    let after = &old[next.end..];
    // 앞에서 정한 바로 그 이름을 다시 부르는지 본다. "토요일은 …", "버스가 …", "거기 …"
    let calls = |toks: &[Tok]| {
        toks.iter().any(|tok| {
            tok.starts_in(&["거기", "거긴", "그건", "그날", "그때", "그땐"])
                || tok.is(&["it", "it's", "they", "they're", "that's"])
                || !tok.is_verb()
                    && is_item(tok)
                    && was.iter().any(|old| !old.is_verb() && is_item(old) && old.stem() == tok.stem())
        })
    };
    let more = |tok: &Tok| {
        !is_named_do(tok) && tok.josa().ends_with('도')
            || tok.is(&["또", "둘", "각각", "모두", "그리고", "also", "too", "both", "again", "and", "well"])
    };
    // 까닭 속의 "어제도"는 둘 다라는 말이 아니다.
    let both = now.iter().any(more) || was.iter().any(more) || why.iter().any(|tok| tok.is(&["또", "그리고", "also"]));
    let strange = now.iter().any(|tok| {
        is_topic(tok)
            && is_item(tok)
            && !tok.is_verb()
            && !is_plain_topic(tok)
            && !was.iter().any(|old| old.stem() == tok.stem())
    });
    // 사이에 따로 시킨 일이 있으면 그것까지 빠진다.
    let mut at = cut;
    let mut tasks = false;
    while at < next.start {
        let end = sentence(old, at).end.min(next.start);
        let repeats = old[at..end]
            .iter()
            .filter(|tok| is_item(tok) && !tok.is_verb())
            .all(|tok| now.iter().any(|new| same(new, tok)));
        tasks |= !repeats && (tells_to(old, &(at..end)) || old[at..end].iter().any(Tok::requests));
        at = end;
    }
    // "아니 큰 소리로. 이모한테 인사해."의 신호는 어떻게 할지를 고친 것이다.
    let aside = why.last().is_some_and(|last| last.closes() && !last.is_verb() && !last.is_surely_verb())
        && why.iter().any(|tok| {
            is_item(tok)
                && !now.iter().any(|new| same(new, tok) || new.stem() == tok.stem() || tok.core.starts_with(new.stem()))
        });
    let english = now.iter().all(|tok| tok.core.is_ascii());
    let sure = !(aside && !english) && (!english || decides(was) || same_act(was, now));
    // 앞에서 정한 말은 맺은 말이어야 한다. "서울역에서 타고 아니 용산역에서 내리면 돼."
    let whole = was.last().is_some_and(|last| last.closes() || last.requests() || asks(last)) || decides(was);
    let lost = &old[head.max(first)..cut];
    // "3시에 머리 염색해 줘. 아니다 4시에 해 줘."를 "4시에 해 줘."로 적으면 무엇을 하는지 빠진다.
    let thin = now
        .iter()
        .all(|tok| tok.value.is_some() || is_filler(tok) || tok.requests() || tok.core.starts_with(['해', '하', '할']));
    // "Let's Let's go", "운동화 구두 신고"
    let before = (head > first).then(|| &old[head - 1]);
    let doubled = before.is_some_and(|last| {
        old[first..head].iter().any(|tok| tok.core == now[0].core)
            || !is_topic(last)
                && !english
                && lost.first().is_some_and(|tok| {
                    tok.is_verb() || tok.is_surely_verb() || now.iter().any(|new| new.core == tok.core)
                })
    });
    // 마지막 말의 앞쪽을 빼고 적었으면 그 말은 답의 앞에 남아 있어야 한다. "I'll call you tonight, … I'll call tomorrow"
    let clause = (cut..=next.start).rev().find(|&at| at == cut || opens(old, at) || is_no(at - 1)).unwrap_or(cut);
    let continues = old[clause..next.start].iter().all(|tok| {
        clause == cut
            || is_filler(tok)
            || tok.is(&["do", "it"])
            || is_signal_word(tok)
            || old[first..head].iter().any(|kept| kept.core == tok.core)
    });
    let topic = lost.iter().any(|tok| is_topic(tok) && is_item(tok) && !tok.is_verb() && !is_plain_topic(tok));
    // 뒤에 덧붙인 말은 거둔 것을 두고 한 말일 때만 뺀다. "치킨은 어제 먹었잖아"
    let trailing = after.is_empty() || calls(after) && !after.iter().any(Tok::requests) && !decides(after);
    // "이모 불러 와. 아니요 저는 됐어요. 고모 불러 와."의 "아니요"는 다른 물음에 한 대답이다. 신호와 새로 정한 말의 사이에는 같은 말이나, 거둔
    // 것을 두고 한 말만 올 수 있다.
    let again = gap.iter().any(is_item)
        && gap
            .iter()
            .filter(|tok| is_item(tok))
            .all(|tok| now.iter().any(|new| same(new, tok) || new.stem() == named_stem(tok)));
    let answered =
        !gap.is_empty() && !again && !calls(&gap) && !old[first..head].iter().any(|kept| kept.core == gap[0].core);
    if !sure
        || answered
        || !whole
        || link(was).is_some()
        || topic
        || !lost.iter().any(|tok| is_item(tok) || tok.is(&["tonight", "today", "tomorrow"]))
        || !(english && now[0].is(&["let's"]) && was[0].is(&["let's"]) || covers(lost, now))
        || vague(was, now) && !(now.len() > 1 && matches!(now[now.len() - 2].josa(), "로" | "으로"))
        || thin && lost.iter().any(|tok| is_item(tok) && tok.value.is_none())
        || doubled
        || now.len() == 1 && head == first && !now[0].is_verb() && !now[0].ends_in(&["요"])
        || !continues
        || now[..now.len() - 1].iter().any(Tok::closes)
        || sentence(old, cut - 1).start != first
        || !trailing
        || both
        || strange
        || tasks
        || cares(was)
        || was.iter().any(|tok| is_condition(tok) || did(tok))
        || now.iter().all(|tok| !is_item(tok) && !tok.core.is_ascii())
        || order(was).is_some() && order(was) != order(now)
    {
        return None;
    }
    let text = judge.accepts([raw(0..head), raw(next.clone())].concat().join(" "))?;
    // "Let's order … Let's get …"의 "Let's"는 뒤의 것이 남았다고 본다.
    let shift =
        (first..head).rev().zip((cut..next.start).rev()).take_while(|(a, b)| old[*a].core == old[*b].core).count();
    let mut dropped = as_said(old, head - shift..next.start - shift);
    if !after.is_empty() {
        dropped = format!("{dropped}. {}", as_said(old, next.end..old.len()));
    }
    Some(Unsure { text, dropped })
}

/// "회색이요"의 "회색"
fn named_stem(tok: &Tok) -> &str {
    ["이요", "이에요", "예요", "요"].iter().find_map(|tail| tok.core.strip_suffix(tail)).unwrap_or(tok.stem())
}

/// 거둔다는 신호이거나 뜻 없이 멈춘 말인지 여부.
fn is_signal_word(tok: &Tok) -> bool {
    tok.is(&["아", "앗", "어", "음", "oh", "no", "wait", "에이"])
}

/// 새로 정한 말이 무엇을 할지 줄였는지 여부. "금요일에 청소할게 아니 토요일에 할게"를 "토요일에 할게"로 적으면 청소가 빠진다.
fn vague(was: &[Tok], now: &[Tok]) -> bool {
    let (Some(old), Some(new)) = (was.last(), now.last()) else { return false };
    let doing = |tok: &Tok| tok.core.starts_with(['할', '하', '해']) || tok.is(&["it", "줘", "주세요"]);
    let bare =
        doing(new) && (now.len() < 2 || now[now.len() - 2].value.is_some() || !now[now.len() - 2].josa().is_empty());
    bare && !doing(old) || now.iter().any(|tok| tok.is(&["do"])) && !was.iter().any(|tok| tok.is(&["do"]))
}

/// "제주도", "복도"처럼 "도"로 끝나는 이름인지 여부.
pub fn is_named_do(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const NAMES: [&str; 18] = [
        "제주도", "강원도", "경기도", "충청도", "전라도", "경상도", "독도", "울릉도", "강화도", "복도", "포도", "지도", "온도", "속도", "정도", "파도", "각도", "철도",
    ];
    tok.is(&NAMES)
}

/// 조건을 붙인 말인지 여부. "짜장면", "화면"은 이름이다.
fn is_condition(tok: &Tok) -> bool {
    const NAMES: [&str; 11] = ["장면", "라면", "냉면", "쫄면", "빔면", "화면", "정면", "측면", "앞면", "뒷면", "당면"];
    !tok.is(&["outside", "inside"]) && tok.supposes() && !NAMES.iter().any(|name| tok.core.ends_with(name))
}

/// 때를 화제로 한 말이 앞에도 있고 그 때가 다른지 여부.
fn lost_topic(was: &[Tok], topic: &Tok) -> bool {
    was.iter().any(|tok| is_topic(tok) && is_when(tok) && tok.stem() != topic.stem())
}

/// 답에서 빠져도 무엇을 두고 한 말인지 알 수 있는 화제인지 여부. "나는", "이번에는", "내일은"
fn is_plain_topic(tok: &Tok) -> bool {
    matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }))
        || tok.is(&["나는", "난", "저는", "전", "우리는", "우린", "저희는", "이번에는", "이번엔", "오늘은", "지금은"])
}

/// 때나 곳이나 수를 거둔 것이 없는지 여부. "커튼은 달자. 아니다 액자 걸자."
fn lost_nothing(was: &[Tok]) -> bool {
    !was.iter().any(|tok| is_item(tok) && (tok.value.is_some() || matches!(tok.josa(), "에" | "에서" | "로" | "으로")))
}

/// 시킨 일이 같은지 여부. "넣어"와 "넣어", "받아 줘"와 "잠가 줘"는 다르다.
fn same_act(was: &[Tok], now: &[Tok]) -> bool {
    if now.iter().all(|tok| tok.core.is_ascii()) {
        // "get in"과 "get out"
        const WAYS: [&str; 6] = ["in", "out", "on", "off", "up", "down"];
        let way = |toks: &[Tok]| toks.iter().take(4).find(|tok| tok.is(&WAYS)).map(|tok| tok.core.clone());
        let apart = way(was).zip(way(now)).is_some_and(|(was, now)| was != now)
            && was.iter().zip(now).take(2).any(|(was, now)| was.is(&WAYS) && now.is(&WAYS));
        return !apart && is_same_deed(was, now);
    }
    let helps = |tok: &Tok| tok.starts_in(&["줘", "주세", "주시", "드릴", "드려"]);
    let alike = was.iter().rev().zip(now.iter().rev()).take_while(|(was, now)| was.core == now.core).count();
    // "놔 줘"는 "줘"만 같아서는 같은 일이 아니고, "한 다발 주세요"의 "주세요"는 달라는 말이다.
    let gives =
        |toks: &[Tok]| toks.len() > 1 && !toks[toks.len() - 2].is_verb() && !toks[toks.len() - 2].is_surely_verb();
    if alike > 1 || alike == 1 && now.last().is_some_and(|last| !helps(last) || gives(was) && gives(now)) {
        return true;
    }
    let act = |toks: &[Tok]| {
        let mut words =
            toks.iter().rev().filter(|tok| !tok.starts_in(&["줘", "주세", "주시", "드릴", "드려", "놔", "둬"]));
        words.next().filter(|tok| tok.is_verb() || tok.is_surely_verb()).map(|tok| tok.core.clone())
    };
    // "2시에 출발하자"와 "11시에 나가자"
    let leaves = |word: &str| ["출발", "나가", "나서", "떠나"].iter().any(|verb| word.starts_with(verb));
    // "목요일 3시로 할게요"와 "금요일 3시로 부탁드려요"
    let settles = |toks: &[Tok]| {
        toks.last().is_some_and(|last| {
            last.is(&[
                "할게",
                "할게요",
                "하자",
                "하죠",
                "해요",
                "할래",
                "할래요",
                "부탁해요",
                "부탁드려요",
                "부탁드립니다",
                "주세요",
                "줘",
            ])
        }) && toks.iter().any(|tok| matches!(tok.josa(), "로" | "으로"))
    };
    // "입어야지"와 "입을래"
    let root = |word: &str| word.chars().next().filter(|root| "입먹타사앉마".contains(*root));
    act(was).zip(act(now)).is_some_and(|(was, now)| {
        was == now || leaves(&was) && leaves(&now) || root(&was).is_some() && root(&was) == root(&now)
    }) || settles(was) && settles(now)
}

/// 앞에서 정한 때, 곳, 수를 마지막에 정한 말에서 모두 다시 정했는지 여부. "수요일에 회의실에서 해"의 회의실은 "목요일에 해"에 없다.
fn covers(was: &[Tok], now: &[Tok]) -> bool {
    if now.iter().all(|tok| tok.core.is_ascii()) {
        const LIGHT: [&str; 22] = [
            "it", "them", "him", "her", "a", "an", "the", "my", "your", "me", "for", "in", "on", "at", "by", "to",
            "let's", "so", "i'll", "we'll", "please", "one",
        ];
        let words = |here: &[Tok], there: &[Tok]| {
            here.iter()
                .filter(|tok| !tok.is(&LIGHT) && !is_filler(tok) && !there.iter().any(|other| same(tok, other)))
                .count()
        };
        // "Seat the band by the window"의 band는 "them"으로 다시 말했다.
        let called = usize::from(now.iter().any(|tok| tok.is(&["it", "them", "him", "her", "one"])));
        return words(was, now) <= words(now, was) + called;
    }
    let kind = |toks: &[Tok], at: usize| {
        let tok = &toks[at];
        let adverb = tok.is(&["새로", "바로", "그대로", "원래대로", "따로", "말에", "초에", "중순에"])
            || tok.core.ends_with('째');
        // "따뜻한 걸로"
        if tok.is(&["걸로", "거로", "것으로"]) {
            return Some('곳');
        }
        if adverb || tok.is_verb() || tok.is_surely_verb() || is_topic(tok) || !is_item(tok) {
            return None;
        }
        match tok.value {
            Some(Value::Day("오전" | "오후" | "아침" | "점심" | "저녁" | "밤" | "새벽")) => Some('반'),
            Some(Value::Day(_)) => Some('날'),
            Some(Value::Time { .. }) => Some('시'),
            Some(_) => Some('수'),
            None => match tok.josa() {
                "에서" | "에" | "로" | "으로" => Some('곳'),
                "에게" | "한테" | "께" => Some('람'),
                "을" | "를" => Some('것'),
                "이" | "가" => Some('이'),
                // "역 앞에서"의 "역"은 뒤의 말을 꾸민다.
                _ => None,
            },
        }
    };
    let mut kinds: Vec<(char, usize)> = (0..now.len()).filter_map(|at| kind(now, at).map(|kind| (kind, at))).collect();
    // "마당 앞쪽에"를 "뒤쪽에"로 바꾼 말에서는 어디의 뒤쪽인지 빠진다.
    let beside = |tok: &Tok| tok.starts_in(&["앞", "뒤", "위", "아래", "옆", "왼쪽", "오른쪽"]);
    let lost = |at: &usize| !now.iter().any(|tok| same(tok, &was[*at]));
    (0..was.len()).filter(lost).filter_map(|at| kind(was, at).map(|kind| (kind, at))).all(|(kind, at)| {
        // "이번 주 토요일"의 "이번 주"는 다시 말하지 않아도 안다.
        if kind == '날'
            && was[at].raw.starts_with("이번")
            && was.get(at + 1).is_some_and(|tok| matches!(tok.value, Some(Value::Day(_))))
        {
            return true;
        }
        // "떡볶이 시키자 … 김밥 시키자"의 "떡볶이"는 조사가 붙은 말이 아니다.
        let bare = |tok: &Tok| is_item(tok) && !tok.is_verb() && tok.value.is_none() && tok.josa().is_empty();
        if kind == '이' && now.iter().any(bare) {
            return true;
        }
        let way = |tok: &Tok| matches!(tok.josa(), "로" | "으로");
        let fits = |&(other, new): &(char, usize)| {
            other == kind || kind == '반' && other == '시' || way(&was[at]) && way(&now[new])
        };
        let Some(found) = kinds.iter().position(fits) else { return false };
        let new = kinds.remove(found).1;
        // "다음 주 화요일에 아니 수요일에"는 어느 주인지 빠진다.
        let days = |tok: &Tok| tok.raw.split_whitespace().count();
        let vague = kind == '날' && days(&was[at]) > days(&now[new]) && !was[at].raw.starts_with("이번")
            || kind == '곳' && beside(&now[new]) && new == 0 && at > 0 && was[at - 1].josa().is_empty();
        !vague
    })
}

/// 앞의 화제와 마지막에 정한 말로 만든 글이 모델의 답이면 그 글과, 앞에서 남긴 낱말의 수.
fn rebuilt(
    old: &[Tok],
    first: &Range<usize>,
    next: &Range<usize>,
    new: &[Tok],
    same: usize,
    judge: &mut Judge,
) -> Option<(String, usize)> {
    let raw = |range: Range<usize>| old[range].iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>();
    // 답에서 화제까지 빠졌으면 무엇을 두고 한 말인지 알 수 없다.
    let topic = old[first.clone()]
        .iter()
        .rposition(|tok| is_topic(tok) && is_item(tok) && !tok.is_verb() && !is_plain_topic(tok));
    let toks = &old[first.clone()];
    let meant = toks.last().is_some_and(asks) || gives_up(old, first.end - 1);
    let object = toks.iter().position(|tok| matches!(tok.josa(), "을" | "를") && is_item(tok));
    let least = topic.or(object.filter(|_| meant)).map_or(0, |at| at + 1);
    let english = old[next.clone()].iter().all(|tok| tok.core.is_ascii());
    for head in (least..=first.len().min(least + 4)).chain((same > least + 4).then_some(same)) {
        let kept = &old[first.start..first.start + head];
        if head != same
            && kept.last().is_some_and(|tok| {
                let named = new.iter().take(2).any(|other| other.stem() == tok.stem() && is_topic(other));
                tok.josa().is_empty() && !named || !new.iter().any(|other| other.stem() == tok.stem())
            })
        {
            continue;
        }
        let mut kept = raw(first.start..first.start + head);
        // "아기 침대를 새로 살까. …"를 "아기 침대는 …"으로 적은 답
        if let Some(last) = kept.last_mut()
            && let Some(tok) =
                new.iter().find(|tok| tok.stem() == toks[head - 1].stem() && matches!(tok.josa(), "은" | "는"))
        {
            *last = tok.raw.as_str();
        }
        let kept_words = kept.clone();
        let words = [raw(0..first.start), kept, raw(next.clone())].concat().join(" ");
        // "Do it on Saturday."만 남으면 무엇을 하는지 알 수 없다.
        let pointed = toks.iter().take(3).any(|tok| tok.is(&["it", "them"]));
        let pointing =
            english && !pointed && old[next.clone()].iter().any(|tok| tok.is(&["it", "them", "him", "her", "one"]));
        if !pointing && let Some(text) = judge.accepts(words) {
            return Some((text, head));
        }
        // "금요일 3시로 부탁드려요"를 앞의 "할게요"로 맺은 답
        if !english && !pointing && toks.len() > head && next.len() > 1 && same_act(toks, &old[next.clone()]) {
            let end = raw(first.end - 1..first.end);
            let words = [raw(0..first.start), kept_words, raw(next.start..next.end - 1), end].concat().join(" ");
            if let Some(text) = judge.accepts(words) {
                return Some((text, head));
            }
        }
        if english {
            break;
        }
    }
    if !english {
        return None;
    }
    // "Seat the band by the window. … Seat them by the bar."의 "them"을 앞에서 부른 이름으로 바꾼 글
    let toks = &old[first.clone()];
    let verb = toks.iter().position(|tok| tok.is(&["the", "my", "a", "an", "your"]))?;
    // "Give her the meds"
    let verb = if verb > 1 && toks[verb - 1].is(&["her", "him", "me", "us", "them"]) { verb - 1 } else { verb };
    let end = (verb + 1..toks.len()).find(|&at| toks[at].is(&PLACES)).unwrap_or(toks.len() - 1);
    if end <= verb + 1 {
        return None;
    }
    let name = raw(first.start + verb..first.start + end).join(" ");
    let noun = toks[verb..].iter().position(|tok| tok.is(&PLACES)).map_or(toks.len() - 1, |at| verb + at - 1);
    let noun = toks[noun].raw.trim_end_matches([',', '.']);
    let words = old[next.clone()].iter().map(|tok| {
        if tok.is(&["it", "them", "him", "her"]) {
            name.as_str()
        } else if tok.is(&["one"]) {
            noun
        } else {
            tok.raw.as_str()
        }
    });
    let words = [raw(0..first.start), words.collect()].concat().join(" ");
    judge.accepts(words).map(|text| (text, 0))
}

/// "이 층 열람실"의 "이 층"을 2층으로 읽은 것. "이 층은 넓네"처럼 지금 있는 층일 수도 있지만, 거둔 말을 찾을 때는 층의 이름이기만 하면 된다.
fn floors(toks: Vec<Tok>) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::new();
    for tok in toks {
        let rest = tok.core.strip_prefix('층').filter(|rest| rest.is_empty() || tok.josa() == *rest);
        match (out.last(), rest) {
            (Some(last), Some(rest)) if last.raw == "이" && tok.value.is_none() => {
                let value = read(&format!("2층{rest}")).pop().and_then(|tok| tok.value);
                let raw = format!("이 {}", tok.raw);
                out.pop();
                out.push(Tok { raw, core: format!("2층{rest}"), value, ..tok });
            }
            _ => out.push(tok),
        }
    }
    out
}

/// 앞의 것을 거둔 까닭이 새로 정한 말의 뒤로 밀려 따로 선 답이면, 그 문장을 뺀 답과 말한 글에서 까닭이 있던 자리.
///
/// "꿀은 다음 주에 뜹시다. 아까시가 덜 피었네요."에서 앞의 문장만 남긴다.
fn without_reason(old: &[Tok], answer: &str) -> Option<(String, Range<usize>)> {
    let ends = |text: &&str| text.ends_with(['.', '?', '!']);
    let mut sentences: Vec<Vec<&str>> = vec![Vec::new()];
    for word in answer.split_whitespace() {
        sentences.last_mut()?.push(word);
        if ends(&word) {
            sentences.push(Vec::new());
        }
    }
    sentences.retain(|words| !words.is_empty());
    for at in 1..sentences.len() {
        let why = read(&sentences[at].join(" "));
        let Some(from) = (1..old.len()).find(|&from| {
            old[from..].len() > why.len() && old[from..].iter().zip(&why).all(|(old, new)| old.core == new.core)
        }) else {
            continue;
        };
        let place = from..from + why.len();
        let before = read(&sentences[..at].concat().join(" "));
        // 말할 때는 까닭의 뒤에 있던 말이 답에서는 앞에 있어야 밀린 것이다.
        let next = place.end..sentence(old, place.end).end;
        let moved = next.clone().any(|i| {
            let new = |tok: &Tok| tok.core == old[i].core;
            (is_item(&old[i]) || old[i].is_verb() && !old[i].closes())
                && before.iter().any(new)
                && !old[..place.start].iter().any(new)
        });
        if moved && tells_why(&why) {
            sentences.remove(at);
            return Some((sentences.concat().join(" "), place));
        }
    }
    None
}

/// 뒤로 옮겨 적은 까닭이 앞에서 정한 것을 거둔다는 뜻인지 여부.
fn withdraws(old: &[Tok], why: &Range<usize>) -> bool {
    // 모델이 "아"를 빼고 옮겨 적기도 한다. "6시에 저녁 먹자. 아 그때 택배 기사님 오신다."
    let from = sentence(old, why.start).start;
    let first = if from > 0 && (from..why.start).all(|at| is_signal(old, at) || is_filler(&old[at])) {
        sentence(old, from - 1)
    } else {
        sentence(old, why.start - 1)
    };
    let words = &old[first.clone()];
    // "오늘 회식은"은 답에 남는 화제다.
    let rest = &words[words.iter().rposition(is_topic).map_or(0, |at| at + 1).min(words.len() - 1)..];
    // "초대장 10장 뽑아 줘"의 "초대장"도 답에 남는 말이다.
    let bare = rest.len() > 2 && is_count(&rest[1]) && rest[0].value.is_none() && rest[0].josa().is_empty();
    let rest = &rest[usize::from(bare)..];
    let then = old[why.start..why.end].iter().take(2).any(|tok| tok.starts_in(&["그때", "그땐", "그날"]))
        && (first.end..=why.start).any(|at| old[at].is(&["아", "앗", "참"]));
    // "so we'll open at nine"은 정한 것을 바꾼다는 말이다.
    let so = old.get(why.end).is_some_and(|tok| tok.is(&["so"]))
        && old.get(why.end + 1).is_some_and(|tok| tok.is(&["we'll", "i'll", "let's"]));
    // "강의는 한 시간으로 짜 줘"처럼 얼마나 할지는 하나만 정할 수 있다.
    // "파도가 높다니까 작은 게 낫겠다"
    let prefers = old[why.start..sentence(old, why.start).end].iter().any(|tok| tok.starts_in(&["낫겠", "나을"]));
    let length = words.iter().any(|tok| matches!(&tok.value, Some(Value::Number { unit, .. }) if unit == "초"));
    (first.end..=why.end).any(|at| at < old.len() && revokes(old, at))
        || !cares(words) && (then || so || length)
        || prefers
        || against(old, &first, why)
        || !brings_more(old, &first, why, &(why.end..old.len()))
            && reframed(old, &first, why, &(why.end..old.len()), rest)
}

/// "축구화는 발볼이 넓지 이백육십오로 보내 주세요."처럼 맺는 말로 끝난 까닭이 문장의 가운데에 남은 답에서 그 까닭을 뺀 글.
fn without_aside(old: &[Tok], answer: &str) -> Option<String> {
    let new = read(answer);
    let from = old.iter().zip(&new).take_while(|(old, new)| old.core == new.core).count();
    // "네 바퀴"의 "네"는 맺는 말이 아니라 수다.
    let ends = |tok: &Tok| {
        tok.ends_in(&["지", "네", "네요", "구나", "더라"])
            && tok.core.chars().count() > 1
            && (tok.is_verb() || tok.is_surely_verb())
    };
    let to = (from + 1..new.len().saturating_sub(1)).find(|&at| {
        ends(&new[at])
            && !new[at].closes()
            && !new[at + 1].is(&["마", "마요", "마세요", "말고", "말아", "말자", "않아", "않아요"])
    })?;
    let aside = &new[from..=to];
    // 떼어 낼 말에 수나 때가 있거나 까닭이 이미 끝났으면, 새로 정한 말까지 함께 떼는 것일 수 있다.
    if aside.iter().any(|tok| tok.value.is_some() || tok.ends_in(&["니까", "니까요", "어서", "아서", "라서"]))
    {
        return None;
    }
    let mut place = (from + 1..old.len()).find(|&at| {
        old[at..].len() > aside.len() && old[at..].iter().zip(aside).all(|(old, new)| old.core == new.core)
    })?;
    // "노 부장님께 아 노 부장님은 휴가시지"의 "노"는 까닭의 것이다.
    let mut from = from;
    while from > 0 && place > from && old[place - 1].core == new[from - 1].core {
        (from, place) = (from - 1, place - 1);
    }
    // 까닭의 앞에 거둔 말이 있어야 한다.
    (place > from).then(|| {
        [&new[..from], &new[to + 1..]].concat().iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>().join(" ")
    })
}

/// 따로 선 문장이 앞의 것을 거둔 까닭일 수 있는지 여부. 시킨 말이나 앞의 것을 칭찬한 말은 아니다.
fn tells_why(why: &[Tok]) -> bool {
    const GOOD: [&str; 14] =
        ["좋", "예쁘", "예뻐", "이쁘", "맛있", "편하", "편해", "멋지", "멋있", "시원", "깨끗", "고맙", "고마", "훌륭"];
    let orders = |last: &Tok| {
        last.is(&["마", "마요", "마세요"]) || last.ends_in(&["게", "게요", "자", "겠습니다", "시다", "시죠", "하죠"])
    };
    why.len() > 1
        && !why.last().is_some_and(orders)
        && !why.iter().any(|tok| tok.requests() || tok.starts_in(&GOOD) || tok.mark == Some('?'))
}

/// [`unsure`]의 판단. `told`는 모델이 따로 떼어 놓은 까닭의 자리다. 답에서는 뺐다.
fn decide(said: &str, old: &[Tok], answer: &str, lines: bool, told: Option<Range<usize>>) -> Option<Unsure> {
    let new = floors(read(answer));
    let clauses = clauses(old, told.as_ref());
    let framed = framed(old, &clauses).filter(|(first, _)| {
        // 답에서 화제까지 빠졌으면 무엇을 두고 한 말인지 알 수 없다.
        let mut topics = old[clauses[*first].clone()].iter().filter(|tok| is_topic(tok) && is_item(tok));
        topics.all(|topic| new.iter().any(|tok| tok.stem() == topic.stem()))
    });
    // 화제를 두고 다시 정한 말의 사이는 까닭이다. "산책은 강변으로 가자. 거긴 모기가 많아. 뒷산으로 가자."
    let is_why = |clause: &Range<usize>| {
        let within = |why: &Range<usize>| why.start <= clause.start && clause.end <= why.end;
        told.as_ref().is_some_and(within) || framed.as_ref().is_some_and(|(_, why)| within(why))
    };
    let is_reason = |clause: &Range<usize>| {
        is_why(clause)
            || is_reason(&old[clause.clone()])
            || blames(old, clause.start, clause.end - 1)
            || fails_in_english(&old[clause.clone()])
    };
    let absent = absent(old, &new, &clauses);
    let gone = weighty(old, &absent);
    let mut taken = vec![false; old.len()];
    let mut dropped: Vec<usize> = Vec::new();
    for (at, clause) in clauses.iter().enumerate() {
        let lost: Vec<usize> = clause.clone().filter(|&i| gone[i]).collect();
        if lost.is_empty() {
            continue;
        }
        let later = clause.end..old.len();
        // 새로 정한 말이 뒤에 남아야 거둔 것이다.
        let kept_later: Vec<usize> = later.clone().filter(|&i| !gone[i] && is_item(&old[i])).collect();
        if kept_later.is_empty() {
            return None;
        }
        let frames = framed.as_ref().is_some_and(|(first, _)| *first == at);
        // "회의실은 2층으로 … 회의실은 3층으로"처럼 화제를 되풀이했으면 통째로 빠진 것이 아니다.
        let whole = !frames && clause.clone().all(|i| gone[i] || !is_item(&old[i]) || light(&old[i]));
        let words = &old[clause.clone()];
        // 새로 정한 문장. "12만 5천 원으로 넣자 어차피 깎아 달라고 할 거니까"처럼 까닭이 함께 있을 수 있다.
        let stays = |next: &&Range<usize>| (*next).clone().any(|i| !gone[i] && is_item(&old[i]));
        let decides = |next: &&Range<usize>| stays(next) && !is_reason(next);
        let next = &clauses[at + 1..];
        let settled = next.iter().find(decides).or_else(|| next.iter().find(stays));
        // "아침 9시 10시에"처럼 거둔 값이 새 값과 함께 남은 답은 잘못 고친 것이다.
        let left = clause.clone().filter(|&i| !gone[i] && old[i].value.is_some());
        let mut again = settled.into_iter().flat_map(Range::clone).filter(|&j| !gone[j] && old[j].value.is_some());
        if again.any(|j| left.clone().any(|i| takes_place(old, i, j))) {
            return None;
        }
        // 거둔 것과 새로 정한 것의 사이에서 까닭을 댄 말
        let reason = !dropped.is_empty() && is_reason(clause) && !excludes_other(old, clause);
        // 조건이나 부정을 뺀 답은 뜻이 바뀐 것이다. 까닭에 있는 것은 괜찮다. "자료가 아직 안 열리네요"
        if !reason
            && lost.iter().any(|&i| {
                // "보내면 돼"는 시킨 말이다.
                let fine = old.get(i + 1).is_some_and(|next| next.starts_in(&["돼", "되", "됩", "됐"]));
                old[i].supposes() && !fine || old[i].denies()
            })
        {
            return None;
        }
        // 이미 한 일은 거둘 수 없고, 까닭만 뺀 것은 거둔 것이 아니다.
        let quit = gives_up(old, clause.end - 1);
        let done = !quit
            && words
                .iter()
                .any(|tok| did(tok) || tok.past() && !tok.supposes() && (tok.is_verb() || tok.is_surely_verb()));
        if !reason && (done || !frames && !quit && is_reason(clause)) {
            return None;
        }
        let more = later
            .clone()
            .any(|i| old[i].josa() == "도" || old[i].is(&["also"]) || old[i].is(&["too"]) && old[i].closes());
        if whole && (more || adds(&old[later.clone()])) {
            return None;
        }
        // "점심은 1시에 먹자. 회의는 2시에 하자."는 다른 화제다.
        let topics = |range: Range<usize>| {
            let topics = range.filter(|&i| is_topic(&old[i]) && !old[i].is_verb() && !old[i].is(&MODIFIERS));
            topics.map(|i| old[i].stem().to_owned()).collect::<Vec<String>>()
        };
        let mine = topics(clause.clone());

        let other = settled.is_some_and(|next| {
            // "5초는 너무 길고"는 거둔 것을 다시 부른 말이다.
            let called = |topic: &String| words.iter().any(|tok| tok.stem() == topic);
            topics(next.clone()).iter().any(|topic| !mine.contains(topic) && !called(topic))
        });
        if other && !reason {
            return None;
        }
        // "토요일 2시에 우리 집에서 볼까요. … 일요일 2시로 해요."에서 곳은 다시 정하지 않았다.
        // "짐은 택배로 보낼게. 요금이 너무 비싸다. 내가 들고 갈게."는 일을 통째로 바꾼 것이다. 까닭을 따로 말했고 무엇을 할지가 같다.
        let redone = !whole
            && (clauses.get(at + 1).is_some_and(is_why)
                || settled.is_some_and(|next| (clause.end..=next.start).any(|at| revokes(old, at))))
            && settled.is_some_and(|next| {
                // "짐은 트럭으로 옮기자. … 내일 옮기자."는 때를 정한 것이고 트럭을 거둔 것이 아니다.
                let when = |tok: &Tok| matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }));
                let mut slots = slots(old, &gone, &lost, next);
                let same_kind = slots.next().is_some_and(|slot| {
                    when(&old[slot]) || next.clone().any(|i| !gone[i] && !when(&old[i]) && is_new(old, i, clause))
                });
                same_kind && slots.next().is_none()
            });
        if !reason && !redone && !settled.is_some_and(|next| replaces(old, &gone, &lost, next)) {
            return None;
        }
        // "화분에 물 줘. 아 맞다 고양이 밥 줘."는 다른 일이 떠오른 것이다. "아 맞다 그날 치과 있지"는 까닭이다.
        let recalled = clauses.get(at + 1).is_some_and(|next| {
            let recalls =
                cue(old, next.start).is_some_and(|(range, _)| old[range].iter().any(|tok| tok.is(&["맞다", "참"])));
            recalls && !is_reason(next)
        });
        if whole && recalled {
            return None;
        }
        // "그러지 말고 제가 들고 가겠습니다"
        let instead = |at: usize| old[at].is(&["그러지"]) && old.get(at + 1).is_some_and(|tok| tok.is(&["말고"]));
        let turned =
            quit || settled.is_some_and(|next| (clause.end..=next.start).any(|at| cues(old, at, whole) || instead(at)));
        // "아침에 조회합시다. 아침에는 짧게 합시다. 저녁에 조회합시다."의 가운데는 까닭이 아니라 시킨 일이다.
        let signaled = (clause.start..clause.end).any(|at| cue(old, at).is_some());
        if whole && !reason && !dropped.is_empty() && !signaled {
            return None;
        }
        let again = lost.iter().any(|&i| is_item(&old[i]) && kept_later.iter().any(|&j| takes_place(old, i, j)));
        // 거둔 것을 다시 부르며 까닭을 댔다. "큰 건 너무 비싸네"
        let explained = clauses.get(at + 1).is_some_and(|next| {
            let why = &old[next.clone()];
            is_why(next)
                || is_reason(next) && lost.iter().any(|&i| is_item(&old[i]) && why.iter().any(|tok| same(tok, &old[i])))
        });
        // "아침에 약 먹어. 아침에는 두 알이야. 저녁에 약 먹어."의 가운데는 까닭이 아니라 어떻게 할지를 덧붙인 말이다.
        let detailed = clauses.get(at + 1).filter(|next| !is_why(next)).is_some_and(|next| {
            let next = &old[next.clone()];
            describes(next) && lost.iter().any(|&i| is_item(&old[i]) && next.iter().any(|tok| same(tok, &old[i])))
        });
        // 할 일이 통째로 빠지는데 거둔다는 신호가 없으면, 앞의 것이 안 되는 까닭을 댔을 때만 거둔 것이다.
        let recalls = |at: usize| old[at].is(&["맞다"]) && cue(old, at.saturating_sub(1)).is_some();
        let told = turned || settled.is_some_and(|next| (clause.end..next.start).any(recalls));
        let excused = settled.is_some_and(|next| {
            clauses[at + 1..].iter().take_while(|why| why.start < next.start).any(|why| excuses(old, why))
        });
        // 둘 다 시키는 사람은 온전히 다시 말하고, 고쳐 말하는 사람은 되풀이할 말을 줄인다. 뒤의 말이 온전하면 분명한 신호가 있거나 앞의
        // 것을 할 수 없다고 했을 때만 거둔 것이다. "큰방에 이불 깔아. 큰방은 추워. 작은방에 이불 깔아."
        let firm = quit || settled.is_some_and(|next| (clause.end..=next.start).any(|at| revokes(old, at)));
        let barred = settled.is_some_and(|next| {
            clauses[at + 1..].iter().take_while(|why| why.start < next.start).any(|why| {
                let words = &old[why.clone()];
                bars(words) && !solves(&old[clause.clone()], words)
                    || words.last().is_some_and(|last| last.is(&SWAPS)) && !excludes_other(old, why)
            })
        });
        // "오늘 합시다. 잠깐만요 오늘 비 예보네요. 내일 합시다."처럼 떠올렸다는 신호가 있고, 앞에서 정한 때를 다시 부르며 까닭을 댔다.
        let reconsidered = settled.is_some_and(|next| {
            let whens = lost.iter().filter(|&&i| matches!(old[i].value, Some(Value::Day(_) | Value::Time { .. })));
            let whens: Vec<usize> = whens.copied().collect();
            let between = clause.end..next.start;
            let hinted =
                between.clone().any(|at| cues(old, at, false) || old[at].is(&["가만", "가만있자", "어라", "이런"]));
            // "아 그때 택배 기사님 오신다"
            let then = between.clone().any(|at| {
                old[at].starts_in(&["그때", "그땐", "그날"])
                    && at > between.start
                    && old[at - 1].is(&["아", "앗", "참"])
            });
            let named = between.clone().any(|at| whens.iter().any(|&when| same(&old[at], &old[when])));
            let why = clauses[at + 1..].iter().take_while(|why| why.start < next.start);
            let mut why = why.filter(|why| (*why).clone().any(|at| !is_signal(old, at)));
            whens.len() == 1
                && (hinted && named || then)
                && why.all(|why| then && !tells_to(old, why) || excuses(old, why) && averse(old, why))
        });
        // "The baker needs an extra hour, so we'll open at nine."의 "so"는 앞의 말이 까닭이라는 뜻이다.
        // 때나 곳을 바꿨을 때만이다. "The sink is leaking, so call the landlord."는 다른 사람에게도 전화하라는 말이다.
        let placed = |at: usize| {
            let head = (clause.start..at).rev().find(|&i| !old[i].is(&["a", "an", "the", "my", "your"]));
            old[at].value.is_some() || head.is_some_and(|i| old[i].is(&PLACES))
        };
        let moved = settled.is_some_and(|next| slots(old, &gone, &lost, next).all(placed));
        let barred =
            barred || moved && settled.is_some_and(|next| next.start > clause.end && old[next.start].is(&["so"]));
        if whole
            && !reason
            && !firm
            && !barred
            && !reconsidered
            && settled.is_some_and(|next| is_complete(words, &old[next.clone()]))
        {
            return None;
        }
        // 할 수 없는 까닭이 있어도 하는 일이 다르면 다른 일이다. "Call me at ten. … Text Jim at noon."
        if whole && !reason && !firm && settled.is_some_and(|next| !is_same_deed(words, &old[next.clone()])) {
            return None;
        }
        if whole && !reason && !told && !excused && !barred && !reconsidered {
            return None;
        }
        // 약은 "잠깐만"만으로는 거둔 것으로 보지 않는다.
        // "약은 8시에 먹이려고 했는데 자고 있어서 못 먹였어. 9시에 깨워 줘."
        let moved_on = quit
            && settled.is_some_and(|next| {
                let mut deeds = words.iter().filter(|tok| tok.ends_in(&["려고", "려", "까", "려다가", "려다"]));
                !deeds.any(|tok| old[next.clone()].iter().any(|new| new.core.chars().next() == tok.core.chars().next()))
            });
        // "회의록은 부장님께 보내 줘. 아 부장님은 출장이시지. 메일로 보내 줘."는 부장님께 메일로 보내라는 말이다.
        let person = |tok: &Tok| ["에게", "한테", "께"].contains(&tok.josa());
        let means = |tok: &Tok| matches!(tok.josa(), "로" | "으로");
        if !reason
            && !firm
            && lost.iter().any(|&i| person(&old[i]))
            && settled.is_some_and(|next| {
                let next = &old[next.clone()];
                !next.iter().any(person) && next.iter().any(means)
            })
        {
            return None;
        }
        // "비품은 총무팀에 신청하려고 했는데 양식이 없네. 양식 좀 보내 줘."는 다음 문장에서 다른 일을 시켰고, "떡은 … 과일 보내 줘."는 다른 것을
        // 보내라는 말이다.
        let apart = settled.is_some_and(|next| next.start >= sentence(old, clause.start).end);
        let untold =
            words.iter().any(|tok| is_topic(tok) && is_item(tok) && !new.iter().any(|kept| kept.stem() == tok.stem()));
        if quit && apart && !reason && (moved_on || untold) {
            return None;
        }
        // "Meet me on Friday at the cafe. Oh, the cafe is closed. Meet me at the library."에서 금요일은 거두지 않았다.
        let places = |toks: &[Tok]| toks.iter().filter(|tok| tok.is(&PLACES)).count();
        let english = words.iter().all(|tok| tok.core.is_ascii());
        if english
            && whole
            && !reason
            && !firm
            && places(words) > 1
            && settled.is_some_and(|next| places(words) > places(&old[next.clone()]))
        {
            return None;
        }
        if !reason && (!turned && detailed || (!firm || moved_on) && cares(words)) {
            return None;
        }
        // "서울역에서 타고 아니 용산역에서 내려"는 맺지 않은 말을 이은 것이다. 하는 일이 다르면 앞의 일도 해야 한다.
        if !reason && settled.is_some_and(|next| leaves_open(words, &old[next.clone()])) {
            return None;
        }
        // "신관 3층에 화환 놔 줘 5층에 의자 놔 줘"는 곳과 물건이 모두 다른 두 일이다. 신호가 없으면 한 자리만 다시 정했을 때 바꾼 말로 본다.
        let slots = settled.map_or(0, |next| slots(old, &gone, &lost, next).count());
        // "앞주머니에 열쇠 넣고 아니 뒷주머니에 지갑 넣어"처럼 이어 말했으면 신호가 있어도 그렇다.
        if (!turned || link(words).is_some()) && !reason && slots > 1 {
            return None;
        }
        // "카페로 가자. 거기 오늘 문 닫았대. 도서관으로 가자."
        // "택배 받아 줘. 나 지금 못 나가. 문 잠가 줘."의 "줘"는 하는 일이 아니다.
        let same_verb = settled.is_some_and(|next| {
            let (was, now) = (&old[clause.end - 1], &old[next.end - 1]);
            was.core == now.core && !was.starts_in(&["줘", "주", "드"])
        });
        let unusable = whole
            && same_verb
            && slots == 1
            && settled.is_some_and(|next| {
                clauses[at + 1..]
                    .iter()
                    .take_while(|why| why.start < next.start)
                    .any(|why| bars(&old[why.clone()]) && !solves(words, &old[why.clone()]))
            });
        if !(turned || again || explained || reason || unusable) {
            return None;
        }
        // "화분은 거실에 물 줘. 거실 건 잎이 말랐더라. 베란다에 물 줘."는 두 곳에 모두 하라는 말이다.
        // 곳이나 받는 사람만 그렇다. "간식은 떡으로 하자", "표는 두 장 사 줘"는 하나를 고르는 말이라 까닭을 가리지 않는다.
        let shared = lost.iter().any(|&i| is_target(&old[i]));
        let mut between =
            settled.into_iter().flat_map(|next| clauses[at + 1..].iter().take_while(|why| why.start < next.start));
        let argued = clauses.get(at + 1).zip(settled).is_some_and(|(why, next)| why.start < next.start);
        // "1층은 바닥이 안 닦였더라"는 1층에 해야 하는 까닭이다.
        let undone = clauses.get(at + 1).is_some_and(|why| missed(&old[why.clone()]));
        if !whole
            && !turned
            && !reason
            && !mine.is_empty()
            && argued
            && (undone || shared && !between.any(|why| unfit(old, why)))
        {
            return None;
        }
        // "청소기는 2층에서 돌려 줘. 2층은 먼지가 너무 많아. 3층에서 돌려 줘."
        let mut between =
            settled.into_iter().flat_map(|next| clauses[at + 1..].iter().take_while(|why| why.start < next.start));
        // "셔틀은 8시에 보내 주세요. 그때 출근하는 분이 많대요. 10시에 보내 주세요."
        // "점검은 목요일 2시로 아 그 시간은 회의네요"처럼 맺지 않았으면 고쳐 말한 것이다.
        let timed = !whole
            && !old[clause.end - 1].josa().ends_with('로')
            && !turned
            && !mine.is_empty()
            && lost.iter().any(|&i| matches!(old[i].value, Some(Value::Day(_) | Value::Time { .. })));
        if (tends(words) || timed) && !firm && !reason && argued && !between.any(|why| against(old, clause, why)) {
            return None;
        }
        // "눈은 계단부터 치우자. 계단이 제일 위험해. 마당 치우자."는 차례를 정한 말이다.
        // "저부터 할게요. 아 제가 목이 쉬었네요. 민수부터 할게요."는 같은 차례를 다시 정했다.
        let next = settled.map_or(&old[..0], |next| &old[next.clone()]);
        let mut between = clauses[at + 1..].iter().take_while(|why| settled.is_some_and(|next| why.start < next.start));
        let ordered = match order(words) {
            Some(word) if order(next) == Some(word) => false,
            Some("부터") => true,
            // "일단 3시로 잡자. 아 3시엔 수업이 있네. 5시로 잡자."
            Some(_) => !between.any(|why| {
                let why = &old[why.clone()];
                bars(why) && !solves(words, why) && !why.iter().any(|tok| tok.starts_in(&["마감"]))
            }),
            None => false,
        };
        if ordered && !firm && !reason && argued {
            return None;
        }
        for &i in &lost {
            taken[i] = true;
            dropped.push(i);
        }
        if whole {
            clause.clone().for_each(|i| taken[i] = true);
        }
    }
    dropped.retain(|&at| !is_signal(old, at));
    // "시간은 그대로 하고"를 적지 않은 답
    for clause in &clauses {
        let words = || clause.clone().filter(|&at| is_item(&old[at]) || old[at].is(&["그대로"]));
        if words().any(|at| old[at].is(&["그대로"])) && words().all(|at| absent[at]) {
            clause.clone().for_each(|at| taken[at] = true);
        }
    }
    if dropped.is_empty() {
        return None;
    }
    // 뺀 말과 신호가 없는 글로 다시 확인한다.
    let text = kept(old, &clauses, &taken).into_iter().find_map(|rest| {
        // 걸린 문장을 되돌린 글이면 모델의 답이 아니다.
        accept(&ended(rest, said), answer, lines).ok().filter(|text| stands_for(said, text, answer))
    })?;
    // 할 일이나 조건이 사라지지 않았는지는 말한 글과 견주어야 안다.
    // 까닭인 줄 안 문장은 할 일이 아니다. "배추가 늦게 온대"
    let bare = told.map(|why| {
        let words = old[..why.start].iter().chain(&old[why.end..]).map(|tok| tok.raw.as_str());
        words.collect::<Vec<_>>().join(" ")
    });
    if !caught(bare.as_deref().unwrap_or(said), &text).is_empty() {
        return None;
    }
    Some(Unsure { text, dropped: spoken(old, &absent, &clauses, &dropped) })
}

/// 말한 낱말마다 답에 없는지 여부.
///
/// 앞뒤에서 두 번 한 말이 답에 한 번 있으면 뒤의 것이 남은 것이다. "하은이한테 열쇠 맡겨."의 "열쇠"는 마지막에 말한 것이다.
fn absent(old: &[Tok], new: &[Tok], clauses: &[Range<usize>]) -> Vec<bool> {
    let view = view(old, new);
    let mut gone: Vec<bool> = view.to_new.iter().map(Option::is_none).collect();
    // "표는 두 장 예매할게요. … 세 장으로 할게요."를 "세 장 예매할게요"로 적으면 차례가 바뀐다.
    for j in (0..new.len()).filter(|&j| view.to_old[j].is_none()) {
        if let Some(at) = (0..old.len()).rev().find(|&at| gone[at] && same(&old[at], &new[j])) {
            gone[at] = false;
        }
    }
    for later in clauses.iter().rev() {
        for at in later.clone().rev().filter(|&at| !is_filler(&old[at])) {
            let twin = (0..later.start).rev().find(|&before| !gone[before] && old[before].core == old[at].core);
            if let Some(before) = twin.filter(|_| gone[at]) {
                (gone[at], gone[before]) = (false, true);
            }
        }
    }
    gone
}

/// 답에 없는 말 가운데 빠지면 안 되는 말인지 여부.
fn weighty(old: &[Tok], gone: &[bool]) -> Vec<bool> {
    let spare = |tok: &Tok| {
        if tok.is(&SO) {
            return true;
        }
        let speaker = tok.is(&["제가", "내가"]);
        let asks = tok.starts_in(&["부탁드", "부탁해", "부탁합"]);
        asks || is_filler(tok) || !is_item(tok) && !speaker && (light(tok) || is_generic(tok))
    };
    // "시간은 그대로 하고"는 바꾸지 않는다는 말이라 답에 적지 않아도 된다.
    let stays = |at: usize| {
        let here = sentence(old, at);
        let near = here.start.max(at.saturating_sub(1))..here.end.min(at + 2);
        old[near].iter().any(|tok| tok.is(&["그대로"])) && old[at].value.is_none()
    };
    (0..old.len()).map(|at| gone[at] && !spare(&old[at]) && !is_signal(old, at) && !stays(at)).collect()
}

/// 하는 일이 같거나, 뒤에서 "하자", "do"로 대신했는지 여부.
fn is_same_deed(clause: &[Tok], next: &[Tok]) -> bool {
    if next.iter().all(|tok| tok.core.is_ascii()) {
        const LEADS: [&str; 10] = ["let's", "i'll", "we'll", "please", "can", "you", "i", "we", "then", "so"];
        let lead =
            |toks: &[Tok]| toks.iter().find(|tok| !tok.is(&LEADS) && !is_filler(tok)).map(|tok| tok.core.clone());
        return lead(next)
            .is_none_or(|word| ["do", "make", "go", "it"].contains(&word.as_str()) || Some(word) == lead(clause));
    }
    let verb = |tok: &&Tok| tok.is_verb() || tok.is_surely_verb() || tok.requests();
    let deed = |tok: &Tok| tok.core.chars().next();
    let same_end = clause.last().zip(next.last()).is_some_and(|(old, new)| old.core == new.core);
    let mut deeds = next.iter().filter(verb).filter(|tok| !is_generic(tok));
    same_end || deeds.all(|tok| clause.iter().any(|old| deed(old) == deed(tok)))
}

/// `at`이 앞의 말 `clause`에 없던 말인지 여부.
fn is_new(old: &[Tok], at: usize, clause: &Range<usize>) -> bool {
    let tok = &old[at];
    (is_item(tok) || tok.is(&["제가", "내가"])) && !clause.clone().any(|i| same(&old[i], tok))
}

/// 앞의 말이 "타고", "씻어서"처럼 이어 주는 말로 끝났으면 그 말끝.
fn link(clause: &[Tok]) -> Option<&'static str> {
    let last = clause.last()?;
    // "10시에 도착하고"는 하는 일이고, "사과하고 아니 배 사 와"는 이름이다.
    let object = |tok: &Tok| matches!(tok.josa(), "에" | "에서" | "로" | "으로" | "을" | "를");
    let act = last.josa().is_empty() || last.josa() == "하고" && clause[..clause.len() - 1].iter().any(object);
    let verb = last.is_verb() || last.is_surely_verb();
    ["고", "서"].into_iter().find(|tail| last.ends_in(&[tail])).filter(|_| act && verb && !is_generic(last))
}

/// 앞의 말 `clause`를 맺지 않았고 뒤의 말 `next`에서 하는 일이 다른지 여부.
fn leaves_open(clause: &[Tok], next: &[Tok]) -> bool {
    let Some(last) = clause.last() else { return false };
    if clause.iter().chain(next).all(|tok| tok.core.is_ascii()) {
        // 영어는 쉼표로 잇는다. "Get on at Pine, no, get off at Maple"
        #[rustfmt::skip]
        const PAIRS: [[&str; 2]; 16] = [
            ["on", "off"], ["in", "out"], ["up", "down"], ["arrive", "leave"], ["arrive", "depart"], ["arrives", "leaves"], ["arrives", "departs"], ["open", "close"], ["opens", "closes"],
            ["start", "finish"], ["starts", "ends"], ["enter", "exit"], ["lock", "unlock"], ["come", "go"], ["buy", "sell"], ["push", "pull"],
        ];
        let has = |toks: &[Tok], word: &str| toks.iter().any(|tok| tok.is(&[word]));
        let turned = |a: &str, b: &str| has(clause, a) && !has(clause, b) && has(next, b) && !has(next, a);
        // "Turn it on, no, off"는 하는 일을 고친 것이다.
        return next.len() > 2 && PAIRS.iter().any(|[a, b]| turned(a, b) || turned(b, a));
    }
    let Some(link) = link(clause) else { return false };
    // "불 꺼 줘"의 "줘", "내리면 돼"의 "돼"는 하는 일이 아니라 앞의 동사를 받치는 말이다.
    let helps = |tok: &Tok| {
        tok.is(&["줘", "줘요", "주세요", "줄래", "줄래요", "봐", "봐요", "해", "해요", "안", "것", "거"])
            || tok.starts_in(&["돼", "되", "됩", "될", "된", "좋겠", "좋을", "하자", "합시다", "싶", "같아", "같은데"])
    };
    // "역에서 봐", "나한테 줘"의 "봐", "줘"는 앞에 동사가 없으므로 하는 일이다.
    let place =
        |tok: &Tok| tok.value.is_some() || matches!(tok.josa(), "에서" | "에" | "한테" | "로" | "으로" | "를" | "을");
    let leans = |at: usize| helps(&next[at]) && at > 0 && !place(&next[at - 1]);
    let Some(end) = (0..next.len()).rfind(|&at| !leans(at)).map(|at| &next[at]) else { return false };
    // "빨간색으로 칠하고 아니 파란색으로"는 할 일을 다시 말하지 않았고, "딸기로 하고 아니 초코로 해 줘"는 "해"로 대신했다.
    // 끝의 "나가", "나와", "만나"는 이름에 조사가 붙은 것처럼 보인다.
    let bare = end.josa().is_empty() || end.ends_in(&["와", "와요", "가", "가요", "나"]);
    let deed = end.value.is_none() && bare && !is_generic(end);
    let first = |tok: &Tok| tok.core.chars().next();
    let linked = next.iter().any(|tok| tok.value.is_none() && tok.ends_in(&[link]) && tok.is_verb());
    deed && !linked && !same(end, last) && first(end) != first(last)
}

/// `at`에서 앞의 말을 거둔다고 분명히 말했는지 여부. "아니다", "취소". "잠깐만", "생각해 보니까", "그냥", "아 맞다"는 다른 일을 떠올릴 때도 쓴다.
fn revokes(old: &[Tok], at: usize) -> bool {
    let again = old[at].is(&["다시"]) && old.get(at + 1).is_some_and(|tok| tok.starts_in(&["말할", "말씀드"]));
    let instead = old[at].is(&["그러지"]) && old.get(at + 1).is_some_and(|tok| tok.is(&["말고"]));
    let Some((range, force)) = cue(old, at) else { return again || instead };
    // "아니 접시는 안 돌려받아도 돼"는 접시를 두고 한 말이다.
    let rest = &old[range.end..sentence(old, range.end.saturating_sub(1)).end.max(range.end)];
    let aside = rest.first().is_some_and(is_topic)
        && rest.last().is_some_and(|last| last.is(&["돼", "돼요", "된다", "됩니다"]));
    again || instead || force >= Cue::Strong && cues(old, at, true) && !aside
}

/// 뒤에 한 말 `next`가 앞의 말 `clause`에서 가져올 것 없이 온전한지 여부. "4시로 할게요"는 앞에서 하려던 일을 "할게요"로 대신했다.
fn is_complete(clause: &[Tok], next: &[Tok]) -> bool {
    let verb = |tok: &&Tok| tok.is_verb() || tok.is_surely_verb() || tok.requests();
    let own = next.iter().filter(verb).any(|tok| !is_generic(tok));
    let same_end = clause.last().zip(next.last()).is_some_and(|(old, new)| old.core == new.core);
    own || same_end
        || next.iter().filter(verb).any(|tok| clause.iter().any(|old| old.core == tok.core))
        || next.iter().all(|tok| tok.core.is_ascii())
}

/// 앞의 것을 할 수 없다고 말했는지 여부. "그때는 못 가겠다", "그날은 휴무네", "매진이래". "춥다", "어렵다"는 할 수 없다는 말이 아니다.
/// "우유가 떨어졌네"는 사 와야 하는 까닭이다.
fn bars(why: &[Tok]) -> bool {
    #[rustfmt::skip]
    const CLOSED: [&str; 28] = [
        "휴무", "휴일", "공휴일", "휴가", "휴강", "출장", "외근", "당직", "야근", "매진", "품절", "마감", "공사", "고장", "취소", "닫았", "닫혔", "잠겼", "끊겼", "꽉", "겹치", "겹쳐", "쉬는", "쉰대", "쉬네", "쉬더", "나갔", "만석",
    ];
    const ENGLISH: [&str; 10] =
        ["can't", "cannot", "closed", "booked", "full", "sold", "away", "leave", "broken", "unavailable"];
    const BUSY: [&str; 13] =
        ["회의", "보고", "수업", "약속", "손님", "상담", "행사", "면접", "시험", "알바", "결혼식", "치과", "병원"];
    const EVENTS: [&str; 9] =
        ["class", "meeting", "call", "appointment", "exam", "lesson", "shift", "work", "practice"];
    const PLACES: [&str; 8] = ["자리", "방", "표", "재고", "시간", "집", "회의실", "좌석"];
    let pair = |at: usize| {
        let Some(next) = why.get(at + 1) else { return false };
        // "회의"의 "의"를 조사로 볼 수 있어 낱말 그대로도 견준다. "I have class then"
        let busy = BUSY.contains(&why[at].stem()) || why[at].is(&BUSY);
        let booked = busy && next.starts_in(&["있", "오", "잡혀"])
            || why[at].is(&["have", "has", "got"]) && why[at + 1..].iter().take(3).any(|tok| tok.is(&EVENTS));
        let none = PLACES.contains(&why[at].stem()) && next.starts_in(&["없"]);
        let fails = why[at].is(&["안"]) && next.starts_in(&["돼", "되", "된", "될", "열"]);
        // "어제 못 왔잖아"는 지난 일이다.
        booked || none || fails || why[at].is(&["못"]) && !next.past()
    };
    let asks = why.iter().any(|tok| tok.requests()) || why.last().is_some_and(|last| last.is(&["마", "마세요"]));
    let shut =
        |tok: &Tok| tok.starts_in(&CLOSED) || tok.is(&ENGLISH) || tok.starts_in(&["못하", "못해", "안돼", "안되"]);
    !asks && (why.iter().any(shut) || (0..why.len()).any(pair) || fails_in_english(why))
}

/// 하려던 일이 그 형편을 풀려는 일인지 여부. "빨간 통 비워 줘. 빨간 통은 꽉 찼네."의 "꽉 찼네"는 비워야 하는 까닭이다.
fn solves(clause: &[Tok], why: &[Tok]) -> bool {
    #[rustfmt::skip]
    const WORDS: [&str; 32] = [
        "고쳐", "고치", "비워", "비우", "채워", "채우", "갈아", "치워", "치우", "충전", "수리", "뚫어", "녹여", "말려", "fix", "repair", "empty", "refill", "unclog", "clean", "clear", "replace", "charge", "unlock", "thaw", "check", "rake", "mop", "sweep", "wash", "wipe", "weed",
    ];
    // "Buy milk. We're out of eggs."
    let short = why.windows(2).any(|two| two[0].is(&["out"]) && two[1].is(&["of"]));
    let buys = clause.iter().any(|tok| tok.is(&["buy", "get", "grab", "order", "pick", "bring"]));
    clause.iter().any(|tok| tok.starts_in(&WORDS)) || short && buys
}

/// "it's out of order", "a truck is blocking it"처럼 앞의 것을 쓸 수 없다는 영어의 말인지 여부.
fn fails_in_english(why: &[Tok]) -> bool {
    #[rustfmt::skip]
    const FAILS: [&str; 24] = [
        "stuck", "flat", "blocked", "blocking", "blocks", "floods", "flooded", "dead", "cancelled", "canceled", "taken", "won't", "wouldn't", "gone", "under", "jammed", "frozen", "expired", "missing", "fails", "crashed", "allergic", "overlaps", "awful",
    ];
    const PAIRS: [[&str; 2]; 7] = [
        ["out", "of"],
        ["not", "open"],
        ["too", "late"],
        ["always", "late"],
        ["run", "late"],
        ["falls", "apart"],
        ["get", "dirty"],
    ];
    let pair = |[a, b]: &[&str; 2]| why.windows(2).any(|two| two[0].is(&[a]) && two[1].is(&[b]));
    why.iter().all(|tok| tok.core.is_ascii()) && (why.iter().any(|tok| tok.is(&FAILS)) || PAIRS.iter().any(pair))
}

/// 앞의 것을 하지 않을 까닭을 말했는지 여부. 안 된다는 낱말이 있거나, 새로 알아차린 말이다. "3층은 공사 중이네", "너무 이르겠다"
///
/// "아침에는 두 알이야", "형은 8시 퇴근이야"처럼 사실이나 방법을 덧붙인 말은 까닭이 아니다.
fn excuses(old: &[Tok], clause: &Range<usize>) -> bool {
    #[rustfmt::skip]
    const NOTICED: [&str; 24] = [
        "던데", "던데요",
        "네", "네요", "구나", "군요", "겠다", "겠어", "겠어요", "겠네", "겠네요", "잖아", "잖아요", "더라", "더라고", "더라고요", "니까", "니까요", "라서", "이라", "아서", "어서", "같아", "같아요",
    ];
    // "아 거기 격식 있는 자리지"의 "아"도 알아차렸다는 말이다.
    const SO: [&str; 6] = ["지", "지요", "죠", "대", "대요", "다"];
    let words = &old[clause.clone()];
    let Some(last) = words.last() else { return false };
    let noticed = last.ends_in(&NOTICED) || words[0].is(&["아", "앗", "아차"]) && last.ends_in(&SO);
    let busy = words.windows(2).any(|two| two[1].starts_in(&["중이", "중이야"]) && !two[0].is_verb());
    let counted = matches!(last.value, Some(Value::Number { .. }));
    // "점심에는 너무 많이 주지 마"는 시킨 말이다.
    let orders = last.is(&["마", "마요", "마세요"]) || words.iter().any(Tok::requests);
    !orders && (objects(words) || busy || noticed && !counted)
}

/// 앞의 것이 안 된다는 말이 아니라 수나 이름을 알려 주기만 한 말인지 여부. "아침에는 두 알이야", "3층은 회의실입니다"
fn describes(clause: &[Tok]) -> bool {
    const ENDS: [&str; 9] = ["이야", "야", "이에요", "예요", "입니다", "이다", "이거든", "이거든요", "이고"];
    !objects(clause) && clause.last().is_some_and(|last| last.ends_in(&ENDS))
}

/// 하루에 여러 번 하는, 한 번이라도 빠지면 해로운 일인지 여부. 거둔다는 신호가 없으면 때마다 하라는 말로 본다.
pub fn cares(clause: &[Tok]) -> bool {
    #[rustfmt::skip]
    const CARES: [&str; 28] = [
        "약", "알약", "물약", "가루약", "혈압약", "당뇨약", "감기약", "안약", "연고", "주사", "인슐린", "혈당", "혈압", "체온", "강아지", "고양이", "사료", "분유", "이유식", "기저귀", "젖병", "알람", "환기", "보습제", "선크림", "로션", "분리수거", "재활용",
    ];
    const ENGLISH: [&str; 18] = [
        "pill",
        "pills",
        "medicine",
        "meds",
        "medication",
        "insulin",
        "dose",
        "drops",
        "dog",
        "dogs",
        "puppy",
        "cat",
        "cats",
        "baby",
        "horses",
        "goats",
        "water",
        "feed",
    ];
    // "강아지는"이라고 하지 않아도 산책은 때마다 시킨다. "산책은 한 시간 시켜 줘"
    let walks =
        clause.iter().any(|tok| tok.stem() == "산책") && clause.iter().any(|tok| tok.starts_in(&["시켜", "시키"]));
    walks
        || clause
            .iter()
            .any(|tok| tok.starts_in(&["환기"]) || CARES.contains(&tok.stem()) || tok.is(&CARES) || tok.is(&ENGLISH))
}

/// 바로 뒤의 말을 꾸미기만 해서 그 말을 다시 정하면 함께 빠져도 되는 말인지 여부. 뺀 말에 함께 적힌다.
///
/// "오전 10시", "본사 6층에서", "회사 앞 국밥집에서"다. "우산 현관 앞에"의 "우산"처럼 조사를 뺀 목적어는 아니다.
fn details(old: &[Tok], at: usize) -> bool {
    const BESIDE: [&str; 7] = ["앞", "옆", "뒤", "근처", "건너편", "맞은편", "안"];
    let Some(next) = old.get(at + 1) else { return false };
    let there = |tok: &Tok| matches!(tok.josa(), "에" | "에서");
    let half =
        old[at].is(&["오전", "오후", "아침", "저녁", "새벽", "밤"]) && matches!(next.value, Some(Value::Time { .. }));
    let floor =
        matches!(&next.value, Some(Value::Number { unit, .. }) if ["층", "호", "호실"].contains(&unit.as_str()));
    let beside = |at: usize| {
        old[at].is(&BESIDE) && old.get(at + 1).is_some_and(|head| there(head) && head.value.is_none() && is_item(head))
    };
    let bare = old[at].josa().is_empty() && old[at].value.is_none() && !old[at].is_verb();
    // "2층 열람실에서"
    let inside = old[at].josa().is_empty()
        && matches!(&old[at].value, Some(Value::Number { unit, .. }) if ["층", "호", "호실"].contains(&unit.as_str()))
        && there(next)
        && next.value.is_none()
        && is_item(next);
    half || inside || bare && (floor && there(next) || beside(at) || beside(at + 1))
}

/// 거둔 말 `lost`에서 다시 정해야 하는 자리들. 말하는 사람, `next`에서 똑같이 다시 한 말, 뒤의 말을 꾸미는 말은 다시 정하지 않아도 된다.
fn slots<'a>(
    old: &'a [Tok],
    gone: &'a [bool],
    lost: &'a [usize],
    next: &'a Range<usize>,
) -> impl Iterator<Item = usize> + 'a {
    let speaker = |tok: &Tok| tok.is(&["제가", "내가", "나", "저", "나는", "저는", "우리", "저희"]);
    let again = move |tok: &Tok| next.clone().any(|at| !gone[at] && same(tok, &old[at]));
    let needs = move |&at: &usize| {
        // "찍으려다가", "늘릴까 했는데"는 하려던 일이다.
        let meant = old[at].ends_in(&["려다가", "려다", "려고", "려"]) || asks(&old[at]);
        !meant && is_item(&old[at]) && !speaker(&old[at]) && !again(&old[at]) && !details(old, at)
    };
    lost.iter().copied().filter(needs)
}

/// 거둔 말 `lost`마다 그 자리를 다시 정한 말이 `next`에 하나씩 있는지 여부.
fn replaces(old: &[Tok], gone: &[bool], lost: &[usize], next: &Range<usize>) -> bool {
    let mut free: Vec<usize> = next.clone().filter(|&at| !gone[at] && is_item(&old[at])).collect();
    // "저녁에"와 "점심때"
    let half = |tok: &Tok| tok.starts_in(&["아침", "점심", "저녁", "오전", "오후", "밤", "새벽"]);
    slots(old, gone, lost, next).all(|at| {
        let (was, bare) = (&old[at], old[at].josa().is_empty());
        let fits = |new: &Tok| {
            // "국밥집에서 먹을까요 … 한정식집으로 예약해 주세요"
            let there = matches!(was.josa(), "에서" | "에") && same_josa(new.josa()) == "로";
            let role = bare || new.josa().is_empty() || there || same_josa(was.josa()) == same_josa(new.josa());
            rivals(was, new) && (role || was.value.is_some()) || half(was) && half(new)
        };
        let found = free.iter().position(|&new| fits(&old[new]));
        found.map(|found| free.remove(found)).is_some()
    })
}

/// 거둔 말 `taken`과 신호를 뺀 글들. 거둔 말과 새로 정한 말의 동사 가운데 하나만 남긴 것도 있다.
///
/// "표는 두 장 예매할게요. … 세 장으로 할게요."는 "표는 세 장으로 예매할게요"라고 할 수 있다.
fn kept(old: &[Tok], clauses: &[Range<usize>], taken: &[bool]) -> Vec<String> {
    let verb = |at: &usize| old[*at].is_verb() || old[*at].is_surely_verb() || old[*at].requests();
    let tail = |clause: &Range<usize>| {
        let from = clause.clone().rev().take_while(verb).last().unwrap_or(clause.end);
        from..clause.end
    };
    let write = |order: &[usize]| {
        let words = order.iter().filter(|&&at| !taken[at] && !is_signal(old, at) && !old[at].is(&SO));
        let words = words.map(|&at| old[at].raw.as_str());
        words.collect::<Vec<_>>().join(" ")
    };
    let all: Vec<usize> = (0..old.len()).collect();
    let mut texts = vec![write(&all)];
    // 거둔 문장과 그 뒤에 새로 정한 문장
    let first = clauses.iter().position(|clause| clause.clone().any(|at| taken[at]));
    // 거둔 문장의 뒤에서 처음으로 온전히 남은 문장
    let stays = |clause: &&Range<usize>| {
        (*clause).clone().all(|at| !taken[at]) && (*clause).clone().any(|at| is_item(&old[at]) && !is_signal(old, at))
    };
    let new = first.and_then(|first| clauses[first + 1..].iter().find(stays));
    if let (Some(first), Some(new)) = (first, new) {
        let (was, now) = (tail(&clauses[first]), tail(new));
        let without = |gone: &Range<usize>| all.iter().copied().filter(|at| !gone.contains(at)).collect::<Vec<_>>();
        texts.push(write(&without(&was)));
        let moved = (0..was.start).chain(was.end..now.start);
        let words = write(&moved.collect::<Vec<_>>());
        let verbs: Vec<&str> = was.map(|at| old[at].raw.as_str()).collect();
        let rest = write(&(now.end..old.len()).collect::<Vec<_>>());
        texts.push([words, verbs.join(" "), rest.clone()].join(" ").trim().to_owned());

        // 앞의 문장에서 바꾼 말만 새 말로 바꾼 글. "Set the alarm for six. … Set it for seven."
        let differs = |from: &Range<usize>, other: &Range<usize>| {
            let mut own = from.clone().filter(|&at| {
                !is_signal(old, at)
                    && !old[at].is(&["it", "them", "him", "her", "so"])
                    && !is_generic(&old[at])
                    && !other.clone().any(|twin| same(&old[at], &old[twin]))
            });
            let first = own.next()?;
            Some(first..own.next_back().unwrap_or(first) + 1)
        };
        let was = &clauses[first];
        // 사이에 거두지 않은 말이 있으면 그 말을 버리게 된다.
        let left = (was.end..new.start)
            .any(|at| !taken[at] && !is_signal(old, at) && !is_filler(&old[at]) && !old[at].is(&SO));
        let mut lost = was.clone().filter(|&at| taken[at] && !new.clone().any(|twin| old[twin].core == old[at].core));
        let cut = lost.next().map(|first| first..lost.next_back().unwrap_or(first) + 1);
        if let (Some(mut cut), Some(put)) = (cut.filter(|_| !left), differs(new, was)) {
            // "in the garage"를 "on the street"로 바꿀 때는 앞의 "in the"도 바꾼다.
            if old[put.start].is(&PLACES) {
                while cut.start > was.start && old[cut.start - 1].is(&["a", "an", "the", "my", "your"]) {
                    cut.start -= 1;
                }
                if cut.start > was.start && old[cut.start - 1].is(&PLACES) {
                    cut.start -= 1;
                }
            }
            // "12개만 보내 주세요. … 20개로 해 주세요."는 "20개만 보내 주세요"라고도 할 수 있다.
            let (from, to) = (&old[cut.end - 1], &old[put.end - 1]);
            let put: Vec<usize> = put.filter(|&at| !old[at].is(&SO)).collect();
            if put.len() == 1 && !from.josa().is_empty() && from.josa() != to.josa() {
                let head = (0..cut.start).map(|at| old[at].raw.as_str());
                let stem = to.raw.trim_end_matches(['.', ',']).trim_end_matches(to.josa());
                let new = format!("{stem}{}", fit_josa(stem, from.josa()).unwrap_or(from.josa().to_owned()));
                let tail = (cut.end..was.end).map(|at| old[at].raw.as_str());
                let words = head.chain([new.as_str()]).chain(tail).collect::<Vec<_>>().join(" ");
                texts.push(format!("{}. {rest}", words.trim_end_matches('.')).trim_end_matches(". ").to_owned());
            }
            let order: Vec<usize> = (0..cut.start).chain(put).chain(cut.end..was.end).collect();
            let words = order.iter().filter(|&&at| !is_signal(old, at)).map(|&at| old[at].raw.trim_end_matches('.'));
            texts.push([words.collect::<Vec<_>>().join(" "), rest].join(". ").trim_end_matches(". ").to_owned());
        }
    }
    texts
}

/// 말한 글처럼 문장 부호로 끝낸 글.
fn ended(mut text: String, said: &str) -> String {
    if let Some(end) = said.chars().last().filter(|c| ".?!".contains(*c) && !text.ends_with(['.', '?', '!'])) {
        text.push(end);
    }
    text
}

/// 문장과, 고쳐 말한다는 신호의 앞에서 나눈 토막.
fn clauses(old: &[Tok], told: Option<&Range<usize>>) -> Vec<Range<usize>> {
    let mut cuts = vec![0];
    let mut at = 0;
    while at < old.len() {
        let end = sentence(old, at).end;
        cuts.extend((at + 1..end).filter(|&i| {
            matches!(cue(old, i), Some((_, force)) if force >= Cue::Middle) && cue(old, i - 1).is_none()
                || asks(&old[i - 1])
                || gives_reason(&old[i - 1], &old[i])
                || orders(&old[i - 1], &old[i])
                || swaps(old, i - 1)
                || gives_up(old, i - 1)
                || breaks_off(old, i)
                || blames(old, at, i - 1)
                || repeats(old, at, i)
        }));
        cuts.push(end);
        at = end;
    }
    // 모델이 따로 떼어 놓은 까닭은 새로 정한 말과 한 문장이었어도 나눈다. "머리숱이 많으셔서 3시간 잡을게요"
    cuts.extend(told.into_iter().flat_map(|why| [why.start, why.end]));
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2).map(|pair| pair[0]..pair[1]).filter(|clause| !clause.is_empty()).collect()
}

/// 부호 없이 이어 말한 글에서 시키거나 정한 말을 맺은 곳인지 여부. "넣자 어차피", "구워 놔 비 온다니까"
fn orders(tok: &Tok, next: &Tok) -> bool {
    const ENDS: [&str; 9] = ["자", "줘", "주세요", "할게", "할게요", "시다", "놔", "둬", "돼"];
    let verb = |tok: &Tok| tok.is_verb() || tok.is_surely_verb() || tok.requests() || is_generic(tok);
    let puts = tok.is(&["놔", "둬"]);
    tok.ends_in(&ENDS) && (puts || verb(tok)) && (is_filler(next) || !verb(next) && !light(next))
}

/// 견주거나 화제를 꺼내는 말인지 여부. "토요일엔 청소하자. 일요일엔 쉬자."
fn is_topic(tok: &Tok) -> bool {
    const DAYS: [&str; 10] = ["아침", "점심", "저녁", "새벽", "밤", "낮", "봄", "여름", "가을", "겨울"];
    let word = tok.raw.trim_end_matches([',', '.']);
    matches!(tok.josa(), "은" | "는")
        || word.ends_with("에는")
        || word.ends_with('엔') && (tok.value.is_some() || DAYS.iter().any(|day| word.starts_with(day)))
}

/// 앞에서 말하지 않은 것을 두고 "말고"라고 했는지 여부. "아침에 물 줘. 점심 말고."의 "점심"은 거둔 말이 아니다.
fn excludes_other(old: &[Tok], clause: &Range<usize>) -> bool {
    let Some(at) = clause.clone().rev().find(|&at| old[at].is(&SWAPS)) else { return false };
    let named = |at: usize| old[at].is(&["거", "것", "걸로"]) || !is_item(&old[at]);
    let what = (clause.start..at).rev().find(|&at| !named(at));
    what.is_some_and(|what| !old[..clause.start].iter().any(|tok| same(tok, &old[what])))
}

/// 하려던 것을 그만뒀다는 말의 끝인지 여부. "10시에 하려고 했는데", "백오십 장 찍으려다가", "늘릴까 했는데"
fn gives_up(old: &[Tok], at: usize) -> bool {
    let meant = at > 0 && old[at - 1].ends_in(&["려고", "려", "까"]);
    old[at].ends_in(&["려다가", "려다"]) || meant && old[at].is(&["했는데", "했다가", "하다가", "했지만", "했으나"])
}

/// 영어에서 쉼표 뒤에 같은 말로 다시 시작하는 곳인지 여부. "Set the table for eight, no, the twins can't come, set it for six"
fn repeats(old: &[Tok], from: usize, at: usize) -> bool {
    let paused = old[at - 1].mark == Some(',') && old[at].core.is_ascii();
    paused
        && (old[at].core == old[from].core
            || old[at].is(&["so"])
            || cue(old, from).is_none() && old[at].is(&["actually"]))
}

/// 맺지 않은 말을 끊고 "아"라고 하며 까닭을 대는 곳인지 여부. "화요일 4시로 아 그 시간은 찼네요 화요일 6시로"
fn breaks_off(old: &[Tok], at: usize) -> bool {
    let here = sentence(old, at);
    let cut = |tok: &Tok| tok.value.is_some() || matches!(tok.josa(), "로" | "으로" | "에" | "에서" | "부터" | "까지");
    old[at].is(&["아", "앗"])
        && at > here.start
        && cut(&old[at - 1])
        && (at + 1..here.end).any(|i| gives_reason(&old[i], old.get(i + 1).unwrap_or(&old[i])))
}

/// "강당을 다른 반이 써서 11시에"처럼 주어가 있는 까닭의 끝인지 여부. "양파를 씻어서 썰어"의 "씻어서"는 차례다.
fn blames(old: &[Tok], from: usize, at: usize) -> bool {
    let subject = |tok: &Tok| matches!(tok.josa(), "이" | "가");
    let near = from.max(at.saturating_sub(4));
    let linked = old[at].ends_in(&["서", "서요", "으니", "니", "그러니까"])
        && old[at].value.is_none()
        && old[at].josa() != "에서";
    linked && !old[at].is(&["보니", "그래서"]) && old[near..at].iter().any(subject)
}

/// "7시 말고 8시 10분 거요"의 "말고"인지 여부. "타지 말고"는 하지 말라는 말이다.
fn swaps(old: &[Tok], at: usize) -> bool {
    at > 0 && old[at].is(&SWAPS) && !old[at - 1].ends_in(&["지"]) && !old[at - 1].is_verb()
}

/// 뒤에 새로 정한 말 `next`가 이어지는 까닭의 끝인지 여부. "조카들도 오니까 24개로 해 줘", "목요일은 휴무네 금요일에 갈게"
fn gives_reason(tok: &Tok, next: &Tok) -> bool {
    const LINKED: [&str; 5] = ["니까", "니까요", "라서", "이라", "같아서"];
    const TOLD: [&str; 19] = [
        "많지",
        "댔지",
        "랬지",
        "같아",
        "같아요",
        "이지",
        "하지",
        "있지",
        "네",
        "네요",
        "잖아",
        "잖아요",
        "구나",
        "더라",
        "더라고요",
        "겠다",
        "온대",
        "이다",
        "거든",
    ];
    let goes_on = next.value.is_some() || next.is(&SO) || !next.josa().is_empty();
    let told = tok.ends_in(&TOLD) && goes_on && tok.josa().is_empty() && (tok.is_verb() || tok.is_surely_verb());
    let linked = tok.ends_in(&LINKED) && !tok.is(&["보니까", "그러니까", "니까"]);
    tok.value.is_none() && (told || linked || goes_on && tok.is(&["같아", "같아요"]))
}

/// 이미 한 일을 말한 영어 낱말인지 여부. "I called the plumber"
fn did(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const DID: [&str; 19] = [
        "sent", "bought", "got", "did", "made", "paid", "told", "gave", "took", "went", "wrote", "left", "met", "ate", "done", "found", "brought", "kept", "sold",
    ];
    let regular = tok.core.is_ascii() && tok.core.len() > 4 && tok.core.ends_with("ed") && !tok.core.ends_with("eed");
    regular || DID.contains(&tok.core.as_str())
}

/// 무엇을 할지 물은 말인지 여부. "치킨 시킬까"
fn asks(tok: &Tok) -> bool {
    tok.ends_in(&["까", "까요"]) && !tok.ends_in(&["니까", "니까요"])
}

/// `at`에서 고쳐 말한다는 신호로 시작하는지 여부. "아 맞다"는 떠올린 말에 더 자주 쓰므로 신호로 보지 않는다.
fn cues(old: &[Tok], at: usize, whole: bool) -> bool {
    let Some((range, force)) = cue(old, at) else { return false };
    let recalls = old[range.clone()].iter().any(|tok| tok.is(&["맞다", "참"]));
    // "됐어 충분해", "됐다 이제"는 다 했다는 말이다.
    let enough = old[range.clone()].iter().any(|tok| tok.is(&["됐다", "됐어"]))
        && old[range.end..].iter().take(2).any(|tok| tok.starts_in(&["충분", "이제", "고마"]));
    force >= Cue::Middle && !(recalls && whole) && !enough
}

/// 앞의 것이 안 되거나, 싫거나, 그때 다른 일이 있다는 말인지 여부. "거긴 모기가 많아", "오늘 비 예보네요"
///
/// "사람이 많아", "10시는 해가 잘 드네"는 해야 하는 까닭일 수도 있어 들지 않는다.
fn averse(old: &[Tok], clause: &Range<usize>) -> bool {
    #[rustfmt::skip]
    const TROUBLES: [&str; 30] = [
        "모기", "벌레", "파리", "벌이", "냄새", "소음", "담배", "빠졌", "질렸", "별로", "싫", "무서", "넘치", "넘쳐", "튀", "붐비", "붐벼", "섰더", "예보", "태풍", "한파", "장마", "점검", "정전", "찼", "쉬었", "힘드", "훈련", "아프", "사고",
    ];
    let words = &old[clause.clone()];
    let busy = words.windows(2).any(|two| two[1].starts_in(&["중이", "중이야"]) && !two[0].is_verb());
    // "아까시가 덜 피었네요"
    let unready = words.windows(2).any(|two| two[0].is(&["덜"]) && two[1].past());
    // "그날 비가 많이 온대요"
    let wet = words.iter().any(|tok| tok.is(&["비가", "눈이"]))
        && words.last().is_some_and(|last| last.starts_in(&["오", "온", "와", "올"]) && !last.supposes());
    // "방이 어두워 보이겠어요"
    let looks = words
        .windows(2)
        .any(|two| two[0].starts_in(&["어두", "답답", "촌스", "이상", "지저"]) && two[1].starts_in(&["보이", "보여"]));
    !missed(words)
        && (looks
            || wet
            || unready
            || bars(words)
            || objects(words)
            || busy
            || words.iter().any(|tok| tok.starts_in(&TROUBLES)))
}

/// `why`가 `clause`에서 정한 것이 안 되거나 싫다는 말인지 여부. 하려는 일에 따라 다르다.
fn against(old: &[Tok], clause: &Range<usize>, why: &Range<usize>) -> bool {
    let words = &old[clause.clone()];
    if tends(words) {
        !missed(&old[why.clone()]) && bars(&old[why.clone()])
    } else if words.iter().any(is_target) {
        unfit(old, why)
    } else {
        averse(old, why)
    }
}

/// 차례를 정하는 말. 뒤의 일도 하라는 뜻이다. "계단부터 치우자", "일단 신청서 써 줘"
fn order(clause: &[Tok]) -> Option<&'static str> {
    if clause.iter().any(|tok| tok.josa() == "부터") {
        return Some("부터");
    }
    ["먼저", "일단", "우선", "first"].into_iter().find(|word| clause.iter().any(|tok| tok.is(&[word])))
}

/// 치우거나, 막거나, 돌보는 일인지 여부. "후문은 차가 너무 많아요"는 주차 단속을 후문에서 해야 하는 까닭이다.
fn tends(clause: &[Tok]) -> bool {
    #[rustfmt::skip]
    const TASKS: [&str; 36] = [
        "청소", "물청소", "대청소", "청소기", "걸레질", "소독", "방역", "단속", "순찰", "정리", "제설", "제초", "환기", "환풍기", "선풍기", "에어컨", "난방", "난로", "히터", "보일러", "제습기", "가습기", "공기청정기", "모기향", "모기약", "방향제", "탈취제", "거름", "비료", "쓰레기", "쓰레기통", "불", "전등", "조명", "현관등", "가로등",
    ];
    let waters = clause.windows(2).any(|two| two[0].is(&["물", "물을"]) && two[1].starts_in(&["줘", "주", "줄", "뿌"]));
    // "난로는"은 "난"과 "로는"으로도 읽힌다.
    waters
        || clause.iter().any(|tok| tok.starts_in(&["난로", "쓸어", "쓸자", "닦아", "닦자", "치워", "치우자"]))
        || clause.iter().any(|tok| TASKS.contains(&tok.stem()) || tok.is(&TASKS))
}

/// 아직 하지 못했다는 말인지 여부. "거긴 자주 못 갔잖아", "바닥이 안 닦였더라"
///
/// "자리를 못 잡았대"는 그곳에서 할 수 없다는 말이라 들지 않는다.
fn missed(why: &[Tok]) -> bool {
    // "신입은 아직 못 하잖아요"
    let yet = why.iter().any(|tok| tok.is(&["아직"]));
    // "얼음이 안 녹았네요"는 하지 않은 일이 아니라 아직 할 수 없다는 말이다.
    let able = ["잡", "구했", "찾", "했", "열", "돼", "되", "된", "녹", "익", "말랐", "마르", "식었", "굳었", "피었"];
    why.windows(2).any(|two| two[0].is(&["안", "못"]) && (yet || two[1].past()) && !two[1].starts_in(&able))
}

/// 일을 해 줄 곳이나 받는 사람인지 여부. "거실에", "이모한테"
fn is_target(tok: &Tok) -> bool {
    let when = matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }));
    !when && !tok.is_verb() && ["에", "에게", "한테", "께"].contains(&tok.josa())
}

/// 그곳이나 그 사람에게는 할 수 없다는 말인지 여부. "로비는 자리가 없네요", "기둥이 약하네"
///
/// "복도가 너무 어두워요"는 그곳에 해야 하는 까닭이라 들지 않는다.
fn unfit(old: &[Tok], why: &Range<usize>) -> bool {
    // "커튼은 안방에 달아 줘. 햇빛이 너무 세."는 안방에 달아야 하는 까닭이다.
    const SHADES: [&str; 6] = ["커튼", "블라인드", "암막", "차양", "파라솔", "가리개"];
    let words = &old[why.clone()];
    // "사진은 거실에 걸어 줘. 거긴 해가 너무 드네."
    let sunny = words.iter().any(|tok| tok.is(&["너무"]))
        && words.iter().any(|tok| tok.starts_in(&["햇빛", "햇볕", "볕이"]) || tok.is(&["해가"]))
        && !old.iter().any(|tok| tok.starts_in(&SHADES));
    sunny || bars(words) || words.iter().any(|tok| tok.starts_in(&["약하", "약해", "좁", "멀", "비싸", "정전", "찼"]))
}

/// 시키거나 정한 말인지 여부. "아침에는 짧게 합시다", "한 컵이면 돼"
fn tells_to(old: &[Tok], clause: &Range<usize>) -> bool {
    let words = &old[clause.clone()];
    let last = words.last().is_some_and(|last| {
        last.ends_in(&["야겠다", "야겠어", "야겠네", "야지"])
            || last.is(&["놔", "둬", "놔요", "둬요", "마", "마요", "마세요", "돼", "돼요", "됩니다"])
            || last.ends_in(&["게", "게요", "자", "겠습니다", "시다", "시죠", "하죠"])
    });
    last || words.iter().any(Tok::requests)
}

/// 화제를 말한 첫 문장의 차례와, 그 화제를 두고 다시 정하기까지의 사이. 사이에 시킨 말이 있거나 둘 다 하라는 말이면 없다.
fn framed(old: &[Tok], clauses: &[Range<usize>]) -> Option<(usize, Range<usize>)> {
    let topics = |clause: &Range<usize>| {
        let topics = clause
            .clone()
            .filter(|&i| is_topic(&old[i]) && !old[i].is_verb() && !old[i].is(&MODIFIERS) && is_item(&old[i]));
        topics.map(|i| old[i].stem().to_owned()).collect::<Vec<String>>()
    };
    let both = old.iter().any(|tok| {
        tok.raw.trim_end_matches(['.', ',', '?', '!']).ends_with('도') && tok.josa().ends_with('도') && !tok.is_verb()
            || tok.is(&["또", "둘", "각각", "모두"])
    });
    let first = clauses.iter().position(|clause| !topics(clause).is_empty())?;
    let mine = topics(&clauses[first]);
    let words = |at: usize| &old[clauses[at].clone()];
    let again = (first + 2..clauses.len()).find(|&at| {
        let same = topics(&clauses[at]).iter().all(|topic| mine.contains(topic));
        let ends = words(first).last().zip(words(at).last()).is_some_and(|(old, new)| old.core == new.core);
        same && (ends || is_same_deed(words(first), words(at)) && tells_to(old, &clauses[at]))
    })?;
    // "질문도 받아야 하는구나"의 "도"는 괜찮고, 다시 정한 말의 "도"는 둘 다 하라는 말이다.
    let both = both && {
        let more = |tok: &Tok| tok.josa().ends_with('도') || tok.is(&["또", "둘", "각각", "모두"]);
        old[clauses[again].start..].iter().any(more)
    };
    let between = &clauses[first + 1..again];
    // "1층은 사람이 많이 다녀요"는 1층에 해야 하는 까닭이다. 앞의 것이 안 되거나 싫다는 말이 있어야 거둔 것이다.
    // "소금은 현관에 뿌려 줘. 현관이 제일 미끄러워."는 현관에 뿌려야 하는 까닭이고, "셔틀은 8시에 있습니다"는 시킨 말이 아니다.
    let exists = words(first).last().is_some_and(|last| last.starts_in(&["있"]));
    let averse = !exists && between.iter().any(|why| against(old, &clauses[first], why));
    (!both && averse && !between.iter().any(|why| tells_to(old, why)))
        .then(|| (first, between[0].start..clauses[again].start))
}

/// 말을 잇는 말이 아니라 까닭인 "그러니까"인지 여부. "형편이 그러니까"
fn gives_cause(old: &[Tok], at: usize) -> bool {
    old[at].is(&["그러니까"]) && at > 0 && matches!(old[at - 1].josa(), "이" | "가") && !old[at - 1].closes()
}

/// 신호로 쓴 말인지 여부. 거둔 말과 함께 뺀다.
fn is_signal(old: &[Tok], at: usize) -> bool {
    // 문장의 처음에서 놀라거나 떠올리며 한 말. "어라 강당 열쇠가 없네"
    const EXCLAIMS: [&str; 12] =
        ["가만", "가만있자", "가만있어", "어라", "어머", "어머나", "이런", "에이", "아이고", "어이쿠", "저런", "이크"];
    if gives_cause(old, at) {
        return false;
    }
    old[at].is(&EXCLAIMS) && (at == 0 || old[at - 1].closes())
        || (0..=at).rev().take(4).any(|from| cue(old, from).is_some_and(|(range, _)| range.contains(&at)))
}

/// 뒤의 `new`가 앞의 `old`와 같은 자리를 다시 정한 말인지 여부. 때는 때끼리, 사람은 사람끼리 바꾼다. 조사가 없으면 같은 일에
/// 쓴 말이어야 한다. "거실 청소하자. 방 청소하자."
fn takes_place(toks: &[Tok], old: usize, new: usize) -> bool {
    let (was, now) = (&toks[old], &toks[new]);
    if was.core == now.core || !rivals(was, now) {
        return false;
    }
    let deed = |at: usize| toks.get(at + 1).map(|tok| tok.core.as_str());
    // "Set the alarm for six", "Set it for seven"
    let before =
        |at: usize| toks[..at].iter().rfind(|tok| !tok.is(&["a", "an", "the", "my"])).map(|tok| tok.core.as_str());
    if was.core.is_ascii() && now.core.is_ascii() && before(old).is_some() && before(old) == before(new) {
        return true;
    }
    was.value.is_some() && now.value.is_some()
        || was.josa() == now.josa() && (!was.josa().is_empty() || deed(old).is_some() && deed(old) == deed(new))
}

/// 시키거나 정한 말이 아니라 형편을 말한 것인지 여부. "3층은 공사 중이네". "서울역에서 내려"처럼 시킨 것일 수 있으면 아니다.
fn is_reason(clause: &[Tok]) -> bool {
    #[rustfmt::skip]
    const ENDS: [&str; 30] = [
        "지", "지요", "죠", "네", "네요", "구나", "군요", "겠다", "겠어", "겠어요", "잖아", "잖아요", "더라", "더라고요", "대", "대요", "거든", "거든요", "니까", "다", "이라", "같아", "같아요", "같아서", "이야", "이에요", "아서", "어서", "는데", "은데",
    ];
    // "늦게"는 맺는 말이 아니다.
    let promises = clause.last().is_some_and(|last| {
        last.ends_in(&["게", "게요", "자", "겠습니다", "야겠다", "야지", "시다", "시죠", "시지요", "하죠"])
    });
    // "the train takes three hours", "Mia is on leave"
    let states = |tok: &Tok| {
        tok.is(&[
            "is", "are", "it's", "that's", "there's", "takes", "gets", "has", "have", "closes", "was", "needs", "costs",
        ])
    };
    let english = clause.iter().all(|tok| tok.core.is_ascii()) && clause.iter().skip(1).any(states);
    let swapped = clause.len() > 1 && clause.last().is_some_and(|last| last.is(&SWAPS));
    swapped
        || (objects(clause) || english || clause.last().is_some_and(|last| last.ends_in(&ENDS)))
            && !promises
            && !clause.iter().any(Tok::requests)
}

/// 앞의 것이 안 되거나, 못 하거나, 다른 것이 낫다는 말이 있는지 여부.
fn objects(toks: &[Tok]) -> bool {
    #[rustfmt::skip]
    const WHOLE: [&str; 31] = [
        "안", "못", "너무", "벌써", "이미", "쉬는", "too", "can't", "won't", "isn't", "doesn't", "don't", "not", "no", "closed", "closes", "busy", "full", "away", "out", "already", "better", "early", "late", "so", "off", "rain", "raining", "conflict", "booked", "sold",
    ];
    #[rustfmt::skip]
    const HEADS: [&str; 67] = [ "공휴일", "어제", "지난", "질렸", "질려",
        "못하", "못해", "없", "바쁘", "바빠", "바쁠", "힘들", "어렵", "어려", "늦", "막히", "막혀", "막힐", "비싸", "비쌀", "멀", "좁", "춥", "추워", "덥", "더워", "시끄", "무겁", "무거", "꽉", "품절", "매진", "마감", "닫", "고장", "밀리", "밀려", "겹치", "겹쳐", "싫", "질리", "부족", "모자라", "낫", "나을", "나아",
        "이르", "취소", "위험", "휴가", "휴일", "휴무", "출장", "야근", "당직", "외근", "외출", "공사", "장날", "결혼식", "정신없", "아니라", "불편", "민망", "어울리", "그렇", "작겠",
    ];
    // "3시에 보고가 있네"처럼 그때 다른 일이 있다는 말
    const BUSY: [&str; 11] = ["회의", "보고", "수업", "약속", "손님", "상담", "행사", "면접", "시험", "예약", "일정"];
    // "비 오면 하지 마"는 그때의 일이고, 앞의 것이 안 된다는 말이 아니다.
    // "주말에 오면 못 받으니까"는 까닭이다.
    let firm = |at: usize| {
        let here = &toks[sentence(toks, at)];
        !here.iter().any(Tok::supposes)
            || here.iter().any(|tok| tok.ends_in(&["니까", "니까요", "어서", "아서", "해서"]))
    };
    // "두 명 더 온대"
    let more = toks.windows(2).any(|two| two[0].is(&["더"]) && two[1].starts_in(&["오", "온", "와"]));
    let booked =
        toks.windows(2).any(|two| BUSY.contains(&two[0].stem()) && two[1].starts_in(&["있", "오", "와", "온", "많"]));
    let wet = toks.windows(2).any(|two| {
        two[0].is(&["비", "눈", "비가", "눈이"]) && two[1].starts_in(&["오", "온", "와", "올"]) && !two[1].supposes()
    });
    booked || wet || more || (0..toks.len()).any(|at| firm(at) && (toks[at].is(&WHOLE) || toks[at].starts_in(&HEADS)))
}

/// 확인한 글 `text`가 모델의 답이거나, 답에서 빠진 "우리"나 부르는 말만 되살린 것인지 여부. "지하철 타자."와 "우리 지하철 타자."
///
/// 되살린 글은 `said`에서 말한 문장 하나와 같아야 한다. 때를 말한 "이따"가 빠진 답은 무엇을 정했는지 알 수 없어 받지 않는다.
fn stands_for(said: &str, text: &str, answer: &str) -> bool {
    if same_letters(text, answer) {
        return true;
    }
    let spelled = |toks: Vec<Tok>| toks.into_iter().filter(|tok| !is_filler(tok)).collect::<Vec<_>>();
    let (old, new) = (spelled(read(said)), spelled(read(text)));
    let whole = (0..(old.len() + 1).saturating_sub(new.len())).any(|at| {
        let same = old[at..].iter().zip(&new).all(|(old, new)| old.core == new.core);
        let begins = at == 0 || old[at - 1].closes() || old[at - 1].is_surely_verb();
        let ends = at + new.len() == old.len() || old[at + new.len() - 1].closes();
        same && begins && ends
    });
    let first = new.first().is_some_and(|tok| tok.is(&["우리", "여보", "자기야", "얘들아", "애들아"]));
    let rest = new.iter().skip(1).map(|tok| tok.raw.as_str()).collect::<Vec<_>>().join(" ");
    whole && first && same_letters(&rest, answer)
}

/// 글자와 숫자가 같은 글인지 여부.
pub fn same_letters(a: &str, b: &str) -> bool {
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    letters(a) == letters(b)
}

/// 뺀 말을 말한 그대로 적은 글. 이어진 문장에서 처음 뺀 말부터 마지막에 뺀 말까지다.
///
/// 사이에 있는 말은 답에 남았어도 적는다. "3층으로 잡아 줘"를 "3층으로 줘"로 적으면 무엇을 뺐는지 알 수 없다. 처음과 끝의 신호는 적지 않는다.
fn spoken(old: &[Tok], gone: &[bool], clauses: &[Range<usize>], dropped: &[usize]) -> String {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for clause in clauses.iter().filter(|clause| dropped.iter().any(|at| clause.contains(at))) {
        // "잠깐만요"처럼 신호만 있는 토막은 앞뒤를 끊지 않는다.
        let joins = |last: &Range<usize>| {
            (last.end..clause.start)
                .all(|at| is_signal(old, at) || is_filler(&old[at]) || old[at].is(&["하다가", "했는데", "했다가"]))
        };
        match runs.last_mut().filter(|last| joins(last)) {
            Some(last) => last.end = clause.end,
            None => runs.push(clause.clone()),
        }
    }
    let texts = runs.into_iter().filter_map(|run| {
        // 낱말을 골라 이으면 "채식하는 분이 있잖아"의 "있잖아"나 "아니"가 빠진다. 뺀 자리의 처음부터 끝까지를 그대로 적는다.
        let end = run.end;
        let mut words = run.filter(|&at| gone[at]);
        let first = words.next()?;
        let last = words.next_back().unwrap_or(first);
        // "for that"의 "that"은 뜻이 없는 말이라 뺀 말로 세지 않았지만, 문장이 거기에서 끝나면 함께 적는다.
        let rest = &old[last + 1..end];
        let light = rest.iter().all(|tok| tok.is(&["that", "this", "it", "them", "there", "then"]));
        let last = if light && old[end - 1].closes() { end - 1 } else { last };
        Some(as_said(old, first..last + 1)).filter(|text| !text.is_empty())
    });
    texts.collect::<Vec<_>>().join(". ")
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn dropped(said: &str, answer: &str) -> Option<String> {
        unsure(said, answer, true).map(|unsure| {
            assert_eq!(unsure.text, answer);
            unsure.dropped
        })
    }

    #[test]
    fn what_may_be_taken_back_is_told() {
        for (said, answer, gone) in [
            ("은행에 가. 은행은 닫았겠다. 우체국에 가 줘.", "우체국에 가 줘.", "은행에 가. 은행은 닫았겠다"),
            (
                "파일은 메일로 보내 줘. 용량이 크구나. 드라이브로 올려 줘.",
                "파일은 드라이브로 올려 줘.",
                "메일로 보내 줘. 용량이 크구나",
            ),
            // 새 사실을 말한 까닭이 빠졌으면 알림에 함께 적는다.
            (
                "송편은 30개로 해 줘. 조카들도 오니까 24개로 해 줘.",
                "송편은 24개로 해 줘.",
                "30개로 해 줘. 조카들도 오니까",
            ),
            (
                "모임은 6시에 하자. 생각해 보니까 퇴근 시간이라 막히겠다. 7시로 하자.",
                "모임은 7시로 하자.",
                "6시에 하자. 생각해 보니까 퇴근 시간이라 막히겠다",
            ),
            (
                "우리 토요일 2시에 만나자. 아 맞다 나 그날 치과 있지. 4시로 하자.",
                "토요일 4시로 하자.",
                "우리 토요일 2시에 만나자. 아 맞다 나 그날 치과 있지",
            ),
            // "합시다"의 "다"는 까닭을 맺은 말이 아니다.
            (
                "세차는 오늘 합시다. 잠깐만요 오늘 비 예보네요. 내일 합시다.",
                "세차는 내일 합시다.",
                "오늘 합시다. 잠깐만요 오늘 비 예보네요",
            ),
            // 뺀 말의 사이에 있는 말은 답에 남았어도 적는다.
            (
                "회의실은 3층으로 잡아 줘. 5층이 더 넓겠다. 5층으로 해 줘.",
                "회의실은 5층으로 잡아 줘.",
                "3층으로 잡아 줘. 5층이 더 넓겠다",
            ),
            // 부호 없이 이어 말한 것
            (
                "거실 커튼 회색으로 주문해 줘 아니다 회색은 좀 어두울 것 같아 베이지로 해 줘",
                "거실 커튼 베이지로 주문해 줘.",
                "회색으로 주문해 줘 아니다 회색은 좀 어두울 것 같아",
            ),
            (
                "소금빵 40개 구워 놔 비 온다니까 25개만 하자 남으면 아까워",
                "소금빵 25개만 구워 놔. 남으면 아까워.",
                "40개 구워 놔 비 온다니까",
            ),
            (
                "우유 내일 12개만 보내 주세요 아 잠깐만요 주말 끼니까 20개로 해 주세요",
                "우유 내일 20개만 보내 주세요.",
                "12개만 보내 주세요 아 잠깐만요 주말 끼니까",
            ),
            (
                "수건 20장 주문해 줘 20장 말고 30장이요 색은 회색으로",
                "수건 30장 주문해 줘. 색은 회색으로.",
                "20장 주문해 줘 20장 말고",
            ),
            // "그대로"라고 한 말은 답에 적지 않아도 된다.
            (
                "정형외과 예약을 화요일 10시로 잡아 줘 아니다 화요일은 장날이라 수요일로 해 줘 시간은 그대로 하고",
                "정형외과 예약을 수요일 10시로 잡아 줘.",
                "화요일 10시로 잡아 줘 아니다 화요일은 장날이라",
            ),
            // 뒤의 말을 꾸미던 말까지 빠졌으면 함께 적는다.
            (
                "정형외과 예약을 화요일 오전 10시로 했으면 하는데요. 화요일은 손주 봐주는 날이네. 수요일 10시로 해 주세요.",
                "정형외과 예약을 수요일 10시로 해 주세요.",
                "화요일 오전 10시로 했으면 하는데요. 화요일은 손주 봐주는 날이네",
            ),
            (
                "독서 모임은 이 층 열람실에서 할게요. 거긴 시끄럽네요. 지하 강의실에서 할게요.",
                "독서 모임은 지하 강의실에서 할게요.",
                "이 층 열람실에서 할게요. 거긴 시끄럽네요",
            ),
            (
                "짐은 이 층에 둬 주세요. 이 층은 공사 중이네요. 삼 층에 둬 주세요.",
                "짐은 3층에 둬 주세요.",
                "이 층에 둬 주세요. 이 층은 공사 중이네요",
            ),
            ("1층 닦아 줘. 1층은 공사 중이네. 2층 닦아 줘.", "2층 닦아 줘.", "1층 닦아 줘. 1층은 공사 중이네"),
        ] {
            assert_eq!(dropped(said, answer).as_deref(), Some(gone), "{said}");
        }
    }

    #[test]
    fn what_was_not_taken_back_is_not_dropped() {
        for (said, answer) in [
            // 이미 한 일
            ("민수한테 문자 보냈어. 지우한테 문자 보내 줘.", "지우한테 문자 보내 줘."),
            ("I called the plumber. Call the electrician.", "Call the electrician."),
            // 더한 일
            ("은행에 가. 우체국에도 가 줘.", "우체국에도 가 줘."),
            ("Lock the front door. Lock the back door too.", "Lock the back door too."),
            // 떠올린 말
            ("화분에 물 줘. 아 맞다 고양이 밥 줘.", "고양이 밥 줘."),
            // 다른 화제
            ("점심은 1시에 먹자. 회의는 2시에 하자.", "회의는 2시에 하자."),
            ("월요일엔 분리수거하자. 화요일엔 대청소하자.", "화요일엔 대청소하자."),
            // 사이의 말도 시킨 일
            ("아침에 체조합시다. 아침에는 가볍게 합시다. 저녁에 체조합시다.", "저녁에 체조합시다."),
            ("화요일은 장날이라 막혀. 수요일에는 병원 가야 해.", "수요일에는 병원 가야 해."),
            ("내일은 비 올 것 같아 우산 챙겨 줘", "우산 챙겨 줘."),
            // 신호 없이 두 자리가 다름
            ("신관 3층에 화환 놔 줘 5층에 의자 놔 줘", "5층에 의자 놔 줘."),
            ("달걀 10개만 삶아 줘 감자 6개만 쪄 줘", "감자 6개만 쪄 줘."),
            // 거둔 날의 까닭이 새 날에 붙음
            ("설탕은 그대로 두고 소금은 반으로 줄여 줘", "소금은 반으로 줄여 줘."),
            // 때마다 해야 하는 일
            ("아침에 약 먹어. 아침에는 두 알이야. 저녁에 약 먹어.", "저녁에 약 먹어."),
            ("아침에 약 먹어. 아침에는 두 알이야. 저녁에 약 먹어.", "아침에는 두 알이야. 저녁에 약 먹어."),
            ("9시에 약 먹어. 9시는 너무 이르다. 1시에 약 먹어.", "1시에 약 먹어."),
            ("Take the pill at eight. Take the pill at noon.", "Take the pill at noon."),
            ("1번 방 청소해 줘. 1번 방은 침대가 두 개야. 2번 방 청소해 줘.", "2번 방 청소해 줘."),
            ("짐은 이 층에 둬 주세요. 이 층은 넓네요. 우산은 삼 층에 둬 주세요.", "우산은 3층에 둬 주세요."),
            ("이 층 창문 닫아 줘. 바람이 세네. 삼 층 창문 닫아 줘.", "3층 창문 닫아 줘."),
            // 맺지 않은 말의 뒤에서 하는 일이 다름
            ("서울역에서 타고 아니 용산역에서 내려.", "용산역에서 내려."),
            ("2층에서 자고 아니 1층에서 먹어.", "1층에서 먹어."),
            ("앞줄은 빗자루로 쓸고 아니 뒷줄은 걸레로 닦아.", "뒷줄은 걸레로 닦아."),
            ("Call me at ten. Oh wait, I have class then. Text Jim at noon.", "Text Jim at noon."),
            ("화요일에 회의해. 화요일은 휴무네. 목요일에 택배 보내.", "목요일에 택배 보내."),
            ("현관 불 켜고 아니 거실 불 꺼.", "거실 불 꺼."),
            ("텔레비전 켜고 아니 라디오 꺼.", "라디오 꺼."),
            ("앞문으로 나가고 아니 뒷문으로 들어와.", "뒷문으로 들어와."),
            ("3시에 재우고 아니 5시에 깨워.", "5시에 깨워."),
            ("7시에 일어나고 아니 8시에 나가.", "8시에 나가."),
            ("강아지 씻기고 아니 고양이 빗겨.", "고양이 빗겨."),
            ("왼쪽으로 돌고 아니 오른쪽에 세워.", "오른쪽에 세워."),
            ("부산에서 타고 아니 대전에서 갈아타.", "대전에서 갈아타."),
            ("3번 출구로 나와서 아니 5번 버스 타.", "5번 버스 타."),
            ("앞주머니에 열쇠 넣고 아니 뒷주머니에 지갑 넣어.", "뒷주머니에 지갑 넣어."),
            ("위층에 이불 두고 아니 아래층에 베개 둬.", "아래층에 베개 둬."),
            ("빨간 선은 자르고 아니 파란 선은 남겨.", "파란 선은 남겨."),
            ("버스로 가고 아니 지하철로 오면 안 돼?", "지하철로 오면 안 돼?"),
            ("서울역에서 타고 아니 용산역에서 내리면 돼.", "용산역에서 내리면 돼."),
            ("현관 불 켜고 아니 거실 불 끄면 돼.", "거실 불 끄면 돼."),
            ("7시에 재우고 아니 9시에 깨우면 돼.", "9시에 깨우면 돼."),
            ("수요일에 빌리고 아니 금요일에 돌려주면 돼.", "금요일에 돌려주면 돼."),
            ("1층에서 접수하고 아니 2층에서 결제해야 돼.", "2층에서 결제해야 돼."),
            ("3시에 만나고 아니 5시에 헤어지면 되지?", "5시에 헤어지면 되지?"),
            ("형이 씻고 아니 동생이 말리면 좋겠어.", "동생이 말리면 좋겠어."),
            ("서울역에서 타고 아니 9시에 깨워야 될 것 같아요.", "9시에 깨워야 될 것 같아요."),
            ("앞문 열고 아니 5시에 만나 줘.", "5시에 만나 줘."),
            ("열쇠 챙기고 아니 역에서 봐.", "역에서 봐."),
            // 다른 것을 두고 한 "아니"
            ("윗집에 떡 갖다줘. 아니 접시는 안 돌려받아도 돼. 아랫집에 떡 갖다줘.", "아랫집에 떡 갖다줘."),
            // 까닭을 빼면 온전한 말만 남음
            (
                "월요일에 회의 잡아 줘. 월요일은 오전이 좋겠다. 수요일에 회의 잡아 줘.",
                "수요일에 회의 잡아 줘. 월요일은 오전이 좋겠다.",
            ),
            // 다시 정하지 않은 말이 빠짐
            ("비행기 표 토요일 걸로 끊어 줘 토요일은 너무 비싸네 금요일 걸로 하자", "금요일 걸로 하자."),
            ("2번 버스로 갈아타. 그건 끊겼네. 7번으로 갈아타.", "7번으로 갈아타."),
            ("아침엔 빵 먹고 아니 점심엔 밥 먹자.", "점심엔 밥 먹자."),
            ("짐은 트럭으로 옮기자. 비가 온대. 내일 옮기자.", "짐은 내일 옮기자. 비가 온대."),
            ("화분은 창가에 두자. 바람이 세네. 저녁에 두자.", "화분은 저녁에 두자. 바람이 세네."),
            // 조건과 금지
            ("비 오면 빨래 걷어. 아니다 창문 닫아.", "창문 닫아."),
            ("현관 불 끄지 마. 잠깐만 거실 불 꺼.", "거실 불 꺼."),
            // 거둔 값이 남음
            (
                "아침 9시에 전화 주세요. 잠깐만요, 9시에는 제가 운전 중이네요. 10시에 전화 주세요.",
                "아침 9시 10시에 전화 주세요.",
            ),
            // 뺀 것 말고도 바뀜
            ("은행에 가. 우체국에 가 줘.", "우체국에 가지 마."),
            ("은행에 가. 3시까지 우체국에 가 줘.", "4시까지 우체국에 가 줘."),
        ] {
            assert_eq!(dropped(said, answer), None, "{said}");
        }
    }

    #[test]
    fn a_told_detail_does_not_take_back_a_task() {
        for (said, answer) in [
            ("아침에 약 먹어. 아침에는 두 알이야. 저녁에 약 먹어.", "저녁에 약 먹어."),
            ("아침에 약 먹어 아침에는 두 알이야 저녁에 약 먹어", "저녁에 약 먹어."),
            ("아침에 약 드세요. 아침에는 두 알이에요. 저녁에 약 드세요.", "저녁에 약 드세요."),
            ("월요일에 세탁기 돌려. 월요일은 흰 빨래야. 목요일에 세탁기 돌려.", "목요일에 세탁기 돌려."),
            ("월요일에 세탁기 돌려 월요일은 흰 빨래야 목요일에 세탁기 돌려", "목요일에 세탁기 돌려."),
            ("형한테 전화해. 형은 8시 퇴근이야. 누나한테 전화해.", "누나한테 전화해."),
            ("형한테 전화해 주세요. 형은 8시 퇴근이에요. 누나한테 전화해 주세요.", "누나한테 전화해 주세요."),
            ("거실에 향초 켜. 거실은 라벤더야. 안방에 향초 켜.", "안방에 향초 켜."),
            ("고양이 밥 줘. 고양이는 한 컵이면 돼. 강아지 밥 줘.", "강아지 밥 줘."),
            ("1번 문제 풀어요. 1번은 5점이에요. 2번 문제 풀어요.", "2번 문제 풀어요."),
            ("큰방 커튼 달아 줘. 큰방은 파란 커튼이다. 작은방 커튼 달아 줘.", "작은방 커튼 달아 줘."),
            ("서울역에서 짐 찾아. 서울역은 3번 창구야. 용산역에서 표 받아.", "용산역에서 표 받아."),
            ("화요일에 청소해요 화요일은 오전만 해요 목요일에 청소해요", "목요일에 청소해요."),
            ("앞문 잠가. 앞문은 두 번 돌려야 돼. 뒷문 잠가.", "뒷문 잠가."),
            ("점심에 물 줘. 점심에는 너무 많이 주지 마. 저녁에 물 줘.", "저녁에 물 줘."),
            // 앞의 일이 아닌 것을 두고 한 "말고"
            ("아침에 물 줘. 점심 말고. 저녁에 물 줘.", "저녁에 물 줘."),
            ("파란 버튼 눌러 줘. 빨간 거 말고. 초록 버튼 눌러 줘.", "초록 버튼 눌러 줘."),
            ("짐은 1층에 둬 2층 말고 3층에 둬", "짐은 3층에 둬."),
            // 다 했다는 말
            ("앞자리 닦아. 됐어 충분해. 뒷자리 닦아.", "뒷자리 닦아."),
            ("은행에 가. 우체국에 가 줘.", "우체국에 가 줘."),
            ("Water the roses. The roses are by the gate. Water the ferns.", "Water the ferns."),
        ] {
            assert!(!accept(said, answer, true).is_ok_and(|text| same_letters(&text, answer)), "{said}");
            assert_eq!(dropped(said, answer), None, "{said}");
        }
    }

    #[test]
    fn a_task_said_in_full_again_does_not_take_back_the_first() {
        for (said, answer) in [
            ("큰방에 이불 깔아. 큰방은 추워. 작은방에 이불 깔아.", "작은방에 이불 깔아."),
            ("월요일에 회의 잡아 줘. 월요일은 오전이 좋겠다. 수요일에 회의 잡아 줘.", "수요일에 회의 잡아 줘."),
            ("거실 청소해 줘. 거실은 좀 넓네. 안방 청소해 줘.", "안방 청소해 줘."),
            ("3시에 알람 맞춰 줘. 3시에 약 먹어야 되니까. 6시에 알람 맞춰 줘.", "6시에 알람 맞춰 줘."),
            ("1번 문제 풀어. 1번은 어렵겠다. 2번 문제 풀어.", "2번 문제 풀어."),
            ("베란다 창문 닫아. 베란다는 바람이 세겠다. 부엌 창문 닫아.", "부엌 창문 닫아."),
            ("할아버지 모셔 와. 할아버지는 걸음이 느리시잖아. 할머니 모셔 와.", "할머니 모셔 와."),
            ("앞마당 쓸어 줘 앞마당은 낙엽이 많더라 뒷마당 쓸어 줘", "뒷마당 쓸어 줘."),
            ("첫째 도시락 싸 줘. 첫째는 많이 먹네. 둘째 도시락 싸 줘.", "둘째 도시락 싸 줘."),
            ("화장실 불 꺼요. 잠깐만요 화장실은 습하네요. 창고 불 꺼요.", "창고 불 꺼요."),
            ("7시에 깨워 줘. 7시는 좀 이르네. 8시에도 깨워 줘.", "8시에도 깨워 줘."),
            ("Wash the red shirt. Actually, the red one is very dirty. Wash the blue shirt.", "Wash the blue shirt."),
            ("3시에 알람 맞춰. 잠깐만 폰 어디 있지. 6시에 알람 맞춰.", "6시에 알람 맞춰."),
        ] {
            assert_eq!(dropped(said, answer), None, "{said}");
        }
        // 분명히 거뒀거나, 앞의 것을 할 수 없거나, 뒤의 말이 앞의 말을 빌렸다.
        for (said, answer) in [
            ("버스 타고 와. 아니다 비 오겠다. 택시 타고 와.", "택시 타고 와."),
            ("목요일에 갈게. 목요일은 휴무네. 금요일에 갈게.", "금요일에 갈게."),
            ("8시 영화 보자. 8시 표는 매진이래. 10시 영화 보자.", "10시 영화 보자."),
            ("정우한테 부탁해. 정우는 그때 못 오겠다. 하린이한테 부탁해.", "하린이한테 부탁해."),
            ("2시에 보자. 아 잠깐만 2시에 회의 있네. 4시에 보자.", "4시에 보자."),
            ("Call me at ten. Oh wait, I have class then. Call me at noon.", "Call me at noon."),
            ("짐은 택배로 보낼게. 아니다 내가 들고 갈게.", "짐은 내가 들고 갈게."),
            ("형한테 전화하고 아니 문자하고 바로 출발해", "형한테 문자하고 바로 출발해."),
            ("버스로 가고 아니 지하철로 가면 안 돼?", "지하철로 가면 안 돼?"),
            ("현관 불 켜고 아니 거실 불 켜면 될 것 같아.", "거실 불 켜면 될 것 같아."),
            ("2시에 만나자. 2시는 이르겠다. 4시로 하자.", "4시로 하자."),
        ] {
            assert!(dropped(said, answer).is_some(), "{said}");
        }
    }

    #[test]
    fn a_reason_left_behind_is_dropped_and_told() {
        for (said, answer, text, gone) in [
            (
                "꿀은 이번 주에 뜹시다. 아까시가 덜 피었네요. 다음 주에 뜹시다.",
                "꿀은 다음 주에 뜹시다. 아까시가 덜 피었네요.",
                "꿀은 다음 주에 뜹시다.",
                "이번 주에 뜹시다. 아까시가 덜 피었네요",
            ),
            (
                "사진은 거실에 걸어 줘. 거긴 해가 너무 드네. 복도에 걸어 줘.",
                "사진은 복도에 걸어 줘. 거긴 해가 너무 드네.",
                "사진은 복도에 걸어 줘.",
                "거실에 걸어 줘. 거긴 해가 너무 드네",
            ),
            (
                "파마는 두 시간 잡을게요. 머리숱이 많으셔서 3시간 잡을게요.",
                "파마는 3시간 잡을게요. 머리숱이 많으셔서.",
                "파마는 3시간 잡을게요.",
                "두 시간 잡을게요. 머리숱이 많으셔서",
            ),
            (
                "짐은 택배로 보낼게. 요금이 너무 비싸다. 내가 들고 갈게.",
                "짐은 내가 들고 갈게. 요금이 너무 비싸다.",
                "짐은 내가 들고 갈게.",
                "택배로 보낼게. 요금이 너무 비싸다",
            ),
        ] {
            let unsure = unsure(said, answer, true).expect(said);
            assert_eq!((unsure.text.as_str(), unsure.dropped.as_str()), (text, gone));
        }
    }

    #[test]
    fn a_reason_left_behind_does_not_take_back_another_task() {
        for (said, answer) in [
            ("큰방에 이불 깔아. 큰방은 추워. 작은방에 이불 깔아.", "작은방에 이불 깔아. 큰방은 추워."),
            ("거실은 청소기 돌려. 거실은 넓어서 좋네. 안방은 걸레질해.", "안방은 걸레질해. 거실은 넓어서 좋네."),
            ("창문 닫아. 비 들이치네. 문도 닫아.", "문도 닫아. 비 들이치네."),
            ("우유 사 와. 우유가 떨어졌네. 계란 사 와.", "계란 사 와. 우유가 떨어졌네."),
            (
                "커튼은 파란색으로 할까. 파란색 예쁘네. 이불은 노란색으로 하자.",
                "이불은 노란색으로 하자. 파란색 예쁘네.",
            ),
            ("짐은 현관에 둬. 현관은 넓네. 우산은 베란다에 둬.", "우산은 베란다에 둬. 현관은 넓네."),
            ("아침에 약 먹어. 속이 쓰리네. 저녁에 약 먹어.", "저녁에 약 먹어. 속이 쓰리네."),
            ("민수한테 전화했어. 민수가 바쁘대. 지우한테 전화할게.", "지우한테 전화할게. 민수가 바쁘대."),
            ("회의는 3시에 하자. 벌써 1시네. 자료는 2시까지 보내 줘.", "자료는 2시까지 보내 줘. 벌써 1시네."),
            ("1번 환자 붕대 갈아 줘. 많이 아프겠다. 2번 환자 붕대 갈아 줘.", "2번 환자 붕대 갈아 줘. 많이 아프겠다."),
            ("점심은 1시에 먹자. 배고프네. 회의는 2시에 하자.", "회의는 2시에 하자. 배고프네."),
            ("고양이 밥 줘. 고양이가 야옹대네. 강아지 밥 줘.", "강아지 밥 줘. 고양이가 야옹대네."),
            ("세차는 네가 해. 차가 너무 더럽네. 주유는 내가 할게.", "주유는 내가 할게. 차가 너무 더럽네."),
            ("A동 소독해 주세요. A동은 벌레가 많네요. B동 소독해 주세요.", "B동 소독해 주세요. A동은 벌레가 많네요."),
            ("양파는 채 썰어. 눈이 맵네. 당근은 깍둑 썰어.", "당근은 깍둑 썰어. 눈이 맵네."),
            ("거실 불 꺼 줘. 전기세가 너무 나왔더라. 안방 불 꺼 줘.", "안방 불 꺼 줘. 전기세가 너무 나왔더라."),
            (
                "커튼은 파란색으로 해 줘. 파란색은 참 예쁘네. 쿠션은 노란색으로 해 줘.",
                "쿠션은 노란색으로 해 줘. 파란색은 참 예쁘네.",
            ),
            (
                "책은 거실에 꽂아 줘. 거실은 넓어서 좋네. 잡지는 방에 꽂아 줘.",
                "잡지는 방에 꽂아 줘. 거실은 넓어서 좋네.",
            ),
            ("빨래 널어 줘. 오늘 해가 좋네. 이불 널어 줘.", "이불 널어 줘. 오늘 해가 좋네."),
            ("Water the roses. It's so hot today. Water the ferns.", "Water the ferns. It's so hot today."),
            ("Book the flight. It's getting expensive. Book the hotel.", "Book the hotel. It's getting expensive."),
            ("2층 창문 닫아 줘. 바람이 너무 세네. 3층 창문 닫아 줘.", "3층 창문 닫아 줘. 바람이 너무 세네."),
        ] {
            assert_eq!(unsure(said, answer, true), None, "{said}");
        }
    }

    #[test]
    fn a_reason_to_do_it_there_takes_nothing_back() {
        for (said, answer) in [
            ("강아지는 아침에 산책시켜 줘. 낮엔 더워. 저녁에 산책시켜 줘.", "강아지는 저녁에 산책시켜 줘."),
            ("혈압은 아침에 재 주세요. 자고 나면 좀 높아요. 자기 전에 재 주세요.", "혈압은 자기 전에 재 주세요."),
            ("안약은 왼쪽 눈에 넣어 줘. 왼쪽이 더 심해. 오른쪽 눈에 넣어 줘.", "안약은 오른쪽 눈에 넣어 줘."),
            ("화분은 거실에 물 줘. 거실 건 잎이 말랐더라. 베란다에 물 줘.", "화분은 베란다에 물 줘."),
            ("초대장은 이모한테 보내 줘. 이모는 꼭 오신대. 고모한테 보내 줘.", "초대장은 고모한테 보내 줘."),
            ("소독은 1층에 해 주세요. 1층은 사람이 많이 다녀요. 2층에 해 주세요.", "소독은 2층에 해 주세요."),
            ("간식은 열 시에 주세요. 아이들이 배고파해요. 세 시에 주세요.", "간식은 3시에 주세요."),
            ("청소는 화장실부터 해 줘. 화장실이 제일 더러워. 부엌 해 줘.", "청소는 부엌 해 줘."),
            ("전단지는 역 앞에 붙여 줘. 역 앞은 사람이 많아. 시장 앞에 붙여 줘.", "전단지는 시장 앞에 붙여 줘."),
            ("이불은 큰방에 깔아 줘. 할머니가 거기서 주무셔. 작은방에 깔아 줘.", "이불은 작은방에 깔아 줘."),
            ("사진은 앞면을 찍어 줘. 앞면은 글씨가 작아. 뒷면을 찍어 줘.", "사진은 뒷면을 찍어 줘."),
            ("분유는 두 시에 먹여 줘. 그때쯤 깨더라. 여섯 시에 먹여 줘.", "분유는 6시에 먹여 줘."),
            ("알람은 여섯 시에 맞춰 줘. 난 한 번에 못 일어나. 여섯 시 십 분에 맞춰 줘.", "알람은 6시 10분에 맞춰 줘."),
            ("물은 상추에 줘. 상추가 시들었어. 고추에 줘.", "물은 고추에 줘."),
            ("서류는 김 대리한테 줘. 김 대리가 기다려. 박 대리한테 줘.", "서류는 박 대리한테 줘."),
            ("회의는 2시에 있어요. 생각해 보니까 2시 거는 짧아요. 4시에 있어요.", "회의는 4시에 있어요."),
            ("약은 아침에 먹어. 잠깐만 아침에는 물이랑 먹어. 저녁에 먹어.", "약은 저녁에 먹어."),
            (
                "The dog needs a walk at eight. It gets restless. It needs a walk at six.",
                "The dog needs a walk at six.",
            ),
            ("Put a chair by the window, so we can read, and put a chair by the door.", "Put a chair by the door."),
            ("10시에 환기해. 잠깐 10시는 해가 잘 드네. 4시에 환기해.", "4시에 환기해."),
            ("금요일에 분리수거 내놔. 잠깐 금요일은 병이랑 캔이네. 화요일에 분리수거 내놔.", "화요일에 분리수거 내놔."),
            ("Call the plumber. The sink is leaking, so call the landlord.", "Call the landlord."),
            ("현수막은 정문에 걸어 줘. 정문은 버스가 많이 서. 후문에 걸어 줘.", "현수막은 후문에 걸어 줘."),
            ("안내는 1반에 해 줘. 1반은 아직 모르더라. 2반에 해 줘.", "안내는 2반에 해 줘."),
            ("물은 텃밭에 줘. 텃밭은 바짝 말랐더라. 화단에 줘.", "물은 화단에 줘."),
            ("떡은 윗집에 돌려. 윗집은 새로 이사 왔네. 아랫집에 돌려.", "떡은 아랫집에 돌려."),
            ("상영은 두 시에 합니다. 두 시 회차는 자막이 나와요. 다섯 시에 합니다.", "상영은 다섯 시에 합니다."),
            ("방역은 주방에 해 주세요. 주방은 음식을 다루잖아요. 창고에 해 주세요.", "방역은 창고에 해 주세요."),
            ("설문은 신입한테 돌려. 신입은 스무 명이네. 경력한테 돌려.", "설문은 경력한테 돌려."),
            ("난방은 거실에 틀어. 거실은 외풍이 들어오더라. 안방에 틀어.", "난방은 안방에 틀어."),
            ("수업은 화요일에 있어요. 화요일은 실습이에요. 금요일에 있어요.", "수업은 금요일에 있어요."),
            ("거름은 배추에 줘. 배추가 비실비실하네. 무에 줘.", "거름은 무에 줘."),
            ("공지는 학부모한테 보내 줘. 학부모들은 아직 못 봤더라. 교사한테 보내 줘.", "공지는 교사한테 보내 줘."),
            ("커튼은 안방에 달아 줘. 햇빛이 너무 세네. 거실에 달아 줘.", "커튼은 거실에 달아 줘."),
            (
                "순찰은 새벽 한 시에 돌아 주세요. 그때 취객이 많아요. 새벽 네 시에 돌아 주세요.",
                "순찰은 새벽 4시에 돌아 주세요.",
            ),
            ("보습제는 세수하고 발라 줘. 피부가 너무 땅겨. 자기 전에 발라 줘.", "보습제는 자기 전에 발라 줘."),
            ("쓰레기통은 화장실에 비워 줘. 거기 냄새가 심해. 부엌에 비워 줘.", "쓰레기통은 부엌에 비워 줘."),
            (
                "공지는 일 학년 방에 올려 줘. 아직 못 본 애들이 있대. 이 학년 방에 올려 줘.",
                "공지는 2학년 방에 올려 줘.",
            ),
            ("소금은 앞길에 뿌려. 거긴 너무 미끄러워. 뒷길에 뿌려.", "소금은 뒷길에 뿌려."),
            (
                "사료는 큰 어항에 넣어 줘. 큰 어항은 물고기가 많잖아. 작은 어항에 넣어 줘.",
                "사료는 작은 어항에 넣어 줘.",
            ),
            ("물청소는 1층부터 하자. 1층은 바닥이 안 닦였더라. 2층 하자.", "물청소는 2층 하자."),
            ("스트레칭은 아침에 하자. 일어나면 몸이 너무 굳어. 밤에 하자.", "스트레칭은 밤에 하자."),
            ("체크는 두 시에 해 주세요. 그 시간에 자꾸 꺼져요. 다섯 시에 해 주세요.", "체크는 5시에 해 주세요."),
            ("Water the ferns at noon. They dry out, so water them at six.", "Water the ferns at six."),
            ("순찰은 11시에 돌아요. 11시엔 골목이 어두워요. 2시에 돌아요.", "순찰은 2시에 돌아요."),
            ("영수증은 회계팀에 줘. 회계팀이 달라고 하더라. 총무팀에 줘.", "영수증은 총무팀에 줘."),
            ("소금은 현관에 뿌려 줘. 현관이 제일 미끄러워. 계단에 뿌려 줘.", "소금은 계단에 뿌려 줘."),
            ("모기향은 거실에 피워 줘. 거실에 모기가 많아. 안방에 피워 줘.", "모기향은 안방에 피워 줘."),
            ("조명은 복도에 달아 주세요. 복도가 너무 어두워요. 창고에 달아 주세요.", "조명은 창고에 달아 주세요."),
            ("회진은 9시에 돕니다. 9시엔 보호자들이 계세요. 4시에 돕니다.", "회진은 4시에 돕니다."),
            ("제설은 후문에 해 주세요. 후문은 아직 안 됐네요. 정문에 해 주세요.", "제설은 정문에 해 주세요."),
            ("담요는 할머니한테 드려. 할머니가 추우시대. 이모한테 드려.", "담요는 이모한테 드려."),
            ("셔틀은 8시에 있습니다. 8시 차는 늘 붐벼요. 9시에 있습니다.", "셔틀은 9시에 있습니다."),
        ] {
            assert_eq!(dropped(said, answer), None, "{said}");
        }
        for (said, answer) in [
            ("산책은 강변으로 가자. 거긴 모기가 많아. 뒷산으로 가자.", "산책은 뒷산으로 가자."),
            ("발표는 회의실에서 하죠. 빔이 고장 났대요. 강당에서 하죠.", "발표는 강당에서 하죠."),
            ("약속은 토요일로 잡자. 그날 결혼식이 있더라. 일요일로 잡자.", "약속은 일요일로 잡자."),
            ("저녁은 삼겹살로 하자. 냄새가 너무 배. 샤브샤브로 하자.", "저녁은 샤브샤브로 하자."),
            ("진료는 화요일 3시로 아 그때는 수업이 있네 화요일 5시로 해 주세요.", "진료는 화요일 5시로 해 주세요."),
            ("공연은 일곱 시에 하려고 했는데 음향이 늦어서 여덟 시에 하기로 했어.", "공연은 8시에 하기로 했어."),
            ("Park in the front. A truck is blocking it. Park in the back.", "Park in the back."),
            ("캠핑은 계곡으로 가자. 거긴 벌레가 득실거려. 해변으로 가자.", "캠핑은 해변으로 가자."),
            ("회의는 카페에서 합시다. 거기는 음악 소리가 너무 커요. 도서관에서 합시다.", "회의는 도서관에서 합시다."),
            ("케이크는 생크림으로 하자. 다들 느끼한 걸 싫어하잖아. 치즈로 하자.", "케이크는 치즈로 하자."),
            ("운동회는 운동장에서 해요. 어제 비가 와서 질척거려요. 체육관에서 해요.", "운동회는 체육관에서 해요."),
            ("면담은 휴게실에서 하죠. 거긴 너무 시끄러워요. 상담실에서 하죠.", "면담은 상담실에서 하죠."),
            ("등산은 토요일에 가자. 토요일은 비가 온대. 일요일에 가자.", "등산은 일요일에 가자."),
            ("화환은 로비에 놔 주세요. 로비는 자리가 없네요. 복도에 놔 주세요.", "화환은 복도에 놔 주세요."),
            ("벽지는 회색으로 하자. 회색은 어두워 보이더라. 베이지로 하자.", "벽지는 베이지로 하자."),
        ] {
            let sure = accept(said, answer, true).is_ok_and(|text| same_letters(&text, answer));
            assert!(sure || dropped(said, answer).is_some(), "{said}");
        }
    }

    #[test]
    fn a_cause_is_told_whole() {
        let said = "5만 원짜리로 아니다 형편이 그러니까 3만 원짜리로 골라 줘.";
        let told = dropped(said, "3만 원짜리로 골라 줘.");
        assert_eq!(told.as_deref(), Some("5만 원짜리로 아니다 형편이 그러니까"));
    }

    #[test]
    fn a_reason_moved_behind_must_be_against_the_first() {
        for (said, answer) in [
            ("산책은 한 시간 시켜 줘. 기운이 넘쳐. 저녁에 30분 시켜 줘.", "산책은 저녁에 30분 시켜 줘."),
            ("I'll walk the dog at seven. He gets restless, so I'll walk him at nine.", "I'll walk him at nine."),
            (
                "찜질은 10분 해 주세요. 허리가 많이 굳었어요. 어깨는 5분 해 주세요.",
                "찜질은 5분 해 주세요. 허리가 많이 굳었어요.",
            ),
            ("눈은 계단부터 치우자. 계단이 제일 위험해. 마당 치우자.", "눈은 마당 치우자."),
            ("셔틀은 8시에 보내 주세요. 그때 출근하는 분이 많대요. 10시에 보내 주세요.", "셔틀은 10시에 보내 주세요."),
            ("현관등은 여섯 시에 켜 줘. 그때쯤 어두워져. 아홉 시에 켜 줘.", "현관등은 9시에 켜 줘. 그때쯤 어두워져."),
            ("눈은 계단부터 치우자. 계단이 제일 위험해. 마당 치우자.", "눈은 마당 치우자. 계단이 제일 위험해."),
            ("운동은 아침에 하자. 아침엔 공원이 한산해. 저녁에 하자.", "운동은 저녁에 하자. 아침엔 공원이 한산해."),
            (
                "배식은 11시에 해 주세요. 1반이 일찍 끝나요. 12시에 해 주세요.",
                "배식은 12시에 해 주세요. 1반이 일찍 끝나요.",
            ),
            ("제습기는 옷방에서 돌려 줘. 옷방은 곰팡이가 너무 피어. 서재에서 돌려 줘.", "제습기는 서재에서 돌려 줘."),
            (
                "정리는 창고부터 하자. 창고는 짐이 너무 많더라. 사무실 하자.",
                "정리는 사무실 하자. 창고는 짐이 너무 많더라.",
            ),
            (
                "에어컨은 회의실에서 틀어 줘. 회의실은 너무 더워. 강당에서 틀어 줘.",
                "에어컨은 강당에서 틀어 줘. 회의실은 너무 더워.",
            ),
            ("순찰은 자정에 돌아 줘. 자정엔 너무 어두워. 새벽 세 시에 돌아 줘.", "순찰은 새벽 3시에 돌아 줘."),
            (
                "상담은 화요일에 받아요. 화요일은 신입생이 와요. 금요일에 받아요.",
                "상담은 금요일에 받아요. 화요일은 신입생이 와요.",
            ),
            ("마사지는 목에 해 줘. 목이 너무 뻐근해. 어깨에 해 줘.", "마사지는 어깨에 해 줘. 목이 너무 뻐근해."),
            ("Mop the hall. It's really dirty. Mop the stairs.", "Mop the stairs. It's really dirty."),
            ("Call Dana at two. She has a question. Call her at five.", "Call Dana at five. She has a question."),
            (
                "간식은 열 시에 주세요. 아이들이 배고파해요. 세 시에 주세요.",
                "간식은 3시에 주세요. 아이들이 배고파해요.",
            ),
            (
                "주차 단속은 후문에서 해 주세요. 후문은 차가 너무 많아요. 정문에서 해 주세요.",
                "주차 단속은 정문에서 해 주세요.",
            ),
            ("환풍기는 주방에서 돌려 줘. 주방은 연기가 안 빠져. 욕실에서 돌려 줘.", "환풍기는 욕실에서 돌려 줘."),
            ("청소기는 2층에서 돌려 줘. 2층은 먼지가 너무 많아. 3층에서 돌려 줘.", "청소기는 3층에서 돌려 줘."),
            (
                "난로는 사무실에서 틀어 줘. 거기는 너무 추워. 창고에서 틀어 줘.",
                "난로는 창고에서 틀어 줘. 거기는 너무 추워.",
            ),
            (
                "교육은 신입을 시켜 주세요. 신입은 아직 못 하잖아요. 인턴을 시켜 주세요.",
                "교육은 인턴을 시켜 주세요. 신입은 아직 못 하잖아요.",
            ),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text), None, "{said}");
        }
        for (said, answer) in [
            (
                "이삿날은 구 일로 해요. 그날 비가 많이 온대요. 12일로 해요.",
                "이삿날은 12일로 해요. 그날 비가 많이 온대요.",
            ),
            ("선물은 화분으로 하자. 키우기 힘드시대. 차로 하자.", "선물은 차로 하자. 키우기 힘드시대."),
            (
                "회의는 카페에서 합시다. 카페는 자리가 없더라. 사무실에서 합시다.",
                "회의는 사무실에서 합시다. 카페는 자리가 없더라.",
            ),
            (
                "출장은 화요일에 가겠습니다. 화요일은 기차가 매진이네요. 수요일에 가겠습니다.",
                "출장은 수요일에 가겠습니다. 화요일은 기차가 매진이네요.",
            ),
            ("점심은 냉면으로 하자. 오늘 너무 춥다. 칼국수로 하자.", "점심은 칼국수로 하자. 오늘 너무 춥다."),
            (
                "수업은 한 시간으로 하죠. 진도가 많이 남았네요. 두 시간으로 하죠.",
                "수업은 두 시간으로 하죠. 진도가 많이 남았네요.",
            ),
            (
                "청소는 토요일에 하자. 토요일은 내가 출장이야. 일요일에 하자.",
                "청소는 일요일에 하자. 토요일은 내가 출장이야.",
            ),
            (
                "6시에 저녁 먹자. 아 그때 택배 기사님 오신다. 7시에 저녁 먹자.",
                "7시에 저녁 먹자. 그때 택배 기사님 오신다.",
            ),
            (
                "We'll open at eight. The baker needs an extra hour, so we'll open at nine.",
                "We'll open at nine. The baker needs an extra hour.",
            ),
            (
                "벽은 초록색으로 칠해 주세요. 방이 어두워 보이겠어요. 흰색으로 칠해 주세요.",
                "벽은 흰색으로 칠해 주세요. 방이 어두워 보이겠어요.",
            ),
        ] {
            assert!(unsure(said, answer, true).is_some(), "{said}");
        }
    }

    #[test]
    fn a_word_of_order_keeps_both() {
        for (said, answer) in [
            ("설거지는 컵 먼저 해 줘. 컵이 모자라. 냄비 해 줘.", "설거지는 냄비 해 줘."),
            ("우선 거실 창문 닦자. 거긴 얼룩이 심하더라. 안방 창문 닦자.", "안방 창문 닦자."),
            ("일단 신청서 써 줘. 그건 오늘 마감이래. 영수증 붙여 줘.", "영수증 붙여 줘."),
            ("면접은 경력직부터 봅시다. 멀리서 오신대요. 신입 봅시다.", "면접은 신입 봅시다."),
            ("일단 1번 창고 비우자. 1번은 꽉 찼더라. 2번 창고 비우자.", "2번 창고 비우자."),
            ("주문은 어르신부터 받아 주세요. 오래 못 기다리신대요. 아이들 받아 주세요.", "주문은 아이들 받아 주세요."),
            ("먼저 엄마한테 전화해. 엄마가 걱정하시더라. 이모한테 전화해.", "이모한테 전화해."),
            ("우선 국 데워 줘. 국이 다 식었네. 밥 데워 줘.", "밥 데워 줘."),
            ("짐은 큰 것부터 싣자. 작은 건 자리가 없으니까. 작은 거 싣자.", "짐은 작은 거 싣자."),
            ("First call the bank. They close at four. Call the insurance office.", "Call the insurance office."),
            (
                "우편함은 월요일에 비워 줘. 주말 동안 쌓이거든. 목요일에 비워 줘.",
                "우편함은 목요일에 비워 줘. 주말 동안 쌓이거든.",
            ),
            ("상담은 학부모님부터 받아 주세요. 멀리서 오셨대요. 학생 받아 주세요.", "상담은 학생 받아 주세요."),
            ("일단 정수기 닦아 줘. 필터가 다 됐대. 싱크대 닦아 줘.", "싱크대 닦아 줘."),
            ("문은 뒷문 먼저 잠가. 뒷문은 고장이 잦아. 앞문 잠가.", "문은 앞문 잠가."),
            ("우선 은행으로 가자. 은행은 네 시에 닫는대. 우체국으로 가자.", "우체국으로 가자."),
            ("택배 받아 줘. 나 지금 못 나가. 문 잠가 줘.", "문 잠가 줘."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text), None, "{said}");
        }
        for (said, answer) in [
            ("일단 3시로 잡자. 아 3시엔 수업이 있네. 5시로 잡자.", "5시로 잡자."),
            ("발표는 저부터 할게요. 아 제가 목이 쉬었네요. 민수부터 할게요.", "발표는 민수부터 할게요."),
            ("우선 토요일로 정하죠. 토요일은 식당이 휴무네요. 일요일로 정하죠.", "일요일로 정하죠."),
            ("청소는 부엌부터 하자. 아니다 거실부터 하자.", "청소는 거실부터 하자."),
            ("먼저 카페로 가자. 거기 오늘 문 닫았대. 도서관으로 가자.", "도서관으로 가자."),
            ("회의는 3시부터 합시다. 3시엔 손님이 오시네요. 4시부터 합시다.", "회의는 4시부터 합시다."),
            (
                "배는 큰 걸로 빌리자. 파도가 높다니까 작은 게 낫겠다. 작은 걸로 빌리자.",
                "배는 작은 걸로 빌리자. 파도가 높다니까.",
            ),
            ("내일 등산 가자. 무릎이 아직 시큰거려서 안 되겠어. 내일 영화 보러 가자.", "내일 영화 보러 가자."),
        ] {
            let sure = accept(said, answer, true).is_ok_and(|text| same_letters(&text, answer));
            assert!(sure || unsure(said, answer, true).is_some(), "{said}");
        }
    }

    #[test]
    fn a_last_decision_kept_whole_replaces_the_first() {
        for (said, answer) in [
            ("회의는 수요일에 해 아 수요일은 출장이래 목요일에 해.", "회의는 목요일에 해."),
            ("화분은 창고 옆에 두려고 했는데 습해서 계단 위로 옮기기로 했어.", "화분은 계단 위로 옮기기로 했어."),
            (
                "원고 마감을 이틀 미룰까 했는데 다들 끝냈다길래 원래대로 금요일에 받겠습니다.",
                "원고 마감을 원래대로 금요일에 받겠습니다.",
            ),
            ("의자는 다섯 개 아니다 8명이니까 여덟 개 빌려 줘.", "의자는 여덟 개 빌려 줘."),
            ("상자는 문 앞에 아 문 앞은 물청소했지 창고 안에 놔 주세요.", "상자는 창고 안에 놔 주세요."),
            ("수강은 8시부터 아니 밥 먹고 오려면 8시 30분부터 합시다.", "수강은 8시 30분부터 합시다."),
            (
                "Put the piano by the stairs. Oh, that blocks the hallway. Put it by the window.",
                "Put the piano by the window.",
            ),
            ("Paint the door red, actually red is sold out, paint it green.", "Paint the door green."),
            ("송별회는 금요일에 해 아 금요일은 다들 외근이래 월요일에 해.", "송별회는 월요일에 해."),
            ("그림은 복도 끝에 걸려고 했는데 너무 어두워서 현관 옆에 걸기로 했어.", "그림은 현관 옆에 걸기로 했어."),
            ("떡은 세 상자 아니다 손님이 늘었으니까 다섯 상자 맞춰 줘.", "떡은 다섯 상자 맞춰 줘."),
            ("점심은 회사 앞에서 먹자. 가만있자 거기 오늘 휴무더라. 역 뒤에서 먹자.", "점심은 역 뒤에서 먹자."),
            ("자전거를 새로 살까 했는데 고치면 된다길래 그냥 타기로 했어.", "자전거를 그냥 타기로 했어."),
            (
                "Hang the coats in the hall. Oh, the rack is broken. Hang them in the closet.",
                "Hang the coats in the closet.",
            ),
            ("짐은 1층으로 아 1층은 공사 중이지 3층으로 옮겨 줘.", "짐은 3층으로 옮겨 줘."),
            ("연차는 목요일에 쓰려고 했는데 회의가 잡혀서 금요일에 쓰기로 했어요.", "연차는 금요일에 쓰기로 했어요."),
            ("기름은 역 앞에서 넣어. 가만있자 거기 오늘 문 닫았더라. 고가 밑에서 넣어.", "기름은 고가 밑에서 넣어."),
            ("면회는 토요일에 와 아 토요일은 훈련이래 일요일에 와.", "면회는 일요일에 와."),
            (
                "대출 기한을 삼 주로 늘릴까 했는데 책이 모자라서 원래대로 이 주로 하겠습니다.",
                "대출 기한을 원래대로 이 주로 하겠습니다.",
            ),
            ("와인은 두 병 아니다 6명이니까 3병 준비해 줘.", "와인은 3병 준비해 줘."),
            (
                "청첩장은 백오십 장 찍으려다가 회사 사람들까지 부르기로 해서 이백 장 찍기로 했어.",
                "청첩장은 이백 장 찍기로 했어.",
            ),
            ("내일 등산 가자. 무릎이 아직 시큰거려서 안 되겠어. 내일 영화 보러 가자.", "내일 영화 보러 가자."),
            (
                "Seat the band by the window. Oh, That blocks the fire exit. Seat them by the bar.",
                "Seat the band by the bar.",
            ),
            (
                "Give her the meds at ten, sorry, She hasn't eaten yet, so give them at eleven.",
                "Give her the meds at eleven.",
            ),
            ("Paint the fence white, actually it'll get dirty, paint it brown.", "Paint the fence brown."),
            (
                "눈은 내일 아침에 치우려 했는데 밤새 얼겠다 싶어 오늘 저녁에 치우기로 했소.",
                "눈은 오늘 저녁에 치우기로 했소.",
            ),
            ("딸기 케이크로 아 딸기 철이 지났구나 고구마 케이크로 하나 주세요.", "고구마 케이크로 하나 주세요."),
            ("고속 도로로 갈게요. 사고가 났나 봐요. 국도로 갈게요.", "국도로 갈게요."),
            (
                "Let's camp by the river. It floods this time of year, so let's camp on the hill.",
                "Let's camp on the hill.",
            ),
            ("아기 침대를 새로 살까. 에이 언니가 준 거 그냥 쓰자.", "아기 침대는 언니가 준 거 그냥 쓰자."),
            ("벌통은 개울가에 놓으려고 했는데 습해서 언덕 위로 옮기기로 했어요.", "벌통은 언덕 위로 옮기기로 했어요."),
            ("택배는 경비실에 아 경비실 문 닫았지 현관 앞에 놔 주세요.", "택배는 현관 앞에 놔 주세요."),
            ("이번 달 말까지 아니 휴가가 끼었으니까 다음 달 초까지 보내 드릴게요.", "다음 달 초까지 보내 드릴게요."),
            ("오늘은 공항 쪽으로 돌게. 안개 때문에 비행기가 안 뜬다네. 시내로 돌게.", "오늘은 시내로 돌게."),
            ("강의는 7시부터 아니 퇴근하고 오려면 7시 30분부터 합시다.", "강의는 7시 30분부터 합시다."),
        ] {
            let told = unsure(said, answer, true).expect(said);
            assert!(same_letters(&told.text, answer), "{said}");
        }
        for (said, answer) in [
            ("회의록은 부장님께 보내 줘. 아 부장님은 출장이시지. 메일로 보내 줘.", "회의록은 메일로 보내 줘."),
            ("물건 받으려고 했는데 문이 잠겼더라. 옆집에 맡겨 달라고 하고 전화도 해 줘.", "옆집에 맡겨 달라고 해 줘."),
            ("회의는 수요일에 회의실에서 해. 아 수요일은 출장이래. 목요일에 해.", "회의는 목요일에 해."),
            ("의자 다섯 개 빌려 줘. 8명이니까 책상도 두 개 빌려 줘.", "책상 두 개 빌려 줘."),
            ("상자는 문 앞에 두고 아 열쇠는 창고 안에 놔 주세요.", "상자는 창고 안에 놔 주세요."),
            ("민지한테 연락할까 했는데 바빠서 못 했어. 수아한테는 연락해 줘.", "수아한테 연락해 줘."),
            (
                "Put the piano by the stairs. Oh, that's where the lamp was. Put the lamp by the window.",
                "Put the piano by the window.",
            ),
            (
                "Order the soup for Dad. Oh, that has noodles in it. Order the salad for Mom.",
                "Order the salad for Mom.",
            ),
            (
                "Meet me on Friday at the cafe. Oh, the cafe is closed. Meet me at the library.",
                "Meet me at the library.",
            ),
            (
                "서울 지점에 연락해 주세요. 서울은 지금 바쁘겠네요. 대구 지점에 연락해 주세요.",
                "대구 지점에 연락해 주세요.",
            ),
            ("창문 닫으려다가 더워서 그냥 뒀어. 문 닫아 줘.", "문 닫아 줘."),
            ("약은 여덟 시에 먹이려고 했는데 자고 있어서 못 먹였어. 아홉 시에 깨워 줘.", "아홉 시에 깨워 줘."),
            ("발표 연습은 내가 도와줄게. 아 나 그날 당직이구나. 수현이가 도와줘.", "발표 연습은 수현이가 도와줄게."),
            ("청소는 내가 할게. 아 나 그날 출장이구나. 민호가 해 줘.", "청소는 민호가 할게."),
            ("떡은 큰집에 보내려고 했는데 벌써 갔대. 작은집에 과일 보내 줘.", "작은집에 과일 보내 줘."),
            ("그림은 복도 끝에 걸어 줘. 거기가 제일 허전하네. 현관 옆에 걸어 줘.", "그림은 현관 옆에 걸어 줘."),
            ("송별회는 금요일에 해 금요일은 부장님도 오신대 뒤풀이는 월요일에 해.", "송별회는 월요일에 해."),
            ("점심은 회사 앞에서 먹고 아 저녁은 역 뒤에서 먹자.", "점심은 역 뒤에서 먹자."),
            ("짐은 1층으로 옮겨 줘. 아 의자는 3층으로 옮겨 줘.", "짐은 3층으로 옮겨 줘."),
            (
                "Hang the coats in the hall. They're wet. Hang them in the closet after dinner.",
                "Hang the coats in the closet after dinner.",
            ),
            (
                "Take the trash out at six. It's almost full, so take it out at ten too.",
                "Take the trash out at ten too.",
            ),
            ("우유는 냉장고에 넣고 아니 빵은 식탁에 놔 줘.", "우유는 식탁에 놔 줘."),
            ("상추는 앞밭에 심을까. 거기 볕이 좋지. 고추는 뒷밭에 심자.", "상추는 뒷밭에 심자."),
            ("비품은 총무팀에 신청하려고 했는데 양식이 없네. 양식 좀 보내 줘.", "비품은 양식 좀 보내 줘."),
            ("Feed the cat at seven. He was sick, so feed him at noon.", "Feed the cat at noon."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text), None, "{said}");
        }
    }

    #[test]
    fn a_number_is_not_taken_for_the_end_of_a_reason() {
        for (said, answer, text) in [
            (
                "발차기는 열 바퀴, 아니 오늘 처음이시니까 네 바퀴만 도세요.",
                "발차기는 오늘 처음이시니까 네 바퀴만 도세요.",
                "발차기는 오늘 처음이시니까 네 바퀴만 도세요.",
            ),
            (
                "계란은 여섯 개, 아니 손님이 오시니까 네 판 사 와.",
                "계란은 손님이 오시니까 네 판 사 와.",
                "계란은 손님이 오시니까 네 판 사 와.",
            ),
            (
                "의자는 두 개 아 사람이 많네 네 개 갖다 줘.",
                "의자는 사람이 많네 네 개 갖다 줘.",
                "의자는 네 개 갖다 줘.",
            ),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text).as_deref(), Some(text), "{said}");
        }
    }

    #[test]
    fn a_value_revised_in_natural_speech_is_put_in() {
        for (said, answer) in [
            (
                "화환은 두 개 보낼게요. 리본 문구는 축 개업이요. 정정할게요. 세 개 보낼게요.",
                "화환은 세 개 보낼게요. 리본 문구는 축 개업이요.",
            ),
            (
                "회의 시작은 2시로 할게요. 점심 먹고 오시면 빠듯하겠네요. 2시 반으로 할게요.",
                "회의 시작은 2시 반으로 할게요.",
            ),
            ("아침에 요가 갈까, 아냐 그냥 산책 가자.", "아침에 그냥 산책 가자."),
            ("Pack the blue tent, no, it leaks, pack the green one.", "Pack the green tent."),
            ("Make the logo bigger, actually it'll crowd the title, make it smaller.", "Make the logo smaller."),
            ("맨 앞자리에 앉을게요. 아 멀미 나겠네요. 가운데 자리에 앉을게요.", "가운데 자리에 앉을게요."),
            (
                "Drop me off at the library. Oh, it's Sunday, they're closed. Drop me off at the cafe.",
                "Drop me off at the cafe.",
            ),
            (
                "Let's paint on Saturday. Oh right, Saturday's the game. Let's paint on Sunday.",
                "Let's paint on Sunday.",
            ),
            ("이번 주말에 낚시 가자. 물때가 안 맞아서 헛걸음하겠어. 이번 주말에 캠핑 가자.", "이번 주말에 캠핑 가자."),
            ("내일 아침에 뛸 때 한강 쪽으로 갈까, 아니다 석촌호수로 가자.", "내일 아침에 뛸 때 석촌호수로 가자."),
            ("벽지는 연한 회색으로 할래요, 아니 아이보리로 할래요.", "벽지는 아이보리로 할래요."),
            ("화분 물은 이틀에 한 번, 아니지, 사흘에 한 번 주면 돼.", "화분 물은 사흘에 한 번 주면 돼."),
            (
                "환영회 장소는 고깃집으로 할게요. 인원은 12명이에요. 아, 장소는 횟집으로 바꿀게요.",
                "환영회 장소는 횟집으로 할게요. 인원은 12명이에요.",
            ),
            (
                "피아노 레슨은 월요일로 옮겨 주세요. 시간은 그대로 4시고요. 아, 월요일 말고 수요일이요.",
                "피아노 레슨은 수요일로 옮겨 주세요. 시간은 그대로 4시고요.",
            ),
            (
                "사진은 흑백으로 인화해 주세요. 10장 다요. 아니에요, 컬러로 해 주세요.",
                "사진은 컬러로 인화해 주세요. 10장 다요.",
            ),
            (
                "강의 녹화본은 오늘 밤에 올릴게요. 과제도 같이 올리고요. 아, 녹화본은 내일 아침에 올리겠습니다.",
                "강의 녹화본은 내일 아침에 올리겠습니다. 과제도 같이 올리고요.",
            ),
            ("창고 열쇠는 화분 밑에 둘게. 아니면, 음, 그래. 우편함에 넣어 둘게.", "창고 열쇠는 우편함에 넣어 둘게."),
            (
                "마라톤은 풀코스로 신청할게. 무릎이 아직 덜 나았어. 하프로 신청할게.",
                "마라톤은 하프로 신청할게. 무릎이 아직 덜 나았어.",
            ),
        ] {
            assert!(unsure(said, answer, true).is_some(), "{said}");
        }
        // 둘 다 하라는 말에서 앞의 일이 빠졌거나, 거두지 않은 말까지 빠진 답
        for (said, answer) in [
            ("반찬통은 큰 거로 하나, 에이, 작은 거로 3개 가져와.", "반찬통은 큰 거로 하나, 작은 거 3개 가져와."),
            ("명함은 백 장 뽑을게요. 봉투도 뽑을게요. 아니, 이백 장 뽑을게요.", "명함은 이백 장 뽑을게요."),
            ("다락방 전등 달아 줘. 다락방은 천장이 낮네. 지하실 전등 달아 줘.", "지하실 전등 달아 줘."),
            (
                "이 학년 교실 문 잠가 주세요. 이 학년은 벌써 다 갔네요. 3학년 교실 문 잠가 주세요.",
                "3학년 교실 문 잠가 주세요. 이 학년은 벌써 다 갔네요.",
            ),
            ("칠 호실 난방 켜 주세요. 칠 호실은 창이 크네요. 팔 호실 난방 켜 주세요.", "팔 호실 난방 켜 주세요."),
            ("큰 그릇 닦아 줘. 큰 건 기름이 묻었네. 작은 그릇 닦아 줘.", "작은 그릇 닦아 줘. 큰 건 기름이 묻었네."),
            ("Wake up Nora. Nora sleeps like a log. Wake up Theo.", "Wake up Theo."),
            ("여름에는 에어컨 청소합시다. 겨울에는 보일러 청소합시다.", "겨울에는 보일러 청소합시다."),
            (
                "아침은 누룽지로 하자. 속이 참 편하더라. 점심은 비빔국수로 하자.",
                "아침은 점심은 비빔국수로 하자. 속이 참 편하더라.",
            ),
            (
                "조명은 노란빛으로 했어요. 방이 훨씬 아늑하네요. 스위치는 문 옆에 달게요.",
                "스위치는 문 옆에 달게요. 방이 훨씬 아늑하네요.",
            ),
            ("반주는 하준이한테 맡기자. 손이 참 빠르잖아. 노래는 다 같이 부르자.", "노래는 다 같이 부르자."),
            ("포스터는 네가 그려 줘. 색을 참 잘 쓰더라. 글씨는 내가 쓸게.", "포스터는 글씨는 내가 쓸게."),
            ("어머니는 혼자 기차 타신대. 짐이 무거우실까 봐 걱정이다. 역에는 내가 나갈게.", "역에는 내가 나갈게."),
            (
                "토마토는 비닐하우스에 심자. 병이 돌까 봐 조마조마하네. 약은 미리 쳐 두자.",
                "토마토는 약은 미리 쳐 두자.",
            ),
            (
                "면허 시험은 화요일에 봐요. 손이 다 떨리네요. 끝나면 연락드릴게요.",
                "면허 시험은 끝나면 연락드릴게요. 손이 다 떨리네요.",
            ),
            (
                "새벽 배송은 제가 나갈게요. 길이 얼었을까 봐 겁나네요. 체인을 감고 갈게요.",
                "체인을 감고 갈게요. 길이 얼었을까 봐 겁나네요.",
            ),
            (
                "Dad is driving through the night. I'm nervous about the snow. I'll track his phone.",
                "I'll track his phone.",
            ),
            (
                "진료는 지금처럼 6시에 마칩니다. 봄부터는 토요일 진료도 할까 해요. 예약은 전화로 받아요.",
                "예약은 전화로 받아요. 봄부터는 토요일 진료도 할까 해요.",
            ),
            (
                "이번 호는 흑백으로 찍읍시다. 다음 호부터는 컬러도 생각해 볼게요. 원고는 제가 모을게요.",
                "이번 호는 원고는 제가 모을게요. 다음 호부터는 컬러도 생각해 볼게요.",
            ),
            (
                "가게 문은 당분간 늦게 열자. 봄 되면 다시 일찍 열면 돼. 간판 불은 켜 두자.",
                "간판 불은 켜 두자. 봄 되면 다시 일찍 열면 돼.",
            ),
            (
                "Leave the crib in our room. We may move it when she turns one. The dresser stays put.",
                "The dresser stays put.",
            ),
            (
                "제설제는 언덕길에 뿌려 주세요. 거긴 자주 미끄러져요. 주차장에 뿌려 주세요.",
                "주차장에 뿌려 주세요. 거긴 자주 미끄러져요.",
            ),
            ("찜질은 점심 먹고 해 드려. 허리가 많이 굳으셨어. 저녁 먹고 해 드려.", "저녁 먹고 해 드려."),
            ("점검은 삼 호기부터 해 주세요. 삼 호기 소리가 커요. 오 호기 해 주세요.", "점검은 오 호기 해 주세요."),
            ("수유는 3시에 해 줘. 3시면 배고파 울어. 7시에 해 줘.", "수유는 7시에 해 줘. 3시면 배고파 울어."),
            ("연고는 팔꿈치에 발라 줘. 팔꿈치가 다 까졌어. 무릎에 발라 줘.", "무릎에 발라 줘. 팔꿈치가 다 까졌어."),
            ("이름표는 가방에 달아 줘. 가방이 다 똑같이 생겼어. 외투에 달아 줘.", "외투에 달아 줘."),
            (
                "제설제는 정문 앞에 뿌려 주세요. 거기가 제일 미끄러워요. 주차장 입구에도 뿌려 주세요.",
                "주차장 입구에도 뿌려 주세요. 거기가 제일 미끄러워요.",
            ),
            (
                "대피 훈련은 화요일 오전에 합니다. 1학년부터 3학년까지고요. 목요일 오전에 한 번 더 합니다. 그날은 4학년부터예요.",
                "그날은 4학년부터예요.",
            ),
            ("분유는 새벽 2시에 한 번 먹여 줘. 깨면 바로 찾더라. 5시에 한 번 먹이고.", "분유는 5시에 한 번 먹이고."),
            (
                "모기약은 현관에 뿌려 줘. 문 열 때마다 들어오더라고. 베란다에도 뿌려 줘.",
                "모기약은 베란다에도 뿌려 줘. 문 열 때마다 들어오더라고.",
            ),
            (
                "물걸레질은 거실부터 해 줘. 과자 부스러기가 엄청나. 부엌은 그다음에 해 주고.",
                "부엌은 그다음에 해 주고. 과자 부스러기가 엄청나.",
            ),
            (
                "사과는 회사로 한 상자 보내 주세요. 직원들이랑 나눠 먹으려고요. 본가로 한 상자 보내 주시고요.",
                "본가로 한 상자 보내 주시고요.",
            ),
            (
                "꽃다발은 시상식장으로 갖다주세요. 2시까지요. 작은 건 대기실에 갖다주시면 돼요.",
                "꽃다발은 작은 건 대기실에 갖다주시면 돼요.",
            ),
            (
                "부산 지점에 샘플 10개 보내 주세요. 담당자는 오 과장님이에요. 대전 지점에는 5개만 보내 주시고요.",
                "대전 지점에는 5개만 보내 주시고요.",
            ),
            (
                "가게 앞 화단에 물 좀 줘. 흙이 바싹 말랐어. 뒤뜰 토마토에도 물 좀 주고.",
                "뒤뜰 토마토에도 물 좀 주고. 흙이 바싹 말랐어.",
            ),
            (
                "점심 장사 끝나면 튀김기 기름 갈아 줘. 오늘 주문이 많았어. 마감하고 또 갈아 주고.",
                "마감하고 또 갈아 주고.",
            ),
            (
                "이번 워크숍은 강릉으로 가요. 거기 바다 보이는 숙소가 진짜 좋더라고요. 다들 기대하셔도 돼요.",
                "이번 워크숍은 다들 기대하셔도 돼요.",
            ),
            (
                "이사는 28일로 확정했어. 손 없는 날이라 비싸긴 하더라. 청소 업체는 네가 알아봐 줘.",
                "이사는 청소 업체는 네가 알아봐 줘.",
            ),
            ("저녁에 비 온대. 그래도 야구는 보러 갈 거야. 우비 두 개 챙겼어.", "우비 두 개 챙겼어."),
            (
                "한국사 시험은 6월 거 볼 거야. 공부할 시간이 별로 없네. 주말마다 도서관 갈 거야.",
                "한국사 시험은 주말마다 도서관 갈 거야.",
            ),
            (
                "매운 갈비찜으로 시켰어. 너 매운 거 잘 못 먹는 거 알아. 계란찜도 같이 시켰으니까 걱정 마.",
                "계란찜도 같이 시켰으니까 걱정 마.",
            ),
            (
                "봉사 활동은 보육원으로 신청했어요. 거리가 좀 멀어요. 그래서 아침 일찍 출발하려고요.",
                "봉사 활동은 그래서 아침 일찍 출발하려고요.",
            ),
            (
                "도시락은 참치마요로 할게요. 어제도 먹었는데 안 질려요. 국물은 빼 주세요.",
                "도시락은 국물은 빼 주세요. 어제도 먹었는데 안 질려요.",
            ),
            (
                "세탁기는 드럼으로 골랐어. 통돌이 쓰시던 어머니가 낯설어하실까 봐 걱정이네. 사용법은 내가 적어 드리려고.",
                "사용법은 내가 적어 드리려고. 통돌이 쓰시던 어머니가 낯설어하실까 봐 걱정이네.",
            ),
            (
                "첫 곡은 발라드로 부를 거야. 고음이 살짝 불안한데 연습하면 되겠지. 두 번째 곡은 네가 골라.",
                "첫 곡은 두 번째 곡은 네가 골라. 고음이 살짝 불안한데 연습하면 되겠지.",
            ),
            ("금요일에 청소할게 아니 토요일에 할게", "토요일에 할게."),
            ("비 오면 택시 타자. 아니다 버스 타자.", "버스 타자."),
            ("Get in at the front, no, get out at the back.", "Get out at the back."),
            ("Paint the fence on Friday. Actually, do it on Saturday.", "Do it on Saturday."),
            ("간식은 오전 10시에 주세요. 오후 3시에도 주세요.", "간식은 오후 3시에도 주세요."),
            ("캠핑 때 고기는 삼겹살로 사자. 두 근이면 되겠지. 아냐, 목살로 사자.", "캠핑 때 고기는 목살로 사자."),
            ("사진은 흑백으로 인화해 주세요. 10장 다요. 아니에요, 컬러로 해 주세요.", "사진은 컬러로 인화해 주세요."),
            ("내일 2시에 병원 앞에서 만나자. 아니 3시에 만나자.", "3시에 만나자."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text), None, "{said}");
        }
    }

    #[test]
    fn the_shape_alone_decides_a_revision() {
        // 까닭의 뜻은 묻지 않는다. 같은 화제와 같은 일에서 한 자리만 다시 정했고 둘 다 시켰다는 표시가 없다.
        for (said, answer) in [
            ("꽃은 1번 테이블에 놔 줘. 1번은 창가라 잘 보여. 5번 테이블에 놔 줘.", "꽃은 5번 테이블에 놔 줘."),
            ("복습은 월요일에 하자. 주말 지나면 다 잊어버려. 목요일에 하자.", "복습은 목요일에 하자."),
            ("방향제는 화장실에 놔 줘. 화장실 냄새가 심해. 신발장에 놔 줘.", "방향제는 신발장에 놔 줘."),
            ("화분은 창고 옆에 둬. 거긴 비가 안 들이쳐. 계단 위에 둬.", "화분은 계단 위에 둬."),
            ("방석은 거실에 놔 줘. 아 거실엔 손님이 많이 오시지. 안방에 놔 줘.", "방석은 안방에 놔 줘."),
            ("간판 불은 5시에 켜자. 아 그때 벌써 어둡더라. 10시에 켜자.", "간판 불은 10시에 켜자."),
            ("현관 청소는 월요일에 할게. 주말 지나면 엉망이야. 목요일에 할게.", "현관 청소는 목요일에 할게."),
            ("합창 연습은 11시에 하죠. 그때 목이 풀려요. 4시에 하죠.", "합창 연습은 4시에 하죠."),
            ("연습은 월요일에 하자. 월요일은 체육관이 비어. 목요일에 하자.", "연습은 목요일에 하자."),
            (
                "연습은 월요일에 하자. 월요일은 체육관이 비어. 목요일에 하자.",
                "연습은 목요일에 하자. 월요일은 체육관이 비어.",
            ),
            ("1번 문제 풀자. 잠깐만 1번은 계산이 많네. 2번 문제 풀자.", "2번 문제 풀자."),
            ("인사는 큰집으로 가자. 거긴 자주 못 갔잖아. 외가로 가자.", "인사는 외가로 가자."),
            ("배달은 101동으로 가 주세요. 거긴 어제 못 받았대요. 103동으로 가 주세요.", "배달은 103동으로 가 주세요."),
            (
                "배달은 101동으로 가 주세요. 거긴 어제 못 받았대요. 103동으로 가 주세요.",
                "배달은 103동으로 가 주세요. 거긴 어제 못 받았대요.",
            ),
            ("은행에 가. 생각해 보니까 시간이 남네. 시장에 가.", "시장에 가."),
            ("고속 도로로 가자. 지금 엄청 막힌대. 국도로 가자.", "국도로 가자."),
            ("노트북은 검정으로 살게요. 검정은 지문이 잘 묻는대요. 은색으로 살게요.", "노트북은 은색으로 살게요."),
            (
                "헬스장은 석 달 끊을게요. 사물함도 같이요. 아니, 그냥 한 달만 끊을게요.",
                "헬스장은 한 달만 끊을게요. 사물함도 같이요.",
            ),
            ("버스 타고 갈게 지금 보니까 막차 끊겼네 택시 타고 갈게", "택시 타고 갈게."),
        ] {
            assert!(unsure(said, answer, true).is_some(), "{said}");
        }
        for (said, answer) in [
            ("연습은 월요일에 하자. 월요일은 체육관이 비어. 목요일에도 하자.", "연습은 목요일에도 하자."),
            ("연습은 월요일에 하고. 월요일은 체육관이 비어. 목요일에 하자.", "연습은 목요일에 하자."),
            (
                "방송은 2시에 해 주세요. 그때 손님이 제일 많아요. 5시에 해 주세요.",
                "방송은 5시에 해 주세요. 그때 손님이 제일 많아요.",
            ),
            ("체조는 아침에 하자. 몸이 풀리더라. 저녁에 하자.", "체조는 저녁에 하자."),
            ("우유 두 개 사 와. 아 맞다 계란 세 개 사 와.", "계란 세 개 사 와."),
            ("재고는 매달 초에 세자. 월초엔 물건이 많이 나가. 매달 말에 세자.", "재고는 매달 말에 세자."),
            (
                "Let's water the front beds. The soil is bone dry, so let's water the back beds.",
                "Let's water the back beds.",
            ),
            (
                "We'll open the east gate at eight. The buses come early, so we'll open the west gate at nine.",
                "We'll open the west gate at nine.",
            ),
            ("은행에 가. 됐어 고마워. 시장에 가.", "시장에 가."),
            ("네 시에 데리러 갈게. 짐은 미리 싸 놔. 여섯 시에 밥 먹으러 갈게.", "여섯 시에 밥 먹으러 갈게."),
            ("3시에 만나자. 아 잠깐만, 우유부터 사야겠다. 4시에 만나자.", "4시에 만나자."),
            ("파스타 만들자. 파스타는 소스가 필요하지. 소스 만들자.", "소스 만들자."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text), None, "{said}");
        }
    }

    #[test]
    fn what_was_dropped_is_told_as_it_was_said() {
        for (said, answer, dropped) in [
            (
                "회식은 고깃집에서 하자. 채식하는 분이 있잖아. 두붓집에서 하자.",
                "회식은 두붓집에서 하자.",
                "고깃집에서 하자. 채식하는 분이 있잖아",
            ),
            (
                "스무 명분 아니다 옆 팀도 온다니까 서른 명분 준비해 주세요.",
                "서른 명분 준비해 주세요.",
                "스무 명분 아니다 옆 팀도 온다니까",
            ),
            (
                "이름표 색을 바꿀까 하다가 아이들이 헷갈릴 것 같아서 그냥 노란색으로 두기로 했어요.",
                "이름표 색을 노란색으로 두기로 했어요.",
                "바꿀까 하다가 아이들이 헷갈릴 것 같아서",
            ),
            (
                "원고 마감은 15일로 아니 연휴가 끼니까 18일로 잡읍시다.",
                "원고 마감은 18일로 잡읍시다.",
                "15일로 아니 연휴가 끼니까",
            ),
            (
                "Seat the band by the window. Oh, That blocks the fire exit. Seat them by the bar.",
                "Seat the band by the bar.",
                "Seat the band by the window. Oh, That blocks the fire exit",
            ),
            (
                "축구화는 이백육십으로 아 발볼이 넓지 이백육십오로 보내 주세요.",
                "축구화는 발볼이 넓지 이백육십오로 보내 주세요.",
                "이백육십으로 아 발볼이 넓지",
            ),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.dropped).as_deref(), Some(dropped), "{said}");
        }
    }

    #[test]
    fn a_clear_signal_lets_the_deed_change() {
        for (said, answer) in [
            ("회의록은 제가 정리할게요. 아니다 녹음 파일 그냥 공유할게요.", "녹음 파일 그냥 공유할게요."),
            ("나 지하철 탈게 아냐 너무 늦었다 택시 잡을게", "택시 잡을게."),
            ("환불해 주세요. 아니에요 그냥 교환할게요.", "그냥 교환할게요."),
            ("택시 불러 줄게. 비 그쳤네. 그냥 걸어가자.", "비 그쳤네. 그냥 걸어가자."),
            ("나 오늘 8시쯤 도착해 아니다 차 막히네 9시는 돼야겠다", "9시는 돼야겠다."),
            ("이번 주 토요일에 갈게요. 달력 보니까 제사네요. 일요일에 갈게요.", "일요일에 갈게요."),
            ("배달 시키자. 아니다 냉장고에 있는 거 먹자.", "냉장고에 있는 거 먹자."),
            ("내가 설거지할게. 아냐 네가 좀 해 줘.", "네가 좀 해 줘."),
            ("우리 2시에 출발하자. 그때는 차가 엄청 막히겠다. 11시에 나가자.", "11시에 나가자."),
            ("쿠폰 보내 주세요. 아니에요 제가 직접 받으러 갈게요.", "제가 직접 받으러 갈게요."),
        ] {
            assert!(unsure(said, answer, true).is_some(), "{said}");
        }
        for (said, answer) in [
            ("밥 먹었어? 아니 아직 안 먹었어.", "아직 안 먹었어."),
            ("내일 올 거야? 아니 모레 갈게.", "모레 갈게."),
            ("세탁기 돌려 줘. 아니 근데 세제가 어디 있어?", "세제가 어디 있어?"),
            ("짐은 다 쌌어. 아니다 충전기 챙겨야겠다.", "충전기 챙겨야겠다."),
            ("환불해 주세요. 아니 진짜 너무하네요.", "진짜 너무하네요."),
            ("문 닫아 줘. 아니 그렇게 세게 말고.", "그렇게 세게 말고."),
            ("택배 보내 줘. 아니 이건 안 보내도 돼.", "이건 안 보내도 돼."),
            ("아기 분유 먹여 줘. 아니다 기저귀 갈아 줘.", "기저귀 갈아 줘."),
            ("배추 절여 줘. 소금은 여기 있어. 그냥 다 넣어.", "소금은 여기 있어. 그냥 다 넣어."),
            ("비 오면 데리러 와 줘. 아니다 우산 가져갈게.", "우산 가져갈게."),
            ("설거지해 줘. 아니 빨래도 해 줘.", "빨래도 해 줘."),
            ("책상 옮겨 줘. 무거우면 놔둬. 그냥 의자만 옮겨 줘.", "무거우면 놔둬. 그냥 의자만 옮겨 줘."),
            ("3시에 머리 염색해 줘. 아니다 4시에 해 줘.", "4시에 해 줘."),
            ("공항까지 태워 줘. 아니 진짜 고마워서 그래.", "진짜 고마워서 그래."),
            ("모임은 6시로 하고 아니다 7시로 하자.", "모임은 6시로 하고 7시로 하자."),
            ("월요일에 물 줘. 아니 조금만. 목요일에 물 줘.", "목요일에 물 줘."),
            ("내일 보자. 아 내일은 출장이다. 모레 보자.", "내일 출장이다. 모레 보자."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text), None, "{said}");
        }
    }

    #[test]
    fn a_decision_said_again_and_again_does_not_hold_the_model() {
        // 확인은 언어 모델의 스레드에서 한다. 길이로 거르는 자리의 바로 아래에서 후보가 가장 많으므로 여러 길이를 본다.
        // 최적화하지 않은 빌드에서는 컴퓨터마다 몇 배씩 달라, 끝나지 않는 것만 잡는다.
        let most = Duration::from_millis(if cfg!(debug_assertions) { 60_000 } else { 400 });
        for unit in [
            "4시에 가자. 아니 5시에 가자.",
            "아니 4시에",
            "월요일에 할까 아",
            "음 그러니까",
            "카페로 가자. 거기 문 닫았대.",
        ] {
            for words in [20, 38, 40, 57, 60, 80, 97] {
                let count = words / unit.split(' ').count();
                let part = |count: usize| vec![unit; count].join(" ");
                for tail in ["", " 5시에 만나자."] {
                    let said = format!("할 일은 {}{tail}", part(count));
                    for answer in [part(1), part(count / 2), part(count - 1)] {
                        let answer = format!("할 일은 {answer}{tail}");
                        let start = Instant::now();
                        let _ = unsure(&said, &answer, true);
                        assert!(start.elapsed() < most, "{unit} x{count}: {:?}, {answer}", start.elapsed());
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_plain_dictation_does_not_hold_the_model() {
        let parts = [
            "내일 회의는 3시에 하자.",
            "자료는 민수가 가져오기로 했어.",
            "점심은 역 앞에서 먹자.",
            "아니 비가 온다니까 회사 안에서 먹자.",
            "표는 두 장 사 줘.",
            "아 맞다 지수도 온대.",
            "세 장 사 줘.",
            "출발은 9시에 할까 했는데 길이 막히니까 8시에 하자.",
            "짐은 차에 실어 둘게.",
            "아 차는 정비소에 있지.",
            "택시 부를게.",
            "인원은 여섯 명이에요.",
            "아니다 일곱 명으로 할게요.",
            "장소는 고깃집으로 할게요.",
            "아, 장소는 횟집으로 바꿀게요.",
        ];
        let most = Duration::from_millis(if cfg!(debug_assertions) { 60_000 } else { 200 });
        for size in [4, 8, 12] {
            for skip in 0..size {
                let list: Vec<&str> = parts.iter().cycle().take(size).copied().collect();
                let rest: Vec<&str> =
                    list.iter().enumerate().filter(|(at, _)| *at != skip).map(|(_, part)| *part).collect();
                for (said, answer) in [
                    (list.join(" "), rest.join(" ")),
                    (list.join(" ").replace(['.', ','], ""), rest.join(" ").replace(['.', ','], "")),
                ] {
                    let start = Instant::now();
                    let _ = unsure(&said, &answer, true);
                    assert!(start.elapsed() < most, "{:?}, {answer}", start.elapsed());
                }
            }
        }
    }

    #[test]
    fn a_word_that_stops_calls_back_the_place_before_it() {
        for (said, answer) in [
            ("설탕 두 스푼 넣어. 아 잠깐 반 스푼만 넣어.", "설탕 반 스푼만 넣어."),
            ("소금 한 숟갈 넣어 줘. 아니다. 반 숟갈만 넣어 줘.", "소금 반 숟갈만 넣어 줘."),
            ("고기 한 근 주세요. 아 잠깐만 반 근만 주세요.", "고기 반 근만 주세요."),
            ("이모네 집으로 와. 아 잠깐 고모네 집으로 와.", "고모네 집으로 와."),
            ("김 부장님께 보내 주세요. 아 잠깐만요. 박 차장님께 보내 주세요.", "박 차장님께 보내 주세요."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text).as_deref(), Some(answer), "{said}");
        }
        for (said, answer) in [
            ("엄마한테 전화해 줘. 아 잠깐 아빠한테도 전화해 줘.", "아빠한테도 전화해 줘."),
            ("설탕 두 스푼 넣어. 아 잠깐 소금 반 스푼 넣어.", "소금 반 스푼 넣어."),
            ("설탕 두 스푼 넣어. 아 잠깐 반 스푼만 넣어.", "반 스푼만 넣어."),
            ("김 부장님께 보내 주세요. 또 박 차장님께 보내 주세요.", "박 차장님께 보내 주세요."),
        ] {
            assert_eq!(unsure(said, answer, true), None, "{said}");
        }
    }

    #[test]
    fn a_name_given_again_replaces_the_first() {
        for (said, answer) in [
            (
                "파일 이름은 여름 휴가 계획으로 해 줘. 파일 이름은 여름 여행 계획으로 해 줘.",
                "파일 이름은 여름 여행 계획으로 해 줘.",
            ),
            ("제목은 봄 소풍 안내로 해 줘. 제목은 봄 운동회 안내로 해 줘.", "제목은 봄 운동회 안내로 해 줘."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text).as_deref(), Some(answer), "{said}");
        }
        for (said, answer) in [
            (
                "파일 이름은 여름 휴가 계획으로 해 줘. 폴더 이름은 여름 여행 계획으로 해 줘.",
                "폴더 이름은 여름 여행 계획으로 해 줘.",
            ),
            (
                "파일 이름은 여름 휴가 계획으로 해 줘. 파일 이름은 여름 여행 계획으로 해 줘.",
                "파일 이름은 여름 휴가 계획으로 해 줘.",
            ),
        ] {
            assert_eq!(unsure(said, answer, true), None, "{said}");
        }
    }

    #[test]
    fn the_last_word_of_a_reason_is_told() {
        let (said, answer) =
            ("Bring the blue tent. No, it's too small for that. Bring the green one.", "Bring the green one.");
        let gone = "Bring the blue tent. No, it's too small for that";
        assert_eq!(dropped(said, answer).as_deref(), Some(gone));
        // 답에 남은 말은 적지 않는다.
        let (said, answer) =
            ("토요일에 이사할게 아니 일요일에 할게 트럭은 내가 부를게", "일요일에 이사할게. 트럭은 내가 부를게.");
        assert_eq!(dropped(said, answer).as_deref(), Some("토요일에"));
    }

    #[test]
    fn what_a_clear_signal_takes_back_is_told() {
        for (said, answer, gone) in [
            (
                "파란색으로 할게요. 아 아니요, 회색이요. 회색으로 해주세요.",
                "회색으로 해주세요.",
                "파란색으로 할게요. 아 아니요, 회색이요",
            ),
            (
                "치킨 시킬까? 아니다 피자로 하자 치킨은 어제 먹었잖아.",
                "피자로 하자.",
                "치킨 시킬까. 치킨은 어제 먹었잖아",
            ),
            ("오늘 운동 갈 거야. 아니다. 오늘은 쉬고 내일 갈래.", "오늘은 쉬고 내일 갈래.", "오늘 운동 갈 거야"),
        ] {
            assert_eq!(dropped(said, answer).as_deref(), Some(gone), "{said}");
        }
        for (said, answer) in [
            // 다른 물음에 한 대답
            ("이모 불러 와. 아니요 저는 됐어요. 고모 불러 와.", "고모 불러 와."),
            ("할머니 모셔 와. 아니에요 혼자 갈 수 있어요. 할아버지 모셔 와.", "할아버지 모셔 와."),
            // 맺지 않은 말, 함께 빠지는 물건과 때, 방법을 고친 신호
            ("서울역에서 타고 아니 용산역에서 내리면 돼.", "용산역에서 내리면 돼."),
            ("3시에 머리 염색해 줘. 아니다 4시에 해 줘.", "4시에 해 줘."),
            ("내일 2시에 병원 앞에서 만나자. 아니 3시에 만나자.", "3시에 만나자."),
            ("삼촌한테 인사해. 아니 큰 소리로. 이모한테 인사해.", "이모한테 인사해."),
            ("커피 두 잔 주세요. 아 아니다 케이크도 하나 주세요.", "케이크도 하나 주세요."),
            ("Put the sofa by the window. No, the sun will fade it. Put it by the door.", "Put Put it by the door."),
        ] {
            assert_eq!(unsure(said, answer, true), None, "{said}");
        }
    }

    #[test]
    fn the_name_of_one_does_not_take_the_value_of_another() {
        for (said, answer) in [
            ("우리 팀 이름은 별로 하자. 상대 팀 이름은 달로 하자.", "우리 팀 이름은 달로 하자."),
            ("내 이름은 별로 하자. 그건 좀 그렇네. 네 이름은 달로 하자.", "내 이름은 달로 하자."),
            ("형 방 벽지는 하얀색으로 하자. 누나 방 벽지는 노란색으로 하자.", "형 방 벽지는 노란색으로 하자."),
        ] {
            assert_eq!(unsure(said, answer, true), None, "{said}");
        }
        let (said, answer) = ("선물은 향수로 하자. 선물은 목도리로 하자.", "선물은 목도리로 하자.");
        assert!(unsure(said, answer, true).is_some(), "{said}");
    }

    #[test]
    fn the_old_value_is_not_kept() {
        // 거꾸로 거둔 것을 남기고 새로 정한 것을 뺀 답과, 둘이 함께 남은 답
        for (said, answer) in [
            ("주유는 시장 옆에서 해. 어 거기 지금 공사 중이더라. 다리 건너서 해.", "주유는 시장 옆에서 해."),
            ("보고서는 제가 오늘까지 쓸게요. 오늘은 회의가 많네요. 내일까지 쓸게요.", "보고서는 제가 오늘까지 쓸게요."),
            ("토요일에 보자. 아, 그날 결혼식 있네. 일요일에 보자.", "토요일에 일요일에 보자."),
            ("택시로 가자. 택시는 안 잡히겠다. 지하철로 가자.", "택시로 지하철로 가자."),
            ("수지한테 맡기자. 수지는 휴가지. 재민이한테 맡기자.", "수지한테 재민이한테 맡기자."),
        ] {
            assert_eq!(unsure(said, answer, true), None, "{said}");
        }
    }

    #[test]
    fn a_range_is_one_value() {
        for said in [
            "사과 두 개에서 세 개만 사와.",
            "사과 두 개부터 세 개까지만 사와.",
            "사과 두 개나 세 개만 사와.",
            "사과 두 개 내지 세 개만 사와.",
            "사과 두 개 아니면 세 개만 사와.",
        ] {
            assert_eq!(unsure(said, "사과 세 개만 사와.", true), None, "{said}");
            assert!(accept(said, "사과 세 개만 사와.", true).is_err(), "{said}");
        }
    }

    #[test]
    fn a_time_to_come_said_again_is_a_revision() {
        for (said, answer) in [
            ("3시에 데리러 와. 수업이 늦게 끝난대. 4시에 데리러 와.", "4시에 데리러 와."),
            ("배달은 금요일에 와 주세요. 금요일은 집이 비어요. 토요일에 와 주세요.", "배달은 토요일에 와 주세요."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text).as_deref(), Some(answer), "{said}");
        }
        let both = "월요일에 와. 약 받아야지. 목요일에도 와.";
        assert_eq!(unsure(both, "목요일에도 와.", true), None);
    }

    #[test]
    fn one_place_changed_with_a_reason_is_a_revision() {
        for (said, answer) in [
            ("첫차 타고 갈게. 못 일어날 것 같아. 그다음 거 타고 갈게.", "그다음 거 타고 갈게."),
            (
                "보고서 금요일까지 드릴게요. 생각보다 오래 걸리네요. 월요일 오전까지 드릴게요.",
                "보고서는 월요일 오전까지 드릴게요.",
            ),
            ("나는 짜장면 먹을래. 아니다 속이 안 좋네. 짬뽕 먹을래.", "짬뽕 먹을래."),
            ("선풍기는 거실에 놔 줘. 거기 콘센트가 없네. 방에 놔 줘.", "선풍기는 방에 놔 줘."),
            (
                "자리는 창가로 해 주세요. 화장실 가기 불편하겠네요. 복도 쪽으로 해 주세요.",
                "자리는 복도 쪽으로 해 주세요.",
            ),
            ("첫차 타고 갈게 못 일어날 것 같아 그다음 거 타고 갈게", "그다음 거 타고 갈게."),
            (
                "보고서 금요일까지 드릴게요 생각보다 오래 걸리네요 월요일 오전까지 드릴게요",
                "보고서는 월요일 오전까지 드릴게요.",
            ),
            ("나는 짜장면 먹을래 아니다 속이 안 좋네 짬뽕 먹을래", "속이 안 좋네 짬뽕 먹을래."),
            ("선풍기는 거실에 놔 줘 거기 콘센트가 없네 방에 놔 줘", "선풍기는 방에 놔 줘."),
            ("자리는 창가로 해 주세요 화장실 가기 불편하겠네요 복도 쪽으로 해 주세요", "자리는 복도 쪽으로 해 주세요."),
            ("꽃병은 식탁에 올려 둬. 고양이가 엎겠네. 책장 위에 올려 둬.", "꽃병은 책장 위에 올려 둬."),
            ("엄마한테 물어볼게요. 아 엄마 회의 중이시겠다. 아빠한테 물어볼게요.", "아빠한테 물어볼게요."),
            ("첫째 줄에 앉자. 아 목 아프겠다. 다섯째 줄에 앉자.", "다섯째 줄에 앉자."),
            ("여기 앉으세요. 에어컨 바람이 바로 와서 추우실 거예요. 저쪽에 앉으세요.", "저쪽에 앉으세요."),
            (
                "초대장 10장 뽑아 줘. 이모네도 부르기로 했지. 15장 뽑아 줘.",
                "초대장 15장 뽑아 줘. 이모네도 부르기로 했지.",
            ),
            ("장미 한 다발 주세요. 어 좀 시들었네요. 튤립 한 다발 주세요.", "튤립 한 다발 주세요."),
            ("아빠한테 태워 달라고 할게. 아 술 드셨구나. 삼촌한테 태워 달라고 할게.", "삼촌한테 태워 달라고 할게."),
            ("제주도 가자. 표가 너무 비싸네. 강릉 가자.", "강릉 가자."),
            ("지금 전화할게. 아 회의 들어가야 되네. 이따 전화할게.", "회의 들어가야 되네. 이따 전화할게."),
            ("저녁 7시에 보자 아 나 그때 운동이다 8시에 보자", "8시에 보자."),
            ("초대장 10장 뽑아 줘 이모네도 부르기로 했지 15장 뽑아 줘", "초대장 15장 뽑아 줘."),
            ("장미 한 다발 주세요 어 좀 시들었네요 튤립 한 다발 주세요", "튤립 한 다발 주세요."),
            ("제주도 가자 표가 너무 비싸네 강릉 가자", "강릉 가자."),
            ("지금 전화할게 아 회의 들어가야 되네 이따 전화할게", "회의 들어가야 되네. 이따 전화할게."),
            ("내일 갈게 아니다 내일은 안 되고 모레 갈게", "모레 갈게."),
            ("이번에는 버스 타고 갈까 아니다 짐이 많아서 차로 가자", "짐이 많아서 차로 가자."),
            ("케이크는 초코로 아 아니다 딸기로 하자 애들이 좋아하니까", "케이크는 딸기로 하자."),
            ("커피 두 잔 부탁해요 커피 세 잔 부탁해요", "커피 세 잔 부탁해요."),
            ("Set it for six thirty set it for seven", "Set it for seven."),
            (
                "상담은 목요일 3시로 할게요. 아 맞다 그날 교직원 회의가 있네요. 금요일 3시로 부탁드려요.",
                "상담은 금요일 3시로 할게요.",
            ),
            (
                "상담은 목요일 3시로 할게요. 아 맞다 그날 교직원 회의가 있네요. 금요일 3시로 부탁드려요.",
                "상담은 금요일 3시로 부탁드려요.",
            ),
            ("우유 두 개 사 와 아 잠깐 집에 있네 우유는 사지 마", "우유는 사지 마."),
            ("Let's sit outside it's too windy let's sit inside", "Let's sit inside."),
            ("우유는 두 개 사 와 냉장고 보니까 하나 남았네 하나만 사 와", "우유는 하나만 사 와."),
            ("저는 아이스로 마실게요. 목이 좀 아프네요. 따뜻한 걸로 마실게요.", "따뜻한 걸로 마실게요."),
            ("부산 가자. 기차표가 하나도 없네. 여수 가자.", "여수 가자."),
            ("떡볶이 시키자. 저번에 너무 맵더라. 김밥 시키자.", "김밥 시키자."),
            ("저녁 여섯 시에 만나요. 퇴근이 늦을 것 같아요. 일곱 시에 만나요.", "일곱 시에 만나요."),
            ("의자 여섯 개 갖다 줘. 애들은 바닥에 앉는대. 네 개만 갖다 줘.", "의자 네 개만 갖다 줘."),
            ("이번에는 기차 타고 갈까? 아니다. 짐이 많으니까 차로 가자.", "짐이 많으니까 차로 가자."),
        ] {
            let sure = accept(said, answer, true).is_ok_and(|text| same_letters(&text, answer));
            assert!(sure || unsure(said, answer, true).is_some(), "{said}");
        }
        // 때와 곳이 모두 다르거나, 표시가 있거나, 답에 거둔 값이 남았다.
        for (said, answer) in [
            ("토요일에 이모네 가자 오래 못 뵀잖아 일요일에 할머니 댁 가자", "일요일에 할머니 댁 가자."),
            ("토요일에 이모네 가자. 오래 못 뵀잖아. 일요일에 할머니 댁 가자.", "일요일에 할머니 댁 가자."),
            ("월요일에 회의실 잡아 줘. 월요일은 사람이 많겠다. 수요일에 회의실 잡아 줘.", "수요일에 회의실 잡아 줘."),
            ("월요일에 회의실 잡아 줘. 월요일은 사람이 많겠다. 수요일에 회의실 잡아 줘.", "월요일에 회의실 잡아 줘."),
            (
                "월요일에 회의실 잡아 줘. 월요일은 사람이 많겠다. 수요일에 회의실 잡아 줘.",
                "월요일에 회의실 잡아 줘. 월요일은 사람이 많겠다.",
            ),
            (
                "서울 지점에 연락해 주세요. 서울은 지금 바쁘겠네요. 대구 지점에 연락해 주세요.",
                "대구 지점에 연락해 주세요.",
            ),
            (
                "서울 지점에 연락해 주세요. 서울은 지금 바쁘겠네요. 대구 지점에 연락해 주세요.",
                "서울 지점에 연락해 주세요.",
            ),
            (
                "서울 지점에 연락해 주세요. 서울은 지금 바쁘겠네요. 대구 지점에 연락해 주세요.",
                "서울 지점에 연락해 주세요. 서울은 지금 바쁘겠네요.",
            ),
            ("우유 사 오고 계란도 사 와", "계란도 사 와."),
            ("우유 사 오고 계란도 사 와", "우유 사 오고."),
            ("거실 불 꺼 줘 아 그리고 부엌 불도 꺼 줘", "부엌 불도 꺼 줘."),
            ("거실 불 꺼 줘 아 그리고 부엌 불도 꺼 줘", "거실 불 꺼 줘.."),
            ("엄마한테 전화하고 아빠한테도 전화해", "아빠한테도 전화해."),
            ("엄마한테 전화하고 아빠한테도 전화해", "엄마한테 전화하고."),
            ("오늘 약 먹고 내일도 약 먹어야 돼", "내일도 약 먹어야 돼."),
            ("오늘 약 먹고 내일도 약 먹어야 돼", "오늘 약 먹고."),
            ("영수증은 사진으로 찍어 두고 종이도 버리지 말고 가져와", "가져와."),
            ("영수증은 사진으로 찍어 두고 종이도 버리지 말고 가져와", "영수증은 사진으로 찍어 두고."),
            ("세 시에 한 번 깨워 주고 네 시에 또 깨워 줘", "4시에 또 깨워 줘."),
            ("세 시에 한 번 깨워 주고 네 시에 또 깨워 줘", "3시에 한 번 깨워 주고."),
            ("앞면 복사하고 뒷면도 복사해 주세요", "뒷면도 복사해 주세요."),
            ("앞면 복사하고 뒷면도 복사해 주세요", "앞면 복사하고."),
            ("큰 접시 하나 꺼내고 작은 접시도 두 개 꺼내 줘", "작은 접시도 두 개 꺼내 줘."),
            ("큰 접시 하나 꺼내고 작은 접시도 두 개 꺼내 줘", "큰 접시 하나 꺼내고."),
            ("월요일에 회의 있고 수요일에도 회의 있어요", "수요일에도 회의 있어요."),
            ("월요일에 회의 있고 수요일에도 회의 있어요", "월요일에 회의 있고."),
            ("창문 닫아 줘 베란다 문도 닫아 줘", "베란다 문도 닫아 줘."),
            ("창문 닫아 줘 베란다 문도 닫아 줘", "창문 닫아 줘.."),
            ("이모한테 사진 보내 주고 할머니한테도 보내 드려", "할머니한테도 보내 드려."),
            ("이모한테 사진 보내 주고 할머니한테도 보내 드려", "이모한테 사진 보내 주고."),
            ("아이 숙제 봐 주고 준비물도 한번 봐 줘", "준비물도 한번 봐 줘."),
            ("아이 숙제 봐 주고 준비물도 한번 봐 줘", "아이 숙제 봐 주고."),
            ("빨간 펜으로 표시하고 파란 펜으로도 표시해 뒀어", "파란 펜으로도 표시해 뒀어."),
            ("빨간 펜으로 표시하고 파란 펜으로도 표시해 뒀어", "빨간 펜으로 표시하고."),
            ("Call the dentist and call the bank too", "Call the dentist."),
            ("Book a table for Friday and book one for Sunday as well", "book one for Sunday as well."),
            ("Book a table for Friday and book one for Sunday as well", "Book a table for Friday."),
            ("민수는 3시에 와. 아 맞다 지수는 4시에 와.", "민수는 4시에 와."),
            ("우유 한 통 사자. 거의 다 먹었어. 식빵 한 봉지 사자.", "식빵 한 봉지 사자."),
            ("거실에 꽃 놔 줘. 허전하더라. 안방에 스탠드 놔 줘.", "안방에 스탠드 놔 줘."),
            ("아빠한테 전화해. 엄마도 기다리셔. 엄마한테 전화해.", "엄마한테 전화해."),
            ("지하철 타자. 강남에서 내리자. 버스 타자.", "버스 타자."),
            ("계란 두 판 사 와. 떡국 끓일 거야. 우유 한 통 사 와.", "우유 한 통 사 와."),
            ("오전에 빨래 돌릴게. 날이 좋네. 오후에 이불 돌릴게.", "오후에 이불 돌릴게."),
            ("커피 두 잔 주세요. 케이크도 하나 주세요. 물 한 잔 주세요.", "물 한 잔 주세요."),
            ("지우한테 전화해. 아 참 민서도 기다리지. 민서한테 전화해.", "민서한테 전화해."),
            ("3번 프린터 고쳐 주세요. 3번은 고장 났네요. 4번 프린터 고쳐 주세요.", "4번 프린터 고쳐 주세요."),
            ("점심은 김치찌개 먹자. 아 어제도 찌개 먹었지. 냉면 먹자.", "점심은 김치찌개 먹자."),
            (
                "아침 9시에 전화 주세요. 잠깐만요, 9시에는 제가 운전 중이네요. 10시에 전화 주세요.",
                "아침 9시 10시에 전화 주세요.",
            ),
            (
                "비행기 표 토요일 오전 걸로 끊어 줘 토요일은 너무 비싸네 금요일 저녁 7시 걸로 하자",
                "금요일 저녁 7시 걸로 하자.",
            ),
            ("저녁에 전화해. 저녁은 바쁘겠다. 아침에 전화하지 마.", "아침에 전화하지 마."),
        ] {
            assert_eq!(unsure(said, answer, true).map(|unsure| unsure.text), None, "{said}");
        }
    }

    #[test]
    fn a_topic_decided_again_replaces_the_first() {
        for (said, answer) in [
            ("낚시는 저수지로 가자. 거긴 물이 많이 빠졌어. 바다로 가자.", "낚시는 바다로 가자."),
            ("결혼식 축가는 형이 불러 줘. 이런 형 목이 쉬었구나. 사촌이 불러 줘.", "결혼식 축가는 사촌이 불러 줘."),
            (
                "단체 사진은 정원에서 찍어요. 어머 잔디를 새로 깔았네요. 계단에서 찍어요.",
                "단체 사진은 계단에서 찍어요.",
            ),
            (
                "택시는 정문으로 불러 줘. 거기는 차들이 줄을 섰더라. 택시는 후문으로 불러 줘.",
                "택시는 후문으로 불러 줘.",
            ),
            ("산책은 강변으로 가자. 거긴 모기가 많아. 뒷산으로 가자.", "산책은 뒷산으로 가자."),
            ("연습은 강당에서 하자. 어라 강당 열쇠가 없네. 음악실에서 하자.", "연습은 음악실에서 하자."),
            ("표지는 사진으로 가죠. 인쇄비가 넘치네요. 그림으로 가죠.", "표지는 그림으로 가죠."),
            ("회의실은 2층으로 잡아 줘. 거기는 좁겠다. 회의실은 3층으로 잡아 줘.", "회의실은 3층으로 잡아 줘."),
        ] {
            let sure = accept(said, answer, true).is_ok_and(|text| same_letters(&text, answer));
            assert!(sure || dropped(said, answer).is_some(), "{said}");
        }
        for (said, answer) in [
            ("화분은 거실에 놔 줘. 거실은 볕이 잘 들어. 화분은 베란다에도 놔 줘.", "화분은 베란다에도 놔 줘."),
            ("전단지는 정문에 붙여 줘. 사람이 많이 다녀. 후문에도 붙여 줘.", "전단지는 후문에도 붙여 줘."),
            ("약은 아침에 먹어. 속이 좀 쓰릴 거야. 저녁에 먹어.", "약은 저녁에 먹어."),
            ("수건은 욕실에 걸어 줘. 욕실은 두 장이면 돼. 또 부엌에 걸어 줘.", "수건은 부엌에 걸어 줘."),
            (
                "공지는 1반에 해 줘. 1반은 서른 명이야. 2반에 해 줘. 둘 다 오늘 해 줘.",
                "공지는 2반에 해 줘. 둘 다 오늘 해 줘.",
            ),
            ("커튼은 안방에 달자. 안방이 제일 밝잖아. 블라인드는 거실에 달자.", "커튼은 거실에 달자."),
            ("회의는 월요일에 하고. 다들 시간이 되더라. 보고는 수요일에 하자.", "회의는 수요일에 하자."),
            ("꽃은 엄마한테 보내 줘. 꽃을 참 좋아하셔. 장모님한테도 보내 줘.", "꽃은 장모님한테도 보내 줘."),
            ("비료는 봄에 주세요. 봄에는 조금만 주세요. 가을에 주세요.", "비료는 가을에 주세요."),
            ("혈압은 아침에 재. 아침엔 높게 나와. 밤에 재.", "혈압은 밤에 재."),
            ("기차표는 내가 끊을게. 아 내 카드가 정지됐지. 네가 끊어 줘.", "네가 끊어 줘."),
        ] {
            assert_eq!(dropped(said, answer), None, "{said}");
        }
    }

    #[test]
    fn a_time_called_back_after_a_hint_is_taken_back() {
        for (said, answer) in [
            ("2시에 출발하자. 생각해 보니까 2시엔 길이 막히더라. 4시에 출발하자.", "4시에 출발하자."),
            ("9시에 전화할게. 아 그때는 비행기 안이겠다. 11시에 전화할게.", "11시에 전화할게."),
            ("내일 만나요. 잠시만요 내일은 제가 당직이네요. 모레 만나요.", "모레 만나요."),
            ("6시에 저녁 먹자. 아 그때 택배 기사님 오신다. 7시에 저녁 먹자.", "7시에 저녁 먹자."),
            ("네 시에 출발하자. 잠깐, 네 시는 막히겠다. 세 시에 출발하자.", "세 시에 출발하자."),
        ] {
            let sure = accept(said, answer, true).is_ok_and(|text| same_letters(&text, answer));
            assert!(sure || dropped(said, answer).is_some(), "{said}");
        }
        for (said, answer) in [
            ("월요일에 화분 물 줘. 잠깐만 물뿌리개 어디 있더라. 목요일에 화분 물 줘.", "목요일에 화분 물 줘."),
            ("8시에 약 먹어. 잠깐만 8시는 식전이네. 1시에 약 먹어.", "1시에 약 먹어."),
            ("3시에 환기해 줘. 생각해 보니까 요즘 공기가 좋네. 6시에 환기해 줘.", "6시에 환기해 줘."),
            ("화요일에 쓰레기 버려. 아 화요일은 종이야. 금요일에 쓰레기 버려.", "금요일에 쓰레기 버려."),
            ("거실 청소해. 잠깐만 거실은 먼지가 많더라. 안방 청소해.", "안방 청소해."),
            ("아침에 스트레칭해. 생각해 보니까 아침에는 오 분이면 돼. 저녁에 스트레칭해.", "저녁에 스트레칭해."),
            ("7시에 알람 맞춰 줘. 아 맞다 7시엔 진동으로 해 줘. 9시에 알람 맞춰 줘.", "9시에 알람 맞춰 줘."),
            ("토요일에 세차하자. 잠깐만 토요일은 날이 좋네. 일요일에도 세차하자.", "일요일에도 세차하자."),
            ("10시에 체온 재 줘. 아 그때 열이 좀 있겠다. 2시에 체온 재 줘.", "2시에 체온 재 줘."),
        ] {
            assert_eq!(dropped(said, answer), None, "{said}");
        }
    }

    #[test]
    fn an_unfinished_word_decided_again_is_taken_back() {
        for (said, answer) in [
            ("점검은 목요일 2시로 아 그 시간은 회의네요 목요일 4시로 잡아 주세요", "점검은 목요일 4시로 잡아 주세요."),
            ("면회는 5시에 가려고 했는데 차가 고장 나서 7시에 가기로 했어요.", "면회는 7시에 가기로 했어요."),
            ("초대장은 서른 장 뽑으려다가 친척이 늘어서 쉰 장 뽑기로 했어.", "초대장은 쉰 장 뽑기로 했어."),
            ("전압은 십 볼트로, 아니요 모터가 크니까 이십 볼트로 맞추겠습니다.", "전압은 이십 볼트로 맞추겠습니다."),
            ("소파는 왼쪽 벽에 아니다 콘센트가 거기 있으니 오른쪽 벽에 붙여 줘.", "소파는 오른쪽 벽에 붙여 줘."),
            (
                "예약은 화요일 4시로 아 그 시간은 찼네요 화요일 6시로 잡아 드릴게요.",
                "예약은 화요일 6시로 잡아 드릴게요.",
            ),
            (
                "차단기는 이십 암페어로, 아니요 에어컨이 물려 있으니 삼십 암페어로 달겠습니다.",
                "차단기는 삼십 암페어로 달겠습니다.",
            ),
            (
                "율동 시간은 10시에 하려고 했는데 강당을 다른 반이 써서 11시에 하기로 했어요.",
                "율동 시간은 11시에 하기로 했어요.",
            ),
        ] {
            let sure = accept(said, answer, true).is_ok_and(|text| same_letters(&text, answer));
            assert!(sure || dropped(said, answer).is_some(), "{said}");
        }
        for (said, answer) in [
            ("책은 1층에서 빌리고 아니 2층에서 반납해 주세요.", "책은 2층에서 반납해 주세요."),
            ("3층에서 결제하고 아니 3층에 둬야 해.", "3층에 둬야 해."),
            ("2층에서 접수하고 아니 2층에서 기다려야 돼.", "2층에서 기다려야 돼."),
            ("현관에 우산 두고 아니 현관에 신발 놔 줘.", "현관에 신발 놔 줘."),
            ("양파를 볶으려고 했는데 불이 세서 줄였어요.", "불이 세서 줄였어요."),
            ("3시에 회의하려고 했는데 다들 늦어서 5시에 밥 먹었어요.", "5시에 밥 먹었어요."),
            ("표는 두 장 아 그리고 팝콘은 한 통 사 줘.", "팝콘은 한 통 사 줘."),
            ("월요일에 병원 가고 아니 월요일에 은행 들러.", "월요일에 은행 들러."),
            ("아침엔 죽으로 아 저녁엔 밥으로 차려 주세요.", "저녁엔 밥으로 차려 주세요."),
            ("민지는 앞줄로 아 수아는 뒷줄로 세워 줘.", "수아는 뒷줄로 세워 줘."),
        ] {
            assert_eq!(dropped(said, answer), None, "{said}");
        }
    }

    #[test]
    fn what_cannot_be_done_in_english_is_taken_back() {
        for (said, answer) in [
            ("Take the elevator. Wait, it's out of order. Take the stairs.", "Take the stairs."),
            (
                "Park the van in the garage. Oh, the door is stuck. Park it on the street.",
                "Park the van on the street.",
            ),
            ("Let's sit outside. Hmm, all the tables are full. Let's sit inside.", "Let's sit inside."),
            ("Order the soup for me. Wait, they're sold out. Order the salad for me.", "Order the salad for me."),
            (
                "Print it in color. Wait, we're out of cyan. Print it in black and white.",
                "Print it in black and white.",
            ),
            ("Let's take my car. Oh right, the tire is flat. Let's take yours.", "Let's take yours."),
            ("Set the table for eight, no, the twins can't come, set it for six.", "Set the table for six."),
            (
                "Let's serve dinner at six. The ceremony will probably run late, so let's serve it at seven.",
                "Let's serve dinner at seven.",
            ),
            ("We'll open at eight. The baker needs an extra hour, so we'll open at nine.", "We'll open at nine."),
        ] {
            let sure = accept(said, answer, true).is_ok_and(|text| same_letters(&text, answer));
            assert!(sure || dropped(said, answer).is_some(), "{said}");
        }
        for (said, answer) in [
            ("Wash the red shirt. Actually, the red one is very dirty. Wash the blue shirt.", "Wash the blue shirt."),
            ("Feed the cat. Oh, she's really hungry. Feed the dog.", "Feed the dog."),
            ("Water the roses. Wait, it's so hot today. Water the ferns.", "Water the ferns."),
            ("Lock the front door. Oh, the key is on the hook. Lock the back door.", "Lock the back door."),
            ("Refill the printer. Wait, it's out of paper. Refill the copier.", "Refill the copier."),
            ("Fix the sink. Oh, the pipe is broken. Fix the toilet.", "Fix the toilet."),
            ("Call Dana at noon. Actually, she's busy in the morning. Call Lee at two.", "Call Lee at two."),
            ("Take the pill at eight. Wait, it's with food. Take the pill at noon.", "Take the pill at noon."),
            ("Empty the bin upstairs. Oh, it's full. Empty the bin downstairs.", "Empty the bin downstairs."),
            ("Buy milk. Wait, we're out of eggs. Buy eggs.", "Buy eggs."),
            ("Water the roses. It's dry today, so water the ferns too.", "Water the ferns too."),
            ("빨간 통 비워 줘. 빨간 통은 꽉 찼네. 파란 통 비워 줘.", "파란 통 비워 줘."),
            ("3번 프린터 고쳐 주세요. 3번은 고장 났네요. 4번 프린터 고쳐 주세요.", "4번 프린터 고쳐 주세요."),
        ] {
            assert_eq!(dropped(said, answer), None, "{said}");
        }
    }

    #[test]
    fn what_was_taken_back_with_only_a_reason_is_told() {
        // `accept`는 신호 없이 까닭만 있는 것을 받지 않는다.
        let text = include_str!("../../../tests/polish-mind.tsv");
        let (_, rows) = text.split_once("# 맞는 답이지만 받지 않는다").expect("the rows are at the end");
        let (rows, both) = rows.split_once("# 맞는 답이지만 넣고 알리지도 않는다").expect("the last rows");
        let missed: Vec<&str> = rows
            .lines()
            .skip(1)
            .filter(|row| {
                let cells: Vec<&str> = row.split('\t').collect();
                dropped(cells[1], cells[2]).is_none()
            })
            .collect();
        assert!(missed.is_empty(), "{}", missed.join("\n"));
        for row in both.lines().skip(1) {
            let cells: Vec<&str> = row.split('\t').collect();
            assert_eq!(dropped(cells[1], cells[2]), None, "{row}");
        }
    }
}
