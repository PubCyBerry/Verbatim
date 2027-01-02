//! 입력란에서 우리가 맡은 글을 있어야 할 글과 맞춘다. 아직 앱에서 부르지 않는다(#898).
//!
//! 보낸 글은 들어간 글이 아니다. 앱이 입력란을 다시 여는 사이에 보낸 글은 버려지고, 답하지 않는 앱에서는 들어갔는지 알 수 없다. 그래서 읽어서 확인한
//! 글과 보내기만 한 글을 나누어 기억하고, 고치기 전에 읽어 어느 것이 있는지 본다. 읽지 못하면 이미 보낸 글을 다시 보내지 않는다.

use std::collections::HashSet;

use super::{
    BEFORE,
    pen::Line,
    swap::{Paper, Seen, ending},
};

/// 읽지 못한 채 이만큼(ms) 지나면 이어지는 뒷부분만 더한다.
pub const PATIENCE: u64 = 1500;
/// 버려진 같은 글을 다시 쓰는 횟수. 친 글을 되돌리는 칸에서는 버려진 것과 가릴 수 없다.
const MOST: u8 = 2;

/// 입력란을 읽은 결과.
#[derive(Clone, Copy, Debug)]
pub enum Read<'a> {
    There(&'a Seen),
    /// 답하지 않는다. 다시 여는 중이거나 멈춘 것이다.
    Late,
    /// 글을 알려 주지 않는 앱이다.
    Hidden,
}

/// 입력란에 할 일. 길이는 UTF-16 단위다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Keep,
    /// 읽을 수 있을 때나 이 시각에 다시 부른다.
    Wait(u64),
    /// 커서 앞의 `over`를 `text`로 바꾸고 끝의 `soft`에 밑줄을 친다.
    Write {
        over: usize,
        text: String,
        soft: usize,
    },
    /// 읽지 못한 채 커서에 더한다.
    Add(String),
    /// 밑줄 친 글을 `firm`으로 확정하고 `soft`를 밑줄 친 채 더한다.
    Blind {
        firm: String,
        soft: String,
    },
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
    /// 보낸 것이 모두 들어갔을 때의 글.
    last: String,
    /// 바꾸려고 고른 글의 앞부분. 고른 채 끊겼으면 다음에 더하는 글이 고른 글을 덮는다.
    stem: Option<String>,
    /// 마지막으로 보낸 글의 끝에서 밑줄 친 바이트 수. 글을 알려 주지 않는 앱에서만 쓴다.
    soft: usize,
    /// 다른 자리에 두고 온 글. 있어야 할 글에서 이만큼은 다시 쓰지 않는다.
    gone: String,
    lost: u8,
    late: Option<u64>,
}

impl Patch {
    /// 입력란의 글이 `want`가 되게 할 일. 끝의 `soft`바이트는 아직 바뀔 수 있는 글이다.
    ///
    /// 말하거나 친 글이 바뀌었을 때, 입력란이 다시 열렸을 때, 기다리던 때가 되었을 때 모두 이것을 부른다. 한 일은 [`Self::sent`]로 알린다.
    pub fn settle(&mut self, want: &str, soft: usize, read: Read, now: u64) -> Step {
        let rest = rest(&self.gone, want);
        let soft = soft.min(rest.len());
        let seen = match read {
            Read::There(seen) => seen,
            Read::Late => return self.wait(rest, now),
            Read::Hidden => return self.add_blindly(rest, soft),
        };
        self.late = None;
        let head = head(seen);
        let Some(there) = self.find(&head) else {
            // 사용자가 커서를 옮겼거나 글을 보냈거나, 앱이 글을 바꿨다. 여기서부터는 새 자리다.
            self.gone = format!("{}{}", &want[..want.len() - rest.len()], self.last);
            self.ahead = Some(near(&head).to_owned());
            self.start_over();
            return self.settle(want, soft, read, now);
        };
        self.ahead.get_or_insert_with(|| near(&head[..head.len() - there.len()]).to_owned());
        // 같은 글이 잇달아 버려졌을 때만 센다.
        let again = self.sure != rest && !self.sent.is_empty() && self.last == rest;
        self.lost = if again { self.lost + 1 } else { 0 };
        self.sent.clear();
        self.last.clone_from(&self.sure);
        self.stem = None;
        let keeps = self.sure == rest || self.lost > MOST;
        if keeps && !is_selected(seen) {
            return Step::Keep;
        }
        if keeps {
            // 바꾸다가 끊겨 고른 채 남았다. 두면 다음에 치는 글자가 덮는다.
            return Step::Write { over: 0, text: String::new(), soft: 0 };
        }
        let same = common(&self.sure, rest);
        self.stem = (same < self.sure.len()).then(|| self.sure[..same].to_owned());
        // 줄바꿈을 더 세는 앱이 있어, 지울 길이는 읽은 글에서 센다.
        let over = ending(there, &self.sure[same..]).unwrap_or_default();
        Step::Write { over: units(over), text: rest[same..].to_owned(), soft: units(&rest[rest.len() - soft..]) }
    }

    /// `step`을 입력란에 보냈다. 들어갔는지는 다음에 읽어서 안다.
    pub fn sent(&mut self, step: &Step, want: &str) {
        let rest = rest(&self.gone, want);
        self.sent.push(match step {
            Step::Keep | Step::Wait(_) => return,
            Step::Write { .. } => Sent::Whole(rest.to_owned()),
            Step::Add(text) => Sent::Tail(text.clone()),
            Step::Blind { soft, .. } => {
                self.soft = soft.len();
                Sent::Whole(rest.to_owned())
            }
        });
        rest.clone_into(&mut self.last);
    }

    /// 앱이 같은 입력란을 다시 열었다. 글을 알려 주지 않는 앱이면 밑줄이 풀려, 밑줄 친 글도 더는 바꿀 수 없다.
    pub fn reopened(&mut self) {
        if std::mem::take(&mut self.soft) > 0 {
            self.gone += &std::mem::take(&mut self.last);
            self.start_over();
        }
    }

    fn start_over(&mut self) {
        (self.sent, self.stem, self.lost) = (Vec::new(), None, 0);
        self.sure.clear();
        self.last.clear();
    }

    /// 커서 앞에 있는 우리 글을 찾아 확인한 글로 하고, 읽은 그대로의 그 글을 돌려준다.
    fn find<'a>(&mut self, head: &'a str) -> Option<&'a str> {
        let (text, length) = self.landed(head, self.sent.len(), &mut HashSet::new())?;
        self.sure = text;
        Some(&head[head.len() - length..])
    }

    /// 보낸 것 가운데 앞의 `count`개에서 들어간 것만 이어 커서 앞의 글 `head`가 되면, 그 글과 `head`에서의 길이. 나중에 보낸 것부터 들어간 것으로
    /// 본다. `seen`은 이미 맞지 않은 것이다.
    fn landed(&self, head: &str, count: usize, seen: &mut HashSet<(usize, usize)>) -> Option<(String, usize)> {
        let whole = |text: &str| self.stands(head, text).map(|there| (text.to_owned(), there.len()));
        let Some(rest) = count.checked_sub(1) else {
            return whole(&self.sure).or_else(|| whole(self.stem.as_deref()?));
        };
        if !seen.insert((count, head.len())) {
            return None;
        }
        let found = match &self.sent[rest] {
            Sent::Whole(text) => whole(text),
            Sent::Tail(tail) => ending(head, tail).and_then(|there| {
                let (text, length) = self.landed(&head[..head.len() - there.len()], rest, seen)?;
                Some((text + tail, length + there.len()))
            }),
        };
        found.or_else(|| self.landed(head, rest, seen))
    }

    /// 커서 앞의 글 `head`가 우리의 앞 글과 `text`로 끝나면, 읽은 그대로의 `text`.
    fn stands<'a>(&self, head: &'a str, text: &str) -> Option<&'a str> {
        let there = if text.is_empty() { "" } else { ending(head, text)? };
        let before = &head[..head.len() - there.len()];
        let Some(ahead) = &self.ahead else { return Some(there) };
        // 짧게 읽은 것은 입력란의 처음부터 읽은 것이다.
        let whole = units(ahead) < BEFORE;
        let fits = if whole { before == ahead } else { before.ends_with(ahead.as_str()) };
        // 앱이 긴 글의 일부만 알려 주면 겹치는 만큼만 견준다.
        (fits || !before.is_empty() && !there.is_empty() && ahead.ends_with(before)).then_some(there)
    }

    fn wait(&mut self, rest: &str, now: u64) -> Step {
        if rest == self.last {
            // 보내기만 한 글은 들어갔는지 나중에 읽어 본다.
            return if self.sent.is_empty() { Step::Keep } else { Step::Wait(now + PATIENCE / 3) };
        }
        let until = *self.late.get_or_insert(now) + PATIENCE;
        match rest.strip_prefix(self.last.as_str()) {
            Some(tail) if now >= until => Step::Add(tail.to_owned()),
            // 이어지지 않는 글은 읽을 수 있을 때까지 둔다. 처음부터 쓰면 두 번 적힌다.
            _ => Step::Wait(until.max(now + PATIENCE / 3)),
        }
    }

    /// 확정한 글은 바꿀 수 없으므로 밑줄 친 글만 바꾼다.
    fn add_blindly(&self, rest: &str, soft: usize) -> Step {
        let last = self.last.as_str();
        let firm = last.len() - self.soft;
        let edge = rest.len() - soft;
        if rest == last && soft == self.soft || !rest.starts_with(&last[..firm]) || edge < firm {
            return Step::Keep;
        }
        Step::Blind { firm: rest[firm..edge].to_owned(), soft: rest[edge..].to_owned() }
    }
}

/// `step`을 한다. 바꿀 글을 고르지 못했으면 바꾸지 않고 `false`를 돌려준다. `seen`은 [`Patch::settle`]에 준 것이다.
pub fn put<L: Line + Paper<Error = <L as Line>::Error>>(
    line: &mut L,
    step: &Step,
    seen: Option<&Seen>,
) -> Result<bool, <L as Line>::Error> {
    match step {
        Step::Keep | Step::Wait(_) => return Ok(false),
        Step::Add(text) => {
            Line::finish(line)?;
            Line::commit(line, text)?;
        }
        Step::Blind { firm, soft } => {
            Line::commit(line, firm)?;
            Line::compose(line, soft)?;
        }
        Step::Write { over, text, soft } => {
            let Some(seen) = seen else { return Ok(false) };
            let end = seen.cursor();
            let start = end - *over as i32;
            // 밑줄 친 글이 있으면 고른 글이 아니라 그 글을 덮는 앱이 있다.
            Line::finish(line)?;
            if start == end && is_selected(seen) {
                line.select([end; 2])?;
            }
            if start != end {
                line.select([start, end])?;
                let all = seen.at(0);
                let wanted = Seen::new(&seen.text(), all, start - all, end - all);
                if line.seen()? != wanted {
                    // 늦게 반영하는 앱이면 골라진 채 남는다.
                    line.select([end; 2])?;
                    return Ok(false);
                }
            }
            if !text.is_empty() || start != end {
                Paper::commit(line, text)?;
            }
            let end = start + units(text) as i32;
            if *soft > 0 {
                line.underline([end - *soft as i32, end])?;
            }
        }
    }
    Ok(true)
}

/// `want`에서 두고 온 글 `gone`의 뒤. 그사이에 낱말이 바뀌었으면 낱말의 수로 센다.
fn rest<'a>(gone: &str, want: &'a str) -> &'a str {
    if let Some(rest) = want.strip_prefix(gone) {
        return rest;
    }
    let count = gone.split_whitespace().count();
    let ends = want.char_indices().zip(want.chars().skip(1).chain([' ']));
    let mut ends = ends.filter(|((_, c), next)| !c.is_whitespace() && next.is_whitespace());
    ends.nth(count.max(1) - 1).map_or("", |((at, c), _)| &want[at + c.len_utf8()..])
}

fn is_selected(seen: &Seen) -> bool {
    let (all, end) = (seen.at(0), seen.cursor());
    Seen::new(&seen.text(), all, end - all, end - all).as_ref() != Some(seen)
}

/// 읽은 글에서 커서의 앞.
fn head(seen: &Seen) -> String {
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
