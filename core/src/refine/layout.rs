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

/// 말한 글 전체가 편지이거나 순서말로 늘어놓은 것이면 줄을 나눈 글.
///
/// 규칙은 구간마다 따로 적용되므로, 항목 사이에서 쉬었거나 인사말 뒤에서 쉰 것은 말이 끝난 뒤 글 전체에서만 알 수 있다. 이미 줄을 나눈
/// 글은 다시 나누지 않는다. 긴 글을 문단으로 나누지도 않는다.
pub fn relayout(text: &str) -> Option<String> {
    if text.contains('\n') || !Doc::speaks(text, None) {
        return None;
    }
    let piece = Piece { text, words: &[], language: None };
    let mut doc = Doc::new(&[piece]);
    if doc.tokens.is_empty() {
        return None;
    }
    letter(&mut doc);
    list(&mut doc);
    if doc.tokens.iter().all(|token| token.lead == Break::None) {
        return None;
    }
    doc.finish(&[piece]).pop().map(|refined| refined.text)
}

fn lead(token: &mut Token, lead: Break) {
    token.lead = lead;
}

const GREETINGS: [&str; 4] = ["hi", "hello", "hey", "dear"];
const HELLOS: [&str; 2] = ["안녕하세요", "안녕하십니까"];
const EVERYONE: [&str; 5] = ["everyone", "all", "team", "there", "folks"];
#[rustfmt::skip]
const CLOSINGS: [&[&str]; 13] = [
    &["thanks"], &["thank", "you"], &["many", "thanks"], &["best"], &["best", "regards"], &["kind", "regards"],
    &["warm", "regards"], &["regards"], &["sincerely"], &["cheers"], &["yours"], &["love"], &["talk", "soon"],
];
/// 편지에서 보내는 사람의 이름 뒤에 쓰는 말.
const SIGNED: [&str; 3] = ["드림", "올림", "배상"];

/// "님"이 붙지 않지만 편지에서 부르는 사람.
const KIN: [&str; 10] = ["이모", "고모", "삼촌", "이모부", "고모부", "할머니", "할아버지", "엄마", "아빠", "여러분"];
/// 인사한 것을 옮긴 말. "선생님 안녕하세요 하고 들어갔어"는 편지가 아니다.
const QUOTES: [&str; 5] = ["하고", "하며", "라고", "라는", "인사"];
/// 편지를 맺는 고마움의 말.
const THANKS: [&str; 5] = ["감사합니다", "고맙습니다", "감사드립니다", "감사해요", "고마워요"];
/// 편지를 맺는 안부의 끝과, 그 문장에 함께 있어야 하는 말. "금요일까지 보내 주시기 바랍니다"는 맺음말이 아니다.
#[rustfmt::skip]
const WISHES: [&str; 11] = [
    "바랍니다", "보내세요", "보내십시오", "되세요", "되십시오", "받으세요", "건강하세요", "조심하세요", "조심하십시오", "빕니다",
    "기원합니다",
];
const WARM: [&str; 10] = ["건강", "행복", "평안", "편안", "좋은", "즐거운", "따뜻한", "새해", "복", "감기"];
const MEETS: [&str; 2] = ["뵙겠습니다", "뵐게요"];
/// 맺음말 한 문장의 가장 많은 낱말 수.
const COURTESY: usize = 12;
/// 서명이 없으면 본문이 이만큼(낱말)은 되어야 편지로 본다. 짧은 대화도 인사로 시작해 고마움으로 끝난다.
const LETTER: usize = 20;
/// 본문에 이보다 긴 문장(낱말)이 있으면 문장 부호 없이 이어진 글이다. 나누지 않고 두어야 언어 모델이 부호를 넣는다.
const RUN_ON: usize = 35;

/// 인사말과 맺음말이 모두 있으면 편지의 모양으로 나눈다. 결과는 본문의 자리.
fn letter(doc: &mut Doc) -> (usize, usize) {
    let whole = (0, doc.tokens.len());
    let Some(body) = greeting(&doc.tokens) else { return whole };
    let korean = has_hangul(&doc.tokens[0].key);
    let end = if korean { korean_closing(&doc.tokens, body) } else { closing(&doc.tokens, body) };
    let Some((closing, name)) = end else { return whole };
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
    lead(&mut doc.tokens[name], Break::Line);
    lead(&mut doc.tokens[closing], Break::Blank);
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
    let first = tokens.first()?;
    let called = |t: &Token| t.core.ends_with('님') || t.among(&KIN);
    // "대성타일 오 과장님께. 안녕하세요, …"
    let to = (0..=3).find(|&i| tokens.get(i).is_some_and(|t| t.core.ends_with("님께") && t.paused));
    if let Some(to) = to.filter(|&i| tokens.get(i + 1).is_some_and(|t| t.among(&HELLOS))) {
        return Some(to + 1);
    }
    // "박 과장님 안녕하세요." 사이에서 쉬었으면 다른 말이다.
    let hello = (1..=3).find(|&i| tokens.get(i).is_some_and(|t| t.among(&HELLOS)));
    if let Some(hello) = hello.filter(|&i| called(&tokens[i - 1]) && tokens[..i].iter().all(|t| !t.ends())) {
        let next = tokens.get(hello + 1)?;
        let quoted = !tokens[hello].paused && QUOTES.iter().any(|quote| next.key.starts_with(quote));
        return (!quoted).then_some(hello + 1);
    }
    if first.among(&HELLOS) {
        if first.paused {
            // "안녕하세요. 김 부장님." 뒤까지 인사말이다.
            let named = (1..=3).find(|&i| tokens.get(i).is_some_and(|t| t.paused));
            let named = named.filter(|&i| called(&tokens[i]));
            return Some(named.map_or(1, |i| i + 1));
        }
        return (1..=3).find(|&i| tokens.get(i).is_some_and(called)).map(|i| i + 1);
    }
    if !first.among(&GREETINGS) {
        return None;
    }
    let name = tokens.get(1).filter(|t| is_name(t) || t.among(&EVERYONE))?;
    let length = if name.paused { 2 } else { 3 };
    let last = tokens.get(length - 1)?;
    (last.paused && (length == 2 || is_name(last))).then_some(length)
}

/// 한국어 편지의 맺음말과, 줄을 나눌 서명의 자리. 서명만 있거나 맺음말만 있으면 두 자리가 같다.
fn korean_closing(tokens: &[Token], body: usize) -> Option<(usize, usize)> {
    let count = tokens.len();
    // `end`에서 끝나는 문장의 첫 자리.
    let start = |end: usize| (body + 1..end).rev().find(|&i| tokens[i - 1].ends());
    let signed = tokens.last()?.among(&SIGNED);
    let name = if signed { start(count).filter(|&at| (2..=4).contains(&(count - at)))? } else { count };
    let courtesy = start(name).filter(|&at| is_courtesy(&tokens[at..name]));
    let closing = courtesy.or(signed.then_some(name))?;
    let long = |sentence: &[Token]| sentence.len() > RUN_ON;
    let wordy = tokens[body..closing].split_inclusive(|t| t.ends()).any(long);
    (!wordy && (signed || closing - body >= LETTER)).then_some((closing, if signed { name } else { closing }))
}

/// 고마움이나 안부를 전하며 편지를 맺는 문장인지 여부.
fn is_courtesy(sentence: &[Token]) -> bool {
    let Some(last) = sentence.last().filter(|_| sentence.len() <= COURTESY) else { return false };
    let warm = || sentence.iter().any(|t| WARM.iter().any(|word| t.key.starts_with(word)));
    last.among(&THANKS) || last.among(&WISHES) && warm() || last.among(&MEETS) && sentence.len() <= 3
}

/// 영어 편지의 맺음말과 이름의 자리.
fn closing(tokens: &[Token], body: usize) -> Option<(usize, usize)> {
    let count = tokens.len();
    let starts = |at: usize| at > body && tokens[at - 1].ends();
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
    // "2번"은 "이번 주"의 "이번"과 소리가 같아 숫자로 고쳐져 있지 않다. 붙여 적힌 "이번"은 번호인지 알 수 없어 보지 않는다.
    if order == 2 && is_second(tokens, at) {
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

/// 번호를 붙여 부르는 것. "1번 출구로 나온다. 2번 버스를 탄다."의 번호는 차례가 아니다.
#[rustfmt::skip]
const NUMBERED: [&str; 22] = [
    "출구", "버스", "마을버스", "문제", "문항", "방", "교실", "홈", "승강장", "게이트", "탑승구", "창구", "자리", "좌석", "트랙", "레인",
    "라인", "선수", "타자", "후보", "번호", "답",
];

/// "이 번"으로 적힌 "2번"일 수 있는지 여부.
fn is_second(tokens: &[Token], at: usize) -> bool {
    tokens[at].is("이") && tokens.get(at + 1).is_some_and(|t| t.is("번"))
}

fn list(doc: &mut Doc) -> bool {
    clauses(doc) || nouns(doc)
}

/// 순서말 뒤를 끊어 말했거나, 앞에서 무엇을 나열하는지 말했거나, "마지막으로"까지 말한 것을 목록으로 바꾼다.
fn clauses(doc: &mut Doc) -> bool {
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
    // 문장마다 번호로 시작하면 차례대로 할 일을 말한 것이다. "1번 포장을 벗긴다. 2번 김밥을 찢는다."
    let numbered = |m: &Marker| tokens[m.at].key.starts_with(|c: char| c.is_ascii_digit()) || is_second(tokens, m.at);
    let named = |m: &Marker| {
        let next = &tokens[m.at + m.len];
        NUMBERED.iter().any(|noun| next.key.starts_with(noun)) || matches!(split_josa(&next.key).1, "은" | "는")
    };
    // "1번 안이 싸요. 2번 안도 괜찮아요."는 같은 것을 견주는 말이다.
    let stems: Vec<&str> = nouns.iter().map(|noun| split_josa(noun).0).collect();
    let compared = stems.iter().enumerate().any(|(i, stem)| stems[..i].contains(stem));
    let stepped = !compared && markers.iter().all(|m| numbered(m) && doc.starts_sentence(m.at) && !named(m));
    if !separate && !complete && !stepped && !(introduced && !same_noun && !markers.iter().any(|m| modifies(tokens, m)))
    {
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

/// 순서말 뒤를 끊어 적지 않았어도 항목이 모두 짧은 명사구이면 목록으로 바꾼다. "첫째 우유, 둘째 빵, 셋째 달걀"
///
/// 전사 모델은 쉬지 않고 말한 순서말의 뒤에 쉼표를 적지 않는다. 순서말이 뒤의 명사를 꾸미는 말과 모양이 같으므로 애매하면 그대로
/// 둔다.
fn nouns(doc: &mut Doc) -> bool {
    let tokens = &doc.tokens;
    let opens = |at: usize| at == 0 || tokens[at - 1].paused;
    let Some(first) = (0..tokens.len()).find(|&at| opens(at) && order_word(tokens, at, 1).is_some()) else {
        return false;
    };
    let mut markers = Vec::new();
    let mut at = first;
    while let Some(len) = order_word(tokens, at, markers.len() + 1) {
        markers.push(Marker { at, len, topic: false, adverb: false });
        let start = at + len;
        let next = (start..tokens.len().min(start + PHRASE + 1))
            .find(|&at| order_word(tokens, at, markers.len() + 1).is_some());
        let Some(next) = next else { break };
        at = next;
    }
    let Some(last) = markers.last().filter(|m| m.at + m.len < tokens.len()) else { return false };
    let end = doc.sentence_end(last.at + last.len);
    let ends = markers.iter().skip(1).map(|m| m.at).chain([end]);
    let items: Vec<&[Token]> = markers.iter().zip(ends).map(|(m, end)| &tokens[m.at + m.len..end]).collect();
    let same = items.windows(2).any(|pair| pair[0].first().map(|t| &t.key) == pair[1].first().map(|t| &t.key));
    // 순서말이 셋이 되지 않으면 "첫째 학교, 둘째 유치원"처럼 아이들의 이야기일 수 있다.
    let enough = markers.len() >= 3
        || markers.len() == 2
            && (markers.iter().all(|m| m.len == 2)
                || items.iter().all(|item| item.last().is_some_and(|t| t.key.ends_with('기')))
                || introduced(tokens, first));
    let family = tokens[first.saturating_sub(10)..first].iter().any(|t| FAMILY.iter().any(|w| t.key.starts_with(w)));
    // 순서말을 더 말했으면 어디까지가 목록인지 알 수 없다.
    let goes_on = is_ordinal(tokens, end);
    if !enough || same || family || goes_on || !items.iter().all(|item| is_phrase(item)) {
        return false;
    }
    number(doc, &markers, 1, end);
    true
}

/// `at`에 조사 없이 적힌 `order`번째 순서말의 토큰 수. "첫째"는 1, "첫 번째"는 2다.
fn order_word(tokens: &[Token], at: usize, order: usize) -> Option<usize> {
    let [whole, short] = KOREAN_ORDER.get(order - 1)?;
    let token = &tokens[at];
    if token.is(whole) {
        return Some(1);
    }
    (token.is(short) && token.tail.is_empty() && tokens.get(at + 1)?.is("번째")).then_some(2)
}

/// `at`이 조사가 붙은 것까지 순서말인지 여부. "세 번째는"
fn is_ordinal(tokens: &[Token], at: usize) -> bool {
    let counts = |t: &Token| KOREAN_ORDER.iter().any(|[_, short]| t.is(short));
    let split = |t: &Token| counts(t) && tokens.get(at + 1).is_some_and(|next| next.key.starts_with("번째"));
    tokens.get(at).is_some_and(|t| names_order(t) || split(t))
}

/// 항목이 될 수 있는 가장 긴 명사구의 토큰 수.
const PHRASE: usize = 4;

/// 순서말이 꾸미면 순서가 아니라 사람을 가리키는 말.
#[rustfmt::skip]
const FAMILY: &[&str] = &[
    "누나", "누님", "형", "오빠", "언니", "동생", "아들", "딸", "아이", "애", "손자", "손녀", "조카", "사위", "며느리",
    "남편", "아내", "친구", "남자친구", "여자친구", "손님", "남매", "형제", "자매", "자식", "자녀", "식구", "가족", "우리",
];

/// 순서말이 꾸미면 몇 번째 것인지를 가리키는 말. "첫째 날", "첫 번째 방"
#[rustfmt::skip]
const COUNTED: &[&str] = &[
    "날", "주", "달", "해", "줄", "칸", "층", "집", "방", "장", "판", "곡", "번", "때", "것", "거", "게", "사람", "시간",
    "문제", "단계", "페이지", "시도", "도전", "경기", "시험", "문장", "이유", "항목", "질문", "목표", "과제", "학기", "분기",
    "시즌", "차례",
];

/// 사람이 하는 일이나 다니는 곳, 일의 결과를 가리키는 말. 이런 말로 끝나면 "첫째"가 사람이나 앞에 말한 것이다.
#[rustfmt::skip]
const STATES: &[&str] = &[
    "의사", "교사", "선생님", "변호사", "간호사", "회사원", "공무원", "학생", "대학생", "고등학생", "중학생", "초등학생",
    "학교", "초등학교", "중학교", "고등학교", "대학교", "대학", "유치원", "어린이집", "학원", "회사", "군대", "실패", "성공",
    "통과", "탈락", "합격", "불합격", "승리", "패배", "무승부", "정답", "오답", "당첨", "완료", "진행", "대기", "중", "끝", "순", "순서",
];

/// 어미처럼 보이는 글자로 끝나는 명사.
#[rustfmt::skip]
const NOUNS: &[&str] = &[
    "설거지", "라면", "냉면", "짜장면", "쫄면", "화면", "국어", "영어", "일본어", "중국어", "단어", "용어", "언어", "연어", "문어",
    "장어", "고등어", "과자", "감자", "피자", "모자", "의자", "상자", "숫자", "글자", "문자", "휴지", "편지", "바지", "반지",
    "잡지", "소시지", "돼지고기", "공지", "먼지", "오렌지", "메시지", "이미지", "봉지", "표지", "빨래", "노래", "모래",
    "거래", "창고", "광고", "냉장고", "재고", "침대", "무대", "콜라", "카메라", "사이다", "소다", "바다", "가게", "꽃게",
    "얼음", "명함", "배려", "떡볶이", "놀이", "고양이", "복숭아", "건전지", "순대", "제주도", "근면", "측면", "비빔면",
];

/// 조사도 서술어도 없는 짧은 명사구이거나 "하기"로 끝난 말인지 여부.
fn is_phrase(item: &[Token]) -> bool {
    let Some((last, rest)) = item.split_last() else { return false };
    let first = &item[0];
    item.len() <= PHRASE
        && !rest.iter().any(|t| t.paused)
        && item.iter().enumerate().all(|(at, t)| has_hangul(&t.key) && is_noun(&t.key) && !is_ordinal(item, at))
        && !FAMILY.iter().any(|word| first.is(word) || last.is(word))
        && !first.among(COUNTED)
        && !last.among(STATES)
        && !["살", "학년", "등", "점"].iter().any(|unit| last.key.ends_with(unit))
}

/// 조사나 어미가 붙지 않은 명사로 보이는지 여부. 확실하지 않으면 아니라고 본다.
fn is_noun(key: &str) -> bool {
    // 반말로 끝난 말. "사 와", "보내 줘", "나가"
    const CASUAL: [&str; 23] = [
        "줘", "봐", "써", "둬", "돼", "져", "워", "와", "켜", "셔", "춰", "놔", "쳐", "꿔", "러가", "라가", "려가",
        "나가", "아가", "어가", "들러", "골라", "불러",
    ];
    if NOUNS.iter().any(|noun| key.ends_with(noun)) {
        return true;
    }
    // "보고서", "독서"는 명사이고 "가서", "먹어서"는 아니다.
    let written = key.strip_suffix('서').is_some_and(|stem| {
        !stem.is_empty()
            && !stem.ends_with(['아', '어', '여', '해', '가', '와', '워', '려', '져', '러', '라', '돼', '봐', '면'])
    });
    let (stem, josa) = split_josa(key);
    let bare = josa.is_empty() || stem.chars().count() == 1 || matches!(josa, "의" | "나");
    bare && (written || !may_end_clause(key))
        && !["사", "타", "가"].contains(&key)
        && !CASUAL.iter().any(|end| key.ends_with(end))
}

/// 번호로 시작하는 줄의 번호. "3. 달걀"은 3이다.
pub fn item_number(line: &str) -> Option<usize> {
    line.split_once(". ").and_then(|(order, _)| order.parse().ok())
}

/// 목록의 마지막 항목.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListItem {
    /// 번호를 붙인 항목과 그 번호.
    Numbered(usize),
    /// `- `로 시작하는 항목.
    Dashed,
}

/// `- `로 시작하고 내용이 있는 줄인지 여부. 들여 쓴 것도 센다.
pub fn is_dashed(line: &str) -> bool {
    line.trim_start().strip_prefix("- ").is_some_and(|item| !item.trim().is_empty())
}

/// `text`가 목록으로 끝나면 그 마지막 항목.
pub fn list_end(text: &str) -> Option<ListItem> {
    let mut lines = text.trim_end().lines().rev();
    let last = lines.next()?;
    if is_dashed(last) {
        return Some(ListItem::Dashed);
    }
    let last = item_number(last)?;
    // 번호로 시작하는 줄이 하나뿐이면 목록이 아니다.
    (last >= 2 && item_number(lines.next()?) == Some(last - 1)).then_some(ListItem::Numbered(last))
}

/// 목록의 항목 `last` 뒤에 이어 말한 글 `next`를 새 줄에 놓을 모양. `- `로 시작하는 목록 뒤에서는 그대로 둔다.
///
/// `next`가 다음 순서의 표지로 시작하고, 표지 뒤를 끊어 말했거나 짧은 명사구만 말했으면 항목으로 바꾼다. "넷째, 운동."은 "4. 운동"이 된다. 아니면 그대로
/// 둔다. "마지막으로"는 목록과 관계없는 말도 이끌므로 항목으로 보지 않는다. 표지만 말한 중간 결과도 그대로다.
pub fn after_item(last: ListItem, next: &str) -> String {
    let ListItem::Numbered(last) = last else { return next.to_owned() };
    let piece = Piece { text: next, words: &[], language: None };
    let mut doc = Doc::new(&[piece]);
    let tokens = &doc.tokens;
    let mut markers: Vec<Marker> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let found = marker(tokens, at, last + 1 + markers.len()).filter(|m| {
            let item = &tokens[m.at + m.len];
            let set_off = tokens[m.at + m.len - 1].paused || is_bare(tokens, m, last + 1 + markers.len());
            set_off && !m.topic && !m.adverb_only(tokens) && !names_order(item)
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

/// 표지 뒤에 짧은 명사구만 있는지 여부. "넷째 운동."
fn is_bare(tokens: &[Token], marker: &Marker, order: usize) -> bool {
    let start = marker.at + marker.len;
    let end = (start..tokens.len()).find(|&i| tokens[i].paused).map_or(tokens.len(), |i| i + 1);
    order_word(tokens, marker.at, order) == Some(marker.len) && is_phrase(&tokens[start..end])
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
    // "벗긴다", "넣는다"처럼 짧게 적은 차례에도 찍지 않는다.
    let terse = |last: &Token| last.key.ends_with('다') && !last.key.ends_with("니다");
    let terse = ends.clone().all(|end| terse(&doc.tokens[end - 1]));
    for (marker, end) in markers.iter().zip(ends) {
        let single = doc.tokens[marker.at + marker.len..end - 1].iter().all(|t| !t.ends());
        // "빨래"의 "래"는 어미가 아니다. 낱말 하나인 항목은 명사로 본다.
        let verb = doc.tokens[end - 1].key.ends_with(['다', '요', '죠', '까']);
        let short = end - marker.at - marker.len == 1 && !verb;
        let last = &mut doc.tokens[end - 1];
        if single && has_hangul(&last.key) && &*last.tail == "." && (terse || short || !may_end_clause(&last.key)) {
            last.set_tail("", KIND);
        }
    }
    // 앞의 글이 제목이면 문장이 아니다. "삼각김밥 맛있게 먹는 방법"
    let title = markers[0].at.checked_sub(1).map(|at| &mut doc.tokens[at]);
    if let Some(title) = title.filter(|t| terse && &*t.tail == "." && !may_end_clause(&t.key)) {
        title.set_tail("", KIND);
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

    #[test]
    fn a_whole_letter_or_ordered_list_is_split_into_lines() {
        for (said, wanted) in [
            (
                "할 일은 세 가지예요. 첫째, 청소를 해요. 둘째, 빨래를 해요. 셋째, 장을 봐요.",
                "할 일은 세 가지예요.\n1. 청소를 해요.\n2. 빨래를 해요.\n3. 장을 봐요.",
            ),
            ("첫째 우유, 둘째 빵, 셋째 달걀.", "1. 우유\n2. 빵\n3. 달걀"),
            (
                "Hi Anna, my number changed. Call me later. Thanks, Jack.",
                "Hi Anna,\n\nMy number changed. Call me later.\n\nThanks,\nJack",
            ),
            (
                "안녕하세요 김 부장님 자료 보내드립니다. 확인 부탁드립니다. 감사합니다. 이지은 드림",
                "안녕하세요 김 부장님\n\n자료 보내드립니다. 확인 부탁드립니다.\n\n감사합니다.\n이지은 드림",
            ),
        ] {
            assert_eq!(relayout(said).as_deref(), Some(wanted), "{said}");
            // 쉬지 않고 말했을 때 규칙이 만드는 모양과 같다.
            let rules = crate::refine::Rules { layout: true, ..crate::refine::Rules::NONE };
            assert_eq!(crate::refine::refine(said, &[], None, rules).text, wanted);
            // 나눈 글은 다시 나누지 않는다.
            assert_eq!(relayout(wanted), None);
        }
        let long = "오늘은 날씨가 아주 좋아서 공원에 갔어요. ".repeat(12);
        for said in [
            "내일 봐요.",
            "첫째는 학교에 갔고 둘째는 유치원에 갔어.",
            "우유랑 계란이랑 식빵 사 와.",
            "안녕하세요. 내일 회의는 3시입니다.",
            "Um das Haus zu sehen, first, second, third.\nx",
            long.trim(),
            "",
        ] {
            assert_eq!(relayout(said), None, "{said}");
        }
    }

    #[test]
    fn korean_letters_are_split_however_they_greet_and_close() {
        const BODY: &str = "저는 경영학과 3학년 서지안입니다. 지난주에 독감에 걸려서 수업에 출석하지 못했습니다. 진단서를 첨부하오니 출석 \
                            인정이 가능한지 여쭙고 싶습니다. 그날 나눠 주신 자료도 받을 수 있을지 궁금합니다.";
        for hello in [
            "교수님 안녕하세요.",
            "교수님, 안녕하세요.",
            "담임 선생님 안녕하십니까.",
            "회원 여러분 안녕하십니까.",
            "할머니 안녕하세요!",
            "안녕하세요 박도윤 과장님",
            "안녕하십니까, 박도윤 과장님.",
            "대성타일 오 과장님께.",
        ] {
            let start = if hello.ends_with("께.") { "안녕하세요. " } else { "" };
            for (close, lines) in [
                ("감사합니다. 서지안 드림", "감사합니다.\n서지안 드림"),
                (
                    "바쁘신 와중에 읽어 주셔서 감사합니다. 서지안 올림.",
                    "바쁘신 와중에 읽어 주셔서 감사합니다.\n서지안 올림.",
                ),
                (
                    "새해에도 모두 건강하시기 바랍니다. 총무 오병근 드림.",
                    "새해에도 모두 건강하시기 바랍니다.\n총무 오병근 드림.",
                ),
                ("늘 신경 써 주셔서 고맙습니다", "늘 신경 써 주셔서 고맙습니다"),
                ("좋은 하루 보내세요.", "좋은 하루 보내세요."),
            ] {
                let said = format!("{hello} {start}{BODY} {close}");
                let wanted = format!("{hello}\n\n{start}{BODY}\n\n{lines}");
                assert_eq!(relayout(&said), Some(wanted), "{said}");
            }
            // 맺음말이 아닌 문장은 본문에 두고 서명만 나눈다.
            let said = format!("{hello} {start}{BODY} 금요일까지 보내 주시기 바랍니다. 서지안 드림");
            let wanted = format!("{hello}\n\n{start}{BODY} 금요일까지 보내 주시기 바랍니다.\n\n서지안 드림");
            assert_eq!(relayout(&said), Some(wanted), "{said}");
            // 맺음말도 서명도 없다.
            assert_eq!(relayout(&format!("{hello} {start}{BODY}")), None);
        }
    }

    #[test]
    fn short_talks_and_quoted_greetings_are_not_letters() {
        for said in [
            "안녕하세요 사장님 오늘 몇 시까지 하세요? 감사합니다.",
            "사장님 안녕하세요. 내일 저녁 7시에 네 명 예약되나요? 감사합니다.",
            "안녕하세요. 저 202호인데요. 위층에서 물이 새요. 확인 좀 부탁드려요. 감사합니다.",
            "팀장님 안녕하세요. 회의실 비었나요? 자리에 안 계셔서요. 저희 먼저 들어가 있을게요. 끝나면 불러 주세요. 감사합니다.",
            "그 선생님 안녕하세요 인사도 안 받더라. 기분이 좀 그랬어. 그래도 수업은 잘하시더라고. 숙제도 별로 없고 친구들도 다 착해서 다음 \
             주에도 갈 거야. 거기 가는 길도 이제 다 외웠어. 데려다줘서 고마워요.",
            "부장님이 안녕하세요 하고 인사하셨는데 나는 못 들었어. 나중에 얘기하시더라고. 그래서 죄송하다고 했지. 웃으면서 괜찮다고 \
             하셨어. 그래도 하루 종일 신경 쓰였어. 들어 줘서 고마워요.",
            // 문장 부호 없이 이어진 편지는 언어 모델이 부호를 넣게 둔다.
            "교수님 안녕하세요 경영학과 2학년 윤서진입니다 어제 독감 진단을 받아서 이번 주 목요일 수업에 출석하기 어려울 것 같습니다 \
             진단서는 메일에 첨부했습니다 과제 제출을 다음 주 월요일까지 미뤄 주실 수 있을지 여쭙고 싶습니다 혹시 어려우시면 수요일 밤까지 \
             낼 수 있도록 해 보겠습니다. 감사합니다. 윤서진 드림",
        ] {
            assert_eq!(relayout(said), None, "{said}");
        }
    }

    fn after_list(listed: &str, next: &str) -> Option<String> {
        list_end(listed).map(|last| after_item(last, next))
    }

    #[test]
    fn short_items_make_a_list_without_commas_after_the_ordinals() {
        let refined = |text: &str| {
            let piece = Piece { text, words: &[], language: None };
            let mut doc = Doc::new(&[piece]);
            run(&mut doc);
            doc.finish(&[piece]).pop().map_or_else(|| text.to_owned(), |refined| refined.text)
        };
        for (spoken, wanted) in [
            ("첫째 우유, 둘째 빵, 셋째 달걀.", "1. 우유\n2. 빵\n3. 달걀"),
            ("첫째 우유 둘째 빵 셋째 달걀", "1. 우유\n2. 빵\n3. 달걀"),
            (
                "할 일은 세 가지야. 첫째 청소. 둘째 설거지, 셋째 장보기.",
                "할 일은 세 가지야.\n1. 청소\n2. 설거지\n3. 장보기",
            ),
            ("첫째 빨래하기 둘째 청소하기 셋째 장보기", "1. 빨래하기\n2. 청소하기\n3. 장보기"),
            ("첫 번째 회의 준비, 두 번째 자료 정리.", "1. 회의 준비\n2. 자료 정리"),
            ("첫 번째 회의 준비, 두 번째 자료 정리, 세 번째 점심 예약.", "1. 회의 준비\n2. 자료 정리\n3. 점심 예약"),
            ("첫째 라면, 둘째 과자, 셋째 콜라, 넷째 휴지.", "1. 라면\n2. 과자\n3. 콜라\n4. 휴지"),
            ("첫째 국어, 둘째 영어, 셋째 수학.", "1. 국어\n2. 영어\n3. 수학"),
            ("첫째 청소하기, 둘째 빨래하기.", "1. 청소하기\n2. 빨래하기"),
            ("안건은 두 가지예요. 첫째 예산 확정, 둘째 일정 조율.", "안건은 두 가지예요.\n1. 예산 확정\n2. 일정 조율"),
            ("첫째 계약서 검토, 둘째 견적서 발송, 셋째 고객 전화.", "1. 계약서 검토\n2. 견적서 발송\n3. 고객 전화"),
            (
                "첫째 포도, 둘째 사과, 셋째 바나나. 그리고 약국도 들러야 해.",
                "1. 포도\n2. 사과\n3. 바나나\n\n그리고 약국도 들러야 해.",
            ),
            ("첫째 운동, 둘째 독서, 셋째 영어 공부.", "1. 운동\n2. 독서\n3. 영어 공부"),
            (
                "내일 할 것, 첫째 은행 방문, 둘째 우체국 방문, 셋째 세탁소.",
                "내일 할 것\n1. 은행 방문\n2. 우체국 방문\n3. 세탁소",
            ),
            ("첫째 서버 점검, 둘째 로그 확인, 셋째 보고서 작성.", "1. 서버 점검\n2. 로그 확인\n3. 보고서 작성"),
            ("첫 번째 창고 정리, 두 번째 재고 확인.", "1. 창고 정리\n2. 재고 확인"),
            ("첫째 옷 정리 둘째 신발 정리 셋째 가방 정리", "1. 옷 정리\n2. 신발 정리\n3. 가방 정리"),
            ("첫째 복숭아, 둘째 건전지, 셋째 순대.", "1. 복숭아\n2. 건전지\n3. 순대"),
            ("첫째 정직, 둘째 근면, 셋째 배려.", "1. 정직\n2. 근면\n3. 배려"),
        ] {
            assert_eq!(refined(spoken), wanted, "{spoken}");
        }
        // 순서말이 사람이나 날을 꾸미거나 문장이 이어지거나 애매하면 그대로 둔다.
        for spoken in [
            "첫째 누나는 서울에 살고 둘째 누나는 부산에 살아.",
            "첫째 날은 쉬고 둘째 날은 등산해.",
            "첫째 아이가 둘째를 업었어.",
            "첫째 누나, 둘째 형, 셋째 나.",
            "첫째 학교, 둘째 유치원.",
            "첫째 학교, 둘째 유치원, 셋째 어린이집.",
            "첫째 의사, 둘째 교사, 셋째 변호사.",
            "첫째 날 서울, 둘째 날 부산, 셋째 날 제주.",
            "첫째 우유, 둘째 빵.",
            "첫째 우유, 둘째 빵, 셋째 달걀 사 와.",
            "첫째 우유, 둘째 빵, 셋째 달걀을 사야 해요.",
            "첫째 울어, 둘째 웃어, 셋째 자.",
            "첫 번째 실패, 두 번째 성공, 세 번째 실패.",
            "첫 번째 문제 정답, 두 번째 문제 오답.",
            "우리 아이들 간식이에요. 첫째 우유, 둘째 빵, 셋째 달걀.",
            "우리 첫째 우유 둘째 빵 셋째 달걀.",
            "첫 번째 회의 준비, 두 번째 자료 정리. 세 번째는 아직 몰라.",
            "첫 번째 손님, 두 번째 친구.",
            "첫째 우유, 둘째 빵, 셋째 달걀 순서로 줘.",
        ] {
            assert_eq!(refined(spoken), spoken);
        }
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
            // 순서말 뒤에 쉼표가 없어도 짧은 명사구만 말했다.
            ("넷째 운동.", "4. 운동"),
            ("넷째 운동하기", "4. 운동하기"),
            ("네 번째 회의 준비.", "4. 회의 준비"),
            ("넷째 운동. 다섯째 독서.", "4. 운동\n5. 독서"),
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
            "넷째 주 월요일.",
            "넷째 딸.",
            "넷째 울어.",
            "넷째 학교.",
            "네 번째 실패.",
            "네 번째 방.",
            "넷째 달걀 사 와.",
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
