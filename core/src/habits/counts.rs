//! 낱말과 이어진 낱말의 횟수.
//!
//! 글자로 남기는 것은 서로 다른 때에 여러 번 쓴 것뿐이다. 그 전에는 [`Key`]를 섞은 해시로만 알아본다. 한 번 이어진 낱말도 그렇게 해야, 이어진 것을
//! 따라가 한 번 쓴 문장을 되살릴 수 없다.

use super::{
    file::{File, Old, VERSION},
    plain::{bare, is_number, is_plain, learnable, reads_address, starts_number},
};
use crate::{
    keyed::Key,
    keys::{
        Text, lexicon,
        words::{Best, Own, SHOWN, Strokes, from, rank, write},
    },
    record::Source,
};

/// 글자로 두는 낱말의 수. 넘으면 적게 쓴 것부터 버린다.
pub(super) const MOST: usize = 4000;
/// 가득 찼을 때 한 번에 버리는 수.
const DROPPED: usize = MOST / 8;
/// 한 낱말의 뒤에 이어지는 낱말의 수.
const FOLLOWERS: usize = 4;
/// 글자로 남기기까지 쓰는 횟수.
const TRUSTED: u8 = 2;
/// 앱의 낱말 목록에 없는 로마자 낱말을 글자로 남기기까지 쓰는 횟수. 글자로만 된 비밀번호를 일반 입력란에 두 번 적을 수 있다.
const UNLISTED: u8 = 3;
/// 사전에 있는 낱말에 더하는 점수.
const OWN: u32 = 8;
/// 앞의 낱말에 이어 적은 횟수에 곱하는 점수.
const FOLLOWED: u32 = 6;

/// 한 묶음에 두는 해시의 수.
const MOST_ONCE: usize = 12_000;
/// 묶음을 바꾸는 간격(일). 다시 쓰지 않은 것은 이 두 배 안에 없어진다.
const TURN: u64 = 30;
/// 한 입력란이나 한 받아쓰기에서 이미 센 것을 기억하는 수.
const MOST_HERE: usize = 4000;

#[derive(Clone, Debug, Default, PartialEq)]
struct Word {
    word: String,
    count: u16,
    next: Vec<(String, u16)>,
    strokes: Vec<u8>,
}

/// 아직 글자로 남기지 않은 것의 해시. 두 묶음 모두 값의 순서로 둔다. 쓴 순서로 두면 이어서 쓴 것이 드러난다.
#[derive(Clone, Debug, Default, PartialEq)]
struct Once {
    young: Vec<u64>,
    old: Vec<u64>,
    /// 묶음을 바꾼 날. 1970년부터 센 날수다.
    turned: u64,
}

impl Once {
    fn take(&mut self, hash: u64) -> bool {
        [&mut self.young, &mut self.old]
            .into_iter()
            .any(|hashes| hashes.binary_search(&hash).map(|at| hashes.remove(at)).is_ok())
    }

    fn put(&mut self, hash: u64) {
        if self.young.len() >= MOST_ONCE {
            self.old = std::mem::take(&mut self.young);
        }
        if let Err(at) = self.young.binary_search(&hash) {
            self.young.insert(at, hash);
        }
    }
}

/// 낱말을 쓴 방법. 한 입력란이나 한 받아쓰기에서 되풀이한 것을 한 번으로 세려고 나눈다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Typed,
    /// 말한 곳과 받아쓰기의 번호.
    Spoken(Source, u64),
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    /// 글쇠의 순서로 정렬되어 있다.
    list: Vec<Word>,
    once: Once,
    /// 앱에 든 낱말 목록에서 제안하지 않을 낱말. 사용자가 제안을 길게 눌러 지운 것이다.
    hidden: Vec<String>,
    /// 지금 입력란에서 적은 것. 지우고 다시 적은 비밀번호나 "horse horse" 같은 비밀번호를 두 번 적은 것으로 세지 않게 한다.
    typed: Vec<u64>,
    /// 지금 입력란에 키보드로 말한 것. 말한 낱말을 지우고 다시 친 것을 두 번 쓴 것으로 세지 않게 한다.
    heard: Vec<u64>,
    /// 앱과 음성 키보드의 마지막 받아쓰기의 번호와 거기에서 말한 것. 앱의 받아쓰기는 그사이에 키보드로 말한 뒤에도 이어 쓸 수 있어 따로 둔다.
    spoken: [(u64, Vec<u64>); 2],
}

impl Counts {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.once.young.is_empty() && self.once.old.is_empty() && self.hidden.is_empty()
    }

    /// 입력란을 떠났다. 같은 표기를 다음에 적으면 한 번 더 쓴 것으로 센다.
    pub fn leave(&mut self) {
        self.typed.clear();
        self.heard.clear();
    }

    /// 오래된 해시를 버린다. `day`는 1970년부터 센 날수다.
    pub fn turn(&mut self, day: u64) -> bool {
        let once = &mut self.once;
        // 휴대폰의 날짜를 뒤로 돌렸으면 그날부터 다시 센다.
        if once.turned == 0 || day < once.turned {
            once.turned = day;
            return false;
        }
        let passed = day - once.turned;
        if passed < TURN {
            return false;
        }
        once.old = std::mem::take(&mut once.young);
        if passed >= TURN * 2 {
            once.old.clear();
        }
        once.turned = day;
        true
    }

    fn find(&self, strokes: &[u8]) -> Result<usize, usize> {
        self.list.binary_search_by(|word| word.strokes.as_slice().cmp(strokes))
    }

    fn is_known(&self, word: &str) -> bool {
        Strokes::of(word).is_some_and(|strokes| self.find(strokes.get()).is_ok())
    }

    /// `what`을 이번까지 서로 다른 때에 `wanted`번 썼으면 해시를 지우고 `true`를, 모자라면 해시를 남기고 `false`를 돌려준다.
    fn met(&mut self, key: &Key, way: Way, what: [&str; 2], wanted: u8) -> bool {
        let hash = stage(key, what, 0);
        // 같은 입력란에서 말하고 친 것과, 잘못 받아써서 다시 말한 것은 한 번 쓴 것이다. 앱에서 말한 것은 입력란과 상관이 없다.
        let across = match way {
            Way::Typed => self.heard.contains(&hash),
            Way::Spoken(Source::Keyboard, _) => self.heard.contains(&hash) || self.typed.contains(&hash),
            Way::Spoken(Source::App, _) => false,
        };
        let here = match way {
            Way::Typed => &mut self.typed,
            Way::Spoken(source, id) => {
                let last = &mut self.spoken[source as usize];
                if last.0 != id {
                    *last = (id, Vec::new());
                }
                &mut last.1
            }
        };
        if here.contains(&hash) || here.len() >= MOST_HERE {
            return false;
        }
        here.push(hash);
        if matches!(way, Way::Spoken(Source::Keyboard, _)) && self.heard.len() < MOST_HERE {
            self.heard.push(hash);
        }
        if across {
            return false;
        }
        let before = (1..wanted).rev().find(|&times| self.once.take(stage(key, what, times))).unwrap_or(0);
        if before + 1 == wanted {
            return true;
        }
        self.once.put(stage(key, what, before + 1));
        false
    }

    fn drop_once(&mut self, key: &Key, what: [&str; 2]) {
        for times in 1..UNLISTED {
            self.once.take(stage(key, what, times));
        }
    }

    /// 낱말 하나를 센다. `exact`가 아니면 이미 배운 표기를 바꾸지 않는다.
    ///
    /// 낱말을 글자로 두었으면 `true`를 돌려준다.
    pub fn learn(&mut self, key: &Key, way: Way, word: &str, previous: &str, exact: bool) -> bool {
        // "공일공 일이삼사"처럼 띄어 적은 번호.
        if !learnable(word) || is_number(previous) && starts_number(word) {
            return false;
        }
        let Some(strokes) = Strokes::of(word) else { return false };
        let at = match self.find(strokes.get()) {
            Ok(at) => {
                self.list[at].count = self.list[at].count.saturating_add(1);
                if exact && self.list[at].word != word && self.met(key, way, [word, ""], wanted(word)) {
                    self.respell(at, word);
                }
                at
            }
            Err(_) => {
                if !self.met(key, way, [word, ""], wanted(word)) {
                    return false;
                }
                self.make_room(key);
                let at = self.find(strokes.get()).unwrap_or_else(|at| at);
                let strokes = strokes.get().to_vec();
                self.list.insert(at, Word { word: word.to_owned(), count: TRUSTED.into(), next: Vec::new(), strokes });
                at
            }
        };
        let previous = Strokes::of(previous).filter(|strokes| !strokes.get().is_empty());
        if let Some(Ok(from)) = previous.map(|strokes| self.find(strokes.get())) {
            self.join(key, way, from, at);
        }
        true
    }

    /// 낱말 `from`의 뒤에 `to`를 적었다. 방금 적은 표기가 아니라 배운 표기를 잇는다.
    fn join(&mut self, key: &Key, way: Way, from: usize, to: usize) {
        let word = std::mem::take(&mut self.list[to].word);
        // 같은 낱말을 이어 적었으면 앞의 낱말도 비어 있다.
        let first = if from == to { word.clone() } else { std::mem::take(&mut self.list[from].word) };
        if let Some((_, count)) = self.list[from].next.iter_mut().find(|(known, _)| *known == word) {
            *count = count.saturating_add(1);
        } else if self.met(key, way, [&first, &word], TRUSTED) {
            follow(&mut self.list[from].next, &word);
        }
        self.list[from].word = first;
        self.list[to].word = word;
    }

    /// 배운 낱말의 표기를 바꾼다. 다른 낱말에 이어지는 것도 함께 바꾼다.
    fn respell(&mut self, at: usize, word: &str) {
        let old = std::mem::replace(&mut self.list[at].word, word.to_owned());
        for (next, _) in self.list.iter_mut().flat_map(|known| &mut known.next).filter(|(next, _)| *next == old) {
            word.clone_into(next);
        }
    }

    /// 가득 차면 적게 쓴 낱말을 한꺼번에 버린다. 오래전에 많이 쓴 낱말이 계속 남지 않도록 횟수도 줄인다.
    fn make_room(&mut self, key: &Key) {
        if self.list.len() < MOST {
            return;
        }
        // 횟수가 같은 낱말은 해시의 순서로 버린다. 글쇠의 순서로 버리면 앞쪽의 글자로 시작하는 낱말만 없어진다.
        let rank = |word: &Word| (word.count, key.hash(&[&word.word]));
        let mut ranks: Vec<_> = self.list.iter().map(rank).collect();
        let (_, &mut last, _) = ranks.select_nth_unstable(DROPPED);
        self.list.retain(|word| rank(word) >= last);
        self.list.iter_mut().for_each(|word| word.count -= word.count / 4);
        self.drop_loose();
    }

    /// 글자로 두지 않는 낱말로 이어지는 것을 버린다.
    fn drop_loose(&mut self) {
        let mut all: Vec<_> = self.list.iter_mut().map(|word| std::mem::take(&mut word.next)).collect();
        all.iter_mut().for_each(|next| next.retain(|(word, _)| self.is_known(word)));
        self.list.iter_mut().zip(all).for_each(|(word, next)| word.next = next);
    }

    /// 낱말을 잊는다. 제안은 적던 글에 맞춰 대문자로 바뀌므로, 대소문자가 달라도 같은 낱말로 본다.
    pub fn forget(&mut self, key: &Key, word: &str) {
        self.drop_once(key, [word, ""]);
        let Some(strokes) = Strokes::of(word) else { return };
        let same = |other: &str| Strokes::of(other).is_some_and(|other| other.get() == strokes.get());
        self.list.retain(|known| known.strokes != strokes.get());
        self.list.iter_mut().for_each(|known| known.next.retain(|(next, _)| !same(next)));
        // 앱에 든 목록은 바꿀 수 없으므로 지운 것을 따로 적어 둔다.
        let listed = lexicon::starting(strokes.get()).next().map(|(listed, _)| listed).filter(|listed| same(listed));
        if let Some(listed) = listed.filter(|listed| !self.hidden.iter().any(|hidden| hidden == listed)) {
            self.hidden.push(listed.to_owned());
        }
    }

    /// 받아쓴 글의 낱말을 모두 센다. 글자로 둔 낱말을 `kept`에 넘긴다.
    pub fn read(&mut self, key: &Key, way: Way, text: &str, mut kept: impl FnMut(&str)) {
        let mut previous = "";
        let mut pieces = text.split_whitespace().peekable();
        let (mut after_number, mut after_address) = (false, false);
        while let Some(piece) = pieces.next() {
            let word = bare(piece);
            let next = pieces.peek().map_or("", |next| bare(next));
            // "이사 오구"처럼 띄어 적은 번호는 조각마다 낱말로 보일 수 있다.
            let number = is_number(word);
            let split = after_number && starts_number(word) || number && starts_number(next);
            // "hong 골뱅이 example 닷컴"은 이메일이다.
            let mark = reads_address(word);
            let address = mark || after_address || reads_address(next);
            (after_number, after_address) = (number, mark);
            if !split && !address && is_plain(piece) && self.learn(key, way, word, previous, false) {
                kept(word);
            }
            // 문장 부호 뒤의 낱말은 이어진 것으로 보지 않는다.
            previous = if piece.ends_with(word) && !address { word } else { "" };
        }
    }

    /// `typed`로 시작하는 낱말. `typed`가 비었으면 `previous`에 이어 적던 낱말이다. 가장 알맞은 것이 처음이다.
    ///
    /// 사전의 낱말과 배운 낱말이 먼저고, 남는 자리를 앱에 든 목록에서 자주 쓰는 순서로 채운다.
    pub fn suggest(&self, own: &Own, typed: &str, previous: &str, out: &mut Vec<Text>) {
        let mut best = self.known(own, typed, previous);
        self.fill(&mut best, typed);
        write(&best, typed, out);
    }

    /// 앱에 든 목록에서 남는 자리를 채운다.
    fn fill<'a>(&'a self, best: &mut Best<'a>, typed: &str) {
        let Some(strokes) = Strokes::of(typed).filter(|strokes| !strokes.get().is_empty()) else { return };
        let filled = best.iter().take_while(|(score, _)| *score > 0).count();
        if filled == SHOWN {
            return;
        }
        let same = |a: &str, b: &str| a == b || a.is_ascii() && a.eq_ignore_ascii_case(b);
        let mut listed: Best = [(0, ""); SHOWN];
        for (word, level) in lexicon::starting(strokes.get()) {
            let shown = best[..filled].iter().any(|(_, known)| same(known, word));
            if word != typed && !shown && !self.hidden.iter().any(|hidden| hidden == word) {
                rank(&mut listed, u32::from(level) + 1, word);
            }
        }
        best[filled..].copy_from_slice(&listed[..SHOWN - filled]);
    }

    /// 사전의 낱말과 배운 낱말 가운데 알맞은 것.
    fn known<'a>(&'a self, own: &'a Own, typed: &str, previous: &str) -> Best<'a> {
        let mut best: Best = [(0, ""); SHOWN];
        let previous = Strokes::of(previous).filter(|strokes| !strokes.get().is_empty());
        let next = previous.and_then(|strokes| self.find(strokes.get()).ok()).map_or(&[][..], |i| &self.list[i].next);
        if typed.is_empty() {
            next.iter().for_each(|(word, count)| rank(&mut best, (*count).into(), word));
        } else if let Some(strokes) = Strokes::of(typed) {
            let start = strokes.get();
            let after = |word: &str| next.iter().find(|(next, _)| next == word).map_or(0, |(_, count)| *count);
            for (form, word) in from(&own.0, start, |(form, _)| form) {
                if form.starts_with(start) && word != typed {
                    let known = self.find(form).map_or(0, |i| self.list[i].count);
                    rank(&mut best, OWN + u32::from(known) + FOLLOWED * u32::from(after(word)), word);
                }
            }
            for known in from(&self.list, start, |word| &word.strokes) {
                if known.word != typed {
                    let score = u32::from(known.count) + FOLLOWED * u32::from(after(&known.word));
                    rank(&mut best, score, &known.word);
                }
            }
        }
        best
    }

    /// 저장할 모양. 이어진 것에는 낱말 대신 `words`에서의 번호를 적는다.
    pub fn file(&self, key: &Key) -> File {
        let mut next = Vec::new();
        for (from, word) in self.list.iter().enumerate() {
            let start = next.len();
            next.extend(word.next.iter().filter_map(|(word, count)| {
                let to = Strokes::of(word).and_then(|strokes| self.find(strokes.get()).ok())?;
                Some((from as u32, to as u32, *count))
            }));
            // 이어 쓴 차례를 남기지 않는다.
            next[start..].sort_unstable();
        }
        File {
            version: VERSION,
            check: check(key),
            words: self.list.iter().map(|word| (word.word.clone(), word.count)).collect(),
            next,
            once: [self.once.young.clone(), self.once.old.clone()],
            turned: self.once.turned,
            hidden: self.hidden.clone(),
        }
    }

    /// 저장한 것. `key`가 저장할 때와 다르면 해시는 버린다.
    pub fn restore(file: File, key: &Key) -> Self {
        let mut counts = Self { hidden: file.hidden, ..Self::default() };
        let list: Vec<_> = file.words.iter().filter_map(|(word, count)| entry(word, *count)).collect();
        counts.put_list(list);
        for (from, to, count) in file.next {
            let word = |at: u32| file.words.get(at as usize).map(|(word, _)| word);
            let (Some(from), Some(to)) = (word(from), word(to)) else { continue };
            let at = Strokes::of(from).and_then(|strokes| counts.find(strokes.get()).ok());
            if let Some(at) = at.filter(|&at| counts.list[at].next.len() < FOLLOWERS && counts.is_known(to)) {
                counts.list[at].next.push((to.clone(), count));
            }
        }
        if file.check == check(key) {
            let [mut young, mut old] = file.once;
            [&mut young, &mut old].into_iter().for_each(|hashes| {
                hashes.sort_unstable();
                hashes.dedup();
                hashes.truncate(MOST_ONCE);
            });
            counts.once = Once { young, old, turned: file.turned };
        }
        counts
    }

    /// 옛 형식에서 옮긴다. 규칙에 어긋나게 남아 있던 것은 글자를 버린다.
    ///
    /// 받아쓴 낱말은 한 번에 2를 더했으므로 2 이하이면 한 번만 쓴 것일 수 있다. 앱의 목록에 없는 로마자 낱말은 이메일이나 링크의 조각과 가릴 수
    /// 없으므로 모두 해시로 바꾸고, 다음에 쓰면 글자로 둔다.
    pub fn migrate(old: Old, key: &Key) -> Self {
        let mut counts = Self { hidden: old.hidden, ..Self::default() };
        let mut list = Vec::new();
        for known in &old.list {
            if !learnable(&known.word) || is_part_of_address(&known.word) {
                continue;
            }
            let wanted = wanted(&known.word);
            if wanted == TRUSTED && known.count > 2 {
                list.extend(entry(&known.word, known.count));
            } else {
                counts.once.put(stage(key, [&known.word, ""], wanted - 1));
            }
        }
        counts.put_list(list);
        for known in old.list {
            let Some(at) = Strokes::of(&known.word).and_then(|strokes| counts.find(strokes.get()).ok()) else {
                continue;
            };
            for (word, count) in known.next {
                if !counts.is_known(&word) {
                    continue;
                }
                if count < TRUSTED.into() {
                    counts.once.put(stage(key, [&known.word, &word], 1));
                } else {
                    counts.list[at].next.push((word, count));
                }
            }
        }
        counts
    }

    fn put_list(&mut self, mut list: Vec<Word>) {
        list.sort_by(|a, b| a.strokes.cmp(&b.strokes));
        list.dedup_by(|a, b| a.strokes == b.strokes);
        self.list = list;
        self.drop_loose();
    }
}

fn entry(word: &str, count: u16) -> Option<Word> {
    let strokes = Strokes::of(word).filter(|_| learnable(word))?.get().to_vec();
    Some(Word { word: word.to_owned(), count: count.max(TRUSTED.into()), next: Vec::new(), strokes })
}

/// `what`을 `times`번 썼다는 해시. 낱말 하나이면 둘째가 비어 있다.
fn stage(key: &Key, [first, second]: [&str; 2], times: u8) -> u64 {
    const TIMES: [&str; UNLISTED as usize] = ["0", "1", "2"];
    key.hash(&[TIMES[usize::from(times)], first, second])
}

/// 해시를 만든 열쇠가 맞는지 확인하는 값.
fn check(key: &Key) -> u64 {
    key.hash(&["check"])
}

/// 이 낱말을 글자로 남기기까지 쓰는 횟수.
fn wanted(word: &str) -> u8 {
    let latin = word.contains(|c: char| c.is_ascii_alphabetic());
    // "Hello"는 목록의 "hello"와 같지만, "HeLLo"처럼 가운데가 대문자인 것은 비밀번호일 수 있다.
    let plain = word.chars().skip(1).all(|c| !c.is_uppercase());
    let listed = || lexicon::contains(word) || plain && lexicon::contains(&word.to_lowercase());
    if latin && !listed() { UNLISTED } else { TRUSTED }
}

/// 옛 형식에서 이메일과 링크를 잘라 남긴 조각인지 여부.
fn is_part_of_address(word: &str) -> bool {
    ["www", "http", "https", "com", "net", "org", "co", "kr"].contains(&word.to_lowercase().as_str())
}

fn follow(next: &mut Vec<(String, u16)>, word: &str) {
    if next.len() < FOLLOWERS {
        next.push((word.to_owned(), TRUSTED.into()));
    } else if let Some(least) = next.iter_mut().min_by_key(|(_, count)| *count) {
        // 오래 쓰지 않은 낱말이 자리를 계속 차지하지 않게 한다.
        if least.1 > TRUSTED.into() { least.1 -= 1 } else { *least = (word.to_owned(), TRUSTED.into()) }
    }
}

#[cfg(test)]
mod tests;
