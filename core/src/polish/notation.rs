//! 모델이 다르게 적은 수를 말한 글의 표기로 되돌린다.
//!
//! "2~3시간"을 "두세 시간"으로, "3장"을 "세 장"으로 적은 답은 같은 수를 적은 것이다. 그대로 두면 말한 수가 빠진 답으로 보여 막히거나, 말한 것과 다른
//! 표기가 들어간다.

/// 어림수와, 그 두 수.
const ABOUT: [(&str, &str, &str); 10] = [
    ("한두", "1", "2"),
    ("두세", "2", "3"),
    ("서너", "3", "4"),
    ("너댓", "4", "5"),
    ("네댓", "4", "5"),
    ("너덧", "4", "5"),
    ("대여섯", "5", "6"),
    ("예닐곱", "6", "7"),
    ("일고여덟", "7", "8"),
    ("여덟아홉", "8", "9"),
];

/// 단위의 앞에 오는 수.
const ONES: [(&str, &str); 10] = [
    ("한", "1"),
    ("두", "2"),
    ("세", "3"),
    ("네", "4"),
    ("다섯", "5"),
    ("여섯", "6"),
    ("일곱", "7"),
    ("여덟", "8"),
    ("아홉", "9"),
    ("열", "10"),
];

/// 단위. 긴 것이 앞에 있어야 "시간"을 "시"로 읽지 않는다.
#[rustfmt::skip]
const UNITS: [&str; 34] = [
    "시간", "개월", "마리", "그릇", "박스", "상자", "가지", "사람", "군데", "번째", "봉지", "조각", "시", "분", "장", "개", "명", "번", "잔", "병", "권", "대", "줄", "판", "살", "층", "편", "곡", "쪽", "주", "달", "일", "배", "통",
];

/// `answer`의 수 가운데 `said`에서 다르게 적은 같은 수를 `said`의 표기로 바꾼 글.
pub fn respell(said: &str, answer: &str) -> String {
    let said: Vec<&str> = said.split_whitespace().collect();
    let lines = answer.split('\n').map(|line| {
        let words: Vec<&str> = line.split(' ').collect();
        let mut out: Vec<String> = Vec::new();
        let mut at = 0;
        while at < words.len() {
            let next = words.get(at + 1).copied().unwrap_or_default();
            let (word, used) = respelled(&said, words[at], next).unwrap_or((words[at].to_owned(), 1));
            out.push(word);
            at += used;
        }
        out.join(" ")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// "와"를 띄어 쓸 수 있는 말. "사 와", "가져 와"
///
/// 다른 띄어쓰기는 뜻을 바꾼다. "일이만 원"과 "일이 만 원", "잘못 보냈어"와 "잘 못 보냈어"
const COMES: [&str; 9] = ["사", "가져", "데려", "들러", "챙겨", "찾아", "받아", "빌려", "모셔"];

/// [`COMES`]의 뒤에 오는 말.
const COMING: [&str; 8] = ["와", "와요", "와서", "와라", "와줘", "올게", "올게요", "오세요"];

/// 말한 글에서 [`COMES`]와 [`COMING`]을 붙여 적은 것을 `answer`가 둘로 띄어 썼으면, 붙인 글과 띄어 쓴 두 낱말들. "사와"와 "사 와"
pub fn join(said: &str, answer: &str) -> Option<(String, Vec<(String, String)>)> {
    let whole: Vec<String> = said.split_whitespace().map(letters).collect();
    let mut apart = Vec::new();
    let lines = answer.split('\n').map(|line| {
        let mut out: Vec<String> = Vec::new();
        for word in line.split(' ') {
            if let Some(last) = out.last_mut()
                && COMES.contains(&last.as_str())
                && COMING.contains(&letters(word).as_str())
                && whole.contains(&(last.clone() + &letters(word)))
            {
                apart.push((last.clone(), letters(word)));
                last.push_str(word);
                continue;
            }
            out.push(word.to_owned());
        }
        out.join(" ")
    });
    let joined = lines.collect::<Vec<_>>().join("\n");
    (!apart.is_empty()).then_some((joined, apart))
}

/// [`join`]으로 붙인 낱말을 도로 띄어 쓴 글.
pub fn part(text: &str, apart: &[(String, String)]) -> String {
    let split = |word: &str| {
        let (first, _) = apart.iter().find(|(first, second)| letters(word) == format!("{first}{second}"))?;
        let (first, second) = word.split_at_checked(first.len())?;
        Some(format!("{first} {second}"))
    };
    let lines = text.split('\n').map(|line| {
        line.split(' ').map(|word| split(word).unwrap_or_else(|| word.to_owned())).collect::<Vec<_>>().join(" ")
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn letters(word: &str) -> String {
    word.chars().filter(|letter| letter.is_alphanumeric()).collect()
}

/// `word`와 그 뒤의 `next`가 적은 수를 말한 글의 표기로 바꾼 것과, 쓴 낱말의 수.
fn respelled(said: &[&str], word: &str, next: &str) -> Option<(String, usize)> {
    if let Some((first, Some(second), rest)) = figures(word) {
        // "2~3시간"을 말한 글의 "두세 시간"으로
        let native = |name: &str| said.iter().enumerate().find_map(|(at, word)| spelled(word, said.get(at + 1), name));
        let names = ABOUT.iter().filter(|(_, a, b)| *a == first && *b == second);
        let (name, apart, unit) =
            names.filter_map(|(name, ..)| native(name).map(|(apart, unit)| (*name, apart, unit))).next()?;
        let same = unit_of(rest).or_else(|| unit_of(next).filter(|_| rest.is_empty()));
        return (same == Some(unit)).then(|| {
            let gap = if apart && !rest.is_empty() { " " } else { "" };
            (format!("{name}{gap}{rest}"), 1)
        });
    }
    let digits = |first: &str, second: Option<&str>, unit: &str| {
        said.iter().find_map(|word| {
            let (a, b, rest) = figures(word)?;
            (a == first && b == second && unit_of(rest) == Some(unit)).then(|| &word[..word.len() - rest.len()])
        })
    };
    // "두세 시간"을 말한 글의 "2~3시간"으로, "세 장"을 "3장"으로
    let about = ABOUT.iter().map(|(name, a, b)| (*name, *a, Some(*b)));
    about.chain(ONES.iter().map(|(name, a)| (*name, *a, None))).find_map(|(name, a, b)| {
        let (apart, unit) = spelled(word, Some(&next), name)?;
        // 말한 글에도 그렇게 적혀 있으면 다른 수를 말한 것이다. "1번 문제 한 번 봐 줘"
        if said
            .iter()
            .enumerate()
            .any(|(at, word)| spelled(word, said.get(at + 1), name).is_some_and(|(_, other)| other == unit))
        {
            return None;
        }
        let number = digits(a, b, unit)?;
        Some(if apart { (format!("{number}{next}"), 2) } else { (format!("{number}{}", &word[name.len()..]), 1) })
    })
}

/// `word`가 `name`으로 적은 수이면, 단위를 띄어 썼는지와 그 단위.
fn spelled(word: &str, next: Option<&&str>, name: &str) -> Option<(bool, &'static str)> {
    let rest = word.strip_prefix(name)?;
    if rest.is_empty() { unit_of(next?).map(|unit| (true, unit)) } else { unit_of(rest).map(|unit| (false, unit)) }
}

/// "2~3시간"의 두 수와 나머지, 또는 "3장"의 수와 나머지.
fn figures(word: &str) -> Option<(&str, Option<&str>, &str)> {
    let digits = |text: &str| text.len() - text.trim_start_matches(|letter: char| letter.is_ascii_digit()).len();
    let (first, rest) = word.split_at(digits(word));
    if first.is_empty() {
        return None;
    }
    let second = rest.strip_prefix(['~', '∼', '〜', '-']).map(|rest| rest.split_at(digits(rest)));
    match second {
        Some((second, rest)) if !second.is_empty() => Some((first, Some(second), rest)),
        _ => Some((first, None, rest)),
    }
}

fn unit_of(text: &str) -> Option<&'static str> {
    UNITS.into_iter().find(|unit| text.starts_with(unit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_written_another_way_is_written_as_it_was_said() {
        for (said, answer, text) in [
            ("표 3장 예매해 줘", "표 세 장 예매해 줘.", "표 3장 예매해 줘."),
            ("두세 시간 걸려요", "2~3시간 걸려요.", "두세 시간 걸려요."),
            ("두세시간 걸려요", "2~3시간 걸려요.", "두세시간 걸려요."),
            ("화요일에 2~3시간 비어 있는데", "화요일에 두세 시간 비어 있는데.", "화요일에 2~3시간 비어 있는데."),
            ("서너 명 올 거야", "3~4명 올 거야.", "서너 명 올 거야."),
            ("사과 5~6개만 줘", "사과 대여섯 개만 줘.", "사과 5~6개만 줘."),
            ("준비물\n표 3장", "준비물\n- 표 세 장", "준비물\n- 표 3장"),
        ] {
            assert_eq!(respell(said, answer), text);
        }
    }

    #[test]
    fn another_number_is_left_alone() {
        for (said, answer) in [
            ("표 3장 예매해 줘", "표 네 장 예매해 줘."),
            ("두세 시간 걸려요", "3~4시간 걸려요."),
            ("두세 명이 2시에 와", "2~3시에 와."),
            ("1번 문제 한 번 봐 줘", "1번 문제 한 번 봐 줘."),
            ("3시간 걸려", "세 시에 봐."),
            ("세 시에 만나자", "3시에 만나자."),
            ("네 알겠습니다", "네 알겠습니다."),
            ("", ""),
        ] {
            assert_eq!(respell(said, answer), answer);
        }
    }
}
