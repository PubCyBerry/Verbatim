//! 언어 모델에 물을 만한 글인지 정한다. 고칠 단서가 없으면 묻지 않고 바로 확정하므로 시간과 전력을 아끼고, 맞는 글을 망칠 일도 없다.
//!
//! 뺄 말과 묻는 말은 확인([`check`](super::check))이 쓰는 것을 그대로 부른다. 목록을 따로 두면 물어도 버려지거나, 받아들일 고침을 묻지 않게
//! 된다. 애매하면 묻는다.

use super::{
    is_long,
    marks::is_question,
    parts::{Part, parts},
    prompt::language,
    spare::Spare,
    split,
};
use crate::{
    refine::words::{is_hangul, may_end_clause, split_josa},
    rewrite::{check::sentences, facts::Value},
};

/// 규칙이 다듬은 글 `text`에 언어 모델이 고칠 만한 것이 있는지 여부. `code`는 전사한 언어의 코드이고, 모르면 `None`이다.
pub fn worth(text: &str, code: Option<&str>) -> bool {
    if is_long(text) || language(text, code).is_none() {
        return false;
    }
    let text = split(text);
    let parts = parts(&text);
    let spare = Spare::new(&text, &parts);
    let spares = (0..parts.len()).any(|from| (from + 1..=parts.len()).any(|to| spare.explains(&parts, from, to)));
    spares
        || sentences(&text).any(|sentence| !sentence.ends_with('?') && is_question(sentence))
        || runs_on(&parts)
        || breaks_off(&parts)
        || (0..parts.len()).any(|at| is_misspaced(&parts, at))
}

/// 문장이 끝난 것 같은데 부호 없이 이어지는지 여부. "문은 열려 있습니다 그냥 들어오세요"
fn runs_on(parts: &[Part]) -> bool {
    #[rustfmt::skip]
    const ENDS: [&str; 32] = [
        "니다", "어요", "아요", "해요", "에요", "예요", "세요", "네요", "군요", "래요", "대요", "게요", "까요", "나요", "가요", "고요", "는데요", "죠", "었어", "았어",
        "했어", "겠어", "였어", "있어", "없어", "거야", "이야", "잖아", "거든", "할게", "갈게", "니까요",
    ];
    // "I", "it's"가 낱말 여럿의 뒤에서 이어 주는 말 없이 다시 나오면 새 문장이다.
    const SUBJECTS: [&str; 10] = ["i", "im", "ill", "we", "its", "he", "she", "they", "lets", "please"];
    const JOINS: [&str; 22] = [
        "and", "but", "so", "that", "if", "when", "because", "what", "where", "how", "as", "than", "think", "or",
        "before", "after", "while", "until", "since", "which", "who", "why",
    ];
    parts.windows(2).enumerate().any(|(at, pair)| {
        let (part, next) = (&pair[0], &pair[1]);
        let key = part.key.as_str();
        if part.paused {
            return false;
        }
        // "간다고"의 "다고"가 아니라 "간다"로 끝난 말
        let plain = key.ends_with('다') && key.chars().count() > 1 && part.josa().is_empty() && may_end_clause(key);
        let english = SUBJECTS.contains(&next.key.as_str()) && at > 1 && !JOINS.contains(&key) && key.is_ascii();
        ENDS.iter().any(|end| key.ends_with(end)) || plain || english
        }) || lists(parts)
        // 전사 모델은 영어 문장의 끝에 부호를 적는다. 없으면 문장을 나누지 못한 것일 수 있다.
        || parts.len() > 5 && parts.last().is_some_and(|part| part.key.is_ascii() && !part.ends)
}

/// 쉼표 없이 늘어놓은 낱말이 있는지 여부. "필요한 것은 풀 가위 색종이입니다"
fn lists(parts: &[Part]) -> bool {
    let bare = |part: &Part| {
        let (stem, josa) = split_josa(&part.key);
        part.value.is_none()
            && josa.is_empty()
            && stem.chars().all(is_hangul)
            && !may_end_clause(&part.key)
            && !part.key.ends_with(['은', '는', '한', '운', '던', '히', '게', '을', '를', '의', '인'])
    };
    parts.windows(3).any(|three| {
        three[..2].iter().all(|part| bare(part) && !part.paused) && {
            let last = &three[2].key;
            let named = ["입니다", "이에요", "예요", "이야", "사", "요"].iter().any(|end| last.ends_with(end));
            named || bare(&three[2]) || !three[2].josa().is_empty() && !three[2].paused
        }
    })
}

/// 문장을 맺지 않는 말 뒤에 마침표가 있는지 여부. "저는 내일. 서울에 가요."
fn breaks_off(parts: &[Part]) -> bool {
    parts.iter().enumerate().any(|(at, part)| {
        if !part.ends || part.asks {
            return false;
        }
        if !part.key.chars().any(is_hangul) {
            return at + 1 < parts.len() && is_open(part);
        }
        let open = !part.josa().is_empty() && !may_end_clause(&part.key) || matches!(part.value, Some(Value::Day(_)));
        let joins = ["고", "서", "면", "는데", "지만", "려고", "니까", "며"].iter().any(|end| part.key.ends_with(end));
        // "남아 있는.", "제일 좋은."
        let describes = part.key.chars().count() > 1 && part.key.ends_with(['는', '던', '은', '운', '한']);
        open || describes || joins && at + 1 < parts.len() || is_open(part)
    })
}

/// 글이 문장을 맺지 않고 끊겼는지 여부. "저는 다음 주부터."처럼 조사나 이어 주는 말끝으로 끝난 글이다.
///
/// 참이면 이어 말할 때 앞의 마침표를 넣지 않는다. [`worth`]와 달리 애매하면 거짓이다. "오늘은 냉면. 내일은 우동."의 마침표를 빼면
/// 틀린 글이 된다.
pub fn hangs(text: &str) -> bool {
    let text = split(text.trim_end());
    let parts = parts(&text);
    let marked = text.trim_end().ends_with(['?', '!', '…', '"', '”', ')']);
    !marked && parts.last().is_some_and(is_open)
}

/// 뒤에 말이 이어져야 하는 낱말인지 여부. 조사나 말끝처럼 보이는 명사가 많으므로 분명한 것만 고른다.
fn is_open(part: &Part) -> bool {
    const HANGING: [&str; 20] = [
        "on", "at", "in", "to", "for", "from", "with", "of", "by", "the", "a", "an", "and", "but", "or", "because",
        "if", "my", "your", "is",
    ];
    let key = part.key.as_str();
    if key.is_ascii() {
        return HANGING.contains(&key);
    }
    if key.contains(|c: char| ('ぁ'..='ヿ').contains(&c)) {
        return key.chars().count() > 1 && key.ends_with(['は', 'を', 'に', 'へ']);
    }
    // 이름 뒤에서 다른 말로 읽히지 않는 조사
    const CLEAR: [&str; 15] =
        ["은", "는", "을", "를", "에", "에서", "에게", "한테", "부터", "까지", "으로", "이랑", "처럼", "보다", "께"];
    // "휴가", "도로", "사과"처럼 명사의 끝일 수 있는 조사. 앞이 두 글자는 되어야 한다.
    const SHORT: [&str; 6] = ["이", "가", "로", "와", "과", "랑"];
    #[rustfmt::skip]
    const NOUNS: [&str; 46] = [
        "어린이", "고양이", "호랑이", "원숭이", "떡볶이", "음악가", "소설가", "사업가", "전문가", "건축가", "작곡가", "평론가", "고속도로", "바나나와", "사고", "경고",
        "보고", "광고", "창고", "재고", "참고", "냉장고", "독서", "부서", "순서", "보고서", "계약서", "견적서", "신청서", "이력서", "안내서", "도서", "문서", "비서",
        "냉면", "라면", "짜장면", "쫄면", "비빔면", "화면", "장면", "정면", "측면", "표면", "최고", "중고",
    ];
    const PRONOUNS: [&str; 8] = ["제가", "내가", "네가", "누가", "저랑", "나랑", "너랑", "나와"];
    #[rustfmt::skip]
    const JOINS: [&str; 16] = [
        "는데", "은데", "인데", "지만", "려고", "니까", "으면", "으며", "면서", "거나", "다가", "느라", "아서", "어서", "해서", "하고",
    ];
    if NOUNS.iter().any(|noun| key.ends_with(noun)) {
        return false;
    }
    let (stem, josa) = (part.stem(), part.josa());
    let noun = CLEAR.contains(&josa) && !stem.is_empty() || SHORT.contains(&josa) && stem.chars().count() > 1;
    // "바빴고", "가면". "고"와 "면"만으로는 명사와 구별되지 않아 앞에 지난 일을 나타내는 받침이 있을 때만 본다.
    let past = key
        .strip_suffix('고')
        .and_then(|rest| rest.chars().last())
        .is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 20);
    // "남아 있는"
    let describes = ["있는", "없는", "하는", "되는", "했던", "있던"].iter().any(|end| key.ends_with(end));
    noun || describes
        || PRONOUNS.contains(&key)
        || past
        || JOINS.iter().any(|end| key.strip_suffix(end).is_some_and(|rest| !rest.is_empty()))
}

/// 띄어쓰기가 틀렸을 수 있는 낱말인지 여부.
fn is_misspaced(parts: &[Part], at: usize) -> bool {
    #[rustfmt::skip]
    const JOSA: [&str; 22] = [
        "까지", "부터", "에서", "에게", "한테", "은", "는", "을", "를", "에", "도", "만", "의", "으로", "로", "처럼", "보다", "마다", "밖에", "이나", "이랑", "랑",
    ];
    // 붙여 적은 의존 명사와 부정하는 말
    const GLUED: [&str; 14] = [
        "것같",
        "거같",
        "거에요",
        "거예요",
        "거야",
        "건가",
        "안되",
        "안돼",
        "안했",
        "안해",
        "못했",
        "못가",
        "못해",
        "뿐만",
    ];
    let part = &parts[at];
    let key = part.key.as_str();
    let letters: Vec<char> = key.chars().collect();
    if !letters.iter().copied().any(is_hangul) {
        return false;
    }
    let rieul = |c: char| is_hangul(c) && (c as u32 - 0xac00) % 28 == 8;
    // "먹을수", "갈때", "할거"
    let bound = letters.windows(2).enumerate().any(|(i, pair)| {
        let whole = i + 2 == letters.len() || i + 3 >= letters.len();
        rieul(pair[0])
            && ['수', '때', '거', '것', '뿐', '줄'].contains(&pair[1])
            && whole
            && pair[0] != '물'
            && pair[0] != '술'
    });
    let dated = ["다음주", "이번주", "지난주", "다음달", "이번달"].iter().any(|word| key.starts_with(word));
    let glued = dated
        || GLUED.iter().any(|glued| key.find(glued).is_some_and(|place| place > 0 || key.starts_with(['안', '못'])));
    // "이번 주 까지"
    let split = at > 0 && JOSA.contains(&key) && !parts[at - 1].paused;
    bound || glued || split || part.value.is_none() && letters.len() > 6 && letters.iter().copied().all(is_hangul)
}

#[cfg(test)]
mod tests {
    use super::{super::check, *};

    #[test]
    fn texts_with_nothing_to_fix_are_not_asked() {
        for text in [
            "내일 세 시에 봐요.",
            "회의록은 오늘 저녁까지 정리해서 올리겠습니다.",
            "네, 알겠습니다.",
            "그 사람이 말한 약은 식후에 먹어야 합니다.",
            "커피가 맛있네.",
            "벌써 도착했어?",
            "아주 아주 추웠다.",
            "맛이 아니라 가격이 중요하다.",
            "",
        ] {
            assert!(!worth(text, Some("ko")), "{text}");
        }
        assert!(!worth("The door was locked, but the window was open.", Some("en")));
        assert!(!worth("新しい店は駅の前にあります。", Some("ja")));
        // 재지 않은 언어는 묻지 않는다.
        assert!(!worth("Um, ich komme morgen nicht", Some("de")));
    }

    #[test]
    fn only_a_clearly_unfinished_text_hangs() {
        for text in [
            "저는 다음 주부터.",
            "저는 다음 주부터",
            "냉장고에 남아 있는.",
            "회의 자료는.",
            "택배는 경비실에.",
            "제가.",
            "날씨가.",
            "학교로.",
            "어제는 바빴고.",
            "비가 오면서.",
            "집에 갔는데.",
            "Let's meet on.",
            "私は、",
            "明日は。",
        ] {
            assert!(hangs(text), "{text}");
        }
        for text in [
            "내일 봐요.",
            "내일.",
            "오늘은 냉면.",
            "지금은 회의.",
            "다음 주에 휴가.",
            "살 것은 사과.",
            "여행지는 제주도.",
            "귀여운 고양이.",
            "오늘 할 일은 보고.",
            "언제부터?",
            "저는!",
            "네.",
            "",
            "See you soon.",
            "明日行きます。",
            "이따 전화할게.",
            "계약서.",
        ] {
            assert!(!hangs(text), "{text}");
        }
    }

    #[test]
    fn a_clue_is_enough_to_ask() {
        for text in [
            "예산안은 예산안은 다음 주에 볼게요.",
            "점심은 김밥 아니 우동으로 할게.",
            "주차비는 3천 원 아 죄송합니다 4천 원입니다.",
            "그 뭐냐 충전기 어디 뒀어?",
            "신청은 메일에서 어 하시면 됩니다.",
            "언제 와.",
            "혹시 우산 있어",
            "문은 열려 있습니다 그냥 들어오세요.",
            "살 것은 풀 가위 색종이입니다.",
            "저는 내일. 서울에 가요.",
            "냉장고에 남아 있는. 우유는 버려.",
            "제일 좋은. 자리로 줘.",
            "영화는 6시에 시작해. 아니 7시에 시작해.",
            "생일 선물은. 생일 선물은 책으로 하자.",
            "먹을수 있는 만큼만 담으세요.",
            "이번 주 까지 내 주세요.",
            "다음주에 다시 올게요.",
            "이 색은 너무 진한가.",
        ] {
            assert!(worth(text, Some("ko")), "{text}");
        }
        assert!(worth("is the shop open I need some milk", Some("en")));
        assert!(worth("Let's meet on. Friday after work.", Some("en")));
        assert!(worth("The shop is closed nobody is there", Some("en")));
        assert!(worth("The key is on the desk I left it there.", Some("en")));
        assert!(worth("えーと、明日は雨です。", Some("ja")));
        assert!(worth("会議は何時ですか。", Some("ja")));
    }

    /// 낱말을 빼거나 물음표를 붙여 받아들인 답이면 반드시 물어야 한다. 묻는지와 받아들이는지가 어긋나면 여기서 드러난다.
    #[test]
    fn whatever_the_check_would_accept_is_asked() {
        let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let mut missed = Vec::new();
        for line in include_str!("../../tests/polish.tsv").lines() {
            let cells: Vec<String> = line.split('\t').map(|cell| cell.replace("\\n", "\n")).collect();
            let [wanted, said, tidied] = &cells[..] else { continue };
            let said = crate::refine::refine(said, &[], None, crate::refine::Rules::ALL).text;
            let shorter = letters(tidied).chars().count() < letters(&said).chars().count();
            let asks = tidied.matches(['?', '？']).count() > said.matches(['?', '？']).count();
            let turned = letters(tidied) != letters(&said) && shorter || asks;
            // 목록의 모양은 규칙이 먼저 맞추므로 묻지 않는다.
            if wanted == "받음"
                && turned
                && !tidied.contains('\n')
                && check(&said, tidied).is_ok()
                && !worth(&said, Some("en"))
            {
                missed.push(said);
            }
        }
        assert!(missed.is_empty(), "{missed:#?}");
    }
}
