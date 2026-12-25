//! 답의 띄어쓰기를 말한 글과 같게 되돌리고, 뜻이 달라지지 않는 띄어쓰기만 도로 넣는다.
//!
//! "일이만 원"과 "일이 만 원", "나물 좀"과 "나 물 좀"은 글자가 같아도 다른 말이다. 틀린 것을 하나씩 막으면 끝이 없으므로 받는 것을 정해 둔다.

/// 띄어 쓴 낱말이 말한 글의 한 낱말과 맞는지 볼 때 한쪽에서 보는 낱말의 수.
const LONGEST: usize = 4;

/// "와"를 띄어 쓸 수 있는 말. "사 와", "가져 와"
const COMES: [&str; 9] = ["사", "가져", "데려", "들러", "챙겨", "찾아", "받아", "빌려", "모셔"];

/// [`COMES`]의 뒤에 오는 말.
const COMING: [&str; 9] = ["오고", "와", "와요", "와서", "와라", "와줘", "올게", "올게요", "오세요"];

/// 앞의 동사를 돕는 말. "넣어 줘", "해 볼게요"
#[rustfmt::skip]
const HELPS: [&str; 46] = [
    "줘", "줘요", "줘서", "줬어", "줬어요", "줄래", "줄래요", "줄게", "줄게요", "주세요", "주실래요", "주시겠어요", "주셔서", "주시면", "주십시오", "드릴게요", "드릴까요", "드려요",
    "봐", "봐요", "봐줘", "봤어", "봤어요", "볼게", "볼게요", "볼까", "볼까요", "보세요", "보자",
    "둬", "둘게", "둘게요", "두세요", "두자", "놔", "놔줘", "놨어", "놓을게", "놓을게요", "놓으세요",
    "버려", "버렸어", "버렸어요", "있어", "있어요", "있을게",
];

/// [`HELPS`]의 앞에 오는 한 글자 동사. "내놔"와 "내 놔"는 다른 말이다.
const DEEDS: [&str; 10] = ["해", "와", "사", "써", "꺼", "켜", "봐", "빼", "떼", "가"];

/// 앞의 동사가 꾸미는 말. "할 때", "먹을 거야"
#[rustfmt::skip]
const THINGS: [&str; 16] = [
    "때", "때는", "때가", "때도", "때마다", "때까지", "거", "거야", "거예요", "거지", "거죠", "거면", "거니까", "것", "것도", "것은",
];

/// "ㄹ"로 끝나 뒤의 말을 꾸미는 한 글자 동사. "물"이나 "실"은 이름이다.
const WILL: [&str; 9] = ["할", "될", "갈", "올", "볼", "줄", "쓸", "살", "탈"];

const ONES: [&str; 12] = ["한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "한두", "두세"];

/// 다른 낱말의 끝과 겹치지 않는 단위. "한일", "세대", "한번"은 다른 말이다.
const UNITS: [&str; 12] = ["개", "명", "잔", "병", "시간", "마리", "그릇", "시", "장", "권", "개월", "봉지"];

/// 뜻을 바꾸지 않고 띄어 쓸 수 있는 두 말.
#[rustfmt::skip]
const PAIRS: [(&str, &[&str]); 8] = [
    // "안치기만"과 "안방", "못생겼어"는 다른 말이므로 뒤가 온전한 동사일 때만 띄운다.
    ("안", &["돼", "돼요", "됩니다", "되면", "되는", "된", "된다", "된다는", "됐어", "해", "해요", "해도", "했어", "할래", "할게", "할게요", "와", "와요", "왔어", "갔어"]),
    ("못", &["가", "가요", "갔어", "와", "와요", "왔어", "해", "해요", "했어", "하겠어", "하겠어요"]),
    ("장", &["보는", "보러", "보고"]),
    ("온", &["지"]),
    ("이번", &["주", "주에", "주말", "주말에", "달", "달에"]),
    ("다음", &["주", "주에", "달", "달에"]),
    ("집", &["앞", "앞에", "앞에서", "앞으로", "근처", "근처에"]),
    ("것", &["같아", "같아요", "같은데", "같네", "같네요"]),
];

/// 띄어 쓸 낱말의 글자와, 그 안에서 띄어 쓰는 자리.
pub type Cuts = Vec<(String, Vec<usize>)>;

/// `answer`의 띄어쓰기를 `said`와 같게 되돌린 글과, 도로 띄어 써도 되는 낱말들.
pub fn unspace(said: &str, answer: &str) -> (String, Cuts) {
    let said: Vec<(String, bool)> = said.split_whitespace().map(|word| (letters(word), is_bare(word))).collect();
    let mut cuts = Cuts::new();
    let lines: Vec<String> = answer
        .split('\n')
        .map(|line| {
            let words: Vec<&str> = line.split(' ').collect();
            let mut out = Vec::new();
            let mut at = 0;
            while at < words.len() {
                let (word, used) = as_said(&said, &words[at..], &mut cuts).unwrap_or((words[at].to_owned(), 1));
                out.push(word);
                at += used;
            }
            out.join(" ")
        })
        .collect();
    (lines.join("\n"), cuts)
}

/// `text`에서 [`unspace`]가 붙인 낱말 가운데 띄어 써도 되는 것을 도로 띄어 쓴 글.
pub fn respace(text: &str, cuts: &Cuts) -> String {
    let split = |word: &str| {
        let (_, at) = cuts.iter().find(|(whole, _)| *whole == letters(word))?;
        Some(cut(word, at))
    };
    let line = |line: &str| {
        line.split(' ').map(|word| split(word).unwrap_or_else(|| word.to_owned())).collect::<Vec<_>>().join(" ")
    };
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// `word`를 글자와 숫자의 수가 `at`인 자리마다 띄어 쓴 글.
fn cut(word: &str, at: &[usize]) -> String {
    let mut out = String::new();
    let mut count = 0;
    for letter in word.chars() {
        if letter.is_alphanumeric() {
            if count > 0 && at.contains(&count) {
                // "$2,400"의 부호는 뒤의 수에 붙는다.
                let end = out.trim_end_matches(['$', '₩', '€', '"', '(', '\'']).len();
                out.insert(end, ' ');
            }
            count += 1;
        }
        out.push(letter);
    }
    out
}

/// `words`의 앞쪽이 말한 글과 글자는 같고 띄어쓰기만 다르면, 말한 대로 적은 글과 쓴 낱말의 수.
fn as_said(said: &[(String, bool)], words: &[&str], cuts: &mut Cuts) -> Option<(String, usize)> {
    let mut joined = String::new();
    let parts: Vec<String> = words.iter().take(LONGEST).map(|word| letters(word)).collect();
    // 여러 낱말로 나눈 것부터 본다. "나"는 다른 곳에서도 말했을 수 있다.
    let mut found = None;
    for used in 1..=parts.len() {
        if parts[used - 1].is_empty() || used > 1 && !is_bare(words[used - 2]) {
            break;
        }
        joined.push_str(&parts[used - 1]);
        let same = said.windows(used).any(|run| run.iter().zip(&parts).all(|((word, _), part)| word == part));
        if same {
            continue;
        }
        // "계란도 사 와"의 "계란도"는 이미 같으므로 "사 와"만 맞춘다.
        if let Some(run) = spelled(said, &joined).filter(|run| run[0] != parts[0] && run.last() != parts.get(used - 1))
        {
            found = Some((used, run));
            if used > 1 {
                break;
            }
        }
    }
    let (used, run) = found?;
    let whole: String = parts[..used].concat();
    // "5,500원"의 쉼표는 그대로 둔다.
    let raw = words[..used].concat();
    // 뒤에 따로 말한 낱말. "갈아줄수 있어"
    let after = words.get(used).map(|word| letters(word));
    if run.len() == 1 {
        let mut count = 0;
        let at = |part: &String| {
            count += part.chars().count();
            count
        };
        let ends: Vec<usize> = parts[..used - 1].iter().map(at).collect();
        // 한 자리라도 받지 않는 것이면 모두 되돌린다. "만두세개"를 "만 두세 개"로 띄운 답에서 "만두세 개"가 되지 않게 한다.
        let known = (1..used).all(|at| may_part(&parts[..used], at, after.as_deref()));
        if known && !cuts.iter().any(|(word, _)| *word == whole) {
            cuts.push((whole.clone(), ends));
        }
        return Some((raw, used));
    }
    // 띄어 말한 것을 붙인 답도 뜻이 달라질 수 있다. "이 만 원"과 "이만 원"
    if used == 1 && (is_number(&run) || run.windows(2).all(|two| may_join(&two[0], &two[1]))) {
        return None;
    }
    let mut count = 0;
    let ends: Vec<usize> = run[..run.len() - 1]
        .iter()
        .map(|word| {
            count += word.chars().count();
            count
        })
        .collect();
    Some((cut(&raw, &ends), used))
}

/// 이어서 읽으면 `whole`이 되는 말한 글의 낱말들.
fn spelled(said: &[(String, bool)], whole: &str) -> Option<Vec<String>> {
    (0..said.len()).find_map(|from| {
        let mut rest = whole;
        let mut run = Vec::new();
        for (word, bare) in said[from..].iter().take(LONGEST) {
            rest = rest.strip_prefix(word.as_str()).filter(|_| !word.is_empty())?;
            run.push(word.clone());
            if rest.is_empty() {
                return Some(run);
            }
            // "사과. 두 개"처럼 부호가 사이에 있으면 이어진 말이 아니다.
            if !bare {
                return None;
            }
        }
        None
    })
}

/// 붙여 적은 낱말을 나눈 `parts`에서 `at`번째의 앞을 띄어 써도 뜻이 같은지 여부. `following`은 그 뒤에 따로 말한 낱말이다.
fn may_part(parts: &[String], at: usize, following: Option<&str>) -> bool {
    let (left, right) = (parts[at - 1].as_str(), parts[at].as_str());
    let after = parts.get(at + 1).map(String::as_str).or(following);
    let last = left.chars().last();
    let size = left.chars().count();
    let vowel = last.filter(|c| is_syllable(*c)).map(|c| (c as u32 - '가' as u32) % 588);
    // "넣어", "해", "가져"처럼 뒤에 돕는 말이 오는 모양
    let linked = vowel.is_some_and(|rest| rest % 28 == 0 && [0, 1, 4, 6, 9, 10, 14].contains(&(rest / 28)));
    let modifies = last.and_then(final_of) == Some(8) && (size > 1 || WILL.contains(&left));
    let unit = |word: &str| {
        UNITS.iter().any(|unit| {
            word.strip_prefix(unit).is_some_and(|rest| ["", "만", "에", "로", "요", "쯤", "정도"].contains(&rest))
        })
    };
    // "몇시예요", "몇명이나"
    let asked = |word: &str| {
        const ENDS: [&str; 12] =
            ["", "에", "이나", "이야", "이에요", "예요", "에요", "야", "까지", "부터", "쯤", "으로"];
        let more = ["번", "분", "층", "호", "살", "년", "인분"];
        UNITS.iter().chain(&more).any(|unit| word.strip_prefix(unit).is_some_and(|rest| ENDS.contains(&rest)))
    };
    // "두부두모"처럼 이름과 수와 단위를 모두 붙여 적은 것. 이름이 앞에 있으면 단위인 것이 분명하다.
    let measure = |word: &str| {
        const MORE: [&str; 13] = ["모", "단", "판", "통", "팩", "캔", "컵", "포기", "송이", "박스", "상자", "봉", "근"];
        const ENDS: [&str; 7] = ["", "만", "이랑", "랑", "하고", "이요", "요"];
        UNITS.iter().chain(&MORE).any(|unit| word.strip_prefix(unit).is_some_and(|rest| ENDS.contains(&rest)))
    };
    let named = |at: usize| {
        at > 0
            && parts[at - 1].chars().count() > 1
            && ONES.contains(&parts[at].as_str())
            && parts.get(at + 1).is_some_and(|unit| measure(unit))
    };
    let counted = named(at) || named(at - 1);
    COMES.contains(&left) && COMING.contains(&right)
        || linked && (size > 1 || DEEDS.contains(&left)) && HELPS.contains(&right)
        || modifies && THINGS.contains(&right)
        || modifies && right == "수" && after.is_some_and(|next| next.starts_with(['있', '없']))
        || left == "수" && right.starts_with(['있', '없'])
        || ONES.contains(&left) && unit(right)
        || left == "몇" && asked(right)
        || ["천", "만", "백"].iter().any(|scale| left.ends_with(scale))
            && ["원", "원만", "원에", "원이야", "원이에요"].contains(&right)
        || right == "좀" && size > 1
        || counted
        || right.strip_prefix('씨').is_some_and(|rest| ["", "가", "는", "한테", "랑", "도"].contains(&rest))
            && size > 1
            && !["아저", "아가", "마음"].contains(&left)
        // "잘못했어"의 "못"은 낱말의 처음이 아니다.
        || at == 1 && PAIRS.iter().any(|(first, seconds)| *first == left && seconds.contains(&right))
}

/// 한 자씩 띄어 적힌 한 수인지 여부. "이 십 명", "백 육 십"
///
/// "이 백 명", "이 천 원", "이 만 원"의 "이"는 가리키는 말일 수 있고, "삼 사 일"은 어림수다.
fn is_number(run: &[String]) -> bool {
    const ENDS: [&str; 10] = ["에서", "에", "까지", "부터", "정도", "쯤", "으로", "은", "이", "이야"];
    let mut run = run.to_vec();
    // "백 육 십에서"
    if let Some(last) = run.last_mut()
        && let Some(bare) = ENDS.iter().find_map(|end| last.strip_suffix(end)).filter(|bare| bare.chars().count() == 1)
    {
        *last = bare.to_owned();
    }
    let digit = |word: &str| "일이삼사오육칠팔구".contains(word);
    let scale = |word: &str| ["십", "백", "천"].contains(&word);
    let points = run[0] == "이" && ["백", "천"].contains(&run[1].as_str());
    !points
        && run.iter().all(|word| word.chars().count() == 1 && (digit(word) || scale(word)))
        && run.iter().any(|word| scale(word))
        && !run.windows(2).any(|two| digit(&two[0]) && digit(&two[1]))
}

/// 띄어 말한 `left`와 `right`가 본디 한 낱말인지 여부. "맛 있게", "그 때"
///
/// "확인할 게 있어"와 "확인할게"는 다른 말이므로 "게"는 붙이지 않는다.
fn may_join(left: &str, right: &str) -> bool {
    // "하다"가 붙어 한 낱말이 되는 말
    #[rustfmt::skip]
    const NAMES: [&str; 14] = [
        "생각", "전화", "예약", "주문", "확인", "연락", "준비", "부탁", "청소", "출발", "시작", "결제", "취소", "정리",
    ];
    NAMES.contains(&left) && right.starts_with(['하', '해', '했', '할', '합'])
        || ["입니다", "입니까", "이에요", "예요"].contains(&right)
        || ["맛", "멋", "재미"].contains(&left) && right.starts_with(['있', '없'])
        || ["그", "이"].contains(&left) && right.starts_with('때')
}

fn letters(word: &str) -> String {
    word.chars().filter(|letter| letter.is_alphanumeric()).collect()
}

/// 뒤에 부호가 붙지 않은 낱말인지 여부.
fn is_bare(word: &str) -> bool {
    word.ends_with(char::is_alphanumeric)
}

fn is_syllable(letter: char) -> bool {
    ('가'..='힣').contains(&letter)
}

fn final_of(letter: char) -> Option<u32> {
    is_syllable(letter).then(|| (letter as u32 - '가' as u32) % 28)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_spacing_is_put_back() {
        for (said, answer, text) in [
            // 뜻이 달라지는 띄어쓰기
            ("내가 잘못했어.", "내가 잘 못했어.", "내가 잘못했어."),
            ("나물 좀 사와.", "나 물 좀 사 와.", "나물 좀 사 와."),
            ("오만 원이야.", "오 만 원이야.", "오만 원이야."),
            (
                "일이만 원 차이면 그냥 좋은 거사.",
                "일이 만 원 차이면 그냥 좋은 거 사.",
                "일이만 원 차이면 그냥 좋은 거사.",
            ),
            ("나도 갈래. 나물 좀 줘.", "나도 갈래. 나 물 좀 줘.", "나도 갈래. 나물 좀 줘."),
            ("너도 나와.", "너도 나 와.", "너도 나와."),
            ("의사와 상담해.", "의사 와 상담해.", "의사와 상담해."),
            ("실수 있어.", "실 수 있어.", "실수 있어."),
            ("철거 언제 해?", "철 거 언제 해?", "철거 언제 해?"),
            ("이 만 원 줘.", "이만 원 줘.", "이 만 원 줘."),
            ("밥 안 치웠어.", "밥 안치웠어.", "밥 안 치웠어."),
            ("5,500원이고 38.4도까지 올라.", "5,500 원이고 38.4 도까지 올라.", "5,500원이고 38.4도까지 올라."),
            ("오늘 할 일이 많아.", "오늘할 일이 많아.", "오늘 할 일이 많아."),
            ("확인할 게 있어.", "확인할게 있어.", "확인할 게 있어."),
            ("It costs $2,400.", "It costs$2,400.", "It costs $2,400."),
            // 맞는 띄어쓰기
            ("양파도 넣어줘.", "양파도 넣어 줘.", "양파도 넣어 줘."),
            ("내가 할수있어.", "내가 할 수 있어.", "내가 할 수 있어."),
            ("갈때 전화해줘", "갈 때 전화해 줘.", "갈 때 전화해 줘."),
            ("사과 두개만 사와", "사과 두 개만 사 와.", "사과 두 개만 사 와."),
            ("지금 몇시예요?", "지금 몇 시예요?", "지금 몇 시예요?"),
            ("전구 갈아줄수 있어?", "전구 갈아줄 수 있어?", "전구 갈아줄 수 있어?"),
            ("그건 품절 입니다.", "그건 품절입니다.", "그건 품절입니다."),
            ("그렇게 생각 하지 마.", "그렇게 생각하지 마.", "그렇게 생각하지 마."),
            ("이 십 명 와.", "이십 명 와.", "이십 명 와."),
            ("백 육 십 원.", "백육십 원.", "백육십 원."),
            ("키는 백 육 십에서 멈췄어.", "키는 백육십에서 멈췄어.", "키는 백육십에서 멈췄어."),
            ("삼 사 일 걸려.", "삼사 일 걸려.", "삼 사 일 걸려."),
            ("이 백 명이 다 우리 손님이야.", "이백 명이 다 우리 손님이야.", "이 백 명이 다 우리 손님이야."),
            ("이 백 육 십 명이야.", "이백육십 명이야.", "이 백 육 십 명이야."),
            ("이 천 원짜리 줘.", "이천 원짜리 줘.", "이 천 원짜리 줘."),
            ("두부두모랑 우유한통 사와.", "두부 두 모랑 우유 한 통 사 와.", "두부 두 모랑 우유 한 통 사 와."),
            ("나는 못가.", "나는 못 가.", "나는 못 가."),
            ("그건 안되는 거야.", "그건 안 되는 거야.", "그건 안 되는 거야."),
            ("민지씨한테 물어봐.", "민지 씨한테 물어봐.", "민지 씨한테 물어봐."),
            ("장보러 가자.", "장 보러 가자.", "장 보러 가자."),
            // "못"과 "안"이 낱말의 일부인 말과, 띄우면 다른 말이 되는 수
            ("파일을 잘못했어.", "파일을 잘 못 했어.", "파일을 잘못했어."),
            ("걔 못생겼어.", "걔 못 생겼어.", "걔 못생겼어."),
            ("안방 치워.", "안 방 치워.", "안방 치워."),
            ("천장 봐.", "천 장 봐.", "천장 봐."),
            ("두부 사.", "두 부 사.", "두부 사."),
            ("삼일 운동.", "삼 일 운동.", "삼일 운동."),
            ("만두세개 줘.", "만 두세 개 줘.", "만두세개 줘."),
            ("아저씨 와.", "아저 씨 와.", "아저씨 와."),
            ("맛 있게 먹어.", "맛있게 먹어.", "맛있게 먹어."),
            ("그건 안돼.", "그건 안 돼.", "그건 안 돼."),
        ] {
            let (plain, cuts) = unspace(said, answer);
            assert_eq!(respace(&plain, &cuts), text, "{said}");
        }
    }
}
