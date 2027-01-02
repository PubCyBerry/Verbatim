//! 입력란에서 우리가 맡은 글을 있어야 할 글과 맞춘다.
//!
//! 보낸 글은 들어간 글이 아니다. 앱이 입력란을 다시 여는 사이에 보낸 글은 버려지고, 답하지 않는 앱에서는 들어갔는지 알 수 없다. 그래서 읽어서 확인한
//! 글과 보내기만 한 글을 나누어 기억하고, 고치기 전에 읽어 어느 것이 있는지 본다. 읽지 못하면 이미 보낸 글을 다시 보내지 않는다.
//!
//! 연결이 이어져 있으면 보낸 글은 버려지지 않는다. 그때 옛 글이 보이면 앱이 늦게 반영하는 것이거나 사용자가 바꾼 것이다. 버려진 것으로 보고 다시 쓰는 것은
//! 입력란이 다시 열렸을 때뿐이다.

use std::{
    collections::{HashSet, VecDeque},
    ops::Range,
};

use super::{
    BEFORE, Edit,
    pen::{Line, SLOW},
    swap::{Paper, Seen, ending},
};

/// 읽지 못한 채 이만큼(ms) 지나면 이어지는 뒷부분만 더한다.
pub const PATIENCE: u64 = 1500;
/// 보낸 글이 읽히기를 기다리는 시간(ms)과, 그동안 다시 읽는 간격.
const GRACE: u64 = 500;
const AGAIN: u64 = 60;
/// 늦게 반영하는 앱에서 그동안 칠 수 있는 글자의 수.
const TYPED: usize = 4;
/// 커서 알림이 늦게 오는 시간(ms).
const LATE: u64 = 250;
/// 버려진 같은 글을 다시 쓰는 횟수. 글이 바뀔 때마다 다시 열며 친 글을 되돌리는 칸에서는 버려진 것과 가릴 수 없다.
const MOST: u8 = 2;
/// 글을 이만큼 고르지 못했으면, 고르라는 말을 따르지 않는 앱으로 보고 지우고 나서 넣는다.
const MISSES: u8 = 2;

/// 기억하는 옛 글의 수.
const PAST: usize = 8;

/// 입력란을 읽은 결과.
#[derive(Clone, Copy, Debug)]
pub enum Read<'a> {
    There {
        /// 커서 앞의 글. [`Patch::reach`]만큼 읽는다.
        before: &'a str,
        /// 커서 뒤의 글. 모르면 비어 있다.
        after: &'a str,
        /// 고른 글의 처음과 끝. 커서는 그 끝이다.
        selected: Option<[i32; 2]>,
    },
    /// 답하지 않는다. 다시 여는 중이거나 멈춘 것이다.
    Late,
    /// 글을 알려 주지 않는 앱이다.
    Hidden,
}

/// 입력란에 할 일. 길이는 UTF-16 단위다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Keep,
    /// 이 시각이나 입력란이 바뀐 것을 알았을 때 다시 부른다.
    Wait(u64),
    /// 밑줄 친 글을 `text`로 바꾼다. `joins`가 거짓이면 밑줄 친 글이 없으므로 커서에 더한다. 끝의 `soft`바이트에 밑줄을 친다.
    Type {
        text: String,
        soft: usize,
        joins: bool,
    },
    /// 커서 앞의 `over`를 `text`로 바꾼다. `picks`면 골라서 한 번에 바꾸고, 아니면 지우고 나서 넣는다.
    Change {
        over: usize,
        text: String,
        soft: usize,
        picks: bool,
    },
    /// 읽지 못한 채 커서에 더한다. 앞의 글은 밑줄만 풀고 그대로 둔다.
    Add {
        text: String,
        soft: usize,
    },
    /// 글은 그대로 두고 밑줄만 푼다. 두면 다음에 치는 글자가 덮는다.
    Finish,
    /// 우리가 고른 채 남은 글을 푼다. 두면 다음에 치는 글자가 덮는다.
    Release,
}

/// 보냈지만 들어갔는지 모르는 것과, 그것을 보내기 전에 입력란이 다시 열렸는지 여부.
///
/// 연결이 끊기면 다시 열릴 때까지 보낸 것이 모두 버려진다. 그래서 한 연결로 보낸 것은 앞에서부터 몇 개만 들어간다.
type Posted = (Sent, bool);

/// 보낸 것.
#[derive(Clone, PartialEq, Eq)]
enum Sent {
    /// 우리가 맡은 글 전체가 이것이 된다.
    Whole(String),
    /// 그때 있던 글의 뒤에 붙는다.
    Tail(String),
}

/// 우리가 맡은 글.
#[derive(Clone, Default)]
pub struct Patch {
    /// 그 앞에 있는 글. [`BEFORE`]까지다. 아직 읽지 못했으면 `None`.
    ahead: Option<String>,
    /// 그것을 읽을 때 커서 뒤에 있던 글.
    trail: String,
    /// 앞서 두고 온 글이 확인한 대로 있으면 그 앞에 있을 글. 커서가 옮겨졌을 수 있어, 더한 글이 들어갔는지 헷갈릴 때만 쓴다.
    hint: Option<String>,
    /// 읽어서 확인한 마지막 글.
    sure: String,
    /// 그 전에 확인한 글. 오래된 것부터 [`PAST`]개까지 있다. 화면을 돌릴 때 앱이 옛 글을 옮기기도 한다.
    past: VecDeque<String>,
    /// 그 뒤에 보낸 글. 오래된 것부터 있다.
    sent: Vec<Posted>,
    /// 보낸 것이 모두 들어갔을 때의 글과, 마지막으로 보냈거나 커서가 옮겨진 시각.
    last: String,
    at: u64,
    /// 마지막으로 보낸 때 있어야 했던 글. 자리를 떠나면 여기까지는 다시 쓰지 않는다.
    meant: String,
    /// `last`에서 밑줄 친 글이 시작하는 바이트. 밑줄이 없거나 풀렸을 수 있으면 `None`.
    under: Option<usize>,
    /// 마지막으로 보낼 때의 `under`. 밑줄이 풀린 뒤에도, 앱이 화면을 돌리며 옮기지 않은 글이 어디부터인지 안다.
    edge: Option<usize>,
    /// 입력란에 밑줄이 남아 있을 수 있는지 여부. 풀렸다는 알림은 늦게 온 것일 수 있다.
    marked: bool,
    /// 보낸 뒤에 입력란이 다시 열렸는지 여부. 그래야 보낸 글이 버려질 수 있다.
    reopened: bool,
    /// 마지막으로 보낸 뒤에 입력란이 다시 열렸는지 여부.
    parted: bool,
    /// 보낸 뒤에 커서가 옮겨졌는지 여부.
    moved: bool,
    /// 화면을 돌려 새로 열린, 받아쓰던 칸인지 여부. 앱이 확인한 글까지 옮기지 않았을 수 있다.
    turned: bool,
    /// 밑줄 친 글을 보냈지만, 밑줄이 있다는 커서 알림이 아직 오지 않은 수.
    owed: u32,
    /// 우리가 마지막으로 고르려 한 글의 처음과 끝. 그 직후에 연결이 끊기면 고른 채 남으므로, 사용자가 고른 글과 자리로 가린다.
    picked: Option<[i32; 2]>,
    /// 정리한 글로 바꾸다가 고른 글이 골라진 채 남았을 수 있는지 여부.
    held: bool,
    /// 사용자가 글을 골라 두었는지 여부.
    chosen: bool,
    /// 말하기 전에 사용자가 골라 두어, 처음 한 말로 바꿀 범위. 말이 들어가면 잊는다.
    over: Option<[i32; 2]>,
    /// 손으로 친 글자를 넣을 차례인지 여부. 글자는 고른 글을 바꾼다.
    fresh: bool,
    /// 앱이 입력란을 다시 연 적이 있는지 여부. 글이 바뀔 때마다 다시 여는 앱이면 나누어 보낸 것의 뒤가 버려진다.
    restless: bool,
    /// 다른 자리에 두고 온 글. 있어야 할 글에서 이만큼은 다시 쓰지 않는다.
    gone: String,
    lost: u8,
    misses: u8,
    late: Option<u64>,
    /// 손으로 친 것이라 읽을 때까지 기다리지 않는지 여부.
    urgent: bool,
}

impl Patch {
    /// 입력란의 글이 `want`가 되게 할 일. 끝의 `soft`바이트는 아직 바뀔 수 있는 글이다.
    ///
    /// 말하거나 친 글이 바뀌었을 때, 입력란이 다시 열렸을 때, 커서가 옮겨졌을 때, 기다리던 때가 되었을 때 모두 이것을 부른다. 한 일은
    /// [`Self::sent`]로 알린다.
    pub fn settle(&mut self, want: &str, soft: usize, read: Read, now: u64) -> Step {
        if let Some(step) = self.place(want, soft, read, now) {
            return step;
        }
        // 여기서부터는 새 자리다.
        self.gone += &self.meant;
        self.ahead = None;
        self.start_over();
        self.place(want, soft, read, now).unwrap_or(Step::Keep)
    }

    /// [`Self::settle`]과 같고, 우리 글이 커서 앞에 없으면 `None`이다. 사용자가 커서를 옮겼거나 글을 보냈거나, 앱이 글을 바꿨다.
    fn place(&mut self, want: &str, soft: usize, read: Read, now: u64) -> Option<Step> {
        let (range, behind) = (rest_of(&self.gone, want), want.len());
        let soft = soft.saturating_sub(behind - range.end).min(range.len());
        let rest = &want[range];
        let (head, after, selected) = match read {
            Read::There { before, after, selected } => (before, after, selected),
            Read::Late => return Some(self.wait(rest, soft, now)),
            Read::Hidden => {
                if self.chosen {
                    return Some(Step::Keep);
                }
                // 밑줄이 없는 글이 바뀌었으면 고칠 수 없다. 그 글은 두고, 보내지 않은 것만 이어서 적는다.
                return self.join(&self.last, rest, soft);
            }
        };
        self.late = None;
        // 늦게 반영하는 앱에서는 방금 보낸 것이나 옮긴 커서가 아직 보이지 않는다.
        let quiet = now >= self.at + GRACE;
        let settled = self.sent.is_empty() || self.turned || quiet;
        // 풀렸다는 알림은 오지 않을 수도 있다.
        if let Some([start, end]) = selected.filter(|range| self.may_replace(*range)) {
            if rest.is_empty() {
                return Some(Step::Keep);
            }
            if !self.sent.is_empty() && !settled {
                return Some(Step::Wait(now + AGAIN));
            }
            // 고른 글을 바꾼다. 바꾸다가 끊겼으면 아직 그대로 골라져 있으므로 다시 한다.
            let mut left = usize::try_from(end - start).unwrap_or_default();
            let inside = |(_, c): &(usize, char)| left.checked_sub(c.len_utf16()).map(|rest| left = rest).is_some();
            let from = head.char_indices().rev().take_while(inside).last().map_or(head.len(), |(at, _)| at);
            self.start_over();
            (self.ahead, self.trail, self.over) = (Some(near(&head[..from]).to_owned()), after.to_owned(), selected);
            return self.join("", rest, soft);
        }
        self.chosen &= selected.is_some() || !quiet;
        if selected.is_some() || self.chosen {
            // 사용자가 고른 글은 건드리지 않는다.
            let ours = selected.is_some() && selected == self.picked;
            return Some(if ours && settled { Step::Release } else { Step::Wait(now + GRACE) });
        }
        if self.ahead.is_none() && self.hint.as_ref().is_some_and(|hint| head.ends_with(hint.as_str())) {
            // 더한 글은 하나도 들어가지 않았다.
            (self.ahead, self.trail) = (Some(near(head).to_owned()), after.to_owned());
        }
        let mut found = self.landed(head, self.sent.len(), &mut HashSet::new());
        if let Some(before) = self.typed_ahead(head).filter(|_| found.is_none()) {
            self.ahead = Some(near(before).to_owned());
            found = Some((self.last.clone(), self.last.len()));
        }
        if found.is_none() && settled && self.is_adrift(head) {
            // 답하지 않는 사이에 사용자가 칸을 비웠고, 그 뒤에 더한 글만 있다.
            let gone = self.last.len() - head.len();
            self.gone += &self.last[..gone];
            (self.under, self.edge) = (self.under.and_then(|at| at.checked_sub(gone)), None);
            (self.sure, self.last, self.ahead) = (head.to_owned(), head.to_owned(), Some(String::new()));
            self.past.clear();
            self.sent.clear();
            return self.place(want, soft, read, now);
        }
        let landed = found.as_ref().is_some_and(|(text, _)| *text == self.last);
        if !landed && !settled {
            return Some(Step::Wait(now + AGAIN));
        }
        // 커서가 옮겨졌으면 우리 글의 가운데일 수 있다. 확인한 글이 있던 칸이나 말을 마친 칸이 비었으면 사용자가 보낸 것이다.
        // 빈 칸은 사용자가 보낸 것으로 본다. 화면을 돌린 칸에서는 밑줄 친 글이나 아직 확인하지 못한 글이 없어졌을 수도 있다.
        let sent = head.is_empty() && !(self.turned && (self.sure.is_empty() || self.edge.is_some()));
        let lost = (self.turned || self.reopened && !self.moved) && !sent && !self.is_behind(head, after);
        let (text, length) = found.filter(|_| landed || lost)?;
        let (before, there) = head.split_at(head.len() - length);
        if self.ahead.is_none() {
            (self.ahead, self.trail) = (Some(near(before).to_owned()), after.to_owned());
        }
        self.lost = if landed { 0 } else { self.lost + u8::from(self.last == rest) };
        if !landed {
            (self.under, self.edge) = (None, None);
        }
        if self.sure != text {
            self.past.push_back(std::mem::replace(&mut self.sure, text));
            if self.past.len() > PAST {
                self.past.pop_front();
            }
        }
        (self.reopened, self.moved, self.turned) = (false, false, false);
        // 말이 들어갔으면 그 뒤에 고른 글은 말하기 전에 골라 둔 것이 아니다.
        if !self.sure.is_empty() {
            (self.fresh, self.over) = (false, None);
        }
        // 고른 뒤에 넣은 글이 보이면 고른 것은 풀렸다. 그 뒤에 같은 자리를 고른 것은 사용자다.
        let put = landed && matches!(self.sent.last(), Some((Sent::Whole(text), _)) if *text == self.last);
        self.picked.take_if(|_| quiet || put);
        self.sent.clear();
        self.last.clone_from(&self.sure);
        if self.lost > MOST {
            return Some(Step::Keep);
        }
        if let Some(step) = self.join(&self.sure, rest, soft) {
            return Some(step);
        }
        let picks = self.misses < MISSES;
        if !picks && !quiet {
            // 지우기는 커서가 거기 있는지 확인하며 할 수 없다.
            return Some(Step::Wait(now + AGAIN));
        }
        // 바뀔 수 있는 글은 모두 밑줄을 친다. 앱이 화면을 돌리며 밑줄 친 글을 잃으면 그 앞까지 그대로 남는다.
        let same = common(&self.sure, rest).min(rest.len() - soft);
        let over = part(there, &self.sure, same);
        // 고른 채 끊기면 다음에 더하는 글이 고른 글을 덮고, 지운 뒤에 끊기면 앞부분만 남는다.
        self.post(Sent::Whole(self.sure[..same].to_owned()));
        let text = rest[same..].to_owned();
        Some(Step::Change { over: units(over), soft: self.hem(&text, soft), text, picks })
    }

    /// `step`을 입력란에 보냈다. `put`은 [`put`]의 결과다. 들어갔는지는 다음에 읽어서 안다.
    ///
    /// `cursor`는 그 전에 읽은 커서의 자리다. 모르면 `None`이다.
    pub fn sent(&mut self, step: &Step, put: Put, cursor: Option<i32>, want: &str, now: u64) {
        if let (Step::Change { over, picks: true, .. }, Some(end)) = (step, cursor) {
            self.picked = Some([end - i32::try_from(*over).unwrap_or(end), end]);
        }
        if put == Put::Missed {
            self.misses = self.misses.saturating_add(1);
            self.under = None;
            self.at = now;
            return;
        }
        let rest = rest(&self.gone, want);
        // 읽지 못했으면 밑줄 친 글만 비우고 나머지는 남길 수 있다.
        let whole = match step {
            Step::Type { text, .. } => format!("{}{text}", &self.last[..self.under.unwrap_or(self.last.len())]),
            _ => rest.to_owned(),
        };
        let (sent, under) = match step {
            Step::Keep | Step::Wait(_) | Step::Release => return,
            Step::Finish => {
                (self.marked, self.under) = (false, None);
                return;
            }
            Step::Type { text, soft, .. } | Step::Change { text, soft, .. } => {
                if *soft < text.len() && *soft > 0 {
                    // 나누어 보내는 사이에 끊기면 앞의 것만 들어간다.
                    self.post(Sent::Whole(whole[..whole.len() - soft].to_owned()));
                }
                (Sent::Whole(whole.clone()), *soft)
            }
            Step::Add { text, soft } => {
                let (firm, soft) = text.split_at(text.len() - soft);
                if !firm.is_empty() && !soft.is_empty() {
                    self.post(Sent::Tail(firm.to_owned()));
                }
                (Sent::Tail(if soft.is_empty() { firm } else { soft }.to_owned()), soft.len())
            }
        };
        let under = (under > 0).then(|| whole.len().saturating_sub(under));
        self.post(sent);
        let last_line = whole.rfind('\n').map_or(0, |at| at + 1);
        self.under = if put == Put::LastLine { under.map(|from| from.max(last_line)) } else { under };
        self.marked = under.is_some();
        // 앱이 여러 알림을 하나로 줄이기도 하므로 오래된 것은 세지 않는다.
        self.owed = u32::from(self.marked) + if now < self.at + LATE { self.owed } else { 0 };
        self.edge = self.under;
        self.at = now;
        if rest != self.meant {
            self.lost = 0;
        }
        rest.clone_into(&mut self.meant);
        self.last = whole;
    }

    fn post(&mut self, sent: Sent) {
        self.sent.push((sent, std::mem::take(&mut self.parted)));
    }

    /// 견주려고 커서 앞에서 읽을 길이(UTF-16). 줄바꿈 하나를 둘로 읽어 주는 편집기가 있다.
    pub fn reach(&self) -> usize {
        let longest = self.sent.iter().map(|(Sent::Whole(text) | Sent::Tail(text), _)| units(text)).sum::<usize>();
        BEFORE + units(&self.sure).max(units(&self.last)).max(longest) + self.last.matches('\n').count()
    }

    /// 앱이 같은 입력란을 다시 열었다.
    pub fn reopened(&mut self) {
        (self.reopened, self.parted) = (true, true);
        self.under = None;
    }

    /// 화면을 돌리지 않았는데 앱이 입력란을 다시 열었다.
    pub fn restless(&mut self) {
        self.restless = true;
    }

    /// 화면을 돌려 받아쓰던 칸이 새로 열렸다. 앱은 밑줄 친 글이나 그 전의 글만 옮겼을 수 있다. `firm`은 확정한 글이다.
    pub fn turned(&mut self, firm: &str) {
        (self.turned, self.reopened, self.parted, self.under) = (true, true, true, None);
        let above = self.edge.and_then(|edge| self.last.get(..edge)).unwrap_or_default().to_owned();
        let old = [String::new()].into_iter().chain(self.past.drain(..));
        let old = old.chain([above, firm.to_owned(), self.sure.clone()]);
        self.sent.first_mut().into_iter().for_each(|(_, parted)| *parted = true);
        self.sent = old.map(|text| (Sent::Whole(text), true)).chain(std::mem::take(&mut self.sent)).collect();
    }

    /// 새 자리를 읽을 때 바로 앞에서 친 글자가 아직 보이지 않았으면, 그 글자까지 담은 앞의 글. 늦게 반영하는 앱이 있다.
    fn typed_ahead<'a>(&self, head: &'a str) -> Option<&'a str> {
        let first = self.sure.is_empty() && !self.moved && self.last.chars().nth(1).is_some();
        let before = head.strip_suffix(self.last.as_str()).filter(|_| first)?;
        let ahead = self.ahead.as_deref()?;
        // 조합하던 끝 글자는 그사이에 바뀌었을 수 있다. 앞의 글이 없었으면 모두 그사이에 친 것이다.
        let firm = ahead.char_indices().last().map_or("", |(at, _)| &ahead[..at]);
        let after = |known: &str| match known {
            "" => Some(before),
            _ => before.rfind(known).map(|at| &before[at + known.len()..]),
        };
        let typed = after(ahead).or_else(|| after(firm))?;
        (1..=TYPED).contains(&typed.chars().count()).then_some(before)
    }

    /// 사용자가 고른 `range`를 말로 바꿔도 되는지 여부. 우리가 고른 채 남은 것이면 먼저 풀어야 한다.
    fn may_replace(&self, range: [i32; 2]) -> bool {
        let ours = self.picked == Some(range) || self.held;
        !ours && (self.fresh || self.over == Some(range))
    }

    /// 말하는 도중에 사용자가 `range`를 골랐는지 여부.
    fn is_chosen(&self, range: [i32; 2]) -> bool {
        self.picked != Some(range) && !self.held && !self.may_replace(range)
    }

    /// 입력란의 글 `text`에서 우리 글이 끝나는 곳. 같은 글이 여럿이면 뒤의 것이다.
    fn end_in<'a>(&self, text: &'a str) -> Option<&'a str> {
        let ends = text.char_indices().map(|(at, _)| at).chain([text.len()]);
        let mut heads = ends.rev().map(|at| &text[..at]);
        heads.find(|head| !self.last.is_empty() && self.stands(head, &self.last).is_some())
    }

    /// 커서나 고른 글의 끝이 밑줄 친 글 안에 있으면, 그 글을 `want`에 맞추는 일.
    fn rewrite(&self, head: &str, after: &str, want: &str, soft: usize) -> Option<Step> {
        let from = self.under?;
        let inside = |(at, c): (usize, char)| {
            let (front, back) = self.last.split_at(at + c.len_utf8());
            at >= from && head.ends_with(front) && after.starts_with(back)
        };
        self.last.char_indices().any(inside).then_some(())?;
        self.join(&self.last, rest(&self.gone, want), soft)
    }

    /// 우리가 쓴 곳에서 커서가 옮겨졌거나 밑줄이 풀렸다. 사용자가 글을 골랐으면 `chosen`이 참이다.
    ///
    /// 우리가 쓴 뒤에 오는 커서 알림으로는 부르지 않는다. 부르면 그 뒤에 버려진 글을 다시 적지 않는다.
    pub fn moved(&mut self, chosen: bool, now: u64) {
        (self.under, self.chosen, self.at) = (None, chosen, now);
        self.moved = true;
    }

    fn start_over(&mut self) {
        (self.sent, self.under, self.lost) = (Vec::new(), None, 0);
        (self.reopened, self.moved, self.turned) = (false, false, false);
        self.past.clear();
        self.sure.clear();
        self.last.clear();
        self.meant.clear();
    }

    /// 입력란에 있는 글 `old`를 밑줄 친 글만 바꾸거나 커서에 더해서 `rest`로 만드는 일. 그렇게 할 수 없으면 `None`이다.
    fn join(&self, old: &str, rest: &str, soft: usize) -> Option<Step> {
        let from = self.under.unwrap_or(old.len());
        if old == rest && (self.under.is_none() || soft == 0 && !rest.contains('\n')) {
            // 글이 그대로면 밑줄만 푼다. 다시 넣으면, 읽지 못하는 사이에 사용자가 보낸 칸에 그 글이 또 적힌다.
            return Some(if soft == 0 && self.marked { Step::Finish } else { Step::Keep });
        }
        let text = rest.strip_prefix(&old[..from])?.to_owned();
        let soft = self.hem(&text, soft);
        if old == rest && soft == text.len() {
            return Some(Step::Keep);
        }
        Some(Step::Type { text, soft, joins: self.under.is_some() })
    }

    /// `text`를 넣을 때 끝에서 밑줄을 칠 길이. `soft`는 아직 바뀔 수 있는 글의 길이다.
    ///
    /// 나누어 보낼 수 없으면 모두 밑줄을 친다. 줄바꿈을 더 세는 편집기에서는 나눈 뒤의 글이 앞의 글의 끝보다 앞에 들어간다.
    fn hem(&self, text: &str, soft: usize) -> usize {
        let soft = soft.min(text.len());
        let whole = soft > 0 && (self.restless || text[..text.len() - soft].contains('\n'));
        if whole { text.len() } else { soft }
    }

    /// 보낸 것 가운데 앞의 `count`개에서 들어간 것만 이어 커서 앞의 글 `head`가 되면, 그 글과 `head`에서의 길이. 많이 들어간 것으로 본다. `seen`은
    /// 이미 맞지 않은 것이다.
    fn landed(&self, head: &str, count: usize, seen: &mut HashSet<(usize, usize)>) -> Option<(String, usize)> {
        let whole = |text: &str| self.stands(head, text).map(|length| (text.to_owned(), length));
        if count == 0 {
            return whole(&self.sure);
        }
        if !seen.insert((count, head.len())) {
            return None;
        }
        // 한 연결로 보낸 것은 앞에서부터 몇 개만 들어간다.
        let start = self.sent[..count].iter().rposition(|(_, parted)| *parted).unwrap_or(0);
        (start..=count).rev().find_map(|end| self.chained(head, start..end, seen))
    }

    /// `sent`의 `range`가 모두 들어갔으면 [`Self::landed`]와 같은 것.
    fn chained(&self, head: &str, range: Range<usize>, seen: &mut HashSet<(usize, usize)>) -> Option<(String, usize)> {
        let Some((last, _)) = self.sent[range.clone()].last() else { return self.landed(head, range.start, seen) };
        match last {
            Sent::Whole(text) => self.stands(head, text).map(|length| (text.to_owned(), length)),
            Sent::Tail(tail) => {
                let there = tail_of(head, tail)?;
                let left = &head[..head.len() - there.len()];
                let (text, length) = self.chained(left, range.start..range.end - 1, seen)?;
                Some((text + tail, length + there.len()))
            }
        }
    }

    /// 마지막으로 보낸 글의 앞이나 가운데에 커서가 있는지 여부. `head`와 `after`는 커서의 앞과 뒤의 글이다.
    fn is_behind(&self, head: &str, after: &str) -> bool {
        // 마지막에 보낸 글이 들어가지 않았으면 그 전의 글이 있다.
        [&self.last, &self.sure].into_iter().any(|text| {
            !head.ends_with(text.as_str())
                && text.char_indices().any(|(at, _)| {
                    let (front, back) = text.split_at(at);
                    // 처음부터 뒤에 있던 글이 우연히 같은 글로 시작할 수도 있다.
                    let rest = after.strip_prefix(back).filter(|rest| rest.starts_with(self.trail.as_str()));
                    let long = at > 0 || back.chars().nth(1).is_some() || rest == Some(self.trail.as_str());
                    head.ends_with(front) && rest.is_some() && long
                })
        })
    }

    /// `head`가 읽지 못한 채 더한 글뿐인지 여부.
    fn is_adrift(&self, head: &str) -> bool {
        let tails = self.sent.iter().rev().map_while(|(sent, _)| match sent {
            Sent::Tail(text) => Some(text.len()),
            Sent::Whole(_) => None,
        });
        !head.is_empty() && self.last.ends_with(head) && head.len() <= tails.sum()
    }

    /// 커서 앞의 글 `head`가 우리의 앞 글과 `text`로 끝나면, `head`에서 `text`의 길이.
    fn stands(&self, head: &str, text: &str) -> Option<usize> {
        let there = tail_of(head, text)?.len();
        let before = &head[..head.len() - there];
        let Some(ahead) = &self.ahead else { return Some(there) };
        // 짧게 읽은 것은 입력란의 처음부터 읽은 것이다.
        let whole = units(ahead) < BEFORE;
        let fits = if whole { before == ahead } else { before.ends_with(ahead.as_str()) };
        // 앱이 긴 글의 일부만 알려 주면 겹치는 만큼만 견준다.
        (fits || !before.is_empty() && there > 0 && ahead.ends_with(before)).then_some(there)
    }

    fn wait(&mut self, rest: &str, soft: usize, now: u64) -> Step {
        let until = *self.late.get_or_insert(now) + PATIENCE;
        if rest == self.last && (soft > 0 || !self.marked) {
            // 보내기만 한 글은 들어갔는지 나중에 읽어 본다.
            return if self.sent.is_empty() { Step::Keep } else { Step::Wait(now + GRACE) };
        }
        // 고른 채 끊겨 남았을 수 있다. 읽지 않고 쓰면 고른 글을 덮는다.
        let safe = self.picked.is_none() && !self.held;
        if !self.reopened && !self.moved && !self.chosen && safe {
            if let Some(tail) = rest.strip_prefix(self.last.as_str()).filter(|tail| !tail.is_empty()) {
                // 이어지는 글은 기다리지 않고 더한다. 사용자가 보낸 칸이면 앞의 글을 함께 적지 않아야 한다.
                return Step::Add { soft: self.hem(tail, soft), text: tail.to_owned() };
            }
            if let Some(from) = self.under {
                // 밑줄 친 글은 읽지 않고도 비울 수 있다. 손으로 친 글자는 기다리지 않고 보인다.
                let firm = &self.last[..from];
                let text = match rest.strip_prefix(firm) {
                    Some(text) if self.urgent || text.is_empty() => Some(text),
                    None if firm.starts_with(rest) => Some(""),
                    _ => None,
                };
                if let Some(text) = text.filter(|text| **text != self.last[from..] || soft == 0) {
                    return Step::Type { text: text.to_owned(), soft: self.hem(text, soft), joins: true };
                }
            }
        }
        if rest == self.last {
            // 밑줄을 푸는 것은 글이 없는 칸에 해도 아무것도 적히지 않는다. 두면 지우기 키가 밑줄 친 글의 앞을 지운다.
            return Step::Finish;
        }
        match rest.strip_prefix(self.last.as_str()) {
            // 받아쓰던 칸인지 모르면(`moved`) 읽을 수 있을 때까지 아무것도 적지 않는다.
            Some(tail) if now >= until && !self.chosen && !self.moved && safe && !tail.is_empty() => {
                Step::Add { text: tail.to_owned(), soft: 0 }
            }
            // 이어지지 않는 글은 읽을 수 있을 때까지 둔다. 처음부터 쓰면 두 번 적힌다.
            _ => Step::Wait(now + if now < until { AGAIN } else { GRACE }),
        }
    }
}

/// [`put`]의 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    Whole,
    /// 보냈고, 줄바꿈을 더 세는 편집기라 밑줄은 마지막 줄에만 두었다.
    LastLine,
    /// 바꿀 글을 고르지 못해 보내지 않았다.
    Missed,
}

/// `step`을 한다. `seen`은 [`Patch::settle`]에 준 글을 읽은 것이고, 글을 고를 때 쓴다.
pub fn put<L: Line + Paper<Error = <L as Line>::Error>>(
    line: &mut L,
    step: &Step,
    seen: Option<&Seen>,
) -> Result<Put, <L as Line>::Error> {
    let (text, soft) = match step {
        Step::Keep | Step::Wait(_) => return Ok(Put::Whole),
        Step::Release => {
            if let Some(seen) = seen {
                line.select([seen.cursor(); 2])?;
            }
            return Ok(Put::Whole);
        }
        Step::Finish => {
            Line::finish(line)?;
            return Ok(Put::Whole);
        }
        Step::Add { text, soft } => {
            Line::finish(line)?;
            (text, *soft)
        }
        Step::Type { text, soft, joins } => {
            if !joins {
                // 앱이 풀지 않은 밑줄이 남아 있으면 넣는 글이 그것을 덮는다.
                Line::finish(line)?;
            }
            (text, *soft)
        }
        Step::Change { over, text, soft, picks } => {
            // 밑줄 친 글이 있으면 고른 글이 아니라 그 글을 덮는 앱이 있다.
            Line::finish(line)?;
            if !picks {
                Line::delete(line, *over)?;
            } else if !seen.map_or(Ok(false), |seen| pick(line, seen, *over))? {
                return Ok(Put::Missed);
            }
            (text, *soft)
        }
    };
    let (firm, hem) = text.split_at(text.len() - soft);
    if matches!(step, Step::Change { picks: true, .. }) && (!firm.is_empty() || hem.is_empty()) {
        Paper::commit(line, firm)?;
    } else if !firm.is_empty() || hem.is_empty() && matches!(step, Step::Type { .. }) {
        Line::commit(line, firm)?;
    }
    if !hem.is_empty() {
        Line::compose(line, hem)?;
    }
    if text.contains('\n') {
        // 줄바꿈을 더 세는 편집기는 커서를 글의 끝보다 앞에 둔다.
        Paper::end(line)?;
        if hem.is_empty() {
            line.reach_end(text)?;
        } else if hem.contains('\n') && line.underline_last_line(hem)? {
            return Ok(Put::LastLine);
        }
    }
    Ok(Put::Whole)
}

/// 커서 앞의 `over`를 고른다. 고르지 못했으면 커서를 되돌려 둔다.
fn pick<P: Paper>(paper: &mut P, seen: &Seen, over: usize) -> Result<bool, P::Error> {
    let (all, end) = (seen.at(0), seen.cursor());
    let start = end - i32::try_from(over).unwrap_or(end);
    paper.select([start, end])?;
    // 묶은 일을 끝날 때 몰아서 하는 앱이 있어, 끝내고 읽는다.
    paper.end()?;
    let picked = paper.seen()? == Seen::new(&seen.text(), all, start - all, end - all);
    if !picked {
        // 늦게 반영하는 앱이면 골라진 채 남는다.
        paper.select([end; 2])?;
    }
    Ok(picked)
}

/// `want`에서 두고 온 글 `gone`의 뒤. 그사이에 띄어쓰기나 부호가 바뀌었을 수 있어 글자의 수로 센다.
fn rest_of(gone: &str, want: &str) -> Range<usize> {
    let same = common(gone, want);
    // 말하는 동안 친 글자는 말이 이어지면 그 뒤로 옮겨진다.
    if let Some(rest) = want[same..].strip_suffix(&gone[same..]) {
        return same..same + rest.len();
    }
    let mut letters = want.char_indices().filter(|(_, c)| c.is_alphanumeric());
    let start = match self::letters(gone).checked_sub(1) {
        Some(last) => letters.nth(last).map_or(want.len(), |(at, c)| at + c.len_utf8()),
        None => 0,
    };
    start..want.len()
}

fn rest<'a>(gone: &str, want: &'a str) -> &'a str {
    &want[rest_of(gone, want)]
}

/// `head`가 `text`로 끝나면 그 부분. 앱이 줄바꿈을 더 세거나, 대문자나 다른 부호로 바꿔 보여 줄 수 있다.
fn tail_of<'a>(head: &'a str, text: &str) -> Option<&'a str> {
    if text.is_empty() {
        return Some("");
    }
    let alike = |a: char, b: char| {
        let plain = |c: char| !c.is_alphanumeric() && c != '\n';
        a == b || plain(a) && plain(b) || a.to_lowercase().eq(b.to_lowercase())
    };
    ending(head, text).or_else(|| {
        let at = head.char_indices().rev().nth(text.chars().count() - 1)?.0;
        head[at..].chars().zip(text.chars()).all(|(a, b)| alike(a, b)).then(|| &head[at..])
    })
}

/// `text`가 입력란에 `there`로 있을 때, `text`의 `from`부터에 해당하는 부분.
fn part<'a>(there: &'a str, text: &str, from: usize) -> &'a str {
    ending(there, &text[from..]).unwrap_or_else(|| {
        let skipped = text[..from].chars().count();
        there.char_indices().nth(skipped).map_or("", |(at, _)| &there[at..])
    })
}

/// 고른 글의 처음과 끝. 고르지 않았으면 `None`이다.
pub fn selected(seen: &Seen) -> Option<[i32; 2]> {
    let selected = seen.selected();
    (selected[0] != selected[1]).then_some(selected)
}

/// 읽은 글에서 커서의 앞.
pub fn head(seen: &Seen) -> String {
    let count = usize::try_from(seen.cursor() - seen.at(0)).unwrap_or_default();
    String::from_utf16_lossy(&seen.text().encode_utf16().take(count).collect::<Vec<_>>())
}

/// 읽은 글에서 커서의 뒤.
pub fn tail(seen: &Seen) -> String {
    let count = usize::try_from(seen.cursor() - seen.at(0)).unwrap_or_default();
    String::from_utf16_lossy(&seen.text().encode_utf16().skip(count).collect::<Vec<_>>())
}

/// `text`의 끝에서 [`BEFORE`]까지.
fn near(text: &str) -> &str {
    let mut left = BEFORE;
    let fits = |(_, c): &(usize, char)| left.checked_sub(c.len_utf16()).map(|rest| left = rest).is_some();
    text.char_indices().rev().take_while(fits).last().map_or("", |(at, _)| &text[at..])
}

/// 앞에서부터 같은 바이트의 수.
fn common(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum()
}

/// `pieces`가 이어진 글에서 `sent`까지 보냈을 때, 아직 보내지 않은 조각마다 `true`. 일부만 보낸 조각은 보낸 것으로 본다.
///
/// 말하는 동안 친 글자는 말의 뒤로 옮겨지므로, 보낸 글의 맨 앞이 뒤의 조각일 수 있다.
pub fn unsent(pieces: &[&str], sent: &str) -> Vec<bool> {
    let bare = |text: &str| text.chars().filter(|c| !c.is_whitespace() && !".,。".contains(*c)).collect::<String>();
    let pieces: Vec<String> = pieces.iter().map(|piece| bare(piece)).collect();
    let sent = bare(sent);
    let mut left = sent.as_str();
    let mut new = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let mut behind = pieces[i + 1..].iter().filter(|piece| !piece.is_empty());
        let moved = common(piece, left) == 0 && behind.clone().any(|piece| left.starts_with(piece.as_str()));
        // 중간 결과는 최종 글과 적어도 한 글자는 같다.
        if left.is_empty() || moved || !piece.is_empty() && !piece.chars().any(|c| left.contains(c)) {
            new.push(true);
            continue;
        }
        new.push(false);
        // 다음 조각의 앞부분만 보냈을 수도 있다. 그 뒤에 친 글자는 그 조각에 붙는다.
        // 이 조각에도 있는 글자면 이 조각의 끝이다.
        let ends = |next: &str| {
            let mut tails = left.char_indices().map(|(at, _)| at);
            tails.find(|at| next.starts_with(&left[*at..]) && !piece.contains(&left[*at..]))
        };
        let next = behind.next().and_then(|next| left.find(next.as_str()).or_else(|| ends(next)));
        let next = next.filter(|at| *at > 0);
        let whole = left.char_indices().nth(piece.chars().count()).map_or(left.len(), |(at, _)| at);
        left = &left[if left.starts_with(piece.as_str()) { whole } else { next.unwrap_or(whole) }..];
    }
    new
}

/// 띄어쓰기와 부호를 뺀 글자의 수.
fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

fn offset(text: &str) -> i32 {
    i32::try_from(units(text)).unwrap_or(i32::MAX)
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// 말한 글을 입력란에 둔다. 있어야 할 글을 기억하고 [`Patch`]로 맞춘다.
#[derive(Clone, Default)]
pub struct Desk {
    /// 있어야 할 글. 확정한 것과 아직 바뀔 수 있는 것.
    firm: String,
    soft: String,
    patch: Patch,
    /// 다시 맞춰 볼 시각.
    due: Option<u64>,
    /// 밑줄 친 글이 자판이 조합하는 글자뿐인지 여부.
    hand: bool,
    /// 우리가 밑줄을 푼 뒤로 자판이 조합하는 글자에 밑줄이 없는지 여부.
    bare: bool,
    /// 확정한 글이 한 번에 늘어난 만큼씩 나뉘는 곳.
    starts: Vec<usize>,
    /// 받아쓰던 칸인지 아직 모르는지 여부.
    strays: bool,
    /// 글을 알려 주지 않는 앱인지 여부.
    hidden: bool,
    /// 이 칸의 글을 읽은 적이 있는지 여부. 그러면 바로 온 빈 답은 연결이 끊긴 것이다.
    readable: bool,
    /// 들은 말이 아직 다 들어가지 않았는지 여부. 저절로 정리한 글만 남았으면 거짓이다.
    heard: bool,
    /// 둔 글에서 지웠지만 입력란에는 아직 하지 못한 지우기 키의 수.
    erased: usize,
}

/// [`Desk::sync`]의 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synced {
    /// 우리 글이 커서 앞에 있다.
    Here,
    /// 읽지 못했거나, 보낸 것이 아직 보이지 않는다.
    Unsure,
    /// 우리 글이 커서 앞에 없다.
    Gone,
}

impl Desk {
    /// 커서 앞에 `firm`과 밑줄 친 `soft`가 있는 것으로 보고 이어 간다.
    pub fn resume(&mut self, firm: &str, soft: &str) {
        let whole = format!("{firm}{soft}");
        let known = self.patch.ahead.as_ref().filter(|_| self.patch.sent.is_empty() && whole.is_empty());
        // 바꿀 수 있는 글이 그대로면 밑줄이 풀린 것도 그대로다.
        let loose = self.patch.under.is_none() && self.patch.last.ends_with(soft);
        let loose = !soft.is_empty() && (loose || std::mem::take(&mut self.bare));
        let hint = known.map(|ahead| near(&format!("{ahead}{}", self.patch.sure)).to_owned());
        // 자판이 조합하는 글자의 밑줄은 자판이 바꾼다.
        let marked = self.patch.marked && !self.hand;
        self.patch = Patch {
            sure: whole.clone(),
            last: whole.clone(),
            meant: whole,
            under: (!soft.is_empty() && !loose).then_some(firm.len()),
            marked: marked || !soft.is_empty(),
            misses: self.patch.misses,
            edge: (!soft.is_empty()).then_some(firm.len()),
            restless: self.patch.restless,
            hint: hint.filter(|hint| !hint.is_empty()),
            // 고른 채 남은 글은 자리를 떠난 뒤에도 풀어야 한다.
            picked: self.patch.picked,
            held: self.patch.held,
            fresh: self.patch.fresh,
            over: self.patch.over,
            ..Patch::default()
        };
        (self.firm, self.soft, self.due, self.hand) = (firm.to_owned(), soft.to_owned(), None, false);
        self.starts.clear();
    }

    /// 밑줄만 푼 글은 아직 바뀔 수 있다. `composed`는 확정하지 않은 글이다.
    pub fn reopen_soft(&mut self, composed: &str) {
        if self.soft.is_empty()
            && !composed.is_empty()
            && let Some(firm) = self.firm.strip_suffix(composed)
        {
            self.firm.truncate(firm.len());
            self.starts.retain(|start| *start < self.firm.len());
            composed.clone_into(&mut self.soft);
        }
    }

    /// 자판이 조합을 마쳤다. 받아쓰는 글에 없는, 조합하던 글자를 확정한다.
    pub fn settle_hand(&mut self, composed: &str) {
        if composed.is_empty() && !self.soft.is_empty() {
            self.edit(Edit::Settle);
        }
    }

    /// 둔 글을 그대로 두고 잊는다. 들어가지 않은 글도 더 넣지 않는다.
    pub fn leave(&mut self) {
        let hand = self.patch.urgent;
        self.resume("", "");
        self.patch.fresh = hand;
    }

    /// `range`를 골라 둔 채 말하기 시작한다.
    pub fn start(&mut self, range: [i32; 2]) {
        self.patch.over = Some(range);
    }

    pub fn is_held(&self) -> bool {
        self.patch.held
    }

    /// 정리한 글로 바꾸다가 입력란이 다시 열려, 바꿀 글이 골라진 채 남았을 수 있는지 알린다. 그동안은 읽지 않고 쓰지 않는다. 답만 늦은
    /// 것이면 풀라는 말을 이미 이어 보냈으므로 써도 된다.
    pub fn hold(&mut self, holds: bool) {
        self.patch.held = holds;
    }

    /// 앞의 칸에 둔 글을 모두 잊는다. 아직 들어가지 않은 말은 앱의 기록에만 남는다.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// 글을 두지 않은 새것. 고른 채 남은 글은 이어서 안다.
    pub fn rest(&self) -> Self {
        let Patch { picked, held, over, .. } = self.patch;
        let patch = Patch { picked, held, over, ..Patch::default() };
        Self { patch, readable: self.readable, ..Self::default() }
    }

    /// 우리가 고른 채 끊겨 남은 글이 있으면 푼다. 자판이 입력란을 직접 고치기 전에 부른다. 두면 친 글자가 그 글을 덮는다.
    ///
    /// `types`는 곧 글자를 쓰는지 여부다. 그러면 답하지 않는 앱에서도 골라져 있는 것으로 보고 푼다.
    pub fn let_go<P: Paper>(&mut self, paper: &mut P, types: bool) -> Result<(), P::Error> {
        let Some(picked) = self.patch.picked else { return Ok(()) };
        // 답하지 않으면 그대로 골라져 있는 것으로 본다. 말을 지우는 것보다 글자의 자리가 어긋나는 것이 낫다.
        let seen = paper.seen()?;
        if seen.as_ref().map_or(types, |seen| selected(seen) == Some(picked)) {
            paper.select([picked[1]; 2])?;
        }
        // 읽지 못했으면 끊긴 연결로 보낸 것일 수 있다.
        self.patch.picked.take_if(|_| seen.is_some());
        Ok(())
    }

    /// 말하기 시작할 때나 그 뒤에 이 칸의 글을 읽었는지(`read`) 알린다.
    pub fn know(&mut self, read: bool) {
        self.readable |= read;
    }

    pub fn is_strayed(&self) -> bool {
        self.strays
    }

    /// 둔 글을 모두 보냈는지 여부. 들어갔는지는 모른다.
    pub fn is_told(&self) -> bool {
        self.patch.last == rest(&self.patch.gone, &self.want())
    }

    /// 입력란에 보낸 글이 있는지 여부.
    pub fn has_told(&self) -> bool {
        !self.patch.meant.is_empty()
    }

    /// 자판이 조합하는 글자의 밑줄이 풀렸거나(`true`), 자판이 새로 쳤는지(`false`) 알린다.
    pub fn unmark_hand(&mut self, bare: bool) {
        self.bare = bare;
    }

    /// 입력란에 보낸 글과, 확정한 글을 넣은 만큼씩 나눈 것.
    pub fn told(&self) -> (String, Vec<&str>) {
        let ends = self.starts.iter().skip(1).copied().chain([self.firm.len()]);
        let pieces = self.starts.iter().zip(ends).map(|(start, end)| &self.firm[*start..end]);
        let first = &self.firm[..self.starts.first().copied().unwrap_or(self.firm.len())];
        (format!("{}{}", self.patch.gone, self.patch.meant), [first].into_iter().chain(pieces).collect())
    }

    /// 지우기 키를 눌렀다.
    pub fn erase(&mut self) {
        self.erased += 1;
    }

    /// 커서가 둔 글을 떠났으면, 지우기 키를 지금 자리에서 할 횟수.
    pub fn take_erased(&mut self) -> usize {
        std::mem::take(&mut self.erased)
    }

    /// 밑줄 친 글이 자판이 조합하는 글자뿐이면 `true`를 준다.
    pub fn keep_hand(&mut self, hand: bool) {
        self.hand = hand;
    }

    /// 아직 들어가지 않았거나 들어갔는지 확인하지 못한 글이 있는지 여부.
    pub fn is_pending(&self) -> bool {
        // 확정한 글에 밑줄이 남아 있으면 자판이 쓰는 글자가 그 글을 덮는다.
        let marked = self.soft.is_empty() && self.patch.marked;
        // 밑줄이 조합하던 글자와 맞지 않으면, 그 글자를 바꾸는 글이 확정한 글까지 덮거나 끝의 낱자만 바꾼다.
        let marked = marked || self.is_marked_apart();
        let landed = self.patch.sent.is_empty() && self.patch.sure == rest(&self.patch.gone, &self.want());
        !self.is_empty() && (marked || !landed)
    }

    /// 친 글자를 말한 글의 뒤에 줄 세워야 하는지 여부. 답하지 않는 앱에 바로 보낸 글자는 없어져도 알 수 없다.
    pub fn must_queue(&self) -> bool {
        self.is_pending() || !self.is_empty() && self.patch.late.is_some()
    }

    /// 둔 글이 아직 들어가지 않았거나 들어갔는지 모르면 그 마지막 글자. 지우기 키는 입력란이 아니라 둔 글에서 지운다.
    pub fn last_unsure(&self) -> Option<char> {
        // 글을 알려 주지 않는 앱에서는 끝내 알 수 없으므로, 모두 보냈으면 들어간 것으로 본다.
        let told = self.hidden && self.is_told();
        self.firm.chars().chain(self.soft.chars()).last().filter(|_| !told && self.is_pending())
    }

    /// 밑줄이 바뀔 수 있는 글과 다른 자리에서 시작하는지 여부. 한 번에 바꾸느라 확정한 글에도 쳤거나, 답하지 않는 앱에 끝의 글자만 더했다.
    pub fn is_marked_apart(&self) -> bool {
        let last = self.patch.last.strip_suffix(self.soft.as_str()).filter(|_| !self.soft.is_empty());
        last.zip(self.patch.under).is_some_and(|(firm, from)| from != firm.len())
    }

    /// 밑줄을 바뀔 수 있는 글에만 둔다. 읽지 못했거나 앱이 지난 글을 주면 그대로다. 지난 커서의 자리에 치면 다음 글이 말한 글을 덮는다.
    pub fn underline_soft<L: Line>(&mut self, line: &mut L) -> Result<(), L::Error> {
        let shown = line.before(self.patch.reach())?.is_some_and(|before| before.ends_with(&self.patch.last));
        if shown && line.underline_behind(&self.soft)? {
            self.patch.under = Some(self.patch.last.len() - self.soft.len());
        }
        Ok(())
    }

    fn want(&self) -> String {
        format!("{}{}", self.firm, self.soft)
    }

    /// 말을 들었다.
    pub fn hear(&mut self) {
        self.heard = true;
    }

    /// 손으로 친 것을 바꾸는 중인지(`true`) 알린다.
    pub fn hurry(&mut self, urgent: bool) {
        self.patch.urgent = urgent;
    }

    /// 둔 글이 없는지 여부.
    pub fn is_empty(&self) -> bool {
        self.firm.is_empty() && self.soft.is_empty()
    }

    /// 앱이 같은 입력란을 다시 열었다.
    pub fn reopened(&mut self, now: u64) {
        self.patch.reopened();
        if !self.soft.is_empty() && !self.firm.is_empty() {
            // 확인한 글이어도 밑줄 친 글은 옮기지 않는 앱이 있다.
            self.patch.sent.first_mut().into_iter().for_each(|(_, parted)| *parted = true);
            let old = [self.firm.clone(), self.patch.sure.clone()].map(|text| (Sent::Whole(text), true));
            self.patch.sent.splice(0..0, old);
        }
        self.due = Some(now);
    }

    /// 화면을 돌리지 않았는데 앱이 입력란을 다시 열었다.
    pub fn restless(&mut self) {
        self.patch.restless();
    }

    /// 앱이 글은 두고 밑줄만 풀었다.
    pub fn loosened(&mut self) {
        self.patch.under = None;
    }

    /// 밑줄 친 글이 있다는 커서 알림이 왔다. 그 뒤에 밑줄이 없다고 오면 앱이 푼 것이다.
    pub fn see_mark(&mut self) {
        self.patch.owed = self.patch.owed.saturating_sub(1);
    }

    /// 방금 보내, 그 전의 커서 알림이 아직 올 수 있는지 여부.
    pub fn has_just_sent(&self, now: u64) -> bool {
        !self.patch.sent.is_empty() && self.patch.owed > 0 && now < self.patch.at + LATE
    }

    /// 새로 받아쓰기 시작한다. 아직 들어가지 않은 앞의 글은 더 바뀌지 않는다. 자판이 조합하는 글자만 바뀔 수 있다.
    pub fn close(&mut self) {
        if !self.hand {
            self.edit(Edit::Settle);
        }
    }

    /// 화면을 돌려 받아쓰던 칸이 새로 열렸다.
    pub fn turned(&mut self) {
        if !self.is_empty() {
            self.patch.turned(&self.firm);
            self.due = Some(0);
        }
    }

    /// 커서 앞의 글 `before`가 확인한 우리 글이나, 거기에서 밑줄 친 글만 없어진 것으로 끝나는지 여부. 그러면 받아쓰던 칸이다.
    pub fn is_shown(&self, before: &str) -> bool {
        let firm = self.patch.edge.and_then(|edge| self.patch.last.get(..edge)).unwrap_or_default();
        let mut texts = [firm, &self.patch.sure].into_iter().filter(|text| !text.trim().is_empty());
        self.patch.ahead.is_some() && texts.any(|text| self.patch.stands(before, text).is_some())
    }

    /// 둔 글이 들어간 것을 한 번도 확인하지 못했는지 여부.
    pub fn is_unseen(&self) -> bool {
        self.is_pending() && self.patch.sure.is_empty()
    }

    /// 커서를 둔 글의 앞이나 가운데로 옮겼는지 여부. `before`와 `after`는 커서의 앞과 뒤에서 읽은 글이다.
    pub fn is_behind(&self, before: &str, after: &str) -> bool {
        self.patch.is_behind(before, after)
    }

    /// 받아쓰던 칸인지 알 수 없는 칸이 열렸다.
    pub fn strayed(&mut self) {
        self.patch.moved = true;
        self.strays = true;
    }

    /// 커서가 옮겨졌거나 밑줄이 풀렸다.
    pub fn moved(&mut self, chosen: bool, now: u64) {
        self.patch.moved(chosen, now);
        self.due = Some(now);
    }

    pub fn next(&self) -> Option<u64> {
        self.due
    }

    /// 있어야 할 글을 바꾼다.
    pub fn edit(&mut self, edit: Edit) {
        if matches!(edit, Edit::Commit(_) | Edit::Settle) {
            self.starts.push(self.firm.len());
        }
        match edit {
            Edit::Commit(text) => {
                self.firm += &text;
                self.soft.clear();
            }
            Edit::Compose(text) => self.soft = text,
            Edit::Settle => self.firm += &std::mem::take(&mut self.soft),
            Edit::Remove(text) => {
                // 읽은 글에서 온 것이면 줄바꿈이 더 많을 수 있다.
                let same = |at: &usize| ending(&text, &self.firm[*at..]).is_some_and(|there| there.len() == text.len());
                let end = match self.firm.strip_suffix(text.as_str()) {
                    Some(rest) => Some(rest.len()),
                    None if text.contains('\n') => self.firm.char_indices().map(|(at, _)| at).find(same),
                    None => None,
                };
                if let Some(end) = end {
                    // 지운 글은 더 바라지 않으므로 보낸 글에서도 뺀다.
                    if let Some(rest) = self.patch.meant.strip_suffix(text.as_str()) {
                        self.patch.meant.truncate(rest.len());
                    }
                    self.firm.truncate(end);
                    self.starts.retain(|start| *start < end);
                }
            }
            Edit::Retake(text) => {
                // 입력란이 다시 열려 이미 확정한 것으로 둔 글이다.
                if self.soft.is_empty() && !text.is_empty() {
                    self.edit(Edit::Remove(text));
                }
                self.soft.clear();
            }
        }
    }

    /// 견주려고 커서 앞에서 읽을 길이(UTF-16).
    pub fn reach(&self) -> usize {
        self.patch.reach()
    }

    /// 말하는 도중에 사용자가 글을 골랐다. 그 글은 덮지 않는다. 더 적을 말이 있으면 고른 것을 풀고 원래 자리에 이어 적는다.
    fn spare<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        seen: Option<&Seen>,
        (before, after, range): (&str, &str, [i32; 2]),
    ) -> Result<Synced, <L as Line>::Error> {
        let (want, now) = (self.want(), line.now());
        self.due = None;
        if self.patch.urgent {
            // 손으로 친 글자는 고른 글을 바꾼다.
            return Ok(Synced::Gone);
        }
        if !self.patch.sent.is_empty() && now < self.patch.at + GRACE {
            self.due = Some(now + AGAIN);
            return Ok(Synced::Unsure);
        }
        if let Some(step) = self.patch.rewrite(before, after, &want, self.soft.len()).filter(|_| self.heard) {
            // 고른 것이 아직 바뀔 글이다. 밑줄 친 글은 고른 것과 상관없이 바뀐다.
            let done = put(line, &step, seen)?;
            self.patch.sent(&step, done, None, &want, now);
            self.heard = false;
            return Ok(Synced::Here);
        }
        let more = rest(&self.patch.gone, &want) != self.patch.last;
        self.heard &= more;
        if !self.heard {
            // 저절로 정리하는 것이면 고른 글을 풀지 않는다.
            return Ok(Synced::Here);
        }
        let whole = format!("{before}{after}");
        let end = match self.patch.end_in(&whole) {
            Some(head) => range[1] + offset(head) - offset(before),
            None => {
                // 이어 적을 자리가 없으면 고른 글의 뒤에 새로 적는다. 띄어쓰기는 거기에서 다시 정한다.
                line.select([range[1]; 2])?;
                return Ok(Synced::Gone);
            }
        };
        line.select([end; 2])?;
        self.due = Some(now + AGAIN);
        Ok(Synced::Unsure)
    }

    /// 입력란을 읽어 있어야 할 글과 맞춘다.
    ///
    /// `hears`는 듣고 있는 말이 있어 밑줄 친 글이 바뀔 수 있는지 여부다.
    pub fn sync<L: Line + Paper<Error = <L as Line>::Error>>(
        &mut self,
        line: &mut L,
        hears: bool,
    ) -> Result<Synced, <L as Line>::Error> {
        let want = self.want();
        let asked = line.now();
        let seen = line.seen()?;
        // 답하지 않는 앱이면 또 물어도 기다리기만 한다.
        let stuck = seen.is_none() && line.now() - asked > SLOW;
        let reach = self.patch.reach();
        let mut before = seen.as_ref().map(head);
        if !stuck
            && seen
                .as_ref()
                .is_none_or(|seen| seen.at(0) > 0 && before.as_ref().is_some_and(|text| units(text) < reach))
        {
            // 커서 둘레의 글만 준 앱이면 앞의 글을 더 읽는다.
            before = line.before(reach)?.or(before);
        }
        let after = seen.as_ref().map(tail).unwrap_or_default();
        let read = match &before {
            Some(before) => Read::There { before, after: &after, selected: seen.as_ref().and_then(selected) },
            None if line.is_hidden() && !self.readable => Read::Hidden,
            None => Read::Late,
        };
        self.hidden = matches!(read, Read::Hidden);
        self.readable |= matches!(read, Read::There { .. });
        self.heard |= hears;
        let now = line.now();
        if let Read::There { before, after, selected: Some(range) } = read
            && self.patch.is_chosen(range)
        {
            return self.spare(line, seen.as_ref(), (before, after, range));
        }
        let Some(step) = self.patch.place(&want, self.soft.len(), read, now) else {
            self.due = None;
            return Ok(Synced::Gone);
        };
        let waits = matches!(step, Step::Wait(_)) || before.is_none();
        self.due = match step {
            Step::Keep => None,
            Step::Wait(at) => Some(at),
            _ => (!matches!(read, Read::Hidden)).then_some(now + AGAIN),
        };
        let done = put(line, &step, seen.as_ref())?;
        self.patch.sent(&step, done, seen.as_ref().map(Seen::cursor), &want, now);
        if !waits {
            (self.erased, self.heard, self.strays) = (0, false, false);
        }
        Ok(if waits { Synced::Unsure } else { Synced::Here })
    }
}
