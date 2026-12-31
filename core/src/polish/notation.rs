//! 모델이 다르게 적은 수를 말한 글의 표기로 되돌린다.
//!
//! "2~3시간"을 "두세 시간"으로, "3장"을 "세 장"으로 적은 답은 같은 수를 적은 것이다. 그대로 두면 말한 수가 빠진 답으로 보여 막히거나, 말한 것과 다른
//! 표기가 들어간다.

use super::facts::item;
use crate::refine::{Rules, refine};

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
            let (word, used) = respelled(&said, words[at], next)
                .or_else(|| redigited(&said, &words[at..]))
                .unwrap_or((words[at].to_owned(), 1));
            out.push(word);
            at += used;
        }
        out.join(" ")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// 답이 "십오 층"이라고 적은 것을 말한 글의 "15층"으로 되돌린 말과, 차지하는 낱말의 수. 숫자로 적는 규칙이 말한 글에서 이미 고친 것이다.
fn redigited(said: &[&str], words: &[&str]) -> Option<(String, usize)> {
    let letters = |word: &str| word.chars().filter(|c| c.is_alphanumeric() || *c == '%').collect::<String>();
    let known = |word: &str| said.iter().any(|said| letters(said) == letters(word));
    let first = words[0].trim_start_matches(|c: char| !c.is_alphanumeric());
    if known(words[0]) && words.len() < 2
        || !first.starts_with(|c| "일이삼사오육칠팔구십백천만두세네다여아열스서마쉰예".contains(c))
    {
        return None;
    }
    let rules = Rules { notation: true, ..Rules::NONE };
    (1..=words.len().min(4)).rev().find_map(|len| {
        let text = words[..len].join(" ");
        // 말한 글에 그대로 있으면 고칠 것이 아니다.
        if said.windows(len).any(|said| said.iter().zip(words).all(|(a, b)| letters(a) == letters(b))) {
            return None;
        }
        let digits = refine(&text, &[], None, rules).text;
        let ends = |text: &str| text.chars().next_back().filter(|c| !c.is_alphanumeric());
        // 규칙이 끝에 붙인 부호는 답의 것이 아니다.
        let digits = if ends(&text).is_none() { digits.trim_end_matches(['.', '?', ',']) } else { &digits };
        (digits != text && digits.contains(|c: char| c.is_ascii_digit()) && digits.split(' ').all(known))
            .then(|| (digits.to_owned(), len))
    })
}

/// 말한 글의 한 글자 낱말에 글자를 붙여 다른 낱말로 만든 `answer`를 말한 대로 되돌린 글. "오 주임은"과 "오고 주임은"
///
/// 앞뒤의 낱말이 말한 글과 같을 때만 되돌린다. 항목은 "빵 사"를 "빵 사기"로 맺을 수 있으므로 그대로 둔다.
pub fn keep_short(said: &str, answer: &str) -> String {
    let letters = |word: &str| word.chars().filter(|letter| letter.is_alphanumeric()).collect::<String>();
    let words: Vec<String> = said.split_whitespace().map(letters).collect();
    let lines = answer.split('\n').map(|line| {
        if item(line).is_some() {
            return line.to_owned();
        }
        let raw: Vec<&str> = line.split(' ').collect();
        let bare: Vec<String> = raw.iter().map(|word| letters(word)).collect();
        // "뭐라고 했"의 "했"은 하다 끊긴 말이라 모델이 맺을 수 있다.
        let whole =
            |letter: char| ('가'..='힣').contains(&letter) && !matches!((letter as u32 - '가' as u32) % 28, 18 | 20);
        let short = |at: usize| {
            let grown = |word: &String| {
                word.chars().count() == 1
                    && word.starts_with(whole)
                    && bare[at].len() > word.len()
                    && bare[at].starts_with(word.as_str())
            };
            let near = |from: usize| {
                let before = from.checked_sub(1).map(|i| &words[i]) == at.checked_sub(1).map(|i| &bare[i]);
                before && words.get(from + 1) == bare.get(at + 1)
            };
            (!words.contains(&bare[at])).then(|| (0..words.len()).find(|&from| grown(&words[from]) && near(from)))?
        };
        let kept = (0..raw.len()).map(|at| match short(at) {
            Some(from) => {
                // 뒤에 붙은 부호는 답의 것이다.
                let end = raw[at].trim_end_matches(char::is_alphanumeric).len();
                let mark = if end == raw[at].len() { raw[at].trim_start_matches(char::is_alphanumeric) } else { "" };
                format!("{}{mark}", words[from])
            }
            None => raw[at].to_owned(),
        });
        kept.collect::<Vec<_>>().join(" ")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// 문장을 맺지 않는 한 글자 낱말의 뒤에 `answer`가 새로 찍은 부호를 뺀 글. "두고 오 선생님 댁은"과 "두고 오. 선생님 댁은"
///
/// 글자가 같아 확인이 거르지 못한다. 성에 부르는 말이 이어지면 쉼표도 뺀다.
pub fn keep_open(said: &str, answer: &str) -> String {
    /// 한 글자로 문장을 맺거나 대답이 되는 말
    #[rustfmt::skip]
    const ENDS: [&str; 41] = [
        "마", "서", "껴", "져", "둠", "끝", "더", "줘", "돼", "와", "봐", "놔", "둬", "가", "해", "사", "써", "켜", "꺼", "떠", "자", "타", "펴", "빼", "내", "대", "쳐", "함", "됨", "임", "야", "네", "예", "응", "어", "아", "음", "참", "뭐", "왜", "나",
    ];
    #[rustfmt::skip]
    const TITLES: [&str; 26] = [
        "선생", "주임", "대리", "과장", "부장", "차장", "사장", "팀장", "실장", "소장", "원장", "반장", "회장", "점장", "여사", "교수", "기사", "간호사", "대표", "이사님", "사원", "박사", "감독", "코치", "총무", "씨",
    ];
    let letters = |word: &str| word.chars().filter(|letter| letter.is_alphanumeric()).collect::<String>();
    let words: Vec<&str> = said.split_whitespace().collect();
    // 말한 글에서 부호 없이 이어진 두 낱말
    let ran_on = |word: &str, next: &str| words.windows(2).any(|two| two[0] == word && letters(two[1]) == next);
    let lines = answer.split('\n').map(|line| {
        let raw: Vec<&str> = line.split(' ').collect();
        let kept = (0..raw.len()).map(|at| {
            let bare = raw[at].trim_end_matches(['.', '?', '!', ',']);
            let one = bare.chars().count() == 1 && bare.starts_with(|letter| ('가'..='힣').contains(&letter));
            let Some(next) = raw.get(at + 1).map(|next| letters(next)).filter(|_| one && bare != raw[at]) else {
                return raw[at];
            };
            let called = TITLES.iter().any(|title| next.starts_with(title));
            let ended = !raw[at].ends_with(',') && !ENDS.contains(&bare);
            if (called || ended) && ran_on(bare, &next) { bare } else { raw[at] }
        });
        kept.collect::<Vec<_>>().join(" ")
    });
    lines.collect::<Vec<_>>().join("\n")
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
    fn a_family_name_does_not_end_a_sentence() {
        for (said, answer, text) in [
            (
                "문 앞에 두고 오 선생님 댁은 맡겨 줘.",
                "문 앞에 두고 오. 선생님 댁은 맡겨 줘.",
                "문 앞에 두고 오 선생님 댁은 맡겨 줘.",
            ),
            ("접수 맡고 이 주임은 안내해.", "접수 맡고 이? 주임은 안내해.", "접수 맡고 이 주임은 안내해."),
            ("불 꺼 줘 하 대리는 내일 와.", "불 꺼 줘. 하, 대리는 내일 와.", "불 꺼 줘. 하 대리는 내일 와."),
            // 맺은 말과 말한 글에 있던 부호
            ("불 꺼 줘 내일 봐", "불 꺼 줘. 내일 봐.", "불 꺼 줘. 내일 봐."),
            ("말하지 마 화낼 것 같아", "말하지 마. 화낼 것 같아.", "말하지 마. 화낼 것 같아."),
            ("말하지 마 화낼 것 같아", "말하지 마, 화낼 것 같아.", "말하지 마, 화낼 것 같아."),
            ("내일 못 가 내일 출근해야 돼", "내일 못 가. 내일 출근해야 돼.", "내일 못 가. 내일 출근해야 돼."),
            ("잘 자 내일 연락할게.", "잘 자. 내일 연락할게.", "잘 자. 내일 연락할게."),
            ("아 대리님 오셨네", "아, 그 대리님 오셨네.", "아, 그 대리님 오셨네."),
            ("두고 오. 선생님은 내일 와.", "두고 오. 선생님은 내일 와.", "두고 오. 선생님은 내일 와."),
        ] {
            assert_eq!(keep_open(said, answer), text, "{said}");
        }
    }

    #[test]
    fn a_word_of_one_letter_stays_as_said() {
        for (said, answer, text) in [
            (
                "정 대리는 접수 맡고 오 주임은 안내 맡아.",
                "정 대리는 접수 맡고 오고 주임은 안내 맡아.",
                "정 대리는 접수 맡고 오 주임은 안내 맡아.",
            ),
            ("이 과장님께 보내.", "이가 과장님께 보내.", "이 과장님께 보내."),
            ("빨리 와", "빨리 와서!", "빨리 와!"),
            ("뭐라고 했 아니야 됐어", "뭐라고 했어? 아니야 됐어", "뭐라고 했어? 아니야 됐어"),
            // 앞뒤가 달라졌거나 항목이면 그대로 둔다.
            ("음 빵 사", "- 빵 사기", "- 빵 사기"),
            ("밥 안 먹어.", "밥을 먹지 않아.", "밥을 먹지 않아."),
        ] {
            assert_eq!(keep_short(said, answer), text, "{said}");
        }
    }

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
            ("15층에 있어요", "십오 층에 있어요.", "15층에 있어요."),
            ("2박 3일로 가요", "이박 삼일로 가요.", "2박 3일로 가요."),
            ("37%예요", "삼십칠 퍼센트예요.", "37%예요."),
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
            ("15층에 있어요", "십육 층에 있어요."),
            ("이삼일 걸려요", "이삼일 걸려요."),
            ("네 알겠습니다", "네 알겠습니다."),
            ("", ""),
        ] {
            assert_eq!(respell(said, answer), answer);
        }
    }
}
