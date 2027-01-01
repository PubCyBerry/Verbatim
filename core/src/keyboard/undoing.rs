//! 입력란의 글을 바꾸지 못한 까닭과, 다른 언어로 다시 받아쓴 글을 되돌리는 방법.

use super::{
    BEFORE,
    swap::{Place, Swap, ending, follows},
};
use crate::say::undoing;

/// 글을 바꾸지 못한 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// 입력란의 글이 바뀌었다.
    Moved,
    /// 입력란이 새 글을 받지 않아 원래의 글로 되돌렸다.
    Refused,
    /// 새 글이 다 들어가지 않아 원래의 글로 되돌렸다.
    Cut,
    /// 앱이 답하지 않았다.
    Unanswered,
    /// 바꾼 글이 들어갔는지 확인하지 못했다.
    Unsure,
    /// 되돌릴 것이 없다.
    Nothing,
}

impl Miss {
    pub const ALL: [Self; 6] = [Self::Moved, Self::Refused, Self::Cut, Self::Unanswered, Self::Unsure, Self::Nothing];

    /// 사용자에게 알리는 글.
    pub fn text(self) -> &'static str {
        match self {
            Self::Moved => undoing::text_moved(),
            Self::Refused => undoing::field_refused(),
            Self::Cut => undoing::field_full(),
            Self::Unanswered => undoing::app_silent(),
            Self::Unsure => undoing::unsure(),
            Self::Nothing => undoing::nothing_to_undo(),
        }
    }
}

/// 다시 받아쓴 글을 되돌리는 방법. 그 글이 커서의 바로 앞에 있는 동안만 쓸 수 있다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    was: String,
    now: String,
    before: String,
    /// 다시 받아쓴 글이 끝나는 자리(UTF-16).
    end: Option<i32>,
}

impl Undo {
    /// `swap`을 되돌리는 방법과, 바꿀 글의 앞까지 적은 `swap`. `before`는 커서 앞의 글을 [`Self::reach`]만큼 읽은 것이고, 바꿀 글이 그
    /// 끝에 없으면 `None`이다.
    pub fn of(swap: Swap, before: &str) -> Option<(Self, Swap)> {
        let before = before.strip_suffix(swap.from.as_str())?.to_owned();
        let undo = Self { was: swap.from.clone(), now: swap.to.clone(), before: before.clone(), end: None };
        Some((undo, Swap { before: Some(before), ..swap }))
    }

    /// 커서 앞에 `text`가 있는지 알려면 읽어야 하는 길이(UTF-16).
    pub fn reach(text: &str) -> usize {
        text.encode_utf16().count() + BEFORE
    }

    /// 입력란에서 다시 읽은 글과, 그 뒤에 커서가 있는 자리를 기억한다. 줄바꿈이 넣은 것과 다르게 읽히는 칸이 있다.
    pub fn lands(self, now: String, end: i32) -> Self {
        Self { now, end: Some(end), ..self }
    }

    /// 넣은 것을 확인하지 못한 글이 커서 앞의 글 `before`에 있으면, 읽은 대로 기억한다.
    pub fn find(&mut self, before: &str) {
        if let Some(now) = ending(before, &self.now).filter(|now| *now != self.now) {
            (self.now, self.end) = (now.to_owned(), None);
        }
    }

    /// 다시 받아쓴 글.
    pub fn now(&self) -> &str {
        &self.now
    }

    /// 커서 앞의 글 `before`가 다시 받아쓴 글 그대로인지 여부. `before`는 [`Self::reach`]만큼 읽는다.
    pub fn fits(&self, before: &str) -> bool {
        let Some(rest) = before.strip_suffix(self.now.as_str()) else { return false };
        follows(rest, &self.before)
    }

    pub fn swap(&self) -> Swap {
        Swap {
            place: Place::Behind,
            from: self.now.clone(),
            to: self.was.clone(),
            end: self.end,
            before: Some(self.before.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_heard_again_comes_back_only_to_its_place() {
        let swap = Swap {
            place: Place::Behind,
            from: "see you tomorrow".to_owned(),
            to: "내일 봐요".to_owned(),
            end: None,
            before: None,
        };
        assert_eq!(Undo::of(swap.clone(), "네. see you"), None);
        let (undo, put) = Undo::of(swap, "네. see you tomorrow").unwrap();
        assert_eq!((put.before.as_deref(), undo.now()), (Some("네. "), "내일 봐요"));
        assert!(undo.fits("네. 내일 봐요"));
        assert!(!undo.fits("네. 내일 봐요!") && !undo.fits("아니. 네. 내일 봐요"));
        let back = undo.lands("내일 봐요".to_owned(), 8).swap();
        assert_eq!((back.from.as_str(), back.to.as_str(), back.end), ("내일 봐요", "see you tomorrow", Some(8)));
    }
}
