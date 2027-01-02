//! 입력란에서 우리가 맡은 글을 있어야 할 글과 맞춘다. 아직 앱에서 부르지 않는다(#898).
//!
//! 보낸 글은 들어간 글이 아니다. 앱이 입력란을 다시 여는 사이에 보낸 글은 버려지고, 답하지 않는 앱에서는 들어갔는지 알 수 없다. 그래서 읽어서 확인한
//! 글과 보내기만 한 글을 나누어 기억하고, 고치기 전에 읽어 어느 것이 있는지 본다. 읽지 못하면 이미 보낸 글을 다시 보내지 않는다.
//!
//! 연결이 이어져 있으면 보낸 글은 버려지지 않는다. 그때 옛 글이 보이면 앱이 늦게 반영하는 것이거나 사용자가 바꾼 것이다. 버려진 것으로 보고 다시 쓰는 것은
//! 입력란이 다시 열렸을 때뿐이다.

use std::collections::HashSet;

use super::{
    BEFORE,
    pen::Line,
    swap::{Paper, Seen, ending},
};

/// 읽지 못한 채 이만큼(ms) 지나면 이어지는 뒷부분만 더한다.
pub const PATIENCE: u64 = 1500;
/// 보낸 글이 읽히기를 기다리는 시간(ms)과, 그동안 다시 읽는 간격.
const GRACE: u64 = 500;
const AGAIN: u64 = 60;
/// 버려진 같은 글을 다시 쓰는 횟수. 글이 바뀔 때마다 다시 열며 친 글을 되돌리는 칸에서는 버려진 것과 가릴 수 없다.
const MOST: u8 = 2;
/// 글을 이만큼 고르지 못했으면, 고르라는 말을 따르지 않는 앱으로 보고 지우고 나서 넣는다.
const MISSES: u8 = 2;

/// 입력란을 읽은 결과.
#[derive(Clone, Copy, Debug)]
pub enum Read<'a> {
    There {
        /// 커서 앞의 글. [`Patch::reach`]만큼 읽는다.
        before: &'a str,
        /// 고른 글이 있는지 여부. 커서는 그 끝이다.
        selected: bool,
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
    /// 밑줄 친 글을 `text`로 바꾼다. `joins`가 거짓이면 밑줄 친 글이 없으므로 커서에 더한다. `soft`면 밑줄을 친다.
    Type {
        text: String,
        soft: bool,
        joins: bool,
    },
    /// 커서 앞의 `over`를 `text`로 바꾼다. `picks`면 골라서 한 번에 바꾸고, 아니면 지우고 나서 넣는다.
    Change {
        over: usize,
        text: String,
        soft: bool,
        picks: bool,
    },
    /// 읽지 못한 채 커서에 더한다.
    Add(String),
    /// 우리가 고른 채 남은 글을 푼다. 두면 다음에 치는 글자가 덮는다.
    Release,
}

/// 보냈지만 들어갔는지 모르는 것.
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
    /// 읽어서 확인한 마지막 글.
    sure: String,
    /// 그 뒤에 보낸 글. 오래된 것부터 있다.
    sent: Vec<Sent>,
    /// 보낸 것이 모두 들어갔을 때의 글과, 마지막으로 보냈거나 커서가 옮겨진 시각.
    last: String,
    at: u64,
    /// 마지막으로 보낸 때 있어야 했던 글. 자리를 떠나면 여기까지는 다시 쓰지 않는다.
    meant: String,
    /// `last`에서 밑줄 친 글이 시작하는 바이트. 밑줄이 없거나 풀렸을 수 있으면 `None`.
    under: Option<usize>,
    /// 보낸 뒤에 입력란이 다시 열렸는지 여부. 그래야 보낸 글이 버려질 수 있다.
    reopened: bool,
    /// 보낸 뒤에 커서가 옮겨졌는지 여부.
    moved: bool,
    /// 우리가 글을 골랐고, 그 뒤에 풀렸는지 모르는지 여부.
    picked: bool,
    /// 사용자가 글을 골라 두었는지 여부.
    chosen: bool,
    /// 글을 알려 주지 않는 앱인지 여부.
    hidden: bool,
    /// 다른 자리에 두고 온 글. 있어야 할 글에서 이만큼은 다시 쓰지 않는다.
    gone: String,
    lost: u8,
    misses: u8,
    late: Option<u64>,
}

impl Patch {
    /// 입력란의 글이 `want`가 되게 할 일. 끝의 `soft`바이트는 아직 바뀔 수 있는 글이다.
    ///
    /// 말하거나 친 글이 바뀌었을 때, 입력란이 다시 열렸을 때, 커서가 옮겨졌을 때, 기다리던 때가 되었을 때 모두 이것을 부른다. 한 일은
    /// [`Self::sent`]나 [`Self::missed`]로 알린다.
    pub fn settle(&mut self, want: &str, soft: usize, read: Read, now: u64) -> Step {
        let rest = rest(&self.gone, want);
        let soft = soft > 0 && !rest.is_empty();
        let (head, selected) = match read {
            Read::There { before, selected } => (before, selected),
            Read::Late => return self.wait(rest, soft, now),
            Read::Hidden => {
                self.hidden = true;
                return self.join(&self.last, rest, soft).unwrap_or(Step::Keep);
            }
        };
        self.late = None;
        // 늦게 반영하는 앱에서는 방금 보낸 것이나 옮긴 커서가 아직 보이지 않는다.
        let quiet = now >= self.at + GRACE;
        let settled = self.sent.is_empty() || quiet;
        if selected || self.chosen {
            // 사용자가 고른 글은 건드리지 않는다.
            return if self.picked && settled { Step::Release } else { Step::Wait(now + AGAIN) };
        }
        let found = self.landed(head, self.sent.len(), &mut HashSet::new());
        let landed = found.as_ref().is_some_and(|(text, _)| *text == self.last);
        if !landed && !settled {
            return Step::Wait(now + AGAIN);
        }
        // 커서가 옮겨졌으면 우리 글의 가운데일 수 있다. 빈 칸이면 사용자가 보낸 것과 가릴 수 없어, 말하는 중에만 버려진 것으로 본다.
        let lost = self.reopened && !self.moved && (soft || !head.is_empty());
        let Some((text, length)) = found.filter(|_| landed || lost) else {
            // 사용자가 커서를 옮겼거나 글을 보냈거나, 앱이 글을 바꿨다. 여기서부터는 새 자리다.
            self.gone += &self.meant;
            self.ahead = Some(near(head).to_owned());
            self.start_over();
            return self.settle(want, usize::from(soft), read, now);
        };
        let (before, there) = head.split_at(head.len() - length);
        self.ahead.get_or_insert_with(|| near(before).to_owned());
        self.lost = if landed { 0 } else { self.lost + u8::from(self.last == rest) };
        self.under.take_if(|_| !landed);
        (self.sure, self.picked, self.reopened, self.moved) = (text, false, false, false);
        self.sent.clear();
        self.last.clone_from(&self.sure);
        if self.lost > MOST {
            return Step::Keep;
        }
        if let Some(step) = self.join(&self.sure, rest, soft) {
            return step;
        }
        let picks = self.misses < MISSES;
        if !picks && !quiet {
            // 지우기는 커서가 거기 있는지 확인하며 할 수 없다.
            return Step::Wait(now + AGAIN);
        }
        let same = common(&self.sure, rest);
        let over = part(there, &self.sure, same);
        // 고른 채 끊기면 다음에 더하는 글이 고른 글을 덮고, 지운 뒤에 끊기면 앞부분만 남는다.
        self.sent.push(Sent::Whole(self.sure[..same].to_owned()));
        self.picked = picks;
        Step::Change { over: units(over), text: rest[same..].to_owned(), soft, picks }
    }

    /// `step`을 입력란에 보냈다. 들어갔는지는 다음에 읽어서 안다.
    pub fn sent(&mut self, step: &Step, want: &str, now: u64) {
        let rest = rest(&self.gone, want);
        let same = common(&self.last, rest);
        let (sent, under) = match step {
            Step::Keep | Step::Wait(_) | Step::Release => return,
            Step::Type { soft, text, .. } => (Sent::Whole(rest.to_owned()), soft.then(|| rest.len() - text.len())),
            Step::Change { soft, .. } => (Sent::Whole(rest.to_owned()), soft.then_some(same)),
            Step::Add(text) => (Sent::Tail(text.clone()), None),
        };
        self.sent.push(sent);
        (self.under, self.at) = (under, now);
        rest.clone_into(&mut self.last);
        rest.clone_into(&mut self.meant);
    }

    /// 견주려고 커서 앞에서 읽을 길이(UTF-16). 줄바꿈 하나를 둘로 읽어 주는 편집기가 있다.
    pub fn reach(&self) -> usize {
        let longest = self.sent.iter().map(|(Sent::Whole(text) | Sent::Tail(text))| units(text)).sum::<usize>();
        BEFORE + units(&self.sure).max(units(&self.last)).max(longest) + self.last.matches('\n').count()
    }

    /// 바꿀 글을 고르지 못해 보내지 않았다.
    pub fn missed(&mut self, now: u64) {
        self.misses = self.misses.saturating_add(1);
        self.at = now;
    }

    /// 앱이 같은 입력란을 다시 열었다.
    pub fn reopened(&mut self) {
        self.reopened = true;
        if self.under.take().is_some() && self.hidden {
            // 밑줄이 풀린 글은 바꿀 수 없고, 확인할 수도 없다.
            self.gone += &self.meant;
            self.start_over();
        }
    }

    /// 우리가 쓴 곳에서 커서가 옮겨졌거나 밑줄이 풀렸다. 사용자가 글을 골랐으면 `chosen`이 참이다.
    pub fn moved(&mut self, chosen: bool, now: u64) {
        (self.under, self.chosen, self.at) = (None, chosen, now);
        self.moved = true;
        // 사용자가 고른 것을 우리가 고른 것으로 알고 풀지 않는다.
        self.picked &= !chosen;
    }

    fn start_over(&mut self) {
        (self.sent, self.under, self.lost) = (Vec::new(), None, 0);
        (self.picked, self.reopened, self.moved) = (false, false, false);
        self.sure.clear();
        self.last.clear();
        self.meant.clear();
    }

    /// 입력란에 있는 글 `old`를 밑줄 친 글만 바꾸거나 커서에 더해서 `rest`로 만드는 일. 그렇게 할 수 없으면 `None`이다.
    fn join(&self, old: &str, rest: &str, soft: bool) -> Option<Step> {
        let from = self.under.unwrap_or(old.len());
        if old == rest && (soft || self.under.is_none()) {
            return Some(Step::Keep);
        }
        let text = rest.strip_prefix(&old[..from])?.to_owned();
        Some(Step::Type { text, soft, joins: self.under.is_some() })
    }

    /// 보낸 것 가운데 앞의 `count`개에서 들어간 것만 이어 커서 앞의 글 `head`가 되면, 그 글과 `head`에서의 길이. 나중에 보낸 것부터 들어간 것으로
    /// 본다. `seen`은 이미 맞지 않은 것이다.
    fn landed(&self, head: &str, count: usize, seen: &mut HashSet<(usize, usize)>) -> Option<(String, usize)> {
        let whole = |text: &str| self.stands(head, text).map(|length| (text.to_owned(), length));
        let Some(rest) = count.checked_sub(1) else { return whole(&self.sure) };
        if !seen.insert((count, head.len())) {
            return None;
        }
        let found = match &self.sent[rest] {
            Sent::Whole(text) => whole(text),
            Sent::Tail(tail) => tail_of(head, tail).and_then(|there| {
                let (text, length) = self.landed(&head[..head.len() - there.len()], rest, seen)?;
                Some((text + tail, length + there.len()))
            }),
        };
        found.or_else(|| self.landed(head, rest, seen))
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

    fn wait(&mut self, rest: &str, soft: bool, now: u64) -> Step {
        if rest == self.last && (soft || self.under.is_none()) {
            // 보내기만 한 글은 들어갔는지 나중에 읽어 본다.
            return if self.sent.is_empty() { Step::Keep } else { Step::Wait(now + GRACE) };
        }
        let until = *self.late.get_or_insert(now) + PATIENCE;
        match rest.strip_prefix(self.last.as_str()) {
            Some(tail) if now >= until && !self.chosen => Step::Add(tail.to_owned()),
            // 이어지지 않는 글은 읽을 수 있을 때까지 둔다. 처음부터 쓰면 두 번 적힌다.
            _ => Step::Wait(until.max(now + GRACE)),
        }
    }
}

/// `step`을 한다. 바꿀 글을 고르지 못했으면 바꾸지 않고 `false`를 돌려준다. `seen`은 [`Patch::settle`]에 준 글을 읽은 것이고, 글을 고를 때 쓴다.
pub fn put<L: Line + Paper<Error = <L as Line>::Error>>(
    line: &mut L,
    step: &Step,
    seen: Option<&Seen>,
) -> Result<bool, <L as Line>::Error> {
    let (text, soft) = match step {
        Step::Keep | Step::Wait(_) => return Ok(true),
        Step::Release => {
            if let Some(seen) = seen {
                line.select([seen.cursor(); 2])?;
            }
            return Ok(true);
        }
        Step::Add(text) => {
            Line::finish(line)?;
            (text, false)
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
                return Ok(false);
            }
            (text, *soft)
        }
    };
    if soft {
        Line::compose(line, text)?;
    } else if matches!(step, Step::Change { picks: true, .. }) {
        Paper::commit(line, text)?;
    } else if !text.is_empty() || matches!(step, Step::Type { .. }) {
        Line::commit(line, text)?;
    }
    if text.contains('\n') {
        // 줄바꿈을 더 세는 편집기는 커서를 글의 끝보다 앞에 둔다.
        Paper::end(line)?;
        if soft {
            line.underline_last_line(text)?
        } else {
            line.reach_end(text)?
        };
    }
    Ok(true)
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
fn rest<'a>(gone: &str, want: &'a str) -> &'a str {
    let same = common(gone, want);
    let (left, new) = (&gone[same..], &want[same..]);
    // 말하는 동안 친 글자는 말이 이어지면 그 뒤로 옮겨진다.
    if let Some(rest) = new.strip_suffix(left) {
        return rest;
    }
    let count = gone.chars().filter(|c| c.is_alphanumeric()).count();
    let mut letters = want.char_indices().filter(|(_, c)| c.is_alphanumeric());
    match count.checked_sub(1) {
        Some(last) => letters.nth(last).map_or("", |(at, c)| &want[at + c.len_utf8()..]),
        None => want,
    }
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

/// 고른 글이 있는지 여부.
pub fn is_selected(seen: &Seen) -> bool {
    let (all, end) = (seen.at(0), seen.cursor());
    Seen::new(&seen.text(), all, end - all, end - all).as_ref() != Some(seen)
}

/// 읽은 글에서 커서의 앞.
pub fn head(seen: &Seen) -> String {
    let count = usize::try_from(seen.cursor() - seen.at(0)).unwrap_or_default();
    String::from_utf16_lossy(&seen.text().encode_utf16().take(count).collect::<Vec<_>>())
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

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}
