//! 말해서 넣은 글을 사용자가 이어서 고치는지 본다. 고친 낱말만 [`lessons`]에 넘기고 글은 메모리에만 잠시 둔다.
//!
//! 글자를 칠 때마다 입력란을 읽으면 자판이 느려지므로, 손을 멈추면 읽는다. 고치는 도중의 모습을 고친 것으로 보지 않도록 마지막으로 읽은 것만 남기고,
//! 칸을 떠나거나 다시 말하거나 시간이 지나면 넘긴다.

use crate::lessons::{self, Change};

/// 말해서 넣은 글을 기억하는 시간(ms). 고치는 동안에는 마지막으로 손댄 때부터 센다.
const KEPT: u64 = 60_000;

/// 손을 멈춘 뒤 입력란을 읽기까지의 시간(ms).
const PAUSE: u64 = 700;

#[derive(Debug, Default)]
pub struct Watching {
    /// 말해서 넣은 글.
    said: String,
    /// `said`를 넣은 때나 마지막으로 손댄 때.
    since: u64,
    /// 손으로 고치기 시작했는지 여부.
    touched: bool,
    /// 입력란을 읽을 때.
    look: Option<u64>,
    /// 마지막으로 읽었을 때 달라진 낱말.
    changes: Vec<Change>,
    /// 시간이 지나 잊은 글. 입력란에 그대로 있어도 다시 기억하지 않는다.
    old: String,
}

impl Watching {
    /// 이번에 말해서 넣은 글이 `typed`다. 일을 하나 마칠 때마다 부른다. 앞의 글에서 고친 것이 있으면 돌려준다.
    ///
    /// 커서를 옮기면 [`Typing::typed`](super::Typing::typed)가 비지만 그 글은 입력란에 있으므로 잊지 않는다.
    pub fn follow(&mut self, typed: &str, now: u64) -> Vec<Change> {
        if !self.said.is_empty() && now.saturating_sub(self.since) >= KEPT {
            let old = std::mem::take(&mut self.said);
            let found = self.end();
            self.old = old;
            return found;
        }
        // 끝에서부터 지우면 앞부분만 남는다.
        let known = self.said == typed || self.touched && self.said.starts_with(typed) || self.old.starts_with(typed);
        if typed.is_empty() || known {
            return Vec::new();
        }
        let found = self.end();
        (self.said, self.since) = (typed.to_owned(), now);
        found
    }

    /// 손으로 글을 치거나 지운다.
    pub fn touch(&mut self, now: u64) {
        if !self.said.is_empty() {
            (self.touched, self.since, self.look) = (true, now, Some(now + PAUSE));
        }
    }

    /// 입력란을 읽어야 하는 때.
    pub fn next(&self) -> Option<u64> {
        self.look
    }

    /// 입력란의 글을 읽었다. 읽지 못했으면 `None`이다. 보낸 뒤라 비어 있으면 앞서 읽은 것을 남긴다.
    pub fn read(&mut self, seen: Option<&str>) {
        self.look = None;
        if let Some(seen) = seen.filter(|seen| !seen.trim().is_empty()) {
            self.changes = lessons::changes(&self.said, seen);
        }
    }

    /// 칸을 떠나거나 다시 말하기 시작한다. 고친 낱말을 돌려주고 글을 잊는다.
    pub fn end(&mut self) -> Vec<Change> {
        std::mem::take(self).changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = "오늘 가운누리 회의";

    fn words(changes: Vec<Change>) -> Vec<(String, String)> {
        changes.into_iter().map(|change| (change.wrong, change.right)).collect()
    }

    fn right() -> Vec<(String, String)> {
        vec![("가운누리".to_owned(), "가온누리".to_owned())]
    }

    #[test]
    fn only_the_last_look_counts() {
        let mut watching = Watching::default();
        assert_eq!(watching.follow(SAID, 0), []);
        assert_eq!(watching.next(), None);
        watching.touch(1000);
        assert_eq!(watching.next(), Some(1700));
        // 고치다가 멈췄다.
        watching.read(Some("오늘 가운 회의"));
        watching.touch(3000);
        watching.read(Some("오늘 가온누리 회의"));
        // 보낸 뒤라 칸이 비었다.
        watching.touch(4000);
        watching.read(Some(""));
        assert_eq!(words(watching.end()), right());
        assert_eq!(watching.end(), []);
    }

    #[test]
    fn the_words_are_remembered_while_the_cursor_moves_and_letters_are_deleted() {
        let mut watching = Watching::default();
        watching.follow(SAID, 0);
        watching.follow("", 500);
        watching.touch(1000);
        watching.follow("오늘 가운", 1100);
        watching.read(Some("오늘 가온누리 회의"));
        // 이어서 말하면 앞의 것을 넘긴다.
        assert_eq!(words(watching.follow("다음 말", 2000)), right());
        watching.touch(3000);
        watching.read(Some("오늘 가온누리 회의 다음 말"));
        assert_eq!(watching.end(), []);
    }

    #[test]
    fn old_words_are_forgotten() {
        let mut watching = Watching::default();
        watching.follow(SAID, 0);
        watching.follow(SAID, KEPT);
        watching.touch(KEPT + 1);
        assert_eq!(watching.next(), None);
        // 고치고 나서 시간이 지나면 넘긴다. 남아 있는 글을 다시 기억하지 않는다.
        let mut watching = Watching::default();
        watching.follow(SAID, 0);
        watching.touch(50_000);
        watching.read(Some("오늘 가온누리 회의"));
        assert_eq!(watching.follow("오늘 가운", 100_000), []);
        assert_eq!(words(watching.follow("오늘 가운", 50_000 + KEPT)), right());
    }
}
