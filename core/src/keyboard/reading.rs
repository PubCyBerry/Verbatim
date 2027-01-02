//! 메인 스레드가 아닌 곳에서 읽은 입력란.
//!
//! 읽으면 앱이 답할 때까지 기다린다. 앱이 멈춰 있으면 2초까지 걸리고, 그동안 자판도 멈춘다. 그래서 말한 글을 쓰기 전에는 다른 스레드에서 읽고, 그동안 온
//! 말은 답이 올 때까지 줄 세운다. 답이 늦으면 읽지 못한 것으로 보고 이어 간다.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};

use super::{patch::head, swap::Seen};

/// 입력란을 한 번 읽은 답.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub seen: Option<Seen>,
    /// 커서 앞의 글. `seen`이 커서 앞의 글을 모두 담고 있으면 읽지 않는다.
    pub before: Option<String>,
    /// `before`를 읽은 길이(UTF-16).
    pub length: usize,
    /// 답이 오기까지 걸린 시간(ms).
    pub took: u64,
}

impl Answer {
    /// 커서 앞의 글을 `units`까지 읽은 답. 그만큼 읽지 않았으면 `None`이다. 안의 `None`은 앱이 알려 주지 않은 것이다.
    pub fn before(&self, units: usize) -> Option<Option<String>> {
        let whole = self.seen.as_ref().filter(|seen| seen.at(0) == 0).map(head);
        let text = match (&self.before, whole) {
            (Some(text), _) if units <= self.length || count(text) < self.length => text.clone(),
            (_, Some(text)) => text,
            (None, None) if self.seen.is_none() => return Some(None),
            _ => return None,
        };
        let mut left = units;
        let fits = |(_, c): &(usize, char)| left.checked_sub(c.len_utf16()).map(|rest| left = rest).is_some();
        let from = text.char_indices().rev().take_while(fits).last().map_or(text.len(), |(at, _)| at);
        Some(Some(text[from..].to_owned()))
    }
}

fn count(text: &str) -> usize {
    text.encode_utf16().count()
}

/// 답을 기다리는 가장 긴 시간(ms). 시스템은 답하지 않는 앱을 2초까지 기다린다. 이보다 오래 오지 않으면 잃어버린 것으로 보고 다시 묻는다.
const LOST: u64 = 5000;

/// 읽어 달라고 한 것.
#[derive(Clone, Copy, Debug)]
struct Asked {
    number: u64,
    /// 그때까지 입력란에 한 일의 수.
    writes: u64,
    at: u64,
}

/// 읽는 차례를 맞춘다. `E`는 답을 기다리며 줄 세우는 일이다.
#[derive(Debug)]
pub struct Reader<E> {
    /// 입력란에 한 일의 수. 읽은 뒤에 늘었으면 그 답은 지금의 글이 아니다.
    writes: Cell<u64>,
    number: u64,
    asked: Option<Asked>,
    answer: Option<(u64, Answer)>,
    /// 메인 스레드에서 일 하나를 하는 동안 읽은 것. 그 일이 끝나면 버린다.
    near: RefCell<Option<(u64, Answer)>>,
    holds: Cell<bool>,
    /// 앱이 제때 답하지 않아, 답이 오거나 이때가 될 때까지 메인 스레드에서 읽지 않는다.
    late_until: Cell<u64>,
    waiting: VecDeque<E>,
}

impl<E> Default for Reader<E> {
    fn default() -> Self {
        Self {
            writes: Cell::default(),
            number: 0,
            asked: None,
            answer: None,
            near: RefCell::default(),
            holds: Cell::default(),
            late_until: Cell::default(),
            waiting: VecDeque::new(),
        }
    }
}

impl<E> Reader<E> {
    /// 입력란에 글을 넣거나 커서를 옮겼다. 그 전에 읽은 답은 쓰지 않는다.
    pub fn wrote(&self) {
        self.writes.set(self.writes.get() + 1);
    }

    /// 지금의 입력란을 읽은 답. 없으면 `None`이다.
    pub fn answer(&self) -> Option<&Answer> {
        self.answer.as_ref().filter(|(writes, _)| *writes == self.writes.get()).map(|(_, answer)| answer)
    }

    /// 메인 스레드에서 일 하나를 시작하거나(`true`) 마쳤다(`false`). 그 일을 하는 동안에는 쓰지 않았으면 다시 읽지 않는다. 읽을 때마다
    /// 앱이 답하기를 기다리기 때문이다.
    pub fn hold(&self, holds: bool) {
        self.holds.set(holds);
        self.near.take();
    }

    /// 메인 스레드에서 일 하나를 하는 중인지 여부.
    pub fn holds(&self) -> bool {
        self.holds.get()
    }

    /// 그 일을 하며 읽었다.
    pub fn keep(&self, answer: Answer) {
        if self.holds.get() {
            self.near.replace(Some((self.writes.get(), answer)));
        }
    }

    /// 일 하나를 하는 동안 메인 스레드에서 읽은 것. 그 뒤로 썼으면 `None`이다.
    pub fn near(&self) -> Option<Answer> {
        self.near.borrow().as_ref().filter(|(writes, _)| *writes == self.writes.get()).map(|(_, answer)| answer.clone())
    }

    /// 답을 기다리던 일을 마쳤다. 그 뒤에 앱이 늦게 반영하거나 사용자가 글을 바꿀 수 있어, 다음에는 다시 읽는다.
    pub fn done(&mut self) {
        self.answer = None;
    }

    /// 쓰기 전에 읽어 달라고 해야 하는지 여부.
    pub fn must_ask(&self, now: u64) -> bool {
        self.answer().is_none() && (!self.is_late(now) || self.is_stranded(now))
    }

    /// 늦은 앱으로 알지만 물어 둔 것이 없는지 여부. 바로 물으면 앱이 답하는 대로 다시 읽을 수 있다.
    pub fn is_stranded(&self, now: u64) -> bool {
        self.is_late(now) && !self.is_asking(now)
    }

    /// 늦은 앱인지 여부. 답이 오지 않아도 때가 되면 저절로 풀린다.
    pub fn is_late(&self, now: u64) -> bool {
        now < self.late_until.get()
    }

    /// 메인 스레드에서 읽었더니 답이 늦었다.
    pub fn stall(&self, now: u64) {
        self.late_until.set(now + LOST);
    }

    pub fn is_asking(&self, now: u64) -> bool {
        self.asked.is_some_and(|asked| now < asked.at + LOST)
    }

    /// 읽어 달라고 한다. 이미 답을 기다리고 있으면 `None`이고, 아니면 이번 것의 번호다.
    pub fn ask(&mut self, now: u64) -> Option<u64> {
        if self.is_asking(now) {
            return None;
        }
        self.number += 1;
        self.asked = Some(Asked { number: self.number, writes: self.writes.get(), at: now });
        Some(self.number)
    }

    /// `number`번의 답이 왔다. 기다리던 것이면 `true`다.
    pub fn answered(&mut self, number: u64, answer: Answer) -> bool {
        let Some(asked) = self.asked.take_if(|asked| asked.number == number) else { return false };
        self.late_until.set(0);
        self.answer = Some((asked.writes, answer));
        true
    }

    /// `number`번의 답이 너무 늦는다. 아직 기다리고 있으면 읽지 못한 것으로 보고 `true`를 돌려준다.
    pub fn expire(&self, number: u64, now: u64) -> bool {
        let waits = self.asked.is_some_and(|asked| asked.number == number);
        if waits {
            self.late_until.set(now + LOST);
        }
        waits
    }

    pub fn queue(&mut self, event: E) {
        self.waiting.push_back(event);
    }

    /// 줄의 맨 앞에 되돌려 놓는다.
    pub fn put_back(&mut self, event: E) {
        self.waiting.push_front(event);
    }

    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub fn take(&mut self) -> Option<E> {
        self.waiting.pop_front()
    }

    /// 다른 입력란이 열렸다. 줄 세운 것을 돌려준다.
    pub fn open(&mut self) -> VecDeque<E> {
        (self.asked, self.answer) = (None, None);
        self.late_until.set(0);
        std::mem::take(&mut self.waiting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(text: &str) -> Answer {
        let end = count(text) as i32;
        Answer { seen: Seen::new(text, 0, end, end), ..Answer::default() }
    }

    #[test]
    fn an_answer_is_used_once_and_only_until_something_is_written() {
        let mut reader = Reader::<i32>::default();
        let number = reader.ask(0).unwrap();
        assert!(reader.must_ask(0) && reader.ask(0).is_none());
        assert!(reader.answered(number, seen("하나")));
        assert!(!reader.must_ask(0) && reader.answer().is_some());
        reader.done();
        assert!(reader.must_ask(0) && reader.answer().is_none());
        let number = reader.ask(0).unwrap();
        assert!(reader.answered(number, seen("하나")) && !reader.must_ask(0));
        reader.wrote();
        assert!(reader.must_ask(0));
        // 읽는 사이에 글을 넣었으면 그 답은 넣기 전의 것이다.
        let number = reader.ask(0).unwrap();
        reader.wrote();
        assert!(reader.answered(number, seen("하나")) && reader.must_ask(0));
    }

    #[test]
    fn what_was_read_is_used_again_only_in_the_same_work() {
        let reader = Reader::<i32>::default();
        reader.keep(seen("하나"));
        assert!(reader.near().is_none());
        reader.hold(true);
        reader.keep(seen("하나"));
        assert!(reader.near().is_some());
        reader.wrote();
        assert!(reader.near().is_none());
        reader.keep(seen("둘"));
        reader.hold(false);
        assert!(reader.near().is_none());
    }

    #[test]
    fn a_late_app_is_not_asked_again_until_it_answers() {
        let mut reader = Reader::<i32>::default();
        let number = reader.ask(0).unwrap();
        reader.queue(1);
        assert!(reader.expire(number, 0) && !reader.must_ask(0) && reader.is_late(0));
        assert_eq!(reader.take(), Some(1));
        assert!(reader.ask(0).is_none());
        assert!(reader.answered(number, Answer { took: 1800, ..Answer::default() }));
        assert!(!reader.is_late(0) && !reader.expire(number, 0));
        // 칸이 바뀌면 앞의 칸에 물은 답은 쓰지 않는다.
        let number = reader.ask(0).unwrap();
        reader.queue(2);
        assert_eq!(reader.open(), [2]);
        assert!(!reader.answered(number, seen("하나")) && reader.answer().is_none());
    }

    /// 메인 스레드에서 읽다가 늦었을 때는 물어 둔 것이 없다.
    #[test]
    fn a_late_read_is_asked_again() {
        let mut reader = Reader::<i32>::default();
        reader.stall(0);
        assert!(reader.is_late(0) && reader.is_stranded(0) && reader.must_ask(0));
        let number = reader.ask(0).unwrap();
        assert!(reader.is_late(0) && !reader.is_stranded(0) && !reader.must_ask(0));
        assert!(reader.answered(number, seen("하나")) && !reader.is_late(0));
    }

    /// 답을 잃어버려도 늦은 앱으로 남지 않고, 다시 물을 수 있다.
    #[test]
    fn nothing_stays_late_forever() {
        let mut reader = Reader::<i32>::default();
        let first = reader.ask(0).unwrap();
        assert!(reader.expire(first, 300) && reader.is_late(4000) && !reader.must_ask(4000));
        assert!(!reader.is_late(300 + LOST) && reader.must_ask(300 + LOST));
        let second = reader.ask(300 + LOST).unwrap();
        // 잃어버린 줄 알았던 앞의 답은 쓰지 않는다.
        assert!(!reader.answered(first, seen("하나")) && reader.answered(second, seen("둘")));
        reader.done();
        reader.stall(9000);
        assert!(reader.is_late(9000) && !reader.is_late(9000 + LOST));
    }

    #[test]
    fn the_text_before_the_cursor_is_cut_to_what_was_asked() {
        let whole = seen("가나😀다");
        assert_eq!(whole.before(1), Some(Some("다".to_owned())));
        assert_eq!(whole.before(2), Some(Some("다".to_owned())));
        assert_eq!(whole.before(3), Some(Some("😀다".to_owned())));
        assert_eq!(whole.before(90), Some(Some("가나😀다".to_owned())));
        // 커서 둘레의 글만 알려 주는 앱이면 따로 읽은 것을 쓴다.
        let part =
            Answer { seen: Seen::new("나다", 5, 2, 2), before: Some("가나다".to_owned()), length: 3, took: 0 };
        assert_eq!(part.before(2), Some(Some("나다".to_owned())));
        assert_eq!(part.before(9), None);
        // 글을 알려 주지 않는 앱이다.
        assert_eq!(Answer::default().before(5), Some(None));
    }
}
