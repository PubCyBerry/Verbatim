//! 꺼냈다가 맺지 않고 그만둔 말을 모델이 뺐는지 본다.
//!
//! "보일러가 자꾸 관리실에 전화 좀 해줄래?"의 "보일러가 자꾸"는 고쳐 말한 것이 아니라 그렇게 말한 것이다. 뒤에서 다시 말하거나 다른 값으로
//! 바꾼 말만 빼고, 짝이 없는 말은 남긴다. 가르기 어려우면 남긴다.

use std::ops::Range;

use super::{
    align::same as kin,
    spare::{ADVERBS, is_filler, light},
    tok::{Tok, read},
    turn::{Cue, cue, is_item},
};
use crate::{
    refine::{value::small_number, words::same_josa},
    rewrite::facts::Value,
};

/// 되풀이한 말을 찾을 앞의 낱말 수
const NEAR: usize = 8;

/// 토막들과 그 말이 글에서 시작하는 자리.
struct Text<'a> {
    text: &'a str,
    toks: Vec<Tok>,
    starts: Vec<usize>,
}

impl<'a> Text<'a> {
    fn new(text: &'a str) -> Option<Self> {
        let toks = read(text);
        let mut at = 0;
        let starts = toks.iter().map(|tok| {
            let word = tok.raw.split(' ').next()?;
            let start = at + text[at..].find(word)?;
            at = start + word.len();
            Some(start)
        });
        let starts = starts.collect::<Option<Vec<usize>>>()?;
        Some(Self { text, toks, starts })
    }

    fn start(&self, at: usize) -> usize {
        self.starts.get(at).copied().unwrap_or(self.text.len())
    }

    /// 문장을 맺었는지 여부. 음성 모델은 말하다 만 자리에도 마침표를 찍는다.
    fn closes(&self, at: usize) -> bool {
        let tok = &self.toks[at];
        // 부호 없이 받아쓴 글의 "2시로 잡자", "수업 있다"
        let ends = tok.ends_in(&["자", "다", "더라", "구나", "요", "죠", "야지", "할래", "을래"])
            && !tok.ends_in(&["다가", "보다", "마다"]);
        let finite = ends && tok.josa().is_empty() && is_verb(tok);
        !self.trails(at) && (tok.closes() || tok.requests() || tok.promises() || finite)
    }

    /// 말을 흐렸거나, 서술어 없이 마침표만 찍힌 조각인지 여부. "신호가...", "불량률이 왜 이렇게."
    ///
    /// "회의 3시.", "우유 두 개."는 서술어가 없어도 맺은 말이다.
    fn trails(&self, at: usize) -> bool {
        #[rustfmt::skip]
        const HANGING: [&str; 18] = [
            "이렇게", "그렇게", "저렇게", "어떻게", "왜", "자꾸", "새로", "좀", "막", "이번에", "지금", "아직", "그냥", "계속", "맨날", "요즘", "우리", "저희",
        ];
        #[rustfmt::skip]
        const JOSA: [&str; 14] = [
            "이", "가", "은", "는", "을", "를", "에", "에서", "에게", "한테", "으로", "로", "랑", "이랑",
        ];
        // 뒤에 말이 더 있어야 하는 영어 낱말. "I was going to."
        #[rustfmt::skip]
        const OPEN: [&str; 29] = [
            "to", "the", "a", "an", "my", "your", "our", "their", "his", "for", "with", "from", "and", "but", "or", "because", "if", "is", "was", "are",
            "were", "should", "would", "could", "probably", "i", "we", "gonna", "going",
        ];
        let tok = &self.toks[at];
        let marks = self.text[self.starts[at]..self.start(at + 1)].trim_end();
        let bare = tok.value.is_none() && !tok.is_surely_verb() && !tok.requests() && !tok.promises();
        marks.ends_with("..")
            || marks.ends_with('…')
            || tok.mark == Some('.') && bare && (tok.is(&HANGING) || tok.is(&OPEN) || JOSA.contains(&tok.josa()))
    }
}

/// 거둔다는 신호인지 여부. "그냥"은 말을 돌릴 때도 쓴다. "내가 지금 신호가... 그냥 너네 먼저 들어가 있어"
fn turns(tok: &Tok) -> bool {
    let end = Tok { core: "끝".to_owned(), ..tok.clone() };
    let cued = || cue(&[tok.clone(), end], 0).is_some_and(|(_, force)| force > Cue::Weak);
    !tok.is(&["그냥"]) && (tok.is(&["말고"]) || tok.starts_in(&["아니"]) || cued())
}

/// 앞의 것이 안 되는 까닭인지 여부. "너무 이르니까", "배가 끊겨서"
fn reasons(tok: &Tok) -> bool {
    tok.ends_in(&["니까", "라서", "이라", "네"]) || is_verb(tok) && tok.ends_in(&["서"])
}

fn is_verb(tok: &Tok) -> bool {
    tok.is_verb() || tok.is_surely_verb()
}

/// 빠지면 무슨 말을 하려고 했는지가 사라지는 말인지 여부.
fn matters(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const SMALL: [&str; 15] = [
        "이번에", "저번에", "지난번에", "어떻게", "되게", "맞다", "혹시", "뭐라", "그래야", "되지", "뭐지", "뭐더라", "말인데", "있잖아", "있잖아요",
    ];
    // "시간 돼, 시간 괜찮으시면"의 "돼"는 하려던 말의 첫머리다.
    let cut = is_verb(tok) && tok.value.is_none() && tok.core.chars().count() == 1;
    let named = !tok.josa().is_empty() || tok.value.is_some() || is_verb(tok);
    // "우리."나 "보일러 자꾸"처럼 조사 없이 부른 이름과, 조사가 없는 영어의 낱말
    let bare = tok.is(&["우리", "저희"]) || is_named(tok);
    (named || bare) && !cut && !is_filler(tok) && !tok.is(&ADVERBS) && !tok.is(&SMALL) && !light(tok)
}

/// 조사 없이 말한 이름이나 영어의 내용어인지 여부.
fn is_named(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const LOOSE: [&str; 37] = [
        "자꾸", "계속", "다시", "빨리", "조금", "많이", "너무", "완전", "아마", "거의", "바로", "같이", "따로", "얼른", "잠깐", "혹시나", "하도", "워낙", "여보세요", "저기요",
        "그래서", "그러면", "하지만", "그래도", "아니", "네", "응", "그래", "맞아", "오케이", "여러분", "미안", "죄송", "정도", "언제", "어디", "주신",
    ];
    #[rustfmt::skip]
    const ENGLISH: [&str; 61] = [
        "i", "we", "you", "he", "she", "it", "they", "me", "us", "the", "a", "an", "to", "of", "in", "on", "at", "for", "with", "from", "and", "but", "or",
        "is", "was", "are", "were", "be", "do", "did", "can", "could", "will", "would", "should", "have", "has", "had", "yeah", "yes", "right", "really",
        "actually", "basically", "literally", "mean", "know", "kind", "sort", "guess", "think", "that", "this", "there", "please", "hi", "hello", "thanks", "what", "thinking", "anyway",
    ];
    if tok.core.is_ascii() {
        let word = tok.core.chars().all(|c| c.is_ascii_alphabetic() || c == '\'');
        return word && !tok.is(&ENGLISH) && !tok.core.contains('\'');
    }
    tok.core.chars().count() > 1 && is_item(tok) && !tok.is(&LOOSE)
}

/// 조사나 말끝만 다른 같은 말인지 여부.
fn same(a: &Tok, b: &Tok) -> bool {
    // 한 글자는 "나"와 "났다"처럼 다른 낱말일 때가 많다.
    let long = |tok: &Tok| tok.core.chars().count() > 1;
    let plain = a.value.is_none() && b.value.is_none();
    let stems = plain && !a.stem().is_empty() && a.stem() == b.stem();
    // "바꾸는"과 "바꾸려면", "다음 주"와 "다음 주래"
    let starts = |a: &Tok, b: &Tok| {
        let stem = if a.value.is_some() { &a.core } else { a.stem() };
        // "불량"과 "불량률이"는 다른 말이다.
        let bends = a.value.is_some() || is_verb(b);
        bends && stem.chars().count() > 1 && b.core.starts_with(stem)
    };
    let values = a.value.is_some() && b.value.is_some();
    let tails = |a: &Tok, b: &Tok| is_verb(b) && b.core.ends_with(&a.core);
    stems || long(a) && long(b) && (tails(a, b) || kin(a, b) || !values && (starts(a, b) || starts(b, a)))
}

/// 같은 자리의 다른 말인지 여부. "2층"과 "5층", "병원에"와 "치과에", "가면"과 "도착하면"
fn rivals(a: &Tok, b: &Tok) -> bool {
    let when = |tok: &Tok| matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }));
    // "six thirty"와 "seven"
    let counts = |tok: &Tok| tok.core.is_ascii() && small_number(&tok.core).is_some();
    if counts(a) && (counts(b) || b.value.is_some()) || counts(b) && a.value.is_some() && a.core.is_ascii() {
        return true;
    }
    match (&a.value, &b.value) {
        (Some(Value::Number { unit: one, .. }), Some(Value::Number { unit: two, .. })) => one == two,
        (Some(_), Some(_)) => when(a) && when(b),
        (None, None) if is_verb(a) || is_verb(b) => {
            const ENDS: [&str; 5] = ["면", "고", "는데", "은데", "지만"];
            is_verb(a) && is_verb(b) && ENDS.iter().any(|end| a.core.ends_with(end) && b.core.ends_with(end))
        }
        (None, None) => !a.josa().is_empty() && same_josa(a.josa()) == same_josa(b.josa()),
        _ => false,
    }
}

/// 뺀 말 `run`의 `at`번째와 뒤에 남은 `other`번째가, 앞에 같은 말을 되풀이하고 바꾼 말인지 여부. "Can you send me, can you text me", "제가 지금
/// 병원, 제가 지금 약국에"
fn takes_place(toks: &[Tok], run: &Range<usize>, at: usize, other: usize) -> bool {
    let (old, new) = (&toks[at], &toks[other]);
    let same_before = |back: usize| {
        at >= run.start + back && other >= run.end + back && toks[at - back].core == toks[other - back].core
    };
    // 두 낱말을 되풀이했거나, 둘 다 문장의 첫 낱말을 되풀이했다.
    let long = same_before(1) && (same_before(2) || at == run.start + 1 && other == run.end + 1);
    match (old.core.is_ascii(), new.core.is_ascii()) {
        (true, true) => long,
        // "욕실 타일 욕실 실리콘"은 늘어놓은 것이다.
        (false, false) => {
            let plain = !is_verb(old) && !is_verb(new) && old.josa().is_empty();
            // "딸기 케이크로 아 … 고구마 케이크로"
            let head = |at: usize| toks.get(at + 1).filter(|tok| !tok.josa().is_empty());
            let same_after = head(at).zip(head(other)).is_some_and(|(a, b)| a.core == b.core) && at + 1 < run.end;
            plain && (same_before(1) && !new.josa().is_empty() || same_after && new.josa().is_empty())
        }
        _ => false,
    }
}

/// 두 글에 차례대로 함께 있는 말의 자리. 같은 말이 두 번 있으면 뒤의 것을 고른다.
fn common(said: &[Tok], answer: &[Tok]) -> Vec<(usize, usize)> {
    // "세 시에"와 "3시에"는 같은 말이고 "10에서"와 "10"은 조사가 빠진 것이다.
    let ends = |a: &Tok, b: &Tok| a.core.chars().last() == b.core.chars().last();
    let alike = |a: &Tok, b: &Tok| a.core == b.core || a.value.is_some() && a.value == b.value && ends(a, b);
    let mut most = vec![vec![0; answer.len() + 1]; said.len() + 1];
    for (i, a) in said.iter().enumerate() {
        for (j, b) in answer.iter().enumerate() {
            most[i + 1][j + 1] = if alike(a, b) { most[i][j] + 1 } else { most[i][j + 1].max(most[i + 1][j]) };
        }
    }
    let (mut i, mut j, mut pairs) = (said.len(), answer.len(), Vec::new());
    while i > 0 && j > 0 {
        if alike(&said[i - 1], &answer[j - 1]) {
            (i, j) = (i - 1, j - 1);
            pairs.push((i, j));
        } else if most[i - 1][j] >= most[i][j - 1] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    pairs.reverse();
    pairs
}

/// 뺀 말 `gone`에서, 끊긴 말을 다시 불러 안 되는 까닭을 댄 곳의 앞까지의 길이. "택배는 경비실에 아 경비실 문 닫았지 현관 앞에 놔 주세요."
///
/// "상품권으로 할까 하다가"처럼 하려다 만 일을 이야기한 것은 끊긴 말이 아니다.
fn before_reason(before: &[Tok], gone: &[Tok]) -> Option<usize> {
    const TOLD: [&str; 8] = ["지", "지요", "네", "네요", "구나", "더라", "겠다", "잖아"];
    const THERE: [&str; 14] = [
        "거기",
        "거긴",
        "거기는",
        "거기가",
        "그건",
        "그거",
        "그게",
        "그때",
        "그땐",
        "그때는",
        "그날",
        "그날은",
        "그쪽은",
        "거기서는",
    ];
    // "Let's sit outside, it's too windy, let's sit inside"
    if let Some(at) = gone.iter().position(|tok| tok.is(&["it's", "that's", "they're", "there's"])).filter(|&at| at > 1)
    {
        return Some(at);
    }
    let last = gone.iter().rfind(|tok| !is_filler(tok))?;
    if !last.ends_in(&TOLD) {
        return None;
    }
    let from = (1..gone.len()).find(|&at| {
        let word = |tok: &&Tok| !is_filler(tok);
        gone[at].is(&THERE) || before.iter().chain(&gone[..at]).filter(word).any(|tok| same(tok, &gone[at]))
    })?;
    gone[..from].iter().all(|tok| is_filler(tok) || !is_verb(tok)).then_some(from)
}

/// 뺀 말 `run`이 꺼냈다가 그만둔 말인지 여부.
fn is_given_up(said: &Text, answer: &[Tok], run: &Range<usize>) -> bool {
    let toks = &said.toks;
    let (whole, count) = (&toks[run.clone()], toks.len());
    let before = &toks[run.start.saturating_sub(NEAR)..run.start];
    // 까닭은 빠져도 되므로, 끊긴 말에만 짝이 있으면 바꾼 말이다.
    let gone = before_reason(before, whole).map_or(whole, |end| &whole[..end]);
    // 맺은 말을 뺀 것은 마음을 바꾼 것이고, 다른 규칙이 본다.
    let ended = |at: usize| at + 1 < count && said.closes(at);
    let means = toks[run.start..count.min(run.end + 1)].windows(2).any(|two| two[0].is(&["i"]) && two[1].is(&["mean"]));
    let because = gone.iter().rfind(|tok| !is_filler(tok)).is_some_and(reasons);
    let closed = (run.start..run.start + gone.len()).any(ended);
    // "내가 말하려던 게", "what I'm trying to say is"는 하려던 말의 머리말이다.
    let prefaces =
        whole.iter().any(|tok| tok.is(&["말하려던", "말하려는", "말씀드리려던", "말은", "말씀은", "say", "saying"]));
    if means || prefaces || because || closed || whole.iter().chain(toks.get(run.end)).any(turns) {
        return false;
    }
    let to = (run.end..count).find(|&at| said.closes(at)).map_or(count, |end| end + 1);
    let after = &toks[run.end..to];
    let again = |tok: &Tok| before.iter().chain(after).any(|other| same(tok, other));
    // "제가 저희가 내일까지"는 앞의 것을 남긴 답이 많다.
    let slot = |tok: &Tok| {
        let at = (run.start..run.end).find(|&at| std::ptr::eq(&toks[at], tok));
        at.is_some_and(|at| (run.end..to).any(|other| takes_place(toks, run, at, other)))
    };
    let paired =
        |tok: &Tok| again(tok) || after.iter().chain(before.last()).any(|other| rivals(tok, other)) || slot(tok);
    let mut named: Vec<&Tok> = gone.iter().filter(|tok| matters(tok)).collect();
    // "We should probably."에는 이름이 없어도 하려던 말이 있다.
    let hangs = gone.iter().rposition(|tok| !is_filler(tok)).filter(|&at| at > 0 && gone[at].core.is_ascii());
    if named.is_empty() && hangs.is_some_and(|at| said.trails(run.start + at)) {
        named = gone.iter().filter(|tok| !is_filler(tok)).collect();
    }
    // "제가 보낸 제가 아까 보낸 콘티"를 "제가 보낸 콘티"로 줄이면 언제 보낸 것인지 사라진다.
    let when = |tok: &Tok| tok.is(&["아까", "방금", "이따", "이따가"]);
    let timed = |tok: &Tok| when(tok) || matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }));
    if gone.len() == 1 && when(&gone[0]) && !before.iter().chain(after).any(timed) {
        return true;
    }
    // 모두 답에 있으면 빠진 것이 아니라 차례를 옮긴 것이다. "영화표 3장 예매할게. 서준이 온다고 했구나."
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let whole: String = answer.iter().map(|tok| letters(&tok.core)).collect();
    let there = |tok: &Tok| {
        whole.contains(&letters(&tok.core)) || tok.value.is_some() && answer.iter().any(|kept| kept.value == tok.value)
    };
    if named.iter().all(|tok| there(tok)) {
        return false;
    }
    // 다시 말한 것이 하나도 없으면 "자꾸"처럼 이름이 아닌 말에도 짝이 있어야 한다.
    let restarted = || {
        named.iter().any(|tok| again(tok))
            || gone.iter().all(|tok| is_filler(tok) || tok.core.chars().count() < 2 || paired(tok))
    };
    !named.is_empty() && !(named.iter().all(|tok| paired(tok)) && restarted())
}

/// 뺀 말 `run`이 군말이 아니라 뜻이 있어서 한 "그냥"이나 "이제"인지 여부. "그냥 너네 먼저 들어가 있어", "선풍기는 이제 넣어 둬"
///
/// 되풀이했거나, 다른 군말의 곁에 있거나, 거둔다는 말의 뒤에 있으면 머뭇거린 말이다. "이거 뭐 그냥", "이제 저희가 이제", "아니 그냥"
fn is_meant(toks: &[Tok], run: &Range<usize>) -> bool {
    let word = &toks[run.start];
    let near = [run.start.checked_sub(1).and_then(|at| toks.get(at)), toks.get(run.end)];
    run.len() == 1
        && word.is(&["그냥", "이제"])
        && toks.iter().filter(|tok| tok.core == word.core).count() == 1
        && !near.into_iter().flatten().any(|tok| is_filler(tok) || turns(tok))
        && run.end < toks.len()
}

/// 꺼냈다가 그만둔 말을 답 `answer`가 뺐으면 그 자리에 되살린 글. 줄을 나눈 답에서는 머리글이나 부탁이 옮겨 가므로 맨 앞에서
/// 끊긴 말만 본다.
pub fn put_back(said: &str, answer: &str) -> Option<String> {
    let (said, answer) = (said.trim(), answer.trim());
    if super::super::is_long(said) || super::super::is_long(answer) {
        return None;
    }
    let (old, new) = (Text::new(said)?, Text::new(answer)?);
    let lines = answer.contains('\n');
    let sound = |at: &usize| old.toks[*at].is(&["음", "어", "이제", "um", "uh"]);
    let opens = |run: &Range<usize>| {
        run.start == 0
            && new.toks.first().is_some_and(|tok| !tok.item)
            && run.clone().rev().find(|at| !sound(at)).is_some_and(|at| old.trails(at))
    };
    let (mut at, mut to, mut runs) = (0, 0, Vec::new());
    for (i, j) in common(&old.toks, &new.toks).into_iter().chain([(old.toks.len(), new.toks.len())]) {
        // 모델이 낱말을 바꾸거나 차례를 옮긴 답에 말한 글을 끼우면 말하지 않은 문장이 된다.
        let changed =
            to < j && (i - at != j - to || (at..i).zip(to..j).any(|(i, j)| !same(&old.toks[i], &new.toks[j])));
        if changed {
            return None;
        }
        let lost = |run: &Range<usize>| {
            (!lines || opens(run)) && is_given_up(&old, &new.toks, run) || !lines && is_meant(&old.toks, run)
        };
        if at < i && to == j && lost(&(at..i)) {
            runs.push((at..i, j));
        }
        (at, to) = (i + 1, j + 1);
    }
    let mut text = answer.to_owned();
    for (run, to) in runs.iter().rev() {
        // 말한 글에서 앞의 문장이 끝나지 않은 자리인지 여부
        let open = run.start > 0 && !old.closes(run.start - 1);
        let paused = run.start > 0 && old.toks[run.start - 1].mark == Some(',');
        let mut run = run.clone();
        // "우리가 그, 자꾸"의 "그"는 머뭇거린 말이다.
        while run.end > run.start + 1 && (sound(&(run.end - 1)) || old.toks[run.end - 1].is(&["그", "막"])) {
            run.end -= 1;
        }
        while run.start + 1 < run.end && sound(&run.start) {
            run.start += 1;
        }
        let part = said[old.start(run.start)..old.start(run.end)].trim();
        let lower = |at: usize| said[old.start(at)..].starts_with(|c: char| c.is_ascii_lowercase());
        match new.starts.get(*to) {
            Some(&start) => {
                // 답의 첫 낱말이어서 대문자로 적은 것이 문장의 가운데로 온다.
                let capital = text[start..].starts_with(|c: char| c.is_ascii_uppercase());
                let mut part = part.to_owned();
                if capital && run_end(&runs, *to).is_some_and(lower) {
                    text[start..start + 1].make_ascii_lowercase();
                    if part.is_char_boundary(1) {
                        part[..1].make_ascii_uppercase();
                    }
                }
                text.insert_str(start, &format!("{part} "));
            }
            None => {
                // 답의 끝에 찍은 부호는 가운데에 남지 않는다.
                let head = if open { text.trim_end_matches(['.', '?', '!']) } else { &text };
                let comma = if paused && !head.ends_with(',') { "," } else { "" };
                text = format!("{head}{comma} {part}");
            }
        }
    }
    (!runs.is_empty()).then_some(text)
}

/// 답의 `to`번째 앞에서 뺀 말이 끝나는 자리.
fn run_end(runs: &[(Range<usize>, usize)], to: usize) -> Option<usize> {
    runs.iter().find(|(_, at)| *at == to).map(|(run, _)| run.end)
}

/// 맺은 문장까지의 글의 길이(바이트). 끝까지 맺었으면 글 전체이고, 맺은 문장이 없으면 0이다. "내일 보자. 그 파일을 제가"의 "내일 보자."
pub fn finished(text: &str) -> usize {
    let Some(read) = Text::new(text) else { return 0 };
    let count = read.toks.len();
    // 글의 마지막 말은 부호가 없으면 맺었는지 말끝으로만 안다.
    let ends = |at: usize| {
        let tok = &read.toks[at];
        let marked = matches!(tok.mark, Some('.' | '?' | '!'));
        let bare = tok.requests() || tok.promises() || is_verb(tok) && tok.ends_in(&["다", "요", "죠", "자", "더라"]);
        read.closes(at) && (at + 1 < count || marked || bare)
    };
    let last = (0..count).rev().find(|&at| ends(at));
    last.map_or(0, |at| text[..read.start(at + 1)].trim_end().len())
}

/// `text`가 말한 글에서 군말만 뺀 것인지 여부.
pub fn is_whole(said: &str, text: &str) -> bool {
    let (old, new) = (read(said), read(text));
    let pairs = common(&old, &new);
    let kept = |at: usize| pairs.iter().any(|&(i, _)| i == at);
    pairs.len() == new.len() && (0..old.len()).all(|at| kept(at) || is_filler(&old[at]))
}

/// 고쳐 말하며 다시 말하지 않은 이름을 답 `answer`가 뺐으면 새 값의 곁에 되살린 글. "버퍼 500ml 만들어 줘. 아니다 1L 만들어 줘."의 "버퍼"
///
/// 뒤의 문장이 값과 같은 동사뿐일 때만 본다. 다른 이름이 있으면 그 이름으로 바꾼 것일 수 있다.
pub fn carry(said: &str, answer: &str) -> Option<String> {
    let (said, answer) = (said.trim(), answer.trim());
    if answer.contains('\n') || super::super::is_long(said) || super::super::is_long(answer) {
        return None;
    }
    let (old, new) = (Text::new(said)?, Text::new(answer)?);
    let toks = &old.toks;
    let ends: Vec<usize> = (0..toks.len()).filter(|&at| at + 1 == toks.len() || old.closes(at)).collect();
    let starts = |n: usize| if n == 0 { 0 } else { ends[n - 1] + 1 };
    let valued =
        |tok: &Tok| tok.value.is_some() || tok.starts_in(&["아침", "점심", "저녁", "오전", "오후", "밤", "새벽"]);
    let kind = |tok: &Tok| tok.value.as_ref().map(std::mem::discriminant);
    let plain = |tok: &Tok| !is_verb(tok) && !tok.denies() && !is_filler(tok) && !turns(tok) && tok.josa() != "도";
    let gone = |tok: &Tok| !new.toks.iter().any(|kept| same(tok, kept));
    (1..ends.len()).rev().find_map(|n| {
        let from = (starts(n)..ends[n]).find(|&at| !turns(&toks[at]) && !is_filler(&toks[at]))?;
        let deed = (from..=ends[n]).find(|&at| !valued(&toks[at])).filter(|&at| at > from)?;
        let count = ends[n] + 1 - deed;
        // 답에 뒤의 문장이 그대로 있는 자리
        let spoken = &toks[from..=ends[n]];
        let at =
            new.toks.windows(spoken.len()).position(|kept| kept.iter().zip(spoken).all(|(a, b)| a.core == b.core))?;
        if at > 0 && !new.closes(at - 1) {
            return None;
        }
        (0..n).rev().find_map(|m| {
            let verb = (ends[m] + 1).checked_sub(count).filter(|&verb| verb > starts(m))?;
            let front = &toks[starts(m)..verb];
            let alike = toks[verb..=ends[m]].iter().zip(&toks[deed..=ends[n]]).all(|(a, b)| same(a, b));
            let first = front.iter().position(valued)?;
            let last = front.iter().rposition(valued)?;
            let swaps = toks[from..deed]
                .iter()
                .any(|tok| kind(tok).is_some() && front.iter().any(|old| kind(old) == kind(tok)));
            let mut names = front[..first].iter().chain(&front[last + 1..]).peekable();
            if !alike || !swaps || front[first..=last].iter().any(|tok| !valued(tok)) || names.peek().is_none() {
                return None;
            }
            // "2층 회의실로 … 3층으로"에 "회의실로"를 살리면 "3층으로 회의실로"가 된다.
            let josa = same_josa(toks[deed - 1].josa());
            if !josa.is_empty() && front[last + 1..].iter().any(|tok| same_josa(tok.josa()) == josa) {
                return None;
            }
            names.all(|tok| plain(tok) && gone(tok)).then(|| {
                let part = |from: usize, to: usize| said[old.start(from)..old.start(to)].trim();
                let (before, after) = (part(starts(m), starts(m) + first), part(starts(m) + last + 1, verb));
                let mut text = answer.to_owned();
                for (part, at) in [(after, at + deed - from), (before, at)] {
                    if !part.is_empty() {
                        text.insert_str(new.starts[at], &format!("{part} "));
                    }
                }
                text
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_finished_up_to_its_last_sentence() {
        for (text, done) in [
            ("내일 보자. 그 파일을 제가", "내일 보자."),
            ("그 파일을 제가", ""),
            ("그 파일을 제가.", ""),
            ("내일 보자. 불량률이 왜 이렇게.", "내일 보자."),
            ("우유 사고 빵도 사 줘", "우유 사고 빵도 사 줘"),
            ("회의 3시.", "회의 3시."),
            ("언제 오세요?", "언제 오세요?"),
            ("", ""),
        ] {
            assert_eq!(&text[..finished(text)], done, "{text}");
        }
    }

    /// 막던 답은 되살린 글이 말한 글에서 군말만 뺀 것일 때만 받는다.
    #[test]
    fn a_wrong_answer_is_not_whole() {
        assert!(is_whole(
            "물이 끓으면 면을 넣어. 음 물이 식으면 면을 빼.",
            "물이 끓으면 면을 넣어. 물이 식으면 면을 빼."
        ));
        for (said, text) in [
            ("할인은 10에서 20%예요.", "할인은 10 20%예요."),
            ("9월 10일에서 11일 사이에와.", "9월 10일 11일 사이에와."),
            ("세 명 이상이면 예약하고 두 명이면 그냥 가자.", "세 명이면 이상이면 예약하고 두 명이면 그냥 가자."),
        ] {
            assert!(!is_whole(said, text), "{text}");
        }
    }

    #[test]
    fn a_name_not_said_again_is_carried_to_the_new_value() {
        let said = "버퍼 500ml 만들어 줘. 아니다 1L 만들어 줘.";
        assert_eq!(carry(said, "1L 만들어 줘.").as_deref(), Some("버퍼 1L 만들어 줘."));
        let said = "수요일에 집 보여드릴게요. 그날은 제가 일이 있네요. 금요일 저녁에 보여드릴게요.";
        let text = carry(said, "금요일 저녁에 보여드릴게요.");
        assert_eq!(text.as_deref(), Some("금요일 저녁에 집 보여드릴게요."));
        let said = "버퍼 500ml 만들어 줘. 아니다 1L 만들어 줘.";
        for (said, answer) in [
            (said, "버퍼 1L 만들어 줘."),
            ("우유 두 개 사 와. 아니다 두유 두 개 사 와.", "두유 두 개 사 와."),
            ("3시에 만나자. 아니다 4시에 만나자.", "4시에 만나자."),
            ("2층 회의실로 잡아 줘. 거긴 공사 중이네. 3층으로 잡아 줘.", "3층으로 잡아 줘."),
            ("약은 3시에 먹고 물도 마셔. 4시에 나가자.", "4시에 나가자."),
        ] {
            assert_eq!(carry(said, answer), None, "{said}");
        }
    }

    #[test]
    fn words_given_up_are_put_back() {
        for (said, answer, text) in [
            (
                "보일러가 자꾸 관리실에 전화 좀 해줄래?",
                "관리실에 전화 좀 해줄래?",
                "보일러가 자꾸 관리실에 전화 좀 해줄래?",
            ),
            (
                "보일러가 자꾸 음 관리실에 전화 좀 해줄래?",
                "관리실에 전화 좀 해줄래?",
                "보일러가 자꾸 관리실에 전화 좀 해줄래?",
            ),
            (
                "내가 지금 신호가... 그냥 너네 먼저 들어가 있어.",
                "그냥 너네 먼저 들어가 있어.",
                "내가 지금 신호가... 그냥 너네 먼저 들어가 있어.",
            ),
            (
                "혹시 들었어? 수진이가 회사를 수진이가 쌍둥이래.",
                "혹시 들었어? 수진이가 쌍둥이래.",
                "혹시 들었어? 수진이가 회사를 수진이가 쌍둥이래.",
            ),
            (
                "저희가 그 물건을 그 물건은 지금 품절입니다.",
                "그 물건은 지금 품절입니다.",
                "저희가 그 물건을 그 물건은 지금 품절입니다.",
            ),
            (
                "엄마가 어제 병원에 오늘 저녁은 시켜 먹자.",
                "오늘 저녁은 시켜 먹자.",
                "엄마가 어제 병원에 오늘 저녁은 시켜 먹자.",
            ),
            ("제가 보낸 제가 아까 보낸 콘티 보셨어요?", "제가 보낸 콘티 보셨어요?", "제가 아까 보낸 콘티 보셨어요?"),
            (
                "점심 먹고 나서 우리. 내일 회의 자료부터 봅시다.",
                "내일 회의 자료부터 봅시다.",
                "점심 먹고 나서 우리. 내일 회의 자료부터 봅시다.",
            ),
            (
                "I was going to. Could you send me the file?",
                "Could you send me the file?",
                "I was going to. Could you send me the file?",
            ),
            (
                "Do you want to are you free this weekend",
                "Are you free this weekend?",
                "Do you want to are you free this weekend?",
            ),
            ("욕실 타일 욕실 실리콘 다시 바르기.", "욕실 실리콘 다시 바르기.", "욕실 타일 욕실 실리콘 다시 바르기."),
            (
                "우산 현관 앞에 둬 현관은 좁겠다 베란다에 둬",
                "베란다에 둬.",
                "우산 현관 앞에 둬 현관은 좁겠다 베란다에 둬.",
            ),
            ("내 가방에 내 지갑이 없어졌어.", "내 지갑이 없어졌어.", "내 가방에 내 지갑이 없어졌어."),
            ("우리 집에 우리 할머니가 오셨어.", "우리 할머니가 오셨어.", "우리 집에 우리 할머니가 오셨어."),
            ("큰방 청소했고 작은방도 청소했어", "작은방도 청소했어.", "큰방 청소했고 작은방도 청소했어."),
            (
                "We should probably. Let's meet at five.",
                "Let's meet at five.",
                "We should probably. Let's meet at five.",
            ),
            // 까닭을 댔어도 끊긴 말의 짝이 없거나, 하려다 만 일을 이야기한 것이다.
            (
                "엄마가 병원에 아 병원은 어제 갔지 저녁은 시켜 먹자.",
                "저녁은 시켜 먹자.",
                "엄마가 병원에 아 병원은 어제 갔지 저녁은 시켜 먹자.",
            ),
            (
                "선물은 상품권으로 할까 하다가 그냥 현금으로 준비했어요",
                "선물은 현금으로 준비했어요.",
                "선물은 상품권으로 할까 하다가 그냥 현금으로 준비했어요.",
            ),
            ("추우면 창문 닫아. 음 더우면 창문 열어.", "추우면 창문 닫아.", "추우면 창문 닫아. 더우면 창문 열어."),
            (
                "내가 지금 신호가 그냥 너네 먼저 들어가 있어.",
                "내가 지금 신호가 너네 먼저 들어가 있어.",
                "내가 지금 신호가 그냥 너네 먼저 들어가 있어.",
            ),
            ("그냥 집에 갈래.", "집에 갈래.", "그냥 집에 갈래."),
            ("선풍기는 이제 넣어 둬.", "선풍기는 넣어 둬.", "선풍기는 이제 넣어 둬."),
            ("제 동생이 제 옷을 입고 나갔어요.", "제 옷을 입고 나갔어요.", "제 동생이 제 옷을 입고 나갔어요."),
            (
                "불량률이 왜 이렇게. 어 불량 원인부터 라인별로 정리해서 가져오세요.",
                "불량 원인부터 라인별로 정리해서 가져오세요.",
                "불량률이 왜 이렇게. 불량 원인부터 라인별로 정리해서 가져오세요.",
            ),
            (
                "저희가 이번에 새로. 안녕하세요, 영업 2팀 강민석입니다.",
                "안녕하세요, 영업 2팀 강민석입니다.",
                "저희가 이번에 새로. 안녕하세요, 영업 2팀 강민석입니다.",
            ),
            (
                "명절에 내려갈 때 그 기차를. 명절 기차표는 8일 아침 7시부터니까 알람 맞춰 줘.",
                "명절 기차표는 8일 아침 7시부터니까 알람 맞춰 줘.",
                "명절에 내려갈 때 그 기차를. 명절 기차표는 8일 아침 7시부터니까 알람 맞춰 줘.",
            ),
        ] {
            assert_eq!(put_back(said, answer).as_deref(), Some(text), "{said}");
        }
    }

    /// 음성 모델이 찍은 마침표만으로는 맺은 말로 보지 않는다. 서술어가 없거나 짧아도 뜻이 맺혔으면 조각이 아니다.
    #[test]
    fn a_piece_is_told_from_a_short_sentence() {
        let trails = |text: &str| {
            let text = Text::new(text).unwrap();
            let end = (0..text.toks.len()).find(|&at| matches!(text.toks[at].mark, Some('.' | '?' | '!' | '…')));
            text.trails(end.unwrap())
        };
        for piece in [
            "불량률이 왜 이렇게.",
            "저희가 이번에 새로.",
            "그 기차를.",
            "내가 지금 신호가...",
            "보일러가 자꾸.",
            "그 파일을 제가 메일로.",
        ] {
            assert!(trails(&format!("{piece} 내일 봐요.")), "{piece}");
        }
        for whole in [
            "언제 오세요?",
            "회의 3시.",
            "우유 두 개.",
            "3시에.",
            "네.",
            "감사합니다.",
            "비 와.",
            "문 닫아.",
            "목요일.",
            "아니 두유.",
            "거기로 갈게.",
            "내가?",
            "여기 좋네.",
            "회의 끝.",
            "집에 가는데.",
        ] {
            assert!(!trails(&format!("{whole} 내일 봐요.")), "{whole}");
        }
    }

    #[test]
    fn words_said_again_or_changed_are_left_out() {
        for (said, answer) in [
            ("그 보고서 그 보고서 내일까지 보내 줘.", "그 보고서 내일까지 보내 줘."),
            (
                "세탁기가 자꾸 세탁기에서 물이 새는데 언제 오실 수 있나요?",
                "세탁기에서 물이 새는데 언제 오실 수 있나요?",
            ),
            ("거실 불을 거실 불 좀 꺼 줘", "거실 불 좀 꺼 줘."),
            ("오늘 배운 거를 오늘 배운 거 중에 뭐가 제일 어려웠어?", "오늘 배운 거 중에 뭐가 제일 어려웠어?"),
            ("고기는 냉동실에 넣어 줘 냉동실에", "고기는 냉동실에 넣어 줘."),
            ("집에 가면 집에 도착하면 연락해", "집에 도착하면 연락해."),
            ("겨울 캠프 신청은 이번 주 금요일까지 다음 주 월요일까지예요.", "겨울 캠프 신청은 다음 주 월요일까지예요."),
            ("회의는 세 시 아니 네 시에 하자.", "회의는 네 시에 하자."),
            ("은행에 가. 은행은 닫았겠다. 우체국에 가 줘.", "우체국에 가 줘."),
            ("스터디룸 2시로 잡자 그때 나 전공 수업 있다 4시로 잡자.", "스터디룸 4시로 잡자."),
            ("소파는 버리고 가요. 아 맞다 책장도요.", "소파는 버리고 가요. 책장도요."),
            ("2층 회의실로 오세요. 5층 회의실로 오세요.", "5층 회의실로 오세요."),
            ("음 내일 봐요.", "내일 봐요."),
            ("Can you send me the, can you text me the address?", "Can you text me the address?"),
            ("Set it for six thirty, set it for seven.", "Set it for seven."),
            ("Send it to Mark, I mean Mary, by Friday.", "Send it to Mary by Friday."),
            ("제가 지금 병원, 제가 지금 약국에 있는데요.", "제가 지금 약국에 있는데요."),
            ("민수한테 전화를 아 민수 자고 있겠지 문자를 보내 줘", "민수한테 문자를 보내 줘."),
            ("Set it for six thirty set it for seven", "Set it for seven."),
            ("Let's sit outside it's too windy let's sit inside", "Let's sit inside."),
            ("민준이 데려와. 민준이는 어제 못 왔잖아. 서아 데려와.", "서아 데려와."),
            ("딸기 케이크로 아 딸기 철이 지났구나 고구마 케이크로 하나 주세요.", "고구마 케이크로 하나 주세요."),
            ("서류는 김 대리한테 아 김 대리 휴가지 박 과장님한테 드려", "서류는 박 과장님한테 드려."),
            ("내가 말하려던 게 그러니까 다음 모임은 우리 집에서 하자", "다음 모임은 우리 집에서 하자."),
            ("이거 뭐 그냥 전자레인지에 돌리면 돼", "이거 전자레인지에 돌리면 돼."),
            ("그냥 뭐 그냥 집에 있었어", "집에 있었어."),
            ("이제 저희가 이제 다음 주부터는 오전 근무만 합니다", "저희가 다음 주부터는 오전 근무만 합니다."),
            ("그 이제 배송은 사흘 걸린다고 하더라고요", "배송은 사흘 걸린다고 하더라고요."),
            ("택배는 경비실에 맡겨 주세요. 아니 그냥 문 앞에 놔 주세요.", "택배는 문 앞에 놔 주세요."),
            ("지하철 타고 갈게. 그냥 택시 탈게.", "택시 탈게."),
            ("I went to the, I went to the store.", "I went to the store."),
            ("Can you, um, can you send it today?", "Can you send it today?"),
            ("So like, the meeting is at three.", "The meeting is at three."),
            ("Let's meet at four, no, at five.", "Let's meet at five."),
            ("택배는 경비실에 아 경비실 문 닫았지 현관 앞에 놔 주세요.", "택배는 현관 앞에 놔 주세요."),
            ("약속 장소는 신촌으로 아 거기 너무 복잡하지 합정으로 하자", "약속 장소는 합정으로 하자."),
            ("짐은 1층으로 아 1층은 공사 중이지 3층으로 옮겨 줘.", "짐은 3층으로 옮겨 줘."),
            ("모임은 토요일에 아 그날은 결혼식이 있네 일요일에 하자", "모임은 일요일에 하자."),
            ("영화표 2장 예매할게. 서준이 온다고 했구나. 3장 예매할게.", "영화표 3장 예매할게. 서준이 온다고 했구나."),
            ("머리는 짧게 잘라 주세요. 어깨까지만 잘라주세요.", "머리는 어깨까지만 잘라 주세요."),
            ("제가 저희가 내일까지 견적을 보내 드릴게요", "제가 내일까지 견적을 보내 드릴게요."),
            ("시간 돼, 시간 괜찮으시면 내일 잠깐 뵐 수 있을까요?", "시간 괜찮으시면 내일 잠깐 뵐 수 있을까요?"),
            ("회식은 다음 주래. 다음 주.", "회식은 다음 주래."),
        ] {
            assert_eq!(put_back(said, answer), None, "{said}");
        }
    }
}
