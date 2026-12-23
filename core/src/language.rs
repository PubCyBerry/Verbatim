//! 언어를 자동으로 정할 때의 후보와, 후보에 없는 언어로 받아쓴 글인지의 판단.

use unicode_script::{Script, UnicodeScript};

use crate::catalog::LANGUAGES;

/// 자동으로 정할 때의 후보. 휴대폰의 언어 목록(`ko-KR` 같은 태그)에서 영어가 아닌 첫째 언어와 영어다. 첫째가 기본 언어다.
///
/// 목록에 다른 언어가 더 있어도 후보에 넣지 않는다. 소리가 비슷한 언어가 후보에 있으면 짧은 말을 그 언어로 받아쓰는 일이 남기
/// 때문이다. 그 언어로 말할 때는 언어를 직접 고른다. 영어만 있거나 첫째 언어를 앱에서 고를 수 없으면 비어 있고, 모델이 정한
/// 언어를 그대로 쓴다.
pub fn candidates<'a>(phone: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let usual = phone.into_iter().filter_map(|tag| tag.split('-').next()).find(|code| *code != "en");
    match usual {
        Some(code) if LANGUAGES.iter().any(|language| language.code == Some(code)) => {
            vec![code.to_owned(), "en".to_owned()]
        }
        _ => Vec::new(),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_language_that_is_not_english_and_english() {
        assert_eq!(candidates(["ko-KR"]), ["ko", "en"]);
        assert_eq!(candidates(["en-US", "ko-KR", "en-GB"]), ["ko", "en"]);
        assert_eq!(candidates(["ko-KR", "en-US", "ja-JP"]), ["ko", "en"]);
        assert_eq!(candidates(["zh-Hant-TW", "ja-JP"]), ["zh", "en"]);
    }

    #[test]
    fn an_unknown_first_language_leaves_the_choice_to_the_model() {
        assert!(candidates(["ru-RU", "ko-KR"]).is_empty());
        assert!(candidates(["en-US"]).is_empty());
        assert!(candidates([]).is_empty());
    }

    #[test]
    fn text_in_a_script_nobody_speaks_is_foreign() {
        let korean = candidates(["ko-KR"]);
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
    fn the_candidates_are_not_foreign() {
        assert!(!is_foreign("はい、東京です。", &candidates(["ja-JP"])));
        assert!(is_foreign("はい、東京です。", &candidates(["ko-KR", "ja-JP"])));
        assert!(!is_foreign("今天天气很好。", &candidates(["zh-CN"])));
        assert!(is_foreign("안녕하세요", &candidates(["ja-JP"])));
    }
}
