//! 주소창이 스스로 채운 글을 사용자가 고른 글과 구별한다.
//!
//! 주소창은 적은 글의 뒤에 이어질 주소를 채우고 골라 두어, 이어서 치면 지워지게 한다. 말로 고칠 때 그것을 고른 글로 보면 엉뚱한 글을
//! 고치므로 지우고 고친다. 지운 글은 되돌릴 수 없으니, 앱이 채운 것이 확실할 때만 그렇게 본다.

use crate::keys::Cursor;

/// 글을 넣은 뒤 이 시간 안에 온 선택만 앱이 만든 것으로 본다(ms).
const SOON: u64 = 1000;

/// 마지막으로 넣은 글의 뒤를 앱이 채웠는지 여부.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completion {
    /// 글을 넣을 때 그 뒤에 글이 없음을 읽어서 확인했는지 여부. 뒤에 글이 있었으면 사용자의 글이다.
    open: bool,
    /// 마지막으로 글을 넣은 시각.
    wrote: Option<u64>,
    /// 글을 넣은 직후에 앱이 고른 범위.
    filled: Option<(i32, i32)>,
}

impl Completion {
    /// 글을 넣을 자리에 왔다. `after`는 그 뒤의 글이고, 읽지 못했으면 `None`이다.
    pub fn at(after: Option<&str>) -> Self {
        Self { open: after.is_some_and(str::is_empty), ..Self::default() }
    }

    /// 글을 넣는다. 앱이 바로 알릴 수 있으므로 넣기 전에 부른다.
    pub fn write(&mut self, now: u64) {
        (self.wrote, self.filled) = (Some(now), None);
    }

    /// 글을 넣은 직후인지 여부. 이때 글이 바뀌면 사용자가 아니라 앱이 바꾼 것으로 본다.
    pub fn is_fresh(&self, now: u64) -> bool {
        self.wrote.is_some_and(|wrote| now.saturating_sub(wrote) <= 2 * SOON)
    }

    /// 시스템이 커서나 선택한 범위를 알렸다.
    pub fn select(&mut self, cursor: Cursor, now: u64) {
        let range = (cursor.start.min(cursor.end), cursor.start.max(cursor.end));
        if range.0 < 0 || range.0 == range.1 {
            self.filled = None;
        } else if self.filled != Some(range) {
            let soon = self.wrote.is_some_and(|wrote| now.saturating_sub(wrote) <= SOON);
            self.filled = (self.open && soon).then_some(range);
        }
    }

    /// 고른 글이 이 키보드로 넣은 `own`의 뒤를 앱이 채운 것인지 여부. `before`와 `after`는 고른 글의 앞과 뒤이고, 읽지 못했으면
    /// `None`이다.
    pub fn is_filled(&self, own: &str, before: Option<&str>, after: Option<&str>) -> bool {
        self.filled.is_some()
            && !own.is_empty()
            && before.is_some_and(|before| before.ends_with(own))
            && after.is_some_and(str::is_empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cursor(start: i32, end: i32) -> Cursor {
        Cursor { start, end, composed: -1 }
    }

    /// 뒤에 `after`가 있는 자리에 "naver"를 넣고 0.1초 뒤에 그 뒤를 고른다.
    fn filled(after: Option<&str>) -> Completion {
        let mut completion = Completion::at(after);
        completion.write(1000);
        completion.select(cursor(5, 5), 1010);
        completion.select(cursor(5, 9), 1100);
        completion
    }

    #[test]
    fn what_the_address_bar_adds_is_not_chosen_by_the_user() {
        let completion = filled(Some(""));
        assert!(completion.is_filled("naver", Some("naver"), Some("")));
        // 고른 글이 넣은 글의 바로 뒤가 아니거나, 뒤에 글이 더 있거나, 읽지 못했다.
        assert!(!completion.is_filled("naver", Some("naver "), Some("")));
        assert!(!completion.is_filled("naver", Some("naver"), Some("/")));
        assert!(!completion.is_filled("naver", None, Some("")) && !completion.is_filled("naver", Some("naver"), None));
        assert!(!completion.is_filled("", Some("naver"), Some("")));
        // 같은 범위를 늦게 다시 알려도 그대로다.
        let mut again = completion.clone();
        again.select(cursor(5, 9), 9000);
        assert_eq!(again, completion);
    }

    #[test]
    fn text_that_was_already_there_is_never_removed() {
        // "맛집" 앞에 "강남역 "을 받아쓰고 "맛집"을 골랐다. 뒤를 읽지 못했을 때도 모른다.
        for after in [Some("맛집"), Some(" "), None] {
            assert!(!filled(after).is_filled("naver", Some("naver"), Some("")), "{after:?}");
        }
        assert!(!Completion::default().is_filled("naver", Some("naver"), Some("")));
    }

    #[test]
    fn text_chosen_later_or_after_moving_belongs_to_the_user() {
        let is_filled = |completion: &Completion| completion.is_filled("naver", Some("naver"), Some(""));
        // 넣은 지 한참 지나 골랐다.
        let mut late = Completion::at(Some(""));
        late.write(1000);
        late.select(cursor(5, 9), 2100);
        assert!(!is_filled(&late));
        // 앱이 고른 것을 풀고 직접 다시 골랐거나, 다른 범위를 골랐다.
        let mut moved = filled(Some(""));
        moved.select(cursor(7, 7), 3000);
        moved.select(cursor(5, 9), 4000);
        assert!(!is_filled(&moved));
        let mut other = filled(Some(""));
        other.select(cursor(5, 8), 3000);
        assert!(!is_filled(&other));
        // 글을 다시 넣으면 새로 본다.
        let mut again = filled(Some(""));
        again.write(5000);
        assert!(!is_filled(&again));
        again.select(cursor(9, 5), 5100);
        assert!(is_filled(&again));
    }
}
