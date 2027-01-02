//! 말한 글을 입력란에 쓴다. 밑줄 친 글이 그대로 있는지 읽어서 확인하고, 아니면 쓰지 않는다.
//!
//! 앱은 글을 보내거나, 커서를 옮기거나, 글은 두고 밑줄만 없앨 수 있고, 그 알림은 늦게 온다. 그대로 있다고 믿고 쓰면 보낸 글이 빈 칸에
//! 다시 적히거나 같은 글이 두 번 적힌다.

use super::{
    BEFORE, Edit, Typing,
    patch::{Desk, Synced},
    swap::{Paper, ending},
    tidying::{Answer, Ear, Step, Tidying},
};
use crate::state::Segment;

/// 다듬은 글을 넣으려는데 입력란을 읽지 못하면 다시 해 보는 간격과, 그만두기까지의 시간(ms). 앱이 입력란을 다시 여는 사이일 수 있다.
const RETRY: u64 = 250;
const PATIENCE: u64 = 1500;
/// 확정한 글의 끝에 커서를 두지 못했을 때, 앱이 답하기를 기다리는 시간(ms).
const LATEST: u64 = 60_000;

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

    /// 방금 읽지 못한 까닭이, 이 앱이 글을 알려 주지 않는 것인지 여부. 거짓이면 답이 늦는 것이다.
    fn is_hidden(&self) -> bool;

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

#[derive(Default)]
pub struct Pen {
    /// 말한 글을 입력란에 두는 것.
    pub desk: Desk,
    /// 시스템이 마지막으로 알린 커서에 밑줄 친 글이 없었는지 여부.
    bare: bool,
    /// 이 입력란이 밑줄 친 글의 자리를 알려 주는지 여부. 알려 주지 않으면 밑줄이 없어졌는지 알 수 없다.
    marks: bool,
    /// 답이 늦은 앱을 읽지 않고 쉬는 시간과, 쉬기를 끝내는 시각.
    rest: u64,
    rests_until: u64,
    /// 받았지만 아직 넣지 못한 답.
    answer: Option<(u64, Answer)>,
    /// 다듬은 글을 넣으려다 입력란을 읽지 못한 시각과, 다시 해 볼 시각.
    unread: Option<(u64, u64)>,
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
    /// 입력란이 열렸다.
    pub fn open(&mut self) {
        (self.bare, self.marks, self.guessed) = (false, false, None);
        (self.rest, self.rests_until) = (0, 0);
        self.desk.reopened(0);
    }

    /// 시스템이 커서를 알렸다. `composed`는 밑줄 친 글의 끝이고, 없으면 음수다.
    ///
    /// 앞서 쓴 것의 알림이 늦게 온 것일 수 있으므로 적어 두기만 하고, 글을 쓸 때 마지막 알림으로 판단한다.
    pub fn told(&mut self, composed: i32) {
        self.marks |= composed >= 0;
        if composed >= 0 {
            self.desk.see_mark();
        }
        self.bare = self.marks && composed < 0;
    }

    /// 커서 앞의 글을 읽는다. 답이 늦은 앱에서는 한동안 읽지 않고 `None`을 돌려준다. 읽는 동안 키보드가 멈춰 있기 때문이다.
    fn read<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        units: usize,
    ) -> Result<Option<String>, <L as Line>::Error> {
        let started = line.now();
        if self.rests(started) {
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

    /// 앱이 답하지 않아 말한 글의 앞에 있는 글을 짐작했으면, 앱이 다시 답할 때 바로잡는다. 일을 하나 마칠 때마다 부른다.
    pub fn learn<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<(), <L as Line>::Error> {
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

    /// 답이 늦은 앱이라 입력란을 읽지 않고 쉬는 중인지 여부.
    pub fn rests(&self, now: u64) -> bool {
        now < self.rests_until
    }

    /// 말한 글을 다시 맞춰 볼 때가 되었는지 여부.
    pub fn is_due(&self, now: u64) -> bool {
        self.desk.next().is_some_and(|due| due <= now)
    }

    /// 커서 앞에 `text`가 그대로 있고, 앱이 늦지 않게 답했는지 여부. 저절로 글을 바꾸기 전에 본다. 늦게 답하는 앱에서는 바꾸는 동안 키보드가
    /// 멈추고, 그 사이에 누른 글자가 바꾼 글의 뒤에 붙는다.
    pub fn stands<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        text: &str,
    ) -> Result<bool, <L as Line>::Error> {
        let before = self.read(line, units(text))?;
        Ok(before.is_some_and(|before| before.ends_with(text)) && !self.rests(line.now()))
    }

    /// 밑줄 친 글이 그대로 있는지 읽는다. 그 글을 바꾸는 `Typing`의 함수를 부르기 직전에 부른다.
    pub fn grip<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<Grip, <L as Line>::Error> {
        self.rebase(typing);
        self.notice(line.now());
        if self.desk.is_empty() { Ok(Grip::Held) } else { self.sync(line, typing) }
    }

    /// 입력란을 읽어 있어야 할 글과 맞춘다. 커서가 그 자리를 떠났으면 말한 글을 잊는다.
    pub fn sync<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<Grip, <L as Line>::Error> {
        self.rebase(typing);
        match self.settle(line, typing)? {
            Synced::Here => Ok(Grip::Held),
            Synced::Unsure => Ok(Grip::Unread),
            Synced::Gone => {
                self.leave_sent(line, typing)?;
                Ok(Grip::Moved)
            }
        }
    }

    /// 있어야 할 글과 맞춘다.
    fn settle<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &Typing,
    ) -> Result<Synced, <L as Line>::Error> {
        let started = line.now();
        let synced = self.desk.sync(line, typing.is_heard())?;
        self.time(started, line.now());
        Ok(synced)
    }

    /// 입력란에 보낸 글을 잊는다. 아직 보내지 않은 글은 `typing`에 남는다.
    pub(super) fn forget_sent(&mut self, typing: &mut Typing) {
        let (sent, firm) = self.desk.told();
        typing.leave_sent(&firm, &sent);
        self.desk.leave();
        self.desk.unmark_hand(true);
    }

    /// 입력란에 보낸 글은 보이는 대로 두고 잊는다. 아직 보내지 않은 글은 `typing`에 남아 새 자리에 들어간다.
    fn leave_sent<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<(), <L as Line>::Error> {
        Line::finish(line)?;
        self.forget_sent(typing);
        for _ in 0..self.desk.take_erased() {
            let last = line.before(2)?.and_then(|before| before.chars().last());
            Line::delete(line, last.map_or(0, char::len_utf16))?;
        }
        Ok(())
    }

    /// 말한 글을 보이는 대로 두고 잊는다. 밑줄을 남기면 다음에 넣는 글이 그것을 덮는다.
    pub fn leave<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<(), <L as Line>::Error> {
        Line::finish(line)?;
        typing.settle();
        self.desk.leave();
        Ok(())
    }

    /// `typing`이 시킨 일을 한다.
    ///
    /// 읽지 못했을 때는 글을 버리지 않는다. 이미 적힌 글의 뒤에 더할 수 있으면 더하고, 아니면 두 번 적히더라도 넣는다.
    pub fn write<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        edits: Vec<Edit>,
    ) -> Result<Written, <L as Line>::Error> {
        let written = self.write_all(line, typing, edits)?;
        self.underline_hand(line, typing, written)?;
        Ok(written)
    }

    /// 조합하던 글자의 밑줄이 쓰는 동안 없어졌으면 다시 친다.
    fn underline_hand<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &Typing,
        written: Written,
    ) -> Result<(), <L as Line>::Error> {
        if written != Written::Lost && typing.shows_only_hand() && self.desk.is_marked_too_far() {
            // 자판이 다음 글자를 입력란에 바로 보내면 밑줄 친 글을 모두 바꾼다.
            self.desk.underline_soft(line)?;
        }
        Ok(())
    }

    /// `typing`이 자리를 새로 잡았으면 거기에서 이어 간다.
    pub(super) fn rebase(&mut self, typing: &mut Typing) {
        let over = typing.over.take();
        self.desk.know(typing.read);
        if let Some((firm, soft)) = typing.rebased.take() {
            if self.desk.is_strayed() {
                // 받아쓰던 칸인지 모르는 채 새로 말한다. 앞의 칸에 다 적지 못한 말은 잊는다.
                self.desk = self.desk.rest();
            }
            if over.is_some() && !self.desk.is_empty() && self.desk.is_told() {
                // 다른 글을 골라 두고 새로 말한다. 앞의 말은 그 자리에 둔다.
                self.desk.leave();
            } else if firm.is_empty() && soft.is_empty() && self.desk.is_pending() {
                // 마이크를 다시 눌러도 아직 들어가지 않은 앞의 말은 마저 넣는다.
                self.desk.close();
            } else {
                self.desk.resume(&firm, &soft);
            }
            if let Some(range) = over {
                self.desk.start(range);
            }
        }
    }

    /// 쓰기 직전에, 밑줄이 없어졌는지 마지막 알림으로 판단한다. 앞의 알림은 늦게 온 것일 수 있다.
    fn notice(&mut self, now: u64) {
        if self.bare && !self.desk.has_just_sent(now) {
            self.bare = false;
            self.desk.loosened();
        }
    }

    fn write_all<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        edits: Vec<Edit>,
    ) -> Result<Written, <L as Line>::Error> {
        let commits = edits.iter().any(|edit| matches!(edit, Edit::Commit(_)));
        self.rebase(typing);
        self.notice(line.now());
        edits.into_iter().for_each(|edit| self.desk.edit(edit));
        self.desk.reopen_soft(typing.composed());
        self.desk.keep_hand(typing.shows_only_hand());
        if self.settle(line, typing)? == Synced::Gone {
            self.leave_sent(line, typing)?;
            return Ok(Written::Lost);
        }
        Ok(if commits { Written::Committed } else { Written::Kept })
    }

    /// 말해서 넣은 글을 버린다. 손으로 친 글은 남긴다.
    ///
    /// 친 글이 섞였는데 읽지 못했거나 글이 다르면 아무것도 지우지 않는다. 친 글을 잃는 것이 말한 글이 남는 것보다 나쁘다.
    pub fn take_back<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<(), <L as Line>::Error> {
        if let Some(shown) = typing.mixed() {
            let before = self.read(line, span(&shown))?;
            if before.as_deref().and_then(|before| ending(before, &shown)).is_none() {
                // 밑줄을 남기면 다음에 친 글자가 모두 덮는다.
                return self.leave(line, typing);
            }
        }
        let edits = typing.retract();
        if edits.is_empty() { Ok(()) } else { self.write(line, typing, edits).map(drop) }
    }

    /// 다듬던 글을 보이는 대로 확정한다.
    pub fn confirm<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<Written, <L as Line>::Error> {
        if typing.bundle().is_none() {
            return Ok(Written::Kept);
        }
        if self.grip(line, typing)? == Grip::Moved {
            return Ok(Written::Lost);
        }
        let edits = typing.confirm();
        self.write(line, typing, edits)
    }

    /// 앱이 답하지 않아 밑줄 친 글이 그대로 있는지 읽지 못했다. 보내서 이미 없을 수도 있으므로, 정리를 기다리던 글은 밑줄만 없애 확정하고 다음 글을
    /// 그 뒤에 따로 넣게 한다. 밑줄 친 글을 다음 글과 함께 바꾸면 보낸 글이 빈 칸에 다시 적힌다.
    ///
    /// 확정했으면 `true`다. 말하는 중인 글이 함께 보이면 아무것도 하지 않는다. 그 글이 바뀔 때 앞의 것을 지울 수 없어 두 번 적힌다.
    pub fn let_be<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<bool, <L as Line>::Error> {
        let Some((settled, edits)) = typing.let_be() else { return Ok(false) };
        *typing = settled;
        // 밑줄을 푸는 것은 글이 없는 칸에 해도 아무것도 적히지 않는다.
        Line::finish(line)?;
        self.desk.loosened();
        self.write(line, typing, edits)?;
        Ok(true)
    }

    /// 말하는 도중에 키보드만 닫힌다. 다듬던 글을 보이는 대로 확정하고, 뒤에 오는 결과는 다듬지 않고 바로 확정하게 한다.
    pub fn part<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<(), <L as Line>::Error> {
        self.confirm(line, typing)?;
        typing.shut();
        // 더 기다릴 수 없다.
        self.desk.hurry(true);
        let synced = self.settle(line, typing);
        self.desk.hurry(false);
        synced?;
        self.unmark(line, typing)
    }

    /// 키보드가 닫힌 뒤에 온 구간을 넣는다. 사용자가 그 사이에 입력란에 손을 댔거나, 그러지 않았는지 읽어서 확인하지 못하면 넣지 않고
    /// `false`를 돌려준다. 그 뒤에는 더 부르지 않는다.
    pub fn hear_late<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        segment: &Segment,
    ) -> Result<bool, <L as Line>::Error> {
        // 중간 결과는 보이지 않으므로 넣지 않는다. 넣고 나서 시간이 다 되면 틀린 글이 남는다.
        if segment.pending() || !typing.expects(segment.id) {
            return Ok(true);
        }
        self.write_late(line, typing, |typing| typing.update(segment))
    }

    /// 키보드가 닫힌 뒤에 말소리가 아닌 것으로 드러난 구간을 없앤다. 돌려주는 값은 [`Self::hear_late`]와 같다.
    pub fn unhear_late<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        id: i32,
    ) -> Result<bool, <L as Line>::Error> {
        if !typing.shows(id) {
            return Ok(true);
        }
        self.write_late(line, typing, |typing| typing.drop(id))
    }

    fn write_late<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        change: impl FnOnce(&mut Typing) -> Vec<Edit>,
    ) -> Result<bool, <L as Line>::Error> {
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
    fn unmark<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
    ) -> Result<(), <L as Line>::Error> {
        if !typing.composed().is_empty() {
            Line::finish(line)?;
            typing.loosen();
            self.desk.loosened();
        }
        Ok(())
    }

    /// 맡긴 글의 답이 왔다. [`Self::tidy`]가 넣는다.
    pub fn answer(&mut self, number: u64, answer: Answer) {
        self.answer = Some((number, answer));
    }

    /// 다듬을 글과 맡긴 글을 맞추고, 온 답을 넣고, 확정할 때가 된 글을 확정한다. 일을 하나 마칠 때마다 부른다.
    pub fn tidy<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        tidying: &mut Tidying,
        ear: Ear,
        now: u64,
    ) -> Result<Tidied, <L as Line>::Error> {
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
        let steps = run(typing, tidying, answer.clone());
        let reads = steps.iter().any(|step| matches!(step, Step::Write { edits, .. } if !only_settles(edits)));
        let grip = if reads { self.grip(line, &mut old)? } else { Grip::Held };
        if grip == Grip::Held {
            self.unread = None;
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
        // 새 자리에 넣을 글이 있으면 그것을 넣고 나서 본다.
        let steps = if typing.is_homeless() { Vec::new() } else { tidying.follow(typing, ear, now) };
        Ok(Tidied { steps, moved: true, ..Tidied::default() })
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

    pub(super) fn carry_out<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        typing: &mut Typing,
        steps: Vec<Step>,
    ) -> Result<Tidied, <L as Line>::Error> {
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
    ///
    /// `asks`는 입력란을 읽어 달라고 하고 답을 기다리는 중인지 여부다. 그동안에는 말한 글을 맞춰 보지 않는다.
    pub fn next(&self, tidying: &Tidying, asks: bool) -> Option<u64> {
        let next = self.unread.map(|(_, again)| again).or_else(|| tidying.next());
        let learns = self.guessed.map(|(again, _)| again.max(self.rests_until));
        next.into_iter().chain(learns).chain(self.desk.next().filter(|_| !asks)).min()
    }
}

/// 글을 넣지 않고 밑줄만 없애는지 여부. 글이 없는 칸에 해도 아무것도 적히지 않는다.
fn only_settles(edits: &[Edit]) -> bool {
    edits.iter().all(|edit| *edit == Edit::Settle)
}
