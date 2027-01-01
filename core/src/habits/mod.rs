//! 말하고 친 글에서 쌓는 낱말의 통계. 글은 저장하지 않고 낱말의 횟수만 센다.
//!
//! 세는 함수는 모두 [`Permit`]을 받는다. 칸과 기록을 확인해야만 만들 수 있어, 확인하지 않고 세는 코드는 컴파일되지 않는다.

#[cfg(test)]
mod compare;
mod counts;
mod file;
mod plain;

use std::sync::{Arc, Mutex, MutexGuard};

pub use counts::Lent;
use counts::{Counts, Way};
pub use file::{File, Old, Version};
pub(crate) use plain::is_plain;

use crate::{
    keyed::Key,
    keys::{Editor, Text, words::Own},
    lessons::Change,
    manner::Manner,
    record::{Record, Source},
    state::{Segment, SegmentState},
};

/// 이 글을 세어도 된다는 표시.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permit(());

impl Permit {
    /// 이 칸에 적는 글. 비밀번호, 번호, 이메일, 주소를 적는 칸과 앱이 학습이나 제안을 막은 칸이면 `None`이다.
    pub fn of(editor: &Editor) -> Option<Self> {
        editor.learns.then_some(Self(()))
    }

    /// 앱의 마이크 버튼으로 말한 글.
    pub fn said_in_app() -> Self {
        Self(())
    }
}

/// 이 칸에 적는 글에서 말투를 배워도 된다는 표시.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TalkPermit(());

impl TalkPermit {
    /// 메신저의 대화 칸이 아니거나, [`Permit`]을 얻을 수 없는 칸이면 `None`이다.
    pub fn of(editor: &Editor) -> Option<Self> {
        Permit::of(editor).filter(|_| editor.talks).map(|_| Self(()))
    }
}

/// 이 기록에서 사용자가 말한 구간. 누가 사용자인지 알 수 없으면 `None`이다.
///
/// 화자가 여럿이면 "나"로 표시한 화자의 말만 고른다. 음성 파일의 글에는 다른 사람의 말이 있을 수 있어 고르지 않는다.
pub fn own_words(record: &Record) -> Option<Vec<&Segment>> {
    if record.file.is_some() {
        return None;
    }
    let done = record.segments.iter().filter(|segment| segment.state == SegmentState::Done);
    let mut speakers = record.segments.iter().flat_map(|segment| &segment.turns).map(|turn| turn.speaker);
    let first = speakers.next();
    if speakers.all(|speaker| Some(speaker) == first) {
        return Some(done.collect());
    }
    let me = record.me()?;
    let mine = |segment: &&Segment| !segment.turns.is_empty() && segment.turns.iter().all(|turn| turn.speaker == me);
    Some(done.filter(mine).collect())
}

/// 자판, 받아쓰기, 화면이 함께 쓰는 통계.
#[derive(Clone)]
pub struct Habits(Arc<Mutex<Inner>>);

struct Inner {
    counts: Counts,
    /// 메신저에서 쓰는 말투.
    manner: Manner,
    key: Key,
    /// 저장한 뒤에 바뀌었는지 여부.
    changed: bool,
    /// 세지 않는지 여부.
    paused: bool,
    /// 더 새로운 앱이 쓴 파일이 있어 저장하지 않는지 여부.
    frozen: bool,
    /// 기록에서 빌린 차례.
    turn: u64,
}

impl Default for Habits {
    fn default() -> Self {
        Self::new(Counts::default(), Key::fresh())
    }
}

impl Habits {
    fn new(counts: Counts, key: Key) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            counts,
            manner: Manner::default(),
            key,
            changed: false,
            paused: false,
            frozen: false,
            turn: 0,
        })))
    }

    /// 저장한 통계.
    pub fn restore(mut file: File, key: Key) -> Self {
        let manner = std::mem::take(&mut file.manner);
        let habits = Self::new(Counts::restore(file, &key), key);
        habits.lock().manner = manner;
        habits
    }

    /// 옛 형식에서 옮긴 통계. 바로 저장해야 한다.
    pub fn migrate(old: Old, key: Key) -> Self {
        let habits = Self::new(Counts::migrate(old, &key), key);
        habits.touch();
        habits
    }

    /// 더 새로운 앱이 쓴 파일을 그대로 두는 빈 통계.
    pub fn frozen(key: Key) -> Self {
        let habits = Self::new(Counts::default(), key);
        habits.lock().frozen = true;
        habits
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap()
    }

    /// 바꾸던 도중에 panic이 나서 더 쓸 수 없는지 여부.
    pub fn is_broken(&self) -> bool {
        self.0.is_poisoned()
    }

    /// 받아쓴 글을 센다. `source`와 `id`는 받아쓰기를 가리키고, 한 받아쓰기에서 되풀이한 것은 한 번으로 본다. 글자로 둔 낱말을 돌려준다.
    pub fn hear(&self, _: &Permit, source: Source, id: u64, text: &str) -> Vec<String> {
        let mut inner = self.lock();
        let mut kept = Vec::new();
        if !inner.paused {
            let Inner { counts, key, changed, .. } = &mut *inner;
            counts.read(key, Way::Spoken(source, id), text, |word| kept.push(word.to_owned()));
            *changed = true;
        }
        kept
    }

    /// 손으로 적은 낱말 하나를 센다. 낱말이 든 조각이 번호나 이메일이 아닌지는 부르는 쪽이 [`is_plain`]으로 본다. 글자로 두었으면 `true`다.
    pub(crate) fn type_word(&self, _: &Permit, word: &str, previous: &str, exact: bool) -> bool {
        let mut inner = self.lock();
        if inner.paused {
            return false;
        }
        let Inner { counts, key, changed, .. } = &mut *inner;
        *changed = true;
        counts.learn(key, Way::Typed, word, previous, exact)
    }

    /// 입력란을 떠났다.
    pub(crate) fn leave(&self) {
        self.lock().counts.leave();
    }

    /// 앱이 입력란을 비웠다. 대개 글을 보낸 것이다.
    pub(crate) fn send(&self) {
        self.lock().counts.send();
    }

    /// 처음부터 끝까지 손으로 적어 보낸 글의 말투를 센다.
    pub(crate) fn type_text(&self, _: &TalkPermit, text: &str) {
        self.change_manner(|manner| manner.count(text));
    }

    /// 사용자가 받아쓴 글을 고쳤다. 말끝의 표기만 바꾼 것을 센다.
    pub fn fix_endings(&self, _: &TalkPermit, changes: &[Change]) {
        self.change_manner(|manner| changes.iter().for_each(|change| manner.fixed(&change.wrong, &change.right)));
    }

    fn change_manner(&self, change: impl FnOnce(&mut Manner)) {
        let mut inner = self.lock();
        if inner.paused {
            return;
        }
        let before = inner.manner.clone();
        change(&mut inner.manner);
        inner.changed |= inner.manner != before;
    }

    /// 배운 말투의 사본.
    pub fn manner(&self) -> Manner {
        self.lock().manner.clone()
    }

    pub fn suggest(&self, own: &Own, typed: &str, previous: &str, out: &mut Vec<Text>) {
        let inner = self.lock();
        inner.counts.suggest(&inner.key, own, typed, previous, out);
    }

    /// 낱말을 잊는다.
    pub fn forget(&self, word: &str) {
        let mut inner = self.lock();
        let Inner { counts, key, changed, .. } = &mut *inner;
        counts.forget(key, word);
        *changed = true;
    }

    /// 기록에서 빌린 낱말을 돌려준다. 기록이 바뀌었을 때 부르고, 돌려받은 차례를 [`Self::lend`]에 넘긴다.
    pub fn take_back(&self) -> u64 {
        let mut inner = self.lock();
        let Inner { counts, key, turn, .. } = &mut *inner;
        counts.lend(key, Lent::default());
        *turn += 1;
        *turn
    }

    /// 기록에 있는 낱말을 빌린다. 저장하지 않는다. 그사이에 기록이 또 바뀌었으면 버린다.
    pub fn lend(&self, turn: u64, lent: Lent) {
        let mut inner = self.lock();
        let Inner { counts, key, turn: last, .. } = &mut *inner;
        if turn == *last {
            counts.lend(key, lent);
        }
    }

    /// 이 번호보다 뒤의 기록에서만 빌린다.
    pub fn since(&self) -> u64 {
        self.lock().counts.since()
    }

    /// 모두 잊는다. 번호가 `since`까지인 기록에서는 더 빌리지 않는다. 더 새로운 앱이 쓴 파일도 덮어쓴다.
    pub fn clear(&self, since: u64) {
        let mut inner = self.lock();
        inner.counts.clear(since);
        inner.manner = Manner::default();
        // 다른 스레드가 지우기 전의 기록에서 낱말을 꺼내고 있으면, 늦게 끝나도 빌리지 않게 한다.
        inner.turn += 1;
        (inner.changed, inner.frozen) = (true, false);
    }

    /// `true`면 세지 않는다. 이미 센 것은 그대로 둔다.
    pub fn pause(&self, paused: bool) {
        self.lock().paused = paused;
    }

    pub fn is_empty(&self) -> bool {
        let inner = self.lock();
        inner.counts.is_empty() && inner.manner.is_empty()
    }

    /// 오래된 해시를 버린다. `day`는 1970년부터 센 날수다.
    pub fn turn(&self, day: u64) {
        let mut inner = self.lock();
        inner.changed |= inner.counts.turn(day);
    }

    /// 저장할 것이 바뀌었으면 돌려준다. 저장하지 못했으면 [`Self::touch`]를 부른다.
    pub fn take_changed(&self) -> Option<File> {
        let mut inner = self.lock();
        let wanted = std::mem::take(&mut inner.changed) && !inner.frozen;
        wanted.then(|| File { manner: inner.manner.clone(), ..inner.counts.file(&inner.key) })
    }

    /// 다음에 다시 저장하게 한다.
    pub fn touch(&self) {
        self.lock().changed = true;
    }
}

#[cfg(test)]
mod tests;
