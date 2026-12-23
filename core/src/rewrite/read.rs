//! 말한 지시를 읽는다. 글자를 찾아 바꾸면 되는 것만 읽는다.

use std::ops::Range;

use super::{
    change::last_of_list,
    find::{Tail, find},
    is_absent, list,
};
use crate::refine::{
    value::{Rank, counted, native, values},
    words::{fit_josa, may_end_clause, split_josa},
};

/// 글을 고치는 방법.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instruction {
    /// `from`을 모두 `to`로 바꾼다.
    Replace { from: String, to: String },
    /// 이 말을 모두 뺀다.
    Remove(String),
    /// 바꾸라는 지시 여럿. 찾는 말이 모두 글에 있고, 앞의 것이 넣는 말을 뒤의 것이 찾지 않는다.
    Each(Vec<Self>),
    /// 마지막으로 고친 것을 되돌린다.
    Undo,
}

const REPLACE: [&str; 12] =
    ["바꿔", "바꾸어", "바꾸기", "바꿀래", "고쳐", "고치기", "수정해", "수정", "변경해", "변경", "교체해", "교체"];
const REMOVE: [&str; 9] = ["빼", "빼기", "지워", "지우기", "없애", "삭제해", "삭제", "제거해", "제거"];

/// 부탁하는 말. 동사의 뒤에 붙는다.
const POLITE: [&str; 12] =
    ["주시겠어요", "주십시오", "주세요", "줄래요", "줄래", "줄 수 있어", "줘요", "줘", "줄게", "봐", "라", "요"];

/// 되돌리라는 말에서 띄어쓰기와 부탁하는 말을 뺀 것.
#[rustfmt::skip]
const UNDO: [&str; 13] = [
    "되돌려", "되돌려놔", "되돌리기", "취소", "취소해", "원래대로", "원래대로해", "원래대로돌려", "원래대로돌려놔",
    "원래대로되돌려", "원래대로바꿔", "원래대로고쳐", "원래대로해놔",
];

/// 되돌릴 것을 가리키는 말.
const FIXED: [&str; 12] = [
    "",
    "아까걸로",
    "방금걸로",
    "아까거",
    "이거",
    "그거",
    "방금거",
    "방금것",
    "고친거",
    "고친것",
    "방금고친거",
    "도로",
];

/// 말을 꺼내는 소리와 가리키는 말. 고칠 글에 없으면 빼고 읽는다.
const OPENERS: [&str; 13] =
    ["어", "음", "아", "그", "저", "저기", "자", "그럼", "거기서", "거기", "여기서", "여기", "방금"];

/// 바꾸라는 말을 꾸미는 말. 바꿀 말이 아니다.
const ADVERBS: [&str; 9] = ["전부", "모두", "다", "다시", "그냥", "좀", "이제", "그럼", "싹"];

/// 고칠 글 전체나 그 일부를 가리키는 말. 글에서 같은 글자를 찾아 바꾸라는 뜻이 아니다.
#[rustfmt::skip]
const WHOLE: [&str; 23] = [
    "이거", "그거", "이걸", "그걸", "이것", "그것", "글", "이 글", "문장", "이 문장", "말투", "내용", "전체", "전부", "모두",
    "다", "방금 거", "이 말", "그 말", "이 부분", "그 부분", "이 단어", "그 단어",
];

/// 글자를 적는 방법의 이름. "와이파이를 영어로"는 글자가 아니라 뜻을 말한 것이다. 찾을 말도 여기에 있으면 글자로 본다.
#[rustfmt::skip]
const STYLES: [&str; 18] = [
    "영어", "한국어", "국어", "한글", "일본어", "중국어", "외국어", "숫자", "한자", "존댓말", "반말", "높임말", "대문자", "소문자",
    "줄임말", "표", "목록", "영문",
];

/// 바꿀 말을 정하지 않고 어떤 말인지만 말할 때 끝에 오는 말. "다른 말", "쉬운 표현"
const VAGUE: [&str; 11] = ["말", "표현", "말투", "문장", "식", "느낌", "톤", "방식", "걸", "것", "거"];

/// 값의 종류를 부르는 이름. "금액은 빼 줘"는 "금액"이라는 글자가 아니라 글에 있는 금액을 빼라는 말이다.
#[rustfmt::skip]
const KINDS: [&str; 17] = [
    "금액", "가격", "비용", "요금", "날짜", "요일", "시간", "시각", "번호", "계좌", "전화번호", "연락처", "링크", "주소", "이메일",
    "숫자", "이름",
];

/// 뒤에 값이 오는 항목의 이름. "장소를 강남역으로"는 "장소"라는 글자가 아니라 그 값을 바꾸라는 말이다.
#[rustfmt::skip]
const LABELS: [&str; 40] = [
    "장소", "위치", "담당", "담당자", "책임자", "제목", "성함", "일정", "기간", "마감", "마감일", "회비", "참가비", "교재비",
    "수량", "개수", "인원", "비밀번호", "비번", "계좌번호", "메뉴", "색", "색깔", "크기", "사이즈", "준비물", "목적지", "출발지",
    "도착지", "주제", "내용", "대상", "방법", "이유", "발표자", "사회자", "진행자", "배송지", "숙소", "선물",
];

/// 두 가지를 견주는 말. 바꿀 말에 남아 있으면 지시를 잘못 나눈 것이다.
const VERSUS: [&str; 6] = ["말고", "빼고", "대신", "아니고", "아니라", "지우고"];

/// 앞의 말을 글자 그대로 가리키는 말.
const NAMED: [&str; 10] = [
    "이라는 말",
    "라는 말",
    "이라는 단어",
    "라는 단어",
    "이라는 부분",
    "라는 부분",
    "이란 말",
    "란 말",
    " 부분",
    " 단어",
];

/// 지시를 읽는다. 읽지 못하면 `None`이다. 두 가지로 읽히는 말은 읽지 않는다.
///
/// 읽었어도 `target`에 그 말이 없을 수 있다. [`apply`](super::apply)가 알려 준다.
pub fn read(said: &str, target: &str) -> Option<Instruction> {
    let said = plain(said);
    if undoes(&said) {
        return Some(Instruction::Undo);
    }
    if let Some(what) = ask(&said, &REMOVE).filter(|what| what.ends_with(' ')) {
        return removed(without_adverbs(what), target).map(Instruction::Remove);
    }
    let asked = ask(&said, &REPLACE);
    let rest = without_adverbs(asked.unwrap_or(&said));
    if asked.is_none() && rest.ends_with("라고") {
        // "큰 통으로 하나 가져오라고"
        return None;
    }
    // "늦지 말고 오세요를"의 "말고"는 찾을 말의 일부다.
    let marked = |from: &str| matches!(split_josa(from).1, "을" | "를");
    let splits = || rest.match_indices(' ').map(|(at, _)| (&rest[..at], &rest[at + 1..]));
    let objects: Vec<_> = splits().filter(|(from, _)| marked(from)).collect();
    if let Some(all) = each(rest, target) {
        return Some(all);
    }
    if let &[.., (from, to)] = objects.as_slice() {
        // "목요일을 금요일로, 세 시를 네 시로"는 지시가 둘이다.
        return replaced(from, to, target).filter(|found| objects.len() == 1 || found.is_in(target));
    }
    if let Some((word, (from, to))) = VERSUS.iter().find_map(|w| Some((*w, rest.split_once(&format!(" {w} "))?))) {
        return contrast(from, word, to, target, asked.is_some());
    }
    // "목요일은 금요일로", "부산에서 서울로". 찾을 말이 긴 것부터 본다.
    let topics = splits().rev().filter(|(from, _)| matches!(split_josa(from).1, "은" | "는" | "에서"));
    // 조사가 없으면 나눌 자리를 글로만 안다. 바꿀 말의 처음도 글에 있거나 같은 종류의 값이 둘이면 잘못 나눈 것이다.
    let clear = |to: &str| {
        let first = to.split(' ').next().unwrap_or_default();
        let ranks: Vec<Rank> = values(to).into_iter().map(|(rank, _)| rank).collect();
        find(target, first, Tail::Any).is_empty() && !(1..ranks.len()).any(|i| ranks[..i].contains(&ranks[i]))
    };
    // "수요일 목요일로", "김 대리 박 과장으로". "내일 4시로"는 새 값만 말한 것이므로 앞뒤가 같은 종류일 때만 나눈다.
    let alike = |from: &str, to: &str| kind(from).is_some() && named(to).is_some_and(|to| kind(to) == kind(from));
    let bare = splits().rev().filter(|(from, to)| alike(from, to) && clear(to));
    let known = |(from, to): (&str, &str)| replaced(from, to, target).filter(|found| found.is_in(target));
    // "토요일은 일요일로"의 토요일이 글에 없다.
    let absent = |(from, to): (&str, &str)| {
        let one = replaced(from, to, target).filter(|_| alike(split_josa(from).0, to))?;
        is_absent(target, &one).then_some(one)
    };
    topics.clone().chain(bare).find_map(known).or_else(|| topics.clone().find_map(absent))
}

impl Instruction {
    /// 찾는 말이 `target`에 있는지 여부.
    fn is_in(&self, target: &str) -> bool {
        matches!(self, Self::Replace { from, .. } if !find(target, from, Tail::Any).is_empty())
    }
}

/// 따옴표와 낱말 뒤의 문장 부호를 빼고 한 칸씩 띄운 글. 끊어 말하면 지시의 가운데에도 마침표가 찍힌다.
fn plain(said: &str) -> String {
    let chars: Vec<char> = said.chars().collect();
    let letter = |at: Option<usize>| at.and_then(|at| chars.get(at)).is_some_and(char::is_ascii_alphabetic);
    let kept = |&(at, c): &(usize, char)| match c {
        '"' | '“' | '”' | '「' | '」' => false,
        // "don't"
        '\'' | '‘' | '’' => letter(at.checked_sub(1)) && letter(Some(at + 1)),
        _ => true,
    };
    let said: String = chars.iter().copied().enumerate().filter(kept).map(|(_, c)| c).collect();
    let mark = |c: char| matches!(c, '.' | ',' | '?' | '!' | '~' | '…' | '。' | '、' | '？' | '！');
    let words = said.split_whitespace().map(|word| word.trim_end_matches(mark));
    words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// 끝에 있는 `verbs`와 부탁하는 말을 뺀 글.
fn ask<'a>(said: &'a str, verbs: &[&str]) -> Option<&'a str> {
    let polite = POLITE.iter().filter_map(|polite| said.strip_suffix(polite)).map(str::trim_end);
    std::iter::once(said)
        .chain(polite)
        .find_map(|said| verbs.iter().filter_map(|verb| said.strip_suffix(verb)).min_by_key(|rest| rest.len()))
}

/// "목요일을 금요일로, 세 시를 네 시로"처럼 이어 말한 지시. 하나라도 읽지 못하면 `None`이다.
fn each(rest: &str, target: &str) -> Option<Instruction> {
    let words: Vec<&str> = rest.split(' ').collect();
    let is_to = |word: &str| matches!(split_josa(word).1, "로" | "으로");
    let marked = |word: &str| matches!(split_josa(word).1, "을" | "를" | "은" | "는");
    let mut all = Vec::new();
    let mut start = 0;
    for at in 0..words.len() {
        if !is_to(words[at]) {
            continue;
        }
        let linked = words.get(at + 1).is_some_and(|word| ["바꾸고", "고치고"].contains(word));
        let clause = &words[start..=at];
        let from = clause.iter().position(|word| marked(word))?;
        let (from, to) = (clause[..=from].join(" "), clause[from + 1..].join(" "));
        all.push(replaced(&from, &to, target).filter(|one| one.is_in(target) || is_absent(target, one))?);
        start = at + 1 + usize::from(linked);
    }
    let clashes = |(i, one): (usize, &Instruction)| {
        let Instruction::Replace { to, .. } = one else { return true };
        all[i + 1..].iter().any(|next| next.is_in(to))
    };
    if start != words.len() {
        return None;
    }
    if let Some(absent) = all.iter().find(|one| is_absent(target, one)) {
        return Some(absent.clone());
    }
    let clear = all.len() > 1 && !all.iter().enumerate().any(clashes);
    clear.then_some(Instruction::Each(all))
}

fn undoes(said: &str) -> bool {
    let filler = |word: &&str| OPENERS.contains(word) || ["다시", "아니", "아니야", "됐어"].contains(word);
    let said: String = said.split(' ').skip_while(filler).collect();
    let polite = POLITE.iter().filter_map(|polite| said.strip_suffix(polite));
    let is_undo =
        |said: &str| UNDO.iter().any(|undo| said.strip_suffix(undo).is_some_and(|rest| FIXED.contains(&rest)));
    is_undo(&said) || polite.into_iter().any(is_undo)
}

/// 끝에서 동사를 꾸미던 말을 뺀 글.
fn without_adverbs(text: &str) -> &str {
    let mut text = text.trim_end();
    while let Some(rest) = ADVERBS.iter().find_map(|word| text.strip_suffix(word)?.strip_suffix(' ')) {
        text = rest;
    }
    text
}

/// 말한 것으로 보고 찾을 말. 조사 `josa`를 뺀 것부터 차례로 둔다.
fn readings(phrase: &str, josa: &[&str]) -> Vec<String> {
    let words: Vec<&str> = phrase.split(' ').collect();
    let openers = words.iter().take_while(|word| OPENERS.contains(word)).count();
    let mut out: Vec<String> = Vec::new();
    for start in 0..=openers.min(words.len() - 1) {
        let phrase = words[start..].join(" ");
        let (stem, found) = split_josa(&phrase);
        let stem = if josa.contains(&found) { stem } else { &phrase };
        let named = NAMED.iter().find_map(|named| stem.strip_suffix(named));
        for reading in [Some(stem), named, Some(&phrase)].into_iter().flatten() {
            if !reading.is_empty() && !out.iter().any(|known| known == reading) {
                out.push(reading.to_owned());
            }
        }
    }
    out
}

/// `target`에 있는 첫 번째 것. 없으면 처음 것. 글 전체를 가리키는 말이면 `None`.
fn choose(readings: Vec<String>, target: &str, tail: Tail) -> Option<String> {
    if readings.iter().any(|phrase| WHOLE.contains(&phrase.as_str())) {
        return None;
    }
    let known = readings.iter().find(|phrase| !find(target, phrase, tail).is_empty()).cloned();
    known.or_else(|| readings.into_iter().next())
}

/// 글을 끝맺는 값의 종류. 값으로 끝나지 않으면 `None`이다.
fn kind(text: &str) -> Option<Rank> {
    values(text).last().filter(|(_, value)| value.end == text.len()).map(|(rank, _)| *rank)
}

/// 이 자리의 말만 빼도 나머지가 그대로 읽히는지 여부.
///
/// "케이크는 네가 사"에서 "케이크는"을 빼면 "네가 사"가 앞의 말에 붙고, "달걀 한 판"에서 "달걀"을 빼면 "한 판"이 남는다.
fn stands_alone(target: &str, place: &Range<usize>) -> bool {
    if list::is_whole(target, place) {
        return list::without(target, place).is_some();
    }
    let what = &target[place.clone()];
    let rest = &target[place.end..];
    if heads(rest) {
        return false;
    }
    let tail = &rest[..rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())];
    if let Some(rank) = kind(what).filter(|rank| rank.order().is_some()) {
        // "월요일은 부산, 화요일은 대전"에서 "화요일은"만 빼면 대전이 월요일의 것이 된다.
        return !tail.ends_with(['은', '는']) || !has_other(target, std::slice::from_ref(place), rank);
    }
    // 쉼표로 이은 것의 끝이면 조사를 앞의 말에 붙인다.
    if last_of_list(target, place, tail).is_some() {
        return true;
    }
    let mut next = rest.strip_prefix(' ').unwrap_or_default().split_whitespace();
    let next = [next.next(), next.next()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let counted = values(&next).first().is_some_and(|(rank, value)| value.start == 0 && rank.order().is_none());
    tail.is_empty() && !counted && !is_count(&next)
}

/// 바로 앞의 말이 항목의 이름인지 여부. "준비: 도현"
fn heads(rest: &str) -> bool {
    rest.trim_start_matches(' ').starts_with([':', '：'])
}

/// `places`가 아닌 자리에 종류가 `rank`인 값이 있는지 여부.
fn has_other(target: &str, places: &[Range<usize>], rank: Rank) -> bool {
    let apart = |value: &Range<usize>| places.iter().all(|place| value.end <= place.start || place.end <= value.start);
    values(target).iter().any(|(other, value)| *other == rank && apart(value))
}

/// `what`이 때나 수이고, 그 가운데 글에 없는 값이 있는지 여부.
///
/// "내일 오후 3시"를 "내일 세 시"라고 말했으면 두 값이 모두 글에 있다. "3번은 빼 줘"와 "세 번째"는 항목을 센 말이고,
/// "두 줄을 한 줄로"는 글의 길이를 말한 것이다.
pub fn lacks(target: &str, what: &str) -> bool {
    let counts_items =
        what.ends_with("번째") || what.ends_with('줄') || what.ends_with('번') && list::is_numbered(target);
    if !is_amount(what) || counts_items || !find(target, what, Tail::Any).is_empty() {
        return false;
    }
    let values = values(what);
    // "세 시 반"의 "반"은 글에 "30분"으로 적혀 있을 수 있다.
    let missing = |value: &str| value != "반" && find(target, value, Tail::Any).is_empty();
    values.is_empty() || values.into_iter().any(|(_, value)| missing(&what[value]))
}

/// 표에 없는 단위로 센 수로 시작하는지 여부. "한 판"
fn is_count(text: &str) -> bool {
    let number = text.split(' ').next().unwrap_or_default();
    number.starts_with(|c: char| c.is_ascii_digit()) || native(number).is_some_and(|(_, rest)| rest.is_empty())
}

fn removed(what: &str, target: &str) -> Option<String> {
    let kind = what.rsplit(' ').next().map(|last| split_josa(last).0);
    if kind.is_some_and(|kind| KINDS.contains(&kind)) {
        return None;
    }
    // "포도"의 "도"는 조사가 아니다. 온전한 말이 있으면 그것을 뺀다.
    let whole = split_josa(what).1 == "도" && !find(target, what, Tail::Josa).is_empty();
    let what = choose(readings(what, if whole { &[] } else { &["은", "는", "을", "를", "도"] }), target, Tail::Josa)?;
    let places = find(target, &what, Tail::Josa);
    // 목록의 한 줄이면서 다른 곳에도 있으면 어느 것을 뺄지 알 수 없다.
    let mixed = places.len() > 1 && places.iter().any(|place| list::is_whole(target, place));
    (!mixed && places.iter().all(|place| stands_alone(target, place))).then_some(what)
}

/// "목요일 말고 금요일로"
fn contrast(from: &str, word: &str, to: &str, target: &str, asked: bool) -> Option<Instruction> {
    // "떡볶이 말고"의 "이"는 조사가 아니다. "목요일이 아니라"에는 조사가 온다.
    let josa: &[&str] = if matches!(word, "아니고" | "아니라") { &["이", "가"] } else { &[] };
    let from = choose(readings(from, josa), target, Tail::Any)?;
    if find(target, &from, Tail::Any).is_empty() && !lacks(target, &from) {
        return None;
    }
    let to = match named(to) {
        Some(to) => to,
        // "내일 말고 모레 보자고 해", "회의는 빼고 보내"는 바꾸라는 말이 아닐 수 있다.
        None if asked || word == "말고" || word.starts_with("아니") => ended(to)?,
        None => return None,
    };
    replace(from, to, target)
}

/// "목요일을 금요일로"
fn replaced(from: &str, to: &str, target: &str) -> Option<Instruction> {
    let to = named(to)?;
    let from = choose(readings(from, &["을", "를", "에서", "은", "는"]), target, Tail::Any)?;
    if KINDS.contains(&from.as_str()) && find(target, &from, Tail::Any).is_empty() {
        return None;
    }
    replace(from, to, target)
}

/// "금요일로", "금요일이라고"에서 바꿀 말. "원래대로"의 "로"는 조사가 아니다.
fn named(rest: &str) -> Option<&str> {
    const ADVERBIAL: [&str; 7] = ["원래대로", "그대로", "이대로", "마음대로", "맘대로", "제대로", "반대로"];
    if ADVERBIAL.iter().any(|word| rest.ends_with(word)) {
        return None;
    }
    let to = match ["이라고", "라고"].iter().find_map(|end| rest.strip_suffix(end)) {
        // "맡겨 달라고", "오라고"의 "라고"는 시키는 말의 일부다.
        Some(to) => Some(to).filter(|to| is_amount(to))?,
        None => ["으로", "로"].iter().find_map(|end| rest.strip_suffix(end))?,
    };
    let to = NAMED[..8].iter().find_map(|end| to.strip_suffix(end)).unwrap_or(to);
    (!to.is_empty()).then_some(to)
}

/// "금요일이에요"에서 바꿀 말. 때나 수가 아니면, 말을 맺는 어미와 구별할 수 있는 낱말 하나만 읽는다.
fn ended(rest: &str) -> Option<&str> {
    let measured = |to: &str| values(to).last().is_some_and(|(_, value)| value.end == to.len());
    if measured(rest) {
        return Some(rest);
    }
    if let Some(to) = ["이에요", "이야", "이요", "예요", "야", "요"].iter().find_map(|end| rest.strip_suffix(end))
        && measured(to)
    {
        return Some(to);
    }
    if rest.contains(' ') {
        return None;
    }
    if let Some(to) = rest.strip_suffix("입니다") {
        return Some(to);
    }
    // "떡볶이에요"는 "떡볶"과 "떡볶이" 가운데 어느 것인지 알 수 없다.
    if let Some(to) = rest.strip_suffix("예요") {
        return Some(to).filter(|to| fit_josa(to, "을").is_some_and(|josa| josa == "를"));
    }
    (!may_end_clause(rest) && !rest.ends_with(['야', '요'])).then_some(rest)
}

/// `from`의 자리에 `to`를 넣으면 다른 것을 바꾸게 되는지 여부.
fn is_other_value(from: &str, to: &str, target: &str) -> bool {
    let times = |text: &str| -> Vec<Rank> {
        values(text).into_iter().map(|(rank, _)| rank).filter(|rank| rank.order().is_some()).collect()
    };
    // "내일을 4시로"는 내일의 시각을 바꾸라는 말이다. "점심"은 끼니이기도 하다.
    let meal = ["아침", "점심", "저녁"].contains(&to);
    let (old, new) = (times(from), if meal { Vec::new() } else { times(to) });
    let apart = !old.is_empty() && !new.is_empty() && !new.iter().any(|rank| old.contains(rank));
    let places = find(target, from, Tail::Any);
    // "목요일 3시에"의 목요일을 "금요일 4시"로 바꾸면 시각이 둘이 된다.
    let doubled =
        !places.is_empty() && new.iter().any(|&rank| !old.contains(&rank) && has_other(target, &places, rank));
    let label = |text: &str| LABELS.contains(&text) || KINDS.contains(&text);
    let named = label(from) && !label(to);
    // "다과 준비: 도현"은 이름이 아니라 뒤의 값을 바꾸라는 말이다.
    let headed = places.iter().any(|place| heads(&target[place.end..]));
    // "회의는 3시예요"처럼 뒤에 설명이 오는 말이다.
    let explained =
        places.iter().any(|place| target[place.end..].starts_with("은 ") || target[place.end..].starts_with("는 "));
    let digits = |text: &str| text.contains(|c: char| c.is_ascii_digit());
    apart || doubled || named || headed || explained && (kind(from) != kind(to) || digits(from) != digits(to))
}

fn josa_topic(josa: &str) -> bool {
    matches!(josa, "은" | "는")
}

/// 때나 수로 끝나는 말인지 여부.
pub fn is_amount(text: &str) -> bool {
    let text = text.strip_suffix(" 반").unwrap_or(text);
    let counts = |rank: Rank| rank.order().is_some() || matches!(rank, Rank::Of(_) | Rank::Number);
    // "두 모"처럼 표에 없는 단위
    let numbered = |(number, unit): (&str, &str)| {
        let native = native(number).is_some_and(|(_, rest)| rest.is_empty());
        (native || number.chars().all(|c| c.is_ascii_digit())) && unit.chars().count() == 1
    };
    counted(text).is_some()
        || text.split_once(' ').is_some_and(numbered)
        || values(text).last().is_some_and(|(rank, value)| counts(*rank) && value.end == text.len())
}

/// 바꿀 말에 다른 말이 섞여 있거나, 글자가 아니라 뜻을 말했으면 `None`이다.
fn replace(from: String, to: &str, target: &str) -> Option<Instruction> {
    let mut to = to;
    while let Some(rest) = ADVERBS.iter().find_map(|word| to.strip_prefix(word)?.strip_prefix(' ')) {
        to = rest;
    }
    let mixed = |to: &str| {
        let words: Vec<&str> = to.split(' ').collect();
        let last = words.len() - 1;
        words.into_iter().enumerate().any(|(i, word)| {
            let (stem, josa) = split_josa(word);
            // "어제로 김치찌개는 순두부찌개", "된다고 바꿔 지하"
            let other = i < last
                && (matches!(josa, "로" | "으로") || josa_topic(josa) && !find(target, stem, Tail::Any).is_empty());
            let verb = REPLACE.contains(&word) || REMOVE.contains(&word) || ["해", "바꾸고", "고치고"].contains(&word);
            other || verb || VERSUS.contains(&word) || matches!(josa, "을" | "를") || word.ends_with("다고")
        })
    };
    let last = |text: &str| text.rsplit(' ').next().unwrap_or_default().to_owned();
    let vague = VAGUE.contains(&last(to).as_str()) && last(to) != last(&from);
    let style = STYLES.contains(&to) && !STYLES.contains(&from.as_str());
    // "회의를 세 시로"는 회의의 때를 바꾸라는 말이다. 이름의 자리에 때나 수를 넣지 않는다. "점심"은 끼니이기도 하다.
    let meal = ["아침", "점심", "저녁"].iter().any(|meal| to.ends_with(meal));
    let moved = is_amount(to) && !meal && !is_amount(&from);
    (!mixed(to) && !vague && !style && !moved && !is_other_value(&from, to, target))
        .then(|| Instruction::Replace { from, to: to.to_owned() })
}
