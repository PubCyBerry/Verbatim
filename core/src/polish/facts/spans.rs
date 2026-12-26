//! 낱말을 빼기만 한 답에서, 까닭 없이 빠진 말만 제자리에 되살린다.
//!
//! [`restore`](super::restore)는 문장이나 줄을 통째로 되돌리므로, 한 문장으로 길게 말하면 한 군데만 걸려도 나머지 고침이 모두 사라진다.
//! 말한 낱말이 말한 차례대로 남으므로 지어낸 말은 생기지 않는다.

use std::{collections::HashSet, ops::Range};

use super::{
    align::{At, faults, view},
    spare::{describes, is_doing, is_filler, is_person},
    tok::{Tok, read},
};
use crate::{refine::words::split_josa, rewrite::facts::Value};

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
    pick(said, answer, false).map(|(_, text)| text)
}

/// 앞의 말의 자리에 다른 말을 넣어 다시 말한 글에서 앞의 말을 뺀 답이면, 그 답과 뺀 말. "회사 앞에, 회사 근처에 새로 생긴"
///
/// 늘어놓은 말과 모양이 같을 수 있어 조용히 넣지 않는다.
pub fn replaced(said: &str, answer: &str) -> Option<(String, String)> {
    let (gone, text) = pick(said, answer, true)?;
    (letters(&text) == letters(answer) && !gone.is_empty()).then_some((text, gone))
}

/// 뺄 수 있는 묶음을 가장 많이 뺀 답과, 다른 말로 바꿔 말해 뺀 말. `swaps`이면 바꿔 말한 것도 뺀다.
fn pick(said: &str, answer: &str, swaps: bool) -> Option<(String, String)> {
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
    let mut best: Option<(usize, String, Vec<bool>)> = None;
    for kept in found {
        let Some((gone, text)) = settle(&words, &kept, answer, &mut checks, swaps) else { continue };
        if best.as_ref().is_none_or(|(most, ..)| gone > *most) {
            best = Some((gone, text, kept));
        }
    }
    let (_, text, kept) = best?;
    let gone = runs(&kept).into_iter().filter(|run| swaps && swapped(&words, &kept, run)).flatten();
    let gone: Vec<&str> = gone.map(|at| words[at].raw).collect();
    Some((gone.join(" ").trim_end_matches([',', '.', '?', '!', '…']).to_owned(), text))
}

/// 답에 남지 않은 낱말의 묶음들.
fn runs(kept: &[bool]) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for at in (0..kept.len()).filter(|&at| !kept[at]) {
        match runs.last_mut() {
            Some(run) if run.end == at => run.end += 1,
            _ => runs.push(at..at + 1),
        }
    }
    runs
}

/// 받아들인 답에서 빠진, 뜻이 있는 말을 되살린 글. 그런 말이 없으면 `None`이다.
///
/// 되살리면 말하지 않은 문장이 되는 때가 빠졌으면 그 말을 `Err`로 돌려준다. 언제인지가 거꾸로 남은 답이다.
pub fn hold(said: &str, answer: &str) -> Result<Option<String>, String> {
    let words: Vec<Word> = said.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    let one = said.lines().count() == 1 && answer.lines().count() == 1 && super::tok::item(answer).is_none();
    if !one || words.iter().any(|word| word.letters.is_empty()) {
        return Ok(brought_back(said, answer));
    }
    let timed = |at: usize| words[at].letters == "지금" || WHEN.contains(&words[at].letters.as_str());
    let astray = |kept: &Vec<bool>| {
        (0..words.len()).find(|&at| {
            timed(at)
                && !kept[at]
                && needed(&words, kept, at)
                && !fits_back(&words, kept, at)
                && next_of(&words, at).is_some_and(|at| kept[at])
        })
    };
    let found: Vec<Option<usize>> = subsets(&words, &letters(answer)).iter().map(astray).collect();
    // 되풀이한 말은 여러 가지로 맞으므로, 하나라도 말한 문장이면 된다.
    match found.iter().min().copied().flatten() {
        Some(at) => Err(words[at].raw.to_owned()),
        None => Ok(brought_back(said, answer)),
    }
}

fn brought_back(said: &str, answer: &str) -> Option<String> {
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
            !kept[at]
                && needed(&words, kept, at)
                && fits_back(&words, kept, at)
                && (taken_back == 0 || next_of(&words, at).is_some_and(|at| kept[at]))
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
    // "네 그럼 시작할게요"처럼 다른 말의 뒤로 옮겨 적기도 한다.
    let mut spelled = answer.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let kept = links(rest.split_whitespace().next()?) || spelled.by_ref().take(4).any(|word| word == letters(link));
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

/// 빠진 낱말 `at`을 되살려도 말한 문장 그대로인지 여부.
///
/// "지금 청소하자 아 손님 오시네 이따 청소하자"의 답이 "지금 청소하자."이면, "이따"를 되살린 "지금 이따 청소하자."는 말하지 않은 문장이다.
fn fits_back(words: &[Word], kept: &[bool], at: usize) -> bool {
    let before = |at: usize| (0..at).rev().find(|&at| !is_plain_filler(&words[at]));
    let Some(prev) = before(at).filter(|&prev| !kept[prev]) else { return true };
    // 앞의 말이 함께 빠졌으면, 답은 앞 문장이 끝난 곳에서 이어져야 한다.
    let left = (0..prev).rev().find(|&at| kept[at]);
    // "늘리는 거 저는 찬성이에요"의 "거"를 "것에"로 바꿔 적은 답
    let reworded =
        ME.contains(&words[at].letters.as_str()) && !closes(&words[prev]) && left.is_some() && left == before(prev);
    reworded || left.is_none_or(|left| closes(&words[left]))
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
    let me = (0..words.len()).find(|&at| {
        ME.contains(&words[at].letters.as_str()) && needed(words, &kept, at) && fits_back(words, &kept, at)
    });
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
        // "지금 물 끓이고 이따 면 넣어"를 나눈 "2. 면 넣기"의 앞에는 되살려도 말한 그대로다.
        if !firsts.contains(&place) && !fits_back(words, &kept, at) {
            continue;
        }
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
fn ways(words: &[Word], kept: &[bool], run: &Range<usize>, swaps: bool) -> Vec<Way> {
    if lists_names(words, kept, run) {
        let swap = Way { part: run.clone().collect(), excused: true };
        return if swaps && swapped(words, kept, run) { vec![swap] } else { Vec::new() };
    }
    // 끝에서 앞의 말을 다시 한 것과, 버리고 새로 시작한 말은 대답이나 하는 사람이 들어 있어도 뺄 수 있다.
    if ends_again(words, kept, run)
        || starts_over(words, kept, run)
        || breaks_off(words, kept, run)
        || cut_off(words, kept, run)
        || swaps && swapped(words, kept, run)
    {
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
    const HEMS: [&str; 18] = [
        "음", "어", "그", "뭐", "뭐지", "뭐냐", "뭐더라", "뭐랄까", "이제", "막", "좀", "그러니까", "그니까", "저기", "있잖아", "있잖아요", "그게", "그냥",
    ];
    let hems = |at: usize| HEMS.contains(&words[at].letters.as_str());
    // "그 상자를"의 "그"와 "뭐 먹을까"의 "뭐"는 군말이 아닐 수 있다.
    let points = |at: usize| ["그", "뭐"].contains(&words[at].letters.as_str()) && at + 1 < run.end && !hems(at + 1);
    let part: Vec<usize> = run.clone().filter(|&at| hems(at) && !points(at)).collect();
    // "나 그 저기 어제", "그 뭐냐"는 할 말을 찾은 것이다. "저기 좀 놔 주세요"의 "저기"는 곳을 말한 것이다.
    let next = |at: usize| words.get(at + 1).and_then(|word| read(word.raw).into_iter().next());
    let excused = part.windows(2).any(|pair| {
        let after = next(pair[1]);
        // "그 저기 있는 상자"의 "저기"는 곳을 말한 것이고, "저기 그 내일"의 "그"는 때를 꾸미지 않는다.
        let points = after.as_ref().is_some_and(describes);
        let timed = after.is_some_and(|tok| matches!(tok.value, Some(Value::Day(_) | Value::Time { .. })));
        let pair = [pair[0], pair[1]].map(|at| words[at].letters.as_str());
        pair == ["그", "저기"] && !points
            || pair == ["저기", "그"] && timed
            || pair.iter().any(|word| ["뭐지", "뭐냐", "뭐더라", "뭐랄까"].contains(word))
    });
    // 길게 빠진 말은 군말을 가려도 모델의 답과 멀어진다.
    let short = run.len() - part.len() < 3 && !run.clone().any(|at| words[at].raw.ends_with(['.', '?', '!']));
    let fillers = (short && !part.is_empty() && (excused || part.len() < run.len())).then_some(Way { part, excused });
    ways.chain(fillers).collect()
}

/// 빼도 되는 묶음만 뺀 글과, 뺀 낱말의 수.
fn settle(words: &[Word], kept: &[bool], answer: &str, checks: &mut usize, swaps: bool) -> Option<(usize, String)> {
    let runs = runs(kept);
    // 고쳐 말한다는 신호를 따른 답은 어디까지 거둔 것인지 따로 본다.
    #[rustfmt::skip]
    const TURNS: [&str; 22] = [
        "아니", "아니다", "아니야", "아냐", "아니요", "아뇨", "취소", "정정", "잠깐만", "잠깐만요", "잠시만요", "말고", "됐다", "됐어", "하다가", "no", "nope", "wait", "sorry", "actually", "scratch", "instead",
    ];
    if runs.iter().flat_map(Range::clone).any(|at| TURNS.contains(&words[at].letters.as_str())) {
        return None;
    }
    // 묶음마다 뺄 방법을 큰 것부터 하나씩 시험한다. 마지막은 모두 되살리는 것이다.
    // "Meet me at the library. Oh, the library closes at five."에서 ". Oh, the library"를 되풀이로 빼면 두 문장이 하나로 붙는다.
    let apart = |way: &Way| {
        way.part.first().zip(way.part.last()).is_none_or(|(&from, &to)| stays_inside(words, &(from..to + 1)))
    };
    let ways: Vec<Vec<Way>> =
        runs.iter().map(|run| ways(words, kept, run, swaps).into_iter().filter(apart).collect()).collect();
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
            // 영어는 조사가 없어, 되풀이한 이름을 빼고 뒤의 말만 되살리면 두 문장이 하나로 붙는다. "Meet me at the library closes at five"
            let spoken = |at: usize| words[at].letters.is_ascii() && !is_plain_filler(&words[at]);
            let back = (0..words.len()).any(|at| !kept[at] && !out[at] && spoken(at));
            // "I I think"의 "I"는 더듬은 것이다. "Call Tom, Tom is asleep"의 "Tom"은 두 문장에 있다.
            const SHORT: [&str; 12] = ["i", "we", "you", "he", "she", "it", "they", "the", "a", "to", "is", "and"];
            let stutters = |at: usize| {
                let word = words[at].letters.as_str();
                SHORT.contains(&word) && words.get(at + 1).is_some_and(|next| next.letters == word && !out[at + 1])
            };
            if back && (0..words.len()).any(|at| out[at] && spoken(at) && !stutters(at)) {
                return None;
            }
            // 모델이 한 덩어리로 뺀 "약을 할머니가"에서 "할머니가"만 빼고 "약을"을 되살리면, 말하지도 답하지도 않은 "할머니가 약을 병원에 가셨어"가 된다.
            let means = |at: &usize| !words[*at].letters.is_ascii() && !is_plain_filler(&words[*at]);
            let torn = |run: &Range<usize>| {
                run.clone().filter(means).any(|at| out[at]) && run.clone().filter(means).any(|at| !out[at])
            };
            if runs.iter().any(torn) {
                return None;
            }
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
        || closes(part.end - 1) && {
            let before = (0..part.start).rev().find(|&at| !is_plain_filler(&words[at]));
            before.is_none_or(|at| words[at].raw.ends_with(MARKS))
        }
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
    // 때는 두 번 말해도 하나지만 "두 개 두 개"는 네 개일 수 있다.
    let counted = |at: usize| {
        let timed = |value: &Value| matches!(value, Value::Day(_) | Value::Time { .. });
        read(words[at].raw).iter().any(|tok| tok.value.as_ref().is_some_and(|value| !timed(value)))
    };
    let follows = |len: usize| (0..len).all(|i| kept.get(next + i) == Some(&true) && word(said[i]) == word(next + i));
    let doubled = said.len() > 1 && next == run.end && follows(said.len()) && !said.iter().any(|&at| counted(at));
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
    // "이번 주말은 이번 주말에는". 화제를 두 번 말했으므로 조사만 고친 것이다.
    let retopic = same
        && said.len() > 1
        && next < words.len()
        && kept[next]
        && restated_topic(words, last, next)
        && split_josa(word(next)).1.ends_with('는');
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
    // 음성 인식은 "시간 되"를 "시간 돼,"로 적는다. 뒤에서 조건으로 다시 말했으면 묻다가 만 것이다.
    let supposed =
        || word(last) == "돼" && read(words.get(next + 1).map_or("", |word| word.raw)).iter().any(Tok::supposes);
    let broken = said.len() == 2 && word(first) == word(next) && (BROKEN.contains(&word(last)) || supposed());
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
    // "Call the dentist and call the bank"의 앞은 맺은 말이다. "Go to the and go to the bank"는 맺지 못했다.
    let joined = word(last) == "and" && !(last > 0 && OPEN.contains(&word(last - 1)));
    let open = OPEN.contains(&word(last)) && begins && run.len() > 2 && !joined;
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
    // "창문을 좀 창문 좀 닫아 줄래". "친구를 친구 집에 데려다줬어"의 뒤의 "친구"는 집을 꾸민다.
    let bare = said.len() == 1
        && begin == run.end
        && single(first).is_some_and(|tok| matches!(tok.josa(), "을" | "를") && tok.stem() == word(begin))
        && words.get(begin + 1).is_some_and(|word| {
            word.letters == "좀" || read(word.raw).iter().all(|tok| tok.is_verb() || tok.is_surely_verb())
        });
    let points = said.len() == 1
        && begin == run.end
        && ["이번", "다음", "지난번", "저번"].contains(&word(begin))
        && single(first).is_some_and(|tok| tok.stem() == word(begin) && !tok.josa().is_empty());
    // "I was going to we should probably book"
    let to = begins && last + 1 == run.end && said.len() > 2 && word(last) == "to";
    let to = to && {
        // "I'll"
        let subject = words[begin].raw.split(['\'', '’']).next().unwrap_or_default().to_lowercase();
        ["we", "i", "he", "she", "they"].contains(&subject.as_str())
    };
    retopic
        || to
        || points
        || bare
        || doubled
        || swaps
        || stutters
        || asked
        || broken
        || dropped
        || twice
        || anew
        || opens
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
        || (run.start..next - 1).any(|at| words[at].raw.ends_with(MARKS))
    {
        return false;
    }
    // 음성 인식은 끊긴 말의 뒤에도 부호를 붙인다. "저는 괜찮. 저는 아무 때나"
    let marked = words[next - 1].raw.ends_with(MARKS);
    if marked && !word(next - 1).is_ascii() && finished(&words[next - 1]) {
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
        const OPEN: [&str; 18] = [
            "should", "could", "would", "want", "was", "were", "the", "a", "an", "to", "my", "your", "of", "for",
            "and", "with", "is", "are",
        ];
        let joined = word(last) == "and" && !OPEN.contains(&word(last - 1));
        return begins_at(words, run.start)
            && OPEN.contains(&word(last))
            && !joined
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
    let ending = |tok: &Tok| LINKS.into_iter().find(|tail| tok.core.ends_with(tail) && tok.is_verb());
    // "내가 먼저 가서 내가 가서"의 "먼저"는 뒤에 없는 말이다.
    let whole = rest[..rest.len() - 1].iter().all(|&at| later.iter().any(|tok| tok.core == word(at)));
    // "내일 가면 내일 오면 연락할게"
    let dated = said[..len].iter().any(|&at| read(words[at].raw).iter().any(|tok| tok.value.is_some()));
    let again = whole && !dated && ending(&end).is_some() && later.iter().find_map(ending) == ending(&end);
    // "화장실 불이 화장실 전등이", "회사 앞에 회사 근처에"
    // "책상 위에 책상 밑에 다 찾아봐"는 늘어놓은 것이다.
    let all = later.iter().any(|tok| tok.is(&["다", "둘", "모두", "전부", "각각"]));
    let place = !all && !end.is_verb() && matches!(end.josa(), "이" | "가" | "에") && begin.josa() == end.josa();
    // "재밌"의 받침은 지난 일을 말한 것이 아니다.
    let past = rest.iter().any(|&at| read(words[at].raw).iter().any(Tok::past));
    // 부호로 끊었으면 늘어놓은 것일 수 있다. [`swapped`]가 본다.
    let linked = LINKS.iter().any(|tail| word(last).ends_with(tail)) && word(last) != "하려고";
    // "어제 산, 어제 사 온 귤이". "화장실 불, 화장실 환풍기"의 "불"은 이름이다.
    let syllable = |c: Option<char>| c.filter(|c| ('가'..='힣').contains(c)).map(|c| (c as u32 - 0xac00) / 28);
    let bare = syllable(word(last).chars().last());
    // "비가 올. 비가 많이 오면"의 "올"은 "오면"을 말하다 만 것이다.
    let marks = |tok: Option<Tok>| tok.is_none_or(|tok| !tok.josa().is_empty());
    let resumed = || {
        said[..said.len() - 1].iter().any(|&at| marks(single(at)))
            && later.iter().take(3).any(|tok| syllable(tok.core.chars().next()) == bare && tok.josa().is_empty())
    };
    cut || !past
        && (how && !marked || open && (!marked || resumed()) || again && !(marked && linked) || place && !marked)
}

/// 말끝에 붙는 부호.
const MARKS: [char; 5] = [',', '.', '?', '!', '…'];

/// 뒤의 말로 이어지는 말끝.
const LINKS: [&str; 5] = ["면", "서", "는데", "니까", "려고"];

/// 부호를 떼고 보아도 문장을 맺은 말인지 여부. "먹었어."는 맺었고 "괜찮.", "하려고."는 맺지 않았다.
fn finished(word: &Word) -> bool {
    let bare = Word { raw: word.raw.trim_end_matches(MARKS), letters: word.letters.clone() };
    let links = LINKS.iter().any(|tail| word.letters.ends_with(tail));
    // "재밌"은 "재밌더라"를 말하다 만 것이다.
    let last = word.letters.chars().last().filter(|c| ('가'..='힣').contains(c));
    let broken = last.is_some_and(|c| (c as u32 - 0xac00) % 28 == 20);
    let ends = closes(&bare) || word.letters.ends_with(['혀', '켜', '려']);
    ends && !links && !broken && word.letters.chars().count() > 1
}

/// 같은 아이를 가리키는 말.
const KIDS: [&str; 4] = ["아이", "애", "애기", "아기"];

/// 조사만 다를 수 있는 같은 이름인지 여부.
fn alike(a: &Word, b: &Word) -> bool {
    let (one, other) = (read(a.raw), read(b.raw));
    let ([one], [other]) = (&one[..], &other[..]) else { return false };
    let named = |tok: &Tok| tok.value.is_none() && !tok.is_verb() && !tok.stem().is_empty();
    a.letters == b.letters
        || named(one)
            && named(other)
            && (one.stem() == other.stem() || KIDS.contains(&one.stem()) && KIDS.contains(&other.stem()))
}

/// 이어진 두 영어 문장을 하나로 붙인 문장이 있는지 여부. "Meet me at the library. The library closes at five."와
/// "Meet me at the library closes at five."
///
/// 한국어는 조사와 말끝이 달라 [`faults`]가 막는다.
pub fn splices(said: &str, answer: &str) -> bool {
    let sentences = |text: &str| -> Vec<Vec<String>> {
        let parts = text.split_inclusive(['.', '?', '!', '\n']).map(|part| part.split_whitespace().map(letters));
        parts
            .map(|part| part.filter(|word| !word.is_empty()).collect::<Vec<_>>())
            .filter(|part| !part.is_empty())
            .collect()
    };
    let (old, new) = (sentences(said), sentences(answer));
    old.windows(2).any(|pair| {
        let [one, two] = pair else { return false };
        let Some(name) = one.last().filter(|name| name.is_ascii()) else { return false };
        // "Oh, the library closes"
        // "Order ten chairs. Actually make it twelve chairs."처럼 그 이름으로 끝난 문장은 앞의 것을 고친 것이다.
        if !two[..two.len() - 1].iter().take(5).any(|word| word == name) {
            return false;
        }
        new.iter().filter(|joined| *joined != one && *joined != two).any(|joined| {
            (one.len().saturating_sub(2).max(1)..=one.len()).any(|end| {
                let rest = joined.strip_prefix(&one[..end]).filter(|rest| !rest.is_empty());
                rest.is_some_and(|rest| two.ends_with(rest))
            })
        })
    })
}

/// 말하는 사람을 넓혀 다시 말한 짝.
const WIDER: [(&str, &str); 4] = [("제가", "저희가"), ("내가", "우리가"), ("저는", "저희는"), ("나는", "우리는")];

/// "제가 저희가 내일까지"에서 "제가"만 빠졌는지 여부. 온전한 말일 수도 있어 조용히 받지 않는다.
pub fn drops_doer(said: &str, answer: &str) -> bool {
    let spelled = |text: &str| -> Vec<String> { text.split_whitespace().map(letters).collect() };
    let new = spelled(answer);
    spelled(said).windows(2).any(|pair| {
        let known = WIDER.contains(&(pair[0].as_str(), pair[1].as_str()));
        known && !new.contains(&pair[0]) && new.contains(&pair[1])
    })
}

/// `word`가 `tok`에서 조사를 뗀 이름인지 여부. "회의"와 "휴가"는 조사가 붙은 것으로, "보일러"는 동사로 읽지만 "회의를", "휴가를", "보일러가"가 있으면 이름이다.
fn is_stem(word: &str, tok: &Tok) -> bool {
    tok.value.is_none() && !tok.josa().is_empty() && tok.stem() == word
}

/// [`alike`]에, 이름의 끝을 조사나 동사로 읽는 것까지 본 것. 조용히 받는 쪽에서는 막을 때만 쓴다.
fn renames(a: &Word, b: &Word) -> bool {
    let stem = |word: &Word, twin: &Word| read(twin.raw).first().is_some_and(|tok| is_stem(&word.letters, tok));
    alike(a, b) || stem(a, b) || stem(b, a)
}

/// 낱말 `word`의 조사. 같은 이름에 조사가 붙은 `twin`이 있으면 이름의 끝을 조사로 읽지 않는다.
fn josa(word: &Word, twin: &Word) -> String {
    if read(twin.raw).first().is_some_and(|tok| is_stem(&word.letters, tok)) {
        return String::new();
    }
    read(word.raw).first().map(|tok| tok.josa().to_owned()).unwrap_or_default()
}

/// 부호로 끊은 앞의 토막 `run`과, 같은 이름부터 다시 시작한 뒤의 문장.
struct Opening {
    /// 토막의 낱말. 군말은 뺀다.
    said: Vec<usize>,
    /// 뒤의 문장에 남은 낱말.
    later: Vec<usize>,
    marked: bool,
}

fn opening(words: &[Word], kept: &[bool], run: &Range<usize>) -> Option<Opening> {
    let filler = |at: usize| is_plain_filler(&words[at]);
    let said: Vec<usize> = run.clone().filter(|&at| !filler(at)).collect();
    let inner = (run.start..run.end - 1).any(|at| words[at].raw.ends_with(MARKS));
    let begins = (0..run.start).rev().find(|&at| !filler(at)).is_none_or(|at| words[at].raw.ends_with(MARKS));
    let one = |next: &Word| {
        let pair = (words[said[0]].letters.as_str(), next.letters.as_str());
        alike(&words[said[0]], next) || matches!(pair, ("제가", "저희가") | ("내가", "우리가"))
    };
    let again = said.len() == 1 && words.get(run.end).is_some_and(one);
    if run.end >= words.len() || said.is_empty() || said.len() > 6 || inner || !begins && !again {
        return None;
    }
    let end = (run.end..words.len()).find(|&at| begins_at(words, at + 1)).unwrap_or(words.len() - 1);
    let later: Vec<usize> = (run.end..=end.min(run.end + 8)).filter(|&at| kept[at] && !filler(at)).collect();
    // "동생이, 동생 친구가 왔어"의 뒤의 "동생"은 친구를 꾸민다.
    let bare = |at: usize| read(words[at].raw).iter().all(|tok| tok.josa().is_empty());
    if let [one, two, ..] = later[..]
        && !bare(said[0])
        && bare(one)
        && !bare(two)
        && !said.iter().any(|&at| alike(&words[at], &words[two]))
        // "청소기가 자꾸 청소기 전원이 자꾸"는 고쳐 말한 것이고, "친구가 결혼을, 친구 동생이 결혼을"은 사람이 다르다.
        && !(said.len() > 1
            && !read(words[said[0]].raw).iter().any(is_person)
            && later.iter().any(|&at| words[at].letters == words[said[said.len() - 1]].letters))
    {
        return None;
    }
    Some(Opening { said, later, marked: words[run.end - 1].raw.ends_with(MARKS) })
}

/// "이 앱은 이 앱에서"처럼 화제 `one`에 다른 조사를 붙여 다시 말한 것이 `two`인지 여부.
fn restated_topic(words: &[Word], one: usize, two: usize) -> bool {
    let (one, two) = (split_josa(&words[one].letters), split_josa(&words[two].letters));
    matches!(one.1, "은" | "는") && !two.1.is_empty() && one.0 == two.0
}

/// 하던 말을 맺지 않고 같은 낱말부터 다시 말한 곳에서 앞의 토막을 뺀 글. "문서를 첨부, 문서를 다시 첨부해서 보냅니다."
///
/// 모델의 답 없이 고치므로, 뺀 말이 뒤에 모두 있거나 같은 자리에서 바뀐 것이 분명할 때만 한다.
pub fn trim(text: &str) -> Option<String> {
    let mut trimmed = None;
    // 한 번에 하나씩 뺀다.
    for _ in 0..5 {
        let Some(next) = trim_once(trimmed.as_deref().unwrap_or(text)) else { break };
        trimmed = Some(next);
    }
    trimmed
}

fn trim_once(text: &str) -> Option<String> {
    if text.contains('\n') {
        return None;
    }
    let words: Vec<Word> = text.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    if words.iter().any(|word| word.letters.is_empty()) {
        return None;
    }
    let run = (1..words.len()).find_map(|end| {
        let starts = (end.saturating_sub(6)..end).filter(|&at| at == 0 || words[at - 1].raw.ends_with(MARKS));
        // 입력란을 다루는 스레드에서 부르므로, 부호가 붙었고 같은 말이 다시 나온 곳만 자세히 본다.
        let marked = words[end - 1].raw.ends_with(MARKS);
        let near = &words[end..words.len().min(end + 4)];
        let again =
            |from: usize| words[from..end].iter().any(|word| near.iter().any(|next| next.letters == word.letters));
        starts.filter(|&from| marked && again(from)).map(|from| from..end).find(|run| is_abandoned(&words, run))
    })?;
    let at = |word: &Word| word.raw.as_ptr() as usize - text.as_ptr() as usize;
    let (from, to) = (at(&words[run.start]), at(&words[run.end]));
    let mut rest = text[to..].to_owned();
    if words[run.start].raw.starts_with(|c: char| c.is_ascii_uppercase())
        && rest.starts_with(|c: char| c.is_ascii_lowercase())
    {
        rest[..1].make_ascii_uppercase();
    }
    Some(format!("{}{rest}", &text[..from]))
}

/// 혼자서는 뜻이 없어 뒤의 말이 있어야 하는 부사.
#[rustfmt::skip]
const ADVERBS: [&str; 14] =
    ["너무", "자꾸", "아직", "다시", "빨리", "벌써", "이미", "많이", "계속", "진짜", "정말", "거의", "안", "못"];

const ASKS: [&str; 9] = ["어디", "어떻게", "왜", "언제", "누구", "누가", "뭐", "무슨", "얼마"];

/// 부호로 끊은 토막 `run`이 버린 말인지 여부.
///
/// 모델의 답도 알림도 없이 빼므로, 낱말이 도중에 끊겼거나 토막의 말이 바로 뒤에 모두 그대로 있을 때만 그렇다고 본다.
fn is_abandoned(words: &[Word], run: &Range<usize>) -> bool {
    let kept: Vec<bool> = (0..words.len()).map(|at| !run.contains(&at)).collect();
    let word = |at: usize| words[at].letters.as_str();
    let Some(Opening { said, later, marked }) = opening(words, &kept, run) else { return false };
    let (last, led) = (said[said.len() - 1], said.len() - 1);
    // "사과 하나, 사과 주스 하나"처럼 사이에 다른 말이 끼지 않고 처음부터 이어져야 한다.
    let along = later.len() > said.len() && said[..led].iter().zip(&later).all(|(a, b)| word(*a) == word(*b));
    if !marked || !along {
        return false;
    }
    if word(last).is_ascii() {
        // "I can. I can do it."의 "I can."은 온전한 대답이다.
        // "Do you want to?"와 "Take one,"도 온전한 말일 수 있다.
        const OPEN: [&str; 9] = ["the", "a", "an", "is", "are", "was", "there", "my", "your"];
        return led > 0
            && words[last].raw.ends_with(',')
            && OPEN.contains(&word(last))
            && word(last) == word(later[led]);
    }
    let toks = |at: usize| read(words[at].raw);
    let marks = |at: usize| toks(at).iter().any(|tok| !tok.josa().is_empty());
    if LINKS.iter().any(|tail| word(last).ends_with(tail)) || finished(&words[last]) || is_whole_verb(word(last)) {
        return false;
    }
    let near = || later[led..].iter().copied().take(3).enumerate();
    // "문서를 첨부, 문서를 다시 첨부해서", "비가 올. 비가 많이 오면"
    let root = |c: Option<char>| c.filter(|c| ('가'..='힣').contains(c)).map(|c| (c as u32 - 0xac00) / 28);
    let single = word(last).chars().count() == 1;
    let coda = word(last).chars().last().filter(|c| ('가'..='힣').contains(c)).map_or(0, |c| (c as u32 - 0xac00) % 28);
    // "재밌", "없", "괜찮"으로 끝나는 이름은 없다.
    let broken = matches!(coda, 6 | 18 | 20);
    let stands = led > 0 && said[..led].iter().any(|&at| marks(at) || toks(at).iter().any(|tok| tok.value.is_some()));
    let cut = (broken || stands)
        && near().any(|(_, at)| {
            let (now, begun) = (word(at), word(at).strip_prefix(word(last)));
            let acts = toks(at).iter().any(|tok| tok.is_verb() || tok.is_surely_verb() || tok.requests());
            // "일찍 가, 일찍 가야 자리 있어"
            let turns = toks(at).iter().any(Tok::supposes) || now.ends_with(['야', '도']) || now.ends_with("니까");
            let resumed =
                single && matches!(coda, 4 | 8) && root(now.chars().next()) == root(word(last).chars().next());
            !turns && begun.is_some_and(|rest| !rest.is_empty()) && acts || resumed && now != word(last) && !marks(at)
        });
    // "고양이가 밥을, 고양이가 어제부터 밥을 안 먹어"
    let same = near().any(|(gap, at)| {
        let before = at.checked_sub(1).map(toks).unwrap_or_default();
        // "우리 형이, 우리 작은 형이"의 "작은"은 다른 사람을 말한다.
        let plain = gap == 0
            || before
                .iter()
                .all(|tok| tok.value.is_some() || !tok.josa().is_empty() && !describes(tok) || tok.is(&ADVERBS));
        // "왜? 왜 안 와?"는 두 번 물은 것이다.
        let loose = led > 0 && (ADVERBS.contains(&word(last)) || ASKS.contains(&word(last)));
        // "조금만, 조금만 더 기다려 줘"처럼 낱말 하나를 되풀이한 것은 힘주어 말한 것일 수 있다.
        plain && word(at) == word(last) && (marks(last) && led > 0 || loose)
            || loose && ASKS.contains(&word(last)) && gap == 0 && word(at).starts_with(word(last))
    });
    cut || same
}

/// "가", "사"처럼 한 글자로 온전히 시키거나 말하는 동사인지 여부.
pub fn is_whole_verb(word: &str) -> bool {
    #[rustfmt::skip]
    const VERBS: [&str; 26] = [
        "가", "와", "사", "자", "봐", "해", "써", "줘", "꺼", "켜", "내", "타", "놔", "둬", "빼", "떠", "서", "펴", "쳐", "져", "깨", "나", "돼", "커", "매", "펴",
    ];
    VERBS.contains(&word)
}

/// 부호로 끊은 앞의 토막에 있던 말이 뒤의 문장에 모두 있는지 여부. "이거 어떻게? 이거 환불은 어디서 해요?"
fn cut_off(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    let Some(Opening { said, later, marked }) = opening(words, kept, run) else { return false };
    let (first, last) = (said[0], said[said.len() - 1]);
    let begins = later.iter().take(2).any(|&at| alike(&words[first], &words[at]));
    // "아이가 자꾸 애가 밤에"
    let renamed = begins && later.iter().all(|&at| words[at].letters != words[first].letters) && said.len() > 1 && {
        read(words[first].raw).first().is_some_and(|tok| KIDS.contains(&tok.stem()))
    };
    // "청소기가 자꾸 청소기 전원이 자꾸 꺼져요"
    let twice = said.len() > 1
        && later.first().is_some_and(|&at| alike(&words[first], &words[at]))
        && !finished(&words[last])
        // "형이 계속 형 친구가 계속 부른다고"
        && !read(words[first].raw).iter().any(is_person)
        && later.iter().any(|&at| words[at].letters == words[last].letters)
        && said.iter().all(|&at| later.iter().any(|&other| alike(&words[at], &words[other])));
    if !begins || !marked && !renamed && !twice || words[last].letters.is_ascii() {
        return false;
    }
    // "이 반은, 이 반에서 제일 시끄러워"는 두 번 시작한 말이 아니다.
    let topic = split_josa(&words[last].letters);
    let placed = |&at: &usize| {
        let other = split_josa(&words[at].letters);
        other.0 == topic.0 && ["에서", "에", "라서", "이라서"].contains(&other.1)
    };
    if matches!(topic.1, "은" | "는" | "이" | "가") && later.iter().any(placed) {
        return false;
    }
    begins && said.iter().all(|&at| covered(words, &later, at, at == last)) && {
        // "문 열어. 문 열어 놓으면 안 돼."
        let turns = |at: &usize| read(words[*at].raw).iter().any(|tok| tok.denies() || tok.supposes());
        let past = read(words[last].raw).iter().any(Tok::past);
        !finished(&words[last]) || !past && !later.iter().any(turns)
    }
}

/// "아이스크림 하나, 아이스크림 케이크 하나"처럼 쉼표로 끊은 토막이 조사 없는 이름뿐이고, 뒤에 그대로 이어지지 않는지 여부.
fn lists_names(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    let Some(Opening { said, later, .. }) = opening(words, kept, run) else { return false };
    // "하나"의 "나"는 조사가 아니고, "민지"는 동사와 끝이 같다.
    let named = |&at: &usize| {
        let last = at == said[said.len() - 1];
        read(words[at].raw).iter().all(|tok| {
            let acts = last && (tok.is_verb() || tok.is_surely_verb());
            tok.value.is_some() || tok.josa().is_empty() && !acts && !tok.core.is_ascii()
        })
    };
    let along = said.iter().zip(&later).all(|(a, b)| words[*a].letters == words[*b].letters);
    said.len() > 1
        && words[run.end - 1].raw.ends_with(',')
        && said.iter().all(named)
        && finished_name(&words[said[said.len() - 1]])
        && !along
}

/// 도중에 끊긴 동사가 아닌 이름이나 수인지 여부. "재밌"과 "괜찮"은 끊긴 것이다.
fn finished_name(word: &Word) -> bool {
    let last = word.letters.chars().last().filter(|c| ('가'..='힣').contains(c));
    !last.is_some_and(|c| matches!((c as u32 - 0xac00) % 28, 6 | 18 | 20))
}

/// 끊긴 토막의 낱말 `at`이 뒤의 문장 `later`에 있는지 여부. `last`이면 토막의 마지막 낱말이라 도중에 끊겼을 수 있다.
fn covered(words: &[Word], later: &[usize], at: usize, last: bool) -> bool {
    let word = words[at].letters.as_str();
    let same = later.iter().any(|&other| alike(&words[at], &words[other]));
    let whole = is_whole_verb(word);
    // "우리 팀, 우리 팀장님"의 "팀장님"은 다른 이름이다.
    let grows = |other: usize| {
        let next = &words[other];
        next.letters.starts_with(word) && {
            let toks = read(next.raw);
            toks.iter().any(|tok| tok.is_verb() || tok.is_surely_verb() || tok.requests())
                || word.chars().count() == 1
                    && at > 0
                    && read(words[at - 1].raw).iter().any(|tok| !tok.josa().is_empty())
        }
    };
    let begun = last && !whole && later.iter().any(|&other| grows(other));
    same || begun
}

/// 뒤에 없지만 혼자서는 뜻이 온전하지 않은 말인지 여부. "이거 어떻게? 이거 환불은 어디서 해요?", "화면이 안, 화면이 자꾸"
fn is_loose(words: &[Word], later: &[usize], at: usize) -> bool {
    let word = words[at].letters.as_str();
    let asks = |at: &usize| ASKS.iter().any(|ask| words[*at].letters.starts_with(ask));
    ADVERBS.contains(&word) || ASKS.contains(&word) && later.iter().any(asks)
}

/// 부호 없이 이어진 토막 `run`의 첫 이름이 바로 뒤에서 다시 나온 것.
struct Again {
    /// 토막의 낱말과 뒤의 낱말. 군말은 뺀다.
    said: Vec<usize>,
    later: Vec<usize>,
    /// 뒤의 처음부터 토막의 낱말이 같은 차례로 다시 나온 수.
    same: usize,
    /// 그 가운데 마지막 낱말의 토막에서의 자리. "그 친구가 하는 얘기가 그 친구 얘기로는"처럼 사이에 다른 말이 있을 수 있다.
    end: usize,
}

fn again(words: &[Word], kept: &[bool], run: &Range<usize>) -> Option<Again> {
    let plain = |at: &usize| !is_plain_filler(&words[*at]);
    let said: Vec<usize> = run.clone().filter(plain).collect();
    let later: Vec<usize> = (run.end..words.len()).filter(|&at| kept[at]).filter(plain).take(8).collect();
    let mut ends: Vec<usize> = Vec::new();
    for &at in &later {
        let from = ends.last().map_or(0, |end| end + 1);
        // 첫 낱말은 토막의 처음과 같아야 한다.
        let to = if ends.is_empty() { said.len().min(1) } else { said.len() };
        let Some(end) = (from..to).find(|&end| renames(&words[said[end]], &words[at])) else { break };
        ends.push(end);
    }
    let same = ends.len();
    let whole = !run.clone().any(|at| words[at].raw.ends_with(MARKS));
    (whole && same > 0 && said.len() < 7 && later.len() > same).then(|| Again {
        said,
        later,
        same,
        end: ends[same - 1],
    })
}

/// 다시 나온 이름이 조사 없이 뒤의 다른 이름을 꾸미는지 여부. "동생한테 동생 옷 좀 갖다줘"의 앞의 "동생한테"는 버린 말이 아니다.
fn owns(words: &[Word], Again { said, later, same, end }: &Again) -> bool {
    let (first, again) = (&words[said[*end]], &words[later[same - 1]]);
    // "모임에서 모임 끝나고", "산 거를 산 거 중에"
    const AFTER: [&str; 10] = ["끝나고", "끝나면", "끝나서", "중에", "중에서", "때", "때문에", "전에", "후에", "뒤에"];
    let next = &words[later[*same]];
    let acts = is_whole_verb(&next.letters) || read(next.raw).iter().any(|tok| tok.is_verb() || tok.is_surely_verb());
    // "거실 불을 거실 불 좀 꺼 줘", "할머니께 할머니 댁에"
    let apart = words.get(later[same - 1] + 1).is_some_and(is_plain_filler)
        || next.letters.starts_with('댁') && matches!(&*josa(first, again), "께" | "한테" | "에게");
    // "회의를 지금 회의 중이라". "친구 중이염 약"의 "중이염"은 다른 이름이다.
    const BUSY: [&str; 9] =
        ["중", "중이라", "중이라서", "중인", "중이야", "중이에요", "중이니까", "중이래", "중이래요"];
    let busy = matches!(&*josa(first, again), "을" | "를") && BUSY.contains(&next.letters.as_str());
    !josa(first, again).is_empty()
        && josa(again, first).is_empty()
        && read(words[later[same - 1]].raw).iter().all(|tok| tok.value.is_none())
        && !acts
        && !apart
        // "이번에 이번 주는"
        && !["이번", "다음", "지난번", "저번"].contains(&words[later[same - 1]].letters.as_str())
        && !AFTER.contains(&next.letters.as_str())
        && !busy
}

/// 남의 말을 옮긴 낱말 가운데, 뒤의 이름이 그 일을 하는 사람이라 앞의 이름을 빼도 뜻이 남는 것인지 여부. 옮긴 말이 아니면 참이다.
///
/// "내일 휴가시래요"는 사실을 옮긴 말이고, "언니는 놔두고 먹으래"는 언니가 시킨 말이라 앞의 "언니가"가 있어야 누가 말했는지 안다.
fn states(word: &str) -> bool {
    // 받침이 없는 이름은 "가래"의 "가"처럼 동사로도 읽힌다. 아는 이름이 아니면 시킨 말로 본다.
    const NOUNS: [&str; 13] =
        ["휴가", "무료", "유료", "감기", "공짜", "회의", "반차", "연차", "최고", "여기", "거기", "아파트", "가수"];
    let bare = word.strip_suffix('요').unwrap_or(word);
    if NOT_TOLD.contains(&word) {
        return true;
    }
    if ["다고", "라고", "자고", "냐고", "재", "냬"].iter().any(|tail| bare.ends_with(tail)) {
        return false;
    }
    let Some(stem) = bare.strip_suffix('래') else { return true };
    let stem = stem.strip_suffix('시').unwrap_or(stem);
    // "외근이"와 달리 "약을 먹이래"는 시킨 말이다.
    const VERBS: [&str; 9] = ["먹이", "붙이", "줄이", "높이", "움직이", "보이", "끓이", "숙이", "들이"];
    let named = stem.ends_with('이') && !VERBS.iter().any(|verb| stem.ends_with(verb));
    named || NOUNS.iter().any(|noun| stem.ends_with(noun))
}

/// 꾸밈을 받아도 이름이 아니라 문장을 맺는 말. "자꾸 멈추는 것 같아요"
pub const BOUND: [&str; 7] = ["것", "거", "게", "데", "때", "줄", "지"];

/// 뒤의 이름이 다른 이름을 꾸미는 말의 주어인지 여부. "아이를 아이가 좋아하는 놀이터에 데려가"
///
/// "세탁기를 세탁기가 자꾸 멈추는 것 같아요"의 "것"은 꾸밈을 받는 이름이 아니라 문장을 맺는 말이다.
fn acts_inside(words: &[Word], Again { said, later, same, end }: &Again) -> bool {
    let subject = josa(&words[later[same - 1]], &words[said[*end]]);
    // 다음 문장의 말은 뒤의 이름과 상관없다. "버스가 정류장을 버스가 너무 추워. 에어컨 좀 줄여"
    let closes = |at: usize| words[at].raw.ends_with(['.', '?', '!']);
    let mut inner = later[*same..].windows(2).take(3).take_while(|pair| !closes(pair[0]));
    matches!(&*subject, "이" | "가")
        && inner.any(|pair| {
            let head = words[pair[1]].letters.as_str();
            let bound = BOUND.iter().any(|word| head == *word || split_josa(head).0 == *word);
            let shapes = |at: usize| read(words[at].raw).iter().any(describes);
            // "한 시간 늦어진대"의 "시간"은 끝이 꾸미는 말과 같은 이름이다. 그 뒤에는 이름이 아니라 동사가 온다.
            let acts = read(words[pair[1]].raw).iter().any(|tok| tok.is_verb() || tok.is_surely_verb());
            !bound && !acts && shapes(pair[0]) && !shapes(pair[1])
        })
}

/// "빼고 가재"처럼 옮긴 말과 끝이 같은 이름
const NOT_TOLD: [&str; 5] = ["현재", "소재", "자재", "교재", "존재"];

/// 어떤 사람이 자기 일을 말한 것을 옮겼는지 여부. "형이 형은 안 간다고 했어", "민지가 민지는 그날 바쁘대"
fn quotes(words: &[Word], Again { said, later, same, end }: &Again) -> bool {
    let josa = |at: usize| split_josa(&words[at].letters).1;
    let told = |at: &usize| {
        let word = words[*at].letters.as_str();
        !NOT_TOLD.contains(&word)
            && ["다고", "라고", "자고", "냐고", "대", "대요", "래", "래요", "재", "재요", "냬", "냬요"]
                .iter()
                .any(|tail| word.ends_with(tail))
    };
    matches!(josa(said[*end]), "이" | "가")
        && matches!(josa(later[same - 1]), "은" | "는")
        && later[*same..].iter().any(told)
}

/// 맺지 않은 토막의 첫 이름부터 다시 말했는지 여부. "화분이 화분을 어디로 옮겼는지", "계약금을 언제 계약금은 언제까지"
///
/// "친구가 친구를 데려왔어"처럼 둘 다 필요한 말과 모양이 같으므로 알리지 않고는 빼지 않는다.
fn resumes(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    let Some(found) = again(words, kept, run) else { return false };
    if owns(words, &found)
        || acts_inside(words, &found)
        || keeps_start(words, kept, run)
        || loses_detail(words, kept, run)
    {
        return false;
    }
    let Again { said, later, same, end } = &found;
    let toks = |at: usize| read(words[at].raw);
    let (first, again) = (&words[said[*end]], &words[later[same - 1]]);
    let (one, two) = (josa(first, again), josa(again, first));
    let josa = |at: usize| josa(&words[at], &words[at]);
    // "집에서 집으로"는 떠나는 곳과 가는 곳이고, "이 반은 이 반에서"는 온전한 말이다.
    let leaves = matches!(&*one, "에서" | "부터") && matches!(&*two, "로" | "으로" | "까지" | "에");
    let stays = matches!(&*one, "은" | "는" | "이" | "가") && matches!(&*two, "에서" | "라서" | "이라서");
    // "형이 책을 형이 산 책을"의 뒤의 "형이"는 책을 산 사람이다.
    let modifies = words[said[*end]].letters == words[later[same - 1]].letters
        && toks(later[*same]).iter().any(|tok| describes(tok) && tok.josa().is_empty());
    let both = later.iter().any(|&at| {
        let word = words[at].letters.as_str();
        ["둘", "모두", "전부", "각각", "같이", "함께"].contains(&word) || word.ends_with('씩')
    });
    // "고양이가 고양이를 물었어"는 온전한 말이다. 길거나 여러 낱말을 되풀이했으면 다시 시작한 것일 때가 많다.
    const POINTS: [&str; 12] = ["이", "그", "저", "우리", "저희", "내", "네", "제", "이번", "다음", "지난", "지난번"];
    let content = later[..*same].iter().filter(|&&at| !POINTS.contains(&words[at].letters.as_str())).count();
    let short = content < 2 && later.len() < same + 2;
    // "과장님이 과장님은 내일 휴가시래요"는 고쳐 시작한 말로도 읽힌다.
    let reports = later.iter().any(|&at| !states(&words[at].letters));
    if leaves || stays || modifies || both || short || reports && quotes(words, &found) {
        return false;
    }
    let left = |at: usize| later.iter().any(|&other| renames(&words[at], &words[other]));
    let open = said.iter().all(|&at| {
        // "아까"는 동사와 끝이 같고, "책을 샀는데 책을"의 "샀는데"는 따로 있었던 일이다.
        let acts = finished(&words[at]) || LINKS.iter().any(|tail| words[at].letters.ends_with(tail));
        (left(at) || !acts)
            && toks(at).iter().all(|tok| {
                let place = matches!(tok.josa(), "에" | "에서" | "로" | "으로" | "까지" | "부터" | "한테" | "께");
                !tok.denies() && !tok.requests() && !tok.supposes() && (left(at) || tok.value.is_none() && !place)
            })
    });
    // 이름만 되풀이했으면 앞의 이름에 조사가 있거나, 뒤에 버린 말이 더 있어야 한다. "사과 사과 주스"
    let marked = said[..*same].iter().any(|&at| !josa(at).is_empty());
    // "영화 표를 영화 시간을 좀 알아봐"
    let slot = || {
        let role = |at: usize| match josa(at).as_str() {
            "를" => "을".to_owned(),
            "가" => "이".to_owned(),
            other => other.to_owned(),
        };
        let pair = said.get(*same).zip(later.get(*same));
        pair.is_some_and(|(&a, &b)| !josa(a).is_empty() && role(a) == role(b))
            && said.len() == same + 1
            && end + 1 == *same
    };
    open && (marked || slot())
}

/// 하나를 더할 때도 쓰는 신호 앞에서 맺은 말이 답에서 빠졌으면, 뺀 말과 둘 다 하라는 표시가 뒤에 있는지 여부.
///
/// "아니다"와 달리 "잠깐"과 "아니 근데"는 앞의 말을 거둔 것인지 보탠 것인지 알 수 없다. "거실 불 꺼 줘 아 잠깐 안방 불 꺼 줘"
pub fn pauses(said: &str, answer: &str) -> Option<(String, bool)> {
    const STOPS: [&str; 7] = ["잠깐", "잠깐만", "잠깐만요", "잠시만", "잠시만요", "가만", "wait"];
    const TURNS: [&str; 7] = ["아니", "아니다", "아니야", "아냐", "취소", "정정", "no"];
    const MORE: [&str; 4] = ["근데", "그런데", "그리고", "또"];
    let (old, new) = (read(said), read(answer));
    let left = |tok: &Tok| {
        new.iter().any(|new| super::align::same(tok, new) || !tok.stem().is_empty() && new.stem() == tok.stem())
    };
    // "아니 근데"와 "아니 그리고". "아니다"는 거두는 말이지만 "아니다 그리고"는 하나를 더하는 말이다.
    let adds = |at: usize| {
        let more = |words: &[&str]| old.get(at + 1).is_some_and(|next| next.is(words));
        old[at].is(&["아니"]) && more(&MORE) || old[at].is(&TURNS) && more(&["그리고", "또"])
    };
    (1..old.len()).filter(|&at| old[at].is(&STOPS) || adds(at)).find_map(|at| {
        let from = (0..at).rev().find(|&at| !is_filler(&old[at]))?;
        let next = old.get(at + 1)?;
        // "Oh wait never mind"는 거둔다는 말이다.
        let quits = next.is(&["never", "scratch"]);
        let turned = quits || !adds(at) && (next.is(&TURNS) || old[from].is(&TURNS)) || old[from].is(&STOPS);
        // "2번 출구 잠깐 4번 출구"는 이름만 바꾸었다.
        let last = &old[from];
        let whole = last.closes() || last.requests() || last.promises() || last.is_verb() || last.is_surely_verb();
        // "시간 괜찮으시면 잠깐 통화할 수 있을까요"의 "잠깐"은 짧게라는 뜻이다.
        if turned || !whole || last.supposes() {
            return None;
        }
        // "딸기로 하고 잠깐만 초코로 해 줘"는 한 문장이라 신호의 뒤까지 이어진다.
        let before = super::align::sentence(&old, from).start..from + 1;
        // "그래서"만 빠진 것은 맺은 말이 빠진 것이 아니다.
        let means = |at: usize| super::turn::is_item(&old[at]) || at == from && !old[at].requests();
        let first = before.clone().find(|&at| means(at) && !left(&old[at]))?;
        let dropped = old[first..=from].iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>().join(" ");
        let both = old[at + 1..].iter().enumerate().any(|(near, tok)| {
            near < 2 && tok.is(&["그리고", "또"])
                || tok.is(&["둘", "둘다", "모두", "각각", "both"])
                || ["그것", "그거", "이것", "이거"].contains(&tok.stem()) && matches!(tok.josa(), "까지" | "도")
        });
        Some((dropped.trim_end_matches(MARKS).to_owned(), both))
    })
}

/// 버린 시작을 남기고 가운데를 뺐는지 여부. "고양이가 사료를 고양이 사료에 섞어 줬어"를 "고양이가 사료에 섞어 줬어"로 적으면 누가 했는지가 바뀐다.
///
/// 앞에 남은 말과 같은 이름이 뺀 토막 안에 다른 모양으로 있고 토막의 첫 이름이 바로 뒤에서 다시 나오면, 앞의 말도 버린 것이다.
/// "등산은 아 맞다 등산 취소됐지"처럼 이름 하나만 되풀이한 말은 앞의 것을 남겨도 뜻이 같다.
fn keeps_start(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    // "누나가 이번에 누나는 이번에 못 온대"는 앞뒤가 모두 하는 쪽이고 "형한테 책을 형에게 책을"은 모두 받는 쪽이라 뜻이 바뀌지 않는다.
    let role = |at: usize, twin: usize| match josa(&words[at], &words[twin]).as_str() {
        "이" | "가" | "은" | "는" | "께서" => "가".to_owned(),
        "에게" | "께" => "한테".to_owned(),
        josa => josa.to_owned(),
    };
    let named = |at: usize, other: usize| renames(&words[at], &words[other]) && role(at, other) != role(other, at);
    let spoken: Vec<usize> = run.clone().filter(|&at| !is_plain_filler(&words[at])).collect();
    let Some((&first, rest)) = spoken.split_first() else { return false };
    let again = (run.end..words.len())
        .find(|&at| !is_plain_filler(&words[at]))
        .is_some_and(|next| words[first].letters == words[next].letters || renames(&words[first], &words[next]));
    again
        && (0..run.start)
            .rev()
            .take_while(|&at| !words[at].raw.ends_with(['.', '?', '!']))
            .filter(|&at| kept[at])
            .take(4)
            .any(|at| rest.iter().any(|&other| named(at, other)))
}

/// 자세히 다시 말한 쪽을 뺐는지 여부. "문의를 고객 문의를 제가 정리할게요"를 "문의를 제가 정리할게요"로 적으면 "고객"을 잃는다.
fn loses_detail(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    let same = |at: usize, with: usize| words[at].letters == words[with].letters || renames(&words[with], &words[at]);
    let josa = |at: usize| read(words[at].raw).first().map(|tok| tok.josa().to_owned()).unwrap_or_default();
    // "할머니가 약을 할머니가 병원에 가셨어"의 "약을"은 뒤의 "할머니가"를 꾸미지 않는다. 막으면 되살린 "약을"이 "병원에" 앞에 들어간다.
    let shapes = |at: usize| josa(at).is_empty() || read(words[at].raw).iter().any(describes);
    // "비행기가 두 비행기가 한 시간 늦어진대"의 "두"는 "한"으로 고친 수다.
    let count = |at: usize| ["한", "두", "세", "네", "다섯", "여섯"].contains(&words[at].letters.as_str());
    let recounted = |at: usize| count(at) && (run.end..words.len()).any(|with| kept[with] && count(with));
    let loses = |before: usize, spoken: &[usize], last: usize| {
        same(last, before)
            && spoken.iter().any(|&at| {
                !same(at, before)
                    && shapes(at)
                    && !recounted(at)
                    && !(0..run.start).chain(run.end..words.len()).any(|with| kept[with] && same(at, with))
            })
    };
    let spoken: Vec<usize> = run.clone().filter(|&at| !is_plain_filler(&words[at])).collect();
    let before = (0..run.start).rev().find(|&at| !is_plain_filler(&words[at])).filter(|&at| kept[at]);
    let next = (run.end..words.len()).find(|&at| !is_plain_filler(&words[at])).filter(|&at| kept[at]);
    let earlier = before.zip(spoken.split_last()).is_some_and(|(before, (&last, rest))| loses(before, rest, last));
    // 두 말의 글자가 같으면 앞의 것을 뺐다고 보아도 답이 같다. "저희 집이 저희 동네가"의 "저희"는 꾸미는 말이라 보지 않는다.
    let later = next.zip(spoken.split_first()).is_some_and(|(next, (&first, rest))| {
        words[first].letters == words[next].letters && !josa(first).is_empty() && loses(first, rest, next)
    });
    earlier || later
}

/// 앞의 말을 좁혀 다시 말한 것인지 여부. "관리비가 관리비 고지서가 안 왔어요", "이번 주까지 이번 주 안으로 연락드릴게요"
fn narrows(words: &[Word], Again { said, later, same, end }: &Again) -> bool {
    let tok = |at: usize| read(words[at].raw).into_iter().next();
    let subject = |at: usize| tok(at).is_some_and(|tok| matches!(tok.josa(), "이" | "가"));
    let person = tok(said[*end]).is_some_and(|tok| is_person(&tok));
    let dated = said[..=*end].iter().any(|&at| ["이번", "다음", "지난"].contains(&words[at].letters.as_str()));
    dated || !person && subject(said[*end]) && subject(later[*same])
}

/// 같은 말의 앞에서 활용이 줄기만 남기고 잘렸으면 그 낱말. "널어 둔 깨"를 "널 둔 깨"로 적으면 말이 되지 않는다.
///
/// "갈아 놔라"를 "갈아 놔"로, "두 장이고"를 "두 장"으로 맺은 것은 말이 된다.
pub fn cuts_word(said: &str, answer: &str) -> Option<String> {
    let spelled = |text: &str| -> Vec<String> { text.split_whitespace().map(letters).collect() };
    let (old, new) = (spelled(said), spelled(answer));
    let hangul = |word: &str| word.chars().all(|c| ('가'..='힣').contains(&c));
    // "떼어"와 "개어"는 "떼"와 "개"로 줄여 적는다.
    let shortens = |stem: &str| stem.chars().last().is_some_and(|c| matches!((c as u32 - 0xac00) % 588, 28 | 140));
    let short = |word: &String| !word.is_empty() && hangul(word) && !old.contains(word);
    new.windows(2).filter(|two| short(&two[0]) && !two[1].is_empty()).find_map(|two| {
        let whole = old.windows(2).find(|next| {
            let rest = next[0].strip_prefix(two[0].as_str()).unwrap_or_default();
            next[1] == two[1] && ["어", "아", "여"].contains(&rest) && !(rest == "어" && shortens(&two[0]))
        })?;
        Some(whole[0].clone())
    })
}

/// "두유도", "관리실에도"처럼 하나를 더하는 "도"가 붙은 말인지 여부.
///
/// "물이라도"는 덜 좋은 것을 고른 말이고, "늦더라도"와 "오는데도"는 동사다. "문자라도"와 "바빠도"는 "카메라도", "오빠도"와 모양이 같아 가리지 않는다.
fn adds_one(tok: &Tok) -> bool {
    let even = tok.ends_in(&["이라도", "에라도", "더라도", "는데도"]);
    let acts = tok.is_verb() || tok.is_surely_verb() || tok.supposes();
    tok.josa().ends_with('도') && !even && !acts && !super::unsure::is_named_do(tok)
}

/// 앞에서 말한 것을 "말고", "외에", "빼고"로 다시 부른 글에서 앞의 것이 답에서 빠졌으면, 뺀 말과 하나를 더한다는 표시가 있는지 여부.
///
/// "우유 말고 두유 사 와"는 우유를 물리는 말로도 우유에 더하는 말로도 쓰인다. "아니 우유 말고"처럼 거두는 말이 따로 있으면 물린 것이다.
pub fn recalls(said: &str, answer: &str) -> Option<(String, bool)> {
    let (old, new) = (read(said), read(answer));
    let same = |a: &Tok, b: &Tok| super::align::same(a, b) || !a.stem().is_empty() && a.stem() == b.stem();
    let calls =
        |tok: Option<&Tok>| tok.is_some_and(|tok| tok.starts_in(&["말고"]) || tok.is(&["외에", "외에도", "빼고"]));
    // "우유 말고 두유도 사 와."의 "우유"는 앞에서 말한 우유가 아니다. 되풀이한 낱말은 하나로 센다.
    let count = |toks: &[Tok], name: &Tok| {
        let named =
            |at: usize| same(&toks[at], name) && !toks.get(at + 1).is_some_and(|next| next.core == toks[at].core);
        (0..toks.len()).filter(|&at| named(at) && !calls(toks.get(at + 1))).count()
    };
    let gone = |tok: &Tok| count(&new, tok) < count(&old, tok);
    (2..old.len()).filter(|&at| calls(Some(&old[at]))).find_map(|at| {
        let name = &old[at - 1];
        // "먹지 말고"는 하지 말라는 말이다. "가지 사 와 가지 말고"의 "가지"는 앞에서 말한 이름이다.
        // "도라지 말려 줘"의 "말려"와 "가지 마늘 넣고"의 "마늘"은 하지 말라는 말이 아니다.
        #[rustfmt::skip]
        const STOPS: [&str; 16] = [
            "마", "마라", "마요", "마세요", "마시고", "마십시오", "말고", "말고요", "말자", "말아", "말아요", "말아라", "말라고", "말라니까", "말라", "말게",
        ];
        let stops = |tok: &Tok| tok.is(&STOPS) || tok.starts_in(&["않", "못"]);
        let named = (0..at - 1).any(|i| old[i].stem() == name.core && !stops(&old[i + 1]));
        if name.ends_in(&["지"]) && name.is_verb() && !named {
            return None;
        }
        // "그거 말고"는 바로 앞의 문장에서 말한 것을 부른다.
        let first = if ["그거", "그것", "이거", "이것", "저거"].contains(&name.stem()) {
            super::align::sentence(&old, at - 2)
                .find(|&i| i < at - 1 && super::turn::is_item(&old[i]) && gone(&old[i]))?
        } else {
            (0..at - 1).rev().find(|&i| same(&old[i], name) && gone(&old[i]))?
        };
        let withdrawn = old[first..at].iter().any(|tok| tok.is(&["아니", "아니다", "아니야", "아냐", "취소", "정정"]));
        // "가위 말고 칼 가져와 그리고 테이프도"처럼 받아쓴 글에 부호가 없으면, 모델이 문장을 나눈 곳까지 본다.
        let end = super::align::sentence(&old, at).end;
        let parted = |tok: &Tok| new.iter().any(|new| new.stops() && new.core == tok.core);
        let end = (at + 1..end).find(|&i| parted(&old[i])).map_or(end, |i| i + 1);
        let more = (at..end).any(|i| {
            let tok = &old[i];
            let too = adds_one(tok) || tok.is(&["말고도"]);
            if withdrawn {
                return too && i <= at + 3;
            }
            too || tok.ends_in(&["까지", "마저", "뿐만"]) || tok.is(&["또", "더", "추가로"])
        });
        if withdrawn && !more {
            return None;
        }
        // "빨간 거 하나, 빨간 거 말고"는 "빨간 거"를 다시 부른 말이다.
        let lead =
            (1..=first).take_while(|&n| at - 1 - n > first && old[first - n].core == old[at - 1 - n].core).count();
        let end = super::align::sentence(&old, first).end.min(at - 1 - lead);
        let first = first - lead;
        let dropped: Vec<&str> =
            old[first..end].iter().take_while(|tok| gone(tok)).map(|tok| tok.raw.as_str()).collect();
        Some((dropped.join(" ").trim_end_matches(MARKS).to_owned(), more))
    })
}

/// 앞에서 말한 것에 하나를 더하는 말에서 앞의 것이 빠졌는지 여부. "우유 사 와. 우유 말고 두유도 사 와.", "약 사 와. 약이랑 별개로 파스 사 와."
pub fn drops_other(said: &str, answer: &str) -> bool {
    let (old, new) = (read(said), read(answer));
    // "Not just mom"의 "just"를 군말로 빼면 뜻이 뒤집힌다.
    let only = |toks: &[Tok]| toks.windows(2).filter(|two| two[0].is(&["not"]) && two[1].is(&["just", "only"])).count();
    if only(&new) < only(&old) && new.iter().filter(|tok| tok.is(&["not"])).count() >= only(&old) {
        return true;
    }
    let same = |a: &Tok, b: &Tok| super::align::same(a, b) || !a.stem().is_empty() && a.stem() == b.stem();
    // "소스는 소스 따로 주세요"의 "따로"는 더하는 말이 아니다.
    let beside = |at: usize| {
        old[at].is(&["별개로", "따로"]) && matches!(old[at - 1].josa(), "랑" | "이랑" | "하고" | "과" | "와")
    };
    let apart = (2..old.len()).filter(|&at| beside(at)).any(|at| {
        let kept =
            |i: usize| same(&new[i], &old[at - 1]) && !new.get(i + 1).is_some_and(|next| next.core == old[at].core);
        old[..at - 1].iter().any(|tok| same(tok, &old[at - 1])) && !(0..new.len()).any(kept)
    });
    apart || recalls(said, answer).is_some_and(|(_, more)| more)
}

/// "아니 그리고"에서 "그리고"만 빠지고 남은 "아니"를 뺀 글. 그대로 두면 "아니 식권도 2장 꼭 받자"가 되어 앞의 말을 물리는 것으로 읽힌다.
///
/// 물음 뒤의 "아니"는 대답일 수 있어 두고, 둘 다 남았으면 말한 그대로다. 받아쓴 글에는 물음표가 없을 수 있어 모델의 답 `answer`에서도 본다.
pub fn unpaired(said: &str, answer: &str, text: &str) -> Option<String> {
    let words: Vec<(&str, String)> = said.split_whitespace().map(|raw| (raw, letters(raw))).collect();
    let mut out = text.to_owned();
    let asked: Vec<&str> = answer.split_whitespace().collect();
    let replies = |next: &str| {
        asked.windows(3).any(|near| near[0].ends_with('?') && letters(near[1]) == "아니" && letters(near[2]) == next)
    };
    for at in 1..words.len().saturating_sub(2) {
        if replies(&words[at + 2].1) {
            continue;
        }
        if words[at].1 != "아니" || words[at + 1].1 != "그리고" || words[at - 1].0.ends_with('?') {
            continue;
        }
        let from = |piece: &str| piece.as_ptr() as usize - out.as_ptr() as usize;
        let spoken: Vec<&str> = out.split_whitespace().collect();
        let left = spoken.windows(2).find(|two| letters(two[0]) == "아니" && letters(two[1]) == words[at + 2].1);
        if let Some(range) = left.map(|two| from(two[0])..from(two[1])) {
            out.replace_range(range, "");
        }
    }
    (out != text).then_some(out)
}

/// 자세히 다시 말한 쪽을 뺀 답인지 여부. [`loses_detail`]
pub fn drops_detail(said: &str, answer: &str) -> bool {
    let words: Vec<Word> = said.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    if words.iter().any(|word| word.letters.is_empty()) {
        return false;
    }
    // "마감은 20일입니다. 마감은 22일입니다."의 "20일입니다"는 뒤의 "마감은"을 꾸미지 않고, 같은 화제를 다시 정한 것이다.
    // "음식은 배달시킬게. 음식은 7시쯤 와."는 화제가 같아도 두 가지를 말했다. 다시 정한 말은 끝이 같거나 사이에 까닭이 있다.
    let closes = |at: &usize| words[*at].raw.ends_with(['.', '?', '!']);
    let bare = |at: usize| words[at].letters.trim_start_matches(|c: char| c.is_ascii_digit()).to_owned();
    let ended = |run: &Range<usize>| {
        let topic = matches!(split_josa(&words[run.start].letters).1, "은" | "는");
        let ends: Vec<usize> = run.clone().filter(closes).collect();
        let again = ends.first().is_some_and(|&first| {
            let last = (run.end..words.len()).find(closes).unwrap_or(words.len() - 1);
            let (one, two) = (bare(first), bare(last));
            one.ends_with(&two) || two.ends_with(&one)
        });
        topic && (ends.len() > 1 || again)
    };
    let loses = |kept: &Vec<bool>| runs(kept).iter().any(|run| !ended(run) && loses_detail(&words, kept, run));
    subsets(&words, &letters(answer)).first().is_some_and(loses)
}

/// 뒤의 이름을 꾸미는 말만 남기고 앞의 말을 조용히 뺐는지 여부. "우리 집에서 우리 집 강아지가 제일 커"
pub fn drops_owner(said: &str, answer: &str) -> bool {
    if said.lines().count() != 1 || answer.lines().count() != 1 {
        return false;
    }
    let words: Vec<Word> = said.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    if words.iter().any(|word| word.letters.is_empty()) {
        return false;
    }
    let drops = |kept: &Vec<bool>| {
        runs(kept).iter().any(|run| {
            if keeps_start(&words, kept, run) {
                return true;
            }
            // "청소기가 자꾸 청소기 전원이 자꾸"나 "정 과장님한테 아 정 과장님 휴직 중이시지"는 다시 시작한 것이다.
            run.end < words.len()
                && again(&words, kept, run).is_some_and(|found| {
                    // "지하철이 지하철은 파업이래"의 지하철은 말한 쪽이 아니다.
                    let speaker = || read(words[found.said[found.same - 1]].raw).first().is_some_and(is_person);
                    found.said.len() == found.same
                        && run.len() == found.same
                        && (quotes(&words, &found) && speaker()
                            || acts_inside(&words, &found)
                            || owns(&words, &found) && !narrows(&words, &found))
                })
        })
    };
    let found = subsets(&words, &letters(answer));
    // 되풀이한 말은 뒤의 것이 남은 것을 먼저 찾는다.
    found.first().is_some_and(drops)
}

/// 앞의 토막의 마지막 말을 같은 자리의 다른 말로 바꿔 다시 말했는지 여부. "세탁기 버튼이, 세탁기 전원이", "냉장고에 냉동실에"
fn swapped(words: &[Word], kept: &[bool], run: &Range<usize>) -> bool {
    if !words[run.end - 1].raw.ends_with(MARKS) && resumes(words, kept, run) {
        return true;
    }
    let Some(Opening { said, later, marked }) = opening(words, kept, run) else { return false };
    let single = |at: usize| read(words[at].raw).into_iter().next().filter(|tok| tok.value.is_none());
    let (first, last) = (said[0], said[said.len() - 1]);
    // "Could you send me could you email me the photos"
    if words[last].letters.is_ascii() {
        const WHOM: [&str; 13] =
            ["me", "him", "her", "them", "us", "it", "up", "out", "if", "when", "where", "what", "how"];
        let same = said.iter().zip(&later).take_while(|(a, b)| words[**a].letters == words[**b].letters).count();
        return begins_at(words, run.start)
            && same > 1
            && (1..4).contains(&(said.len() - same))
            && WHOM.contains(&words[last].letters.as_str());
    }
    // "제가 저희가 내일까지"
    let next = later.first().map_or("", |&at| words[at].letters.as_str());
    if said.len() == 1 && WIDER.contains(&(words[last].letters.as_str(), next)) {
        // "내가 우리가 이길 거라고 했잖아"의 "내가"는 말한 사람이다.
        let quotes = |at: usize| ["라고", "다고", "자고", "냐고"].iter().any(|tail| words[at].letters.ends_with(tail));
        return !(run.end..words.len()).any(quotes);
    }
    // "그 식당 맛있. 그 식당 예약이 다 찼대"
    let coda = words[last].letters.chars().last().filter(|c| ('가'..='힣').contains(c));
    let broken = coda.is_some_and(|c| matches!((c as u32 - 0xac00) % 28, 6 | 18 | 20));
    // "화면이 안, 화면이 자꾸 꺼져요"
    let begins = later.first().is_some_and(|&at| alike(&words[first], &words[at]));
    let loose = |at: usize| covered(words, &later, at, at == last) || is_loose(words, &later, at);
    // "회의실을 잡. 회의실 예약해 놨으니까"
    let verbless = words[last].letters.chars().count() == 1
        && !is_whole_verb(&words[last].letters)
        && read(words[last].raw).iter().all(|tok| tok.value.is_none() && tok.josa().is_empty())
        && said.len() > 1
        && split_josa(&words[said[said.len() - 2]].letters).1.ends_with(['을', '를']);
    if marked && begins && said.len() > 1 && (broken || verbless) {
        return true;
    }
    if marked && begins && said.len() > 1 && is_loose(words, &later, last) && said.iter().all(|&at| loose(at)) {
        return true;
    }
    let Some(end) = single(last) else { return false };
    #[rustfmt::skip]
    const TIMES: [&str; 14] = [
        "아침", "점심", "저녁", "낮", "밤", "새벽", "주말", "평일", "나중", "때문", "덕분", "전", "후", "중",
    ];
    let place = |tok: &Tok| matches!(tok.josa(), "에" | "에서") && !TIMES.contains(&tok.stem());
    // "학교 앞에, 학교 뒤에 다 찾아봤어"는 늘어놓은 것이다.
    let both = later.iter().any(|&at| {
        let word = words[at].letters.as_str();
        ["다", "둘", "모두", "전부", "각각", "둘다", "같이", "함께"].contains(&word)
            || word.ends_with('씩')
            || word.starts_with("나눠")
            || word.starts_with("나누")
    });
    if both || finished(&words[last]) && !end.ends_in(&["는데"]) || end.denies() {
        return false;
    }
    // "공항까지 가는데 공항까지 얼마나 걸릴까요". "병원에 가는데 병원에 주차장이 없대"는 할 일을 말한 것이다.
    if said.len() == 2 && end.ends_in(&["는데"]) {
        let asks =
            |at: &usize| ["얼마", "몇", "어떻게", "뭐", "언제"].iter().any(|ask| words[*at].letters.starts_with(ask));
        let same = words[first].letters == later.first().map_or("", |&at| words[at].letters.as_str());
        return same && words[first].letters.ends_with("까지") && (run.end..words.len()).any(|at| asks(&at));
    }
    if said.len() == 1 {
        let next = later.first().and_then(|&at| single(at));
        // "신발이 신발을 환불하려고"
        let thing = next.as_ref().is_some_and(|next| {
            matches!((end.josa(), next.josa()), ("이" | "가", "을" | "를"))
                && end.stem() == next.stem()
                && !is_person(&end)
        });
        // "고양이가 고양이를 물었어"는 온전한 말이다. "어제 산 신발이 신발을 환불하려고"는 앞의 "산"이 꾸미는 말도 이어진다.
        let modified = run.start > 0 && kept[run.start - 1] && read(words[run.start - 1].raw).iter().all(describes);
        if thing {
            return modified || later.len() > 2;
        }
        return later.len() > 2
            && place(&end)
            && next.is_some_and(|next| place(&next) && next.josa() == end.josa() && next.stem() != end.stem());
    }
    // "화장실 불, 화장실 환풍기 꺼 줘"
    let listed = marked
        && words[run.end - 1].raw.ends_with(',')
        && begins
        && later.len() > 2
        && said.len() == 2
        && single(first).is_some_and(|tok| tok.josa().is_empty())
        && end.josa().is_empty()
        && !end.is_verb();
    if listed {
        return true;
    }
    let rest = said[..said.len() - 1].iter().all(|&at| covered(words, &later, at, false));
    let slot =
        later.iter().skip(1).filter_map(|&at| single(at)).any(|tok| {
            !tok.is_verb() && !tok.josa().is_empty() && tok.josa() == end.josa() && tok.stem() != end.stem()
        });
    // "컵이 책상, 컵이 식탁 위에 있어요"
    let subject = single(first).is_some_and(|tok| matches!(tok.josa(), "이" | "가"));
    let named = marked && words[run.end - 1].raw.ends_with(',') && subject && end.josa().is_empty() && !end.is_verb();
    begins && rest && (slot && matches!(end.josa(), "이" | "가" | "에" | "에서") || named)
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
    // "회의 시간을 회의를 좀 늦출 수 있을까요"
    let object = |at: usize| word(at).strip_suffix(['을', '를']);
    let wider = match said[..] {
        [at] if before.is_some_and(|before| before > 0 && kept[before - 1] && object(before).is_some()) => {
            // "책 제목을 책을 다 읽고 적어 줘"의 "책을"은 읽을 것이다.
            let joins = |at: usize| {
                read(words[at].raw).iter().any(|tok| tok.is_verb() && !closes(&words[at]) || tok.ends_in(&["고", "서"]))
            };
            let one = !(at + 1..words.len()).take(5).any(joins);
            one && before.is_some_and(|before| object(at) == Some(word(before - 1)))
        }
        _ => false,
    };
    // "우산 챙겨 우산 오후에 비 온대". 때 앞의 이름은 때를 꾸미지 않는다.
    let timed = after.is_some_and(|at| {
        let tok = read(words[at].raw).into_iter().next();
        tok.is_some_and(|tok| matches!(tok.value, Some(Value::Day(_) | Value::Time { .. })))
    });
    let named = |at: usize| {
        read(words[at].raw).iter().all(|tok| tok.value.is_none() && tok.josa().is_empty() && !tok.is_verb())
    };
    let recalls = match said[..] {
        [at] => {
            timed
                && named(at)
                && before.is_some_and(|before| closes(&words[before]) && !words[before].letters.is_ascii())
                && (at.saturating_sub(4)..at).any(|other| kept[other] && word(other) == word(at))
        }
        _ => false,
    };
    wider || recalls || asks || replies || calls || so || same || opens || echoes(words, kept, &said, after)
}

/// 짧은 말을 사이에 두고 같은 낱말을 되풀이했는지 여부. "서버가 지금 서버가 내려가 있거든", "하얗게 이렇게 하얗게"
fn echoes(words: &[Word], kept: &[bool], said: &[usize], after: Option<usize>) -> bool {
    const BETWEEN: [&str; 12] =
        ["이미", "벌써", "지금", "이제", "아까", "좀", "막", "이렇게", "그렇게", "계속", "너무", "자꾸"];
    const NOUNS: [&str; 6] = ["가게", "무게", "집게", "지게", "성게", "멍게"];
    let [at] = said[..] else { return false };
    let word = words[at].letters.as_str();
    let toks = read(words[at].raw);
    let [tok] = &toks[..] else { return false };
    let marked = !tok.josa().is_empty() || word.ends_with('게') && !NOUNS.contains(&word);
    let twin = |other: &usize| kept[*other] && words[*other].letters == word;
    // "내가 어제 이미 내가 주문했어"
    let light = |at: usize| {
        let timed = |tok: &Tok| tok.josa().is_empty() && matches!(tok.value, Some(Value::Day(_)));
        BETWEEN.contains(&words[at].letters.as_str())
            || read(words[at].raw).iter().all(|tok| is_filler(tok) || timed(tok))
    };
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

    use super::{Word, letters, subsets, trim};
    use crate::polish::{accept, facts::unsure::unsure};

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
            ("", "빨리빨리\n- 준비하고\n- 나와"),
            ("...", "나와."),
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

    /// 음성 인식은 끊긴 말의 뒤에도 부호를 붙인다.
    #[test]
    fn a_broken_start_with_a_mark_is_dropped() {
        let wrong = wrong(&[
            (
                "시간 돼, 시간 괜찮으시면 내일 잠깐 뵐 수 있을까요?",
                "시간 괜찮으시면 내일 잠깐 뵐 수 있을까요?",
                "시간 괜찮으시면 내일 잠깐 뵐 수 있을까요?",
            ),
            ("저는 괜찮. 저는 아무 때나 괜찮습니다.", "저는 아무 때나 괜찮습니다.", "저는 아무 때나 괜찮습니다."),
            ("그 영화 재밌. 그 영화 생각보다 재밌더라.", "그 영화 생각보다 재밌더라.", "그 영화 생각보다 재밌더라."),
            (
                "문서를 첨부, 문서를 다시 첨부해서 보냅니다.",
                "문서를 다시 첨부해서 보냅니다.",
                "문서를 다시 첨부해서 보냅니다.",
            ),
            (
                "아이가 자꾸 애가 밤에 자꾸 깨서 걱정이에요.",
                "애가 밤에 자꾸 깨서 걱정이에요.",
                "애가 밤에 자꾸 깨서 걱정이에요.",
            ),
            ("엄마가 병원에, 엄마가 오늘 병원에 가신대.", "엄마가 오늘 병원에 가신대.", "엄마가 오늘 병원에 가신대."),
            (
                "예약을 하려고. 예약을 취소하려고 하는데요.",
                "예약을 취소하려고 하는데요.",
                "예약을 취소하려고 하는데요.",
            ),
            (
                "차가 너무 막 차가 막혀서 늦을 것 같아",
                "차가 너무 막혀서 늦을 것 같아.",
                "차가 너무 막혀서 늦을 것 같아.",
            ),
            ("창문을 좀 창문 좀 닫아 줄래", "창문 좀 닫아 줄래?", "창문 좀 닫아 줄래?"),
            (
                "I think we should, I think it's better to leave early.",
                "I think it's better to leave early.",
                "I think it's better to leave early.",
            ),
            (
                "이번 주말은 이번 주말에는 집에서 쉴 거야",
                "이번 주말에는 집에서 쉴 거야.",
                "이번 주말에는 집에서 쉴 거야.",
            ),
            (
                "주말에 시간 되면 주말에 시간 되면 같이 영화 보러 갈래",
                "주말에 시간 되면 같이 영화 보러 갈래?",
                "주말에 시간 되면 같이 영화 보러 갈래?",
            ),
            ("우산 챙겨 우산 오후에 비 온대", "우산 챙겨. 오후에 비 온대.", "우산 챙겨. 오후에 비 온대."),
            (
                "혹시 내일 회의 시간을 회의를 좀 늦출 수 있을까요",
                "혹시 내일 회의 시간을 좀 늦출 수 있을까요?",
                "혹시 내일 회의 시간을 좀 늦출 수 있을까요?",
            ),
            (
                "그거는 내가 어제 이미 내가 주문했어",
                "그거는 내가 어제 이미 주문했어.",
                "그거는 내가 어제 이미 주문했어.",
            ),
            ("청소기가 자꾸 청소기 전원이 자꾸 꺼져요", "청소기 전원이 자꾸 꺼져요.", "청소기 전원이 자꾸 꺼져요."),
            (
                "I was going to we should probably book the hotel tonight",
                "We should probably book the hotel tonight.",
                "We should probably book the hotel tonight.",
            ),
            // 뒤에 없는 내용은 남는다.
            ("책 제목을 책을 다 읽고 적어 줘", "책 제목을 다 읽고 적어 줘.", "책 제목을 책을 다 읽고 적어 줘"),
            ("우산 챙겨 우산 꽂이에 있어", "우산 챙겨. 꽂이에 있어.", "우산 챙겨 우산 꽂이에 있어"),
            (
                "형이 계속 형 친구가 계속 부른다고 했어",
                "형 친구가 계속 부른다고 했어.",
                "형이 계속 형 친구가 계속 부른다고 했어",
            ),
            ("내일 가면 내일 오면 연락할게", "내일 오면 연락할게.", "내일 가면 내일 오면 연락할게"),
            ("그 저기 있는 그 상자 좀 가져와", "있는 상자 가져와.", "그 저기 있는 상자 가져와."),
            ("저기 그 내일 회의 몇 시예요", "내일 회의 몇 시예요?", "내일 회의 몇 시예요?"),
            ("점심 먹었어. 점심 먹고 약도 먹었어.", "점심 먹고 약도 먹었어.", "점심 먹었어. 점심 먹고 약도 먹었어."),
            ("컴퓨터 꺼. 컴퓨터 끄면 자료 날아가?", "컴퓨터 끄면 자료 날아가?", "컴퓨터 꺼. 컴퓨터 끄면 자료 날아가?"),
            (
                "예약을 하려고요. 예약을 두 명으로 해 주세요.",
                "예약을 해 주세요.",
                "예약을 하려고요. 예약을 두 명으로 해 주세요.",
            ),
            ("이거 어때? 이거 살까?", "이거 살까?", "이거 어때? 이거 살까?"),
            ("친구를 친구 집에 데려다줬어", "친구 집에 데려다줬어.", "친구를 친구 집에 데려다줬어"),
            ("지갑은 가방에, 지갑 안에 카드 있어.", "지갑 안에 카드 있어.", "지갑은 가방에, 지갑 안에 카드 있어."),
        ]);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_broken_start_is_dropped_without_the_model() {
        for (said, want) in [
            ("차가 없, 차가 없어서 못 가.", "차가 없어서 못 가."),
            ("비가 올. 비가 많이 오면 그냥 집에 있자.", "비가 많이 오면 그냥 집에 있자."),
            (
                "회의 끝났어. 강아지가 밥을, 강아지가 어제부터 밥을 안 먹어.",
                "회의 끝났어. 강아지가 어제부터 밥을 안 먹어.",
            ),
            ("Is there, is there any coffee left?", "Is there any coffee left?"),
            ("문서를 첨부, 문서를 다시 첨부해서 보냅니다.", "문서를 다시 첨부해서 보냅니다."),
            ("저는 괜찮. 저는 아무 때나 괜찮습니다.", "저는 아무 때나 괜찮습니다."),
            ("그 영화 재밌. 그 영화 생각보다 재밌더라.", "그 영화 생각보다 재밌더라."),
            ("어제 산, 어제 사 온 귤이 벌써 물렀어.", "어제 사 온 귤이 벌써 물렀어."),
        ] {
            assert_eq!(trim(said).as_deref(), Some(want), "{said}");
        }
        for said in [
            "사과, 사과 주스, 사과 식초 사 와.",
            "너 먼저 가. 너 먼저 가면 나는 버스 탈게.",
            "전화 줘. 전화 줘도 못 받을 수 있어.",
            "민수 와? 민수 와서 좀 도와 달라고 해.",
            "조금만, 조금만 더 기다려 줘.",
            "Take one, take one more for later.",
            "Do you want to? Do you want to go home?",
            "나는 우리는 다르다고 생각해.",
            "우리 팀, 우리 팀장님 다 오신대.",
            "문제는 돈. 문제는 시간도 없다는 거야.",
            "거실 창문이, 거실 문이 열려 있어.",
            "사과 하나, 사과 주스 하나 주세요.",
            "빨간 거 하나, 빨간 거 말고 파란 거 하나.",
            "일찍 가, 일찍 가야 자리 있어.",
            "민수가 먼저, 민수가 나중에 간대.",
            "우리 형이, 우리 작은 형이 데리러 갈 거야.",
            "내가 우리가 이길 거라고 했잖아.",
            "제가 저희가 내일까지 견적을 보내드릴게요.",
            "시간 돼, 시간 괜찮으시면 내일 잠깐 뵐 수 있을까요?",
            "왜? 왜 안 와?",
            "화장실 불이, 화장실 전등이 나갔는데 언제 고쳐 주실 수 있어요?",
            "화장실 불, 화장실 환풍기 꺼 줘.",
            "이 반은, 이 반에서 제일 시끄러워.",
            "불을 켜면, 불을 끄면 안 보여.",
            "고기 두 근, 고기 양념 사 와.",
            "딸기 우유, 딸기 맛 우유 사 와.",
            "저녁은 언제? 저녁은 뭐 먹어?",
            "이거 어때? 이거 살까?",
            "점심 먹었어. 점심 먹고 약도 먹었어.",
            "서류를 보냈어요. 서류를 확인해 주세요.",
            "내일 3시에, 내일 비 온대.",
            "집에 가면, 집에 도착하면 약 먹고 전화해.",
            "학교 앞에, 학교 뒤에 다 찾아봤어.",
            "거실 불이, 거실 창문이 다 고장 났어.",
            "문 열어. 문 빨리 열어.",
            "We need to pay rent, we have to buy milk.",
            "Did you eat? Did you take your pills?",
            "I can. I can do it.",
            "차가 막혀, 차가 너무 막혀.",
            "제가 저희 팀을 맡았어요.",
        ] {
            assert_eq!(trim(said), None, "{said}");
        }
    }

    /// 부호 없이 같은 이름으로 다시 시작한 말. 둘 다 필요한 말과 모양이 같아 조용히는 받지 않는다.
    #[test]
    fn a_name_started_again_without_a_mark_is_told() {
        for (said, answer, dropped) in [
            ("여름 휴가를 여름 휴가 전에 일 다 끝내야 돼.", "여름 휴가 전에 일 다 끝내야 돼.", "여름 휴가를"),
            ("보일러가 온도를 보일러 온도를 좀 낮춰야겠다.", "보일러 온도를 좀 낮춰야겠다.", "보일러가 온도를"),
            (
                "형이 지금 회의를 지금 회의 중이라 나중에 전화한대.",
                "형이 지금 회의 중이라 나중에 전화한대.",
                "지금 회의를",
            ),
            ("다음 달 모임은 다음 달에는 모임이 없습니다.", "다음 달에는 모임이 없습니다.", "다음 달 모임은"),
            (
                "그 친구가 하는 얘기가 그 친구 얘기로는 벌써 끝났대.",
                "그 친구 얘기로는 벌써 끝났대.",
                "그 친구가 하는 얘기가",
            ),
            ("비밀번호를 어떻게 비밀번호는 어떻게 바꿔요?", "비밀번호는 어떻게 바꿔요?", "비밀번호를 어떻게"),
            ("지난번 회의에서 지난번 회의 때 정한 거 기억나?", "지난번 회의 때 정한 거 기억나?", "지난번 회의에서"),
            ("화분이 화분을 어디로 옮겼는지 모르겠네.", "화분을 어디로 옮겼는지 모르겠네.", "화분이"),
            ("우리 이모가 우리 이모께서 보내 주신 거예요.", "우리 이모께서 보내 주신 거예요.", "우리 이모가"),
            ("계약금을 언제 계약금은 언제까지 내면 되나요?", "계약금은 언제까지 내면 되나요?", "계약금을 언제"),
            ("아까 산 거를 아까 산 거 중에 뭐가 제일 비쌌어?", "아까 산 거 중에 뭐가 제일 비쌌어?", "아까 산 거를"),
            ("그 계약서를 제가 계약서는 내일 보내겠습니다.", "계약서는 내일 보내겠습니다.", "그 계약서를 제가"),
            ("영화 표를 영화 시간을 좀 알아봐 줄래?", "영화 시간을 좀 알아봐 줄래?", "영화 표를"),
            ("Can you see if, can you see when it opens?", "Can you see when it opens?", "Can you see if"),
            ("누나가 누나는 고기 안 먹는대.", "누나는 고기 안 먹는대.", "누나가"),
            ("팀장님이 팀장님은 내일 못 오신대요.", "팀장님은 내일 못 오신대요.", "팀장님이"),
            ("민지가 민지는 그날 바쁘대.", "민지는 그날 바쁘대.", "민지가"),
            ("과장님이 과장님은 내일 휴가시래요.", "과장님은 내일 휴가시래요.", "과장님이"),
            ("과장님이 과장님은 현재 외근 중이시래요.", "과장님은 현재 외근 중이시래요.", "과장님이"),
            ("부장님이 부장님은 오늘 외근이시래요.", "부장님은 오늘 외근이시래요.", "부장님이"),
            ("동생이 숙제를 동생은 숙제를 벌써 다 했어.", "동생이 숙제를 벌써 다 했어.", "숙제를 동생은"),
            ("제가 회의를 제가 면담을 잡았어요.", "제가 면담을 잡았어요.", "제가 회의를"),
            ("비행기가 두 비행기가 한 시간 늦어진 때.", "비행기가 한 시간 늦어진 때.", "비행기가 두"),
            ("비행기가 두 비행기가 한 시간 늦어진대.", "비행기가 한 시간 늦어진대.", "비행기가 두"),
            ("형한테 책을 형에게 책을 지난주에 빌려줬어.", "형한테 책을 지난주에 빌려줬어.", "책을 형에게"),
        ] {
            assert!(accept(said, answer, true).is_err(), "{said}");
            let told = unsure(said, answer, true).unwrap_or_else(|| panic!("{said}"));
            assert_eq!((told.text.as_str(), told.dropped.as_str()), (answer, dropped));
        }
        // 뒤의 이름이 다른 이름을 꾸미거나, 때나 곳이 뒤에 없거나, 떠나는 곳과 가는 곳이다.
        for (said, answer) in [
            ("우리 집에서 우리 집 강아지가 제일 커.", "우리 집 강아지가 제일 커."),
            ("가게에서 가게 사장님이 직접 구워 줘.", "가게 사장님이 직접 구워 줘."),
            ("형이 형은 안 간다고 했어.", "형은 안 간다고 했어."),
            ("지수가 지수는 안 부르냬.", "지수는 안 부르냬."),
            ("팀장님이 팀장님은 기다리지 말고 먼저 가래요.", "팀장님은 기다리지 말고 먼저 가래요."),
            ("할머니가 할머니는 신경 쓰지 말래.", "할머니는 신경 쓰지 말래."),
            ("엄마가 엄마는 나중에 드신대 먼저 먹으래.", "엄마는 나중에 드신대 먼저 먹으래."),
            ("동생이 동생은 빼고 가재.", "동생은 빼고 가재."),
            ("학교에서 학교 선생님이 전화하셨어.", "학교 선생님이 전화하셨어."),
            ("우리 동네에서 우리 동네 빵집이 제일 맛있어.", "우리 동네 빵집이 제일 맛있어."),
            ("아빠가 아빠는 늦는다고 먼저 먹으래.", "아빠는 늦는다고 먼저 먹으래."),
            // 꾸미는 말을 잃는다.
            ("예약을 저녁 예약을 두 명 더 늘려 주세요.", "예약을 두 명 더 늘려 주세요."),
            // 앞의 말도 버린 시작인데 남겼다.
            ("아버지가 어제 구두가 아버지 구두가 다 닳았더라.", "아버지가 어제 구두가 다 닳았더라."),
            ("이모가 가게를 이모 가게를 다음 달에 옮긴대.", "이모가 가게를 다음 달에 옮긴대."),
            ("아버지가 구두가 아버지 구두가 다 닳았더라.", "아버지가 구두가 다 닳았더라."),
            ("고양이 밥을 고양이가 밥을 다 먹었어.", "고양이 밥을 다 먹었어."),
            ("문의를 고객 문의를 제가 정리해서 올릴게요.", "문의를 제가 정리해서 올릴게요."),
            ("어제 회의에서 어제 회의 자료를 봤어.", "어제 회의 자료를 봤어."),
            ("회사 근처에서 회사 근처 맛집을 찾았어.", "회사 근처 맛집을 찾았어."),
            ("화장실 거울에 화장실 거울 닦는 법을 붙여 놨어.", "화장실 거울 닦는 법을 붙여 놨어."),
            ("축구 경기를 축구 경기 중계로 봤어.", "축구 경기 중계로 봤어."),
            ("형이 이번에 형 이사가 이번 토요일이야.", "형 이사가 이번 토요일이야."),
            ("동생한테 동생 옷 좀 갖다줘.", "동생 옷 좀 갖다줘."),
            ("가방에 가방 끈도 넣어 줘.", "가방 끈도 넣어 줘."),
            ("네가 네 방 치워.", "네 방 치워."),
            ("집에서 집으로 바로 보내 주세요.", "집으로 바로 보내 주세요."),
            ("어제 우리가 우리 지난주에 산 거 어디 있어?", "우리 지난주에 산 거 어디 있어?"),
            ("책을 샀는데 책을 잃어버렸어.", "책을 잃어버렸어."),
            ("친구한테 친구 중이염 약 좀 갖다줘.", "친구 중이염 약 좀 갖다줘."),
            ("식당에서 식당 중이층에 자리를 잡았어.", "식당 중이층에 자리를 잡았어."),
            // 뒤의 이름은 다른 이름을 꾸미는 말의 주어다.
            ("아이를 아이가 좋아하는 놀이터에 데려가.", "아이가 좋아하는 놀이터에 데려가."),
            ("사진을 사진이 들어 있는 봉투에 같이 넣어 줘.", "사진이 들어 있는 봉투에 같이 넣어 줘."),
            // 버린 시작인 "고양이가"를 남기면 고양이에게 준 것이 고양이가 섞은 것이 된다.
            ("고양이가 사료를 고양이 사료에 섞어 줬어.", "고양이가 사료에 섞어 줬어."),
            ("아이가 어제 장화를 아이 장화에 이름을 써 뒀어.", "아이가 어제 장화에 이름을 써 뒀어."),
        ] {
            assert!(accept(said, answer, true).is_err() && unsure(said, answer, true).is_none(), "{said}");
        }
    }

    /// 되풀이한 이름을 빼고 뒤의 말만 되살리면 "Meet me at the library closes at five."가 된다.
    #[test]
    fn two_sentences_are_not_joined_into_one() {
        for (said, answers) in [
            (
                "Meet me at the library. The library closes at five.",
                ["Meet me at the library closes at five.", "Meet me at The library closes at five."],
            ),
            (
                "I talked to Sam. Sam wants to leave early.",
                ["I talked to Sam wants to leave early.", "I talked Sam wants to leave early."],
            ),
            (
                "Meet me at the library. Oh, the library closes at five. Meet me at the cafe.",
                ["Meet me at the library.", "The library closes at five."],
            ),
            (
                "Book the window seat oh the window seat is taken book the aisle seat",
                ["Book the window seat.", "The window seat is taken. Book the aisle seat."],
            ),
            (
                "도서관에서 만나자. 아 도서관은 일찍 닫네. 카페에서 만나자.",
                ["도서관에서 만나자.", "도서관은 일찍 닫네."],
            ),
        ] {
            let sentence = |text: &str| letters(&text.replace("oh", "").replace("Oh", "").replace('아', ""));
            for answer in answers {
                let texts = [accept(said, answer, true).ok(), unsure(said, answer, true).map(|told| told.text)];
                let whole = texts.iter().flatten().all(|text| sentence(text) == sentence(said));
                assert!(whole, "{said} {answer}");
            }
        }
    }

    #[test]
    fn a_word_said_again_as_another_is_told() {
        for (said, answer, dropped) in [
            ("회의실을 잡. 회의실 예약해 놨으니까 바로 가", "회의실 예약해 놨으니까 바로 가.", "회의실을 잡"),
            ("이거 어떻게? 이거 환불은 어디서 해요?", "이거 환불은 어디서 해요?", "이거 어떻게"),
            ("화면이 안, 화면이 자꾸 꺼져요.", "화면이 자꾸 꺼져요.", "화면이 안"),
            ("그 식당 맛있. 그 식당 예약이 다 찼대.", "그 식당 예약이 다 찼대.", "그 식당 맛있"),
            ("제가 저희가 내일까지 견적을 보내드릴게요.", "저희가 내일까지 견적을 보내드릴게요.", "제가"),
            ("화장실 불, 화장실 환풍기 꺼 줘.", "화장실 환풍기 꺼 줘.", "화장실 불"),
            ("회사 앞에, 회사 근처에 새로 생긴 국숫집 가 봤어?", "회사 근처에 새로 생긴 국숫집 가 봤어?", "회사 앞에"),
            (
                "화장실 불이, 화장실 전등이 나갔는데 언제 고쳐 주실 수 있어요?",
                "화장실 전등이 나갔는데 언제 고쳐 주실 수 있어요?",
                "화장실 불이",
            ),
            ("냉장고에 냉동실에 만두 있으니까 데워 먹어", "냉동실에 만두 있으니까 데워 먹어.", "냉장고에"),
            ("컵이 책상, 컵이 식탁 위에 있어요.", "컵이 식탁 위에 있어요.", "컵이 책상"),
            ("어제 산 신발이 신발을 환불하려고 하는데요", "어제 산 신발을 환불하려고 하는데요.", "신발이"),
            ("공항까지 가는데 공항까지 얼마나 걸릴까요", "공항까지 얼마나 걸릴까요?", "공항까지 가는데"),
            (
                "Could you send me could you email me the photos from Saturday",
                "Could you email me the photos from Saturday?",
                "Could you send me",
            ),
        ] {
            assert!(accept(said, answer, true).is_err(), "{said}");
            let told = unsure(said, answer, true).unwrap_or_else(|| panic!("{said}"));
            assert_eq!((told.text.as_str(), told.dropped.as_str()), (answer, dropped));
        }
        for (said, answer) in [
            ("아이스크림 하나, 아이스크림 케이크 하나 주세요.", "아이스크림 케이크 하나 주세요."),
            ("민지 결혼, 민지 결혼식 둘 다 축하해.", "민지 결혼식 둘 다 축하해."),
            ("친구가 결혼을, 친구 동생이 결혼을 한대.", "친구 동생이 결혼을 한대."),
            ("우리 팀, 우리 팀장님 다 오신대.", "우리 팀장님 다 오신대."),
            ("민수 와? 민수 와서 좀 도와 달라고 해.", "민수 와서 좀 도와 달라고 해."),
            ("이거 사. 이거 사면 하나 더 준대.", "이거 사면 하나 더 준대."),
            ("사진 3장에서 4장 보내 줘", "사진 3장과 4장 보내 줘."),
            ("사진 3~4장 보내 줘", "사진 3장과 4장 보내 줘."),
            ("사진 3장과 4장 보내 줘", "사진 3장에서 4장 보내 줘."),
            ("우유랑 빵 사 와", "우유나 빵 사 와."),
            ("이번 달 월세를 이번 달 관리비를 아직 안 냈어", "이번 달 월세랑 이번 달 관리비를 아직 안 냈어."),
            ("일찍 가, 일찍 가야 자리 있어", "일찍 가야 자리 있어."),
            ("너 먼저 가. 너 먼저 가면 나는 버스 탈게.", "너 먼저 가면 나는 버스 탈게."),
            ("전화 줘. 전화 줘도 못 받을 수 있어.", "전화 줘도 못 받을 수 있어."),
            ("Call the dentist and call the bank too", "call the bank too."),
            ("Buy milk and buy bread", "Buy bread."),
            ("내가 우리가 이길 거라고 했잖아.", "우리가 이길 거라고 했잖아."),
            ("학교 앞에, 학교 뒤에 다 찾아봤어.", "학교 뒤에 다 찾아봤어."),
            ("현관에, 신발장에 다 놔뒀어.", "신발장에 다 놔뒀어."),
            ("불을 켜면, 불을 끄면 안 보여", "불을 끄면 안 보여."),
            ("이 반은, 이 반에서 제일 시끄러워", "이 반에서 제일 시끄러워."),
            ("이 반은 이 반에서 제일 시끄러워", "이 반에서 제일 시끄러워."),
            ("냉장고에, 냉동실에 나눠서 넣어 줘.", "냉동실에 나눠서 넣어 줘."),
            ("창고에, 지하실에 하나씩 놔둬.", "지하실에 하나씩 놔둬."),
            ("노트북이 비싸. 노트북이 갑자기 꺼졌어.", "노트북이 갑자기 꺼졌어."),
            ("컵은 책상에, 접시는 식탁 위에 있어요.", "접시는 식탁 위에 있어요."),
            ("고양이가 고양이를 물었어", "고양이를 물었어."),
            ("이 집은 이 집이 아니야", "이 집이 아니야."),
            ("병원에 가는데 병원에 주차장이 없대", "병원에 주차장이 없대."),
        ] {
            assert!(accept(said, answer, true).is_err() && unsure(said, answer, true).is_none(), "{said}");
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
            // "약을"만 되살리면 말하지도 답하지도 않은 문장이 된다.
            (
                "병원에서 약을 병원에서 하루 세 번 먹으래",
                "병원에서 하루 세 번 먹으래.",
                "병원에서 약을 병원에서 하루 세 번 먹으래",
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
