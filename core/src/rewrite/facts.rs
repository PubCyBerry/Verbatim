//! 글에서 바뀌면 안 되는 값을 뽑는다. 숫자, 시각, 날짜, 금액, 주소처럼 표기가 달라도 뜻이 같아야 하는 것이다.

use crate::refine::{
    value::{digit, is_sino, native, sino},
    words::{is_value_tail, split_josa},
};

/// 수의 크기. 소수를 정확히 견주도록 천 배 한 정수로 둔다.
type Scaled = i64;
const SCALE: Scaled = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// 수와 단위. 단위를 알 수 없으면 비어 있다.
    Number { value: Scaled, unit: String },
    /// 하루 가운데의 분. 오전과 오후를 말하지 않았으면 `half`가 `false`이고 12시간 안의 값이다.
    Time { minutes: Scaled, half: bool },
    /// 앞과 뒤의 순서가 뜻인 두 수. 비율, 분수, 어림수.
    Pair(char, Scaled, Scaled),
    /// 전화번호, 판 번호처럼 글자 그대로여야 하는 수.
    Code(String),
    /// 이메일, 웹 주소, 파일 이름.
    Address(String),
    /// "내일", "다음 주", "화요일"
    Day(&'static str),
    /// 늘거나(`true`) 줄었다는 말. 무엇이 늘었는지 견줄 때만 쓴다.
    Trend(bool),
}

/// 값과 그 말이 있는 낱말의 자리.
#[derive(Clone, Debug)]
pub struct Fact {
    pub value: Value,
    pub text: String,
    /// 값이 차지하는 첫 낱말과 그다음 낱말.
    pub from: usize,
    pub to: usize,
}

/// 띄어 쓴 낱말. `core`는 앞뒤의 부호를 뺀 글자다.
#[derive(Clone, Debug)]
pub struct Word<'a> {
    pub raw: &'a str,
    pub core: String,
    /// 뒤에서 말이 끊겼는지 여부.
    pub paused: bool,
    pub starts_line: bool,
    /// "4~5명"의 4처럼 뒤의 수까지 이어지는지 여부.
    pub range: bool,
    /// 물결표로 이어졌는지 여부. "월~수"
    pub through: bool,
}

impl Word<'_> {
    pub fn stem(&self) -> &str {
        split_josa(&self.core).0
    }

    pub fn josa(&self) -> &str {
        split_josa(&self.core).1
    }
}

pub fn words(text: &str) -> Vec<Word<'_>> {
    text.lines().flat_map(line_words).collect()
}

/// 자릿수를 나누는 쉼표가 아닌, 두 수 사이의 쉼표의 자리.
fn listing_comma(text: &str) -> Option<usize> {
    text.match_indices(',').map(|(at, _)| at).find(|&at| {
        let after = &text[at + 1..];
        let run = after.find(|c: char| !is_digit(c)).unwrap_or(after.len());
        text[..at].ends_with(is_digit) && run > 0 && run != 3
    })
}

/// "6시30분", "삼월오일"처럼 붙여 적은 때에서 뒤의 수가 시작하는 자리.
fn joined_hour(text: &str) -> Option<usize> {
    let numeral = |c: char| is_digit(c) || is_sino(c);
    [("시간", "분"), ("시", "분"), ("월", "일"), ("년", "월")].iter().find_map(|(name, next)| {
        let at = text.find(name)?;
        let end = at + name.len();
        let (before, after) = (&text[..at], &text[end..]);
        let counted = !before.is_empty()
            && (before.chars().all(numeral)
                || native(before).is_some_and(|(_, rest)| rest.is_empty())
                || matches!(before, "유" | "시"));
        // "일"은 수이기도 하고 단위이기도 하다. "삼월십일일"
        let run = after.char_indices().take_while(|(_, c)| numeral(*c)).map(|(at, c)| at + c.len_utf8());
        let named = run.into_iter().any(|end| after[end..].starts_with(next))
            || after.starts_with(numeral) && after.ends_with(next);
        (counted && named && after.starts_with(numeral)).then_some(end)
    })
}

fn line_words(line: &str) -> Vec<Word<'_>> {
    let mut words: Vec<Word> = Vec::new();
    let tilde = |c: char| matches!(c, '~' | '∼' | '·' | 'ㆍ' | '&');
    let mut pieces: Vec<&str> = Vec::new();
    for mut piece in line.split_inclusive(|c: char| c.is_whitespace() || tilde(c)) {
        // "2,3번"은 두 수이고 "2,300"은 수 하나다.
        // "6시30분"은 띄어 쓴 것과 같다.
        while let Some(at) = listing_comma(piece).map(|at| at + 1).or_else(|| joined_hour(piece)) {
            pieces.push(&piece[..at]);
            piece = &piece[at..];
        }
        pieces.push(piece);
    }
    for (i, piece) in pieces.iter().enumerate() {
        // "4~5명", "1, 2번"의 앞의 수도 뒤의 단위로 센다.
        let digits = |text: &str| {
            text.trim_end_matches([',', ' ', '~', '∼', '·', 'ㆍ', '&']).chars().all(|c| is_digit(c) || c == '.')
        };
        let listed = piece.trim_end().ends_with(',')
            && digits(piece)
            && pieces.get(i + 1).is_some_and(|next| next.starts_with(is_digit));
        let range = piece.ends_with(tilde) || listed;
        let raw = piece.trim_end_matches(|c: char| c.is_whitespace() || tilde(c));
        if raw.is_empty() {
            continue;
        }
        let core = raw.trim_matches(|c: char| !c.is_alphanumeric());
        if core.is_empty() {
            if let Some(last) = words.last_mut() {
                last.paused = true;
            }
            continue;
        }
        // "-5도"의 빼기는 값이다.
        let minus = raw.trim_start_matches(['(', '"', '\'']).starts_with('-') && core.starts_with(is_digit);
        let core = if minus { format!("-{core}") } else { core.to_lowercase() };
        let paused = raw.ends_with([',', '.', '?', '!', ':', ';', '…', ')']);
        let through = piece.ends_with(['~', '∼']);
        words.push(Word { raw, core, paused, starts_line: words.is_empty(), range, through });
    }
    words
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// (적은 이름, 견줄 이름). 앞의 것이 뒤의 것의 앞부분이면 긴 것이 앞에 있어야 한다.
#[rustfmt::skip]
const UNITS: [(&str, &str); 132] = [
    ("퍼센트포인트", "%p"), ("%p", "%p"), ("퍼센트", "%"), ("프로", "%"), ("%", "%"),
    ("킬로그램", "kg"), ("kg", "kg"), ("밀리그램", "mg"), ("mg", "mg"), ("그램", "g"), ("g", "g"),
    ("킬로미터", "km"), ("km", "km"), ("센티미터", "cm"), ("센티", "cm"), ("cm", "cm"), ("밀리미터", "mm"), ("mm", "mm"),
    ("미터", "m"), ("m", "m"), ("밀리리터", "ml"), ("ml", "ml"), ("리터", "l"), ("l", "l"), ("인치", "인치"), ("평", "평"),
    ("기가바이트", "gb"), ("기가", "gb"), ("gb", "gb"), ("메가바이트", "mb"), ("메가", "mb"), ("mb", "mb"), ("테라바이트", "tb"),
    ("tb", "tb"), ("와트", "w"), ("w", "w"), ("킬로", "킬로"),
    ("달러", "달러"), ("유로", "유로"), ("위안", "위안"), ("엔", "엔"), ("원", "원"),
    ("시간", "시간"), ("시", "시"), ("분기", "분기"), ("분", "분"), ("초", "초"), ("개월", "달"), ("달", "달"), ("년", "년"),
    ("월", "월"), ("일", "일"), ("주일", "주"), ("주", "주"), ("박", "박"), ("도", "도"), ("℃", "도"),
    ("명", "명"), ("사람", "명"), ("인분", "인분"), ("인", "명"), ("번째", "번째"), ("번", "번"), ("회", "번"), ("차례", "번"),
    ("개", "개"), ("가지", "가지"), ("군데", "곳"), ("곳", "곳"), ("알", "알"), ("잔", "잔"), ("병", "병"), ("권", "권"),
    ("장", "장"), ("대", "대"), ("배", "배"), ("통", "통"), ("줄", "줄"), ("마리", "마리"), ("살", "살"), ("세", "살"),
    ("벌", "벌"), ("켤레", "켤레"), ("그릇", "그릇"), ("조각", "조각"), ("상자", "상자"), ("박스", "상자"), ("봉지", "봉지"),
    ("팀", "팀"), ("층", "층"), ("호선", "호선"), ("호", "호"), ("쪽", "쪽"), ("페이지", "쪽"), ("장짜리", "장"), ("등", "등"),
    ("위", "위"), ("점", "점"), ("길", "길"), ("동", "동"), ("학년", "학년"), ("반", "반"), ("건", "건"), ("편", "편"),
    ("자루", "자루"), ("송이", "송이"), ("포기", "포기"), ("그루", "그루"), ("쌍", "쌍"), ("세트", "세트"), ("컵", "컵"), ("스푼", "스푼"),
    ("끼", "끼"), ("정", "정"), ("캔", "캔"), ("팩", "팩"), ("묶음", "묶음"), ("다발", "다발"), ("매", "매"), ("부", "부"), ("척", "척"),
    ("채", "채"), ("과목", "과목"), ("문제", "문제"), ("항목", "항목"), ("칸", "칸"),
    ("자리", "자리"), ("표", "표"), ("단계", "단계"), ("차", "차"), ("판", "판"), ("모", "모"),
];

/// 한 글자 한자어 수나 "이"가 앞에 있어도 다른 말로 읽히지 않는 단위.
const CLEAR: [&str; 24] = [
    "%p", "%", "kg", "mg", "km", "cm", "mm", "ml", "gb", "mb", "tb", "인치", "달러", "유로", "달", "분기", "인분",
    "학년", "호선", "층", "쪽", "g", "m", "l",
];

/// 단위로 시작하면 견줄 이름과 나머지.
fn unit(text: &str) -> Option<(&'static str, &str)> {
    let fits = |rest: &str| {
        let more = [
            "엔", "짜리", "씩", "쯤", "째", "간", "전", "후", "뒤", "이내", "이상", "이하", "미만", "초과", "말", "반",
            "당", "대", "이라", "이었", "이어",
        ];
        rest.is_empty() || is_value_tail(rest) || more.iter().any(|word| rest.starts_with(word))
    };
    UNITS.iter().find_map(|(name, unit)| text.strip_prefix(name).filter(|rest| fits(rest)).map(|rest| (*unit, rest)))
}

/// 어림수를 나타내는 말과 두 수.
#[rustfmt::skip]
const ABOUT: [(&str, i64, i64); 14] = [
    ("한두", 1, 2), ("두세", 2, 3), ("두서너", 2, 4), ("서너", 3, 4), ("너댓", 4, 5), ("대여섯", 5, 6), ("예닐곱", 6, 7),
    ("이삼", 2, 3), ("삼사", 3, 4), ("사오", 4, 5), ("오륙", 5, 6), ("육칠", 6, 7), ("칠팔", 7, 8), ("팔구", 8, 9),
];

#[rustfmt::skip]
const DAYS: [(&[&str], &str); 78] = [
    (&["담주"], "다음 주"), (&["담", "주"], "다음 주"), (&["담달"], "다음 달"), (&["낼모레"], "모레"), (&["낼"], "내일"), (&["엊그제"], "엊그제"),
    (&["엊그저께"], "엊그제"), (&["저번", "주"], "지난주"), (&["저번주"], "지난주"), (&["저번", "달"], "지난달"), (&["월욜"], "월요일"), (&["화욜"], "화요일"),
    (&["수욜"], "수요일"), (&["목욜"], "목요일"), (&["금욜"], "금요일"), (&["토욜"], "토요일"), (&["일욜"], "일요일"),
    (&["크리스마스"], "크리스마스"), (&["성탄절"], "크리스마스"), (&["추석"], "추석"), (&["한가위"], "추석"), (&["설날"], "설날"), (&["어린이날"], "어린이날"),
    (&["연말"], "연말"), (&["연초"], "연초"), (&["월말"], "월말"), (&["월초"], "월초"), (&["주초"], "주초"), (&["공휴일"], "휴일"), (&["휴일"], "휴일"),
    (&["상반기"], "상반기"), (&["하반기"], "하반기"), (&["매일"], "매일"), (&["매주"], "매주"),
    (&["오늘"], "오늘"), (&["금일"], "오늘"), (&["내일모레"], "모레"), (&["내일"], "내일"), (&["명일"], "내일"), (&["익일"], "다음날"),
    (&["다음", "날"], "다음날"), (&["다음날"], "다음날"), (&["모레"], "모레"), (&["글피"], "글피"), (&["어제"], "어제"), (&["전일"], "어제"),
    (&["그저께"], "그저께"), (&["그제"], "그저께"), (&["이번", "주"], "이번 주"), (&["이번주"], "이번 주"), (&["금주"], "이번 주"),
    (&["다음", "주"], "다음 주"), (&["다음주"], "다음 주"), (&["차주"], "다음 주"), (&["지난", "주"], "지난주"), (&["지난주"], "지난주"),
    (&["이번", "달"], "이번 달"), (&["이달"], "이번 달"), (&["금월"], "이번 달"), (&["다음", "달"], "다음 달"), (&["내달"], "다음 달"),
    (&["지난", "달"], "지난달"), (&["지난달"], "지난달"), (&["전월"], "지난달"), (&["올해"], "올해"), (&["금년"], "올해"),
    (&["내년"], "내년"), (&["작년"], "작년"), (&["지난해"], "작년"), (&["주말"], "주말"), (&["평일"], "평일"),
    (&["월요일"], "월요일"), (&["화요일"], "화요일"), (&["수요일"], "수요일"), (&["목요일"], "목요일"), (&["금요일"], "금요일"),
    (&["토요일"], "토요일"), (&["일요일"], "일요일"),
];

/// 오전이면 0, 오후면 12. "밤"은 시각에 따라 다르다.
fn half_day(word: &str) -> Option<i64> {
    match word {
        "오전" | "아침" | "새벽" | "am" => Some(0),
        "오후" | "저녁" | "낮" | "점심" | "pm" => Some(12),
        "밤" => Some(24),
        _ => None,
    }
}

pub fn facts(words: &[Word]) -> Vec<Fact> {
    let mut found: Vec<Fact> = Vec::new();
    let mut at = 0;
    while at < words.len() {
        // 목록의 번호는 말한 수가 아니다. "1. 청소"
        let raw = words[at].raw;
        let order =
            words[at].starts_line && raw.strip_suffix('.').is_some_and(|n| n.len() < 3 && n.chars().all(is_digit));
        let next =
            if order { None } else { address(words, at).or_else(|| day(words, at)).or_else(|| number(words, at)) };
        match next {
            Some((value, to)) => {
                let text = words[at..to].iter().map(|word| word.raw).collect::<Vec<_>>().join(" ");
                found.push(Fact { value, text, from: at, to });
                at = to;
            }
            None => at += 1,
        }
    }
    for i in 1..found.len() {
        let last = &words[found[i - 1].to - 1];
        let range = last.range;
        let linked = last.through || last.core.contains("부터") || last.core.ends_with("에서");
        // "4~5명"의 4도 사람의 수고, "2~4시"의 2도 시각이다.
        let bare = matches!(&found[i - 1].value, Value::Number { unit, .. } if unit.is_empty());
        if range && bare {
            let next = found[i].value.clone();
            let half = found[i - 1].from.checked_sub(1).and_then(|at| half_day(&words[at].core));
            if let Value::Number { value, unit } = &mut found[i - 1].value {
                match next {
                    Value::Number { unit: next, .. } => *unit = next,
                    Value::Time { .. } => {
                        let hour = *value / SCALE * 60;
                        found[i - 1].value = clock(hour, half, 0).0;
                    }
                    _ => {}
                }
            }
        }
        // "오후 두 시부터 네 시"의 네 시도 오후다.
        if let (Value::Time { minutes: from, half: true }, Value::Time { minutes, half: false }) =
            (found[i - 1].value.clone(), found[i].value.clone())
            && linked
        {
            let minutes = if from >= 720 && minutes + 720 > from { minutes + 720 } else { minutes };
            found[i].value = Value::Time { minutes, half: true };
        }
    }
    found
}

fn address(words: &[Word], at: usize) -> Option<(Value, usize)> {
    let raw = words[at].raw.trim_start_matches(['(', '"', '\'', '<', '[']);
    let end = raw.find(|c: char| !c.is_ascii() || matches!(c, ')' | '"' | '\'' | '>' | ']' | ',')).unwrap_or(raw.len());
    let text = raw[..end].trim_end_matches(['.', ':', '?', '!', ';', '/']);
    let inner_dot = text.char_indices().any(|(i, c)| {
        let after = text[i + 1..].chars().next();
        c == '.'
            && i > 0
            && after.is_some_and(|c| c.is_ascii_alphabetic())
            && text[..i].contains(|c: char| c.is_alphanumeric())
    });
    let path = text.contains('/') && text.contains(|c: char| c.is_ascii_alphabetic());
    let address =
        text.contains('@') && text.len() > 2 || text.contains("://") || inner_dot || text.contains('_') || path;
    // "p.m.", "e.g."는 주소가 아니다.
    let short = text.split('.').all(|part| part.len() < 2);
    (address && !short).then(|| (Value::Address(text.to_lowercase()), at + 1))
}

fn day(words: &[Word], at: usize) -> Option<(Value, usize)> {
    // 시각 없이 말한 "오전"과 "오후". "저녁 먹어요", "낮은"은 때가 아니다.
    const PARTS: [(&str, &str); 7] = [
        ("오전", "오전"),
        ("아침", "오전"),
        ("새벽", "오전"),
        ("오후", "오후"),
        ("저녁", "오후"),
        ("밤", "오후"),
        ("낮", "오후"),
    ];
    if let Some((name, part)) = PARTS.iter().find(|(name, _)| words[at].core.starts_with(name)) {
        let rest = &words[at].core[name.len()..];

        let timed = rest.is_empty()
            && words.get(at + 1).is_some_and(|next| {
                next.range || number(words, at + 1).is_some_and(|(value, _)| matches!(value, Value::Time { .. }))
            });
        let when = matches!(rest, "에" | "에는" | "엔" | "까지" | "까지는" | "부터" | "마다")
            || rest.is_empty() && name.starts_with('오');
        return (!timed && when).then_some((Value::Day(part), at + 1));
    }
    // "한 달에 만 원"과 "월 1만 원"
    const EVERY: [(&str, &str, &[&str]); 4] = [
        ("매달", "월", &["한달에", "매달", "매월"]),
        ("매주", "주", &["일주일에", "매주"]),
        ("매일", "일", &["하루에", "매일"]),
        ("매년", "연", &["일년에", "매년", "해마다", "연간"]),
    ];
    let one = words[at].core.as_str();
    let two = [one, words.get(at + 1).map_or("", |word| word.core.as_str())].concat();
    for (name, short, spoken) in EVERY {
        // "할 일:" 다음 줄의 "3번 자료 고치기"는 "일 3번"이 아니다.
        let before = one == short
            && words
                .get(at + 1)
                .is_some_and(|word| !word.starts_line && word.core.starts_with(|c: char| is_digit(c) || is_sino(c)));
        if before || spoken.iter().any(|word| one.starts_with(word)) {
            return Some((Value::Day(name), at + 1));
        }
        if matches!(one, "한" | "일" | "1") && spoken.contains(&two.replace('1', "일").as_str()) {
            return Some((Value::Day(name), at + 2));
        }
    }
    DAYS.iter().find_map(|(names, day)| {
        let (last, first) = names.split_last()?;
        let end = at + first.len();
        let same = first.iter().enumerate().all(|(i, name)| words.get(at + i).is_some_and(|word| word.core == *name));
        let rest = words.get(end)?.core.strip_prefix(last)?;

        let fits = rest.is_empty()
            || is_value_tail(rest)
            || matches!(rest, "엔" | "말" | "초" | "쯤" | "밤" | "아침" | "저녁");
        (same && fits).then_some((Value::Day(day), end + 1))
    })
}

/// 수 하나를 읽은 결과.
struct Read<'a> {
    value: Scaled,
    /// 수가 끝난 낱말의 자리와 그 낱말에서 수 뒤에 남은 글자.
    last: usize,
    rest: &'a str,
    native: bool,
    /// 한 글자로 말한 수여서 다른 낱말일 수 있는지 여부.
    weak: bool,
}

fn number(words: &[Word], at: usize) -> Option<(Value, usize)> {
    let core = words[at].core.as_str();
    // "한번 봐 주세요"의 "한번"과 "원인을 조사하고"의 "조사"는 수가 아니다.
    if core.starts_with("한번") || core.starts_with("조사") {
        return None;
    }
    // "삼월", "유월", "시월"
    if let Some((number, rest)) = core.split_once('월')
        && (is_value_tail(rest) || matches!(rest, "엔" | "말" | "초" | "중" | "중순"))
        && let Some(month) = match number {
            "유" => Some(6),
            "시" => Some(10),
            _ => sino(number).filter(|n| *n <= 12),
        }
    {
        return Some((Value::Number { value: month as i64 * SCALE, unit: "월".to_owned() }, at + 1));
    }
    // "유월 삼일"의 "삼일", "칠일까지"
    if let Some((number, rest)) = core.rsplit_once('일')
        && let Some(day) = sino(number).filter(|n| *n <= 31)
        && (at > 0 && words[at - 1].core.ends_with('월') && is_value_tail(rest) || matches!(rest, "까지" | "부터"))
    {
        return Some((Value::Number { value: day as i64 * SCALE, unit: "날짜".to_owned() }, at + 1));
    }
    // "삼대이", "3대2로"
    if let Some((a, b)) = core.split_once('대') {
        let whole = |text: &str| {
            if matches!(text, "영" | "공") {
                Some(0)
            } else {
                text.parse::<i64>().ok().or_else(|| sino(text).map(|n| n as i64))
            }
        };
        let tail = b.find(|c: char| !(is_digit(c) || is_sino(c) || c == '영')).unwrap_or(b.len());
        // "삼대이에요"의 "이에요"는 수가 아니다.
        let second = if is_value_tail(&b[tail..]) { whole(&b[..tail]) } else { None };
        if let (Some(a), Some(b)) = (whole(a), second) {
            return Some((Value::Pair(':', a * SCALE, b * SCALE), at + 1));
        }
    }
    // "삼 대 영으로"
    if words.get(at + 1).is_some_and(|word| word.core == "대")
        && let Some(last) = words.get(at + 2)
    {
        let whole = |text: &str| {
            if matches!(text, "영" | "공") {
                Some(0)
            } else {
                text.parse::<i64>().ok().or_else(|| sino(text).map(|n| n as i64))
            }
        };
        let cut = |text: &'_ str| text.find(|c: char| !(is_digit(c) || is_sino(c) || c == '영')).unwrap_or(text.len());
        let end = cut(&last.core);
        if (core == "영" || last.core.starts_with('영'))
            && is_value_tail(&last.core[end..])
            && let (Some(a), Some(b)) = (whole(core), whole(&last.core[..end]))
        {
            return Some((Value::Pair(':', a * SCALE, b * SCALE), at + 3));
        }
    }
    // "제2회"
    if let Some(rest) = core.strip_prefix('제').filter(|rest| rest.starts_with(is_digit) || rest.starts_with(is_sino))
    {
        let end = rest.find(|c: char| !(is_digit(c) || is_sino(c))).unwrap_or(rest.len());
        let value = rest[..end].parse::<i64>().ok().or_else(|| sino(&rest[..end]).map(|n| n as i64));
        if let (Some(value), true) =
            (value, ["회", "차", "장", "조", "호", "과", "항"].iter().any(|name| rest[end..].starts_with(name)))
        {
            return Some((Value::Number { value: value * SCALE, unit: "번째".to_owned() }, at + 1));
        }
    }
    // "042"의 0은 빠지면 안 된다.
    let run = core.find(|c: char| !is_digit(c)).unwrap_or(core.len());
    if run > 1 && core.starts_with('0') && is_value_tail(&core[run..]) {
        return Some((Value::Code(core[..run].to_owned()), at + 1));
    }
    // "제가 한 일", "한 번 봐 주세요"의 "한"은 수가 아니다.
    if core == "한" {
        let before = at.checked_sub(1).map_or("", |i| words[i].core.as_str());
        let next = words.get(at + 1).map_or("", |word| word.core.as_str());
        let after = words.get(at + 2).map_or("", |word| word.core.as_str());
        let did = next != "번"
            && ["이", "가", "께서", "을", "를"].contains(&split_josa(before).1)
            && !["명", "개", "대", "시간", "달", "시"].iter().any(|name| next.starts_with(name));
        let once = next == "번" && !before.ends_with('에') && !before.ends_with("마다") && !after.starts_with('더');
        // "신청 한 분", "말씀 한 적"의 "한"은 "하다"다.
        const DEEDS: [&str; 24] = [
            "말씀", "신청", "예약", "등록", "참석", "주문", "전화", "연락", "가입", "결제", "구매", "문의", "제출",
            "접수", "확인", "방문", "참여", "지원", "부탁", "약속", "생각", "추천", "준비", "도착",
        ];
        // "신청 안 한 분"
        let did = did || DEEDS.contains(&before) || matches!(before, "안" | "못");
        if did || once || ["일", "년", "초", "원"].iter().any(|name| next.starts_with(name)) {
            return None;
        }
    }
    if let Some(code) = code(core) {
        return Some((code, at + 1));
    }
    if let Some((_, low, high)) = ABOUT.iter().find(|(name, ..)| {
        let rest = core.strip_prefix(name);
        rest.is_some_and(|rest| {
            unit(rest).is_some() || rest.is_empty() && words.get(at + 1).is_some_and(|w| unit(&w.core).is_some())
        })
    }) {
        // "두세 명"은 단위까지 한 값이다.
        let alone = ABOUT.iter().any(|(name, ..)| core == *name);
        return Some((Value::Pair('~', low * SCALE, high * SCALE), at + 1 + usize::from(alone)));
    }
    if let Some(found) = spoken_digits(words, at) {
        return Some(found);
    }
    // "정오"와 "자정", "절반"
    for (name, value) in [
        ("정오", Value::Time { minutes: 720, half: true }),
        ("자정", Value::Time { minutes: 0, half: true }),
        ("절반", Value::Pair('/', SCALE, 2 * SCALE)),
    ] {
        if core.strip_prefix(name).is_some_and(is_value_tail) {
            return Some((value, at + 1));
        }
    }
    // "첫째"와 "첫 번째"
    const ORDER: [&str; 7] = ["첫째", "둘째", "셋째", "넷째", "다섯째", "여섯째", "일곱째"];
    let nth =
        |value: usize, to: usize| Some((Value::Number { value: value as i64 * SCALE, unit: "번째".to_owned() }, to));
    if let Some(i) = ORDER.iter().position(|name| core.strip_prefix(name).is_some_and(is_value_tail)) {
        return nth(i + 1, at + 1);
    }
    if core == "첫" && words.get(at + 1).is_some_and(|word| word.core.starts_with("번째")) {
        return nth(1, at + 2);
    }
    if let Some(found) = counted_noun(words, at) {
        return Some(found);
    }
    // "이틀", "열흘"
    const SPANS: [(&str, i64); 9] = [
        ("하루", 1),
        ("이틀", 2),
        ("사흘", 3),
        ("나흘", 4),
        ("닷새", 5),
        ("엿새", 6),
        ("이레", 7),
        ("열흘", 10),
        ("보름", 15),
    ];
    if let Some((name, days)) = SPANS.iter().find(|(name, _)| core.starts_with(name)) {
        let rest = &core[name.len()..];
        let fits =
            is_value_tail(rest) || ["간", "째", "만에", "쯤", "씩", "치"].iter().any(|word| rest.starts_with(word));
        return fits.then(|| (Value::Number { value: days * SCALE, unit: "일간".to_owned() }, at + 1));
    }
    let read = read(words, at)?;
    let next = |i: usize| words.get(i).map_or("", |word| word.core.as_str());
    // "삼분의 이", "3분의 2"
    let below = if read.rest == "분의" {
        Some(read.last + 1)
    } else {
        (read.rest.is_empty() && next(read.last + 1) == "분의").then_some(read.last + 2)
    };
    if let Some(above) = below.and_then(|i| self::read(words, i.min(words.len() - 1)).filter(|_| i < words.len())) {
        return Some((Value::Pair('/', above.value, read.value), above.last + 1));
    }
    // "삼 대 칠"
    if read.rest.is_empty()
        && next(read.last + 1) == "대"
        && let Some(second) = (read.last + 2 < words.len()).then(|| self::read(words, read.last + 2)).flatten()
        && (second.rest.is_empty() || is_value_tail(second.rest))
    {
        return Some((Value::Pair(':', read.value, second.value), second.last + 1));
    }
    let digits = core.trim_start_matches('-').starts_with(is_digit);
    // 단위는 수에 붙어 있거나 다음 낱말에 있다.
    let (unit, rest, end) = if !read.rest.is_empty() {
        match unit(read.rest) {
            Some((unit, rest)) => (unit.to_owned(), rest, read.last + 1),
            None if digits => {
                let stem = if is_value_tail(read.rest) { "" } else { split_josa(read.rest).0 };
                (stem.to_owned(), "", read.last + 1)
            }
            None => return None,
        }
    } else {
        let percent = words[read.last].raw.contains('%').then_some(("%", ""));
        let following = words.get(read.last + 1).filter(|_| !words[read.last].paused).and_then(|word| unit(&word.core));
        match (percent, following) {
            (Some((unit, rest)), _) => (unit.to_owned(), rest, read.last + 1),
            (None, Some((unit, rest))) => (unit.to_owned(), rest, read.last + 2),
            (None, None) if digits || !read.weak && !read.native => (String::new(), "", read.last + 1),
            _ => return None,
        }
    };
    // "이 달", "이 페이지"의 "이"는 가리키는 말이다. "이 개월", "이 킬로그램"은 수다.
    // "이 층하고 삼 층"처럼 같은 단위의 다른 수를 함께 말했으면 수다.
    let paired = |name: &str| {
        let near = at.saturating_sub(4)..(at + 6).min(words.len());
        near.clone().any(|i| {
            let other = &words[i].core;
            i != at && matches!(other.as_str(), "일" | "삼" | "사" | "오" | "육") && next(i + 1).starts_with(name)
                || other.starts_with(is_digit) && other.trim_start_matches(is_digit).starts_with(name)
        })
    };
    // "이 주 정도", "이 년 뒤"
    let after = if rest.is_empty() { next(end) } else { rest };
    let spans =
        ["정도", "동안", "간", "뒤", "후", "전", "이내", "만에", "쯤"].iter().any(|word| after.starts_with(word));
    // "삼 학년 이 반", "백일 동 이 호"
    let nested = at > 0
        && ["학년", "동", "단지", "층"].iter().any(|name| words[at - 1].core.ends_with(name))
        && matches!(unit.as_str(), "반" | "호" | "동");
    let counted = core == "이"
        && (nested
            || paired(&unit) && !unit.is_empty()
            || spans && matches!(unit.as_str(), "주" | "년" | "일" | "분" | "층"));
    if core == "이"
        && !counted
        && words.get(at + 1).is_some_and(|word| {
            ["달", "쪽", "페이지", "층", "분기", "학년", "호선", "g", "m", "l"]
                .iter()
                .any(|name| word.core.starts_with(name))
        })
    {
        return None;
    }
    // "$25"
    let unit = if unit.is_empty() && words[at].raw.starts_with('$') { "달러".to_owned() } else { unit };
    // "이 분", "사 주세요"는 수가 아닐 수 있고, "네 차"의 "네"는 너다.
    let clear = CLEAR.contains(&unit.as_str());
    if read.weak && !clear && !counted && (core.starts_with('이') || end == read.last + 1) {
        return None;
    }
    if read.native && core == "네" && matches!(unit.as_str(), "차" | "팀" | "자리" | "편" | "반" | "대" | "배")
    {
        return None;
    }
    if !read.native && !digits && unit == "시" && !read.weak && read.value > 24 * SCALE {
        return None;
    }
    if unit == "시" {
        return Some(time(words, at, read.value, rest, end));
    }
    // 길이와 무게, 시간의 길이는 가장 작은 단위로 바꿔 견준다. "2kg"과 "2000g", "한 시간 반"과 "90분"
    const BASES: [(&str, &str, i64); 9] = [
        ("kg", "g", 1000),
        ("km", "mm", 1_000_000),
        ("m", "mm", 1000),
        ("cm", "mm", 10),
        ("l", "ml", 1000),
        ("tb", "gb", 1000),
        ("시간", "초", 3600),
        ("분", "초", 60),
        ("mm", "mm", 1),
    ];
    if let Some((_, base, times)) = BASES.iter().find(|(name, ..)| *name == unit && !(read.native && unit == "분")) {
        let mut value = read.value.checked_mul(*times)?;
        let mut end = end;
        if *base == "초" {
            // "한 시간 반", "1시간 30분"
            if unit == "시간" && rest.starts_with('반')
                || unit == "시간" && rest.is_empty() && next(end).starts_with('반')
            {
                value += 1800 * SCALE;
                end += usize::from(rest.is_empty());
            } else if rest.is_empty()
                && end < words.len()
                && let Some((Value::Number { value: more, unit: also }, to)) = number(words, end)
                && also == "초"
                && more < read.value * times
            {
                value += more;
                end = to;
            }
        }
        return Some((Value::Number { value, unit: (*base).to_owned() }, end));
    }
    // "3일까지"는 날짜이고 "3일 동안"은 기간이다.
    if unit == "일" {
        let after = if rest.is_empty() { next(end) } else { rest };
        let lasts =
            ["간", "동안", "만에", "안에", "이내", "뒤", "후", "전", "째", "치", "씩", "내내", "정도", "걸", "이면"]
                .iter()
                .any(|word| after.starts_with(word));
        let dated = at > 0 && words[at - 1].core.ends_with('월')
            || ["까지", "부터", "날", "자"].iter().any(|word| rest.starts_with(word))
            || rest == "에" && !next(end).starts_with('한');
        let unit = if dated {
            "날짜"
        } else if lasts {
            "일간"
        } else {
            "일"
        };
        return Some((Value::Number { value: read.value, unit: unit.to_owned() }, end));
    }
    let negative = at > 0 && matches!(words[at - 1].core.as_str(), "영하" | "마이너스");
    let unit = if read.native && unit == "분" { "명".to_owned() } else { unit };
    Some((Value::Number { value: if negative { -read.value } else { read.value }, unit }, end))
}

/// 단위 없이 센 수. "하나가 깨졌어요", "찬성 열둘"
fn counted_noun(words: &[Word], at: usize) -> Option<(Value, usize)> {
    // "의자를 둘 수 있어요"의 "둘"은 "두다"다.
    let next = words.get(at + 1).map_or("", |word| word.core.as_str());
    if words[at].core == "둘" && ["수", "곳", "데", "만한", "예정", "생각"].iter().any(|name| next.starts_with(name))
    {
        return None;
    }
    const TENS: [(&str, i64); 9] = [
        ("열", 10),
        ("스물", 20),
        ("서른", 30),
        ("마흔", 40),
        ("쉰", 50),
        ("예순", 60),
        ("일흔", 70),
        ("여든", 80),
        ("아흔", 90),
    ];
    const ONES: [(&str, i64); 9] =
        [("하나", 1), ("둘", 2), ("셋", 3), ("넷", 4), ("다섯", 5), ("여섯", 6), ("일곱", 7), ("여덟", 8), ("아홉", 9)];
    let core = words[at].core.as_str();
    let (tens, rest) =
        TENS.iter().find_map(|(name, n)| core.strip_prefix(name).map(|rest| (*n, rest))).unwrap_or((0, core));
    let (ones, rest) = ONES.iter().find_map(|(name, n)| rest.strip_prefix(name).map(|rest| (*n, rest)))?;
    // "다섯 명"은 단위와 함께 읽는다. "하나도", "하나로"는 수가 아니다.
    let measured =
        rest.is_empty() && !words[at].paused && words.get(at + 1).is_some_and(|word| unit(&word.core).is_some());
    let idiom = matches!(rest, "도" | "로" | "하나");
    // "열에 하나꼴로"
    let about = ["꼴", "정도", "쯤", "씩", "뿐"].iter().any(|word| rest.starts_with(word));
    ((is_value_tail(rest) || about) && !measured && !idiom)
        .then(|| (Value::Number { value: (tens + ones) * SCALE, unit: "개".to_owned() }, at + 1))
}

/// 한 자리씩 읽은 전화번호. "공일공 일이삼사 오육칠팔"
fn spoken_digits(words: &[Word], at: usize) -> Option<(Value, usize)> {
    let value = |c: char| digit(c).or(matches!(c, '공' | '영').then_some(0));
    let mut digits = String::new();
    for (i, word) in words.iter().enumerate().skip(at) {
        let run: String = word.core.chars().map_while(value).map(|n| n.to_string()).collect();
        let rest = word.core.char_indices().nth(run.len()).map_or("", |(end, _)| &word.core[end..]);
        // "오육칠팔이에요"의 "이"는 숫자가 아니다.
        let (run, rest) = match run.strip_suffix('2').filter(|_| !rest.is_empty()) {
            Some(shorter) if word.core.chars().nth(shorter.len()) == Some('이') => {
                (shorter.to_owned(), &word.core[word.core.char_indices().nth(shorter.len())?.0..])
            }
            _ => (run, rest),
        };
        if run.len() < 2 || !is_value_tail(rest) {
            return None;
        }
        digits += &run;
        if !rest.is_empty() || word.paused || digits.len() >= 11 {
            return (digits.len() >= 7).then_some((Value::Code(digits), i + 1));
        }
    }
    (digits.len() >= 7).then_some((Value::Code(digits), words.len()))
}

fn time(words: &[Word], at: usize, hour: Scaled, rest: &str, mut end: usize) -> (Value, usize) {
    let mut minutes = hour / SCALE * 60;
    if rest.starts_with('반') {
        minutes += 30;
    } else if rest.is_empty()
        && let Some(next) = words.get(end)
    {
        if let Some(tail) = next.core.strip_prefix('반').filter(|tail| is_value_tail(tail)) {
            let _ = tail;
            minutes += 30;
            end += 1;
        } else if let Some(read) = read(words, end) {
            let (name, to) = match unit(read.rest) {
                Some((name, _)) if !read.rest.is_empty() => (name, read.last + 1),
                _ => (
                    words.get(read.last + 1).and_then(|word| unit(&word.core)).map_or("", |(name, _)| name),
                    read.last + 2,
                ),
            };
            if name == "분" {
                // "세 시 이십 분 전"
                let before = words.get(to).is_some_and(|word| word.core.starts_with('전'));
                minutes += if before { -read.value } else { read.value } / SCALE;
                end = to + usize::from(before);
            }
        }
    }
    let half = at.checked_sub(1).and_then(|i| half_day(&words[i].core));
    clock(minutes, half, end)
}

fn clock(minutes: i64, half: Option<i64>, end: usize) -> (Value, usize) {
    let hour = minutes / 60;
    let (minutes, half) = match half {
        _ if hour > 12 => (minutes, true),
        // "밤 열한 시"와 "밤 한 시"
        Some(24) => (minutes % 720 + if (6..12).contains(&hour) { 720 } else { 0 }, true),
        Some(shift) => (minutes % 720 + shift * 60, true),
        None => (minutes % 720, false),
    };
    (Value::Time { minutes, half }, end)
}

/// 부호로 이어진 수. "010-1234-5678", "2.1.3", "2/3", "19:30"
fn code(core: &str) -> Option<Value> {
    let end = core.find(|c: char| !(is_digit(c) || matches!(c, '-' | '.' | '/' | ':'))).unwrap_or(core.len());
    let (text, rest) = core.split_at(end);
    let text = text.trim_end_matches(['-', '.', '/', ':']);
    let count = |c: char| text.trim_start_matches('-').matches(c).count();
    let two = |c: char| -> Option<(i64, i64)> {
        let (a, b) = text.split_once(c)?;
        Some((a.parse().ok()?, b.parse().ok()?))
    };
    if count(':') == 1 {
        let (a, b) = two(':')?;
        // "3:7"은 비율이고 "3:30"은 시각이다.
        if text.len() - text.find(':')? == 3 {
            return Some(clock(a * 60 + b, None, 0).0);
        }
        return Some(Value::Pair(':', a * SCALE, b * SCALE));
    }
    if count('/') == 1 {
        let (a, b) = two('/')?;
        return Some(Value::Pair('/', a * SCALE, b * SCALE));
    }
    // "S25", "B12"처럼 글자와 숫자가 섞인 이름
    let mixed = core.starts_with(|c: char| c.is_ascii_alphabetic()) && core.contains(is_digit);
    if mixed {
        let end = core.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.')).unwrap_or(core.len());
        return Some(Value::Code(core[..end].to_owned()));
    }
    if count('-') > 0 || count('.') > 1 {
        let unit = if is_value_tail(rest) { "" } else { split_josa(rest).0 };
        return Some(Value::Code(format!("{text}{unit}")));
    }
    None
}

/// `at`에서 시작하는 수를 읽는다. "3만", "이십", "세", "영 점 오"
fn read<'a>(words: &'a [Word], at: usize) -> Option<Read<'a>> {
    let core = words[at].core.as_str();
    if core.trim_start_matches('-').starts_with(is_digit) {
        return digits(words, at);
    }
    if let Some((value, rest)) = native(core) {
        // "네"와 "한"은 다른 낱말이기도 하지만 뒤에 단위가 와야만 수로 읽는다.
        return Some(Read { value: value as i64 * SCALE, last: at, rest, native: true, weak: false });
    }
    let mut run = String::new();
    let mut last = at;
    let mut rest = core;
    let zero = core.starts_with('영') || core.starts_with('공');
    loop {
        let end = rest
            .find(|c: char| !(is_sino(c) || run.is_empty() && zero && matches!(c, '영' | '공')))
            .unwrap_or(rest.len());
        // "이십 일 일에"의 "일"은 단위다. 수로 읽히지 않으면 앞까지만 읽는다.
        let more = [&run, &rest[..end]].concat();
        if end == 0 || sino(&more).is_none() && !(zero && more.chars().count() == 1) {
            if run.is_empty() {
                return shorter(rest, at);
            }
            last -= 1;
            rest = "";
            break;
        }
        run = more;
        rest = &rest[end..];
        let next = words.get(last + 1).filter(|_| rest.is_empty() && !words[last].paused);
        let goes_on = next.is_some_and(|word| {
            word.core.starts_with(is_sino)
                && unit(&word.core).is_none_or(|_| words.get(last + 2).is_some_and(|w| unit(&w.core).is_some()))
        });
        if !goes_on {
            break;
        }
        last += 1;
        rest = words[last].core.as_str();
    }
    let mut value = if zero && run.chars().count() == 1 { 0 } else { sino(&run)? as i64 * SCALE };
    // "삼 점 오"
    let point = rest.is_empty() && words.get(last + 1).is_some_and(|word| word.core == "점");
    let fraction = words.get(last + 2).filter(|_| point).map(|word| word.core.as_str());
    if let Some(core) = fraction {
        let digits: String = core
            .chars()
            .map_while(|c| digit(c).or((c == '영' || c == '공').then_some(0)))
            .map(|n| n.to_string())
            .collect();
        if !digits.is_empty() {
            value += format!("{digits:0<3}")[..3].parse::<i64>().ok()?;
            let at = core.char_indices().nth(digits.len()).map_or(core.len(), |(at, _)| at);
            return Some(Read { value, last: last + 2, rest: &core[at..], native: false, weak: false });
        }
    }
    if zero {
        return None;
    }
    // 단위의 첫 글자가 수를 읽는 글자일 수 있다. "삼십일일"
    let weak = run.chars().count() == 1;
    if last == at && !rest.is_empty() && unit(rest).is_none() && rest != "분의" && !(weak && is_value_tail(rest)) {
        return shorter(core, at);
    }
    if last == at && rest.is_empty() && !weak {
        let unread = words.get(at + 1).filter(|_| !words[at].paused).is_none_or(|word| unit(&word.core).is_none());
        if unread && let Some(read) = shorter(core, at) {
            return Some(read);
        }
    }
    Some(Read { value, last, rest, native: false, weak })
}

/// 수를 되도록 길게 읽되 뒤에 단위가 남는 것. "십삼일"은 십삼과 일이다.
fn shorter(core: &str, at: usize) -> Option<Read<'_>> {
    let ends = core.char_indices().take_while(|(_, c)| is_sino(*c)).map(|(at, c)| at + c.len_utf8());
    ends.collect::<Vec<_>>().into_iter().rev().find_map(|end| {
        let (number, rest) = core.split_at(end);
        // "칠이에요"의 "이에요"는 수가 아니다.
        (!rest.is_empty() && (unit(rest).is_some() || is_value_tail(rest))).then_some(())?;
        let weak = number.chars().count() == 1;
        Some(Read { value: sino(number)? as i64 * SCALE, last: at, rest, native: false, weak })
    })
}

/// 숫자로 적은 수. "2억 3,000만", "3만 5천", "12.5"
fn digits<'a>(words: &'a [Word], at: usize) -> Option<Read<'a>> {
    let place = |c: char| match c {
        '십' => 10,
        '백' => 100,
        '천' => 1000,
        '만' => 10_000,
        '억' => 100_000_000,
        '조' => 1_000_000_000_000i64,
        _ => 0,
    };
    let (mut total, mut last) = (0i64, at);
    let negative = words[at].core.starts_with('-');
    let mut rest = words[at].core.trim_start_matches('-');
    loop {
        let end = rest.find(|c: char| !(is_digit(c) || matches!(c, ',' | '.'))).unwrap_or(rest.len());
        let number = rest[..end].trim_end_matches(['.', ',']).replace(',', "");
        let (whole, fraction) = number.split_once('.').unwrap_or((&number, ""));
        let whole: i64 = whole.parse().ok()?;
        let part: i64 = format!("{:0<3}", fraction.get(..fraction.len().min(3))?).parse().ok()?;
        let mut value = whole.checked_mul(SCALE)?.checked_add(part)?;
        rest = &rest[end..];
        let mut scaled = false;
        while let Some(c) = rest.chars().next().filter(|&c| place(c) > 0) {
            // "3조"는 수이고 "3 조"의 "조"도 수로 본다.
            value = value.checked_mul(place(c))?;
            rest = &rest[c.len_utf8()..];
            scaled = true;
        }
        total = total.checked_add(value)?;
        let joined = scaled && rest.starts_with(is_digit);
        let next = scaled
            && rest.is_empty()
            && !words[last].paused
            && words.get(last + 1).is_some_and(|w| w.core.starts_with(is_digit));
        if next {
            last += 1;
            rest = words[last].core.as_str();
        } else if !joined {
            break;
        }
    }
    // "3 만 원"
    if rest.is_empty()
        && let Some(c) = words
            .get(last + 1)
            .filter(|_| !words[last].paused)
            .and_then(|w| w.core.chars().next())
            .filter(|&c| c == '만' || c == '억')
        && unit(&words[last + 1].core[c.len_utf8()..]).is_some()
    {
        last += 1;
        total = total.checked_mul(place(c))?;
        rest = &words[last].core[c.len_utf8()..];
    }
    Some(Read { value: if negative { -total } else { total }, last, rest, native: false, weak: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(text: &str) -> Vec<Value> {
        facts(&words(text)).into_iter().map(|fact| fact.value).collect()
    }

    #[test]
    fn a_value_does_not_cross_a_line() {
        let daily = Value::Day("매일");
        for list in [
            "오늘 할 일:\n- 2시에 회의",
            "오늘 할 일:\n2시에 회의",
            "할 일\n1. 3번 자료 고치기",
            "이번 주 일\n이력서 고치기",
        ] {
            assert!(!values(list).contains(&daily), "{list}");
        }
        assert!(values("약은 일 3회 드세요.").contains(&daily));
        // 연필로 "목록으로 정리해 줘"라고 시켰을 때의 답
        let said = "오늘 할 일은 2시에 회의하고 4시에 병원 가고 저녁에 장 보는 거야.";
        let answer = "오늘 할 일:\n- 2시에 회의하기\n- 4시에 병원 가기\n- 저녁에 장 보기";
        assert_eq!(super::super::check::check("목록으로 정리해 줘", said, answer, &[]), Ok(()));
    }

    #[test]
    fn the_same_value_is_read_from_every_way_of_writing_it() {
        for (a, b) in [
            ("세 시까지 와.", "3시까지 와 주세요."),
            ("세시반에 봐요.", "세 시 반에 봐요."),
            ("오후 두 시에 시작해요.", "14시에 시작해요."),
            ("십이월 이십사 일 오후 일곱 시 반이요.", "12월 24일 오후 7시 30분이요."),
            ("이억 삼천만 원 나왔어요.", "2억 3,000만 원입니다."),
            ("삼만 오천 원 보내 줘.", "3만 5천 원을 보내 주세요."),
            ("무게는 이 킬로그램이고 길이는 삼십 센티미터예요.", "무게 2kg, 길이 30cm"),
            ("불량률은 영 점 오 퍼센트예요.", "불량률은 0.5%예요."),
            ("참석자의 삼분의 이가 찬성했어요.", "참석자의 2/3가 찬성했어요."),
            ("영하 십 도까지 내려간대요.", "-10도까지 내려간대요."),
            ("비율은 삼 대 칠이에요.", "비율은 3:7이에요."),
            ("다섯 명이 와요.", "5명이 와요."),
            ("다음 주 화요일에 봐요.", "차주 화요일에 뵙겠습니다."),
        ] {
            assert!(!values(a).is_empty(), "{a}");
            assert_eq!(values(a), values(b), "{a} / {b}");
        }
    }

    #[test]
    fn a_different_value_is_told_apart() {
        for (a, b) in [
            ("세 시 반에 시작해요.", "3시에 시작해요."),
            ("오전 아홉 시까지 와.", "오후 9시까지 와."),
            ("두세 명만 더 오면 돼요.", "23명만 더 오면 돼요."),
            ("삼 대 칠로 나눠요.", "7 대 3으로 나눠요."),
            ("2억 3천만 원이에요.", "2억 3천 원이에요."),
            ("minsu.k@example.com으로 보내 줘.", "minsuk@example.com으로 보내 줘."),
            ("https://example.com/guide/v2 에서 봐요.", "https://example.com/guide 에서 봐요."),
            ("report_final_v3.pdf 보면 돼.", "report_final.pdf를 보세요."),
            ("영하 7도예요.", "7도예요."),
            ("010-1234-5678이에요.", "010-1234-5687이에요."),
        ] {
            assert_ne!(values(a), values(b), "{a} / {b}");
        }
    }

    #[test]
    fn other_words_are_not_values() {
        for text in [
            "이 분이 오셨어요.",
            "사 주세요.",
            "그 말 한 적 없어.",
            "네, 알겠습니다.",
            "이 일은 제가 해요.",
            "만약에 오면요.",
            "네 차를 타자.",
        ] {
            assert_eq!(values(text), [], "{text}");
        }
    }
}
