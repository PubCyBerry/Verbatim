//! 말해서 넣은 글. 언어 모델이 다듬기 전의 글과 나란히 모은다.

use std::ops::{Deref, Range};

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
    /// 지우지 못해 남긴 글이 있는 범위. `text`의 것과 `plain`의 것이다.
    doubled: Vec<[Range<usize>; 2]>,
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
        self.doubled.clear();
    }

    /// 낱말 하나를 바꿔 넣은 글이 `text`가 되었다. 다듬기 전의 글과 부호가 있는 글에서도 같은 낱말을 `put`으로 바꾼다.
    pub fn change(&mut self, text: &str, put: &dyn Fn(&str) -> String) {
        text.clone_into(&mut self.text);
        for said in [&mut self.plain, &mut self.marked, &mut self.marked_plain] {
            *said = put(said);
        }
        self.doubled.clear();
    }

    /// 끝의 글자를 지웠다. 다듬기 전의 글이 다른 글자로 끝나면 그 글은 그대로 둔다.
    pub fn pop(&mut self) {
        if let Some(last) = self.text.pop()
            && self.plain.ends_with(last)
        {
            self.plain.pop();
        }
        self.forget_marks();
        let (text, plain) = (self.text.len(), self.plain.len());
        self.doubled.retain(|[a, b]| a.end <= text && b.end <= plain);
    }

    /// 마지막에 넣은 `last`의 앞에 `text`가 남아 있는 것을 알았다. 지울 때 함께 지운다.
    pub fn insert(&mut self, text: &str, last: &str) {
        let ranges = [&mut self.text, &mut self.plain].map(|said| {
            // 다듬기 전의 글은 `last`로 끝나지 않을 수 있다.
            let at = said.strip_suffix(last).map_or(said.len(), str::len);
            said.insert_str(at, text);
            at..at + text.len()
        });
        self.forget_marks();
        self.doubled.push(ranges);
    }

    /// 지우지 못해 남긴 글이 있는지 여부.
    pub fn is_doubled(&self) -> bool {
        !self.doubled.is_empty()
    }

    /// 남긴 글을 뺀 글.
    pub fn single(&self) -> String {
        self.without(&self.text, 0)
    }

    /// 처음 남긴 글부터의 글과, 거기에서 남긴 글이 있는 범위.
    pub fn doubled_tail(&self) -> (&str, Vec<Range<usize>>) {
        let start = self.doubled.iter().map(|ranges| ranges[0].start).min().unwrap_or(self.text.len());
        let ranges = self.doubled.iter().map(|ranges| ranges[0].start - start..ranges[0].end - start);
        (&self.text[start..], ranges.collect())
    }

    fn without(&self, said: &str, which: usize) -> String {
        let mut rest = said.to_owned();
        for ranges in self.doubled.iter().rev() {
            rest.replace_range(ranges[which].clone(), "");
        }
        rest
    }

    /// 남긴 글을 지웠다.
    pub fn mend(&mut self) {
        (self.text, self.plain) = (self.single(), self.without(&self.plain, 1));
        self.doubled.clear();
        self.forget_marks();
    }

    /// 남긴 글을 지우지 않기로 했다.
    pub fn leave_doubled(&mut self) {
        self.doubled.clear();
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
        self.doubled.clear();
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
        self.doubled.clear();
    }
}

/// `there`에서 `text`의 `drops`에 있는 글을 뺀 글. `there`는 `text`와 줄바꿈의 수만 다를 수 있다.
pub fn cut(there: &str, text: &str, drops: &[Range<usize>]) -> String {
    let mut rest = String::new();
    let mut there = there.chars().peekable();
    let mut last = None;
    for (at, c) in text.char_indices() {
        let kept = !drops.iter().any(|drop| drop.contains(&at));
        if c == '\n' && last == Some('\n') {
            // 이어진 줄바꿈은 앞에서 함께 옮겼다.
            continue;
        }
        last = Some(c);
        while let Some(next) = there.next() {
            rest.extend(kept.then_some(next));
            if c != '\n' || there.peek() != Some(&'\n') {
                break;
            }
        }
    }
    rest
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

    #[test]
    fn a_text_left_behind_is_taken_out_of_both() {
        let mut said = Said::default();
        said.push_tidied("네.", "음 네.");
        said.push(" 세 시에 봐.");
        said.insert(" 아직", " 세 시에 봐.");
        said.push_tidied(" 좋아.", " 음 좋아.");
        said.insert(" 좋", " 좋아.");
        assert_eq!((&*said, said.plain()), ("네. 아직 세 시에 봐. 좋 좋아.", "음 네. 아직 세 시에 봐. 음 좋 좋아."));
        assert_eq!(said.single(), "네. 세 시에 봐. 좋아.");
        said.mend();
        assert_eq!((&*said, said.plain()), ("네. 세 시에 봐. 좋아.", "음 네. 세 시에 봐. 음 좋아."));
        assert!(!said.is_doubled());
        // 남긴 글의 일부를 지웠으면 어디까지가 남긴 글인지 모른다.
        said.insert("가", "");
        said.pop();
        assert!(!said.is_doubled());
    }

    #[test]
    fn only_what_was_left_behind_is_cut() {
        assert_eq!(cut("가나 다라 마바", "가나 다라 마바", &[0..7, 13..20]), "다라");
        // 줄바꿈 하나를 둘로 읽어 주는 편집기에서는 읽은 수를 그대로 둔다.
        let text = "\n아직\n가나\n이제\n다라";
        assert_eq!(cut("\n\n아직\n\n가나\n\n이제\n\n다라", text, &[0..7, 14..21]), "\n\n가나\n\n다라");
        assert_eq!(cut(text, text, &[0..7, 14..21]), "\n가나\n다라");
    }
}
