//! 말로 시켜 입력란의 글을 고치는 일 한 번과, 그것을 되돌리는 방법.

use std::ops::Range;

use super::{
    BEFORE,
    swap::{Place, Swap, ending, follows},
};
use crate::{
    refine::words::fit_josa,
    rewrite::{self, Change, Instruction, Turn},
    state::{Segment, SegmentState},
};

/// 말을 마친 뒤 듣기를 끝낼 때까지의 시간(ms).
const PAUSE: u64 = 1000;

/// 말이 전혀 없으면 듣기를 끝낼 때까지의 시간(ms).
const IDLE: u64 = 10_000;

/// 앱이 그림을 넣은 자리에 두는 글자. 글로 바꾸면 그림이 없어진다.
const OBJECT: char = '\u{fffc}';

/// 글을 고치지 못한 까닭.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Miss {
    /// 들은 말이 없다.
    Silent,
    /// 글자를 찾아 바꾸는 지시가 아니다.
    Unread,
    /// 고칠 글에 이 말이 없다.
    Missing(String),
    /// 때나 수가 글에 이만큼 여러 번 나와 어느 것인지 알 수 없다.
    Repeated(usize),
    /// 듣는 사이에 입력란의 글이 바뀌었다.
    Moved,
    /// 고른 글도, 커서의 앞에 적힌 글도 없다.
    Empty,
    /// 앱이 글을 알려 주지 않았거나, 글이 아닌 것이 섞여 있다.
    Unreadable,
    /// 입력란이 새 글을 받지 않아 원래의 글로 되돌렸다.
    Refused,
    /// 새 글이 다 들어가지 않아 원래의 글로 되돌렸다.
    Cut,
    /// 앱이 답하지 않았다.
    Unanswered,
    /// 바꾼 글이 들어갔는지 확인하지 못했다.
    Unsure,
    /// 화면이 새로 만들어져 지시를 버렸다.
    Turned,
    /// 규칙이 읽지 못했고, 맡길 언어 모델도 없다.
    NoWriter,
    /// 언어 모델이 고치기에는 글이 길다.
    TooLong,
    /// 언어 모델이 글을 그대로 두었다.
    Unchanged,
    /// 언어 모델의 답을 너무 오래 기다렸다.
    Late,
    /// 언어 모델을 실행하지 못했다.
    Failed(String),
    /// 되돌릴 것이 없다.
    Nothing,
    /// 까닭을 이미 알렸다.
    Told,
}

impl Miss {
    /// 누른 버튼이 어두워지는 것만으로 알 수 있는지 여부. 고칠 것이나 바꿀 것이 없었을 뿐이고, 사용자가 달리 할 일이 없다.
    pub fn is_plain(&self) -> bool {
        matches!(self, Self::Silent | Self::Empty | Self::Unreadable | Self::Unchanged | Self::Nothing)
    }

    /// 사용자에게 알리는 글.
    pub fn text(&self) -> String {
        match self {
            Self::Silent => "들은 말이 없습니다".to_owned(),
            Self::Unread => "'목요일을 금요일로'처럼 말해 주세요".to_owned(),
            Self::Missing(what) => {
                format!("'{what}'{} 찾지 못했습니다", fit_josa(what, "을").unwrap_or("을(를)".to_owned()))
            }
            Self::Repeated(2) => "두 곳에 있어 바꾸지 않았습니다".to_owned(),
            Self::Repeated(count) => format!("{count}곳에 있어 바꾸지 않았습니다"),
            Self::Moved => "글이 바뀌어 그대로 두었습니다".to_owned(),
            Self::Empty => "고칠 글이 없습니다".to_owned(),
            Self::Unreadable => "이 글은 고칠 수 없습니다".to_owned(),
            Self::Refused => "입력란이 새 글을 받지 않아 그대로 두었습니다".to_owned(),
            Self::Cut => "글이 입력란에 다 들어가지 않아 그대로 두었습니다".to_owned(),
            Self::Unanswered => "앱이 답하지 않습니다. 다시 눌러 주세요".to_owned(),
            Self::Unsure => "글이 바뀌었는지 확인하지 못했습니다".to_owned(),
            Self::Turned => "화면이 바뀌어 지시를 버렸습니다".to_owned(),
            Self::NoWriter => "이런 지시는 앱에서 모델을 받으면 됩니다".to_owned(),
            Self::TooLong => format!("{}자까지 고칠 수 있습니다", rewrite::LONGEST),
            Self::Unchanged => "모델이 바꿀 것이 없다고 답했습니다".to_owned(),
            Self::Late => "오래 걸려서 멈췄습니다".to_owned(),
            Self::Failed(why) => why.clone(),
            Self::Nothing => "되돌릴 것이 없습니다".to_owned(),
            Self::Told => String::new(),
        }
    }
}

/// 지시를 듣고 글을 고치는 일 한 번. 지시는 입력란에 넣지 않는다.
#[derive(Debug)]
pub struct Fixing {
    place: Place,
    target: String,
    /// 고칠 글의 앞에 있는 글.
    before: String,
    /// 지시를 말한 첫 구간의 번호.
    first: i32,
    /// 구간이 닫힌 뒤 더 기다리는 시간(ms). 구간은 조용한 채로 얼마가 지나야 닫힌다.
    rest: u64,
    heard: Vec<Heard>,
    /// 마지막 구간이 닫힌 시각.
    closed: u64,
    quiet: Option<u64>,
    /// 듣는 동안 마이크나 전사의 오류를 알렸는지 여부.
    told: bool,
    /// 자동 시험에서 들은 말 대신 읽는 지시.
    script: Option<String>,
}

#[derive(Debug)]
struct Heard {
    id: i32,
    text: String,
    open: bool,
    /// 전사가 실패했는지 여부.
    failed: bool,
}

/// 읽은 지시로 할 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Fixed(Box<Fixed>),
    /// 글자를 찾아 바꾸는 지시가 아니거나, 찾는 말이 글에 없다. 언어 모델이 있으면 맡긴다. 글에 없는 때나 수는 맡기지 않는다.
    Unread(Box<Unread>),
    /// 마지막으로 고친 것을 되돌린다.
    Undo,
}

/// 규칙이 읽지 못한 지시와, 그 지시로 고칠 글.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    place: Place,
    target: String,
    before: String,
    said: String,
    /// 규칙이 찾았지만 글에 없던 말.
    missing: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixed {
    pub change: Change,
    pub swap: Swap,
    pub undo: Undo,
    /// 바꾼 것을 짧게 적은 글.
    pub summary: String,
    /// 말한 지시.
    said: String,
}

/// 커서가 있는 줄에서 고칠 글.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub target: String,
    /// 커서에서 고칠 글의 끝까지의 거리(UTF-16). 커서보다 앞에서 끝나면 음수다.
    pub ahead: i32,
}

/// `text`가 길면 `cursor`가 있는 문장을 포함해 언어 모델에 맡길 수 있는 길이까지만 고른다.
fn window(text: &str, cursor: usize) -> Range<usize> {
    let length = |range: Range<usize>| text[range].trim().chars().count();
    if length(0..text.len()) <= rewrite::LONGEST {
        return 0..text.len();
    }
    // 문장이 시작하는 곳과 글의 끝.
    let mut starts = vec![0];
    let mut last = None;
    for (at, c) in text.char_indices() {
        let begins = !c.is_whitespace() && last.is_some_and(char::is_whitespace);
        if begins && text[..at].trim_end().ends_with(['.', '?', '!', '…', '。', '？', '！']) {
            starts.push(at);
        }
        last = Some(c);
    }
    starts.push(text.len());
    let at = starts.iter().rposition(|start| *start <= cursor).unwrap_or(0).min(starts.len() - 2);
    let (mut first, mut end) = (at, at + 1);
    if length(starts[first]..starts[end]) > rewrite::LONGEST {
        // 문장 하나가 길면 커서가 있는 낱말까지, 낱말의 처음부터 고른다. 띄어쓰기가 없는 글은 커서의 뒤도 절반까지만 넣는다.
        let cursor = cursor.max(text.len() - text.trim_start().len());
        let rest = &text[cursor..];
        let half = rest.char_indices().nth(rewrite::LONGEST / 2).map_or(rest.len(), |(at, _)| at);
        let end = cursor + rest.find(char::is_whitespace).unwrap_or(rest.len()).min(half);
        let from = text[..end].char_indices().rev().nth(rewrite::LONGEST - 1).map_or(0, |(at, _)| at);
        let space = text[from..end].trim_end().find(char::is_whitespace).filter(|_| from > 0);
        let word = from + space.unwrap_or(0);
        return word..end;
    }
    while first > 0 && length(starts[first - 1]..starts[end]) <= rewrite::LONGEST {
        first -= 1;
    }
    while end + 1 < starts.len() && length(starts[first]..starts[end + 1]) <= rewrite::LONGEST {
        end += 1;
    }
    starts[first]..starts[first] + text[starts[first]..starts[end]].trim_end().len()
}

impl Unread {
    pub fn place(&self) -> Place {
        self.place
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn said(&self) -> &str {
        &self.said
    }

    /// 맡길 언어 모델이 없을 때 고치지 못한 까닭.
    pub fn miss(&self) -> Miss {
        self.missing.clone().map_or(Miss::NoWriter, Miss::Missing)
    }

    /// 커서 앞의 글 `before`에 고칠 글이 그대로 있는지 여부. `before`는 [`Fixing::reach`]만큼 읽는다.
    pub fn stands(&self, before: &str) -> bool {
        before.strip_suffix(self.target.as_str()).is_some_and(|rest| follows(rest, &self.before))
    }

    pub(super) fn fixed(self, change: Change, summary: String) -> Fixed {
        let (was, now) = (self.target, change.text.clone());
        let before = Some(self.before.clone());
        let swap = Swap { place: self.place, from: was.clone(), to: now.clone(), end: None, before };
        Fixed { change, swap, undo: Undo { was, now, before: self.before, end: None }, summary, said: self.said }
    }
}

impl Fixed {
    /// 같은 말을 `label`로 다시 받아쓴 글로 바꾼다. `before`는 커서 앞의 글을 [`Fixing::reach`]만큼 읽은 것이고, 바꿀 글이 그 끝에 없으면
    /// `None`이다.
    pub fn again(swap: Swap, before: &str, label: &str) -> Option<Self> {
        let before = before.strip_suffix(swap.from.as_str())?.to_owned();
        let change = Change { text: swap.to.clone(), parts: Vec::new() };
        let undo = Undo { was: swap.from.clone(), now: swap.to.clone(), before: before.clone(), end: None };
        let swap = Swap { before: Some(before), ..swap };
        Some(Self {
            change,
            swap,
            undo,
            summary: format!("다시 받아씀({label})"),
            said: format!("다시 받아쓰기({label})"),
        })
    }

    /// 넣을 글에서 끝의 마침표를 뺀다. `text`는 뺀 글이다.
    pub fn with_text(mut self, text: &str) -> Self {
        text.clone_into(&mut self.swap.to);
        text.clone_into(&mut self.undo.now);
        text.clone_into(&mut self.change.text);
        for part in &mut self.change.parts {
            part.now = part.now.start.min(text.len())..part.now.end.min(text.len());
        }
        self.change.parts.retain(|part| !part.was.is_empty() || !part.now.is_empty());
        self
    }

    /// 다음 지시에 이어서 넘길 것.
    /// 지시가 문장 부호를 말했는지 여부. "물음표 붙여 줘"라고 했으면 문장 부호를 빼는 입력란에도 그대로 넣는다.
    pub fn names_marks(&self) -> bool {
        ["부호", "마침표", "온점", "쉼표", "반점", "물음표", "느낌표", "말줄임"]
            .iter()
            .any(|word| self.said.contains(word))
    }

    pub fn turn(&self) -> Turn {
        Turn { target: self.swap.from.clone(), said: self.said.clone(), result: self.swap.to.clone() }
    }
}

impl Fixing {
    /// 커서 바로 앞의 `target`을 고친다. `before`는 [`Self::reach`]만큼 읽은, 커서 앞의 글이다.
    pub fn behind(target: &str, before: &str) -> Result<Self, Miss> {
        let before = before.strip_suffix(target).ok_or(Miss::Moved)?;
        Self::new(Place::Behind, target, before)
    }

    /// 선택한 `target`을 고친다. `units`는 선택한 범위의 길이(UTF-16)다. 앱은 긴 글을 잘라서 알려 줄 수 있다.
    pub fn selected(target: &str, units: usize, before: &str) -> Result<Self, Miss> {
        if target.encode_utf16().count() != units {
            return Err(Miss::Unreadable);
        }
        Self::new(Place::Selected, target, before)
    }

    /// [`Self::line`]에 넘길 글의 길이(UTF-16).
    pub const NEAR: usize = rewrite::LONGEST * 2;

    /// 고른 글도 받아쓴 글도 없을 때 고칠 글. `before`와 `after`는 커서의 앞뒤이고, 커서가 있는 줄 전체를 고친다.
    ///
    /// 언어 모델에 맡길 수 있는 길이보다 길면 커서가 있는 문장과, 함께 넣을 수 있는 앞뒤의 문장만 고친다.
    pub fn line(before: &str, after: &str) -> Option<Line> {
        // 그림이 있는 자리를 글로 바꾸면 그림이 없어진다. 맨 앞에는 반쪽만 읽은 이모지가 있을 수 있다.
        let before = before.rsplit(['\n', OBJECT]).next()?.trim_start_matches('\u{fffd}').trim_start();
        let after = after.split(['\n', OBJECT]).next()?.trim_end_matches('\u{fffd}').trim_end();
        let whole = [before, after].concat();
        if whole.trim().is_empty() {
            return None;
        }
        let Range { start, end } = window(&whole, before.len());
        let start = start + whole[start..end].len() - whole[start..end].trim_start().len();
        let units = |text: &str| text.encode_utf16().count() as i32;
        let ahead = units(&whole[..end]) - units(before);
        Some(Line { target: whole[start..end].to_owned(), ahead })
    }

    fn new(place: Place, target: &str, before: &str) -> Result<Self, Miss> {
        if target.trim().is_empty() || target.contains(OBJECT) {
            return Err(Miss::Unreadable);
        }
        let (target, before) = (target.to_owned(), before.to_owned());
        Ok(Self {
            place,
            target,
            before,
            first: 0,
            rest: PAUSE,
            heard: Vec::new(),
            closed: 0,
            quiet: None,
            told: false,
            script: None,
        })
    }

    /// 듣기 시작했다. `first`는 첫 구간이 받을 번호, `silence`는 구간이 닫힐 때까지 조용해야 하는 시간(ms)이다.
    pub fn listen(self, first: i32, silence: u32, now: u64) -> Self {
        Self { first, rest: PAUSE.saturating_sub(silence.into()), quiet: Some(now + IDLE), ..self }
    }

    /// 말이 들리면 들은 말 대신 이 지시로 읽는다. 자동 시험에서 쓴다.
    pub fn scripted(self, script: Option<String>) -> Self {
        Self { script, ..self }
    }

    /// [`Self::behind`]에 넘길 글의 길이(UTF-16).
    pub fn reach(target: &str) -> usize {
        target.encode_utf16().count() + BEFORE
    }

    /// 커서 앞의 글 `before`에 고칠 글이 그대로 있는지 여부. `before`는 [`Self::reach`]만큼 읽는다.
    pub fn stands(&self, before: &str) -> bool {
        before.strip_suffix(self.target.as_str()).is_some_and(|rest| follows(rest, &self.before))
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// 듣는 동안 앱이 글을 바꿨다. 들은 것은 그대로 두고 새로 읽은 글을 고친다.
    pub fn turn_to(&mut self, other: Self) {
        (self.place, self.target, self.before) = (other.place, other.target, other.before);
    }

    /// 지시를 말한 구간인지 여부.
    pub fn owns(&self, id: i32) -> bool {
        id >= self.first
    }

    pub fn update(&mut self, segment: &Segment, now: u64) {
        if segment.state == SegmentState::Empty {
            // 기침처럼 말이 아닌 소리였다.
            return self.drop(segment.id, now);
        }
        let failed = segment.state == SegmentState::Failed;
        let text = if failed { String::new() } else { segment.text.trim().to_owned() };
        let next = Heard { id: segment.id, text, open: segment.state == SegmentState::Listening, failed };
        let known = self.heard.iter().position(|heard| heard.id == next.id);
        if !next.open && known.is_none_or(|at| self.heard[at].open) {
            self.closed = now;
        }
        match known {
            Some(at) => self.heard[at] = next,
            None => self.heard.push(next),
        }
        self.settle(now);
    }

    /// 말소리가 아니어서 구간이 없어졌다.
    pub fn drop(&mut self, id: i32, now: u64) {
        self.heard.retain(|heard| heard.id != id);
        self.settle(now);
    }

    fn settle(&mut self, now: u64) {
        let heard = &self.heard;
        self.quiet = if heard.is_empty() {
            Some(now + IDLE)
        } else if heard.iter().any(|heard| heard.open)
            || heard.iter().all(|heard| heard.text.is_empty() && !heard.failed)
        {
            // 말하는 중이거나, 말인지 소음인지 아직 모른다.
            None
        } else {
            Some(now.max(self.closed + self.rest))
        };
    }

    /// 마이크나 전사의 오류를 이미 알렸다. 들은 말이 없다는 알림으로 덮지 않는다.
    pub fn tell(&mut self) {
        self.told = true;
    }

    /// 말이 끝난 것으로 보고 듣기를 끝낼 시각.
    pub fn quiet(&self) -> Option<u64> {
        self.quiet
    }

    /// 지금까지 들은 지시.
    pub fn said(&self) -> String {
        let texts = self.heard.iter().map(|heard| heard.text.as_str()).filter(|text| !text.is_empty());
        let said = texts.collect::<Vec<_>>().join(" ");
        self.script.clone().filter(|_| !said.is_empty()).unwrap_or(said)
    }

    /// 듣기와 전사가 끝났다. 읽은 지시로 할 일을 돌려준다.
    pub fn finish(self) -> Result<Outcome, Miss> {
        let said = self.said();
        if said.is_empty() {
            return Err(if self.told { Miss::Told } else { Miss::Silent });
        }
        let Some(instruction) = rewrite::read(&said, &self.target) else {
            return Ok(Outcome::Unread(Box::new(self.unread(said, None))));
        };
        if let Some(count) = rewrite::repeated(&self.target, &instruction) {
            return Err(Miss::Repeated(count));
        }
        let what = match &instruction {
            Instruction::Undo => return Ok(Outcome::Undo),
            Instruction::Replace { from, .. } => from,
            Instruction::Remove(what) => what,
            Instruction::Each(_) | Instruction::Clear => &said,
        };
        let Some(change) = rewrite::apply(&self.target, &instruction) else {
            if rewrite::is_absent(&self.target, &instruction) {
                return Err(Miss::Missing(what.clone()));
            }
            // "비밀번호 얘기는 빼 줘"처럼 뜻으로 가리킨 말일 수 있다.
            let missing = Some(what.clone());
            return Ok(Outcome::Unread(Box::new(self.unread(said, missing))));
        };
        // 목록에서 한 줄을 빼면 당긴 번호도 바뀐 곳에 들어 있다.
        let removes = matches!(instruction, Instruction::Remove(_));
        let counted = change.parts.iter().filter(|part| !removes || part.now.is_empty()).count();
        let summary = summary(&instruction, counted);
        Ok(Outcome::Fixed(Box::new(self.unread(said, None).fixed(change, summary))))
    }

    fn unread(self, said: String, missing: Option<String>) -> Unread {
        Unread { place: self.place, target: self.target, before: self.before, said, missing }
    }
}

fn summary(instruction: &Instruction, count: usize) -> String {
    let places = if count > 1 { format!(" {count}곳") } else { String::new() };
    match instruction {
        Instruction::Replace { to, .. } => {
            format!("{to}{}{places} 바꿈", fit_josa(to, "로").unwrap_or("로".to_owned()))
        }
        Instruction::Remove(what) => format!("{what}{places} 뺌"),
        Instruction::Each(_) => format!("{count}곳 바꿈"),
        Instruction::Clear => "지움".to_owned(),
        Instruction::Undo => "되돌림".to_owned(),
    }
}

/// 고친 글을 되돌리는 방법. 고친 글이 커서의 바로 앞에 있는 동안만 쓸 수 있다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    was: String,
    now: String,
    before: String,
    /// 고친 글이 끝나는 자리(UTF-16).
    end: Option<i32>,
}

impl Undo {
    /// 입력란에서 다시 읽은 고친 글과, 그 뒤에 커서가 있는 자리를 기억한다. 줄바꿈이 넣은 것과 다르게 읽히는 칸이 있다.
    pub fn lands(self, now: String, end: i32) -> Self {
        Self { now, end: Some(end), ..self }
    }

    /// 넣은 것을 확인하지 못한 고친 글이 커서 앞의 글 `before`에 있으면, 읽은 대로 기억한다.
    pub fn find(&mut self, before: &str) {
        if let Some(now) = ending(before, &self.now).filter(|now| *now != self.now) {
            (self.now, self.end) = (now.to_owned(), None);
        }
    }

    /// 고친 글.
    pub fn now(&self) -> &str {
        &self.now
    }

    /// 고치기 전의 글.
    pub fn was(&self) -> &str {
        &self.was
    }

    /// 커서 앞의 글 `before`가 고친 뒤의 글 그대로인지 여부. `before`는 [`Fixing::reach`]만큼 읽는다.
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
    use SegmentState::{Done, Empty, Listening, Queued};

    fn segment(id: i32, state: SegmentState, text: &str) -> Segment {
        Segment { id, state, text: text.to_owned(), ..Segment::default() }
    }

    fn say(fixing: Result<Fixing, Miss>, said: &[&str]) -> Result<Outcome, Miss> {
        let mut fixing = fixing?.listen(5, 600, 0);
        for (id, text) in (5..).zip(said) {
            fixing.update(&segment(id, Done, text), 0);
        }
        fixing.finish()
    }

    fn fixed(outcome: Result<Outcome, Miss>) -> Fixed {
        let Ok(Outcome::Fixed(fixed)) = outcome else { panic!("{outcome:?}") };
        *fixed
    }

    #[test]
    fn text_behind_the_cursor_is_swapped_and_restored() {
        let read = "네. 목요일에 봐요.";
        let done = fixed(say(Fixing::behind("목요일에 봐요.", read), &["목요일을.", "금요일로 바꿔."]));
        let (was, now) = ("목요일에 봐요.".to_owned(), "금요일에 봐요.".to_owned());
        assert_eq!((done.swap.place, &done.swap.from, &done.swap.to), (Place::Behind, &was, &now));
        assert_eq!(done.summary, "금요일로 바꿈");
        assert!(done.undo.fits("네. 금요일에 봐요."));
        for moved in [
            "",
            "금요일에 봐요.",
            "또 네. 금요일에 봐요.",
            "네. 금요일에 봐요. ",
            "네. 목요일에 봐요.",
            "아. 금요일에 봐요.",
        ] {
            assert!(!done.undo.fits(moved), "{moved}");
        }
        let undo = done.undo.swap();
        assert_eq!((undo.place, undo.from, undo.to), (Place::Behind, now, was));
        let fixing = Fixing::behind("목요일", "목요일 휴가, 목요일").unwrap();
        assert!(fixing.stands("목요일 휴가, 목요일") && !fixing.stands("목요일") && !fixing.stands("목요일 휴가, "));
        // 그 사이에 글이 바뀌었으면 듣지 않는다.
        assert_eq!(Fixing::behind("목요일에 봐요.", "네. 목요일에").unwrap_err(), Miss::Moved);
    }

    #[test]
    fn the_line_at_the_cursor_is_fixed_when_nothing_else_is() {
        for (before, after, wanted) in [
            ("내일 봐요", "", Some(("내일 봐요", 0))),
            ("네.\n  내일 봐요. ", "\n끝", Some(("내일 봐요. ", 0))),
            // 커서가 줄의 가운데나 맨 앞에 있다.
            ("네.\n내일 ", "세 시에 봐요. \n끝", Some(("내일 세 시에 봐요.", 8))),
            ("", "내일 봐요", Some(("내일 봐요", 5))),
            ("  ", "내일 봐요", Some(("내일 봐요", 5))),
            ("네.\n", "내일 😀", Some(("내일 😀", 5))),
            ("사진\u{fffc} 어때", "요?\u{fffc} 둘", Some(("어때요?", 2))),
            ("\u{fffd}내일", " 봐요\u{fffd}", Some(("내일 봐요", 3))),
            ("", "", None),
            ("네.\n", "\n끝", None),
            ("  ", " ", None),
            ("사진\u{fffc}", "\u{fffc}", None),
        ] {
            let found = Fixing::line(before, after);
            let found = found.as_ref().map(|line| (line.target.as_str(), line.ahead));
            assert_eq!(found, wanted, "{before:?} {after:?}");
        }
        assert_eq!(Miss::Empty.text(), "고칠 글이 없습니다");
    }

    #[test]
    fn a_long_line_is_cut_around_the_sentence_at_the_cursor() {
        let sentence = |i: usize| format!("{i}{}요.", "가나 ".repeat(40));
        let long = (0..9).map(sentence).collect::<Vec<_>>().join(" ");
        for cursor in long.char_indices().map(|(at, _)| at).chain([long.len()]) {
            let Line { target, ahead } = Fixing::line(&long[..cursor], &long[cursor..]).unwrap();
            assert!(target.chars().count() <= rewrite::LONGEST && target.ends_with("요."), "{cursor}");
            // 커서를 옮긴 자리의 바로 앞에 고칠 글이 있다.
            let at = long[..cursor].encode_utf16().count() as i32 + ahead;
            let moved = String::from_utf16(&long.encode_utf16().take(at as usize).collect::<Vec<_>>()).unwrap();
            assert!(moved.ends_with(&target), "{cursor}");
            // 커서가 있는 문장이 들어 있다.
            let here = long[..cursor].matches(". ").count();
            assert!(target.contains(&sentence(here)), "{cursor}");
        }
        // 문장 하나가 길거나 띄어쓰기도 없다.
        for text in
            ["가나 ".repeat(400), "가".repeat(1200), format!("{} ", "가".repeat(600)), format!(" {}", "가".repeat(600))]
        {
            for cursor in [0, 3, text.len() / 3 / 2 * 3, text.trim_end().len(), text.len()] {
                let cursor = (cursor..).find(|at| text.is_char_boundary(*at)).unwrap();
                let Line { target, ahead } = Fixing::line(&text[..cursor], &text[cursor..]).unwrap();
                assert!((1..=rewrite::LONGEST).contains(&target.chars().count()), "{cursor}");
                let at = (text[..cursor].encode_utf16().count() as i32 + ahead) as usize;
                assert!(text.chars().take(at).collect::<String>().ends_with(&target), "{cursor}");
            }
        }
    }

    #[test]
    fn selected_text_is_replaced_where_it_is() {
        let done = fixed(say(Fixing::selected("내일 봐요", 5, "네. "), &["내일은 빼"]));
        assert_eq!(
            (done.swap.place, done.swap.from.as_str(), done.swap.to.as_str()),
            (Place::Selected, "내일 봐요", "봐요")
        );
        // 맨 앞에 같은 낱말이 있어도 그 자리로 보지 않는다.
        let done = fixed(say(Fixing::selected("목요일", 3, "금요일 휴가, "), &["목요일을 금요일로 바꿔"]));
        assert!(done.undo.fits("금요일 휴가, 금요일") && !done.undo.fits("금요일"));
        // 읽는 길이보다 앞에 글이 더 있다.
        let long = "가".repeat(BEFORE);
        let done = fixed(say(Fixing::selected("목요일", 3, &long), &["목요일을 금요일로 바꿔"]));
        assert!(done.undo.fits(&format!("{long}금요일")) && done.undo.fits(&format!("나{long}금요일")));
        assert!(!done.undo.fits("가가금요일"));
        let done = fixed(say(Fixing::selected("내일 봐요", 5, "네. "), &["내일은 빼"]));
        assert_eq!(done.summary, "내일 뺌");
        // 앱이 글을 잘라서 알려 줬거나 그림이 섞여 있다.
        assert_eq!(Fixing::selected("내일", 5, "").unwrap_err(), Miss::Unreadable);
        assert_eq!(Fixing::selected("내일\u{fffc}", 3, "").unwrap_err(), Miss::Unreadable);
    }

    #[test]
    fn removed_text_comes_back_only_to_its_place() {
        let done = fixed(say(Fixing::behind("내일", "네. 내일"), &["내일 빼 줘"]));
        assert_eq!(done.swap.to, "");
        assert!(done.undo.fits("네. "));
        assert!(!done.undo.fits("") && !done.undo.fits("아니. 네. "));
        assert_eq!(done.undo.swap().edits(), [(0..0, "내일".to_owned())]);
    }

    #[test]
    fn a_miss_says_why() {
        let miss = |said: &[&str]| match say(Fixing::behind("목요일에 봐요.", "목요일에 봐요."), said) {
            Ok(Outcome::Unread(unread)) => unread.miss().text(),
            outcome => outcome.unwrap_err().text(),
        };
        assert_eq!(miss(&["더 공손하게"]), Miss::NoWriter.text());
        assert_eq!(miss(&[]), "들은 말이 없습니다");
        assert_eq!(Miss::Unread.text(), "'목요일을 금요일로'처럼 말해 주세요");
        assert_eq!(miss(&["수요일을 금요일로 바꿔"]), "'수요일'을 찾지 못했습니다");
        assert_eq!(miss(&["회의는 빼"]), "'회의'를 찾지 못했습니다");
        // 글에 없는 때나 수는 언어 모델에 맡기지 않는다. 낱말은 뜻으로 가리킨 것일 수 있다.
        let on = |target: &str, said: &str| say(Fixing::behind(target, target), &[said]);
        let missing = |what: &str| Err(Miss::Missing(what.to_owned()));
        const CLUB: &str = "이번 모임은 금요일 7시입니다.";
        for (said, what) in [
            ("토요일을 일요일로 바꿔 줘", "토요일"),
            ("토요일은 일요일로 바꿔 줘", "토요일"),
            ("토요일 말고 일요일로 바꿔 줘", "토요일"),
            ("8시가 아니라 9시야", "8시"),
            ("토요일은 빼 줘", "토요일"),
            ("금요일을 일요일로, 8시를 9시로 바꿔 줘", "8시"),
            ("두 개를 세 개로 바꿔 줘", "두 개"),
        ] {
            assert_eq!(on(CLUB, said), missing(what), "{said}");
        }
        for (target, said) in [
            (CLUB, "회식을 산행으로 바꿔 줘"),
            ("내일 오후 3시에 봐요.", "내일 세 시를 네 시로 바꿔 줘"),
            ("내일 오후 3시 30분에 봐요.", "내일 세 시 반을 네 시로 바꿔 줘"),
            ("1. 청소\n2. 빨래", "5번은 빼 줘"),
            ("사과, 배, 포도", "두 번째는 빼 줘"),
            (CLUB, "두 줄을 한 줄로 바꿔 줘"),
            // 글에 있지만 표기가 다르다.
            ("회비는 15,000원이에요.", "만 오천 원을 이만 원으로 바꿔 줘"),
            ("회의는 오후 2:30에 시작해요.", "두 시 반을 세 시로 바꿔 줘"),
            ("회의는 14:30에 시작해요.", "14시 30분을 15시로 바꿔 줘"),
            ("회의는 15시예요.", "세 시를 네 시로 바꿔 줘"),
            ("담주 월욜에 봐.", "월요일을 화요일로 바꿔 줘"),
            ("낼 3시에 봐.", "내일을 모레로 바꿔 줘"),
            ("3번 출구에서 봐요.", "3을 5로 바꿔 줘"),
            ("3명이 가요.", "세 사람을 네 사람으로 바꿔 줘"),
            ("See you on Friday.", "금요일을 토요일로 바꿔 줘"),
        ] {
            assert!(matches!(on(target, said), Ok(Outcome::Unread(_))), "{said}");
        }
        let done = fixed(on("1. 청소\n2. 빨래\n3. 장보기", "빨래는 빼 줘"));
        assert_eq!((done.swap.to.as_str(), done.summary.as_str()), ("1. 청소\n2. 장보기", "빨래 뺌"));
        let twice = say(Fixing::behind("월요일과 월요일", "월요일과 월요일"), &["월요일은 빼"]);
        assert_eq!(twice.unwrap_err().text(), "두 곳에 있어 바꾸지 않았습니다");
        let undo = say(Fixing::behind("목요일에 봐요.", "목요일에 봐요."), &["되돌려 줘."]);
        assert_eq!(undo, Ok(Outcome::Undo));
    }

    #[test]
    fn listening_ends_a_second_after_the_last_word() {
        let mut fixing = Fixing::behind("목요일", "목요일").unwrap().listen(5, 600, 0);
        assert!(!fixing.owns(4) && fixing.owns(5));
        assert_eq!(fixing.quiet(), Some(10_000));
        fixing.update(&segment(5, Listening, ""), 100);
        assert_eq!(fixing.quiet(), None);
        // 말인지 소음인지는 전사해야 안다. 전사가 늦게 끝나도 더 기다리지 않는다.
        fixing.update(&segment(5, Queued, ""), 1000);
        assert_eq!(fixing.quiet(), None);
        fixing.update(&segment(5, Done, "목요일을."), 1300);
        assert_eq!(fixing.quiet(), Some(1400));
        // 다시 말하면 끝까지 듣는다.
        fixing.update(&segment(6, Listening, ""), 1350);
        assert_eq!(fixing.quiet(), None);
        fixing.drop(6, 2000);
        assert_eq!((fixing.quiet(), fixing.said()), (Some(2000), "목요일을.".to_owned()));
        let scripted = fixing.scripted(Some("되돌려".to_owned()));
        assert_eq!(scripted.finish(), Ok(Outcome::Undo));
        // 기침은 지시를 끝내지 않는다. 말이 없으면 언젠가는 끝낸다.
        let mut fixing = Fixing::behind("목요일", "목요일").unwrap().listen(5, 600, 0);
        fixing.update(&segment(5, Listening, ""), 0);
        fixing.update(&segment(5, Queued, ""), 700);
        fixing.update(&segment(5, Empty, ""), 1000);
        assert_eq!((fixing.quiet(), fixing.said()), (Some(11_000), String::new()));
        // 전사하지 못했으면 그 까닭을 이미 알렸다.
        fixing.update(&segment(6, SegmentState::Failed, ""), 2000);
        assert_eq!(fixing.quiet(), Some(2400));
        fixing.tell();
        assert_eq!(fixing.finish(), Err(Miss::Told));
    }
}
