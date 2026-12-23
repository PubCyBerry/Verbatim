//! 확정된 구간의 글을 이어 붙인다.

use unicode_script::{Script, UnicodeScript};

/// 구간별 글을 이어 본문 하나로 만든다. 빈 글은 건너뛴다.
pub fn join<'a>(pieces: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for piece in pieces.into_iter().map(str::trim) {
        if out.chars().last().is_some_and(|last| needs_space(last, piece)) {
            out.push(' ');
        }
        out.push_str(piece);
    }
    out
}

/// `before`로 끝나는 글 뒤에 `text`를 이을 때 띄어야 하는지 여부.
pub fn needs_space(before: char, text: &str) -> bool {
    let opened = matches!(before, '(' | '[' | '{' | '<' | '“' | '‘');
    let joined = |first| unspaced(before) && unspaced(first);
    text.chars().next().is_some_and(|first| !(before.is_whitespace() || opened || joined(first)))
}

/// 띄어 쓰지 않는 중국어와 일본어의 글자인지 여부. 두 언어가 쓰는 전각 문장 부호도 포함한다.
pub fn unspaced(ch: char) -> bool {
    matches!(ch.script(), Script::Han | Script::Hiragana | Script::Katakana)
        || ('\u{3000}'..='\u{303F}').contains(&ch)
        || ('\u{FF00}'..='\u{FFEF}').contains(&ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_are_joined_with_a_space() {
        assert_eq!(join([" 안녕하세요. ", "반갑습니다."]), "안녕하세요. 반갑습니다.");
    }

    #[test]
    fn chinese_and_japanese_are_joined_without_a_space() {
        assert_eq!(join(["今天天气很好。", "我们去公园吧。"]), "今天天气很好。我们去公园吧。");
    }

    #[test]
    fn blank_text_is_ignored() {
        assert_eq!(join(["   "]), "");
        assert_eq!(join(["하나", " ", "둘"]), "하나 둘");
    }
}
