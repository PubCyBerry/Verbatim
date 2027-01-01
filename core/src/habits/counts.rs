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
/// 새로 세는 값이 이보다 커지면 모두 함께 나눈다.
const LARGEST: f32 = 1024.0;
/// 앱의 낱말 목록을 이만큼의 낱말을 쓴 글로 본다. 그보다 많이 쓰면 사용자가 쓴 비율이 더 무겁다.
const LISTED: f32 = 200.0;
/// 다 적은 뒤에 다음 낱말을 제안하는 가장 낮은 확률. 맞지 않는 제안이 늘 떠 있지 않게 한다.
const LIKELY: f32 = 0.1;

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
    /// 글자로 남은 뒤에 손으로 친 횟수.
    typed: u16,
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

/// 낱말을 쓴 방법. 한 입력란이나 한 받아쓰기에서 되풀이한 것을 한 번으로 세려고 나눈다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Typed,
    /// 말한 곳과 받아쓰기의 번호.
    Spoken(Source, u64),
}

/// 한 번 쓸 때 더하는 값.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Unit(f32);

impl Default for Unit {
    fn default() -> Self {
        Self(1.0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    /// 글쇠의 순서로 정렬되어 있다.
    list: Vec<Word>,
    /// `list`의 횟수를 더한 값.
    all: f32,
    /// 문장의 처음에 쓴 낱말.
    first: Vec<(String, f32)>,
    /// 지금 한 번 쓸 때 더하는 값. 쓸수록 커져서 앞에서 센 것이 상대적으로 줄어든다. 낱말마다 마지막으로 쓴 때를 적지 않아도 된다.
    unit: Unit,
    once: Once,
    /// 앱에 든 낱말 목록에서 제안하지 않을 낱말. 사용자가 제안을 길게 눌러 지운 것이다.
    hidden: Vec<String>,
    /// 기록에서 빌린 낱말. 저장하지 않는다.
    lent: Lent,
    /// 기록에서 빌리지 않을 낱말의 해시. 사용자가 제안을 길게 눌러 지운 것이다.
    barred: Vec<u64>,
    /// 이 번호의 기록까지는 빌리지 않는다. 배운 낱말을 지운 때다.
    since: u64,
    /// 이번에 보낼 글에서 적은 것. 지우고 다시 적은 것을 두 번 적은 것으로 세지 않게 한다.
    typed: Vec<u64>,
    /// 이번에 보낼 글에서 키보드로 말한 것. 말한 낱말을 지우고 다시 친 것을 두 번 쓴 것으로 세지 않게 한다.
    heard: Vec<u64>,
    /// 지금 입력란에서 적은, 앱의 목록에 없는 로마자. 글을 보낸 뒤에도 남긴다. 로그인이 실패하면 앱이 칸을 비우고 같은 비밀번호를 다시 적게 한다.
    guarded: Vec<u64>,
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
        self.guarded.clear();
    }

    /// 앱이 입력란을 비웠다. 글을 보낸 것이므로 다음에 적는 것은 다른 때에 쓴 것이다.
    pub fn send(&mut self) {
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
            Way::Spoken(Source::Keyboard, _) => {
                [&self.heard, &self.typed, &self.guarded].into_iter().any(|here| here.contains(&hash))
            }
            Way::Spoken(Source::App, _) => false,
        };
        let here = match way {
            Way::Typed if wanted == UNLISTED => &mut self.guarded,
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

    /// 낱말 하나와, 조사를 뗀 말을 한 번씩 센다. `exact`가 아니면 이미 배운 표기를 바꾸지 않는다. `previous`가 비었으면 문장의 처음이다.
    ///
    /// 낱말을 글자로 두었으면 `true`를 돌려준다.
    pub fn learn(&mut self, key: &Key, way: Way, word: &str, previous: &str, exact: bool) -> bool {
        // "공일공 일이삼사"처럼 띄어 적은 번호.
        if !learnable(word) || is_number(previous) && starts_number(word) {
            return false;
        }
        self.fade();
        let kept = self.count(key, way, word, exact);
        // "회의는"과 "회의를"이 따로 모이면 어느 것도 자주 쓴 낱말이 되지 못한다.
        let stem = split_josa(word).0;
        if stem != word && learnable(stem) {
            self.count(key, way, stem, false);
        }
        if !kept {
            return false;
        }
        let find = |counts: &Self, word: &str| Strokes::of(word).and_then(|strokes| counts.find(strokes.get()).ok());
        let Some(to) = find(self, word) else { return false };
        if previous.is_empty() {
            self.join(key, way, None, to);
        } else if let Some(from) = find(self, previous) {
            self.join(key, way, Some(from), to);
        }
        true
    }

    /// 지금부터 쓰는 것을 앞에서 쓴 것보다 조금 더 무겁게 센다.
    fn fade(&mut self) {
        self.unit.0 *= 2_f32.powf(1.0 / HALF);
        if self.unit.0 > LARGEST {
            let unit = std::mem::take(&mut self.unit).0;
            for word in &mut self.list {
                word.count /= unit;
                word.next.iter_mut().for_each(|(_, count)| *count /= unit);
            }
            self.first.iter_mut().for_each(|(_, count)| *count /= unit);
            self.all = self.list.iter().map(|word| word.count).sum();
        }
    }

    /// 낱말 하나를 한 번 쓴 것으로 센다. 글자로 두었으면 `true`를 돌려준다.
    fn count(&mut self, key: &Key, way: Way, word: &str, exact: bool) -> bool {
        let Some(strokes) = Strokes::of(word) else { return false };
        let more = self.unit.0;
        if let Ok(at) = self.find(strokes.get()) {
            self.all += more;
            let known = &mut self.list[at];
            known.count += more;
            known.typed = known.typed.saturating_add((way == Way::Typed).into());
            if exact && known.word != word && self.met(key, way, [word, ""], wanted(word)) {
                self.respell(at, word);
            }
            return true;
        }
        if !self.met(key, way, [word, ""], wanted(word)) {
            return false;
        }
        self.make_room(key);
        let at = self.find(strokes.get()).unwrap_or_else(|at| at);
        let count = f32::from(TRUSTED) * more;
        self.all += count;
        self.list.insert(at, Word { word: word.to_owned(), count, strokes: strokes.get().to_vec(), ..Word::default() });
        true
    }

    /// 낱말 `from`의 뒤나 문장의 처음에 `to`를 적었다. 방금 적은 표기가 아니라 배운 표기를 잇는다.
    fn join(&mut self, key: &Key, way: Way, from: Option<usize>, to: usize) {
        let word = std::mem::take(&mut self.list[to].word);
        let first = match from {
            // 같은 낱말을 이어 적었으면 앞의 낱말도 비어 있다.
            Some(from) if from == to => word.clone(),
            Some(from) => std::mem::take(&mut self.list[from].word),
            None => String::new(),
        };
        let unit = self.unit.0;
        let next = from.map_or(&mut self.first, |from| &mut self.list[from].next);
        if let Some((_, count)) = next.iter_mut().find(|(known, _)| *known == word) {
            *count += unit;
        } else if self.met(key, way, if from.is_some() { [&first, &word] } else { [START, &word] }, TRUSTED) {
            let next = from.map_or(&mut self.first, |from| &mut self.list[from].next);
            follow(next, &word, f32::from(TRUSTED) * unit, if from.is_some() { FOLLOWERS } else { MOST_FIRST });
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
        lent.0.retain(|(_, word)| self.barred.binary_search(&key.hash(&[word])).is_err());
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
        for (_, lent) in self.lent.0.extract_if(.., |(form, _)| form == strokes.get()) {
            let hash = key.hash(&[&lent]);
            if let Err(at) = self.barred.binary_search(&hash) {
                self.barred.insert(at, hash);
            }
        }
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

    /// `typed`로 시작하는 낱말. `typed`가 비었으면 `previous`의 다음에 쓸 낱말이다. 쓸 확률이 높은 것이 처음이다.
    pub fn suggest(&self, key: &Key, own: &Own, typed: &str, previous: &str, out: &mut Vec<Text>) {
        write(&self.likely(key, own, typed, previous, true), typed, out);
    }

    /// `listed`가 아니면 앱에 든 목록의 낱말은 넣지 않는다.
    fn likely<'a>(&'a self, key: &Key, own: &'a Own, typed: &str, previous: &str, listed: bool) -> Best<'a> {
        let mut best: Best = [(0, ""); SHOWN];
        // 문장의 처음에는 붙여넣기 버튼을 두고, 한 글자라도 적은 뒤에 제안한다.
        if typed.is_empty() && previous.is_empty() {
            return best;
        }
        let context = Context::new(self, previous);
        if typed.is_empty() {
            for (word, _) in context.next {
                let count =
                    Strokes::of(word).and_then(|s| self.find(s.get()).ok()).map_or(0.0, |at| self.list[at].count);
                let chance = context.chance(word, count, lexicon::level(word));
                if chance >= LIKELY {
                    rank(&mut best, score(chance), word);
                }
            }
            return best;
        }
        let Some(strokes) = Strokes::of(typed) else { return best };
        let start = strokes.get();
        for (form, word) in from(&own.0, start, |(form, _)| form) {
            if form.starts_with(start) && word != typed {
                let known = self.find(form).map_or(0.0, |at| self.list[at].count);
                rank(&mut best, score(context.chance(word, known + OWN * self.unit.0, None)), word);
            }
        }
        for known in from(&self.list, start, |word| &word.strokes).filter(|known| known.word != typed) {
            rank(&mut best, score(context.chance(&known.word, known.count, None)), &known.word);
        }
        // 한 번만 말해 글자로 남지 않은 낱말도 기록에 있는 동안에는 제안한다.
        for (form, word) in from(&self.lent.0, start, |(form, _)| form) {
            if word != typed && self.find(form).is_err() {
                rank(&mut best, score(context.chance(word, self.unit.0, None)), word);
            }
        }
        for (word, level) in lexicon::starting(start).filter(|_| listed) {
            let at = Strokes::of(word).and_then(|strokes| self.find(strokes.get()).ok());
            // 대소문자만 다르게 배웠으면 배운 표기로 제안한다.
            let shown = at.map_or(word, |at| self.list[at].word.as_str());
            if shown == typed || at.is_none() && self.hidden.iter().any(|hidden| hidden == word) {
                continue;
            }
            // 글자로 남지 않은 낱말도 목록에 있으면 해시로 알아본다. 한 번만 써도 다음부터 앞에 나온다.
            let count = match at {
                Some(at) => self.list[at].count,
                None if self.once.has(stage(key, [word, ""], 1)) => self.unit.0,
                None => 0.0,
            };
            rank(&mut best, score(context.chance(shown, count, Some(level))), shown);
        }
        best
    }

    /// 저장할 모양. 이어진 것에는 낱말 대신 `words`에서의 번호를 적는다.
    pub fn file(&self, key: &Key) -> File {
        let number = |word: &str| Strokes::of(word).and_then(|s| self.find(s.get()).ok()).map(|at| at as u32);
        // 소수 둘째 자리까지 적는다.
        let saved = |count: f32| (count / self.unit.0 * 100.0).round() / 100.0;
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
            typed: self.list.iter().map(|word| word.typed).collect(),
            next,
            first,
            once: [self.once.young.clone(), self.once.old.clone()],
            turned: self.once.turned,
            hidden: self.hidden.clone(),
            barred: self.barred.clone(),
            since: self.since,
        }
    }

    /// 저장한 것. `key`가 저장할 때와 다르면 해시는 버린다.
    pub fn restore(file: File, key: &Key) -> Self {
        let mut counts = Self { hidden: file.hidden, since: file.since, ..Self::default() };
        let typed = |i: usize| file.typed.get(i).copied().unwrap_or_default();
        let word = |(i, (word, count)): (usize, &(String, f32))| Some(Word { typed: typed(i), ..entry(word, *count)? });
        counts.put_list(file.words.iter().enumerate().filter_map(word).collect());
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

/// 저장해 둔 기록에 있는 낱말. 글쇠의 순서로 정렬되어 있다.
///
/// 한 번만 말한 낱말은 통계에 글자로 남기지 않지만, 받아쓴 글은 기록에 있다. 기록이 있는 동안에만 메모리에 두므로, 기록을 지우면 함께 없어진다.
#[derive(Clone, Debug, Default)]
pub struct Lent(Vec<(Vec<u8>, String)>);

impl Lent {
    pub fn of(texts: &[impl AsRef<str>]) -> Self {
        let pieces = texts.iter().flat_map(|text| text.as_ref().split_whitespace()).filter(|piece| is_plain(piece));
        let words = pieces.map(bare).flat_map(|word| [word, split_josa(word).0]);
        // 앱의 목록에 없는 로마자는 비밀번호일 수 있다.
        let words = words.filter(|word| learnable(word) && wanted(word) == TRUSTED);
        let mut list: Vec<_> =
            words.filter_map(|word| Some((Strokes::of(word)?.get().to_vec(), word.to_owned()))).collect();
        list.sort();
        list.dedup();
        Self(list)
    }
}

fn entry(word: &str, count: f32) -> Option<Word> {
    let strokes = Strokes::of(word).filter(|_| learnable(word))?.get().to_vec();
    Some(Word { word: word.to_owned(), count: usable(count), strokes, ..Word::default() })
}

/// 저장한 횟수. 상한 파일의 값이 다른 낱말의 확률까지 망치지 않게 한다.
fn usable(count: f32) -> f32 {
    if count.is_finite() { count.clamp(0.0, 1e6) } else { 0.0 }
}

/// 앞의 낱말이 정해졌을 때 낱말의 확률을 구하는 데 쓰는 것.
struct Context<'a> {
    counts: &'a Counts,
    /// 앞의 낱말 뒤에 쓴 낱말. 앞의 낱말이 없으면 문장의 처음에 쓴 낱말이다.
    next: &'a [(String, f32)],
    /// `next`의 횟수를 더한 값.
    all: f32,
}

impl<'a> Context<'a> {
    fn new(counts: &'a Counts, previous: &str) -> Self {
        let known = || Strokes::of(previous).and_then(|strokes| counts.find(strokes.get()).ok());
        let next = match previous {
            "" => &counts.first[..],
            _ => known().map_or(&[][..], |at| &counts.list[at].next),
        };
        Self { counts, next, all: next.iter().map(|(_, count)| count).sum() }
    }

    /// `word`를 쓸 확률. `count`는 쓴 횟수, `level`은 앱의 낱말 목록에 있으면 자주 쓰는 정도다.
    ///
    /// 사용자가 쓴 비율과 목록의 비율을 섞고, 앞의 낱말 뒤에 쓴 비율을 다시 섞는다. 앞의 낱말 뒤에 온 낱말이 여러 가지일수록 다음에도 다른
    /// 낱말이 올 수 있으므로 앞의 낱말을 덜 믿는다(Witten-Bell).
    fn chance(&self, word: &str, count: f32, level: Option<u8>) -> f32 {
        let unit = self.counts.unit.0;
        let korean = word.chars().next().is_some_and(|c| !c.is_ascii());
        let listed = level.map_or(0.0, |level| lexicon::share(level, korean));
        let alone = (count / unit + LISTED * listed) / (self.counts.all / unit + LISTED);
        if self.next.is_empty() {
            return alone;
        }
        let after = self.next.iter().find(|(next, _)| next == word).map_or(0.0, |(_, count)| count / unit);
        let doubt = self.next.len() as f32 + 1.0;
        (after + doubt * alone) / (self.all / unit + doubt)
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
