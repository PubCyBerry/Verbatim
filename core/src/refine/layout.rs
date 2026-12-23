//! 말로 나열한 것을 목록으로, 인사말과 맺음말이 있는 글을 편지의 모양으로, 긴 글을 문단으로 나눈다.

use super::{
    Piece,
    doc::{Break, Doc, Token},
    edit::Kind,
    value::small_number,
    words::{has_hangul, may_end_clause, split_josa},
};

const KIND: Kind = Kind::Layout;

/// 문단이 이보다 길면 문장이 끝나는 곳에서 나눈다.
const LONG_CHARS: usize = 240;

/// 화제를 바꾸는 말 앞에서는 문단이 이만큼만 길어도 나눈다.
const TURN_CHARS: usize = 120;

pub fn run(doc: &mut Doc) {
    if doc.tokens.is_empty() {
        return;
    }
    let body = letter(doc);
    let listed = list(doc);
    if !listed {
        paragraphs(doc, body);
    }
}

fn lead(token: &mut Token, lead: Break) {
    token.lead = lead;
}

const GREETINGS: [&str; 5] = ["hi", "hello", "hey", "dear", "안녕하세요"];
const EVERYONE: [&str; 5] = ["everyone", "all", "team", "there", "folks"];
#[rustfmt::skip]
const CLOSINGS: [&[&str]; 13] = [
    &["thanks"], &["thank", "you"], &["many", "thanks"], &["best"], &["best", "regards"], &["kind", "regards"],
    &["warm", "regards"], &["regards"], &["sincerely"], &["cheers"], &["yours"], &["love"], &["talk", "soon"],
];
/// 편지에서 보내는 사람의 이름 뒤에 쓰는 말.
const SIGNED: [&str; 3] = ["드림", "올림", "배상"];

/// 인사말과 맺음말이 모두 있으면 편지의 모양으로 나눈다. 결과는 본문의 자리.
fn letter(doc: &mut Doc) -> (usize, usize) {
    let whole = (0, doc.tokens.len());
    let Some(body) = greeting(&doc.tokens) else { return whole };
    let Some((closing, name)) = closing(&doc.tokens, body) else { return whole };
    let korean = has_hangul(&doc.tokens[0].key);
    if !korean {
        // "Hi Anna. My"처럼 적힌 부호도 편지의 모양에 맞춘다.
        doc.tokens[body - 1].set_tail(",", KIND);
        doc.tokens[name - 1].set_tail(",", KIND);
        let last = doc.tokens.len() - 1;
        doc.tokens[last].set_tail("", KIND);
        doc.tokens[body].capitalize(KIND);
        doc.tokens[closing].capitalize(KIND);
    }
    lead(&mut doc.tokens[body], Break::Blank);
    lead(&mut doc.tokens[closing], Break::Blank);
    lead(&mut doc.tokens[name], Break::Line);
    (body, closing)
}

fn is_name(token: &Token) -> bool {
    token.core.is_ascii()
        && token.core.starts_with(|c: char| c.is_ascii_uppercase())
        && !token.is("i")
        && !token.key.starts_with("i'")
}

/// 인사말 다음의 자리.
fn greeting(tokens: &[Token]) -> Option<usize> {
    let first = tokens.first().filter(|t| t.among(&GREETINGS))?;
    if first.is("안녕하세요") {
        if first.paused {
            // "안녕하세요. 김 부장님." 뒤까지 인사말이다.
            let named = (1..=3).find(|&i| tokens.get(i).is_some_and(|t| t.paused));
            let named = named.filter(|&i| tokens[i].core.ends_with('님') || tokens[i].is("여러분"));
            return Some(named.map_or(1, |i| i + 1));
        }
        return (1..=3)
            .find(|&i| tokens.get(i).is_some_and(|t| t.core.ends_with('님') || t.is("여러분")))
            .map(|i| i + 1);
    }
    let name = tokens.get(1).filter(|t| is_name(t) || t.among(&EVERYONE))?;
    let length = if name.paused { 2 } else { 3 };
    let last = tokens.get(length - 1)?;
    (last.paused && (length == 2 || is_name(last))).then_some(length)
}

/// 맺음말과 이름의 자리.
fn closing(tokens: &[Token], body: usize) -> Option<(usize, usize)> {
    let count = tokens.len();
    let starts = |at: usize| at > body && tokens[at - 1].ends();
    let last = tokens.last()?;
    if last.among(&SIGNED) {
        let thanks = (body..count - 1).rev().take(5).find(|&i| tokens[i].is("감사합니다"))?;
        // "봐 주셔서 감사합니다"는 문장 전체가 맺음말이다.
        let start = (body..=thanks).rev().find(|&i| starts(i))?;
        return (thanks + 1 < count - 1 && tokens[thanks].ends()).then_some((start, thanks + 1));
    }
    (1..=2).find_map(|names| {
        let name = count.checked_sub(names)?;
        if !tokens[name..].iter().all(is_name) || tokens[name..count - 1].iter().any(|t| t.paused) {
            return None;
        }
        // "Thanks, Anna."에서 Anna가 받는 사람이면 서명이 아니다.
        if tokens[1].key == tokens[name].key {
            return None;
        }
        let words = CLOSINGS.iter().filter(|words| name >= words.len() + body).find(|words| {
            let at = name - words.len();
            starts(at) && tokens[name - 1].paused && tokens[at..name].iter().zip(**words).all(|(t, w)| t.is(w))
        })?;
        Some((name - words.len(), name))
    })
}

/// 나열을 이끄는 말에 들어 있는 명사.
#[rustfmt::skip]
const TOPICS: [&str; 32] = [
    "가지", "이유", "단계", "순서", "방법", "문제", "조건", "목표", "안건", "사항", "할 일", "특징", "장점", "단점", "원칙",
    "계획", "과제", "원인", "정리하면", "things", "reasons", "steps", "points", "items", "tasks", "goals", "issues",
    "ways", "options", "questions", "priorities", "updates",
];

/// 순서를 나타내는 말. 같은 줄의 말은 같은 순서다.
#[rustfmt::skip]
const KOREAN_ORDER: [[&str; 2]; 7] = [
    ["첫째", "첫"], ["둘째", "두"], ["셋째", "세"], ["넷째", "네"], ["다섯째", "다섯"], ["여섯째", "여섯"], ["일곱째", "일곱"],
];
#[rustfmt::skip]
const ENGLISH_ORDER: [&[&str]; 6] = [
    &["first", "firstly"], &["second", "secondly"], &["third", "thirdly"], &["fourth", "fourthly"], &["fifth"], &["sixth"],
];

/// 나열의 표지 하나.
struct Marker {
    at: usize,
    len: usize,
    /// "은", "는"이 붙었는지 여부.
    topic: bool,
    /// "첫 번째로"처럼 뒤의 말을 꾸밀 수 없는 모양인지 여부.
    adverb: bool,
}

impl Marker {
    /// "마지막으로", "finally"인지 여부. 순서가 몇 번째인지는 말하지 않는다.
    fn adverb_only(&self, tokens: &[Token]) -> bool {
        tokens[self.at].among(&LAST)
    }
}

const LAST: [&str; 3] = ["마지막으로", "finally", "lastly"];

/// `at`에 있는 `order`번째(1부터) 표지. 마지막 항목은 "마지막으로", "finally"로 시작할 수 있다.
fn marker(tokens: &[Token], at: usize, order: usize) -> Option<Marker> {
    let token = &tokens[at];
    let opens = || at == 0 || tokens[at - 1].paused || may_end_clause(&tokens[at - 1].key) || tokens[at - 1].is("and");
    let found = |len: usize, josa: &str| {
        let topic = matches!(josa, "는" | "은");
        tokens.get(at + len).filter(|_| opens()).map(|_| Marker { at, len, topic, adverb: josa == "로" })
    };
    if order >= 3 && (token.is("마지막으로") || token.among(&["finally", "lastly"]) && token.has_comma()) {
        return found(1, "로");
    }
    if let Some([whole, short]) = KOREAN_ORDER.get(order - 1) {
        if let Some(josa) = token.key.strip_prefix(whole).filter(|rest| matches!(*rest, "" | "는" | "로")) {
            return found(1, josa);
        }
        if token.is(short) && token.tail.is_empty() {
            let josa = tokens.get(at + 1)?.key.strip_prefix("번째").filter(|rest| matches!(*rest, "" | "는" | "로"))?;
            return found(2, josa);
        }
    }
    // "1번, 2번". 표기를 고친 뒤이므로 숫자로 적혀 있다.
    let digits = token.key.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && token.key[..digits].parse() == Ok(order) {
        let josa = token.key[digits..].strip_prefix("번").filter(|rest| matches!(*rest, "" | "은"))?;
        return found(1, josa);
    }
    if order == 2 && token.is("이") && tokens.get(at + 1).is_some_and(|t| t.is("번")) {
        return found(2, "");
    }
    if ENGLISH_ORDER.get(order - 1)?.contains(&token.key.as_str()) {
        let all = order == 1
            && tokens.get(at + 1).is_some_and(|t| t.is("of"))
            && tokens.get(at + 2).is_some_and(|t| t.is("all"));
        return found(if all { 3 } else { 1 }, "");
    }
    if token.among(&["number", "step"]) && token.tail.is_empty() {
        let next = tokens.get(at + 1)?;
        let number = small_number(&next.key).or_else(|| next.key.parse().ok())?;
        return (number == order as u64).then(|| found(2, ""))?;
    }
    None
}

fn list(doc: &mut Doc) -> bool {
    let tokens = &doc.tokens;
    let mut markers: Vec<Marker> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        match marker(tokens, at, markers.len() + 1) {
            Some(found) => {
                at += found.len;
                markers.push(found);
            }
            None => at += 1,
        }
    }
    // 표지에 "은", "는"이 붙으면 "1번은 맞고"처럼 문장의 주어일 수 있다.
    if markers.len() < 3 || markers.iter().any(|m| m.topic) {
        return false;
    }
    // 항목이 무엇인지 앞에서 말했는지. "이유는 세 가지예요."
    let introduced = introduced(tokens, markers[0].at);
    // "첫 번째 시도는 실패했고"의 "첫 번째"는 뒤의 말을 꾸민다. "1번 출구, 2번 출구"도 마찬가지다.
    let nouns: Vec<&str> = markers.iter().map(|m| tokens[m.at + m.len].key.as_str()).collect();
    let same_noun = nouns.windows(2).any(|pair| pair[0] == pair[1]);
    let separate = markers.iter().all(|m| tokens[m.at + m.len - 1].paused);
    // 셋 이상을 "마지막으로"까지 말하면 끊어 말하지 않아도 나열이다.
    let complete = markers.last().is_some_and(|m| m.adverb_only(tokens))
        && doc.starts_sentence(markers[0].at)
        && !markers.iter().any(|m| modifies(tokens, m));
    if !separate && !complete && !(introduced && !same_noun && !markers.iter().any(|m| modifies(tokens, m))) {
        return false;
    }
    // 앞의 항목은 명사뿐이고 마지막에만 서술어가 있으면 문장 하나다. "첫째 우유, 둘째 빵을 사야 해요"
    let last = &markers[markers.len() - 1];
    let end = doc.sentence_end(last.at);
    let bare =
        |from: &Marker, to: usize| !tokens[from.at + from.len..to].iter().any(|t| may_end_clause(&t.key) || t.ends());
    let korean = has_hangul(&tokens[last.at + last.len].key);
    if korean && markers.windows(2).all(|m| bare(&m[0], m[1].at)) && !bare(last, end) {
        return false;
    }
    number(doc, &markers, 1, end);
    true
}

/// 번호로 시작하는 줄의 번호. "3. 달걀"은 3이다.
pub fn item_number(line: &str) -> Option<usize> {
    line.split_once(". ").and_then(|(order, _)| order.parse().ok())
}

/// `text`가 번호를 붙인 목록으로 끝나면 마지막 항목의 번호.
pub fn list_end(text: &str) -> Option<usize> {
    let mut lines = text.trim_end().lines().rev();
    let last = item_number(lines.next()?)?;
    // 번호로 시작하는 줄이 하나뿐이면 목록이 아니다.
    (last >= 2 && item_number(lines.next()?) == Some(last - 1)).then_some(last)
}

/// 목록의 `last`번째 항목 뒤에 이어 말한 글 `next`를 새 줄에 놓을 모양.
///
/// `next`가 다음 순서의 표지로 시작하고 표지 뒤를 끊어 말했으면 항목으로 바꾼다. "넷째, 운동."은 "4. 운동"이 된다. 아니면 그대로
/// 둔다. "마지막으로"는 목록과 관계없는 말도 이끌므로 항목으로 보지 않는다. 표지만 말한 중간 결과도 그대로다.
pub fn after_item(last: usize, next: &str) -> String {
    let piece = Piece { text: next, words: &[], language: None };
    let mut doc = Doc::new(&[piece]);
    let tokens = &doc.tokens;
    let mut markers: Vec<Marker> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let found = marker(tokens, at, last + 1 + markers.len()).filter(|m| {
            let item = &tokens[m.at + m.len];
            tokens[m.at + m.len - 1].paused && !m.topic && !m.adverb_only(tokens) && !names_order(item)
        });
        match found {
            Some(found) => {
                at += found.len;
                markers.push(found);
            }
            None if markers.is_empty() => return next.to_owned(),
            None => at += 1,
        }
    }
    let Some(end) = markers.last().map(|m| doc.sentence_end(m.at)) else { return next.to_owned() };
    number(&mut doc, &markers, last + 1, end);
    doc.finish(&[piece]).pop().map_or_else(|| next.to_owned(), |refined| refined.text)
}

/// 순서를 가리키는 말인지 여부. "4번, 5번은 빼 주세요"는 두 항목을 부른 말이다.
fn names_order(token: &Token) -> bool {
    let rest = token.key.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.len() < token.key.len() && rest.starts_with('번')
        || KOREAN_ORDER.iter().any(|[whole, _]| token.key.starts_with(whole))
        || ENGLISH_ORDER.iter().any(|words| token.among(words))
}

/// 표지가 바로 뒤의 명사를 꾸밀 수 있는지 여부. "1번 버스", "첫째 누나"
fn modifies(tokens: &[Token], marker: &Marker) -> bool {
    let next = &tokens[marker.at + marker.len];
    if tokens[marker.at + marker.len - 1].paused {
        return false;
    }
    if marker.adverb {
        // "첫 번째로 큰 도시"의 "첫 번째로"는 크기의 순서다.
        const RANKED: [&str; 12] = ["큰", "크", "작", "많", "적은", "높", "낮은", "긴", "빠", "오래", "비싼", "좋"];
        return RANKED.iter().any(|word| next.key.starts_with(word));
    }
    if has_hangul(&tokens[marker.at].key) {
        return true;
    }
    tokens[marker.at].is("첫")
        || matches!(split_josa(&next.key).1, "은" | "는")
        || next.among(&["아들", "딸", "아이", "애"])
}

fn introduced(tokens: &[Token], at: usize) -> bool {
    at > 0 && tokens[at.saturating_sub(10)..at].iter().any(|t| TOPICS.iter().any(|topic| t.key.starts_with(topic)))
}

/// 표지를 `first`부터의 번호로 바꾸고 항목마다 줄을 나눈다. `end`는 마지막 항목의 끝.
fn number(doc: &mut Doc, markers: &[Marker], first: usize, end: usize) {
    // 명사나 "하기"로 끝난 항목에는 마침표를 찍지 않는다.
    let ends = markers.iter().skip(1).map(|m| m.at).chain([end]);
    for (marker, end) in markers.iter().zip(ends) {
        let single = doc.tokens[marker.at + marker.len..end - 1].iter().all(|t| !t.ends());
        // "빨래"의 "래"는 어미가 아니다. 낱말 하나인 항목은 명사로 본다.
        let verb = doc.tokens[end - 1].key.ends_with(['다', '요', '죠', '까']);
        let short = end - marker.at - marker.len == 1 && !verb;
        let last = &mut doc.tokens[end - 1];
        if single && has_hangul(&last.key) && &*last.tail == "." && (short || !may_end_clause(&last.key)) {
            last.set_tail("", KIND);
        }
    }
    if let Some(next) = doc.tokens.get_mut(end).filter(|t| t.lead == Break::None) {
        next.lead = Break::Blank;
    }
    for (order, marker) in markers.iter().enumerate().rev() {
        let start = marker.at + marker.len;
        let head = format!("{}. {}", first + order, doc.tokens[start].head);
        doc.tokens[start].set_head(head, KIND);
        doc.tokens[start].capitalize(KIND);
        if marker.at > 0 {
            lead(&mut doc.tokens[start], Break::Line);
            // 항목을 줄로 나누면 항목 사이의 쉼표와 "and"는 필요 없다.
            if doc.tokens[marker.at - 1].has_comma() {
                doc.tokens[marker.at - 1].set_tail("", KIND);
            }
        }
        let joined = marker.at > 0 && doc.tokens[marker.at - 1].is("and");
        doc.cut(marker.at - usize::from(joined)..start, KIND);
    }
}

/// 화제를 바꾸는 말.
#[rustfmt::skip]
const TURNS: [&str; 14] = [
    "다음으로", "그다음", "한편", "마지막으로", "그리고", "그런데", "근데", "아무튼", "어쨌든", "결론적으로", "however",
    "finally", "next", "anyway",
];

fn paragraphs(doc: &mut Doc, (start, end): (usize, usize)) {
    let length = |token: &Token| token.core.chars().count() + 1;
    let mut left: usize = doc.tokens[start..end].iter().map(length).sum();
    let mut chars = 0;
    for at in start..end {
        let token = &doc.tokens[at];
        let turns = chars >= TURN_CHARS && token.among(&TURNS);
        if at > start && doc.tokens[at - 1].ends() && (chars >= LONG_CHARS || turns) {
            // 짧은 문장 하나만 남으면 나누지 않는다.
            if left >= TURN_CHARS / 2 {
                lead(&mut doc.tokens[at], Break::Blank);
                chars = 0;
            }
        }
        let length = length(&doc.tokens[at]);
        chars += length;
        left -= length;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after_list(listed: &str, next: &str) -> Option<String> {
        list_end(listed).map(|last| after_item(last, next))
    }

    #[test]
    fn what_is_said_after_a_list_goes_on_from_its_number() {
        let list = "할 일은 세 가지예요.\n1. 청소\n2. 빨래\n3. 장보기";
        for (next, wanted) in [
            ("넷째, 운동.", "4. 운동"),
            ("네 번째로, 운동하기.", "4. 운동하기"),
            ("네 번째, 운동하고 쉬기.", "4. 운동하고 쉬기"),
            ("4번, 운동을 해요.", "4. 운동을 해요."),
            ("넷째, 운동. 다섯째, 독서.", "4. 운동\n5. 독서"),
            ("넷째, 운동을 해요. 그리고 내일 봐요.", "4. 운동을 해요.\n\n그리고 내일 봐요."),
            // 순서가 다르거나 표지가 뒤의 말을 꾸미거나 아직 표지만 말했다.
            ("그리고 내일 봐요.", "그리고 내일 봐요."),
            ("다섯째, 운동.", "다섯째, 운동."),
            ("넷째 아이가 왔어요.", "넷째 아이가 왔어요."),
            ("4번 버스를 타요.", "4번 버스를 타요."),
            ("넷째는 운동이에요.", "넷째는 운동이에요."),
            ("마지막으로 내일 봐요.", "마지막으로 내일 봐요."),
            ("넷째,", "넷째,"),
            ("", ""),
        ] {
            assert_eq!(after_list(list, next).as_deref(), Some(wanted), "{next}");
        }
        for next in [
            "참고로 내일은 쉬어요.",
            "아 그리고 우유도 사 와.",
            "끝.",
            "이상이에요.",
            "이상 세 가지예요.",
            "이거 다 하고 전화해.",
            "4시에 봐요.",
            "4명이 해요.",
            "넷째 주에 봐요.",
            "네 번째로 큰 방부터 해요.",
            "네 번째 방부터 해요.",
            "4번, 5번은 빼 주세요.",
            "넷째, 다섯째는 다음에 해요.",
            "첫째, 운동.",
            "3번, 운동.",
            "2번은 빼 주세요.",
            "Fourth of July is a holiday.",
            "And call me later.",
            "That's it.",
            "Finally, call me.",
        ] {
            assert_eq!(after_list(list, next).as_deref(), Some(next));
        }
        let english = "1. Clean\n2. Cook\n3. Shop\n";
        assert_eq!(after_list(english, "Fourth, exercise.").as_deref(), Some("4. Exercise."));
        for text in ["", "내일 봐요.", "3. 청소", "1. 청소\n2. 빨래\n\n내일 봐요.", "회의\n2. 빨래"] {
            assert_eq!(after_list(text, "넷째, 운동."), None, "{text}");
        }
    }
}
