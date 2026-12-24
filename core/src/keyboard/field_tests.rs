//! 말한 글, 손으로 친 글, 커서, 앱이 하는 일을 아무 순서로 섞는 시험.
//!
//! 입력란은 Android의 `InputConnection`과 같게 움직인다. 밑줄 친 글이 있으면 넣는 글이 그것을 바꾸고, 없으면 커서에 더한다. 글을 쓰는 것은
//! 앱과 같은 [`Pen`]이고, 언제 부르는지는 `app/src/platform/android/keyboard.rs`에서 옮겨 적었다.

use std::{collections::VecDeque, convert::Infallible, ops::Range};

use super::{
    BEFORE, Edit, Field, Reading, Typing,
    pen::{Grip, Line, Pen, Written},
    spacing::Around,
    swap::{Paper, Seen, reach_end, underline_last_line},
    tidying::{Answer, Ear, Step, Tidying},
};
use crate::state::{Segment, SegmentState};

/// 입력란을 가진 앱의 성격.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum App {
    Plain,
    /// 글이 바뀔 때마다 입력란을 다시 연다. 밑줄이 풀린다.
    Restless,
    /// 글을 알려 주지 않는다.
    Blind,
    /// 줄마다 문단으로 나누는 웹의 편집기. 줄바꿈 하나를 둘로 읽어 주고, 커서는 넣은 글의 길이만큼만 옮겨 글의 끝보다 앞에 둔다.
    Paragraphs,
}

impl App {
    /// 이 앱의 입력란에 `text`를 넣었을 때 읽히는 글.
    fn shows(self, text: &str) -> String {
        if self == Self::Paragraphs { text.replace('\n', "\n\n") } else { text.to_owned() }
    }
}

/// 앱이 알린 커서. 자리는 글자 수다. `composed`는 밑줄 친 글의 끝이고 없으면 `None`이다.
#[derive(Clone, Copy, Debug)]
struct Told {
    cursor: usize,
    composed: Option<usize>,
    at: u64,
}

struct Input {
    app: App,
    text: Vec<char>,
    cursor: usize,
    underlined: Option<Range<usize>>,
    /// 밑줄을 앱이 풀었고, 키보드가 확정한 적 없는 글. 다음 결과가 바꿀 수 있다.
    loose: Option<Range<usize>>,
    /// 키보드가 아직 받지 못한 커서 알림.
    updates: VecDeque<Told>,
    reopens: bool,
    now: u64,
    /// 이때까지 읽기에 답하지 않는다. 쓰기는 받는다.
    silent: u64,
    /// 읽기에 답하는 데 걸리는 시간(ms). 키보드는 그동안 멈춘다.
    slow: u64,
    /// 앱이 입력란을 다시 여는 사이라 연결이 끊겼는지 여부. 읽기에 답하지 않고 쓰기를 버린다.
    cut: bool,
    /// 끊긴 사이에 버린 쓰기가 있는지 여부.
    dropped: bool,
    /// 사용자나 앱이 글이나 커서를 바꾼 것을 키보드가 아직 모르는지 여부.
    touched: bool,
    /// 키보드가 마지막으로 넣은 글자. 읽지 못할 때 앞의 글로 본다.
    tail: Option<char>,
}

impl Input {
    /// 앞뒤에 글이 있고 커서가 그 사이에 있는 입력란.
    fn new(app: App, (before, after): (&str, &str)) -> Self {
        let lines = |text: &str| app.shows(text);
        Self {
            app,
            text: lines(before).chars().chain(lines(after).chars()).collect(),
            cursor: lines(before).chars().count(),
            underlined: None,
            loose: None,
            updates: VecDeque::new(),
            reopens: false,
            now: 1000,
            silent: 0,
            slow: 0,
            cut: false,
            dropped: false,
            touched: false,
            tail: before.chars().last().filter(|_| app != App::Blind),
        }
    }

    fn text(&self) -> String {
        self.text.iter().collect()
    }

    fn near(&mut self) -> Option<String> {
        done(self.before(BEFORE))
    }

    fn around(&mut self) -> Around {
        match self.near() {
            Some(before) => Around::new(before, self.after()),
            None => self.tail.into(),
        }
    }

    fn after(&self) -> String {
        self.text[self.cursor..].iter().take(BEFORE).collect()
    }

    fn tell(&mut self) {
        let composed = self.underlined.as_ref().map(|range| range.end);
        self.updates.push_back(Told { cursor: self.cursor, composed, at: self.now });
    }

    /// `range`를 `text`로 바꾸고 커서를 그 뒤에 둔다.
    fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        let shorter = text.chars().count();
        let new: Vec<char> = self.app.shows(text).chars().collect();
        let put = range.start..range.start + new.len();
        self.reopens |= self.app == App::Restless && self.text[range.clone()] != new[..];
        self.text.splice(range, new);
        self.cursor = put.start + shorter;
        self.loose = None;
        put
    }

    /// 연결이 끊겼는지 여부. 쓰기 직전에 부르며, 끊겼으면 버린 것으로 적는다.
    fn is_cut(&mut self) -> bool {
        self.dropped |= self.cut;
        self.cut
    }

    /// `commitText`와 `setComposingText`.
    fn put(&mut self, text: &str, underlined: bool) {
        self.tail = text.chars().last().or(self.tail);
        if self.is_cut() {
            return;
        }
        let again = self.underlined.is_some();
        let range = self.underlined.take().unwrap_or(self.cursor..self.cursor);
        let mut put = self.replace(range, text);
        if again && self.app == App::Paragraphs {
            // 밑줄 친 글을 다시 바꾸면 밑줄의 끝도 넣은 글의 길이만큼만 간다.
            put.end = self.cursor;
        }
        self.underlined = Some(put).filter(|put| underlined && !put.is_empty());
        self.tell();
    }

    /// `finishComposingText`. 글과 커서는 그대로다.
    fn end(&mut self) {
        if self.is_cut() {
            return;
        }
        self.loose = None;
        if self.underlined.take().is_some() {
            self.tell();
        }
    }

    /// `deleteSurroundingText`. 밑줄 친 글은 지우지 않고 그 앞을 지운다.
    fn erase(&mut self, length: usize) {
        if self.is_cut() {
            return;
        }
        let end = self.underlined.as_ref().map_or(self.cursor, |range| range.start.min(self.cursor));
        let start = end.saturating_sub(length);
        let cursor = self.cursor - (end - start);
        self.replace(start..end, "");
        self.cursor = cursor;
        if let Some(range) = &mut self.underlined {
            *range = range.start - (end - start)..range.end - (end - start);
        }
        self.tell();
    }

    // 사용자와 앱이 하는 일 ------------------------------------------------------

    fn touch(&mut self, at: usize) {
        self.cursor = at.min(self.text.len());
        self.touched = true;
        self.tell();
    }

    /// 앱이 글은 두고 밑줄만 푼다.
    fn loosen(&mut self) {
        if let Some(range) = self.underlined.take() {
            self.loose = Some(range);
            self.touched = true;
            self.tell();
        }
    }

    /// 보내기를 눌러 앱이 칸을 비운다.
    fn clear(&mut self) -> String {
        let sent = self.text();
        (self.text, self.cursor, self.underlined, self.loose) = (Vec::new(), 0, None, None);
        self.touched = true;
        self.tell();
        sent
    }
}

fn done<T>(result: Result<T, Infallible>) -> T {
    let Ok(value) = result;
    value
}

/// 커서를 글의 끝으로 옮기는 데 쓰는 것만 있다.
impl Paper for Input {
    type Error = Infallible;

    fn seen(&mut self) -> Result<Option<Seen>, Infallible> {
        self.now += self.slow;
        let answers = self.app != App::Blind && !self.cut && self.now >= self.silent;
        let cursor = self.cursor as i32;
        Ok(answers.then(|| Seen::new(&self.text(), 0, cursor, cursor)).flatten())
    }

    fn select(&mut self, [start, end]: [i32; 2]) -> Result<(), Infallible> {
        assert_eq!(start, end, "nothing is selected");
        if !self.is_cut() && end as usize <= self.text.len() {
            self.cursor = end as usize;
            self.tell();
        }
        Ok(())
    }

    fn commit(&mut self, _: &str) -> Result<(), Infallible> {
        panic!("the pen writes");
    }

    fn underline(&mut self, [start, end]: [i32; 2]) -> Result<(), Infallible> {
        if !self.is_cut() {
            self.underlined = Some(start as usize..end as usize);
            self.tell();
        }
        Ok(())
    }

    fn begin(&mut self) -> Result<(), Infallible> {
        Ok(())
    }

    fn end(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

impl Line for Input {
    type Error = Infallible;

    fn reach_end(&mut self, text: &str) -> Result<bool, Infallible> {
        reach_end(self, text)
    }

    fn underline_last_line(&mut self, text: &str) -> Result<bool, Infallible> {
        underline_last_line(self, text)
    }

    fn now(&self) -> u64 {
        self.now
    }

    fn before(&mut self, units: usize) -> Result<Option<String>, Infallible> {
        // 시험의 글자는 모두 UTF-16 단위 하나다.
        self.now += self.slow;
        let from = self.cursor.saturating_sub(units);
        let answers = self.app != App::Blind && !self.cut && self.now >= self.silent;
        Ok(answers.then(|| self.text[from..self.cursor].iter().collect()))
    }

    fn commit(&mut self, text: &str) -> Result<(), Infallible> {
        self.put(text, false);
        Ok(())
    }

    fn compose(&mut self, text: &str) -> Result<(), Infallible> {
        self.put(text, true);
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Infallible> {
        self.end();
        Ok(())
    }

    fn delete(&mut self, units: usize) -> Result<(), Infallible> {
        self.erase(units);
        Ok(())
    }
}

/// 입력란에 하는 일만 옮겨 적은 키보드.
struct Keyboard {
    input: Input,
    typing: Typing,
    field: Field,
    stale: bool,
    composing: String,
    next: i32,
    /// 말이 끝나면 다듬는지 여부.
    tidies: bool,
    tidying: Tidying,
    /// 언어 모델에 맡긴 글.
    question: Option<(u64, String)>,
    listening: bool,
    unheard: Vec<i32>,
    pen: Pen,
    /// 화면을 돌리는 동안 입력란이 닫혔는지 여부.
    closed: bool,
    /// 닫힌 동안 온 구간.
    missed: Vec<Call>,
}

impl Keyboard {
    fn new(app: App, field: Field, tidies: bool, around: (&str, &str)) -> Self {
        let mut input = Input::new(app, around);
        let around = input.around();
        Self {
            // 읽을 수 없는 칸에서는 넣기 전에 확인하지 못하므로 다듬지 않는다.
            typing: Typing::new(around, field, 0).tidy(tidies && app != App::Blind),
            input,
            field,
            stale: false,
            composing: String::new(),
            next: 0,
            tidies,
            tidying: Tidying::default(),
            question: None,
            listening: true,
            unheard: Vec::new(),
            pen: Pen::default(),
            closed: false,
            missed: Vec::new(),
        }
    }

    // 저절로 다듬기 --------------------------------------------------------------

    /// 일을 하나 마칠 때마다 부른다.
    fn tidy(&mut self) {
        if self.closed {
            return;
        }
        done(self.pen.catch_up(&mut self.input, false));
        let speaking = self.listening && !self.unheard.is_empty();
        let ear = Ear { listening: self.listening, speaking, partials: true };
        let (typing, now) = (&mut self.typing, self.input.now);
        let tidied = done(self.pen.tidy(&mut self.input, typing, &mut self.tidying, ear, now));
        self.stale |= tidied.moved;
        for step in tidied.steps {
            match step {
                Step::Ask { number, text, .. } => self.question = Some((number, text)),
                Step::Stop => self.question = None,
                Step::Write { .. } => panic!("the pen writes"),
            }
        }
        self.settle_down();
    }

    fn answer(&mut self, number: u64, answer: Answer) {
        self.question.take_if(|(asked, _)| *asked == number);
        if self.closed {
            return;
        }
        self.pen.answer(number, answer);
        self.tidy();
    }

    fn grip(&mut self) {
        self.stale |= done(self.pen.grip(&mut self.input, &mut self.typing)) == Grip::Moved;
    }

    fn confirm(&mut self) {
        self.stale |= done(self.pen.confirm(&mut self.input, &mut self.typing)) == Written::Lost;
        self.settle_down();
    }

    /// 다듬기 전의 글로 되돌린다. 되돌렸으면 그 글이다.
    fn untidy(&mut self) -> Option<String> {
        let swap = self.typing.untidy().filter(|_| !self.stale)?;
        if !self.is_before(&swap.from) {
            return None;
        }
        let end = self.input.cursor;
        let start = end - swap.from.chars().count();
        self.input.replace(start..end, &swap.to);
        self.input.tell();
        let held = self.typing.left(&swap.to);
        self.typing.rewrite(&swap.to, held);
        Some(swap.to)
    }

    /// 시간이 흐른다. 커서 알림은 늦어도 [`LATE`] 안에 오고, 예약한 때마다 깨어난다.
    fn wait(&mut self, time: u64) {
        let until = self.input.now + time;
        if self.closed {
            self.input.now = until;
            return;
        }
        for round in 0.. {
            assert!(round < 200, "it wakes forever");
            let told = self.input.updates.front().map(|told| told.at + LATE);
            let Some(at) = told.into_iter().chain(self.pen.next(&self.tidying)).min().filter(|at| *at <= until) else {
                break;
            };
            self.input.now = at.max(self.input.now);
            if told.is_some_and(|told| told <= self.input.now) {
                self.select();
            }
            self.tidy();
        }
        self.input.now = until;
    }

    // 입력란 --------------------------------------------------------------------

    /// 바꿀 글이 거기에 없어 넣지 못했으면 `false`.
    fn write(&mut self, edits: Vec<Edit>) -> bool {
        let lost = done(self.pen.write(&mut self.input, &mut self.typing, edits)) == Written::Lost;
        self.stale |= lost;
        self.settle_down();
        !lost
    }

    /// 앱이 글이 바뀐 것을 보고 입력란을 다시 열면 따라 연다.
    fn settle_down(&mut self) {
        if self.typing.loose && self.input.underlined.is_none() {
            // 밑줄이 없어진 것으로 잘못 안 채 앞 문장만 확정하면, 아직 확정하지 않은 뒤의 글에도 밑줄이 보이지 않는다.
            let length = self.typing.composed().chars().count();
            self.input.loose = Some(self.input.cursor.saturating_sub(length)..self.input.cursor);
        }
        for round in 0.. {
            if !std::mem::take(&mut self.input.reopens) {
                break;
            }
            assert!(round < 20, "the field is reopened forever");
            self.input.loosen();
            self.reopen();
        }
    }

    fn is_before(&mut self, text: &str) -> bool {
        self.input.near().is_some_and(|before| before.ends_with(text))
    }

    /// 앱이 같은 칸을 다시 열었다.
    fn reopen(&mut self) {
        self.composing.clear();
        self.pen.open(Some(&mut self.typing));
        let before = self.input.near();
        let reading = before.as_deref().map_or(Reading::Failed, Reading::Text);
        let edits = self.typing.reopen(self.field, reading, self.next);
        self.stale |= self.typing.typed().is_empty() && self.typing.composed().is_empty();
        done(self.pen.write(&mut self.input, &mut self.typing, edits));
    }

    fn compare(&mut self) {
        if let Some(before) = self.input.near() {
            self.stale |= !self.typing.is_at(&before);
        }
    }

    /// 밀린 커서 알림 하나를 받는다.
    fn select(&mut self) {
        let Some(told) = self.input.updates.pop_front() else { return };
        self.see(told);
        // 자판의 로직은 커서가 조합하던 글의 바로 뒤에 없으면 조합을 끝낸다. 앞서 한 일의 늦은 알림은 가려낸다.
        if self.input.touched && !self.typing.speaks() {
            self.finish_hand();
        }
        self.input.touched &= !self.input.updates.is_empty();
    }

    fn see(&mut self, told: Told) {
        self.pen.told(told.composed.map_or(-1, |end| end as i32));
        if self.typing.speaks() {
            let composed = self.typing.composed().to_owned();
            if composed.is_empty() {
                return self.compare();
            }
            if told.composed == Some(told.cursor) || done(self.pen.stays(&mut self.input, &composed)) {
                return;
            }
            self.typing.settle();
            self.input.end();
            self.stale = true;
        }
        self.compare();
    }

    /// 화면을 돌린다. 키보드의 화면만 새로 만들어져 같은 입력란이 다시 열린 다음, 앱이 화면을 새로 만들면 닫힌다.
    ///
    /// `forgets`이면 앱이 밑줄 친 글을 옮기지 않아 새 화면에는 확정한 글만 있다.
    fn close(&mut self, forgets: bool) {
        while !self.input.updates.is_empty() {
            self.select();
        }
        self.finish_hand();
        self.pen.open(Some(&mut self.typing));
        let edits = self.typing.reopen(self.field, Reading::Untouched, self.next);
        if let Some(before) = self.input.near().filter(|_| self.stale && !self.typing.speaks()) {
            self.typing.follow(before.as_str());
        }
        self.stale |= self.typing.typed().is_empty() && self.typing.composed().is_empty();
        self.write(edits);
        self.closed = true;
        if let Some(range) = self.input.underlined.clone().filter(|_| forgets) {
            self.input.underlined = None;
            self.input.replace(range, "");
            self.input.reopens = false;
        }
        self.input.loosen();
        self.input.updates.clear();
        self.input.touched = false;
    }

    /// 앱이 새로 만든 화면에서 같은 칸이 열린다. 받아쓰던 칸인지 알 수 없어 멈추었으면 `false`다.
    fn turn(&mut self) -> bool {
        self.closed = false;
        self.pen.open(Some(&mut self.typing));
        let read = self.input.near();
        let after = read.is_some().then(|| self.input.after());
        let reading = read.as_deref().map_or(Reading::Failed, Reading::Text);
        let edits = self.typing.rejoin(self.field, reading, after.as_deref(), self.next);
        let goes_on = edits.is_some();
        match edits {
            Some(edits) => {
                self.stale |= self.typing.typed().is_empty() && self.typing.composed().is_empty();
                self.input.tail = read.and_then(|before| before.chars().last());
                self.write(edits);
            }
            None => {
                // 받아쓰던 것을 멈춘다.
                self.typing = Typing::default();
                self.typing.end();
                (self.listening, self.stale) = (false, true);
                self.unheard.clear();
                self.missed.clear();
            }
        }
        for call in std::mem::take(&mut self.missed) {
            call.make(self);
        }
        goes_on
    }

    /// 마이크를 누른다.
    fn start(&mut self) {
        self.finish_hand();
        self.confirm();
        done(self.pen.catch_up(&mut self.input, true));
        let around = self.input.around();
        let held = self.typing.held(&around.before);
        self.typing =
            Typing::new(around, self.field, self.next).resume(held).tidy(self.tidies && self.input.app != App::Blind);
        (self.stale, self.listening) = (false, true);
        self.unheard.clear();
    }

    fn finish_hand(&mut self) {
        if !self.composing.is_empty() {
            self.hand("", Hand::Finish);
        }
    }

    fn hear(&mut self, segment: &Segment) {
        if self.closed {
            return self.missed.push(Call::Hear(Box::new(segment.clone())));
        }
        self.grip();
        if !self.typing.expects(segment.id) {
            return;
        }
        let (new, silent) = (!self.typing.shows(segment.id), segment.text.trim().is_empty());
        self.unheard.retain(|id| *id != segment.id);
        if silent && segment.pending() {
            self.unheard.push(segment.id);
        }
        if new && silent && segment.state != SegmentState::Queued {
            return;
        }
        if new && silent && !self.composing.is_empty() {
            if !self.typing.speaks() {
                let mut around = self.input.around();
                let rest = around.before.strip_suffix(self.composing.as_str()).unwrap_or_default().len();
                around.before.truncate(rest);
                self.typing.adopt(&self.composing, around);
                self.stale = false;
            }
        } else if new {
            self.finish_hand();
        }
        if !silent && self.typing.holds() && self.typing.composed().is_empty() {
            let there = self.input.near().is_some_and(|before| self.typing.held(&before).is_some());
            self.stale |= !there;
        }
        if self.stale && self.typing.composed().is_empty() {
            self.stale = false;
            let around = self.input.around();
            self.typing.follow(around);
        }
        let edits = self.typing.update(segment);
        self.write(edits);
    }

    fn unhear(&mut self, id: i32) {
        if self.closed {
            return self.missed.push(Call::Unhear(id));
        }
        self.grip();
        self.unheard.retain(|unheard| *unheard != id);
        if self.typing.shows(id) {
            let edits = self.typing.drop(id);
            self.write(edits);
        }
    }

    fn hand(&mut self, text: &str, hand: Hand) {
        match hand {
            Hand::Compose => text.clone_into(&mut self.composing),
            Hand::Commit | Hand::Finish => self.composing.clear(),
            Hand::Erase => {}
        }
        if hand != Hand::Finish {
            done(self.pen.catch_up(&mut self.input, true));
        }
        self.grip();
        if self.typing.speaks() {
            let edits = match hand {
                Hand::Commit => Some(self.typing.hand(text, true)),
                Hand::Compose => Some(self.typing.hand(text, false)),
                Hand::Finish => Some(self.typing.finish_hand()),
                Hand::Erase => self.typing.erase(1),
            };
            if let Some(edits) = edits {
                // 말한 글을 잃었어도 친 글은 아래에서 넣는다.
                if self.write(edits) {
                    return;
                }
            } else {
                let edits = self.typing.settle();
                self.write(edits);
            }
        } else if hand == Hand::Commit && !self.stale && self.typing.takes(text) {
            let edits = self.typing.hand(text, true);
            if self.write(edits) {
                return;
            }
        }
        self.typing.moved("");
        self.stale = true;
        match hand {
            Hand::Commit => self.input.put(text, false),
            Hand::Compose => self.input.put(text, true),
            Hand::Finish => self.input.end(),
            Hand::Erase => self.input.erase(1),
        }
        self.write(Vec::new());
    }
}

/// 커서 알림이 늦는 가장 긴 시간(ms). 앱은 이보다 늦게 온 알림을 앱이 한 일로 본다.
const LATE: u64 = 250;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hand {
    Commit,
    Compose,
    Finish,
    Erase,
}

/// 섞는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mix {
    /// 말하고 치기만 한다. 모두 말하고 친 순서대로 한 번씩 있어야 한다.
    Speech,
    /// 지우고, 커서를 옮기고, 마이크를 다시 누른다.
    User,
    /// 앱이 칸을 비우거나 밑줄을 푼다.
    App,
    /// 말하고 치는 동안 앱이 한동안 읽기에 답하지 않는다.
    Silent,
    /// 거기에 더해, 앱이 입력란을 다시 여는 사이에 연결이 끊긴다.
    Cut,
}

impl Mix {
    fn pick(self, dice: &mut Dice) -> u32 {
        // 모두에 있는 일, 사용자가 하는 일, 앱이 하는 일의 차례다.
        const SPEECH: [u32; 20] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 15, 15, 15, 15, 16, 17, 18, 20, 20, 20, 21];
        const USER: [u32; 7] = [9, 10, 11, 14, 19, 19, 19];
        let more: &[&[u32]] = match self {
            Self::Speech => &[&SPEECH],
            Self::User => &[&SPEECH, &USER],
            Self::App => &[&SPEECH, &USER, &[12, 13]],
            Self::Silent => &[&SPEECH, &[22, 22]],
            Self::Cut => &[&SPEECH, &[22, 23, 23]],
        };
        let steps = more.concat();
        steps[dice.pick(steps.len() as u32) as usize]
    }
}

/// 말한 구간 하나. 중간 결과는 그 구간에만 있는 글자 하나이고, 최종 글은 그 뒤에 "나"가 붙는다. 일부를 지워도 다른 구간의 글이 되지 않는다.
#[derive(Clone, Debug)]
struct Said {
    id: i32,
    listens: bool,
    /// 중간 결과가 보였는지 여부.
    shown: bool,
    /// 최종 결과가 왔는지 여부.
    done: bool,
    /// 말하기 시작한 뒤로 사용자나 앱이 입력란을 건드렸는지 여부. 그러면 글의 일부가 남거나 빠질 수 있다.
    disturbed: bool,
    /// 말이 끝난 시각. 그 뒤에 입력란을 건드렸으면 전사가 끝난 시각이다.
    closed: Option<u64>,
}

impl Said {
    fn new(id: i32, disturbed: bool) -> Self {
        Self { id, listens: true, shown: false, done: false, disturbed, closed: None }
    }

    fn partial(&self) -> String {
        char::from_u32(0xb8c0 + self.id as u32).expect("a letter").to_string()
    }

    fn whole(&self) -> String {
        format!("{}나", self.partial())
    }

    /// 전사한 글. 둘에 하나는 언어 모델이 뺄 말로 시작한다.
    fn heard(&self) -> String {
        format!("{}{}.", if self.id % 2 == 0 { "음, " } else { "" }, self.whole())
    }
}

/// 언어 모델이 다듬은 글. 뺄 말을 빼고 말끝을 고친다.
fn tidied(text: &str) -> String {
    text.replace("음, ", "").replace('나', "다")
}

/// 키보드에 한 일. 다듬지 않는 키보드에도 똑같이 한다.
enum Call {
    Hear(Box<Segment>),
    Unhear(i32),
    Hand(String, Hand),
    Finish,
}

impl Call {
    fn make(&self, keyboard: &mut Keyboard) {
        match self {
            Self::Hear(segment) => keyboard.hear(segment),
            Self::Unhear(id) => keyboard.unhear(*id),
            Self::Hand(text, hand) => keyboard.hand(text, *hand),
            Self::Finish => keyboard.finish_hand(),
        }
    }
}

/// 다듬지 않는 키보드에 같은 말과 글이 들어갔을 때의 글.
fn untouched(calls: &[Call], app: App, field: Field, around: (&str, &str)) -> String {
    let mut keyboard = Keyboard::new(app, field, false, around);
    for call in calls {
        call.make(&mut keyboard);
        while !keyboard.input.updates.is_empty() {
            keyboard.select();
        }
    }
    keyboard.input.text()
}

struct Dice(u32);

impl Dice {
    fn pick(&mut self, count: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) % count
    }
}

/// 저절로 일어난 일이 밑줄이 없던 글을 바꾸지 않았는지 본다.
fn only_the_soft_part_changed(before: &Input, after: &Input) -> bool {
    let kept = |range: Range<usize>| {
        let (head, tail) = (&before.text[..range.start], &before.text[range.end..]);
        after.text.len() >= head.len() + tail.len() && after.text.starts_with(head) && after.text.ends_with(tail)
    };
    let at_cursor = kept(before.cursor..before.cursor);
    at_cursor || [&before.underlined, &before.loose].into_iter().flatten().any(|range| kept(range.clone()))
}

fn play(seed: u32, app: App, field: Field, mix: Mix) -> Result<(), String> {
    let mut dice = Dice(seed);
    let around = [("", ""), ("", ""), (BEHIND, AHEAD), (BEHIND, "\n뒷말"), ("앞말", ""), ("앞말\n", AHEAD)]
        [dice.pick(6) as usize];
    let mut keyboard = Keyboard::new(app, field, true, around);
    let mut calls: Vec<Call> = Vec::new();
    let (mut said, mut typed): (Vec<Said>, Vec<(char, bool)>) = (Vec::new(), Vec::new());
    let mut sent = String::new();
    let mut log = vec![format!("the cursor is between {around:?}")];
    // 읽지 못해 띄어쓰기와 넣지 않은 마침표를 모를 수 있는지 여부.
    let mut unread = false;
    let mut touched = false;
    let mut stopped = false;
    // 화면을 돌리면 앞에서 넣지 않은 마침표와 커서 뒤의 글을 잊어, 마침표와 띄어쓰기가 달라질 수 있다.
    let mut turned = false;
    // 사용자나 앱이 입력란을 건드린 것을 키보드가 아직 모르는지 여부.
    let mut unsettled = false;
    // 글이 아직 없는 구간이 있으면, 전사를 기다리는지 여부와 그렇게 된 시각.
    let mut waits: Option<(bool, u64)> = None;
    for _ in 0..40 {
        keyboard.wait([0, 0, 30, 200, 600][dice.pick(5) as usize]);
        let known = Input {
            text: keyboard.input.text.clone(),
            underlined: keyboard.input.underlined.clone(),
            loose: keyboard.input.loose.clone(),
            updates: VecDeque::new(),
            ..keyboard.input
        };
        let (mut by_itself, mut disturbs) = (true, false);
        let mut call = |keyboard: &mut Keyboard, call: Call| {
            call.make(keyboard);
            calls.push(call);
        };
        let mut hear = |keyboard: &mut Keyboard, id, state, text: String| {
            let language = Some("ko".to_owned());
            call(keyboard, Call::Hear(Box::new(Segment { id, state, text, language, ..Segment::default() })));
        };
        let letter = |typed: &mut Vec<(char, bool)>| {
            let letter = char::from_u32(0xd4c0 + typed.len() as u32).expect("a letter");
            typed.push((letter, true));
            letter.to_string()
        };
        let step = mix.pick(&mut dice);
        // 닫힌 동안에는 구간과 답만 오고 시간만 흐른다.
        if keyboard.closed && !matches!(step, 0..=5 | 15..=18 | 20) {
            log.push("the field is opened".to_owned());
            // 닫힌 동안에는 확정하지 못했다.
            let now = keyboard.input.now;
            said.iter_mut().filter(|one| one.closed.is_some()).for_each(|one| one.closed = Some(now));
            if !keyboard.turn() {
                if !unread && !touched && app != App::Blind {
                    return Err(format!("it stops listening\nseed {seed} {app:?}\n{}", log.join("\n")));
                }
                // 사용자가 마이크를 다시 누른다.
                said.iter_mut().for_each(|one| one.disturbed = true);
                stopped = true;
                keyboard.start();
            }
            keyboard.tidy();
        }
        match step {
            // 말한다. 앞의 구간은 닫혀 전사를 기다린다. 구간은 한 번에 하나만 듣고, 전사는 말한 순서대로 끝난다.
            0 | 1 => {
                if let Some(last) = said.last().filter(|last| last.listens).cloned() {
                    log.push(format!("segment {} closed", last.id));
                    let text = if last.shown { last.partial() } else { String::new() };
                    hear(&mut keyboard, last.id, SegmentState::Queued, text);
                    let last = said.last_mut().expect("it was there");
                    (last.listens, last.closed) = (false, Some(keyboard.input.now));
                }
                let id = keyboard.next;
                keyboard.next += 1;
                log.push(format!("segment {id} opened"));
                said.push(Said::new(id, unsettled));
                keyboard.listening = true;
                hear(&mut keyboard, id, SegmentState::Listening, String::new());
            }
            2..=4 => {
                let Some(at) = said.iter().position(|one| !one.done) else { continue };
                let last = said.len() - 1;
                match dice.pick(8) {
                    0 if said[last].listens => {
                        log.push(format!("segment {} is gone", said[last].id));
                        call(&mut keyboard, Call::Unhear(said[last].id));
                        said.pop();
                    }
                    1..=3 if !said[last].done => {
                        said[last].shown = true;
                        log.push(format!("segment {} partial", said[last].id));
                        let state = if said[last].listens { SegmentState::Listening } else { SegmentState::Queued };
                        hear(&mut keyboard, said[last].id, state, said[last].partial());
                    }
                    _ if said[at].listens => {
                        (said[at].listens, said[at].closed) = (false, Some(keyboard.input.now));
                        log.push(format!("segment {} closed", said[at].id));
                        let text = if said[at].shown { said[at].partial() } else { String::new() };
                        hear(&mut keyboard, said[at].id, SegmentState::Queued, text);
                    }
                    4 => {
                        log.push(format!("segment {} has no words", said[at].id));
                        hear(&mut keyboard, said[at].id, SegmentState::Empty, String::new());
                        said.remove(at);
                    }
                    _ => {
                        said[at].done = true;
                        if said[at].disturbed {
                            said[at].closed = Some(keyboard.input.now);
                        }
                        log.push(format!("segment {} done", said[at].id));
                        hear(&mut keyboard, said[at].id, SegmentState::Done, said[at].heard());
                    }
                }
            }
            // 확정한 구간에 화자가 붙어 다시 온다.
            5 => {
                let Some(one) = said.iter().rfind(|one| one.done) else { continue };
                log.push(format!("segment {} again", one.id));
                hear(&mut keyboard, one.id, SegmentState::Done, one.heard());
            }
            6 => {
                log.push("a cursor update".to_owned());
                keyboard.select();
            }
            // 손으로 친다.
            7 => {
                by_itself = false;
                call(&mut keyboard, Call::Finish);
                let text = letter(&mut typed);
                log.push(format!("type {text}"));
                call(&mut keyboard, Call::Hand(text, Hand::Commit));
            }
            8 => {
                by_itself = false;
                // 조합하던 글자가 다른 글자로 바뀐다.
                if !keyboard.composing.is_empty() && dice.pick(2) == 0 {
                    log.push("finish the letter".to_owned());
                    call(&mut keyboard, Call::Finish);
                } else {
                    // 그 사이에 커서를 옮겼거나 보냈으면 앞의 글자는 남아 있을 수 있다.
                    if !keyboard.composing.is_empty() && !unsettled {
                        typed.last_mut().expect("it is being composed").1 = false;
                    }
                    let text = letter(&mut typed);
                    log.push(format!("compose {text}"));
                    call(&mut keyboard, Call::Hand(text, Hand::Compose));
                }
            }
            9 | 10 => {
                (by_itself, disturbs) = (false, true);
                log.push("erase".to_owned());
                keyboard.finish_hand();
                keyboard.hand("", Hand::Erase);
            }
            11 => {
                (by_itself, disturbs) = (false, true);
                let at = dice.pick(keyboard.input.text.len() as u32 + 1) as usize;
                log.push(format!("touch {at}"));
                keyboard.input.touch(at);
            }
            12 => {
                (by_itself, disturbs) = (false, true);
                log.push("send".to_owned());
                sent += &keyboard.input.clear();
            }
            13 => {
                (by_itself, disturbs) = (false, true);
                log.push("the app drops the underline".to_owned());
                keyboard.input.loosen();
                // 알림이 오기 전에는 밑줄이 없어진 것을 알 길이 없다.
                keyboard.wait(LATE + 1);
            }
            // 언어 모델이 답한다.
            15 => {
                let Some((number, text)) = keyboard.question.clone() else { continue };
                let answer = match dice.pick(6) {
                    0 => Answer::Same,
                    1 => Answer::Refused,
                    2 => Answer::Missing,
                    _ => Answer::Tidied(tidied(&text)),
                };
                log.push(format!("answer {number} to {text:?}: {answer:?}"));
                keyboard.answer(number, answer);
            }
            // 그만둔 물음의 답이 늦게 온다.
            16 => {
                let last = keyboard.question.as_ref().map(|(number, _)| *number);
                let number = u64::from(dice.pick(8)) + 1;
                if last == Some(number) || number >= keyboard.tidying.counts().asked {
                    continue;
                }
                log.push(format!("a late answer {number}"));
                keyboard.answer(number, Answer::Tidied("늦음".to_owned()));
            }
            17 => {
                log.push("two seconds pass".to_owned());
                keyboard.wait(2000);
            }
            18 => {
                log.push("the microphone is off".to_owned());
                keyboard.listening = false;
                if let Some(last) = said.last_mut().filter(|last| last.listens) {
                    (last.listens, last.closed) = (false, Some(keyboard.input.now));
                    let text = if last.shown { last.partial() } else { String::new() };
                    hear(&mut keyboard, last.id, SegmentState::Queued, text);
                }
            }
            19 => {
                by_itself = false;
                let Some(plain) = keyboard.untidy() else { continue };
                log.push(format!("untidy to {plain:?}"));
                if plain.contains('다') {
                    return Err(format!("a tidied text is left: {plain:?}\nseed {seed} {app:?}\n{}", log.join("\n")));
                }
            }
            // 한 문장을 말하고 전사가 끝난다.
            20 => {
                if said.last().is_some_and(|last| !last.done) {
                    continue;
                }
                let id = keyboard.next;
                keyboard.next += 1;
                log.push(format!("segment {id} from start to end"));
                keyboard.listening = true;
                let mut one = Said::new(id, unsettled);
                (one.listens, one.shown, one.done, one.closed) = (false, true, true, Some(keyboard.input.now));
                hear(&mut keyboard, id, SegmentState::Listening, one.partial());
                hear(&mut keyboard, id, SegmentState::Queued, one.partial());
                hear(&mut keyboard, id, SegmentState::Done, one.heard());
                said.push(one);
            }
            21 => {
                // 읽지 못하는 동안 앱이 스스로 글을 잃으면 알 길이 없다.
                let forgets = dice.pick(3) == 0 && app != App::Blind && !unread;
                log.push(format!(
                    "the screen turns{}",
                    if forgets { " and the app forgets the underlined" } else { "" }
                ));
                turned = true;
                call(&mut keyboard, Call::Finish);
                keyboard.close(forgets);
            }
            22 => {
                let time = [100, 400, 2000][dice.pick(3) as usize];
                log.push(format!("the app does not answer for {time} ms"));
                keyboard.input.silent = keyboard.input.now + time;
                unread = true;
            }
            // 앱이 입력란을 다시 여는 사이에는 연결이 끊긴다.
            23 if keyboard.input.cut => {
                (by_itself, disturbs) = (false, std::mem::take(&mut keyboard.input.dropped));
                log.push(format!("the app has opened the field again, dropped={disturbs}"));
                keyboard.input.cut = false;
                keyboard.input.loosen();
                keyboard.input.updates.clear();
                keyboard.reopen();
            }
            23 => {
                log.push("the app opens the field again".to_owned());
                (keyboard.input.cut, unread) = (true, true);
            }
            // 전사하는 동안에는 마이크를 켤 수 없다.
            _ if said.iter().any(|one| !one.done) => continue,
            _ => {
                by_itself = false;
                log.push("the microphone".to_owned());
                keyboard.start();
            }
        }
        keyboard.tidy();
        let speaking = keyboard.listening && !keyboard.unheard.is_empty();
        let waiting = keyboard.typing.is_unheard().then_some(true).or(speaking.then_some(false));
        if keyboard.closed || waits.map(|(queued, _)| queued) != waiting {
            waits = waiting.filter(|_| !keyboard.closed).map(|queued| (queued, keyboard.input.now));
        }
        unsettled = (unsettled || disturbs) && !keyboard.input.updates.is_empty();
        if disturbs {
            said.iter_mut().for_each(|one| one.disturbed = true);
        }
        let text = keyboard.input.text();
        let all = format!("{sent}{text}");
        let wrong = |why: String| Err(format!("{why}\n{all:?}\nseed {seed} {app:?}\n{}", log.join("\n")));
        if by_itself && !unread && app != App::Restless && !only_the_soft_part_changed(&known, &keyboard.input) {
            return wrong(format!("a settled text changed by itself: {:?}", known.text()));
        }
        if all.contains("늦음") {
            return wrong("a late answer is there".to_owned());
        }
        if let Some(bundle) =
            keyboard.typing.bundle().filter(|_| !keyboard.typing.is_hearing() && !keyboard.closed && !unread)
        {
            let closed = said.iter().find(|one| one.id == bundle.last).and_then(|one| one.closed);
            // 새 구간의 글을 기다리면 그 구간이 열린 때와, 닫혀서 전사를 시작한 때부터 센다.
            let since = closed.max(waits.map(|(_, since)| since));
            if since.is_some_and(|since| keyboard.input.now >= since + 2500) {
                return wrong("the underline stays".to_owned());
            }
        }
        if keyboard.input.dropped {
            said.iter_mut().for_each(|one| one.disturbed = true);
        }
        if disturbs {
            touched = true;
        }
        if !touched && [around.0, around.1].iter().any(|part| all.matches(part.trim()).count() != 1 && !part.is_empty())
        {
            return wrong("the text around is changed".to_owned());
        }
        let mut last = 0;
        for one in &said {
            let whole = all.matches(&one.whole()).count() + all.matches(&tidied(&one.whole())).count();
            let partial = all.matches(&one.partial()).count();
            // 읽지 못하는 동안에는 말한 글을 잃는 것보다 두 번 적는 편이 낫다.
            if partial > 1 && !unread {
                return wrong(format!("segment {} is there {partial} times", one.id));
            }
            // 닫힌 동안에 온 글은 다시 열린 뒤에 들어간다.
            if one.disturbed || keyboard.closed {
                continue;
            }
            if one.done && (whole == 0 || whole > 1 && !unread) {
                return wrong(format!("segment {} is lost", one.id));
            }
            if let Some(at) = all.find(&one.partial()).filter(|_| !unread) {
                if at < last {
                    return wrong(format!("segment {} is out of order", one.id));
                }
                last = at;
            }
        }
        for &(letter, kept) in &typed {
            let count = all.matches(letter).count();
            // 끊긴 사이에 바뀐 글자는 앞의 것이 남을 수 있다.
            let twice = !unread && count > usize::from(kept || mix == Mix::Cut);
            let missing = matches!(mix, Mix::Speech | Mix::Silent) && !keyboard.closed && count < usize::from(kept);
            if twice || missing {
                return wrong(format!("{letter} is there {count} times"));
            }
        }
    }
    if matches!(mix, Mix::Speech | Mix::Silent) {
        // 다시 여는 앱에서는 확정한 글의 뒤에 넣지 않은 마침표를 잊을 수 있다.
        let stops = |text: &str| match app {
            _ if unread || turned && !around.1.is_empty() => text.replace(['.', ' '], ""),
            _ if turned || app == App::Restless => text.replace('.', ""),
            _ => text.to_owned(),
        };
        let plain = untouched(&calls, app, field, around);
        if stopped || keyboard.closed && !keyboard.turn() {
            return Ok(());
        }
        keyboard.tidy();
        keyboard.wait(5000);
        let wrong =
            |why: &str, text: &str| Err(format!("{why}\n{text:?}\n{plain:?}\nseed {seed} {app:?}\n{}", log.join("\n")));
        let text = keyboard.input.text();
        if !unread && stops(&tidied(&text)) != stops(&tidied(&plain)) {
            return wrong("tidying changed something else", &text);
        }
        if around.1 == AHEAD
            && app != App::Blind
            && !unread
            && !turned
            && !text.contains(" 뒷말")
            && !text.contains("앞말 뒷말")
        {
            let spoken = said.last().is_some_and(|last| last.done) && !keyboard.typing.speaks();
            if spoken && text.contains(&format!("{}뒷말", tidied(&said[said.len() - 1].whole()))) {
                return wrong("the text is not parted from the next word", &text);
            }
        }
        if !unread
            && let Some(back) = keyboard.untidy()
            && !stops(plain.strip_suffix(&app.shows(around.1)).unwrap_or(&plain))
                .trim_end()
                .ends_with(stops(&back).trim_end())
        {
            return wrong("untidying gives another text", &back);
        }
    }
    Ok(())
}

const BEHIND: &str = "앞말 ";
const AHEAD: &str = "뒷말";

const FIELD: Field = Field {
    secret: false,
    password: false,
    phrase: false,
    lines: true,
    web: false,
    style: super::spacing::Style::Prose,
    drops_stop: true,
};

/// 실패를 까닭마다 하나씩 모은다. 가장 짧은 순서를 남긴다.
fn failures(rounds: u32, app: App, mix: Mix) -> Vec<String> {
    let mut found: Vec<(String, String)> = Vec::new();
    for seed in 0..rounds {
        let Err(why) = play(seed.wrapping_mul(2_654_435_761), app, FIELD, mix) else { continue };
        let kind: String = why.lines().next().unwrap_or_default().chars().filter(|c| c.is_ascii_alphabetic()).collect();
        match found.iter_mut().find(|(known, _)| known.starts_with(&kind[..kind.len().min(24)])) {
            Some((_, known)) if known.lines().count() > why.lines().count() => *known = why,
            Some(_) => {}
            None => found.push((kind, why)),
        }
    }
    found.into_iter().map(|(_, why)| why).collect()
}

fn never_fails(mix: Mix) {
    // 글을 알려 주지 않는 앱이 칸을 비우면 알 길이 없다.
    let apps = [App::Plain, App::Restless, App::Blind, App::Paragraphs];
    let blind = !matches!(mix, Mix::App | Mix::Silent | Mix::Cut);
    for app in apps.into_iter().filter(|app| blind || *app != App::Blind) {
        let found = failures(400, app, mix);
        assert!(found.is_empty(), "{}", found.join("\n\n"));
    }
}

#[test]
fn speech_and_typing_mix_in_any_order() {
    never_fails(Mix::Speech);
}

#[test]
fn nothing_is_typed_twice_whatever_the_user_does() {
    never_fails(Mix::User);
}

#[test]
fn nothing_is_typed_twice_whatever_the_app_does() {
    never_fails(Mix::App);
}

#[test]
fn nothing_is_lost_while_the_app_does_not_answer() {
    never_fails(Mix::Silent);
}

#[test]
fn nothing_is_typed_twice_while_the_field_is_opened_again() {
    never_fails(Mix::Cut);
}

#[test]
fn turning_with_the_cursor_inside_the_spoken_text_adds_nothing() {
    let mut keyboard = Keyboard::new(App::Plain, FIELD, true, ("", ""));
    let segment = |id, state, text: &str| Segment { id, state, text: text.to_owned(), ..Segment::default() };
    keyboard.next = 3;
    keyboard.hear(&segment(0, SegmentState::Done, "가나."));
    keyboard.confirm();
    keyboard.hear(&segment(1, SegmentState::Done, "다라."));
    keyboard.confirm();
    keyboard.hear(&segment(2, SegmentState::Queued, ""));
    let text = keyboard.input.text();
    keyboard.input.touch("가나".chars().count());
    keyboard.close(false);
    keyboard.turn();
    assert_eq!(keyboard.input.text(), text);
}

#[test]
fn a_mark_typed_before_speaking_is_not_spoken_text() {
    // 글의 가운데에서 마이크를 켜고 부호를 친다. 커서 알림이 먼저 오든 나중에 오든 같아야 한다.
    for told in [false, true] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, true, (BEHIND, AHEAD));
        keyboard.hand("퓀", Hand::Commit);
        keyboard.start();
        while told && !keyboard.input.updates.is_empty() {
            keyboard.select();
        }
        keyboard.hand("~", Hand::Commit);
        assert_eq!(keyboard.input.text(), "앞말 퓀~뒷말", "{told}");
    }
}

/// 말한 목록은 줄이 나뉜 채 밑줄이 있는 동안 여러 번 바뀐다. 줄바꿈을 둘로 읽어 주는 칸에서도 말한 글이 모두 들어가고, 이어 말하거나 친 글은
/// 그 뒤에 온다.
#[test]
fn a_spoken_list_is_not_cut_in_paragraphs() {
    for app in [App::Plain, App::Paragraphs] {
        for late in [false, true] {
            let mut keyboard = Keyboard::new(app, FIELD, false, ("", ""));
            let says = [
                (0, SegmentState::Listening, "1. 보고서\n2. 장 보기"),
                (0, SegmentState::Listening, "1. 보고서\n2. 장 보기\n3. 자료"),
                (0, SegmentState::Listening, "1. 보고서\n2. 장 보기\n3. 자료 정리"),
                (0, SegmentState::Listening, "1. 보고서\n2. 장 보기\n3. 자료 정돈"),
                (0, SegmentState::Done, "1. 보고서\n2. 장 보기\n3. 자료 정리하기"),
                (1, SegmentState::Listening, "메일"),
                (1, SegmentState::Done, "메일 보내기"),
            ];
            for (id, state, text) in says {
                keyboard.next = id + 1;
                let language = Some("ko".to_owned());
                keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
                // 커서 알림은 다음 말보다 먼저 오기도 하고 늦게 오기도 한다.
                if !late {
                    keyboard.wait(300);
                }
            }
            keyboard.listening = false;
            keyboard.wait(5000);
            keyboard.hand("요", Hand::Commit);
            let text = keyboard.input.text();
            // 앞의 중간 결과가 남지 않는다.
            let words = text.replace("\n\n", "\n").replace(['\n', '.'], " ");
            let words: Vec<&str> = words.split_whitespace().collect();
            assert_eq!(words.join(" "), "1 보고서 2 장 보기 3 자료 정리하기 메일 보내기요", "{app:?} {late}: {text:?}");
            assert!(text.ends_with("요") && keyboard.input.cursor == text.chars().count(), "{app:?} {late}: {text:?}");
        }
    }
}

/// 확정할 때 앱이 답하지 않아 커서를 끝에 두지 못했으면, 답할 때 다시 둔다. 다음 말이나 손으로 친 글이 마지막 글자의 앞에 들어가지 않는다.
#[test]
fn the_cursor_reaches_the_end_when_the_app_answers_again() {
    for (waits, speaks) in [(0, true), (0, false), (3000, true), (3000, false)] {
        let mut keyboard = Keyboard::new(App::Paragraphs, FIELD, false, ("", ""));
        let segment =
            |id, text: &str| Segment { id, state: SegmentState::Done, text: text.to_owned(), ..Segment::default() };
        keyboard.input.silent = keyboard.input.now + 9000;
        keyboard.next = 1;
        keyboard.hear(&segment(0, "1. 보고서\n2. 장 보기"));
        keyboard.listening = false;
        keyboard.wait(8999);
        assert!(!keyboard.typing.speaks(), "the text is settled while the app is silent");
        assert_ne!(keyboard.input.cursor, keyboard.input.text.len());
        keyboard.input.now += 1;
        keyboard.wait(waits);
        if waits > 0 {
            assert_eq!(keyboard.input.cursor, keyboard.input.text.len(), "{:?}", keyboard.input.text());
        }
        if speaks {
            keyboard.start();
            keyboard.next = 2;
            keyboard.hear(&segment(1, "우산도"));
        } else {
            keyboard.hand("요", Hand::Commit);
        }
        let text = keyboard.input.text();
        assert!(text.contains("장 보기"), "{waits} {speaks}: {text:?}");
        assert!(text.trim_end_matches('.').ends_with(if speaks { "우산도" } else { "요" }), "{text:?}");
    }
}

/// 답이 늦어 읽지 않고 쉬는 동안 앞의 구간을 확정하면서 다음 구간의 중간 결과를 함께 넣어도, 그 글은 확정한 글의 뒤에 들어간다.
#[test]
fn a_partial_put_with_the_settled_text_comes_after_it() {
    for slow in [0, 400] {
        let mut keyboard = Keyboard::new(App::Paragraphs, FIELD, false, ("", ""));
        keyboard.next = 2;
        let segment = |id, state, text: &str| Segment { id, state, text: text.to_owned(), ..Segment::default() };
        keyboard.hear(&segment(0, SegmentState::Queued, "1. 보고서\n2. 장 보기"));
        keyboard.hear(&segment(1, SegmentState::Listening, "우산도"));
        keyboard.input.slow = slow;
        keyboard.hear(&segment(0, SegmentState::Done, "1. 보고서\n2. 장 보기"));
        keyboard.input.slow = 0;
        keyboard.hear(&segment(1, SegmentState::Done, "우산도 챙겨"));
        let text = keyboard.input.text();
        assert!(text.contains("장 보기") && text.contains("우산도 챙겨"), "{slow}: {text:?}");
        assert_eq!(text.matches("우산도").count(), 1, "{slow}: {text:?}");
    }
}

impl Keyboard {
    /// 말하는 도중에 키보드만 닫힌다. 입력란은 그대로 있다.
    fn part(&mut self) {
        self.finish_hand();
        if self.stale && self.typing.composed().is_empty() {
            self.stale = false;
            let around = self.input.around();
            self.typing.follow(around);
        }
        (self.question, self.listening) = (None, false);
        done(self.pen.part(&mut self.input, &mut self.typing));
        self.closed = true;
        // 시스템도 밑줄을 없앤다.
        self.input.end();
        self.restart();
    }

    /// 닫힌 뒤에 온 결과. 더 넣지 않아야 하면 `false`다.
    fn late(&mut self, segment: &Segment) -> bool {
        let goes_on = match segment.state {
            // 말소리가 아니었던 구간은 없어지기도 한다.
            SegmentState::Empty if segment.id % 2 == 0 => {
                done(self.pen.unhear_late(&mut self.input, &mut self.typing, segment.id))
            }
            _ => done(self.pen.hear_late(&mut self.input, &mut self.typing, segment)),
        };
        self.restart();
        goes_on
    }

    /// 키보드가 닫혀 있으면 앱이 입력란을 다시 열어도 키보드에 알리지 않는다.
    fn restart(&mut self) {
        if std::mem::take(&mut self.input.reopens) {
            self.input.loosen();
        }
    }
}

/// 말하는 도중에 키보드를 닫고, 남은 결과와 사용자가 하는 일을 아무 순서로 섞는다.
fn play_parting(seed: u32, app: App) -> Result<(), String> {
    let mut dice = Dice(seed);
    let around = [("", ""), (BEHIND, AHEAD), (BEHIND, "\n뒷말"), ("앞말", ""), ("앞말\n", "")][dice.pick(5) as usize];
    let field = Field { drops_stop: dice.pick(2) == 0, ..FIELD };
    let mut keyboard = Keyboard::new(app, field, dice.pick(3) > 0, around);
    let mut log = vec![format!("the cursor is between {around:?}, {field:?}")];
    let segment = |one: &Said, state| {
        let text = match state {
            SegmentState::Done => one.heard(),
            _ if one.shown => one.partial(),
            _ => String::new(),
        };
        Segment { id: one.id, state, text, language: Some("ko".to_owned()), ..Segment::default() }
    };
    let mut calls = Vec::new();
    let mut open: VecDeque<Said> = VecDeque::new();
    for id in 0..1 + dice.pick(4) as i32 {
        let mut one = Said::new(id, false);
        for state in [SegmentState::Listening, SegmentState::Queued] {
            one.shown |= dice.pick(3) > 0;
            log.push(format!("segment {id} {state:?} shown={}", one.shown));
            keyboard.hear(&segment(&one, state));
            keyboard.tidy();
        }
        open.push_back(one);
        while !open.is_empty() && dice.pick(3) == 0 {
            let one = open.pop_front().expect("one is left");
            log.push(format!("segment {} done", one.id));
            let segment = segment(&one, SegmentState::Done);
            keyboard.hear(&segment);
            keyboard.tidy();
            calls.push(Call::Hear(Box::new(segment)));
        }
        keyboard.wait([0, 100, 900, 3000][dice.pick(4) as usize]);
        while dice.pick(2) == 0 && !keyboard.input.updates.is_empty() {
            keyboard.select();
        }
    }
    log.push(format!("closed with {:?}", keyboard.input.text()));
    keyboard.part();
    let closed = keyboard.input.text();
    let (mut kept, mut goes_on) = (None, true);
    let wrong = |keyboard: &Keyboard, log: &[String], why: &str| {
        Err(format!("{why}: {:?}\nseed {seed} {app:?}\n{}", keyboard.input.text(), log.join("\n")))
    };
    for _ in 0..12 {
        match dice.pick(6) {
            0..=2 => {
                let Some(one) = open.pop_front() else { continue };
                let state = if dice.pick(5) == 0 { SegmentState::Empty } else { SegmentState::Done };
                log.push(format!("segment {} {state:?}", one.id));
                let segment = segment(&one, state);
                goes_on = goes_on && keyboard.late(&segment);
                calls.push(match state {
                    SegmentState::Empty if one.id % 2 == 0 => Call::Unhear(one.id),
                    _ => Call::Hear(Box::new(segment)),
                });
            }
            3 => {
                // 중간 결과는 넣지 않는다.
                let Some(one) = open.front() else { continue };
                let before = keyboard.input.text();
                goes_on =
                    goes_on && keyboard.late(&segment(&Said { shown: true, ..one.clone() }, SegmentState::Queued));
                if keyboard.input.text() != before {
                    return wrong(&keyboard, &log, "a partial result is put");
                }
            }
            4 => {
                if let Some(told) = keyboard.input.updates.pop_front() {
                    keyboard.pen.told(told.composed.map_or(-1, |end| end as i32));
                }
            }
            _ if kept.is_none() && dice.pick(3) == 0 && !keyboard.input.text.is_empty() => {
                let at = dice.pick(keyboard.input.text.len() as u32) as usize;
                match dice.pick(3) {
                    0 if at != keyboard.input.cursor => keyboard.input.touch(at),
                    1 if keyboard.input.cursor > 0 && keyboard.input.text() != "앞말" => {
                        let cursor = keyboard.input.cursor;
                        keyboard.input.replace(cursor - 1..cursor, "");
                    }
                    2 => drop(keyboard.input.clear()),
                    _ => continue,
                }
                kept = Some(keyboard.input.text());
                log.push(format!("the user leaves {kept:?}"));
                keyboard.input.reopens = false;
            }
            _ => {}
        }
        if keyboard.input.underlined.is_some() {
            return wrong(&keyboard, &log, "an underline is left");
        }
        if kept.as_ref().is_some_and(|kept| *kept != keyboard.input.text()) {
            return wrong(&keyboard, &log, "a touched text is changed");
        }
    }
    for one in std::mem::take(&mut open) {
        let segment = segment(&one, SegmentState::Done);
        goes_on = goes_on && keyboard.late(&segment);
        calls.push(Call::Hear(Box::new(segment)));
    }
    let text = keyboard.input.text();
    let wanted = match kept {
        Some(kept) => kept,
        None if app == App::Blind => closed,
        None => untouched(&calls, app, field, around),
    };
    if text == wanted { Ok(()) } else { wrong(&keyboard, &log, &format!("{wanted:?} is wanted")) }
}

/// 닫은 뒤에 무언가를 하고, 결과가 오기 전에 다시 연다.
#[test]
fn opening_again_after_closing_does_not_bring_back_what_the_user_sent_or_erased() {
    let segment = |id, state, text: &str| Segment { id, state, text: text.to_owned(), ..Segment::default() };
    for app in [App::Plain, App::Paragraphs] {
        for before in ["", "앞말"] {
            for first in [false, true] {
                for act in ["nothing", "send", "erase", "move"] {
                    let mut keyboard = Keyboard::new(app, FIELD, false, (before, ""));
                    keyboard.next = 2;
                    if first {
                        keyboard.hear(&segment(0, SegmentState::Done, "가나."));
                    }
                    keyboard.hear(&segment(1, SegmentState::Queued, "다라"));
                    keyboard.part();
                    let cursor = keyboard.input.cursor;
                    match act {
                        "send" => drop(keyboard.input.clear()),
                        "erase" => drop(keyboard.input.replace(cursor - 1..cursor, "")),
                        "move" => keyboard.input.touch(0),
                        _ => {}
                    }
                    let kept = keyboard.input.text();
                    keyboard.input.updates.clear();
                    let goes_on = keyboard.turn();
                    assert_eq!(goes_on, act == "nothing", "{app:?} {before:?} {first} {act}");
                    if goes_on {
                        keyboard.hear(&segment(1, SegmentState::Done, "다라마"));
                        assert_eq!(keyboard.input.text(), kept.replace("다라", "다라마"), "{app:?} {before:?} {first}");
                    } else {
                        assert_eq!(keyboard.input.text(), kept, "{app:?} {before:?} {first} {act}");
                    }
                }
            }
        }
    }
}

#[test]
fn what_was_said_before_the_keyboard_closed_is_put_unless_the_field_is_touched() {
    for app in [App::Plain, App::Restless, App::Blind, App::Paragraphs] {
        let wrong: Vec<String> = (0..20_000).filter_map(|seed| play_parting(seed, app).err()).collect();
        assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong[..wrong.len().min(2)].join("\n\n"));
    }
}
