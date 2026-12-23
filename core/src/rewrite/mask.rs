//! 바뀌면 안 되는 값을 표시로 가리고 언어 모델에 넘긴다.
//!
//! 작은 언어 모델은 숫자와 이름을 옮겨 적으면서 바꾸기도 한다. 그래서 "내일 세 시에 봐요" 대신 "[1]에 봐요"를 넘기고, 답에 있는
//! 표시를 원래 글자로 되돌린다. 모델이 값을 보지 못하므로 바꿀 수도 없다.

use std::ops::Range;

use super::{
    Refusal,
    check::removed,
    facts::{Value, Word, facts, words},
};
use crate::refine::{
    value::is_sino,
    words::{fit_josa, is_josa, is_value_tail, same_josa, split_josa},
};

/// 표시의 모양. 가운데에 1부터 센 번호를 적는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub open: &'static str,
    pub close: &'static str,
}

impl Default for Shape {
    fn default() -> Self {
        Self { open: "[", close: "]" }
    }
}

/// 가린 값 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hidden {
    text: String,
    /// 받침이 있는 것처럼 읽는지 여부. 뒤에 붙은 조사로 알 수 있을 때만 있다. "API를"은 받침이 없다.
    closed: Option<bool>,
    /// 고칠 글에 나온 횟수.
    count: usize,
    /// 답에 없어도 되돌릴지 여부.
    optional: bool,
}

/// 값을 가린 글.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Masked {
    /// 모델에 넘길 글.
    pub text: String,
    hidden: Vec<Hidden>,
    shape: Shape,
}

/// `source`의 숫자, 때, 금액, 주소와 사전의 단어를 표시로 바꾼다.
///
/// 지시 `order`가 값을 바꾸거나 값을 보고 할 일이면 가리지 않는다. "두 시로 바꿔", "날짜 순서로", "반올림해 줘"
pub fn mask(order: &str, source: &str, dictionary: &[String], shape: Shape) -> Masked {
    let plain = Masked { text: source.to_owned(), hidden: Vec::new(), shape };
    if needs_values(order) || !marks(source, shape).is_empty() {
        return plain;
    }
    let mut spans = names(source, dictionary);
    let values = values(order, source)
        .into_iter()
        .filter(|span| !spans.iter().any(|name| name.start < span.end && span.start < name.end));
    let values: Vec<Range<usize>> = values.collect();
    spans.extend(values);
    spans.sort_by_key(|span| span.start);
    let mut masked = plain;
    masked.text.clear();
    // 줄이거나 빼라고 했으면 값이 없어질 수 있다. 빠져도 되는 값인지는 되돌린 뒤에 `judge`가 정한다.
    let shortens =
        ["짧", "줄여", "줄이", "핵심", "요약", "간단", "간결", "메모"].iter().any(|word| order.contains(word));
    let optional = shortens || !removed(order).is_empty();
    let mut at = 0;
    for span in spans {
        let text = &source[span.clone()];
        let after: String = source[span.end..].chars().take_while(|c| c.is_alphanumeric()).collect();
        let number = match masked.hidden.iter().position(|hidden| hidden.text == text) {
            Some(index) => index,
            None => {
                masked.hidden.push(Hidden { text: text.to_owned(), closed: None, count: 0, optional });
                masked.hidden.len() - 1
            }
        };
        let hidden = &mut masked.hidden[number];
        hidden.count += 1;
        hidden.closed = hidden.closed.or_else(|| closed_by(&after));
        masked.text += &source[at..span.start];
        masked.text += &format!("{}{}{}", shape.open, number + 1, shape.close);
        at = span.end;
    }
    masked.text += &source[at..];
    masked
}

impl Masked {
    /// 가린 값의 수. 0이면 답을 되돌릴 것이 없으므로 값도 [`check`](super::check)로 확인해야 한다.
    pub fn len(&self) -> usize {
        self.hidden.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hidden.is_empty()
    }

    /// 답에 표시가 하나라도 있는지 여부.
    pub fn marks(&self, answer: &str) -> bool {
        !self.is_empty() && !marks(answer, self.shape).is_empty()
    }

    /// 모델의 답 `answer`에 있는 표시를 원래 글자로 되돌린다. 빠지거나 더 나온 표시가 있으면 까닭을 돌려준다.
    ///
    /// 뒤의 조사는 되돌린 말의 받침에 맞춘다.
    pub fn restore(&self, answer: &str) -> Result<String, Refusal> {
        if self.is_empty() {
            return Ok(answer.to_owned());
        }
        // 모델은 가린 글자를 볼 수 없으므로, 답에 그 글자가 있으면 지어낸 것이다.
        if let Some(hidden) =
            self.hidden.iter().find(|hidden| hidden.text.chars().count() > 1 && answer.contains(&hidden.text))
        {
            return Err(Refusal::Value(hidden.text.clone()));
        }
        let found = marks(answer, self.shape);
        for (index, hidden) in self.hidden.iter().enumerate() {
            let count = found.iter().filter(|(number, _)| *number == index + 1).count();
            // 두 번 말한 값은 줄이면서 한 번만 적을 수 있다.
            if count == 0 && !hidden.optional || count > hidden.count {
                return Err(Refusal::Value(hidden.text.clone()));
            }
        }
        if let Some((number, _)) = found.iter().find(|(number, _)| *number == 0 || *number > self.hidden.len()) {
            return Err(Refusal::Value(format!("{}{number}{}", self.shape.open, self.shape.close)));
        }
        let mut text = String::new();
        let mut at = 0;
        for (number, span) in found {
            let hidden = &self.hidden[number - 1];
            text += &answer[at..span.start];
            text += &hidden.text;
            at = span.end;
            // 모델은 "[1] 에"처럼 띄어 쓰기도 한다.
            let rest = &answer[at..];
            let gap = rest.len() - rest.trim_start_matches(' ').len();
            let tail: String = rest[gap..].chars().take_while(|c| c.is_alphanumeric()).collect();
            // 주소 뒤에는 조사를 띄어 쓰기도 한다.
            let address = hidden.text.contains(['/', '@']);
            if gap > 0 && (address || !is_josa(&tail)) {
                continue;
            }
            if let Some(fitted) = hidden.fit(&tail) {
                text += &fitted;
                at += gap + tail.len();
            } else if gap > 0
                && matches!(tail.as_str(), "에" | "까지" | "부터" | "에서" | "에게" | "한테" | "의" | "도" | "만")
            {
                at += gap;
            }
        }
        text += &answer[at..];
        // 표시가 깨져 남았다. "[1"
        let broken = |text: &str| {
            text.match_indices(self.shape.open)
                .any(|(at, open)| text[at + open.len()..].starts_with(|c: char| c.is_ascii_digit()))
        };
        if broken(&text) && !self.hidden.iter().any(|hidden| broken(&hidden.text)) {
            return Err(Refusal::Value(self.shape.open.to_owned()));
        }
        Ok(text)
    }
}

impl Hidden {
    /// `tail`이 받침에 따라 모양이 바뀌는 말이면 이 값에 맞춘 모양.
    fn fit(&self, tail: &str) -> Option<String> {
        // "2/3"은 "삼분의 이"로 읽는다.
        let fraction = self
            .text
            .split_once('/')
            .filter(|(a, b)| [a, b].iter().all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())));
        if let Some(fitted) = fit_tail(fraction.map_or(&self.text, |(above, _)| above), tail) {
            return Some(fitted);
        }
        // 로마자와 단위의 기호는 읽는 법을 알 수 없으므로 고칠 글에서 붙었던 조사를 따른다.
        let last = self.text.chars().last()?;
        let read = match self.text.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '%') {
            text if text.ends_with("kg") || text.ends_with("mg") => Some(true),
            text if text.ends_with(['%', 'm']) && text.contains(|c: char| c.is_ascii_digit()) => Some(false),
            _ if last == '원' => Some(true),
            _ => self.closed,
        }?;
        fit_tail(if read { "강" } else { "가" }, tail)
    }
}

/// 조사로 보아 앞말에 받침이 있는지 여부. 받침에 따라 바뀌지 않는 조사이면 `None`.
fn closed_by(tail: &str) -> Option<bool> {
    match tail {
        "은" | "이" | "을" | "과" | "으로" => Some(true),
        "는" | "가" | "를" | "와" => Some(false),
        _ if tail.starts_with("이에요") => Some(true),
        _ if tail.starts_with("예요") => Some(false),
        _ => None,
    }
}

/// 글에 있는 표시의 번호와 자리.
fn marks(text: &str, shape: Shape) -> Vec<(usize, Range<usize>)> {
    let mark = |(at, open): (usize, &str)| {
        let from = at + open.len();
        let digits = text[from..].find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len() - from);
        let to = from + digits;
        let number = text[from..to].parse().ok()?;
        text[to..].starts_with(shape.close).then(|| (number, at..to + shape.close.len()))
    };
    text.match_indices(shape.open).filter_map(mark).collect()
}

/// `fit_josa`와 같고, "민재" 뒤의 "이가"를 "가"로 고친다. 모델은 가린 이름에 받침이 있는지 볼 수 없다.
fn fit_tail(word: &str, tail: &str) -> Option<String> {
    fit_josa(word, tail).or_else(|| {
        let open = fit_josa(word, "이")? == "가";
        let rest = tail.strip_prefix('이').filter(|rest| open && is_josa(rest))?;
        Some(fit_josa(word, rest).unwrap_or_else(|| rest.to_owned()))
    })
}

/// 값을 바꾸라거나 값을 보아야 하는 지시인지 여부.
fn needs_values(order: &str) -> bool {
    #[rustfmt::skip]
    const WORDS: [&str; 41] = [
        "숫자", "표기", "단위", "반올림", "올림", "버림", "합계", "합쳐", "더해", "계산", "환산", "24시간", "12시간", "한글로", "날짜", "시각", "시간",
        "요일", "금액", "가격", "순서", "낮은", "높은", "큰", "작은", "싼", "비싼", "빠른", "늦은", "많은", "적은", "이른", "이름", "틀린", "번역", "영어",
        "일본어", "중국어", "한자", "미뤄", "당겨",
    ];
    // "한 문장으로", "두 줄로"는 글의 모양을 말한 것이다.
    let shape = ["문장", "줄", "문단", "절반", "배로"].iter().any(|word| order.contains(word));
    WORDS.iter().any(|word| order.contains(word)) || !shape && !facts(&words(order)).is_empty()
}

/// 사전의 단어가 있는 자리. 겹치면 긴 것을 쓴다.
fn names(source: &str, dictionary: &[String]) -> Vec<Range<usize>> {
    let mut names: Vec<&String> = dictionary.iter().filter(|name| !name.trim().is_empty()).collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let mut spans: Vec<Range<usize>> = Vec::new();
    for name in names {
        for (at, _) in source.match_indices(name.as_str()) {
            let span = at..at + name.len();
            // 더 긴 낱말의 가운데이면 그 단어가 아니다. 뒤에는 조사가 올 수 있다.
            let starts = !source[..at].ends_with(|c: char| c.is_alphanumeric());
            let tail: String = source[span.end..].chars().take_while(|c| c.is_alphanumeric()).collect();
            let ends = tail.is_empty()
                || is_value_tail(&tail)
                || matches!(tail.as_str(), "씨" | "님")
                // "채린이한테는", "하윤이도"
                || tail.strip_prefix('이').is_some_and(is_value_tail);
            if starts && ends && !spans.iter().any(|other| other.start < span.end && span.start < other.end) {
                spans.push(span);
            }
        }
    }
    spans
}

/// 값이 있는 자리. 뒤에 붙은 조사는 넣지 않고, 바로 이어 말한 값은 하나로 묶는다. "다음 주 화요일 오후 세 시"
fn values(order: &str, source: &str) -> Vec<Range<usize>> {
    let list = words(source);
    let place = |word: &Word| {
        let at = word.raw.as_ptr() as usize - source.as_ptr() as usize;
        at..at + word.raw.len()
    };
    // 맞춤법을 고칠 때 말로 적은 수까지 가리면 "세시반에"의 띄어쓰기를 고칠 수 없다.
    let spelling = ["맞춤법", "띄어쓰기", "오타", "철자"].iter().any(|word| order.contains(word));
    // 자리와, 때인지 여부.
    let mut spans: Vec<(Range<usize>, bool)> = Vec::new();
    for fact in facts(&list) {
        let kept = match &fact.value {
            // "첫째"는 목록의 번호가 될 수 있고, "저녁에"는 다른 말로 바꿔도 된다.
            Value::Number { unit, .. } => {
                unit != "번째" && !["하나", "둘", "셋", "넷"].iter().any(|word| fact.text.starts_with(word))
            }
            Value::Day(day) => !matches!(*day, "오전" | "오후" | "매일" | "매주" | "매달" | "매년"),
            _ => true,
        };
        let written = fact.text.contains(|c: char| c.is_ascii_digit() || c == '@' || c == '/');
        if !kept || spelling && !written {
            continue;
        }
        let part = ["오전", "오후", "아침", "저녁", "새벽", "밤", "낮", "영하", "마이너스"];
        let from = match fact.from.checked_sub(1).filter(|&at| part.contains(&list[at].core.as_str())) {
            Some(at) if matches!(fact.value, Value::Time { .. } | Value::Number { .. }) => at,
            _ => fact.from,
        };
        let start = place(&list[from]).start;
        let start = start
            + source[start..].find(|c: char| c.is_alphanumeric() || matches!(c, '-' | '$' | '@' | '+')).unwrap_or(0);
        let last = place(&list[fact.to - 1]);
        // "유월 칠일까지"의 "칠일"처럼 앞의 말이 있어야 읽히는 값이 있다.
        let end = end_of(&source[last.clone()], &fact.value, |end| {
            facts(&words(&source[..last.start + end])).into_iter().map(|fact| fact.value).next_back()
        });
        let when = match &fact.value {
            Value::Number { unit, .. } => ["년", "월", "일", "날짜"].contains(&unit.as_str()),
            value => matches!(value, Value::Day(_) | Value::Time { .. }),
        };
        spans.push((start..last.start + end, when));
    }
    // "다음 주 화요일 오후 세 시"는 하나로 묶고, "어제 이만 원"은 나눈다.
    let mut joined: Vec<(Range<usize>, bool)> = Vec::new();
    for (span, when) in spans {
        let beside = |last: &&mut (Range<usize>, bool)| {
            last.1 && when && last.0.end <= span.start && source[last.0.end..span.start].chars().all(|c| c == ' ')
        };
        match joined.last_mut().filter(beside) {
            Some(last) => last.0.end = span.end,
            None => joined.push((span, when)),
        }
    }
    joined.into_iter().map(|(span, _)| span).collect()
}

/// 낱말 `raw`에서 값이 끝나는 자리. 그 앞까지만 읽어도 같은 값이 나오는 가장 짧은 곳이다.
fn end_of(raw: &str, value: &Value, read: impl Fn(usize) -> Option<Value>) -> usize {
    let whole = raw
        .trim_end_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '%' | '℃' | '!' | ')'))
        .trim_end_matches(['!', ')']);
    let same = |other: &Value| match (value, other) {
        // "5일까지"의 "5일"만으로는 날짜인지 알 수 없다.
        (Value::Number { value: a, unit: u }, Value::Number { value: b, unit: v }) => {
            let days = ["일", "날짜", "일간"];
            a == b && (u == v || days.contains(&u.as_str()) && days.contains(&v.as_str()))
        }
        // "오후 두 시부터 네 시"의 네 시는 앞의 말 때문에 오후다.
        (Value::Time { minutes: a, .. }, Value::Time { minutes: b, .. }) => a % 720 == b % 720,
        _ => value == other,
    };
    let ends = whole.char_indices().map(|(at, c)| at + c.len_utf8());
    ends.into_iter()
        .find(|&end| {
            let tail = &whole[end..];
            let cut = tail.is_empty()
                || is_value_tail(tail)
                || !split_josa(whole).1.is_empty() && same_josa(tail) == same_josa(split_josa(whole).1);
            // "십이월"을 "십이"에서 자르지 않는다.
            cut && !(tail.starts_with(is_sino) && !is_josa(tail) && !is_value_tail(tail))
                && read(end).is_some_and(|value| same(&value))
        })
        .unwrap_or(whole.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hide(source: &str, dictionary: &[&str]) -> Masked {
        let dictionary: Vec<String> = dictionary.iter().map(|word| (*word).to_owned()).collect();
        mask("더 공손하게", source, &dictionary, Shape::default())
    }

    #[test]
    fn values_are_hidden_without_their_particles() {
        for (source, wanted) in [
            ("내일 오후 세 시까지 와.", "[1]까지 와."),
            ("다음 주 화요일에 봐요.", "[1]에 봐요."),
            ("3월 2일부터 3월 5일까지 쉽니다.", "[1]부터 [2]까지 쉽니다."),
            ("삼만 오천 원을 보내 줘.", "[1]을 보내 줘."),
            ("사과는 5천 원, 귤은 3천 원입니다.", "사과는 [1], 귤은 [2]입니다."),
            ("불량률은 15%예요.", "불량률은 [1]예요."),
            ("의자 열두 개만 더 줘.", "의자 [1]만 더 줘."),
            ("minsu.k@example.com으로 보내 줘.", "[1]으로 보내 줘."),
            ("https://example.com/a 에서 봐.", "[1] 에서 봐."),
            ("전화는 010-1234-5678이에요.", "전화는 [1]이에요."),
            ("십이월 이십사 일 저녁 일곱 시 반이요.", "[1]이요."),
            ("5일까지 끝내.", "[1]까지 끝내."),
            ("세 시에 만나고 세 시에 헤어져.", "[1]에 만나고 [1]에 헤어져."),
            ("유월 삼일부터 유월 칠일까지 휴가야.", "[1]부터 [2]까지 휴가야."),
            ("지금 영하 7도니까 따뜻하게 입어.", "지금 [1]니까 따뜻하게 입어."),
            ("두세 명만 더 와.", "[1]만 더 와."),
            ("제가 어제 이만 원을 냈어요.", "제가 [1] [2]을 냈어요."),
            ("그 말 한 적 없어. 이 일은 내가 해.", "그 말 한 적 없어. 이 일은 내가 해."),
        ] {
            let masked = hide(source, &[]);
            assert_eq!(masked.text, wanted);
            assert_eq!(masked.restore(&masked.text).as_deref(), Ok(source), "{source}");
        }
        assert_eq!(hide("지수가 Tauri로 만들었어.", &["지수", "Tauri"]).text, "[1]가 [2]로 만들었어.");
        assert_eq!(hide("채린이한테는 말했고 채린이도 알아.", &["채린"]).text, "[1]이한테는 말했고 [1]이도 알아.");
        for (name, answer, restored) in [
            ("민재", "[1]이가 왔어요.", "민재가 왔어요."),
            ("민재", "[1]이는 몰라요.", "민재는 몰라요."),
            ("민재", "[1]이를 봤어요.", "민재를 봤어요."),
            ("민재", "[1]이한테 줬어요.", "민재한테 줬어요."),
            ("민재", "[1]이도 알아요.", "민재도 알아요."),
            ("채린", "[1]이가 왔어요.", "채린이가 왔어요."),
            ("채린", "[1]이한테 줬어요.", "채린이한테 줬어요."),
        ] {
            let source = format!("{name} 얘기야.");
            assert_eq!(hide(&source, &[name]).restore(answer).as_deref(), Ok(restored));
        }
        // 가린 이름을 글자로 적은 답은 지어낸 것이다.
        assert!(hide("지수가 왔어.", &["지수"]).restore("지수가 왔습니다. [1]").is_err());
        // "지수"는 "지수함수"가 아니다.
        assert_eq!(hide("지수함수를 배워.", &["지수"]).text, "지수함수를 배워.");
    }

    #[test]
    fn particles_fit_what_comes_back() {
        for (source, dictionary, answer, wanted) in [
            ("세 시에 봐.", &[][..], "[1]을 기준으로 뵙겠습니다.", "세 시를 기준으로 뵙겠습니다."),
            ("삼만 원 줘.", &[], "[1]를 주시기 바랍니다.", "삼만 원을 주시기 바랍니다."),
            ("5kg 샀어.", &[], "[1]를 구매했습니다.", "5kg을 구매했습니다."),
            ("15% 올랐어.", &[], "[1]이 올랐습니다.", "15%가 올랐습니다."),
            ("API를 써.", &["API"], "[1]은 사용 중입니다.", "API는 사용 중입니다."),
            ("하윤이 왔어.", &["하윤"], "[1] 가 왔습니다.", "하윤이 왔습니다."),
            ("7일이야.", &[], "[1]예요.", "7일이에요."),
            ("2/3가 왔어.", &[], "[1]은 왔습니다.", "2/3는 왔습니다."),
            ("서울로 가.", &["서울"], "[1]으로 가 주세요.", "서울로 가 주세요."),
        ] {
            assert_eq!(hide(source, dictionary).restore(answer).as_deref(), Ok(wanted), "{source}");
        }
    }

    #[test]
    fn a_lost_or_made_up_mark_is_refused() {
        let masked = hide("세 시부터 다섯 시까지예요.", &[]);
        assert_eq!(masked.text, "[1]부터 [2]까지예요.");
        for answer in [
            "[1]부터예요.",
            "[1]부터 [2]까지, [1]부터예요.",
            "[1]부터 [3]까지예요.",
            "[1]부터 [2까지예요.",
            "3시부터 5시까지예요.",
        ] {
            assert!(masked.restore(answer).is_err(), "{answer}");
        }
        // 두 번 말한 값은 한 번만 적어도 된다.
        let masked = hide("세 시에 와. 꼭 세 시에 와.", &[]);
        assert_eq!(masked.restore("꼭 [1]에 와 주세요.").as_deref(), Ok("꼭 세 시에 와 주세요."));
    }

    #[test]
    fn values_stay_visible_when_the_order_is_about_them() {
        for order in [
            "두 시로 바꿔",
            "숫자로",
            "날짜 순서로",
            "가격이 낮은 것부터",
            "10만 원 단위로 반올림해 줘",
            "24시간제로",
            "영어로 번역해 줘",
        ] {
            assert!(mask(order, "내일 세 시에 삼만 원 가져와.", &[], Shape::default()).is_empty(), "{order}");
        }
        for order in ["짧게", "더 공손하게", "한 문장으로", "보고서 말투로", "절반으로 줄여 줘", "자연스럽게 고쳐 줘"]
        {
            assert_eq!(
                mask(order, "내일 세 시에 삼만 원 가져와.", &[], Shape::default()).text,
                "[1]에 [2] 가져와.",
                "{order}"
            );
        }
        // 맞춤법을 고칠 때는 숫자로 적힌 값만 가린다.
        assert_eq!(
            mask("맞춤법 고쳐 줘", "세시반에 3번 문으로 와.", &[], Shape::default()).text,
            "세시반에 [1] 문으로 와."
        );
        // 글에 이미 그런 모양이 있으면 가리지 않는다.
        assert!(hide("각주 [1]을 세 시에 봐.", &[]).is_empty());
    }

    #[test]
    fn hiding_and_showing_again_changes_nothing() {
        let texts = [
            include_str!("../../tests/rewrite/shown.tsv"),
            include_str!("../../tests/rewrite/more.tsv"),
            include_str!("../../tests/rewrite/more2.tsv"),
            include_str!("../../tests/rewrite/more3.tsv"),
            include_str!("../../tests/rewrite/more4.tsv"),
        ];
        let mut wrong = Vec::new();
        for line in
            texts.iter().flat_map(|text| text.lines()).filter(|line| !line.is_empty() && !line.starts_with("번호"))
        {
            let cells: Vec<&str> = line.split('\t').collect();
            let words: Vec<String> = cells[3].split(", ").filter(|word| !word.is_empty()).map(str::to_owned).collect();
            for text in [cells[5], cells[6]] {
                let masked = mask("더 공손하게", text, &words, Shape::default());
                if masked.restore(&masked.text).as_deref() != Ok(text) {
                    wrong.push((text, masked.text.clone(), masked.restore(&masked.text)));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
