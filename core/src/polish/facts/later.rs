//! 모델이 낱말을 빼기만 한 답에서, 두 번 말한 것 가운데 뒤의 것이 남았는지 본다.
//!
//! 고쳐 말한 사람의 뜻은 뒤에 있다. 모델은 둘 다 하라는 말에서 할 일을 빠뜨리는 일이 드물고, 틀릴 때는 거의 모두 뒤의 것을 버리고 앞의 것을
//! 남긴다. 그래서 문장의 모양을 가리지 않고 방향만 본다. 그래도 확실하지는 않으므로 말이 끝나면 넣는다.
//!
//! 지은 답이 아니라 실제 모델의 답에 맞춘 것이다. 둘 다 하라는 말에서 앞의 할 일을 뺀 답을 지어 넣으면 받는다.

use std::ops::Range;

use super::{
    align::same as kin,
    last::check,
    spans::{BOUND, drops_detail, drops_owner},
    spare::{ADVERBS, describes, is_filler},
    tok::{Tok, item, read},
    turn::{Cue, cue, is_item},
    unsure::{Unsure, cares},
};
use crate::rewrite::facts::Value;

/// 맞춰 볼 때 한 번에 묶는 낱말의 수. "사 와"와 "사와"
const SHAPES: [(usize, usize); 6] = [(1, 1), (2, 1), (1, 2), (3, 1), (1, 3), (2, 2)];
/// 되풀이한 말을 찾을 앞의 낱말 수
const NEAR: usize = 4;
/// "말고" 뒤의 새로 정한 말의 낱말 수
const LONGEST: usize = 3;
/// 첫머리로 보는, 앞에 남은 낱말의 수
const HEAD: usize = 4;

struct Word<'a> {
    raw: &'a str,
    letters: String,
    tok: Option<Tok>,
}

impl Word<'_> {
    fn is(&self, words: &[&str]) -> bool {
        words.contains(&self.letters.as_str())
    }

    fn is_filler(&self) -> bool {
        self.tok.as_ref().is_none_or(is_filler)
    }

    /// 앞의 말을 거둔다는 신호의 세기.
    fn turns(&self) -> Option<Cue> {
        let tok = self.tok.as_ref().filter(|tok| !is_filler(tok))?;
        let end = Tok { core: "끝".to_owned(), ..tok.clone() };
        cue(&[tok.clone(), end], 0).map(|(_, force)| force).filter(|force| *force > Cue::Weak)
    }

    fn means(&self) -> bool {
        !self.is_filler() && self.turns().is_none() && !self.is(&["말고"])
    }

    /// 앞뒤의 문장 부호만 뗀 것. "20%"와 "20", "1.5"와 "15"는 글자가 같고 값이 다르다.
    fn signed(&self) -> String {
        self.raw.trim_matches(['.', ',', '?', '!', '…']).to_lowercase()
    }

    fn closes(&self) -> bool {
        self.raw.ends_with(['.', '?', '!'])
    }
}

/// 조사나 말끝만 다른 같은 낱말인지 여부.
fn same(a: &Word, b: &Word) -> bool {
    let (Some(one), Some(two)) = (&a.tok, &b.tok) else { return false };
    let stems = one.value.is_none() && two.value.is_none() && !one.stem().is_empty() && one.stem() == two.stem();
    // 한 글자는 "나"와 "났다"처럼 다른 낱말일 때가 많다.
    let long = |word: &Word| word.letters.chars().count() > 1;
    a.letters == b.letters || long(a) && long(b) && (stems || kin(one, two))
}

fn words(text: &str) -> Vec<Word<'_>> {
    let bodies = text.lines().map(|line| item(line).unwrap_or(line));
    let words = bodies.flat_map(str::split_whitespace).map(|raw| Word {
        raw,
        letters: raw.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect(),
        tok: read(raw).into_iter().next(),
    });
    words.filter(|word| !word.letters.is_empty()).collect()
}

/// 답에 남은 낱말. 같은 낱말이 두 번 있으면 뒤의 것이 남은 것으로 본다. 답에 새 낱말이 있으면 `None`이다.
fn kept(said: &[Word], answer: &[Word]) -> Option<Vec<bool>> {
    let join = |words: &[Word]| words.iter().map(|word| word.letters.as_str()).collect::<String>();
    let mut kept = vec![false; said.len()];
    let (mut end, mut left) = (said.len(), answer.len());
    while left > 0 {
        let (from, to, taken) = (1..=end).rev().find_map(|to| {
            SHAPES.iter().find_map(|&(old, new)| {
                let (from, start) = (to.checked_sub(old)?, left.checked_sub(new)?);
                (join(&said[from..to]) == join(&answer[start..left])).then_some((from, to, new))
            })
        })?;
        kept[from..to].fill(true);
        (end, left) = (from, left - taken);
    }
    Some(kept)
}

/// 뺀 낱말의 덩어리들. 사이에 남은 군말은 건너뛴다.
fn gone(said: &[Word], kept: &[bool]) -> Vec<Vec<usize>> {
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut open = false;
    for at in 0..said.len() {
        if !kept[at] {
            if !open {
                runs.push(Vec::new());
            }
            open = true;
            runs.last_mut().expect("덩어리를 방금 열었다").push(at);
        } else if said[at].means() {
            open = false;
        }
    }
    runs
}

/// 뺀 말이 약이나 돌봄인지 여부. 때마다 하라는 말일 수 있다.
fn cares_for(words: &[Word], kept: &[bool]) -> bool {
    let gone: Vec<Tok> = (0..words.len()).filter(|&at| !kept[at]).filter_map(|at| words[at].tok.clone()).collect();
    cares(&gone)
}

/// 뺀 낱말이 모두 바로 앞에서 한 말의 되풀이인지 여부. "애들이 아직 애들이 안 일어났어"의 뒤의 "애들이"를 빼도 잃는 말이 없다.
///
/// 사이에 "아직", "요즘"처럼 때나 정도를 말한 것만 있어야 한다. "이모가 반찬을 이모가 허리를 다치셨대"의 "반찬을"은 버린 말이라, 뒤의 "이모가"만
/// 빼면 말하지 않은 문장이 된다.
fn repeats(words: &[Word], kept: &[bool]) -> bool {
    let tok = |at: usize| words[at].tok.as_ref();
    let subject = |at: usize| tok(at).is_some_and(|tok| matches!(tok.josa(), "이" | "가" | "은" | "는" | "께서"));
    let when = |tok: &Tok| {
        matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }))
            || tok.is(&ADVERBS)
            || tok.value.is_none() && tok.josa().is_empty() && !tok.is_verb() && !is_item(tok)
    };
    // "우리 애가 요즘 우리 애가"처럼 이어진 이름은 한 덩어리로 찾는다.
    let twin = |run: &[usize]| {
        let left: Vec<usize> = (0..run[0]).filter(|&i| kept[i] && !words[i].is_filler()).collect();
        let near = left.len().saturating_sub(run.len() + NEAR);
        // "그 가게는 그 가게가"에서 "가게가"만 빼면 "그"가 홀로 남는다.
        let before = |at: usize| at.checked_sub(1).map(|i| words[i].letters.as_str());
        let alone = |at: usize| run[0] > 0 && kept[run[0] - 1] && before(run[0]) == before(at);
        left[near..].windows(run.len()).enumerate().any(|(from, other)| {
            let alike = run.iter().zip(other).all(|(&at, &before)| {
                words[at].letters == words[before].letters
                    || subject(at) && subject(before) && same(&words[at], &words[before])
            });
            let between = &left[near + from + run.len()..];
            let closed = other.iter().any(|&i| words[i].closes());
            alike
                && !closed
                && !alone(other[0])
                && between.iter().all(|&i| !words[i].closes() && tok(i).is_some_and(when))
        })
    };
    // "동생이 어제 동생이 만든 빵을 들고 왔어"의 뒤의 "동생이"는 빵을 만든 사람이다.
    let acts = |at: usize| {
        let next: Vec<usize> = (at + 1..words.len()).filter(|&i| kept[i] && !words[i].is_filler()).take(4).collect();
        next.windows(2).take_while(|two| !words[two[0]].closes()).any(|two| {
            let (Some(verb), Some(head)) = (tok(two[0]), tok(two[1])) else { return false };
            let bound = BOUND.iter().any(|word| head.core == *word || head.stem() == *word)
                || head.starts_in(&["것", "거야", "거예", "건데"]);
            !bound && describes(verb) && is_item(head) && !describes(head) && !head.denies()
        })
    };
    let spoken: Vec<Vec<usize>> = gone(words, kept)
        .into_iter()
        .map(|run| run.into_iter().filter(|&at| !words[at].is_filler()).collect::<Vec<_>>())
        .filter(|run| !run.is_empty())
        .collect();
    // 영어는 조사가 없어 구실을 알 수 없다. "Tom told Amy that Amy won"
    let named = |at: usize| {
        let plain = tok(at).is_some_and(|tok| tok.value.is_none() && !tok.is_verb() && !tok.is_surely_verb());
        words[at].means() && plain && !words[at].letters.is_ascii()
    };
    !spoken.is_empty()
        && spoken.iter().all(|run| run.iter().all(|&at| named(at)) && twin(run) && !acts(run[run.len() - 1]))
}

/// 앞에서 말한 것을 "말고"로 다시 불러 바꾼 답이면 그 답과 뺀 말. "당근은 2박스 주세요. 아 2박스 말고 1박스만요."
///
/// 앞의 말에서 그것만 새로 정한 말로 바꾼 글을 만들어, 답이 그 글과 같을 때만 받는다.
pub fn instead(said: &str, answer: &str) -> Option<Unsure> {
    let words = words(said);
    let join = |words: &[Word]| words.iter().map(Word::signed).collect::<String>();
    let target = join(&self::words(answer));
    (2..words.len().saturating_sub(1)).filter(|&at| words[at].is(&["말고"])).find_map(|at| {
        let from = (0..at - 1).rev().find(|&i| words[i].closes()).map_or(0, |i| i + 1);
        let end = (at + 1..words.len()).find(|&i| words[i].closes()).unwrap_or(words.len() - 1) + 1;
        let put = &words[at + 1..end];
        if put.len() > LONGEST || from == 0 || words[from..at - 1].iter().any(|word| !word.is_filler()) {
            return None;
        }
        let new = join(put);
        let new = ["이에요", "이요", "요"].iter().find_map(|tail| new.strip_suffix(tail)).unwrap_or(&new).to_owned();
        // "우유 말고 두유도 사 와"와 "빵 말고 다른 것도 있어요?"는 바꾼 말이 아니다. "튤립으로요"는 "요"를 떼고 읽어야 이름이다.
        let polite = put.last().is_some_and(|word| word.letters.ends_with('요'));
        let last = put.last()?.signed().len().checked_sub(join(put).len() - new.len())?;
        let last = read(&new[new.len() - last..]).into_iter().next()?;
        let named = |tok: &Tok| tok.josa() != "도" && !tok.requests() && (tok.value.is_some() || !tok.is_verb());
        let others = put[..put.len() - 1].iter().all(|word| word.tok.as_ref().is_some_and(named));
        if !others || !named(&last) || !polite && last.josa().is_empty() {
            return None;
        }
        let old = (0..from).rev().find(|&i| words[i].means() && same(&words[i], &words[at - 1]))?;
        let josa = words[old].tok.as_ref().map(|tok| tok.josa().to_owned()).unwrap_or_default();
        let whole = |new: String| join(&words[..old]) + &new + &join(&words[old + 1..from]) + &join(&words[end..]);
        let fits = whole(new.clone()) == target || whole(new + &josa) == target;
        let dropped = words[old].raw.trim_end_matches([',', '.', '?', '!']).to_owned();
        fits.then(|| Unsure { text: answer.trim().to_owned(), dropped })
    })
}

/// 모델이 빼기만 한 답 `answer`를 넣고 알려도 되면 그 답과 뺀 말.
pub fn later(said: &str, answer: &str, lines: bool) -> Option<Unsure> {
    let (said, answer) = (said.trim(), answer.trim());
    if !lines && answer.contains('\n') || super::super::is_long(said) || super::super::is_long(answer) {
        return None;
    }
    // "학교에서 학교 선생님이 전화하셨어"는 앞의 말도 필요하고, "예약을 저녁 예약을 늘려 줘"에서 "저녁"은 빼면 안 된다.
    if drops_owner(said, answer) || drops_detail(said, answer) {
        return None;
    }
    if let Some(told) = instead(said, answer) {
        return Some(told);
    }
    let (words, left) = (words(said), words(answer));
    let kept = kept(&words, &left)?;
    let spelled: String = words.iter().zip(&kept).filter(|(_, kept)| **kept).map(|(word, _)| word.signed()).collect();
    if spelled != left.iter().map(Word::signed).collect::<String>() {
        return None;
    }
    let runs = gone(&words, &kept);
    let ends =
        words.iter().enumerate().rev().take(2).all(|(at, word)| kept[at] || at + 1 < words.len() && !word.means());
    // 여러 곳을 뺀 답은 두 문장의 조각을 이은 글일 때가 많다. "7시에 깨워 줘. 못 일어날 것 같아. 7시 10분에 깨워 줘"의 "못 10분에 깨워 줘"
    // 사이에 남은 군말까지 말한 그대로 적는다.
    let told: Vec<String> = runs
        .iter()
        .filter(|run| run.iter().any(|&at| words[at].means()))
        .map(|run| words[run[0]..=run[run.len() - 1]].iter().map(|word| word.raw).collect::<Vec<_>>().join(" "))
        .map(|run| run.trim_end_matches([',', '.', '?', '!', '…']).to_owned())
        .collect();
    let sound = !told.is_empty()
        && !drops_denial(&words, &kept)
        && !splits_range(said, &kept)
        && (kept.last() == Some(&true) && repeats(&words, &kept) && !cares_for(&words, &kept)
            || ends && told.len() == 1 && runs.iter().all(|run| replaced(&words, &kept, run)));
    let asks = answer.ends_with('?') && !said.contains('?');
    let text = if asks { super::remarked(answer) } else { answer.to_owned() };
    let told = sound.then(|| Unsure { text, dropped: told.join(". ") })?;
    check(said, &read(said), &told.text, Some(&told.dropped)).is_ok().then_some(told)
}

/// "두 개에서 세 개만"처럼 수나 때의 범위에서 앞의 것만 빠졌는지 여부. 고쳐 말한 것이 아니라 하나의 값이다.
fn splits_range(said: &str, kept: &[bool]) -> bool {
    let toks = read(said);
    // 값은 "두 개에서"처럼 여러 낱말이 한 토막이다.
    let ends = toks.iter().scan(0, |end, tok| {
        *end += tok.raw.split_whitespace().filter(|word| word.contains(char::is_alphanumeric)).count();
        Some(*end)
    });
    let ends: Vec<usize> = ends.collect();
    toks.windows(2).zip(&ends).any(|(two, &end)| {
        let opens = two[0].value.is_some() && matches!(two[0].josa(), "에서" | "부터" | "나" | "이나");
        let gone = end.checked_sub(1).and_then(|at| kept.get(at)) == Some(&false);
        opens && two[1].value.is_some() && gone && kept.get(end) == Some(&true)
    })
}

/// 목록에 없는 약을 쓰거나 무엇을 먹이는 일인지 여부. "해열제 먹여", "진통제 드세요", "무좀약 발라"
fn doses(clause: &[Tok]) -> bool {
    // 두 글자인 "어제", "이제", "숙제"와 "예약", "계약"은 약이 아니다.
    let drug = |tok: &Tok| {
        let stem = tok.stem();
        let long = stem.chars().count() > 2;
        tok.value.is_none()
            && (long && stem.ends_with('제')
                || stem.ends_with('약') && !["예약", "계약"].iter().any(|word| stem.ends_with(word)))
    };
    let feeds = |tok: &Tok| tok.starts_in(&["먹여", "먹이"]);
    let uses = |tok: &Tok| tok.starts_in(&["먹", "드세", "드시", "드려", "바르", "발라", "넣", "맞", "놓", "놔"]);
    clause.iter().any(feeds) || clause.iter().any(drug) && clause.iter().any(uses)
}

/// 아니라는 말만 빠졌는지 여부. "안"은 뒤의 말에, "말고"는 앞의 말에 붙는다.
fn drops_denial(words: &[Word], kept: &[bool]) -> bool {
    (0..words.len()).filter(|&at| !kept[at]).any(|at| {
        let word = &words[at];
        let front =
            word.is(&["안", "못", "not", "never"]) || word.letters.ends_with("nt") && word.raw.contains(['\'', '’']);
        front && kept.get(at + 1) == Some(&true) || word.is(&["말고", "빼고"]) && at > 0 && kept[at - 1]
    })
}

/// 늘어놓은 이름이 하나 빠졌는지 여부. "고기 두 근, 고기 양념 사 와"
///
/// "오른쪽, 오른쪽 말고"는 되풀이한 것이다.
fn drops_listed(words: &[Word], body: &[usize], after: &[usize]) -> bool {
    let bare = |at: usize| words[at].tok.as_ref().is_some_and(|tok| tok.josa().is_empty());
    body.last().is_some_and(|&at| {
        words[at].raw.ends_with(',') && bare(at) && !after.iter().any(|&other| same(&words[at], &words[other]))
    })
}

/// 뺀 덩어리 `run`을 뒤에서 다시 말했는지 여부.
fn replaced(words: &[Word], kept: &[bool], run: &[usize]) -> bool {
    let (Some(&from), Some(&to)) = (run.first(), run.last()) else { return true };
    let left = |range: Range<usize>| range.filter(|&at| kept[at] && words[at].means()).collect::<Vec<_>>();
    let (before, after) = (left(0..from), left(to + 1..words.len()));
    let again = |at: usize, among: &[usize]| among.iter().any(|&other| same(&words[at], &words[other]));
    // 거둔 말은 남기고 거둔다는 말만 뺀 답
    let opening = run.iter().find(|&&at| !words[at].is_filler());
    if !before.is_empty() && opening.is_some_and(|&at| words[at].turns() == Some(Cue::Strong)) {
        return false;
    }
    let body: Vec<usize> = run.iter().copied().filter(|&at| words[at].means()).collect();
    if body.is_empty() {
        return true;
    }
    // "집에서 집으로 보내 주세요", "수박은 큰 수박보다 작은 수박이 달아"처럼 조사가 붙은 이름 하나만 빠졌으면 둘 다 필요한 말일 때가 많다. 이것은
    // `spans`의 규칙이 본다.
    let lone = |at: usize| words[at].tok.as_ref().is_some_and(|tok| !tok.josa().is_empty()) && again(at, &after);
    if body.len() == 1 && lone(body[0]) {
        return false;
    }
    // "우리 팀 이름은 별로 하자. 상대 팀 이름은 달로 하자."를 "우리 팀 이름은 달로 하자."로 이으면 한 사람의 것에 다른 사람의 값이 붙는다. 앞 문장의
    // 머리를 남겼으면 뒤의 문장은 처음부터 남아야 한다.
    let ends = |at: usize| {
        let word = &words[at];
        // "거기가 지금 에어컨이 고장이라 1층 안쪽 자리로"
        word.closes()
            || word.letters.ends_with("이라")
            || word
                .tok
                .as_ref()
                .is_some_and(|tok| tok.requests() || tok.promises() || tok.is_verb() || tok.is_surely_verb())
    };
    let headed = before.last().is_some_and(|&at| !words[at].closes());
    let ended = run.iter().rposition(|&at| ends(at));
    if headed && ended.is_some_and(|ended| run[ended + 1..].iter().any(|&at| words[at].means())) {
        return false;
    }
    if drops_listed(words, &body, &after)
        || after.is_empty()
        || body.iter().any(|&at| again(at, &before) && !again(at, &after))
    {
        return false;
    }
    // "이틀에 한 번 하래 사흘에 한 번 하래"에서 "사흘에"를 빼면, "이틀에"의 뒤에 새로 정한 말이 없다.
    let alone = body.iter().copied().rfind(|&at| !again(at, &before) && !again(at, &after));
    if let Some(alone) = alone {
        let end = (alone..words.len()).find(|&at| kept[at] && words[at].closes()).unwrap_or(words.len() - 1);
        let fresh = |at: usize| {
            let mut others = (0..words.len()).filter(|&other| other != at && (!kept[other] || other < alone));
            kept[at]
                && words[at].means()
                && !others.any(|other| words[other].means() && same(&words[at], &words[other]))
        };
        if !(alone + 1..=end).any(fresh) {
            return false;
        }
    }
    // 처음 말한 "거기 말고 저기 앉아"의 "거기 말고"는 거둔 말이 아니라 알려 준 말이다.
    let denied = |at: usize| words[at].is(&["말고"]) && at > 0 && (0..at - 1).any(|before| again(before, &[at - 1]));
    let turned = run.iter().any(|&at| words[at].turns().is_some() || denied(at));
    // 앞의 맺은 말이 답에 남아 있으면 가운데만 뺀 것은 곁들인 말이다. "사진 달라고 해 줘, 거기 5시면 닫더라. 기록 달라고 해 줘"
    let last = (0..from).rev().find(|&at| !words[at].is_filler());
    let ended = last.is_some_and(|at| {
        let word = &words[at];
        let asks = word.tok.as_ref().is_some_and(|tok| tok.requests() || tok.promises());
        kept[at] && (word.closes() || asks)
    });
    // "혹시 들었어? 수진이가 회사를 수진이가 쌍둥이래."의 "수진이가 회사를"은 꺼냈다 버린 말이다.
    let told =
        body.last().and_then(|&at| words[at].tok.as_ref()).is_some_and(|tok| tok.is_verb() || tok.is_surely_verb());
    if ended && told && !turned {
        return false;
    }
    // "김밥은 쌌어. 날이 덥네. 김밥은 아이스박스에 넣어 줘."의 앞말은 이미 한 일이라 다시 정할 수 없다.
    // "여분 앞치마는 서랍에 뒀어요. 여분 앞치마는 사물함에 뒀어요."처럼 머리와 끝말이 같으면 지난 일이라도 고쳐 말한 것이다.
    let close = run.iter().copied().find(|&at| words[at].closes());
    let did = close.and_then(|at| words[at].tok.as_ref()).is_some_and(Tok::past);
    let last = (to + 1..words.len()).find(|&at| words[at].closes()).unwrap_or(words.len() - 1);
    let framed = headed || after.first().is_some_and(|&at| words[at].letters == words[body[0]].letters);
    let same_end = close.is_some_and(|at| words[at].letters == words[last].letters);
    if did && !turned && !(framed && same_end) {
        return false;
    }
    // 약과 돌봄은 한 번이라도 빠지면 해롭다. 거둔다고 하지 않았으면 때마다 하라는 말로 본다.
    let clear = run.iter().any(|&at| words[at].turns() == Some(Cue::Strong));
    let clause: Vec<Tok> = run.iter().filter_map(|&at| words[at].tok.clone()).collect();
    if !clear && (cares(&clause) || doses(&clause)) {
        return false;
    }
    // 앞에 맺은 말이 남아 있으면 곁들인 말만 뺀 것이고, 첫머리부터 뺐으면 정한 것을 바꾼 것이다.
    let opens =
        before.len() < HEAD && !before.iter().any(|&at| words[at].closes()) && run.iter().any(|&at| words[at].closes());
    turned || opens || body.iter().any(|&at| again(at, &after))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 모두 실제 모델의 답이다.
    #[test]
    fn a_start_thrown_away_is_told() {
        for (said, answer, dropped) in [
            ("혹시 들었어? 수진이가 회사를 수진이가 쌍둥이래.", "혹시 들었어? 수진이가 쌍둥이래.", "수진이가 회사를"),
            (
                "세탁기가 자꾸 세탁기에서 물이 새는데 언제 오실 수 있나요?",
                "세탁기에서 물이 새는데 언제 오실 수 있나요?",
                "세탁기가 자꾸",
            ),
            ("내가 지금 신호가... 그냥 너네 먼저 들어가 있어.", "그냥 너네 먼저 들어가 있어.", "내가 지금 신호가"),
            (
                "그 파일을 제가 메일로. 공유 폴더에 올려뒀으니까 확인해 주세요.",
                "그 파일을 제가 공유 폴더에 올려뒀으니까 확인해 주세요.",
                "메일로",
            ),
            (
                "My appointment is at 2. No, sorry, 3:30 with Dr. Whitlow.",
                "My appointment is at 3:30 with Dr. Whitlow.",
                "2. No, sorry",
            ),
        ] {
            let told = later(said, answer, true).unwrap_or_else(|| panic!("{said}"));
            assert_eq!((told.text.as_str(), told.dropped.as_str()), (answer, dropped));
        }
    }

    #[test]
    fn a_word_said_twice_nearby_may_go() {
        // 모두 실제 모델의 답이다.
        for (said, answer, dropped) in [
            ("애들이 아직 애들이 안 일어났어.", "애들이 아직 안 일어났어.", "애들이"),
            ("우리 애가 요즘 우리 애가 밥을 잘 안 먹어요.", "우리 애가 요즘 밥을 잘 안 먹어요.", "우리 애가"),
            ("그 가방은, 그 가방이 어제 산 거야.", "그 가방은 어제 산 거야.", "그 가방이"),
            ("노래 제목은 제목이 뭐였지?", "노래 제목은 뭐였지?", "제목이"),
            ("소설 주인공은, 주인공이 시계 수리공이면 어떨까?", "소설 주인공은 시계 수리공이면 어떨까?", "주인공이"),
            ("혹시 내일 혹시 시간 되시면 같이 점심 드실래요?", "혹시 내일 시간 되시면 같이 점심 드실래요?", "혹시"),
        ] {
            let told = later(said, answer, true).unwrap_or_else(|| panic!("{said}"));
            assert_eq!((told.text.as_str(), told.dropped.as_str()), (answer, dropped));
        }
        // 빼면 말하지 않은 문장이 되거나, 무엇의 것인지가 사라진다. 처음 넷은 실제 모델의 답이다.
        for (said, answer) in [
            ("이모가 반찬을 이모가 허리를 다치셨대.", "이모가 반찬을 허리를 다치셨대."),
            ("과장님이 거래처랑 과장님이 오늘 휴가세요.", "과장님이 거래처랑 오늘 휴가세요."),
            ("동생이 어제 동생이 만든 빵을 들고 왔어.", "동생이 어제 만든 빵을 들고 왔어."),
            ("아이가 아이 신발을 혼자 신었어요.", "아이가 신발을 혼자 신었어요."),
            ("사과 두 개 사과 주스 하나 사 와.", "사과 두 개 주스 하나 사 와."),
            ("그 가게는 그 가게가 일찍 닫는대.", "그 가게는 그 일찍 닫는대."),
            ("요즘 형이 요즘 형이 바쁘대.", "요즘 형이 요즘 바쁘대."),
            ("Tom told Amy that Amy won.", "Tom told Amy that won."),
            ("엄마 생일 선물 아빠 생일 선물 사야 돼.", "엄마 생일 선물 아빠 사야 돼."),
            ("큰 방 불 끄고 작은 방 불 켜 줘.", "큰 방 불 끄고 작은 켜 줘."),
            ("민지 엄마랑 수지 엄마가 같이 온대.", "민지 수지 엄마가 같이 온대."),
            ("사과 두 개 배 두 개 사 와.", "사과 두 개 배 사 와."),
            ("작은 컵은 위에 큰 컵은 아래에 놔.", "작은 컵은 위에 큰 아래에 놔."),
            ("수박은 큰 수박보다 작은 수박이 더 달더라.", "수박은 큰 작은 수박이 더 달더라."),
            ("아침에 약 저녁에 약 꼭 챙겨 드려.", "아침에 약 저녁에 꼭 챙겨 드려."),
        ] {
            assert_eq!(later(said, answer, true), None, "{said}");
        }
    }

    /// 셋 다 실제 모델의 답이다.
    #[test]
    fn what_is_called_back_with_instead_is_changed() {
        for (said, answer, dropped) in [
            ("당근은 2박스 주세요. 아 2박스 말고 1박스만요.", "당근은 1박스만 주세요.", "2박스"),
            ("꽃은 장미로 해 주세요. 장미 말고 튤립으로요.", "꽃은 튤립으로 해 주세요.", "장미로"),
            ("택배는 경비실에 맡겨 주세요. 경비실 말고 문 앞에요.", "택배는 문 앞에 맡겨 주세요.", "경비실에"),
        ] {
            let told = later(said, answer, true).unwrap_or_else(|| panic!("{said}"));
            assert_eq!((told.text.as_str(), told.dropped.as_str()), (answer, dropped));
        }
        for (said, answer) in [
            ("빵 하나 주세요. 빵 말고 다른 것도 있어요?", "다른 것 하나 주세요."),
            ("거실 청소해 줘. 거실 말고 안방도 해 줘.", "안방 청소해 줘."),
            ("당근은 2박스 주세요. 아 2박스 말고 1박스만요.", "당근은 2박스만 주세요."),
            ("당근은 2박스 주세요. 아 3박스 말고 1박스만요.", "당근은 1박스만 주세요."),
            ("할인은 10%로 해 줘. 10% 말고 20%요.", "할인은 20로 해 줘."),
            ("꽃은 장미로 해 줘. 장미 말고 튤립이 요.", "꽃은 튤립으로 해 줘."),
        ] {
            assert_eq!(later(said, answer, true), None, "{said}");
        }
    }

    /// 문장을 맺고 다시 말한 것도 뒤의 것이 남았으면 넣고 알린다. 모두 실제 모델의 답이다.
    #[test]
    fn what_was_decided_last_is_told() {
        for (said, answer, dropped) in [
            (
                "카드로 결제할게요. 한도가 넘었대요. 계좌 이체로 할게요.",
                "계좌 이체로 할게요.",
                "카드로 결제할게요. 한도가 넘었대요",
            ),
            ("마감은 20일입니다. 마감은 22일입니다.", "마감은 22일입니다.", "마감은 20일입니다"),
            (
                "체험학습은 6월 3일부터 5일까지 쓰겠습니다. 비행기표가 없네요. 체험학습은 6월 10일부터 12일까지 쓰겠습니다.",
                "체험학습은 6월 10일부터 12일까지 쓰겠습니다.",
                "체험학습은 6월 3일부터 5일까지 쓰겠습니다. 비행기표가 없네요",
            ),
            (
                "돌잔치는 2층 방으로 잡아 놓을게요. 거기가 지금 에어컨이 고장이라 1층 안쪽 자리로 잡아 놓을게요.",
                "돌잔치는 1층 안쪽 자리로 잡아 놓을게요.",
                "2층 방으로 잡아 놓을게요. 거기가 지금 에어컨이 고장이라",
            ),
            (
                "여분 앞치마는 서랍에 뒀어요. 여분 앞치마는 사물함에 뒀어요.",
                "여분 앞치마는 사물함에 뒀어요.",
                "여분 앞치마는 서랍에 뒀어요",
            ),
            ("2층 회의실로 오세요. 5층 회의실로 오세요.", "5층 회의실로 오세요.", "2층 회의실로 오세요"),
            // 약이 아니다.
            ("3시로 예약 넣어 줘. 4시로 예약 넣어 줘.", "4시로 예약 넣어 줘.", "3시로 예약 넣어 줘"),
            ("알람 7시로 맞춰줘. 6시 40분으로 맞춰줘.", "알람 6시 40분으로 맞춰줘.", "7시로 맞춰줘"),
            ("Call me at nine. Call me at ten.", "Call me at ten.", "Call me at nine"),
        ] {
            let told = later(said, answer, true).unwrap_or_else(|| panic!("{said}"));
            assert_eq!((told.text.as_str(), told.dropped.as_str()), (answer, dropped));
        }
    }

    #[test]
    fn what_is_needed_twice_is_not_dropped() {
        for (said, answer) in [
            // 약과 돌봄은 때마다 하라는 말이다.
            ("Take the pill at eight. It's two pills at eight. Take the pill at noon.", "Take the pill at noon."),
            ("아침에 약 먹어. 아침에는 두 알이야. 저녁에 약 먹어.", "아침에는 두 알이야. 저녁에 약 먹어."),
            (
                "아침에 해열제 먹여. 아침에는 열이 더 나네. 저녁에 해열제 먹여.",
                "아침에는 열이 더 나네. 저녁에 해열제 먹여.",
            ),
            ("8시에 진통제 드세요. 8시에는 두 알이에요. 1시에 진통제 드세요.", "1시에 진통제 드세요."),
            ("아침에 무좀약 발라. 아침에는 얇게 발라. 저녁에 무좀약 발라.", "저녁에 무좀약 발라."),
            ("고기 두 근, 고기 양념 사 와.", "고기 양념 사 와."),
            ("학교에서 학교 선생님이 전화하셨어", "학교 선생님이 전화하셨어."),
            // 화제가 같은 두 가지 말이다. 모두 실제 모델의 답이다.
            ("음식은 배달시킬게. 음식은 7시쯤 와.", "음식은 7시쯤 와."),
            ("김밥은 쌌어. 날이 덥네. 김밥은 아이스박스에 넣어 줘.", "김밥은 아이스박스에 넣어 줘."),
            ("물은 끓였어. 물은 식혀서 병에 담아 줘.", "물은 식혀서 병에 담아 줘."),
            ("아이는 자고 있어. 아이는 7시에 깨워 줘.", "아이는 7시에 깨워 줘."),
            ("아침에는 빵을 먹었어. 저녁에는 밥을 먹었어.", "저녁에는 밥을 먹었어."),
            ("순자 이모가 순자 이모네 경운기 써도 된대.", "순자 이모가 경운기 써도 된대."),
            ("집에서 집으로 바로 보내 주세요.", "집으로 바로 보내 주세요."),
            ("수박은 큰 수박보다 작은 수박이 더 달더라.", "큰 수박보다 작은 수박이 더 달더라."),
            ("예약을 저녁 예약을 두 명 더 늘려 주세요", "예약을 두 명 더 늘려 주세요."),
            ("거기 말고 저기 앉아.", "저기 앉아."),
            // 범위는 하나의 값이다. 실제 모델의 답이다.
            ("사과 두 개에서 세 개만 사와.", "사과 세 개만 사와."),
            ("맥주 두 병에서 세 병, 과자 한 두 봉지사와.", "맥주 세 병, 과자 한 두 봉지사와."),
            ("사과 두 개나 세 개만 사 와.", "사과 세 개만 사 와."),
            // 두 문장의 조각을 이었다. 첫째와 둘째는 실제 모델의 답이다.
            ("우리 팀 이름은 별로 하자. 상대 팀 이름은 달로 하자.", "우리 팀 이름은 달로 하자."),
            ("박 팀장님께 아 박 팀장님 출장 가셨죠 이 팀장님께 보내 주세요", "박 팀장님께 보내 주세요."),
            ("7시에 깨워 줘. 못 일어날 것 같아. 7시 10분에 깨워 줘.", "못 10분에 깨워 줘."),
            (
                "Order the large pizza. There's only two of us. Order the medium pizza.",
                "There's only two medium pizza.",
            ),
            ("회의는 두 시부터 네 시까지 회의실에서 해.", "회의는 네 시까지 회의실에서 해."),
            // 앞의 부탁이 남았으면 가운데의 말은 곁들인 것이다. 실제 모델의 답이다.
            (
                "정형외과에 엑스레이 사진 달라고 해 줘, 거기 원무과가 5시면 닫더라. 한의원에 침 맞은 기록 달라고 해 줘",
                "정형외과에 엑스레이 사진 달라고 해 줘. 한의원에 침 맞은 기록 달라고 해 줘.",
            ),
        ] {
            assert_eq!(later(said, answer, true), None, "{said}");
        }
    }

    #[test]
    fn an_answer_that_keeps_the_first_or_loses_more_is_not_taken() {
        for (said, answer) in [
            // 뒤의 것을 버렸다.
            ("답장은 내일 보내. 답장은 지금 보내.", "답장은 내일 보내."),
            ("팀장님께 보고드려. 부장님께 보고드려.", "팀장님께 보고드려."),
            ("소독은 이틀에 한 번 하래 사흘에 한 번 하래", "소독은 이틀에 한 번 하래"),
            // 곁들인 말만 뺐다.
            ("밤에 옆 사람 귀마개 챙겨", "밤에 귀마개 챙겨"),
            // 거둔다는 말이나 아니라는 말만 뺐다.
            ("파란색 취소 회색으로 해 줘", "파란색 회색으로 해 줘"),
            ("고수 말고 파 넣어 줘", "고수 파 넣어 줘"),
            // 값이 달라졌거나 새 낱말이 있다.
            ("할인은 이번 할인은 20%로 하자.", "할인은 20로 하자."),
            ("내가 지금 신호가... 너네 먼저 가.", "너희 먼저 가."),
        ] {
            assert_eq!(later(said, answer, true), None, "{said}");
        }
    }
}
