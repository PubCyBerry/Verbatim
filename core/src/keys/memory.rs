//! 자판이 배운 것.

use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use super::{Text, aim::Aim, emoji, words, words::Own, words::Words};

/// 키보드를 다시 열어도 남는 것. 앱이 JSON으로 저장한다.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// 마지막에 쓴 글자 판이 영어인지 여부.
    pub(super) latin: bool,
    pub(super) emoji: Vec<String>,
    pub(super) aim: Aim,
    pub(super) words: Words,
}

/// [`Keys`](super::Keys)와 앱의 제어부가 함께 쓰는 [`Memory`].
///
/// 자판이 열린 동안에도 앱에서 받아쓴 글을 배우거나 배운 낱말을 지울 수 있어, 사본을 주고받으면 한쪽의 것을 잃는다.
#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Inner>>);

#[derive(Default)]
pub(super) struct Inner {
    memory: Memory,
    /// 저장한 뒤에 바뀌었는지 여부.
    changed: bool,
    /// 글에서 배우지 않는지 여부.
    paused: bool,
}

impl From<Memory> for Shared {
    fn from(mut memory: Memory) -> Self {
        memory.aim.fit();
        memory.words.fit();
        Self(Arc::new(Mutex::new(Inner { memory, ..Inner::default() })))
    }
}

impl Shared {
    pub(super) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap()
    }

    /// 바꾸던 도중에 panic이 나서 더 쓸 수 없는지 여부.
    pub fn is_broken(&self) -> bool {
        self.0.is_poisoned()
    }

    /// 받아쓴 글에서 낱말을 배운다.
    pub fn learn(&self, text: &str) {
        let mut inner = self.lock();
        if !inner.paused {
            inner.memory.words.read(text);
            inner.memory.aim.read(text);
            inner.changed = true;
        }
    }

    /// `true`면 손으로 적은 글도 받아쓴 글도 배우지 않는다. 이미 배운 것은 그대로 둔다.
    pub fn pause(&self, paused: bool) {
        self.lock().paused = paused;
    }

    /// 글에서 배운 것을 모두 지운다. 글이 아닌 최근 이모지와 손가락의 치우침은 남긴다.
    pub fn forget_words(&self) {
        let mut inner = self.lock();
        inner.memory.words = Words::default();
        inner.memory.aim.forget_text();
        inner.changed = true;
    }

    /// 배운 낱말이 있는지 여부.
    pub fn has_words(&self) -> bool {
        !self.lock().memory.words.is_empty()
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

    pub fn learn_word(&mut self, word: &str, previous: &str, exact: bool) {
        if !self.paused {
            // 이어 누른 글쇠의 횟수로도 글을 짐작할 수 있으므로, 글자로 두는 낱말에서만 배운다.
            if self.memory.words.learn(word, previous, words::TYPED, exact) {
                self.memory.aim.read(word);
            }
            self.changed = true;
        }
    }

    pub fn leave(&mut self) {
        self.memory.words.leave();
    }

    pub fn learn_touch(&mut self, sample: super::Sample) {
        self.memory.aim.learn(sample);
        self.changed = true;
    }

    pub fn forget(&mut self, word: &str) {
        self.memory.words.forget(word);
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

    pub fn suggest(&self, own: &Own, typed: &str, previous: &str, out: &mut Vec<Text>) {
        self.memory.words.suggest(own, typed, previous, out);
    }
}
