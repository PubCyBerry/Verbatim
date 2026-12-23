//! 말의 표. 형태소 분석기 없이 어절의 끝에 붙은 조사와 어미를 구분한다.

/// 앞말의 받침과 상관없이 붙는 조사.
#[rustfmt::skip]
const JOSA: [&str; 47] = [
    "에서부터", "에게서", "한테서", "에서는", "에서도", "으로는", "으로도", "까지는", "까지도", "까지만", "부터는",
    "에게는", "한테는", "께서는", "이랑은", "에서", "에게", "한테", "께서", "으로", "이랑", "하고", "부터", "까지",
    "마다", "보다", "처럼", "만큼", "밖에", "에는", "에도", "에만", "로는", "로도", "이나", "이라도", "조차", "마저",
    "라도", "에", "의", "로", "도", "만", "랑", "나",
    "께",
];

/// 앞말에 받침이 있을 때 붙는 조사와 없을 때 붙는 조사.
const PAIRED: [(&str, &str); 4] = [("은", "는"), ("이", "가"), ("을", "를"), ("과", "와")];

/// 수나 때 뒤에 붙어 문장을 맺거나 잇는 말. 받침이 있으면 앞에 "이"가 붙는다.
#[rustfmt::skip]
const COPULAS: [&str; 30] = [
    "에요", "예요", "입니다", "입니까", "요", "고", "고요", "야", "다", "인데", "인데요", "라고", "라고요", "라서", "니까",
    "면", "죠", "지", "지만", "인가요", "일까요", "인", "라는", "며", "네", "네요", "구나", "랍니다", "래", "래요",
];

/// 이렇게 시작하는 말도 수나 때 뒤에 붙는다. "세 시였는데", "삼만 원이었거든요"
const COPULA_STARTS: [&str; 6] = ["었", "였", "거든", "잖아", "인지", "인가"];

/// 수 뒤에 붙어 정도를 나타내는 말.
const ABOUT: [&str; 8] = ["쯤", "정도", "씩", "짜리", "경", "이상", "이하", "반"];

/// 문장이나 절을 맺는 어미. 명사의 끝과 겹치기도 하므로, 절이 끝났을 수 있는지를 볼 때만 쓴다.
#[rustfmt::skip]
const CLAUSE_ENDS: [&str; 26] = [
    "데", "고", "서", "면", "까", "만", "요", "다", "죠", "지", "네", "자", "려", "든", "대", "래", "어", "아", "해",
    "게", "며", "라", "니", "냐", "음", "함",
];

/// 언어를 모를 때 영어라고 볼 수 있는 낱말. 다른 언어와 겹치는 짧은 낱말은 넣지 않는다.
#[rustfmt::skip]
const ENGLISH_ONLY: [&str; 71] = [
    "the", "and", "you", "it's", "i'm", "what's", "what", "that", "this", "think", "should", "would", "could", "with",
    "have", "let's", "don't", "we're", "they", "there", "about", "because", "tomorrow", "today", "please", "thanks",
    "hello", "my", "we", "is", "are", "of", "it", "how", "when", "where", "your", "going", "need", "want", "at", "by",
    "call", "look", "was", "were", "can", "not", "but", "for", "from", "she", "her", "does", "did", "go", "get", "been",
    "has", "had", "our", "who", "why", "which", "i", "i'll", "i've", "yes", "okay", "send", "meet",
];

/// 마침표를 찍어 줄이는 말.
const SHORTENED: [&str; 10] = ["mr", "mrs", "ms", "dr", "vs", "e.g", "i.e", "st", "jr", "prof"];

/// 문장 사이를 잇는 말.
#[rustfmt::skip]
pub const CONNECTIVES: [&str; 12] = [
    "그리고", "근데", "그런데", "그래서", "그러면", "그럼", "그러니까", "그니까", "하지만", "그래도", "만약에",
    "왜냐하면",
];

/// 혼자서는 뜻을 다 전하지 못하는 영어 낱말. 이런 낱말로 끝난 말은 하다 만 것이다.
#[rustfmt::skip]
pub const UNFINISHED: [&str; 46] = [
    "the", "a", "an", "to", "of", "in", "on", "at", "for", "with", "from", "by", "my", "your", "our", "their", "his",
    "is", "are", "was", "were", "will", "should", "would", "can", "could", "might", "must", "i", "we", "he", "she",
    "they", "you", "and", "or", "but", "because", "if", "i'm", "we're", "you're", "they're", "it's", "that's", "i'll",
];

pub fn is_hangul(c: char) -> bool {
    ('가'..='힣').contains(&c)
}

pub fn has_hangul(text: &str) -> bool {
    text.chars().any(is_hangul)
}

pub fn is_english_only(key: &str) -> bool {
    ENGLISH_ONLY.contains(&key)
}

pub fn is_short(key: &str) -> bool {
    SHORTENED.contains(&key)
}

/// 마지막 글자의 종성 번호. 받침이 없으면 0, 한글이 아니면 `None`.
fn last_final(word: &str) -> Option<u32> {
    word.chars().last().filter(|&c| is_hangul(c)).map(|c| (c as u32 - 0xac00) % 28)
}

/// 어절을 명사와 조사로 나눈다. 조사가 없으면 뒤가 빈 문자열이다.
pub fn split_josa(word: &str) -> (&str, &str) {
    const RIEUL: u32 = 8;
    let longest = JOSA.iter().filter(|josa| word.len() > josa.len() && word.ends_with(**josa)).max_by_key(|j| j.len());
    if let Some(josa) = longest {
        let (stem, josa) = word.split_at(word.len() - josa.len());
        // "로"는 받침이 없거나 ㄹ인 말 뒤에만 붙는다.
        if josa != "로" || last_final(stem).is_none_or(|last| last == 0 || last == RIEUL) {
            return (stem, josa);
        }
    }
    for (closed, open) in PAIRED {
        for (josa, wants_final) in [(closed, true), (open, false)] {
            if let Some(stem) = word.strip_suffix(josa).filter(|stem| !stem.is_empty())
                && last_final(stem).is_none_or(|last| (last > 0) == wants_final)
            {
                return (stem, &word[stem.len()..]);
            }
        }
    }
    (word, "")
}

/// 받침에 따라 모양만 다른 조사를 하나로 맞춘다.
pub fn same_josa(josa: &str) -> &str {
    PAIRED.iter().find(|(closed, _)| *closed == josa).map_or(if josa == "으로" { "로" } else { josa }, |(_, open)| open)
}

/// 명사 뒤에 붙는 조사인지 여부.
pub fn is_josa(rest: &str) -> bool {
    JOSA.contains(&rest) || PAIRED.iter().any(|(closed, open)| [*closed, *open].contains(&rest))
}

/// 조사이거나, 조사 둘이 겹친 말인지 여부. "에게도", "와의"
pub fn is_josas(rest: &str) -> bool {
    let splits = rest.char_indices().skip(1).map(|(at, _)| rest.split_at(at));
    is_josa(rest) || splits.into_iter().any(|(first, second)| is_josa(first) && is_josa(second))
}

/// 앞말의 받침에 따라 모양이 바뀌는, [`PAIRED`]가 아닌 말의 시작. 받침이 있을 때와 없을 때의 순서다.
#[rustfmt::skip]
const LINKED: [(&str, &str); 18] = [
    ("이에요", "예요"), ("이니까", "니까"), ("이거든", "거든"), ("이구나", "구나"), ("이랑", "랑"), ("이나", "나"),
    ("이라", "라"), ("이었", "였"), ("이야", "야"), ("이고", "고"), ("이며", "며"), ("이다", "다"), ("이지", "지"),
    ("이네", "네"), ("이면", "면"), ("이죠", "죠"), ("이잖", "잖"), ("이래", "래"),
];

/// 마지막 글자의 종성 번호. 숫자와 약어는 읽는 소리로 안다. 알 수 없으면 `None`.
fn sounded_final(word: &str) -> Option<u32> {
    // 영, 일, 이, 삼, 사, 오, 육, 칠, 팔, 구
    const DIGITS: [u32; 10] = [21, 8, 0, 16, 0, 0, 1, 8, 8, 0];
    let last = word.chars().last()?;
    if let Some(digit) = last.to_digit(10) {
        return Some(DIGITS[digit as usize]);
    }
    if word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        // 엘, 엠, 엔, 알
        return Some(match last {
            'L' | 'R' => 8,
            'M' => 16,
            'N' => 4,
            _ => 0,
        });
    }
    last_final(word)
}

/// `word` 뒤에 `tail`을 붙일 때의 모양. "금요일" 뒤의 "를"은 "을"이 된다. 받침을 알 수 없거나 모양이 바뀌지 않는 말이면 `None`.
pub fn fit_josa(word: &str, tail: &str) -> Option<String> {
    const RIEUL: u32 = 8;
    let last = sounded_final(word)?;
    let start = |(closed, open): (&str, &str), wants: bool| {
        let rest = tail.strip_prefix(closed).or_else(|| tail.strip_prefix(open))?;
        Some((format!("{}{rest}", if wants { closed } else { open }), rest))
    };
    // "이나", "이랑"의 "이"는 짝이 있는 조사가 아니다. 뒤에 조사가 겹치는 것은 "과의", "와는"뿐이다.
    let paired = PAIRED.iter().filter_map(|&pair| start(pair, last > 0).map(|(tail, rest)| (pair.0, tail, rest)));
    let whole = |closed: &str, rest: &str| rest.is_empty() || closed == "과" && is_josa(rest);
    let paired = paired.into_iter().find(|(closed, _, rest)| whole(closed, rest)).map(|(_, tail, rest)| (tail, rest));
    let linked = || LINKED.iter().find_map(|&pair| start(pair, last > 0));
    paired.or_else(|| start(("으로", "로"), last > 0 && last != RIEUL)).or_else(linked).map(|(tail, _)| tail)
}

/// 명사 `word`의 바로 뒤에 `rest`가 이어 쓰일 수 있는지 여부. 비어 있어도 된다. 받침에 맞지 않으면 다른 낱말의 일부다.
///
/// `measured`는 `word`가 수나 때인지 여부다. "정도", "이상" 같은 말은 그 뒤에만 붙는다.
pub fn attaches(word: &str, rest: &str, measured: bool) -> bool {
    let shaped = fit_josa(word, rest).is_none_or(|fitted| fitted == rest) || rest.starts_with('이') && is_copula(rest);
    let about = if measured { is_value_tail(rest) } else { rest.strip_prefix('쯤').is_some_and(is_noun_tail) };
    // "수진아"
    let calls = rest == "아" && last_final(word).is_some_and(|last| last > 0);
    calls || shaped && (is_noun_tail(rest) || is_josas(rest) || about)
}

/// 문장을 맺거나 잇는 말인지 여부.
fn is_copula(rest: &str) -> bool {
    // "원래"의 "래"처럼 다른 낱말이 되는 것은 "이"가 있을 때만 본다.
    let (rest, linked) = rest.strip_prefix('이').map_or((rest, false), |rest| (rest, true));
    let whole = COPULAS.contains(&rest) && (linked || !matches!(rest, "래" | "래요" | "인" | "며"));
    whole || COPULA_STARTS.iter().any(|start| rest.starts_with(start) && (linked || *start != "었"))
}

/// 명사의 뒤에 붙을 수 있는 말인지 여부. 비어 있어도 된다.
fn is_noun_tail(rest: &str) -> bool {
    // "열 시까지래"
    let ended = |josa: &str| rest.strip_prefix(josa).is_some_and(|rest| is_copula(rest) || rest == "래");
    rest.is_empty() || is_josa(rest) || is_copula(rest) || ["까지", "부터", "에"].into_iter().any(ended)
}

/// 수나 때, 장소의 뒤에 붙을 수 있는 말인지 여부. 비어 있어도 된다.
pub fn is_value_tail(rest: &str) -> bool {
    is_noun_tail(rest) || ABOUT.iter().any(|about| rest.strip_prefix(about).is_some_and(is_noun_tail))
}

/// 절이나 문장이 여기에서 끝났을 수 있는지 여부.
pub fn may_end_clause(key: &str) -> bool {
    let josa = split_josa(key).1;
    // "만", "나"는 "하지만", "하나"처럼 어미나 명사의 끝일 수 있다.
    let is_noun = !josa.is_empty() && !["만", "라도", "하고", "나", "로"].contains(&josa);
    !is_noun && has_hangul(key) && CLAUSE_ENDS.iter().any(|end| key.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_must_fit_the_noun() {
        assert_eq!(split_josa("회의가"), ("회의", "가"));
        assert_eq!(split_josa("판교에서"), ("판교", "에서"));
        assert_eq!(split_josa("지하철로"), ("지하철", "로"));
        // 받침 뒤에는 "는"이 오지 않으므로 관형사형 어미다.
        assert_eq!(split_josa("먹는"), ("먹는", ""));
        assert_eq!(split_josa("좋은"), ("좋", "은"));
    }

    #[test]
    fn a_clause_may_end_only_with_an_ending() {
        assert!(["했는데", "가고", "좋아요", "합니다", "하지만"].iter().all(|word| may_end_clause(word)));
        assert!(["우리가", "내일", "판교에서", "회의를"].iter().all(|word| !may_end_clause(word)));
    }
}
