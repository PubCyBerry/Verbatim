//! 통계에 넣어도 되는 글인지 띄어쓰기로 나눈 조각마다 가린다.

use crate::keys::{Text, hangul, sheet::is_word};

/// 조각에 번호, 이메일, 링크, 비밀번호로 볼 만한 것이 없는지 여부. 하나라도 있으면 조각 전체를 세지 않는다.
///
/// 낱말만 보면 "hong@example.com"의 "hong"과 "example"이 저마다 낱말로 보인다.
pub fn is_plain(piece: &str) -> bool {
    let bare = bare(piece);
    let marked = piece.contains(|c: char| c.is_numeric() || "@/\\_=&%#".contains(c));
    let latin = bare.contains(|c: char| c.is_ascii_alphabetic());
    !marked && (!latin || bare.chars().all(is_word))
}

/// 앞뒤의 부호를 뺀 조각.
pub fn bare(piece: &str) -> &str {
    piece.trim_matches(|c: char| !c.is_alphanumeric())
}

/// 이메일이나 링크를 말로 읽은 것인지 여부. 앞뒤의 조각도 그 일부다.
pub fn reads_address(word: &str) -> bool {
    word.starts_with("골뱅이") || word.starts_with("닷컴") || word.starts_with("점컴")
}

/// 숫자이거나 숫자를 하나씩 한글로 읽은 글자인지 여부.
fn is_digit(c: char) -> bool {
    c.is_numeric() || "영공일이삼사오육륙칠팔구".contains(c)
}

pub fn is_number(word: &str) -> bool {
    !word.is_empty() && word.chars().all(is_digit)
}

/// 숫자로 시작하는 말인지 여부. "칠팔입니다"처럼 뒤에 다른 말이 붙은 것도 해당한다.
pub fn starts_number(word: &str) -> bool {
    is_number(word) || word.chars().take(2).filter(|&c| is_digit(c)).count() == 2
}

/// 배워도 되는 낱말인지 여부. 숫자가 있거나 숫자를 읽은 말이면 전화번호나 인증 번호일 수 있어 배우지 않는다.
pub fn learnable(word: &str) -> bool {
    let letters = word.chars().all(|c| hangul::is_syllable(c) || (c.is_alphabetic() && !is_jamo(c)) || c == '\'');
    // "사이"나 "이사"처럼 짧은 것은 낱말일 때가 많다.
    let number = word.split(|c| !is_digit(c)).any(|digits| digits.chars().nth(2).is_some());
    letters && !number && word.chars().nth(1).is_some() && Text::new(word).is_some()
}

fn is_jamo(c: char) -> bool {
    ('\u{3131}'..='\u{318e}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_addresses_and_passwords_are_not_plain() {
        for piece in [
            "hong@example.com",
            "hong@",
            "example.com",
            "https://example.com/a",
            "(www.example.com)",
            "@hong",
            "hong_gildong",
            "482-913",
            "카드1234",
            "3시에",
            "correct.horse",
            "Tr!cky",
            "a=b",
            "한국.com",
        ] {
            assert!(!is_plain(piece), "{piece}");
        }
        for piece in ["회의", "회의(내일)", "네?네.", "\"좋은", "hello.", "it's", "LLM은", "...", "ㅋㅋ"] {
            assert!(is_plain(piece), "{piece}");
        }
    }
}
