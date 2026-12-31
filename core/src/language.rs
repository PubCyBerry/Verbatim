//! 언어를 자동으로 정할 때의 후보와, 후보에 없는 언어로 받아쓴 글인지의 판단.

use unicode_script::{Script, UnicodeScript};

/// 언어를 자동으로 정할 때의 후보. 첫째가 늘 쓰는 언어다. 다른 언어로 말할 때는 설정에서 그 언어를 고른다.
///
/// 소리가 비슷한 언어가 후보에 있으면 짧은 말을 그 언어로 받아쓰기 쉽고, 후보가 없으면 모델이 아무 언어로나 받아쓴다.
pub const HEARD: [&str; 2] = ["ko", "en"];

/// `language`로 정해 두고 말할 때 섞어 말할 수 있는 언어. 정하지 않았거나 한국어로 정했으면 [`HEARD`]이고, 다른 언어로 정했으면 비어 있다.
pub fn heard(language: Option<&str>) -> Vec<String> {
    let mixes = language.is_none_or(|code| code == HEARD[0]);
    HEARD.iter().filter(|_| mixes).map(|&code| code.to_owned()).collect()
}

/// `text`를 적은 언어가 아닌 후보. 글자의 절반보다 많은 것이 로마자이면 영어로 적은 글로 본다.
pub fn other<'a>(text: &str, candidates: &'a [String]) -> Option<&'a str> {
    let (mut all, mut latin) = (0, 0);
    for script in text.chars().filter(|c| c.is_alphabetic()).map(|c| c.script()) {
        all += 1;
        latin += usize::from(script == Script::Latin);
    }
    candidates.iter().map(String::as_str).find(|&code| (code == "en") != (latin * 2 > all))
}

/// 글자의 절반보다 많은 것이 `candidates`의 어느 언어도 쓰지 않는 문자인지 여부. 한자가 몇 자 섞인 한국어는 해당하지 않는다.
///
/// 로마자는 후보에 늘 영어가 있어 해당하지 않는다. 그래서 스페인어처럼 로마자를 쓰는 언어로 잘못 받아쓴 것은 알 수 없다.
pub fn is_foreign(text: &str, candidates: &[String]) -> bool {
    let speaks = |codes: &[&str]| candidates.iter().any(|code| codes.contains(&code.as_str()));
    let (mut all, mut foreign) = (0, 0);
    for script in text.chars().filter(|c| c.is_alphabetic()).map(|c| c.script()) {
        let ours = match script {
            // 여러 문자가 함께 쓰는 글자. 장음 부호가 여기에 든다.
            Script::Common | Script::Inherited => continue,
            Script::Latin => true,
            Script::Hangul => speaks(&["ko"]),
            Script::Hiragana | Script::Katakana => speaks(&["ja"]),
            Script::Han => speaks(&["ja", "zh"]),
            Script::Greek => speaks(&["el"]),
            Script::Arabic => speaks(&["ar"]),
            _ => false,
        };
        all += 1;
        foreign += usize::from(!ours);
    }
    foreign * 2 > all
}

/// 구간에 적을 언어. `asked`는 전사할 때 정해 둔 언어이고, `heard`는 모델이 답한 언어다.
///
/// 앞의 말과 함께 들은 짧은 영어는 글만 영어로 나오고 `heard`는 앞의 언어다. 그대로 적으면 언어 모델이 다듬지 않는다. 낱말이 하나면
/// 한국어로 말하다가 한 "OK"나 "API"일 수 있어 그대로 둔다.
pub fn of_segment(asked: Option<String>, heard: Option<String>, text: &str) -> Option<String> {
    let other = heard.as_deref().is_some_and(|code| ["ko", "ja", "zh", "el", "ar"].contains(&code));
    if asked.is_none() && other && is_latin(text) && text.split_whitespace().filter(|word| has_letter(word)).count() > 1
    {
        return Some("en".to_owned());
    }
    heard.or(asked)
}

fn has_letter(text: &str) -> bool {
    text.contains(char::is_alphabetic)
}

fn is_latin(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphabetic()).all(|c| c.script() == Script::Latin)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|&code| code.to_owned()).collect()
    }

    #[test]
    fn korean_and_english_are_heard_unless_another_language_is_chosen() {
        assert_eq!(heard(None), ["ko", "en"]);
        assert_eq!(heard(Some("ko")), ["ko", "en"]);
        assert!(heard(Some("en")).is_empty() && heard(Some("ja")).is_empty());
    }

    #[test]
    fn the_other_language_is_told_by_the_letters() {
        let other = |text: &str| other(text, &heard(None)).map(str::to_owned);
        assert_eq!(other("회의는 여기까지 하겠습니다.").as_deref(), Some("en"));
        assert_eq!(other("오늘은 API 문서를 봅니다.").as_deref(), Some("en"));
        assert_eq!(other("See you tomorrow.").as_deref(), Some("ko"));
        assert_eq!(super::other("네", &[]), None);
    }

    #[test]
    fn text_in_a_script_nobody_speaks_is_foreign() {
        let korean = heard(None);
        for text in ["はい、そうです。", "コーヒー", "今天天气很好。", "Привет", "안녕 こんにちは、元気ですか"]
        {
            assert!(is_foreign(text, &korean), "{text}");
        }
        for text in ["", "...", "123", "네, 그렇습니다.", "대한민국(大韓民國)의 헌법", "Hello, 안녕.", "¿Qué tal?"]
        {
            assert!(!is_foreign(text, &korean), "{text}");
        }
    }

    #[test]
    fn english_said_after_another_language_is_named_english() {
        let named = |asked: Option<&str>, heard: Option<&str>, text| {
            of_segment(asked.map(str::to_owned), heard.map(str::to_owned), text).unwrap_or_default()
        };
        assert_eq!(named(None, Some("ko"), "Thank you so much."), "en");
        assert_eq!(named(None, Some("ja"), "See you at 7."), "en");
        for text in ["OK.", "API 2", "3, 4.", "", "네, thank you so much.", "はい、そうです。"] {
            assert_eq!(named(None, Some("ko"), text), "ko", "{text}");
        }
        // 로마자를 쓰는 다른 언어는 글자로 알 수 없다.
        assert_eq!(named(None, Some("de"), "Wir treffen uns morgen."), "de");
        assert_eq!(named(None, None, "Thank you so much."), "");
        // 정해 둔 언어는 바꾸지 않는다.
        assert_eq!(named(Some("ko"), Some("ko"), "Thank you so much."), "ko");
        assert_eq!(named(Some("ko"), None, "네."), "ko");
    }

    #[test]
    fn the_candidates_are_not_foreign() {
        assert!(!is_foreign("はい、東京です。", &codes(&["ja"])));
        assert!(!is_foreign("今天天气很好。", &codes(&["zh"])));
        assert!(is_foreign("안녕하세요", &codes(&["ja"])));
    }
}
