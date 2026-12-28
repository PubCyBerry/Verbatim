//! 되풀이한 말을 뺀다.
//!
//! "아주 아주", "네 네", "하나 하나"처럼 되풀이해서 뜻을 나타내는 말이 많으므로, 되풀이할 까닭이 없는 말만 뺀다. 조사가 붙은
//! 명사, 가리키는 말, 잇는 말, 그리고 이런 말이 들어 있는 구가 여기에 든다.
//!
//! "높 높아서"처럼 하다 만 낱말은 [`fragment`]가 찾는다.

use super::{
    doc::{Doc, Token},
    edit::Kind,
    fragment,
    value::{is_sino, small_number},
    words::{CONNECTIVES, has_hangul, may_end_clause, split_josa},
};
use crate::keys::lexicon;

/// 되풀이를 찾는 구의 길이.
const LONGEST: usize = 8;

/// 더듬을 때 되풀이하는 말.
const STUTTERS: [&str; 7] = ["그", "저", "제", "내", "막", "좀", "저희"];

/// 끊지 않고 되풀이하면 더듬은 것인 부사와 가리키는 말. "내일 내일 미루다가", "그때 그때 다르게"처럼 관용구가 되는 말은 넣지 않는다.
const AGAIN: [&str; 8] = ["혹시", "일단", "오늘", "어제", "이번", "저번", "지난번", "그거"];

/// 되풀이해서 정도를 나타내는 말. "좀 더 좀 더"
const DEGREES: [&str; 2] = ["좀", "막"];

/// 앞의 말을 하다 만 것이 분명한 짝.
const HALVES: [(&str, &str); 7] =
    [("제", "제가"), ("내", "내가"), ("저", "저는"), ("저", "저희"), ("저", "저희가"), ("나", "나는"), ("우", "우리")];

/// 조사가 붙은 것처럼 보이지만 부사여서 되풀이해 쓰는 말.
#[rustfmt::skip]
const DOUBLED: [&str; 37] = [
    "바로", "따로", "새로", "서로", "별로", "많이", "같이", "높이", "깊이", "굳이", "일일이", "틈틈이", "겹겹이", "가까이",
    "멀리", "빨리", "천천히", "하나", "나도", "너도", "아가", "누가", "길이", "거의", "정말로", "진짜로", "실제로",
    "절대로", "스스로", "차례로", "다시는", "참으로", "때때로", "날로", "진실로", "줄줄이", "쌍쌍이",
];

/// "때로는 때로는"처럼 강조하느라 되풀이하는, 조사가 붙은 부사.
const STRESSED: [&str; 8] = ["너무나", "때로", "가끔", "아직", "조금", "실제", "사실", "하루"];

/// 되풀이하면 더듬은 것인, 꾸미는 말의 끝. "아름다운 아름다운"은 강조한 것일 수 있다.
const DESCRIBING: [&str; 8] = ["하는", "되는", "있는", "없는", "했던", "됐던", "적인", "관련된"];

/// 끝만 보아서는 강조한 말과 구별할 수 없는, 꾸미는 말.
const PLAIN: [&str; 7] = ["새로운", "중요한", "필요한", "다양한", "간단한", "정확한", "비슷한"];

/// 되풀이하면 더듬은 것인 영어 낱말. "that that", "had had", "log in in"처럼 이어 쓸 수 있는 말은 넣지 않는다.
#[rustfmt::skip]
const ENGLISH: [&str; 43] = [
    "the", "a", "an", "i", "we", "he", "she", "they", "i'm", "it's", "we're", "they're", "our", "your", "their", "to",
    "of", "and", "but", "or", "if", "because", "can", "will", "would", "should", "could", "are", "were", "when",
    "how", "don't", "i'll", "i've", "what's", "let's", "there's", "maybe", "with", "from", "about", "my", "where",
];

/// 여기에 있는 말로만 된 구는 강조하느라 되풀이할 수 있다.
#[rustfmt::skip]
const CHANTS: [&str; 13] = [
    "come on", "go on", "thank you", "hold on", "oh my", "he said", "she said", "they said", "i said", "i know",
    "you know", "let's go",
    "i promise",
];

/// 뒤에 되풀이한 구를 이끌면서 확신이 없음을 나타내는 말.
const HEDGES: [&str; 5] = ["maybe", "perhaps", "아마", "어쩌면", "혹시"];

pub fn run(doc: &mut Doc) {
    doc.sweep(|doc, at| {
        if let Some(len) = repeated(&doc.tokens, at) {
            restore_capital(doc, at, at + len);
            doc.cut(at..at + len, Kind::Repeat);
            // 앞에 남은 말과 다시 이어질 수 있다. "그 그 그"
            return at;
        }
        at + usize::from(!restarted(doc, at))
    });
}

/// `at`부터 뺄 토큰의 수. 바로 뒤에 같은 말이 다시 나온다.
fn repeated(tokens: &[Token], at: usize) -> Option<usize> {
    let longest = LONGEST.min((tokens.len() - at) / 2);
    (1..=longest).rev().find(|&len| {
        let (first, second) = (&tokens[at..at + len], &tokens[at + len..at + 2 * len]);
        // 마지막 토큰은 뒤에 조사가 더 붙어도 된다. 흔한 경우에는 첫 토큰에서 끝난다.
        let fixed = |t: &Token| t.quoted || t.core.is_empty();
        if len > 1 && first[0].key != second[0].key || first.iter().any(|t| t.ends() || fixed(t)) {
            return false;
        }
        let same = first[..len - 1].iter().zip(&second[..len - 1]).all(|(a, b)| a.key == b.key);
        let next = tokens.get(at + 2 * len);
        // "내가 내가 아닌 것 같아요"의 뒤의 말은 "아니다"의 보어다.
        let denied = next
            .is_some_and(|t| ["아니", "아닌", "아닐", "아녔", "아냐"].iter().any(|no| t.key.starts_with(no)))
            && matches!(split_josa(&second[len - 1].key).1, "이" | "가");
        // "이 사람 이 사람 다 별로예요"는 하나씩 가리킨 말이다.
        let pointed = len > 1
            && first[0].among(&["이", "그", "저"])
            && next.is_some_and(|t| t.among(&["다", "모두", "전부", "둘", "둘이", "같이"]));
        // "저 저 사람 알아요"는 내가 저 사람을 안다는 말이다.
        let myself = len == 1
            && first[0].is("저")
            && next.is_some_and(|t| {
                [
                    "사람",
                    "분",
                    "아이",
                    "애",
                    "여자",
                    "남자",
                    "집",
                    "차",
                    "가게",
                    "건물",
                    "쪽",
                    "옷",
                    "책",
                    "영화",
                    "가방",
                    "노래",
                    "버스",
                    "카페",
                    "선생님",
                    "저기",
                ]
                .contains(&split_josa(&t.key).0)
            });
        // "높 높 높아서"
        let broken = len == 1
            && first[0].key == second[0].key
            && next.is_some_and(|t| fragment::starts(Some(&first[0]), &second[0], t));
        if broken && same {
            return true;
        }
        // "새로운 새로운 시작."은 제목처럼 강조한 말이다.
        if len == 1 && same && first[0].key == second[0].key && describes(&first[0].key) {
            return !first[0].paused && !second[0].paused && next.is_some_and(|t| !t.ends());
        }
        // "세 세 개". "네 네 개"의 앞의 말은 대답일 수 있다.
        if len == 1 && same && first[0].key == second[0].key && first[0].among(&["두", "세"]) {
            return !first[0].paused && !second[0].paused && next.is_some();
        }
        !denied
            && !pointed
            && !myself
            && same
            && if len == 1 {
                let before = at.checked_sub(1).map(|i| &tokens[i]);
                word(&first[0], &second[0])
                    || fragment::starts(before, &first[0], &second[0])
                    || fragment::is_said_again(before, &first[0], &second[0])
            } else {
                phrase(first, second, next)
            }
    })
}

/// 낱말 하나를 되풀이했는지 여부.
fn word(first: &Token, second: &Token) -> bool {
    let key = first.key.as_str();
    if HALVES.contains(&(key, second.key.as_str())) {
        return true;
    }
    if first.key != second.key {
        return cut_short(first, second);
    }
    if ENGLISH.contains(&key) {
        // "My, my!"는 감탄이고 "Grade A, a"의 두 글자는 다른 말이다.
        return first.core != "A" && !second.ends() && (key != "my" || !second.paused);
    }
    if !has_hangul(key) || DOUBLED.contains(&key) {
        return false;
    }
    if AGAIN.contains(&key) {
        return !first.paused && !second.paused;
    }
    if STUTTERS.contains(&key) || CONNECTIVES.contains(&key) || key == "이제" {
        return !second.ends();
    }
    let (stem, josa) = split_josa(key);
    // "집에 집에 가서"
    if fragment::NOUNS.contains(&stem)
        && key != "손에"
        && matches!(josa, "에" | "에서" | "에는" | "을" | "를" | "로" | "으로")
    {
        return !first.paused && !second.ends();
    }
    // "회의 회의 회의였다"의 "의"는 조사가 아니다. 한 글자 명사는 조사와 구별할 수 없다.
    let short = stem.chars().count() == 1 && !matches!(stem, "제" | "내" | "네" | "저" | "나" | "너" | "전" | "난");
    // "아직은, 아직은 괜찮아"는 강조한 것이다.
    let stressed =
        matches!(josa, "은" | "는") && first.has_comma() || ["누구", "어디", "언제", "무엇", "뭐"].contains(&stem);
    let named = stem.chars().nth(1).is_some() && !STRESSED.contains(&stem) && !fragment::APART.contains(&stem);
    // "문의 문의 위치에", "책상도 책상도"
    if matches!(josa, "의" | "도") && (named || fragment::NOUNS.contains(&stem)) {
        let known = josa == "의" && fragment::NOUNS.contains(&stem)
            || named && !may_end_clause(stem) && lexicon::contains(stem);
        return known && !first.paused && !second.paused && !DOUBLED.contains(&key);
    }
    let noun = stem.chars().nth(1).is_some()
        && !STRESSED.contains(&stem)
        && !fragment::APART.contains(&stem)
        && (lexicon::contains(stem) || josa == "은" && !fragment::is_adjective_stem(stem));
    let adjective = matches!(josa, "은" | "는") && !first.paused && last_is_verb_like(stem) && !noun;
    let emphatic = short
        || stressed
        || key.ends_with("다가")
        || matches!(josa, "의" | "도" | "만" | "" | "나" | "마다" | "하고" | "랑");
    !emphatic && !adjective && !is_number(key) && !is_number(stem) && !second.ends()
}

/// 되풀이해도 뜻이 세지지 않는, 꾸미는 말인지 여부. "새로운 새로운 기능", "사용하는 사용하는"
fn describes(key: &str) -> bool {
    let loved = || ["사랑", "존경", "좋아", "보고"].iter().any(|start| key.starts_with(start));
    PLAIN.contains(&key)
        || DESCRIBING.iter().any(|end| key.strip_suffix(end).is_some_and(|before| before.chars().nth(1).is_some()))
            && !loved()
}

/// 숫자를 읽는 글자로만 된 말인지 여부. 번호에서는 같은 숫자가 이어질 수 있다.
pub(super) fn is_number(text: &str) -> bool {
    text.chars().all(|c| is_sino(c) || matches!(c, '공' | '영'))
}

/// "깊은", "푸른"처럼 꾸미는 말은 강조하느라 되풀이할 수 있다. 명사인지 알 수 없는 한 글자 앞말을 여기에 넣는다.
fn last_is_verb_like(stem: &str) -> bool {
    // 두 글자 넘는 말도 "빛나는"처럼 꾸미는 말일 수 있다. 때와 사람을 가리키는 말만 명사로 본다.
    !matches!(stem, "저" | "나" | "너" | "전" | "난" | "우리" | "저희" | "오늘" | "내일" | "어제" | "이것" | "그것")
}

/// 말하다 끊긴 낱말인지 여부. "회- 회의를", "회의 음 회의를"
fn cut_short(first: &Token, second: &Token) -> bool {
    let Some(rest) = second.key.strip_prefix(first.key.as_str()).filter(|rest| has_hangul(rest)) else { return false };
    let broken = first.tail.contains(['-', '…']) || first.tail.contains("..");
    let josa = !matches!(rest, "마다" | "도" | "만" | "나") && split_josa(&second.key).1 == rest;
    let counted = is_number(&first.key) || first.is("하나");
    broken && !counted || first.paused && first.tail.is_empty() && first.key.chars().count() >= 2 && josa && !counted
}

/// 두 낱말 이상을 되풀이했는지 여부.
fn phrase(first: &[Token], second: &[Token], next: Option<&Token>) -> bool {
    let (last, again) = (&first[first.len() - 1], &second[second.len() - 1]);
    let longer = || {
        let josa = again.key.strip_prefix(last.key.as_str())?;
        (split_josa(&again.key).1 == josa && !matches!(josa, "마다" | "도")).then_some(())
    };
    if last.key != again.key && longer().is_none() {
        return false;
    }
    // "more and more and more", "한 명 한 명"
    if next.is_some_and(|t| t.key == first[0].key) || first.iter().any(counts) {
        return false;
    }
    // 되풀이한 뒤에 말이 이어지지 않으면 강조한 것이다.
    if again.ends() || again.paused || next.is_none() || may_end_clause(&last.key) {
        return false;
    }
    let text = first.iter().map(|t| t.key.as_str()).collect::<Vec<_>>().join(" ");
    if CHANTS.contains(&text.as_str()) {
        return false;
    }
    first.iter().any(|t| {
        let key = t.key.as_str();
        // "멀고도 먼", "밤마다"처럼 강조하는 조사는 더듬은 증거가 아니다.
        let plain = !matches!(split_josa(key).1, "" | "도" | "만" | "나" | "의" | "마다" | "하고" | "랑");
        let noun = has_hangul(key) && plain && !DOUBLED.contains(&key) && !key.ends_with("다가");
        noun || key == "이"
            || ENGLISH.contains(&key)
            || STUTTERS.contains(&key) && !DEGREES.contains(&key)
            || CONNECTIVES.contains(&key)
    })
}

fn counts(token: &Token) -> bool {
    let key = token.key.as_str();
    key.starts_with(|c: char| c.is_ascii_digit())
        || small_number(key).is_some()
        || matches!(key, "한" | "두" | "세" | "네" | "하나" | "둘" | "하나만" | "하나씩" | "하나는")
        || key != "이" && is_number(key)
}

/// "we should, maybe we should"처럼 확신이 없음을 덧붙여 다시 시작한 말을 하나로 줄인다.
///
/// 앞에 이미 같은 뜻의 말("I think")이 있으면 뒤의 것을 빼고, 없으면 덧붙인 말을 남기고 앞의 것을 뺀다.
fn restarted(doc: &mut Doc, at: usize) -> bool {
    let tokens = &doc.tokens;
    if !tokens[at].among(&HEDGES) || at == 0 || tokens[at - 1].ends() {
        return false;
    }
    let Some(len) = (1..=4.min(at)).rev().find(|&len| {
        let (first, second) = (&tokens[at - len..at], tokens.get(at + 1..at + 1 + len));
        let same = second.is_some_and(|second| first.iter().zip(second).all(|(a, b)| a.key == b.key));
        let korean = has_hangul(&first[0].key);
        let josa = !split_josa(&first[len - 1].key).1.is_empty() && !may_end_clause(&first[len - 1].key);
        same && tokens.len() > at + 1 + len
            && !tokens[at + len].ends()
            && !first.iter().any(Token::ends)
            && if korean { josa } else { len >= 2 }
    }) else {
        return false;
    };
    let sentence = &tokens[doc.sentence_start(at)..at - len];
    let hedged = sentence.windows(2).any(|w| w[0].is("i") && w[1].among(&["think", "guess", "believe"]))
        || sentence.iter().any(|t| t.among(&["probably", "maybe", "perhaps", "아마"]));
    if hedged {
        doc.tokens[at - 1].set_tail("", Kind::Repeat);
        doc.cut(at..at + 1 + len, Kind::Repeat);
    } else {
        restore_capital(doc, at - len, at);
        doc.cut(at - len..at, Kind::Repeat);
    }
    true
}

/// 대문자로 시작한 말을 빼면 뒤에 남는 말을 대문자로 적는다.
fn restore_capital(doc: &mut Doc, from: usize, to: usize) {
    let capital = doc.tokens[from].core.starts_with(|c: char| c.is_ascii_uppercase());
    if capital && doc.starts_sentence(from) {
        doc.tokens[to].capitalize(Kind::Repeat);
    }
}
