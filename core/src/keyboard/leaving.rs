//! 떠난 입력란에 넣지 않고 둔 끝 마침표를 기억한다.
//!
//! 입력란을 떠나면 받아쓰던 글([`Typing`])을 버린다. 다른 앱에 갔다가 돌아와 이어 말하면 앞 문장의 마침표를 넣어야 하므로 그것만 따로
//! 둔다. 커서 앞의 글이 떠날 때와 같을 때만 쓰며, 저장하지 않는다.

use std::collections::VecDeque;

use super::{BEFORE, Site, Typing, one_break};

/// 기억하는 입력란의 수. 메모를 적다가 대화 앱에서 답하고 돌아오는 정도면 된다.
pub(super) const SITES: usize = 4;

/// 견주려고 기억하는, 커서 앞의 글의 길이(UTF-16). 읽은 글의 맨 앞은 글자의 가운데에서 잘릴 수 있어 읽는 길이보다 짧게 둔다.
const TAIL: usize = BEFORE / 2;

/// 떠난 입력란의 넣지 않은 끝 마침표.
#[derive(Clone, Debug, Default)]
pub struct Leaving {
    left: VecDeque<Left>,
}

#[derive(Clone, Debug)]
struct Left {
    site: Site,
    /// 커서 앞에 있던 글의 끝부분.
    before: String,
    stop: char,
}

impl Leaving {
    /// `typing`으로 받아쓰던 `site`를 떠난다. 비밀번호처럼 글을 남기면 안 되는 칸은 기억하지 않는다.
    pub fn leave(&mut self, site: &Site, typing: &Typing) {
        self.left.retain(|left| left.site != *site);
        let before = one_break(&typing.around.before);
        let before = tail(&before);
        if let Some(stop) = typing.held.filter(|_| !site.secret && !before.is_empty()) {
            self.left.truncate(SITES - 1);
            self.left.push_front(Left { site: site.clone(), before: before.to_owned(), stop });
        }
    }

    /// `site`로 돌아와 커서 앞의 글이 `before`일 때, 이어서 말한 글의 앞에 넣을 마침표.
    pub fn held(&self, site: &Site, before: &str) -> Option<char> {
        let left = self.left.iter().find(|left| left.site == *site)?;
        (left.before == tail(&one_break(before))).then_some(left.stop)
    }
}

/// `text`의 마지막 [`TAIL`]만큼.
pub(super) fn tail(text: &str) -> &str {
    let mut length = 0;
    let fits = |c: &(usize, char)| {
        length += c.1.len_utf16();
        length <= TAIL
    };
    text.char_indices().rev().take_while(fits).last().map_or("", |(at, _)| &text[at..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        keyboard::{Edit, Field},
        state::{Segment, SegmentState},
    };

    fn site(package: &str) -> Site {
        Site { package: package.to_owned(), field_id: 1, input_type: 1, secret: false }
    }

    /// `before`의 뒤에 `said`를 받아썼다.
    fn said(before: &str, said: &str) -> Typing {
        let mut typing = Typing::new(before, Field { drops_stop: true, lines: true, ..Field::default() }, 0);
        typing.update(&segment(0, said));
        typing
    }

    fn segment(id: i32, text: &str) -> Segment {
        Segment { id, state: SegmentState::Done, text: text.to_owned(), ..Segment::default() }
    }

    #[test]
    fn a_sentence_said_after_coming_back_ends_the_one_before_it() {
        let mut leaving = Leaving::default();
        leaving.leave(&site("memo"), &said("", "내일 봐요."));
        let before = "내일 봐요";
        let held = leaving.held(&site("memo"), before);
        let field = Field { drops_stop: true, lines: true, ..Field::default() };
        let mut again = Typing::new(before, field, 5).resume(held);
        assert_eq!(again.update(&segment(5, "오늘은 못 가요.")), [Edit::Commit(". 오늘은 못 가요".to_owned())]);
        // 말한 것을 지우고 떠났다가 다시 와도 그대로다.
        assert_eq!(leaving.held(&site("memo"), before), Some('.'));
    }

    #[test]
    fn nothing_is_added_when_the_text_or_the_field_is_different() {
        let mut leaving = Leaving::default();
        leaving.leave(&site("memo"), &said("", "내일 봐요."));
        for before in ["", "내일 봐요.", "내일 봐요 ", "내일", "꼭 내일 봐요", "내일 봐요\n"] {
            assert_eq!(leaving.held(&site("memo"), before), None, "{before:?}");
        }
        assert_eq!(leaving.held(&site("chat"), "내일 봐요"), None);
        assert_eq!(leaving.held(&Site { field_id: 2, ..site("memo") }, "내일 봐요"), None);
        // 넣지 않은 마침표가 없는 채로 다시 떠났다.
        leaving.leave(&site("memo"), &said("", "내일 볼까요?"));
        assert_eq!(leaving.held(&site("memo"), "내일 봐요"), None);
        assert_eq!(leaving.held(&site("memo"), "내일 볼까요?"), None);
    }

    #[test]
    fn a_secret_field_is_not_remembered() {
        let mut leaving = Leaving::default();
        let secret = Site { secret: true, ..site("bank") };
        leaving.leave(&secret, &said("", "내일 봐요."));
        assert!(leaving.left.is_empty());
    }

    #[test]
    fn a_few_fields_are_remembered_at_once() {
        let mut leaving = Leaving::default();
        for name in ["a", "b", "c", "d", "e", "b"] {
            leaving.leave(&site(name), &said("", "네."));
        }
        let known = ["a", "b", "c", "d", "e"].map(|name| leaving.held(&site(name), "네").is_some());
        assert_eq!(known, [false, true, true, true, true]);
    }

    #[test]
    fn only_the_end_of_a_long_text_is_kept() {
        let mut leaving = Leaving::default();
        let long = "🙂가".repeat(40);
        leaving.leave(&site("memo"), &said(&long, "내일 봐요."));
        assert!(leaving.left[0].before.encode_utf16().count() <= TAIL);
        // 돌아와서 읽은 글은 글자의 가운데에서 잘려 시작할 수 있다.
        let text: Vec<u16> = format!("{long} 내일 봐요").encode_utf16().collect();
        for length in BEFORE - 2..=BEFORE {
            let read = String::from_utf16_lossy(&text[text.len() - length..]);
            assert_eq!(leaving.held(&site("memo"), &read), Some('.'), "{length}");
        }
    }
}
