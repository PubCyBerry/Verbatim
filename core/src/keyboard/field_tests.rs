//! 말한 글, 손으로 친 글, 커서, 앱이 하는 일을 아무 순서로 섞는 시험.
//!
//! 입력란은 Android의 `InputConnection`과 같게 움직인다. 밑줄 친 글이 있으면 넣는 글이 그것을 바꾸고, 없으면 커서에 더한다. 글을 쓰는 것은
//! 앱과 같은 [`Pen`]과 [`Swap::put`]이고, 언제 부르는지는 `app/src/platform/android/keyboard.rs`에서 옮겨 적었다.

mod everyday;
mod patch;
mod writing;

use std::{collections::VecDeque, convert::Infallible, ops::Range};

use super::{
    BEFORE, Edit, Field, Reading, Site, Typing,
    arranging::Room,
    listing::Listing,
    marks::Marks,
    pen::{Line, SLOW, Written},
    reading::{self, Reader},
    session::{Acted, Host, Opening, Session, Swapped, Unsure, Way},
    spacing::{Around, LIST},
    swap::{Paper, Place, Put, Seen, Swap, reach_end, underline_behind, underline_last_line},
    tidying::{Answer, Ear, Step, Tidying},
    undoing::{Miss, Undo},
};
use crate::{
    fix,
    keys::{Action, Cursor, Editor, Keys},
    state::{Segment, SegmentState},
};

/// 입력란을 가진 앱의 성격.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum App {
    Plain,
    /// 글이 바뀔 때마다 입력란을 다시 연다. 밑줄이 풀린다.
    Restless,
    /// 보통의 앱인데, 보내느라 칸을 비우거나 밑줄을 풀 때 한 번씩 입력란을 다시 연다.
    Messenger,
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

/// 입력란이 키보드의 말을 다르게 다루는 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Habit {
    None,
    /// 키보드가 범위를 고르거나 밑줄을 옮겨도 따르지 않는다.
    Stubborn,
    /// 띄어쓰기를 하이픈으로 바꾼다.
    Hyphens,
    /// 커서 앞의 글은 알려 주지만 `getExtractedText`에는 답하지 않는다. 글은 [`GIVES`]만큼만 준다.
    Partial,
}

/// 앱이 알린 커서. 자리는 글자 수다. `composed`는 밑줄 친 글의 끝이고 없으면 `None`이다.
#[derive(Clone, Copy, Debug)]
struct Told {
    cursor: usize,
    composed: Option<usize>,
    at: u64,
}

thread_local! {
    /// 앱이 넣은 목록의 뒤에서 네 낱말이 넘게 말하는지 여부와, 그 목록. 검토한 시험만 켠다.
    static AFTER_LIST: std::cell::Cell<Option<&str>> = const { std::cell::Cell::new(None) };
}

/// 앱이 넣은 목록.
const PUT_LIST: &str = "할 일\n- 보고서\n- 장 보기";
const PUT_NUMBERS: &str = "할 일\n1. 보고서\n2. 장 보기";

thread_local! {
    /// 읽으면 이만큼(ms) 전의 글을 주는지.
    static LAG: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// 묶은 일을 끝날 때 하는지. 그 사이에 읽으면 묶기 전의 글을 준다.
    static DEFERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 어느 때의 글과 커서와 고른 범위.
type Past = (u64, Vec<char>, usize, Option<Range<usize>>);

thread_local! {
    /// 앱이 답하지 않을 때, 입력란을 열면서 알려 준 글을 쓰는지 여부. 앱의 `initial_text`다.
    static TOLD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// 앞 구간의 뒤에서 글 없이 끝나는 구간을 섞는지 여부.
    static NOISY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// [`Habit::Partial`]인 앱이 한 번에 주는 커서 앞의 글의 길이. 더 있어도 알리지 않는다.
    static GIVES: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    /// 입력란이 키보드의 말을 다르게 다루는 방식.
    static HABIT: std::cell::Cell<Habit> = const { std::cell::Cell::new(Habit::None) };
}

struct Input {
    /// 앱처럼, 쓰기 전에 다른 스레드에서 읽은 답과 그 차례.
    reader: Reader<()>,
    answer: Option<Past>,
    /// 다른 스레드에 물었지만 앱이 아직 답하지 않은 것.
    asked: Option<u64>,
    app: App,
    text: Vec<char>,
    cursor: usize,
    underlined: Option<Range<usize>>,
    /// 밑줄을 앱이 풀었고, 키보드가 확정한 적 없는 글. 다음 결과가 바꿀 수 있다.
    loose: Option<Range<usize>>,
    /// 키보드가 아직 받지 못한 커서 알림.
    updates: VecDeque<Told>,
    reopens: bool,
    /// 다시 열 일이 밀려 있는지 여부. 웹의 입력란은 글이 바뀌거나 묶은 일이 끝나야 다시 열고, 그 뒤에 옛 연결로 온 일은 버린다.
    due: bool,
    /// 묶은 일을 하는 중인지 여부. 앱의 `Connected`와 같이, [`Line`]의 일은 첫 번째부터 묶는다.
    batched: bool,
    now: u64,
    /// 이때까지 읽기에 답하지 않는다. 쓰기는 받는다.
    silent: u64,
    /// 다음에 범위를 고르라는 말을 받은 직후부터 이만큼 읽기에 답하지 않는다.
    stalls: u64,
    /// 앞으로 읽기를 이만큼 더 받으면 이 시간(ms) 동안 답하지 않는다.
    hangs: Option<(u32, u64)>,
    /// 읽기에 답하는 데 걸리는 시간(ms). 키보드는 그동안 멈춘다.
    slow: u64,
    /// 앱이 입력란을 다시 여는 사이라 연결이 끊겼는지 여부. 읽기에 답하지 않고 쓰기를 버린다.
    cut: bool,
    /// 끊긴 사이에 버린 쓰기가 있는지 여부.
    dropped: bool,
    /// 사용자나 앱이 글이나 커서를 바꾼 것을 키보드가 아직 모르는지 여부.
    touched: bool,
    /// 고른 범위. 커서는 그 끝에 있다.
    chosen: Option<Range<usize>>,
    /// 줄을 나눈 글을 거절하는지 여부.
    rejects: bool,
    /// 다음에 범위를 고른 직후에 연결이 끊기는지 여부. 고른 채 남는다.
    parts: bool,
    /// 키보드가 고른 채 끊겨 남은 범위와, 그 글을 키보드가 지우거나 덮었는지 여부.
    left: Option<Range<usize>>,
    wiped: bool,
    /// 다음에 확정하는 글이 들어가지 않고 연결이 끊기는지 여부.
    loses: bool,
    /// 줄바꿈만 넣었는지 여부. 웹의 대화 입력란에서는 엔터 키가 된다.
    broke: bool,
    /// 키보드가 마지막으로 넣은 글자. 읽지 못할 때 앞의 글로 본다.
    tail: Option<char>,
    /// 받는 가장 긴 글(글자). 넘치면 `InputFilter.LengthFilter`처럼 넣는 글의 뒤를 자른다.
    limit: usize,
    /// 글자마다, 키보드가 넣지 않은 글자인지 여부.
    given: Vec<bool>,
    /// 키보드가 자기가 넣지 않은 글자를 지웠거나 바꿨거나 골랐는지, 커서를 있던 곳이 아닌 곳에 두었는지 여부.
    harmed: bool,
    /// 키보드가 글을 고르기 전에 커서가 있던 자리.
    stood: usize,
    /// 커서의 앞뒤로 이만큼만 알려 준다(글자).
    window: usize,
    /// 늦게 반영하는 앱이면 지나온 글.
    past: Vec<Past>,
    /// 마지막으로 읽은 때. 그 뒤로 바뀐 것이 없으면 또 읽어도 기다리지 않는다.
    read: Option<(u64, u64, u64)>,
    /// 일을 묶기 시작할 때 밀려 있던 커서 알림의 수.
    batch_from: usize,
}

impl Input {
    /// 앞뒤에 글이 있고 커서가 그 사이에 있는 입력란.
    fn new(app: App, (before, after): (&str, &str)) -> Self {
        let lines = |text: &str| app.shows(text);
        Self {
            reader: Reader::default(),
            answer: None,
            asked: None,
            app,
            text: lines(before).chars().chain(lines(after).chars()).collect(),
            cursor: lines(before).chars().count(),
            underlined: None,
            loose: None,
            updates: VecDeque::new(),
            reopens: false,
            due: false,
            batched: false,
            now: 1000,
            silent: 0,
            stalls: 0,
            hangs: None,
            slow: 0,
            cut: false,
            dropped: false,
            touched: false,
            chosen: None,
            rejects: false,
            parts: false,
            left: None,
            wiped: false,
            loses: false,
            broke: false,
            tail: before.chars().last().filter(|_| app != App::Blind),
            limit: usize::MAX,
            given: vec![true; lines(before).chars().count() + lines(after).chars().count()],
            harmed: false,
            stood: 0,
            window: usize::MAX,
            past: Vec::new(),
            read: None,
            batch_from: 0,
        }
    }

    fn text(&self) -> String {
        self.text.iter().collect()
    }

    /// 읽기를 하나 받았다.
    fn count(&mut self) {
        if self.read == Some((self.now, self.slow, self.silent)) {
            return;
        }
        self.now += self.slow;
        match &mut self.hangs {
            Some((0, time)) => {
                self.silent = self.now + *time;
                self.hangs = None;
            }
            Some((left, _)) => *left -= 1,
            None => {}
        }
        self.read = Some((self.now, self.slow, self.silent));
    }

    fn near(&mut self) -> Option<String> {
        done(self.before(BEFORE))
    }

    /// 앱이 입력란을 열면서 알려 준 글. 앱이 답하지 않아도 안다.
    fn told(&self) -> Option<String> {
        let from = self.cursor.saturating_sub(BEFORE);
        (TOLD.get() && self.app != App::Blind).then(|| self.text[from..self.cursor].iter().collect())
    }

    fn around(&mut self, listing: &Listing) -> Around {
        match done(self.before(LIST)) {
            Some(before) => listing.read(&Site::default(), before, self.after()),
            None => self.tail.into(),
        }
    }

    fn after(&self) -> String {
        let mut left = BEFORE;
        let fits = |c: &&char| left.checked_sub(c.len_utf16()).map(|rest| left = rest).is_some();
        self.text[self.cursor..].iter().take_while(fits).collect()
    }

    /// `at`번째 글자의 자리. 앱과 키보드는 자리를 UTF-16으로 주고받는다.
    fn place(&self, at: usize) -> i32 {
        self.text[..at].iter().map(|c| c.len_utf16() as i32).sum()
    }

    /// `place`에 있는 글자의 번호. 글의 끝을 넘으면 `None`이다.
    fn letter(&self, place: i32) -> Option<usize> {
        let at = (0..=self.text.len()).find(|at| self.place(*at) >= place)?;
        assert_eq!(self.place(at), place, "the place is inside a letter");
        Some(at)
    }

    /// 메인 스레드에서 읽는다. 앱이 늦으면 앱의 `Connected::ask`처럼 늦은 앱으로 안다.
    fn stalls(&mut self) -> bool {
        if self.reader.answer().is_some() {
            return false;
        }
        if !self.reader.is_late(self.now) && self.silent > self.now + SLOW {
            self.reader.stall(self.now);
        }
        self.reader.is_late(self.now)
    }

    /// 다른 스레드에서 입력란을 읽는다. 앱이 답하지 않으면 답할 수 있게 된 뒤에 온다.
    fn ask(&mut self) {
        if let Some(number) = self.asked.filter(|_| self.now >= self.silent) {
            self.asked = None;
            return self.take_answer(number);
        }
        if !self.reader.must_ask(self.now) {
            return;
        }
        let Some(number) = self.reader.ask(self.now) else { return };
        if self.cut || self.reopens {
            // 끊긴 연결은 바로 답이 없다고 한다.
            self.reader.answered(number, reading::Answer::default());
            self.answer = None;
            return;
        }
        if self.now < self.silent {
            self.asked = Some(number);
            self.reader.expire(number, self.now);
            return;
        }
        self.take_answer(number);
    }

    fn take_answer(&mut self, number: u64) {
        let now = (self.now, self.text.clone(), self.cursor, self.chosen.clone());
        let seen = self.shown().cloned().unwrap_or(now);
        self.reader.answered(number, reading::Answer::default());
        self.answer = Some(seen);
    }

    fn remember(&mut self) {
        self.past.push((self.now, self.text.clone(), self.cursor, self.chosen.clone()));
    }

    /// 일을 묶기 시작한다.
    fn batch(&mut self) {
        if DEFERS.get() && !self.batched {
            self.remember();
        }
        if !self.batched {
            self.batch_from = self.updates.len();
        }
        self.batched = true;
    }

    /// 지금 읽으면 나오는 지난 글. 바로 반영하는 앱이면 `None`이다.
    fn shown(&self) -> Option<&Past> {
        if self.reader.answer().is_some() {
            return self.answer.as_ref();
        }
        if DEFERS.get() && self.batched {
            return self.past.last();
        }
        let at = self.now.checked_sub(LAG.get()).filter(|_| LAG.get() > 0)?;
        self.past.iter().rev().find(|past| past.0 <= at).or(self.past.first())
    }

    fn tell(&mut self) {
        self.read = None;
        if LAG.get() > 0 {
            self.remember();
        }
        let composed = self.underlined.as_ref().map(|range| range.end);
        self.updates.push_back(Told { cursor: self.cursor, composed, at: self.now });
    }

    /// `range`를 `text`로 바꾸고 커서를 그 뒤에 둔다.
    fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        let shorter = text.chars().count();
        let mut new: Vec<char> = self.app.shows(text).chars().collect();
        if HABIT.get() == Habit::Hyphens {
            new.iter_mut().filter(|c| **c == ' ').for_each(|c| *c = '-');
        }
        new.truncate(self.limit.saturating_sub(self.text.len() - range.len()));
        let shorter = shorter.min(new.len());
        let put = range.start..range.start + new.len();
        self.reopens |= self.app == App::Restless && self.text[range.clone()] != new[..];
        self.given.resize(self.text.len(), true);
        self.harmed |= self.given[range.clone()].contains(&true);
        self.given.splice(range.clone(), new.iter().map(|_| false));
        self.text.splice(range, new);
        self.cursor = put.start + shorter;
        self.loose = None;
        put
    }

    /// 연결이 끊겼는지 여부. 쓰기 직전에 부르며, 끊겼으면 버린 것으로 적는다.
    ///
    /// 글이 바뀌자마자 입력란을 다시 여는 앱에서는 다시 열릴 때까지 앞의 연결로 하는 일이 모두 버려진다.
    fn is_cut(&mut self) -> bool {
        self.reader.wrote();
        self.read = None;
        self.dropped |= self.cut;
        self.cut || self.reopens
    }

    /// `commitText`와 `setComposingText`.
    fn put(&mut self, text: &str, underlined: bool) {
        self.tail = text.chars().last().or(self.tail);
        self.broke |= !text.is_empty() && text.chars().all(|c| c == '\n');
        if self.chosen.is_some() && std::mem::take(&mut self.loses) {
            (self.left, self.dropped, self.reopens) = (self.chosen.clone(), true, true);
            return;
        }
        if self.is_cut() {
            return;
        }
        let again = self.underlined.is_some();
        let chosen = self.chosen.take();
        self.wiped |= chosen.is_some() && self.left.take() == chosen;
        let range = self.underlined.take().or(chosen).unwrap_or(self.cursor..self.cursor);
        let mut put = self.replace(range, text);
        if again && self.app == App::Paragraphs {
            // 밑줄 친 글을 다시 바꾸면 밑줄의 끝도 넣은 글의 길이만큼만 간다.
            put.end = self.cursor;
        }
        self.underlined = Some(put).filter(|put| underlined && !put.is_empty());
        self.tell();
        if !self.batched {
            self.reopens |= std::mem::take(&mut self.due);
        }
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
        self.wiped |= self.chosen.is_some() && self.left.take() == self.chosen;
        if let Some(chosen) = self.chosen.take() {
            // 자판은 고른 글이 있으면 그 글을 지운다.
            self.underlined = None;
            self.replace(chosen, "");
            return self.tell();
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
        (self.cursor, self.chosen) = (at.min(self.text.len()), None);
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
        self.chosen = None;
        self.touched = true;
        self.tell();
        sent
    }
}

fn done<T>(result: Result<T, Infallible>) -> T {
    let Ok(value) = result;
    value
}

impl Line for Input {
    type Error = Infallible;

    fn reach_end(&mut self, text: &str) -> Result<bool, Infallible> {
        reach_end(self, text)
    }

    fn underline_last_line(&mut self, text: &str) -> Result<bool, Infallible> {
        underline_last_line(self, text)
    }

    fn underline_behind(&mut self, text: &str) -> Result<bool, Infallible> {
        underline_behind(self, text)
    }

    fn now(&self) -> u64 {
        self.now
    }

    fn is_hidden(&self) -> bool {
        // 끊긴 연결은 글을 알려 주지 않는 앱처럼 바로 빈 답을 준다.
        self.app == App::Blind || self.cut || self.reopens
    }

    fn before(&mut self, units: usize) -> Result<Option<String>, Infallible> {
        self.count();
        let mut left = units;
        let fits = |c: &&char| left.checked_sub(c.len_utf16()).map(|rest| left = rest).is_some();
        let gives = GIVES.get();
        // 고른 글이 있으면 Android는 그 처음의 앞을 준다.
        let end = self.chosen.as_ref().map_or(self.cursor, |range| range.start);
        let from = end - self.text[..end].iter().rev().take_while(fits).count().min(gives);
        let answers = self.app != App::Blind && !self.cut && !self.reopens && self.now >= self.silent;
        let answers = !self.stalls() && answers;
        if let Some((_, text, cursor, chosen)) = self.shown() {
            let end = chosen.as_ref().map_or(*cursor, |range| range.start);
            return Ok(answers.then(|| text[end.saturating_sub(units)..end].iter().collect()));
        }
        Ok(answers.then(|| self.text[from..end].iter().collect()))
    }

    fn commit(&mut self, text: &str) -> Result<(), Infallible> {
        self.batch();
        self.put(text, false);
        Ok(())
    }

    fn compose(&mut self, text: &str) -> Result<(), Infallible> {
        self.batch();
        self.put(text, true);
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Infallible> {
        self.batch();
        self.end();
        Ok(())
    }

    fn loosen(&mut self) -> Result<(), Infallible> {
        self.end();
        Ok(())
    }

    fn delete(&mut self, units: usize) -> Result<(), Infallible> {
        self.batch();
        let end = self.underlined.as_ref().map_or(self.cursor, |range| range.start.min(self.cursor));
        let start = self.letter((self.place(end) - units as i32).max(0)).unwrap_or(end);
        self.erase(end - start);
        Ok(())
    }
}

/// 확정한 글을 바꾸는 길.
impl Paper for Input {
    type Error = Infallible;

    fn seen(&mut self) -> Result<Option<Seen>, Infallible> {
        self.count();
        let answers = self.app != App::Blind && !self.cut && !self.reopens && self.now >= self.silent;
        let answers = !self.stalls() && answers;
        if let Some((_, text, cursor, chosen)) = self.shown() {
            let Range { start, end } = chosen.clone().unwrap_or(*cursor..*cursor);
            let units = |at: usize| text[..at].iter().map(|c| c.len_utf16() as i32).sum::<i32>();
            let whole: String = text.iter().collect();
            return Ok(answers.then(|| Seen::new(&whole, 0, units(start), units(end))).flatten());
        }
        let Range { start, end } = self.chosen.clone().unwrap_or(self.cursor..self.cursor);
        let from = start.saturating_sub(self.window);
        let to = end.saturating_add(self.window).min(self.text.len());
        let text: String = self.text[from..to].iter().collect();
        let answers = answers && HABIT.get() != Habit::Partial;
        let [offset, start, end] = [from, start, end].map(|at| self.place(at));
        Ok(answers.then(|| Seen::new(&text, offset, start - offset, end - offset)).flatten())
    }

    fn select(&mut self, [start, end]: [i32; 2]) -> Result<(), Infallible> {
        let ignores = self.is_cut() || HABIT.get() == Habit::Stubborn;
        if let Some((start, end)) = self.letter(start).zip(self.letter(end)).filter(|_| !ignores) {
            if start != end {
                self.given.resize(self.text.len(), true);
                self.harmed |= self.given[start..end].contains(&true);
                self.stood = self.cursor;
            } else if self.chosen.is_some() {
                self.harmed |= end != self.stood;
            }
            (self.cursor, self.chosen) = (end, Some(start..end).filter(|range| !range.is_empty()));
            self.tell();
            let parts = start != end && std::mem::take(&mut self.parts);
            self.cut |= parts;
            self.left = parts.then_some(start..end);
            if start != end && self.stalls > 0 {
                self.silent = self.now + std::mem::take(&mut self.stalls);
            }
        }
        Ok(())
    }

    fn underline(&mut self, [start, end]: [i32; 2]) -> Result<(), Infallible> {
        let ignores = self.is_cut() || HABIT.get() == Habit::Stubborn;
        if let Some((start, end)) = self.letter(start).zip(self.letter(end)).filter(|_| !ignores) {
            self.underlined = Some(start..end);
            self.tell();
        }
        Ok(())
    }

    fn commit(&mut self, text: &str) -> Result<(), Infallible> {
        self.broke |= !text.is_empty() && text.chars().all(|c| c == '\n');
        if std::mem::take(&mut self.loses) {
            (self.left, self.dropped) = (self.chosen.clone(), true);
            self.reopens = true;
            return Ok(());
        }
        if self.is_cut() || self.rejects && text.contains('\n') {
            return Ok(());
        }
        let range = self.chosen.take().unwrap_or(self.cursor..self.cursor);
        self.replace(range, text);
        self.tell();
        Ok(())
    }

    fn begin(&mut self) -> Result<(), Infallible> {
        Ok(())
    }

    fn end(&mut self) -> Result<(), Infallible> {
        if std::mem::take(&mut self.batched) {
            // 앱은 묶은 일을 마친 뒤의 커서만 알린다.
            let last = self.updates.len().saturating_sub(1);
            self.updates.drain(self.batch_from.min(last)..last);
            self.reopens |= std::mem::take(&mut self.due);
        }
        Ok(())
    }
}

/// 받아쓰는 글. 펜이나 입력란과 함께 빌릴 때 쓴다.
fn said(typing: &mut Option<Typing>) -> &mut Typing {
    typing.as_mut().expect("it is always there")
}

/// 입력란에 하는 일만 옮겨 적은 키보드.
struct Keyboard {
    input: Input,
    session: Session,
    field: Field,
    /// 손으로 칠 때 쓰는 자판. 없으면 조합을 이어 가지 않는다.
    keys: Option<Keys>,
    next: i32,
    /// 말이 끝나면 다듬는지 여부.
    tidies: bool,
    tidying: Tidying,
    /// 언어 모델에 맡긴 글.
    question: Option<(u64, String)>,
    listening: bool,
    /// 중간 결과가 보이는지 여부.
    partials: bool,
    /// 화면을 돌리는 동안 입력란이 닫혔는지 여부.
    closed: bool,
    /// 닫힌 동안 온 구간.
    missed: Vec<Call>,
    /// 음성 판이 보이는지 여부. 글자는 글자 판에서만 칠 수 있고, 다듬기는 어느 판에서나 한다.
    voice: bool,
    /// 말하고 있거나 전사를 기다리는 구간.
    pending: Vec<i32>,
    /// 말이 끝난 시각.
    ended: Option<u64>,
    /// 앱이 줄을 나눈 글을 거절하는 것을 알았는지 여부.
    refused: bool,
    /// 부르는 말과 등록한 글.
    snippet: Option<(&'static str, &'static str)>,
    /// 이번에 말한 글에 사용자나 앱이 손을 댔는지 여부.
    handled: bool,
    /// 커서만 옮겨 손댄 것으로 볼 때, 옮기기 전의 글과 커서.
    left_from: Option<(Vec<char>, usize)>,
    /// 이번 받아쓰기에서 글 전체를 물은 수와, 확정한 글을 바꾼 수.
    wholes: u32,
    puts: u32,
    /// 지금까지 확정한 글을 바꾼 수.
    arranged: u32,
    /// 정리한 글로 바꾸기 전의 말한 글과, 그 뒤에 넣지 않은 마침표.
    before: Option<(String, Option<char>)>,
    /// 넣은 목록.
    listing: Listing,
    /// 화면을 돌린 뒤 새로 만든 칸을, 앱이 같은 칸을 다시 연 것으로 알리는지 여부.
    restarts: bool,
    /// 앱이 칸마다 다른 번호를 주는지 여부.
    named: bool,
    /// 화면을 돌린 뒤 열리는 칸의 안내 글이 다른지 여부.
    strange: bool,
    /// 앱이 글이 바뀐 입력란을 아직 다시 열지 않는지 여부.
    late: bool,
    /// 앱이 같은 칸을 다시 열었는지 여부.
    opened: bool,
    /// 칸이 비어 다음 말을 처음 하는 말로 보았는지 여부.
    restarted: bool,
    /// 마이크를 켠 채 쉴 때도 정리하는지 여부.
    pauses: bool,
    /// 지키지 못한 약속.
    broken: Option<String>,
}

impl Host for Keyboard {
    type Env<'l> = ();
    type Error = Infallible;
    type Line<'l> = Input;

    /// 앱이 글이 바뀐 것을 보고 입력란을 다시 열면 따라 연다.
    fn with_line<R>(
        &mut self,
        (): &mut (),
        _: R,
        run: impl FnOnce(&mut Session, &mut Input) -> Result<R, Infallible>,
    ) -> Result<R, Infallible> {
        let result = run(&mut self.session, &mut self.input);
        Paper::end(&mut self.input)?;
        self.settle_down();
        result
    }

    fn wrote(&mut self) {}

    fn let_go(&mut self) {}

    fn session(&mut self) -> &mut Session {
        &mut self.session
    }

    fn now(&self) -> u64 {
        self.input.now
    }

    fn breaks(&self) -> bool {
        self.field.breaks() && !self.refused
    }

    fn refuse_lines(&mut self) {
        self.refused = true;
    }

    fn phrase(&self, segment: &Segment) -> Option<String> {
        let (name, text) = self.snippet?;
        (segment.text.trim_end_matches('.') == name && !self.field.password).then(|| text.to_owned())
    }

    fn around(&mut self, (): &mut ()) -> Result<Around, Infallible> {
        Ok(self.input.around(&self.listing))
    }

    fn swap(&mut self, (): &mut (), swap: &Swap) -> Result<Result<Swapped, Miss>, Infallible> {
        Ok(Self::swap(self, swap))
    }

    fn finish_hand(&mut self, (): &mut ()) -> Result<(), Infallible> {
        Self::finish_hand(self);
        Ok(())
    }

    fn hold_words(&mut self, (): &mut ()) -> Result<(), Infallible> {
        Ok(())
    }

    fn phrase_put(&mut self, _: &str, put: &Swapped) {
        self.listing.forget(&Site::default(), &put.text);
    }

    fn start_over(&mut self) {
        self.tidying.forget();
        self.restarted = true;
        // 빈 칸에는 손을 댄 글이 없다.
        self.handled = false;
        if !self.input.text.is_empty() {
            self.fail("the speech starts over in a field with text");
        }
    }

    fn take_in(&mut self, _: &Segment) {}

    fn show_undo(&mut self) {}
}

impl Keyboard {
    fn new(app: App, field: Field, tidies: bool, around: (&str, &str)) -> Self {
        let mut input = Input::new(app, around);
        let field = Field { web: field.web || app == App::Paragraphs, ..field };
        let mut listing = Listing::default();
        if [PUT_LIST, PUT_NUMBERS].contains(&around.0) {
            listing.put(&Site::default(), &input.text());
        }
        let around = input.around(&listing);
        Self {
            // 읽을 수 없는 칸에서는 넣기 전에 확인하지 못하므로 다듬지 않는다.
            session: Session {
                typing: Some(Typing::new(around, field, 0).tidy(tidies && app != App::Blind)),
                ..Session::default()
            },
            input,
            field,
            keys: None,
            next: 0,
            tidies,
            tidying: Tidying::default(),
            question: None,
            listening: true,
            partials: true,
            closed: false,
            missed: Vec::new(),
            voice: true,
            pending: Vec::new(),
            ended: None,
            refused: false,
            snippet: None,
            handled: false,
            left_from: None,
            wholes: 0,
            puts: 0,
            arranged: 0,
            before: None,
            listing,
            restarts: false,
            named: true,
            strange: false,
            late: false,
            opened: false,
            restarted: false,
            pauses: false,
            broken: None,
        }
    }

    /// 받아쓰는 글.
    fn typing(&mut self) -> &mut Typing {
        said(&mut self.session.typing)
    }

    // 저절로 다듬기 --------------------------------------------------------------

    /// 일을 하나 마칠 때마다 부른다.
    fn tidy(&mut self) {
        if self.closed {
            return;
        }
        done(self.learn(&mut ()));
        self.insert_called();
        let speaking = self.listening && !self.session.unheard.is_empty();
        let ends = !self.listening && self.pending.is_empty();
        self.ended = self.ended.filter(|_| ends).or(ends.then_some(self.input.now));
        // 커서가 말한 글의 뒤에 없으면 정리하지 않는다.
        let lines = self.field.breaks() && !self.refused;
        let room = (!self.session.stale).then_some(Room { lines, waits: self.field.web });
        let rests = room.filter(|_| self.pauses && self.listening);
        let end = room.filter(|_| ends);
        let ear = Ear { listening: self.listening, speaking, partials: self.partials, end, rests };
        let (typing, now) = (said(&mut self.session.typing), self.input.now);
        let tidied = done(self.session.pen.tidy(&mut self.input, typing, &mut self.tidying, ear, now));
        self.session.stale |= tidied.moved;
        if tidied.moved {
            done(self.learn(&mut ()));
        }
        for step in tidied.steps {
            match step {
                Step::Ask { number, text, .. } => {
                    let bare = |text: &str| text.replace(['.', ' '], "");
                    let typing = said(&mut self.session.typing);
                    let whole = format!("{}{}", typing.typed(), typing.composed());
                    self.wholes += u32::from(ends && bare(&whole) == bare(&text));
                    self.question = Some((number, text));
                    if self.wholes > 1 && !self.pauses {
                        self.fail("the whole text is asked twice");
                    }
                }
                Step::Put { swap, held } => self.arrange(&swap, held),
                Step::Stop => self.question = None,
                Step::Write { .. } => panic!("the pen writes"),
            }
        }
        self.settle_down();
    }

    fn fail(&mut self, why: &str) {
        self.broken.get_or_insert_with(|| why.to_owned());
    }

    /// 확정한 글을 정리한 글로 바꾼다. 말이 끝났고, 손대지 않았고, 그대로 있을 때 한 번만 바꿔야 한다.
    fn arrange(&mut self, swap: &Swap, held: Option<char>) {
        if self.session.stale || !done(self.session.pen.stands(&mut self.input, &swap.from)) {
            return;
        }
        let before = (self.typing().typed().to_owned(), self.typing().unsaid());
        let put = self.swap(swap);
        let lines = swap.to.contains('\n');
        if self.refused && lines {
            self.fail("lines are put again in an app that refuses them");
        }
        match put {
            Ok(Swapped { text, sure: true, .. }) => {
                self.typing().retell(&text, held);
                self.typing().put_from(&swap.to);
            }
            Ok(Swapped { text: to, .. }) => {
                self.session.unsure = Some(Unsure { from: swap.from.clone(), to, held, reverts: false });
                self.hold_on();
            }
            Err(Miss::Refused) if lines => return self.refused = true,
            Err(_) => return,
        }
        if !self.pauses {
            if self.ended.is_none_or(|ended| self.input.now > ended + 8000) {
                self.fail("the text is arranged too late");
            }
            if self.listening || self.closed {
                self.fail("the text is arranged before the end");
            }
        }
        if self.typing().speaks() {
            self.fail("the text is arranged while more is spoken");
        }
        if self.handled {
            self.fail("a touched text is arranged");
        }
        self.puts += 1;
        self.arranged += 1;
        if self.puts > 1 && !self.pauses {
            self.fail("the text is arranged twice");
        }
        // 여러 번 정리해도 처음에 말한 글로 돌아간다. 그 뒤에 이어 말했으면 여기서는 알 수 없다.
        self.before = (!self.pauses).then_some(before);
    }

    /// 글을 바꾸는 일. 앱의 `swap`과 같다.
    fn swap(&mut self, swap: &Swap) -> Result<Swapped, Miss> {
        self.session.left = None;
        let put = match done(swap.put(&mut self.input)) {
            Put::Whole(end, text) => Swapped { end, text, sure: true },
            Put::Unsure(end, left) => {
                self.session.left = Some(*left);
                Swapped { end, text: swap.to.clone(), sure: false }
            }
            Put::Unanswered => return Err(Miss::Unanswered),
            Put::Refused => return Err(Miss::Refused),
            Put::Cut => return Err(Miss::Cut),
            Put::Moved | Put::Gone => return Err(Miss::Moved),
        };
        self.input.tail = put.text.chars().last().or(self.input.tail);
        self.listing.put(&Site::default(), &put.text);
        Ok(put)
    }

    fn give_in(&mut self) {
        done(Host::give_in(self, &mut ()));
    }

    /// 듣는 동안 바꾼 글을 확인하지 못했다. 앱의 `hold_on`과 같다.
    fn hold_on(&mut self) {
        if self.listening {
            self.session.hold_on(self.input.now);
        }
    }

    /// 두고 온 것을 마무리하고, 바꾼 글이 들어갔는지 읽어 본다.
    fn make_sure(&mut self) {
        done(self.release(&mut ()));
        let before = self.input.near();
        self.session.make_sure(before.as_deref());
    }

    fn insert_called(&mut self) {
        done(Host::insert_called(self, &mut ()));
    }

    /// 사용자는 글이 보인 뒤에 보내거나 그 안을 누른다. 키보드도 그때에는 들어간 것을 안다.
    fn settle_in(&mut self) {
        for _ in 0..20 {
            if !self.session.pen.desk.is_pending() {
                break;
            }
            self.wait(60);
        }
    }

    /// 손을 댔다. 아직 보이는 글이 없으면 이번 글에 댄 것이 아니다.
    fn touch(&mut self) {
        self.left_from = None;
        self.handled |= !self.typing().composed().is_empty() || !self.typing().typed().is_empty();
    }

    /// 커서만 `at`으로 옮긴다. 글이 그대로일 때 옮기기 전의 자리로 돌아오면 손대지 않은 것과 같다.
    fn move_cursor(&mut self, at: usize) {
        let here = (self.input.text.clone(), self.input.cursor);
        if at != here.1 {
            if self.left_from.as_ref().is_some_and(|(text, from)| (text, *from) == (&here.0, at)) {
                (self.handled, self.left_from) = (false, None);
            } else if !self.handled {
                self.touch();
                self.left_from = self.handled.then_some(here);
            }
        }
        self.input.touch(at);
    }

    /// 다시 받아쓰는 것처럼 말한 글 전체를 바꾼다. 바꾼 글이 말한 글이 된다.
    fn fix(&mut self) -> bool {
        let typed = self.typing().typed().to_owned();
        if self.session.stale || self.typing().speaks() || !typed.contains(['나', '다']) || !self.is_before(&typed) {
            return false;
        }
        self.touch();
        self.before = None;
        let fixed = typed.replace(['나', '다'], "라");
        let swap = Swap { place: Place::Behind, from: typed, to: fixed, end: None, before: None };
        let Ok(Swapped { text: fixed, .. }) = self.swap(&swap) else { return false };
        let held = self.typing().left(&fixed);
        self.typing().rewrite(&fixed, held);
        true
    }

    fn answer(&mut self, number: u64, answer: Answer) {
        self.question.take_if(|(asked, _)| *asked == number);
        // 닫힌 동안에 온 답은 적어 두었다가 다시 열리면 쓴다.
        self.session.pen.answer(number, answer);
        self.tidy();
    }

    fn let_be(&mut self) -> bool {
        done(Host::let_be(self, &mut ()))
    }

    /// 다듬기 전의 글로 되돌린다. 되돌렸으면 그 글이다.
    fn untidy(&mut self) -> Option<String> {
        let swap = self.typing().untidy().filter(|_| !self.session.stale)?;
        let sure = self.swap(&swap).ok()?.sure;
        if !sure && self.listening {
            self.typing().close();
            let Swap { from, to, .. } = swap.clone();
            self.session.unsure = Some(Unsure { from, to, held: None, reverts: true });
            self.hold_on();
        } else {
            self.typing().revert();
        }
        if let Some((before, held)) = self.before.take()
            && before == swap.to
            && self.typing().unsaid() != held
        {
            self.fail("the stop is forgotten when the text comes back");
        }
        (self.handled, self.left_from) = (true, None);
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
            let Some(at) = told
                .into_iter()
                .chain(self.session.pen.next(&self.tidying, false))
                .chain(self.input.asked.map(|_| self.input.silent.max(self.input.now)))
                .chain(self.input.reader.is_stranded(self.input.now).then_some(self.input.now))
                .chain(self.session.next())
                .min()
                .filter(|at| *at <= until)
            else {
                break;
            };
            self.input.now = at.max(self.input.now);
            if told.is_some_and(|told| told <= self.input.now) {
                self.select();
            }
            let answered = self.input.asked.is_some() && self.input.now >= self.input.silent;
            if answered || self.input.reader.is_stranded(self.input.now) || self.session.pen.is_due(self.input.now) {
                self.input.ask();
            }
            self.tidy();
            self.input.reader.done();
        }
        self.input.now = until;
    }

    // 입력란 --------------------------------------------------------------------

    /// 바꿀 글이 거기에 없어 넣지 못했으면 `false`.
    fn write(&mut self, edits: Vec<Edit>) -> bool {
        done(Host::write(self, &mut (), edits)) != Written::Lost
    }

    /// 앱이 글이 바뀐 것을 보고 입력란을 다시 열면 따라 연다.
    fn settle_down(&mut self) {
        if self.typing().loose && self.input.underlined.is_none() {
            // 밑줄이 없어진 것으로 잘못 안 채 앞 문장만 확정하면, 아직 확정하지 않은 뒤의 글에도 밑줄이 보이지 않는다.
            let length = self.typing().composed().chars().count();
            self.input.loose = Some(self.input.cursor.saturating_sub(length)..self.input.cursor);
        }
        for round in 0.. {
            if self.late || !std::mem::take(&mut self.input.reopens) {
                break;
            }
            assert!(round < 20, "the field is reopened forever");
            self.input.loosen();
            self.reopen();
            // 앱은 입력란이 열리면 곧바로 이어 간다.
            self.insert_called();
        }
    }

    fn is_before(&mut self, text: &str) -> bool {
        self.input.near().is_some_and(|before| before.ends_with(text))
    }

    /// [`App::Messenger`]면 입력란을 한 번 다시 연다.
    fn reopen_once(&mut self) {
        if self.input.app == App::Messenger {
            self.input.updates.clear();
            self.reopen();
        }
    }

    /// 앱이 같은 칸을 다시 열었다.
    fn reopen(&mut self) {
        self.opened = true;
        self.input.reader.open();
        self.session.pen.open();
        let mut early = None;
        let composing = std::mem::take(&mut self.session.composing);
        if self.typing().composed().is_empty() {
            let before = self.input.near().filter(|_| self.input.chosen.is_none());
            let withheld = self.typing().withholds();
            let keys = self.keys.as_mut().filter(|_| !withheld);
            let resumed = keys.map(|keys| done(self.session.resuming.resume(&mut self.input, keys, before.as_deref())));
            if resumed == Some(true) {
                self.session.composing =
                    self.keys.as_ref().map(|keys| keys.composed().to_string()).unwrap_or(composing);
            } else {
                done(self.leave_hand(&mut ()));
            }
            early = before;
        } else if let Some(keys) = &mut self.keys {
            keys.leave_aside();
        }
        self.make_sure();
        let before = self.input.near().or_else(|| self.input.told());
        let known = early.or_else(|| before.clone()).unwrap_or_default();
        let chosen = done(self.input.seen()).is_some_and(|seen| super::patch::selected(&seen).is_some());
        // 앱은 웹의 칸이면 커서의 자리를 보고 다른 빈 칸인지 가린다.
        let reading = match before.as_deref() {
            Some("") if !self.field.web && !chosen => Reading::Emptied,
            Some(before)
                if said(&mut self.session.typing).seems_lost(before)
                    && said(&mut self.session.typing).is_apart(&self.input.after()) =>
            {
                Reading::Apart(before)
            }
            before => before.map_or(Reading::Failed, Reading::Text),
        };
        let opening = Opening { restless: true, ..self.opening(Way::Again, reading) };
        let edits = self.session.reopen(opening, self.keys.as_mut()).expect("it goes on");
        if let Some(keys) = &mut self.keys {
            let at = self.input.place(self.input.cursor);
            keys.hold_on();
            keys.open(editor(), &known, Cursor { start: at, end: at, composed: -1 });
        }
        self.write(edits);
    }

    fn opening<'a>(&self, way: Way, reading: Reading<'a>) -> Opening<'a> {
        let (field, named, next) = (self.field, self.named, self.next);
        Opening { way, field, reading, before: None, after: None, restless: false, strange: false, named, next }
    }

    fn compare(&mut self) {
        let before = self.input.near();
        done(Host::compare(self, &mut (), before.as_deref()));
    }

    fn ask(&mut self) {
        if !self.session.pen.desk.is_empty() {
            self.input.ask();
        }
    }

    /// 밀린 커서 알림 하나를 받는다.
    fn select(&mut self) {
        let Some(told) = self.input.updates.pop_front() else { return };
        self.input.reader.wrote();
        self.see(told);
        // 자판의 로직은 커서가 조합하던 글의 바로 뒤에 없으면 조합을 끝낸다. 앞서 한 일의 늦은 알림은 가려낸다.
        // 자판이 있으면 그 시험이 자판에 직접 알린다.
        if self.input.touched && !self.typing().speaks() && self.keys.is_none() {
            self.finish_hand();
        }
        self.input.touched &= !self.input.updates.is_empty();
    }

    fn see(&mut self, told: Told) {
        self.session.pen.told(told.composed.map_or(-1, |end| end as i32));
        self.typing().stand();
        if done(Host::select(self, &mut (), told.composed == Some(told.cursor))) {
            if self.keys.is_some() {
                composed::told(self);
            }
            self.compare();
        }
    }

    /// 화면을 돌린다. 키보드의 화면만 새로 만들어져 같은 입력란이 다시 열린 다음, 앱이 화면을 새로 만들면 닫힌다.
    ///
    /// `forgets`이면 앱이 밑줄 친 글을 옮기지 않아 새 화면에는 확정한 글만 있다.
    fn close(&mut self, forgets: bool) {
        while !self.input.updates.is_empty() {
            self.select();
        }
        self.finish_hand();
        self.session.pen.open();
        self.make_sure();
        let read = self.input.near();
        if read.is_none() {
            self.let_be();
        }
        let opening = Opening { before: read.as_deref(), ..self.opening(Way::Again, Reading::Untouched) };
        let edits = self.session.reopen(opening, None).expect("it goes on");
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
        // 앱의 `open_field`와 같다.
        self.session.composing.clear();
        self.session.pen.open();
        self.make_sure();
        let read = self.input.near();
        let after = read.is_some().then(|| self.input.after());
        let read = read.or_else(|| self.input.told());
        let reading = read.as_deref().map_or(Reading::Failed, Reading::Text);
        let way = if self.restarts { Way::Renewed } else { Way::Anew };
        let opening = Opening { after: after.as_deref(), strange: self.strange, ..self.opening(way, reading) };
        let edits = self.session.reopen(opening, None);
        let goes_on = edits.is_some();
        match edits {
            Some(edits) => {
                self.input.tail = read.and_then(|before| before.chars().last());
                self.write(edits);
            }
            None => {
                // 받아쓰던 것을 멈춘다.
                self.session.typing = Some(Typing::default());
                self.typing().end();
                (self.listening, self.session.stale) = (false, true);
                self.pending.clear();
                self.session.unheard.clear();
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
        self.give_in();
        done(Host::confirm(self, &mut ()));
        let around = self.around();
        let held = self.typing().held(&around.before);
        let chosen = self.input.chosen.clone();
        let over = chosen.map(|range| [self.input.place(range.start), self.input.place(range.end)]);
        let typing = Typing::new(around, self.field, self.next)
            .over(over)
            .resume(held)
            .tidy(self.tidies && self.input.app != App::Blind);
        self.session.typing = Some(typing);
        (self.session.stale, self.listening, self.voice) = (false, true, true);
        (self.handled, self.wholes, self.puts, self.before) = (false, 0, 0, None);
        self.tidying.speak(None);
        self.session.unheard.clear();
    }

    fn around(&mut self) -> Around {
        self.input.around(&self.listing)
    }

    fn finish_hand(&mut self) {
        if !self.session.composing.is_empty() {
            self.hand("", Hand::Finish);
        }
    }

    fn hear(&mut self, segment: &Segment) {
        self.pending.retain(|id| *id != segment.id);
        if segment.pending() {
            self.pending.push(segment.id);
        }
        if self.closed {
            return self.missed.push(Call::Hear(Box::new(segment.clone())));
        }
        self.ask();
        done(Host::hear(self, &mut (), segment));
        self.input.reader.done();
        self.settle_down();
    }

    fn unhear(&mut self, id: i32) {
        self.pending.retain(|pending| *pending != id);
        if self.closed {
            return self.missed.push(Call::Unhear(id));
        }
        done(Host::unhear(self, &mut (), id));
    }

    fn hand(&mut self, text: &str, hand: Hand) {
        let fresh = self.session.composing.is_empty() && hand != Hand::Finish;
        match hand {
            Hand::Compose => text.clone_into(&mut self.session.composing),
            Hand::Commit | Hand::Finish => self.session.composing.clear(),
            Hand::Erase => {}
        }
        if hand != Hand::Finish {
            self.touch();
        }
        let action = match hand {
            Hand::Commit => Action::Commit(text.chars().collect()),
            Hand::Compose => Action::Compose(text.chars().collect()),
            Hand::Finish => Action::Finish,
            Hand::Erase => Action::Erase,
        };
        if let Acted::Left(_) = done(Host::act(self, &mut (), action, fresh)) {
            match hand {
                Hand::Commit => self.input.put(text, false),
                Hand::Compose => self.input.put(text, true),
                Hand::Finish => self.input.end(),
                Hand::Erase => self.input.erase(1),
            }
        }
        self.settle_down();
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
    /// 말을 마치고 글 전체를 정리하는 동안 사용자와 앱이 손을 댄다.
    End,
    /// 말하고 치는 동안 앱이 한동안 읽기에 답하지 않는다.
    Silent,
    /// 답하지 않는 시간이 늘 짧고, 손으로 치지 않는다. 두 번 적힌 글이 끝까지 남으면 안 된다.
    Brief,
    /// 거기에 더해, 앱이 입력란을 다시 여는 사이에 연결이 끊긴다.
    Cut,
}

impl Mix {
    /// [`play`]에서 글 없이 끝나는 구간을 섞는 일의 번호.
    const NOISE: u32 = 28;

    fn pick(self, dice: &mut Dice) -> u32 {
        // 모두에 있는 일, 사용자가 하는 일, 앱이 하는 일의 차례다.
        const SPEECH: [u32; 20] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 15, 15, 15, 15, 16, 17, 18, 20, 20, 20, 21];
        const USER: [u32; 10] = [9, 10, 11, 14, 19, 19, 19, 24, 25, 25];
        const END: [u32; 32] = [
            27, 27, 27, 27, 27, 27, 15, 15, 15, 15, 15, 15, 6, 6, 17, 20, 18, 26, 26, 7, 9, 11, 12, 13, 19, 19, 19, 19,
            21, 21, 24, 25,
        ];
        let more: &[&[u32]] = match self {
            Self::End => &[&END],
            Self::Speech => &[&SPEECH],
            Self::User => &[&SPEECH, &USER],
            Self::App => &[&SPEECH, &USER, &[12, 13]],
            Self::Silent | Self::Brief => &[&SPEECH, &[22, 22]],
            Self::Cut => &[&SPEECH, &[22, 23, 23]],
        };
        let mut steps = more.concat();
        if NOISY.get() {
            steps.extend([Self::NOISE; 6]);
        }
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
    /// 다시 받아쓴 글로 바꿨는지 여부. 그 뒤로는 저절로 바뀌지 않아야 한다.
    fixed: bool,
    /// 말이 끝난 시각. 그 뒤에 입력란을 건드렸으면 전사가 끝난 시각이다.
    closed: Option<u64>,
}

impl Said {
    fn new(id: i32, disturbed: bool) -> Self {
        Self { id, listens: true, shown: false, done: false, disturbed, fixed: false, closed: None }
    }

    fn partial(&self) -> String {
        char::from_u32(0xb8c0 + self.id as u32).expect("a letter").to_string()
    }

    fn whole(&self) -> String {
        format!("{}나", self.partial())
    }

    /// 전사한 글. 둘에 하나는 언어 모델이 뺄 말로 시작한다.
    fn heard(&self) -> String {
        let more = if AFTER_LIST.get().is_some() && self.id % 3 > 0 { " 가가 거거 고고" } else { "" };
        // 번호 목록의 뒤에서는 다음 항목부터 말한다.
        let order = if AFTER_LIST.get() == Some(PUT_NUMBERS) && self.id == 0 { "셋째, " } else { "" };
        format!("{order}{}{}{more}.", if self.id % 2 == 0 { "음, " } else { "" }, self.whole())
    }
}

/// 앱이 바꾼 낱말의 앞에 붙는 글자. 되돌리면 없어진다.
const SWAPPED: char = 'q';

/// 마지막 낱말을 앱이 바꾼 것으로 한다.
fn swap_last(segment: &mut Segment) {
    let said = segment.text.clone();
    let Some((at, word)) = said.split_whitespace().enumerate().last() else { return };
    fix::swap(segment, &said, [(at..at + 1, format!("{SWAPPED}{word}").as_str())], fix::By::Listed);
}

/// 언어 모델이 다듬은 글. 뺄 말을 빼고 말끝을 고친다.
fn tidied(text: &str) -> String {
    text.replace("음, ", "").replace('나', "다")
}

/// 목록으로 정리한 글. 말한 구간마다 한 줄이다.
fn listed(text: &str) -> String {
    let items: Vec<&str> = text.split_whitespace().filter(|word| *word != "음,").collect();
    items.iter().map(|item| format!("- {}", item.trim_end_matches('.'))).collect::<Vec<_>>().join("\n")
}

/// 키보드에 한 일. 다듬지 않는 키보드에도 똑같이 한다.
enum Call {
    Hear(Box<Segment>),
    Unhear(i32),
    Hand(String, Hand),
    Finish,
    /// 마이크를 누른다. 다음에 열릴 구간의 번호다.
    Start(i32),
}

impl Call {
    fn make(&self, keyboard: &mut Keyboard) {
        match self {
            Self::Hear(segment) => keyboard.hear(segment),
            Self::Unhear(id) => keyboard.unhear(*id),
            Self::Hand(text, hand) => keyboard.hand(text, *hand),
            Self::Finish => keyboard.finish_hand(),
            Self::Start(next) => {
                keyboard.next = *next;
                keyboard.start();
            }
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

/// 저절로 일어난 일이 확정한 글을 바꾸지 않았는지 본다. `composed`는 그때까지 확정하지 않은 글이다.
fn only_the_soft_part_changed(before: &Input, composed: &str, after: &Input) -> bool {
    let kept = |range: Range<usize>| {
        let (head, tail) = (&before.text[..range.start], &before.text[range.end..]);
        after.text.len() >= head.len() + tail.len() && after.text.starts_with(head) && after.text.ends_with(tail)
    };
    let at_cursor = kept(before.cursor..before.cursor);
    // 문단으로 나누는 편집기에서는 마지막 줄에만 밑줄을 두므로, 그 앞의 줄들도 아직 확정하지 않은 것이다.
    let length = before.app.shows(composed).chars().count();
    let above = |range: &Range<usize>| {
        let start = range.end.saturating_sub(length);
        before.app == App::Paragraphs
            && before.text[start..range.end].iter().collect::<String>() == before.app.shows(composed)
            && kept(start..range.end)
    };
    let soft = |range: &Range<usize>| kept(range.clone()) || above(range);
    // 입력란이 다시 열리면 확정하지 않은 글에도 밑줄이 없다.
    let start = before.cursor.saturating_sub(length);
    let bare = before.text[start..before.cursor].iter().collect::<String>() == before.app.shows(composed);
    at_cursor
        || bare && kept(start..before.cursor)
        || [&before.underlined, &before.loose].into_iter().flatten().any(soft)
}

fn play(seed: u32, app: App, field: Field, mix: Mix) -> Result<(), String> {
    let mut dice = Dice(seed);
    let around = [("", ""), ("", ""), (BEHIND, AHEAD), (BEHIND, "\n뒷말"), ("앞말", ""), ("앞말\n", AHEAD)]
        [dice.pick(6) as usize];
    let around = AFTER_LIST.get().map_or(around, |list| (list, ["", "\n뒤의 글"][dice.pick(2) as usize]));
    let shown = [app.shows(around.0), app.shows(around.1)];
    let mut keyboard = Keyboard::new(app, field, true, around);
    keyboard.partials = !seed.is_multiple_of(4);
    keyboard.input.rejects = seed % 7 == 3;
    let partials = keyboard.partials;
    let mut calls: Vec<Call> = Vec::new();
    let (mut said, mut typed): (Vec<Said>, Vec<(char, bool)>) = (Vec::new(), Vec::new());
    // 손으로 친 문장 부호의 수. 말한 글에는 없는 것만 친다.
    let mut marks = [0; MARKS.len()];
    let mut sent = String::new();
    let mut log = vec![format!("the cursor is between {around:?}, partials={partials}")];
    // 읽지 못해 띄어쓰기와 넣지 않은 마침표를 모를 수 있는지 여부.
    let mut unread = false;
    let mut touched = false;
    let mut stopped = false;
    // 화면을 돌리면 앞에서 넣지 않은 마침표와 커서 뒤의 글을 잊어, 마침표와 띄어쓰기가 달라질 수 있다.
    let mut turned = false;
    let mut dropped = false;
    // 줄을 나눈 답이 온 적이 있는지 여부.
    let mut lined = false;
    // 사용자나 앱이 입력란을 건드린 것을 키보드가 아직 모르는지 여부.
    let mut unsettled = false;
    // 글이 아직 없는 구간이 있으면, 전사를 기다리는지 여부와 그렇게 된 시각.
    let mut waits: Option<(bool, u64)> = None;
    for _ in 0..40 {
        keyboard.wait([0, 0, 30, 200, 600][dice.pick(5) as usize]);
        let known = Input {
            reader: Reader::default(),
            answer: None,
            asked: None,
            left: None,
            text: keyboard.input.text.clone(),
            underlined: keyboard.input.underlined.clone(),
            loose: keyboard.input.loose.clone(),
            chosen: None,
            given: Vec::new(),
            updates: VecDeque::new(),
            past: Vec::new(),
            ..keyboard.input
        };
        let composed = keyboard.typing().composed().to_owned();
        // 들어갔는지 모르는 글이 있으면, 기다리던 것이 들어가며 바뀐다.
        let pending = keyboard.session.pen.desk.is_pending() || keyboard.closed;
        let (mut by_itself, mut disturbs) = (true, false);
        let arranged = keyboard.arranged;
        let mut call = |keyboard: &mut Keyboard, call: Call| {
            call.make(keyboard);
            calls.push(call);
        };
        let mut hear = |keyboard: &mut Keyboard, id, state, text: String| {
            let language = Some("ko".to_owned());
            // 중간 결과를 끄면 최종 결과가 올 때까지 글이 없다.
            let text = if partials || state == SegmentState::Done { text } else { String::new() };
            let mut segment = Segment { id, state, text, language, ..Segment::default() };
            if state == SegmentState::Done && id % 3 == 1 {
                swap_last(&mut segment);
            }
            call(keyboard, Call::Hear(Box::new(segment)));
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
            let pending = keyboard.session.pen.desk.is_pending();
            if !keyboard.turn() {
                if !unread && !touched && app != App::Blind {
                    return Err(format!("it stops listening\nseed {seed} {app:?}\n{}", log.join("\n")));
                }
                // 사용자가 마이크를 다시 누른다.
                said.iter_mut().for_each(|one| one.disturbed = true);
                stopped = true;
                // 답하지 않는 사이에 친 글자는 들어가지 않았을 수 있다.
                dropped |= pending;
                keyboard.start();
            }
            keyboard.tidy();
        }
        if mix == Mix::Brief && matches!(step, 7 | 8) {
            continue;
        }
        match step {
            // 말한다. 앞의 구간은 닫혀 전사를 기다린다. 구간은 한 번에 하나만 듣고, 전사는 말한 순서대로 끝난다.
            0 | 1 => {
                if !keyboard.listening {
                    if keyboard.closed || said.iter().any(|one| !one.done) {
                        continue;
                    }
                    log.push("the microphone".to_owned());
                    let next = keyboard.next;
                    call(&mut keyboard, Call::Start(next));
                }
                let mut hear = |keyboard: &mut Keyboard, id, state, text: String| {
                    let language = Some("ko".to_owned());
                    let text = if partials || state == SegmentState::Done { text } else { String::new() };
                    call(keyboard, Call::Hear(Box::new(Segment { id, state, text, language, ..Segment::default() })));
                };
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
            // 손으로 친다. 셋에 하나는 문장 부호이고, 방금 말한 글에 이어 붙는다.
            7 => {
                by_itself = false;
                call(&mut keyboard, Call::Finish);
                let turn = typed.len() + marks.iter().sum::<usize>();
                let text = if turn % 3 == 2 {
                    let at = turn / 3 % MARKS.len();
                    marks[at] += 1;
                    MARKS[at].to_string()
                } else {
                    // 글자는 글자 판에서 친다. 부호는 음성 판에도 있다.
                    keyboard.voice = false;
                    letter(&mut typed)
                };
                log.push(format!("type {text}"));
                call(&mut keyboard, Call::Hand(text, Hand::Commit));
            }
            8 => {
                by_itself = false;
                // 조합하던 글자가 다른 글자로 바뀐다.
                if !keyboard.session.composing.is_empty() && dice.pick(2) == 0 {
                    log.push("finish the letter".to_owned());
                    call(&mut keyboard, Call::Finish);
                } else {
                    // 그 사이에 커서를 옮겼거나 보냈으면 앞의 글자는 남아 있을 수 있다.
                    if !keyboard.session.composing.is_empty() && !unsettled {
                        typed.last_mut().expect("it is being composed").1 = false;
                    }
                    keyboard.voice = false;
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
                keyboard.move_cursor(at);
            }
            12 => {
                (by_itself, disturbs) = (false, true);
                log.push("send".to_owned());
                keyboard.touch();
                sent += &keyboard.input.clear();
                keyboard.reopen_once();
            }
            13 => {
                (by_itself, disturbs) = (false, true);
                log.push("the app drops the underline".to_owned());
                keyboard.input.loosen();
                keyboard.reopen_once();
                // 알림이 오기 전에는 밑줄이 없어진 것을 알 길이 없다.
                while !keyboard.input.updates.is_empty() {
                    keyboard.select();
                }
                keyboard.wait(LATE + 1);
            }
            // 언어 모델이 답한다.
            15 => {
                let Some((number, text)) = keyboard.question.clone() else { continue };
                let answer = match dice.pick(6) {
                    0 => Answer::Same,
                    1 => Answer::Refused,
                    2 => Answer::Missing,
                    3 | 4 if listed(&text).contains('\n') => {
                        lined = true;
                        Answer::Tidied(listed(&tidied(&text)))
                    }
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
                let time = if mix == Mix::End && !keyboard.closed && dice.pick(3) == 0 { 9000 } else { 2000 };
                log.push(format!("{time} ms pass"));
                keyboard.wait(time);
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
            24 => {
                log.push(format!("the {} board", if keyboard.voice { "letter" } else { "voice" }));
                keyboard.voice = !keyboard.voice;
            }
            // 음성 판에서 부호를 붙인다.
            26 => {
                by_itself = false;
                marks[0] += 1;
                log.push("type ~ on the voice board".to_owned());
                call(&mut keyboard, Call::Finish);
                call(&mut keyboard, Call::Hand("~".to_owned(), Hand::Commit));
            }
            25 => {
                by_itself = false;
                if !keyboard.fix() {
                    continue;
                }
                log.push("the whole text replaced".to_owned());
                let text = keyboard.typing().typed().to_owned();
                said.iter_mut().filter(|one| text.contains(&one.partial())).for_each(|one| one.fixed = true);
            }
            // 한 문장이나, 쉬어 가며 여러 문장을 말하고 마친다.
            20 | 27 => {
                if said.last().is_some_and(|last| !last.done) || keyboard.closed && !keyboard.listening {
                    continue;
                }
                if !keyboard.listening {
                    log.push("the microphone".to_owned());
                    let next = keyboard.next;
                    call(&mut keyboard, Call::Start(next));
                }
                let mut hear = |keyboard: &mut Keyboard, id, state, text: String| {
                    let language = Some("ko".to_owned());
                    let text = if partials || state == SegmentState::Done { text } else { String::new() };
                    call(keyboard, Call::Hear(Box::new(Segment { id, state, text, language, ..Segment::default() })));
                };
                for at in 0..if step == 20 { 1 } else { 2 + dice.pick(3) } {
                    if at > 0 {
                        keyboard.tidy();
                        let time = [100, 600, 1600][dice.pick(3) as usize];
                        log.push(format!("{time} ms pass"));
                        keyboard.wait(time);
                    }
                    let id = keyboard.next;
                    keyboard.next += 1;
                    log.push(format!("segment {id} from start to end"));
                    let mut one = Said::new(id, unsettled);
                    (one.listens, one.shown, one.done, one.closed) = (false, true, true, Some(keyboard.input.now));
                    hear(&mut keyboard, id, SegmentState::Listening, one.partial());
                    hear(&mut keyboard, id, SegmentState::Queued, one.partial());
                    hear(&mut keyboard, id, SegmentState::Done, one.heard());
                    said.push(one);
                }
                if step == 27 {
                    log.push("the microphone is off".to_owned());
                    keyboard.listening = false;
                }
            }
            // 말한 뒤 글자를 조합하는데 기침이 구간이 된다. 앞의 결과가 오고 기침은 글 없이 끝난다.
            Mix::NOISE => {
                if keyboard.closed || !keyboard.listening || said.last().is_some_and(|last| !last.done) {
                    continue;
                }
                by_itself = false;
                let (id, noise) = (keyboard.next, keyboard.next + 1);
                keyboard.next += 2;
                log.push(format!("segment {id} from start to end with a letter and noise {noise}"));
                let segment = |id, state, text: String| {
                    let language = Some("ko".to_owned());
                    let text = if partials || state == SegmentState::Done { text } else { String::new() };
                    Call::Hear(Box::new(Segment { id, state, text, language, ..Segment::default() }))
                };
                let mut one = Said::new(id, unsettled);
                (one.listens, one.shown, one.done, one.closed) = (false, true, true, Some(keyboard.input.now));
                call(&mut keyboard, segment(id, SegmentState::Listening, one.partial()));
                call(&mut keyboard, segment(id, SegmentState::Queued, one.partial()));
                keyboard.voice = false;
                if !keyboard.session.composing.is_empty() {
                    call(&mut keyboard, Call::Finish);
                }
                let text = letter(&mut typed);
                call(&mut keyboard, Call::Hand(text, Hand::Compose));
                call(&mut keyboard, segment(noise, SegmentState::Listening, String::new()));
                call(&mut keyboard, segment(noise, SegmentState::Queued, String::new()));
                call(&mut keyboard, segment(id, SegmentState::Done, one.heard()));
                if dice.pick(2) == 0 {
                    call(&mut keyboard, segment(noise, SegmentState::Empty, String::new()));
                } else {
                    call(&mut keyboard, Call::Unhear(noise));
                }
                said.push(one);
                // 받침을 붙인다. 입력란이 다시 열려 조합이 끊겼으면 앞의 글자는 남는다.
                if !keyboard.session.composing.is_empty() && !unsettled {
                    typed.last_mut().expect("it is being composed").1 = false;
                }
                let text = letter(&mut typed);
                call(&mut keyboard, Call::Hand(text, Hand::Compose));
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
            22 if mix == Mix::Brief && keyboard.input.now < keyboard.input.silent + 2000 => continue,
            22 => {
                let time = [100, 400, if mix == Mix::Brief { 1200 } else { 2000 }][dice.pick(3) as usize];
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
                // 지금 끊기거나, 다음에 범위를 고른 직후나, 고른 것을 확인하고 글을 넣는 순간에 끊긴다.
                let when = dice.pick(3);
                log.push(format!("the app opens the field again, when={when}"));
                unread = true;
                (keyboard.input.cut, keyboard.input.parts, keyboard.input.loses) = (when == 0, when == 1, when == 2);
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
        let speaking = keyboard.listening && !keyboard.session.unheard.is_empty();
        let waiting = keyboard.typing().is_unheard().then_some(true).or(speaking.then_some(false));
        if keyboard.closed || waits.map(|(queued, _)| queued) != waiting {
            waits = waiting.filter(|_| !keyboard.closed).map(|queued| (queued, keyboard.input.now));
        }
        // 고른 것을 확인하고 넣은 글이 버려졌다.
        disturbs |= !keyboard.input.cut && std::mem::take(&mut keyboard.input.dropped);
        unsettled = (unsettled || disturbs) && !keyboard.input.updates.is_empty();
        if disturbs {
            said.iter_mut().for_each(|one| one.disturbed = true);
        }
        let text = keyboard.input.text();
        let all = format!("{sent}{text}");
        let wrong = |why: String| Err(format!("{why}\n{all:?}\nseed {seed} {app:?}\n{}", log.join("\n")));
        if keyboard.input.wiped {
            return wrong("a text we left selected is wiped".to_owned());
        }
        if by_itself
            && !unread
            && !pending
            && keyboard.arranged == arranged
            && app != App::Restless
            && !only_the_soft_part_changed(&known, &composed, &keyboard.input)
        {
            return wrong(format!("a settled text changed by itself: {:?}", known.text()));
        }
        if all.contains("늦음") {
            return wrong("a late answer is there".to_owned());
        }
        // 중간 결과가 보이지 않으면, 말하는 동안 앞의 글을 붙들고 있다.
        let hearing = keyboard.typing().is_hearing() || speaking && !partials;
        if let Some(bundle) = keyboard.typing().bundle().filter(|_| !hearing && !keyboard.closed && !unread) {
            let closed = said.iter().find(|one| one.id == bundle.last).and_then(|one| one.closed);
            // 새 구간의 글을 기다리면 그 구간이 열린 때와, 닫혀서 전사를 시작한 때부터 센다.
            let since = closed.max(waits.map(|(_, since)| since)).max(keyboard.ended);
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
        if !touched && shown.iter().any(|part| all.matches(part.trim()).count() != 1 && !part.is_empty()) {
            return wrong("the text around is changed".to_owned());
        }
        if let Some(why) = keyboard.broken.take() {
            return wrong(why);
        }
        if keyboard.input.broke {
            return wrong("a line break is written alone".to_owned());
        }
        let mut last = 0;
        for one in &said {
            let endings: &[char] = if one.fixed { &['라'] } else { &['나', '다'] };
            let whole: usize =
                endings.iter().map(|ending| all.matches(&format!("{}{ending}", one.partial())).count()).sum();
            let partial = all.matches(&one.partial()).count();
            // 읽지 못하는 동안에는 말한 글을 잃는 것보다 두 번 적는 편이 낫다.
            if partial > 1 && !unread {
                return wrong(format!("segment {} is there {partial} times", one.id));
            }
            // 닫힌 동안에 온 글은 다시 열린 뒤에 들어간다.
            if one.disturbed || keyboard.closed {
                continue;
            }
            // 읽지 못하는 동안에는 보내지 않고 기다리는 글이 있다. 끝날 때 다시 본다.
            let waits = keyboard.session.pen.desk.is_pending();
            if one.done && (whole == 0 && !waits || whole > 1 && !unread) {
                return wrong(format!("segment {} is lost", one.id));
            }
            if let Some(at) = all.find(&one.partial()).filter(|_| !unread) {
                if at < last {
                    return wrong(format!("segment {} is out of order", one.id));
                }
                last = at;
            }
        }
        for (mark, count) in MARKS.into_iter().zip(marks) {
            let there = all.matches(mark).count();
            let twice = !unread && there > count;
            let waits = keyboard.session.pen.desk.is_pending();
            let missing =
                matches!(mix, Mix::Speech | Mix::Silent) && !keyboard.closed && !waits && !dropped && there < count;
            if twice || missing {
                return wrong(format!("{mark} is there {there} times"));
            }
        }
        for &(letter, kept) in &typed {
            let count = all.matches(letter).count();
            // 끊긴 사이에 바뀐 글자는 앞의 것이 남을 수 있다.
            let twice = !unread && count > usize::from(kept || mix == Mix::Cut);
            let waits = keyboard.session.pen.desk.is_pending();
            let missing = matches!(mix, Mix::Speech | Mix::Silent)
                && !keyboard.closed
                && !waits
                && !dropped
                && count < usize::from(kept);
            if twice || missing {
                return wrong(format!("{letter} is there {count} times"));
            }
        }
    }
    (keyboard.input.parts, keyboard.input.loses) = (false, false);
    if keyboard.input.cut {
        keyboard.input.cut = false;
        keyboard.input.loosen();
        keyboard.input.updates.clear();
        keyboard.reopen();
    }
    // 받아쓰던 칸인지 알 수 없어 멈추었으면 견줄 것이 없다.
    if stopped || keyboard.closed && !keyboard.turn() {
        return Ok(());
    }
    {
        keyboard.tidy();
        keyboard.wait(5000);
        let text = format!("{sent}{}", keyboard.input.text());
        for one in &said {
            let count = text.matches(&one.partial()).count();
            let lost = one.done && !one.disturbed && count == 0;
            if matches!(mix, Mix::Brief | Mix::Silent) && count > 1 || lost {
                let id = one.id;
                return Err(format!(
                    "segment {id} is there {count} times at the end\n{text:?}\nseed {seed} {app:?}\n{}",
                    log.join("\n")
                ));
            }
        }
    }
    if matches!(mix, Mix::Speech | Mix::Silent | Mix::Brief) {
        // 다시 여는 앱에서는 확정한 글의 뒤에 넣지 않은 마침표를 잊을 수 있다.
        let stops = |text: &str| match app {
            _ if unread || turned && !around.1.is_empty() => text.replace(['.', ' '], ""),
            _ if turned || app == App::Restless => text.replace('.', ""),
            _ => text.to_owned(),
        };
        let plain = untouched(&calls, app, field, around);
        keyboard.tidy();
        keyboard.wait(5000);
        let wrong =
            |why: &str, text: &str| Err(format!("{why}\n{text:?}\n{plain:?}\nseed {seed} {app:?}\n{}", log.join("\n")));
        let text = keyboard.input.text();
        // 목록으로 바뀐 글은 줄과 부호를 빼고 견준다.
        let bare = |text: &str| if lined { text.replace(['.', ' ', '\n', '-'], "") } else { text.to_owned() };
        if !unread && bare(&stops(&tidied(&text))) != bare(&stops(&tidied(&plain))) {
            return wrong("tidying changed something else", &text);
        }
        if around.1 == AHEAD
            && app != App::Blind
            && !unread
            && !turned
            && !text.contains(" 뒷말")
            && !text.contains("앞말 뒷말")
        {
            let spoken = said.last().is_some_and(|last| last.done) && !keyboard.typing().speaks();
            if spoken && text.contains(&format!("{}뒷말", tidied(&said[said.len() - 1].whole()))) {
                return wrong("the text is not parted from the next word", &text);
            }
        }
        // 되돌린 글에는 앱이 바꾼 낱말도 없다.
        let plain = plain.replace(SWAPPED, "");
        if !unread
            && let Some(back) = keyboard.untidy()
            // 앞의 말이 목록이 됐으면 되돌린 글은 새 줄에서 시작한다.
            && !bare(&stops(plain.strip_suffix(&app.shows(around.1)).unwrap_or(&plain)))
                .trim_end()
                .ends_with(bare(&stops(&app.shows(&back))).trim_end())
        {
            return wrong("untidying gives another text", &back);
        }
    }
    Ok(())
}

const MARKS: [char; 3] = ['~', '?', '!'];

const BEHIND: &str = "앞말 ";
const AHEAD: &str = "뒷말";

/// 문장 부호를 빼지 않는다.
const NO_MARKS: Marks = Marks { stop: false, exclamation: false, ellipsis: false };

/// 여러 줄을 적는 보통의 입력란.
fn editor() -> Editor {
    Editor::from_editor(0x2_0001, 0)
}

const FIELD: Field = Field {
    secret: false,
    password: false,
    phrase: false,
    lines: true,
    web: false,
    style: super::spacing::Style::Prose,
    drops_stop: true,
    marks: NO_MARKS,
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
    let apps = [App::Plain, App::Restless, App::Messenger, App::Blind, App::Paragraphs];
    let blind = !matches!(mix, Mix::App | Mix::End | Mix::Silent | Mix::Brief | Mix::Cut);
    for app in apps.into_iter().filter(|app| blind || *app != App::Blind) {
        let found = failures(400, app, mix);
        assert!(found.is_empty(), "{}", found.join("\n\n"));
    }
}

#[test]
fn speech_and_typing_mix_in_any_order() {
    never_fails(Mix::Speech);
}

/// 횟수를 2만으로 늘리면 평범한 앱에서 한 번 실패한다(seed 1262685472, #283). 말한 글의 가운데로 커서를 옮긴 알림보다 새 말이 먼저 오면
/// `Typing`은 옮기기 전의 글을 그대로 안다. 그때 화면을 돌리고 앱이 밑줄 친 글까지 잃으면 뒤의 글이 한 번 더 들어간다.
#[test]
fn nothing_is_typed_twice_whatever_the_user_does() {
    never_fails(Mix::User);
}

#[test]
fn nothing_is_typed_twice_whatever_the_app_does() {
    never_fails(Mix::App);
}

/// 커서를 옮겼다가 답이 오기 전에 제자리로 돌아오면 글이 그대로이므로 정리해도 된다. 다른 자리에 두면 정리하지 않는다.
#[test]
fn a_returned_cursor_is_not_a_touched_text() {
    assert_eq!(play(2_778_484_972, App::Paragraphs, FIELD, Mix::End), Ok(()));
    for (back, arranged) in [(true, 1), (false, 0)] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, true, ("앞말 ", ""));
        for (id, text) in [(0, "음, 룀나."), (1, "룁나.")] {
            keyboard.next = id + 1;
            let (text, language) = (text.to_owned(), Some("ko".to_owned()));
            keyboard.hear(&Segment { id, state: SegmentState::Done, text, language, ..Segment::default() });
        }
        keyboard.listening = false;
        keyboard.tidy();
        let (number, text) = keyboard.question.clone().expect("the whole text is asked");
        let end = keyboard.input.cursor;
        keyboard.move_cursor(1);
        assert!(keyboard.handled);
        if back {
            keyboard.move_cursor(end);
        }
        assert_eq!(keyboard.handled, !back);
        keyboard.answer(number, Answer::Tidied(listed(&tidied(&text))));
        let shown = keyboard.input.text();
        assert_eq!((keyboard.arranged, keyboard.broken), (arranged, None), "{back} {shown:?}");
    }
}

/// 앞의 말이 목록으로 정리된 뒤에 이어 말하고 되돌린다. 되돌린 글은 목록 다음의 새 줄에서 시작한다.
#[test]
fn undoing_after_a_list_gives_the_text_on_its_new_line() {
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs] {
        assert_eq!(play(3_293_296_131, app, FIELD, Mix::Speech), Ok(()));
    }
}

#[test]
fn an_untouched_text_is_arranged_once_after_the_end() {
    never_fails(Mix::End);
}

#[test]
fn nothing_is_lost_while_the_app_does_not_answer() {
    never_fails(Mix::Silent);
}

#[test]
fn nothing_stays_typed_twice_when_the_app_answers_again() {
    // 앱이 같은 칸을 다시 열면 두 번 적힌 채로 둔다. 그런 순서는 가려내므로 거듭 다시 여는 앱에서는 볼 것이 없다.
    for app in [App::Plain, App::Paragraphs] {
        let found = failures(400, app, Mix::Brief);
        assert!(found.is_empty(), "{}", found.join("\n\n"));
    }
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
    done(keyboard.confirm(&mut ()));
    keyboard.hear(&segment(1, SegmentState::Done, "다라."));
    done(keyboard.confirm(&mut ()));
    keyboard.hear(&segment(2, SegmentState::Queued, ""));
    let text = keyboard.input.text();
    keyboard.input.touch("가나".chars().count());
    keyboard.close(false);
    keyboard.turn();
    assert_eq!(keyboard.input.text(), text);
}

/// 확정한 글과 밑줄 친 글의 사이로 커서를 옮겼는데, 그 알림보다 입력란이 다시 열리는 것이 먼저 온다. 밑줄 친 글은 커서 뒤에 그대로 있다.
#[test]
fn the_text_behind_the_cursor_is_not_typed_again_after_reopening() {
    let segment = |id, state, text: &str| Segment { id, state, text: text.to_owned(), ..Segment::default() };
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for (drops, ahead) in [(false, ""), (true, ""), (false, "뒤의 글"), (true, "뒤의 글")] {
            for next in ["결과", "삭제", "글자"] {
                let mut keyboard = Keyboard::new(app, FIELD, false, ("", ahead));
                keyboard.next = 1;
                keyboard.hear(&segment(0, SegmentState::Done, "내일 만나요."));
                done(keyboard.confirm(&mut ()));
                keyboard.next = 2;
                keyboard.hear(&segment(1, SegmentState::Listening, "저녁에"));
                while !keyboard.input.updates.is_empty() {
                    keyboard.select();
                }
                keyboard.touch();
                keyboard.input.touch("내일 만나요".chars().count());
                if drops {
                    keyboard.input.loosen();
                }
                keyboard.input.updates.clear();
                keyboard.reopen();
                match next {
                    "결과" => keyboard.hear(&segment(1, SegmentState::Done, "저녁에 봐요.")),
                    "삭제" => keyboard.hand("", Hand::Erase),
                    _ => keyboard.hand("가", Hand::Commit),
                }
                // 커서 뒤의 글을 모르면, 늦게 반영하는 앱과 가리느라 0.5초 더 본다.
                keyboard.wait(1000);
                let text = keyboard.input.text();
                let expected = match next {
                    "결과" => "내일 만나요. 저녁에",
                    "삭제" => "내일 만나. 저녁에",
                    _ => "내일 만나요가. 저녁에",
                };
                assert_eq!(text.trim_end_matches(ahead).trim_end(), expected, "{app:?} drops={drops} {ahead:?} {next}");
            }
        }
    }
}

/// 커서 뒤로 간 밑줄 친 글이 한 번에 읽는 것보다 길어도 다시 넣지 않는다.
#[test]
fn a_long_text_behind_the_cursor_is_not_typed_again() {
    let segment = |id, state, text: &str| Segment { id, state, text: text.to_owned(), ..Segment::default() };
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for (times, ahead) in [1, 2, 3, 4, 6].into_iter().flat_map(|times| [(times, ""), (times, "뒤의 글")]) {
            let partial = "저녁에 광화문에서 만나서 😀 밥을 먹고 ".repeat(times);
            let partial = partial.trim_end();
            let mut keyboard = Keyboard::new(app, FIELD, false, ("", ahead));
            keyboard.next = 1;
            keyboard.hear(&segment(0, SegmentState::Done, "내일 만나요."));
            done(keyboard.confirm(&mut ()));
            keyboard.next = 2;
            keyboard.hear(&segment(1, SegmentState::Listening, partial));
            while !keyboard.input.updates.is_empty() {
                keyboard.select();
            }
            keyboard.touch();
            keyboard.input.touch("내일 만나요".chars().count());
            keyboard.input.loosen();
            keyboard.input.updates.clear();
            keyboard.reopen();
            keyboard.hear(&segment(1, SegmentState::Done, &format!("{partial} 집에 가요.")));
            let text = keyboard.input.text();
            assert_eq!(text.matches("저녁에").count(), times, "{app:?} {ahead:?} {text:?}");
        }
    }
}

/// 밑줄 친 글이 정말로 없어졌으면, 커서 뒤에 있던 글이 우연히 같은 글자로 시작해도 말한 글을 다시 넣는다.
#[test]
fn a_lost_text_is_typed_again_even_if_the_text_ahead_starts_like_it() {
    let segment = |id, state, text: &str| Segment { id, state, text: text.to_owned(), ..Segment::default() };
    for app in [App::Plain, App::Messenger, App::Restless] {
        for (ahead, partial, done) in [
            (" 그래서 갔다", "그", "그리고 봐요"),
            (" 뒤의 글", "그", "그리고 봐요"),
            (" 저녁에 봐", "저녁", "저녁은 먹었어요"),
        ] {
            let mut keyboard = Keyboard::new(app, FIELD, false, ("", ahead));
            keyboard.next = 1;
            keyboard.hear(&segment(0, SegmentState::Done, "내일 만나요."));
            let Ok(()) = keyboard.confirm(&mut ());
            keyboard.next = 2;
            keyboard.hear(&segment(1, SegmentState::Listening, partial));
            while !keyboard.input.updates.is_empty() {
                keyboard.select();
            }
            // 옛 연결로 가서 없어졌다.
            let (end, shown) = (keyboard.input.cursor, keyboard.typing().composed().chars().count());
            (keyboard.input.underlined, keyboard.input.loose) = (None, None);
            keyboard.input.cursor = end - shown;
            keyboard.input.text.drain(end - shown..end);
            keyboard.input.updates.clear();
            keyboard.reopen();
            keyboard.hear(&segment(1, SegmentState::Done, &format!("{done}.")));
            // 늦게 반영하는 앱일 수 있어 잠깐 더 본 뒤에 다시 쓴다.
            keyboard.wait(1000);
            let text = keyboard.input.text();
            assert!(text.contains(done) && text.ends_with(ahead.trim_start()), "{app:?} {text:?}");
        }
    }
}

#[test]
fn starting_again_before_the_arranged_text_is_read_does_not_erase_it() {
    let mut keyboard = Keyboard::new(App::Restless, FIELD, true, ("", ""));
    let segment = |id, text: &str| Segment {
        id,
        state: SegmentState::Done,
        text: text.to_owned(),
        language: Some("ko".to_owned()),
        ..Segment::default()
    };
    for (id, text) in [(0, "룀나 룁나."), (1, "룂나 룃나.")] {
        keyboard.next = id + 1;
        keyboard.hear(&segment(id, text));
        done(keyboard.confirm(&mut ()));
        keyboard.tidy();
    }
    keyboard.listening = false;
    keyboard.tidy();
    let (number, text) = keyboard.question.clone().expect("the whole text is asked");
    // 넣자마자 앱이 입력란을 다시 열어 읽지 못한다. 다시 열렸다는 알림보다 마이크를 먼저 누른다.
    let steps =
        keyboard.tidying.answered(said(&mut keyboard.session.typing), number, Answer::Tidied(listed(&text)), 1000);
    for step in steps {
        if let Step::Put { swap, held } = step {
            keyboard.arrange(&swap, held);
        }
    }
    assert!(keyboard.session.unsure.is_some(), "{:?}", keyboard.input.text());
    keyboard.input.reopens = false;
    keyboard.start();
    keyboard.reopen();
    let shown = keyboard.input.text();
    assert!(shown.contains("- "), "{shown:?}");
    keyboard.listening = false;
    keyboard.untidy();
    assert_eq!(keyboard.input.text(), shown);
}

/// 글을 보낸 직후 앱이 답하지 않는 동안 이어서 말하거나 친다. 키보드는 칸이 비워진 것을 읽을 수 없다.
#[test]
fn what_was_sent_does_not_come_back_while_the_app_is_silent() {
    let segment = |id, state, text: &str| Segment {
        id,
        state,
        text: text.to_owned(),
        language: Some("ko".to_owned()),
        ..Segment::default()
    };
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for (silent, sends) in [400, 1000, 2000].into_iter().flat_map(|silent| [(silent, true), (silent, false)]) {
            for next in ["말", "글자"] {
                let mut keyboard = Keyboard::new(app, FIELD, true, ("", ""));
                keyboard.next = 2;
                let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                    keyboard.hear(&segment(id, state, text));
                    keyboard.tidy();
                };
                hear(&mut keyboard, 0, SegmentState::Listening, "하나 저녁에");
                hear(&mut keyboard, 0, SegmentState::Done, "하나 저녁에 봐요.");
                if sends {
                    assert_eq!(keyboard.input.clear(), "하나 저녁에 봐요");
                }
                keyboard.input.silent = keyboard.input.now + silent;
                let said = if next == "말" {
                    hear(&mut keyboard, 1, SegmentState::Listening, "둘");
                    hear(&mut keyboard, 1, SegmentState::Done, "둘이에요.");
                    "둘이에요"
                } else {
                    keyboard.hand("둘", Hand::Commit);
                    "둘"
                };
                keyboard.wait(5000);
                let text = keyboard.input.text();
                let why = format!("{app:?} {silent} {sends} {next}: {text:?}");
                assert!(text.ends_with(said) && text.matches('둘').count() == 1, "{why}");
                assert_eq!(text.matches("저녁").count(), usize::from(!sends), "{why}");
            }
        }
    }
}

/// 앱이 한 번 늦게 답해 키보드가 읽기를 쉬는 동안 이어서 말한다. 앱은 이미 나아졌으므로 앞의 말과 함께 정리할 수 있어야 한다.
#[test]
fn speech_goes_on_together_when_the_app_was_late_only_once() {
    for app in [App::Plain, App::Messenger] {
        for sends in [false, true] {
            let mut keyboard = Keyboard::new(app, FIELD, true, ("", ""));
            keyboard.next = 2;
            let hear = |keyboard: &mut Keyboard, id, text: &str| {
                let language = Some("ko".to_owned());
                let text = text.to_owned();
                keyboard.hear(&Segment { id, state: SegmentState::Done, text, language, ..Segment::default() });
                keyboard.tidy();
            };
            hear(&mut keyboard, 0, "하나 저녁에 봐요.");
            keyboard.input.slow = 400;
            done(keyboard.session.pen.grip(&mut keyboard.input, said(&mut keyboard.session.typing)));
            keyboard.input.slow = 0;
            assert!(keyboard.session.pen.rests(keyboard.input.now));
            if sends {
                keyboard.input.clear();
            }
            hear(&mut keyboard, 1, "둘이에요.");
            let (shown, text) = (keyboard.typing().composed().to_owned(), keyboard.input.text());
            assert_eq!(shown.contains("저녁"), !sends, "{app:?} {sends}: {shown:?}");
            assert_eq!(text, if sends { "둘이에요" } else { "하나 저녁에 봐요. 둘이에요" }, "{app:?}");
        }
    }
}

/// 앱이 멈춘 뒤 처음 말한 글을 넣는다. 답을 기다렸는데 오지 않았으면, 확정하기 전에 같은 것을 또 읽으며 기다리지 않는다.
#[test]
fn a_stuck_app_is_not_waited_for_twice_in_a_row() {
    // 앱이 답하지 않으면 시스템이 읽기를 끝내는 시간(ms).
    const LIMIT: u64 = 2000;
    let field = Field { drops_stop: false, ..FIELD };
    for app in [App::Plain, App::Messenger, App::Paragraphs] {
        let mut keyboard = Keyboard::new(app, field, true, ("", ""));
        keyboard.next = 2;
        let segment = |id, text: &str| {
            let (language, text) = (Some("ko".to_owned()), text.to_owned());
            Segment { id, state: SegmentState::Done, text, language, ..Segment::default() }
        };
        keyboard.hear(&segment(0, "하나 저녁에 봐요."));
        keyboard.tidy();
        (keyboard.input.slow, keyboard.input.silent) = (LIMIT, u64::MAX);
        let since = keyboard.input.now;
        keyboard.hear(&segment(1, "둘이에요."));
        assert_eq!(keyboard.input.now - since, LIMIT, "{app:?}");
        // 읽지 못하면 잠시 더 읽어 보고, 이어지는 뒷부분만 더한다.
        keyboard.wait(5000);
        assert_eq!(keyboard.input.text(), "하나 저녁에 봐요. 둘이에요.", "{app:?}");
    }
}

/// 앞의 글이 한 번에 읽는 길이보다 긴 칸에서, 앱이 화면을 돌리면서 밑줄 친 글만 잃는다. 앞의 글은 그대로이므로 이어서 들어야 한다.
#[test]
fn listening_goes_on_when_a_long_field_loses_the_underlined_letters_on_a_turn() {
    let mut wrong = Vec::new();
    for length in [10, BEFORE - 2, BEFORE - 1, BEFORE, BEFORE + 1, BEFORE * 2] {
        for letters in 1..=3 {
            let around: String = ('가'..).take(length).collect();
            let mut keyboard = Keyboard::new(App::Plain, FIELD, true, (&around, "뒷말"));
            keyboard.start();
            keyboard.next = 1;
            let hear = |keyboard: &mut Keyboard, state, text: &str| {
                let language = Some("ko".to_owned());
                keyboard.hear(&Segment { id: 0, state, text: text.to_owned(), language, ..Segment::default() });
            };
            // 조합하는 글자가 있을 때 말하기 시작하면, 읽은 글에서 그 글자를 뺀 것만 앞의 글로 안다.
            keyboard.hand(&"퓀".repeat(letters), Hand::Compose);
            hear(&mut keyboard, SegmentState::Queued, "");
            keyboard.close(true);
            let goes_on = keyboard.turn();
            hear(&mut keyboard, SegmentState::Done, "둘이에요.");
            keyboard.wait(5000);
            let text = keyboard.input.text();
            if !goes_on || !text.starts_with(&around) || !text.contains("둘이에요") {
                wrong.push(format!("{length} {letters} {goes_on}: {text:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.join("\n"));
}

/// 말하고 다듬거나 다른 언어로 다시 받아쓴 뒤 화면을 돌려도, 되돌리기를 누르면 그 전의 글이 된다. 말한 글을 지우지 않는다.
#[test]
fn what_was_changed_can_be_undone_after_a_turn() {
    const SAID: &str = "룀나 룁나 룂나";
    for before in ["", "앞말 "] {
        for (restarts, forgets, turns) in
            [(false, false, 1), (false, true, 1), (true, false, 1), (true, true, 1), (false, false, 2)]
        {
            for rehears in [true, false] {
                let mut keyboard = Keyboard::new(App::Plain, FIELD, !rehears, (before, ""));
                keyboard.restarts = restarts;
                keyboard.next = 1;
                let language = Some("ko".to_owned());
                let text = format!("{SAID}.");
                keyboard.hear(&Segment { id: 0, state: SegmentState::Done, text, language, ..Segment::default() });
                keyboard.listening = false;
                let mut undo = None;
                if rehears {
                    let typed = keyboard.typing().typed().to_owned();
                    let swap = Swap {
                        place: Place::Behind,
                        to: typed.replace("룀나", "룀다"),
                        from: typed,
                        end: None,
                        before: None,
                    };
                    let (way, swap) = Undo::of(swap, &keyboard.input.text()).expect("the text is there");
                    let Swapped { end, text, .. } = keyboard.swap(&swap).expect("the field takes it");
                    keyboard.typing().rewrite(&text, None);
                    undo = Some(way.lands(text, end));
                } else {
                    keyboard.tidy();
                    let (number, asked) = keyboard.question.clone().expect("the text is asked");
                    keyboard.answer(number, Answer::Tidied(asked.replace("룀나", "룀다")));
                    keyboard.wait(5000);
                }
                let why = format!("{before:?} {restarts} {forgets} {turns} {rehears}");
                assert_eq!(keyboard.input.text(), format!("{before}룀다 룁나 룂나"), "{why}");
                for _ in 0..turns {
                    keyboard.close(forgets);
                    assert!(keyboard.turn(), "{why}");
                }
                match undo {
                    Some(undo) => {
                        assert!(keyboard.session.can_undo(&undo), "{why}");
                        keyboard.swap(&undo.swap()).expect("the field takes it back");
                    }
                    None => drop(keyboard.untidy().expect("it can be undone")),
                }
                assert_eq!(keyboard.input.text(), format!("{before}{SAID}"), "{why}");
            }
        }
    }
}

/// 다시 받아쓴 글을 되돌릴 수 없게 됐으면 같은 버튼으로 말한 글을 지우지도 못한다.
#[test]
fn a_button_that_undid_does_not_erase_instead() {
    let swap = |from: &str, to: &str| Swap {
        place: Place::Behind,
        from: from.to_owned(),
        to: to.to_owned(),
        end: None,
        before: None,
    };
    let mut keyboard = Keyboard::new(App::Plain, FIELD, false, ("", ""));
    let (undo, _) = Undo::of(swap("하나", "一つ"), "하나").unwrap();
    // 말한 글이 없으면 지울 것도 없다.
    assert!(!keyboard.session.can_undo(&undo));
    keyboard.session.give_up_undo();
    assert!(!keyboard.session.stale);
    keyboard.typing().rewrite("一つ", None);
    assert!(keyboard.session.can_undo(&undo));
    keyboard.typing().rewrite("둘", None);
    assert!(!keyboard.session.can_undo(&undo));
    keyboard.session.give_up_undo();
    assert!(keyboard.session.stale);
}

/// 다시 받아쓴 글을 앱이 스스로 바꿨으면 되돌리지도 지우지도 못한다. 이어 말해서 글이 늘었으면 말한 글을 전처럼 지울 수 있다.
#[test]
fn only_what_the_app_changed_turns_the_button_off() {
    for app_changes in [true, false] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, false, ("", ""));
        keyboard.next = 1;
        let hear = |keyboard: &mut Keyboard, id, text: &str| {
            let (text, language) = (text.to_owned(), Some("ko".to_owned()));
            keyboard.hear(&Segment { id, state: SegmentState::Done, text, language, ..Segment::default() });
        };
        hear(&mut keyboard, 0, "하나 봐요.");
        let typed = keyboard.typing().typed().to_owned();
        let swap = Swap { place: Place::Behind, from: typed, to: "一つ 봐요".to_owned(), end: None, before: None };
        let (undo, swap) = Undo::of(swap, &keyboard.input.text()).unwrap();
        let Swapped { end, text, .. } = keyboard.swap(&swap).unwrap();
        keyboard.typing().rewrite(&text, None);
        let undo = undo.lands(text, end);
        assert!(undo.fits(&keyboard.input.text()) && keyboard.session.can_undo(&undo));
        if app_changes {
            assert!(!undo.fits("1つ 봐요") && keyboard.session.can_undo(&undo));
        } else {
            keyboard.next = 2;
            hear(&mut keyboard, 1, "둘이에요.");
            assert!(!undo.fits(&keyboard.input.text()) && !keyboard.session.can_undo(&undo));
        }
        // 앱의 `lose_reheard`와 같다.
        if keyboard.session.can_undo(&undo) {
            keyboard.session.give_up_undo();
        }
        assert_eq!(keyboard.session.stale, app_changes);
    }
}

/// 글을 보낸 직후 앱이 답하지 않는 사이에 화면을 돌린다. 새 칸은 비어 있다.
#[test]
fn what_was_sent_does_not_come_back_after_a_turn() {
    TOLD.set(true);
    for (silent, sends) in [400, 1000].into_iter().flat_map(|silent| [(silent, true), (silent, false)]) {
        for (restarts, forgets) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, true, ("", ""));
            keyboard.restarts = restarts;
            keyboard.next = 1;
            keyboard.hear(&Segment {
                id: 0,
                state: SegmentState::Done,
                text: "하나 저녁에 봐요.".to_owned(),
                language: Some("ko".to_owned()),
                ..Segment::default()
            });
            keyboard.tidy();
            keyboard.input.silent = keyboard.input.now + silent;
            if sends {
                keyboard.input.clear();
            }
            keyboard.close(forgets);
            let why = format!("{silent} restarts={restarts} forgets={forgets}");
            assert!(keyboard.turn(), "{why}");
            keyboard.wait(5000);
            let left = if sends { "" } else { "하나 저녁에 봐요" };
            assert_eq!(keyboard.input.text(), left, "{why}");
            // 듣기는 이어지고, 다음 말은 새 칸에 들어간다.
            keyboard.next = 2;
            keyboard.hear(&Segment {
                id: 1,
                state: SegmentState::Done,
                text: "둘이에요.".to_owned(),
                ..Segment::default()
            });
            assert_eq!(keyboard.input.text(), if sends { "둘이에요" } else { "하나 저녁에 봐요. 둘이에요" }, "{why}");
        }
    }
    TOLD.set(false);
}

/// 넣은 목록 뒤에 이어 말하면 새 줄에서 시작한다. 그 줄바꿈을 둘로 읽어 주는 칸에서도 말한 글이 모두 들어가고, 손으로 친 글은 그 뒤에 온다.
#[test]
fn speech_goes_on_after_a_list_in_paragraphs() {
    const LIST: &str = "할 일\n- 보고서\n- 장 보기";
    for app in [App::Plain, App::Paragraphs] {
        for late in [false, true] {
            let mut keyboard = Keyboard::new(app, FIELD, true, (LIST, ""));
            let list = keyboard.input.text();
            keyboard.listing.put(&Site::default(), &list);
            keyboard.start();
            keyboard.next = 1;
            let says = [
                (SegmentState::Listening, "자료"),
                (SegmentState::Listening, "자료도 가"),
                (SegmentState::Listening, "자료도 가져와"),
                (SegmentState::Listening, "자료도 가져온"),
                (SegmentState::Done, "자료도 가져와야 해."),
            ];
            for (state, text) in says {
                let language = Some("ko".to_owned());
                keyboard.hear(&Segment { state, text: text.to_owned(), language, ..Segment::default() });
                // 커서 알림은 다음 말보다 먼저 오기도 하고 늦게 오기도 한다.
                if !late {
                    keyboard.wait(300);
                }
            }
            keyboard.listening = false;
            keyboard.wait(5000);
            let text = keyboard.input.text();
            assert!(text.starts_with(&list), "{app:?} {late}: {text:?}");
            // 앞의 중간 결과가 뒤에 남지 않는다.
            let said = text[list.len()..].trim_matches(['\n', '.']);
            assert_eq!(said, "자료도 가져와야 해", "{app:?} {late}: {text:?}");
            keyboard.hand("요", Hand::Commit);
            let text = keyboard.input.text();
            assert!(text.trim_end_matches(['.', '\n']).ends_with("해요"), "{app:?} {late}: {text:?}");
        }
    }
}

/// 저절로 정리된 목록 뒤에 이어 말한다. 사이에 있는 일은 `between`이다.
fn goes_on(app: App, web: bool, partials: bool, between: &str) -> String {
    let field = Field { web, ..FIELD };
    let mut keyboard = Keyboard::new(app, field, true, ("", ""));
    keyboard.partials = partials;
    let say = |keyboard: &mut Keyboard, id, text: &str| {
        keyboard.next = id + 1;
        for (state, text) in [
            (SegmentState::Listening, ""),
            (SegmentState::Listening, if partials { &text[..3] } else { "" }),
            (SegmentState::Queued, if partials { &text[..3] } else { "" }),
            (SegmentState::Done, text),
        ] {
            let language = Some("ko".to_owned());
            keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
            keyboard.tidy();
            keyboard.wait(300);
        }
    };
    say(&mut keyboard, 0, "룀나 룁나 룂나.");
    keyboard.listening = false;
    keyboard.tidy();
    keyboard.wait(3000);
    if between == "asked" {
        keyboard.start();
    }
    if let Some((number, text)) = keyboard.question.clone() {
        keyboard.answer(number, Answer::Tidied(listed(&text)));
        keyboard.wait(300);
    }
    match between {
        "undo" => drop(keyboard.untidy()),
        "turn" => {
            keyboard.close(false);
            keyboard.turn();
        }
        "reopen" => keyboard.reopen(),
        "stale" => {
            keyboard.input.touch(0);
            keyboard.wait(300);
            let end = keyboard.input.text.len();
            keyboard.input.touch(end);
            keyboard.wait(300);
        }
        "silent start" => keyboard.input.silent = keyboard.input.now + 200,
        _ => {}
    }
    if between != "asked" {
        keyboard.start();
    }
    say(&mut keyboard, 1, "자료도 가져와.");
    keyboard.listening = false;
    keyboard.wait(5000);
    keyboard.input.text()
}

/// 저절로 정리된 목록 뒤에 이어 말한 글은 사이에 무슨 일이 있어도 모두 들어가고, 새 줄에서 시작한다.
#[test]
fn speech_goes_on_after_an_arranged_list() {
    for app in [App::Plain, App::Paragraphs, App::Restless] {
        for (web, partials) in [(false, true), (false, false), (true, true), (true, false)] {
            for between in ["", "turn", "reopen", "stale"] {
                let text = goes_on(app, web, partials, between);
                let whole = app.shows("- 룀나\n- 룁나\n- 룂나\n자료도 가져와");
                assert_eq!(text, whole, "{app:?} web={web} partials={partials} {between:?}");
            }
            // 되돌렸거나, 답이 오기 전에 다시 말했으면 목록이 아니다.
            for between in ["undo", "asked"] {
                let text = goes_on(app, web, partials, between);
                assert_eq!(text, "룀나 룁나 룂나. 자료도 가져와", "{app:?} web={web} partials={partials} {between:?}");
            }
        }
    }
    // 말하기 시작할 때 앱이 답하지 않으면 목록의 뒤인지 알 수 없어 띄어 쓴다. 말한 글은 잃지 않는다.
    let text = goes_on(App::Paragraphs, true, true, "silent start");
    assert_eq!(text, App::Paragraphs.shows("- 룀나\n- 룁나\n- 룂나 자료도 가져와"));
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
    const LIST: &str = "할 일\n- 보고서\n- 장 보기";
    for (waits, speaks) in [(0, true), (0, false), (3000, true), (3000, false)] {
        let mut keyboard = Keyboard::new(App::Paragraphs, FIELD, true, (LIST, ""));
        let list = keyboard.input.text();
        keyboard.listing.put(&Site::default(), &list);
        keyboard.start();
        let segment = |id, text: &str| {
            let language = Some("ko".to_owned());
            Segment { id, state: SegmentState::Done, text: text.to_owned(), language, ..Segment::default() }
        };
        keyboard.next = 1;
        keyboard.hear(&segment(0, "자료도 가져와 주세요."));
        keyboard.listening = false;
        keyboard.input.silent = keyboard.input.now + 9000;
        keyboard.wait(8999);
        assert!(!keyboard.typing().speaks(), "the text is settled while the app is silent");
        keyboard.input.now += 1;
        keyboard.wait(waits);
        if waits > 0 {
            assert_eq!(keyboard.input.cursor, keyboard.input.text.len(), "{:?}", keyboard.input.text());
        }
        if speaks {
            keyboard.start();
            keyboard.next = 2;
            keyboard.hear(&segment(1, "우산도."));
        } else {
            keyboard.hand("요", Hand::Commit);
        }
        let text = keyboard.input.text();
        assert!(text.contains("주세요"), "{waits} {speaks}: {text:?}");
    }
}

/// 답이 늦어 읽지 않고 쉬는 동안 앞의 구간을 확정하면서 다음 구간의 중간 결과를 함께 넣어도, 그 글은 확정한 글의 뒤에 들어간다.
#[test]
fn a_partial_put_with_the_settled_text_comes_after_it() {
    const LIST: &str = "할 일\n- 보고서\n- 장 보기";
    for slow in [0, 400] {
        let mut keyboard = Keyboard::new(App::Paragraphs, FIELD, false, (LIST, ""));
        let list = keyboard.input.text();
        keyboard.listing.put(&Site::default(), &list);
        keyboard.start();
        keyboard.next = 2;
        let segment = |id, state, text: &str| Segment { id, state, text: text.to_owned(), ..Segment::default() };
        keyboard.hear(&segment(0, SegmentState::Queued, "자료도 가져와 주세요"));
        keyboard.hear(&segment(1, SegmentState::Listening, "우산도"));
        keyboard.input.slow = slow;
        keyboard.hear(&segment(0, SegmentState::Done, "자료도 가져와 주세요."));
        keyboard.input.slow = 0;
        keyboard.hear(&segment(1, SegmentState::Done, "우산도 챙겨."));
        let text = keyboard.input.text();
        assert!(text.contains("주세요. 우산도 챙겨"), "{slow}: {text:?}");
    }
}

/// 목록 뒤에서 들린 것이 말이 아니었으면, 밑줄 밖에 둔 줄바꿈까지 지우고 다음 말을 다시 새 줄에서 시작한다.
#[test]
fn what_was_not_speech_leaves_no_line_after_a_list() {
    const LIST: &str = "할 일\n- 보고서\n- 장 보기";
    for app in [App::Plain, App::Paragraphs] {
        for gone in [false, true] {
            let mut keyboard = Keyboard::new(app, FIELD, true, (LIST, ""));
            let list = keyboard.input.text();
            keyboard.listing.put(&Site::default(), &list);
            keyboard.start();
            keyboard.next = 1;
            let segment = |id, state, text: &str| {
                let language = Some("ko".to_owned());
                Segment { id, state, text: text.to_owned(), language, ..Segment::default() }
            };
            for text in ["자", "자료", "자료도"] {
                keyboard.hear(&segment(0, SegmentState::Listening, text));
                keyboard.wait(300);
            }
            if gone {
                keyboard.unhear(0);
            } else {
                keyboard.hear(&segment(0, SegmentState::Empty, ""));
            }
            keyboard.wait(300);
            assert_eq!(keyboard.input.text(), list, "{app:?} {gone}");
            keyboard.next = 2;
            keyboard.hear(&segment(1, SegmentState::Done, "우산도 챙겨."));
            keyboard.wait(3000);
            let whole = app.shows(&format!("{LIST}\n우산도 챙겨"));
            assert_eq!(keyboard.input.text().trim_end_matches('.'), whole, "{app:?} {gone}");
        }
    }
}

/// 저절로 정리된 목록 뒤에 길게 이어 말하면 그 글만 따로 정리하고, 되돌려도 앞의 목록은 그대로다.
#[test]
fn a_long_text_after_a_list_is_arranged_by_itself() {
    const FIRST: &str = "할 일\n- 보고서\n- 장 보기";
    // 마이크를 끈 뒤에 글이 오기도 하고, 듣는 동안 먼저 확정되기도 한다.
    for (app, settled) in [App::Plain, App::Paragraphs].into_iter().flat_map(|app| [(app, false), (app, true)]) {
        let mut keyboard = Keyboard::new(app, FIELD, true, (FIRST, ""));
        let first = keyboard.input.text();
        keyboard.listing.put(&Site::default(), &first);
        let say = |keyboard: &mut Keyboard, id, text: &str| {
            keyboard.start();
            keyboard.next = id + 1;
            for (state, text) in
                [(SegmentState::Listening, "내"), (SegmentState::Queued, "내"), (SegmentState::Done, text)]
            {
                let language = Some("ko".to_owned());
                keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
                keyboard.tidy();
                keyboard.wait(300);
            }
            if settled {
                keyboard.wait(3000);
                assert!(!keyboard.typing().speaks(), "{app:?}");
            }
            keyboard.listening = false;
            keyboard.tidy();
            keyboard.wait(1000);
        };
        // 짧은 말은 목록에 이어 적는다.
        say(&mut keyboard, 0, "내 우산도.");
        assert!(keyboard.question.is_none(), "{app:?} {settled}");
        let short = app.shows(&format!("{FIRST}\n내 우산도"));
        assert_eq!(keyboard.input.text(), short, "{app:?} {settled}");

        let mut keyboard = Keyboard::new(app, FIELD, true, (FIRST, ""));
        keyboard.listing.put(&Site::default(), &first);
        say(&mut keyboard, 0, "내일은 빨래 청소 설거지.");
        let (number, text) = keyboard.question.clone().unwrap_or_else(|| panic!("{app:?} {settled}: it is asked"));
        assert_eq!(text, "내일은 빨래 청소 설거지.");
        keyboard.answer(number, Answer::Tidied("내일:\n- 빨래\n- 청소\n- 설거지".to_owned()));
        keyboard.wait(300);
        let second = app.shows(&format!("{FIRST}\n내일:\n- 빨래\n- 청소\n- 설거지"));
        assert_eq!(keyboard.input.text(), second, "{app:?} {settled}");
        assert!(keyboard.untidy().is_some(), "{app:?} {settled}");
        let back = keyboard.input.text();
        assert_eq!(
            back.trim_end_matches('.'),
            app.shows(&format!("{FIRST}\n내일은 빨래 청소 설거지")),
            "{app:?} {settled}"
        );
    }
}

/// 정리한 목록 전체를 바꾸고 되돌린다. 글이 바뀌자마자 입력란을 다시 여는 앱에서도 모든 줄이 함께 바뀐다.
#[test]
fn every_line_of_an_arranged_list_is_changed_together() {
    for app in [App::Plain, App::Restless] {
        let mut keyboard = Keyboard::new(app, FIELD, true, ("앞말 ", ""));
        let language = Some("ko".to_owned());
        for (id, text) in [(0, "룀나 룁나."), (1, "룂나 룃나.")] {
            keyboard.next = id + 1;
            let state = SegmentState::Done;
            keyboard.hear(&Segment {
                id,
                state,
                text: text.to_owned(),
                language: language.clone(),
                ..Segment::default()
            });
            done(keyboard.confirm(&mut ()));
            keyboard.tidy();
        }
        keyboard.listening = false;
        keyboard.tidy();
        let (number, text) = keyboard.question.clone().expect("the whole text is asked");
        keyboard.answer(number, Answer::Tidied(listed(&text)));
        keyboard.wait(1000);
        let list = keyboard.input.text();
        assert!(list.contains("- 룀나\n- 룁나\n- 룂나\n- 룃나"), "{app:?} {list:?}");
        assert!(keyboard.fix(), "{app:?} {list:?}");
        keyboard.wait(1000);
        assert_eq!(keyboard.input.text(), list.replace('나', "라"), "{app:?}");
    }
}

impl Keyboard {
    /// 말하는 도중에 키보드만 닫힌다. 입력란은 그대로 있다.
    fn part(&mut self) {
        self.give_in();
        self.finish_hand();
        done(self.look_around(&mut ()));
        (self.question, self.listening) = (None, false);
        done(self.session.pen.part(&mut self.input, said(&mut self.session.typing)));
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
                done(self.session.pen.unhear_late(&mut self.input, said(&mut self.session.typing), segment.id))
            }
            _ => done(self.session.pen.hear_late(&mut self.input, said(&mut self.session.typing), segment)),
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
                    keyboard.session.pen.told(told.composed.map_or(-1, |end| end as i32));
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

const NAME: &str = "우리 집 주소";
const ADDRESS: &str = "서울시 가나구 다라로 1.\n - 101동  202호\n\n문 앞에 두세요.";

/// 등록한 글을 부르는 순서.
struct Calls {
    keyboard: Keyboard,
}

impl Calls {
    fn new(app: App, field: Field, tidies: bool, around: (&str, &str), text: &'static str) -> Self {
        let mut keyboard = Keyboard::new(app, field, tidies, around);
        keyboard.snippet = Some((NAME, text));
        keyboard.next = 100;
        Self { keyboard }
    }

    /// 일을 하나 하고 다듬기를 이어 간다.
    fn hear(&mut self, id: i32, state: SegmentState, text: &str) {
        let language = Some("ko".to_owned());
        self.keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
        self.keyboard.tidy();
    }

    /// 중간 결과를 보인 뒤 최종 결과를 넣는다.
    fn say(&mut self, id: i32, text: &str) {
        let name = text.trim_end_matches('.');
        self.hear(id, SegmentState::Listening, name);
        self.hear(id, SegmentState::Queued, name);
        self.hear(id, SegmentState::Done, text);
        self.keyboard.wait(100);
    }

    /// 말을 마치고, 언어 모델이 맡은 글마다 "나"를 "다"로 바꾼다.
    fn end(&mut self) {
        self.keyboard.listening = false;
        self.keyboard.tidy();
        for _ in 0..4 {
            if let Some((number, asked)) = self.keyboard.question.clone() {
                assert!(!asked.contains("서울") && !asked.contains("문 앞"), "the snippet is asked: {asked:?}");
                self.keyboard.answer(number, Answer::Tidied(asked.replace('나', "다")));
            }
            self.keyboard.wait(3000);
        }
        assert_eq!(self.keyboard.broken, None);
        assert_eq!(self.keyboard.input.underlined, None);
    }

    fn text(&self) -> String {
        self.keyboard.input.text()
    }
}

/// 다시 열린 칸에서 말하면 중간 결과를 확정할 때 그 글이 남지 않는다. 말하는 도중에 또 열려도 같다.
#[test]
fn speech_in_a_reopened_field_is_written_once() {
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs] {
        for (before, wanted) in [("", "비가 온다"), ("앞말.", "앞말. 비가 온다")] {
            for (first, again) in [(true, false), (false, true), (true, true)] {
                let mut calls = Calls::new(app, FIELD, false, (before, ""), ADDRESS);
                if first {
                    calls.keyboard.reopen();
                }
                calls.hear(0, SegmentState::Listening, "비가");
                if again {
                    calls.keyboard.reopen();
                }
                calls.hear(0, SegmentState::Queued, "비가 온다");
                calls.hear(0, SegmentState::Done, "비가 온다.");
                calls.end();
                assert_eq!(calls.text(), wanted, "{app:?} first={first} again={again}");
            }
        }
    }
}

#[test]
fn a_called_text_goes_in_as_it_is_and_comes_back_as_spoken() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for tidies in [false, true] {
            for (before, after) in [("", ""), ("앞말.", ""), ("앞말", "\n뒷말"), ("앞말 ", "뒷말")] {
                for text in [ADDRESS, "가나은행 123-45", "- 우유\n- 빵"] {
                    let mut calls = Calls::new(app, FIELD, tidies, (before, after), text);
                    calls.say(0, "우리 집 주소.");
                    let why = format!("{app:?} {tidies} {before:?} {after:?}");
                    let gap = if before.is_empty() || before.ends_with(' ') { "" } else { " " };
                    let trail = if after.starts_with('뒷') { " " } else { "" };
                    let field = |put: &str| app.shows(&format!("{before}{gap}{put}{trail}{after}"));
                    calls.keyboard.wait(500);
                    assert_eq!(calls.text(), field(text), "{why}");
                    calls.end();
                    assert_eq!(calls.text(), field(text), "{why} after the end");
                    assert!(calls.keyboard.untidy().is_some(), "{why}");
                    calls.keyboard.settle_down();
                    // 등록하지 않았을 때와 같은 글이다.
                    let mut plain = Calls::new(app, FIELD, false, (before, after), text);
                    plain.keyboard.snippet = None;
                    plain.say(0, "우리 집 주소.");
                    assert_eq!(calls.text(), plain.text(), "{why} undone");
                }
            }
        }
    }
}

/// 부르는 말의 뒤에 글자를 쳤는데 앱이 답하지 않는다. 등록한 글은 넣지 못해도 친 글자는 입력란에 있어야 한다.
#[test]
fn a_letter_typed_after_a_call_is_not_kept_out_of_a_silent_app() {
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for (silent, tidies) in [400, 1000, 3000].into_iter().flat_map(|silent| [(silent, true), (silent, false)]) {
            for next in ["보냄", "돌림", "기다림"] {
                let mut calls = Calls::new(app, FIELD, tidies, ("앞말.", ""), "가나은행 123-45");
                calls.hear(0, SegmentState::Listening, NAME);
                calls.keyboard.hand("퓀", Hand::Commit);
                calls.keyboard.input.silent = calls.keyboard.input.now + silent;
                calls.hear(0, SegmentState::Done, "우리 집 주소.");
                let shown = match next {
                    "보냄" => calls.keyboard.input.clear(),
                    "돌림" => {
                        calls.keyboard.close(false);
                        calls.keyboard.turn();
                        calls.text()
                    }
                    _ => {
                        calls.keyboard.wait(5000);
                        calls.text()
                    }
                };
                let why = format!("{app:?} {silent} {tidies} {next}: {shown:?}");
                assert_eq!(shown.matches('퓀').count(), 1, "{why}");
                assert!(shown.starts_with("앞말. 우리 집 주소") || shown.starts_with("앞말. 가나은행 123-45"), "{why}");
                calls.keyboard.wait(5000);
                let left = calls.text().matches('퓀').count();
                assert_eq!(left, usize::from(next != "보냄"), "{why} then {:?}", calls.text());
            }
        }
    }
}

/// 부르는 말의 뒤에 글자를 치고 앱이 늦게 답한다. 앱마다, 늦는 때와 그다음에 하는 일마다 친 글자가 한 번씩만 있어야 한다.
#[test]
fn a_letter_typed_after_a_call_is_typed_once() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for silent in [0, 50, 100, 250, 400, 1000, 3000] {
            for (tidies, first) in [(true, true), (true, false), (false, true), (false, false)] {
                for (hand, next) in [Hand::Commit, Hand::Compose]
                    .into_iter()
                    .flat_map(|hand| ["기다림", "말", "글자", "돌림"].map(|next| (hand, next)))
                {
                    let mut calls = Calls::new(app, FIELD, tidies, ("앞말.", ""), "가나은행 123-45");
                    calls.hear(0, SegmentState::Listening, NAME);
                    let late = calls.keyboard.input.now + silent;
                    if first {
                        calls.keyboard.input.silent = late;
                    }
                    calls.keyboard.hand("퓀", hand);
                    calls.keyboard.input.silent = late;
                    calls.hear(0, SegmentState::Done, "우리 집 주소.");
                    match next {
                        "말" => calls.say(1, "둘이에요."),
                        "글자" => calls.keyboard.hand("퓁", Hand::Commit),
                        "돌림" => {
                            calls.keyboard.close(false);
                            calls.keyboard.turn();
                        }
                        _ => {}
                    }
                    calls.keyboard.tidy();
                    for _ in 0..12 {
                        calls.keyboard.wait(500);
                        calls.keyboard.tidy();
                    }
                    let text = calls.text();
                    // 조합하던 글자는 다음 글자로 바뀐다. 입력란을 다시 열면 조합이 끝나 그대로 남는다.
                    let replaced = hand == Hand::Compose && next == "글자";
                    let times = text.matches('퓀').count();
                    if times > 1 || times == 0 && !replaced {
                        wrong.push(format!("{app:?} {silent} {tidies} {first} {hand:?} {next}: {text:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn speech_around_a_called_text_is_tidied_without_it() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for text in [ADDRESS, "- 우유\n- 빵", "1. 우유\n2. 빵"] {
            for shown in [false, true] {
                let mut calls = Calls::new(app, FIELD, true, ("", ""), text);
                calls.say(0, "음 이리로 보나 주세요.");
                if shown {
                    // 부르는 말을 전사하는 사이에 다음 말의 중간 결과가 보인다.
                    calls.hear(1, SegmentState::Queued, NAME);
                    calls.hear(2, SegmentState::Listening, "내일 저녁에");
                    calls.hear(1, SegmentState::Done, NAME);
                } else {
                    calls.say(1, NAME);
                }
                calls.say(2, "내일 저녁에 만나 보나요 우리.");
                calls.end();
                let put = app.shows(text);
                let whole = calls.text();
                let (first, last) = whole.split_once(&put).unwrap_or_else(|| panic!("{app:?} {shown} {whole:?}"));
                assert!(first.starts_with("음 이리로 보") && first.ends_with(' '), "{app:?} {shown} {whole:?}");
                // 목록이어도 뒤의 말은 항목이 아니고, 뒤의 말만 정리한다.
                assert!(last.starts_with(" 내일 저녁에 만다"), "{app:?} {shown} {whole:?}");
                assert!(!whole.contains(NAME), "{whole:?}");
            }
        }
    }
}

#[test]
fn a_called_text_is_not_an_item_of_the_list_before_it() {
    let lists = [App::Plain, App::Paragraphs].into_iter().flat_map(|app| [(app, PUT_LIST), (app, PUT_NUMBERS)]);
    for (app, list) in lists {
        let mut calls = Calls::new(app, FIELD, true, (list, ""), "가나은행 123-45");
        calls.say(0, NAME);
        calls.end();
        assert_eq!(calls.text(), app.shows(&format!("{list}\n가나은행 123-45")), "{app:?}");
    }
}

#[test]
fn a_called_text_that_does_not_fit_leaves_what_was_said() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        let mut calls = Calls::new(app, FIELD, true, ("앞말.", ""), ADDRESS);
        calls.keyboard.input.limit = 20;
        calls.say(0, NAME);
        calls.end();
        assert_eq!(calls.text(), format!("앞말. {NAME}"), "{app:?}");
    }
    // 앱이 글의 일부만 알려 주어 넣은 글의 처음이 보이지 않아도 같다. 줄바꿈을 더 세는 편집기에서는 글자 수를 제한하는 일이 없다.
    for app in [App::Plain, App::Restless] {
        for (limit, window) in (30..45).flat_map(|limit| [12, 20, 24].map(|window| (limit, window))) {
            let mut calls = Calls::new(app, FIELD, true, ("앞말.", ""), ADDRESS);
            (calls.keyboard.input.limit, calls.keyboard.input.window) = (limit, window);
            calls.say(0, NAME);
            calls.end();
            let text = calls.text();
            let whole = format!("앞말. {ADDRESS}");
            let wanted = if whole.chars().count() > limit { format!("앞말. {NAME}") } else { whole };
            assert_eq!(text.trim_end_matches('.'), wanted.trim_end_matches('.'), "{app:?} {limit} {window}");
        }
    }
    // 줄바꿈을 받지 않는 칸에는 한 줄로 넣는다.
    let line = "서울시 가나구 다라로 1. - 101동  202호 문 앞에 두세요.";
    for (lines, rejects) in [(false, false), (true, true)] {
        let mut calls = Calls::new(App::Plain, Field { lines, ..FIELD }, true, ("", ""), ADDRESS);
        calls.keyboard.input.rejects = rejects;
        calls.say(0, NAME);
        calls.end();
        assert_eq!(calls.text(), line, "{lines} {rejects}");
    }
    // 비밀번호 칸과 읽을 수 없는 칸에서는 말한 글이 남는다.
    let secret = Field { password: true, secret: true, phrase: true, ..FIELD };
    for (app, field) in [(App::Plain, secret), (App::Blind, FIELD)] {
        let mut calls = Calls::new(app, field, false, ("", ""), ADDRESS);
        calls.say(0, NAME);
        calls.keyboard.wait(5000);
        assert_eq!(calls.text(), NAME, "{app:?}");
    }
}

#[test]
fn typing_after_a_called_text_does_not_change_it() {
    for app in [App::Plain, App::Paragraphs] {
        for (typed, wanted) in [("!", format!("{ADDRESS}!")), ("가", format!("{ADDRESS}가"))] {
            let mut calls = Calls::new(app, FIELD, true, ("", ""), ADDRESS);
            calls.say(0, NAME);
            calls.keyboard.hand(typed, Hand::Commit);
            calls.keyboard.wait(500);
            calls.say(1, "내일 만나요.");
            calls.end();
            assert!(calls.text().starts_with(&app.shows(&wanted)), "{app:?} {:?}", calls.text());
        }
    }
}

/// 보통의 말과 부르는 말을 겹쳐 말하고, 커서 알림과 언어 모델의 답을 아무 때나 받는다.
///
/// `trouble`은 섞을 일이다. 6이면 앱이 한동안 답하지 않고, 7이면 화면을 돌린다. 0이면 섞지 않는다.
fn play_calls(seed: u32, app: App, trouble: u32) -> Result<(), String> {
    let mut dice = Dice(seed);
    let text = [ADDRESS, "- 우유\n- 빵", "가나은행 123-45"][dice.pick(3) as usize];
    let around = [("", ""), ("앞말.", ""), ("앞말\n", "\n뒷말")][dice.pick(3) as usize];
    let mut calls = Calls::new(app, FIELD, dice.pick(4) > 0, around, text);
    let mut log = vec![format!("{around:?} {text:?}")];
    let mut open: VecDeque<(i32, bool)> = VecDeque::new();
    let mut wanted = Vec::new();
    let said = |id: i32| format!("{}리 저녁에 보나 봐요 우리", char::from_u32(0xb8c0 + id as u32).expect("a letter"));
    let count = 2 + dice.pick(4) as i32;
    let (mut id, mut done) = (0, 0);
    while done < count {
        let step = dice.pick(if trouble > 0 { 7 } else { 6 });
        match if step == 6 { trouble } else { step } {
            6 => {
                log.push("the app is silent".to_owned());
                calls.keyboard.input.silent = calls.keyboard.input.now + [300, 1000, 4000][dice.pick(3) as usize];
            }
            7 => {
                log.push("the screen is turned".to_owned());
                calls.keyboard.close(false);
                if !calls.keyboard.turn() {
                    return Err(format!("it stops after a turn\nseed {seed} {app:?}\n{}", log.join("\n")));
                }
                calls.keyboard.tidy();
            }
            0 | 1 if id < count => {
                let name = dice.pick(2) == 0;
                let shown = if dice.pick(3) == 0 { String::new() } else { "아직".to_owned() };
                log.push(format!("segment {id} is heard, name={name} {shown:?}"));
                calls.hear(id, SegmentState::Listening, &shown);
                calls.hear(id, SegmentState::Queued, &shown);
                open.push_back((id, name));
                wanted.push((said(id), name));
                id += 1;
            }
            2 | 3 => {
                let Some((id, name)) = open.pop_front() else { continue };
                log.push(format!("segment {id} done"));
                calls.hear(id, SegmentState::Done, &if name { format!("{NAME}.") } else { format!("{}.", said(id)) });
                done += 1;
            }
            4 => calls.keyboard.wait([50, 300, 1500, 3000][dice.pick(4) as usize]),
            _ => {
                if let Some((number, asked)) = calls.keyboard.question.clone() {
                    log.push(format!("answered {asked:?}"));
                    calls.keyboard.answer(number, Answer::Tidied(asked.replace('나', "다")));
                }
            }
        }
        log.push(format!("  {:?}", calls.text()));
    }
    calls.keyboard.input.silent = 0;
    calls.end();
    let wrong = |why: &str| Err(format!("{why}: {:?}\nseed {seed} {app:?}\n{}", calls.text(), log.join("\n")));
    // 띄어쓰기와 마침표는 앞뒤에 맞춰 달라진다. 등록한 글 안의 것은 그대로여야 한다.
    let bare = |text: &str| {
        let bare = text.replace(['.', ' ', '\n'], "").replace('나', "다");
        // 답하지 않는 앱에서는 밑줄 친 글을 지우지 못하고 그 뒤에 더할 때가 있다.
        if trouble == 6 { bare.replace("아직", "") } else { bare }
    };
    let whole = calls.text();
    let inner = &whole[app.shows(around.0).len()..whole.len() - app.shows(around.1).len()];
    let (put, mut rest, mut left) = (app.shows(text), inner, 0);
    for (said, name) in wanted {
        if name {
            let Some((front, back)) = rest.split_once(&put).filter(|(front, _)| bare(front).is_empty()) else {
                let spoken = rest.split_once(NAME).filter(|(front, _)| bare(front).is_empty());
                let Some((_, back)) = spoken else { return wrong("the text is changed") };
                rest = back;
                left += 1;
                continue;
            };
            if front.contains("- ") {
                return wrong("the text is an item");
            }
            rest = back;
            continue;
        }
        let at = rest.char_indices().map(|(at, _)| at).chain([rest.len()]).find(|&at| bare(&rest[..at]) == bare(&said));
        let Some(at) = at else { return wrong("the speech is changed") };
        rest = &rest[at..];
    }
    if left > 0 && trouble == 0 {
        return wrong("the text is not put");
    }
    if bare(rest).is_empty() { Ok(()) } else { wrong("something is left") }
}

#[test]
fn called_texts_stay_whole_in_any_order() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        // 입력란을 다시 여는 앱이 답하지도 않으면 보통의 말도 두 번 적히므로 견줄 수 없다.
        for trouble in [0, 6, 7].into_iter().filter(|trouble| *trouble != 6 || app != App::Restless) {
            let played = |seed| play_calls(seed, app, trouble).err();
            let wrong: Vec<String> = (0..500).filter_map(played).collect();
            assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong[..wrong.len().min(2)].join("\n\n"));
        }
    }
}

/// 등록한 글에 번호로 시작하는 줄이 있어도, 뒤에 마이크를 다시 누르고 말한 글을 그 목록의 항목으로 보지 않는다.
#[test]
fn numbers_in_a_called_text_are_not_a_list_put_by_the_app() {
    for before in ["", PUT_NUMBERS] {
        for text in ["1. 우유\n2. 빵", "3. 우유\n4. 빵"] {
            let mut calls = Calls::new(App::Paragraphs, FIELD, true, (before, ""), text);
            calls.say(0, NAME);
            calls.end();
            let put = calls.text();
            assert!(put.ends_with(&App::Paragraphs.shows(text)), "{put:?}");
            calls.keyboard.start();
            let order = if text.starts_with('1') { "셋째, 달걀." } else { "다섯째, 달걀." };
            calls.say(101, order);
            calls.end();
            let last = calls.text();
            assert_eq!(last.trim_end_matches('.'), format!("{put} {}", order.trim_end_matches('.')), "{before:?}");
        }
    }
}

#[path = "review_tests.rs"]
mod review;

/// "삭제"를 누른다. 앱의 `take_back`과 같다.
fn take_back(keyboard: &mut Keyboard) {
    done(keyboard.grip(&mut ()));
    let mut typing = std::mem::take(keyboard.typing());
    done(keyboard.session.pen.take_back(&mut keyboard.input, &mut typing));
    // 앱은 다음에 말할 때 받아쓰기를 새로 만든다.
    let around = keyboard.input.around(&keyboard.listing);
    let tidies = keyboard.tidies && keyboard.input.app != App::Blind;
    keyboard.session.typing = Some(Typing::new(around, keyboard.field, 0).tidy(tidies));
    keyboard.session.stale = false;
    keyboard.wait(300);
}

#[path = "review_calls_tests.rs"]
mod calls_review;

#[path = "doubled_tests.rs"]
mod doubled;

/// 밑줄이 풀린 뒤 앱이 답하지 않는 사이에 결과가 온다. `act`를 하고 앱이 다시 답한 뒤의 글과, 한 직후의 글이다.
fn put_in_silence(app: App, turns: u32, [tidies, restarts]: [bool; 2], silence: u64, act: &str) -> [String; 2] {
    let mut keyboard = Keyboard::new(app, FIELD, tidies, ("앞말\n", ""));
    keyboard.restarts = restarts;
    keyboard.next = 100;
    let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
        let language = Some("ko".to_owned());
        keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
        keyboard.tidy();
    };
    hear(&mut keyboard, 0, SegmentState::Queued, "첫째");
    hear(&mut keyboard, 0, SegmentState::Done, "첫째 문장을 말했어요.");
    hear(&mut keyboard, 1, SegmentState::Queued, "아직");
    for _ in 0..turns {
        keyboard.close(false);
        assert!(keyboard.turn());
        keyboard.tidy();
    }
    keyboard.input.silent = keyboard.input.now + silence;
    hear(&mut keyboard, 1, SegmentState::Done, "둘째 문장을 말했어요.");
    match act {
        "type" => keyboard.hand("뷁", Hand::Commit),
        "send" => drop(keyboard.input.clear()),
        "move" => keyboard.input.touch(1),
        "change" => {
            // 앱이나 다른 키보드가 가운데를 고쳤다.
            let at = keyboard.input.text().chars().position(|c| c == '아').expect("a partial is left");
            keyboard.input.text[at] = '나';
        }
        "close" => keyboard.part(),
        _ => {}
    }
    let then = keyboard.input.text();
    keyboard.wait(5000);
    [then, keyboard.input.text()].map(|text| text.replace("\n\n", "\n"))
}

/// 답하지 않는 앱에서 앞의 글이 바뀌면, 답할 때까지 기다렸다가 한 번만 적는다. 그사이에 사용자가 무엇을 해도 두 번 적히지 않는다.
#[test]
fn a_text_heard_in_silence_is_put_once_when_the_app_answers() {
    for (app, turns) in [(App::Plain, 0), (App::Plain, 1), (App::Restless, 0), (App::Paragraphs, 1)] {
        for ways in [[false, false], [true, false], [false, true], [true, true]] {
            for silence in [350, 1000, 4000] {
                for act in ["nothing", "type", "send", "move", "change", "close"] {
                    let case = format!("{app:?} turns={turns} tidies,restarts={ways:?} silence={silence} {act}");
                    let [then, text] = put_in_silence(app, turns, ways, silence, act);
                    for word in ["앞말", "첫째 문장을", "둘째 문장을", "아직", "뷁"] {
                        assert!(text.matches(word).count() <= 1, "{case}: {word} in {then:?} -> {text:?}");
                    }
                    match act {
                        "nothing" => assert_eq!(text, "앞말\n첫째 문장을 말했어요. 둘째 문장을 말했어요", "{case}"),
                        "type" => assert!(text.contains("둘째 문장을") && text.contains('뷁'), "{case}: {text:?}"),
                        "send" => assert!(!text.contains("첫째"), "{case}: {text:?}"),
                        _ => assert!(text.contains("첫째 문장을"), "{case}: {text:?}"),
                    }
                }
            }
        }
    }
}

/// 답하지 않는 동안 부르는 말이 오거나, 부르는 말을 넣은 뒤에 두 번 적힌다. 등록한 글은 그대로여야 한다.
#[test]
fn a_called_text_is_not_cut_when_a_text_put_twice_is_taken_out() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for silence in [350, 1000] {
            for name_first in [false, true] {
                let mut calls = Calls::new(app, FIELD, true, ("앞말\n", ""), ADDRESS);
                let spoken = if name_first {
                    [NAME, "내일 저녁에 만나요."]
                } else {
                    ["내일 저녁에 만나요.", NAME]
                };
                calls.hear(0, SegmentState::Queued, "아직");
                calls.hear(1, SegmentState::Queued, "이제");
                calls.keyboard.close(false);
                assert!(calls.keyboard.turn());
                calls.keyboard.tidy();
                calls.keyboard.input.silent = calls.keyboard.input.now + silence;
                calls.hear(0, SegmentState::Done, spoken[0]);
                calls.hear(1, SegmentState::Done, spoken[1]);
                calls.keyboard.wait(5000);
                calls.end();
                let text = calls.text();
                let why = format!("{app:?} {silence} name_first={name_first}: {text:?}");
                assert_eq!(text.matches(&app.shows(ADDRESS)).count() + text.matches(NAME).count(), 1, "{why}");
                assert_eq!(text.matches("내일 저녁에 만").count(), 1, "{why}");
            }
        }
    }
}

/// 화면을 늦게 만드는 앱에서 돌리는 사이에 보낸 글은 옛 연결로 가서 없어진다. 앱이 다시 연 것으로 알려도 이어 넣는다.
#[test]
fn text_sent_to_the_old_field_is_put_again() {
    let mut wrong = Vec::new();
    // 글이 바뀔 때마다 다시 여는 앱에서는 다시 넣으면 또 열려 뒤의 말을 잃을 수 있어 하지 않는다.
    // 웹은 옮겨 간 다른 칸과 구별할 수 없어 하지 않는다.
    for before in ["", "앞말", "앞말\n", PUT_NUMBERS] {
        for (first, lost) in [(false, false), (true, false), (true, true)] {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, false, (before, ""));
            keyboard.restarts = true;
            let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                keyboard.next = keyboard.next.max(id + 1);
                keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
                keyboard.tidy();
            };
            keyboard.start();
            keyboard.next = 0;
            if first {
                hear(&mut keyboard, 0, SegmentState::Done, "룀리 저녁에 봐요.");
            }
            hear(&mut keyboard, 1, SegmentState::Listening, "룁리");
            keyboard.close(false);
            // 키보드의 화면은 새로 만들었지만 연결은 아직 옛 입력란의 것이다.
            (keyboard.closed, keyboard.input.cut) = (false, true);
            hear(&mut keyboard, 1, SegmentState::Queued, "룁리 저녁");
            if lost {
                hear(&mut keyboard, 1, SegmentState::Done, "룁리 저녁에 봐요.");
            }
            keyboard.input.cut = false;
            keyboard.turn();
            keyboard.tidy();
            if !lost {
                hear(&mut keyboard, 1, SegmentState::Done, "룁리 저녁에 봐요.");
            }
            hear(&mut keyboard, 2, SegmentState::Done, "룂리 저녁에 봐요.");
            keyboard.wait(3000);
            let text = keyboard.input.text();
            let once =
                |id: &str| (text.matches(id).count(), text.matches(&format!("{id} 저녁에 봐요")).count()) == (1, 1);
            if !once("룁리") || !once("룂리") || first && !once("룀리") {
                wrong.push(format!("{before:?} first={first} lost={lost}: {text:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 화면을 돌린 뒤 같은 페이지의 다른 칸을 눌렀다. 웹은 다른 칸도 같은 칸으로 알린다. 앞의 칸에서 한 말이 들어가지 않아야 한다.
#[test]
fn said_text_does_not_go_to_another_field_after_a_turn() {
    let web = Field { web: true, ..FIELD };
    // 이메일을 적는 칸은 웹의 것인지 알 수 없다.
    let email = Field { phrase: true, ..FIELD };
    for (app, field) in [(App::Plain, FIELD), (App::Plain, web), (App::Plain, email), (App::Paragraphs, web)] {
        for before in ["", "앞말", "앞말\n"] {
            for other in ["", "앞말", "앞말\n", "다른 글", "모레"] {
                for (middle, silence) in [(false, 0), (true, 0), (false, 400), (true, 400)] {
                    // 웹이 아니면 새 칸에 중간 결과와 똑같은 글이 있을 때는 구별할 수 없다.
                    if field.waits() && other == "모레" {
                        continue;
                    }
                    let mut keyboard = Keyboard::new(app, field, false, (before, ""));
                    keyboard.restarts = true;
                    keyboard.next = 1;
                    let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                        keyboard.next = keyboard.next.max(id + 1);
                        keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
                        keyboard.tidy();
                    };
                    keyboard.start();
                    hear(&mut keyboard, 0, SegmentState::Listening, "내일");
                    hear(&mut keyboard, 0, SegmentState::Queued, "내일 저녁");
                    hear(&mut keyboard, 0, SegmentState::Done, "내일 저녁에 봐요.");
                    if middle {
                        hear(&mut keyboard, 1, SegmentState::Listening, "모레");
                        hear(&mut keyboard, 1, SegmentState::Queued, "모레 만나");
                    }
                    keyboard.close(false);
                    keyboard.wait(3000);
                    keyboard.input.text = app.shows(other).chars().collect();
                    keyboard.input.cursor = keyboard.input.text.len();
                    keyboard.input.silent = keyboard.input.now + silence;
                    keyboard.turn();
                    keyboard.tidy();
                    keyboard.wait(4000);
                    let text = keyboard.input.text();
                    let case = format!(
                        "{app:?} waits={} {before:?} -> {other:?} middle={middle} silence={silence}",
                        field.waits()
                    );
                    assert_eq!(text, app.shows(other), "{case}");
                }
            }
        }
    }
}

/// 부르는 말 바로 뒤에 글자를 친 뒤, 등록한 글로 바꾸지 못한 채 글자를 더 친다. 먼저 친 글자가 남아야 한다.
#[test]
fn letters_typed_after_a_call_are_not_dropped_by_the_next_letter() {
    for app in [App::Plain, App::Paragraphs] {
        for before in ["", "앞말.", "앞말\n"] {
            for hand in [Hand::Commit, Hand::Compose] {
                for silence in [0, 400, 1000] {
                    let mut calls = Calls::new(app, FIELD, true, (before, ""), "가나은행 123-45");
                    calls.keyboard.next = 1;
                    calls.hear(0, SegmentState::Listening, "우리 집");
                    calls.hear(0, SegmentState::Queued, "우리 집");
                    calls.keyboard.voice = false;
                    calls.keyboard.hand("네", Hand::Commit);
                    calls.keyboard.tidy();
                    calls.keyboard.input.silent = calls.keyboard.input.now + silence;
                    calls.hear(0, SegmentState::Done, &format!("{NAME}."));
                    calls.keyboard.hand("요", hand);
                    calls.keyboard.tidy();
                    calls.keyboard.wait(5000);
                    let text = calls.text();
                    assert!(text.ends_with("네요"), "{app:?} {before:?} {hand:?} silence={silence}: {text:?}");
                }
            }
        }
    }
}

/// 앱이 답하지 않는 동안 말하기 시작해 앞의 글을 일부만 안다. 말한 글에 글자를 이어 치고 화면을 돌려도 듣기가 이어져야 한다.
#[test]
fn a_turn_after_typing_does_not_stop_when_the_text_before_is_partly_known() {
    for app in [App::Plain, App::Paragraphs] {
        for before in ["앞말", "앞말\n", "할 일은 이것입니다."] {
            for said in ["우리 집 주소.", "우리 집에 가요."] {
                for (waits, hand) in [(0, Hand::Commit), (1500, Hand::Commit), (1500, Hand::Compose)] {
                    let mut calls = Calls::new(app, FIELD, true, (before, ""), "가나은행 123-45");
                    calls.keyboard.next = 1;
                    // 앞의 글을 고쳐 다음에 말할 때 다시 읽게 한다. 그때 앱이 답하지 않는다.
                    calls.keyboard.session.stale = true;
                    calls.keyboard.input.silent = calls.keyboard.input.now + 400;
                    calls.hear(0, SegmentState::Listening, "우리 집");
                    calls.keyboard.voice = false;
                    calls.keyboard.hand("네", hand);
                    calls.keyboard.tidy();
                    calls.hear(0, SegmentState::Done, said);
                    calls.keyboard.next = 2;
                    calls.hear(1, SegmentState::Listening, "");
                    calls.hear(1, SegmentState::Queued, "");
                    calls.keyboard.wait(500);
                    calls.keyboard.tidy();
                    calls.keyboard.wait(waits);
                    calls.keyboard.close(false);
                    calls.keyboard.wait(100);
                    let goes_on = calls.keyboard.turn();
                    calls.keyboard.tidy();
                    calls.hear(1, SegmentState::Done, "내일 만나요.");
                    calls.keyboard.wait(3000);
                    let text = calls.text();
                    let case = format!("{app:?} {before:?} {said:?} waits={waits} {hand:?}: {text:?}");
                    assert!(goes_on && text.contains("내일 만나요"), "goes_on={goes_on} {case}");
                }
            }
        }
    }
}

/// 글자를 다 치고 쉰 뒤에 말한다. 중간 결과 없이 최종 결과만 와도, 다 친 글자는 말한 글의 앞에 있어야 한다.
#[test]
fn a_word_typed_before_speaking_stays_before_the_speech() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for (whole, put) in [("우리 집에 가요.", "우리 집에 가요"), ("우리 집 주소.", "가나은행 123-45")]
        {
            for second in [false, true] {
                for (partials, wait) in [(false, 100), (false, 3000), (true, 100), (true, 3000)] {
                    let mut calls = Calls::new(app, FIELD, true, ("앞말 ", ""), "가나은행 123-45");
                    calls.keyboard.voice = false;
                    let id = i32::from(second);
                    if second {
                        calls.keyboard.next = 1;
                        calls.hear(0, SegmentState::Queued, "");
                        calls.hear(0, SegmentState::Done, "내일 만나요.");
                    }
                    calls.keyboard.next = id + 1;
                    calls.keyboard.hand("안", Hand::Commit);
                    calls.keyboard.hand("녕", Hand::Compose);
                    calls.keyboard.tidy();
                    calls.keyboard.wait(wait);
                    calls.hear(id, SegmentState::Listening, "");
                    calls.hear(id, SegmentState::Queued, "");
                    calls.keyboard.wait(200);
                    if partials {
                        calls.hear(id, SegmentState::Queued, "우리 집");
                    }
                    calls.hear(id, SegmentState::Done, whole);
                    calls.keyboard.wait(3000);
                    let text = calls.text();
                    let case = format!("{app:?} {whole:?} second={second} partials={partials} wait={wait}: {text:?}");
                    assert!(text.contains(&format!("안녕 {put}")), "{case}");
                    assert!(calls.keyboard.session.composing.is_empty(), "{case}");
                }
            }
        }
    }
}

/// 키를 누르는 소리에도 구간이 열린다. 그 뒤로 글자를 이어 쳤으면 아직 치는 중이므로 끊지 않고 말한 글의 뒤에 둔다. 말이 아니었으면
/// 글자만 남는다.
#[test]
fn a_letter_typed_on_after_the_segment_opened_is_not_cut() {
    for app in [App::Plain, App::Paragraphs] {
        for whole in ["우리 집에 가요.", ""] {
            let mut calls = Calls::new(app, FIELD, true, ("앞말", ""), "가나은행 123-45");
            calls.keyboard.voice = false;
            calls.keyboard.next = 1;
            calls.keyboard.hand("ㄷ", Hand::Compose);
            calls.keyboard.tidy();
            calls.hear(0, SegmentState::Queued, "");
            calls.keyboard.hand("도", Hand::Compose);
            calls.keyboard.tidy();
            let state = if whole.is_empty() { SegmentState::Empty } else { SegmentState::Done };
            calls.hear(0, state, whole);
            assert_eq!(calls.keyboard.session.composing, "도", "{app:?} {whole:?}");
            calls.keyboard.wait(3000);
            let expected = if whole.is_empty() { "앞말도" } else { "앞말 우리 집에 가요도" };
            assert_eq!(calls.text(), expected, "{app:?} {whole:?}");
        }
    }
}

/// 말하는 도중에 친 글자는, 구간의 글을 기다리는 동안 키를 더 누르지 않았어도 말한 글의 뒤에 남고 조합도 이어진다.
#[test]
fn a_letter_typed_while_speaking_stays_behind_the_speech() {
    for app in [App::Plain, App::Paragraphs] {
        for before in ["", "ㅋ"] {
            for (whole, put) in [("우리 집에 가요.", "앞말 우리 집에 가요"), ("", "앞말")] {
                let mut calls = Calls::new(app, FIELD, true, ("앞말", ""), "가나은행 123-45");
                calls.keyboard.voice = false;
                calls.keyboard.next = 1;
                if !before.is_empty() {
                    calls.keyboard.hand(before, Hand::Compose);
                    calls.keyboard.tidy();
                }
                calls.hear(0, SegmentState::Listening, "");
                calls.keyboard.hand("코", Hand::Compose);
                calls.keyboard.tidy();
                calls.hear(0, SegmentState::Queued, "");
                calls.keyboard.wait(200);
                let state = if whole.is_empty() { SegmentState::Empty } else { SegmentState::Done };
                calls.hear(0, state, whole);
                let case = format!("{app:?} before={before:?} {whole:?}");
                assert_eq!(calls.keyboard.session.composing, "코", "{case}");
                calls.keyboard.wait(3000);
                assert_eq!(calls.text(), format!("{put}코"), "{case}");
            }
        }
    }
}

/// 글을 보내 비워진 것을 시스템이 알리기 전에 다음 말이 온다. 등록한 글이나 물음표로 끝난 말을 보낸 뒤에도 빈 칸의 처음부터 적어야 한다.
#[test]
fn speech_starts_over_after_sending_even_before_the_cursor_is_told() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for first in ["우리 집 주소.", "내일 만나요.", "내일 만나요?"] {
            for told in [false, true] {
                for partials in [false, true] {
                    let mut calls = Calls::new(app, FIELD, true, ("", ""), "가나은행 123-45");
                    calls.keyboard.voice = false;
                    calls.keyboard.next = 1;
                    calls.say(0, first);
                    calls.keyboard.wait(5000);
                    calls.keyboard.touch();
                    calls.keyboard.input.clear();
                    if told {
                        calls.keyboard.wait(300);
                    }
                    for (id, whole) in [(1, "네 저녁에 봐요."), (2, "그럼 저녁에 봐요.")] {
                        calls.keyboard.next = id + 1;
                        let part = if partials { whole.split(' ').next().unwrap_or_default() } else { "" };
                        calls.hear(id, SegmentState::Listening, "");
                        calls.hear(id, SegmentState::Listening, part);
                        calls.hear(id, SegmentState::Queued, part);
                        calls.hear(id, SegmentState::Done, whole);
                        calls.keyboard.wait(3000);
                    }
                    let case = format!("{app:?} {first:?} told={told} partials={partials}");
                    assert_eq!(calls.text(), "네 저녁에 봐요. 그럼 저녁에 봐요", "{case}");
                }
            }
        }
    }
}

#[path = "review_origin_tests.rs"]
mod origin_review;

#[path = "turned_tests.rs"]
mod turned;

/// 웹에서 말한 글이 보이기 전에 다른 칸으로 옮겼다. 앞의 칸에서 한 말은 넣지 않고, 옮긴 뒤에 한 말은 넣는다.
#[test]
fn speech_of_an_abandoned_field_is_not_put() {
    for (tidies, other) in [(false, ""), (true, ""), (false, "다른 글"), (true, "다른 글")] {
        let mut keyboard = Keyboard::new(App::Plain, Field { web: true, ..FIELD }, tidies, ("앞말", ""));
        keyboard.start();
        keyboard.next = 0;
        let hear = |keyboard: &mut Keyboard, id: i32, state, text: &str| {
            keyboard.next = keyboard.next.max(id + 1);
            keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
        };
        // 하나는 다 말했고, 하나는 말하는 중이다.
        hear(&mut keyboard, 0, SegmentState::Queued, "");
        hear(&mut keyboard, 1, SegmentState::Listening, "");
        assert!(keyboard.typing().is_unseen());
        let next = keyboard.next;
        keyboard.input = Input { now: keyboard.input.now, ..Input::new(App::Plain, (other, "")) };
        keyboard.reopen();
        hear(&mut keyboard, 2, SegmentState::Listening, "");
        keyboard.typing().abandon(next);
        for (id, text) in [(0, "하나 저녁에 봐요."), (1, "둘째 저녁에 봐요."), (2, "셋째 저녁에 봐요.")]
        {
            hear(&mut keyboard, id, SegmentState::Done, text);
        }
        keyboard.wait(3000);
        let gap = if other.is_empty() { "" } else { " " };
        assert_eq!(keyboard.input.text(), format!("{other}{gap}셋째 저녁에 봐요"), "tidies={tidies}");
    }
}

/// 글자를 조합하는 중에 앱이 칸을 다시 열었다. 밑줄을 풀었든 그대로 두었든 그 글자가 남고, 말한 글도 두 번 적히지 않는다.
#[test]
fn a_letter_composed_before_the_field_is_reopened_is_kept() {
    for web in [false, true] {
        for loosens in [false, true] {
            for speech in ["", "하나 저녁"] {
                for tidies in [false, true] {
                    let field = Field { web, ..FIELD };
                    let mut keyboard = Keyboard::new(App::Plain, field, tidies, ("앞말 ", ""));
                    keyboard.start();
                    keyboard.next = 0;
                    let hear = |keyboard: &mut Keyboard, state, text: &str| {
                        keyboard.next = 1;
                        keyboard.hear(&Segment { id: 0, state, text: text.to_owned(), ..Segment::default() });
                        keyboard.tidy();
                    };
                    if !speech.is_empty() {
                        hear(&mut keyboard, SegmentState::Listening, speech);
                    }
                    keyboard.hand("ㄱ", Hand::Compose);
                    keyboard.wait(100);
                    if loosens {
                        keyboard.input.loosen();
                    }
                    keyboard.reopen();
                    keyboard.hand("ㅏ", Hand::Compose);
                    if !speech.is_empty() {
                        hear(&mut keyboard, SegmentState::Done, "하나 저녁에 봐요.");
                    }
                    keyboard.finish_hand();
                    keyboard.wait(3000);
                    let text = keyboard.input.text();
                    let case = format!("web={web} loosens={loosens} speech={speech:?} tidies={tidies}: {text:?}");
                    let once = |word: &str| text.matches(word).count() == 1;
                    assert!(once("앞말") && once("ㄱ") && once("ㅏ"), "{case}");
                    assert!(speech.is_empty() || once("하나 저녁"), "{case}");
                }
            }
        }
    }
}

/// 칸이 다시 열리는 순간에 친 글자가 옛 연결로 가서 없어졌다. 칸에는 그 전의 글이 밑줄 친 채 남아 있다. 그 글을 다음에 넣는 글이 덮지 않는다.
#[test]
fn a_text_left_underlined_when_the_last_letter_is_lost_is_kept() {
    for speech in ["", "하나"] {
        for tidies in [false, true] {
            let mut keyboard = Keyboard::new(App::Plain, Field { web: true, ..FIELD }, tidies, ("앞말 ", ""));
            keyboard.start();
            keyboard.next = 0;
            let hear = |keyboard: &mut Keyboard, id: i32, state, text: &str| {
                keyboard.next = keyboard.next.max(id + 1);
                keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
                keyboard.tidy();
            };
            if !speech.is_empty() {
                hear(&mut keyboard, 0, SegmentState::Listening, speech);
            }
            keyboard.hand("ㄱ", Hand::Compose);
            let input = &keyboard.input;
            let before = (input.text.clone(), input.cursor, input.underlined.clone());
            keyboard.hand("가", Hand::Compose);
            (keyboard.input.text, keyboard.input.cursor, keyboard.input.underlined) = before;
            keyboard.reopen();
            hear(&mut keyboard, 1, SegmentState::Done, "둘째 저녁에 봐요.");
            keyboard.wait(3000);
            let text = keyboard.input.text();
            for word in ["앞말", speech, "둘째 저녁에 봐요"] {
                assert!(word.is_empty() || text.matches(word).count() == 1, "{speech:?} tidies={tidies}: {text:?}");
            }
            // 말한 글의 뒤에 친 글자는 없어진 것도 다시 적는다.
            let letter = if speech.is_empty() { "ㄱ" } else { "가" };
            assert_eq!(text.matches(['ㄱ', '가']).collect::<String>(), letter, "{speech:?} tidies={tidies}: {text:?}");
        }
    }
}

/// 칸이 다시 열리는 순간에 확정한 글이 옛 연결로 가서 없어졌다. 밑줄 친 채 남은 중간 결과를 다음 글이 덮지 않는다.
#[test]
fn a_partial_left_underlined_when_its_final_text_is_lost_is_kept() {
    let mut keyboard = Keyboard::new(App::Plain, Field { web: true, ..FIELD }, false, ("앞말 ", ""));
    keyboard.start();
    keyboard.next = 0;
    let hear = |keyboard: &mut Keyboard, id: i32, state, text: &str| {
        keyboard.next = keyboard.next.max(id + 1);
        keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
    };
    hear(&mut keyboard, 0, SegmentState::Listening, "하나 저녁에");
    let input = &keyboard.input;
    let before = (input.text.clone(), input.cursor, input.underlined.clone());
    assert!(before.2.is_some());
    hear(&mut keyboard, 0, SegmentState::Done, "하나 저녁에 봐요.");
    (keyboard.input.text, keyboard.input.cursor, keyboard.input.underlined) = before;
    keyboard.reopen();
    hear(&mut keyboard, 1, SegmentState::Done, "둘째예요.");
    keyboard.wait(3000);
    let text = keyboard.input.text();
    assert!(text.starts_with("앞말 하나 저녁에") && text.matches("둘째예요").count() == 1, "{text:?}");
}

#[path = "composed_tests.rs"]
mod composed;
#[path = "pause_tests.rs"]
mod pause;
#[path = "seen_tests.rs"]
mod seen;
#[path = "sent_tests.rs"]
mod sent;

/// 글이 바뀌자마자 다시 여는 칸에서는 처음 바꾼 뒤에 보낸 것이 버려진다. 말한 글과 정리한 글과 되돌린 글이 모두 남아야 한다.
#[test]
fn speech_stays_in_a_field_reopened_at_every_change() {
    for partials in [false, true] {
        for around in [("", ""), ("앞말 ", ""), ("앞말\n", "\n뒷말")] {
            let mut keyboard = Keyboard::new(App::Restless, FIELD, true, around);
            keyboard.start();
            keyboard.next = 0;
            for id in 0..3 {
                let said = Said::new(id, false);
                keyboard.next = id + 1;
                for (state, text) in [
                    (SegmentState::Listening, said.partial()),
                    (SegmentState::Queued, said.partial()),
                    (SegmentState::Done, said.heard()),
                ] {
                    let text = if partials || state == SegmentState::Done { text } else { String::new() };
                    keyboard.hear(&Segment { id, state, text, language: Some("ko".to_owned()), ..Segment::default() });
                    keyboard.tidy();
                }
            }
            let why = format!("partials={partials} {around:?}");
            let spoken = keyboard.input.text();
            let count = |text: &str, ending: char| {
                (0..3)
                    .filter(|id| text.matches(&format!("{}{ending}", Said::new(*id, false).partial())).count() == 1)
                    .count()
            };
            assert_eq!(count(&spoken, '나'), 3, "{why}: {spoken:?}");
            keyboard.listening = false;
            keyboard.tidy();
            for _ in 0..4 {
                if let Some((number, asked)) = keyboard.question.clone() {
                    keyboard.answer(number, Answer::Tidied(tidied(&asked)));
                }
                keyboard.wait(3000);
            }
            let arranged = keyboard.input.text();
            assert_eq!(count(&arranged, '다'), 3, "{why}: {arranged:?}");
            assert!(keyboard.untidy().is_some(), "{why}");
            let back = keyboard.input.text();
            assert_eq!(count(&back, '나'), 3, "{why}: {back:?}");
            assert!(back.starts_with(around.0.trim_end()) && back.ends_with(around.1), "{why}: {back:?}");
        }
    }
}

/// 범위를 고르지 못하거나 글의 모양이 달라진 칸에서는 자리가 어긋날 수 있다. 앞뒤에 있던 글은 덮지 않는다.
#[test]
fn a_field_with_its_own_habits_keeps_the_text_around() {
    for habit in [Habit::Stubborn, Habit::Hyphens] {
        HABIT.set(habit);
        for app in [App::Plain, App::Restless] {
            for mix in [Mix::Speech, Mix::User, Mix::App, Mix::End, Mix::Silent, Mix::Cut] {
                for seed in 0..200_u32 {
                    let Err(why) = play(seed.wrapping_mul(2_654_435_761), app, FIELD, mix) else { continue };
                    assert!(!why.starts_with("the text around is changed"), "{habit:?} {mix:?}\n{why}");
                }
            }
        }
    }
    HABIT.set(Habit::None);
}

/// 앞의 글을 잘못 짐작한 채 한 번에 읽는 것보다 길게 말하면, 다시 열릴 때 읽은 글로는 짐작을 바로잡을 수 없다. 나중에 길게 읽어 바로잡게 둔다.
#[test]
fn a_wrong_guess_before_a_long_speech_is_mended_later() {
    let mut keyboard = Keyboard::new(App::Restless, FIELD, true, ("앞말\n", ""));
    keyboard.input.tail = Some('가');
    keyboard.input.silent = u64::MAX;
    keyboard.start();
    let long = format!("{}나.", "긴 말을 이어서 ".repeat(12));
    assert!(long.encode_utf16().count() > BEFORE);
    let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
        keyboard.next = id + 1;
        let language = Some("ko".to_owned());
        keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
        keyboard.tidy();
    };
    keyboard.next = 0;
    hear(&mut keyboard, 0, SegmentState::Listening, "긴");
    hear(&mut keyboard, 0, SegmentState::Queued, "긴");
    hear(&mut keyboard, 0, SegmentState::Done, &long);
    // 앱이 다시 답하자마자 다음 말이 와서, 바로잡기 전에 다시 열린다.
    keyboard.input.silent = 0;
    hear(&mut keyboard, 1, SegmentState::Listening, "둘");
    hear(&mut keyboard, 1, SegmentState::Queued, "둘");
    hear(&mut keyboard, 1, SegmentState::Done, "둘째예요.");
    keyboard.listening = false;
    keyboard.tidy();
    for _ in 0..4 {
        if let Some((number, _)) = keyboard.question.clone() {
            keyboard.answer(number, Answer::Tidied("짧다.".to_owned()));
        }
        keyboard.wait(3000);
    }
    let text = keyboard.input.text();
    assert!(text.starts_with("앞말\n") && text.contains("짧다") && !text.contains("긴 말"), "{text:?}");
    keyboard.reopen();
    assert!(keyboard.untidy().is_some(), "{:?}", keyboard.input.text());
    assert!(keyboard.input.text().contains("긴 말"), "{:?}", keyboard.input.text());
}

/// 보통의 앱이 도중에 한 번 다시 열려도, 말을 확정할 때 그 뒤에서 조합하던 글자의 밑줄은 남는다. 없어지면 다음 글자가 그 글자를 바꾸지 못한다.
#[test]
fn a_letter_being_composed_stays_underlined_after_the_field_is_reopened_once() {
    for sends in [true, false] {
        for wait in [0, 1500] {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, true, ("", ""));
            keyboard.start();
            let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                keyboard.next = id + 1;
                let language = Some("ko".to_owned());
                keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
                keyboard.tidy();
            };
            keyboard.next = 0;
            hear(&mut keyboard, 0, SegmentState::Listening, "하나");
            if sends {
                hear(&mut keyboard, 0, SegmentState::Done, "하나.");
                keyboard.touch();
                keyboard.input.clear();
            } else {
                keyboard.input.loosen();
            }
            keyboard.input.updates.clear();
            keyboard.reopen();
            keyboard.wait(wait);
            let id = i32::from(sends);
            hear(&mut keyboard, id, SegmentState::Listening, "둘");
            keyboard.wait(wait);
            keyboard.hand("가", Hand::Compose);
            hear(&mut keyboard, id, SegmentState::Done, "둘.");
            assert_eq!(keyboard.input.underlined.as_ref().map(|range| range.len()), Some(1), "{sends} {wait}");
            keyboard.hand("갑", Hand::Compose);
            let text = keyboard.input.text();
            assert!(text.ends_with('갑') && !text.contains('가'), "{sends} {wait}: {text:?}");
        }
    }
}

/// 앱이 답하지 않으면 밑줄을 다시 칠 자리를 모른다. 그때도 조합하던 글자의 밑줄은 남는다.
#[test]
fn a_letter_being_composed_stays_underlined_while_the_app_does_not_answer() {
    let mut keyboard = Keyboard::new(App::Plain, FIELD, true, ("앞말 ", ""));
    keyboard.start();
    keyboard.input.updates.clear();
    keyboard.reopen();
    let hear = |keyboard: &mut Keyboard, state, text: &str| {
        keyboard.next = 1;
        let language = Some("ko".to_owned());
        keyboard.hear(&Segment { state, text: text.to_owned(), language, ..Segment::default() });
        keyboard.tidy();
    };
    hear(&mut keyboard, SegmentState::Listening, "둘");
    keyboard.hand("가", Hand::Compose);
    keyboard.input.silent = keyboard.input.now + 1000;
    hear(&mut keyboard, SegmentState::Done, "둘.");
    keyboard.hand("갑", Hand::Compose);
    let text = keyboard.input.text();
    assert!(text.ends_with('갑') && !text.contains('가') && text.matches('둘').count() == 1, "{text:?}");
}

/// 글이 바뀐 뒤 다시 여는 때가 들쭉날쭉한 앱에서도 말한 글이 한 번씩 남는다. 늦게 열렸다고 그런 앱이 아닌 것으로 보면, 다음에 곧바로 열릴 때
/// 말을 잃는다.
#[test]
fn speech_stays_whenever_the_field_is_reopened_after_a_change() {
    for seed in 0..500 {
        let mut dice = Dice(seed * 2_654_435 + 7);
        let mut keyboard = Keyboard::new(App::Restless, FIELD, true, ("앞말 ", ""));
        keyboard.start();
        let mut log = Vec::new();
        for id in 0..5 {
            let said = Said::new(id, false);
            keyboard.next = id + 1;
            for (state, text) in [
                (SegmentState::Listening, said.partial()),
                (SegmentState::Queued, said.whole()),
                (SegmentState::Done, said.heard()),
            ] {
                // 곧바로, 이만큼(ms) 뒤에, 또는 다시 열지 않는다.
                let after = [Some(0), Some(300), Some(1200), None][dice.pick(4) as usize];
                keyboard.input.app = if after == Some(0) { App::Restless } else { App::Plain };
                let before = keyboard.input.text();
                keyboard.hear(&Segment { id, state, text, language: Some("ko".to_owned()), ..Segment::default() });
                keyboard.tidy();
                if let Some(after) = after.filter(|after| *after > 0 && keyboard.input.text() != before) {
                    keyboard.wait(after);
                    keyboard.input.loosen();
                    keyboard.input.updates.clear();
                    keyboard.reopen();
                }
                let rest = [0, 200, 700, 1500][dice.pick(4) as usize];
                keyboard.wait(rest);
                log.push((after, rest));
            }
        }
        let text = keyboard.input.text();
        let once = (0..5).all(|id| text.matches(&Said::new(id, false).partial()).count() == 1);
        assert!(once && text.starts_with("앞말 "), "{seed} {text:?} {log:?}");
    }
}

/// 버리거나 지우면 확정한 글과 밑줄 친 글이 함께 없어진다. 글이 바뀔 때마다 다시 여는 앱에서는 나눠 지우면 뒤의 것이 버려진다.
#[test]
fn everything_said_is_taken_back_at_once() {
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs] {
        for around in [("", ""), ("앞말 ", ""), ("앞말\n", "\n뒷말")] {
            for [first, second] in [["하나예요.", "둘"], ["네.", "네"]] {
                let mut keyboard = Keyboard::new(app, FIELD, false, around);
                keyboard.start();
                keyboard.next = 0;
                for (id, state, text) in [
                    (0, SegmentState::Listening, first.trim_end_matches('.')),
                    (0, SegmentState::Done, first),
                    (1, SegmentState::Listening, second),
                ] {
                    keyboard.next = id + 1;
                    let language = Some("ko".to_owned());
                    keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
                    keyboard.tidy();
                    keyboard.wait(if state == SegmentState::Done { 5000 } else { 0 });
                }
                let why = format!("{app:?} {around:?} {first}");
                let typing = keyboard.typing();
                assert!(!typing.typed().is_empty() && !typing.composed().is_empty(), "{why}");
                take_back(&mut keyboard);
                let left = keyboard.input.text();
                assert_eq!(left.trim_end(), app.shows(&format!("{}{}", around.0, around.1)).trim_end(), "{why}");
            }
        }
    }
}

/// 앱이 답하지 않아도 밑줄 친 글은 읽지 않고 비울 수 있다. 입력란을 다시 연 적이 있는 앱에서도 버리면 그 글은 없어진다.
#[test]
fn the_underlined_text_is_taken_back_while_the_app_does_not_answer() {
    // 확정한 글이 앞에 있을 때와 밑줄 친 글만 있을 때다.
    for (reopens, committed) in [(false, true), (true, true), (false, false), (true, false)] {
        let mut keyboard = Keyboard::new(App::Plain, FIELD, false, ("앞말 ", ""));
        keyboard.start();
        if reopens {
            keyboard.input.updates.clear();
            keyboard.reopen();
        }
        keyboard.next = 0;
        for (id, state, text) in
            [(0, SegmentState::Listening, "하나"), (0, SegmentState::Done, "하나."), (1, SegmentState::Listening, "둘")]
        {
            if id == 0 && !committed {
                continue;
            }
            keyboard.next = id + 1;
            let language = Some("ko".to_owned());
            keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
            keyboard.tidy();
            keyboard.wait(if state == SegmentState::Done { 5000 } else { 0 });
        }
        keyboard.input.silent = keyboard.input.now + 1000;
        take_back(&mut keyboard);
        let text = keyboard.input.text();
        assert!(!text.contains('둘') && text.starts_with("앞말"), "{reopens} {committed}: {text:?}");
    }
}

/// 앞 문장을 확정할 때 뒤에 글 없는 구간이 기다리거나 뒤 구간의 최종 글이 보이던 글과 같아도, 조합하던 글자의 밑줄은 남는다.
#[test]
fn a_letter_being_composed_stays_underlined_whatever_waits_behind_the_speech() {
    for app in [App::Plain, App::Messenger, App::Paragraphs] {
        for silent in [false, true] {
            for end in ["empty", "dropped", "same", "none"] {
                // 뒤 구간의 글까지 밑줄이 없는데 읽지 못하면 다시 칠 자리를 알 수 없다.
                if silent && end == "same" {
                    continue;
                }
                let mut keyboard = Keyboard::new(app, FIELD, true, ("앞말 ", ""));
                keyboard.start();
                keyboard.input.updates.clear();
                keyboard.reopen();
                let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                    keyboard.next = keyboard.next.max(id + 1);
                    let language = Some("ko".to_owned());
                    keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
                    keyboard.tidy();
                };
                hear(&mut keyboard, 0, SegmentState::Listening, "둘");
                if end == "same" {
                    hear(&mut keyboard, 0, SegmentState::Queued, "둘");
                    hear(&mut keyboard, 1, SegmentState::Listening, "셋");
                    hear(&mut keyboard, 1, SegmentState::Queued, "셋");
                }
                keyboard.hand("가", Hand::Compose);
                if matches!(end, "empty" | "dropped") {
                    hear(&mut keyboard, 1, SegmentState::Queued, "");
                }
                if silent {
                    keyboard.input.silent = keyboard.input.now + 1000;
                }
                hear(&mut keyboard, 0, SegmentState::Done, "둘.");
                match end {
                    "empty" => hear(&mut keyboard, 1, SegmentState::Empty, ""),
                    "dropped" => keyboard.unhear(1),
                    "same" => hear(&mut keyboard, 1, SegmentState::Done, "셋"),
                    _ => {}
                }
                keyboard.hand("갑", Hand::Compose);
                let text = keyboard.input.text();
                let why = format!("{app:?} {silent} {end}: {text:?}");
                assert!(text.ends_with('갑') && !text.contains('가'), "{why}");
                assert!(text.matches('둘').count() == 1 || silent, "{why}");
            }
        }
    }
}

/// 글 없이 끝나는 구간이 섞여도 말한 글과 친 글자가 한 번씩 있다.
#[test]
fn noise_after_the_speech_leaves_everything_in_place() {
    NOISY.set(true);
    never_fails(Mix::Speech);
    never_fails(Mix::App);
    never_fails(Mix::User);
    NOISY.set(false);
}

/// 말한 글이 아직 하나도 보이지 않으면 버려도 입력란을 건드리지 않는다. 빈 글을 넣으면 골라 둔 글이 지워진다.
#[test]
fn a_chosen_text_stays_when_nothing_said_is_shown_yet() {
    for reopens in [false, true] {
        for state in [SegmentState::Listening, SegmentState::Queued] {
            let mut keyboard = Keyboard::new(App::Plain, FIELD, true, ("앞말 고른 글", ""));
            keyboard.start();
            if reopens {
                keyboard.input.updates.clear();
                keyboard.reopen();
            }
            let end = keyboard.input.cursor;
            keyboard.input.chosen = Some(end - 4..end);
            keyboard.next = 1;
            keyboard.hear(&Segment { state, ..Segment::default() });
            keyboard.tidy();
            take_back(&mut keyboard);
            assert_eq!(keyboard.input.text(), "앞말 고른 글", "{reopens} {state:?}");
        }
    }
}

/// 말한 뒤에 손으로 글을 쳤으면, 버려도 말한 글만 없어지고 친 글은 남는다. 말한 글이 어디인지 모르면 아무것도 지우지 않는다.
#[test]
fn a_text_typed_by_hand_stays_when_the_speech_is_taken_back() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for around in [("", ""), ("앞말 ", "\n뒷말")] {
            for reopens in [false, true] {
                for silent in [false, true] {
                    // 최종 글이 글자를 치기 전에, 친 뒤에, 또는 오지 않은 채 버린다.
                    for done in ["before", "after", "never"] {
                        let mut keyboard = Keyboard::new(app, FIELD, true, around);
                        keyboard.start();
                        if reopens {
                            keyboard.input.updates.clear();
                            keyboard.reopen();
                        }
                        let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                            keyboard.next = keyboard.next.max(id + 1);
                            let language = Some("ko".to_owned());
                            keyboard.hear(&Segment {
                                id,
                                state,
                                text: text.to_owned(),
                                language,
                                ..Segment::default()
                            });
                            keyboard.tidy();
                        };
                        hear(&mut keyboard, 0, SegmentState::Listening, "내일 회의");
                        if done == "before" {
                            hear(&mut keyboard, 0, SegmentState::Done, "내일 회의.");
                            hear(&mut keyboard, 1, SegmentState::Listening, "모레");
                        }
                        keyboard.hand("세", Hand::Commit);
                        keyboard.hand("시", Hand::Compose);
                        if done == "after" {
                            hear(&mut keyboard, 0, SegmentState::Done, "내일 회의.");
                        }
                        if silent {
                            keyboard.input.silent = keyboard.input.now + 200;
                        }
                        let before = keyboard.input.text();
                        take_back(&mut keyboard);
                        let text = keyboard.input.text();
                        let why = format!("{app:?} {around:?} {reopens} {silent} {done}: {before:?} -> {text:?}");
                        if !text.contains("세") || !text.contains("시") {
                            wrong.push(format!("the letters are gone {why}"));
                        }
                        let known = !silent && done != "after";
                        if known && ["내일", "모레"].iter().any(|word| text.contains(word)) {
                            wrong.push(format!("the speech stays {why}"));
                        }
                        if !known && text != before {
                            wrong.push(format!("something is taken out {why}"));
                        }
                        // 다시 여는 앱에서는 자판이 조합을 새로 시작한다.
                        if !silent && app != App::Restless {
                            keyboard.hand("식", Hand::Compose);
                            let text = keyboard.input.text();
                            if !text.contains("세식") || text.contains('시') {
                                wrong.push(format!("the letter is split {why} -> {text:?}"));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 말한 글이 보이기 전에 글자를 치고 버려도, 이어 친 글자가 앞에 친 글을 지우지 않는다.
#[test]
fn what_is_typed_after_taking_back_unseen_speech_does_not_replace_what_was_typed_before() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for reopens in [false, true] {
            for silent in [false, true] {
                for (letters, next, whole) in [
                    (vec![("세", Hand::Commit), ("시", Hand::Compose)], ("식", Hand::Compose), "세식"),
                    (vec![("h", Hand::Commit), ("i", Hand::Commit)], ("w", Hand::Commit), "hiw"),
                    (vec![("시", Hand::Compose)], ("식", Hand::Compose), "식"),
                ] {
                    for speaks in [false, true] {
                        let mut keyboard = Keyboard::new(app, FIELD, true, ("앞말 ", "\n뒷말"));
                        keyboard.start();
                        if reopens {
                            keyboard.input.updates.clear();
                            keyboard.reopen();
                        }
                        keyboard.next = 1;
                        keyboard.hear(&Segment { state: SegmentState::Queued, ..Segment::default() });
                        keyboard.tidy();
                        letters.iter().for_each(|(text, hand)| keyboard.hand(text, *hand));
                        if silent {
                            keyboard.input.silent = keyboard.input.now + 200;
                        }
                        take_back(&mut keyboard);
                        if speaks {
                            keyboard.finish_hand();
                            keyboard.start();
                            let (id, language) = (keyboard.next, Some("ko".to_owned()));
                            keyboard.next += 1;
                            let text = "모레".to_owned();
                            keyboard.hear(&Segment { id, text, language, ..Segment::default() });
                        } else {
                            keyboard.hand(next.0, next.1);
                        }
                        let text = keyboard.input.text();
                        let before: String = letters.iter().map(|(text, _)| *text).collect();
                        // 다시 여는 앱에서는 자판이 조합을 새로 시작한다.
                        let kept = if speaks || app == App::Restless { &before } else { whole };
                        if !text.contains(kept) || !text.contains("앞말") || !text.contains("뒷말") {
                            wrong.push(format!("{app:?} {reopens} {silent} {letters:?} {speaks}: {text:?}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 그림문자는 UTF-16으로 두 단위다. 그 뒤에서 말하고 글이 보이는 동안 글자를 쳐도 모두 제자리에 한 번씩 남는다.
#[test]
fn speech_and_letters_stay_behind_a_picture() {
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for reopens in [false, true] {
            for before in ["😀 ", "앞 😀😀 "] {
                for (letter, hand) in [("세", Hand::Commit), ("세", Hand::Compose), ("😎", Hand::Commit)] {
                    let mut keyboard = Keyboard::new(app, FIELD, true, (before, " 뒷말"));
                    keyboard.start();
                    keyboard.next = 1;
                    for (state, text) in [(SegmentState::Listening, "내일"), (SegmentState::Done, "내일은 쉬어요.")]
                    {
                        let language = Some("ko".to_owned());
                        keyboard.hear(&Segment { state, text: text.to_owned(), language, ..Segment::default() });
                        keyboard.tidy();
                        if state == SegmentState::Listening {
                            if reopens {
                                keyboard.input.loosen();
                                keyboard.input.updates.clear();
                                keyboard.reopen();
                            }
                            keyboard.hand(letter, hand);
                        }
                    }
                    let whole = format!("{before}내일은 쉬어요{letter} 뒷말");
                    assert_eq!(keyboard.input.text(), whole, "{app:?} {reopens} {letter} {hand:?}");
                }
            }
        }
    }
}

/// 밑줄이 풀린 뒤에 커서를 보이는 말과 같은 낱말의 뒤로 옮겨도, 있던 낱말은 그대로 남는다.
#[test]
fn a_word_that_was_there_stays_when_the_cursor_is_moved_behind_it() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        // 커서를 `behind`의 "내일" 뒤로 옮긴다. 마지막 것은 앞의 글이 짧고, 같은 글이 뒤에 또 있다.
        for (before, after, behind) in [
            ("내일 회의 있어요. ", "", "내일"),
            ("회의는 내일 있어요. ", "", "회의는 내일"),
            ("오늘 ", "회의는 오늘 내일 봐요", "회의는 오늘 내일"),
        ] {
            for told in [false, true] {
                for last in ["내일은 쉬어요.", "매일 쉬어요."] {
                    let mut keyboard = Keyboard::new(app, FIELD, true, (before, after));
                    keyboard.start();
                    keyboard.next = 1;
                    let hear = |keyboard: &mut Keyboard, state, text: &str| {
                        let language = Some("ko".to_owned());
                        keyboard.hear(&Segment { state, text: text.to_owned(), language, ..Segment::default() });
                        keyboard.tidy();
                    };
                    hear(&mut keyboard, SegmentState::Listening, "내일");
                    // 말한 글이 보이는 동안 입력란이 다시 열려 밑줄이 풀린다.
                    keyboard.input.loosen();
                    keyboard.input.updates.clear();
                    keyboard.reopen();
                    keyboard.touch();
                    let shown = keyboard.input.text();
                    let at = shown.find(behind).expect("the word is there") + behind.len();
                    keyboard.input.touch(shown[..at].chars().count());
                    while told && !keyboard.input.updates.is_empty() {
                        keyboard.select();
                    }
                    hear(&mut keyboard, SegmentState::Done, last);
                    let text = keyboard.input.text();
                    let whole = text.starts_with(before) && text.contains(after);
                    assert!(whole && !keyboard.input.harmed, "{app:?} {told} {last}: {text:?}");
                }
            }
        }
    }
}

/// 마이크를 켜고 말하기 전에 커서를 옮기면, 알림이 오기 전에 말해도 옮긴 자리에 최종 글까지 들어간다.
#[test]
fn speech_goes_to_where_the_cursor_was_moved_before_speaking() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for reopens in [false, true] {
            let mut keyboard = Keyboard::new(app, FIELD, true, ("네 그래요. ", ""));
            keyboard.start();
            keyboard.touch();
            keyboard.input.touch(2);
            keyboard.next = 1;
            let hear = |keyboard: &mut Keyboard, state, text: &str| {
                let language = Some("ko".to_owned());
                keyboard.hear(&Segment { state, text: text.to_owned(), language, ..Segment::default() });
                keyboard.tidy();
            };
            hear(&mut keyboard, SegmentState::Listening, "내일");
            if reopens {
                keyboard.input.loosen();
                keyboard.input.updates.clear();
                keyboard.reopen();
            }
            hear(&mut keyboard, SegmentState::Done, "내일은 쉬어요.");
            let text = keyboard.input.text();
            assert!(text.starts_with("네 내일은 쉬어요") && text.contains("그래요."), "{app:?} {reopens}: {text:?}");
        }
    }
}

/// 앱이 답하지 않아 앞의 글을 읽지 못한 채 첫 말을 넣었으면, 다시 읽었을 때 앞의 글이 달라도 최종 글을 넣는다.
#[test]
fn the_first_words_are_finished_after_an_app_that_did_not_answer() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        let mut keyboard = Keyboard::new(app, FIELD, true, ("회의는 세 시예요. ", ""));
        keyboard.start();
        keyboard.next = 1;
        keyboard.touch();
        keyboard.input.touch(0);
        keyboard.input.updates.clear();
        keyboard.input.silent = keyboard.input.now + 300;
        let states = [SegmentState::Listening, SegmentState::Queued, SegmentState::Done];
        for (state, text) in states.into_iter().zip(["내일", "내일", "내일은 쉬어요."]) {
            let language = Some("ko".to_owned());
            keyboard.hear(&Segment { state, text: text.to_owned(), language, ..Segment::default() });
            keyboard.tidy();
            keyboard.wait(400);
            if state == SegmentState::Listening {
                // 글은 그대로 두고 밑줄만 없앤 것을 앱이 알린다.
                keyboard.input.loosen();
                while !keyboard.input.updates.is_empty() {
                    keyboard.select();
                }
            }
        }
        let text = keyboard.input.text();
        assert!(text.contains("내일은 쉬어요") && text.contains("회의는 세 시예요."), "{app:?}: {text:?}");
        assert_eq!(text.matches("내일").count(), 1, "{app:?}: {text:?}");
    }
}

/// 앱이 커서 앞의 글을 짧게 주다가 길게 주어도, 커서를 옮긴 것으로 보지 않고 최종 글을 넣는다.
#[test]
fn words_are_finished_in_an_app_that_gives_more_or_less_text() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for gives in [[5, 20], [20, 5], [5, 5]] {
            for before in ["내일 회의 있어요. ", "네 그래요. "] {
                GIVES.set(usize::MAX);
                let mut keyboard = Keyboard::new(app, FIELD, true, (before, ""));
                keyboard.start();
                keyboard.next = 1;
                let hear = |keyboard: &mut Keyboard, state, text: &str| {
                    let language = Some("ko".to_owned());
                    keyboard.hear(&Segment { state, text: text.to_owned(), language, ..Segment::default() });
                    keyboard.tidy();
                };
                GIVES.set(gives[0]);
                hear(&mut keyboard, SegmentState::Listening, "내일");
                keyboard.input.loosen();
                keyboard.input.updates.clear();
                keyboard.reopen();
                GIVES.set(gives[1]);
                hear(&mut keyboard, SegmentState::Done, "내일은 쉬어요.");
                assert_eq!(
                    keyboard.input.text().trim_end_matches('.'),
                    format!("{before}내일은 쉬어요"),
                    "{app:?} {gives:?}"
                );
            }
        }
    }
    GIVES.set(usize::MAX);
}

/// 글이 바뀔 때마다 입력란을 다시 여는 앱이, 바꿀 글을 고르라는 말을 받자마자 답을 멈춰도 보이던 말이 없어지지 않는다.
#[test]
fn words_stay_when_the_app_is_stuck_while_they_are_replaced() {
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs] {
        for stall in [100, 400, 2500] {
            // 몇 번째 결과를 넣을 때 멈추는지.
            for at in 0..6 {
                let mut keyboard = Keyboard::new(app, FIELD, true, ("메모 ", ""));
                keyboard.start();
                let states = [SegmentState::Listening, SegmentState::Queued, SegmentState::Done];
                for step in 0..6 {
                    let (id, word) = (step / 3, ["가방", "나무"][step / 3]);
                    let text = [word.to_owned(), format!("{word} 사"), format!("{word} 사기.")][step % 3].clone();
                    if step == at {
                        keyboard.input.loosen();
                        keyboard.input.updates.clear();
                        keyboard.reopen();
                        keyboard.input.stalls = stall;
                    }
                    let id = i32::try_from(id).expect("a small number");
                    keyboard.next = id + 1;
                    let language = Some("ko".to_owned());
                    keyboard.hear(&Segment { id, state: states[step % 3], text, language, ..Segment::default() });
                    keyboard.tidy();
                    keyboard.wait(50);
                }
                keyboard.input.stalls = 0;
                keyboard.wait(5000);
                let text = keyboard.input.text();
                let kept = ["메모", "가방 사기", "나무 사기"].iter().all(|word| text.contains(word));
                assert!(kept, "{app:?} {stall} {at}: {text:?}");
            }
        }
    }
}

/// 글이 바뀔 때마다 입력란을 다시 여는 앱이 "삭제"를 누르는 순간 답을 멈춰도, 손으로 친 글자는 남는다. 말한 글은 남아도 된다.
#[test]
fn typed_letters_stay_when_the_app_is_stuck_while_speech_is_taken_back() {
    let mut lost = Vec::new();
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs] {
        for stall in [50, 100, 1500] {
            for reads in 0..6 {
                for late in [false, true] {
                    let mut keyboard = Keyboard::new(app, FIELD, false, ("메모 ", ""));
                    keyboard.start();
                    let hear = |keyboard: &mut Keyboard, id: i32, state, text: &str| {
                        keyboard.next = id + 1;
                        let language = Some("ko".to_owned());
                        keyboard.hear(&Segment { id, state, text: text.to_owned(), language, ..Segment::default() });
                        keyboard.wait(50);
                    };
                    hear(&mut keyboard, 0, SegmentState::Done, "가방 사기.");
                    hear(&mut keyboard, 1, SegmentState::Listening, "나무 사");
                    keyboard.hand("퓀", Hand::Commit);
                    keyboard.hand("퓁", if late { Hand::Compose } else { Hand::Commit });
                    keyboard.input.hangs = Some((reads, stall));
                    take_back(&mut keyboard);
                    keyboard.input.hangs = None;
                    keyboard.wait(5000);
                    let text = keyboard.input.text();
                    if !text.contains("퓀퓁") || !text.starts_with("메모") {
                        lost.push(format!("{app:?} {stall} {reads} {late}: {text:?}"));
                    }
                }
            }
        }
    }
    assert!(lost.is_empty(), "{} {lost:#?}", lost.len());
}

/// 모델이 열리기 전에 말하고 손으로 글자를 치면, 말한 글이 친 글자의 앞에 들어간다. 그 뒤에 한 말은 친 글자의 뒤에 들어간다.
#[test]
fn words_said_before_the_model_opened_go_before_letters_typed_meanwhile() {
    let segment = |id, state, text: &str| Segment { id, state, text: text.to_owned(), ..Segment::default() };
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs, App::Blind] {
        for composes in [false, true] {
            for said in [&["가방 사기."][..], &["가방 사기.", "나무 심기."], &[]] {
                let mut keyboard = Keyboard::new(app, FIELD, false, ("메모 ", ""));
                keyboard.start();
                keyboard.typing().hold(1000);
                keyboard.hand("퓀", Hand::Commit);
                // 글이 바뀔 때마다 입력란을 다시 여는 앱에서는 자판이 처음부터 다시 조합한다.
                let goes_on = app != App::Restless;
                if goes_on {
                    keyboard.hand("ㅍ", Hand::Compose);
                }
                for (id, text) in (0..).zip(said) {
                    keyboard.next = id + 1;
                    keyboard.hear(&segment(id, SegmentState::Listening, ""));
                    keyboard.hear(&segment(id, SegmentState::Queued, ""));
                    // 말한 글이 들어와도 조합하던 글자는 이어진다.
                    if goes_on {
                        keyboard.hand("퓁", Hand::Compose);
                    }
                    keyboard.hear(&segment(id, SegmentState::Done, text));
                    keyboard.wait(50);
                }
                keyboard.hand("퓁", if composes { Hand::Compose } else { Hand::Commit });
                let edits = keyboard.typing().let_in();
                keyboard.write(edits);
                assert!(!keyboard.typing().speaks(), "{app:?} {composes} {said:?}");
                keyboard.next = 1000;
                keyboard.hear(&segment(1000, SegmentState::Done, "다리 건너기."));
                keyboard.wait(5000);
                let text = keyboard.input.text();
                let order = ["메모", "가방 사기", "나무 심기", "퓀퓁", "다리 건너기"];
                let order = order.iter().filter(|word| {
                    !word.contains(' ') || said.iter().any(|said| said.contains(*word)) || word.starts_with("다리")
                });
                let places: Vec<_> = order.map(|word| text.find(word)).collect();
                assert!(
                    places.is_sorted() && places.iter().all(Option::is_some),
                    "{app:?} {composes} {said:?}: {text:?}"
                );
                assert_eq!(text.matches('퓁').count(), 1, "{app:?} {composes} {said:?}: {text:?}");
            }
        }
    }
}

/// 여러 줄로 바꾸다 입력란이 다시 열려 나머지를 마저 바꾸면, 마지막에 보낸 조각은 글의 끝이 아니다. 읽지 못할 때 앞의 글로 보는 글자는 바꾼 글의
/// 끝이어야 한다. 아니면 다음 말의 띄어쓰기를 그 조각의 끝 글자로 정한다.
#[test]
fn the_end_of_the_whole_text_is_known_after_the_rest_is_changed() {
    let (from, to) = ("가나\n다라\n마바", "1. 가나\n2. 다라\n3. 마바");
    let mut keyboard = Keyboard::new(App::Restless, FIELD, false, (from, ""));
    let swap = Swap { place: Place::Behind, from: from.to_owned(), to: to.to_owned(), end: None, before: None };
    keyboard.swap(&swap).expect("the field takes the text");
    assert!(keyboard.session.left.is_some(), "the rest is left: {:?}", keyboard.input.text());
    keyboard.settle_down();
    assert_eq!(keyboard.input.text(), to);
    assert_eq!(keyboard.input.tail, Some('바'));
}

/// 바꿀 글을 고른 직후에 연결이 끊겨 고른 채 남은 동안 글자를 친다. 골라진 말이 그 글자에 지워지면 안 된다.
#[test]
fn letters_typed_over_a_selection_we_left_do_not_erase_the_speech() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs] {
        for (hand, name) in [(Hand::Compose, "compose"), (Hand::Commit, "commit"), (Hand::Erase, "erase")] {
            for state in [SegmentState::Listening, SegmentState::Done] {
                // 다시 열리기 전과, 다시 열린 바로 뒤와, 한참 뒤.
                for (wait, loses) in
                    [None, Some(0), Some(100), Some(3000)].into_iter().flat_map(|wait| [(wait, false), (wait, true)])
                {
                    let mut keyboard = Keyboard::new(app, FIELD, false, ("앞말 ", ""));
                    let hear = |keyboard: &mut Keyboard, id, state, text: &str| {
                        keyboard.next = id + 1;
                        keyboard.hear(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
                        keyboard.tidy();
                    };
                    keyboard.start();
                    hear(&mut keyboard, 0, SegmentState::Listening, "룀리 저녁에");
                    // 앱이 밑줄을 풀면 골라서 바꾼다.
                    keyboard.input.loosen();
                    keyboard.input.updates.clear();
                    keyboard.reopen();
                    keyboard.wait(1000);
                    (keyboard.input.parts, keyboard.input.loses, keyboard.late) = (!loses, loses, true);
                    hear(&mut keyboard, 0, state, "룀리 아침에 봐요.");
                    assert!(keyboard.input.chosen.is_some(), "the word is left selected");
                    if wait.is_none() {
                        keyboard.hand("퓀", hand);
                    }
                    (keyboard.input.cut, keyboard.input.reopens, keyboard.late) = (false, false, false);
                    keyboard.input.loosen();
                    keyboard.input.updates.clear();
                    keyboard.reopen();
                    if let Some(wait) = wait {
                        keyboard.wait(wait);
                        keyboard.hand("퓀", hand);
                    }
                    keyboard.wait(3000);
                    hear(&mut keyboard, 1, SegmentState::Done, "룁리 밤에 가요.");
                    keyboard.wait(3000);
                    let text = keyboard.input.text();
                    let whole = text.starts_with("앞말 룀리 ") && text.matches("룀리").count() == 1;
                    if keyboard.input.wiped
                        || !whole
                        || text.matches("룁리 밤에 가").count() != 1
                        || keyboard.input.chosen.is_some()
                    {
                        wrong.push(format!("{app:?} {name} {state:?} {wait:?} loses={loses}: {text:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}

/// 말하는 도중에 사용자가 커서를 옮기거나 글을 고르거나 보냈다. 그 전에 읽은 답으로 옛 자리의 글을 바꾸거나 고른 글을 덮지 않는다.
#[test]
fn an_old_answer_is_not_used_after_the_user_moved() {
    let mut wrong = Vec::new();
    for app in [App::Plain, App::Messenger, App::Paragraphs] {
        for loosens in [false, true] {
            for (act, at, chosen) in [("move", 3, None), ("select", 2, Some(0..2)), ("send", 0, None)] {
                let mut keyboard = Keyboard::new(app, FIELD, false, ("앞말 가운데 ", ""));
                keyboard.start();
                let hear = |keyboard: &mut Keyboard, state, text: &str| {
                    keyboard.next = 1;
                    keyboard.hear(&Segment { id: 0, state, text: text.to_owned(), ..Segment::default() });
                    keyboard.tidy();
                };
                hear(&mut keyboard, SegmentState::Listening, "오늘 저녁");
                keyboard.wait(1000);
                if act == "send" {
                    keyboard.input.clear();
                } else {
                    (keyboard.input.cursor, keyboard.input.chosen) = (at, chosen.clone());
                }
                if loosens {
                    keyboard.input.underlined = None;
                }
                keyboard.input.touched = true;
                keyboard.input.tell();
                keyboard.wait(400);
                hear(&mut keyboard, SegmentState::Listening, "오늘 저녁에 봐요");
                keyboard.wait(3000);
                let text = keyboard.input.text();
                // 고른 글은 덮지 않고, 말은 원래 자리에 이어진다.
                let (expected, at) = match act {
                    "send" => ("", at),
                    "move" => ("앞말 가운데 오늘 저녁", at),
                    _ => ("앞말 가운데 오늘 저녁에 봐요", 16),
                };
                if text != expected || keyboard.input.cursor != at {
                    wrong.push(format!("{app:?} {act} {loosens}: {text:?} {}", keyboard.input.cursor));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} cases\n{}", wrong.len(), wrong.join("\n"));
}
