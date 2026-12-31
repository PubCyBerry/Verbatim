//! 이번에 말한 글 전체를 정리할 때의 조건과 기다림. 차례는 [`Tidying`](super::tidying::Tidying)이 정한다.
//!
//! 말하는 동안에는 문장마다 다듬고, 쉬거나 끝나면 글 전체를 언어 모델이 본다. 목록, 단계, 바꾼 마음은 글 전체를 봐야 알 수 있다. 손대지 않은
//! 이번 글만 바꾼다. 쉴 때의 차례는 [`pausing`](super::tidying)에 있다.

use super::Typing;
use crate::polish;

/// 말이 끝난 때부터 답을 기다리는 가장 긴 시간(ms).
pub(super) const LIMIT: u64 = 8000;

/// 한 번에 정리하는 가장 긴 글(글자, 낱말). 더 길면 [`LIMIT`] 안에 답이 오기 어렵다.
const LONGEST: usize = 250;
const MOST_WORDS: usize = 100;

/// 고칠 단서가 없어도 묻는 글의 낱말 수.
pub(super) const ENOUGH_WORDS: usize = 4;

/// 맺지 않고 끝나도 다 말한 것으로 볼 글의 낱말 수. "… 병에 담아 날짜 꼭 적고", "재료는 … 달걀노른자까지"
const WHOLE_WORDS: usize = 8;

/// 말이 끝났을 때의 입력란.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// 줄을 나눈 글을 넣을 수 있는지 여부. [`Field::breaks`](super::Field::breaks)이고, 앱이 그런 글을 거절한 적이 없을 때다.
    pub lines: bool,
    /// 줄을 나눈 글은 말이 끝난 뒤에만 넣는지 여부. 줄마다 문단으로 나누는 웹의 편집기는 커서를 넣은 글의 끝에 두지 않을 수 있어, 이어 말한
    /// 글이 다른 자리에 들어간다.
    pub waits: bool,
}

/// 이번에 말한 글 전체.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Whole {
    /// 끝 마침표까지 붙인 글. 앞의 글과 띄운 것은 뺐다.
    pub text: String,
    pub language: Option<String>,
    /// 모두 아직 밑줄 친 묶음 하나인지 여부.
    pub single: bool,
    /// 줄이 이미 나뉘었거나, 앞에 있던 목록의 다음 항목인지 여부.
    pub listed: bool,
}

/// 확정한 글에 맡긴 물음.
#[derive(Clone, Debug)]
pub struct Arranging {
    pub number: u64,
    pub text: String,
    /// 마이크를 켠 채 쉴 때 물었으면, 말한 그대로의 글 전체. `text`는 그것을 규칙으로 고쳤거나 뒷부분만 떼어 낸 것이다.
    pub told: Option<String>,
    /// 물을 때의 [`Typing::said`].
    said: String,
    /// 확정한 직후의 말한 글과 넣지 않은 마침표. 그 뒤에 손으로 치면 달라진다.
    typed: (String, Option<char>),
    until: u64,
}

impl Arranging {
    /// `typing`은 글을 모두 확정한 뒤의 것이고, `ended`는 말이 끝난 때다.
    pub fn new(number: u64, text: String, typing: &Typing, ended: u64) -> Self {
        let typed = (typing.typed().to_owned(), typing.unsaid());
        Self { number, said: text.clone(), text, told: None, typed, until: ended + LIMIT }
    }

    /// 마이크를 켠 채 쉬는 동안 `now`에 물은 것.
    pub fn resting(number: u64, text: String, told: String, typing: &Typing, now: u64) -> Self {
        Self { said: typing.said(), told: Some(told), ..Self::new(number, text, typing, now) }
    }

    /// 말한 글을 정리한 뒤 `until`까지, 잘못 들은 낱말을 바꾸게 한 것.
    pub fn choosing(number: u64, text: String, typing: &Typing, until: u64) -> Self {
        Self { until, ..Self::new(number, text, typing, until) }
    }

    /// 확정한 뒤로 손대지 않아 정리한 글로 바꿔도 되는지 여부. [`Typing::said`]는 넣지 않은 마침표까지 붙이므로, 그 마침표를 손으로 친 것을 알 수
    /// 없다.
    pub fn stands(&self, typing: &Typing) -> bool {
        typing.said() == self.said && typing.typed() == self.typed.0 && typing.unsaid() == self.typed.1
    }

    /// 답을 더 기다리지 않는 때.
    pub fn until(&self) -> u64 {
        self.until
    }
}

/// 말한 글 전체 `text`를 언어 모델에 물을지 여부. `code`는 전사한 언어의 코드다.
///
/// 이어지는 말로 끝난 짧은 글은 아직 덜 말한 것으로 보고 묻지 않는다.
pub fn asks(text: &str, code: Option<&str>) -> bool {
    let words = text.split_whitespace().count();
    fits(text)
        && !text.contains('\n')
        && !goes_on(text)
        && matches!(polish::Tongue::of(text, code), Some(polish::Tongue::Korean | polish::Tongue::English))
        && (words >= ENOUGH_WORDS || polish::worth(text, code))
}

/// 한 번에 정리할 수 있는 길이인지 여부.
pub fn fits(text: &str) -> bool {
    text.chars().count() <= LONGEST && text.split_whitespace().count() <= MOST_WORDS
}

/// 뒤에 말이 이어지는 글인지 여부. "우유랑 식빵이랑", "계란 사고 그리고"
fn goes_on(text: &str) -> bool {
    #[rustfmt::skip]
    const LINKS: [&str; 18] = [
        "그리고", "그러고", "그래서", "그런데", "근데", "그다음에", "아니면", "또", "and", "but", "or", "because", "if", "the", "a", "an", "my",
        "your",
    ];
    let word =
        text.trim_end_matches(['.', ',', '。', '、', ' ']).rsplit(char::is_whitespace).next().unwrap_or_default();
    let short = text.split_whitespace().count() < WHOLE_WORDS;
    LINKS.contains(&word.to_lowercase().as_str()) || short && (polish::hangs(text) || word.ends_with(['고', '랑']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_texts_of_four_words_are_asked() {
        for text in [
            "내일 할 일은 보고서 쓰고 민수한테 전화하고 장 보는 거야.",
            "오늘은 날씨가 참 좋다.",
            "회의는 네 시고요 장소는 본관이고요.",
            "Let's meet on Friday, no, on Monday.",
            // 맺지 않았어도 길게 말했으면 다 말한 글이다.
            "내일 할 일은 보고서 쓰고 민수한테 전화하고 장 보고.",
            "이번 주에 먹여 본 재료는 브로콜리, 닭고기, 배, 그리고 달걀노른자까지.",
            "Check both brackets, tighten the bolts and screw them in.",
        ] {
            assert!(asks(text, Some(if text.is_ascii() { "en" } else { "ko" })), "{text}");
        }
        for text in [
            "네, 알겠어요.",
            "마트에서 살 거 우유랑 계란이랑 식빵이랑.",
            "민수한테 전화하고 장 보고.",
            "우유랑 계란 사고 그리고.",
            "내일은 보고서 쓰고 민수한테 전화하고 장도 보고 그리고.",
            "저는 이번에는 다음 주부터.",
            "내일 할 일\n1. 보고서 쓰기\n2. 장 보기",
            "明日の会議は 三時 です から お願いします。",
            "Das ist ein langer deutscher Satz.",
        ] {
            assert!(!asks(text, None), "{text}");
        }
        assert!(asks(&"가 ".repeat(100), None) && !asks(&"가 ".repeat(101), None));
        assert!(!asks(&"가나다라 ".repeat(60), None));
        // 짧아도 고칠 단서가 있으면 묻는다.
        assert!(asks("세 시, 아니 네 시.", Some("ko")));
    }
}
