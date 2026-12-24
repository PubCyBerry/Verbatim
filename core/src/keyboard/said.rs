//! 말해서 넣은 글. 언어 모델이 다듬기 전의 글과 나란히 모은다.

use std::ops::Deref;

/// 말해서 넣은 글과, 다듬기 전에는 어떤 글이었는지.
///
/// 둘을 따로 고치면 되돌린 글이 어긋나므로, 여기의 함수로만 바꾼다. 그대로 읽으면 넣은 글이다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    text: String,
    plain: String,
}

impl Said {
    /// 글을 이어 넣었다.
    pub fn push(&mut self, text: &str) {
        self.push_tidied(text, text);
    }

    /// `plain`을 다듬은 글을 이어 넣었다.
    pub fn push_tidied(&mut self, text: &str, plain: &str) {
        self.text += text;
        self.plain += plain;
    }

    /// 넣은 글 전체를 `text`로 바꿨다.
    pub fn set(&mut self, text: &str) {
        self.clear();
        self.push(text);
    }

    /// 넣은 글 전체를 `text`로 정리했다. 다듬기 전의 글은 그대로다.
    pub fn retell(&mut self, text: &str) {
        text.clone_into(&mut self.text);
    }

    /// 끝의 글자를 지웠다. 다듬기 전의 글이 다른 글자로 끝나면 그 글은 그대로 둔다.
    pub fn pop(&mut self) {
        if let Some(last) = self.text.pop()
            && self.plain.ends_with(last)
        {
            self.plain.pop();
        }
    }

    /// 마지막에 넣은 `last`의 앞에 `text`가 남아 있는 것을 알았다. 지울 때 함께 지운다.
    pub fn insert(&mut self, text: &str, last: &str) {
        for said in [&mut self.text, &mut self.plain] {
            // 다듬기 전의 글은 `last`로 끝나지 않을 수 있다.
            let at = said.strip_suffix(last).map_or(said.len(), str::len);
            said.insert_str(at, text);
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.plain.clear();
    }

    /// 다듬기 전의 글.
    pub fn plain(&self) -> &str {
        &self.plain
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
