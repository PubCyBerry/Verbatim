//! 말한 글에서 문장 끝의 마침표와 느낌표를 뺀다. 메신저에서는 끝에 부호를 찍으면 말투가 딱딱해 보인다.
//!
//! 규칙과 언어 모델은 부호가 있는 글로 일하고, 입력란에 넣기 바로 전에만 뺀다.

use std::ops::Range;

use crate::refine::item_number;

/// 뺄 문장 부호의 갈래.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub stop: bool,
    pub exclamation: bool,
    pub ellipsis: bool,
}

impl Marks {
    /// 앱의 설정이 빼는 것. 쉼표와 물음표는 빼면 뜻을 알기 어려워 남긴다.
    pub const ENDS: Self = Self { stop: true, exclamation: true, ellipsis: true };

    /// 뺄 것이 하나라도 있는지 여부.
    pub fn any(self) -> bool {
        self != Self::default()
    }

    /// `text`에서 문장 끝의 부호를 뺀 글. `words`는 사전의 단어처럼 부호까지 그대로 두는 말이다.
    ///
    /// 뒤에 빈칸이나 줄바꿈이 오거나 글이 끝나는 자리만 본다. "3.5"와 "보고서.hwp"처럼 말의 가운데에 있는 것은 그대로다. 번호와 날짜와
    /// 약어의 점은 뒤를 띄어도 그 말의 일부이고, 확실하지 않으면 남긴다.
    pub fn strip(self, text: &str, words: &[String]) -> String {
        if !self.any() {
            return text.to_owned();
        }
        let spared: Vec<Range<usize>> = words
            .iter()
            .filter(|word| !word.is_empty())
            .flat_map(|word| text.match_indices(word.as_str()).map(|(at, found)| at..at + found.len()))
            .collect();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let tokens: Vec<&str> = line.split_inclusive(char::is_whitespace).collect();
            let mut after_number = item_number(line).is_some();
            for (i, token) in tokens.iter().enumerate() {
                let word = token.trim_end();
                let (body, space) = (word.trim_end_matches(is_end), &token[word.len()..]);
                let number = is_number(body);
                let next = tokens.get(i + 1).copied().unwrap_or_default();
                // "2024. 3. 1.", "p. 12", "Dr. Kim"
                let belongs = &word[body.len()..] == "."
                    && (number && (after_number || next.starts_with(|c: char| c.is_ascii_digit()))
                        || is_short(body, next));
                after_number = number;
                out.push_str(body);
                let mut dropped = false;
                for (place, c) in word[body.len()..].char_indices() {
                    let place = body.len() + place;
                    let kept = belongs || spared.iter().any(|range| range.contains(&(at + place)));
                    if !kept && self.takes(word, place, c) {
                        dropped = true;
                    } else {
                        out.push(c);
                    }
                }
                at += token.len();
                if dropped && (space.is_empty() || space == "\n") {
                    // 부호가 혼자 있던 자리다. 앞의 띄어쓰기도 필요 없다.
                    out.truncate(out.trim_end_matches(' ').len());
                } else if dropped && !out.is_empty() && out.ends_with(char::is_whitespace) {
                    continue;
                }
                out.push_str(space);
            }
        }
        out
    }

    /// `at`에 있는 `c`가 뺄 갈래의 부호인지 여부.
    fn takes(self, word: &str, at: usize, c: char) -> bool {
        match c {
            '…' | '⋯' => self.ellipsis,
            '.' if word[at + 1..].starts_with('.') || word[..at].ends_with('.') => self.ellipsis,
            '.' | '。' | '．' | '｡' => self.stop,
            '!' | '！' => self.exclamation,
            _ => false,
        }
    }
}

/// 문장의 끝에 이어 적는 부호인지 여부.
fn is_end(c: char) -> bool {
    matches!(c, '.' | '。' | '．' | '｡' | '…' | '⋯' | '!' | '！' | '?' | '？')
}

fn is_number(body: &str) -> bool {
    !body.is_empty() && body.bytes().all(|byte| byte.is_ascii_digit())
}

/// 점까지 한 말인 영어의 약어인지 여부. "p.m.", "J.", "Dr."와, 숫자 앞의 "No."와 "vol."
fn is_short(body: &str, next: &str) -> bool {
    #[rustfmt::skip]
    const SHORT: [&str; 21] = [
        "mr", "mrs", "ms", "dr", "prof", "st", "jr", "sr", "vs", "etc", "inc", "ltd", "co", "corp", "dept", "approx", "est",
        "ave", "blvd", "mt", "ph.d",
    ];
    let body = body.trim_start_matches(|c: char| !c.is_alphanumeric()).to_ascii_lowercase();
    if body.is_empty() || !body.chars().all(|c| c.is_ascii_alphabetic() || c == '.') {
        return false;
    }
    body.split('.').all(|part| part.len() == 1)
        || SHORT.contains(&&*body)
        || body.len() <= 4 && next.starts_with(|c: char| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(cases: &[(&str, &str)]) {
        for (text, wanted) in cases {
            assert_eq!(Marks::ENDS.strip(text, &[]), *wanted, "{text:?}");
            assert_eq!(Marks::ENDS.strip(wanted, &[]), *wanted, "{wanted:?}");
        }
    }

    #[test]
    fn the_marks_at_the_ends_of_sentences_are_taken_out() {
        check(&[
            ("응, 알겠어. 이따 봐!", "응, 알겠어 이따 봐"),
            (
                "나 지금 출발했어. 근데 차가 막혀서, 좀 늦을 것 같아.",
                "나 지금 출발했어 근데 차가 막혀서, 좀 늦을 것 같아",
            ),
            (" 언제 와?", " 언제 와?"),
            ("진짜?! 대박!!", "진짜? 대박"),
            ("뭐!? 왜!", "뭐? 왜"),
            ("글쎄... 잘 모르겠어…", "글쎄 잘 모르겠어"),
            ("今日は雨。 明日は？", "今日は雨 明日は？"),
            ("Hello, world. How are you?", "Hello, world How are you?"),
            ("갔어.\n왔어!\n", "갔어\n왔어\n"),
            ("하나 ... 둘", "하나 둘"),
            ("하나 .", "하나"),
            (". 근데", " 근데"),
            (".", ""),
            ("", ""),
            ("가자. ", "가자 "),
            ("3시 10분. 5명이야.", "3시 10분 5명이야"),
        ]);
    }

    #[test]
    fn the_marks_inside_a_sentence_stay() {
        check(&[
            (".5배 정도야.", ".5배 정도야"),
            ("보고서.hwp 보내고, 한글.com 봐.", "보고서.hwp 보내고, 한글.com 봐"),
            ("2024. 3. 1. 까지야.", "2024. 3. 1. 까지야"),
            ("오늘은 2024. 3. 1", "오늘은 2024. 3. 1"),
            ("p. 12 보고, No. 3 골라.", "p. 12 보고, No. 3 골라"),
            ("Dr. Kim이랑 J. Lee 만나.", "Dr. Kim이랑 J. Lee 만나"),
            ("at 5 p.m. tomorrow.", "at 5 p.m. tomorrow"),
            ("U.S.에 가.", "U.S.에 가"),
            ("3.5초 걸리고, 1,000원이야.", "3.5초 걸리고, 1,000원이야"),
            ("버전은 1.2.3.", "버전은 1.2.3"),
            ("https://example.com/a?b=1,2 봐.", "https://example.com/a?b=1,2 봐"),
            ("a.b@example.com으로 보내.", "a.b@example.com으로 보내"),
            ("그 사람이 \"안 가.\"라고 했어.", "그 사람이 \"안 가.\"라고 했어"),
            ("(정말!) 좋아.", "(정말!) 좋아"),
            ("음…글쎄, 갔어.근데 없어", "음…글쎄, 갔어.근데 없어"),
            ("할 일:\n1. 보고서 쓰기.\n2. 장 보기, 청소", "할 일:\n1. 보고서 쓰기\n2. 장 보기, 청소"),
            ("- 우유, 계란.\n- 빵", "- 우유, 계란\n- 빵"),
        ]);
        let words = ["Yahoo!".to_owned()];
        assert_eq!(Marks::ENDS.strip("Yahoo! 봤어! 가자.", &words), "Yahoo! 봤어 가자");
    }

    #[test]
    fn each_kind_can_be_left() {
        let text = "와! 그래... 가자.";
        assert_eq!(Marks { ellipsis: false, ..Marks::ENDS }.strip(text, &[]), "와 그래... 가자");
        assert_eq!(Marks { stop: true, ..Marks::default() }.strip(text, &[]), "와! 그래... 가자");
        assert_eq!(Marks::default().strip(text, &[]), text);
    }
}
