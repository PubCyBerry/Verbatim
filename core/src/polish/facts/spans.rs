//! 낱말을 빼기만 한 답에서, 까닭 없이 빠진 말만 제자리에 되살린다.
//!
//! [`restore`](super::restore)는 문장이나 줄을 통째로 되돌리므로, 한 문장으로 길게 말하면 한 군데만 걸려도 나머지 고침이 모두 사라진다.
//! 말한 낱말이 말한 차례대로 남으므로 지어낸 말은 생기지 않는다.

use std::{collections::HashSet, ops::Range};

use super::{
    align::{At, faults, view},
    spare::{describes, is_doing, is_filler},
    tok::{Tok, read},
};

/// 되풀이한 말은 어느 것을 뺐는지에 따라 여러 가지로 맞는다. 그 가운데 볼 수.
const MOST: usize = 6;

/// 고름을 찾으며 볼 수와, 고름들을 모두 합쳐 말한 글과 견줄 수. 넘으면 되살리지 않는다. 언어 모델의 스레드가 여기에서 멈추지 않아야 한다.
const STEPS: usize = 20_000;
const CHECKS: usize = 20;

/// 말하는 사람 자신.
const ME: [&str; 8] = ["나", "저", "내가", "제가", "나는", "저는", "난", "전"];

/// 힘주어 되풀이하는 말.
#[rustfmt::skip]
const STRESS: [&str; 26] = [
    "조금씩", "하나씩", "천천히", "점점", "자꾸", "계속", "멀리", "얼른", "어서", "살살",
    "정말", "진짜", "너무", "아주", "매우", "완전", "훨씬", "많이", "빨리", "꼭", "절대", "제발", "really", "very", "much", "please",
];

/// 대답하는 말.
const REPLIES: [&str; 5] = ["네", "예", "응", "yes", "yeah"];

/// 부르는 말. 이름과 "엄마", "팀장님"은 [`faults`]가 본다.
const CALLS: [&str; 4] = ["여보", "자기야", "얘들아", "애들아"];

/// 언제인지를 알려 주는 말.
const WHEN: [&str; 5] = ["이따", "이따가", "아까", "방금", "요즘"];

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

/// 받아들인 답에서 빠진, 뜻이 있는 말을 되살린 글. 그런 말이 없으면 `None`이다.
pub fn hold(said: &str, answer: &str) -> Option<String> {
    let words: Vec<Word> = said.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    let word = |at: usize| words[at].letters.as_str();
    if !(0..words.len()).any(|at| is_held(word(at))) || words.iter().any(|word| word.letters.is_empty()) {
        return None;
    }
    let one = said.lines().count() == 1 && answer.lines().count() == 1 && super::tok::item(answer).is_none();
    let found = if one { subsets(&words, &letters(answer)) } else { Vec::new() };
    // 고쳐 말한 글의 답에는 거둔 말도 빠져 있다. 뒤의 말이 남은 것만 되살린다. "지금 아니 이따 갈게"
    let old = read(said);
    let taken_back = faults(&view(&old, &read(answer))).len();
    let lost = |kept: &[bool]| {
        let lost = |&at: &usize| {
            !kept[at] && needed(&words, kept, at) && (taken_back == 0 || next_of(&words, at).is_some_and(|at| kept[at]))
        };
        (0..words.len()).filter(lost).collect::<Vec<_>>()
    };
    let text = match found.iter().map(|kept| (kept, lost(kept))).min_by_key(|(_, lost)| lost.len()) {
        Some((_, lost)) if lost.is_empty() => return None,
        Some((kept, lost)) => {
            let out: Vec<bool> = (0..words.len()).map(|at| !kept[at] && !lost.contains(&at)).collect();
            write(&words, kept, &out, answer)?
        }
        None => put_back(&words, answer)?,
    };
    (faults(&view(&old, &read(&text))).len() <= taken_back).then_some(text)
}

/// 앞에 있는 글에 이어서 말한 `said`의 첫 "그리고"가 답 `answer`에서 빠졌으면, 그 말과 되살린 답.
///
/// 앞의 글과 잇는 말인지는 `said`만 보고 알 수 없으므로, 앞에 글이 있을 때만 부른다.
pub fn relink<'a>(said: &'a str, answer: &str) -> Option<(&'a str, String)> {
    const LINKS: [&str; 9] = ["그리고", "근데", "그런데", "그래서", "그럼", "그러면", "하지만", "그래도", "그러니까"];
    const SOUNDS: [&str; 6] = ["아", "어", "음", "그", "저기", "자"];
    let links = |word: &str| LINKS.contains(&letters(word).as_str());
    let sounds = |word: &str| SOUNDS.contains(&letters(word).as_str());
    let link = said.split_whitespace().find(|word| !sounds(word)).filter(|word| links(word))?;
    // "자 그럼 시작하겠습니다"의 "자"는 답에도 남을 수 있다.
    let lead: usize = answer.split_inclusive(char::is_whitespace).take_while(|word| sounds(word)).map(str::len).sum();
    let (lead, rest) = answer.split_at(lead);
    let kept = rest.split_whitespace().next().is_none_or(links);
    (!kept && super::tok::item(answer).is_none()).then(|| (link, format!("{lead}{link} {rest}")))
}

/// 군말을 건너뛴 다음 낱말.
fn next_of(words: &[Word], at: usize) -> Option<usize> {
    (at + 1..words.len()).find(|&at| !is_plain_filler(&words[at]))
}

/// [`hold`]가 되살릴 수 있는 말인지 여부.
fn is_held(word: &str) -> bool {
    ["막", "지금", "우리"].contains(&word)
        || [&ME[..], &REPLIES, &CALLS, &WHEN, &STRESS].iter().any(|list| list.contains(&word))
}

/// `text`가 모델의 답 `answer`에 [`hold`]가 되살린 말만 더한 글인지 여부.
pub fn brings_back(text: &str, answer: &str) -> bool {
    let spelled =
        |text: &str| -> Vec<String> { text.split_whitespace().map(letters).filter(|word| !word.is_empty()).collect() };
    let mut left = spelled(answer).into_iter().peekable();
    let known = spelled(text).iter().all(|word| left.next_if_eq(word).is_some() || is_held(word));
    known && left.next().is_none()
}

fn is_plain_filler(word: &Word) -> bool {
    read(word.raw).iter().all(is_filler)
}

/// 답에서 빠진 낱말 `at`이 뜻이 있는 말인지 여부.
fn needed(words: &[Word], kept: &[bool], at: usize) -> bool {
    let word = |at: usize| words[at].letters.as_str();
    let left = || (0..words.len()).filter(|&other| kept[other]).map(word);
    let again = left().any(|other| other == word(at));
    let begins = || {
        let before = (0..at).rev().find(|&at| !is_plain_filler(&words[at]));
        before.is_none_or(|at| words[at].raw.ends_with(['.', '?', '!']))
    };
    // 고쳐 말하며 거둔 말은 뒤의 말도 함께 빠진다.
    let follows = || next_of(words, at).is_some_and(|next| kept[next]);
    match word(at) {
        "막" => rushes(words, kept, at),
        // "이따 이따가 전화할게"
        spoken if WHEN.contains(&spoken) => follows() && !left().any(|other| other.starts_with(spoken)),
        "우리" => follows() && !left().any(|other| other.starts_with("우리") || other.starts_with("저희")),
        spoken if CALLS.contains(&spoken) => begins() && !again,
        // "나 다음 달에 부서 옮겨"에서 "나"가 빠지면 시키는 말이 된다. "저 그 뭐냐"의 "저"는 군말이다.
        spoken if ME.contains(&spoken) => {
            let wide = match spoken {
                "제가" => "저희가",
                "저는" => "저희는",
                "내가" => "우리가",
                "나는" => "우리는",
                _ => "",
            };
            let um = |other: usize| ["그", "음", "어", "저기", "뭐"].contains(&word(other));
            let hems = spoken == "저" && (words.get(at + 1).is_some_and(is_plain_filler) || at > 0 && um(at - 1));
            !hems && !left().any(|other| ME.contains(&other) || other == wide)
        }
        "지금" => !again,
        spoken if REPLIES.contains(&spoken) => !again && begins(),
        spoken if STRESS.contains(&spoken) => {
            let twin = |other: usize| words.get(other).is_some_and(|word| word.letters == spoken);
            twin(at + 1) || at > 0 && twin(at - 1)
        }
        _ => false,
    }
}

/// 군말이 아니라 뒤의 동사를 꾸미는 "막"인지 여부. "지금 막 나가려던", "이제 막 도착했어", "막 뛰어다녀서"
fn rushes(words: &[Word], kept: &[bool], at: usize) -> bool {
    let Some(next) = words.get(at + 1).filter(|_| kept[at + 1]) else { return false };
    let toks = read(next.raw);
    let [tok] = &toks[..] else { return false };
    let holds = |parts: &[&str]| parts.iter().any(|part| next.letters.contains(part));
    let just = at > 0 && ["지금", "이제"].contains(&words[at - 1].letters.as_str());
    just && tok.is_verb() && tok.value.is_none() && !is_doing(tok)
        || holds(&["려던", "려고", "려는", "려다", "어다니", "어다녀", "아다니", "아다녀"])
}

/// 말을 바꿔 적었거나 줄을 나눈 답에서, 뒤의 낱말이 남은 말만 그 앞에 되살린 글.
fn put_back(words: &[Word], answer: &str) -> Option<String> {
    // 답의 낱말과 그 자리. 항목의 표시는 뺀다.
    let mut spots: Vec<(usize, String)> = Vec::new();
    // 줄이나 문장의 처음인 낱말.
    let mut firsts = HashSet::new();
    let mut items = HashSet::new();
    let mut from = 0;
    for line in answer.split_inclusive('\n') {
        let body = super::tok::item(line).unwrap_or(line);
        let mut at = from + line.len() - body.len();
        firsts.insert(spots.len());
        for piece in body.split_inclusive(char::is_whitespace) {
            let spelled = letters(piece);
            if !spelled.is_empty() {
                if body.len() < line.trim_start().len() {
                    items.insert(spots.len());
                }
                spots.push((at, spelled));
                if piece.trim_end().ends_with(['.', '?', '!']) {
                    firsts.insert(spots.len());
                }
            }
            at += piece.len();
        }
        from += line.len();
    }
    let places = align(words, &spots);
    let kept: Vec<bool> = places.iter().map(Option::is_some).collect();
    let mut text = answer.to_owned();
    // "제가 지금 이동 중이라서 제가 다시"에서는 앞의 것만 되살린다.
    let me = (0..words.len()).find(|&at| ME.contains(&words[at].letters.as_str()) && needed(words, &kept, at));
    for at in (0..words.len()).rev() {
        let mine = ME.contains(&words[at].letters.as_str());
        if mine && me != Some(at)
            || kept[at]
            || !needed(words, &kept, at)
            || spots.iter().any(|(_, spelled)| *spelled == words[at].letters)
        {
            continue;
        }
        let Some(next) = next_of(words, at) else { continue };
        let Some(place) = places[next] else { continue };
        let before = (0..at).rev().find(|&before| !is_plain_filler(&words[before]));
        // 답이 그 사이에 다른 말을 적었으면 자리를 알 수 없다.
        let follows = before.is_none_or(|before| match places[before] {
            Some(before) => before + 1 == place,
            None => mine || firsts.contains(&place),
        });
        if !follows {
            continue;
        }
        let word = words[at].letters.as_str();
        // 부르거나 대답한 말은 문장의 처음에만 온다. 항목의 앞에 두면 할 일로 읽힌다.
        if (CALLS.contains(&word) || REPLIES.contains(&word)) && (!firsts.contains(&place) || items.contains(&place)) {
            continue;
        }
        text.insert_str(spots[place].0, &format!("{} ", words[at].raw));
    }
    (text != answer).then_some(text)
}

/// 말한 낱말마다 답의 같은 낱말의 자리. 차례를 지키며 가장 많이 맞춘다.
fn align(words: &[Word], spots: &[(usize, String)]) -> Vec<Option<usize>> {
    let same = |i: usize, j: usize| words[i].letters == spots[j].1;
    let mut most = vec![vec![0_u16; spots.len() + 1]; words.len() + 1];
    for i in (0..words.len()).rev() {
        for j in (0..spots.len()).rev() {
            most[i][j] = if same(i, j) { most[i + 1][j + 1] + 1 } else { most[i + 1][j].max(most[i][j + 1]) };
        }
    }
    let mut places = vec![None; words.len()];
    let (mut i, mut j) = (0, 0);
    while i < words.len() && j < spots.len() {
        if same(i, j) {
            places[i] = Some(j);
            (i, j) = (i + 1, j + 1);
        } else if most[i + 1][j] >= most[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    places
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
    part: Vec<usize>,
    excused: bool,
}

/// 묶음을 뺄 방법들. "저기 저기요"에서 고쳐 말하기 시작한 "저기"만 빼는 것도 본다. 그 밖에는 묶음을 쪼개지 않는다. "아파 가지고"에서 "가지고"만
/// 남으면 말이 되지 않는다.
fn ways(words: &[Word], kept: &[bool], run: &Range<usize>) -> Vec<Way> {
    // 끝에서 앞의 말을 다시 한 것과, 버리고 새로 시작한 말은 대답이나 하는 사람이 들어 있어도 뺄 수 있다.
    if ends_again(words, kept, run) || starts_over(words, kept, run) || breaks_off(words, kept, run) {
        return vec![Way { part: run.clone().collect(), excused: true }];
    }
    // "병원에서 약을 병원에서 하루 세 번 먹으래"에서는 다시 한 "병원에서"만 뺀다. "약을"은 뒤에 없는 말이다.
    if let Some(part) = said_twice(words, kept, run) {
        return vec![Way { part: part.collect(), excused: true }];
    }
    let whole = Some(run.clone()).filter(|run| !loses(words, kept, run));

    let parts = [whole, restarts(words, run)].into_iter().flatten().filter(|part| stays_inside(words, part));
    let ways = parts.flat_map(|part| {
        let again = repeats(words, kept, &part).then(|| Way { part: part.clone().collect(), excused: true });
        [Some(Way { part: part.collect(), excused: false }), again].into_iter().flatten()
    });
    // "나한테 좀 그 메일로"에서 "나한테"를 되살릴 때 군말까지 되살리지 않는다.
    #[rustfmt::skip]
    const HEMS: [&str; 17] = [
        "음", "어", "그", "뭐", "뭐지", "뭐냐", "뭐더라", "뭐랄까", "이제", "막", "좀", "그러니까", "그니까", "저기", "있잖아", "있잖아요", "그게",
    ];
    let hems = |at: usize| HEMS.contains(&words[at].letters.as_str());
    // "그 상자를"의 "그"와 "뭐 먹을까"의 "뭐"는 군말이 아닐 수 있다.
    let points = |at: usize| ["그", "뭐"].contains(&words[at].letters.as_str()) && at + 1 < run.end && !hems(at + 1);
    let part: Vec<usize> = run.clone().filter(|&at| hems(at) && !points(at)).collect();
    // "나 그 저기 어제", "그 뭐냐"는 할 말을 찾은 것이다. "저기 좀 놔 주세요"의 "저기"는 곳을 말한 것이다.
    let excused = part.windows(2).any(|pair| {
        let pair = [pair[0], pair[1]].map(|at| words[at].letters.as_str());
        pair == ["그", "저기"] || pair.iter().any(|word| ["뭐지", "뭐냐", "뭐더라", "뭐랄까"].contains(word))
    });
    // 길게 빠진 말은 군말을 가려도 모델의 답과 멀어진다.
    let short = run.len() - part.len() < 3 && !run.clone().any(|at| words[at].raw.ends_with(['.', '?', '!']));
    let fillers = (short && !part.is_empty() && (excused || part.len() < run.len())).then_some(Way { part, excused });
    ways.chain(fillers).collect()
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
                for &at in &way.part {
                    (out[at], excused[at]) = (true, way.excused);
                }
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

/// 문장을 맺은 뒤에 앞에서 한 말을 다시 하고 끝났는지 여부. "식후에 드셔야 돼요 식후에 드셔야 돼요 그 약은", "내리면 돼 응 다음 정류장에서"
fn ends_again(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    if run.end != words.len() {
        return false;
    }
    let word = |at: usize| words[at].letters.as_str();
    // "빌려줘 네 충전기"의 "네"는 대답이 아니라 누구 것인지를 말한 것이다.
    let owns = word(run.end - 1);
    let owns = read(owns).iter().all(|tok| tok.josa().is_empty()) && !owns.is_empty();
    let reply = |at: usize| REPLIES.contains(&word(at)) && !(word(at) == "네" && owns && at + 1 < run.end);
    let filler = |at: usize| reply(at) || read(words[at].raw).iter().all(is_filler);
    let said: Vec<&str> = run.clone().filter(|&at| !filler(at)).map(word).collect();
    let left: Vec<usize> = (0..run.start).filter(|&at| kept[at]).collect();
    let before: Vec<&str> = left.iter().map(|&at| word(at)).collect();
    // "우산 챙겨 우산", "세 시에 만나 세 시"처럼 이름만 다시 말하기도 한다. "더 매워 더"의 "더"는 이름이 아니다.
    let bare = |word: &str| read(word).iter().all(|tok| tok.josa().is_empty() && tok.value.is_none());
    const HOW: [&str; 8] = ["더", "또", "다", "꼭", "잘", "못", "안", "좀"];
    let names =
        |word: &str| !HOW.contains(&word) && !STRESS.contains(&word) && !word.ends_with(['히', '게', '리', '이', '시']);
    if said.is_empty()
        || said.len() == 1 && bare(said[0]) && !names(said[0])
        || said.len() >= before.len()
        || !left.last().is_some_and(|&at| closes(&words[at]))
    {
        return false;
    }
    // "그 약은 식후에 드셔야 돼요"의 뒤를 먼저 말하고 앞을 나중에 말하기도 한다.
    let block = |said: &[&str]| {
        before.windows(said.len()).any(|part| {
            let (last, rest) = (part.len() - 1, &part[..part.len() - 1]);
            // "다음 주래 다음 주"
            rest == &said[..last] && (part[last] == said[last] || trails(part[last], said[last]))
        })
    };
    let turned = (1..said.len()).any(|at| block(&[&said[at..], &said[..at]].concat()));
    // 같은 구실을 하는 가까운 말이 다르면 고쳐 말한 것일 수 있다. "월요일에 만나고 화요일에 쉬자 월요일에"
    let rival = said.len() < 3 && {
        let toks: Vec<Tok> = read(&before.join(" "));
        read(&said.join(" ")).iter().any(|tok| {
            let near = toks.iter().rev().find(|near| !tok.josa().is_empty() && near.josa() == tok.josa());
            near.is_some_and(|near| near.core != tok.core)
        })
    };
    (block(&said) || turned) && !rival
}

/// `word`가 이름 `name`에 조사나 "이다"가 붙은 말인지 여부.
fn trails(word: &str, name: &str) -> bool {
    const TAILS: [&str; 24] = [
        "이",
        "가",
        "을",
        "를",
        "은",
        "는",
        "에",
        "에서",
        "로",
        "으로",
        "까지",
        "부터",
        "한테",
        "랑",
        "이랑",
        "야",
        "이야",
        "래",
        "이래",
        "예요",
        "이에요",
        "입니다",
        "대",
        "이래요",
    ];
    word.strip_prefix(name).is_some_and(|tail| TAILS.contains(&tail))
}

/// 문장을 맺은 말인지 여부.
fn closes(word: &Word) -> bool {
    const TAILS: [&str; 11] = ["겨", "워", "춰", "쳐", "져", "꺼", "써", "둬", "셔", "때", "파"];
    word.raw.ends_with(['.', '?', '!'])
        || word.letters.is_ascii()
        || read(word.raw).iter().all(|tok| {
            // "만나"의 "나"와 "나와"의 "와"는 조사가 아닐 수 있다.
            let looks = matches!(tok.josa(), "나" | "와") || tok.ends_in(&TAILS);
            tok.is_verb() || tok.is_surely_verb() || tok.level().is_some() || looks
        })
}

/// 문장의 처음인지 여부.
fn begins_at(words: &[Word], at: usize) -> bool {
    at == 0 || words[at - 1].raw.ends_with(['.', '?', '!'])
}

/// 하던 말을 버리고 새로 시작했는지 여부.
fn starts_over(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    let word = |at: usize| words[at].letters.as_str();
    let filler = |at: usize| read(words[at].raw).iter().all(is_filler);
    let said: Vec<usize> = run.clone().filter(|&at| !filler(at)).collect();
    let Some(next) = (run.end..words.len()).find(|&at| kept[at]) else { return false };
    let (Some(&first), Some(&last)) = (said.first(), said.last()) else { return false };
    let single = |at: usize| read(words[at].raw).into_iter().next().filter(|tok| tok.value.is_none());
    // "Is it is it okay"
    let valued = |at: usize| read(words[at].raw).iter().any(|tok| tok.value.is_some());
    let follows = |len: usize| (0..len).all(|i| kept.get(next + i) == Some(&true) && word(said[i]) == word(next + i));
    let doubled = said.len() > 1 && next == run.end && follows(said.len()) && !said.iter().any(|&at| valued(at));
    // "숙제를 숙제가 너무 많다고 하셔서", "다음 정거장이 다음 정거장에서"
    let same = follows(said.len() - 1);
    let begin = next;
    let next = next + said.len() - 1;
    let swaps = same && next < words.len() && kept[next] && single(last).zip(single(next)).is_some_and(|(a, b)| {
            a.stem() == b.stem()
                && !a.is_verb()
                && (matches!(a.josa(), "을" | "를" | "에" | "로" | "으로") && matches!(b.josa(), "이" | "가" | "은" | "는")
                    || matches!(a.josa(), "을" | "를") && matches!(b.josa(), "에" | "에서" | "로" | "으로")
                    || matches!(a.josa(), "이" | "가") && matches!(b.josa(), "은" | "는" | "에" | "에서"))
        })
        // "편지를 편지가 든 봉투에 넣어 줘"의 "편지가"는 봉투를 꾸미는 말에 든다.
        && !words.get(next + 1).and_then(|word| read(word.raw).into_iter().next()).is_some_and(|tok| describes(&tok));
    let next = begin;

    // "이거 환 환불도 되나요", "언제 언제쯤 도착할까요"
    const FIRM: [&str; 8] = ["안", "못", "더", "꼭", "너", "다", "또", "잘"];
    let stutters = said.len() == 1
        && next == run.end
        && word(next) != word(first)
        && word(next).starts_with(word(first))
        && !FIRM.contains(&word(first))
        && !ME.contains(&word(first))
        && single(first).is_some_and(|tok| tok.josa().is_empty());
    // "몇 시에 끝나 회의 몇 시에 끝나"
    const ASKS: [&str; 8] = ["몇", "언제", "어디", "어디서", "뭐", "누구", "왜", "얼마"];
    let asked = begins_at(words, run.start) && said.len() > 1 && said.iter().any(|&at| ASKS.contains(&word(at))) && {
        let spoken: Vec<&str> = said.iter().map(|&at| word(at)).collect();
        let later: Vec<&str> = (run.end..words.len()).filter(|&at| kept[at]).map(word).collect();
        later.windows(spoken.len()).any(|part| part == spoken)
    };
    // "시간 되 시간 괜찮으시면"
    const BROKEN: [&str; 9] = ["되", "하", "있", "없", "같", "않", "좋", "많", "괜"];
    let broken = said.len() == 2 && word(first) == word(next) && BROKEN.contains(&word(last));
    // "문을 아 오늘 정기 휴무래"처럼 목적어를 쓸 수 없는 말로 맺었을 때만 본다. "우유를 음 사 와"의 "우유를"은 버린 말이 아니다.
    const SHUT: [&str; 7] = ["휴무", "휴일", "휴가", "마감", "품절", "매진", "공사"];
    const TOLD: [&str; 10] = ["래", "래요", "이래", "네", "네요", "이네", "야", "이야", "예요", "이에요"];
    let shut = words.last().is_some_and(|last| {
        let rest = SHUT.iter().find_map(|word| last.letters.strip_prefix(word));
        rest.is_some_and(|rest| TOLD.contains(&rest))
    });
    let dropped = said.len() == 1
        && shut
        && single(first).is_some_and(|tok| matches!(tok.josa(), "을" | "를"))
        && run.clone().any(|at| ["아", "앗", "어"].contains(&word(at)));
    // "Can you send me the can you just text me", "I was going to well anyway the package came"
    const OPEN: [&str; 14] =
        ["the", "a", "an", "to", "my", "your", "of", "for", "and", "with", "is", "are", "in", "at"];
    const STARTS: [&str; 10] = ["the", "my", "it", "we", "they", "he", "she", "i", "this", "anyway"];
    let begins = begins_at(words, run.start);
    let open = OPEN.contains(&word(last)) && begins && run.len() > 2;
    let twice = open
        && word(first) == word(next)
        && first + 1 < last
        && words.get(next + 1).is_some_and(|w| w.letters == word(first + 1));
    // "Do you want to are you free this weekend"
    const ASKS_FIRST: [&str; 10] = ["are", "is", "do", "does", "did", "can", "could", "would", "will", "have"];
    let other = words
        .get(next + 1)
        .is_some_and(|word| ["you", "we", "it", "they", "he", "she", "i"].contains(&word.letters.as_str()));
    let anew = open
        && word(next) != word(first)
        && (last + 1 < run.end && STARTS.contains(&word(next)) || ASKS_FIRST.contains(&word(next)) && other);
    // "제가 말씀드리려던 게 그러니까"
    let opens = begins
        && matches!(
            said.iter().map(|&at| word(at)).skip_while(|word| ["제가", "내가"].contains(word)).collect::<Vec<_>>()[..],
            ["말씀드리려던" | "말하려던" | "하려던", "게" | "건" | "거는" | "말은"] | ["어디", "보자"]
        );
    // "이번에 이번 주는"의 "이번"은 혼자 쓰지 않고 뒤의 말을 꾸민다.
    let points = said.len() == 1
        && begin == run.end
        && ["이번", "다음", "지난번", "저번"].contains(&word(begin))
        && single(first).is_some_and(|tok| tok.stem() == word(begin) && !tok.josa().is_empty());
    // "제가 저희가 내일까지"
    let widens = said.len() == 1
        && begin == run.end
        && matches!(
            (word(first), word(begin)),
            ("제가", "저희가") | ("내가", "우리가") | ("저는", "저희는") | ("나는", "우리는")
        );
    points || doubled || widens || swaps || stutters || asked || broken || dropped || twice || anew || opens
}

/// 하던 말을 맺지 않고 같은 낱말부터 다시 말했는지 여부. "차가 너무 막 차가 막혀서", "저는 괜찮 저는 아무 때나 괜찮습니다"
///
/// 묶음은 다시 말한 낱말과 맺지 못한 말이다. 맺지 못한 말이 이름만이거나 수이면 늘어놓은 것일 수 있다. "사과 두 개 사과 주스 하나"
fn breaks_off(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    let word = |at: usize| words[at].letters.as_str();
    let filler = |at: usize| read(words[at].raw).iter().all(is_filler);
    let said: Vec<usize> = run.clone().filter(|&at| !filler(at)).collect();
    let next = run.end;
    if said.len() < 2
        || said.len() > 5
        || next >= words.len()
        || run.clone().any(|at| words[at].raw.ends_with([',', '.', '?', '!']))
    {
        return false;
    }
    // 다시 말한 낱말의 수
    // "그 영화 재밌 그 영화 생각보다"의 "그"는 양쪽에서 보지 않는다.
    let ahead: Vec<usize> = (next..words.len()).filter(|&at| kept[at] && !filler(at)).collect();
    let len = said.iter().zip(&ahead).take_while(|(a, b)| word(**a) == word(**b)).count();
    let (rest, after) = (&said[len..], ahead.get(len).copied().unwrap_or(words.len()));
    let (Some(&last), true) = (rest.last(), len > 0 && after < words.len() && kept[after]) else { return false };
    let single = |at: usize| read(words[at].raw).into_iter().next();
    let (Some(end), Some(begin)) = (single(last), single(after)) else { return false };
    if rest
        .iter()
        .any(|&at| read(words[at].raw).iter().any(|tok| tok.value.is_some() || tok.denies() || tok.is(&["말고"])))
        || describes(&begin) && !(matches!(begin.josa(), "은" | "는") && begin.stem().chars().count() > 1)
    {
        return false;
    }
    if word(last).is_ascii() {
        const OPEN: [&str; 16] = [
            "should", "want", "was", "were", "the", "a", "an", "to", "my", "your", "of", "for", "and", "with", "is",
            "are",
        ];
        return begins_at(words, run.start)
            && OPEN.contains(&word(last))
            && !said.iter().any(|&at| ["who", "that", "which", "where"].contains(&word(at)));
    }
    let later: Vec<Tok> = (after..words.len().min(after + 6)).filter(|&at| kept[at]).filter_map(single).collect();
    let how = ["너무", "막", "다시", "먼저", "어떻게", "왜", "자꾸", "아직", "벌써", "빨리"].contains(&word(last));
    // "문서를 첨부 문서를 다시 첨부해서"
    let cut = word(last).chars().count() > 1
        && later.iter().any(|tok| tok.core != word(last) && tok.core.starts_with(word(last)));
    // "혹시 주문을 혹시 어제 주문한 거"
    let noun = matches!(end.josa(), "을" | "를")
        && end.stem().chars().count() > 1
        && later.iter().any(|tok| {
            tok.core != word(last)
                && tok.core != end.stem()
                && tok.core.starts_with(end.stem())
                && !matches!(tok.josa(), "을" | "를")
        });
    let cut = cut || noun;
    // "비가 올 비가 많이 오면"
    let open = end.josa().is_empty()
        && word(last).chars().count() == 1
        && describes(&Tok { last: false, ends: false, ..end.clone() });
    // "집에 가면 집에 도착하면"
    let ending =
        |tok: &Tok| ["면", "서", "는데", "니까"].into_iter().find(|tail| tok.core.ends_with(tail) && tok.is_verb());
    // "내가 먼저 가서 내가 가서"의 "먼저"는 뒤에 없는 말이다.
    let whole = rest[..rest.len() - 1].iter().all(|&at| later.iter().any(|tok| tok.core == word(at)));
    let again = whole && ending(&end).is_some() && later.iter().find_map(ending) == ending(&end);
    // "화장실 불이 화장실 전등이", "회사 앞에 회사 근처에"
    // "책상 위에 책상 밑에 다 찾아봐"는 늘어놓은 것이다.
    let all = later.iter().any(|tok| tok.is(&["다", "둘", "모두", "전부", "각각"]));
    let place = !all && !end.is_verb() && matches!(end.josa(), "이" | "가" | "에") && begin.josa() == end.josa();
    // "재밌"의 받침은 지난 일을 말한 것이 아니다.
    let past = rest.iter().any(|&at| read(words[at].raw).iter().any(Tok::past));
    cut || !past && (how || open || again || place)
}

/// 묶음에서 바로 앞의 목적어를 사이에 두고 다시 한 낱말. 목적어가 묶음에 들었으면 그것은 남긴다.
fn said_twice(words: &[Word], kept: &[bool], run: &Range<usize>) -> Option<Range<usize>> {
    let tok = |at: usize| read(words[at].raw).into_iter().next().filter(|tok| tok.value.is_none());
    let filler = |at: usize| read(words[at].raw).iter().all(is_filler);
    let last = (run.clone()).rev().find(|&at| !filler(at))?;
    let object = (0..last).rev().find(|&at| !filler(at))?;
    let first = (0..object).rev().find(|&at| !filler(at))?;
    let (twin, held) = (tok(last)?, tok(object)?);
    let modifies =
        words.get(run.end).and_then(|word| read(word.raw).into_iter().next()).is_some_and(|tok| describes(&tok));
    let place = matches!(twin.josa(), "에" | "에서" | "은" | "는" | "이" | "가" | "한테" | "으로" | "로");
    let same = words[first].letters == words[last].letters && kept[first] && first < run.start;
    // "빵에 잼을 빵에 버터를 발라"는 늘어놓은 것이고, "형이 책을 형이 산 책을"의 뒤의 "형이"는 책을 산 사람이다.
    let later = (run.end..words.len().min(run.end + 6)).filter_map(tok).any(|tok| matches!(tok.josa(), "을" | "를"));
    let fits = run.end < words.len() && same && place && matches!(held.josa(), "을" | "를") && !later && !modifies;
    (fits && run.start >= object).then_some(last..run.end)
}

/// 뒤에 덧붙인 말을 앞에 말한 이름의 자리에 넣은 답인지 여부. "사진 보내 줘 어제 찍은 사진"과 "어제 찍은 사진 보내 줘."
///
/// 말한 낱말이 모두 남고 이름만 한 번으로 줄어든 답이라, 차례가 달라도 지어낸 말이 없다.
pub fn moves_late(said: &str, answer: &str) -> bool {
    if said.lines().count() != 1 || answer.lines().count() != 1 {
        return false;
    }
    let words: Vec<Word> = said.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    let plain: Vec<&Word> = words.iter().filter(|word| !read(word.raw).iter().all(is_filler)).collect();
    // 군말은 뺐을 수도 있고 남겼을 수도 있다.
    let whole: Vec<&Word> = words.iter().collect();
    let target = letters(answer);
    [plain, whole].iter().any(|words| put_late(words, &target))
}

/// `words`에서 뒤에 덧붙인 말을 앞에 말한 이름의 자리에 넣으면 `target`이 되는지 여부.
fn put_late(words: &[&Word], target: &str) -> bool {
    let finite = |word: &Word| read(word.raw).iter().all(|tok| tok.is_verb() || tok.is_surely_verb() || tok.requests());
    (1..words.len()).any(|cut| {
        let (first, late) = words.split_at(cut);
        let (Some(end), Some(name)) = (first.last(), late.last()) else { return false };
        // "충전기"는 동사와 끝이 같지만 앞에서 말한 이름이다.
        let again = first.iter().any(|word| word.letters == name.letters);
        let turns = late.iter().any(|word| ["아니", "아니다", "말고", "말고는"].contains(&word.letters.as_str()));
        if first.len() < 2
            || late.len() > 5
            || turns
            || !closes(end)
            || finite(name) && !again
            || name.letters.is_ascii()
        {
            return false;
        }
        (0..first.len() - 1).any(|at| {
            let old = first[at].letters.as_str();
            let toks = read(first[at].raw);
            let [tok] = &toks[..] else { return false };
            // "20%로"의 어간 "20%"는 글자만 남긴 "20로"의 앞부분이 아니다.
            let stem = letters(tok.stem());
            let Some(josa) = old.strip_prefix(stem.as_str()) else { return false };
            if tok.value.is_some()
                || tok.is_verb() && tok.josa().is_empty() && old != name.letters
                || !name.letters.ends_with(stem.as_str())
                || late.len() == 1 && name.letters == stem
            {
                return false;
            }
            let joined = |list: &[&Word]| list.iter().map(|word| word.letters.as_str()).collect::<String>();
            let made = [&joined(&first[..at]), &joined(late), josa, &joined(&first[at + 1..])].concat();
            made == target
        })
    })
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
            ["그래야", "해야", "하지", "그러지", "하나", "되지", "되나", "돼", "할까", "그럴까", "하더라", "그러더라"]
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
    fn words_with_meaning_come_back_without_fillers() {
        let wrong = wrong(&[
            // 부르는 말
            ("여보 올 때 우유 사 와", "올 때 우유 사 와.", "여보 올 때 우유 사 와."),
            (
                "여보 내일 할 일 은행 가고 세탁소 들르고 약국 가기",
                "내일 할 일:\n- 은행 가기\n- 세탁소 들르기\n- 약국 가기",
                "여보 내일 할 일:\n- 은행 가기\n- 세탁소 들르기\n- 약국 가기",
            ),
            // 말을 바꿔 적은 답
            (
                "대리님 저 지금 출발했고요 4시쯤 도착할 것 같아요",
                "대리님, 지금 출발했어요. 4시쯤 도착할 것 같아요.",
                "대리님, 저 지금 출발했어요. 4시쯤 도착할 것 같아요.",
            ),
            ("있잖아 우리 저번에 간 식당 어디였지", "저번에 간 식당 어디였지?", "우리 저번에 간 식당 어디였지?"),
            ("이따 갈게", "갈게.", "이따 갈게."),
            ("애가 막 뛰어다녀서 정신이 없어", "애가 뛰어다녀서 정신이 없어.", "애가 막 뛰어다녀서 정신이 없어."),
            ("지금 막 나가려던 참이야", "지금 나가려던 참이야.", "지금 막 나가려던 참이야."),
            ("어제 막 친구랑 막 놀았어", "어제 친구랑 놀았어.", "어제 친구랑 놀았어."),
            // 함께 빠진 군말은 되살리지 않는다.
            ("나 그 저기 어제 그 뭐냐 면허 땄어", "어제 면허 땄어.", "나 어제 면허 땄어."),
            (
                "민석 대리 그 계약서 스캔해서 나한테 좀 그 메일로 좀 보내 줘",
                "민석 대리 계약서 스캔해서 메일로 보내 줘.",
                "민석 대리 계약서 스캔해서 나한테 메일로 보내 줘.",
            ),
            ("이따가 그 저 퇴근하고 한번 와 줄래", "이따가 퇴근하고 한번 와 줄래?", "이따가 퇴근하고 한번 와 줄래?"),
            // 곳을 말한 "저기"
            ("가방은 저기 좀 놔 주세요.", "가방은 놔 주세요.", "가방은 저기 좀 놔 주세요."),
            // 거둔 말은 되살리지 않는다.
            ("지금 아니 이따 갈게", "이따 갈게.", "이따 갈게."),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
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
    fn a_sentence_started_over_keeps_only_the_new_start() {
        let wrong = wrong(&[
            (
                "선생님께서 숙제를 숙제가 너무 많다고 하셔서 좀 줄이셨대",
                "선생님께서 숙제가 너무 많다고 하셔서 좀 줄이셨대.",
                "선생님께서 숙제가 너무 많다고 하셔서 좀 줄이셨대.",
            ),
            (
                "혹시 시간 되 시간 괜찮으시면 잠깐 통화할 수 있을까요",
                "혹시 시간 괜찮으시면 잠깐 통화할 수 있을까요?",
                "혹시 시간 괜찮으시면 잠깐 통화할 수 있을까요?",
            ),
            ("그 가게가 문을 아 오늘 정기 휴무래", "그 가게가 오늘 정기 휴무래.", "그 가게가 오늘 정기 휴무래."),
            (
                "Can you send me the can you just text me the address",
                "Can you just text me the address?",
                "Can you just text me the address?",
            ),
            ("병원을 병원에 들렀다가 갈게", "병원에 들렀다가 갈게.", "병원에 들렀다가 갈게."),
            ("이거 환 환불도 되나요", "이거 환불도 되나요?", "이거 환불도 되나요?"),
            ("몇 시에 끝나 회의 몇 시에 끝나", "회의 몇 시에 끝나?", "회의 몇 시에 끝나?"),
            ("버스가 버스는 끊겼을 텐데", "버스는 끊겼을 텐데.", "버스는 끊겼을 텐데."),
            ("다음 정거장이 다음 정거장에서 내려야 돼", "다음 정거장에서 내려야 돼.", "다음 정거장에서 내려야 돼."),
            ("Is it is it okay if I leave early", "Is it okay if I leave early?", "Is it okay if I leave early?"),
            // 버린 말이 아니다.
            ("Is it raining is it cold", "Is it cold?", "Is it raining is it cold"),
            ("회사가 회사에서 만든 앱을 팔았어", "회사에서 만든 앱을 팔았어.", "회사가 회사에서 만든 앱을 팔았어"),
            ("편지를 편지가 든 봉투에 넣어 줘", "편지가 든 봉투에 넣어 줘.", "편지를 편지가 든 봉투에 넣어 줘"),
            ("친구를 친구한테 소개했어", "친구한테 소개했어.", "친구를 친구한테 소개했어"),
            ("안 안경은 두고 와", "안경은 두고 와.", "안 안경은 두고 와"),
            ("안 가 형은 안 가", "형은 안 가.", "안 가 형은 안 가"),
            ("에이 동 앞으로 와", "동 앞으로 와.", "에이 동 앞으로 와"),
            ("친구가 친구를 소개해 줬어", "친구를 소개해 줬어.", "친구가 친구를 소개해 줬어"),
            ("우유를 음 사 와", "사 와.", "우유를 사 와."),
            ("I want to um go home", "Go home.", "I want to um go home"),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_name_said_in_full_at_the_end_takes_its_place() {
        let wrong = wrong(&[
            ("사진 보내 줘 어제 찍은 사진", "어제 찍은 사진 보내 줘.", "어제 찍은 사진 보내 줘."),
            ("표 끊었어 기차표", "기차표 끊었어.", "기차표 끊었어."),
            ("우산을 챙겨 큰 우산", "큰 우산을 챙겨.", "큰 우산을 챙겨."),
            ("서류 좀 뽑아 주세요 내일 회의 서류", "내일 회의 서류 좀 뽑아 주세요.", "내일 회의 서류 좀 뽑아 주세요."),
            // 다른 것이거나, 덧붙인 말이 빠지거나, 고쳐 말한 것이다.
            ("사진 보내 줘 어제 찍은 영상", "어제 찍은 영상 보내 줘.", "사진 보내 줘 어제 찍은 영상"),
            ("서류 뽑아 줘 내일 회의 서류", "서류 뽑아 줘.", "서류 뽑아 줘 내일 회의 서류"),
            ("표 끊었어 기차표 말고 버스표", "버스표 끊었어.", "표 끊었어 기차표 말고 버스표"),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_sentence_broken_off_and_said_again_from_the_same_word_is_left_out() {
        let wrong = wrong(&[
            ("차가 너무 막 차가 막혀서 늦을 것 같아", "차가 막혀서 늦을 것 같아.", "차가 막혀서 늦을 것 같아."),
            ("저는 괜찮 저는 아무 때나 괜찮습니다", "저는 아무 때나 괜찮습니다.", "저는 아무 때나 괜찮습니다."),
            ("집에 가면 집에 도착하면 연락해", "집에 도착하면 연락해.", "집에 도착하면 연락해."),
            (
                "화장실 불이 화장실 전등이 나갔는데 언제 와요",
                "화장실 전등이 나갔는데 언제 와요?",
                "화장실 전등이 나갔는데 언제 와요?",
            ),
            (
                "I think we should I think it's better to leave",
                "I think it's better to leave.",
                "I think it's better to leave.",
            ),
            ("그 영화 재밌 그 영화 생각보다 재밌더라", "그 영화 생각보다 재밌더라.", "그 영화 생각보다 재밌더라."),
            (
                "혹시 주문을 혹시 어제 주문한 거 취소되나요",
                "혹시 어제 주문한 거 취소되나요?",
                "혹시 어제 주문한 거 취소되나요?",
            ),
            ("이번에 이번 주는 바빠서 못 가", "이번 주는 바빠서 못 가.", "이번 주는 바빠서 못 가."),
            // "약을"은 뒤에 없는 말이라 남긴다.
            (
                "병원에서 약을 병원에서 하루 세 번 먹으래",
                "병원에서 하루 세 번 먹으래.",
                "병원에서 약을 하루 세 번 먹으래.",
            ),
            ("회사에 회사 차로 갔어", "회사 차로 갔어.", "회사에 회사 차로 갔어"),
            // 늘어놓았거나 맺은 말이다.
            ("빵에 잼을 빵에 버터를 발라 줘", "빵에 버터를 발라 줘.", "빵에 잼을 빵에 버터를 발라 줘"),
            ("내일 회의 내일 발표 둘 다 있어", "내일 발표 둘 다 있어.", "내일 회의 내일 발표 둘 다 있어"),
            ("민수는 밥 먹고 민수는 집에 갔어", "민수는 집에 갔어.", "민수는 밥 먹고 민수는 집에 갔어"),
            (
                "신청서를 보내 드렸으니까 신청서를 채워서 주세요",
                "신청서를 채워서 주세요.",
                "신청서를 보내 드렸으니까 신청서를 채워서 주세요",
            ),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn what_is_said_again_at_the_end_may_go() {
        let wrong = wrong(&[
            (
                "그 약은 식후에 드셔야 돼요 식후에 드셔야 돼요 그 약은",
                "그 약은 식후에 드셔야 돼요.",
                "그 약은 식후에 드셔야 돼요.",
            ),
            ("회식은 다음 주로 미뤄졌대요 다음 주로", "회식은 다음 주로 미뤄졌대요.", "회식은 다음 주로 미뤄졌대요."),
            (
                "다음 정류장에서 내리면 돼 응 다음 정류장에서",
                "다음 정류장에서 내리면 돼.",
                "다음 정류장에서 내리면 돼.",
            ),
            (
                "We need more chairs for the party we need more chairs",
                "We need more chairs for the party.",
                "We need more chairs for the party.",
            ),
            ("배 안 고파 배", "배 안 고파.", "배 안 고파."),
            // 앞의 말을 되풀이한 것이 아니다.
            ("충전기 좀 빌려줘 네 충전기", "충전기 좀 빌려줘.", "충전기 좀 빌려줘 네 충전기"),
            ("형은 가고 누나는 안 가 형은 안 가", "형은 가고 누나는 안 가.", "형은 가고 누나는 안 가 형은 안 가"),
            (
                "월요일에 만나고 화요일에 쉬자 월요일에",
                "월요일에 만나고 화요일에 쉬자.",
                "월요일에 만나고 화요일에 쉬자 월요일에",
            ),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn who_does_it_comes_back() {
        let wrong = wrong(&[
            ("있잖아 나 다음 달에 부서 옮겨", "다음 달에 부서 옮겨.", "나 다음 달에 부서 옮겨."),
            ("약은 조금씩 조금씩 줄여 보세요", "약은 조금씩 줄여 보세요.", "약은 조금씩 조금씩 줄여 보세요."),
            ("내일 내일 병원 같이 가 줄 수 있어", "내일 병원 같이 가 줄 수 있어?", "내일 병원 같이 가 줄 수 있어?"),
            ("이거 어떻게 여는 거예요", "이거 어떻게 여는 거예요?", "이거 어떻게 여는 거예요?"),
            // 묻는 말인지 모르면 부호를 적지 않는다. 마침표를 붙이면 대답으로 읽힌다.
            ("이따 비 온대 우산 있어", "이따 비 온대. 우산 있어?", "이따 비 온대. 우산 있어"),
            ("그 영화 재밌다던데 그 영화 봤어", "그 영화 재밌다던데 그 영화 봤어?", "그 영화 재밌다던데 그 영화 봤어"),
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
            ("그거 말이야 음 버리지 마.", "버리지 마.", "그거 말이야 버리지 마."),
            (
                "야 그거 알아 그거 그 철수 걔 결혼한대 결혼.",
                "그 철수 걔 결혼한대.",
                "야 그거 알아 그거 그 철수 걔 결혼한대.",
            ),
            (
                "좀 그게 좀 애매하네 나는 가도 되고 안 가도 되고.",
                "나는 가도 되고 안 가도 되고.",
                "애매하네 나는 가도 되고 안 가도 되고.",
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
