//! 옮겨 적은 답에서 뺀 낱말에 까닭이 있는지 본다. 없으면 말한 글 전체를 그대로 둔다.

use std::ops::Range;

use super::{
    copy::Copy,
    marks::is_question,
    tok::{Tok, item, read},
};
use crate::refine::words::{has_hangul, same_josa, split_josa};

/// 뜻 없이 끼우는 말.
#[rustfmt::skip]
pub const FILLERS: [&str; 48] = [
    "음", "어", "에", "흠", "그", "저", "저기", "뭐지", "뭐냐", "뭐", "이제", "막", "약간", "있잖아", "있잖아요", "그니까", "그러니까", "아", "좀", "뭐랄까", "뭐라", "그러지", "근데", "그냥", "아참", "아차", "뭐냐면",
    "um", "uh", "oh", "like", "so", "you", "know", "basically", "well", "i", "mean", "hmm", "okay", "えーと", "えっと", "あの", "あのー", "その", "まあ", "えー", "え",
];

/// 앞의 말을 거두는 말.
#[rustfmt::skip]
pub const CUES: [&str; 23] = [
    "아니", "아니다", "아니야", "아냐", "아니요", "아니에요", "잠깐", "잠깐만", "잠깐만요", "잠시만요", "죄송해요", "죄송합니다", "미안", "정정할게요", "참",
    "no", "wait", "actually", "sorry", "never", "scratch", "생각해", "いや",
];

/// 목록의 표시가 대신하는 말.
#[rustfmt::skip]
const LINKS: [&str; 79] = [
    "그거", "있어야",
    "and", "then", "next", "finally", "first", "last", "also", "plus", "is", "but", "are", "그리고", "그다음에", "그다음", "그", "다음에", "다음",
    "먼저", "일단", "우선", "마지막에", "마지막으로", "또", "이거야", "거야", "거예요", "거고", "거랑", "거", "게", "돼", "돼요", "되고", "됩니다", "된다는", "끝이에요", "끝입니다",
    "끝", "때문이에요", "때문이야", "이거", "이렇게야", "이렇게", "첫째", "둘째", "셋째", "넷째", "첫째는", "둘째는", "셋째는", "첫", "번째로", "번째는", "번째", "하나는", "주시면", "줄게",
    "드릴게", "드릴게요", "드립니다", "알려", "알려줄게", "알려드릴게요", "알려드립니다", "말해", "정리해", "봤어", "말인데", "정도", "정도야", "정도예요", "하고", "해서", "합니다", "했어", "하기로", "있는데",
];

/// 빼면 뜻이 뒤집히는 말.
const HELD: [&str; 10] = ["말고", "대신", "안", "못", "마", "마요", "not", "without", "if", "never"];

/// 빼면 뜻이 뒤집히는 말의 처음.
const HELD_STARTS: [&str; 7] = ["아니", "않", "없", "말고", "마세", "don't", "doesn't"];

/// 말한 낱말과 뒤의 부호, 답에 옮겼는지 여부.
#[derive(Clone, Copy, Debug)]
struct Said<'a> {
    word: &'a str,
    marks: &'a str,
    kept: bool,
}

impl Said<'_> {
    fn is(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.word.eq_ignore_ascii_case(word))
    }

    fn stops(&self) -> bool {
        self.marks.contains(['.', '?', '!'])
    }

    /// "은"이나 "는"으로 무엇을 두고 한 말인지 밝혔는지 여부.
    fn is_topic(&self) -> bool {
        matches!(split_josa(self.word).1, "은" | "는" | "에는")
    }

    /// 한국어로 하는 일을 말한 낱말인지 여부.
    fn says(&self) -> bool {
        has_hangul(self.word) && acts(self.word)
    }

    /// "오니까"처럼 까닭을 말한 낱말인지 여부.
    fn gives_cause(&self) -> bool {
        ["니까", "어서", "아서", "라서"].iter().any(|end| self.word.ends_with(end))
    }

    /// 하려는 일이나 시키는 일을 말한 낱말인지 여부. 영어와 일본어에서는 가르지 못해 늘 그렇다고 본다.
    fn plans(&self) -> bool {
        !has_hangul(self.word)
            || self.is(&["가", "와"])
            || PLANS.iter().any(|end| self.word.ends_with(end))
            || read(self.word).iter().any(|tok| tok.requests() || tok.promises())
    }
}

/// 빼면 뜻이 뒤집히는 낱말인지 여부.
fn denies(word: &str) -> bool {
    let word = word.to_lowercase();
    HELD.contains(&word.as_str()) || HELD_STARTS.iter().any(|held| word.starts_with(held)) || word.ends_with("지마")
}

/// 답을 넣을 때.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum When {
    Now,
    /// 앞의 말을 거둔 것으로 보고 뺐다. 듣는 동안에는 되돌릴 수 없으므로 말이 끝난 뒤에 넣는다.
    AtEnd,
}

/// 답 `answer`에서 믿을 수 없는 물음표를 뗀 글. "밥 먹었어?"처럼 글만으로는 묻는 말인지 알 수 없는 문장에 모델이 새로 붙인 것이다.
///
/// 글의 끝은 비운다. 물은 말에 마침표를 붙이면 대답으로 읽힌다. 글의 가운데는 말한 글의 부호대로 둔다.
fn unasked(copy: &Copy, [early, late]: &[Vec<Option<usize>>; 2], answer: &str) -> String {
    let trusted = |sentence: &str| {
        !has_hangul(sentence)
            || is_question(sentence)
            || FAVORS.iter().any(|end| sentence.ends_with(end))
            || is_maybe(sentence)
    };
    // 음성 모델이 소리를 듣고 적은 물음표는 둔다.
    let heard = |end| {
        copy.words()
            .zip(early.iter().zip(late))
            .any(|((_, marks), (early, late))| asks(marks) && (*early == Some(end) || *late == Some(end)))
    };
    let (mut out, mut from, mut sentence) = (String::new(), 0, 0);
    for ((_, marks), end) in copy.words().zip(late) {
        let Some(end) = *end else { continue };
        let written = marks_at(answer, end);
        let next = end + written.len();
        if asks(written) && !heard(end) && !trusted(answer[sentence..end].trim()) {
            out += &answer[from..end];
            // 글의 끝은 비운다. 묻는 말인지 알리는 말인지 알 수 없다.
            out += if next < answer.len() { marks } else { "" };
            from = next;
        }
        if written.contains(STOPS) {
            sentence = next;
        }
    }
    out + &answer[from..]
}

const STOPS: [char; 6] = ['.', '?', '!', '。', '？', '！'];

/// 글 `text`의 `at`에 이어진 부호.
fn marks_at(text: &str, at: usize) -> &str {
    let rest = &text[at..];
    let is_mark = |c: char| STOPS.contains(&c) || matches!(c, ',' | '、' | ':');
    &rest[..rest.find(|c| !is_mark(c)).unwrap_or(rest.len())]
}

fn asks(marks: &str) -> bool {
    marks.contains(['?', '？'])
}

/// 억양이 없어도 부탁하며 묻는 말의 끝.
const FAVORS: [&str; 4] = ["줄 수 있어", "줄 수 있어요", "주실 수 있어", "주실 수 있어요"];

/// "혹시 민수 봤어"처럼 모르는 것을 꺼낸 문장인지 여부. 말끝이 어떻든 모델의 물음표를 믿는다. "혹시 몰라서 챙겼어"는 알리는 말이다.
fn is_maybe(sentence: &str) -> bool {
    let mut words = sentence.split_whitespace();
    words.any(|word| word == "혹시")
        && !words.next().is_some_and(|next| next.starts_with("몰라") || next.starts_with("모르"))
}

/// 모델의 답 `answer`에서 `said` 대신 넣을 글과 넣을 때. 말한 낱말을 옮겨 적은 글이 아니거나 까닭 없이 뺀 낱말이 있으면 `None`이다.
pub fn check(said: &str, answer: &str) -> Option<(String, When)> {
    let copy = Copy::new(said);
    let kept = copy.kept(answer)?;
    // "우유 샀어?"의 물음표가 없어지면 물은 말이 알린 말이 된다.
    if copy
        .words()
        .zip(&kept[1])
        .any(|((_, marks), end)| asks(marks) && end.is_some_and(|end| !asks(marks_at(answer, end))))
    {
        return None;
    }
    let answer = unasked(&copy, &kept, answer);
    let items: Vec<&str> = answer.lines().filter_map(item).collect();
    let list = !items.is_empty();
    // "주차하고 담배 피우는 건 안 됩니다"의 "안"은 모든 항목에 걸린다. 나누면 마지막 항목에만 남는다.
    let denied = |item: &str| {
        let item = item.trim_end_matches(['.', '!']);
        let (rest, last) = item.rsplit_once(' ').unwrap_or(("", item));
        ["마", "마요", "마세요", "마십시오"].contains(&last)
            || rest.ends_with(" 안") && last.starts_with(['되', '돼', '됩', '된', '됨'])
    };
    if let Some((last, rest)) = items.split_last()
        && denied(last)
        && !rest.iter().copied().any(denied)
    {
        return None;
    }
    let words = |kept: &[Option<usize>]| -> Vec<Said> {
        copy.words().zip(kept).map(|((word, marks), kept)| Said { word, marks, kept: kept.is_some() }).collect()
    };
    let [early, late] = kept.each_ref().map(|kept| words(kept));
    // 같은 낱말이 여럿이면 앞의 것을 옮긴 것으로도, 뒤의 것을 옮긴 것으로도 읽힌다. 뒤에 한 말을 통째로 뺀 것으로 읽히면 안 된다.
    let end = early.iter().rposition(|word| word.kept).map_or(0, |last| last + 1);
    if end < early.len() {
        reason(&early, end..early.len(), list)?;
    }
    let when = all(&late, list).or_else(|| all(&early, list))?;
    Some((answer, when))
}

/// 뺀 묶음마다 까닭이 있으면 넣을 때.
fn all(words: &[Said], list: bool) -> Option<When> {
    let (mut at, mut when) = (0, When::Now);
    while at < words.len() {
        let len = words[at..].iter().take_while(|word| !word.kept).count();
        if len > 0 {
            when = when.max(reason(words, at..at + len, list)?);
        }
        at += len + 1;
    }
    Some(when)
}

/// 이어서 뺀 낱말 `run`에 까닭이 있으면 넣을 때.
///
/// 군말, 되풀이한 말, 고쳐 말하기 전의 말만 뺄 수 있다. 나머지는 어느 낱말이 빠져도 까닭이 없다.
fn reason(words: &[Said], run: Range<usize>, list: bool) -> Option<When> {
    let Range { start, end } = run;
    // "세 가지가 있는데"처럼 목록의 표시가 대신하는 말과 함께 뺀 수만 항목의 수다. "사과 세 개"의 수는 아니다.
    let heads = ["있", "가지", "번째"];
    let listed = list && words[start..end].iter().any(|word| heads.iter().any(|head| word.word.contains(head)));
    let empty = |at: usize| {
        let word = &words[at];
        is_filler(words, at, end) || list && word.is(&LINKS) || listed && counts(word.word)
    };
    let gap = Gap {
        words,
        start,
        run: &words[start..end],
        real: (start..end).filter(|&at| !empty(at)).map(|at| &words[at]).collect(),
        before: (0..start).filter(|&at| words[at].kept && !empty(at)).map(|at| &words[at]).collect(),
        after: words[end..].iter().filter(|word| word.kept).take(14).collect(),
    };
    if gap.real.is_empty() {
        return Some(When::Now);
    }
    // "정문 아니 후문"에서 "아니"만 빼면 두 말이 모두 남고, "제 거 아니에요"에서 빼면 뜻이 뒤집힌다.
    if gap.real.iter().all(|word| word.is(&CUES)) {
        return None;
    }
    // "4 4 7 1"의 숫자는 되풀이한 것이 뜻이다.
    if gap.real.iter().all(|word| word.word.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    gap.repeated().or_else(|| if gap.adds() { None } else { gap.restarted().or_else(|| gap.replaced()) })
}

/// `end`의 앞까지 이어서 뺀 말 가운데 `at`번째 낱말이 군말인지 여부. 문장의 성분이기도 한 것은 놓인 자리를 본다.
fn is_filler(words: &[Said], at: usize, end: usize) -> bool {
    // 말이 끊긴 자리인지 여부. "I like it"의 "like"와 "Do you know Kim?"의 "you know"는 군말이 아니다.
    let apart = |from: usize, to: usize| !words[to].marks.is_empty() || from == 0 || !words[from - 1].marks.is_empty();
    let pair = |from: usize| {
        let [one, two, ..] = &words[from..] else { return false };
        let phrase = one.is(&["you"]) && two.is(&["know"]) || one.is(&["i"]) && two.is(&["mean"]);
        phrase && !words[from + 1].marks.is_empty() && apart(from, from)
    };
    match words[at].word.to_lowercase().as_str() {
        "you" | "i" => pair(at),
        "know" | "mean" => at > 0 && pair(at - 1),
        // "이 가방은 저 가방보다 크다."의 "저"도 군말이 아니다.
        "like" | "so" | "well" => apart(at, at),
        "저" => apart(at, at) || at > 0 && !words[at - 1].kept && words[at - 1].is(&FILLERS),
        // "저기 있는 상자"
        "저기" => !words.get(end).is_some_and(|next| next.word.starts_with("있")),
        "뭐" => !words.get(end).is_some_and(Said::says),
        _ => words[at].is(&FILLERS),
    }
}

/// 답에서 이어서 빠진 말 하나와 그 둘레.
struct Gap<'a> {
    words: &'a [Said<'a>],
    /// 빠진 말이 시작하는 자리.
    start: usize,
    run: &'a [Said<'a>],
    /// `run`에서 군말을 뺀 것.
    real: Vec<&'a Said<'a>>,
    /// 앞뒤에서 답에 남은 낱말. 앞의 것에는 군말이 없다.
    before: Vec<&'a Said<'a>>,
    after: Vec<&'a Said<'a>>,
}

impl Gap<'_> {
    /// 바로 앞이나 뒤에 남은 말을 되풀이했다. 쉼표로 끊어 되풀이한 것은 힘주어 한 말이다.
    fn repeated(&self) -> Option<When> {
        let Self { real, before, after, .. } = self;
        // "문 앞에 두고 가 주세요. 문 앞에."처럼 다 말한 뒤에 덧붙였다.
        // 마지막 "주세요."만 빼면 문장이 끊긴다.
        let told = before.last().is_some_and(|last| {
            last.stops() || last.says() && !last.word.ends_with('고') && !real.iter().all(|word| word.says())
        }) && !real.iter().any(|word| denies(word.word));
        if after.is_empty() && told && real.iter().all(|word| before.iter().any(|old| same(old.word, word.word))) {
            return Some(When::AtEnd);
        }
        // 앞의 것을 남길 때는 글자까지 같아야 한다. "온라인으로 온라인으로만"에서는 뒤의 것을 남긴다.
        let old = before.len().checked_sub(real.len()).map(|at| &before[at..]);
        let echoes = old.is_some_and(|old| old.iter().zip(real).all(|(a, b)| a.word.eq_ignore_ascii_case(b.word)))
            || !self.owns() && after.len() >= real.len() && after.iter().zip(real).all(|(a, b)| same(a.word, b.word));
        let paused = |word: &&Said| word.marks.contains(',');
        let stressed = self.run.len() == 1 && (paused(&real[0]) || before.last().is_some_and(paused));
        (echoes && !stressed).then_some(When::Now)
    }

    /// 하던 말을 맺지 않고 같은 말부터 다시 시작했다. 다시 말하지 않은 것은 "자꾸"처럼 이름도 값도 아닌 마지막 낱말 하나만 뺄 수 있다.
    ///
    /// "할머니가 약을 할머니가"의 "약을"은 꺼냈다가 그만둔 말이므로 남긴다.
    fn restarted(&self) -> Option<When> {
        let (first, rest) = self.real.split_first()?;
        let again =
            !rest.is_empty() && self.after.first().is_some_and(|next| same(next.word, first.word)) && !self.owns();
        let last = rest.last().filter(|last| last.is(&ADVERBS));
        let said = &rest[..rest.len() - usize::from(last.is_some())];
        // "3월 10일에서 3월 20일로"의 앞은 다시 말한 것이 아니라 바뀌기 전의 값이다.
        let from = |word: &&&Said| is_value(word.word) && matches!(split_josa(word.word).1, "에서" | "부터");
        if said.iter().any(|word| from(&word)) {
            return None;
        }
        // 맺은 부탁을 같은 말로 시작해 또 했으면 다시 시작한 것이 아니다. "민지한테 사과를 줘. 민지한테 배를 줘."
        let ended = self.run.last().is_some_and(|last| last.stops() && last.says());
        (again && !ended && self.cue().is_none() && said.iter().all(|old| self.refilled(old, true)))
            .then(|| self.when())
    }

    /// 마음을 바꿨다. 분명히 거두었거나, 거둔 말의 자리를 뒤에 남은 말이 다시 채운다.
    fn replaced(&self) -> Option<When> {
        let Self { run, real, after, .. } = self;
        let cue = self.cue();
        let stop = run.iter().position(Said::stops).map(|stop| stop + 1);
        let (taken, rest) = run.split_at(cue.into_iter().chain(stop).min()?);
        // "꽃은 식탁에 놔줘. 아니다. 현관에 놔줘."에서 "식탁에"나 "아니다"가 남으면 거둔 말의 일부만 뺀 것이다.
        let left = self.words[..self.start].last().filter(|last| last.kept && !last.stops());
        let twin = |left: &Said, new: &Said| {
            let (old, now) = (split_josa(left.word).1, split_josa(new.word).1);
            let slot = !left.is_topic() && !old.is_empty() && same_josa(old) == same_josa(now);
            slot || same(left.word, new.word)
        };
        let halfway = left.is_some_and(|left| {
            // "첫째"와 "둘째", "화요일"과 "목요일"
            let unit = |word: &Said| word.word.chars().last().filter(|_| word.word.chars().count() > 1);
            after.iter().take(2).any(|next| next.is(&CUES))
                || after.iter().take(4).any(|new| twin(left, new))
                || after.first().is_some_and(|next| unit(left).is_some() && unit(left) == unit(next))
        });
        if halfway {
            return None;
        }
        let taken: Vec<&Said> = taken.iter().filter(|word| real.iter().any(|one| std::ptr::eq(*one, *word))).collect();
        let denied = !after.is_empty() && (0..run.len()).any(|at| run[at].is(&DENIALS) && !self.states(at));
        // "면이 하나도 없네."처럼 까닭을 말하고 다시 정했으면 바뀐 것이 무엇인지 몰라도 된다.
        // "그냥 택시 탈게."
        let settled = rest.iter().chain(after.first().copied()).any(|word| word.is(&TURNS[..3]));
        let refilled = denied
            || cue.is_none() && (settled || rest.iter().any(Said::stops))
            || taken.iter().any(|word| (cue.is_some() || !word.says()) && self.refilled(word, cue.is_some()));
        // 거두는 말이 없으면 하려던 일이 같고 그 안의 것만 바뀌었을 때만 고쳐 말한 것으로 본다. "형은 6시에 온대. 누나는 7시에 온대."는 둘 다
        // 사실이고, "창문 닫아 주세요. 불 꺼 주세요."는 두 가지 일이다.
        // 바뀐 것이 둘이면 다른 일이다. "내일 병원에 가야 해. 모레 은행에 가야 해."
        let moved = taken.iter().filter(|word| !word.says() && !after.iter().any(|new| same(new.word, word.word)));
        let single = settled || rest.iter().any(Said::stops) || moved.count() < 2;
        let next = after.iter().position(|word| word.stops()).map_or(after.len(), |stop| stop + 1);
        // 사람이나 물건만 바뀐 것은 둘 다 하라는 말일 때가 많다. "지호한테 메일 보내 줘. 은서한테 메일 보내 줘."
        let told = taken.iter().any(|one| one.is_topic() && after[..next].iter().any(|two| same(one.word, two.word)));
        let value = taken.iter().any(|old| {
            is_value(old.word)
                && !after.iter().any(|new| new.word == old.word)
                && after.iter().any(|new| is_value(new.word))
        });
        let beside = rest.iter().chain(after.iter().copied().take(2)).any(|word| word.is(&BESIDE));
        let because = rest.iter().any(Said::stops) || rest.last().is_some_and(Said::gives_cause);
        let clear = settled || because || beside || told || value;
        let planned = cue.is_some()
            || taken.last().is_some_and(|last| last.plans())
                && single
                && clear
                && !taken.iter().all(|word| word.says())
                && (settled || does_same(&taken, after) || rest.iter().any(|word| word.is(&["it"])));
        // "저녁에는", "나머지는"처럼 새로 꺼낸 것이 있으면 다른 일이다.
        let other = !denied && after[..next].iter().any(|word| self.opens(word));
        // "발표는"처럼 무엇을 두고 한 말인지와, "가져와 줘"처럼 무엇을 한다는 말은 뒤에도 있어야 한다.
        let topic = real[0].is_topic() && !after.iter().any(|new| same(new.word, real[0].word));
        let halved = taken.iter().any(|word| word.says()) && !after.iter().any(|word| acts(word.word));
        // 거두는 말 뒤에는 정한 말이 온다. 거기서는 "차 막히니까"처럼 맺은 까닭만 뺄 수 있다.
        // 거두는 말이 없으면 문장째 빼야 한다. "7시로 맞춰줘. 6시 40분으로"에서 "6시"까지 빼면 정한 말이 바뀐다.
        let open = |last: &Said| {
            let light = [&CUES[..], &FILLERS, &BESIDE, &TURNS].iter().any(|words| last.is(words));
            let whole = last.stops() || light || last.gives_cause() || cue.is_some() && last.says();
            !whole && !self.before.iter().any(|old| same(old.word, last.word))
        };
        let decided = |word: &Said| {
            let asks = read(word.word).iter().any(Tok::requests);
            !word.is(&CUES) && (asks || cue.is_some() && denies(word.word) && !word.is(&BESIDE))
        };
        // "케이크는 초코로 주문할게. 맞다 지우가 초코를 못 먹지. 딸기로"에서 가운데만 빼면 "케이크는"이 까닭에 붙는다.
        // "요금제를 basic으로, 아니다, premium으로 바꿔 주세요."에서 바뀌지 않은 "요금제를"까지 빠지면 안 된다.
        let detail = cue.is_some()
            && taken.iter().any(|word| {
                let josa = split_josa(word.word).1;
                ["을", "를", "까지"].contains(&josa) && !after.iter().any(|new| new.word.contains(josa))
            });
        let stray = !denied
            && left.is_some()
            && taken.iter().any(|word| word.says() && word.plans())
            && after[..next].last().is_some_and(|last| last.says() && !last.plans());
        let lost = stray
            || detail
            || taken.iter().any(|word| denies(word.word))
            || rest.last().is_some_and(open)
            || rest.iter().any(decided);
        let fits = !taken.is_empty() && refilled && planned && !other && !topic && !halved && !lost;
        fits.then_some(if denied { When::Now } else { When::AtEnd })
    }

    fn when(&self) -> When {
        if self.run.iter().any(Said::stops) { When::AtEnd } else { When::Now }
    }

    fn refilled(&self, old: &Said, cued: bool) -> bool {
        self.after.iter().any(|new| refills(old.word, new.word, cued))
    }

    /// 거두는 말이 있는 자리.
    fn cue(&self) -> Option<usize> {
        (0..self.run.len()).find(|&at| self.run[at].is(&CUES) && !self.states(at))
    }

    /// 바로 앞에서 말이 끊겼거나 "oh", "no" 따위가 있는지 여부.
    fn stands(&self, at: usize) -> bool {
        let old = (self.start + at).checked_sub(1).map(|at| &self.words[at]);
        old.is_none_or(|old| !old.marks.is_empty() || old.is(&["oh", "no", "actually"]))
    }

    /// "적자가 아니다", "내 거 아니야"처럼 거두는 말이 아니라 그렇지 않다고 한 말인지 여부.
    fn states(&self, at: usize) -> bool {
        let old = at.checked_sub(1).map(|at| &self.run[at]).or(self.before.last().copied());
        // "He said no,"의 "no"와 "then wait thirty seconds"의 "wait"
        self.run[at].word.is_ascii() && !self.stands(at)
            || self.run[at].is(&["아니다", "아니야", "아냐"])
                && old.filter(|old| old.marks.is_empty()).is_some_and(|old| {
                    ["이", "가", "은", "는", "도"].contains(&split_josa(old.word).1) || old.word.ends_with(['거', '건'])
                })
    }

    /// "엄마가 엄마 친구를 만났대"의 뒤의 "엄마"처럼, 다시 나온 이름이 다른 것을 꾸미는지 여부.
    fn owns(&self) -> bool {
        let [one] = self.real[..] else { return false };
        let twin = |next: &&Said| next.marks.is_empty() && has_hangul(next.word) && next.word == stem(one.word);
        !split_josa(one.word).1.is_empty() && self.after.first().is_some_and(twin)
    }

    /// 앞에서 말하지 않은 것을 새로 꺼낸 말인지 여부. "5명은"처럼 수를 말한 것은 아니다.
    fn opens(&self, word: &Said) -> bool {
        word.is_topic()
            && !["명은", "개는", "장은", "시는"].iter().any(|count| word.word.ends_with(count))
            && !self.words.iter().any(|old| !std::ptr::eq(old.word, word.word) && same(old.word, word.word))
    }

    /// 뒤의 말이 앞의 말에 덧붙인 것이라 앞의 말도 남아야 하는지 여부. "우유 사 와. 우유 말고 두유도 사 와."
    fn adds(&self) -> bool {
        let more = |word: &Said| word.word.ends_with('도') || word.word.ends_with("까지") || word.is(&MORE);
        let after = || self.after.iter().copied();
        let rest = self.run.iter().skip_while(|word| !word.stops()).skip(1).chain(after());
        after().take(3).any(|word| word.word.ends_with('도'))
            || after().any(|word| word.is(&BOTH))
            || rest.skip_while(|word| !word.is(&BESIDE)).take(5).any(more)
            || self.run.iter().skip(1).chain(after().take(2)).any(|word| word.is(&AND))
    }
}

/// 혼자서는 뜻이 없어 뒤의 말이 있어야 하는 말.
const ADVERBS: [&str; 12] =
    ["먼저", "if", "너무", "자꾸", "아직", "다시", "빨리", "벌써", "계속", "언제", "어디", "왜"];

/// 뒤의 말이 앞의 말에 덧붙인 것임을 알리는 말.
const MORE: [&str; 6] = ["또", "더", "추가로", "별개로", "too", "also"];

/// 앞의 말과 나란히 놓는 말.
const AND: [&str; 4] = ["그리고", "아니면", "또는", "or"];

/// 앞에서 말한 것까지 모두 하라는 말.
const BOTH: [&str; 3] = ["둘", "그것까지", "both"];

/// 다르게 하기로 했음을 알리는 말.
const TURNS: [&str; 5] = ["그냥", "차라리", "역시", "그럼", "그러면"];

/// 앞의 말을 빼고 말하는 것을 알리는 말. 뒤에 [`MORE`]가 있으면 둘 다 하라는 말이다.
const BESIDE: [&str; 6] = ["말고", "말고도", "외에", "빼고", "별개로", "just"];

/// 하려는 일이나 시키는 일을 말하는 끝. 지난 일과 들은 일은 바뀌지 않는다.
const PLANS: [&str; 14] =
    ["자", "까", "래", "게", "가요", "와요", "시다", "겠다", "해", "사와", "려와", "져와", "나와", "들어와"];

/// 두 말이 같은 일을 하려는 것인지 여부. 조사가 없는 낱말 가운데 첫 글자가 받침만 다른 것이 있거나, 뒤에서 "하자"로 받았는지 본다.
fn does_same(old: &[&Said], new: &[&Said]) -> bool {
    let korean = old.iter().any(|word| has_hangul(word.word));
    let root = |word: &&Said| word.word.chars().next().map(|c| (c as u32).wrapping_sub(0xac00) / 28);
    let helps = |word: &Said| HELPS.iter().any(|help| word.word.starts_with(help));
    let bare = |words: &[&Said]| -> Vec<Option<u32>> {
        words
            .iter()
            .filter(|word| (split_josa(word.word).1.is_empty() || word.says()) && !helps(word))
            .map(root)
            .collect()
    };
    if korean {
        let (old, new) = (bare(old), bare(new));
        let roots = |text: &str| -> Vec<_> { text.chars().map(|c| Some((c as u32 - 0xac00) / 28)).collect() };
        let (does, goes) = (roots("하해"), roots("타가걸"));
        let moves = old.iter().any(|root| goes.contains(root));
        return new.iter().any(|root| old.contains(root) || does.contains(root) || moves && goes.contains(root));
    }
    let same = |one: &&Said| one.word.len() > 3 && new.iter().any(|two| one.word.eq_ignore_ascii_case(two.word));
    old.iter().any(same)
}

/// 다른 동사 뒤에서 도와주는 말.
const HELPS: [&str; 6] = ["줘", "주세", "주시", "주십", "줄래", "드리"];

/// 앞의 말을 분명히 거두는 말.
const DENIALS: [&str; 6] = ["아니", "아니다", "아니야", "아냐", "no", "いや"];

/// 하는 일을 말한 낱말인지 여부. 영어와 일본어에서는 가르지 못해 늘 그렇다고 본다.
fn acts(word: &str) -> bool {
    !has_hangul(word) || read(word).iter().any(|tok| tok.is_verb() || tok.is_surely_verb() || tok.requests())
}

fn stem(word: &str) -> &str {
    split_josa(word).0
}

/// 조사만 다른 낱말인지 여부. "회의"의 "의"처럼 이름의 끝이 조사로 읽힐 수 있다.
fn same(a: &str, b: &str) -> bool {
    [(a, stem(b)), (stem(a), b), (stem(a), stem(b))].iter().any(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// 뒤의 `new`가 앞의 `old`가 있던 자리를 다시 채우는지 여부. "로"나 "에"처럼 자리가 하나뿐인 조사는 같기만 하면 되고, 다른 조사는 거둔다는
/// 말이 있었을 때(`cued`)만 본다.
fn refills(old: &str, new: &str, cued: bool) -> bool {
    let long = |word: &str| word.chars().count() > if word.is_ascii() { 3 } else { 1 };
    let tail =
        |word: &str| word.char_indices().rev().nth(1).filter(|_| !word.is_ascii()).map(|(at, _)| word[at..].to_owned());
    let josa = split_josa(old).1;
    (long(stem(old)) || old == new) && same(old, new)
        || is_value(old) && is_value(new)
        || tail(old).is_some() && tail(old) == tail(new)
        || ["게", "자"].iter().any(|end| old.ends_with(end) && new.ends_with(end))
        || (cued || ["로", "으로", "에", "에서", "한테", "에게"].contains(&josa))
            && !josa.is_empty()
            && same_josa(josa) == same_josa(split_josa(new).1)
}

/// "이렇게 세 가지예요"처럼 항목의 수를 센 말인지 여부.
fn counts(word: &str) -> bool {
    let unit = word.trim_start_matches(|c: char| c.is_ascii_digit() || "한두세네".contains(c));
    unit.is_empty() || unit.starts_with("가지") || ["개", "개야", "개예요", "개입니다", "건입니다"].contains(&unit)
}

/// 수나 때를 말한 낱말인지 여부.
fn is_value(word: &str) -> bool {
    #[rustfmt::skip]
    const TIMES: [&str; 58] = [
            "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
        "오늘", "내일", "모레", "글피", "어제", "월요일", "화요일", "수요일", "목요일", "금요일", "토요일", "일요일", "오전", "오후", "아침", "점심", "저녁", "밤", "주말", "다음", "이번",
        "한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "스무", "서른",
        "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "noon", "tonight", "tomorrow", "today", "morning", "evening",
    ];
    let low = word.to_lowercase();
    let time =
        |time: &str| if time.chars().count() > 1 && !time.is_ascii() { low.starts_with(time) } else { low == time };
    word.contains(|c: char| c.is_ascii_digit()) || TIMES.iter().any(|name| time(name))
}
