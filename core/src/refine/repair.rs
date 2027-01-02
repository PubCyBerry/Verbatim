//! 스스로 고친 말을 반영한다. "세 시, 아니 네 시에"를 "네 시에"로 바꾼다.
//!
//! "아니", "actually"는 다른 뜻으로도 쓰이므로, 앞뒤의 말이 같은 종류이거나 문장의 모양이 겹칠 때만 고친 말로 본다.

use std::ops::Range;

use super::{
    doc::{Doc, Token},
    edit::Kind,
    value::{Part, Rank, digit, is_money, is_sino, ordinal, parts, parts_before, small_number, starts_with_money},
    words::{has_hangul, is_hangul, may_end_clause, same_josa, split_josa},
};
use crate::polish::mend::{is_only_value, is_partial};

/// 고친 말 앞에서 하는 말.
#[derive(Clone, Copy, Debug, Default)]
struct Cue {
    start: usize,
    end: usize,
    english: bool,
    /// 고친다고 분명히 말했는지 여부. 물음에 대한 답이 아니라 고친 말이다.
    sure: bool,
    /// "아 맞다"인지 여부. 다른 일이 떠올랐을 때도 쓴다.
    recalls: bool,
}

const SIGHS: [&str; 4] = ["아", "앗", "아이고", "아차"];
const ENGLISH_SIGHS: [&str; 4] = ["oh", "ah", "or", "well"];

/// (말, 고친다는 뜻이 분명한지). 여러 낱말로 된 것은 긴 것이 앞에 있어야 한다.
#[rustfmt::skip]
const CUES: [(&[&str], bool); 13] = [
    (&["그게", "아니라"], true), (&["그게", "아니고"], true), (&["아", "맞다"], true),
    (&["잘못", "말했다"], true), (&["잘못", "말했네"], true), (&["잘못", "말했네요"], true),
    (&["잘못", "말했어요"], true), (&["아니"], false), (&["아니다"], true), (&["정정"], true),
    (&["정정할게요"], true), (&["정정합니다"], true), (&["정정하겠습니다"], true),
];
#[rustfmt::skip]
const ENGLISH_CUES: [(&[&str], bool); 9] = [
    (&["make", "that"], true), (&["i", "mean"], true), (&["i'm", "sorry"], true), (&["no"], false), (&["wait"], true),
    (&["actually"], true), (&["sorry"], true), (&["rather"], true), (&["correction"], true),
];

/// 서술어로도 쓰므로 바로 앞이 끊겼을 때만 고친다는 말이다. "세 시에 정정합니다"
const PREDICATES: [&str; 6] = ["정정", "정정할게요", "정정합니다", "정정하겠습니다", "잘못", "아"];

/// 고친 말 앞에 붙는 말. "let's do 3 pm"의 "let's do"
#[rustfmt::skip]
const LEAD_INS: [&[&str]; 14] = [
    &["let's", "make", "it"], &["let's", "do"], &["let's", "say"], &["let's", "try"], &["make", "it"], &["i", "meant"],
    &["it", "should", "be"], &["it's"], &["it", "is"], &["that's"], &["how", "about"], &["do"], &["i'd", "say"],
    &["change", "it", "to"],
];

const PREPOSITIONS: [&str; 14] =
    ["at", "on", "by", "in", "for", "to", "from", "until", "with", "around", "before", "after", "about", "of"];

/// 고친 값 뒤에 이런 말이 이어지면 앞 문장의 나머지로 읽을 수 있다. 동사가 오면 새 문장이다.
#[rustfmt::skip]
const GOES_ON: [&str; 38] = [
    "at", "on", "by", "in", "for", "to", "from", "until", "with", "around", "before", "after", "about", "of",
    "because", "if", "so", "instead", "please", "morning", "afternoon", "evening", "night", "though", "then", "when",
    "and", "or", "but", "since", "while", "tomorrow", "today", "am", "pm", "sharp", "next", "this",
];

/// 이름 앞에 오는 말.
#[rustfmt::skip]
const BEFORE_NAMES: [&str; 22] = [
    "to", "with", "for", "from", "by", "call", "tell", "ask", "email", "meet", "text", "invite", "cc", "message", "ping",
    "told", "asked", "called", "emailed", "met", "invited", "messaged",
];

pub fn run(doc: &mut Doc) {
    doc.sweep(|doc, at| match cue(&doc.tokens, at) {
        // 고친 말을 다시 고칠 수 있다. "세 시, 아니 네 시, 아니 다섯 시"
        Some(cue) if repair(doc, cue) => at.saturating_sub(8),
        Some(cue) => cue.end,
        None => at + 1,
    });
}

fn starts_with(tokens: &[Token], at: usize, words: &[&str]) -> bool {
    let end = at + words.len();
    tokens.get(at..end).is_some_and(|tokens| {
        // 말 사이가 끊겼으면 한 표현이 아니다.
        tokens.iter().zip(words).all(|(t, w)| t.is(w)) && tokens[..words.len() - 1].iter().all(|t| t.tail.is_empty())
    })
}

fn cue(tokens: &[Token], start: usize) -> Option<Cue> {
    // 신호가 될 수 없는 낱말이 대부분이므로 첫 글자로 먼저 거른다.
    const FIRST: [char; 16] = ['아', '앗', '그', '잘', '정', 'o', 'a', 'w', 'm', 'i', 'n', 's', 'r', 'c', '차', '맞'];
    if !tokens[start].key.starts_with(FIRST) {
        return None;
    }
    let mut cue = Cue { start, end: start, ..Cue::default() };
    let (mut found, mut sighed) = (false, false);
    let paused = start > 0 && tokens[start - 1].paused;
    while let Some(token) = tokens.get(cue.end).filter(|token| !token.asks()) {
        let list = [(&CUES[..], false), (&ENGLISH_CUES[..], true)];
        let next = list.into_iter().find_map(|(list, english)| {
            let found = list.iter().find(|(words, _)| starts_with(tokens, cue.end, words));
            found.map(|(words, sure)| (words, *sure, english))
        });
        if let Some((words, sure, english)) = next {
            // "오늘은 아니다"는 부정이다.
            let denies = |t: &Token| matches!(split_josa(&t.key).1, "은" | "는" | "이" | "가");
            let denied = words[0] == "아니다" && !sighed && start > 0 && !paused && denies(&tokens[start - 1]);
            if PREDICATES.contains(&words[0]) && !paused || denied {
                return None;
            }
            cue.recalls |= *words == ["아", "맞다"];
            cue.end += words.len();
            (cue.english, cue.sure, found) = (english, cue.sure || sure, true);
        } else if !found && (token.among(&SIGHS) || token.among(&ENGLISH_SIGHS)) {
            cue.end += 1;
            sighed = true;
        } else {
            break;
        }
    }
    cue.sure |= sighed;
    // 영어의 "no"는 "there is no time"처럼 문장 안에서 다른 뜻으로 쓰인다.
    let set_off = !cue.english || paused || cue.end - start > 1;
    (start > 0 && cue.end < tokens.len() && found && set_off).then_some(cue)
}

fn repair(doc: &mut Doc, cue: Cue) -> bool {
    let tokens = &doc.tokens;
    let end = doc.sentence_end(cue.end);
    // "왜"가 이어지면 따지는 말이고, "제일"이 이어지면 "한국에서 아니 세계에서"처럼 부풀린 말일 수 있다.
    if tokens[cue.end..end].iter().any(|t| t.among(&["왜", "어떻게", "무슨", "제일", "가장", "why"])) {
        return false;
    }
    let previous = &tokens[cue.start - 1];
    // "요금은 2만 5천 원이야. 아니 6천 원."처럼 뒤에 값만 말한 것은 앞 문장의 어느 말을 어떻게 바꿀지 따로 정한다(`restate`).
    // "300만 원, 아니 350만 원이었어요"처럼 바로 이어 고친 것은 어느 말인지 분명하다.
    if !cue.english && previous.ends() && !previous.asks() && is_only_value(&doc.written(cue.end..end).0) {
        return false;
    }
    // 물은 다음의 "아니", "no"는 대답이다.
    if previous.asks() && !cue.sure {
        return false;
    }
    // "비밀번호를 아니"의 "아니"는 "알다"일 수 있고, "내일이 아니"는 "아니고"를 줄인 말일 수 있다.
    if !cue.english && !previous.paused && matches!(split_josa(&previous.key).1, "을" | "를" | "이" | "가") {
        return false;
    }
    // "wait until Tuesday", "sorry for Tuesday"
    if cue.english && !tokens[cue.end - 1].paused && tokens[cue.end].among(&PREPOSITIONS) {
        return false;
    }
    if undecided(tokens, cue, end) || says_mean(tokens, cue) && tells_another(tokens, cue, end) {
        return false;
    }
    // "2만 5천 원, 아니 6천 원"은 2만 6천 원일 수도 6천 원일 수도 있다.
    if let Some(new) = money(&tokens[..end], value_start(tokens, cue.end))
        && let Some(old) = last_money(&tokens[..cue.start], doc.sentence_start(cue.start - 1))
        && is_partial(old, new)
    {
        return false;
    }
    adjacent(doc, cue, end)
        || thing(doc, cue, end)
        || person(doc, cue)
        || resumed(doc, cue, end)
        || restated(doc, cue, end)
        || replaced_later(doc, cue, end)
}

/// 고른 것이 없어 앞의 말도 남겨야 하는지 여부. "세 시에 갈까 아니 네 시에 갈까 고민이에요", "월요일이야 아니 화요일이야?"
fn undecided(tokens: &[Token], cue: Cue, end: usize) -> bool {
    #[rustfmt::skip]
    const OPEN: [&str; 28] = [
        "양쪽", "똑같이", "골고루", "하나씩", "반씩", "둘다", "하나만", "가능한", "까먹", "기억", "궁금",
        "고민", "아무", "상관", "헷갈", "모르", "고르", "골라", "고를", "선택", "의견", "갈리", "갈려", "번갈", "어느", "마음대로",
        "원하는", "편한",
    ];
    if cue.english {
        return false;
    }
    let previous = &tokens[cue.start - 1];
    // "세 시에 온다며. 아니 네 시에 온다며."는 따지는 말이다.
    if ["다며", "라며", "다면서", "라면서"].iter().any(|ending| previous.key.ends_with(ending)) {
        return true;
    }
    let rest = &tokens[cue.end..end];
    let open = |t: &Token| {
        OPEN.iter().any(|word| t.key.starts_with(word)) || {
            // "언제든", "어느 쪽이든"
            t.key.ends_with('든') && !t.is("모든")
                || t.key.ends_with("든지")
                || t.among(&["둘", "둘은", "둘이", "둘을", "중", "중에", "중에서", "가운데", "할지"])
        }
    };
    let asks = |t: &Token| t.asks() || ["까", "까요", "냐"].iter().any(|ending| t.key.ends_with(ending));
    // 끊지 않고 물으면 둘 가운데 하나를 고르라는 말일 수 있다.
    let clause = may_end_clause(&previous.key) || previous.key.ends_with(['야', '요']);
    // "세 시에 만날까?"는 둘 가운데 어느 쪽인지 묻는 말이 아니다. 이런 끝말이 아니면 고치지 않는다.
    const PROPOSES: [&str; 18] = [
        "만날까",
        "만날까요",
        "볼까",
        "볼까요",
        "갈까",
        "갈까요",
        "할까",
        "할까요",
        "예매할까",
        "줄래",
        "줄래요",
        "주실래요",
        "갖다주실래요",
        "볼래",
        "볼래요",
        "올래",
        "올래요",
        "갈래요",
    ];
    let last = &rest[rest.len() - 1];
    // "주실 수 있나요?"
    let able = rest.len() > 1 && rest[rest.len() - 2].is("수") && last.key.starts_with("있");
    let person = matches!(split_josa(&previous.key).1, "한테" | "에게" | "께");
    // 사람을 바꾼 것은 부탁할 때만 고친 말로 본다. "지수한테 전화해 줄래?"
    // "월요일 아니 화요일에 언제 볼까?"
    let picks = |t: &Token| {
        ["언제", "어디", "누구", "뭐", "무엇", "어떤", "몇", "누가"].iter().any(|word| t.key.starts_with(word))
    };
    let proposes =
        last.among(&PROPOSES) && (!person || last.key.contains("줄래") || last.key.contains("주실래")) || able;
    // "오늘 아니 내일 볼까?"는 "오늘 아니면 내일"일 수 있다. "월요일 아니 화요일에 볼까?"와 다르다.
    let fixed = parts(&tokens[..end], value_start(tokens, cue.end));
    let day = |part: &Part| matches!(part.rank, Rank::Week | Rank::Month | Rank::Day | Rank::HalfDay);
    let either = fixed.last().is_some_and(|part| part.josa.is_empty() && day(part));
    let choice = asks(last) && (clause || !previous.paused && (!proposes || either || rest.iter().any(picks)));
    let wonders = ["까", "나", "냐", "니"].iter().any(|ending| previous.key.ends_with(ending));
    // "월요일 아니 화요일 되는 날 와요"
    let new = parts(&tokens[..end], value_start(tokens, cue.end));
    let day = new.last().filter(|part| part.josa.is_empty()).is_some_and(|part| {
        tokens[part.range.end..end].windows(2).take(2).any(|pair| {
            let describes = pair[0].key.chars().last().is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 4);
            describes && ["날", "때", "시간"].contains(&split_josa(&pair[1].key).0)
        })
    });
    // "네 시인지 확인해 주세요"
    let whether = |t: &Token| ["인지", "일지", "였는지", "이었는지"].iter().any(|ending| t.key.ends_with(ending));
    day || rest.iter().any(whether)
        || rest.iter().any(open)
        || !cue.sure && !previous.ends() && (choice || wonders && may_end_clause(&previous.key))
}

/// 앞의 문장과 견주려고 새로 꺼낸 주제인지 여부. "오늘은 두 시에 왔어요. 아니 어제는 두 시에 왔어요."
fn contrasts(new: &[Part]) -> bool {
    new.iter().any(|part| part.josa.ends_with(['은', '는']))
}

/// 고친 값이 시작하는 곳. 앞에 붙은 말은 건너뛴다.
fn value_start(tokens: &[Token], at: usize) -> usize {
    let lead = LEAD_INS.iter().find(|words| starts_with(tokens, at, words)).map_or(0, |words| words.len());
    let mut start = at + lead;
    if tokens.get(start).is_some_and(|t| t.among(&PREPOSITIONS)) {
        start += 1;
    }
    start + usize::from(tokens.get(start).is_some_and(|t| t.is("the")))
}

/// 앞의 값 가운데 바꿀 것이 시작하는 자리. 종류가 다르면 `None`.
fn matching(old: &[Part], new: &[Part]) -> Option<usize> {
    old.iter().rposition(|part| part.rank == new[0].rank)
}

/// 앞의 값에서 `from`부터를 빼도 잃는 것이 없는지 여부. "내일 세 시"를 "모레"로 고치면 시각이 남아야 한다.
fn covers(old: &[Part], new: &[Part]) -> bool {
    old.iter().all(|part| {
        let minute = part.rank == Rank::Minute && new.iter().any(|n| n.rank == Rank::Hour);
        minute || new.iter().any(|n| n.rank == part.rank)
    })
}

fn negated(tokens: &[Token], at: usize) -> bool {
    tokens[at.saturating_sub(4)..at]
        .iter()
        .any(|t| t.is("not") || t.is("never") || t.is("no") || t.key.ends_with("n't"))
}

/// 같은 종류의 값을 이어서 말했다. "세 시에 아니 네 시에", "세 시에 봐요. 아니 네 시에 봐요."
fn adjacent(doc: &mut Doc, cue: Cue, end: usize) -> bool {
    let tokens = &doc.tokens;
    let start = value_start(tokens, cue.end);
    if start >= end {
        return false;
    }
    let mut new = parts(&tokens[..end], start);
    if new.is_empty() {
        return names(doc, cue, start, end);
    }
    let floor = doc.sentence_start(cue.start - 1);
    let mut after = new[new.len() - 1].range.end;
    // "세 시 말고 네 시에": 버리는 값을 한 번 더 말했다.
    if tokens.get(after).is_some_and(|t| t.is("말고")) {
        let dropped = after - start;
        let again = parts(&tokens[..end], after + 1);
        let same = cue.start >= dropped
            && tokens[cue.start - dropped..cue.start]
                .iter()
                .zip(&tokens[start..after])
                .all(|(a, b)| split_josa(&a.key).0 == split_josa(&b.key).0);
        if again.is_empty() || !same {
            return false;
        }
        new = again;
        after = new[new.len() - 1].range.end;
    }
    if adds(tokens, &new, after) {
        return false;
    }
    let new_start = new[0].range.start;
    let crossed = tokens[cue.start - 1].ends();
    let asked = tokens[cue.start - 1].asks();
    if crossed && contrasts(&new) {
        return false;
    }
    // "3, actually 4 of them broke"의 "4 of them"은 새 문장의 주어다.
    let whose = |t: &Token| t.among(&["them", "us", "these", "those", "you", "which", "whom"]);
    if tokens.get(after).is_some_and(|t| t.is("of")) && tokens.get(after + 1).is_some_and(whose) {
        return false;
    }
    // 값 뒤에 같은 말이 이어질 수 있다. "만나요"
    for shared in 0..=4usize {
        if shared > cue.start - floor || after + shared > end {
            break;
        }
        let (old_tail, new_tail) = (&tokens[cue.start - shared..cue.start], &tokens[after..after + shared]);
        let same = old_tail.iter().zip(new_tail).enumerate().all(|(i, (a, b))| {
            a.key == b.key || i + 1 == shared && split_josa(&a.key).0 == split_josa(&b.key).0 && has_hangul(&a.key)
        });
        if !same {
            continue;
        }
        // "월요일에 온다 아니 화요일에 온다 말이 많아요"처럼 문장이 더 이어지면 두 말을 모두 옮긴 것이다.
        let before = &tokens[cue.start - 1];
        let told = !before.paused || before.key.ends_with(['다', '자', '야', '래']);
        let quoted = shared > 0 && !crossed && !cue.english && told && may_end_clause(&before.key);
        if quoted && after + shared < end {
            return false;
        }
        let mut old = parts_before(tokens, floor, cue.start - shared);
        // "7 am, no, 8"의 8은 시각이다.
        let bare = new.len() == 1 && new[0].rank == Rank::Number;
        // "red, actually red"는 강조한 것이다.
        let texts = |parts: &[Part]| parts.iter().map(|part| value_text(tokens, part)).collect::<Vec<_>>();
        if !old.is_empty() && texts(&old) == texts(&new) {
            return false;
        }
        if crossed && repeats_rank(tokens, floor, cue.start, &old) {
            return false;
        }
        if bare && old.last().is_some_and(|part| part.rank == Rank::Hour) {
            let part = old.pop().expect("checked above");
            // "at three, I mean, four in the lobby"
            let goes_on = says_mean(tokens, cue)
                && (tokens[after - 1].paused || tokens.get(after).is_some_and(|t| t.among(&PREPOSITIONS)));
            return shared == 0 && (after == end || goes_on) && swap_hour(doc, cue, &part, new_start, after);
        }
        let Some(from) = matching(&old, &new) else { continue };
        let Some(start) = amount_start(tokens, floor, &old[from], &value_text(tokens, &new[0])) else { return false };
        old[from].range.start = start;
        let old = &old[from..];
        if cue.english && negated(tokens, old[0].range.start) {
            return false;
        }
        let josa = &new[new.len() - 1].josa;
        // 앞의 값이 뒤에 남으면 바뀌는 값의 조사만 견준다. "내일 세 시에 만나요. 아니 모레 만나요."
        let last = if covers(old, &new) { &old[old.len() - 1] } else { &old[0] };
        let old_josa = &last.josa;
        // 앞의 값에 조사가 있으면 새 값도 문장에서 같은 일을 해야 한다. "세 시까지, 아니 네 시에"는 고친 말이 아닐 수 있다.
        let same_role =
            old_josa.is_empty() || same_josa(josa) == same_josa(old_josa) || josa.is_empty() && after == end;
        if !same_role || boasts(old, &new) {
            return false;
        }
        // "두 시에, 아 맞다, 세 시에 병원 가야 돼"는 다른 일이다. 뒤의 서술어까지 같아야 고친 말로 본다.
        if cue.recalls && shared == 0 {
            return false;
        }
        if is_another(tokens, cue, end, old, &new) {
            return false;
        }
        if shared == 0 {
            let goes_on = after == end || tokens[after - 1].paused || !cue.english || {
                let next = &tokens[after];
                let noun = old[old.len() - 1].rank == Rank::Number
                    && (next.key.ends_with('s') && next.key.len() > 3
                        || next.among(&["people", "men", "women", "children"]));
                next.among(&GOES_ON) || noun
            };
            // 문장이 끝난 뒤에 새 주제를 꺼낸 것일 수 있다. "세 시. 아니 네 시는 안 돼요."
            let topic = crossed && matches!(josa.as_str(), "은" | "는" | "도" | "이" | "가") && after < end;
            let apart = crossed && cue.english && after < end;
            if !goes_on || topic || apart || asked && after < end {
                return false;
            }
        }
        // 말한 것을 물음으로 바꾸지 않는다.
        if shared > 0 && !asked && tokens[after + shared - 1].asks() {
            return false;
        }
        if asked && !tokens[after + shared - 1].asks() && shared > 0 && !cue.sure {
            return false;
        }
        if covers(old, &new) {
            let mut start = old[0].range.start;
            // "on Monday, no, on Tuesday"
            let mut keep = new_start;
            if keep > cue.end
                && tokens[keep - 1].among(&PREPOSITIONS)
                && start > floor
                && tokens[start - 1].among(&PREPOSITIONS)
            {
                (start, keep) = (start - 1, keep - 1);
            }
            cut(doc, start..keep);
            return true;
        }
        // 고치지 않은 값이 뒤에 있으므로 앞의 값 자리에 새 값을 넣는다.
        if new.len() == 1 {
            let range = old[0].range.clone();
            let text = value_text(tokens, &new[0]) + &old[0].josa;
            let end = after + shared;
            close(doc, cue.start, end);
            doc.merge(range, text, Kind::Repair);
            return true;
        }
        return false;
    }
    false
}

/// 뒤에서 말한 것이 앞의 것을 고친 말이 아니라 다른 일일 수 있는지 여부. 앞의 말을 지우면 알아채기 어려우므로 갈리면 참이다.
fn is_another(tokens: &[Token], cue: Cue, end: usize, old: &[Part], new: &[Part]) -> bool {
    // "3시에 만나자. 아니 5시에 만나자. 둘 다 나와."
    let crossed = tokens[cue.start - 1].ends();
    let next = &tokens[end..tokens.len().min(end + 6)];
    let all = next.iter().any(|t| t.among(&["둘", "둘다", "모두", "모두다", "전부", "전부다", "양쪽", "양쪽다"]));
    let twice = next.windows(3).any(|three| three[0].is("두") && three[1].is("번") && three[2].is("다"));
    if crossed && (all || twice) {
        return true;
    }
    // "아니"는 앞의 말을 거두는 것이 분명하다.
    if !cue.recalls {
        return false;
    }
    // "월요일 3시에 만나자. 아 맞다, 수요일 5시에 만나자."처럼 날과 시각이 모두 바뀌면 다른 약속일 수 있다.
    // "3시 30분"을 "4시 20분"으로, "5월 3일"을 "6월 4일"로 바꾼 것은 값 하나를 고친 것이다.
    let changes = |ranks: &[Rank]| {
        old.iter()
            .filter(|a| ranks.contains(&a.rank))
            .any(|a| new.iter().any(|b| a.rank == b.rank && value_text(tokens, a) != value_text(tokens, b)))
    };
    let both = changes(&[Rank::Week, Rank::Month, Rank::Day]) && changes(&[Rank::HalfDay, Rank::Hour, Rank::Minute]);
    both || !moves_plan(tokens, cue, end, new)
}

/// "아 맞다" 앞에서 말한 약속의 때를 다시 말했는지 여부. "내일 3시에 만나요. 아 맞다, 4시에 만나요."
///
/// 옮길 수 있는 약속일 때만 참이다. "시험 봐", "영화 봐요"는 만난다는 말이 아니다.
fn moves_plan(tokens: &[Token], cue: Cue, end: usize, new: &[Part]) -> bool {
    #[rustfmt::skip]
    const MEET: [&str; 12] = [
        "만나", "만날", "봬요", "봴", "뵙", "뵐", "하자", "할게", "갈게", "가자", "모이", "모여",
    ];
    const SEE: [&str; 5] = ["봐", "보자", "볼까", "볼게", "보죠"];
    let at = cue.start - 1;
    let starts = |plans: &[&str]| plans.iter().any(|plan| tokens[at].key.starts_with(plan));
    let sees = || {
        // "3시에 봐", "지수랑 봐", "강남역에서 봐"
        let previous = at.checked_sub(1).map(|at| &tokens[at]).filter(|token| !token.ends());
        previous.is_none_or(|token| {
            !parts_before(tokens, at.saturating_sub(4), at).is_empty()
                || matches!(same_josa(split_josa(&token.key).1), "에서" | "랑" | "하고" | "와")
                || token.among(&["같이", "함께", "다시"])
        })
    };
    // "월요일마다 모여요. 아 맞다, 수요일마다 모여요."는 둘 다 하는 일이다.
    let repeats =
        |t: &Token| t.key.ends_with("마다") || ["매일", "매주", "매달", "매월"].iter().any(|w| t.key.starts_with(w));
    let times = new.iter().all(|part| part.rank.order().is_some()) && !tokens[cue.end..end].iter().any(repeats);
    times && (starts(&MEET) || starts(&SEE) && sees())
}

/// 새 값이 앞의 값에 더하는 말이거나 범위의 시작인지 여부. "월요일에 아니 화요일에도", "오전 아니 오후 다"
fn adds(tokens: &[Token], new: &[Part], after: usize) -> bool {
    let josa = &new[new.len() - 1].josa;
    // "세 시부터 네 시, 아니 다섯 시부터 여섯 시까지"는 범위를 고친 말이다.
    if matches!(josa.as_str(), "부터" | "에서") && !parts(tokens, after).is_empty() {
        return true;
    }
    let both = tokens.get(after).is_some_and(|t| t.among(&["다", "모두", "둘", "전부", "both", "too"]));
    // "용산역에서 타도 돼요", "천만 원을 줘도 안 해"
    let even = tokens[after..].iter().take_while(|t| !t.ends()).any(|t| t.key.ends_with('도') && !t.is("정도"));
    both || even || josa.ends_with(['도', '나'])
}

/// "한 명 아니 백 명"처럼 수를 부풀린 것인지 여부.
fn boasts(old: &[Part], new: &[Part]) -> bool {
    let value = |parts: &[Part]| parts.last().and_then(|part| part.value);
    let counted = !matches!(new[0].rank, Rank::Of("원" | "$" | "%" | "퍼센트")) && new[0].rank.order().is_none();
    counted && value(old).zip(value(new)).is_some_and(|(old, new)| new >= old * 5 && new.is_multiple_of(10))
}

/// 앞 문장에 마지막 값과 같은 종류의 값이 또 있는지 여부. 어느 것을 고쳤는지 알 수 없다.
fn repeats_rank(tokens: &[Token], floor: usize, end: usize, old: &[Part]) -> bool {
    let Some(last) = old.last() else { return false };
    let mut at = floor;
    while at < old[0].range.start {
        let found = parts(&tokens[..end], at);
        if at + 1 < old[0].range.start && found.iter().any(|part| part.rank == last.rank) {
            return true;
        }
        at = found.last().map_or(at + 1, |part| part.range.end);
    }
    false
}

/// 조사를 뺀 값의 글.
/// 앞의 값 `part`에서 바꿀 곳이 시작하는 자리. 어디까지 고쳐 말한 것인지 알 수 없으면 `None`이다.
///
/// "3만 5천 원"은 "5천 원"만 값 하나로 읽히므로 앞의 "3만"까지 본다. "2만 5천 원, 아니 6천 원"은 2만 6천 원일 수도 6천 원일 수도 있다.
/// 문장이 끝난 뒤에 고쳐 말했을 때와 같은 기준([`is_partial`])으로 가른다.
fn amount_start(tokens: &[Token], floor: usize, part: &Part, new: &str) -> Option<usize> {
    let mut start = part.range.start;
    let Rank::Of(unit) = part.rank else { return Some(start) };
    let mut text = value_text(tokens, part);
    let places = |text: &str| ['조', '억', '만'].iter().position(|c| text.contains(*c)).unwrap_or(3);
    while start > floor && tokens[start - 1].tail.is_empty() {
        let lead = &*tokens[start - 1].core;
        // "3만"과 "5천", "2천"과 "5백만"은 이어진 수다. "1만 2만 원"은 아니다.
        let leads = lead.ends_with(['조', '억', '만']) && places(lead) < places(&text) || lead.ends_with(['천', '백']);
        if !leads || !lead.chars().all(|c| is_figure(c) || matches!(c, ',' | '.')) {
            break;
        }
        text.insert_str(0, lead);
        start -= 1;
    }
    if !is_money(unit) && start == part.range.start {
        return Some(start);
    }
    let (Some(old), Some(new)) = (amount(&text), amount(new)) else { return Some(start) };
    (!is_partial(old, new)).then_some(start)
}

/// `at`에서 시작하는 금액. "3만 5천 원을"은 수와 단위가 여러 토큰에 나뉘어 있다.
fn money(tokens: &[Token], at: usize) -> Option<f64> {
    let mut text = String::new();
    for token in tokens.iter().skip(at).take(8) {
        let core = &*token.core;
        let (figure, rest) =
            core.split_at(core.find(|c| !is_figure(c) && !matches!(c, ',' | '.')).unwrap_or(core.len()));
        text += figure;
        if !rest.is_empty() {
            return starts_with_money(rest).then(|| amount(&text))?;
        }
        if !token.tail.is_empty() {
            return None;
        }
    }
    None
}

/// `floor`부터의 마지막 금액.
fn last_money(tokens: &[Token], floor: usize) -> Option<f64> {
    let figure = |at: usize| tokens[at].core.starts_with(is_figure);
    // 수의 가운데에서 시작하지 않는다.
    let starts = |at: &usize| figure(*at) && !(*at > floor && figure(*at - 1) && tokens[*at - 1].tail.is_empty());
    (floor..tokens.len()).rev().filter(starts).find_map(|at| money(tokens, at))
}

fn is_figure(c: char) -> bool {
    c.is_ascii_digit() || is_sino(c)
}

/// "4만 원", "2천만 원", "30,000원"의 크기. 뒤의 단위는 보지 않는다.
fn amount(text: &str) -> Option<f64> {
    let end = text.find(|c: char| !is_figure(c) && !matches!(c, ',' | '.' | ' ')).unwrap_or(text.len());
    let (mut total, mut section, mut number) = (0.0, 0.0, String::new());
    for c in text[..end].chars().filter(|c| !matches!(c, ',' | ' ')) {
        if let Some(value) = digit(c) {
            number.push_str(&value.to_string());
            continue;
        }
        let place = match c {
            '십' => 10.0,
            '백' => 100.0,
            '천' => 1e3,
            '만' => 1e4,
            '억' => 1e8,
            '조' => 1e12,
            _ => {
                number.push(c);
                continue;
            }
        };
        let said: Option<f64> = if number.is_empty() { None } else { Some(number.parse().ok()?) };
        number.clear();
        if place < 1e4 {
            section += said.unwrap_or(1.0) * place;
        } else {
            let count = section + said.unwrap_or(0.0);
            total += if count > 0.0 { count } else { 1.0 } * place;
            section = 0.0;
        }
    }
    let rest: f64 = if number.is_empty() { 0.0 } else { number.parse().ok()? };
    Some(total + section + rest).filter(|value| *value > 0.0)
}

fn value_text(tokens: &[Token], part: &Part) -> String {
    let text = tokens[part.range.clone()].iter().map(|t| &*t.core).collect::<Vec<_>>().join(" ");
    text.strip_suffix(part.josa.as_str()).unwrap_or(&text).to_owned()
}

/// "7 am, no, 8."을 "8 am."으로 바꾼다.
fn swap_hour(doc: &mut Doc, cue: Cue, old: &Part, new: usize, end: usize) -> bool {
    let core = doc.tokens[new].core.to_string();
    let at = old.range.start;
    let figure = |t: &Token| t.key.bytes().all(|b| b.is_ascii_digit());
    // "at three, no, four". "at three, no, thirty"는 3시 30분일 수 있다.
    let spelled = |t: &Token| small_number(&t.key).is_some_and(|hour| hour <= 12);
    let hours =
        figure(&doc.tokens[at]) || spelled(&doc.tokens[at]) && (spelled(&doc.tokens[new]) || figure(&doc.tokens[new]));
    if !hours || cue.english && negated(&doc.tokens, at) {
        return false;
    }
    close(doc, cue.start, end);
    doc.tokens[at].set_core(core, Kind::Repair);
    true
}

/// `from`부터 `to` 앞까지 빼고, 앞에 남은 말이 문장을 맺도록 부호를 옮긴다.
fn close(doc: &mut Doc, from: usize, to: usize) {
    let tail = doc.tokens[to - 1].tail.clone();
    doc.cut(from..to, Kind::Repair);
    let last = &mut doc.tokens[from - 1];
    if !last.ends() {
        last.set_tail(tail, Kind::Repair);
    }
}

/// 말을 빼고 문장의 처음이면 대문자를 맞춘다.
fn cut(doc: &mut Doc, range: Range<usize>) {
    let start = range.start;
    let capital = doc.tokens[start].core.starts_with(|c: char| c.is_ascii_uppercase());
    let opens = doc.starts_sentence(start);
    doc.cut(range, Kind::Repair);
    if capital
        && opens
        && let Some(token) = doc.tokens.get_mut(start)
    {
        token.capitalize(Kind::Repair);
    }
}

/// 고쳐 말하는 말이 "I mean"인지 여부.
fn says_mean(tokens: &[Token], cue: Cue) -> bool {
    tokens[cue.start..cue.end].iter().any(|t| t.is("mean"))
}

/// 차례가 다른 것에 같은 말을 한 번 더 했는지 여부. "The first half was slow, I mean, the second half was slow"는 둘 다 느렸다는 말일 수 있다.
///
/// "the third floor, I mean, the fourth floor"처럼 이름만 다시 말한 것은 고친 말이다.
fn tells_another(tokens: &[Token], cue: Cue, end: usize) -> bool {
    // "the fifth of May"는 날짜다.
    let dated = tokens.get(cue.end + 2).is_some_and(|t| t.is("of"));
    let is_nth = |at: usize| tokens[at].is("the") && tokens.get(at + 1).is_some_and(|t| ordinal(&t.key).is_some());
    let same = tokens[..cue.start].iter().rev().zip(tokens[cue.end..end].iter().rev());
    is_nth(cue.end) && !dated && same.take_while(|(a, b)| a.key == b.key).count() > 1
}

/// 값이 아닌 장소나 물건을 "I mean" 뒤에 다시 말했다. "at the north gate, I mean, the south gate"
///
/// 뒤에 덧붙여 설명한 것일 수도 있으므로, 앞뒤에서 낱말 하나만 다르거나 장소와 물건이 올 자리일 때만 고친 말로 본다.
fn thing(doc: &mut Doc, cue: Cue, end: usize) -> bool {
    const OWNERS: [&str; 9] = ["the", "a", "an", "my", "your", "our", "his", "her", "their"];
    #[rustfmt::skip]
    const LEADS: [&str; 22] = [
        "at", "in", "to", "from", "by", "near", "behind", "outside", "inside", "bring", "grab", "take", "send", "order", "pack", "buy", "open",
        "close", "print", "sign", "book", "cancel",
    ];
    // "the big one", "the best part"는 앞의 것을 풀어 말한 것이다.
    #[rustfmt::skip]
    const EXPLAINS: [&str; 14] = [
        "one", "ones", "whole", "entire", "same", "only", "best", "worst", "main", "actual", "real", "other", "way", "kind",
    ];
    // 앞의 이름을 대신하거나 세기만 더한 말이다. "I know Tom, I mean, I know him"
    #[rustfmt::skip]
    const VAGUE: [&str; 14] = [
        "him", "her", "them", "it", "that", "this", "these", "those", "not", "never", "really", "very", "so", "also",
    ];
    #[rustfmt::skip]
    const PLACES: [&str; 20] = [
        "lot", "office", "station", "room", "store", "shop", "center", "building", "floor", "hall", "entrance", "exit", "gate", "desk", "table",
        "counter", "street", "hotel", "airport", "team",
    ];
    // 한 낱말로 된 장소. 동사로도 쓰는 것이 있어 두 낱말로 된 이름의 끝에서는 보지 않는다.
    #[rustfmt::skip]
    const SITES: [&str; 26] = [
        "cafe", "library", "park", "bank", "beach", "church", "school", "gym", "pool", "kitchen", "garage", "lobby", "restaurant", "bar",
        "hospital", "mall", "museum", "theater", "city", "suburbs", "garden", "basement", "bathroom", "bedroom", "station", "market",
    ];
    const OBJECTS: [&str; 7] = ["me", "us", "him", "her", "them", "it", "you"];
    // 앞뒤가 온전한 문장이면 고친 말이 아니라 덧붙인 말일 수 있다. "The room was small, I mean, the bed was small"
    #[rustfmt::skip]
    const CLAUSES: [&str; 34] = [
        "i", "you", "we", "they", "he", "she", "it", "is", "was", "are", "were", "am", "has", "have", "had", "can", "could", "will", "would",
        "should", "do", "does", "did", "it's", "he's", "she's", "i'm", "we're", "they're", "you're", "i'll", "we'll", "looks", "said",
    ];
    const LONGEST: usize = 4;
    let tokens = &doc.tokens;
    if !says_mean(tokens, cue) || tokens[cue.start - 1].ends() {
        return false;
    }
    let floor = doc.sentence_start(cue.start - 1);
    // 새로 말한 것은 문장의 끝, 쉼표, 전치사 가운데 먼저 오는 것까지다. 처음의 전치사는 앞의 것과 견준다.
    let mut start = cue.end;
    let led = tokens[start].among(&PREPOSITIONS);
    start += usize::from(led);
    let stops = |at: usize| tokens[at - 1].paused || tokens[at - 1].ends() || tokens[at].among(&GOES_ON);
    let Some(after) = (start + 1..=end).find(|&at| at == end || stops(at)) else { return false };
    let new = &tokens[start..after];
    if new.len() > LONGEST || new.iter().any(|t| t.among(&EXPLAINS) || has_hangul(&t.key)) {
        return false;
    }
    let owned = |t: &Token| t.among(&OWNERS);
    let whole = |from: usize| tokens[from..cue.start - 1].iter().all(|t| t.tail.is_empty());
    let name = |t: &Token| t.core.len() > 1 && t.core.starts_with(|c: char| c.is_ascii_uppercase());
    // 같은 말로 시작해 낱말 하나만 다르다. 같은 낱말에는 관사 말고 다른 것이 있어야 한다. "was late, I mean, really late"는 아니다.
    let echoes = |from: &usize| {
        let pairs = || tokens[*from..cue.start].iter().zip(new);
        let mut changed = pairs().filter(|(a, b)| a.key != b.key);
        let (one, more) = (changed.next(), changed.next());
        let kept = pairs().any(|(a, b)| a.key == b.key && !owned(a) && !a.among(&PREPOSITIONS));
        let opens = tokens[*from].key == new[0].key || owned(&tokens[*from]) && owned(&new[0]);
        // 온전한 문장이면 이름을 바꾼 것만 고친 말로 본다. "I'll call Tom, I mean, I'll call Tim"
        let clause = *from == floor || pairs().any(|(a, _)| a.among(&CLAUSES));
        one.is_some_and(|(a, b)| !b.among(&VAGUE) && (!clause || a.key != tokens[*from].key && name(a) && name(b)))
            && more.is_none()
            && kept
            && opens
            && whole(*from)
    };
    // 관사가 붙은 이름이 장소나 물건이 올 자리에 있다. "at the library, I mean, the cafe". 두 낱말로 된 이름은 장소로 끝나야 한다.
    // "I went to the store, I mean, the store closed"처럼 새 문장일 수 있기 때문이다.
    let named = owned(&new[0]) && (new.len() == 2 || new.len() == 3 && new[2].among(&PLACES));
    let next = tokens.get(after).filter(|_| after < end);
    let fills = |from: &usize| {
        let lead = from.checked_sub(1).filter(|lead| *lead >= floor).map(|lead| &tokens[lead]);
        // "the bus to the airport, I mean, the train to the airport"는 더 앞의 말을 고친 것이다.
        let place =
            lead.is_some_and(|t| t.among(&LEADS) && t.tail.is_empty() && next.is_none_or(|next| next.key != t.key));
        let nouns = tokens[from + 1..cue.start].iter().all(|t| !owned(t) && !t.among(&GOES_ON));
        // "I left my phone in the car, I mean, my wallet"는 장소를 고친 것이 아니다.
        let article = |t: &Token| t.among(&["the", "a", "an"]);
        let alike = owned(&tokens[*from]) && article(&tokens[*from]) == article(&new[0]);
        // "Take the book from the shelf, I mean, the magazine"는 책을 고친 것일 수 있다. 새로 말한 것이 장소일 때만 장소를 바꾼다.
        let before = &tokens[floor..from.saturating_sub(1).max(floor)];
        let other = !led
            && lead.is_some_and(|t| t.among(&PREPOSITIONS) || t.among(&["near", "behind", "outside", "inside"]))
            && (before.iter().any(|t| owned(t) || t.among(&OBJECTS)) || before.iter().skip(1).any(name));
        // "Move the desk to the room, I mean, the table"의 "table"은 옮기는 물건일 수 있다.
        let last = &new[new.len() - 1];
        let sited = (last.among(&PLACES) || last.among(&SITES)) && !last.among(&["desk", "table", "counter"]);
        named && place && whole(*from) && nouns && alike && (!other || sited)
    };
    let same = cue.start.checked_sub(new.len()).filter(|from| *from >= floor && new.len() > 1).filter(echoes);
    let longest = floor.max(cue.start.saturating_sub(LONGEST));
    let Some(mut from) = same.or_else(|| (longest..cue.start - 1).rev().find(fills)) else { return false };
    if negated(tokens, from) {
        return false;
    }
    let mut keep = start;
    if led {
        // "at the library, I mean, at the cafe"
        let lead = from.checked_sub(1).filter(|lead| *lead >= floor && tokens[*lead].among(&PREPOSITIONS));
        let Some(lead) = lead else { return false };
        (from, keep) = (lead, start - 1);
    }
    cut(doc, from..keep);
    true
}

/// 이름이나 조사가 같은 말. "to John, no, Jane"
fn names(doc: &mut Doc, cue: Cue, start: usize, end: usize) -> bool {
    let tokens = &doc.tokens;
    let name =
        |t: &Token| t.core.is_ascii() && t.core.starts_with(|c: char| c.is_ascii_uppercase()) && t.core.len() > 1;
    let (old, new) = (cue.start - 1, start);
    let led = old > 0 && tokens[old - 1].among(&BEFORE_NAMES) && tokens[old - 1].tail.is_empty();
    let closes = new + 1 == end || tokens[new].tail.is_empty() && tokens[new + 1].among(&PREPOSITIONS);
    if !(cue.english && led && closes && name(&tokens[old]) && name(&tokens[new]))
        || tokens[old].ends()
        || tokens[old].key == tokens[new].key
    {
        return false;
    }
    cut(doc, old..new);
    true
}

/// 사람에게만 붙는 조사가 있는 말을 이어서 했다. "민수한테 아니 민지한테"
fn person(doc: &mut Doc, cue: Cue) -> bool {
    let tokens = &doc.tokens;
    let (old, new) = (cue.start - 1, cue.end);
    let ((name, josa), (new_name, new_josa)) = (split_josa(&tokens[old].key), split_josa(&tokens[new].key));
    let same = matches!(josa, "한테" | "에게" | "께" | "한테서" | "에게서") && josa == new_josa && name != new_name;
    // "민수한테 아니 지수한테 둘 다 줬어요"
    let both = tokens.get(new + 1).is_some_and(|t| t.among(&["다", "모두", "전부", "각각", "같이", "함께"]));
    if cue.english || tokens[old].ends() || !same || both {
        return false;
    }
    cut(doc, old..new);
    true
}

/// 값 앞의 말부터 다시 했다. "우리가 내일, 아니 우리가 모레 갈게요"
fn resumed(doc: &mut Doc, cue: Cue, end: usize) -> bool {
    // "지수랑 월요일에, 아 맞다, 지수랑 수요일에 회의 있어."는 일정 둘일 수 있다.
    if cue.recalls {
        return false;
    }
    let tokens = &doc.tokens;
    let old = parts_before(tokens, doc.sentence_start(cue.start - 1), cue.start);
    let new = parts(&tokens[..end], cue.end + 1);
    let (Some(first), Some(last), Some(new_last)) = (old.first(), old.last(), new.last()) else { return false };
    let before = first.range.start;
    let same = before > 0 && tokens[before - 1].key == tokens[cue.end].key && !tokens[cue.start - 1].ends();
    let role = last.josa.is_empty() || same_josa(&last.josa) == same_josa(&new_last.josa);
    let fixed = same && role && matching(&old, &new) == Some(0) && covers(&old, &new);
    if !fixed || adds(tokens, &new, new_last.range.end) || boasts(&old, &new) || cue.english {
        return false;
    }
    cut(doc, before - 1..cue.end);
    true
}

/// 같은 틀의 문장을 다시 말했다. "회의는 세 시에 시작해요. 아니 회의는 네 시에 시작해요."
fn restated(doc: &mut Doc, cue: Cue, end: usize) -> bool {
    let tokens = &doc.tokens;
    let floor = doc.sentence_start(cue.start - 1);
    let (old, new) = (&tokens[floor..cue.start], &tokens[cue.end..end]);
    let alike = |(a, b): &(&Token, &Token)| a.key == b.key;
    let least = if tokens[cue.start - 1].ends() { 2 } else { 1 };
    let longest = old.iter().rev().zip(new.iter().rev()).take_while(alike).count();
    // "세 시에"와 "네 시에"는 뒤 토큰이 같으므로, 값이 온전해지도록 같은 부분을 줄여 본다.
    for suffix in (longest.saturating_sub(2)..=longest).rev() {
        // 뒤 문장의 처음과 같은 말이 앞 문장의 어디에 있는지 찾는다.
        let found = (0..old.len()).rev().find_map(|from| {
            let prefix = old[from..].iter().zip(new).take_while(alike).count();
            let changed = (old.len() - from).checked_sub(prefix + suffix)?;
            let becomes = new.len().checked_sub(prefix + suffix)?;
            let near = (1..=4).contains(&changed) && (1..=4).contains(&becomes);
            (prefix > 0 && near && prefix + suffix >= least).then_some((from, prefix, changed, becomes))
        });
        let Some((from, prefix, changed, becomes)) = found else { continue };
        let (old_at, new_at) = (floor + from + prefix, cue.end + prefix);
        let (before, after) = (parts(tokens, old_at), parts(tokens, new_at));
        let fits = |parts: &[Part], end: usize| parts.last().is_some_and(|part| part.range.end == end);
        let values = fits(&before, old_at + changed) && fits(&after, new_at + becomes);
        let same_value = values && matching(&before, &after) == Some(0) && covers(&before, &after);
        let same_role = |old: &Part, new: &Part| old.josa.is_empty() || same_josa(&old.josa) == same_josa(&new.josa);
        let fixed = same_value
            && tokens[cue.start - 1].asks() == tokens[end - 1].asks()
            && same_role(&before[before.len() - 1], &after[after.len() - 1])
            && !is_another(tokens, cue, end, &before, &after)
            && !adds(tokens, &after, new_at + becomes)
            && !(tokens[cue.start - 1].ends() && contrasts(&after))
            && !boasts(&before, &after);
        if fixed && !(cue.english && negated(tokens, old_at)) {
            cut(doc, floor + from..cue.end);
            return true;
        }
    }
    false
}

/// 고친 값만 뒤에 덧붙였다. "내일 세 시에 만나요. 아 아니다, 네 시."
fn replaced_later(doc: &mut Doc, cue: Cue, end: usize) -> bool {
    // "3시에 회의하고, 아 맞다, 5시."는 옮긴 것인지 하나 더 말한 것인지 알 수 없다.
    if cue.recalls {
        return false;
    }
    let tokens = &doc.tokens;
    let start = value_start(tokens, cue.end);
    if start >= end {
        return false;
    }
    let new = parts(&tokens[..end], start);
    let Some(last) = new.last() else { return false };
    // 값만으로 문장이 끝나야 한다. "네 시로 하자"의 "하자"를 빼면 정한 것이 물음으로 남는다.
    let closing = last.josa.ends_with("요")
        || matches!(last.josa.as_str(), "" | "입니다" | "이다" | "이야" | "야")
        || cue.english;
    if !closing || last.range.end != end {
        return false;
    }
    if !cue.english && !tokens[cue.start - 1].ends() && !may_end_clause(&tokens[cue.start - 1].key) {
        return false;
    }
    let floor = doc.sentence_start(cue.start - 1);
    if adds(tokens, &new, last.range.end) {
        return false;
    }
    let mut old: Vec<Part> = Vec::new();
    let mut at = floor;
    while at < cue.start {
        let found = parts(&tokens[..cue.start], at);
        at = found.last().map_or(at + 1, |part| part.range.end);
        old.extend(found);
    }
    let bare = new.len() == 1 && new[0].rank == Rank::Number;
    // 같은 종류의 값이 둘이면 어느 것을 고쳤는지 알 수 없다.
    let only = |rank: Rank| {
        let mut same = old.iter().filter(|part| part.rank == rank);
        same.next().filter(|_| same.next().is_none()).cloned()
    };
    if bare && let Some(hour) = only(Rank::Hour) {
        return swap_hour(doc, cue, &hour, new[0].range.start, end);
    }
    let Some(first) = only(new[0].rank) else { return false };
    let Some(final_part) =
        new.iter().map(|part| only(part.rank)).collect::<Option<Vec<_>>>().and_then(|p| p.last().cloned())
    else {
        return false;
    };
    let mut range = first.range.start..final_part.range.end;
    let mut josa = final_part.josa.clone();
    // "세 시 삼십 분"을 "네 시"로 고치면 분도 빠진다.
    if last.rank == Rank::Hour
        && let Some(minute) = only(Rank::Minute).filter(|m| m.range.start == range.end)
    {
        (range.end, josa) = (minute.range.end, minute.josa);
    }
    let adjacent = old.iter().filter(|p| p.range.start >= range.start && p.range.end <= range.end).count();
    let counted = new[0].rank == Rank::Number || matches!(new[0].rank, Rank::Of(_));
    if range.is_empty()
        || adjacent > new.len() + 1
        || cue.english && negated(tokens, range.start)
        // 수를 세는 말은 무엇을 센 것인지 뒤의 말로 확인할 수 없다.
        || counted && !cue.sure
        || range.end == cue.start && !tokens[cue.start - 1].ends() && cue.english
    {
        return false;
    }
    let mut texts: Vec<String> =
        tokens[new[0].range.start..last.range.end].iter().map(|t| t.core.to_string()).collect();
    if let Some(text) = texts.last_mut() {
        text.truncate(text.len() - last.josa.len());
        *text += &josa;
    }
    close(doc, cue.start, end);
    doc.merge(range, texts.join(" "), Kind::Repair);
    true
}
