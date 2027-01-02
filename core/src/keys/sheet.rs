//! 입력란에서 커서 앞에 있는 글의 사본.
//!
//! 입력란의 글은 다른 프로세스에 있어 읽는 데 시간이 걸린다. 키를 누를 때마다 읽지 않도록 넣고 지운 것을 여기에도 적용한다.

use super::{Action, Caps, Cursor, Text, cheonjiin::Composer};
use crate::keyboard::BEFORE;

/// 글이 이보다 길어지면(UTF-8 길이) 앞을 버리고 `KEPT`만큼 남긴다.
const LONGEST: usize = 512;
const KEPT: usize = 256;

/// 늦게 온 알림인지 가려내려고 읽는 가장 긴 글(UTF-16 길이).
const FARTHEST: usize = 4096;

/// 시스템이 아직 알려 주지 않은 커서 위치의 수.
const PENDING: usize = 32;

/// 다시 열린 입력란에 있는, 조합 중이던 글의 상태.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// 커서 바로 앞에 그대로 있다. 조합하던 글이 없으면 앞의 글이 그대로 있다.
    Same,
    /// 그 앞의 글만 있다. 글이 바뀌자마자 입력란을 다시 여는 앱에서는, 글쇠 하나로 앞의 글자를 확정하고 새 글자를 조합하면 새 글자가 옛 입력란으로
    /// 가서 없어진다.
    Lost,
    /// 마지막 글쇠가 바꾸기 전의 글이 있다. 글쇠를 누른 순간에 입력란이 다시 열려, 바꾼 글이 옛 입력란으로 가서 없어졌다.
    Behind,
    /// 말한 글의 뒤에 줄 세운 글이다. 입력란의 글은 말한 글과 함께 맞추므로 견주지 않는다.
    Queued,
    /// 앱이 글을 바꿨거나 비웠거나, 다른 입력란이다.
    Changed,
}

/// 조합 중인 글과, 그 앞의 확정된 글. 나머지는 [`Sheet`]의 것과 같다.
#[derive(Clone, Debug)]
pub struct Carried {
    composer: Composer,
    before: String,
    parted: bool,
    joined: usize,
    shown: Text,
    earlier: Vec<Text>,
}

/// 바꾸기 전의 글을 기억하는 수. 입력란이 다시 열리는 사이에 누를 수 있는 글쇠의 수다.
const EARLIER: usize = 4;

#[derive(Debug)]
pub struct Sheet {
    /// 커서 앞의 확정된 글.
    before: String,
    /// 빈 칸에서부터 이 키보드의 글쇠로만 적은 글인지 여부.
    typed: bool,
    composer: Composer,
    /// 끝난 글자를 확정하지 않고 조합 중인 글의 앞에 이어 두는지 여부. 글이 바뀔 때마다 입력란을 다시 여는 앱에서 켠다. 글쇠 하나로 글을 두 번
    /// 바꾸면 입력란도 두 번 다시 열리고, 그사이에 누른 글쇠가 옛 입력란으로 가서 없어진다.
    joins: bool,
    /// `before`의 끝에서, 끝났지만 아직 확정하지 않아 밑줄이 있는 글의 UTF-8 길이.
    joined: usize,
    /// 마지막 글쇠가 앞의 글자를 확정하고 새 글자를 조합했는지 여부. 입력란에는 둘로 나눠 보낸다.
    parted: bool,
    /// 마지막으로 입력란에 보낸, 밑줄이 있는 글.
    shown: Text,
    /// 같은 자리에 그 전에 보낸 글. 먼저 보낸 것부터 있다. 입력란에 들어간 것을 알면 잊는다.
    earlier: Vec<Text>,
    /// 입력란이 다시 열렸는데 읽지 못해 놓아 둔 조합. 앱이 잇달아 다시 열면 첫 번째에는 읽지 못한다.
    aside: Option<Carried>,
    /// 커서의 위치. 고른 글이 있으면 그 시작이다. 알 수 없으면 `None`.
    at: Option<i32>,
    /// 글을 골랐는지 여부.
    selected: bool,
    /// 글을 읽을 수 없는 입력란인지 여부.
    raw: bool,
    /// 이 키보드가 글을 바꿔 지나온 커서 위치. 시스템은 나중에, 일부를 건너뛰며 알려 준다.
    pending: Vec<i32>,
    seen: Cursor,
    pub out: Vec<Action>,
}

impl Sheet {
    pub fn new() -> Self {
        Self {
            before: String::with_capacity(LONGEST + Text::MAX),
            typed: false,
            composer: Composer::default(),
            joins: false,
            joined: 0,
            parted: false,
            shown: Text::EMPTY,
            earlier: Vec::with_capacity(EARLIER),
            aside: None,
            at: None,
            selected: false,
            raw: false,
            pending: Vec::with_capacity(PENDING),
            seen: Cursor { start: -1, end: -1, composed: -1 },
            out: Vec::with_capacity(64),
        }
    }

    pub fn open(&mut self, before: &str, cursor: Cursor, raw: bool) {
        self.composer = Composer::default();
        self.joined = 0;
        self.start_over();
        self.raw = raw;
        self.seen = cursor;
        self.read(before);
    }

    /// 입력란의 글과 조합하던 글을 모두 버린다. 입력란을 열면 다시 읽는다.
    pub fn forget(&mut self) {
        self.open("", Cursor { start: -1, end: -1, composed: -1 }, self.raw);
        self.aside = None;
        self.out.clear();
    }

    /// 다시 열린 같은 입력란의 커서 앞의 글이 `before`일 때, 조합 중인 글을 이어서 조합할 수 있는지 여부.
    pub fn standing(&self, before: &str) -> Standing {
        let composed = self.composed();
        // 읽는 길이에서 잘린 글이면 아는 글보다 짧다. 이모지의 가운데에서 잘리면 하나 모자란다.
        let cut = units(before) + 1 >= BEFORE;
        let same = |rest: &str| is_same(rest, &self.before, cut);
        if before.strip_suffix(&*composed).is_some_and(same) {
            Standing::Same
        } else if self.parted && !composed.is_empty() && !self.before.is_empty() && same(before) {
            Standing::Lost
        } else if self.behind(before).is_some() {
            Standing::Behind
        } else {
            Standing::Changed
        }
    }

    /// 커서 앞의 글 `before`의 끝에 있는, 마지막으로 보낸 글보다 먼저 보낸 글.
    pub fn behind(&self, before: &str) -> Option<Text> {
        let known = &self.before[..self.before.len() - self.joined];
        let cut = units(before) + 1 >= BEFORE;
        let there = |old: &&Text| before.strip_suffix(&***old).is_some_and(|rest| is_same(rest, known, cut));
        self.earlier.iter().rev().filter(|_| !self.underlined().is_empty()).find(there).copied()
    }

    /// 입력란의 다른 자리에서 새로 조합한다. 그 전에 보낸 글로 되돌아갈 수 없다.
    fn start_over(&mut self) {
        self.shown = Text::EMPTY;
        self.earlier.clear();
    }

    /// 다시 열린 입력란을 읽지 못했다. 글쇠를 누르기 전에 또 열리면 이어 갈 수 있게 조합을 놓아 둔다.
    pub fn put_aside(&mut self) {
        if !self.underlined().is_empty() {
            self.aside = self.carry();
        }
    }

    /// 조합 중인 글을 다른 자판에서 이어 갈 수 있게 떼어 낸 것. 조합하는 글이 없으면 놓아 둔 것이고, 그것도 없으면 `None`이다.
    pub fn carry(&self) -> Option<Carried> {
        if self.underlined().is_empty() {
            return self.aside.clone();
        }
        let (composer, before) = (self.composer, self.before.clone());
        let (shown, earlier) = (self.shown, self.earlier.clone());
        Some(Carried { composer, before, parted: self.parted, joined: self.joined, shown, earlier })
    }

    /// [`Self::carry`]로 떼어 낸 조합을 놓아 둔다. 입력란의 글을 확인한 뒤 [`Self::take_up`]으로 든다.
    pub fn take_over(&mut self, carried: Carried) {
        self.joins |= carried.joined > 0;
        self.aside = Some(carried);
    }

    /// 놓아 둔 조합이 있으면 다시 든다.
    pub fn take_up(&mut self) {
        if let Some(Carried { composer, before, parted, joined, shown, earlier }) = self.aside.take() {
            (self.composer, self.before, self.parted, self.joined) = (composer, before, parted, joined);
            (self.shown, self.earlier) = (shown, earlier);
        }
    }

    /// 글쇠를 눌렀다. 놓아 둔 조합은 더 이을 수 없다.
    pub fn leave_aside(&mut self) {
        self.aside = None;
    }

    /// 같은 입력란이 다시 열렸다. 조합 중인 글을 그대로 두고 이어서 조합한다. `standing`이 [`Standing::Same`]이 아니면 그 글은 없어져서
    /// 다시 넣은 것이다. `before`와 `cursor`는 넣기 전의 것이다.
    pub fn reopen(&mut self, before: &str, cursor: Cursor, standing: Standing) {
        let composed = self.composed();
        let shown = units(&composed) as i32;
        self.seen = Cursor { composed: if shown > 0 { cursor.end } else { -1 }, ..cursor };
        let old = self.behind(before).filter(|_| standing == Standing::Behind);
        let put = match (standing, old) {
            (Standing::Lost, _) => {
                self.read(before);
                Some(shown)
            }
            (_, Some(old)) => {
                let rest = before.strip_suffix(&*old).unwrap_or(before);
                let joined = &self.before[self.before.len() - self.joined..];
                let put = units(&self.underlined()) as i32 - units(&old) as i32;
                self.read(&format!("{rest}{joined}"));
                Some(put)
            }
            (Standing::Queued, _) => {
                let underlined = self.underlined();
                let joined = underlined.strip_suffix(&*composed).unwrap_or_default();
                let rest = before.strip_suffix(&*underlined).unwrap_or(before);
                self.read(&format!("{rest}{joined}"));
                None
            }
            _ => {
                self.read(before.strip_suffix(&*composed).unwrap_or(before));
                None
            }
        };
        if let (Some(put), Some(at)) = (put, self.at) {
            // 다시 넣기 전의 자리를 늦게 알려 오기도 한다.
            self.pending.push(at);
            self.reach(put);
        }
        self.start_over();
        self.shown = self.underlined();
    }

    /// 입력란의 글을 읽었다. 아는 글이 아니면 받아쓴 글이나 붙여넣은 글이 들어왔거나 커서가 옮겨진 것이다.
    fn read(&mut self, before: &str) {
        let known = self.typed && before == self.before;
        self.typed = known || before.is_empty() && self.seen.start == 0 && self.seen.end == 0;
        self.before.clear();
        self.before.push_str(tail(before, KEPT));
        self.at = Some(self.seen.start).filter(|&at| at >= 0);
        self.selected = self.seen.start != self.seen.end;
        self.pending.clear();
    }

    /// 시스템이 마지막으로 알린 커서.
    pub fn seen(&self) -> Cursor {
        self.seen
    }

    /// 커서 앞의 확정된 글.
    pub fn before(&self) -> &str {
        &self.before
    }

    /// 조합 중인 마지막 글자.
    pub fn glyph(&self) -> Option<char> {
        self.composer.glyph()
    }

    /// 조합 중인 글.
    pub fn composed(&self) -> Text {
        self.composer.text()
    }

    /// 입력란에서 밑줄이 있는 글. 이어 둔 글과 조합 중인 글이다.
    pub fn underlined(&self) -> Text {
        self.before[self.before.len() - self.joined..].chars().chain(self.composed().chars()).collect()
    }

    /// 끝난 글자를 확정하지 않고 이어 둘지 정한다. 이미 이어 둔 글은 그대로 둔다.
    pub fn join(&mut self, joins: bool) {
        self.joins = joins;
    }

    /// 커서가 입력란의 맨 앞에 있어 지울 글이 없는지 여부. 알 수 없으면 거짓이다.
    pub fn is_empty(&self) -> bool {
        self.at == Some(0) && !self.selected
    }

    /// 입력란의 첫머리까지 알고 있는지 여부.
    pub fn whole(&self) -> bool {
        let composed = units(&self.composed());
        self.at.is_none_or(|at| at as usize <= units(&self.before) + composed)
    }

    /// 글 전체를 이 키보드의 글쇠로 적었는지 여부.
    pub fn is_typed(&self) -> bool {
        self.typed && self.whole()
    }

    /// 이 자리에 적는 영어 글자를 대문자로 시작할지 여부.
    pub fn starts_capital(&self, caps: Caps) -> bool {
        self.glyph().is_none() && capital(&self.before, caps, self.whole())
    }

    /// 자모 하나를 조합한다.
    pub fn jamo(&mut self, jamo: char) {
        let had = self.composed();
        let done = self.composer.jamo(jamo);
        self.follow(had, done);
    }

    /// 천지인의 키 하나를 조합한다.
    pub fn stroke(&mut self, key: char, now: u64) {
        let had = self.composed();
        let done = self.composer.press(key, now);
        self.follow(had, done);
    }

    /// 조합이 `had`에서 바뀌고 `done`이 끝난 것을 입력란에 옮긴다.
    fn follow(&mut self, had: Text, done: Text) {
        let mut shown = units(&had) as i32;
        self.selected = false;
        let fits = self.joined + done.len() + self.composed().len() <= Text::MAX;
        self.parted = false;
        if !done.is_empty() && self.joins && !self.raw && fits {
            self.push(&done);
            self.joined += done.len();
            shown -= units(&done) as i32;
        } else if !done.is_empty() {
            let whole = self.joined_with(&done);
            self.push(&done);
            (self.parted, self.joined) = (true, 0);
            self.start_over();
            self.out.push(Action::Commit(whole));
            self.reach(units(&done) as i32 - shown);
            shown = 0;
        }
        self.compose();
        self.reach(units(&self.composed()) as i32 - shown);
    }

    /// 조합 중인 글을 보여 준다. 키 입력만 받는 입력란은 조합을 다루지 못하므로, 글자가 끝나면 한 번에 넣는다.
    fn compose(&mut self) {
        if self.raw {
            return;
        }
        let text = self.underlined();
        if !self.shown.is_empty() {
            if self.earlier.len() == EARLIER {
                self.earlier.remove(0);
            }
            self.earlier.push(self.shown);
        }
        self.shown = text;
        self.out.push(Action::Compose(text));
    }

    /// 이어 둔 글의 뒤에 `text`를 붙인 것.
    fn joined_with(&self, text: &str) -> Text {
        self.before[self.before.len() - self.joined..].chars().chain(text.chars()).collect()
    }

    /// 확정된 글을 넣는다. 조합 중이던 글은 앞에 그대로 둔다.
    pub fn put(&mut self, text: &str) {
        self.finish();
        self.commit(text);
    }

    /// 조합 중이던 글을 없애고 확정된 글을 넣는다.
    pub fn swap(&mut self, text: &str) {
        let composed = units(&self.composed());
        let whole = self.joined_with(text);
        self.composer = Composer::default();
        self.at = self.at.map(|at| at - composed as i32);
        self.joined = 0;
        self.start_over();
        self.out.push(Action::Commit(whole));
        self.push(text);
        self.reach(units(text) as i32);
    }

    fn commit(&mut self, text: &str) {
        let Some(short) = Text::new(text) else { return };
        self.out.push(Action::Commit(short));
        self.start_over();
        self.push(text);
        self.reach(units(text) as i32);
    }

    fn push(&mut self, text: &str) {
        self.before.push_str(text);
        self.selected = false;
        if self.before.len() > LONGEST {
            let cut = self.before.len() - tail(&self.before, KEPT).len();
            self.before.drain(..cut);
        }
    }

    /// 다른 곳에서 커서 바로 앞의 확정된 글 `from`을 `to`로 바꿨다.
    pub fn rewritten(&mut self, from: &str, to: &str) {
        self.typed = false;
        self.joined = 0;
        self.start_over();
        let kept = self.before.strip_suffix(from).map_or(0, str::len);
        self.before.truncate(kept);
        self.push(to);
        self.reach(units(to) as i32 - units(from) as i32);
    }

    /// 조합 중인 글을 확정한다.
    pub fn finish(&mut self) {
        let text = std::mem::take(&mut self.composer).text();
        if !text.is_empty() || self.joined > 0 {
            self.push(&text);
            self.joined = 0;
            self.start_over();
            self.out.push(if self.raw { Action::Commit(text) } else { Action::Finish });
        }
    }

    /// 글쇠 하나나 글자 하나를 지운다.
    pub fn delete(&mut self) {
        let had = self.composed();
        if self.composer.pop() {
            self.parted = false;
            self.compose();
            self.reach(units(&self.composed()) as i32 - units(&had) as i32);
        } else if self.joined > 0 {
            // 커서 앞을 지우는 것은 밑줄이 있는 글을 건너뛴다.
            let last = self.before.pop().map_or(0, char::len_utf8);
            self.joined -= last;
            self.compose();
            self.reach(-1);
        } else if self.selected || self.raw || self.before.is_empty() {
            self.out.push(Action::Erase);
            // 고른 글을 지우면 커서는 그 시작에 있다. 모르는 글을 지웠으면 다시 읽어야 한다.
            if !std::mem::take(&mut self.selected) && self.at != Some(0) {
                self.lose();
            } else {
                self.reach(0);
            }
            if self.raw {
                self.before.pop();
            }
        } else {
            self.cut(last_cluster(&self.before));
        }
    }

    /// 낱말 하나와 그 뒤의 공백을 지운다.
    pub fn delete_word(&mut self) {
        if self.joined > 0 {
            self.finish();
        }
        if self.selected || self.raw || (self.before.is_empty() && self.glyph().is_none()) {
            return self.delete();
        }
        if self.glyph().is_some() {
            let gone = units(&std::mem::take(&mut self.composer).text());
            self.start_over();
            self.out.push(Action::Compose(Text::EMPTY));
            self.reach(-(gone as i32));
        }
        let kept = self.before.trim_end();
        let word = kept.trim_end_matches(is_word);
        let left = if word.len() < kept.len() {
            word
        } else {
            kept.trim_end_matches(|c: char| !is_word(c) && !c.is_whitespace())
        };
        self.cut(self.before.len() - left.len());
    }

    /// 확정된 글의 끝에서 이만큼(UTF-8 길이) 지운다.
    pub fn cut(&mut self, length: usize) {
        let left = self.before.len() - length;
        let gone = units(&self.before[left..]);
        if gone > 0 {
            self.before.truncate(left);
            self.out.push(Action::Delete(gone as u16));
            self.reach(-(gone as i32));
        }
    }

    /// 커서가 어디로 갔는지 알 수 없다.
    pub fn lose(&mut self) {
        self.at = None;
        self.pending.clear();
    }

    /// 앱이 글이나 고른 곳을 바꾸게 했다. 커서 앞의 글도, 고른 글이 있는지도 알 수 없다. 앱이 알려 주지 않아도, 다음에 지울 때는 고른 글까지
    /// 지우는 [`Action::Erase`]를 쓴다.
    pub fn unknow(&mut self) {
        self.lose();
        self.before.clear();
        self.typed = false;
    }

    fn reach(&mut self, moved: i32) {
        let Some(at) = &mut self.at else { return };
        *at = (*at + moved).max(0);
        if self.pending.len() == PENDING {
            self.pending.remove(0);
        }
        self.pending.push(*at);
    }

    /// 커서가 옮겨졌다. 이 키보드가 옮긴 것이 아니면 `true`.
    pub fn moved(&mut self, cursor: Cursor) -> bool {
        self.seen = cursor;
        // 키 입력만 받는 입력란에는 조합 중인 글자가 아직 없어 위치를 견줄 수 없다.
        if cursor.start < 0 || self.raw {
            return false;
        }
        if cursor.start != cursor.end {
            return true;
        }
        // 조합하던 글을 모두 지웠으면 밑줄이 없다.
        let underlined = if self.underlined().is_empty() { -1 } else { cursor.end };
        if self.at == Some(cursor.start) && cursor.composed == underlined {
            // 마지막으로 보낸 글이 들어갔다.
            self.earlier.clear();
        }
        if let Some(i) = self.pending.iter().position(|&at| at == cursor.start) {
            // 조합만 끝나도 같은 위치를 다시 알리므로 찾은 것은 남긴다.
            self.pending.drain(..i);
            return false;
        }
        self.at != Some(cursor.start) || self.selected
    }

    /// 조합하는 동안 알고 있던 자리에서 커서가 늘어난 만큼(UTF-16 길이). 시스템이 조합하는 글의 앞을 커서로 알렸다고 본 것이다.
    fn grown(&self) -> i32 {
        let shown = units(&self.composed()) as i32;
        self.at.map_or(0, |at| self.seen.start - (at - shown))
    }

    /// [`Self::sync`]에 넘길, 커서 앞의 글을 읽는 길이(UTF-16).
    ///
    /// 말한 글의 알림이 늦게 왔을 수 있으면 그 글의 앞까지 읽어야 알고 있던 글과 견줄 수 있다.
    pub fn reading(&self) -> usize {
        let grown = usize::try_from(self.grown()).unwrap_or(0);
        let late = self.seen.composed == -1 && self.glyph().is_some();
        if late && grown <= FARTHEST { BEFORE + grown } else { BEFORE }
    }

    /// `rest`가 알고 있던 커서 앞의 글에 `added`(UTF-16 길이)만큼 더 들어간 글인지 여부. 견줄 글이 남지 않으면 거짓이다.
    fn has_grown(&self, rest: &str, added: i32) -> bool {
        let mut left = added;
        let mut known = rest.chars();
        while left > 0 {
            let Some(c) = known.next_back() else { return false };
            left -= c.len_utf16() as i32;
        }
        let known = known.as_str().trim_start_matches('\u{fffd}');
        added > 0 && left == 0 && !known.is_empty() && self.before.ends_with(known)
    }

    /// 커서 앞의 글을 [`Self::reading`]만큼 다시 읽었다. 조합을 이어 가면 `true`.
    pub fn sync(&mut self, before: &str) -> bool {
        let Cursor { start, end, composed } = self.seen;
        // 앱이 글의 다른 곳을 고쳤거나 비웠어도, 커서가 조합 중인 글의 바로 뒤에 있으면 이어서 조합할 수 있다.
        let composed_text = self.composed();
        let rest = before.strip_suffix(&*composed_text).filter(|_| !composed_text.is_empty());
        // 말한 글이 들어간 자리를 조합을 시작한 뒤에 알리기도 한다. 그때 알린 커서는 조합 중인 글의 바로 앞이다.
        let shown = units(&composed_text) as i32;
        let late = composed == -1
            && if units(before) < self.reading() {
                start + shown == units(before) as i32
            } else {
                rest.is_some_and(|rest| self.has_grown(rest, self.grown()))
            };
        // 늦게 반영하는 앱은 마지막 글쇠가 바꾸기 전의 글자나, 그 글자를 치기 전의 글을 준다.
        let rest = rest.or_else(|| {
            let known = composed == end && shown > 0 && self.joined == 0;
            let older = |old: &Text| before.strip_suffix(&**old).filter(|_| !old.is_empty());
            let unseen = units(before) < self.reading() && units(before) as i32 + shown == start;
            self.earlier.iter().rev().find_map(older).or(unseen.then_some(before)).filter(|_| known)
        });
        let rest = rest.filter(|_| start == end && (composed == end || late));
        // 이어 둔 글까지 그대로 있어야 한다.
        let joined = &self.before[self.before.len() - self.joined..];
        let rest = rest.filter(|rest| rest.ends_with(joined));
        if rest.is_none() {
            self.finish();
        } else if late {
            self.seen = Cursor { start: start + shown, end: end + shown, composed: end + shown };
        }
        self.read(rest.unwrap_or(before));
        rest.is_some()
    }
}

/// 읽은 글 `rest`가 알고 있는 글 `known`인지 여부. 아는 글보다 길 수 있고, 읽는 길이에서 잘렸으면(`cut`) 짧을 수도 있다.
fn is_same(rest: &str, known: &str, cut: bool) -> bool {
    let rest = rest.trim_start_matches('\u{fffd}');
    let longer = !known.is_empty() && rest.ends_with(known);
    rest == known || longer || cut && !rest.is_empty() && known.ends_with(rest)
}

/// 글의 끝에서 `length`(UTF-8 길이)를 넘지 않는 만큼.
fn tail(text: &str, length: usize) -> &str {
    let start = text.len().saturating_sub(length);
    &text[text.ceil_char_boundary(start)..]
}

pub fn units(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// 낱말을 이루는 글자인지 여부.
pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '’')
}

/// 글을 마지막 낱말과 그 앞으로 나눈다.
pub fn split_word(text: &str) -> (&str, &str) {
    text.split_at(text.trim_end_matches(is_word).len())
}

/// `before`의 뒤에 적는 글자를 대문자로 시작할지 여부. `whole`은 `before`가 입력란의 첫머리부터인지 여부다.
pub fn capital(before: &str, caps: Caps, whole: bool) -> bool {
    let text = before.trim_end();
    let space = &before[text.len()..];
    match caps {
        Caps::Never => false,
        Caps::Always => true,
        Caps::Words => {
            if before.is_empty() {
                whole
            } else {
                !space.is_empty()
            }
        }
        Caps::Sentences if text.is_empty() => whole || space.contains('\n'),
        Caps::Sentences if space.contains('\n') => true,
        Caps::Sentences if space.is_empty() => false,
        Caps::Sentences => {
            let text = text.trim_end_matches(['"', '\'', ')', ']', '”', '’']);
            // e.g.처럼 안에 마침표가 있는 말은 약어다.
            let word = text.rsplit(char::is_whitespace).next().unwrap_or_default();
            let short = word.strip_suffix('.').is_some_and(|word| word.trim_end_matches('.').contains('.'));
            text.ends_with(['.', '?', '!', '…']) && !short
        }
    }
}

/// 지우기 한 번에 지워지는 마지막 글자의 UTF-8 길이. 이모지는 여러 코드 포인트가 글자 하나다.
fn last_cluster(text: &str) -> usize {
    const JOINER: char = '\u{200d}';
    let flag = |c: char| ('\u{1f1e6}'..='\u{1f1ff}').contains(&c);
    let mut chars = text.chars();
    let mut start = text.len();
    while let Some(c) = chars.next_back() {
        start = chars.as_str().len();
        let mark = matches!(c, '\u{300}'..='\u{36f}' | '\u{20d0}'..='\u{20ff}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}');
        if mark || c == JOINER || (c == '\n' && chars.as_str().ends_with('\r')) {
            continue;
        }
        if flag(c) {
            // 국기는 두 글자씩 짝을 이룬다.
            if chars.clone().rev().take_while(|&c| flag(c)).count() % 2 == 1 {
                chars.next_back();
                start = chars.as_str().len();
            }
            break;
        }
        if !chars.as_str().ends_with(JOINER) {
            break;
        }
    }
    text.len() - start
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_deleted_at_once() {
        for cluster in ["a", "한", "👍", "👍🏽", "❤️", "👨‍👩‍👧‍👦", "🇰🇷", "1️⃣", "🏴󠁧󠁢󠁳󠁣󠁴󠁿", "é", "\r\n", "🏳️‍🌈"]
        {
            for before in ["", "가", "x ", "😀", "🇺🇸"] {
                assert_eq!(last_cluster(&format!("{before}{cluster}")), cluster.len(), "{before}{cluster}");
            }
        }
        assert_eq!(last_cluster(""), 0);
        assert_eq!(last_cluster("🇰🇷🇺"), "🇺".len());
    }

    #[test]
    fn sentences_start_with_a_capital() {
        let table = [
            ("", true),
            ("  ", true),
            ("Hi", false),
            ("Hi ", false),
            ("Hi. ", true),
            ("Hi.", false),
            ("Really?) ", true),
            ("He said \"no.\" ", true),
            ("Hi\n", true),
            ("Hi,\n\n", true),
            ("e.g. ", false),
            ("at 5 p.m. ", false),
            ("Wait... ", true),
            ("좋아요. ", true),
        ];
        for (before, expected) in table {
            assert_eq!(capital(before, Caps::Sentences, true), expected, "{before:?}");
        }
        assert!(!capital("", Caps::Sentences, false) && !capital("", Caps::Words, false));
        assert!(capital("a ", Caps::Words, true) && !capital("a", Caps::Words, true));
        assert!(capital("a", Caps::Always, true) && !capital("", Caps::Never, true));
    }
}
