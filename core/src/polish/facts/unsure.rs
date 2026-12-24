//! [`accept`](super::accept)가 받지 않은 답 가운데, 말한 것을 거둔 것으로 보면 맞는 답을 가려낸다.
//!
//! "3시에 보자. 너무 이르겠다. 5시에 보자."를 "5시에 보자."로 줄인 답은 바꾼 말인지 더한 말인지 분명하지 않다. 이런 답은 넣고, 무엇을 뺐는지
//! 알린다. 뺀 말 말고는 [`accept`](super::accept)가 받는 답이어야 하므로, 값이나 부정이 바뀐 답은 여기에서도 받지 않는다.
//!
//! 할 일이 통째로 사라지는 것은 알림이 있어도 해롭다. 거둔다는 신호나 앞의 것이 안 되는 까닭이 있을 때만 넣는다.

use std::ops::Range;

use super::{
    super::scope::caught,
    accept,
    align::{same, sentence, view},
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
    if super::super::is_long(said) || super::super::is_long(answer) || said.contains(|c| ('ぁ'..='ヿ').contains(&c)) {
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
    // 모델이 뒤로 옮겨 적은 말이 앞의 일을 해야 하는 까닭이면 두 번 다 하라는 말이다. "연습은 목요일에 하자. 월요일은 체육관이 비어."
    if why.as_ref().is_some_and(|why| !withdraws(&old, why)) {
        return None;
    }
    decide(said, &old, &bare, lines, why)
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
            is_item(&old[i]) && before.iter().any(new) && !old[..place.start].iter().any(new)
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
    let then = old[why.start..why.end].iter().take(2).any(|tok| tok.starts_in(&["그때", "그땐", "그날"]))
        && (first.end..=why.start).any(|at| old[at].is(&["아", "앗", "참"]));
    // "so we'll open at nine"은 정한 것을 바꾼다는 말이다.
    let so = old.get(why.end).is_some_and(|tok| tok.is(&["so"]))
        && old.get(why.end + 1).is_some_and(|tok| tok.is(&["we'll", "i'll", "let's"]));
    // "강의는 한 시간으로 짜 줘"처럼 얼마나 할지는 하나만 정할 수 있다.
    let length = words.iter().any(|tok| matches!(&tok.value, Some(Value::Number { unit, .. }) if unit == "초"));
    (first.end..=why.end).any(|at| at < old.len() && revokes(old, at))
        || !cares(words) && (then || so || length)
        || against(old, &first, why)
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
        if !reason && (!turned && detailed || !firm && cares(words)) {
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
        if !(turned || again || explained || reason) {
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
        if !firm && !reason && argued && lost.iter().any(|&i| old[i].josa() == "부터") {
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
        accept(&ended(rest, said), answer, lines).ok().filter(|text| same_letters(text, answer))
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
    const WORDS: [&str; 26] = [
        "고쳐", "고치", "비워", "비우", "채워", "채우", "갈아", "치워", "치우", "충전", "수리", "뚫어", "녹여", "말려", "fix", "repair", "empty", "refill", "unclog", "clean", "clear", "replace", "charge", "unlock", "thaw", "check",
    ];
    // "Buy milk. We're out of eggs."
    let short = why.windows(2).any(|two| two[0].is(&["out"]) && two[1].is(&["of"]));
    let buys = clause.iter().any(|tok| tok.is(&["buy", "get", "grab", "order", "pick", "bring"]));
    clause.iter().any(|tok| tok.starts_in(&WORDS)) || short && buys
}

/// "it's out of order", "a truck is blocking it"처럼 앞의 것을 쓸 수 없다는 영어의 말인지 여부.
fn fails_in_english(why: &[Tok]) -> bool {
    #[rustfmt::skip]
    const FAILS: [&str; 23] = [
        "stuck", "flat", "blocked", "blocking", "blocks", "floods", "flooded", "dead", "cancelled", "canceled", "taken", "won't", "wouldn't", "gone", "under", "jammed", "frozen", "expired", "missing", "fails", "crashed", "allergic", "overlaps",
    ];
    const PAIRS: [[&str; 2]; 6] =
        [["out", "of"], ["not", "open"], ["too", "late"], ["always", "late"], ["run", "late"], ["falls", "apart"]];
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
fn cares(clause: &[Tok]) -> bool {
    #[rustfmt::skip]
    const CARES: [&str; 26] = [
        "약", "알약", "물약", "가루약", "혈압약", "당뇨약", "감기약", "안약", "연고", "주사", "인슐린", "혈당", "혈압", "체온", "강아지", "고양이", "사료", "분유", "이유식", "기저귀", "젖병", "알람", "환기", "보습제", "선크림", "로션",
    ];
    const ENGLISH: [&str; 16] = [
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
    ];
    // "강아지는"이라고 하지 않아도 산책은 때마다 시킨다. "산책은 한 시간 시켜 줘"
    let walks =
        clause.iter().any(|tok| tok.stem() == "산책") && clause.iter().any(|tok| tok.starts_in(&["시켜", "시키"]));
    walks || clause.iter().any(|tok| CARES.contains(&tok.stem()) || tok.is(&CARES) || tok.is(&ENGLISH))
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
    const TROUBLES: [&str; 27] = [
        "모기", "벌레", "파리", "벌이", "냄새", "소음", "담배", "빠졌", "질렸", "별로", "싫", "무서", "넘치", "넘쳐", "튀", "붐비", "붐벼", "섰더", "예보", "태풍", "한파", "장마", "점검", "정전", "찼", "쉬었", "힘드",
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

/// 치우거나, 막거나, 돌보는 일인지 여부. "후문은 차가 너무 많아요"는 주차 단속을 후문에서 해야 하는 까닭이다.
fn tends(clause: &[Tok]) -> bool {
    #[rustfmt::skip]
    const TASKS: [&str; 36] = [
        "청소", "물청소", "대청소", "청소기", "걸레질", "소독", "방역", "단속", "순찰", "정리", "제설", "제초", "환기", "환풍기", "선풍기", "에어컨", "난방", "난로", "히터", "보일러", "제습기", "가습기", "공기청정기", "모기향", "모기약", "방향제", "탈취제", "거름", "비료", "쓰레기", "쓰레기통", "불", "전등", "조명", "현관등", "가로등",
    ];
    let waters = clause.windows(2).any(|two| two[0].is(&["물", "물을"]) && two[1].starts_in(&["줘", "주", "줄", "뿌"]));
    // "난로는"은 "난"과 "로는"으로도 읽힌다.
    waters
        || clause.iter().any(|tok| tok.starts_in(&["난로"]))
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
        last.is(&["마", "마요", "마세요", "돼", "돼요", "됩니다"])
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
        let joins = |last: &Range<usize>| (last.end..clause.start).all(|at| is_signal(old, at) || is_filler(&old[at]));
        match runs.last_mut().filter(|last| joins(last)) {
            Some(last) => last.end = clause.end,
            None => runs.push(clause.clone()),
        }
    }
    let texts = runs.into_iter().filter_map(|run| {
        let mut words =
            run.filter(|&at| gone[at] && (!is_filler(&old[at]) || gives_cause(old, at)) && !is_signal(old, at));
        let first = words.next()?;
        let last = words.next_back().unwrap_or(first);
        let text = old[first..=last].iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>().join(" ");
        Some(text.trim_end_matches(['.', ',']).to_owned())
    });
    texts.collect::<Vec<_>>().join(". ")
}

#[cfg(test)]
mod tests {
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
            ("은행에 가. 생각해 보니까 시간이 남네. 시장에 가.", "시장에 가."),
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
            ("연습은 월요일에 하자. 월요일은 체육관이 비어. 목요일에 하자.", "연습은 목요일에 하자."),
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
            ("꽃은 1번 테이블에 놔 줘. 1번은 창가라 잘 보여. 5번 테이블에 놔 줘.", "꽃은 5번 테이블에 놔 줘."),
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
            ("인사는 큰집으로 가자. 거긴 자주 못 갔잖아. 외가로 가자.", "인사는 외가로 가자."),
            ("복습은 월요일에 하자. 주말 지나면 다 잊어버려. 목요일에 하자.", "복습은 목요일에 하자."),
            ("물청소는 1층부터 하자. 1층은 바닥이 안 닦였더라. 2층 하자.", "물청소는 2층 하자."),
            ("배달은 101동으로 가 주세요. 거긴 어제 못 받았대요. 103동으로 가 주세요.", "배달은 103동으로 가 주세요."),
            ("스트레칭은 아침에 하자. 일어나면 몸이 너무 굳어. 밤에 하자.", "스트레칭은 밤에 하자."),
            ("체크는 두 시에 해 주세요. 그 시간에 자꾸 꺼져요. 다섯 시에 해 주세요.", "체크는 5시에 해 주세요."),
            ("Water the ferns at noon. They dry out, so water them at six.", "Water the ferns at six."),
            ("순찰은 11시에 돌아요. 11시엔 골목이 어두워요. 2시에 돌아요.", "순찰은 2시에 돌아요."),
            ("영수증은 회계팀에 줘. 회계팀이 달라고 하더라. 총무팀에 줘.", "영수증은 총무팀에 줘."),
            ("소금은 현관에 뿌려 줘. 현관이 제일 미끄러워. 계단에 뿌려 줘.", "소금은 계단에 뿌려 줘."),
            ("모기향은 거실에 피워 줘. 거실에 모기가 많아. 안방에 피워 줘.", "모기향은 안방에 피워 줘."),
            ("방향제는 화장실에 놔 줘. 화장실 냄새가 심해. 신발장에 놔 줘.", "방향제는 신발장에 놔 줘."),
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
            ("간판 불은 5시에 켜자. 아 그때 벌써 어둡더라. 10시에 켜자.", "간판 불은 10시에 켜자."),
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
                "연습은 월요일에 하자. 월요일은 체육관이 비어. 목요일에 하자.",
                "연습은 목요일에 하자. 월요일은 체육관이 비어.",
            ),
            (
                "간식은 열 시에 주세요. 아이들이 배고파해요. 세 시에 주세요.",
                "간식은 3시에 주세요. 아이들이 배고파해요.",
            ),
            (
                "배달은 101동으로 가 주세요. 거긴 어제 못 받았대요. 103동으로 가 주세요.",
                "배달은 103동으로 가 주세요. 거긴 어제 못 받았대요.",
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
            ("1번 문제 풀자. 잠깐만 1번은 계산이 많네. 2번 문제 풀자.", "2번 문제 풀자."),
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
