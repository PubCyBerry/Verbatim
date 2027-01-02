//! 말해서 넣은 글. 언어 모델이 다듬기 전의 글과 나란히 모은다.

use std::ops::Deref;

/// 말해서 넣은 글과, 다듬기 전에는 어떤 글이었는지.
///
/// 둘을 따로 고치면 되돌린 글이 어긋나므로, 여기의 함수로만 바꾼다. 그대로 읽으면 넣은 글이다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    text: String,
    plain: String,
    /// `text`와 `plain`에서 입력란에 넣지 않은 문장 부호까지 있는 것. 규칙과 언어 모델은 이것을 읽는다.
    marked: String,
    marked_plain: String,
}

impl Said {
    /// 글을 이어 넣었다.
    pub fn push(&mut self, text: &str) {
        self.push_marked([text, text], [text, text]);
    }

    /// `plain`을 다듬은 글을 이어 넣었다.
    #[cfg(test)]
    pub fn push_tidied(&mut self, text: &str, plain: &str) {
        self.push_marked([text, text], [plain, plain]);
    }

    /// [`Self::push`]와 같고, 둘째 것은 입력란에 넣지 않은 문장 부호까지 있는 글이다. `plain`은 다듬기 전의 것이다.
    pub fn push_marked(&mut self, [text, marked]: [&str; 2], [plain, marked_plain]: [&str; 2]) {
        self.text += text;
        self.marked += marked;
        self.plain += plain;
        self.marked_plain += marked_plain;
    }

    /// 넣은 글 전체를 `text`로 바꿨다.
    pub fn set(&mut self, text: &str) {
        self.clear();
        self.push(text);
    }

    /// 넣은 글 전체를 `text`로 정리했다. `marked`는 뺀 문장 부호까지 있는 것이다. 다듬기 전의 글은 그대로다.
    pub fn retell(&mut self, text: &str, marked: &str) {
        text.clone_into(&mut self.text);
        marked.clone_into(&mut self.marked);
    }

    /// 낱말 하나를 바꿔 넣은 글이 `text`가 되었다. 다듬기 전의 글과 부호가 있는 글에서도 같은 낱말을 `put`으로 바꾼다.
    pub fn change(&mut self, text: &str, put: &dyn Fn(&str) -> String) {
        text.clone_into(&mut self.text);
        for said in [&mut self.plain, &mut self.marked, &mut self.marked_plain] {
            *said = put(said);
        }
    }

    /// 끝의 글자를 지웠다. 다듬기 전의 글이 다른 글자로 끝나면 그 글은 그대로 둔다.
    pub fn pop(&mut self) {
        if let Some(last) = self.text.pop()
            && self.plain.ends_with(last)
        {
            self.plain.pop();
        }
        self.forget_marks();
    }

    /// 입력란의 글을 따로 고쳐, 넣지 않은 문장 부호의 자리를 알 수 없다. 넣은 글을 그대로 읽게 한다.
    fn forget_marks(&mut self) {
        self.marked.clone_from(&self.text);
        self.marked_plain.clone_from(&self.plain);
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.plain.clear();
        self.marked.clear();
        self.marked_plain.clear();
    }

    /// 다듬기 전의 글.
    pub fn plain(&self) -> &str {
        &self.plain
    }

    /// 입력란에 넣지 않은 문장 부호까지 있는 글.
    pub fn marked(&self) -> &str {
        &self.marked
    }

    /// [`Self::marked`]를 다듬기 전의 글.
    pub fn marked_plain(&self) -> &str {
        &self.marked_plain
    }

    /// 다듬기 전의 글 `plain`으로 되돌렸다. `marked`는 입력란에 넣지 않은 문장 부호까지 있는 것이다.
    pub fn revert(&mut self, plain: &str, marked: &str) {
        [&mut self.text, &mut self.plain].into_iter().for_each(|text| plain.clone_into(text));
        [&mut self.marked, &mut self.marked_plain].into_iter().for_each(|text| marked.clone_into(text));
    }
}

impl Deref for Said {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_texts_change_together() {
        let mut said = Said::default();
        said.push("네. ");
        said.push_tidied("네 시에 봐.", "세 시, 아니 네 시에 봐.");
        assert_eq!((&*said, said.plain()), ("네. 네 시에 봐.", "네. 세 시, 아니 네 시에 봐."));
        said.pop();
        said.push("?");
        assert_eq!((&*said, said.plain()), ("네. 네 시에 봐?", "네. 세 시, 아니 네 시에 봐?"));
        said.set("응");
        assert_eq!((&*said, said.plain()), ("응", "응"));
        said.push_tidied("가.", "음");
        said.pop();
        assert_eq!((&*said, said.plain()), ("응가", "응음"));
        said.clear();
        assert_eq!(said, Said::default());
    }
}
