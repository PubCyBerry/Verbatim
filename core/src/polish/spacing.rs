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
const HELPS: [&str; 50] = [
    "달라고", "달래", "달래요", "달라는",
    "줘", "줘요", "줘서", "줬어", "줬어요", "줄래", "줄래요", "줄게", "줄게요", "주세요", "주실래요", "주시겠어요", "주셔서", "주시면", "주십시오", "드릴게요", "드릴까요", "드려요",
    "봐", "봐요", "봐줘", "봤어", "봤어요", "볼게", "볼게요", "볼까", "볼까요", "보세요", "보자",
    "둬", "둘게", "둘게요", "두세요", "두자", "놔", "놔줘", "놨어", "놓을게", "놓을게요", "놓으세요",
    "버려", "버렸어", "버렸어요", "있어", "있어요", "있을게",
];

/// [`HELPS`]의 앞에 오는 한 글자 동사. "내놔"와 "내 놔"는 다른 말이다.
const DEEDS: [&str; 12] = ["놔", "둬", "해", "와", "사", "써", "꺼", "켜", "봐", "빼", "떼", "가"];

/// 앞의 동사가 꾸미는 말. "할 때", "먹을 거야"
#[rustfmt::skip]
const THINGS: [&str; 19] = [
    "때만", "때부터", "것만", "때", "때는", "때가", "때도", "때마다", "때까지", "거", "거야", "거예요", "거지", "거죠", "거면", "거니까", "것", "것도", "것은",
];

/// "ㄹ"로 끝나 뒤의 말을 꾸미는 한 글자 동사. "물"이나 "실"은 이름이다.
const WILL: [&str; 9] = ["할", "될", "갈", "올", "볼", "줄", "쓸", "살", "탈"];

const ONES: [&str; 12] = ["한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "한두", "두세"];

/// 다른 낱말의 끝과 겹치지 않는 단위. "한일", "세대", "한번"은 다른 말이다.
const UNITS: [&str; 12] = ["개", "명", "잔", "병", "시간", "마리", "그릇", "시", "장", "권", "개월", "봉지"];

/// 뜻을 바꾸지 않고 띄어 쓸 수 있는 두 말.
#[rustfmt::skip]
const PAIRS: [(&str, &[&str]); 6] = [
    // "안치기만"과 "안방", "못생겼어"는 다른 말이므로 뒤가 온전한 동사일 때만 띄운다.
    ("안", &["돼", "돼요", "됩니다", "되면", "되는", "된", "된다", "된다는", "됐어", "해", "해요", "해도", "했어", "할래", "할게", "할게요", "와", "와요", "왔어", "갔어"]),
    ("못", &["가", "가요", "갔어", "와", "와요", "왔어", "해", "해요", "했어", "하겠어", "하겠어요"]),
    ("장", &["보는", "보러", "보고"]),
    ("온", &["지"]),
    ("집", &["근처", "근처에"]),
    ("것", &["같아", "같아요", "같은데", "같네", "같네요"]),
];

/// 답대로 띄우거나 붙일 낱말들.
pub type Cuts = Vec<Cut>;

/// 답대로 띄우거나 붙일 낱말 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// 붙여 읽은 글자.
    whole: String,
    /// 띄어 쓰는 자리. 비었으면 띄어 말한 것을 한 낱말로 붙인다.
    at: Vec<usize>,
    /// 바로 뒤에 오는 낱말. "할게. 지금은 할 게 있어서"처럼 같은 낱말이 두 번 나오면 이것으로 가린다.
    next: String,
    /// 뒤에 부호가 붙었는지 여부. "내가 갈게. 있어요"의 "있어요"는 이어진 말이 아니다.
    marked: bool,
}

/// `answer`의 띄어쓰기를 `said`와 같게 되돌린 글과, 답대로 띄우거나 붙여도 되는 낱말들.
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
    let once = |whole: &str| {
        let words: Vec<String> = text.split_whitespace().map(letters).collect();
        (0..words.len()).filter(|&at| spells_out(&words[at..], whole)).count() == 1
    };
    let line = |line: &str| {
        let words: Vec<&str> = line.split(' ').collect();
        let known = |at: usize, size: usize| {
            let whole = letters(&words[at..at + size].concat());
            let next = words.get(at + size).map(|word| letters(word)).unwrap_or_default();
            let marked = !is_bare(words[at + size - 1]);
            let mut same = cuts.iter().filter(|cut| cut.whole == whole);
            // 뒤의 낱말이 확인하면서 달라졌어도, 글에 한 번만 나오는 낱말이면 그것이다.
            same.clone()
                .find(|cut| cut.next == next && cut.marked == marked)
                .or_else(|| same.next().filter(|_| once(&whole)))
        };
        let mut out = Vec::new();
        let mut at = 0;
        while at < words.len() {
            // 붙일 낱말은 사이에 부호가 없어야 한다.
            let joined = (2..=LONGEST.min(words.len() - at)).find(|&size| {
                words[at..at + size - 1].iter().all(|word| is_bare(word))
                    && known(at, size).is_some_and(|cut| cut.at.is_empty())
            });
            let size = joined.unwrap_or(1);
            let word = words[at..at + size].concat();
            out.push(known(at, size).map_or(word.clone(), |cut| part(&word, &cut.at)));
            at += size;
        }
        out.join(" ")
    };
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// `word`를 글자와 숫자의 수가 `at`인 자리마다 띄어 쓴 글.
fn part(word: &str, at: &[usize]) -> String {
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
        if let Some(run) =
            spelled(said, &joined).filter(|(_, run)| run[0] != parts[0] && run.last() != parts.get(used - 1))
        {
            found = Some((used, run));
            break;
        }
    }
    let (used, (before, run)) = found?;
    let whole: String = parts[..used].concat();
    // "5,500원"의 쉼표는 그대로 둔다.
    let raw = words[..used].concat();
    // 뒤에 따로 말한 낱말. "갈아줄수 있어". "내가 갈게. 있어요 거기"처럼 문장이 끝났으면 이어진 말이 아니다.
    let next = words.get(used).map(|word| letters(word)).unwrap_or_default();
    let after = Some(next.clone()).filter(|next| is_bare(words[used - 1]) && !next.is_empty());
    // "이거 줄게. 많아 봐야 두 개야."의 "많아"는 줄 것이 많다는 말이 아니다.
    let at_most = words.get(used + 1).is_some_and(|word| word.starts_with("봐야") || word.starts_with("봤자"));
    let after = after.filter(|next| !(at_most && next == "많아"));
    let marked = !is_bare(words[used - 1]);
    let known = |cuts: &Cuts| cuts.iter().any(|cut| cut.whole == whole && cut.next == next && cut.marked == marked);
    if run.len() == 1 {
        let mut count = 0;
        let at = |part: &String| {
            count += part.chars().count();
            count
        };
        let ends: Vec<usize> = parts[..used - 1].iter().map(at).collect();
        // 한 자리라도 받지 않는 것이면 모두 되돌린다. "만두세개"를 "만 두세 개"로 띄운 답에서 "만두세 개"가 되지 않게 한다.
        let fits = (1..used).all(|at| may_part(&parts[..used], at, after.as_deref()));
        if fits && !known(cuts) {
            cuts.push(Cut { whole, at: ends, next, marked });
        }
        return Some((raw, used));
    }
    // 띄어 말한 것을 붙인 답도 뜻이 달라질 수 있다. "이 만 원"과 "이만 원"
    let before = before.as_deref();
    if used == 1
        && !known(cuts)
        && (is_number(&run) || run.windows(2).all(|two| may_join(&two[0], &two[1], before, &next)))
    {
        cuts.push(Cut { whole, at: Vec::new(), next, marked });
    }
    let mut count = 0;
    let ends: Vec<usize> = run[..run.len() - 1]
        .iter()
        .map(|word| {
            count += word.chars().count();
            count
        })
        .collect();
    Some((part(&raw, &ends), used))
}

/// 이어서 읽으면 `whole`이 되는 말한 글의 낱말들과, 그 바로 앞의 낱말.
fn spelled(said: &[(String, bool)], whole: &str) -> Option<(Option<String>, Vec<String>)> {
    (0..said.len()).find_map(|from| {
        let mut rest = whole;
        let mut run = Vec::new();
        for (word, bare) in said[from..].iter().take(LONGEST) {
            rest = rest.strip_prefix(word.as_str()).filter(|_| !word.is_empty())?;
            run.push(word.clone());
            if rest.is_empty() {
                let before = from.checked_sub(1).map(|at| said[at].0.clone());
                return Some((before, run));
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
    // "넣어", "해", "가져"처럼 뒤에 돕는 말이 오는 모양
    let linked = is_linked(left);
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
        || right == "좀" && size > 1
        || counted
        || right.strip_prefix('씨').is_some_and(|rest| ["", "가", "는", "한테", "랑", "도"].contains(&rest))
            && size > 1
            && !["아저", "아가", "마음"].contains(&left)
        // "잘못했어"의 "못"은 낱말의 처음이 아니다.
        || spells(left, right, after, parts.get(at + 1).is_some())
        || at == 1 && denies(left, right)
        || at == 1 && PAIRS.iter().any(|(first, seconds)| *first == left && seconds.contains(&right))
}

/// 낱말의 모양만으로 띄어 쓰는 것이 맞는 두 말인지 여부. `inside`는 `right`의 뒤도 같은 낱말에서 나눈 것인지 여부다.
fn spells(left: &str, right: &str, after: Option<&str>, inside: bool) -> bool {
    #[rustfmt::skip]
    const JOSA: [&str; 34] = [
        "", "이", "은", "을", "도", "만", "에", "이고", "이고요", "인데", "인데요", "이래", "이래요", "이라고", "이라", "이에요", "이야", "이요", "이면", "입니다", "씩", "쯤", "밖에", "까지", "부터", "정도", "으로", "에는", "엔", "에도", "는", "가", "로", "짜리",
    ];
    /// "ㄹ"로 끝나 "수"의 앞에 오는 한 글자 동사. "실수"와 "골수"는 이름이다.
    const ABLE: [&str; 9] = ["졸", "놀", "알", "팔", "열", "들", "울", "걸", "밀"];
    /// 뒤에 "수가"가 붙으면 이름인 말. "탈수", "밀수", "구설수"
    const NOUNS: [&str; 3] = ["탈", "밀", "구설"];
    const KINDS: [&str; 9] = ["큰", "작은", "좋은", "싼", "비싼", "긴", "짧은", "매운", "남은"];
    const FRONTS: [&str; 12] =
        ["집", "문", "역", "학교", "회사", "가게", "병원", "정문", "후문", "현관", "아파트", "편의점"];
    // "신고와"와 "입고가"는 이름에 조사가 붙은 말이다.
    const CARRIES: [&str; 6] = ["들고", "타고", "갖고", "끌고", "데리고", "가지고"];
    // "드물게 있어"의 "게"는 꾸미는 말끝이고, "금방 갈게 있어 봐"는 약속이다.
    const ADVERBS: [&str; 5] = ["드물", "힘들", "거칠", "둥글", "서툴"];
    #[rustfmt::skip]
    const THERE: [&str; 16] = [
        "있어서", "있어서요", "있는데", "있는데요", "있습니다", "있어요", "있나요", "있으면", "있으시면", "없어", "없어요", "없는데", "없습니다", "많아", "많아요", "많은데",
    ];
    const MOVES: [&str; 8] = ["와", "와요", "와서", "가", "가요", "올게", "갈게", "오세요"];
    let josa = |noun: &str| right.strip_prefix(noun).is_some_and(|rest| JOSA.contains(&rest));
    let will = left.chars().last().and_then(final_of) == Some(8);
    let long = left.chars().count() > 1;
    let exists = after.is_some_and(|next| next.starts_with(['있', '없', '많']));
    let numeral = left.chars().all(|c| c.is_ascii_digit() || ",.일이삼사오육칠팔구십백천만억".contains(c));
    let linked = is_linked(left);
    // "2만 원씩". "천원"의 "천"은 혼자서도 수다.
    // 혼자 있는 "만원"은 꽉 찼다는 말일 수 있다.
    numeral && left != "만" && left.ends_with(['십', '백', '천', '만', '억']) && josa("원")
        || ["이번", "다음", "저번"].contains(&left) && (josa("주") || josa("달") || josa("주말"))
        || (FRONTS.contains(&left) || left.starts_with(|c: char| c.is_ascii_digit()) && left.ends_with(['동', '호']))
            && ["앞", "앞에", "앞에서", "앞으로", "앞까지"].contains(&right)
        || left.ends_with("학년") && THINGS.contains(&right) && right.starts_with('때')
        // "먹는 거", "큰 거"
        || (long && left.ends_with('는') || KINDS.contains(&left)) && THINGS.contains(&right) && !right.starts_with('때')
        // "여쭤볼 게 있어서". "여쭤볼게"는 하겠다는 말이다.
        || will && (long || WILL.contains(&left)) && right == "게" && !ADVERBS.contains(&left) && after.is_some_and(|next| THERE.contains(&next))
        || will && (long || WILL.contains(&left)) && ["데가", "데도"].contains(&right)
        || (will && long || WILL.contains(&left) || ABLE.contains(&left)) && (right == "수" || ["수도", "수가", "수는"].contains(&right) && !NOUNS.contains(&left)) && exists
        || (WILL.contains(&left) || left.ends_with('을') && !["가을", "마을", "노을", "고을"].contains(&left)) && ["만하", "만한", "만해"].iter().any(|head| right.starts_with(head))
        // "잊지 말고". "바지 말고"도 띄어 쓴다.
        || long && left.ends_with('지') && ["말고", "마", "마요", "마세요", "말자", "말아", "말아요"].contains(&right)
        // "신청해야 되니까", "가야 돼"
        || long && left.ends_with('야') && right.starts_with(['되', '돼', '된', '될', '됩', '됐'])
        // "타고가 뭐야"의 "가"는 조사다.
        || CARRIES.contains(&left) && MOVES.contains(&right) && !(right == "가" && after.is_some_and(|next| next.starts_with(['뭐', '무'])))
        // "들어 놓을 것", "나와 줄 수"
        || linked && long && inside && ["놓을", "둘", "줄", "볼"].contains(&right)
}

/// "안"이나 "못"의 뒤에 온전한 동사가 오는지 여부.
///
/// "안내"와 "안전", 사람의 이름인 "안나"는 한 낱말이다. "못하다"는 띄우면 뜻이 갈리므로 받지 않는다.
fn denies(left: &str, right: &str) -> bool {
    #[rustfmt::skip]
    const NOT: [&str; 27] = [
        "보여", "보일", "보였", "좋", "그러", "그럴", "그랬", "되겠", "내려가", "내려와", "내려간", "먹", "갔", "갈게", "왔", "올게", "올래", "했", "하고", "하면", "한다", "맞는", "맞아", "아프", "아파", "들려", "열려",
    ];
    #[rustfmt::skip]
    const CANNOT: [&str; 11] = ["잤", "먹었", "먹어", "봤", "갔", "갈", "왔", "찾", "샀", "받았", "들었"];
    let starts = |heads: &[&str]| heads.iter().any(|head| right.starts_with(head));
    // "안보이사회"와 "안보인력"은 이름이다. "보이", "보인"의 뒤에는 말끝이 와야 한다.
    #[rustfmt::skip]
    const TAILS: [&str; 16] =
        ["고", "는", "지", "네", "다", "면", "게", "니", "나", "냐", "던", "길", "시", "세", "더", "거"];
    let seen = right == "보인"
        || ["보이", "보인"]
            .iter()
            .filter_map(|head| right.strip_prefix(head))
            .any(|rest| TAILS.iter().any(|tail| rest.starts_with(tail)));
    let noun = right.starts_with("먹거리");
    left == "안" && (starts(&NOT) && !noun || seen) || left == "못" && starts(&CANNOT)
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
fn may_join(left: &str, right: &str, before: Option<&str>, next: &str) -> bool {
    // "하다"가 붙어 한 낱말이 되는 말
    #[rustfmt::skip]
    const NAMES: [&str; 14] = [
        "생각", "전화", "예약", "주문", "확인", "연락", "준비", "부탁", "청소", "출발", "시작", "결제", "취소", "정리",
    ];
    let counts = left.starts_with(|c: char| c.is_ascii_digit());
    // "유통기한 지난 달에"와 "한참 지난 주에"는 지나갔다는 말이다. 앞의 말이 그런 뜻일 수 없을 때만 붙인다.
    #[rustfmt::skip]
    const BEFORE: [&str; 18] = [
        "제가", "내가", "네가", "저희가", "우리가", "저는", "나는", "저희는", "우리는", "난", "전", "그럼", "근데", "그리고", "아", "음", "어", "혹시",
    ];
    // "나 지난 달 보고 빌었어"의 "나"는 달을 보고 빈 사람이다.
    let lately = before.is_none_or(|word| BEFORE.contains(&word));
    // "동생이 하나 씩 웃더라"의 "씩"은 웃는 모양이다.
    let grins = next.starts_with("웃");
    // "3개 까지 마"
    let peels = next.starts_with(['마', '말', '않', '못']);
    NAMES.contains(&left) && right.starts_with(['하', '해', '했', '할', '합'])
        || ["입니다", "입니까", "이에요", "예요"].contains(&right)
        || ["맛", "멋", "재미"].contains(&left) && right.starts_with(['있', '없'])
        || ["그", "이"].contains(&left) && right.starts_with('때')
        // "6시 쯤", "지난 주에"
        || ["쯤", "쯤에"].contains(&right)
        // "귤 까지 마"는 까지 말라는 말이고 "민지가 씩 웃었어"의 "씩"은 웃는 모양이다. 수와 때의 뒤에서만 붙인다.
        || right == "씩" && !grins && (counts || ["하나", "둘", "셋", "넷", "조금"].contains(&left))
        || ["까지", "부터"].contains(&right) && counts && !peels
        || left == "지난" && lately && right.strip_prefix(['주', '달']).is_some_and(|rest| ["", "에", "에는", "부터", "까지", "도"].contains(&rest))
}

/// "넣어", "가져"처럼 뒤에 다른 동사가 이어지는 모양으로 끝났는지 여부.
fn is_linked(word: &str) -> bool {
    /// "ㅏ", "ㅐ", "ㅓ", "ㅕ", "ㅘ", "ㅙ", "ㅝ"의 차례
    const VOWELS: [u32; 7] = [0, 1, 4, 6, 9, 10, 14];
    let last = word.chars().last().filter(|letter| is_syllable(*letter));
    last.is_some_and(|c| final_of(c) == Some(0) && VOWELS.contains(&((c as u32 - '가' as u32) % 588 / 28)))
}

/// `words`의 앞쪽을 이어서 읽으면 `whole`이 되는지 여부.
fn spells_out(words: &[String], whole: &str) -> bool {
    let mut joined = String::new();
    words.iter().take(LONGEST).any(|word| {
        joined.push_str(word);
        joined == whole
    })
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
            ("무릎이 안좋으셔서 힘들어.", "무릎이 안 좋으셔서 힘들어.", "무릎이 안 좋으셔서 힘들어."),
            ("어르신들이 안보인다고 하셔.", "어르신들이 안 보인다고 하셔.", "어르신들이 안 보인다고 하셔."),
            ("물이 안내려가요.", "물이 안 내려가요.", "물이 안 내려가요."),
            ("한숨도 못잤다.", "한숨도 못 잤다.", "한숨도 못 잤다."),
            ("회비는 2만원씩 내.", "회비는 2만 원씩 내.", "회비는 2만 원씩 내."),
            ("12만5천원인데 비싸.", "12만5천 원인데 비싸.", "12만5천 원인데 비싸."),
            ("다음주부터 시작해.", "다음 주부터 시작해.", "다음 주부터 시작해."),
            ("저번달 명세서 줘.", "저번 달 명세서 줘.", "저번 달 명세서 줘."),
            ("문앞에 뒀어.", "문 앞에 뒀어.", "문 앞에 뒀어."),
            ("2동 앞에 있어.", "2동 앞에 있어.", "2동 앞에 있어."),
            ("1학년때는 앞줄이었어.", "1학년 때는 앞줄이었어.", "1학년 때는 앞줄이었어."),
            ("먹는거 맞죠?", "먹는 거 맞죠?", "먹는 거 맞죠?"),
            ("파스 큰거 줘.", "파스 큰 거 줘.", "파스 큰 거 줘."),
            ("여쭤볼게 있어서요.", "여쭤볼 게 있어서요.", "여쭤볼 게 있어서요."),
            ("맡길데가 없어.", "맡길 데가 없어.", "맡길 데가 없어."),
            ("졸수도 있어.", "졸 수도 있어.", "졸 수도 있어."),
            ("탈만하지 않냐?", "탈 만하지 않냐?", "탈 만하지 않냐?"),
            ("잊지말고 와.", "잊지 말고 와.", "잊지 말고 와."),
            ("신청해야되니까 알려줘.", "신청해야 되니까 알려 줘.", "신청해야 되니까 알려 줘."),
            ("신분증 들고와.", "신분증 들고 와.", "신분증 들고 와."),
            ("새로 넣어달라고 해.", "새로 넣어 달라고 해.", "새로 넣어 달라고 해."),
            ("보험 들어놓을것.", "보험 들어 놓을 것.", "보험 들어 놓을 것."),
            ("마늘은 다져놔줘.", "마늘은 다져 놔 줘.", "마늘은 다져 놔 줘."),
            ("6시 쯤 도착해.", "6시쯤 도착해.", "6시쯤 도착해."),
            ("지난 주에 신청했어.", "지난주에 신청했어.", "지난주에 신청했어."),
            (
                "내가 갈게. 있어요 거기. 금방 갈게 있어요.",
                "내가 갈게. 있어요 거기. 금방 갈 게 있어요.",
                "내가 갈게. 있어요 거기. 금방 갈 게 있어요.",
            ),
            ("너한테 줄게 많아.", "너한테 줄 게 많아.", "너한테 줄 게 많아."),
            ("하나 씩 줘.", "하나씩 줘.", "하나씩 줘."),
            // 띄우면 다른 말이 되는 것
            ("나 지난 달 보고 빌었어.", "나 지난달 보고 빌었어.", "나 지난 달 보고 빌었어."),
            ("동생이 하나 씩 웃더라.", "동생이 하나씩 웃더라.", "동생이 하나 씩 웃더라."),
            ("타고가 뭐야.", "타고 가 뭐야.", "타고가 뭐야."),
            ("이거 줄게 많아 봐야 두 개야.", "이거 줄 게 많아 봐야 두 개야.", "이거 줄게 많아 봐야 두 개야."),
            (
                "내가 할게. 근데 지금은 할게 있어서 못 가.",
                "내가 할게. 근데 지금은 할 게 있어서 못 가.",
                "내가 할게. 근데 지금은 할 게 있어서 못 가.",
            ),
            (
                "탈수 있어? 탈수 있어서 병원 갔어.",
                "탈 수 있어? 탈수 있어서 병원 갔어.",
                "탈 수 있어? 탈수 있어서 병원 갔어.",
            ),
            ("제가 지난 주에 신청했어.", "제가 지난주에 신청했어.", "제가 지난주에 신청했어."),
            ("2개 씩 6시 까지 줘.", "2개씩 6시까지 줘.", "2개씩 6시까지 줘."),
            ("귤 까지 마.", "귤까지 마.", "귤 까지 마."),
            ("마늘 까지 않은 거로 줘.", "마늘까지 않은 거로 줘.", "마늘 까지 않은 거로 줘."),
            ("민지가 씩 웃었어.", "민지가씩 웃었어.", "민지가 씩 웃었어."),
            ("기한이 지난 주에 냈어.", "기한이 지난주에 냈어.", "기한이 지난 주에 냈어."),
            ("한참 지난 달에 왔어.", "한참 지난달에 왔어.", "한참 지난 달에 왔어."),
            ("설사하면 탈수가 있어요.", "설사하면 탈 수가 있어요.", "설사하면 탈수가 있어요."),
            ("그 사람 구설수가 많아.", "그 사람 구설 수가 많아.", "그 사람 구설수가 많아."),
            ("지하철이 만원이라 못 탔어.", "지하철이 만 원이라 못 탔어.", "지하철이 만원이라 못 탔어."),
            ("내가 갈게. 있어요 거기 그대로.", "내가 갈 게. 있어요 거기 그대로.", "내가 갈게. 있어요 거기 그대로."),
            ("가을만해도 더웠어.", "가을 만해도 더웠어.", "가을만해도 더웠어."),
            ("유통기한 지난 달에 샀어.", "유통기한 지난달에 샀어.", "유통기한 지난 달에 샀어."),
            ("생일 지난 주에 만나.", "생일 지난주에 만나.", "생일 지난 주에 만나."),
            ("지난 주에 만났어.", "지난주에 만났어.", "지난주에 만났어."),
            ("귤 3개 까지 마.", "귤 3개까지 마.", "귤 3개 까지 마."),
            ("안보인력 뽑아.", "안 보인력 뽑아.", "안보인력 뽑아."),
            ("안보이미지가 좋아.", "안 보이미지가 좋아.", "안보이미지가 좋아."),
            ("글씨가 안보이면 말해.", "글씨가 안 보이면 말해.", "글씨가 안 보이면 말해."),
            ("안내해 주세요.", "안 내해 주세요.", "안내해 주세요."),
            ("안나와 밥 먹어.", "안 나와 밥 먹어.", "안나와 밥 먹어."),
            ("안전하게 와.", "안 전하게 와.", "안전하게 와."),
            ("실수도 있어.", "실 수도 있어.", "실수도 있어."),
            ("금방 갈게 있어 봐.", "금방 갈 게 있어 봐.", "금방 갈게 있어 봐."),
            ("드물게 있어요.", "드물 게 있어요.", "드물게 있어요."),
            ("신고와 벌금.", "신고 와 벌금.", "신고와 벌금."),
            ("입고가 늦어.", "입고 가 늦어.", "입고가 늦어."),
            ("나 전화할게.", "나 전화할 게.", "나 전화할게."),
            ("들것 가져와.", "들 것 가져와.", "들것 가져와."),
            ("비번 까먹어.", "비번 까 먹어.", "비번 까먹어."),
            ("못자리 봐 줘.", "못 자리 봐 줘.", "못자리 봐 줘."),
            ("수원에 가.", "수 원에 가.", "수원에 가."),
            ("병원이 멀어.", "병 원이 멀어.", "병원이 멀어."),
            ("만원이야.", "만원이야.", "만원이야."),
            ("오늘만하면 돼.", "오늘 만하면 돼.", "오늘만하면 돼."),
            ("한번 해 봐.", "한 번 해 봐.", "한번 해 봐."),
            ("하루하루 힘들어.", "하루 하루 힘들어.", "하루하루 힘들어."),
            ("일이만원 차이야.", "일이 만원 차이야.", "일이만원 차이야."),
            ("전화줄 어디 있어?", "전화 줄 어디 있어?", "전화줄 어디 있어?"),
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
