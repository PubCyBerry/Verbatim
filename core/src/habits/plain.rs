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

/// 숫자이거나 숫자를 읽은 말로 시작하는지 여부. "사팔", "삼십오", "이천만"과, 가를 수 없는 "이사", "일이"도 해당한다. "두 시"는 아니다.
///
/// 비밀번호나 계좌번호의 일부일 수 있어, 다음에 쓸 낱말로 내지 않는다.
pub fn spells_number(word: &str) -> bool {
    let numeral = |c| is_digit(c) || "십백천만억".contains(c);
    !word.is_empty() && word.chars().take(2).all(numeral) && !word.starts_with("천천")
}

/// 비밀번호나 번호를 말할 때 쓰는 낱말인지 여부. 낱말의 일부여도 된다. "새비번은", "인증번호가", "OTP는"
fn names_secret(word: &str) -> bool {
    #[rustfmt::skip]
    const KOREAN: [&str; 11] = ["비번", "번호", "암호", "패스워드", "인증", "코드", "핀", "계좌", "카드", "주민", "여권"];
    // "opinion"의 "pin"은 아니다.
    const ENGLISH: [&str; 9] = ["otp", "pin", "pins", "code", "codes", "account", "password", "passwords", "passcode"];
    let latin = word.trim_matches(|c: char| !c.is_ascii_alphabetic());
    KOREAN.iter().any(|name| word.contains(name)) || ENGLISH.iter().any(|name| latin.eq_ignore_ascii_case(name))
}

/// `before`의 뒤에 적는 말 바로 앞의 낱말로 볼 것. `previous`이지만, 세 낱말 안에 비밀번호나 번호를 말할 때 쓰는 낱말이 있으면 그것이다. 그 뒤의 말은
/// [`may_follow`]가 막는다. 비밀번호는 "튤립"처럼 흔한 낱말일 수 있다.
pub fn leading<'a>(before: &'a str, previous: &'a str) -> &'a str {
    const NEAR: usize = 3;
    before.split_whitespace().rev().take(NEAR).find(|word| names_secret(word)).unwrap_or(previous)
}

/// `previous`의 뒤에 `word`가 온 것을 세고 제안해도 되는지 여부. 번호나 비밀번호의 일부일 수 있으면 거짓이다.
///
/// "one day"의 "one"은 흔한 말이므로, 영어는 숫자가 둘 이어졌을 때만 번호로 본다.
pub fn may_follow(previous: &str, word: &str) -> bool {
    #[rustfmt::skip]
    const ENGLISH: [&str; 14] = [
        "zero", "oh", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "double", "triple",
    ];
    let counts = |word: &str| ENGLISH.iter().any(|number| word.eq_ignore_ascii_case(number));
    let korean = spells_number(previous) || spells_number(word);
    !names_secret(previous) && !korean && !(counts(previous) && counts(word))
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

/// 받아쓴 글에서 통계에 넣어도 되는 낱말을 문장에서 바로 앞의 낱말과 함께 넘긴다. 앞의 낱말이 없으면 비어 있다.
///
/// 띄어 적은 번호와 말로 읽은 이메일은 조각마다 낱말로 보이므로 앞뒤의 조각까지 본다. 받아쓴 글에서 낱말을 꺼낼 때는 늘 이것을 쓴다.
pub fn spoken_words<'a>(text: &'a str, mut found: impl FnMut(&'a str, &'a str)) {
    let mut previous = "";
    let mut pieces = text.split_whitespace().peekable();
    let (mut after_number, mut after_address) = (false, false);
    while let Some(piece) = pieces.next() {
        let word = bare(piece);
        let next = pieces.peek().map_or("", |next| bare(next));
        // "이사 오구"처럼 띄어 적은 번호.
        let number = is_number(word);
        let split = after_number && starts_number(word) || number && starts_number(next);
        // "hong 골뱅이 example 닷컴"은 이메일이다.
        let mark = reads_address(word);
        let address = mark || after_address || reads_address(next);
        (after_number, after_address) = (number, mark);
        if !split && !address && is_plain(piece) {
            let at = piece.as_ptr() as usize - text.as_ptr() as usize;
            found(word, leading(&text[..at], previous));
        }
        // 문장 부호 뒤의 낱말은 이어진 것으로 보지 않는다.
        previous = if piece.ends_with(word) && !address { word } else { "" };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_may_be_a_part_of_a_number_are_known() {
        for word in ["사팔", "공일공", "일이", "사", "영", "십", "삼십오", "사팔입니다", "이천만", "48", "이사"]
        {
            assert!(spells_number(word), "{word}");
        }
        for word in ["두", "세", "한", "삼월", "오전", "이번", "일단", "천천히", "사람", ""] {
            assert!(!spells_number(word), "{word}");
        }
        for word in [
            "비밀번호는",
            "계좌",
            "계좌번호",
            "번호는",
            "인증번호가",
            "주민번호",
            "비번",
            "Password",
            "새비번은",
            "OTP는",
            "코드",
        ] {
            assert!(names_secret(word), "{word}");
        }
        for word in ["번개", "pink", "opinion", "계획", ""] {
            assert!(!names_secret(word), "{word}");
        }
        assert_eq!(leading("새비번은 음 그게 ", "그게"), "새비번은");
        assert_eq!(leading("새비번은 음 그게 아마 ", "아마"), "아마");
        for (previous, word) in
            [("one", "two"), ("Nine", "oh"), ("double", "seven"), ("번호는", "우리집"), ("이", "팔")]
        {
            assert!(!may_follow(previous, word), "{previous} {word}");
        }
        for (previous, word) in [("one", "day"), ("that", "one"), ("two", "people"), ("두", "시"), ("", "오늘")] {
            assert!(may_follow(previous, word), "{previous} {word}");
        }
    }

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
