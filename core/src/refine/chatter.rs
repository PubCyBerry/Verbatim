//! 여러 명이 말한 기록에서 뜻이 있는 말로도 쓰는 군말을 뺀다. "그", "이제", "뭐", "좀", "그러니까", "아"
//!
//! 혼자 받아쓸 때는 드물고 말한 대로 적는 편이 나으므로 여기까지 빼지 않는다. 기록에서는 말맛보다 읽기 쉬운 것이 먼저이므로 사람, 물건, 수,
//! 시각, 부정, 물음의 뜻이 바뀌지 않으면 뺀다. "그 사람"의 "그", "왜 이제 말해"의 "이제", "좀 줄었습니다"의 "좀"은 남긴다.

use super::{
    doc::{Doc, Token},
    filler::remove,
    fragment::is_noun,
    value::{is_sino, small_number},
    words::{CONNECTIVES, attaches, is_hangul, may_end_clause, split_josa},
};
use crate::keys::lexicon;

/// "그"가 가리킬 수 없는 말. 조사가 붙은 것까지 적는다. "나라도", "제도"는 다른 말이므로 한 글자 말은 나누어 보지 않는다.
#[rustfmt::skip]
const SELF: [&str; 29] = [
    "제", "제가", "저", "저는", "저도", "저한테", "내", "내가", "나", "나는", "나도", "나한테", "너", "너는", "네가", "이", "이게", "이건",
    "이걸", "그게", "그건", "그걸", "저게", "이런", "그런", "저런", "이렇게", "그렇게", "저렇게",
];

/// 조사를 떼고 견주는, 가리키는 말.
const POINTERS: [&str; 8] = ["우리", "저희", "이거", "그거", "저거", "여기", "거기", "저기"];

/// 명사를 꾸미지 않는 부사와 때를 나타내는 말. "그 사실", "그 바로 옆", "그 진짜 이유"의 뒤의 말은 넣지 않는다.
#[rustfmt::skip]
const ADVERBS: [&str; 41] = [
    "갑자기", "지금", "오늘", "내일", "어제", "아까", "일단", "우선", "먼저", "그냥", "조금", "좀", "아직", "이미", "벌써", "많이", "너무",
    "되게", "아마", "혹시", "다시", "계속", "자꾸", "항상", "약간", "거의", "같이", "따로", "빨리", "또", "잘", "안", "못", "대충", "아무튼",
    "하여튼", "어쨌든", "예를", "보통은", "원래", "요즘",
];

/// "그"와 짝을 이루는 말. 자리, 때, 방향, 사람을 나타내는 말이 여기에 든다. "그 전에 승인을 받아야 합니다"의 "그"를 빼면 뜻이 달라지므로
/// 사이에 쉬었어도 남긴다.
#[rustfmt::skip]
const BOUND: [&str; 60] = [
    "전", "뒤", "후", "다음", "때", "때문", "정도", "이후", "이전", "이상", "이하", "외", "안", "밖",
    "앞", "위", "아래", "옆", "중", "가운데", "사이", "동안", "당시", "무렵", "순간", "시간", "시절", "시기",
    "시점", "기간", "날", "다음날", "해", "달", "주", "자리", "쪽", "편", "방향", "대신", "반대", "대로",
    "만큼", "덕분", "결과", "이유", "경우", "점", "부분", "말", "말씀", "사람", "사람들", "분", "분들", "와중", "탓", "즉시", "대가", "방법",
];

/// 말을 찾느라 쉰 것으로 보는 시간.
const PAUSE_MS: i64 = 250;

/// 이 말 앞의 말은 군말이다.
const CHATTER: [&str; 8] = ["그", "어", "음", "아", "뭐", "이제", "그러니까", "그니까"];

/// `before`는 구간마다 바로 앞에서 누구든 한 말이다.
pub fn run(doc: &mut Doc, before: &[String]) {
    doc.sweep(|doc, at| {
        if is_chatter(doc, at, before) {
            remove(doc, at, at + 1);
            return at;
        }
        at + 1
    });
}

fn is_chatter(doc: &Doc, at: usize, before: &[String]) -> bool {
    let token = &doc.tokens[at];
    if token.quoted || token.ends() || !token.head.is_empty() {
        return false;
    }
    // 이 문장에서 뒤에 오는 말.
    let rest = &doc.tokens[at + 1..doc.sentence_end(at)];
    let Some(next) = rest.first().filter(|next| !next.quoted) else { return false };
    let previous = at.checked_sub(1).map(|i| &doc.tokens[i]).filter(|t| !t.ends());
    match token.key.as_str() {
        "그" => {
            // 가리키는 "그"는 뒤의 명사와 떨어지지 않는다.
            let apart = token.silence_ms >= PAUSE_MS && !is_bound(&next.key);
            let named = (apart || is_unknown_name(next))
                && !rest.iter().skip(1).take(8).any(|t| decides(&t.key))
                && !is_known_here(doc, at, next, before)
                && !is_contrasted(rest);
            !compares(previous) && (named || is_talk(next) || cannot_be_pointed(rest))
        }
        // "택배는 회사로 아 나 내일 쉬는구나"의 "아"는 생각을 바꾼 표시다. 잇는 말의 뒤에서만 군말로 본다.
        "아" => previous.is_some_and(|t| t.among(&CONNECTIVES)) && next.among(&SELF),
        "이제" => is_empty_now(doc, at, rest),
        "뭐" => is_example(doc, at, rest),
        "좀" => is_empty_bit(doc, at, rest),
        // "형편이 그러니까"는 형편이 그렇다는 말이고, "제가 그러니까 애들이 따라 하죠"는 제가 그렇게 하니까라는 말이다.
        "그러니까" | "그니까" | "긍까" => previous.is_some_and(|t| {
            let (stem, josa) = split_josa(&t.key);
            let subject = t.among(&SELF) || POINTERS.contains(&stem);
            t.among(&CONNECTIVES)
                || matches!(josa, "은" | "는" | "을" | "를" | "에서" | "에" | "의" | "로" | "으로")
                    && !subject
                    && !may_end_clause(&t.key)
        }),
        _ => false,
    }
}

/// "나와 그"의 "그"는 사람이다.
fn compares(previous: Option<&Token>) -> bool {
    previous.is_some_and(|t| matches!(split_josa(&t.key).1, "와" | "과" | "랑" | "이랑"))
}

/// "그"와 짝을 이루는 말에 조사나 "이다"가 붙은 것인지 여부. "그 정도면", "그 때문이에요"
fn is_bound(key: &str) -> bool {
    // "그 방법밖에"
    key.ends_with("밖에")
        || BOUND.iter().any(|word| key.strip_prefix(word).is_some_and(|rest| attaches(word, rest, false)))
}

/// 이 문장, 바로 앞의 두 문장, 바로 앞에서 다른 사람이 한 말에서 이미 나온 명사인지 여부. 그러면 "그"는 그것을 가리킨다.
fn is_known_here(doc: &Doc, at: usize, next: &Token, before: &[String]) -> bool {
    let start = (0..3).fold(at + 1, |start, _| doc.sentence_start(start.saturating_sub(1)));
    let noun = split_josa(&next.key).0;
    let heard = before.get(doc.tokens[at].piece()).map_or("", String::as_str);
    let mut heard = heard.split_whitespace().map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()));
    doc.tokens[start..at].iter().any(|t| split_josa(&t.key).0 == noun)
        || heard.any(|word| split_josa(word).0.to_lowercase() == noun)
}

/// 다른 것과 견준 말인지 여부. "그 팀이 아니라 저 팀이요", "그 색 말고요", "그 API는 폐기하고 새 API를 써요"
fn is_contrasted(rest: &[Token]) -> bool {
    let noun = |token: &Token| split_josa(&token.key).0.to_owned();
    if rest[1..].iter().any(|t| noun(t) == noun(&rest[0])) {
        return true;
    }
    rest.iter().skip(1).take(2).any(|t| ["아니", "아닌", "말고"].iter().any(|start| t.key.starts_with(start)))
}

fn is_talk(token: &Token) -> bool {
    token.among(&CHATTER)
}

fn is_way(token: &Token) -> bool {
    token.among(&["이렇게", "그렇게", "저렇게", "이런", "그런", "저런"])
}

/// `rest`의 첫 말을 "그"로 가리킬 수 없는지 여부.
fn cannot_be_pointed(rest: &[Token]) -> bool {
    let next = &rest[0];
    if next.among(&SELF) || POINTERS.contains(&split_josa(&next.key).0) {
        return true;
    }
    if next.among(&ADVERBS) {
        // "그 어제 받은 파일", "그 약간 매운 국물"은 뒤의 명사를 가리킨다.
        return !rest[1..].iter().take(3).any(|t| describes(&t.key));
    }
    acts(&next.key)
}

/// 뒤의 명사를 꾸미는 용언으로 볼 수 있는지 여부. 조사 "은", "는"과 구별하지 못하면 그렇다고 본다.
fn describes(key: &str) -> bool {
    let last = key.chars().last().filter(|&c| is_hangul(c)).map(|c| (c as u32 - '가' as u32) % 28);
    #[rustfmt::skip]
    const ENDS: [&str; 14] = [
        "신", "한", "된", "던", "하는", "있는", "없는", "되는", "가는", "오는", "나온", "들어온", "만든", "받은",
    ];
    ENDS.iter().any(|end| key.len() > end.len() && key.ends_with(end)) || !is_noun(key) && matches!(last, Some(4 | 8))
}

/// 명사에 붙을 수 없는 어미로 끝난 용언인지 여부. "그 사람인데", "그 친구니까"의 어미는 명사에도 붙는다.
fn acts(key: &str) -> bool {
    #[rustfmt::skip]
    const ENDINGS: [&str; 20] = [
        "는데", "는데요", "해서", "하면", "하면서", "하니까", "합니다", "됩니다", "습니다", "려고", "다가", "어서", "아서", "해요", "어요", "아요", "해야",
        "해도", "돼서", "되면",
    ];
    let past = || key.chars().any(|c| is_hangul(c) && (c as u32 - '가' as u32) % 28 == 20);
    let linked = || ["이었", "였", "이겠"].iter().any(|part| key.contains(part));
    !is_noun(key) && (ENDINGS.iter().any(|end| key.ends_with(end)) || past() && may_end_clause(key)) && !linked()
}

/// 앱의 낱말 목록에 없는 이름이나 영문인지 여부. "그 API를", "그 모델명이". 흔한 명사 앞의 "그"는 어느 것인지 가리킨다.
fn is_unknown_name(token: &Token) -> bool {
    /// 목록에 없지만 "그"와 함께 쓰는 말.
    #[rustfmt::skip]
    const POINTED: [&str; 19] = [
        "때문", "만큼", "이후", "이전", "이상", "이하", "무렵", "당시", "자체", "나름", "제도", "나라", "누구", "무엇", "어떤", "어느", "다음", "전날", "이튿날",
    ];
    let key = token.key.as_str();
    if key.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return true;
    }
    let (stem, josa) = split_josa(key);
    stem.chars().nth(1).is_some()
        && stem.chars().all(is_hangul)
        && !josa.is_empty()
        // "그 여자분이", "그 팀장이"는 누구인지 가리킨다.
        && !stem.ends_with(['분', '님', '씨', '장', '자', '들', '생'])
        && !describes(key)
        && !lexicon::contains(stem)
        && !lexicon::contains(key)
        && small_number(stem).is_none()
        && !POINTED.iter().any(|start| key.starts_with(start))
}

/// 부정하거나 그만두라는 말인지 여부.
fn denies(key: &str) -> bool {
    ["안", "못", "그만"].contains(&key)
        || ["않", "없", "못", "그만", "말고", "마세", "아니", "아닙", "아닌"].iter().any(|start| key.starts_with(start))
}

/// 무엇을 두고 한 말인지가 중요한 말인지 여부. "그 약은 드시면 안 돼요", "그 의견에 반대합니다"
fn decides(key: &str) -> bool {
    #[rustfmt::skip]
    const STARTS: [&str; 11] = ["말", "마", "계약", "찬성", "반대", "동의", "승인", "거절", "합의", "취소", "금지"];
    denies(key) || STARTS.iter().any(|start| key.starts_with(start))
}

/// "이제"가 군말인지 여부. 회의에서 하는 "이제"는 거의 뜻이 없으므로 뜻이 있는 것만 남긴다.
fn is_empty_now(doc: &Doc, at: usize, rest: &[Token]) -> bool {
    const ASKED: [&str; 5] = ["왜", "언제", "뭘", "누가", "어디"];
    const BEFORE: [&str; 9] =
        ["전에는", "전엔", "예전에는", "예전엔", "옛날에는", "옛날엔", "처음에는", "처음엔", "원래는"];
    let before = &doc.tokens[doc.sentence_start(at)..at];
    let asked = before.last().is_some_and(|t| t.among(&ASKED));
    // "전에는 어려웠는데 이제 쉬워요"는 두 때를 견준 말이다.
    let compared = before.iter().any(|t| t.among(&BEFORE));
    // "이제 와서", "이제 막"
    let bound = rest[0].among(&["와서", "와", "막", "곧", "갓", "겨우"]);
    // "이제 약을 안 먹어요"는 전에는 먹었다는 말이다.
    let stopped = rest.iter().take(6).any(|t| t.is("더") || denies(&t.key));
    // "이제 시작합시다"는 지금부터 하자는 말이다.
    let urged = rest.iter().take(8).any(|t| urges(&t.key));
    // "이제 제가 맡을게요"는 지금부터 맡겠다는 말이다.
    let subject = rest[0].among(&["제가", "내가", "저희가", "우리가"]);
    let promised = subject && rest.iter().take(8).any(|t| t.key.ends_with("게요") || t.key.ends_with("게"));
    // 말을 꺼내며 한 "이제"는 "지금부터"나 "드디어"일 수 있다. 쉬었으면 할 말을 찾은 것이다.
    let opens = doc.tokens[at].opens_piece() && doc.tokens[at].silence_ms < PAUSE_MS;
    !asked && !compared && !bound && !stopped && !urged && !promised && !opens
}

/// 함께 하자거나 해 달라는 말인지 여부.
fn urges(key: &str) -> bool {
    #[rustfmt::skip]
    const ENDS: [&str; 19] = [
        "바랍니다", "시다", "시죠", "하죠", "가죠", "보죠", "세요", "십시오", "줘", "줘요", "해라", "까요", "할까", "갈까", "볼까", "자", "겠어요", "겠습니까", "래요",
    ];
    !is_noun(key) && ENDS.iter().any(|end| key.ends_with(end))
}

/// "좀"이 부탁이나 정도를 나타내지 않는 군말인지 여부. "좀 자료를 모아서", "좀 이렇게"
fn is_empty_bit(doc: &Doc, at: usize, rest: &[Token]) -> bool {
    #[rustfmt::skip]
    const ASKS: [&str; 13] = [
        "주세요", "주시", "주실", "주십", "줘", "줄래", "달라", "부탁", "세요", "십시오", "바랍", "합시다", "하자",
    ];
    // "좀 이렇게 좀"의 뒤의 것은 남긴다. "좀 더 좀 더"의 "좀"은 정도를 나타낸다.
    let again = rest.iter().take(3).position(|t| t.is("좀"));
    if again.is_some_and(|len| {
        len > 0 && !rest[..len].iter().any(|t| t.among(&["더", "덜"]) || may_end_clause(&t.key) && !is_way(t))
    }) {
        return true;
    }
    let requested = || {
        rest.iter().any(|t| ASKS.iter().any(|ask| t.key.contains(ask))) || doc.tokens[doc.sentence_end(at) - 1].asks()
    };
    let next = &rest[0];
    let (stem, josa) = split_josa(&next.key);
    let object = stem.chars().nth(1).is_some()
        && matches!(josa, "을" | "를" | "에" | "에서" | "으로" | "로" | "의")
        && !next.is("새로");
    // "좀 많이", "좀 너무"는 정도를 나타낸다.
    let manner = is_way(next)
        || next.among(&[
            "그", "이제", "그냥", "일단", "우선", "먼저", "다시", "같이", "따로", "계속", "자꾸", "아마", "혹시", "뭐",
            "지금", "오늘", "내일",
        ])
        || POINTERS.contains(&stem);
    // "시간이 좀, 내일은 어때요"는 하다 만 서술어다.
    (object || manner) && !doc.tokens[at].paused && !requested()
}

/// "뭐"가 물음이 아니라 말을 이으며 한 말인지 여부. "뭐 이런 식으로", "뭐 열 개쯤", "뭐 자료나"
fn is_example(doc: &Doc, at: usize, rest: &[Token]) -> bool {
    let next = &rest[0];
    let last = &doc.tokens[doc.sentence_end(at) - 1];
    let wonders =
        ["까", "까요", "래", "래요", "니", "냐", "나요", "는데", "지"].iter().any(|end| last.key.ends_with(end));
    if last.tail.contains(['?', '!']) {
        return false;
    }
    if is_way(next) {
        // "뭐 이런 게 다 있어", "뭐 이렇게 비싸"는 놀란 말이다.
        return rest.len() > 2 && !rest.iter().any(|t| t.is("다"));
    }
    let (stem, josa) = split_josa(&next.key);
    // "뭐 때문에", "뭐 하나 물어볼게요"의 "뭐"는 뜻이 있다.
    if ["때문", "대신", "하나", "땜"].iter().any(|start| next.key.starts_with(start)) {
        return false;
    }
    let counts = next.key.starts_with(|c: char| c.is_ascii_digit())
        || small_number(&next.key).is_some()
        || next.key.chars().nth(1).is_some() && next.key.chars().all(|c| is_sino(c) || "십백천만억".contains(c))
        || next.among(&["한", "두", "세", "네", "두세", "서너", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "스무"]);
    let about = || rest.iter().take(4).any(|t| t.key.ends_with("쯤") || t.key.starts_with("정도"));
    let named = || {
        let known = stem.chars().nth(1).is_some()
            && (lexicon::contains(stem) && !may_end_clause(&next.key) || is_unknown_name(next));
        known && josa != "하고"
    };
    // "뭐 좀 먹었나 봐"의 "뭐"는 무엇인가 먹었다는 말이다.
    let aside = next.among(&ADVERBS) && !next.is("좀")
        || next.among(&["사실", "아니면", "그러니까", "그", "이제", "어차피", "솔직히"])
        || POINTERS.contains(&stem);
    counts && (about() || !wonders) || aside && !wonders || named() && !wonders
}

#[cfg(test)]
mod tests {
    use crate::{
        refine::{Piece, Rules, refine, refine_talk},
        speaker::Word,
    };

    fn talk(text: &str) -> String {
        let pieces = [Piece { text, words: &[], language: Some("ko") }];
        refine_talk(&pieces, &[], Rules::ALL).remove(0).text
    }

    #[test]
    fn a_word_that_means_nothing_there_is_removed() {
        for (said, wanted) in [
            ("그 우리가 어제 정한 걸로 하죠.", "우리가 어제 정한 걸로 하죠."),
            ("화면이 그 이렇게 넘어가야 돼요.", "화면이 이렇게 넘어가야 돼요."),
            ("근데 그 갑자기 연락이 왔어요.", "근데 갑자기 연락이 왔어요."),
            ("제가 그 이제 그 자료를 봤는데요.", "제가 그 자료를 봤는데요."),
            ("표를 이제 만들어서 드릴게요.", "표를 만들어서 드릴게요."),
            ("이제 저희가 이제 발표를 이제 시작하겠습니다.", "이제 저희가 발표를 시작하겠습니다."),
            ("작업은 이제 다 끝났습니다.", "작업은 다 끝났습니다."),
            ("공사가 이제 끝났어요.", "공사가 끝났어요."),
            ("그 API를 새로 만들었어요.", "API를 새로 만들었어요."),
            ("그 모델명이 바뀌었어요.", "모델명이 바뀌었어요."),
            ("좀 자료를 모아서 정리했어요.", "자료를 모아서 정리했어요."),
            ("뭐 자료도 있고 시간도 있어요.", "자료도 있고 시간도 있어요."),
            ("비용은 뭐 삼십만 원 들어요.", "비용은 30만 원 들어요."),
            ("근데 그러니까 순서가 달라요.", "근데 순서가 달라요."),
            ("거기에 뭐 이런 식으로 적으면 됩니다.", "거기에 이런 식으로 적으면 됩니다."),
            ("의자가 뭐 열 개쯤 필요해요.", "의자가 10개쯤 필요해요."),
            ("좀 이렇게 좀 옮겨 주세요.", "이렇게 좀 옮겨 주세요."),
            ("자료를 그러니까 어제 보냈어요.", "자료를 어제 보냈어요."),
            ("그래서 아 이게 안 되더라고요.", "그래서 이게 안 되더라고요."),
            ("집에 그 집에 가서 볼게요.", "집에 그 집에 가서 볼게요."),
        ] {
            assert_eq!(talk(said), wanted);
        }
    }

    #[test]
    fn a_word_that_may_mean_something_is_kept() {
        for said in [
            "그 사람이 말했어요.",
            "그 부분은 다음에 봐요.",
            "그 다음 주제로 넘어갈게요.",
            "그 여자분이 팀장님이에요.",
            "그 보고서 다 읽었어요.",
            "그 어제 받은 파일 어디 있어요?",
            "그 약간 매운 국물이 좋아요.",
            "그 제도는 없어졌어요.",
            "그 나라도 가 봤어요.",
            "그 어떤 것도 바꾸지 마세요.",
            "그 친구니까 믿죠.",
            "그 사람이었어요.",
            "그 어제 말씀하신 견적서는 다 됐습니다.",
            "그걸 왜 이제 말해?",
            "이제는 괜찮아요.",
            "거기는 이제 식당이 아니에요.",
            "자료를 이제 보내 주시겠어요?",
            "저희도 이제 출발할까요?",
            "이제 이틀 남았어요.",
            "이제 시작합시다.",
            "이제 다음 안건으로 넘어가죠.",
            "이제 자료를 보내 주세요.",
            "이제 가자.",
            "이제 와서 바꿀 수는 없어요.",
            "저는 이제 술은 안 마셔요.",
            "이제 구버전은 지원 안 합니다.",
            "대체 휴무는 그 다음주에 쓸게요.",
            "그 팀장님이 오셨어요.",
            "아이가 뭐 좀 먹었나 봐요.",
            "전에는 어려웠는데 이제 쉬워요.",
            "그 업체는 빼기로 했어요.",
            "그 자료 다시 보내 드릴게요.",
            "그 말이 맞아요.",
            "그 때문에 늦었어요.",
            "매출이 좀 줄었습니다.",
            "좀 어려운 문제예요.",
            "좀 시간이 걸려요.",
            "자료를 좀 저한테 보내 주세요.",
            "뭐 때문에 늦었어요?",
            "뭐 필요한 거 있어?",
            "뭐라고 했는지 모르겠어요.",
            "그게 뭐예요?",
            "형편이 그러니까 싼 걸로 골라 줘.",
            "제가 그러니까 애들이 따라 하죠.",
            "그 API는 폐기하고 새 API를 써요.",
            "정리는 끝났어요. 이제 제가 맡을게요.",
            "택배는 회사로, 아 나 내일 쉬는구나, 집으로 보내 주세요.",
            "뭐 할 거예요?",
            "점심 뭐 먹을까요?",
            "뭐 이런 게 다 있어.",
            "뭐 이렇게 비싸?",
            "좀 도와주세요.",
            "좀 더 좀 더 올려 주세요.",
            "아 맞다, 그거 샀어요.",
            "그러니까 제 말이 맞죠.",
            "비가 오니까 그러니까 우산을 챙기세요.",
        ] {
            assert_eq!(talk(said), said);
        }
    }

    #[test]
    fn a_pause_after_it_means_it_points_at_nothing() {
        let spoken = |said: &str, gap: i64| {
            let mut at = 0;
            let words = said.split(' ').map(|text| {
                let word = Word { text: text.to_owned(), start_ms: at, end_ms: at + 200 };
                at += 200 + if text == "그" { gap } else { 50 };
                word
            });
            let words: Vec<Word> = words.collect();
            refine_talk(&[Piece { text: said, words: &words, language: Some("ko") }], &[], Rules::ALL).remove(0).text
        };
        assert_eq!(spoken("그 회사가 연락했어요.", 100), "그 회사가 연락했어요.");
        assert_eq!(spoken("그 회사가 연락했어요.", 300), "회사가 연락했어요.");
        for said in [
            "그 전에 먼저 승인을 받아야 합니다.",
            "그 뒤에 다시 얘기해요.",
            "그 정도면 충분해요.",
            "그 때문에 늦었어요.",
            "그 사람이 말했어요.",
            "그 말이 맞아요.",
            "그 사람들은 갔어요.",
            "그 안에 다 있어요.",
            "그 와중에 전화가 왔어요.",
            "그 가격에는 못 팔아요.",
            "그 날짜에는 안 돼요.",
            "그 약은 드시면 안 돼요.",
            "그 데이터는 지우면 안 돼요.",
            "그 조건이면 계약하겠습니다.",
            "그 의견에 반대합니다.",
            "그 계약서에 서명하지 마세요.",
            "그 탓에 늦었어요.",
            "그 방법밖에 없어요.",
            "그 밖에 필요한 건 없어요.",
            "그 당시에는 몰랐어요.",
            "그 반대로 하면 돼요.",
            "그 시간에는 자리에 없어요.",
            "그 팀이 아니라 저 팀이요.",
            "어제 회사에서 연락이 왔어요. 그 회사가 다시 연락한대요.",
        ] {
            assert_eq!(spoken(said, 700), said);
        }
    }

    #[test]
    fn dictation_by_one_person_keeps_them() {
        for said in
            ["그 우리가 어제 정한 걸로 하죠.", "표를 이제 만들어서 드릴게요.", "거기에 뭐 이런 식으로 적으면 됩니다."]
        {
            assert_eq!(refine(said, &[], None, Rules::ALL).text, said);
        }
    }
}
