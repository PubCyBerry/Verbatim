//! 입력란에 말한 글을 쓰고 확인하는 순서. 앱의 음성 키보드와 시험이 같은 것을 부른다.
//!
//! 입력란을 읽고 쓰는 일은 [`Line`]이 한다. 무엇을 언제 하는지는 부르는 쪽이 정한다.

use super::{
    BEFORE, Edit, Field, Reading, Typing,
    pen::{Grip, Line, Pen, Written},
    resuming::Resuming,
    spacing::Around,
    swap::{Left, Paper, Swap, ending},
    undoing::{Miss, Undo},
};
use crate::{
    keys::Action,
    state::{Segment, SegmentState},
};

/// 부르는 말을 자주 쓰는 글로 바꾸거나, 바꾼 것을 확인하려고 기다리는 가장 긴 시간(ms). 그동안 뒤에 말한 글을 넣지 않는다.
const CALLING: u64 = 2000;

/// 확정했지만 아직 등록한 글로 바꾸지 못한, 부르는 말.
pub struct Calling {
    /// 넣은 부르는 말.
    from: String,
    /// 등록한 글.
    text: String,
    /// 이때까지 바꾸지 못하면 말한 글로 둔다.
    until: u64,
}

/// 정리한 글로 바꿨지만 들어갔는지 읽지 못한 것.
pub struct Unsure {
    /// 바꾸기 전에 말한 글. 그 사이에 손을 댔거나 다른 칸이면 [`Typing::typed`]가 이것과 다르다.
    pub from: String,
    pub to: String,
    pub held: Option<char>,
    /// 정리한 글이 아니라, 그것을 되돌린 글인지 여부.
    pub reverts: bool,
}

/// 입력란의 글을 바꾼 결과.
pub struct Swapped {
    /// 커서를 둔 자리.
    pub end: i32,
    /// 바꾼 뒤에 다시 읽은 글. 읽지 못했으면 넣으려던 글이다. 다음에 찾을 글은 이것이다.
    pub text: String,
    /// 읽어서 확인했는지 여부.
    pub sure: bool,
}

/// [`Host::hear`]가 한 일.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// 넣을 글이 아니거나 아직 넣을 글이 없다.
    Nothing,
    /// 자주 쓰는 글을 부르는 말이었다.
    Phrase,
    Text(Written),
}

/// [`Host::act`]가 한 일.
#[derive(Debug, PartialEq, Eq)]
pub enum Acted {
    /// 말한 글의 뒤에 줄 세웠다.
    Queued,
    /// 말한 글의 마침표를 손으로 친 문장 부호로 바꿨다.
    Replaced,
    /// 자판이 입력란을 직접 고쳐야 한다.
    Left(Action),
}

/// 받아쓰던 입력란이 다시 열린 방법.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// 앱이 같은 칸을 다시 열었거나, 키보드의 화면만 새로 만들었다.
    Again,
    /// 앱이 화면을 새로 만들고 같은 칸을 다시 연 것으로 알렸다.
    Renewed,
    /// 새 칸이 열렸다. 받아쓰던 칸인지 글을 보고 가린다.
    Anew,
}

/// 다시 열린 입력란.
pub struct Opening<'a> {
    pub way: Way,
    pub field: Field,
    pub reading: Reading<'a>,
    /// 읽은 커서 앞의 글. 앱이 입력란을 열면서 알려 준 글은 아니다.
    pub before: Option<&'a str>,
    /// 읽은 커서 뒤의 글.
    pub after: Option<&'a str>,
    /// 글이 바뀔 때 입력란을 다시 여는 앱인지 여부.
    pub restless: bool,
    /// 안내 글이 달라졌는지 여부.
    pub strange: bool,
    /// 이 칸을 다른 칸과 가릴 수 있는지 여부.
    pub named: bool,
    /// 다음에 열릴 구간의 번호.
    pub next: i32,
}

#[derive(Default)]
pub struct Session {
    /// 지금 받아쓰는 글. 입력란이 바뀌면 더 넣지 않는다.
    pub typing: Option<Typing>,
    pub pen: Pen,
    /// 손으로 조합하는 글.
    pub composing: String,
    /// 입력란이 다시 열렸을 때 조합을 이어 가는 일.
    pub resuming: Resuming,
    /// 손으로 치거나 커서를 옮겨서, 받아쓴 글을 이을 자리를 다시 읽어야 하는지 여부.
    pub stale: bool,
    /// 말소리가 들렸지만 아직 글이 없는 구간.
    pub unheard: Vec<i32>,
    /// 정리한 글이나 등록한 글로 바꿨지만 들어갔는지 읽지 못한 것.
    pub unsure: Option<Unsure>,
    /// 글을 바꾸다가 입력란이 다시 열려 두고 온 것.
    pub left: Option<Left>,
    pub(super) calling: Option<Calling>,
    /// 등록한 글을 넣고 확인하지 못했으면 기다리는 시각.
    pub(super) called: Option<u64>,
    /// 듣는 동안 바꾼 글이 들어갔는지 읽을 때까지, 이어 말한 글을 넣지 않고 기다리는 시각.
    pub(super) holds: Option<u64>,
}

impl Session {
    /// 다시 열린 입력란에 남아 있을 수 있는 밑줄을 푼다. 글을 넣거나 지우기 직전에 부른다.
    pub fn loosen<L: Line>(&mut self, line: &mut L) -> Result<(), L::Error> {
        if self.resuming.must_loosen() { line.loosen() } else { Ok(()) }
    }

    /// 다시 열린 입력란에서 받아쓰던 글을 이어 간다. 넣을 글을 돌려준다. 받아쓰던 칸인지 알 수 없으면 `None`이고, 받아쓰던 글을
    /// 잊는다.
    pub fn reopen(&mut self, opening: Opening) -> Option<Vec<Edit>> {
        let Opening { way, field, reading, before, after, restless, strange, named, next } = opening;
        let mut typing = self.typing.take()?;
        let untouched = reading == Reading::Untouched;
        if restless {
            typing.restless();
        }
        if strange {
            typing.strange();
        }
        let edits = match way {
            Way::Again => typing.reopen(field, reading, next),
            Way::Renewed => typing.renew(field, reading, after, next),
            Way::Anew => typing.rejoin(field, reading, after, next)?,
        };
        if untouched {
            // 앱이 화면을 다시 만들면 이 글로 같은 칸인지 알아본다.
            if let Some(before) = before {
                if self.stale && !typing.speaks() {
                    typing.follow(before);
                } else {
                    typing.recall(before);
                }
            }
            if before.is_some() || !self.stale {
                typing.turn(field, before, named);
            }
        }
        // 커서 뒤는 읽지 않았으므로 다음에 말한 글을 새 자리에 넣을 때 앞뒤를 다시 읽는다.
        self.stale |= typing.is_unseen();
        self.typing = Some(typing);
        Some(edits)
    }

    /// 말한 글이 `undo`로 되돌릴 글 그대로인지 여부. 입력란의 글은 [`Undo::fits`]로 따로 본다.
    pub fn can_undo(&self, undo: &Undo) -> bool {
        !undo.now().is_empty() && self.typing.as_ref().is_some_and(|typing| typing.typed() == undo.now())
    }

    /// 다시 받아쓴 글을 되돌릴 수 없게 됐다. 같은 버튼이 말한 글을 지우는 것으로 바뀌지 않게, 말한 글을 더 지우지 못하게 한다.
    pub fn give_up_undo(&mut self) {
        self.stale |= self.typing.as_ref().is_some_and(|typing| !typing.typed().is_empty() && !typing.speaks());
    }

    /// 이번에 말한 글을 입력란에서 없애고 받아쓰기를 끝낸다. 그사이에 사용자가 고쳤으면 그대로 둔다.
    pub fn take_back<L: Line>(&mut self, line: &mut L) -> Result<(), L::Error> {
        match self.typing.take() {
            Some(mut typing) => self.pen.take_back(line, &mut typing),
            None => Ok(()),
        }
    }

    /// 두 번 적힌 글이 있어 [`Self::undouble`]을 불러야 하는지 여부. `busy`이거나 아니면 다시 읽을 때를 잊는다.
    pub fn must_undouble(&mut self, busy: bool) -> bool {
        let doubled = !busy && !self.stale && self.typing.as_ref().is_some_and(Typing::is_doubled);
        if !doubled {
            self.pen.stop_undoubling();
        }
        doubled
    }

    /// 두 번 적힌 글에서 앞의 것을 지울 수 있으면 그 일을 돌려준다. 늘 읽을 수 없는 칸(`readable`이 거짓)에서는 기다려도 확인하지
    /// 못하므로 그대로 둔다.
    pub fn undouble<L: Line>(&mut self, line: &mut L, readable: bool) -> Result<Option<Swap>, L::Error> {
        let Some(typing) = &mut self.typing else { return Ok(None) };
        if !readable {
            typing.leave_doubled();
        }
        self.pen.undouble(line, typing)
    }

    /// 등록한 글이나 정리한 글이 들어갔는지 아직 몰라 기다리는지 여부. 그동안에는 커서가 옮겨졌는지도 알 수 없다.
    pub fn waits(&self) -> bool {
        self.called.is_some() || self.calling.is_some() || self.holds.is_some()
    }

    /// 기다리는 것을 다시 볼 시각.
    pub fn next(&self) -> Option<u64> {
        self.called.or(self.calling.as_ref().map(|calling| calling.until + 1)).or(self.holds)
    }

    /// 더 기다리지 않는다.
    pub fn stop_waiting(&mut self) {
        (self.calling, self.called, self.holds) = (None, None, None);
    }

    /// 등록한 글로 바꾸는 중이 아니라, 정리한 글을 넣고 확인하지 못한 것.
    pub fn arranged_unsure(&self) -> Option<&Unsure> {
        self.unsure.as_ref().filter(|unsure| self.called.is_none() && !unsure.reverts)
    }

    /// 등록한 글로 바꾸기를 기다리는 말이 있는지 여부.
    pub fn is_calling(&self) -> bool {
        self.calling.is_some()
    }

    /// 밑줄 친 글이 그대로 있는지 읽는다. 사용자가 커서를 옮겼으면 말한 글은 보이는 대로 두고, 다음에 말하는 것을 새 자리에 이어 적는다.
    pub fn stays<L: Line>(&mut self, line: &mut L) -> Result<bool, L::Error> {
        let Some(typing) = &mut self.typing else { return Ok(true) };
        if self.pen.stays(line, typing)? {
            return Ok(true);
        }
        self.pen.leave(line, typing)?;
        self.stale = true;
        Ok(false)
    }

    /// 바꾼 글이 들어갔는지 읽지 못했으면, 다시 읽은 커서 앞의 글 `before`로 정한다.
    pub fn make_sure(&mut self, before: Option<&str>) {
        let Some(before) = before else { return };
        let Some(Unsure { from, to, held, reverts }) = self.unsure.take() else { return };
        let Some(typing) = self.typing.as_mut().filter(|typing| typing.typed() == from) else { return };
        let longer = || before.encode_utf16().count() >= BEFORE && to.ends_with(before);
        // 줄바꿈의 수를 다르게 읽어 주는 입력란이면, 다음에 찾을 글은 읽은 글이다.
        if let Some(text) = ending(before, &to).or_else(|| longer().then_some(to.as_str())) {
            if self.called.is_some() {
                typing.inserted(text);
            } else if reverts {
                typing.revert();
            } else {
                typing.retell(text, held);
            }
        }
    }

    /// 듣는 동안 바꾼 글이 들어갔는지 읽지 못했다. 읽을 때까지 이어 말한 글을 넣지 않고 기다린다. 앱이 입력란을 다시 여는 사이에 넣은 글은
    /// 없어진다.
    pub fn hold_on(&mut self, now: u64) {
        self.typing.iter_mut().for_each(Typing::hold_on);
        self.holds = Some(now + CALLING);
    }
}

/// 말한 글과 친 글을 넣는 순서. 입력란과 화면에 하는 일은 구현하는 쪽이 한다.
pub trait Host {
    /// 입력란을 부를 때 쓰는 것.
    type Env<'l>;
    type Error;
    type Line<'l>: Line<Error = Self::Error> + Paper<Error = Self::Error>;

    fn session(&mut self) -> &mut Session;
    fn now(&self) -> u64;
    /// 줄을 나눈 글을 넣어도 되는지 여부.
    fn breaks(&self) -> bool;
    /// 이 입력란은 줄을 나눈 글을 받지 않는다.
    fn refuse_lines(&mut self);
    /// 들은 구간이 부르는, 자주 쓰는 글.
    fn phrase(&self, segment: &Segment) -> Option<String>;

    /// 입력란이 열려 있으면 `run`을 부르고, 아니면 `closed`를 돌려준다. 그 안에서 한 일은 앱에 한 번에 보인다.
    fn with_line<R>(
        &mut self,
        env: &mut Self::Env<'_>,
        closed: R,
        run: impl FnOnce(&mut Session, &mut Self::Line<'_>) -> Result<R, Self::Error>,
    ) -> Result<R, Self::Error>;
    /// 다음에 말한 글을 이을 자리의 앞뒤를 읽는다.
    fn around(&mut self, env: &mut Self::Env<'_>) -> Result<Around, Self::Error>;
    /// 입력란의 글을 바꾸고, 커서를 바꾼 글의 뒤에 둔다.
    fn swap(&mut self, env: &mut Self::Env<'_>, swap: &Swap) -> Result<Result<Swapped, Miss>, Self::Error>;
    /// 손으로 조합하던 글을 확정한다. 그대로 두면 말한 글이 그 글을 덮는다.
    fn finish_hand(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error>;
    /// 손으로 글자를 치기 시작한다.
    fn hold_words(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error>;

    /// 부르는 말 `from`을 자주 쓰는 글로 바꿨다. `sure`는 읽어서 확인했는지 여부다.
    fn phrase_put(&mut self, from: &str, put: &Swapped);
    /// 빈 칸에서 처음부터 다시 말한다.
    fn start_over(&mut self);
    /// 구간의 글을 넣기 직전이다.
    fn take_in(&mut self, segment: &Segment);
    /// 되돌릴 수 있는 글이 바뀌었을 수 있다.
    fn show_undo(&mut self);
    /// 말한 글을 쓰기 직전이다.
    fn wrote(&mut self);
    /// 바꾸려고 고른 글을 풀었다.
    fn let_go(&mut self);

    /// 커서 앞의 글을 [`BEFORE`]까지 읽는다.
    fn near(&mut self, env: &mut Self::Env<'_>) -> Result<Option<String>, Self::Error> {
        self.with_line(env, None, |_, line| line.before(BEFORE))
    }

    /// 말한 글을 넣는다. 받아쓰는 글이 없으면 [`Written::Lost`]다.
    fn write(&mut self, env: &mut Self::Env<'_>, edits: Vec<Edit>) -> Result<Written, Self::Error> {
        if edits.is_empty() {
            return Ok(Written::Kept);
        }
        self.wrote();
        self.with_line(env, Written::Kept, |session, line| {
            // `typing`은 이미 쓴 뒤의 모습이므로 그것을 보고 가리지 않는다. 다시 열린 뒤 처음 쓸 때 늘 먼저 푼다.
            session.loosen(line)?;
            let Some(typing) = &mut session.typing else { return Ok(Written::Lost) };
            let written = session.pen.write(line, typing, edits)?;
            session.stale |= written == Written::Lost;
            Ok(written)
        })
    }

    /// 다시 열린 입력란에서 손으로 조합하던 글을 이어 가지 않는다. 밑줄을 풀지 않는 앱이 있고, 두면 다음에 친 글자가 그 글을 덮는다. 앱이
    /// 잇달아 두 번 다시 열면 지금 푸는 것은 옛 연결로 가서 버려지고, 연결이 아직 없으면 풀지 못하므로, 다음에 쓸 때 한 번 더 푼다.
    fn leave_hand(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error> {
        self.session().resuming.let_go();
        self.with_line(env, (), |_, line| line.loosen())
    }

    /// 밑줄 친 글이 그대로 있는지 읽는다. 말한 글이나 손으로 조합하는 글을 바꾸기 직전에 부른다. 그대로 있지 않으면 그 글을 잊고,
    /// 다음에 말한 글은 커서의 앞뒤를 다시 읽고 넣는다.
    fn grip(&mut self, env: &mut Self::Env<'_>) -> Result<Grip, Self::Error> {
        // 키를 누를 때마다 부르므로, 할 일이 있을 때만 입력란을 부른다.
        if self.session().typing.as_ref().is_none_or(|typing| typing.composed().is_empty()) {
            return Ok(Grip::Held);
        }
        self.with_line(env, Grip::Unread, |session, line| {
            let Some(typing) = &mut session.typing else { return Ok(Grip::Held) };
            let grip = session.pen.grip(line, typing)?;
            session.stale |= grip == Grip::Moved;
            Ok(grip)
        })
    }

    /// 밑줄 친 글이 그대로 있는지 읽지 못했다. 보내서 없을 수도 있으므로, 정리를 기다리던 글은 다음 글과 함께 바꾸지 않는다.
    fn let_be(&mut self, env: &mut Self::Env<'_>) -> Result<bool, Self::Error> {
        self.with_line(env, false, |session, line| {
            let Some(typing) = &mut session.typing else { return Ok(false) };
            let grip = session.pen.grip_again(line, typing)?;
            session.stale |= grip == Grip::Moved;
            if grip == Grip::Unread { session.pen.let_be(line, typing) } else { Ok(false) }
        })
    }

    /// 다듬던 글을 보이는 대로 확정한다.
    fn confirm(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error> {
        self.with_line(env, (), |session, line| {
            let typing = session.typing.as_mut().filter(|typing| typing.bundle().is_some());
            if let Some(typing) = typing {
                session.stale |= session.pen.confirm(line, typing)? == Written::Lost;
            }
            Ok(())
        })
    }

    /// 글을 바꾸다가 두고 온 것이 있으면, 고른 채 남은 글을 풀고 커서를 말한 글의 끝에 둔다. 그대로 두면 다음에 넣는 글이 그것을 덮는다.
    /// 여러 줄 가운데 일부만 바뀌었으면 나머지를 마저 바꾸고, 새 글이 잘렸으면 되돌린다. 그러면 앱이 입력란을 또 열 수 있고, 그때 이어서 한다.
    fn release(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error> {
        if self.session().left.is_none() {
            return Ok(());
        }
        let ours = self.with_line(env, false, |session, line| {
            let Some(seen) = line.seen()? else { return Ok(false) };
            let Some(left) = session.left.take() else { return Ok(false) };
            let (ours, left) = left.settle(line, &seen)?;
            session.left = left;
            Ok(ours)
        })?;
        if ours {
            self.let_go();
        }
        Ok(())
    }

    /// 확정한 글의 끝에 커서를 두지 못했으면 다시 둔다. `last`는 바로 뒤에 글을 넣는지 여부다.
    fn catch_up(&mut self, env: &mut Self::Env<'_>, last: bool) -> Result<(), Self::Error> {
        if !self.session().pen.is_short() {
            return Ok(());
        }
        self.with_line(env, (), |session, line| session.pen.catch_up(line, last))
    }

    /// 앱이 답하지 않아 짐작한, 말한 글의 앞에 있는 글을 앱이 다시 답할 때 바로잡는다.
    fn learn(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error> {
        let session = self.session();
        if session.stale || !session.typing.as_ref().is_some_and(Typing::is_guessing) {
            session.pen.stop_learning();
            return Ok(());
        }
        self.with_line(env, (), |session, line| {
            session.typing.as_mut().map_or(Ok(()), |typing| session.pen.learn(line, typing))
        })
    }

    /// 말한 글이 바뀌었다.
    fn hear(&mut self, env: &mut Self::Env<'_>, segment: &Segment) -> Result<Heard, Self::Error> {
        self.insert_called(env)?;
        // 밑줄 친 글이 그대로 있지 않으면 앞의 글을 그 자리에 두고, 이 글은 커서의 자리에 새로 넣는다.
        let grip = self.grip(env)?;
        let silent = segment.text.trim().is_empty();
        let adds = |typing: &Typing| !silent && typing.expects(segment.id) && !typing.has_heard(segment.id);
        let settled = grip == Grip::Unread && self.session().typing.as_ref().is_some_and(adds) && self.let_be(env)?;
        let session = self.session();
        let composing = session.composing.clone();
        let Some(typing) = session.typing.as_mut().filter(|typing| typing.expects(segment.id)) else {
            return Ok(Heard::Nothing);
        };
        let new = !typing.shows(segment.id);
        session.unheard.retain(|id| *id != segment.id);
        if silent && segment.pending() {
            session.unheard.push(segment.id);
        }
        if new && silent && segment.state != SegmentState::Queued {
            // 아직 넣을 글이 없다. 키를 누르는 소리에도 구간이 열린다.
            typing.open(segment.id, &composing);
            return Ok(Heard::Nothing);
        }
        if new && silent && !composing.is_empty() {
            // 글이 올 때까지 자리만 잡아 두고, 손으로 조합하는 글은 끊지 않는다.
            if !typing.speaks() {
                let mut around = self.around(env)?;
                let rest = around.before.strip_suffix(composing.as_str()).unwrap_or_default().len();
                around.before.truncate(rest);
                let session = self.session();
                session.typing.iter_mut().for_each(|typing| typing.adopt(&composing, around.clone()));
                session.stale = false;
            }
        } else if new && !typing.is_held_for(segment.id) || !silent && typing.put_hand_first(segment.id) {
            self.finish_hand(env)?;
        }
        let session = self.session();
        if !silent && !session.stale && session.typing.as_ref().is_some_and(Typing::needs_look) {
            // 보낸 뒤 비워졌거나 커서를 옮긴 것을 시스템이 아직 알리지 않았을 수 있다.
            // 방금 읽지 못했으면 또 기다리지 않는다.
            let before = if settled { None } else { self.near(env)? };
            let session = self.session();
            session.stale = session.typing.as_mut().is_some_and(|typing| typing.has_left(before.as_deref()));
        }
        self.look_around(env)?;
        if self.call(env, segment)? {
            return Ok(Heard::Phrase);
        }
        self.take_in(segment);
        let edits = self.session().typing.as_mut().map(|typing| typing.update(segment)).unwrap_or_default();
        self.write(env, edits).map(Heard::Text)
    }

    /// 말소리가 아니어서 구간이 없어졌다.
    fn unhear(&mut self, env: &mut Self::Env<'_>, id: i32) -> Result<(), Self::Error> {
        self.session().unheard.retain(|unheard| *unheard != id);
        self.grip(env)?;
        let typing = self.session().typing.as_mut().filter(|typing| typing.shows(id));
        let edits = typing.map(|typing| typing.drop(id)).unwrap_or_default();
        self.write(env, edits).map(drop)
    }

    /// 손으로 한 일 가운데 말한 글과 이어진 것을 한다. `fresh`는 그 전에 조합하던 글이 없었는지 여부다.
    fn act(&mut self, env: &mut Self::Env<'_>, action: Action, fresh: bool) -> Result<Acted, Self::Error> {
        if action != Action::Finish {
            self.session().resuming.typed();
            self.release(env)?;
            // 지우거나 떠나는 키는 넣지 않은 말을 잊게 한다.
            self.give_in(env)?;
            self.catch_up(env, true)?;
        }
        let mut action = action;
        let types = matches!(action, Action::Commit(_) | Action::Compose(_));
        // 확정한 말의 뒤에 친 글까지 알아야, 화면을 돌린 뒤에 같은 칸인지 가릴 수 있다.
        let follows = self.grip(env)? == Grip::Unread && types && self.let_be(env)?;
        if let (true, Action::Commit(text) | Action::Compose(text)) = (fresh, &action)
            && !text.is_empty()
        {
            self.hold_words(env)?;
        }
        let Session { typing, stale, .. } = self.session();
        if let Some(typing) = typing.as_mut().filter(|typing| typing.speaks() || typing.withholds() || follows) {
            // 말한 글이 아직 확정되지 않았거나 등록한 글로 바꾸는 중이므로 손으로 친 글을 그 뒤에 줄 세운다.
            let edits = match &action {
                Action::Commit(text) => Some(typing.hand(text, true)),
                Action::Compose(text) => Some(typing.hand(text, false)),
                Action::Finish => Some(typing.finish_hand()),
                Action::Erase => typing.erase(1),
                Action::Delete(length) => typing.erase((*length).into()),
                _ => None,
            };
            if let Some(edits) = edits {
                // 말한 글을 잃었어도 친 글은 아래에서 넣는다.
                if self.write(env, edits)? != Written::Lost {
                    return Ok(Acted::Queued);
                }
            } else {
                // 말한 글을 고치거나 떠나는 일이다. 보이는 대로 확정하고 나서 한다.
                let edits = typing.settle();
                self.write(env, edits)?;
            }
            if let Action::Delete(_) = action {
                // 자판의 로직이 센 길이는 말한 글의 글자와 맞지 않는다.
                action = Action::Erase;
            }
        } else if let (Action::Commit(text), Some(typing)) = (&action, typing)
            && !*stale
            && typing.takes(text)
        {
            // 방금 말한 글의 마침표를 손으로 친 문장 부호로 바꿀 수 있다.
            let edits = typing.hand(text, true);
            if self.write(env, edits)? != Written::Lost {
                return Ok(Acted::Replaced);
            }
        }
        // 여기부터는 자판이 입력란을 직접 고친다.
        let session = self.session();
        session.unsure = None;
        session.typing.iter_mut().for_each(|typing| typing.moved(""));
        session.stale = true;
        if fresh {
            self.with_line(env, (), |session, line| session.loosen(line))?;
        }
        Ok(Acted::Left(action))
    }

    /// 커서가 옮겨졌다. `at_end`는 커서가 밑줄 친 글의 바로 뒤에 있는지 여부다. 이어서 자판의 조합을 맞춰 봐야 하면 `true`다.
    fn select(&mut self, env: &mut Self::Env<'_>, at_end: bool) -> Result<bool, Self::Error> {
        self.release(env)?;
        self.insert_called(env)?;
        if self.session().waits() {
            return Ok(false);
        }
        if let Some(typing) = self.session().typing.as_ref().filter(|typing| typing.speaks()) {
            if typing.composed().is_empty() {
                let before = self.near(env)?;
                self.compare(env, before.as_deref())?;
                return Ok(false);
            }
            // 확정한 직후처럼 밑줄 친 글이 없을 때의 알림은 늦게 온 것일 수 있어 입력란을 직접 읽어 확인한다.
            if at_end || self.with_line(env, true, |session, line| session.stays(line))? {
                return Ok(false);
            }
        }
        if self.session().unsure.is_some() {
            let before = self.near(env)?;
            self.session().make_sure(before.as_deref());
            self.show_undo();
        }
        Ok(true)
    }

    /// 커서 앞의 글 `before`가 말해서 넣은 글이 아니면, 다음에 말한 글을 넣을 때 커서 앞을 다시 읽게 한다. 앱이 글을 비우는 사이에 넣은
    /// 글이 비운 칸에 늦게 들어갔으면 앞 문장의 마침표를 뗀다.
    fn compare(&mut self, env: &mut Self::Env<'_>, before: Option<&str>) -> Result<(), Self::Error> {
        let Session { typing: Some(typing), stale, .. } = self.session() else { return Ok(()) };
        let Some(before) = before else { return Ok(()) };
        if let Some(edits) = typing.trim_late(before) {
            *stale = false;
            return self.write(env, edits).map(drop);
        }
        if !*stale && !typing.is_at(before) {
            *stale = true;
            // 커서가 옮겨져 더는 지울 수 없다.
            self.show_undo();
        }
        Ok(())
    }

    /// 앞서 넣은 글의 뒤를 떠났으면, 다음에 넣을 자리의 앞뒤를 다시 읽는다.
    fn look_around(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error> {
        let session = self.session();
        if !session.stale || session.typing.as_ref().is_none_or(|typing| !typing.composed().is_empty()) {
            return Ok(());
        }
        session.stale = false;
        let around = self.around(env)?;
        let Some(typing) = &mut self.session().typing else { return Ok(()) };
        typing.follow(around);
        if typing.starts_over() {
            self.start_over();
        }
        Ok(())
    }

    /// 구간 전체가 자주 쓰는 글을 부르는 말이면 앞의 글을 확정하고 그 글을 넣는다. 부르는 말로 다루지 않았으면 `false`다.
    fn call(&mut self, env: &mut Self::Env<'_>, segment: &Segment) -> Result<bool, Self::Error> {
        let Some(text) = self.phrase(segment).filter(|_| segment.state == SegmentState::Done) else {
            return Ok(false);
        };
        let Some(edits) = self.session().typing.as_mut().and_then(|typing| typing.call(segment)) else {
            return Ok(false);
        };
        self.write(env, edits)?;
        let until = self.now() + CALLING;
        let session = self.session();
        let from = session.typing.as_ref().map(|typing| typing.typed().to_owned()).unwrap_or_default();
        session.calling = Some(Calling { from, text, until });
        self.insert_called(env)?;
        Ok(true)
    }

    /// 부르는 말을 자주 쓰는 글로 바꾼다. 넣은 것을 확인했거나 그만두었으면, 그동안 기다리던 뒤의 글을 이어 넣는다.
    ///
    /// 글을 넣을 때마다 입력란을 다시 여는 앱에서는 말을 확정한 직후에 읽지 못하므로 다시 열린 뒤에 바꾼다. 끝내 넣지 못하면 말한 글이
    /// 남는다.
    fn insert_called(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error> {
        if let Some(until) = self.session().holds {
            let before = self.near(env)?;
            if before.is_none() && self.now() < until {
                return Ok(());
            }
            self.resume(env, before.as_deref())?;
        }
        if let Some(until) = self.session().called {
            if self.session().unsure.is_some() {
                let before = self.near(env)?;
                self.session().make_sure(before.as_deref());
            }
            if self.session().unsure.is_some() && self.now() < until {
                return Ok(());
            }
            self.session().called = None;
            return self.go_on(env);
        }
        let Some(calling) = self.session().calling.take() else { return Ok(()) };
        let (now, breaks) = (self.now(), self.breaks());
        let session = self.session();
        let stands = !session.stale && now <= calling.until;
        let typing = session.typing.as_ref().filter(|typing| stands && typing.typed() == calling.from);
        let Some(mut swap) = typing.and_then(|typing| typing.insertion(&calling.text, breaks)) else {
            return self.go_on(env);
        };
        let mut done = self.swap(env, &swap)?;
        if matches!(done, Err(Miss::Refused)) && swap.to.contains('\n') {
            // 줄바꿈을 받지 않는 칸이다. 한 줄로 넣는다.
            self.refuse_lines();
            let typing = self.session().typing.as_ref();
            if let Some(flat) = typing.and_then(|typing| typing.insertion(&calling.text, false)) {
                swap = flat;
                done = self.swap(env, &swap)?;
            }
        }
        match done {
            Ok(put) => {
                self.phrase_put(&swap.from, &put);
                let until = self.now() + CALLING;
                let session = self.session();
                if !put.sure {
                    session.unsure = Some(Unsure { from: swap.from, to: put.text, held: None, reverts: false });
                    session.called = Some(until);
                    return Ok(());
                }
                session.typing.iter_mut().for_each(|typing| typing.inserted(&put.text));
            }
            Err(Miss::Unanswered) if !self.session().typing.as_ref().is_some_and(Typing::is_kept_out) => {
                self.session().calling = Some(calling);
                return Ok(());
            }
            Err(_) => {}
        }
        self.go_on(env)
    }

    /// 기다리게 한 말이 있으면 더 기다리지 않고 넣는다. 마이크를 다시 누르거나, 키를 누르거나, 키보드가 닫히면 뒤에 넣을 때가 없다.
    fn give_in(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error> {
        if !self.session().waits() {
            return Ok(());
        }
        // 앱이 멈춰 있으면 읽을 때마다 오래 기다리므로 한 번만 읽어 본다. 고른 글을 풀라는 말은 고를 때 이미 이어 보냈다.
        let mut before = self.near(env)?;
        if before.is_some() && self.session().left.is_some() {
            self.release(env)?;
            before = self.near(env)?;
        }
        self.resume(env, before.as_deref())
    }

    /// 읽은 커서 앞의 글 `before`로 바꾼 글이 들어갔는지 정하고, 기다리던 글을 넣는다. 그사이에 칸을 비웠거나 커서를 옮겼으면 앞뒤를 다시 읽는다.
    fn resume(&mut self, env: &mut Self::Env<'_>, before: Option<&str>) -> Result<(), Self::Error> {
        let session = self.session();
        session.make_sure(before);
        session.stop_waiting();
        if let Some(typing) = &mut session.typing {
            typing.let_go();
            // 읽지 못했으면 커서가 그대로 있는 것으로 본다.
            if before.is_some() && typing.needs_look() {
                session.stale |= typing.has_left(before);
            }
        }
        self.look_around(env)?;
        self.go_on(env)
    }

    /// 자주 쓰는 글을 넣는 동안 기다리던 글을 넣는다.
    fn go_on(&mut self, env: &mut Self::Env<'_>) -> Result<(), Self::Error> {
        let edits = self.session().typing.as_mut().map(Typing::go_on).unwrap_or_default();
        self.write(env, edits)?;
        self.show_undo();
        Ok(())
    }
}
