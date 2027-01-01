//! 확정된 구간의 글을 이어 붙인다.

use unicode_script::{Script, UnicodeScript};

/// 구간별 글을 이어 본문 하나로 만든다. 빈 글은 건너뛰고, 줄바꿈으로 시작하는 글은 줄을 바꿔 잇는다.
pub fn join<'a>(pieces: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    pieces.into_iter().for_each(|piece| append(&mut out, piece));
    out
}

/// [`join`]으로 이은 글 `out`의 뒤에 하나를 더 잇는다.
pub fn append(out: &mut String, piece: &str) {
    let text = piece.trim();
    let gap = &piece[..piece.len() - piece.trim_start().len()];
    if gap.contains('\n') && !out.is_empty() && !text.is_empty() {
        *out += gap;
    } else if out.chars().last().is_some_and(|last| needs_space(last, text)) {
        out.push(' ');
    }
    *out += text;
}

/// `before`로 끝나는 글 뒤에 `text`를 이을 때 띄어야 하는지 여부.
pub fn needs_space(before: char, text: &str) -> bool {
    let opened = matches!(before, '(' | '[' | '{' | '<' | '“' | '‘');
    // 중국어도 쓰지만 다른 언어의 글에도 나오는 문장 부호. 이웃한 글자를 보고 어느 언어인지 정한다.
    let shared = |c| matches!(c, '“' | '”' | '‘' | '’' | '…');
    let joined = |first| match (unspaced(before), unspaced(first)) {
        (true, true) => true,
        (true, false) => shared(first),
        (false, true) => shared(before),
        (false, false) => false,
    };
    text.chars().next().is_some_and(|first| !(before.is_whitespace() || opened || joined(first)))
}

/// 띄어 쓰지 않는 중국어와 일본어의 글자인지 여부. 두 언어가 쓰는 전각 문장 부호도 포함한다.
pub fn unspaced(ch: char) -> bool {
    matches!(ch.script(), Script::Han | Script::Hiragana | Script::Katakana)
        || ('\u{3000}'..='\u{303F}').contains(&ch)
        // 가타카나와 함께 쓰는 가운뎃점과 장음 부호는 script가 Common이다.
        || matches!(ch, '\u{30FB}' | '\u{30FC}')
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
    fn a_line_break_between_segments_is_kept() {
        assert_eq!(join(["할 일입니다.", "\n1. 청소", "\n\n끝."]), "할 일입니다.\n1. 청소\n\n끝.");
        assert_eq!(join(["\n1. 청소"]), "1. 청소");
    }

    #[test]
    fn marks_shared_with_other_languages_follow_their_neighbours() {
        assert_eq!(join(["コーヒー", "をください"]), "コーヒーをください");
        assert_eq!(join(["他说“好。”", "我们走吧。"]), "他说“好。”我们走吧。");
        assert_eq!(join(["等一下……", "我们走吧。"]), "等一下……我们走吧。");
        assert_eq!(join(["他说", "“好。”"]), "他说“好。”");
        assert_eq!(join(["그는 “네”", "라고…", "말했다."]), "그는 “네” 라고… 말했다.");
    }

    #[test]
    fn blank_text_is_ignored() {
        assert_eq!(join(["   "]), "");
        assert_eq!(join(["하나", " ", "둘"]), "하나 둘");
    }
}
