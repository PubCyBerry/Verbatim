//! 하다 만 낱말. "높 높아서", "가져 가져와서", "해보 해봐야"
//!
//! 뒤의 낱말이 앞의 조각으로 시작하고, 조각이 홀로 쓰는 말이 아닐 때만 하다 만 것으로 본다. "제 제안", "네 네가"처럼 짧은 말은 뒤와
//! 상관없는 낱말일 때가 많고, "삼성 삼성전자"처럼 이름을 늘어놓은 것일 수도 있다. 가리기 어려우면 남긴다.

use super::{
    doc::Token,
    repeat::is_number,
    words::{is_hangul, may_end_clause, split_josa},
};
use crate::keys::lexicon;

/// 받침만 보면 줄기 같지만 홀로 쓰는 한 글자 말.
#[rustfmt::skip]
const WHOLE: [&str; 31] = [
    "밖", "값", "닭", "흙", "삶", "몫", "넋", "칡", "곧", "맏", "낮", "빚", "젖", "밭", "끝", "겉", "솥", "팥", "곁", "앞", "옆", "잎",
    "숲", "짚", "늪", "꽃", "빛", "몇", "낯", "숯", "및",
];

/// 명사의 받침으로도 쓰는 받침(ㄱ, ㅁ, ㅂ, ㅅ)이 있지만 홀로 쓰지 않는 줄기.
#[rustfmt::skip]
const STEMS: [&str; 26] = [
    "먹", "작", "찍", "녹", "썩", "넘", "쉽", "돕", "눕", "덥", "춥", "맵", "굽", "줍", "뽑", "잡", "씹", "좁", "씻", "벗", "낫", "잇",
    "짓", "솟", "뺏", "뵙",
];

/// 받침이 없는 한 글자 줄기 가운데 홀로 쓰지 않는 것.
const OPEN: [&str; 3] = ["하", "되", "보"];

/// 조사를 붙여 되풀이하면 더듬은 것인 한 글자 명사. 한 글자 말은 낱말 목록에 없다. "뒤에 뒤에"는 두 자리 뒤일 수 있어 넣지 않는다.
#[rustfmt::skip]
pub const NOUNS: [&str; 41] = [
    "집", "물", "밥", "말", "돈", "차", "길", "문", "방", "책", "옷", "손", "발", "눈", "입", "몸", "글", "법", "힘", "벽", "땅", "병",
    "술", "약", "표", "앱", "웹", "팀", "층", "창", "탭", "톡", "폰", "키", "값", "밖", "끝", "낮", "밤", "빛", "꽃",
];

/// 되풀이해서 "마다"의 뜻을 나타내거나 사람을 부르는 말. 되풀이하거나 조사를 붙여 달리 쓰는 말. "하나 하나를", "다음 다음에", "친구 친구가"
#[rustfmt::skip]
pub const APART: [&str; 79] = [
    "하나", "하루", "매일", "조금", "다음", "진짜", "정말", "실제", "절대", "누구", "어디", "언제", "무엇", "얼마", "순간", "구석",
    "가지", "마디", "걸음", "때때", "사람", "친구", "엄마", "아빠", "언니", "오빠", "누나", "동생", "아들", "남편", "아내", "아버지",
    "어머니", "할머니", "할아버지", "선생님", "여보", "아가", "골목", "서로", "동네", "마을", "거리", "고비", "당신",
    "최고", "대박", "바보", "완전", "사랑", "감사", "축하", "고생", "조심", "두근", "반짝", "살금", "깜짝", "차근", "또박", "소곤", "중얼", "꾸벅", "방긋", "흔들",
    "콩닥", "번쩍", "출렁", "구구단", "말랑", "푹신", "쫄깃", "바삭", "촉촉", "보들", "이모", "고모", "삼촌", "여러분",
];

/// 뒤에 오는 명사를 꾸미는 말. "우리 회사 회사가"의 앞의 "회사"는 되풀이한 것이 아닐 수 있다.
const OWNERS: [&str; 10] = ["이", "그", "저", "우리", "저희", "제", "내", "네", "이런", "그런"];

/// 한글 글자의 초성, 중성, 종성의 번호.
fn jamo(c: char) -> Option<(u32, u32, u32)> {
    let index = is_hangul(c).then(|| c as u32 - '가' as u32)?;
    Some((index / 588, index / 28 % 21, index % 28))
}

/// `first`가 `second`를 말하다 만 것인지 여부. `before`는 `first`의 앞말이다.
pub fn starts(before: Option<&Token>, first: &Token, second: &Token) -> bool {
    let (cut, whole) = (first.key.as_str(), second.key.as_str());
    if first.quoted || second.quoted || first.ends() || !cut.chars().chain(whole.chars()).all(is_hangul) {
        return false;
    }
    let Some(last) = cut.chars().last().and_then(jamo) else { return false };
    let single = cut.chars().nth(1).is_none();
    let known = lexicon::contains(cut);
    if points_again(cut, whole) || links_again(cut, whole) {
        return true;
    }
    if single {
        return is_bare_stem(cut, last.2) && goes_on(cut, whole)
            || OPEN.contains(&cut) && goes_on(cut, whole) && is_verb(whole) && !is_noun(whole)
            || HEADS.contains(&cut)
                && !before.is_some_and(needs_noun)
                && whole.starts_with(cut)
                && is_noun_form(whole);
    }
    if known {
        return false;
    }
    let plural = cut.strip_suffix('들').is_some_and(lexicon::contains);
    // "알려 알려드렸는데", "해보 해봐야", "만들 만들어서". ㅕ, ㅘ, ㅙ, ㅝ는 줄기와 어미가 줄어든 소리다.
    let stem = last.2 == 0 && matches!(last.1, 6 | 9 | 10 | 14) || cut.ends_with(['하', '되', '보', '들']);
    let closed = may_end_clause(cut) && !cut.ends_with('려') || lexicon::contains(split_josa(cut).0);
    if stem && !plural && !closed && goes_on(cut, whole) && is_verb(whole) && !is_noun(whole) {
        return true;
    }
    // "어렵 어려워서"
    if is_bare_stem(cut, last.2) && goes_on(cut, whole) && is_verb(whole) {
        return true;
    }
    // "만드 만들면", "기다 기다리는"
    let loose = matches!(last, (_, 18, 0)) || cut == "기다";
    if loose && goes_on(cut, whole) && is_verb(whole) && !is_noun(whole) {
        return true;
    }
    // "토요 토요일에". "하지 하지만"의 뒤의 말은 명사가 아니다.
    if cut.ends_with('요') && whole.starts_with(cut) && is_noun(whole) {
        return true;
    }
    // "데이 데이터를"
    !closed && !may_end_clause(cut) && !is_number(cut) && whole.starts_with(cut) && is_noun(whole)
}

/// 명사를 말하고 조사, "하다", "이다"를 붙여 다시 말했는지 여부. "회의 회의를", "회의 회의했는데". `before`는 `first`의 앞말이다.
pub fn is_said_again(before: Option<&Token>, first: &Token, second: &Token) -> bool {
    let noun = first.key.as_str();
    let Some(rest) = second.key.strip_prefix(noun) else { return false };
    let single = NOUNS.contains(&noun);
    let known = lexicon::contains(noun);
    let fits = match rest {
        "을" | "를" | "에" | "에서" | "에는" => true,
        "해" => known,
        _ => !single && (is_plain_josa(rest) || makes_predicate(rest)),
    };
    !first.quoted
        && first.tail.is_empty()
        && fits
        && (single || noun.chars().nth(1).is_some() && noun.chars().all(is_hangul) && !may_end_clause(noun))
        && !APART.contains(&noun)
        && !noun.ends_with('님')
        && !(before.is_some_and(may_be_said_of) && (rest == "하고" || !makes_predicate(rest)))
        && !is_number(noun)
        && !before.is_some_and(|t| t.among(&OWNERS))
}

/// 뒤의 명사로 문장을 맺을 수 있는 말인지 여부. "내 전공은 수학 수학은 재미있어요"의 앞의 "수학"은 앞 문장의 끝이다.
fn may_be_said_of(token: &Token) -> bool {
    let (stem, josa) = split_josa(&token.key);
    matches!(josa, "은" | "는" | "이" | "가") && stem != "이따" || token.key.ends_with(['게', '건', '는', '은'])
}

/// 강조하거나 늘어놓는 뜻이 없는 조사인지 여부.
fn is_plain_josa(rest: &str) -> bool {
    #[rustfmt::skip]
    const PLAIN: [&str; 20] = [
        "은", "는", "이", "가", "으로", "로", "와", "과", "의", "하고", "랑", "이랑", "한테", "에게", "까지", "부터", "에서는", "에서도", "으로는", "로는",
    ];
    PLAIN.contains(&rest)
}

/// 명사에 "하다"나 "이다"가 붙은 끝인지 여부. "일본 일본인", "지중 지중해"처럼 다른 낱말이 되는 것은 넣지 않는다.
fn makes_predicate(rest: &str) -> bool {
    #[rustfmt::skip]
    const DOES: [&str; 32] = [
        "하는", "하면", "하고", "하기", "하게", "하지", "하는데", "하니까", "하려", "하자", "하다", "하도", "하던", "하시", "하셨", "합니", "할", "한다", "한데", "했",
        "해서", "해요", "해야", "해도", "해줘", "해주", "해봐", "해가지", "하세", "하겠", "하거", "하실",
    ];
    #[rustfmt::skip]
    const IS: [&str; 19] = [
        "인데", "이고", "이에요", "예요", "입니", "이라서", "라서", "이지", "이니까", "니까", "이면", "이었", "였", "이거든", "거든", "이잖", "잖아", "인가", "인지",
    ];
    DOES.iter().chain(&IS).any(|start| rest.starts_with(start))
}

/// 가리키는 말이나 잇는 말을 하다 만 것인지 여부. "그 그러면", "이 이거를", "뭐 뭐라고"
///
/// "그 그림", "이 이야기"의 앞의 말은 가리키는 말이므로 뒤에 올 말을 정해 둔다. "저 저기 있어요"의 "저"는 나일 수 있어 넣지 않는다.
fn points_again(cut: &str, whole: &str) -> bool {
    #[rustfmt::skip]
    const THAT: [&str; 19] = [
        "그러면", "그럼", "그게", "그건", "그걸", "그리고", "그래서", "그런데", "그러니까", "그러니", "그런", "그렇게", "그렇지", "그래도", "그냥", "그대로", "그만큼",
        "그러다가", "그래가지고",
    ];
    #[rustfmt::skip]
    const THIS: [&str; 6] = ["이게", "이건", "이걸", "이렇게", "이런", "이제"];
    const WHAT: [&str; 7] = ["뭐라고", "뭐라", "뭐야", "뭐냐", "뭐지", "뭐랄까", "뭐냐면"];
    let place = |stems: &[&str]| stems.contains(&split_josa(whole).0);
    match cut {
        "그" => THAT.contains(&whole) || place(&["그거", "그때", "그쪽", "그분", "그날", "그곳"]),
        "이" => THIS.contains(&whole) || place(&["이거", "이때", "이쪽", "이번", "이분", "이곳"]),
        "뭐" => WHAT.contains(&whole),
        _ => false,
    }
}

/// 홀로 쓰는 일이 드문 말의 첫 글자. "분석하는 데 데이터가", "업체 측 측정"의 "데", "측"은 홀로 쓰므로 넣지 않는다. 뒤가 이 글자로 시작하는 아는 명사일 때만 하다 만 것으로 본다. "결 결정했어요"
#[rustfmt::skip]
const HEADS: [&str; 20] = [
    "확", "결", "검", "변", "처", "추", "필", "협", "효", "접", "참", "적", "활", "프", "플", "콘", "컨", "테", "템", "클",
];

/// 뒤에 명사가 와야 하는 말인지 여부. "가입한 적 적금은 없어요"의 "적"은 하다 만 말이 아니다. "소금은"처럼 아는 명사에 조사가 붙었으면
/// 아니다.
fn needs_noun(token: &Token) -> bool {
    let (stem, josa) = split_josa(&token.key);
    let named = !josa.is_empty() && stem.chars().nth(1).is_some() && lexicon::contains(stem);
    let last = token.key.chars().last().and_then(jamo).map_or(0, |jamo| jamo.2);
    !named && token.tail.is_empty() && (matches!(last, 4 | 8) || token.key.ends_with('는'))
}

/// 낱말 목록에 없지만 [`HEADS`]의 뒤에 오는 말.
const HEADED: [&str; 3] = ["적당", "적절", "견적"];

/// 아는 명사로 시작하고 조사, "하다", "이다"로 끝나는 말인지 여부. "참여하는", "적당하게"
fn is_noun_form(word: &str) -> bool {
    word.char_indices().map(|(at, _)| at).chain([word.len()]).skip(2).any(|at| {
        let (noun, rest) = word.split_at(at);
        (lexicon::contains(noun) || HEADED.contains(&noun))
            && (rest.is_empty()
                || is_plain_josa(rest)
                || matches!(rest, "을" | "를" | "에" | "에서" | "해")
                || makes_predicate(rest))
    })
}

/// "있어 있어가지고", "들어 들어가서"처럼 이어 말하려던 용언인지 여부. "알아 알아서 할게"의 앞의 말은 대답이다.
fn links_again(cut: &str, whole: &str) -> bool {
    const ANSWERS: [&str; 6] = ["알아", "좋아", "맞아", "싫어", "먹어", "앉아"];
    #[rustfmt::skip]
    const NEXT: [&str; 21] = [
        "가지", "서", "야", "가서", "가면", "가야", "가는", "가고", "갔", "와서", "오면", "오는", "왔", "보니", "보면", "봤", "놓", "놨", "두고", "뒀", "드렸",
    ];
    let ends = cut.ends_with(['어', '아']) && cut.chars().nth(1).is_some() && !ANSWERS.contains(&cut);
    ends && whole.strip_prefix(cut).is_some_and(|rest| NEXT.iter().any(|next| rest.starts_with(next)))
}

/// "괜찮은", "알맞은"의 줄기인지 여부. 명사에 드문 받침으로 안다.
pub fn is_adjective_stem(stem: &str) -> bool {
    stem.chars().last().and_then(jamo).is_some_and(|last| is_rare(last.2))
}

fn is_rare(last: u32) -> bool {
    matches!(last, 2 | 5 | 6 | 7 | 9..=15 | 18 | 20 | 22 | 23 | 25..=27)
}

/// 어미 없이 끝난 줄기인지 여부. `last`는 받침의 번호다. ㄲ, ㄵ, ㄶ, ㄷ, ㄺ~ㅀ, ㅄ, ㅆ, ㅈ, ㅊ, ㅌ, ㅍ, ㅎ은 명사에 드물다.
fn is_bare_stem(cut: &str, last: u32) -> bool {
    let single = cut.chars().nth(1).is_none();
    if single {
        is_rare(last) && !WHOLE.contains(&cut) || STEMS.contains(&cut)
    } else {
        cut.ends_with(['렵', '깝', '겁', '롭', '럽', '쉽']) || last == 20
    }
}

/// `whole`이 `cut`에서 이어진 말인지 여부. 줄기의 마지막 글자는 어미와 줄어들거나 받침이 붙을 수 있다.
fn goes_on(cut: &str, whole: &str) -> bool {
    let count = cut.chars().count();
    let Some((at, _)) = cut.char_indices().last() else { return false };
    let Some(rest) = whole.strip_prefix(&cut[..at]) else { return false };
    let mut rest = rest.chars();
    let (Some(old), Some(new)) = (cut[at..].chars().next().and_then(jamo), rest.next().and_then(jamo)) else {
        return false;
    };
    let longer = whole.chars().count() > count;
    if old == new {
        return longer;
    }
    // ㅂ이 빠지는 말. "쉽 쉬운"
    if old.2 == 17 && new == (old.0, old.1, 0) {
        return rest.next().is_some_and(|c| matches!(c, '우' | '운' | '울' | '움' | '워' | '웠'));
    }
    // ㅏ → ㅐ("하"), ㅗ → ㅘ, ㅚ → ㅙ
    let shrunk = old.1 == new.1
        || matches!((old.1, new.1), (0, 1) if old.0 == 18)
        || matches!((old.1, new.1), (8, 9) | (11, 10));
    old.0 == new.0 && old.2 == 0 && shrunk && longer
}

/// 용언의 활용한 꼴로 볼 수 있는지 여부.
fn is_verb(word: &str) -> bool {
    let last = word.chars().last().and_then(jamo).map_or(0, |jamo| jamo.2);
    may_end_clause(word) || matches!(last, 4 | 8) || word.ends_with(['는', '야', '도', '기', '줘'])
}

/// 낱말 목록에 있는 명사이거나 거기에 조사가 붙은 말인지 여부.
pub fn is_noun(word: &str) -> bool {
    lexicon::contains(word) && !may_end_clause(word) || {
        let (stem, josa) = split_josa(word);
        !josa.is_empty() && lexicon::contains(stem)
    }
}
