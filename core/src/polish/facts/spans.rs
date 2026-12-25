//! 낱말을 빼기만 한 답에서, 까닭 없이 빠진 말만 제자리에 되살린다.
//!
//! [`restore`](super::restore)는 문장이나 줄을 통째로 되돌리므로, 한 문장으로 길게 말하면 한 군데만 걸려도 나머지 고침이 모두 사라진다.
//! 말한 낱말이 말한 차례대로 남으므로 지어낸 말은 생기지 않는다.

use std::{collections::HashSet, ops::Range};

use super::{
    align::{At, faults, view},
    spare::{describes, is_filler},
    tok::read,
};

/// 되풀이한 말은 어느 것을 뺐는지에 따라 여러 가지로 맞는다. 그 가운데 볼 수.
const MOST: usize = 6;

/// 고름을 찾으며 볼 수와, 고름들을 모두 합쳐 말한 글과 견줄 수. 넘으면 되살리지 않는다. 언어 모델의 스레드가 여기에서 멈추지 않아야 한다.
const STEPS: usize = 20_000;
const CHECKS: usize = 20;

/// 대답하는 말.
const REPLIES: [&str; 5] = ["네", "예", "응", "yes", "yeah"];

/// 말한 낱말 하나.
struct Word<'a> {
    raw: &'a str,
    letters: String,
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// 까닭 없이 빠진 말을 되살린 답. 답이 낱말을 빼기만 한 것이 아니거나, 뺄 수 있는 말이 하나도 없으면 `None`이다.
pub fn revive(said: &str, answer: &str) -> Option<String> {
    if said.lines().count() != 1 || answer.lines().count() != 1 || super::tok::item(answer).is_some() {
        return None;
    }
    let words: Vec<Word> = said.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    if words.iter().any(|word| word.letters.is_empty()) {
        return None;
    }
    let target = letters(answer);
    let found = subsets(&words, &target);
    let mut checks = CHECKS;
    let mut best: Option<(usize, String)> = None;
    for kept in found {
        let Some((gone, text)) = settle(&words, &kept, answer, &mut checks) else { continue };
        if best.as_ref().is_none_or(|(most, _)| gone > *most) {
            best = Some((gone, text));
        }
    }
    best.map(|(_, text)| text)
}

/// 받아들인 답에서 빠진 대답, "지금", 힘주어 되풀이한 말을 되살린 글. 그런 말이 없으면 `None`이다.
pub fn hold(said: &str, answer: &str) -> Option<String> {
    #[rustfmt::skip]
    const STRESS: [&str; 16] = [
        "정말", "진짜", "너무", "아주", "매우", "완전", "훨씬", "많이", "빨리", "꼭", "절대", "제발", "really", "very", "much", "please",
    ];

    if said.lines().count() != 1 || answer.lines().count() != 1 || super::tok::item(answer).is_some() {
        return None;
    }
    let words: Vec<Word> = said.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    let word = |at: usize| words[at].letters.as_str();
    let twin = |at: usize| at + 1 < words.len() && word(at) == word(at + 1);
    let stressed = (0..words.len()).any(|at| STRESS.contains(&word(at)) && twin(at));
    if !stressed && !words.iter().any(|word| word.letters == "지금" || REPLIES.contains(&word.letters.as_str()))
        || words.iter().any(|word| word.letters.is_empty())
    {
        return None;
    }
    let found = subsets(&words, &letters(answer));
    let held = |kept: &[bool]| {
        let begins = |at: usize| {
            let before = (0..at).rev().find(|&at| !read(words[at].raw).iter().all(is_filler));
            before.is_none_or(|at| words[at].raw.ends_with(['.', '?', '!']))
        };
        let lost = |at: usize| {
            let again = (0..words.len()).any(|other| kept[other] && word(other) == word(at));
            let stressed = STRESS.contains(&word(at)) && (twin(at) || at > 0 && twin(at - 1));
            stressed || !again && (word(at) == "지금" || REPLIES.contains(&word(at)) && begins(at))
        };
        (0..words.len()).filter(|&at| !kept[at] && lost(at)).collect::<Vec<_>>()
    };
    let (kept, held) = found.iter().map(|kept| (kept, held(kept))).min_by_key(|(_, held)| held.len())?;
    if held.is_empty() {
        return None;
    }
    let out: Vec<bool> = (0..words.len()).map(|at| !kept[at] && !held.contains(&at)).collect();
    let text = write(&words, kept, &out, answer)?;
    faults(&view(&read(said), &read(&text))).is_empty().then_some(text)
}

/// 남긴 낱말을 이으면 답이 되는 고름을 찾는다.
struct Subsets<'a> {
    words: &'a [Word<'a>],
    kept: Vec<bool>,
    found: Vec<Vec<bool>>,
    /// 답이 되지 않는 것을 확인한 (낱말의 자리, 남은 글자의 길이). 다시 보지 않아야 "네 네 네 …"처럼 되풀이한 글에서 모든 조합을 보지 않는다.
    dead: HashSet<(usize, usize)>,
    /// 더 볼 수 있는 수.
    left: usize,
}

/// 답 `target`이 되는 고름들. 되풀이한 말은 뒤의 것이 남은 것부터 본다. 볼 것이 너무 많으면 비어 있다.
fn subsets(words: &[Word], target: &str) -> Vec<Vec<bool>> {
    let kept = vec![false; words.len()];
    let mut subsets = Subsets { words, kept, found: Vec::new(), dead: HashSet::new(), left: STEPS };
    subsets.look(target, 0);
    if subsets.left == 0 { Vec::new() } else { subsets.found }
}

impl Subsets<'_> {
    fn look(&mut self, rest: &str, at: usize) {
        if self.found.len() >= MOST || self.left == 0 || self.dead.contains(&(at, rest.len())) {
            return;
        }
        self.left -= 1;
        if at == self.words.len() {
            if rest.is_empty() {
                self.found.push(self.kept.clone());
            }
            return;
        }
        let before = self.found.len();
        let word = self.words[at].letters.as_str();
        let again = self.words[at + 1..].iter().any(|word| rest.starts_with(word.letters.as_str()));
        if again || rest.is_empty() || !rest.starts_with(word) {
            self.look(rest, at + 1);
        }
        if let Some(rest) = rest.strip_prefix(word) {
            self.kept[at] = true;
            self.look(rest, at + 1);
            self.kept[at] = false;
        }
        if self.found.len() == before {
            self.dead.insert((at, rest.len()));
        }
    }
}

/// 묶음을 빼는 방법. `excused`이면 되풀이로 보고 뺀다.
struct Way {
    part: Range<usize>,
    excused: bool,
}

/// 묶음을 뺄 방법들. "저기 저기요"에서 고쳐 말하기 시작한 "저기"만 빼는 것도 본다. 그 밖에는 묶음을 쪼개지 않는다. "아파 가지고"에서 "가지고"만
/// 남으면 말이 되지 않는다.
fn ways(words: &[Word], kept: &[bool], run: &Range<usize>) -> Vec<Way> {
    let whole = Some(run.clone()).filter(|run| !loses(words, kept, run));
    let parts = [whole, restarts(words, run)].into_iter().flatten().filter(|part| stays_inside(words, part));
    let ways = parts.flat_map(|part| {
        let again = repeats(words, kept, &part).then(|| Way { part: part.clone(), excused: true });
        [Some(Way { part, excused: false }), again].into_iter().flatten()
    });
    ways.collect()
}

/// 빼도 되는 묶음만 뺀 글과, 뺀 낱말의 수.
fn settle(words: &[Word], kept: &[bool], answer: &str, checks: &mut usize) -> Option<(usize, String)> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for at in (0..words.len()).filter(|&at| !kept[at]) {
        match runs.last_mut() {
            Some(run) if run.end == at => run.end += 1,
            _ => runs.push(at..at + 1),
        }
    }
    // 고쳐 말한다는 신호를 따른 답은 어디까지 거둔 것인지 따로 본다.
    #[rustfmt::skip]
    const TURNS: [&str; 22] = [
        "아니", "아니다", "아니야", "아냐", "아니요", "아뇨", "취소", "정정", "잠깐만", "잠깐만요", "잠시만요", "말고", "됐다", "됐어", "하다가", "no", "nope", "wait", "sorry", "actually", "scratch", "instead",
    ];
    if runs.iter().flat_map(Range::clone).any(|at| TURNS.contains(&words[at].letters.as_str())) {
        return None;
    }
    // 묶음마다 뺄 방법을 큰 것부터 하나씩 시험한다. 마지막은 모두 되살리는 것이다.
    let ways: Vec<Vec<Way>> = runs.iter().map(|run| ways(words, kept, run)).collect();
    let mut tried = vec![0; runs.len()];
    loop {
        *checks = checks.checked_sub(1)?;
        let mut out = vec![false; words.len()];
        let mut excused = vec![false; words.len()];
        for (ways, tried) in ways.iter().zip(&tried) {
            if let Some(way) = ways.get(*tried) {
                out[way.part.clone()].fill(true);
                excused[way.part.clone()].fill(way.excused);
            }
        }
        let text = write(words, kept, &out, answer)?;
        // 되풀이로 본 낱말은 말하지 않은 것으로 두고 견준다.
        let left: Vec<usize> = (0..words.len()).filter(|&at| !(out[at] && excused[at])).collect();
        let said = read(&left.iter().map(|&at| words[at].raw).collect::<Vec<_>>().join(" "));
        let new = read(&text);
        let faults = faults(&view(&said, &new));
        if faults.is_empty() {
            let gone = out.iter().filter(|out| **out).count();
            return (gone > 0).then_some((gone, text));
        }
        // 값은 여러 낱말이 한 토막이고 "2~3개"는 한 낱말이 두 토막이라, 글자의 자리로 맞춘다.
        let ends = |lens: Vec<usize>| -> Vec<usize> {
            let sums = lens.into_iter().scan(0, |sum, len| {
                *sum += len;
                Some(*sum)
            });
            sums.collect()
        };
        let toks = ends(said.iter().map(|tok| letters(&tok.raw).len()).collect());
        let spoken = ends(left.iter().map(|&at| words[at].letters.len()).collect());
        let start = |ends: &[usize], at: usize| at.checked_sub(1).map_or(0, |at| ends[at]);
        let hit = |run: &Range<usize>, way: Option<&Way>| {
            faults.iter().any(|(at, _)| {
                let At::Old(at) = *at else { return false };
                let inside = |i: &usize| start(&spoken, *i) < toks[at] && start(&toks, at) < spoken[*i];
                way.is_some() && (0..left.len()).filter(inside).any(|i| run.contains(&left[i]))
            })
        };
        let mut moved = false;
        for (at, run) in runs.iter().enumerate() {
            if hit(run, ways[at].get(tried[at])) {
                (tried[at], moved) = (tried[at] + 1, true);
            }
        }
        // 어느 묶음 때문인지 모르면 뒤의 것부터 되살린다.
        if !moved {
            let last = (0..runs.len()).rev().find(|&at| tried[at] < ways[at].len())?;
            tried[last] += 1;
        }
    }
}

/// 빼도 두 문장이 붙지 않는지 여부. "Feed the cat. The cat eats at six."에서 "the cat."을 빼면 "Feed The cat eats"가 된다.
fn stays_inside(words: &[Word], part: &Range<usize>) -> bool {
    let closes = |at: usize| words[at].raw.ends_with(['.', '?', '!']);
    part.end == words.len()
        || !part.clone().any(closes)
        || closes(part.end - 1) && (part.start == 0 || closes(part.start - 1))
}

/// 묶음의 처음에서 말하다 만 낱말. "저기 저기요", "그러면은 그러면"
fn restarts(words: &[Word], run: &Range<usize>) -> Option<Range<usize>> {
    let (first, next) = (&words[run.start].letters, &words.get(run.start + 1).filter(|_| run.len() > 1)?.letters);
    let topic = first.strip_suffix(['은', '는']).is_some_and(|stem| stem == next);
    (next.starts_with(first.as_str()) || topic).then_some(run.start..run.start + 1)
}

/// 군말로 보여도 뺄 수 없는 말이 묶음에 있는지 여부. 누가 하는 일인지, 부르거나 대답한 것인지를 알려 주는 말이다.
fn loses(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    #[rustfmt::skip]
    const HELD: [&str; 38] = [
        "나", "내가", "나는", "난", "나도", "제가", "저는", "전", "저도", "너", "네가", "니가", "너는", "넌", "너도", "우리", "우리가", "우리는", "지금", "야", "저기요", "여기요", "네", "예", "응", "어이", "오케이", "오케", "콜", "그래", "알겠어", "알겠습니다", "ok", "okay", "yes", "yeah", "hey", "please",
    ];
    // "타시는 게 빠르겠어요"의 "게"나 "해 주세요"의 "해"만 빠지면 말이 되지 않는다.
    const BOUND: [&str; 14] =
        ["게", "거", "것", "건", "수", "데", "때", "줄", "가지고", "갖고", "해", "하고", "돼", "씨"];
    if run.len() == 1 && BOUND.contains(&words[run.start].letters.as_str()) {
        return true;
    }
    run.clone().any(|at| {
        let word = words[at].letters.as_str();
        HELD.contains(&word) && !(0..words.len()).any(|other| kept[other] && words[other].letters == word)
    })
}

/// 묶음이 앞뒤에 남은 말을 되풀이했거나, 할 말을 찾으며 한 말인지 여부.
fn repeats(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    let word = |at: usize| words[at].letters.as_str();
    let filler = |at: usize| {
        read(words[at].raw).iter().all(is_filler) || ["이렇게", "그렇게", "이런", "그런"].contains(&word(at))
    };
    let said: Vec<usize> = run.clone().filter(|&at| !filler(at)).collect();
    let spoken: Vec<&str> = said.iter().map(|&at| word(at)).collect();
    let before = (0..run.start).rev().find(|&at| kept[at]);
    let after = (run.end..words.len()).find(|&at| kept[at]);
    // "그 뭐라 그래야 되지 좀"처럼 군말 사이에서 한 말만 본다. "뭐라 그래야 되지 물어봐 줘"는 물어볼 것이다.
    let hedged = said.len() < run.len() && !after.is_some_and(|at| word(at).starts_with(['않', '말', '못']));
    let asks = hedged
        && spoken.first().is_some_and(|first| ["뭐라", "뭐라고", "뭐라고해야"].contains(first))
        && spoken[1..].iter().all(|word| {
            ["그래야", "해야", "하지", "그러지", "하나", "되지", "되나", "돼", "할까", "하더라", "그러더라"]
                .contains(word)
        });
    // "그거 말이야 그거"는 뒤에서 "그거"를 다시 말했을 때만 군말이다.
    let calls = spoken.contains(&"말이야")
        && spoken.iter().all(|word| ["그거", "이거", "말이야"].contains(word))
        && (run.end..words.len()).any(|at| kept[at] && ["그거", "이거"].contains(&word(at)));
    // "Yes yes I will be there yes"의 끝의 대답
    let replies = !spoken.is_empty()
        && spoken.iter().all(|word| REPLIES.contains(word))
        && spoken.iter().all(|word| (0..run.start).any(|at| kept[at] && words[at].letters == *word));
    // "어려울 것 같아서 그래서 말인데"
    let so =
        matches!(spoken[..], ["그래서", "말인데" | "말인데요"]) && before.is_some_and(|at| word(at).ends_with('서'));
    // "아파서 그 아파 가지고"
    let same = match spoken[..] {
        [stem, "가지고" | "갖고"] => before.is_some_and(|at| word(at).strip_suffix('서') == Some(stem)),
        _ => false,
    };
    // "what I'm trying to say is"
    let opens = ["basically", "what im trying to say is", "basically what im trying to say is"]
        .contains(&spoken.join(" ").as_str())
        && before.is_none();
    asks || replies || calls || so || same || opens || echoes(words, kept, &said, after)
}

/// 짧은 말을 사이에 두고 같은 낱말을 되풀이했는지 여부. "서버가 지금 서버가 내려가 있거든", "하얗게 이렇게 하얗게"
fn echoes(words: &[Word], kept: &[bool], said: &[usize], after: Option<usize>) -> bool {
    const BETWEEN: [&str; 8] = ["지금", "이제", "아까", "좀", "막", "이렇게", "그렇게", "계속"];
    const NOUNS: [&str; 6] = ["가게", "무게", "집게", "지게", "성게", "멍게"];
    let [at] = said[..] else { return false };
    let word = words[at].letters.as_str();
    let toks = read(words[at].raw);
    let [tok] = &toks[..] else { return false };
    let marked = !tok.josa().is_empty() || word.ends_with('게') && !NOUNS.contains(&word);
    let twin = |other: &usize| kept[*other] && words[*other].letters == word;
    let light = |at: usize| BETWEEN.contains(&words[at].letters.as_str()) || read(words[at].raw).iter().all(is_filler);
    let near = |other: usize| {
        let between = if other < at { other + 1..at } else { at + 1..other };
        between.len() < 3 && between.clone().all(light)
    };
    let found = (at.saturating_sub(3)..words.len().min(at + 4)).filter(twin).any(near);
    // "형이 지금 형이 산 차를 타"의 뒤의 "형이"는 차를 산 사람이다. 앞의 것을 뺐을 때도 뒤의 것의 다음 말을 본다.
    let later = (at..words.len().min(at + 4)).rev().find(|&other| other == at || twin(&other)).unwrap_or(at);
    let modifies = |at: usize| read(words[at].raw).iter().all(describes);
    let after = after.into_iter().chain((later + 1 < words.len()).then_some(later + 1));
    marked && tok.value.is_none() && found && !after.into_iter().any(modifies)
}

/// 답에 되살린 낱말을 끼운 글. 부호와 띄어쓰기는 답의 것이다. `out`은 빼는 낱말이다.
fn write(words: &[Word], kept: &[bool], out: &[bool], answer: &str) -> Option<String> {
    let closing = answer.trim_end_matches(['.', '?', '!']).len();
    let mut text = String::new();
    let mut from = 0;
    let mut revived = false;
    for at in 0..words.len() {
        if !kept[at] {
            if out[at] {
                continue;
            }
            if !text.is_empty() && !text.ends_with(' ') {
                text.push(' ');
            }
            text += words[at].raw;
            text.push(' ');
            revived = true;
            continue;
        }
        // 이 낱말의 글자가 끝나는 곳까지 답에서 옮긴다. 뒤의 부호와 공백은 이 낱말에 붙인다.
        let mut left = words[at].letters.chars().count();
        let mut end = from;
        for (i, c) in answer[from..].char_indices() {
            let count = if c.is_alphanumeric() { c.to_lowercase().count() } else { 0 };
            if left == 0 && count > 0 {
                break;
            }
            left = left.checked_sub(count)?;
            end = from + i + c.len_utf8();
        }
        let (mut piece, mut stop) = (&answer[from..end], "");
        // 끝의 부호는 되살린 말 뒤에 둔다.
        if end > closing && (at + 1..words.len()).any(|later| !kept[later] && !out[later]) {
            piece = &answer[from..closing];
            stop = &words[at].raw[words[at].raw.trim_end_matches(['.', '?', '!']).len()..];
        }
        // 문장의 처음이어서 대문자로 적은 말 앞에 되살린 말이 있으면 말한 글을 따른다.
        let first = words[at].raw.chars().next().filter(|c| c.is_ascii_lowercase());
        let capital = piece.chars().next().filter(char::is_ascii_uppercase);
        if let (true, Some(small), Some(_)) = (revived, first, capital) {
            text.push(small);
            text += &piece[1..];
        } else {
            text += piece;
        }
        text += stop;
        revived = false;
        from = end;
    }
    let mut text = text.trim_end().to_owned();
    let first = text.chars().next().filter(char::is_ascii_lowercase);
    if let Some(first) = first.filter(|_| answer.starts_with(|c: char| c.is_ascii_uppercase())) {
        text.replace_range(..1, &first.to_ascii_uppercase().to_string());
    }
    if closing < answer.len() && !text.ends_with(['.', '?', '!']) {
        text += &answer[closing..];
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Word, letters, subsets};
    use crate::polish::{accept, unsure};

    fn word(raw: &str) -> Word<'_> {
        Word { raw, letters: letters(raw) }
    }

    /// (말한 글, 모델의 답, 넣을 글)
    fn wrong(cases: &[(&str, &str, &str)]) -> Vec<String> {
        let taken = |said: &str, answer: &str| accept(said, answer, true).unwrap_or_else(|_| said.to_owned());
        let texts = cases.iter().map(|(said, answer, want)| (taken(said, answer), want));
        texts.filter(|(text, want)| text != *want).map(|(text, want)| format!("{text}\n  {want}")).collect()
    }

    /// 앱은 panic이 나면 꺼진다.
    #[test]
    fn values_with_marks_do_not_stop_the_app() {
        for (said, answer) in [
            (
                "이번 배포는 전체 사용자 20%로 시작하죠. 연휴 전이라 좀 불안한데, 5%로 시작하죠.",
                "이번 배포는 5%로 시작하죠.",
            ),
            ("장 볼 거 두부 콩나물 2~3개를 간장", "장 볼 거 두부 콩나물 2~3개를"),
            ("오늘까지 신청하면 할인되고 2~3개를 내일부터는 정가래요", "신청하면 할인되고 2~3개를 내일부터는"),
            ("Feed the cat. Wait, the cat likes it. Feed the dog.", "Feed the cat.\n- Wait, the cat likes dog.\n- the"),
            (
                "①은 숙제 봐 줘. 동생은 혼자 못 하겠대. 사촌 숙제 봐 줘. 010-1234-5678로",
                "①은 봐 줘.\n- 동생은 혼자 못 010-1234-5678로 사촌 숙제 봐 줘.\n- 하겠대.",
            ),
        ] {
            let _ = accept(said, answer, true);
            let _ = unsure(said, answer, true);
        }
    }

    #[test]
    fn only_the_words_without_a_reason_come_back() {
        let wrong = wrong(&[
            (
                "내가 지금 좀 그 뭐라 그래야 되지 좀 정신이 없어서 이따가 다시 전화할게.",
                "좀 정신이 없어서 이따가 다시 전화할게.",
                "내가 지금 좀 정신이 없어서 이따가 다시 전화할게.",
            ),
            (
                "저기 저기요 혹시 그 주문한 거 언제쯤 언제쯤 도착할까요?",
                "혹시 그 주문한 거 언제쯤 도착할까요?",
                "저기요 혹시 그 주문한 거 언제쯤 도착할까요?",
            ),
            (
                "오케이 그럼 그렇게 하고 그 다음에 그 다음 건 뭐지 아 그 배포 배포는 금요일에 하자.",
                "그 다음에 배포는 금요일에 하자.",
                "오케이 그럼 그렇게 하고 그 다음에 배포는 금요일에 하자.",
            ),
            // 묶음을 쪼개지 않으므로 군말이 남기도 한다.
            (
                "오늘은 음 병원에 갔다가 그 약국에 들러서 집에 갈 거야.",
                "오늘은 병원에 갔다가 집에 갈 거야.",
                "오늘은 병원에 갔다가 그 약국에 들러서 집에 갈 거야.",
            ),
            (
                "민수는 음 회의에 안 가고 지수는 그 회의에 가.",
                "민수는 회의에 가고 지수는 회의에 가.",
                "민수는 회의에 안 가고 지수는 회의에 가.",
            ),
            ("I I think we um should not go.", "I think we should go.", "I think we should not go."),
            // 끝의 부호는 되살린 말의 뒤에 온다.
            ("좀 더 넣어. 약간 더.", "더 넣어.", "더 넣어. 약간 더."),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_word_said_again_nearby_may_go() {
        let wrong = wrong(&[
            (
                "왜냐면 그게 왜냐면 서버가 지금 서버가 내려가 있거든.",
                "왜냐면 서버가 지금 내려가 있거든.",
                "왜냐면 서버가 지금 내려가 있거든.",
            ),
            (
                "화면이 하얗게 이렇게 하얗게 변하거든? 고쳐 줘.",
                "화면이 하얗게 변하거든? 고쳐 줘.",
                "화면이 하얗게 변하거든? 고쳐 줘.",
            ),
            (
                "우리 애가 좀 아파서 그 아파 가지고 오늘은 못 가요.",
                "우리 애가 좀 아파서 오늘은 못 가요.",
                "우리 애가 좀 아파서 오늘은 못 가요.",
            ),
            (
                "그거 말이야 그거 그 지난번에 빌려 간 책 그거 돌려줘.",
                "그 지난번에 빌려 간 책 그거 돌려줘.",
                "그 지난번에 빌려 간 책 그거 돌려줘.",
            ),
            (
                "길이 막힐 것 같아서 그래서 말인데 음 일찍 나가자.",
                "길이 막힐 것 같아서 일찍 나가자.",
                "길이 막힐 것 같아서 일찍 나가자.",
            ),
            ("Basically what I'm trying to say is it's kind of slow.", "It's kind of slow.", "It's kind of slow."),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn replies_and_stress_come_back_to_an_accepted_answer() {
        let wrong = wrong(&[
            ("이번에는 정말 정말 고마워요.", "이번에는 정말 고마워요.", "이번에는 정말 정말 고마워요."),
            ("예 음 접수했습니다.", "접수했습니다.", "예 접수했습니다."),
            ("지금 나가고 있어.", "나가고 있어.", "지금 나가고 있어."),
            ("네 어 알겠습니다 그 지금 갈게요.", "알겠습니다. 갈게요.", "네 알겠습니다. 지금 갈게요."),
            ("It's um really really good.", "It's really good.", "It's really really good."),
            (
                "정말 정말 죄송합니다 음 다시는 안 그럴게요.",
                "죄송합니다. 다시는 안 그럴게요.",
                "정말 정말 죄송합니다. 다시는 안 그럴게요.",
            ),
            // 다른 곳에 남은 말은 되풀이다.
            ("Yes yes I will be there yes.", "Yes, I will be there.", "Yes, I will be there."),
            (
                "제가 지금 그 지금 가고 있는데 음 늦어요.",
                "제가 지금 가고 있는데 늦어요.",
                "제가 지금 가고 있는데 늦어요.",
            ),
            ("네 네 알겠습니다 음 갈게요.", "네 알겠습니다. 갈게요.", "네 알겠습니다. 갈게요."),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn what_only_looks_like_a_repeat_stays() {
        let wrong = wrong(&[
            // 뒤의 "yes"는 대답이 아니라 한 말이다.
            ("yes I said yes to Mark", "I said yes to Mark.", "yes I said yes to Mark"),
            // 뒤의 이름은 다른 말에 걸린다.
            (
                "누나가 아까 누나가 쓰던 가방을 메고 나갔어",
                "아까 누나가 쓰던 가방을 메고 나갔어.",
                "누나가 아까 누나가 쓰던 가방을 메고 나갔어",
            ),
            // "준서"는 동사처럼 끝난다.
            ("준서가 준서 동생을 데리고 왔어", "준서 동생을 데리고 왔어.", "준서가 준서 동생을 데리고 왔어"),
            ("수미가 수미 엄마한테 전화한대", "수미 엄마한테 전화한대.", "수미가 수미 엄마한테 전화한대"),
            (
                "할머니가 매일 할머니가 심은 상추를 드셔",
                "할머니가 매일 할머니 심은 상추를 드셔.",
                "할머니가 매일 할머니가 심은 상추를 드셔",
            ),
            (
                "형이 지금 형이 산 차를 타고 오고 있어",
                "지금 형이 산 차를 타고 오고 있어.",
                "형이 지금 형이 산 차를 타고 오고 있어",
            ),
            // 마지막에 한 말은 빠지지 않는다.
            ("비가 와서 비가 와서 못 갔어", "비가 와서.", "비가 와서 못 갔어."),
            ("씻으려고 했는데 물이 안 나와", "씻으려고 했는데.", "씻으려고 했는데 물이 안 나와"),
            ("먹지 말라고 먹지 말라고 했는데 다 먹었어", "먹지 말라고 했는데.", "먹지 말라고 했는데 다 먹었어."),
            ("하지 말라고 그 하지 말라고 했는데 또 했어", "하지 말라고 했는데.", "하지 말라고 했는데 또 했어."),
            (
                "우리 아빠가 아빠 차를 팔고 새로 샀어",
                "우리 아빠 차를 팔고 새로 샀어.",
                "우리 아빠가 아빠 차를 팔고 새로 샀어",
            ),
            // 뒤의 "형이"는 차를 산 사람이다.
            (
                "형이 지금 그 형이 산 차를 타고 음 가고 있어.",
                "형이 지금 산 차를 타고 가고 있어.",
                "형이 지금 그 형이 산 차를 타고 가고 있어.",
            ),
            (
                "사과 두 개 사과 주스 하나 그 뭐지 빵 하나 사 와.",
                "사과 두 개 주스 하나 빵 하나 사 와.",
                "사과 두 개 사과 주스 하나 빵 하나 사 와.",
            ),
            ("뭐라 그래야 되지 물어봐 줘 음 민수한테.", "물어봐 줘 민수한테.", "뭐라 그래야 되지 물어봐 줘 민수한테."),
            (
                "민수가 뭐라 하지 않았어 음 지수가 그랬어.",
                "민수가 않았어 지수가 그랬어.",
                "민수가 뭐라 하지 않았어 지수가 그랬어.",
            ),
            ("그거 말이야 음 버리지 마.", "버리지 마.", "그거 말이야 음 버리지 마."),
            (
                "야 그거 알아 그거 그 철수 걔 결혼한대 결혼.",
                "그 철수 걔 결혼한대.",
                "야 그거 알아 그거 그 철수 걔 결혼한대.",
            ),
            (
                "좀 그게 좀 애매하네 나는 가도 되고 안 가도 되고.",
                "나는 가도 되고 안 가도 되고.",
                "좀 그게 좀 애매하네 나는 가도 되고 안 가도 되고.",
            ),
            // 문장의 가운데를 빼면 두 문장이 붙는다.
            (
                "Feed the cat. The cat eats at six. Feed the dog.",
                "Feed the dog.",
                "Feed the cat. The cat eats at six. Feed the dog.",
            ),
            // 고쳐 말한다는 신호가 빠진 답은 여기에서 보지 않는다.
            ("3시에 아니 음 4시 말고 5시에 그 봐.", "3시에 5시에 봐.", "3시에 아니 음 4시 말고 5시에 그 봐."),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn the_same_words_said_a_hundred_times_do_not_hold_the_model() {
        // 전사 모델은 조용한 곳에서 같은 말을 길게 되풀이해 적기도 한다. 확인은 언어 모델의 스레드에서 한다.
        // 최적화하지 않은 빌드에서는 컴퓨터마다 몇 배씩 달라, 끝나지 않는 것만 잡는다.
        let most = if cfg!(debug_assertions) { Duration::from_secs(60) } else { Duration::from_millis(400) };
        for unit in ["네", "그", "진짜 진짜", "아니 그", "음 어", "no", "서버가 지금"] {
            let words: Vec<&str> = unit.split(' ').cycle().take(97).collect();
            let said = format!("{} 그래요.", words.join(" "));
            let odd: Vec<&str> = words.iter().copied().step_by(2).collect();
            let half = words[..48].join(" ");
            for answer in [
                format!("{half} 그래요."),
                format!("{half} 그럼요."),
                format!("{} 그래요.", odd.join(" ")),
                format!("{half}."),
                format!("{} 다른 그래요.", words[..94].join(" ")),
                "그래요.".to_owned(),
            ] {
                let start = Instant::now();
                let _ = (accept(&said, &answer, true), unsure(&said, &answer, true));
                assert!(start.elapsed() < most, "{unit}: {:?}, {answer}", start.elapsed());
            }
        }
        // 맞는 고름이 없는 답
        let words: Vec<Word> = "네 ".repeat(99).split_whitespace().map(|_| "네").map(word).collect();
        assert!(subsets(&words, &format!("{}그럼요", "네".repeat(50))).is_empty());
    }
}
