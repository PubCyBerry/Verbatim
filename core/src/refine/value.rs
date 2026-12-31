//! 수, 때, 장소, 사람을 나타내는 말. 스스로 고친 말이 같은 종류인지 보는 데와 숫자로 적는 데에 함께 쓴다.

use std::ops::Range;

use super::{
    Piece,
    doc::{Doc, Token},
    range::{self, One, has_owner, is_beside},
    words::{has_hangul, is_value_tail, may_end_clause, split_josa},
};

const DIGITS: [(char, u64); 10] =
    [('일', 1), ('이', 2), ('삼', 3), ('사', 4), ('오', 5), ('육', 6), ('륙', 6), ('칠', 7), ('팔', 8), ('구', 9)];

/// 한자어 숫자 한 글자.
pub fn digit(c: char) -> Option<u64> {
    DIGITS.iter().find(|(name, _)| *name == c).map(|(_, value)| *value)
}

pub fn is_sino(c: char) -> bool {
    matches!(c, '십' | '백' | '천' | '만' | '억' | '조') || digit(c).is_some()
}

/// 한자어 수를 읽는다. "이삼"처럼 자릿수 없이 이어진 수는 어림수이거나 번호이므로 읽지 않는다.
pub fn sino(text: &str) -> Option<u64> {
    let (mut total, mut section, mut ones) = (0u64, 0u64, None::<u64>);
    let (mut big, mut small) = (u64::MAX, u64::MAX);
    for c in text.chars() {
        if let Some(value) = digit(c) {
            if ones.replace(value).is_some() {
                return None;
            }
            continue;
        }
        let place = match c {
            '십' => 10,
            '백' => 100,
            '천' => 1000,
            '만' => 10_000,
            '억' => 100_000_000,
            '조' => 1_000_000_000_000,
            _ => return None,
        };
        if place < 10_000 {
            if place >= small {
                return None;
            }
            section += ones.take().unwrap_or(1) * place;
            small = place;
        } else {
            if place >= big {
                return None;
            }
            total += (section + ones.take().unwrap_or(0)).max(1) * place;
            (section, big, small) = (0, place, u64::MAX);
        }
    }
    Some(total + section + ones.unwrap_or(0)).filter(|&value| value > 0)
}

/// 고유어 수의 앞부분을 읽는다. 결과는 수와 나머지.
#[rustfmt::skip]
pub fn native(text: &str) -> Option<(u64, &str)> {
    const TENS: [(&str, u64); 9] = [
        ("스물", 20), ("서른", 30), ("마흔", 40), ("쉰", 50), ("예순", 60), ("일흔", 70), ("여든", 80), ("아흔", 90),
        ("열", 10),
    ];
    const ONES: [(&str, u64); 9] = [
        ("다섯", 5), ("여섯", 6), ("일곱", 7), ("여덟", 8), ("아홉", 9), ("한", 1), ("두", 2), ("세", 3), ("네", 4),
    ];
    let take = |table: &[(&str, u64)], text: &str| {
        table.iter().find(|(name, _)| text.starts_with(name)).map(|&(name, value)| (value, name.len()))
    };
    if let Some(rest) = text.strip_prefix("스무") {
        return Some((20, rest));
    }
    let (tens, at) = take(&TENS, text).unwrap_or((0, 0));
    let (ones, len) = take(&ONES, &text[at..]).unwrap_or((0, 0));
    (tens + ones > 0).then(|| (tens + ones, &text[at + len..]))
}

/// 만, 억마다 나눠 적은 금액. 천으로 나누어떨어지면 "천"까지 말로 적는다. "3만 8,400", "2만 5천"
fn grouped(value: u64) -> String {
    let places = [(1_000_000_000_000, "조"), (100_000_000, "억"), (10_000, "만"), (1, "")];
    let part = |(place, name): (u64, &str)| {
        let part = value / place % 10_000;
        let digits = if part.is_multiple_of(1000) { format!("{}천", part / 1000) } else { commas(&part.to_string()) };
        (part > 0).then(|| digits + name)
    };
    places.into_iter().filter_map(part).collect::<Vec<_>>().join(" ")
}

pub fn commas(digits: &str) -> String {
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 단위를 숫자 뒤에 적을 때 지킬 것.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// 시각의 시.
    Hour,
    /// 시간의 길이.
    Hours,
    Minute,
    /// 고유어 수로 세는 단위. 열보다 작은 수는 말한 대로 둔다.
    Count,
    /// 한자어 수로 읽는 단위.
    Sino,
    /// 한자어 수로 읽지만 한 글자 수에서는 다른 말과 겹치는 단위. 열 이상일 때만 숫자로 적는다.
    Large,
    /// 한자어 수로 읽는 순위나 차례. 다른 낱말과 겹치는 것이 많아 "십오 위"나 "삼 위"처럼 틀림없는 것만 숫자로 적는다.
    Rank,
    /// 고유어 수로 세지만 열까지는 말한 대로 두는 것이 자연스러운 단위. "세 군데"와 "15군데"
    Many,
    Money,
    Month,
    Day,
}

pub struct Unit {
    name: &'static str,
    written: &'static str,
    usage: Use,
    /// 붙여 말한 한 글자 수나 "이"가 앞에 있어도 다른 말과 겹치지 않는지 여부.
    clear: bool,
}

const fn unit(name: &'static str, usage: Use) -> Unit {
    Unit { name, written: name, usage, clear: false }
}

/// 다른 말과 겹치지 않는 단위.
const fn clear(name: &'static str, written: &'static str) -> Unit {
    Unit { name, written, usage: Use::Sino, clear: true }
}

const PERCENT: usize = 1;

/// 이름이 다른 단위의 이름으로 시작하는 단위는 그 단위보다 앞에 있어야 한다. "시간"을 "시"로 읽지 않는다.
static UNITS: [Unit; 135] = [
    clear("퍼센트포인트", "%p"),
    clear("퍼센트", "%"),
    clear("밀리미터", "mm"),
    clear("센티미터", "cm"),
    clear("킬로미터", "km"),
    clear("킬로그램", "kg"),
    clear("밀리그램", "mg"),
    clear("킬로헤르츠", "kHz"),
    clear("메가헤르츠", "MHz"),
    clear("기가헤르츠", "GHz"),
    clear("헤르츠", "Hz"),
    clear("밀리파스칼", "mPa"),
    clear("헥토파스칼", "hPa"),
    clear("킬로파스칼", "kPa"),
    clear("메가파스칼", "MPa"),
    clear("킬로와트시", "kWh"),
    clear("킬로와트", "kW"),
    clear("밀리암페어", "mA"),
    clear("데시벨", "dB"),
    clear("인치", "인치"),
    clear("킬로바이트", "KB"),
    clear("기가바이트", "GB"),
    clear("메가바이트", "MB"),
    clear("테라바이트", "TB"),
    clear("밀리리터", "mL"),
    clear("리터", "L"),
    clear("와트", "W"),
    clear("포인트", "포인트"),
    clear("미터", "m"),
    clear("그램", "g"),
    clear("페이지", "페이지"),
    clear("개월", "개월"),
    clear("호선", "호선"),
    clear("인분", "인분"),
    clear("학년", "학년"),
    clear("교시", "교시"),
    clear("주일", "주일"),
    clear("분기", "분기"),
    clear("킬로", "킬로"),
    clear("센티", "센티"),
    clear("밀리", "밀리"),
    clear("기가", "기가"),
    clear("메가", "메가"),
    clear("테라", "테라"),
    clear("칼로리", "칼로리"),
    clear("볼트", "볼트"),
    clear("나노", "나노"),
    clear("픽셀", "픽셀"),
    clear("주년", "주년"),
    clear("년대", "년대"),
    clear("년차", "년차"),
    clear("회차", "회차"),
    clear("단계", "단계"),
    clear("호실", "호실"),
    clear("번지", "번지"),
    clear("번길", "번길"),
    clear("학점", "학점"),
    clear("연승", "연승"),
    clear("연패", "연패"),
    clear("관왕", "관왕"),
    clear("성급", "성급"),
    clear("인승", "인승"),
    clear("인실", "인실"),
    clear("차선", "차선"),
    unit("인용", Use::Sino),
    unit("세대", Use::Sino),
    unit("주차", Use::Sino),
    unit("일차", Use::Sino),
    unit("박스", Use::Count),
    unit("상자", Use::Count),
    unit("켤레", Use::Count),
    unit("봉지", Use::Count),
    unit("묶음", Use::Count),
    unit("세트", Use::Count),
    unit("조각", Use::Count),
    unit("송이", Use::Count),
    unit("그루", Use::Count),
    unit("바퀴", Use::Count),
    unit("가지", Use::Many),
    unit("군데", Use::Many),
    unit("차례", Use::Many),
    Unit { written: "%", ..unit("프로", Use::Sino) },
    unit("달러", Use::Money),
    unit("유로", Use::Money),
    unit("위안", Use::Money),
    unit("원", Use::Money),
    unit("엔", Use::Money),
    unit("시간", Use::Hours),
    unit("시", Use::Hour),
    unit("분", Use::Minute),
    unit("초", Use::Sino),
    unit("년", Use::Sino),
    unit("월", Use::Month),
    unit("일", Use::Day),
    unit("층", Use::Sino),
    unit("번", Use::Sino),
    unit("주", Use::Sino),
    unit("박", Use::Sino),
    unit("호", Use::Large),
    unit("쪽", Use::Large),
    unit("도", Use::Large),
    unit("세", Use::Large),
    unit("점", Use::Large),
    unit("회", Use::Large),
    unit("평", Use::Large),
    unit("마리", Use::Count),
    unit("사람", Use::Count),
    unit("명", Use::Count),
    unit("개", Use::Count),
    unit("살", Use::Count),
    unit("잔", Use::Count),
    unit("병", Use::Count),
    unit("권", Use::Count),
    unit("장", Use::Count),
    unit("대", Use::Count),
    unit("배", Use::Count),
    unit("통", Use::Count),
    unit("줄", Use::Count),
    unit("칸", Use::Count),
    unit("팀", Use::Count),
    unit("곡", Use::Count),
    unit("판", Use::Count),
    unit("곳", Use::Many),
    unit("위", Use::Rank),
    unit("등", Use::Rank),
    unit("급", Use::Rank),
    unit("반", Use::Rank),
    unit("동", Use::Rank),
    unit("편", Use::Rank),
    unit("화", Use::Rank),
    unit("기", Use::Rank),
    unit("차", Use::Rank),
    unit("부", Use::Rank),
    unit("단", Use::Rank),
    unit("강", Use::Rank),
];

/// 돈을 세는 단위인지 여부.
pub fn is_money(name: &str) -> bool {
    UNITS.iter().any(|unit| unit.name == name && unit.usage == Use::Money)
}

/// 돈의 단위로 시작하는 글인지 여부. "원을"
pub fn starts_with_money(text: &str) -> bool {
    split_unit(text).is_some_and(|(unit, _)| unit.usage == Use::Money)
}

/// 단위로 시작하는 글을 단위와 그 뒤의 조사로 나눈다.
pub fn split_unit(text: &str) -> Option<(&'static Unit, &str)> {
    UNITS
        .iter()
        .find_map(|unit| text.strip_prefix(unit.name).filter(|rest| is_value_tail(rest)).map(|rest| (unit, rest)))
}

/// 단위로 끝나는 글을 그 앞의 글과 단위로 나눈다. "두 개"를 붙여 적은 "두개"
pub fn unit_name(text: &str) -> Option<(&str, &'static str)> {
    let (at, unit) = text.char_indices().find_map(|(at, _)| {
        let unit = UNITS.iter().find(|unit| text[at..].strip_prefix(unit.name).is_some_and(is_value_tail))?;
        Some((at, unit.name))
    })?;
    Some((&text[..at], unit))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Spoken {
    Digits,
    Sino,
    Native,
}

/// 수와 단위.
pub struct Measure {
    /// 차지하는 토큰의 수.
    pub len: usize,
    unit: &'static Unit,
    /// 단위 뒤에 붙은 조사.
    rest: String,
    value: u64,
    spoken: Spoken,
    /// 말한 그대로의 수.
    number: String,
    /// 수와 단위가 한 토큰에 있는지 여부.
    joined: bool,
}

/// `at`에서 시작하는 수와 단위.
pub fn measure(tokens: &[Token], at: usize) -> Option<Measure> {
    let first = &*tokens[at].core;
    let start = first.chars().next()?;
    if is_beside(tokens, at) {
        return None;
    }
    if is_sino(start)
        && let Some(found) = sino_measure(tokens, at)
    {
        return Some(found);
    }
    // 고유어 수의 첫 글자가 아니면 표를 훑지 않는다.
    let counts = matches!(
        start,
        '한' | '두' | '세' | '네' | '다' | '여' | '일' | '아' | '열' | '스' | '서' | '마' | '쉰' | '예'
    );
    if !counts && !start.is_ascii_digit() {
        return None;
    }
    let (value, spoken, number, rest) = if start.is_ascii_digit() {
        let written = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '만' | '천' | '백' | '억');
        let (number, rest) = first.split_at(first.find(|c| !written(c)).unwrap_or(first.len()));
        (number.parse().unwrap_or(0), Spoken::Digits, number, rest)
    } else {
        let (value, rest) = native(first)?;
        (value, Spoken::Native, &first[..first.len() - rest.len()], rest)
    };
    let make = |len, unit: &'static Unit, rest: &str| {
        // "두부", "세차", "한강"은 센 수가 아니다. 순위와 차례는 한자어 수로 읽는다.
        if spoken == Spoken::Native && unit.usage == Use::Rank {
            return None;
        }
        let (rest, number) = (rest.to_owned(), number.to_owned());
        Some(Measure { len, unit, rest, value, spoken, number, joined: len == 1 })
    };
    if !rest.is_empty() {
        let (unit, rest) = split_unit(rest)?;
        let verb = spoken == Spoken::Native && matches!(value, 2 | 3) && unit.usage == Use::Hour;
        if verb && !tells_time(rest, at.checked_sub(1).map(|before| &tokens[before])) {
            return None;
        }
        return make(1, unit, rest);
    }
    if spoken == Spoken::Digits && tokens[at].tail.starts_with('%') {
        return make(1, &UNITS[PERCENT], "");
    }
    let next = tokens.get(at + 1).filter(|_| tokens[at].tail.is_empty())?;
    let (unit, rest) = split_unit(&next.core)?;
    make(2, unit, rest)
}

/// 붙여 쓴 "두시", "세시"가 시각인지 여부. "넣어 두시면", "힘이 세시네요"의 "시"는 상대를 높이는 말이다.
///
/// "두시면 될까요"처럼 어느 쪽인지 알 수 없으면 시각으로 보지 않는다. 말한 대로 남을 뿐이다.
pub fn tells_time(rest: &str, before: Option<&Token>) -> bool {
    #[rustfmt::skip]
    const AFTER: [&str; 20] = [
        "에", "쯤", "까지", "부터", "경", "반", "정각", "전", "후", "이", "인", "입", "예", "야", "로", "만", "가", "보다", "마다",
        "하고",
    ];
    rest.is_empty()
        || AFTER.iter().any(|end| rest.starts_with(end))
        || before.is_some_and(|t| t.among(&["오전", "오후", "새벽", "낮", "밤"]))
}

/// 앞에 있는 한자어 수와, 그 뒤에 붙은 말. "이로"
pub fn leading(core: &str) -> Option<(u64, &str)> {
    let ends = core.char_indices().take_while(|(_, c)| is_sino(*c)).map(|(at, c)| at + c.len_utf8());
    ends.collect::<Vec<_>>().into_iter().rev().find_map(|end| {
        let (number, rest) = core.split_at(end);
        is_value_tail(rest).then_some((sino(number)?, rest))
    })
}

fn sino_measure(tokens: &[Token], at: usize) -> Option<Measure> {
    // "할 일 십 이 개"의 "일"은 수가 아니다.
    if tokens[at].is("일") && has_owner(tokens, at) {
        return None;
    }
    let mut number = String::new();
    for i in at..tokens.len() {
        let core = &*tokens[i].core;
        let make = |number: &str, unit: &'static Unit, rest: &str, joined: bool| {
            // "사기", "이동", "오등"
            if unit.usage == Use::Rank && joined && number.chars().count() == 1 {
                return None;
            }
            let (rest, value) = (rest.to_owned(), sino(number)?);
            Some(Measure {
                len: i + 1 - at,
                unit,
                rest,
                value,
                spoken: Spoken::Sino,
                number: number.to_owned(),
                joined,
            })
        };
        let unit_at = |i: usize| tokens.get(i).and_then(|t| split_unit(&t.core));
        // "이십 일 일에", "이십 일 층"의 앞에 있는 "일"은 단위가 아니라 수다.
        let one = match core == "일" && number.ends_with(['십', '백', '천', '만']) {
            true => range::one(tokens, at, i),
            false => One::Day,
        };
        if one == One::Either {
            return None;
        }
        if !number.is_empty()
            && let Some((unit, rest)) = split_unit(core)
            && one == One::Day
            && let Some(found) = make(&number, unit, rest, false)
        {
            return Some(found);
        }
        let whole = core.chars().all(is_sino);
        if !(whole && tokens[i].tail.is_empty() && unit_at(i + 1).is_some()) {
            // 수와 단위가 붙은 토큰. 수를 되도록 길게 읽는다.
            let run = core.char_indices().take_while(|(_, c)| is_sino(*c)).map(|(at, c)| at + c.len_utf8());
            for end in run.collect::<Vec<_>>().into_iter().rev() {
                if let Some((unit, rest)) = split_unit(&core[end..])
                    && let Some(found) = make(&[&number, &core[..end]].concat(), unit, rest, true)
                {
                    return Some(found);
                }
            }
        }
        if !whole || !tokens[i].tail.is_empty() {
            return None;
        }
        number += core;
        sino(&number)?;
    }
    None
}

/// 앞에 있는 말이 기간이나 정도임을 알려 주는 말. "이 년 전"의 "이"는 가리키는 말이 아니라 수다.
#[rustfmt::skip]
const SPANS: [&str; 17] = [
    "전", "뒤", "후", "동안", "간", "만에", "정도", "이상", "이내", "안에", "전에", "뒤에", "후에", "째", "동안은", "내내",
    "앞으로",
];

impl Unit {
    /// 소수로 셀 수 있는 단위인지 여부.
    pub fn divides(&self) -> bool {
        matches!(self.usage, Use::Sino | Use::Large | Use::Money | Use::Hours) && self.name != "점"
    }

    /// 숫자 바로 뒤에 적는 표기.
    pub fn symbol(&self) -> &'static str {
        self.written
    }
}

impl Measure {
    /// 숫자로 적은 말. 다른 뜻일 수 있거나 말한 대로 두는 것이 자연스러우면 `None`.
    pub fn written(&self, tokens: &[Token], at: usize) -> Option<String> {
        let last = at + self.len - 1;
        let next = tokens.get(last + 1).filter(|_| tokens[last].tail.is_empty());
        let before = at.checked_sub(1).map(|i| &tokens[i]).filter(|t| t.tail.is_empty());
        // "몇 만 원"의 "만"은 정확한 수가 아니다.
        if before.is_some_and(|t| t.among(&["몇", "수", "여러", "수십", "몇십"])) {
            return None;
        }
        // "이 천 원짜리"는 이천 원일 수도 있고 "이" 천 원일 수도 있다.
        if self.spoken == Spoken::Sino
            && before.is_some_and(|t| t.is("이"))
            && self.number.starts_with(['십', '백', '천', '만'])
            && self.unit.usage == Use::Money
        {
            return None;
        }
        let number = match self.spoken {
            Spoken::Digits => {
                let plain = self.number.bytes().all(|b| b.is_ascii_digit()) && self.number.len() >= 4;
                if plain && !self.is_label() { commas(&self.number) } else { self.number.clone() }
            }
            Spoken::Native => self.native_fits(before, next).then(|| self.value.to_string())?,
            Spoken::Sino if !self.sino_fits(tokens, at, before, next) => return None,
            Spoken::Sino if self.is_label() => self.value.to_string(),
            Spoken::Sino if self.unit.usage == Use::Money => grouped(self.value),
            // "만 명"처럼 만 단위로 말한 수는 말한 대로 둔다.
            Spoken::Sino if self.value.is_multiple_of(10_000) => return None,
            Spoken::Sino => commas(&self.value.to_string()),
        };
        let gap = if number.ends_with(['만', '억', '조', '천', '백']) { " " } else { "" };
        Some(format!("{number}{gap}{}{}", self.unit.written, self.rest))
    }

    pub fn name(&self) -> &'static str {
        self.unit.name
    }

    pub fn rest(&self) -> &str {
        &self.rest
    }

    pub fn value(&self) -> u64 {
        self.value
    }

    /// 이미 숫자로 적힌 수인지 여부.
    pub fn is_written(&self) -> bool {
        self.spoken == Spoken::Digits
    }

    pub fn is_native(&self) -> bool {
        self.spoken == Spoken::Native
    }

    /// 크기가 아니라 이름처럼 쓰는 수인지 여부. 쉼표를 넣지 않는다.
    fn is_label(&self) -> bool {
        matches!(self.unit.name, "년" | "년대" | "호" | "호실" | "번" | "번지" | "번길" | "동" | "페이지" | "쪽")
    }

    /// 말한 그대로 한글로 적힌 한자어 수인지 여부.
    pub fn is_sino(&self) -> bool {
        self.spoken == Spoken::Sino
    }

    /// 다른 낱말이 우연히 수로 읽힌 것이 아닌지 여부. "오세요"는 5세가 아니다.
    pub fn is_spaced(&self) -> bool {
        !self.joined || self.number.chars().count() > 1
    }

    /// "한 시간", "두 시간"인지 여부. 뒤에 "반"이 없으면 말한 대로 둔다.
    pub fn is_short(&self) -> bool {
        self.unit.usage == Use::Hours && self.spoken == Spoken::Native && self.value < 3
    }

    fn native_fits(&self, before: Option<&Token>, next: Option<&Token>) -> bool {
        let next_is = |starts: &[&str]| next.is_some_and(|t| starts.iter().any(|start| t.key.starts_with(start)));
        match self.unit.usage {
            // "한 시가 급하다", "한 시도 쉬지 않고"는 시각이 아니다.
            Use::Hour => {
                let idle = self.value == 1 && (self.joined || self.rest == "도" || next_is(&["급", "바쁘"]));
                self.value <= 12 && !idle && !next_is(&["풍속"])
            }
            // "네 시간"은 "네, 시간"이나 "너의 시간"일 수 있다.
            Use::Hours => {
                self.value != 4
                    || next.is_some_and(|t| t.among(&SPANS))
                    || before.is_some_and(|t| t.among(&["약", "한", "총", "하루"]))
            }
            // "열 개라도"는 관용구이고, "열병", "열대"처럼 붙여 쓴 말은 다른 낱말이다.
            Use::Count => {
                // "세 배 드리러"의 "배"는 절이다.
                let bow = self.unit.name == "배" && next_is(&["드", "올", "하"]);
                // "네 살이 부드러워"의 "살"은 나이가 아니다.
                let aged = next_is(&["되", "된", "될", "돼", "됐", "넘", "지"]);
                let skin = self.unit.name == "살"
                    && self.value == 4
                    && (matches!(self.rest.as_str(), "을" | "은" | "만") || self.rest == "이" && !aged);
                let idiom = bow || skin || self.rest.ends_with('도') || self.unit.name == "살" && next_is(&["버릇"]);
                // "네 개"는 "너의 개"일 수 있다. 바로 앞에 센 물건이 있으면 수다. "건전지 네 개"
                let noun = |t: &Token| has_hangul(&t.key) && split_josa(&t.key).1.is_empty() && !may_end_clause(&t.key);
                let owned = matches!(
                    self.unit.name,
                    "개" | "병"
                        | "대"
                        | "배"
                        | "통"
                        | "잔"
                        | "줄"
                        | "칸"
                        | "팀"
                        | "곡"
                        | "박스"
                        | "상자"
                        | "세트"
                        | "조각"
                );
                let yours = self.value == 4 && owned && !before.is_some_and(noun);
                let apart = !self.joined || matches!(self.unit.name, "명" | "살" | "개");
                // 사람을 세는 말은 한글로 둔다.
                self.value >= 3 && apart && !idiom && !yours && self.unit.name != "사람"
            }
            // "열 번 찍어", "세 군데", "열두 번도 더"는 말한 대로 둔다.
            Use::Many => self.value > 10 && !self.rest.ends_with('도'),
            Use::Sino if self.unit.name == "번" => self.value > 10 && !self.rest.ends_with('도'),
            // 사람을 높여 세는 "분". "네 분"은 한글로 둔다.
            Use::Minute => self.value > 10,
            _ => false,
        }
    }

    fn sino_fits(&self, tokens: &[Token], at: usize, before: Option<&Token>, next: Option<&Token>) -> bool {
        let Unit { name, usage, clear, .. } = *self.unit;
        let first = &*tokens[at].core;
        let single = self.number.chars().count() == 1;
        let spans = next.is_some_and(|t| t.among(&SPANS));
        let next_is = |starts: &[&str]| next.is_some_and(|t| starts.iter().any(|start| t.key.starts_with(start)));
        let dated = matches!(self.rest.as_str(), "" | "에" | "에는" | "부터" | "까지" | "입니다" | "이에요" | "날");
        // "조 원"은 이름일 수 있고, "만 이십 세", "만 오 년"의 "만"은 수가 아니다. "만 오천 명"의 "만"은 수다.
        let full = first == "만" && matches!(name, "세" | "살" | "년" | "개월" | "주" | "주일" | "일" | "시간");
        let team = (at..at + self.len).any(|i| tokens[i].is("조"));
        if matches!(self.number.as_str(), "조" | "억") || team || full && self.len > 2 && self.value % 10_000 < 1000 {
            return false;
        }
        // "일주일"은 말한 대로 적고, "삼십일도"는 "30일도"일 수 있다.
        if name == "주일" && (self.value == 1 || self.joined && matches!(self.value, 2 | 4))
            || name == "도" && self.joined && self.number.ends_with('일')
        {
            return false;
        }
        // "이 십 오 분"처럼 한 글자씩 띄어 적은 수의 "이"는 가리키는 말이 아니다. "이 십 분"과 "이 십오 분"은 어느 쪽인지 알 수 없다.
        let placed = tokens.get(at + 1).is_some_and(|t| t.among(&["십", "백", "천", "만", "억"]));
        let spaced = first == "이" && placed && self.number.chars().filter(|&c| digit(c).is_some()).count() > 1;
        // "삼", "육", "칠"만 띄어 말하면 수 말고 다른 뜻이 없다. "사 주세요", "오 위", "팔 위에"와 다르다.
        let sure = !self.joined && matches!(self.number.as_str(), "삼" | "육" | "칠");
        // "이 배 늘었어요"의 "이 배"는 두 배다.
        #[rustfmt::skip]
        let grows = name == "배" && next_is(&[
            "늘", "증가", "커", "크", "넘", "빨라", "빠르", "많", "비싸", "올라", "올랐", "오르", "성장", "뛰", "뛴", "차이", "이상", "가까이", "정도",
        ]);
        match usage {
            Use::Many => return false,
            Use::Rank => {
                // "만화", "백반", "천기"처럼 큰 수의 이름만 있으면 다른 낱말이다.
                let exact = self.number.chars().any(|c| digit(c).is_some());
                let listed = name == "등" && before.is_some_and(|t| sino(&t.key).is_some());
                let large = (10..1000).contains(&self.value) && (exact || !self.joined && self.value < 1000 && single);
                // "사 학년 이 반"
                let class = name == "반" && before.is_some_and(|t| t.core.ends_with("학년"));
                return (large || sure || class) && !listed;
            }
            // "이십 대 중반"은 나이이고, "사십 대 일"은 비율이다.
            Use::Count if name == "대" => {
                let ratio = next.is_some_and(|t| leading(&t.core).is_some());
                return self.value < 100 && self.value.is_multiple_of(10) && !ratio;
            }
            // "오월 이 일 때문에"의 "이 일"은 가리키는 말이다.
            Use::Day if first == "이" && next_is(&["때문", "덕분"]) => return false,
            Use::Day if before.is_some_and(|t| t.core.ends_with('월') || t.core.ends_with("일부터")) => {
                return self.value <= 31 && (first != "이" || dated || spaced);
            }
            // "오 박 육 일"
            Use::Day if before.is_some_and(|t| t.core.ends_with('박')) => return self.value <= 31,
            Use::Day => return self.value >= 10 && !single && (spans || !self.joined && self.value <= 31),
            // "이월"은 금액을 넘긴다는 뜻일 수 있고, "오월의 신부"는 말한 대로 적는다.
            Use::Month => {
                let day = next.is_some_and(|t| {
                    t.core.starts_with(|c: char| is_sino(c) || c.is_ascii_digit())
                        || t.among(&["초", "말", "중순", "초에", "말에"])
                });
                let year = before.is_some_and(|t| t.core.ends_with('년') || t.among(&["올해", "작년"]));
                return self.value <= 12
                    && dated
                    && !next_is(&["칠석"])
                    && (day || year || self.value != 2 && !self.rest.is_empty());
            }
            _ => {}
        }
        // "이 분", "이 페이지"의 "이"는 가리키는 말일 수 있다.
        if first == "이" && !spaced {
            // "이 밀리그램이라는 단위는 뭐예요?"
            if self.rest.ends_with("라는") || next_is(&["무슨", "뭐", "무엇", "뜻"]) {
                return false;
            }
            // "이 주에 한 번"
            let weekly = name == "주" && self.rest == "에" && next_is(&["한", "두", "세"]);
            let number = match name {
                "개월" | "인분" | "퍼센트" | "킬로미터" | "킬로그램" => true,
                "번" => numbered(tokens, at),
                "박" => next.is_some_and(|t| t.core.starts_with(is_sino)),
                "분" => before.is_some_and(|t| t.core.ends_with('시')) && matches!(self.rest.as_str(), "" | "에"),
                "층" => spans || before.is_some_and(|t| t.is("지하")),
                "배" => grows,
                "반" => before.is_some_and(|t| t.core.ends_with("학년")),
                // "일 호실은 부모님, 이 호실은 우리"의 앞의 것은 이미 숫자로 적었다.
                _ => {
                    spans || weekly || {
                        let one = format!("1{}", self.unit.written);
                        let start = (0..at).rev().take(8).take_while(|&i| !tokens[i].ends()).last().unwrap_or(at);
                        tokens[start..at].iter().any(|t| t.core.strip_prefix(&one).is_some_and(is_value_tail))
                    }
                }
            };
            if self.len != 2 && name != "박" || !number {
                return false;
            }
            if matches!(name, "주" | "배") {
                return true;
            }
        }
        // "이박 삼일"
        let nights = name == "박" && next.is_some_and(|t| t.core.starts_with(is_sino) && t.core.contains('일'));
        // "이장", "만원 버스"처럼 붙여 쓴 짧은 말은 다른 낱말이다.
        // "삼년", "오분"은 다른 낱말과 겹치지 않는다. "이년", "사분", "이번"과 다르다.
        let plain = match name {
            "년" => matches!(self.value, 3..=10),
            "분" => matches!(self.value, 3 | 5..=8),
            // "오초를 다투다"
            "초" => matches!(self.value, 3 | 6..=8 | 10),
            "번" => matches!(self.value, 3 | 6..=8 | 10),
            "주일" => true,
            _ => false,
        };
        if self.joined && self.len == 1 && single && !clear && name != "층" && !nights && !plain {
            return false;
        }
        // "이단계에서", "이차선"의 "이"는 가리키는 말일 수 있고, "구 세대"는 새 세대의 반대다.
        let points =
            self.number == "이" && self.joined && matches!(name, "단계" | "차선" | "회차" | "호실" | "번지" | "번길");
        if points || self.number == "구" && name == "세대" {
            return false;
        }
        // "백 번 양보해서", "천 년의 사랑"은 정확한 수가 아니다.
        let vague = single && self.value > 10;
        match name {
            "번" => return !vague,
            "년" => return !vague && !next_is(&["감수", "강산", "고개"]),
            // "사 주세요"와 겹치지 않게 뒤에 기간이 와야 한다.
            "주" => return sure || self.value >= 10 && !single || spans || matches!(self.rest.as_str(), "간" | "차"),
            // "삼 분의 일"은 분수이고, "오 분이", "오 분께"는 사람일 수 있고, "십 분 이해"는 관용구다.
            "분" => {
                let after_hour = before.is_some_and(|t| t.core.ends_with('시'));
                let people = matches!(self.rest.as_str(), "이" | "은" | "도") || self.rest.starts_with('께');
                return self.rest != "의" && (after_hour || !people) && !next_is(&["이해", "공감", "발휘"]);
            }
            "장" | "통" | "줄" => return false,
            "배" if grows => return true,
            _ => {}
        }
        // "사 십 이 점 일 구 오"의 "점"은 점수가 아니다.
        let lone = |at: usize| tokens.get(at).is_some_and(|t| sino(&t.core).is_some_and(|value| value < 10));
        if name == "점" && next.is_some() && lone(at + self.len) && {
            let after = at + self.len + 1;
            lone(after) || tokens.get(after).is_some_and(|t| split_unit(&t.core).is_some())
        } {
            return false;
        }
        match usage {
            Use::Count => self.value >= 10 || sure && matches!(name, "배" | "권"),
            Use::Money | Use::Hours => self.value >= 10,
            // "삼 점 일 운동"의 "점"은 점수가 아니다.
            Use::Large => (self.value >= 10 || sure && name != "점") && !vague,
            Use::Hour => (13..=24).contains(&self.value),
            _ => true,
        }
    }
}

/// "이 번"이 "이번"이 아니라 번호인지 여부. "일 번, 이 번"처럼 바로 이어 말했거나 "일 번 문제", "이 번 문제"처럼 말했을 때만 번호로 본다.
fn numbered(tokens: &[Token], at: usize) -> bool {
    /// 번호의 값, 그다음 자리, "번" 뒤에 붙은 말.
    fn label<'a>(tokens: &'a [Token], at: usize) -> Option<(u64, usize, &'a str)> {
        let key = tokens.get(at)?.key.as_str();
        let digits = key.bytes().take_while(u8::is_ascii_digit).count();
        let found = if digits > 0 {
            (key[..digits].parse().ok()?, at + 1, key[digits..].strip_prefix('번')?)
        } else {
            (sino(key).filter(|_| tokens[at].tail.is_empty())?, at + 2, tokens.get(at + 1)?.key.strip_prefix('번')?)
        };
        is_value_tail(found.2).then_some(found)
    }
    // 번호가 꾸미는 명사. "일 번 문제와"의 "문제"
    let noun = |end: usize, rest: &str| {
        let next = tokens.get(end).filter(|_| rest.is_empty() && tokens[end - 1].tail.is_empty())?;
        label(tokens, end).is_none().then(|| split_josa(&next.key).0)
    };
    let Some((_, end, rest)) = label(tokens, at) else { return false };
    let this = noun(end, rest);
    let start = (0..at).rev().take(12).take_while(|&i| !tokens[i].ends()).last().unwrap_or(at);
    let first = (start..at).rev().find_map(|i| label(tokens, i).filter(|(value, ..)| *value == 1));
    first.is_some_and(|(_, first_end, first_rest)| {
        let other = noun(first_end, first_rest);
        // "일 번 창구, 이 번 창구"와 "일 번, 이 번"
        let beside = first_end + usize::from(other.is_some()) == at && other == this;
        let listed = matches!(this, Some("문제" | "항목" | "번호" | "질문" | "문항")) && other == this;
        beside && !rest.starts_with('에') || listed
    })
}

/// 값의 종류. 고친 말이 같은 종류인지 비교하는 데 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rank {
    Week,
    Month,
    Day,
    /// 오전과 오후, 아침과 저녁.
    HalfDay,
    Hour,
    Minute,
    /// 단위가 있는 수.
    Of(&'static str),
    /// 단위가 없는 수.
    Number,
    City,
    /// 끝이 같은 장소. "강남역"과 "역삼역"
    Place(&'static str),
    Person,
}

impl Rank {
    /// 큰 단위부터 센 순서. 때가 아니면 `None`.
    pub fn order(self) -> Option<u8> {
        Some(match self {
            Self::Week => 0,
            Self::Month => 1,
            Self::Day => 2,
            Self::HalfDay => 3,
            Self::Hour => 4,
            Self::Minute => 5,
            _ => return None,
        })
    }
}

/// 값 하나와 그 자리.
#[derive(Clone, Debug)]
pub struct Part {
    pub rank: Rank,
    pub range: Range<usize>,
    /// 뒤에 붙은 조사.
    pub josa: String,
    /// 수의 크기. 때, 장소, 사람이면 `None`.
    pub value: Option<u64>,
}

#[rustfmt::skip]
const DAYS: [&str; 20] = [
    "오늘", "내일", "모레", "글피", "어제", "그저께", "그제", "월요일", "화요일", "수요일", "목요일", "금요일", "토요일",
    "일요일", "주말", "평일", "월욜", "화욜", "금욜", "내일모레",
];
const HALVES: [&str; 8] = ["오전", "오후", "아침", "점심", "저녁", "새벽", "밤", "낮"];
#[rustfmt::skip]
const CITIES: [&str; 53] = [
    "서울", "부산", "대구", "인천", "광주", "대전", "울산", "세종", "수원", "성남", "분당", "판교", "제주", "제주도",
    "강남", "홍대", "잠실", "신촌", "종로", "여의도", "용산", "전주", "강릉", "경주", "춘천", "청주", "천안", "일산",
    "도쿄", "오사카", "뉴욕", "런던", "파리", "베이징", "합정", "성수", "이태원", "건대", "압구정", "망원", "연남", "명동",
    "광화문", "여수", "속초", "포항", "창원", "마포", "영등포", "송파", "노원", "을지로", "목동",
];
#[rustfmt::skip]
const PLACES: [&str; 21] = [
    "역", "출구", "공항", "병원", "회의실", "카페", "센터", "빌딩", "대학교", "구청", "시장", "호텔", "식당", "지점",
    "캠퍼스", "정류장", "터미널", "도서관", "공원", "마트", "아파트",
];
#[rustfmt::skip]
const TITLES: [&str; 17] = [
    "대리", "과장", "차장", "부장", "팀장", "실장", "이사", "사장", "대표", "교수", "선생님", "선배", "매니저", "책임",
    "선임", "수석", "씨",
];
#[rustfmt::skip]
const ENGLISH_DAYS: [&str; 10] = [
    "today", "tomorrow", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "tonight",
];
#[rustfmt::skip]
const MONTHS: [&str; 12] = [
    "january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november",
    "december",
];
#[rustfmt::skip]
const ENGLISH_CITIES: [&str; 14] = [
    "seoul", "busan", "boston", "chicago", "london", "paris", "tokyo", "seattle", "austin", "denver", "berlin",
    "dallas", "singapore", "toronto",
];

pub fn is_month(key: &str) -> bool {
    MONTHS.contains(&key)
}

/// `at`에서 시작하는 값.
pub fn part(tokens: &[Token], at: usize) -> Option<Part> {
    let token = &tokens[at];
    let core = &*token.core;
    let starts_with_digit = core.starts_with(|c: char| c.is_ascii_digit());
    let make = |rank, len, josa: &str| Some(Part { rank, range: at..at + len, josa: josa.to_owned(), value: None });
    if core.is_ascii() {
        if core.is_empty() {
            return None;
        }
        if let Some((rank, len)) = english(tokens, at) {
            return make(rank, len, "");
        }
        if !starts_with_digit {
            return None;
        }
    }
    let next = tokens.get(at + 1).filter(|_| token.tail.is_empty());
    // "이번"은 "이 번"이라는 수로도 읽히므로 먼저 본다.
    if token.among(&["다음", "이번", "지난", "저번", "다다음"])
        && let Some(rest) = next.and_then(|t| t.key.strip_prefix('주')).filter(|rest| is_value_tail(rest))
    {
        return make(Rank::Week, 2, rest);
    }
    if let Some(found) = measure(tokens, at) {
        let rank = match found.unit.usage {
            Use::Hour if found.value <= 24 => Rank::Hour,
            Use::Minute => Rank::Minute,
            Use::Month => Rank::Month,
            Use::Day => Rank::Day,
            _ => Rank::Of(found.unit.name),
        };
        let value = rank.order().is_none().then_some(found.value);
        return make(rank, found.len, &found.rest).map(|part| Part { value, ..part });
    }
    if starts_with_digit {
        let rest = core.trim_start_matches(|c: char| c.is_ascii_digit());
        return is_value_tail(rest).then(|| make(Rank::Number, 1, rest))?;
    }
    // "여섯 시 반"
    if let Some(rest) = core.strip_prefix('반').filter(|rest| is_value_tail(rest))
        && at > 0
        && tokens[at - 1].core.ends_with('시')
    {
        return make(Rank::Minute, 1, rest);
    }
    if token.among(&["유월", "시월"]) {
        return make(Rank::Month, 1, "");
    }
    let named = |list: &[&str]| {
        let name = list.iter().filter(|name| core.starts_with(**name)).max_by_key(|name| name.len())?;
        Some(&core[name.len()..]).filter(|rest| is_value_tail(rest))
    };
    let lists: [(&[&str], Rank); 4] =
        [(&DAYS, Rank::Day), (&HALVES, Rank::HalfDay), (&["정오", "자정"], Rank::Hour), (&CITIES, Rank::City)];
    if let Some((rest, rank)) = lists.into_iter().find_map(|(list, rank)| Some((named(list)?, rank))) {
        return make(rank, 1, rest);
    }
    // "김 대리", "민수 씨"
    if (1..=4).contains(&core.chars().count())
        && split_josa(core).1.is_empty()
        && let Some(next) = next
        && let Some(title) = TITLES.iter().find(|title| next.core.starts_with(**title))
    {
        let rest = &next.core[title.len()..];
        let rest = rest.strip_prefix('님').unwrap_or(rest);
        return is_value_tail(rest).then(|| make(Rank::Person, 2, rest))?;
    }
    let (stem, josa) = split_josa(core);
    [(core, ""), (stem, josa)].into_iter().find_map(|(stem, josa)| {
        let place = PLACES.iter().find(|place| stem.len() > place.len() && stem.ends_with(**place))?;
        make(Rank::Place(place), 1, josa)
    })
}

/// 영어로 적힌 값의 종류와 차지하는 토큰의 수.
fn english(tokens: &[Token], at: usize) -> Option<(Rank, usize)> {
    let token = &tokens[at];
    let next = tokens.get(at + 1).filter(|_| token.tail.is_empty());
    let next_is = |keys: &[&str]| next.is_some_and(|t| t.among(keys));
    let before = at.checked_sub(1).map(|i| &tokens[i]);
    if token.among(&["next", "this", "last"]) && next_is(&["week"]) {
        return Some((Rank::Week, 2));
    }
    if token.among(&ENGLISH_DAYS) {
        return Some((Rank::Day, 1));
    }
    if token.among(&ENGLISH_CITIES) {
        return Some((Rank::City, 1));
    }
    // "may"와 "march"는 달 이름이 아닐 수 있다.
    let dated = next.is_some_and(|t| ordinal(&t.key).is_some() || t.key.bytes().all(|b| b.is_ascii_digit()));
    if is_month(&token.key) && (dated || !token.among(&["may", "march"])) {
        return Some((Rank::Month, 1));
    }
    if ordinal(&token.key).is_some() {
        return before.filter(|t| t.is("the") || is_month(&t.key)).map(|_| (Rank::Day, 1));
    }
    const CLOCK: [&str; 5] = ["am", "pm", "a.m", "p.m", "o'clock"];
    let digits = token.key.bytes().take_while(|b| b.is_ascii_digit() || *b == b':').count();
    let (number, suffix) = token.key.split_at(digits);
    if digits > 0 && CLOCK.contains(&suffix) {
        return Some((Rank::Hour, 1));
    }
    let len = if digits > 0 && suffix.is_empty() { 1 } else { english_number(tokens, at)?.1 };
    let next = tokens.get(at + len).filter(|_| tokens[at + len - 1].tail.is_empty());
    let next_is = |keys: &[&str]| next.is_some_and(|t| t.among(keys));
    if next_is(&CLOCK) {
        return Some((Rank::Hour, len + 1));
    }
    if number.contains(':') {
        return Some((Rank::Hour, 1));
    }
    if token.head.ends_with('$') {
        return Some((Rank::Of("$"), len));
    }
    if next_is(&["dollars", "bucks"]) {
        return Some((Rank::Of("$"), len + 1));
    }
    if token.tail.starts_with('%') {
        return Some((Rank::Of("%"), len));
    }
    if next_is(&["percent"]) {
        return Some((Rank::Of("%"), len + 1));
    }
    // 뒤에 한국어 단위가 있으면 한국어의 수로 본다.
    if next.is_some_and(|t| split_unit(&t.core).is_some()) {
        return None;
    }
    let hour = len == 1 && number.parse().map_or(number.is_empty(), |n: u32| (1..=12).contains(&n));
    let clock = hour && before.is_some_and(|t| t.among(&["at", "around", "until", "till"]));
    Some((if clock { Rank::Hour } else { Rank::Number }, len))
}

#[rustfmt::skip]
const ONES: [&str; 19] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen",
    "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
#[rustfmt::skip]
const ORDINALS: [&str; 20] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh",
    "twelfth", "thirteenth", "fourteenth", "fifteenth", "sixteenth", "seventeenth", "eighteenth", "nineteenth",
    "twentieth",
];

fn position(list: &[&str], key: &str) -> Option<u64> {
    list.iter().position(|word| *word == key).map(|i| i as u64 + 1)
}

/// 1부터 99까지의 영어 수.
pub fn small_number(key: &str) -> Option<u64> {
    let tens = |key: &str| position(&TENS, key).map(|i| (i + 1) * 10);
    match key.split_once('-') {
        Some((first, second)) => Some(tens(first)? + position(&ONES[..9], second)?),
        None => position(&ONES, key).or_else(|| tens(key)),
    }
}

/// 영어로 읽은 수와 차지하는 토큰의 수. 이어진 낱말이 수 하나로 읽히지 않으면 `None`.
pub fn english_number(tokens: &[Token], at: usize) -> Option<(u64, usize)> {
    /// 바로 앞에 나온 말.
    #[derive(PartialEq)]
    enum Last {
        Start,
        Tens,
        Ones,
        Hundred,
    }
    let place = |t: &Token| t.among(&["hundred", "thousand", "million", "billion", "point"]);
    let counts = |t: &Token| small_number(&t.key).is_some() || place(t);
    // 앞의 수에 이어진 말이면 그 수의 일부다.
    let goes_on = |i: usize| tokens[i].tail.is_empty() && counts(&tokens[i]);
    if at > 0 && (goes_on(at - 1) || at > 1 && tokens[at - 1].is("and") && place(&tokens[at - 2])) {
        return None;
    }
    let (mut total, mut section, mut last) = (0u64, 0u64, Last::Start);
    let mut i = at;
    // "a hundred and fifty"
    if tokens[at].is("a") && tokens.get(at + 1).is_some_and(|t| t.among(&["hundred", "thousand", "million"])) {
        (section, last, i) = (1, Last::Ones, at + 1);
    }
    while let Some(token) = tokens.get(i).filter(|_| i == at || tokens[i - 1].tail.is_empty()) {
        if let Some(value) = small_number(&token.key) {
            // "nineteen eighty four", "twenty twenty six"는 연도다.
            if i == at + 1 && matches!(section, 19 | 20) && value >= 10 {
                section *= 100;
            } else if !(last == Last::Start || last == Last::Hundred || last == Last::Tens && value < 10) {
                return None;
            }
            section += value;
            last = if value >= 20 && value.is_multiple_of(10) { Last::Tens } else { Last::Ones };
        } else if token.is("hundred") && (1..20).contains(&section) && last == Last::Ones {
            section *= 100;
            last = Last::Hundred;
        } else if token.among(&["thousand", "million", "billion"]) && section > 0 {
            let place = match token.key.as_str() {
                "thousand" => 1_000,
                "million" => 1_000_000,
                _ => 1_000_000_000,
            };
            total += section * place;
            (section, last) = (0, Last::Start);
        } else if !(token.is("and")
            && last == Last::Hundred
            && tokens.get(i + 1).is_some_and(|t| small_number(&t.key).is_some()))
        {
            break;
        }
        i += 1;
    }
    (i > at).then_some((total + section, i - at))
}

/// 1부터 31까지의 서수. "3rd", "third", "twenty-fifth"
pub fn ordinal(key: &str) -> Option<u64> {
    if key == "thirtieth" {
        return Some(30);
    }
    if let Some(value) = position(&ORDINALS, key) {
        return Some(value);
    }
    if let Some((tens, ones)) = key.split_once('-') {
        return Some(small_number(tens)? + position(&ORDINALS[..9], ones)?).filter(|n| *n <= 31);
    }
    let digits = key.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let fits = ["st", "nd", "rd", "th"].contains(&&key[digits.len()..]);
    digits.parse().ok().filter(|n| fits && (1..=31).contains(n))
}

/// 글에 있는 값의 종류와 자리(UTF-8 바이트). 뒤에 붙은 조사는 넣지 않는다.
pub fn values(text: &str) -> Vec<(Rank, Range<usize>)> {
    let doc = Doc::new(&[Piece { text, words: &[], language: None }]);
    let mut found = Vec::new();
    let mut at = 0;
    while at < doc.tokens.len() {
        let Some(part) = part(&doc.tokens, at) else {
            at += 1;
            continue;
        };
        let end = doc.tokens[part.range.end - 1].span().end - part.josa.len();
        let mut start = doc.tokens[at].span().start;
        // "1만 5천 원"은 값 하나다. "1만"의 "만"은 조사로 읽혀 앞의 값에 들어 있지 않다.
        let joined = |number: &Range<usize>| {
            text[number.end..start].trim_start_matches(['만', '억', '조', '천']).trim().is_empty()
        };
        if matches!(part.rank, Rank::Of(_))
            && let Some((_, number)) = found.pop_if(|(rank, number)| *rank == Rank::Number && joined(number))
        {
            start = number.start;
        }
        found.push((part.rank, start..end));
        at = part.range.end;
    }
    found
}

/// 앞뒤의 말 없이도 읽을 수 있는 수와 단위를 숫자로 적은 것. "네 개"는 "4개"다. 단위가 없거나 다른 말이 섞여 있으면 `None`.
pub fn counted(text: &str) -> Option<String> {
    let text: String = text.split_whitespace().collect();
    match text.as_str() {
        "유월" => return Some("6월".to_owned()),
        "시월" => return Some("10월".to_owned()),
        _ => {}
    }
    let ends = text.char_indices().skip(1).map(|(at, _)| at).collect::<Vec<_>>();
    ends.into_iter().rev().find_map(|at| {
        let (number, unit) = text.split_at(at);
        let ranked = |(unit, _): &(&Unit, &str)| unit.usage == Use::Rank;
        if number.chars().count() == 1 && split_unit(unit).as_ref().is_some_and(ranked) {
            return None;
        }
        let value = sino(number).or_else(|| native(number).filter(|(_, rest)| rest.is_empty()).map(|(n, _)| n))?;
        split_unit(unit).filter(|(_, josa)| josa.is_empty()).map(|(unit, _)| format!("{value}{}", unit.written))
    })
}

/// `start`부터 이어진 값들. 때는 큰 단위와 작은 단위가 이어지면 함께 읽는다.
pub fn parts(tokens: &[Token], start: usize) -> Vec<Part> {
    let mut found: Vec<Part> = Vec::new();
    let mut at = start;
    while at < tokens.len() {
        // "3 pm on Monday"처럼 값 사이에 전치사가 올 수 있다.
        let skip = usize::from(!found.is_empty() && tokens[at].among(&["at", "on"]) && at + 1 < tokens.len());
        let Some(next) = part(tokens, at + skip) else { break };
        if let Some(last) = found.last() {
            let times = last.rank.order().is_some() && next.rank.order().is_some() && last.rank != next.rank;
            let open = matches!(last.josa.as_str(), "" | "에" | "의" | "은" | "는");
            if !times || !open || !tokens[at - 1].tail.is_empty() {
                break;
            }
        }
        at = next.range.end;
        found.push(next);
    }
    found
}

/// `end`에서 끝나는 값들. `floor`보다 앞은 보지 않는다.
pub fn parts_before(tokens: &[Token], floor: usize, end: usize) -> Vec<Part> {
    (floor.max(end.saturating_sub(8))..end)
        .map(|start| parts(tokens, start))
        .find(|found| found.last().is_some_and(|part| part.range.end == end))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_numbers_are_read() {
        let read = [
            ("이천이십육", 2026),
            ("삼만오천", 35_000),
            ("백이십", 120),
            ("만이천", 12_000),
            ("이억삼천만", 230_000_000),
        ];
        for (text, value) in read {
            assert_eq!(sino(text), Some(value), "{text}");
        }
        // 어림수, 번호, 순서가 어긋난 말은 수 하나가 아니다.
        for text in ["이삼십", "일이삼사", "십백", "만만", ""] {
            assert_eq!(sino(text), None, "{text}");
        }
        assert_eq!(native("스물다섯살"), Some((25, "살")));
        assert_eq!(native("열두시"), Some((12, "시")));
        assert_eq!(native("나무"), None);
    }

    #[test]
    fn large_numbers_are_grouped_the_way_they_are_read() {
        assert_eq!(grouped(35_000), "3만 5천");
        assert_eq!(grouped(38_400), "3만 8,400");
        assert_eq!(grouped(110_000_000), "1억 1천만");
        assert_eq!(grouped(35_000_000), "3,500만");
        assert_eq!(commas("1234567"), "1,234,567");
    }

    #[test]
    fn ordinals_are_days_of_a_month() {
        assert_eq!([ordinal("3rd"), ordinal("third"), ordinal("twenty-fifth")], [Some(3), Some(3), Some(25)]);
        assert_eq!([ordinal("45th"), ordinal("birth"), ordinal("3")], [None; 3]);
    }
}
