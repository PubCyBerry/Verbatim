//! 자판이 배운 것.

use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use super::{Text, aim::Aim, emoji, words::Own};
use crate::{
    habits::{Habits, Old, Permit},
    record::Source,
};

/// 키보드를 다시 열어도 남는 것. 앱이 JSON으로 저장한다. 낱말은 [`Habits`]에 있다.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// 마지막에 쓴 글자 판이 영어인지 여부.
    pub(super) latin: bool,
    pub(super) emoji: Vec<String>,
    pub(super) aim: Aim,
    /// 전에 여기에 두던 낱말. 읽기만 하므로 저장하면 없어진다.
    #[serde(skip_serializing)]
    words: Option<Old>,
}

impl Memory {
    /// 전에 여기에 두던 낱말을 꺼낸다.
    pub fn take_words(&mut self) -> Option<Old> {
        self.words.take()
    }
}

/// [`Keys`](super::Keys)와 앱의 제어부가 함께 쓰는 [`Memory`]와 [`Habits`].
///
/// 자판이 열린 동안에도 앱에서 받아쓴 글을 배우거나 배운 낱말을 지울 수 있어, 사본을 주고받으면 한쪽의 것을 잃는다.
#[derive(Clone, Default)]
pub struct Shared {
    inner: Arc<Mutex<Inner>>,
    pub habits: Habits,
}

#[derive(Default)]
pub(super) struct Inner {
    memory: Memory,
    /// 저장한 뒤에 바뀌었는지 여부.
    changed: bool,
}

impl From<Memory> for Shared {
    fn from(memory: Memory) -> Self {
        Self::new(memory, Habits::default())
    }
}

impl Shared {
    pub fn new(mut memory: Memory, habits: Habits) -> Self {
        memory.aim.fit();
        Self { inner: Arc::new(Mutex::new(Inner { memory, changed: false })), habits }
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// 바꾸던 도중에 panic이 나서 더 쓸 수 없는지 여부.
    pub fn is_broken(&self) -> bool {
        self.inner.is_poisoned() || self.habits.is_broken()
    }

    /// 받아쓴 글에서 낱말을 배운다. `source`와 `id`는 받아쓰기를 가리킨다.
    pub fn hear(&self, permit: &Permit, source: Source, id: u64, text: &str) {
        let kept = self.habits.hear(permit, source, id, text);
        self.follow(kept.iter().map(String::as_str));
    }

    /// 손으로 적은 낱말을 배운다.
    pub(super) fn type_word(&self, permit: &Permit, word: &str, previous: &str, exact: bool) {
        if self.habits.type_word(permit, word, previous, exact) {
            self.follow([word]);
        }
    }

    /// 이어 누른 글쇠의 횟수로도 글을 짐작할 수 있으므로, 글자로 두는 낱말에서만 배운다.
    fn follow<'a>(&self, words: impl IntoIterator<Item = &'a str>) {
        let mut inner = self.lock();
        for word in words {
            inner.memory.aim.read(word);
            inner.changed = true;
        }
    }

    pub(super) fn suggest(&self, own: &Own, typed: &str, previous: &str, out: &mut Vec<Text>) {
        self.habits.suggest(own, typed, previous, out);
    }

    pub(super) fn next_words(&self, own: &Own, previous: &str, least: f32, out: &mut Vec<Text>) {
        self.habits.next_words(own, previous, least, out);
    }

    /// `true`면 손으로 적은 글도 받아쓴 글도 배우지 않는다. 이미 배운 것은 그대로 둔다.
    pub fn pause(&self, paused: bool) {
        self.habits.pause(paused);
    }

    /// 글에서 배운 것을 모두 지우고, 번호가 `since`까지인 기록에서는 낱말을 더 빌리지 않는다. 글이 아닌 최근 이모지와 손가락의 치우침은 남긴다.
    pub fn forget_words(&self, since: u64) {
        self.habits.clear(since);
        let mut inner = self.lock();
        inner.memory.aim.forget_text();
        inner.changed = true;
    }

    /// 배운 낱말이 있는지 여부.
    pub fn has_words(&self) -> bool {
        !self.habits.is_empty()
    }

    /// 저장할 것이 바뀌었으면 돌려준다. 저장하지 못했으면 [`Self::touch`]를 부른다.
    pub fn take_changed(&self) -> Option<Memory> {
        let mut inner = self.lock();
        std::mem::take(&mut inner.changed).then(|| inner.memory.clone())
    }

    /// 다음에 다시 저장하게 한다.
    pub fn touch(&self) {
        self.lock().changed = true;
    }
}

impl Inner {
    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    pub fn learn_touch(&mut self, sample: super::Sample) {
        self.memory.aim.learn(sample);
        self.changed = true;
    }

    pub fn set_latin(&mut self, latin: bool) {
        self.memory.latin = latin;
        self.changed = true;
    }

    /// 최근에 쓴 이모지의 처음에 넣는다.
    pub fn use_emoji(&mut self, emoji: &str) {
        let recent = &mut self.memory.emoji;
        match recent.iter().position(|known| known == emoji) {
            Some(i) => recent[..=i].rotate_right(1),
            None => recent.insert(0, emoji.to_owned()),
        }
        recent.truncate(emoji::RECENT);
        self.changed = true;
    }
}
