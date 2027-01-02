//! 낱말과 이어진 낱말의 횟수.
//!
//! 글자로 남기는 것은 서로 다른 때에 여러 번 쓴 것뿐이다. 그 전에는 [`Key`]를 섞은 해시로만 알아본다. 한 번 이어진 낱말도 그렇게 해야, 이어진 것을
//! 따라가 한 번 쓴 문장을 되살릴 수 없다.

use std::collections::HashMap;

use super::{
    file::{File, Old, VERSION},
    plain::{is_number, leads_to_secret, learnable, spells_number, spoken_words, starts_number},
};
use crate::{
    keyed::Key,
    keys::{
        Text, hangul, lexicon,
        words::{Best, Own, SHOWN, Strokes, from, rank, write},
    },
    refine::words::split_josa,
};

/// 글자로 두는 낱말의 수. 넘으면 적게 쓴 것부터 버린다.
pub(super) const MOST: usize = 8000;
/// 가득 찼을 때 한 번에 버리는 수.
const DROPPED: usize = MOST / 8;
/// 한 낱말의 뒤에 이어지는 낱말의 수.
const FOLLOWERS: usize = 8;
/// 글자로 남기기까지 쓰는 횟수.
const TRUSTED: u8 = 2;
/// 앱의 낱말 목록에 없는 로마자 낱말을 글자로 남기기까지 쓰는 횟수. 글자로만 된 비밀번호를 일반 입력란에 두 번 적을 수 있다.
const UNLISTED: u8 = 3;
/// 사전에 있는 낱말은 이만큼 쓴 것으로 본다.
const OWN: f32 = 8.0;
/// 낱말을 이만큼 쓸 때마다 앞에서 센 횟수가 반이 된다.
const HALF: f32 = 5000.0;
/// 앱의 낱말 목록을 이만큼의 낱말을 쓴 글로 본다. 그보다 많이 쓰면 사용자가 쓴 비율이 더 무겁다.
const LISTED: f32 = 200.0;
/// 기록에서 한 낱말의 뒤에 온 것이 이보다 많으면 한 번만 온 것은 보지 않는다. 문장의 처음에 온 낱말은 수천 가지일 수 있다.
const MANY: usize = 200;

/// 문장의 처음에 쓴 낱말로 기억하는 수.
const MOST_FIRST: usize = 64;
/// 이어진 둘의 해시에서 문장의 처음을 나타내는 글. 낱말에는 이 글자가 없다.
const START: &str = "^";

/// 한 묶음에 두는 해시의 수.
const MOST_ONCE: usize = 12_000;
/// 묶음을 바꾸는 간격(일). 다시 쓰지 않은 것은 이 두 배 안에 없어진다.
const TURN: u64 = 30;
/// 한 입력란이나 한 받아쓰기에서 이미 센 것을 기억하는 수.
const MOST_HERE: usize = 4000;

#[derive(Clone, Debug, Default, PartialEq)]
struct Word {
    word: String,
    count: f32,
    next: Vec<(String, f32)>,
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

    fn has(&self, hash: u64) -> bool {
        self.young.binary_search(&hash).is_ok() || self.old.binary_search(&hash).is_ok()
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

/// 낱말을 쓴 곳. 한곳에서 되풀이한 것은 한 번으로 센다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// 키보드를 연 입력란. 말한 것과 친 것을 가리지 않는다.
    Field,
    /// 앱에서 한 받아쓰기의 번호.
    App(u64),
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    /// 글쇠의 순서로 정렬되어 있다.
    list: Vec<Word>,
    /// `list`의 횟수를 더한 값.
    all: f32,
    /// 문장의 처음에 쓴 낱말.
    first: Vec<(String, f32)>,
    once: Once,
    /// 앱에 든 낱말 목록에서 제안하지 않을 낱말. 사용자가 제안을 길게 눌러 지운 것이다.
    hidden: Vec<String>,
    /// 기록에서 빌린 낱말. 저장하지 않는다.
    lent: Lent,
    /// 기록에서 빌리지 않을 낱말의 해시. 사용자가 제안을 길게 눌러 지운 것이다.
    barred: Vec<u64>,
    /// 이 번호의 기록까지는 빌리지 않는다. 배운 낱말을 지운 때다.
    since: u64,
    /// 이번에 보낼 글에서 이미 센 것.
    sent: Vec<u64>,
    /// 지금 입력란에서 이미 센, 앱의 목록에 없는 로마자. 글을 보낸 뒤에도 남긴다. 로그인이 실패하면 앱이 칸을 비우고 같은 비밀번호를 다시 적게 한다.
    guarded: Vec<u64>,
    /// 앱에서 한 마지막 받아쓰기의 번호와 거기에서 이미 센 것.
    app: (u64, Vec<u64>),
}

impl Counts {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.once.young.is_empty() && self.once.old.is_empty() && self.hidden.is_empty()
    }

    /// 입력란을 떠났다. 같은 표기를 다음에 적으면 한 번 더 쓴 것으로 센다.
    pub fn leave(&mut self) {
        self.sent.clear();
        self.guarded.clear();
    }

    /// 앱이 입력란을 비웠다. 글을 보낸 것이므로 다음에 적는 것은 다른 때에 쓴 것이다.
    pub fn send(&mut self) {
        self.sent.clear();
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
    fn met(&mut self, key: &Key, place: Place, what: [&str; 2], wanted: u8) -> bool {
        let hash = stage(key, what, 0);
        let here = match place {
            Place::Field if wanted == UNLISTED => &mut self.guarded,
            Place::Field => &mut self.sent,
            Place::App(id) => {
                if self.app.0 != id {
                    self.app = (id, Vec::new());
                }
                &mut self.app.1
            }
        };
        if here.contains(&hash) || here.len() >= MOST_HERE {
            return false;
        }
        here.push(hash);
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

    /// 낱말 하나와, 조사를 뗀 말을 한 번씩 센다. `exact`가 아니면 이미 배운 표기를 바꾸지 않는다. `previous`가 비었으면 문장의 처음이다.
    ///
    /// 낱말을 글자로 두었으면 `true`를 돌려준다.
    pub fn learn(&mut self, key: &Key, place: Place, word: &str, previous: &str, exact: bool) -> bool {
        // "공일공 일이삼사"처럼 띄어 적은 번호.
        if !learnable(word) || is_number(previous) && starts_number(word) {
            return false;
        }
        self.fade();
        let kept = self.count(key, place, word, exact);
        // "회의는"과 "회의를"이 따로 모이면 어느 것도 자주 쓴 낱말이 되지 못한다.
        let stem = split_josa(word).0;
        if stem != word && learnable(stem) {
            self.count(key, place, stem, false);
        }
        if !kept {
            return false;
        }
        if spells_number(word) || spells_number(previous) || leads_to_secret(previous) {
            return true;
        }
        let find = |counts: &Self, word: &str| Strokes::of(word).and_then(|strokes| counts.find(strokes.get()).ok());
        let Some(to) = find(self, word) else { return false };
        if previous.is_empty() {
            self.join(key, place, None, to);
        } else if let Some(from) = find(self, previous) {
            self.join(key, place, Some(from), to);
        }
        true
    }

    /// 앞에서 센 횟수를 조금 줄여, 지금부터 쓰는 것을 더 무겁게 본다.
    fn fade(&mut self) {
        let less = 0.5_f32.powf(1.0 / HALF);
        for word in &mut self.list {
            word.count *= less;
            word.next.iter_mut().for_each(|(_, count)| *count *= less);
        }
        self.first.iter_mut().for_each(|(_, count)| *count *= less);
        self.all *= less;
    }

    /// 낱말 하나를 한 번 쓴 것으로 센다. 글자로 두었으면 `true`를 돌려준다.
    fn count(&mut self, key: &Key, place: Place, word: &str, exact: bool) -> bool {
        let Some(strokes) = Strokes::of(word) else { return false };
        if let Ok(at) = self.find(strokes.get()) {
            self.all += 1.0;
            let known = &mut self.list[at];
            known.count += 1.0;
            if exact && known.word != word && self.met(key, place, [word, ""], wanted(word)) {
                self.respell(at, word);
            }
            return true;
        }
        if !self.met(key, place, [word, ""], wanted(word)) {
            return false;
        }
        self.make_room(key);
        let at = self.find(strokes.get()).unwrap_or_else(|at| at);
        let count = f32::from(TRUSTED);
        self.all += count;
        self.list.insert(at, Word { word: word.to_owned(), count, strokes: strokes.get().to_vec(), ..Word::default() });
        true
    }

    /// 낱말 `from`의 뒤나 문장의 처음에 `to`를 적었다. 방금 적은 표기가 아니라 배운 표기를 잇는다.
    fn join(&mut self, key: &Key, place: Place, from: Option<usize>, to: usize) {
        let word = std::mem::take(&mut self.list[to].word);
        let first = match from {
            // 같은 낱말을 이어 적었으면 앞의 낱말도 비어 있다.
            Some(from) if from == to => word.clone(),
            Some(from) => std::mem::take(&mut self.list[from].word),
            None => String::new(),
        };
        let next = from.map_or(&mut self.first, |from| &mut self.list[from].next);
        if let Some((_, count)) = next.iter_mut().find(|(known, _)| *known == word) {
            *count += 1.0;
        } else if self.met(key, place, if from.is_some() { [&first, &word] } else { [START, &word] }, TRUSTED) {
            let next = from.map_or(&mut self.first, |from| &mut self.list[from].next);
            follow(next, &word, f32::from(TRUSTED), if from.is_some() { FOLLOWERS } else { MOST_FIRST });
        }
        if let Some(from) = from {
            self.list[from].word = first;
        }
        self.list[to].word = word;
    }

    /// 배운 낱말의 표기를 바꾼다. 다른 낱말에 이어지는 것도 함께 바꾼다.
    fn respell(&mut self, at: usize, word: &str) {
        let old = std::mem::replace(&mut self.list[at].word, word.to_owned());
        let all = self.list.iter_mut().flat_map(|known| &mut known.next).chain(&mut self.first);
        for (next, _) in all.filter(|(next, _)| *next == old) {
            word.clone_into(next);
        }
    }

    /// 가득 차면 적게 쓴 낱말을 한꺼번에 버린다.
    fn make_room(&mut self, key: &Key) {
        if self.list.len() < MOST {
            return;
        }
        // 횟수가 같은 낱말은 해시의 순서로 버린다. 글쇠의 순서로 버리면 앞쪽의 글자로 시작하는 낱말만 없어진다.
        let rank = |word: &Word| (word.count, key.hash(&[&word.word]));
        let order = |a: &(f32, u64), b: &(f32, u64)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        let mut ranks: Vec<_> = self.list.iter().map(rank).collect();
        let (_, &mut last, _) = ranks.select_nth_unstable_by(DROPPED, order);
        self.list.retain(|word| order(&rank(word), &last).is_ge());
        self.settle();
    }

    /// 글자로 두지 않는 낱말로 이어지는 것을 버리고, 횟수의 합을 다시 구한다.
    fn settle(&mut self) {
        let mut all: Vec<_> = self.list.iter_mut().map(|word| std::mem::take(&mut word.next)).collect();
        all.iter_mut().for_each(|next| next.retain(|(word, _)| self.is_known(word)));
        self.list.iter_mut().zip(all).for_each(|(word, next)| word.next = next);
        let mut first = std::mem::take(&mut self.first);
        first.retain(|(word, _)| self.is_known(word));
        self.first = first;
        self.all = self.list.iter().map(|word| word.count).sum();
    }

    /// 기록에서 빌린 낱말을 바꾼다.
    pub fn lend(&mut self, key: &Key, mut lent: Lent) {
        lent.retain(|(_, word)| self.barred.binary_search(&key.hash(&[word])).is_err());
        self.lent = lent;
    }

    pub fn since(&self) -> u64 {
        self.since
    }

    /// 배운 것을 모두 지운다. 번호가 `since`까지인 기록에서는 더 빌리지 않는다.
    pub fn clear(&mut self, since: u64) {
        *self = Self { since, ..Self::default() };
    }

    /// 낱말을 잊는다. 제안은 적던 글에 맞춰 대문자로 바뀌므로, 대소문자가 달라도 같은 낱말로 본다.
    pub fn forget(&mut self, key: &Key, word: &str) {
        self.drop_once(key, [word, ""]);
        let Some(strokes) = Strokes::of(word) else { return };
        let same = |other: &str| Strokes::of(other).is_some_and(|other| other.get() == strokes.get());
        self.list.retain(|known| known.strokes != strokes.get());
        self.settle();
        for (_, lent) in
            from(&self.lent.words, strokes.get(), |(form, _)| form).filter(|(form, _)| form == strokes.get())
        {
            let hash = key.hash(&[lent]);
            if let Err(at) = self.barred.binary_search(&hash) {
                self.barred.insert(at, hash);
            }
        }
        self.lent.retain(|(form, _)| form != strokes.get());
        // 앱에 든 목록은 바꿀 수 없으므로 지운 것을 따로 적어 둔다.
        let listed = lexicon::starting(strokes.get()).next().map(|(listed, _)| listed).filter(|listed| same(listed));
        if let Some(listed) = listed.filter(|listed| !self.hidden.iter().any(|hidden| hidden == listed)) {
            self.hidden.push(listed.to_owned());
        }
    }

    /// 받아쓴 글의 낱말을 모두 센다. 글자로 둔 낱말을 `kept`에 넘긴다.
    pub fn read(&mut self, key: &Key, place: Place, text: &str, mut kept: impl FnMut(&str)) {
        spoken_words(text, |word, previous| {
            if self.learn(key, place, word, previous, false) {
                kept(word);
            }
        });
    }

    /// `typed`로 시작하는 낱말. 쓸 확률이 높은 것이 처음이다.
    pub fn suggest(&self, key: &Key, own: &Own, typed: &str, previous: &str, out: &mut Vec<Text>) {
        let mut choice = Choice::new(self, key, own, typed, previous);
        choice.offer_learned();
        choice.offer_listed();
        write(&choice.best, typed, out);
    }

    /// `previous`의 다음에 쓸 낱말. 비어 있으면 문장의 처음이고, 확률이 `least`보다 낮은 것은 뺀다.
    pub fn next_words(&self, key: &Key, own: &Own, previous: &str, least: f32, out: &mut Vec<Text>) {
        let mut choice = Choice::new(self, key, own, "", previous);
        if !leads_to_secret(previous) {
            choice.offer_next(least);
        }
        write(&choice.best, "", out);
    }

    /// 저장할 모양. 이어진 것에는 낱말 대신 `words`에서의 번호를 적는다.
    pub fn file(&self, key: &Key) -> File {
        let number = |word: &str| Strokes::of(word).and_then(|s| self.find(s.get()).ok()).map(|at| at as u32);
        // 소수 둘째 자리까지 적는다.
        let saved = |count: f32| (count * 100.0).round() / 100.0;
        let mut next = Vec::new();
        for (from, word) in self.list.iter().enumerate() {
            let start = next.len();
            next.extend(word.next.iter().filter_map(|(word, count)| Some((from as u32, number(word)?, saved(*count)))));
            // 이어 쓴 차례를 남기지 않는다.
            next[start..].sort_unstable_by_key(|&(_, to, _)| to);
        }
        let mut first: Vec<_> =
            self.first.iter().filter_map(|(word, count)| Some((number(word)?, saved(*count)))).collect();
        first.sort_unstable_by_key(|&(word, _)| word);
        File {
            version: VERSION,
            check: check(key),
            words: self.list.iter().map(|word| (word.word.clone(), saved(word.count))).collect(),
            next,
            first,
            once: [self.once.young.clone(), self.once.old.clone()],
            turned: self.once.turned,
            hidden: self.hidden.clone(),
            barred: self.barred.clone(),
            since: self.since,
            manner: Default::default(),
        }
    }

    /// 저장한 것. `key`가 저장할 때와 다르면 해시는 버린다.
    pub fn restore(file: File, key: &Key) -> Self {
        let mut counts = Self { hidden: file.hidden, since: file.since, ..Self::default() };
        counts.put_list(file.words.iter().filter_map(|(word, count)| entry(word, *count)).collect());
        for (from, to, count) in file.next {
            let word = |at: u32| file.words.get(at as usize).map(|(word, _)| word);
            let (Some(from), Some(to)) = (word(from), word(to)) else { continue };
            let at = Strokes::of(from).and_then(|strokes| counts.find(strokes.get()).ok());
            if let Some(at) = at.filter(|&at| counts.list[at].next.len() < FOLLOWERS && counts.is_known(to)) {
                counts.list[at].next.push((to.clone(), usable(count)));
            }
        }
        for (word, count) in file.first.into_iter().take(MOST_FIRST) {
            let word = file.words.get(word as usize).map(|(word, _)| word).filter(|word| counts.is_known(word));
            counts.first.extend(word.map(|word| (word.clone(), usable(count))));
        }
        if file.check == check(key) {
            let [mut young, mut old] = file.once;
            [&mut young, &mut old].into_iter().for_each(|hashes| {
                hashes.sort_unstable();
                hashes.dedup();
                hashes.truncate(MOST_ONCE);
            });
            counts.barred = file.barred;
            counts.barred.sort_unstable();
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
                list.extend(entry(&known.word, known.count.into()));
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
                    counts.list[at].next.push((word, count.into()));
                }
            }
        }
        counts
    }

    fn put_list(&mut self, mut list: Vec<Word>) {
        list.sort_by(|a, b| a.strokes.cmp(&b.strokes));
        list.dedup_by(|a, b| a.strokes == b.strokes);
        self.list = list;
        self.settle();
    }
}

/// 저장해 둔 기록에 있는 낱말과 이어진 차례.
///
/// 한 번만 말한 것은 통계에 글자로 남기지 않지만, 받아쓴 글은 기록에 있다. 기록이 있는 동안에만 메모리에 두므로, 기록을 지우면 함께 없어진다.
#[derive(Clone, Debug, Default)]
pub struct Lent {
    /// 낱말의 글쇠와 글자. 글쇠의 순서로 정렬되어 있다. 아래의 번호는 여기에서의 자리다.
    words: Vec<(Vec<u8>, String)>,
    /// 번호의 순서로 정렬되어 있다.
    turns: Vec<Turn>,
}

/// 낱말 `from`의 뒤에 `to`가 온 횟수.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Turn {
    from: u32,
    to: u32,
    count: u32,
}

/// 낱말 대신 문장의 처음을 가리키는 번호.
const OPENING: u32 = u32::MAX;

impl Lent {
    pub fn of(texts: &[impl AsRef<str>]) -> Self {
        let mut pairs = HashMap::new();
        let mut words = Vec::new();
        for text in texts {
            spoken_words(text.as_ref(), |word, previous| {
                words.extend([word, split_josa(word).0]);
                if !leads_to_secret(previous) {
                    *pairs.entry((previous, word)).or_insert(0) += 1;
                }
            });
        }
        words.sort_unstable();
        words.dedup();
        let words = words.into_iter().filter(|word| lendable(word));
        let mut words: Vec<_> =
            words.filter_map(|word| Some((Strokes::of(word)?.get().to_vec(), word.to_owned()))).collect();
        words.sort_unstable();
        let mut lent = Self { words, turns: Vec::new() };
        // 빌리지 않는 낱말의 앞뒤에서는 차례가 끊긴다.
        let turn = |((from, to), count)| Some(Turn { from: lent.find(from)?, to: lent.find(to)?, count });
        let mut turns: Vec<_> = pairs.into_iter().filter_map(turn).collect();
        turns.sort_unstable();
        lent.turns = turns;
        lent
    }

    /// `keeps`가 거짓인 낱말과 거기에서 이어지는 차례를 버린다.
    fn retain(&mut self, keeps: impl Fn(&(Vec<u8>, String)) -> bool) {
        let kept = (0..).zip(&self.words).filter(|(_, word)| keeps(word)).map(|(old, _)| old);
        let places: HashMap<u32, u32> = kept.zip(0..).chain([(OPENING, OPENING)]).collect();
        if places.len() <= self.words.len() {
            let place = |number| places.get(&number).copied();
            let moved = |turn: Turn| Some(Turn { from: place(turn.from)?, to: place(turn.to)?, ..turn });
            self.turns = std::mem::take(&mut self.turns).into_iter().filter_map(moved).collect();
            self.words.retain(keeps);
        }
    }

    /// 낱말의 번호. 비어 있으면 문장의 처음이다.
    fn find(&self, word: &str) -> Option<u32> {
        if word.is_empty() {
            return Some(OPENING);
        }
        let strokes = Strokes::of(word)?;
        let at = self.words.partition_point(|(form, known)| (form.as_slice(), known.as_str()) < (strokes.get(), word));
        self.words.get(at).filter(|(_, known)| known == word).map(|_| at as u32)
    }

    /// 낱말 `previous`의 뒤에 온 것. 비어 있으면 문장의 처음이다.
    fn after(&self, previous: &str) -> &[Turn] {
        let Some(from) = self.find(previous) else { return &[] };
        let start = self.turns.partition_point(|turn| turn.from < from);
        let length = self.turns[start..].partition_point(|turn| turn.from == from);
        &self.turns[start..start + length]
    }

    /// 앞의 낱말이 같은 `turns`에서 글쇠가 `form`인 `word`의 횟수.
    fn times(&self, turns: &[Turn], form: &[u8], word: &str) -> f32 {
        let place = |turn: &Turn| {
            let (known, text) = &self.words[turn.to as usize];
            (known.as_slice(), text.as_str()).cmp(&(form, word))
        };
        turns.binary_search_by(place).map_or(0.0, |at| turns[at].count as f32)
    }
}

/// 기록에서 빌려도 되는 낱말인지 여부. 앱의 목록에 없는 로마자는 비밀번호일 수 있다.
///
/// "수", "더", "안"처럼 한 글자인 말도 빌려야 차례가 끊기지 않는다.
fn lendable(word: &str) -> bool {
    let mut letters = word.chars();
    let plain = match (letters.next(), letters.next()) {
        (Some(c), None) => hangul::is_syllable(c),
        _ => learnable(word) && wanted(word) == TRUSTED,
    };
    plain && !spells_number(word)
}

fn entry(word: &str, count: f32) -> Option<Word> {
    let strokes = Strokes::of(word).filter(|_| learnable(word))?.get().to_vec();
    Some(Word { word: word.to_owned(), count: usable(count), strokes, ..Word::default() })
}

/// 저장한 횟수. 상한 파일의 값이 다른 낱말의 확률까지 망치지 않게 한다.
fn usable(count: f32) -> f32 {
    if count.is_finite() { count.clamp(0.0, 1e6) } else { 0.0 }
}

/// 적던 글 뒤에 제안할 낱말을 고르는 일.
struct Choice<'a> {
    counts: &'a Counts,
    key: &'a Key,
    own: &'a Own,
    typed: &'a str,
    /// 앞의 낱말 뒤에 쓴 낱말. 앞의 낱말이 없으면 문장의 처음에 쓴 낱말이다.
    next: &'a [(String, f32)],
    /// 기록에서 앞의 낱말 뒤에 온 낱말.
    lent: &'a [Turn],
    /// `next`와 `lent`의 횟수를 더한 값.
    all: f32,
    best: Best<'a>,
}

impl<'a> Choice<'a> {
    fn new(counts: &'a Counts, key: &'a Key, own: &'a Own, typed: &'a str, previous: &str) -> Self {
        let known = || Strokes::of(previous).and_then(|strokes| counts.find(strokes.get()).ok());
        let next = match previous {
            "" => &counts.first[..],
            _ => known().map_or(&[][..], |at| &counts.list[at].next),
        };
        let lent = counts.lent.after(previous);
        let all = next.iter().map(|(_, count)| *count).chain(lent.iter().map(|turn| turn.count as f32)).sum();
        Self { counts, key, own, typed, next, lent, all, best: [(0, ""); SHOWN] }
    }

    /// 사용자의 사전과 배운 낱말, 기록에 있는 낱말. 한 번만 말해 글자로 남지 않은 낱말도 기록에 있는 동안에는 제안한다.
    fn offer_learned(&mut self) {
        let Some(strokes) = Strokes::of(self.typed) else { return };
        let start = strokes.get();
        let (own, lent) =
            (from(&self.own.0, start, |(form, _)| form), from(&self.counts.lent.words, start, |(form, _)| form));
        let known = from(&self.counts.list, start, |word| &word.strokes).map(|word| (&word.strokes, &word.word));
        for (form, word) in own {
            self.offer(form, word, None, 0.0);
        }
        // 한 글자인 것은 차례를 잇는 데만 쓴다. "이사"처럼 앱의 목록에도 있는 말은 [`Self::offer_listed`]가 낸다.
        let fits = |word: &str| word.chars().nth(1).is_some() && !spells_number(word);
        for (form, word) in lent.map(|(form, word)| (form, word)).chain(known).filter(|(_, word)| fits(word)) {
            self.offer(form, word, None, 0.0);
        }
    }

    /// 앱에 든 목록의 낱말.
    fn offer_listed(&mut self) {
        let Some(strokes) = Strokes::of(self.typed) else { return };
        for (word, level) in lexicon::starting(strokes.get()) {
            let Some(strokes) = Strokes::of(word) else { continue };
            let hidden = self.counts.hidden.iter().any(|hidden| hidden == word);
            if !hidden || self.counts.find(strokes.get()).is_ok() {
                self.offer(strokes.get(), word, Some(level), 0.0);
            }
        }
    }

    /// 앞의 낱말 다음에 쓸 낱말.
    fn offer_next(&mut self, least: f32) {
        for (word, _) in self.next {
            if let Some(strokes) = Strokes::of(word).filter(|_| !spells_number(word)) {
                self.offer(strokes.get(), word, lexicon::level(word), least);
            }
        }
        for turn in self.lent.iter().filter(|turn| turn.count > 1 || self.lent.len() <= MANY) {
            let (form, word) = &self.counts.lent.words[turn.to as usize];
            self.offer(form, word, lexicon::level(word), least);
        }
    }

    /// 글쇠가 `form`인 낱말을 견준다. `level`은 앱의 목록에 있으면 자주 쓰는 정도다. 확률이 `least`보다 낮으면 넣지 않는다.
    fn offer(&mut self, form: &[u8], word: &'a str, level: Option<u8>, least: f32) {
        let counts = self.counts;
        let own = from(&self.own.0, form, |(form, _)| form).any(|(own, entry)| own == form && entry == word);
        let known = counts.find(form).ok().map(|at| &counts.list[at]);
        // 대소문자만 다르게 배웠으면 배운 표기로 제안한다.
        let word = known.filter(|_| !own).map_or(word, |known| &known.word);
        // 글자로 남지 않은 낱말도 해시나 기록으로 알아본다. 한 번만 써도 다음부터 앞에 나온다.
        let once = || {
            let lent = counts.lent.words.binary_search_by(|(lent, _)| lent.as_slice().cmp(form)).is_ok();
            f32::from(lent || counts.once.has(stage(self.key, [word, ""], 1)))
        };
        let count = known.map_or_else(once, |known| known.count) + if own { OWN } else { 0.0 };
        let chance = self.chance(form, word, count, level);
        // "Me"를 적었으면 "me"는 "Me"로 바뀌어 적던 글과 같아진다.
        let capital = self.typed.starts_with(|c: char| c.is_ascii_uppercase());
        let done = word == self.typed
            || capital && word.eq_ignore_ascii_case(self.typed) && word.get(1..) == self.typed.get(1..);
        if !done && chance >= least {
            rank(&mut self.best, score(chance), word);
        }
    }

    /// `word`를 쓸 확률. `count`는 쓴 횟수다.
    ///
    /// 사용자가 쓴 비율과 목록의 비율을 섞고, 앞의 낱말 뒤에 쓴 비율을 다시 섞는다. 앞의 낱말 뒤에 온 낱말이 여러 가지일수록 다음에도 다른
    /// 낱말이 올 수 있으므로 앞의 낱말을 덜 믿는다(Witten-Bell).
    fn chance(&self, form: &[u8], word: &str, count: f32, level: Option<u8>) -> f32 {
        let korean = word.chars().next().is_some_and(|c| !c.is_ascii());
        let listed = level.map_or(0.0, |level| lexicon::share(level, korean));
        let alone = (count + LISTED * listed) / (self.counts.all + LISTED);
        let learned = self.next.iter().find(|(next, _)| next == word).map_or(0.0, |(_, count)| *count);
        let after = learned + self.counts.lent.times(self.lent, form, word);
        let doubt = (self.next.len() + self.lent.len()) as f32 + 1.0;
        (after + doubt * alone) / (self.all + doubt)
    }
}

/// 확률을 줄 세우는 정수로 바꾼다. 0보다 크면 1 이상이다.
fn score(chance: f32) -> u32 {
    (chance * 4e9) as u32 + 1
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

fn follow(next: &mut Vec<(String, f32)>, word: &str, count: f32, most: usize) {
    // 가득 차면 가장 적게 이어 쓴 것을 바꾼다.
    if next.len() >= most
        && let Some(least) = (0..next.len()).min_by(|&a, &b| next[a].1.total_cmp(&next[b].1))
    {
        next.swap_remove(least);
    }
    next.push((word.to_owned(), count));
}

#[cfg(test)]
mod tests;
