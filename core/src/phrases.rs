//! 자주 쓰는 글. 부르는 말만 말하면 등록해 둔 글을 그대로 넣는다.
//!
//! "집 주소가 어디예요"처럼 문장 안에 든 말은 바꾸지 않도록, 말한 구간 전체가 부르는 말과 같을 때만 찾는다.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::say::common;

/// 부르는 말의 가장 짧은 길이. 한 글자는 "네"나 "음"처럼 그냥 하는 말일 때가 많다.
const SHORTEST: usize = 2;

#[derive(Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Phrase {
    /// 부르는 말.
    pub call: String,
    /// 넣을 글. 여러 줄일 수 있다.
    pub text: String,
}

/// 주소나 계좌가 들어 있을 수 있어 내용을 로그에 적지 않는다.
impl fmt::Debug for Phrase {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Phrase(..)")
    }
}

/// 부르는 말로 쓸 수 없는 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Short,
    Taken,
}

impl Problem {
    /// 적는 도중에 알릴지 여부. 첫 글자를 적자마자 짧다고 하지 않도록, 짧은 것은 넣을 글까지 적은 뒤에 알린다.
    pub fn shown(self, text: &str) -> bool {
        self == Self::Taken || !text.trim().is_empty()
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::Short => common::trigger_short(),
            Self::Taken => common::trigger_taken(),
        }
    }
}

/// 비교할 때 보는 글자. 띄어쓰기와 대소문자, 끝의 부호는 보지 않는다.
fn key(text: &str) -> String {
    let end = text.trim_end_matches(|c: char| !c.is_alphanumeric());
    end.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// 처음과 끝의 빈 줄을 뗀 글. 줄 앞의 공백은 그대로 둔다.
///
/// 빈 줄로 시작하거나 끝나는 글은 입력란마다 다르게 들어가, 뒤에 말한 글을 이어 넣거나 되돌리지 못하는 앱이 있다.
pub fn without_edge_lines(text: &str) -> &str {
    let written = text.trim_end_matches(['\n', '\r']);
    let written = match written.rfind('\n') {
        Some(at) if written[at..].trim().is_empty() => return without_edge_lines(&written[..at]),
        _ => written,
    };
    let start = written.find(|c: char| !c.is_whitespace()).unwrap_or(written.len());
    &written[written[..start].rfind('\n').map_or(0, |at| at + 1)..]
}

/// `said` 전체가 부르는 말인 것. `said`에는 구간 하나의 글을 넘긴다.
pub fn find<'a>(phrases: &'a [Phrase], said: &str) -> Option<&'a Phrase> {
    let said = key(said);
    phrases.iter().find(|phrase| !said.is_empty() && key(&phrase.call) == said)
}

/// `call`을 부르는 말로 쓸 수 없으면 그 까닭. `original`은 고치고 있는 것의 원래 부르는 말이다.
pub fn check(phrases: &[Phrase], original: Option<&str>, call: &str) -> Option<Problem> {
    let new = key(call);
    if new.chars().count() < SHORTEST {
        return Some(Problem::Short);
    }
    let taken = |phrase: &Phrase| Some(phrase.call.as_str()) != original && key(&phrase.call) == new;
    phrases.iter().any(taken).then_some(Problem::Taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_lines_are_left_out_at_both_ends_only() {
        for (text, wanted) in [
            ("가\n나", "가\n나"),
            ("\n \n  가\n\n  나 \n \r\n\n", "  가\n\n  나 "),
            ("가\r\n나\r\n", "가\r\n나"),
            ("  가  ", "  가  "),
            ("\n \n", ""),
            ("", ""),
        ] {
            assert_eq!(without_edge_lines(text), wanted, "{text:?}");
        }
    }

    fn phrases(calls: &[&str]) -> Vec<Phrase> {
        calls.iter().map(|call| Phrase { call: (*call).to_owned(), text: format!("{call}의 글") }).collect()
    }

    #[test]
    fn only_the_whole_words_call_a_phrase() {
        let known = phrases(&["집 주소", "My Email"]);
        let found = |said: &str| find(&known, said).map(|phrase| phrase.call.as_str());
        for said in ["집 주소", "집주소", " 집 주소.", "집 주소?!", "집 주소…\n"] {
            assert_eq!(found(said), Some("집 주소"), "{said:?}");
        }
        assert_eq!(found("my email."), Some("My Email"));
        for said in ["집 주소가 어디예요", "집 주소 알려 줘", "우리 집 주소", "주소", "집", "", ".", "집 주소 집 주소"]
        {
            assert_eq!(found(said), None, "{said:?}");
        }
        // 비어 있는 것은 아무 말에나 걸리지 않는다.
        assert!(find(&phrases(&["", "."]), "").is_none());
    }

    #[test]
    fn a_call_must_be_long_enough_and_new() {
        let known = phrases(&["집 주소", "계좌"]);
        for call in ["", " ", "집", "집.", "!?"] {
            assert_eq!(check(&known, None, call), Some(Problem::Short), "{call:?}");
        }
        assert_eq!(check(&known, None, "집주소."), Some(Problem::Taken));
        assert_eq!(check(&known, None, "회사 주소"), None);
        // 고치는 동안에는 자기 자신과 견주지 않는다.
        assert_eq!(check(&known, Some("집 주소"), "집주소"), None);
        assert_eq!(check(&known, Some("집 주소"), "계좌"), Some(Problem::Taken));
    }

    #[test]
    fn the_contents_are_not_printed() {
        let phrase = Phrase { call: "계좌".to_owned(), text: "123-456".to_owned() };
        assert_eq!(format!("{phrase:?}"), "Phrase(..)");
    }

    #[test]
    fn lines_survive_saving() {
        let phrase =
            Phrase { call: "인사".to_owned(), text: "안녕하세요.\n\n  잘 부탁드립니다.\n".to_owned() };
        let saved = serde_json::to_string(&phrase).unwrap();
        assert_eq!(serde_json::from_str::<Phrase>(&saved).unwrap(), phrase);
    }
}
