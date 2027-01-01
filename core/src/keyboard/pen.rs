//! 말한 글을 입력란에 쓴다. 밑줄 친 글이 그대로 있는지 읽어서 확인하고, 아니면 쓰지 않는다.
//!
//! 앱은 글을 보내거나, 커서를 옮기거나, 글은 두고 밑줄만 없앨 수 있고, 그 알림은 늦게 온다. 그대로 있다고 믿고 쓰면 보낸 글이 빈 칸에
//! 다시 적히거나 같은 글이 두 번 적힌다.

use super::{
    BEFORE, Edit, Typing,
    swap::{Swap, ending},
    tidying::{Answer, Ear, Step, Tidying},
};
use crate::state::Segment;

/// 다듬은 글을 넣으려는데 입력란을 읽지 못하면 다시 해 보는 간격과, 그만두기까지의 시간(ms). 앱이 입력란을 다시 여는 사이일 수 있다.
const RETRY: u64 = 250;
const PATIENCE: u64 = 1500;
/// 확정한 글의 끝에 커서를 두지 못했을 때, 앱이 답하기를 기다리는 시간(ms).
const LATEST: u64 = 60_000;

/// 쓴 뒤의 모습을 적어 둘 때, 밑줄 친 글의 앞에서 더 읽는 길이.
const AROUND: usize = 8;

/// 쓴 글이 이만큼 그대로 보였으면, 앱이 글을 고쳐 보여 주지 않는 칸으로 보고 쓴 직후에는 더 읽지 않는다.
const FAITHFUL: u8 = 2;

/// 읽는 데 이보다 오래 걸리면(ms) 앱이 멈춘 것으로 본다. Android는 답하지 않는 앱을 2초까지 기다린다.
pub const SLOW: u64 = 300;

/// 멈춘 앱의 입력란을 읽지 않고 쉬는 시간(ms). 다시 읽어도 늦으면 두 배씩 늘린다.
const LEAST_REST: u64 = 2_000;
const LONGEST_REST: u64 = 30_000;

/// 입력란. 길이는 UTF-16 단위다.
pub trait Line {
    type Error;

    /// 지금 시각(ms).
    fn now(&self) -> u64;

    /// 커서 앞의 글을 `units`까지 읽는다. 읽을 수 없으면 `None`.
    fn before(&mut self, units: usize) -> Result<Option<String>, Self::Error>;
    /// 밑줄 친 글을 없애고 `text`를 넣는다. 밑줄 친 글이 없으면 커서에 더한다.
    fn commit(&mut self, text: &str) -> Result<(), Self::Error>;
    /// 밑줄 친 글을 `text`로 바꾼다. 밑줄 친 글이 없으면 커서에 더한다.
    fn compose(&mut self, text: &str) -> Result<(), Self::Error>;
    /// 글은 두고 밑줄만 없앤다.
    fn finish(&mut self) -> Result<(), Self::Error>;
    /// 다시 열린 입력란의 밑줄을 푼다. 묶지 않고 바로 보낸다. 웹의 입력란은 다시 열 일을 미뤄 두었다가 묶은 일이 끝나면 다시 열므로, 묶어 보내면
    /// 바로 뒤에 보낸 글자가 옛 연결로 가서 없어진다.
    fn loosen(&mut self) -> Result<(), Self::Error> {
        self.finish()
    }
    /// 커서 앞의 글을 지운다. 밑줄 친 글이 있으면 그 앞을 지운다.
    fn delete(&mut self, units: usize) -> Result<(), Self::Error>;
    /// 방금 확정한 `text`의 끝보다 커서가 앞에 있으면 그 끝으로 옮긴다. [`reach_end`](super::swap::reach_end)를 부른다.
    fn reach_end(&mut self, text: &str) -> Result<bool, Self::Error>;
    /// 줄바꿈을 더 세는 편집기에서는 방금 넣은 `text`의 마지막 줄에만 밑줄을 둔다.
    /// [`underline_last_line`](super::swap::underline_last_line)을 부른다.
    fn underline_last_line(&mut self, text: &str) -> Result<bool, Self::Error>;
    /// 커서 바로 앞의 글이 `text`면 그 글을 고른다. `before`는 방금 읽은 커서 앞의 글이다. [`pick_behind`](super::swap::pick_behind)를 부른다.
    fn pick_behind(&mut self, before: &str, text: &str) -> Result<Option<bool>, Self::Error>;
    /// 커서 바로 앞의 글이 `text`면 그 글에만 밑줄을 치고 `true`를 돌려준다. [`underline_behind`](super::swap::underline_behind)를 부른다.
    fn underline_behind(&mut self, text: &str) -> Result<bool, Self::Error>;
}

/// 밑줄 친 글이 입력란에 그대로 있는지 여부.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Held,
    /// 앱이 글을 바꿨거나 커서가 옮겨졌다. 말한 글은 보이는 대로 두었고, 다음 글은 커서의 앞뒤를 다시 읽고 넣어야 한다.
    Moved,
    Unread,
}

/// 입력란에 글을 넣은 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// 확정된 글을 넣었다.
    Committed,
    /// 넣을 것이 없었거나, 아직 바뀔 수 있는 글만 넣었다.
    Kept,
    /// 바꿀 글이 거기에 없어 넣지 않았다. 다음 글은 커서의 앞뒤를 다시 읽고 넣어야 한다.
    Lost,
}

/// 다듬는 일을 한 번 맞춘 결과.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tidied {
    /// 언어 모델에 시킬 일. [`Step::Write`]는 없다.
    pub steps: Vec<Step>,
    /// 다듬은 글을 넣었는지 여부.
    pub replaced: bool,
    /// 글을 확정했는지 여부.
    pub settled: bool,
    /// 바꿀 글이 거기에 없어 넣지 않았는지 여부. 다음 글은 커서의 앞뒤를 다시 읽고 넣어야 한다.
    pub moved: bool,
}

#[derive(Debug, Default)]
pub struct Pen {
    /// 시스템이 마지막으로 알린 커서에 밑줄 친 글이 없었는지 여부.
    bare: bool,
    /// 이 입력란이 밑줄 친 글의 자리를 알려 주는지 여부. 알려 주지 않으면 밑줄이 없어졌는지 알 수 없다.
    marks: bool,
    /// 밑줄 친 글을 쓴 직후에 읽은, 커서 앞의 글과 그 길이. 대문자로 바꾸는 칸처럼 앱이 넣은 글을 고쳐 보여 줄 수 있다.
    seen: Option<(usize, String)>,
    /// 밑줄이 없어졌지만 읽지 못해 지우지 않은, `Typing`이 밑줄 친 글로 아는 글의 앞부분.
    plain: String,
    /// 줄바꿈이 든, 밑줄 친 글. 확정할 때 커서가 그 끝에 있는지 본다. 줄바꿈이 없으면 비어 있다.
    lined: String,
    /// `Typing`이 밑줄 친 글로 아는 글에서, 이미 적혀 있어 밑줄을 뺀 앞의 줄들. 마지막 줄바꿈까지다.
    above: String,
    /// 확정했지만 앱이 답하지 않아 커서가 그 끝에 있는지 보지 못한 글과, 다시 볼 시각과, 그만둘 시각.
    short: Option<(String, u64, u64)>,
    /// 쓴 글이 그대로 보인 횟수.
    faithful: u8,
    /// [`Self::grip`]이 읽은 커서 앞의 글. 바로 뒤에 쓰는 동안에는 다시 읽지 않아도 된다.
    held: Option<String>,
    /// 답이 늦은 앱을 읽지 않고 쉬는 시간과, 쉬기를 끝내는 시각.
    rest: u64,
    rests_until: u64,
    /// 마지막으로 읽으려 할 때 쉬는 중이라 읽지 않았는지 여부.
    skipped: bool,
    /// 받았지만 아직 넣지 못한 답.
    answer: Option<(u64, Answer)>,
    /// 다듬은 글을 넣으려다 입력란을 읽지 못한 시각과, 다시 해 볼 시각.
    unread: Option<(u64, u64)>,
    /// 두 번 적힌 글을 지우려고 입력란을 다시 읽어 볼 시각과, 그만둘 시각.
    doubled: Option<(u64, u64)>,
    /// 짐작한 앞의 글을 바로잡으려고 다시 읽어 볼 시각과, 짐작한 시각.
    guessed: Option<(u64, u64)>,
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// 커서 앞에 `text`가 있는지 보려고 읽는 길이. 줄바꿈 하나를 둘로 읽어 주는 편집기가 있다.
fn span(text: &str) -> usize {
    units(text) + text.matches('\n').count()
}

impl Pen {
    /// 입력란이 열렸다. `typing`은 이어 갈 글이다.
    pub fn open(&mut self, typing: Option<&mut Typing>) {
        if self.bare || !self.plain.is_empty() || !self.above.is_empty() {
            // 앞의 칸에서 밑줄이 없어진 것은 다시 알려 주지 않는다. 모르면 그 글을 바꾸지 않고 한 번 더 적는다.
            typing.into_iter().for_each(Typing::loosen);
        }
        (self.bare, self.marks, self.seen, self.faithful) = (false, false, None, 0);
        (self.held, self.rest, self.rests_until) = (None, 0, 0);
        self.plain.clear();
        self.lined.clear();
        self.above.clear();
        (self.short, self.doubled, self.guessed) = (None, None, None);
    }

    /// 시스템이 커서를 알렸다. `composed`는 밑줄 친 글의 끝이고, 없으면 음수다.
    ///
    /// 앞서 쓴 것의 알림이 늦게 온 것일 수 있으므로 적어 두기만 하고, 글을 쓸 때 마지막 알림으로 판단한다.
    pub fn told(&mut self, composed: i32) {
        self.marks |= composed >= 0;
        self.bare = self.marks && composed < 0;
    }

    /// 커서 앞의 글을 읽는다. 답이 늦은 앱에서는 한동안 읽지 않고 `None`을 돌려준다. 읽는 동안 키보드가 멈춰 있기 때문이다.
    fn read<L: Line>(&mut self, line: &mut L, units: usize) -> Result<Option<String>, L::Error> {
        let started = line.now();
        self.skipped = started < self.rests_until;
        if self.skipped {
            return Ok(None);
        }
        let before = line.before(units)?;
        self.time(started, line.now());
        Ok(before)
    }

    /// `started`에 읽기 시작해 `now`에 답을 받았다. 늦었으면 한동안 쉰다.
    fn time(&mut self, started: u64, now: u64) {
        self.rest = if now - started > SLOW { (self.rest * 2).clamp(LEAST_REST, LONGEST_REST) } else { 0 };
        self.rests_until = now + self.rest;
    }

    /// 커서가 밑줄 친 글 `composed`를 쓴 자리에 그대로 있는지 여부. 읽지 못하면 그렇다고 본다.
    ///
    /// 쓴 글을 다르게 보여 주거나 커서를 글의 끝에 두지 않는 앱에서는, 쓴 직후의 모습과 같으면 옮기지 않은 것이다.
    pub fn stays<L: Line>(&mut self, line: &mut L, typing: &Typing) -> Result<bool, L::Error> {
        let length = self.reach(typing);
        let Some(before) = self.read(line, length)? else { return Ok(true) };
        Ok(typing.is_here(&before, length) || self.looks_same(&before))
    }

    /// 보이는 글이 그 자리에 있는지 보려고 읽는 길이. 밑줄이 풀렸으면 그 앞의 글도 읽는다.
    fn reach(&self, typing: &Typing) -> usize {
        let seen = self.seen.as_ref().map_or(0, |(length, _)| *length);
        seen.max(span(typing.composed()) + if typing.loose { BEFORE } else { 0 })
    }

    /// 커서 앞의 글이 쓴 직후에 읽은 것과 같은지 여부.
    ///
    /// 그때보다 길게 읽었을 수 있으므로 그때 읽은 길이만큼만 견준다. 쓴 직후에는 앱이 넣은 글을 아직 반영하지 않아 빈 글이나 일부만 읽혔을 수
    /// 있어, 그 글로 끝나는 것만으로는 같은 자리가 아니다.
    fn looks_same(&self, before: &str) -> bool {
        self.seen.as_ref().is_some_and(|(length, seen)| {
            let mut left = *length;
            let taken = before.chars().rev().take_while(|c| {
                let fits = left.checked_sub(c.len_utf16());
                left = fits.unwrap_or(0);
                fits.is_some()
            });
            let tail: usize = taken.map(char::len_utf8).sum();
            before[before.len() - tail..] == **seen
        })
    }

    /// 줄바꿈이 든 글 `text`를 확정했으면 커서를 그 끝에 둔다.
    fn reach_end<L: Line>(&mut self, line: &mut L, text: &str) -> Result<(), L::Error> {
        let now = line.now();
        self.short = text.contains('\n').then(|| (text.to_owned(), now, now + LATEST));
        self.catch_up(line, false)
    }

    /// 확정한 글의 끝에 커서를 두지 못해 다시 해 봐야 하는지 여부.
    pub fn is_short(&self) -> bool {
        self.short.is_some()
    }

    /// 확정한 글의 끝에 커서를 두지 못했으면 다시 둔다. 일을 하나 마칠 때마다 부른다.
    ///
    /// `last`는 바로 뒤에 글을 넣는지 여부다. 지금 두지 못하면 그 글이 마지막 글자의 앞에 들어가므로, 쉬는 중이어도 한 번 읽고 끝낸다.
    pub fn catch_up<L: Line>(&mut self, line: &mut L, last: bool) -> Result<(), L::Error> {
        let started = line.now();
        let ready = |(_, again, _): &mut (String, u64, u64)| last || started >= *again && started >= self.rests_until;
        let Some((text, _, until)) = self.short.take_if(ready) else { return Ok(()) };
        let answered = line.reach_end(&text)?;
        let now = line.now();
        self.time(started, now);
        if !answered && !last && now < until {
            self.short = Some((text, now + RETRY, until));
        }
        Ok(())
    }

    /// 앱이 답하지 않아 말한 글의 앞에 있는 글을 짐작했으면, 앱이 다시 답할 때 바로잡는다. 일을 하나 마칠 때마다 부른다.
    pub fn learn<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<(), L::Error> {
        if !typing.is_guessing() {
            self.guessed = None;
            return Ok(());
        }
        let now = line.now();
        let (again, since) = *self.guessed.get_or_insert((now, now));
        if now < again.max(self.rests_until) {
            return Ok(());
        }
        let shown = format!("{}{}", typing.typed(), typing.composed());
        match self.read(line, span(&shown) + BEFORE)? {
            Some(before) => typing.learn(&before),
            None if now >= since + LATEST => typing.guess(),
            None => {}
        }
        // 늘 답하지 않는 칸에서 거듭 읽지 않게 점점 뜸하게 본다.
        self.guessed = typing.is_guessing().then(|| (now + (now - since).max(RETRY), since));
        Ok(())
    }

    /// 커서가 말한 글의 뒤에 있지 않아 바로잡을 수 없다. 바로잡을 수 있게 되면 [`Self::learn`]이 시각을 다시 정한다.
    pub fn stop_learning(&mut self) {
        self.guessed = None;
    }

    /// 앱이 답하지 않을 때 넣느라 두 번 적힌 글에서, 앞의 것을 지울 때가 되었으면 지우는 방법. 일을 하나 마칠 때마다 부른다.
    ///
    /// 적힌 글이 커서 앞에 정확히 그대로 있을 때만 지운다. 그사이에 고치거나 보냈거나 다른 글이 있으면 그대로 둔다.
    pub fn undouble<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<Option<Swap>, L::Error> {
        if !typing.is_doubled() {
            self.doubled = None;
            return Ok(None);
        }
        let now = line.now();
        let (again, until) = *self.doubled.get_or_insert((now, now + LATEST));
        if now < again.max(self.rests_until) {
            return Ok(None);
        }
        let length = units(typing.typed()) + units(typing.composed());
        let before = self.read(line, length * 2 + AROUND)?;
        let now = line.now();
        // 늦게 답하는 앱에서는 바꾸는 동안 키보드가 멈춘다. 쉬었다가 다시 한다.
        let swap = before.filter(|_| !self.rests(now)).and_then(|before| typing.undoubling(&before));
        if swap.is_some() {
            line.finish()?;
            typing.loosen();
            (self.seen, self.held) = (None, None);
        } else if now >= until {
            typing.leave_doubled();
        }
        self.doubled = typing.is_doubled().then_some((now + RETRY, until));
        Ok(swap)
    }

    /// 지금은 두 번 적힌 글을 지울 수 없다. 지울 수 있게 되면 [`Self::undouble`]이 시각을 다시 정한다.
    pub fn stop_undoubling(&mut self) {
        self.doubled = None;
    }

    /// 답이 늦은 앱이라 입력란을 읽지 않고 쉬는 중인지 여부.
    pub fn rests(&self, now: u64) -> bool {
        now < self.rests_until
    }

    /// 커서 앞에 `text`가 그대로 있고, 앱이 늦지 않게 답했는지 여부. 저절로 글을 바꾸기 전에 본다. 늦게 답하는 앱에서는 바꾸는 동안 키보드가
    /// 멈추고, 그 사이에 누른 글자가 바꾼 글의 뒤에 붙는다.
    pub fn stands<L: Line>(&mut self, line: &mut L, text: &str) -> Result<bool, L::Error> {
        let before = self.read(line, units(text))?;
        Ok(before.is_some_and(|before| before.ends_with(text)) && !self.rests(line.now()))
    }

    /// 밑줄 친 글이 그대로 있는지 읽는다. 그 글을 바꾸는 `Typing`의 함수를 부르기 직전에 부른다.
    pub fn grip<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<Grip, L::Error> {
        self.held = None;
        if typing.composed().is_empty() {
            return Ok(Grip::Held);
        }
        let length = self.reach(typing);
        let Some(before) = self.read(line, length)? else { return Ok(Grip::Unread) };
        if typing.is_here(&before, length) || self.looks_same(&before) {
            if self.bare || !self.plain.is_empty() {
                // 앱이 밑줄만 없앴다. 그대로 있는 것을 읽었으므로 지우고 새로 넣을 수 있다.
                typing.loosen();
            }
            self.held = Some(before);
            return Ok(Grip::Held);
        }
        self.leave(line, typing)?;
        Ok(Grip::Moved)
    }

    /// 말한 글을 보이는 대로 두고 잊는다. 밑줄을 남기면 다음에 넣는 글이 그것을 덮는다.
    pub fn leave<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<(), L::Error> {
        line.finish()?;
        typing.settle();
        self.lined.clear();
        self.above.clear();
        self.short = None;
        self.seen = None;
        self.plain.clear();
        Ok(())
    }

    /// `typing`이 시킨 일을 한다.
    ///
    /// 읽지 못했을 때는 글을 버리지 않는다. 이미 적힌 글의 뒤에 더할 수 있으면 더하고, 아니면 두 번 적히더라도 넣는다.
    pub fn write<L: Line>(&mut self, line: &mut L, typing: &mut Typing, edits: Vec<Edit>) -> Result<Written, L::Error> {
        let written = self.write_all(line, typing, edits)?;
        self.underline_hand(line, typing, written)?;
        Ok(written)
    }

    /// 조합하던 글자의 밑줄이 쓰는 동안 없어졌으면 다시 친다.
    fn underline_hand<L: Line>(&mut self, line: &mut L, typing: &Typing, written: Written) -> Result<(), L::Error> {
        if typing.is_restless() && typing.loose && typing.shows_only_hand() && written != Written::Lost {
            // 쓰는 동안 밑줄이 없어졌다. 자판이 다음 글자를 입력란에 바로 보내면 이 글자를 바꾸지 못하고 그 뒤에 붙인다.
            line.underline_behind(typing.composed())?;
        }
        Ok(())
    }

    fn write_all<L: Line>(&mut self, line: &mut L, typing: &mut Typing, edits: Vec<Edit>) -> Result<Written, L::Error> {
        if typing.is_restless()
            && let Some(written) = self.write_at_once(line, typing, &edits)?
        {
            return Ok(written);
        }
        let mut written = Written::Kept;
        let mut composes = false;
        let held = self.held.take();
        if edits.iter().any(|edit| matches!(edit, Edit::Commit(_) | Edit::Compose(_))) {
            self.catch_up(line, true)?;
        }
        // 지우지 못하고 남긴 글과, 그 뒤에 확정한 글.
        let mut left: Option<(String, String)> = None;
        for edit in edits {
            // 바로 앞에서 확정한 글의 끝에, 쉬느라 커서를 두지 않았을 수 있다. 방금 해 본 것이면 거듭 기다리지 않는다.
            if matches!(edit, Edit::Commit(_) | Edit::Compose(_))
                && self.short.as_ref().is_some_and(|(_, again, _)| line.now() >= *again)
            {
                self.catch_up(line, true)?;
            }
            if let Edit::Commit(text) | Edit::Compose(text) = &edit
                && let Some(behind) = self.leaves(text, matches!(edit, Edit::Commit(_)))
            {
                left = Some((behind, String::new()));
            }
            match edit {
                Edit::Commit(text) => {
                    left.iter_mut().for_each(|(_, committed)| committed.push_str(&text));
                    self.put(line, &text, false)?;
                    self.lined.clear();
                    self.reach_end(line, &text)?;
                    (written, self.bare) = (Written::Committed, false);
                }
                Edit::Compose(text) => {
                    self.put(line, &text, true)?;
                    self.lined = if text.contains('\n') { text } else { String::new() };
                    self.short = None;
                    (composes, self.bare) = (true, false);
                }
                Edit::Settle => {
                    line.finish()?;
                    self.above.clear();
                    let text = std::mem::take(&mut self.lined);
                    self.reach_end(line, &text)?;
                    self.plain.clear();
                }
                Edit::Remove(text) => {
                    self.take_out(line, &text)?;
                }
                Edit::Retake(text) => {
                    self.plain.clear();
                    self.above.clear();
                    // 줄바꿈을 둘로 읽어 주는 편집기에서는 글의 길이만큼 읽은 것으로 지울 길이를 알 수 없다.
                    let read = match held.as_ref().filter(|before| !text.contains('\n') && before.ends_with(&text)) {
                        Some(before) => Some(before.clone()),
                        // 줄바꿈이 든 글은 커서가 그 끝에 없을 수 있다. 밑줄을 없애야 옮길 수 있다.
                        None if text.contains('\n') => {
                            line.finish()?;
                            self.lined.clear();
                            self.reach_end(line, &text)?;
                            self.read(line, units(&text) * 2)?
                        }
                        None => self.read(line, units(&text))?,
                    };
                    line.finish()?;
                    match read.as_deref().map(|before| ending(before, &text)) {
                        Some(Some(there)) => line.delete(units(there))?,
                        Some(None) => {
                            typing.lose();
                            self.seen = None;
                            return Ok(Written::Lost);
                        }
                        None => self.plain = text,
                    }
                }
            }
        }
        if let Some((behind, committed)) = left {
            typing.left_behind(&behind, &committed);
        }
        if typing.composed().is_empty() {
            self.seen = None;
            if !self.plain.is_empty() {
                typing.stays_shown(&self.plain);
            }
            self.plain.clear();
        } else if composes {
            self.look(line, typing.composed())?;
        }
        Ok(written)
    }

    /// 받아쓰는 동안 입력란을 다시 연 앱에서, 여러 번 바꿀 일을 한 번에 바꾼다. 글이 바뀔 때마다 다시 여는 앱이면 처음 바꾼 뒤에 보낸 것은
    /// 버려지므로, 지우고 나서 넣으면 말한 글이 없어진다. 보통의 앱도 한 번 다시 열 수 있지만, 다시 여는 때가 들쭉날쭉한 앱과 구별하려다 말을
    /// 잃느니 똑같이 다룬다.
    ///
    /// 바꿀 글이 커서 앞에 그대로 있지 않거나 한 번만 바꾸면 되는 일이면, 아무것도 하지 않고 `None`을 돌려준다.
    fn write_at_once<L: Line>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        edits: &[Edit],
    ) -> Result<Option<Written>, L::Error> {
        let (mut old, mut new, mut composed) = (String::new(), String::new(), "");
        let (mut commits, mut removes, mut composes) = (false, false, false);
        // 밑줄만 없애는 것은 글을 바꾸지 않는다.
        let settles = edits.first() == Some(&Edit::Settle);
        let edits = &edits[usize::from(settles)..];
        for edit in edits {
            match edit {
                Edit::Retake(text) if old.is_empty() && new.is_empty() => old.clone_from(text),
                // 밑줄 친 글을 비운 뒤면 확정한 글은 아직 커서 바로 앞에 있지 않다.
                Edit::Remove(text) if new.is_empty() && !composes => {
                    old.insert_str(0, text);
                    removes = true;
                }
                Edit::Commit(text) if composed.is_empty() => {
                    new += text;
                    commits = true;
                }
                Edit::Compose(text) if composed.is_empty() => {
                    new += text;
                    composed = text;
                    composes = true;
                }
                _ => return Ok(None),
            }
        }
        if edits.len() < 2 || !self.plain.is_empty() || !self.above.is_empty() {
            return Ok(None);
        }
        if settles {
            line.finish()?;
            let text = std::mem::take(&mut self.lined);
            self.reach_end(line, &text)?;
        }
        // 앞서 확정한 글의 끝에 커서를 두지 못했으면 새 글이 끝 글자의 앞에 들어간다.
        self.catch_up(line, true)?;
        if removes && new.is_empty() && !typing.loose && matches!(edits[0], Edit::Retake(_)) {
            let before = self.read(line, span(&old))?;
            if before.as_deref().and_then(|before| ending(before, &old)).is_none() {
                // 함께 고를 수 없다. 밑줄 친 글은 읽지 않고도 비울 수 있다.
                line.compose("")?;
                for edit in edits {
                    if let Edit::Remove(text) = edit {
                        self.take_out(line, text)?;
                    }
                }
                return Ok(Some(Written::Kept));
            }
        }
        // 손으로 조합하던 글자만 남는데 읽지 못하면 밑줄을 다시 칠 수 없다. 말한 글을 먼저 확정하고 그 글자를 따로 넣는다.
        let hand = commits && typing.shows_only_hand();
        if hand && self.read(line, 1)?.is_none() {
            return Ok(None);
        }
        let found = if old.is_empty() { Some(true) } else { self.pick(line, &old)? };
        let put = match found {
            Some(true) => new.clone(),
            Some(false) => return Ok(None),
            None if removes => return Ok(None),
            // 앱이 답하지 않아 지울 수 없다. 이미 적힌 만큼은 빼고, 이어지지 않으면 두 번 적히더라도 모두 넣는다.
            None => {
                line.finish()?;
                let (mut there, mut put, mut left) = (old.as_str(), String::new(), None);
                for edit in edits {
                    let (Edit::Commit(text) | Edit::Compose(text)) = edit else { continue };
                    let commit = matches!(edit, Edit::Commit(_));
                    if let Some(rest) = there.strip_prefix(text.as_str()).filter(|_| commit) {
                        there = rest;
                        continue;
                    }
                    if !text.starts_with(there) {
                        left = Some((std::mem::take(&mut there), String::new()));
                    }
                    if let Some((_, committed)) = left.as_mut().filter(|_| commit) {
                        committed.push_str(text);
                    }
                    put.push_str(&text[there.len()..]);
                    there = "";
                }
                if let Some((behind, committed)) = left {
                    typing.left_behind(behind, &committed);
                }
                if !there.is_empty() {
                    typing.stays_shown(there);
                }
                put
            }
        };
        (self.held, self.seen, self.short, self.bare) = (None, None, None, false);
        self.lined.clear();
        if composed.is_empty() {
            line.commit(&put)?;
            self.reach_end(line, &new)?;
        } else {
            line.compose(&put)?;
            // 줄바꿈을 더 세는 편집기에서는 커서가 넣은 글의 끝에 있지 않다.
            let moved = put.contains('\n') && line.underline_last_line(&put)?;
            if composed.contains('\n') {
                composed.clone_into(&mut self.lined);
            }
            if let Some(at) = composed.rfind('\n').filter(|_| moved) {
                composed[..=at].clone_into(&mut self.above);
            }
            if commits || put != new {
                // 확정한 글에 밑줄이 남아 있으면 다음에 넣는 글이 그것을 덮는다.
                line.finish()?;
                self.above.clear();
                typing.loosen();
            }
        }
        Ok(Some(if commits { Written::Committed } else { Written::Kept }))
    }

    /// 말해서 넣은 글을 버린다. 손으로 친 글은 남긴다.
    ///
    /// 친 글이 섞였는데 읽지 못했거나 글이 다르면 아무것도 지우지 않는다. 친 글을 잃는 것이 말한 글이 남는 것보다 나쁘다.
    pub fn take_back<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<(), L::Error> {
        if let Some(shown) = typing.mixed() {
            let before = self.read(line, span(&shown))?;
            if before.as_deref().and_then(|before| ending(before, &shown)).is_none() {
                // 밑줄을 남기면 다음에 친 글자가 모두 덮는다.
                return self.leave(line, typing);
            }
            if typing.is_restless() {
                // 확인한 뒤에 앱이 멈추면 한 번에 바꾸지 못한다. 하나씩 지우고 넣으면 지운 뒤에 넣는 친 글이 버려진다.
                let whole = typing.clone();
                let edits = typing.retract();
                let Some(written) = self.write_at_once(line, typing, &edits)? else {
                    *typing = whole;
                    return self.leave(line, typing);
                };
                return self.underline_hand(line, typing, written);
            }
        }
        let edits = typing.retract();
        if edits.is_empty() { Ok(()) } else { self.write(line, typing, edits).map(drop) }
    }

    /// 커서 바로 앞에 `text`가 있으면 지운다. 새 줄에서 시작한 글은 그 줄바꿈까지 지운다. 줄바꿈을 둘로 읽어 주는 편집기가 있다.
    fn take_out<L: Line>(&mut self, line: &mut L, text: &str) -> Result<(), L::Error> {
        let before = self.read(line, span(text))?;
        match before.as_deref().and_then(|before| ending(before, text)) {
            Some(there) => line.delete(units(there)),
            None => Ok(()),
        }
    }

    /// 커서 바로 앞의 글이 `text`면 그 글을 골라, 다음에 넣는 글이 그것을 바꾸게 한다. 읽지 못했으면 `None`이다.
    fn pick<L: Line>(&mut self, line: &mut L, text: &str) -> Result<Option<bool>, L::Error> {
        let Some(before) = self.read(line, span(text))? else { return Ok(None) };
        if ending(&before, text).is_none() {
            return Ok(Some(false));
        }
        // 밑줄이 남아 있으면 고른 글이 아니라 밑줄 친 글을 바꾼다.
        line.finish()?;
        line.pick_behind(&before, text)
    }

    /// `text`가 `plain`에 이어지지 않으면 `plain`을 꺼낸다. 지울 수 없으므로 입력란에 남고, `text`는 그 뒤에 들어간다.
    fn leaves(&mut self, text: &str, commits: bool) -> Option<String> {
        let goes_on = text.starts_with(&self.plain) || commits && self.plain.starts_with(text);
        (!goes_on).then(|| std::mem::take(&mut self.plain))
    }

    /// 밑줄 친 글을 `text`로 바꾼다. 그 앞부분인 `plain`에 밑줄이 없으면 이미 적힌 만큼은 빼고 넣는다. `marked`면 넣은 글에 밑줄을 친다.
    fn put<L: Line>(&mut self, line: &mut L, text: &str, marked: bool) -> Result<(), L::Error> {
        let rest = match text.strip_prefix(self.plain.as_str()) {
            Some(rest) => rest,
            // 이미 적힌 글의 앞부분만 확정한다. 나머지는 뒤의 `Edit`가 넣는다.
            None => {
                self.plain.drain(..text.len());
                return Ok(());
            }
        };
        let rest = self.below(line, rest)?;
        if !marked {
            self.above.clear();
            self.plain.clear();
            // 빈 글을 넣어 밑줄 친 글을 없앤다.
            return line.commit(rest);
        }
        line.compose(rest)?;
        if let Some((lines, _)) = rest.rsplit_once('\n').filter(|_| !self.rests(line.now())) {
            let started = line.now();
            if line.underline_last_line(rest)? {
                self.above = format!("{}{lines}\n", self.above);
            }
            self.time(started, line.now());
        }
        Ok(())
    }

    /// `text`에서 이미 적힌 줄들([`Self::above`])을 뺀다. 그 줄들이 바뀌었으면 지우고 모두 새로 넣게 한다.
    fn below<'a, L: Line>(&mut self, line: &mut L, text: &'a str) -> Result<&'a str, L::Error> {
        if let Some(rest) = text.strip_prefix(self.above.as_str()) {
            return Ok(rest);
        }
        let above = std::mem::take(&mut self.above);
        line.commit("")?;
        let before = self.read(line, units(&above) * 2)?;
        match before.as_deref().and_then(|before| ending(before, &above)) {
            Some(there) => line.delete(units(there))?,
            // 읽지 못했거나 다른 글이다. 줄바꿈이 남아 있으므로 거듭 넣지 않는다.
            None => return Ok(text.trim_start_matches('\n')),
        }
        Ok(text)
    }

    /// 밑줄 친 글 `composed`를 쓴 직후의 모습을 적는다. 읽을 때마다 앱의 답을 기다리므로, 쓴 그대로 보이는 칸에서는 읽지 않는다.
    fn look<L: Line>(&mut self, line: &mut L, composed: &str) -> Result<(), L::Error> {
        self.seen = None;
        if self.faithful < FAITHFUL || composed.contains('\n') {
            let length = units(composed) + AROUND;
            match self.read(line, length)? {
                Some(before) if before.ends_with(composed) => self.faithful = (self.faithful + 1).min(FAITHFUL),
                before => self.seen = before.map(|before| (length, before)),
            }
        }
        Ok(())
    }

    /// 다듬던 글을 보이는 대로 확정한다.
    pub fn confirm<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<Written, L::Error> {
        if typing.bundle().is_none() {
            return Ok(Written::Kept);
        }
        if self.grip(line, typing)? == Grip::Moved {
            return Ok(Written::Lost);
        }
        let edits = typing.confirm();
        self.write(line, typing, edits)
    }

    /// [`Self::grip`]이 읽지 못했으면, 정리를 기다리던 글을 확정하기 전에 한 번 더 읽는다. 답이 늦은 적이 있어 읽기를 쉬는 중일 뿐이고 앱은 이미
    /// 나아졌을 수 있다. 확정하면 앞의 말을 이어서 정리하지 못한다. 방금 읽었는데 답하지 않았으면 또 기다리지 않는다.
    pub fn grip_again<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<Grip, L::Error> {
        if !self.skipped || typing.let_be().is_none() {
            return Ok(Grip::Unread);
        }
        self.rests_until = 0;
        self.grip(line, typing)
    }

    /// 앱이 답하지 않아 밑줄 친 글이 그대로 있는지 읽지 못했다. 보내서 이미 없을 수도 있으므로, 정리를 기다리던 글은 밑줄만 없애 확정하고 다음 글을
    /// 그 뒤에 따로 넣게 한다. 밑줄 친 글을 다음 글과 함께 바꾸면 보낸 글이 빈 칸에 다시 적힌다.
    ///
    /// 확정했으면 `true`다. 말하는 중인 글이 함께 보이면 아무것도 하지 않는다. 그 글이 바뀔 때 앞의 것을 지울 수 없어 두 번 적힌다.
    pub fn let_be<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<bool, L::Error> {
        let Some((settled, edits)) = typing.let_be() else { return Ok(false) };
        *typing = settled;
        self.write(line, typing, edits)?;
        Ok(true)
    }

    /// 말하는 도중에 키보드만 닫힌다. 다듬던 글을 보이는 대로 확정하고, 뒤에 오는 결과는 다듬지 않고 바로 확정하게 한다.
    pub fn part<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<(), L::Error> {
        self.confirm(line, typing)?;
        typing.shut();
        self.unmark(line, typing)
    }

    /// 키보드가 닫힌 뒤에 온 구간을 넣는다. 사용자가 그 사이에 입력란에 손을 댔거나, 그러지 않았는지 읽어서 확인하지 못하면 넣지 않고
    /// `false`를 돌려준다. 그 뒤에는 더 부르지 않는다.
    pub fn hear_late<L: Line>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        segment: &Segment,
    ) -> Result<bool, L::Error> {
        // 중간 결과는 보이지 않으므로 넣지 않는다. 넣고 나서 시간이 다 되면 틀린 글이 남는다.
        if segment.pending() || !typing.expects(segment.id) {
            return Ok(true);
        }
        self.write_late(line, typing, |typing| typing.update(segment))
    }

    /// 키보드가 닫힌 뒤에 말소리가 아닌 것으로 드러난 구간을 없앤다. 돌려주는 값은 [`Self::hear_late`]와 같다.
    pub fn unhear_late<L: Line>(&mut self, line: &mut L, typing: &mut Typing, id: i32) -> Result<bool, L::Error> {
        if !typing.shows(id) {
            return Ok(true);
        }
        self.write_late(line, typing, |typing| typing.drop(id))
    }

    fn write_late<L: Line>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        change: impl FnOnce(&mut Typing) -> Vec<Edit>,
    ) -> Result<bool, L::Error> {
        if !line.before(BEFORE)?.is_some_and(|before| typing.is_untouched(&before)) {
            return Ok(false);
        }
        if self.grip(line, typing)? != Grip::Held {
            return Ok(false);
        }
        let edits = change(typing);
        let written = self.write(line, typing, edits)?;
        self.unmark(line, typing)?;
        Ok(written != Written::Lost)
    }

    /// 키보드가 없는 동안에는 밑줄 친 글을 남기지 않는다.
    fn unmark<L: Line>(&mut self, line: &mut L, typing: &mut Typing) -> Result<(), L::Error> {
        if !typing.composed().is_empty() {
            line.finish()?;
            typing.loosen();
        }
        Ok(())
    }

    /// 맡긴 글의 답이 왔다. [`Self::tidy`]가 넣는다.
    pub fn answer(&mut self, number: u64, answer: Answer) {
        self.answer = Some((number, answer));
    }

    /// 다듬을 글과 맡긴 글을 맞추고, 온 답을 넣고, 확정할 때가 된 글을 확정한다. 일을 하나 마칠 때마다 부른다.
    pub fn tidy<L: Line>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        tidying: &mut Tidying,
        ear: Ear,
        now: u64,
    ) -> Result<Tidied, L::Error> {
        if self.unread.is_some_and(|(_, again)| now < again) {
            return Ok(Tidied::default());
        }
        if typing.bundle().is_none() {
            return Ok(self.tidy_nothing(typing, tidying, ear, now));
        }
        let (mut old, old_tidying) = (typing.clone(), tidying.clone());
        let answer = self.answer.take();
        let run = |typing: &mut Typing, tidying: &mut Tidying, answer: Option<(u64, Answer)>| {
            let mut steps = match answer {
                Some((number, answer)) => tidying.answered(typing, number, answer, now),
                None => Vec::new(),
            };
            steps.extend(tidying.follow(typing, ear, now));
            steps
        };
        let mut steps = run(typing, tidying, answer.clone());
        let reads = steps.iter().any(|step| matches!(step, Step::Write { edits, .. } if !only_settles(edits)));
        let grip = if reads { self.grip(line, &mut old)? } else { Grip::Held };
        if grip == Grip::Held {
            self.unread = None;
            if reads && (self.bare || !self.plain.is_empty()) {
                // 밑줄이 없어진 것을 알았으므로, 밑줄 친 글을 바꾸는 대신 지우고 넣게 다시 정한다.
                (*typing, *tidying) = (old, old_tidying);
                steps = run(typing, tidying, answer);
            }
            return self.carry_out(line, typing, steps);
        }
        // 넣지 못하므로 하기 전으로 돌아간다.
        (*typing, *tidying) = (old, old_tidying);
        if grip == Grip::Unread {
            let since = self.unread.map_or(now, |(since, _)| since);
            if now - since < PATIENCE {
                (self.unread, self.answer) = (Some((since, now + RETRY)), answer);
                return Ok(Tidied::default());
            }
            // 다듬은 글은 버리고, 말한 글은 확인하지 못한 채로 확정한다.
            self.unread = None;
            let steps = run(typing, tidying, answer.map(|(number, _)| (number, Answer::Missing)));
            return self.carry_out(line, typing, steps);
        }
        self.unread = None;
        Ok(Tidied { steps: tidying.follow(typing, ear, now), moved: true, ..Tidied::default() })
    }

    /// 다듬을 글이 없을 때의 [`Self::tidy`]. 넣을 글이 없으므로 입력란이 필요하지 않다.
    pub fn tidy_nothing(&mut self, typing: &mut Typing, tidying: &mut Tidying, ear: Ear, now: u64) -> Tidied {
        self.unread = None;
        let mut steps = match self.answer.take() {
            Some((number, answer)) => tidying.answered(typing, number, answer, now),
            None => Vec::new(),
        };
        steps.extend(tidying.follow(typing, ear, now));
        Tidied { steps, ..Tidied::default() }
    }

    fn carry_out<L: Line>(&mut self, line: &mut L, typing: &mut Typing, steps: Vec<Step>) -> Result<Tidied, L::Error> {
        let mut done = Tidied::default();
        for step in steps {
            match step {
                // 하나를 넣지 못했으면 뒤의 것은 그 글이 있다고 보고 만든 것이다.
                Step::Write { .. } | Step::Put { .. } if done.moved => {}
                Step::Write { edits, settles, .. } => {
                    done.moved = self.write(line, typing, edits)? == Written::Lost;
                    let kind = if settles { &mut done.settled } else { &mut done.replaced };
                    *kind |= !done.moved;
                }
                step => done.steps.push(step),
            }
        }
        Ok(done)
    }

    /// 다음에 [`Self::tidy`]를 불러야 하는 시각.
    pub fn next(&self, tidying: &Tidying) -> Option<u64> {
        let next = self.unread.map(|(_, again)| again).or_else(|| tidying.next());
        let short = self.short.as_ref().map(|(_, again, _)| (*again).max(self.rests_until));
        let later = [self.doubled, self.guessed].into_iter().flatten().map(|(again, _)| again.max(self.rests_until));
        next.into_iter().chain(short).chain(later).min()
    }
}

/// 글을 넣지 않고 밑줄만 없애는지 여부. 글이 없는 칸에 해도 아무것도 적히지 않는다.
fn only_settles(edits: &[Edit]) -> bool {
    edits.iter().all(|edit| *edit == Edit::Settle)
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;
    use crate::{
        keyboard::{Field, Reading},
        state::{Segment, SegmentState, SegmentState::*},
    };

    const SAID: &str = "내일 회의는 세 시, 아니 네 시에 해요.";
    const TIDIED: &str = "내일 회의는 네 시에 해요.";
    const NEXT: &str = "그리고 우유도 사 와요.";

    /// 커서가 늘 끝에 있는 입력란. 밑줄 친 글은 `text`의 `mark`부터다.
    #[derive(Default)]
    struct Page {
        text: String,
        mark: Option<usize>,
        silent: bool,
        capital: bool,
        reads: usize,
        now: u64,
        /// 답하는 데 걸리는 시간.
        slow: u64,
        /// 커서가 끝이 아닌 곳에 있으면 그 자리.
        cursor: Option<usize>,
        /// 확정한 글의 끝에 커서를 두라는 말에 답하지 않는지 여부.
        stuck: bool,
        /// 글을 넣고 그 끝에 커서를 두라고 한 차례.
        calls: Vec<&'static str>,
    }

    impl Page {
        fn put(&mut self, text: &str, marked: bool) {
            let at = self.mark.take().unwrap_or(self.text.len());
            self.text.truncate(at);
            self.text += &if self.capital { text.to_uppercase() } else { text.to_owned() };
            self.mark = (marked && !text.is_empty()).then_some(at);
        }

        fn send(&mut self) -> String {
            self.mark = None;
            std::mem::take(&mut self.text)
        }
    }

    impl Line for Page {
        type Error = Infallible;

        fn reach_end(&mut self, _: &str) -> Result<bool, Infallible> {
            self.calls.push("reach");
            Ok(!self.stuck)
        }

        fn underline_last_line(&mut self, _: &str) -> Result<bool, Infallible> {
            Ok(false)
        }

        fn underline_behind(&mut self, _: &str) -> Result<bool, Infallible> {
            Ok(true)
        }

        fn pick_behind(&mut self, _: &str, _: &str) -> Result<Option<bool>, Infallible> {
            Ok(Some(false))
        }

        fn now(&self) -> u64 {
            self.now
        }

        fn before(&mut self, units: usize) -> Result<Option<String>, Infallible> {
            let read = || {
                let before: Vec<u16> = self.text[..self.cursor.unwrap_or(self.text.len())].encode_utf16().collect();
                String::from_utf16(&before[before.len().saturating_sub(units)..]).unwrap()
            };
            self.reads += 1;
            self.now += self.slow;
            Ok((!self.silent).then(read))
        }

        fn commit(&mut self, text: &str) -> Result<(), Infallible> {
            self.calls.push("commit");
            self.put(text, false);
            Ok(())
        }

        fn compose(&mut self, text: &str) -> Result<(), Infallible> {
            self.put(text, true);
            Ok(())
        }

        fn finish(&mut self) -> Result<(), Infallible> {
            self.mark = None;
            Ok(())
        }

        fn delete(&mut self, units: usize) -> Result<(), Infallible> {
            let mut text: Vec<u16> = self.text[..self.mark.unwrap_or(self.text.len())].encode_utf16().collect();
            let rest = self.text.split_off(self.mark.unwrap_or(self.text.len()));
            text.truncate(text.len().saturating_sub(units));
            self.text = String::from_utf16(&text).unwrap();
            self.mark = self.mark.map(|_| self.text.len());
            self.text += &rest;
            Ok(())
        }
    }

    struct Desk {
        page: Page,
        pen: Pen,
        typing: Typing,
        tidying: Tidying,
        now: u64,
        asks: usize,
    }

    impl Desk {
        fn new(page: Page) -> Self {
            let field = Field { lines: true, ..Field::default() };
            Self {
                page,
                pen: Pen::default(),
                typing: Typing::new("", field, 0).tidy(true),
                tidying: Tidying::default(),
                now: 1000,
                asks: 0,
            }
        }

        fn hear(&mut self, id: i32, state: SegmentState, text: &str) -> Grip {
            let grip = self.pen.grip(&mut self.page, &mut self.typing).unwrap();
            if self.typing.expects(id) {
                let edits = self.typing.update(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
                self.pen.write(&mut self.page, &mut self.typing, edits).unwrap();
            }
            self.tidy();
            grip
        }

        fn tidy(&mut self) -> Tidied {
            let ear = Ear { listening: true, speaking: false, partials: true, end: None, rests: None };
            let (page, typing) = (&mut self.page, &mut self.typing);
            let done = self.pen.tidy(page, typing, &mut self.tidying, ear, self.now).unwrap();
            self.asks += done.steps.iter().filter(|step| matches!(step, Step::Ask { .. })).count();
            done
        }

        fn answer(&mut self, text: &str) -> Tidied {
            self.pen.answer(self.asks as u64, Answer::Tidied(text.to_owned()));
            self.tidy()
        }

        fn wait(&mut self, ms: u64) -> Tidied {
            self.now += ms;
            self.page.now = self.page.now.max(self.now);
            self.now = self.page.now;
            self.tidy()
        }
    }

    #[test]
    fn a_text_read_just_after_writing_matches_only_the_same_text() {
        // 앱이 넣은 글을 늦게 반영하면 쓴 직후에는 빈 글이나 일부만 읽힌다. 커서를 옮긴 뒤의 글이 그것으로 끝난다고 같은 자리는 아니다.
        for loose in [false, true] {
            for (seen, now, stays) in
                [("", "있던 글", false), ("글", "있던 글", false), ("하낫", "하낫", true), ("", "", true)]
            {
                let mut desk = Desk::new(Page::default());
                desk.hear(0, SegmentState::Listening, "하나");
                desk.pen.seen = Some((units("하나") + AROUND, seen.to_owned()));
                desk.page = Page { text: now.to_owned(), now: desk.now, ..Page::default() };
                desk.typing.loose = loose;
                assert_eq!(desk.pen.stays(&mut desk.page, &desk.typing).unwrap(), stays, "{loose} {seen:?} {now:?}");
                let grip = desk.pen.grip(&mut desk.page, &mut desk.typing).unwrap();
                assert_eq!(grip == Grip::Held, stays, "{loose} {seen:?} {now:?}");
            }
        }
    }

    #[test]
    fn a_slow_app_is_not_changed_by_itself() {
        let mut pen = Pen::default();
        let mut page = Page { text: SAID.to_owned(), ..Page::default() };
        assert!(pen.stands(&mut page, SAID).unwrap() && !pen.stands(&mut page, TIDIED).unwrap());
        // 글이 맞아도 늦게 답했으면 바꾸지 않는다.
        page.slow = SLOW + 1;
        assert!(!pen.stands(&mut page, SAID).unwrap() && pen.rests(page.now));
        page.silent = true;
        assert!(!pen.stands(&mut page, SAID).unwrap());
    }

    #[test]
    fn a_tidied_text_is_put_and_settled() {
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Done, SAID);
        assert_eq!((desk.page.text.as_str(), desk.page.mark, desk.asks), (SAID, Some(0), 1));
        let done = desk.answer(TIDIED);
        assert!(done.replaced && !done.settled && !done.moved);
        assert_eq!((desk.page.text.as_str(), desk.page.mark), (TIDIED, Some(0)));
        assert!(desk.wait(1400).settled);
        assert_eq!((desk.page.text.as_str(), desk.page.mark), (TIDIED, None));
    }

    #[test]
    fn a_sent_text_does_not_come_back() {
        // 답, 이어 말한 것의 중간 결과, 확정할 때.
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Done, SAID);
        assert_eq!(desk.page.send(), SAID);
        assert!(desk.answer(TIDIED).moved);
        assert_eq!(desk.page.text, "");
        assert_eq!(desk.wait(5000), Tidied::default());

        let mut desk = Desk::new(Page::default());
        desk.hear(0, Done, SAID);
        desk.page.send();
        assert_eq!(desk.hear(1, Listening, NEXT), Grip::Moved);
        assert_eq!(desk.page.text.trim(), NEXT);

        let mut desk = Desk::new(Page::default());
        desk.hear(0, Done, SAID);
        desk.page.send();
        desk.wait(5000);
        assert_eq!(desk.page.text, "");
    }

    #[test]
    fn a_moved_cursor_leaves_no_mark_behind() {
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Done, SAID);
        desk.page.cursor = Some("내일 ".len());
        assert!(desk.answer(TIDIED).moved);
        // 밑줄이 남으면 다음에 친 글자가 문장 전체를 덮는다.
        assert_eq!((desk.page.text.as_str(), desk.page.mark), (SAID, None));
        assert!(!desk.typing.speaks());
    }

    #[test]
    fn a_text_whose_mark_was_removed_is_not_written_twice() {
        let mut desk = Desk::new(Page { text: "네. ".to_owned(), ..Page::default() });
        desk.hear(0, Done, SAID);
        desk.pen.told(10);
        desk.page.mark = None;
        desk.pen.told(-1);
        desk.answer(TIDIED);
        assert_eq!(desk.page.text, format!("네. {TIDIED}"));
        // 앞의 것이 늦게 알려져 밑줄이 있는데 없다고 알아도 앞의 글을 지우지 않는다.
        desk.pen.told(-1);
        desk.hear(1, Listening, NEXT);
        assert_eq!(desk.page.text, format!("네. {TIDIED} {NEXT}"));
        // 밑줄의 자리를 알려 주지 않는 칸에서는 없는 것으로 보지 않는다.
        let mut pen = Pen::default();
        pen.told(-1);
        assert!(!pen.bare);
    }

    #[test]
    fn a_field_that_does_not_answer_is_asked_again() {
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Done, SAID);
        desk.page.silent = true;
        assert_eq!(desk.answer(TIDIED), Tidied::default());
        assert_eq!(desk.pen.next(&desk.tidying), Some(desk.now + RETRY));
        assert_eq!(desk.page.text, SAID);
        desk.page.silent = false;
        assert!(desk.wait(RETRY).replaced);
        assert_eq!(desk.page.text, TIDIED);

        // 끝내 읽지 못하면 다듬은 글은 넣지 않고 말한 글을 확정한다.
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Done, SAID);
        desk.page.silent = true;
        desk.answer(TIDIED);
        let last = (0..20).map(|_| desk.wait(RETRY)).find(|done| done.settled);
        assert!(last.is_some());
        assert_eq!((desk.page.text.as_str(), desk.page.mark), (SAID, None));
        assert_eq!(desk.pen.next(&desk.tidying), None);
    }

    #[test]
    fn a_field_that_changes_the_letters_still_works() {
        let mut desk = Desk::new(Page { capital: true, ..Page::default() });
        desk.hear(0, Listening, "see");
        assert_eq!(desk.hear(0, Listening, "see you"), Grip::Held);
        desk.hear(0, Done, "See you there.");
        desk.wait(5000);
        assert_eq!((desk.page.text.as_str(), desk.page.mark), ("SEE YOU THERE.", None));
    }

    #[test]
    fn a_text_left_at_another_place_is_not_taken_for_what_is_said_next() {
        // 읽지 못해 밑줄 없이 남은 "하나"가 있는데 사용자가 커서를 옮겼다. 다음에 말한 글은 같은 말로 시작해도 모두 넣는다.
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Listening, "하나");
        (desk.page.mark, desk.page.silent) = (None, true);
        desk.typing.loosen();
        desk.hear(0, Listening, "하나 둘");
        assert_eq!((desk.page.text.as_str(), desk.pen.plain.as_str()), ("하나 둘", "하나"));
        desk.page.silent = false;
        desk.pen.leave(&mut desk.page, &mut desk.typing).unwrap();
        desk.typing.follow("");
        desk.page.send();
        desk.hear(1, Listening, "하나 셋");
        assert_eq!(desk.page.text, "하나 셋");
    }

    #[test]
    fn a_frozen_app_is_not_asked_again_and_again() {
        // 답하지 않는 앱을 2초씩 기다린다. 0.5초마다 말한 글이 바뀐다.
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Listening, "0");
        desk.page.reads = 0;
        (desk.page.silent, desk.page.slow) = (true, 2_000);
        let mut text = String::new();
        for word in 0..80 {
            text = format!("{text} {word}").trim().to_owned();
            desk.hear(0, Listening, &text);
            desk.wait(500);
        }
        assert!(desk.now >= 40_000);
        assert!(desk.page.reads <= 6, "{}", desk.page.reads);
        assert_eq!((desk.page.text.as_str(), desk.page.mark), (text.as_str(), Some(0)));
        // 다시 답하면 전처럼 읽는다.
        (desk.page.silent, desk.page.slow) = (false, 0);
        desk.wait(LONGEST_REST);
        for word in ["하나", "하나 둘", "하나 둘 셋"] {
            desk.page.reads = 0;
            desk.hear(0, Listening, word);
            assert!(desk.page.reads >= 1);
        }
        desk.page.send();
        assert_eq!(desk.hear(1, Listening, NEXT), Grip::Moved);
        assert_eq!(desk.page.text.trim(), NEXT);
        // 바로 답하지 않는다고 하는 칸은 기다리게 하지 않으므로 쉬지 않는다.
        let mut desk = Desk::new(Page { silent: true, ..Page::default() });
        desk.hear(0, Listening, "하나");
        desk.page.reads = 0;
        desk.hear(0, Listening, "하나 둘");
        assert!(desk.page.reads >= 1);
    }

    #[test]
    fn a_slow_answer_is_still_used() {
        // 밑줄만 없어진 글을 읽는 데 오래 걸렸다. 다시 읽지 않고도 두 번 적지 않는다.
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Listening, "하나");
        desk.pen.told(2);
        desk.page.mark = None;
        desk.pen.told(-1);
        (desk.page.slow, desk.page.reads) = (400, 0);
        desk.hear(0, Listening, "하나 둘");
        assert_eq!((desk.page.text.as_str(), desk.page.reads), ("하나 둘", 1));
    }

    #[test]
    fn nothing_said_is_lost_when_the_field_cannot_be_read() {
        // 앱이 입력란을 다시 열어 밑줄이 없어진 뒤로 답하지 않는다.
        let start = || {
            let mut desk = Desk::new(Page { text: "네. ".to_owned(), ..Page::default() });
            desk.typing = Typing::new("네. ", Field { lines: true, ..Field::default() }, 0);
            desk.hear(0, Listening, "하나");
            desk.page.mark = None;
            desk.pen.open(None);
            let edits = desk.typing.reopen(Field { lines: true, ..Field::default() }, Reading::Text("네. 하나"), 1);
            desk.pen.write(&mut desk.page, &mut desk.typing, edits).unwrap();
            desk.page.silent = true;
            desk
        };
        // 이어지는 글이면 뒤에만 더한다.
        let mut desk = start();
        desk.hear(0, Listening, "하나 둘");
        assert_eq!(desk.page.text, "네. 하나 둘");
        desk.hear(0, Listening, "하나 둘 셋");
        desk.hear(0, Done, "하나 둘 셋.");
        desk.hear(1, Done, "넷.");
        assert_eq!((desk.page.text.as_str(), desk.typing.typed()), ("네. 하나 둘 셋. 넷.", "하나 둘 셋. 넷."));
        // 아니면 지우지 못한 글이 남더라도 새 글을 넣고, 지울 때 함께 지울 수 있게 안다.
        let mut desk = start();
        desk.hear(0, Done, "한 번.");
        assert_eq!((desk.page.text.as_str(), desk.typing.typed()), ("네. 하나한 번.", "하나한 번."));
        // 다시 읽을 수 있으면 지우고 넣는다.
        let mut desk = start();
        desk.hear(0, Listening, "하나 둘");
        desk.page.silent = false;
        desk.hear(0, Done, "한 번.");
        assert_eq!(desk.page.text, "네. 한 번.");
    }

    #[test]
    fn segments_settled_one_by_one_are_not_written_twice() {
        // 밑줄이 없어진 두 구간을 읽지 못해, 뒤에 더한 글에만 밑줄이 있다.
        let field = Field { lines: true, ..Field::default() };
        let mut desk = Desk::new(Page::default());
        desk.typing = Typing::new("", field, 0);
        desk.hear(0, Queued, "하나");
        desk.hear(1, Listening, "둘");
        desk.page.mark = None;
        desk.pen.open(None);
        let edits = desk.typing.reopen(field, Reading::Text("하나 둘"), 2);
        desk.pen.write(&mut desk.page, &mut desk.typing, edits).unwrap();
        desk.page.silent = true;
        desk.hear(1, Listening, "둘 셋");
        assert_eq!((desk.page.text.as_str(), desk.pen.plain.as_str()), ("하나 둘 셋", "하나 둘"));
        desk.hear(0, Done, "하나");
        assert_eq!((desk.page.text.as_str(), desk.typing.typed()), ("하나 둘 셋", "하나"));
        desk.hear(1, Done, "둘 셋 넷.");
        assert_eq!((desk.page.text.as_str(), desk.typing.typed()), ("하나 둘 셋 넷.", "하나 둘 셋 넷."));
    }

    #[test]
    fn the_cursor_is_put_at_the_end_before_the_next_text() {
        // 앱이 답하지 않아 커서가 줄을 나눈 글의 끝에 있는지 모른다. 바로 이어 넣는 글이 마지막 글자의 앞에 들어가지 않게 다시 둔다.
        let mut desk = Desk::new(Page { stuck: true, ..Page::default() });
        let mut write = |page: &mut Page, text: &str| {
            page.calls.clear();
            let edits = vec![Edit::Commit(text.to_owned())];
            desk.pen.write(page, &mut desk.typing, edits).unwrap();
        };
        write(&mut desk.page, "하나\n둘");
        assert_eq!(desk.page.calls, ["commit", "reach"]);
        desk.page.stuck = false;
        write(&mut desk.page, " 셋");
        assert_eq!(desk.page.calls, ["reach", "commit"]);
    }

    #[test]
    fn nothing_more_is_written_after_a_text_is_lost() {
        let mut desk = Desk::new(Page { text: "보낸 뒤의 글".to_owned(), ..Page::default() });
        let write = |edits| Step::Write { over: String::new(), edits, settles: true };
        let steps = vec![write(vec![Edit::Retake("하나".to_owned())]), write(vec![Edit::Commit("하나 둘".to_owned())])];
        let done = desk.pen.carry_out(&mut desk.page, &mut desk.typing, steps).unwrap();
        assert!(done.moved && !done.settled);
        assert_eq!(desk.page.text, "보낸 뒤의 글");
    }

    #[test]
    fn a_line_break_left_in_the_field_is_not_put_again() {
        // 목록의 다음 항목이다. 앞의 줄바꿈은 밑줄 없이 이미 적혀 있는데 앱이 그 줄을 바꿔 찾을 수 없다.
        let mut desk = Desk::new(Page { text: "할 일\n- 가다\n나".to_owned(), ..Page::default() });
        desk.page.mark = Some("할 일\n- 가다\n".len());
        desk.pen.above = "\n- 가\n".to_owned();
        let edits = vec![Edit::Compose("\n- 라\n나".to_owned())];
        desk.pen.write(&mut desk.page, &mut desk.typing, edits).unwrap();
        assert_eq!(desk.page.text, "할 일\n- 가다\n- 라\n나");
    }

    #[test]
    fn a_field_that_shows_what_was_written_is_read_once_for_each_change() {
        let mut desk = Desk::new(Page::default());
        let mut reads = |text: &str| {
            let before = desk.page.reads;
            assert_eq!(desk.hear(0, Listening, text), Grip::Held);
            desk.page.reads - before
        };
        // 쓰기 전에 한 번, 처음 두 번은 쓴 뒤에도 한 번 읽는다.
        let said = ["내일", "내일 회의는", "내일 회의는 네", "내일 회의는 네 시에", "내일 회의는 네 시에 해요"];
        assert_eq!(said.map(&mut reads), [1, 2, 1, 1, 1]);
    }

    #[test]
    fn what_is_heard_is_settled_before_something_else_is_written() {
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Done, SAID);
        assert_eq!(desk.pen.confirm(&mut desk.page, &mut desk.typing), Ok(Written::Kept));
        assert_eq!((desk.page.text.as_str(), desk.page.mark, desk.typing.typed()), (SAID, None, SAID));
        // 다시 연 칸에서도 이어 간다.
        desk.pen.open(None);
        let edits = desk.typing.reopen(Field::default(), Reading::Text(SAID), 1);
        assert_eq!(edits, []);
        assert_eq!(desk.wait(5000), Tidied { steps: vec![Step::Stop], ..Tidied::default() });
    }

    #[test]
    fn a_removed_mark_is_remembered_when_the_field_opens_again() {
        // 앱이 밑줄만 없앤 뒤 화면이 바뀌었다. 새 칸에서는 밑줄이 없다는 것을 다시 알려 주지 않는다.
        let mut desk = Desk::new(Page::default());
        desk.hear(0, Listening, "하나");
        desk.pen.told(2);
        desk.page.mark = None;
        desk.pen.told(-1);
        desk.pen.open(Some(&mut desk.typing));
        let edits = desk.typing.reopen(Field { lines: true, ..Field::default() }, Reading::Untouched, 1);
        desk.pen.write(&mut desk.page, &mut desk.typing, edits).unwrap();
        desk.hear(0, Listening, "하나 둘");
        assert_eq!(desk.page.text, "하나 둘");
    }
}
