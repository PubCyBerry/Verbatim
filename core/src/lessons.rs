//! 사용자가 자판으로 고친 낱말에서 배운 것. 같은 낱말을 다음에 받아쓰면 바르게 적는다.
//!
//! 고친 까닭은 물어보지 않으면 알 수 없다. 뜻을 바꾸려고 고친 것까지 배우면 맞는 글을 틀리게 바꾸므로, 소리가 비슷하고 흔한 말이 아닌 것만 보고, 같은
//! 짝을 두 번 고쳐야 쓴다. 한 번 고친 것은 글자로 남기지 않고 해시로만 둔다. 잘못 적힌 말이 한국어에 없는 말이면 잘못 들은 것이 분명하므로
//! 한 번만 고쳐도 쓴다([`is_slip`]).
//!
//! 흔한 말이나 사람의 이름으로 잘못 적힌 것은 저절로 바꾸지 않는다. 다음에는 그 말을 맞게 적은 것일 수 있다. 짝만 [`Lessons::doubts`]에 둔다.

use serde::{Deserialize, Serialize};

use crate::{
    alike,
    dictionary::{Entry, can_be_heard, is_common, is_full_name, is_title},
    english::is_unknown,
    inflect::may_inflect,
    keyed::Key,
    refine::words::split_josa,
    sound::{self, Syllable},
};

/// 배운 말의 수. 넘으면 먼저 배운 것부터 버린다.
const MOST: usize = 500;

/// 한 번만 고친 짝을 기억하는 수.
const MOST_ONCE: usize = 500;

/// 앱이 바꿨다가 되돌려진 짝을 기억하는 수.
const MOST_REJECTED: usize = 500;

/// 누르지 않고 이만큼 지나친 제안은 더 보이지 않는다.
const MOST_PASSED: u8 = 3;

/// 이보다 짧은 말은 다른 낱말일 수도 있어, 옆의 낱말까지 같은 곳에서만 고치다가 다른 낱말의 옆에서도 고치면 어디에서나 고친다.
const LONG: usize = 5;

/// 한 번에 고친 낱말이 이보다 많으면 글을 새로 쓴 것으로 본다.
const MOST_AT_ONCE: usize = 3;

/// 낱말이 이보다 많은 글은 견주지 않는다. 키보드가 멈춘다.
const MOST_SAID: usize = 300;
const MOST_SEEN: usize = 1500;

/// 말투에 따라 바뀌는 말끝의 글자.
#[rustfmt::skip]
const MANNER: [char; 40] = [
    '어', '오', '아', '야', '여', '유', '요', '용', '욤', '염', '엉', '옹', '웅', '당', '다', '댱', '네', '넹', '넴', '지', '징', '죠',
    '쥬', '쥐', '까', '깡', '나', '냐', '니', '닝', '래', '랭', '자', '장', '게', '겡', '구', '궁', '든', '듕',
];

/// 세 글자인 곳의 이름이 끝나는 글자. "대방역", "청담동", "북한산"
const PLACES: [char; 12] = ['동', '역', '구', '시', '군', '읍', '면', '리', '산', '천', '대', '고'];

/// 배운 말로 고칠 자리.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Place {
    /// 그 말만 있는 글. 옆의 낱말을 본 적이 없다.
    #[default]
    Alone,
    /// 이 해시의 낱말 옆.
    Beside(u64),
    Anywhere,
    /// 다음에는 잘못 적힌 말이 맞는 말일 수 있어 저절로 고치지 않는다. 한 번이라도 그랬으면 다른 곳에서 고쳐도 같다.
    Nowhere,
}

impl Place {
    /// 앞서 `self`에서 고친 짝을 `now`에서도 고쳤을 때의 자리. 서로 다른 낱말의 옆에서 고친 것을 봐야 어디에서나 고친다.
    fn and(self, now: Self) -> Self {
        match (self, now) {
            (Self::Nowhere, _) | (_, Self::Nowhere) => Self::Nowhere,
            (Self::Alone, now) => now,
            (known, Self::Alone) => known,
            (known, now) if known == now => known,
            _ => Self::Anywhere,
        }
    }
}

/// 배운 말 하나.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    pub wrong: String,
    pub right: String,
    #[serde(default)]
    place: Place,
}

impl Lesson {
    /// 어디에서나 고치는 말.
    pub fn new(wrong: &str, right: &str) -> Self {
        Self { wrong: wrong.to_owned(), right: right.to_owned(), place: Place::Anywhere }
    }
}

/// 한 번 고친 짝.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Once {
    pair: u64,
    place: Place,
}

/// 사용자가 고친 낱말 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub wrong: String,
    pub right: String,
    /// 옆에 있던 낱말. 조사는 뺀다. 문장이 아니라 해시로만 저장한다.
    beside: Option<String>,
    /// 뒤에 "씨"나 직함이 있어 사람을 부른 말인지 여부.
    calls: bool,
}

/// 사전의 단어일지도 모르는 말을 사용자가 앞서 어떻게 했는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Past {
    New,
    /// 그 단어로 바꾸기를 두 번 골랐다. 물어보지 않고 바꿔도 된다.
    Chosen,
    /// 바꾼 것을 되돌렸거나 제안을 거듭 지나쳤다. 바꾸지도 묻지도 않는다.
    Left,
}

/// 배운 것. 앱이 JSON으로 저장한다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lessons {
    /// 새로 배운 것부터 있다.
    list: Vec<Lesson>,
    /// 값의 차례로 있다. 고친 차례를 남기지 않는다.
    once: Vec<Once>,
    /// 두 번 고쳤지만 저절로 바꾸지 않는 짝. 새것부터 있다.
    doubts: Vec<Entry>,
    /// 앱이 스스로 바꿨는데 사용자가 되돌린 짝의 해시. 값의 차례로 있다.
    rejected: Vec<u64>,
    /// 글 전체를 되돌릴 때 함께 한 번 되돌려진 짝의 해시. 값의 차례로 있다.
    undone: Vec<u64>,
    /// 제안을 눌러 바꾼 짝의 해시. 한 번 누른 것과 두 번 누른 것이고 값의 차례로 있다.
    tapped: Vec<u64>,
    chosen: Vec<u64>,
    /// 보고도 누르지 않은 제안의 해시와 그 횟수. 값의 차례로 있다.
    passed: Vec<(u64, u8)>,
    /// 해시를 만든 열쇠를 알아보는 값.
    check: u64,
}

impl Lessons {
    pub fn list(&self) -> &[Lesson] {
        &self.list
    }

    /// 두 번 고쳤지만, 잘못 적힌 말이 흔한 말이거나 사람의 이름이어서 저절로 바꾸지 않는 짝. 사전의 모양이지만 사전에 넣으면 안 된다.
    ///
    /// 음성 모델이 자신 없어 하는 곳에서 문맥을 보고 고를 후보로만 쓴다.
    pub fn doubts(&self) -> &[Entry] {
        &self.doubts
    }

    /// 한 번 고친 것도 없는지 여부.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
            && self.once.is_empty()
            && self.doubts.is_empty()
            && self.rejected.is_empty()
            && self.undone.is_empty()
            && self.tapped.is_empty()
            && self.chosen.is_empty()
            && self.passed.is_empty()
    }

    /// 저장한 것을 읽은 뒤에 부른다. 다른 열쇠로 만든 해시는 알아볼 수 없으므로 버린다. 새 휴대폰으로 옮기면 열쇠가 바뀐다.
    pub fn unlock(mut self, key: &Key) -> Self {
        let check = key.hash(&["lessons"]);
        if self.check != check {
            self.once.clear();
            self.rejected.clear();
            self.undone.clear();
            self.tapped.clear();
            self.chosen.clear();
            self.passed.clear();
            self.list.retain(|lesson| !matches!(lesson.place, Place::Beside(_)));
            self.check = check;
        }
        self
    }

    /// 고친 낱말을 배운다. 바뀐 것이 있으면 `true`다. `known`은 사용자의 사전이다.
    ///
    /// 배운 말로 적힌 것을 원래의 말로 되돌렸으면 잊는다.
    pub fn note(&mut self, change: &Change, known: &[Entry], key: &Key) -> bool {
        let Change { wrong, right, .. } = change;
        let count = self.list.len();
        self.list.retain(|lesson| lesson.right != *wrong || !reads_alike(&lesson.wrong, right));
        if self.list.len() != count {
            return true;
        }
        if !is_misheard(wrong, right) {
            return false;
        }
        let doubtful = change.calls || is_doubtful(wrong, right);
        if !doubtful && !can_be_heard(known, right, wrong) || doubtful && !(is_single(wrong) && is_single(right)) {
            return false;
        }
        let slip = !doubtful && is_slip(wrong, right);
        let short = !slip && wrong.chars().filter(|c| !c.is_whitespace()).count() < LONG;
        let place = match &change.beside {
            _ if doubtful => Place::Nowhere,
            _ if !short => Place::Anywhere,
            Some(word) => Place::Beside(hash(key, &[word])),
            None => Place::Alone,
        };
        let known = self.list.iter().position(|lesson| lesson.wrong == *wrong && lesson.right == *right);
        if let Some(at) = known {
            let before = self.list[at].place;
            self.list[at].place = before.and(place);
            if doubtful {
                // 배운 뒤에 사람의 이름인 것을 알았다.
                self.list.remove(at);
                self.doubt(wrong, right);
            }
            return doubtful || self.list[at].place != before;
        }
        if self.doubts.iter().any(|entry| entry.word == *right && entry.heard.contains(wrong)) {
            return false;
        }
        let pair = hash(key, &[wrong, right]);
        let place = match self.once.binary_search_by_key(&pair, |once| once.pair) {
            Ok(at) => self.once.remove(at).place.and(place),
            // 되돌린 적이 있는 짝은 두 번 고쳐야 다시 배운다.
            Err(_) if slip && !self.is_disputed(wrong, right, key) => place,
            Err(_) => {
                if self.once.len() >= MOST_ONCE {
                    // 오래된 것을 알 수 없으므로 아무것이나 버린다.
                    self.once.remove((pair % MOST_ONCE as u64) as usize);
                }
                let at = self.once.partition_point(|once| once.pair < pair);
                self.once.insert(at, Once { pair, place });
                return true;
            }
        };
        if place == Place::Nowhere {
            self.doubt(wrong, right);
            return true;
        }
        // 되돌린 짝은 배웠어도 쓰지 않으므로, 다시 배우면 되돌린 것을 잊는다.
        if let Ok(at) = self.rejected.binary_search(&swap(wrong, right, key)) {
            self.rejected.remove(at);
        }
        // 같은 말을 이번에는 다르게 고쳤다. 나중에 고친 것이 맞다.
        self.list.retain(|lesson| lesson.wrong != *wrong);
        self.list.insert(0, Lesson { wrong: wrong.clone(), right: right.clone(), place });
        self.list.truncate(MOST);
        true
    }

    /// 앱이 `wrong`을 `right`로 바꾼 것을 사용자가 되돌렸다. 새로 적었으면 `true`다. 글자는 남기지 않는다.
    ///
    /// 사용자가 두 번 골라서 바꾸던 짝이면 다시 제안으로 돌린다. 비슷한 이름의 두 사람을 모두 아는 사람이 한쪽으로 굳지 않게 한다.
    pub fn reject(&mut self, wrong: &str, right: &str, key: &Key) -> bool {
        self.untap(swap(wrong, right, key)) || remember(&mut self.rejected, swap(wrong, right, key))
    }

    /// 앱이 바꾼 낱말이 든 글을 사용자가 통째로 되돌렸다. `pairs`는 바꾸기 전의 말과 바꾼 말이다. 새로 적었으면 `true`다.
    ///
    /// 다른 것이 마음에 들지 않아 되돌렸을 수 있으므로, 같은 짝이 다른 글에서 두 번 되돌려졌을 때 [`Self::reject`]와 같이 적는다.
    pub fn undo(&mut self, pairs: &[(String, String)], key: &Key) -> bool {
        let mut pairs: Vec<u64> = pairs.iter().map(|(wrong, right)| swap(wrong, right, key)).collect();
        pairs.sort_unstable();
        pairs.dedup();
        pairs.retain(|pair| self.rejected.binary_search(pair).is_err());
        let count = pairs.len();
        pairs.retain(|pair| !self.untap(*pair));
        let untapped = pairs.len() < count;
        for &pair in &pairs {
            if let Ok(at) = self.undone.binary_search(&pair) {
                self.undone.remove(at);
                remember(&mut self.rejected, pair);
            } else {
                remember(&mut self.undone, pair);
            }
        }
        untapped || !pairs.is_empty()
    }

    /// 사용자가 제안을 눌러 바꾼 것을 되돌렸다. 누른 수를 처음부터 다시 센다. 여러 곳을 하나씩 되돌려도 다시 제안한다.
    pub fn put_back(&mut self, wrong: &str, right: &str, key: &Key) -> bool {
        self.untap(swap(wrong, right, key))
    }

    /// 눌러서 바꾼 것을 처음부터 다시 센다. 누른 적이 없으면 `false`다.
    fn untap(&mut self, pair: u64) -> bool {
        let forget = |list: &mut Vec<u64>| list.binary_search(&pair).is_ok_and(|at| list.remove(at) == pair);
        forget(&mut self.tapped) || forget(&mut self.chosen)
    }

    /// 사전의 단어일지도 모른다는 제안을 눌러 `wrong`을 `right`로 바꿨다. 같은 짝을 두 번 누르면 [`Past::Chosen`]이 된다.
    pub fn tap(&mut self, wrong: &str, right: &str, key: &Key) -> bool {
        let pair = swap(wrong, right, key);
        self.passed.retain(|(passed, _)| *passed != pair);
        if self.chosen.binary_search(&pair).is_ok() {
            return false;
        }
        match self.tapped.binary_search(&pair) {
            Ok(at) => {
                self.tapped.remove(at);
                remember(&mut self.chosen, pair)
            }
            Err(_) => remember(&mut self.tapped, pair),
        }
    }

    /// 제안을 보고도 누르지 않았다. 달라진 것이 있으면 `true`다.
    pub fn pass(&mut self, wrong: &str, right: &str, key: &Key) -> bool {
        let pair = swap(wrong, right, key);
        match self.passed.binary_search_by_key(&pair, |(passed, _)| *passed) {
            Ok(at) if self.passed[at].1 >= MOST_PASSED => return false,
            Ok(at) => self.passed[at].1 += 1,
            Err(at) => {
                self.passed.insert(at, (pair, 1));
                if self.passed.len() > MOST_REJECTED {
                    // 오래된 것을 알 수 없으므로 방금 적은 것이 아닌 아무것이나 버린다.
                    let last = self.passed.len() - 1;
                    let other = (pair % last as u64) as usize;
                    self.passed.remove(if other == at { last } else { other });
                }
            }
        }
        true
    }

    /// 지나친 제안을 처음부터 다시 센다. 사전을 고쳤을 때 부른다.
    pub fn forget_passed(&mut self) -> bool {
        !std::mem::take(&mut self.passed).is_empty()
    }

    /// 이 짝을 앞서 어떻게 했는지.
    pub fn past(&self, wrong: &str, right: &str, key: &Key) -> Past {
        let pair = swap(wrong, right, key);
        let passed = self.passed.binary_search_by_key(&pair, |(passed, _)| *passed);
        match () {
            () if self.rejected.binary_search(&pair).is_ok() => Past::Left,
            () if self.chosen.binary_search(&pair).is_ok() => Past::Chosen,
            () if passed.is_ok_and(|at| self.passed[at].1 >= MOST_PASSED) => Past::Left,
            () => Past::New,
        }
    }

    /// 이 짝을 바꿨다가 되돌려진 적이 있는지 여부. 앱이 스스로 바꾸기 전에 본다.
    pub fn is_rejected(&self, wrong: &str, right: &str, key: &Key) -> bool {
        self.rejected.binary_search(&swap(wrong, right, key)).is_ok()
    }

    /// 이 짝을 어느 쪽으로든 바꿨다가 되돌린 적이 있는지 여부.
    fn is_disputed(&self, wrong: &str, right: &str, key: &Key) -> bool {
        self.is_rejected(wrong, right, key) || self.is_rejected(right, wrong, key)
    }

    fn doubt(&mut self, wrong: &str, right: &str) {
        let known = self.doubts.iter().position(|entry| entry.word == right).map(|at| self.doubts.remove(at));
        let mut entry = known.unwrap_or_else(|| Entry { word: right.to_owned(), heard: Vec::new() });
        entry.heard.insert(0, wrong.to_owned());
        self.doubts.insert(0, entry);
        self.doubts.truncate(MOST);
    }

    /// `text`에서 바르게 적을, 배운 말. 사전의 단어처럼 쓴다. 옆의 낱말이 같아야 하는 것은 `text`에 그런 곳이 있을 때만 넣는다.
    ///
    /// 사용자가 사전에 직접 넣은 것이 먼저다.
    pub fn entries(&self, text: &str, known: &[Entry], key: &Key) -> Vec<Entry> {
        let fits = |lesson: &&Lesson| {
            let here = || match lesson.place {
                Place::Anywhere => true,
                Place::Beside(beside) => stands_beside(text, &lesson.wrong, beside, key),
                Place::Alone => stands_alone(text, &lesson.wrong),
                Place::Nowhere => false,
            };
            can_be_heard(known, &lesson.right, &lesson.wrong) && text.contains(&*lesson.wrong) && here()
        };
        let entry = |lesson: &Lesson| Entry { word: lesson.right.clone(), heard: vec![lesson.wrong.clone()] };
        self.list.iter().filter(fits).map(entry).collect()
    }

    pub fn forget(&mut self, wrong: &str, right: &str) {
        self.list.retain(|lesson| lesson.wrong != wrong || lesson.right != right);
    }

    /// 지운 것을 되돌린다.
    pub fn restore(&mut self, lesson: Lesson) {
        self.list.retain(|other| other.wrong != lesson.wrong);
        self.list.insert(0, lesson);
    }

    pub fn clear(&mut self) {
        *self = Self { check: self.check, ..Self::default() };
    }
}

/// 값의 차례로 있는 `list`에 `pair`를 넣는다. 이미 있으면 `false`다.
fn remember(list: &mut Vec<u64>, pair: u64) -> bool {
    let Err(at) = list.binary_search(&pair) else { return false };
    list.insert(at, pair);
    if list.len() > MOST_REJECTED {
        // 오래된 것을 알 수 없으므로 방금 적은 것이 아닌 아무것이나 버린다.
        let last = list.len() - 1;
        let other = (pair % last as u64) as usize;
        list.remove(if other == at { last } else { other });
    }
    true
}

/// 열쇠를 함께 쓰는 다른 통계와 값이 겹치지 않게 이름을 앞에 넣는다.
fn hash(key: &Key, parts: &[&str]) -> u64 {
    key.hash(&[&["lesson"], parts].concat())
}

/// 앱이 바꾼 짝의 해시. 뒤의 조사와 말끝이 달라도 같은 짝이 되게, 두 말의 끝에서 같은 글자를 두 글자가 남을 때까지 뺀다.
fn swap(wrong: &str, right: &str, key: &Key) -> u64 {
    let (mut wrong, mut right) = (wrong.trim(), right.trim());
    let shorter = |word: &str| word.char_indices().next_back().filter(|(at, _)| *at > 0);
    let long = |word: &str| word.chars().nth(2).is_some();
    while let (Some((a, from)), Some((b, to))) = (shorter(wrong), shorter(right))
        && from == to
        && long(wrong)
        && long(right)
    {
        (wrong, right) = (&wrong[..a], &right[..b]);
    }
    key.hash(&["swap", wrong, right])
}

/// `wrong`이 나온 곳의 옆에 해시가 `beside`인 낱말이 있는지 여부.
fn stands_beside(text: &str, wrong: &str, beside: u64, key: &Key) -> bool {
    text.match_indices(wrong).any(|(start, _)| {
        let (before, after) = (&text[..start], &text[start + wrong.len()..]);
        // 뒤에 붙은 조사는 옆의 낱말이 아니다.
        let after = after.split_once(char::is_whitespace).map_or("", |(_, after)| after);
        let sides = [before.split_whitespace().next_back(), after.split_whitespace().next()];
        sides.into_iter().flatten().filter_map(stem).any(|word| hash(key, &[&word]) == beside)
    })
}

/// `text`가 `wrong`과 조사뿐인지 여부.
fn stands_alone(text: &str, wrong: &str) -> bool {
    let words = |text: &str| text.split_whitespace().filter_map(stem).collect::<Vec<_>>();
    words(text) == words(wrong)
}

/// 앞뒤의 부호와 조사를 뺀 낱말. 남는 것이 없으면 `None`이다.
fn stem(word: &str) -> Option<String> {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    let (stem, _) = split_josa(word);
    (!stem.is_empty()).then(|| stem.to_owned())
}

/// `wrong`이 `right`를 잘못 들은 것으로 볼 만한지 여부.
fn is_misheard(wrong: &str, right: &str) -> bool {
    /// 이름이나 용어 하나로 볼 수 있는 가장 긴 길이(글자).
    const LONGEST: usize = 20;
    let sized = |word: &str| (2..=LONGEST).contains(&word.chars().count());
    // 숫자가 든 말은 번호일 수 있어 배우지 않는다.
    let plain = |word: &str| !word.chars().any(char::is_numeric);
    [wrong, right].into_iter().all(|word| sized(word) && plain(word))
        && !is_manner(wrong, right)
        && reads_alike(wrong, right)
}

/// 잘못 들은 것이 분명해 한 번만 고쳐도 배울 만한지 여부. `wrong`이 아는 말도 그 활용도 아니고, `right`와 글자 수가 같고 소리가 아주 비슷하다.
///
/// 글자 수가 다르면 고치다가 만 것일 수 있다.
fn is_slip(wrong: &str, right: &str) -> bool {
    let count = wrong.chars().count();
    let sounds = || sound::read(wrong.chars()).zip(sound::read(right.chars()));
    count >= 3
        && count == right.chars().count()
        && sounds().is_some_and(|(a, b)| sound::distance(&a, &b) <= alike::limits(count).1)
        && !wrong.ends_with(MANNER)
        // 곳의 이름은 목록에 없고 서로 비슷하다. 만날 곳을 "내방역"에서 "대방역"으로 바꾼 것일 수 있다.
        && !(count == 3 && wrong.ends_with(PLACES))
        && is_unknown(wrong)
        && !may_inflect(wrong)
}

/// 다음에는 `wrong`이 맞는 말일 수 있어 저절로 바꾸면 안 되는지 여부. "김민수"를 "김민서"로 고쳤어도 김민수라는 사람이 따로 있을 수 있다.
fn is_doubtful(wrong: &str, right: &str) -> bool {
    let letters: String = wrong.split_whitespace().collect();
    // 영어로 고친 것은 다른 사람의 이름으로 바뀌는 일이 아니다. "지라"를 "Jira"로 고친 것이다.
    let hangul = right.chars().any(|c| ('가'..='힣').contains(&c));
    is_common(&letters) || hangul && is_full_name(&letters)
}

fn is_single(word: &str) -> bool {
    !word.contains(char::is_whitespace)
}

/// 말끝을 바꾼 것인지 여부. "수고했어"와 "수고했오"는 둘 다 맞게 들은 것이고 말투가 다르다.
fn is_manner(wrong: &str, right: &str) -> bool {
    let split =
        |word: &str| word.chars().next_back().map(|last| (word[..word.len() - last.len_utf8()].to_owned(), last));
    let (Some((a, from)), Some((b, to))) = (split(wrong), split(right)) else { return false };
    let ends = |c| MANNER.contains(&c);
    // "먹어요"와 "먹었어요"는 때가 다른 말이다.
    if [from, to].into_iter().all(|last| "요다".contains(last)) {
        return true;
    }
    // "했어"와 "했어용"처럼 글자를 덧붙인 것도 같다.
    a == b && ends(from) && ends(to) || wrong == b && ends(to) && ends(from) || right == a && ends(from) && ends(to)
}

/// 두 말의 소리가 비슷한지 여부. 영어로 고친 것은 그 낱말을 한글로 적은 것과 견준다.
fn reads_alike(a: &str, b: &str) -> bool {
    let letters = |word: &str| word.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let (a, b) = (letters(a), letters(b));
    let hangul = |word: &str| sound::read(word.chars());
    match (hangul(&a), hangul(&b)) {
        (Some(first), Some(second)) => near(&first, &second),
        (Some(_), None) => sounds_like(&a, &b),
        (None, Some(_)) => sounds_like(&b, &a),
        (None, None) => {
            let (a, b) = (a.to_lowercase(), b.to_lowercase());
            let length = a.chars().count().max(b.chars().count());
            apart(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>()) * 3 <= length
        }
    }
}

fn near(a: &[Syllable], b: &[Syllable]) -> bool {
    a.len().abs_diff(b.len()) <= 1 && sound::distance(a, b) <= alike::limits(a.len().max(b.len())).0
}

/// 한글로 적은 `hangul`이 로마자로 적은 `latin`을 읽은 것으로 볼 만한지 여부.
fn sounds_like(hangul: &str, latin: &str) -> bool {
    /// 자음 셋에 하나까지 다를 수 있다.
    const ALIKE: f32 = 0.66;
    if !latin.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let named = sound::read_letters(latin).zip(sound::read(hangul.chars()));
    named.is_some_and(|(a, b)| near(&a, &b))
        || sound::count_consonants(latin) > 1 && sound::consonants_alike(hangul, latin) >= ALIKE
}

/// 하나를 바꾸거나 넣거나 빼서 같게 만드는 가장 적은 수.
fn apart<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, from) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (at, to) in b.iter().enumerate() {
            let changed = before + usize::from(from != to);
            before = row[at + 1];
            row[at + 1] = changed.min(row[at] + 1).min(before + 1);
        }
    }
    row[b.len()]
}

/// 낱말 하나와 글에서의 자리.
fn words(text: &str) -> Vec<(usize, &str)> {
    text.split_whitespace().map(|word| (word.as_ptr() as usize - text.as_ptr() as usize, word)).collect()
}

/// 받아쓴 글 `said`와 지금 입력란에 있는 글 `seen`을 견줘, 사용자가 고친 낱말을 찾는다.
///
/// `seen`에는 앞에 있던 글과 뒤에 친 글도 있다. 낱말의 반을 넘게 바꿨으면 고친 것이 아니라 새로 쓴 것으로 본다.
pub fn changes(said: &str, seen: &str) -> Vec<Change> {
    let (old, new) = (words(said), words(seen));
    if old.is_empty() || new.is_empty() || old.len() > MOST_SAID || new.len() > MOST_SEEN {
        return Vec::new();
    }
    let kept = matched(&old, &new);
    if kept.is_empty() && new.len() > old.len() + 1 || kept.len() * 2 < old.len().saturating_sub(2) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let ends = kept.iter().copied().chain([(old.len(), new.len())]);
    let (mut a, mut b) = (0, 0);
    for (i, (to_a, to_b)) in ends.enumerate() {
        let (from, to) = (a..to_a, b..to_b);
        (a, b) = (to_a + 1, to_b + 1);
        // 앞과 뒤가 그대로인 낱말에 막히지 않은 쪽에는 받아쓰지 않은 글이 이어져 있을 수 있다.
        let (first, last) = (i == 0, i == kept.len());
        if from.is_empty() || to.is_empty() {
            continue;
        }
        let Some(to) = fit(&old[from.clone()], &new[to.clone()], first, last)
            .map(|part| to.start + part.start..to.start + part.end)
        else {
            continue;
        };
        let start = old[from.start].0;
        let end = old[from.end - 1].0 + old[from.end - 1].1.len();
        let put = new[to].iter().map(|(_, word)| *word).collect::<Vec<_>>().join(" ");
        // 받아쓴 글의 끝에 글자를 이어 친 것은 고친 것이 아니다. "했다" 뒤에 "고"를 쳤다.
        if from.end == old.len() && put.starts_with(said[start..end].trim_end_matches(|c: char| !c.is_alphanumeric())) {
            continue;
        }
        let Some((wrong, right)) = alike::pair(said, start..end, &put) else { continue };
        let side = |at: Option<usize>| at.and_then(|at| old.get(at)).and_then(|(_, word)| stem(word));
        let next = side(Some(from.end));
        let calls = next.as_deref().is_some_and(is_title);
        let beside = next.or_else(|| side(from.start.checked_sub(1)));
        found.push(Change { wrong, right, beside, calls });
    }
    if found.len() > MOST_AT_ONCE { Vec::new() } else { found }
}

/// `new`에서 `old`를 고친 것으로 볼 부분. 앞이나 뒤가 열려 있으면 소리가 가장 가까운 만큼만 본다.
fn fit(old: &[(usize, &str)], new: &[(usize, &str)], first: bool, last: bool) -> Option<std::ops::Range<usize>> {
    let whole = 0..new.len();
    let (open_front, open_back) = (first && new.len() > old.len(), last && new.len() > old.len());
    if !open_front && !open_back {
        return Some(whole);
    }
    let join = |part: &[(usize, &str)]| part.iter().flat_map(|(_, word)| word.chars()).collect::<Vec<_>>();
    let was = join(old);
    let heard = sound::read(was.iter().copied());
    let far = |part: &std::ops::Range<usize>| {
        let now = join(&new[part.clone()]);
        let read = sound::read(now.iter().copied());
        heard.as_ref().zip(read).map_or(apart(&was, &now) as u32 * sound::MISSING, |(a, b)| sound::distance(a, &b))
    };
    let sizes = (1..=old.len() + 1).filter(|size| *size <= new.len());
    // 앞뒤가 모두 열려 있으면 한 낱말만 넘친 것이다.
    let parts = sizes.flat_map(|size| {
        let front = (open_back || !open_front).then_some(0..size);
        let back = open_front.then_some(new.len() - size..new.len());
        front.into_iter().chain(back)
    });
    parts.min_by_key(far)
}

/// 그대로 남은 낱말의 짝. 차례대로 있다.
fn matched(old: &[(usize, &str)], new: &[(usize, &str)]) -> Vec<(usize, usize)> {
    let width = new.len() + 1;
    // 이어진 낱말을 먼저 잇는다. "그"나 "네"가 앞의 글에도 있을 수 있다.
    let mut best = vec![0_u32; (old.len() + 1) * width];
    let score = |best: &[u32], i: usize, j: usize| {
        let next = i + 1 < old.len() && j + 1 < new.len() && old[i + 1].1 == new[j + 1].1;
        best[(i + 1) * width + j + 1] + 4 + u32::from(next)
    };
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            let skip = best[(i + 1) * width + j].max(best[i * width + j + 1]);
            let same = if old[i].1 == new[j].1 { score(&best, i, j) } else { 0 };
            best[i * width + j] = skip.max(same);
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, Vec::new());
    while i < old.len() && j < new.len() {
        let here = best[i * width + j];
        // 같은 점수이면 뒤의 것을 고른다. 받아쓴 글은 커서에 가깝다.
        if best[i * width + j + 1] == here {
            j += 1;
        } else if best[(i + 1) * width + j] == here {
            i += 1;
        } else {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictionary;

    fn fixed(said: &str, seen: &str) -> Vec<(String, String)> {
        changes(said, seen).into_iter().map(|change| (change.wrong, change.right)).collect()
    }

    fn pair(wrong: &str, right: &str) -> Vec<(String, String)> {
        vec![(wrong.to_owned(), right.to_owned())]
    }

    fn key() -> Key {
        Key::from_bytes(&[7; Key::LEN]).unwrap()
    }

    fn put(lessons: &Lessons, text: &str) -> String {
        dictionary::correct(text, &[], &lessons.entries(text, &[], &key())).map_or(text.to_owned(), |(text, _)| text)
    }

    /// 받아쓴 글을 고친 뒤의 모습으로 배운다.
    fn teach(lessons: &mut Lessons, said: &str, seen: &str) {
        for change in changes(said, seen) {
            lessons.note(&change, &[], &key());
        }
    }

    #[test]
    fn a_changed_word_is_found_wherever_it_is() {
        let said = "이번 입행 축제는 토요일이에요.";
        // 앞에 있던 글과 뒤에 친 글이 있어도 같다.
        for around in [("", ""), ("안녕하세요. 그 ", ""), ("", " 같이 가요"), ("그럼 이번 주는 ", " 이번 주예요")]
        {
            let seen = format!("{}이번 이펭 축제는 토요일이에요.{}", around.0, around.1);
            assert_eq!(fixed(said, &seen), pair("입행", "이펭"), "{seen}");
        }
        assert_eq!(fixed("입행 축제는 토요일", "이펭 축제는 토요일"), pair("입행", "이펭"));
        assert_eq!(fixed("이번에는 가운누리에서", "이번에는 가온누리에서"), pair("가운누리", "가온누리"));
        // 낱말 하나만 받아썼다.
        assert_eq!(fixed("가운누리", "가온누리"), pair("가운누리", "가온누리"));
        assert_eq!(fixed("가운누리", "가온누리 회의"), pair("가운누리", "가온누리"));
        // 붙이거나 띄어 적었다.
        assert_eq!(fixed("오늘 가운 누리 회의", "오늘 가온누리 회의"), pair("가운 누리", "가온누리"));
        // 가운데로 돌아가 놓친 글자를 넣었다.
        assert_eq!(fixed("제미나로 물어봐", "제미나이로 물어봐"), pair("제미나", "제미나이"));
        assert_eq!(fixed("제미나로 물어봐", "제미나이 로 물어봐"), pair("제미나", "제미나이"));
        assert_eq!(fixed("쿠버네티 배포하자", "쿠버네티스 배포하자"), pair("쿠버네티", "쿠버네티스"));
        // 고친 곳이 둘이다.
        assert_eq!(
            fixed("오늘 가운누리 회의는 입행 축제 얘기예요", "오늘 가온누리 회의는 이펭 축제 얘기예요"),
            [pair("가운누리", "가온누리"), pair("입행", "이펭")].concat()
        );
    }

    #[test]
    fn what_was_added_or_rewritten_is_not_a_changed_word() {
        for (said, seen) in [
            ("오늘 회의해요", "오늘 회의해요"),
            ("오늘 회의해요", "오늘 다섯 시에 회의해요"),
            ("오늘 다섯 시에 회의해요", "오늘 회의해요"),
            ("퇴근", "퇴근..."),
            // 말한 뒤에 이어 쳤다.
            ("오늘 했다", "오늘 했다고"),
            ("오늘 했다.", "오늘 했다고 들었어"),
            ("어제 갔는데", "어제 갔는데요"),
            ("취소했다", "취소했다뇨"),
            ("이건 클로드", "이건 클로드가 했어"),
            ("테슬라", "그리고 테슬라는"),
            ("오늘 회의해요", ""),
            ("오늘 회의가 있어서 조금 늦을 것 같아요", "미안 먼저 저녁 먹고 있어"),
            ("내일 세 시에 만나요", "내일 네 시에 만나요"),
            ("내일 3시에 만나요", "내일 4시에 만나요"),
        ] {
            assert_eq!(fixed(said, seen), [], "{said} / {seen}");
        }
    }

    #[test]
    fn only_a_word_that_sounds_alike_was_misheard() {
        for (wrong, right) in [
            ("입행", "이펭"),
            ("가운누리", "가온누리"),
            ("헥사곤", "Hexagon"),
            ("에이피아이", "API"),
            ("버버팀", "Verbatim"),
            ("컨플루언스", "Confluence"),
            ("쿠버네티스", "Kubernetes"),
            ("Verbatin", "Verbatim"),
        ] {
            assert!(is_misheard(wrong, right), "{wrong} {right}");
        }
        assert!(reads_alike("랭킹", "Ranking") && reads_alike("서버", "Server"));
        for (wrong, right) in [
            // 뜻을 바꾼 것.
            ("가온누리", "한빛나라"),
            ("김민정", "박서준"),
            ("헥사곤", "Android"),
            // 때와 말투.
            ("먹어요", "먹었어요"),
            ("갑니다", "갔습니다"),
            ("못가요", "못 가요"),
            ("수고했어", "수고했오"),
            ("수고했어", "수고했어용"),
            ("고마워요", "고마워용"),
            // 번호.
            ("에이십이", "A12"),
            ("코드7741", "코드7742"),
            ("이", "리"),
        ] {
            assert!(!is_misheard(wrong, right), "{wrong} {right}");
        }
    }

    #[test]
    fn a_word_fixed_twice_is_written_right_from_then_on() {
        let mut lessons = Lessons::default();
        teach(&mut lessons, "오늘 가운누리 회의", "오늘 가온누리 회의");
        assert_eq!(put(&lessons, "가운누리에서 봐요"), "가운누리에서 봐요");
        // 한 번 고친 것은 글자로 남지 않는다.
        assert!(!serde_json::to_string(&lessons).unwrap().contains("누리"));
        teach(&mut lessons, "내일은 가운누리로 가요", "내일은 가온누리로 가요");
        assert_eq!(put(&lessons, "가운누리에서 봐요"), "가온누리에서 봐요");
        let read: Lessons = serde_json::from_str(&serde_json::to_string(&lessons).unwrap()).unwrap();
        assert_eq!(read, lessons);
    }

    #[test]
    fn a_word_that_does_not_exist_is_written_right_after_one_fix() {
        for (wrong, right, [first, next]) in [
            ("탈모드", "탈무드", ["를", "가"]),
            ("신용음악개론", "실용음악개론", ["을", "이"]),
            ("파라마조프", "카라마조프", ["를", "는"]),
            ("파우스드", "파우스트", ["", "에서"]),
        ] {
            // 조사가 달라도 같은 말이다.
            let mut lessons = Lessons::default();
            teach(&mut lessons, &format!("어제 {wrong}{first} 읽었어"), &format!("어제 {right}{first} 읽었어"));
            assert_eq!(put(&lessons, &format!("내일은 {wrong}{next} 필요해")), format!("내일은 {right}{next} 필요해"));
            assert_eq!(lessons.once, [], "{wrong}");
        }
    }

    #[test]
    fn a_word_that_may_be_right_is_not_learned_from_one_fix() {
        for (wrong, right) in [
            // 생각이 바뀌어 다른 말로 바꿨다.
            ("사과", "배"),
            ("회의록", "회의실"),
            ("내일은", "모레는"),
            ("올리면", "내리면"),
            ("내방역", "대방역"),
            ("청담동", "정담동"),
            // 실제로 있는 말로 잘못 적혔다.
            ("탈모들", "탈무드"),
            ("들려줬어", "돌려줬어"),
            ("올리므로", "열리므로"),
            ("돌아가셨", "돌아가서"),
            // 말투와 이름.
            ("들어용", "들어요"),
            ("먹었노", "먹었누"),
            ("그랬슈", "그랬수"),
            ("김민사", "김민서"),
            ("김민수", "김민서"),
            // 고치다가 말았다.
            ("파라마조프", "파라마조"),
            ("탈모드", "탈무"),
            // 짧은 말은 다른 낱말일 수 있다.
            ("입행", "이펭"),
            // 영어로 고친 것은 적는 버릇일 수 있다.
            ("쿠버네티스", "Kubernetes"),
        ] {
            let mut lessons = Lessons::default();
            teach(&mut lessons, &format!("오늘 {wrong} 얘기했지"), &format!("오늘 {right} 얘기했지"));
            assert_eq!(lessons.list(), [], "{wrong} {right}");
        }
    }

    #[test]
    fn what_was_turned_back_is_learned_again_only_after_two_fixes() {
        let mut lessons = Lessons::default();
        // 앱은 되돌린 짝도 함께 적는다.
        let turn = |lessons: &mut Lessons, next: &str| {
            teach(lessons, &format!("오늘 탈무드 {next}"), &format!("오늘 탈모드 {next}"));
            lessons.reject("탈모드", "탈무드", &key());
        };
        let fix = |lessons: &mut Lessons, next: &str| {
            teach(lessons, &format!("오늘 탈모드 {next}"), &format!("오늘 탈무드 {next}"));
        };
        fix(&mut lessons, "읽었어");
        turn(&mut lessons, "읽었어");
        assert_eq!(lessons.list(), []);
        // 거꾸로도 한 번에 배우지 않는다.
        turn(&mut lessons, "빌렸어");
        assert_eq!(lessons.list(), []);
        fix(&mut lessons, "빌렸어");
        assert_eq!(lessons.list(), []);
        fix(&mut lessons, "샀어");
        assert_eq!(lessons.list().len(), 1);
        assert!(!lessons.is_rejected("탈모드", "탈무드", &key()), "what is learned again is used");
    }

    #[test]
    fn a_short_word_is_fixed_beside_the_same_word_until_it_is_fixed_elsewhere() {
        let mut lessons = Lessons::default();
        for _ in 0..2 {
            teach(&mut lessons, "이번 입행 축제는 토요일", "이번 이펭 축제는 토요일");
        }
        assert_eq!(put(&lessons, "입행 축제에 가요"), "이펭 축제에 가요");
        assert_eq!(put(&lessons, "입행 동기들과 봐요"), "입행 동기들과 봐요");
        assert!(!serde_json::to_string(&lessons).unwrap().contains("축제"), "only the changed words are kept");
        teach(&mut lessons, "올해 입행 공연이 좋았어요", "올해 이펭 공연이 좋았어요");
        assert_eq!(put(&lessons, "입행 등불을 봐요"), "이펭 등불을 봐요");
    }

    #[test]
    fn what_is_turned_back_is_forgotten() {
        let mut lessons = Lessons::default();
        for said in ["오늘 가운누리 회의", "내일 가운누리 공연"] {
            teach(&mut lessons, said, &said.replace("가운", "가온"));
        }
        assert_eq!(put(&lessons, "가운누리에서 봐요"), "가온누리에서 봐요");
        teach(&mut lessons, "가온누리에서 봐요", "가운누리에서 봐요");
        lessons.reject("가운누리", "가온누리", &key());
        assert_eq!((lessons.list().len(), put(&lessons, "가운누리에서 봐요")), (0, "가운누리에서 봐요".to_owned()));
        // 되돌린 것은 거꾸로 배우지 않는다.
        teach(&mut lessons, "가온누리에서 만나요", "가운누리에서 만나요");
        assert_eq!(put(&lessons, "가온누리로 가요"), "가온누리로 가요");
    }

    #[test]
    fn the_words_the_user_listed_come_first() {
        let mut lessons = Lessons::default();
        let known = [Entry { word: "가운누리".to_owned(), heard: Vec::new() }];
        for change in changes("오늘 가운누리 회의", "오늘 가온누리 회의") {
            assert!(!lessons.note(&change, &known, &key()));
        }
        for said in ["오늘 가운누리 회의", "내일 가운누리 공연"] {
            teach(&mut lessons, said, &said.replace("가운", "가온"));
        }
        assert_eq!(lessons.entries("가운누리에서", &known, &key()), []);
        // 지우고 되돌린다.
        let lesson = lessons.list()[0].clone();
        lessons.forget("가운누리", "가온누리");
        assert_eq!(put(&lessons, "가운누리에서"), "가운누리에서");
        lessons.restore(lesson);
        assert_eq!(put(&lessons, "가운누리에서"), "가온누리에서");
    }

    #[test]
    fn a_common_word_or_a_name_is_only_kept_as_a_doubt() {
        let mut lessons = Lessons::default();
        for (wrong, right) in [("김민수", "김민서"), ("결제", "결재"), ("결재", "결제")] {
            for said in [format!("오늘 {wrong} 얘기"), format!("내일 {wrong} 준비")] {
                teach(&mut lessons, &said, &said.replace(wrong, right));
                assert_eq!(put(&lessons, &said), said);
            }
        }
        assert!(lessons.list().is_empty());
        let doubt = |word: &str, heard: &str| Entry { word: word.to_owned(), heard: vec![heard.to_owned()] };
        assert_eq!(lessons.doubts(), [doubt("결제", "결재"), doubt("결재", "결제"), doubt("김민서", "김민수")]);
        // 이미 있는 짝을 또 고쳐도 그대로고, 다르게 적힌 것은 함께 모은다.
        teach(&mut lessons, "모레 김민수 준비", "모레 김민서 준비");
        for said in ["오늘 김민사 얘기", "내일 김민사 준비"] {
            teach(&mut lessons, said, &said.replace("김민사", "김민서"));
        }
        assert_eq!(lessons.doubts()[0].heard, ["김민사", "김민수"]);
        lessons.clear();
        assert!(lessons.is_empty());
    }

    #[test]
    fn a_word_fixed_alone_is_not_fixed_everywhere() {
        let mut lessons = Lessons::default();
        for _ in 0..2 {
            teach(&mut lessons, "입행", "이펭");
        }
        assert_eq!(put(&lessons, "입행."), "이펭.");
        assert_eq!(put(&lessons, "입행 동기들과 봐요"), "입행 동기들과 봐요");
        // 옆의 낱말을 본 뒤로는 그 옆에서 고치고, 다른 낱말도 보면 어디에서나 고친다.
        teach(&mut lessons, "입행 축제", "이펭 축제");
        assert_eq!(put(&lessons, "입행 축제"), "이펭 축제");
        assert_eq!(put(&lessons, "입행 동기들과 봐요"), "입행 동기들과 봐요");
        teach(&mut lessons, "입행", "이펭");
        assert_eq!(put(&lessons, "입행 동기들과 봐요"), "입행 동기들과 봐요");
        teach(&mut lessons, "올해 입행 공연이 좋았어요", "올해 이펭 공연이 좋았어요");
        assert_eq!(put(&lessons, "입행 동기들과 봐요"), "이펭 동기들과 봐요");
    }

    #[test]
    fn hashes_of_another_key_are_thrown_away() {
        let mut lessons = Lessons::default().unlock(&key());
        for said in ["입행 축제에 가요", "다음 입행 축제", "오늘 가운누리 회의", "내일 가운누리 공연", "헥사곤 얘기"]
        {
            let seen = said.replace("입행", "이펭").replace("가운", "가온").replace("헥사곤", "Hexagon");
            teach(&mut lessons, said, &seen);
        }
        assert_eq!((lessons.list().len(), lessons.once.len()), (2, 1));
        assert_eq!(lessons.clone().unlock(&key()), lessons);
        let moved = lessons.unlock(&Key::from_bytes(&[8; Key::LEN]).unwrap());
        assert_eq!((moved.list().len(), moved.once.len()), (1, 0));
        assert_eq!(moved.list()[0].right, "가온누리");
    }

    #[test]
    fn what_was_fixed_once_does_not_tell_its_order() {
        let mut lessons = Lessons::default();
        for number in 0..MOST_ONCE + 20 {
            let tail = |at: usize| char::from_u32('각' as u32 + (at * 28) as u32).unwrap();
            let wrong = format!("헥사곤{}{}", tail(number / 300), tail(number % 300));
            let change = Change { right: wrong.replace("헥사곤", "헥사"), wrong, beside: None, calls: false };
            assert!(lessons.note(&change, &[], &key()));
        }
        assert_eq!(lessons.once.len(), MOST_ONCE);
        assert!(lessons.once.is_sorted_by_key(|once| once.pair));
    }

    #[test]
    fn the_name_of_a_person_is_only_kept_as_a_doubt() {
        let texts = |name: &str, right: &str, around: [&str; 2]| {
            around.map(|text| (text.replace("{}", name), text.replace("{}", right)))
        };
        let called = [
            ("서연", "서현", ["오늘 {} 씨 와요", "내일 {} 씨는 쉬어요"]),
            ("지훈", "지운", ["{} 님께 보냈어요", "{} 팀장님께 물어봐요"]),
            ("서연씨", "서현씨", ["오늘 {} 와요", "내일 {} 쉬어요"]),
            // 한 번은 부르고 한 번은 부르지 않았다. 차례가 바뀌어도 같다.
            ("유진", "우진", ["오늘 {} 씨 와요", "내일 {} 차례예요"]),
            ("다은", "다운", ["내일 {} 차례예요", "오늘 {} 씨 와요"]),
            // 성까지 있는 이름.
            ("남궁민수", "남궁민서", ["오늘 {} 얘기", "내일 {} 준비"]),
            ("김민", "김빈", ["오늘 {} 얘기", "내일 {} 준비"]),
            ("김민수네", "김민서네", ["오늘 {} 가요", "내일 {} 모여요"]),
        ];
        for (name, right, around) in called {
            let mut lessons = Lessons::default();
            for (said, seen) in texts(name, right, around) {
                teach(&mut lessons, &said, &seen);
            }
            assert!(lessons.list().is_empty(), "{name}");
            assert_eq!(lessons.doubts().len(), 1, "{name}");
            assert_eq!(put(&lessons, &format!("그런데 {name} 씨 와요")), format!("그런데 {name} 씨 와요"));
        }
        // 영어로 적는 용어는 첫 글자가 성이어도 배운다. 사람을 부른 것이면 배우지 않는다.
        for (after, learned) in [(" 얘기", 1), (" 씨 얘기", 0)] {
            let mut lessons = Lessons::default();
            for day in ["오늘", "내일"] {
                teach(&mut lessons, &format!("{day} 피그마{after}"), &format!("{day} Figma{after}"));
            }
            assert_eq!(lessons.list().len(), learned, "{after}");
        }
        // 이름인 줄 모르고 배웠어도, 부르는 것을 보면 그만둔다.
        let mut lessons = Lessons::default();
        for (said, seen) in texts("다은", "다운", ["오늘 {} 차례예요", "내일 {} 생일이에요"]) {
            teach(&mut lessons, &said, &seen);
        }
        assert_eq!(lessons.list().len(), 1);
        teach(&mut lessons, "모레 다은 씨 와요", "모레 다운 씨 와요");
        assert_eq!((lessons.list().len(), lessons.doubts().len()), (0, 1));
    }

    #[test]
    fn a_swap_turned_back_is_remembered_without_its_letters() {
        let mut lessons = Lessons::default().unlock(&key());
        assert!(!lessons.is_rejected("소티라서", "소띠라서", &key()));
        assert!(lessons.reject("소티라서", "소띠라서", &key()) && !lessons.is_empty());
        // 조사와 말끝이 달라도 같은 짝이다.
        for (wrong, right) in [("소티", "소띠"), ("소티는", "소띠는"), ("소티예요", "소띠예요")] {
            assert!(lessons.is_rejected(wrong, right, &key()), "{wrong}");
            assert!(!lessons.reject(wrong, right, &key()));
        }
        // 거꾸로 바꾼 것과 다른 짝은 아니다.
        for (wrong, right) in [("소띠", "소티"), ("소티", "소리"), ("호티", "호띠")] {
            assert!(!lessons.is_rejected(wrong, right, &key()), "{wrong} {right}");
        }
        assert!(serde_json::to_string(&lessons).unwrap().is_ascii());
        // 열쇠가 바뀌면 알아볼 수 없고, 지우면 모두 잊는다.
        assert!(lessons.clone().unlock(&Key::from_bytes(&[8; Key::LEN]).unwrap()).is_empty());
        lessons.clear();
        assert!(lessons.is_empty());
        for number in 0..MOST_REJECTED + 20 {
            let pair = (format!("{number}가"), format!("{number}나"));
            assert!(lessons.reject(&pair.0, &pair.1, &key()) && lessons.is_rejected(&pair.0, &pair.1, &key()));
        }
        assert!(lessons.rejected.len() == MOST_REJECTED && lessons.rejected.is_sorted());
    }

    #[test]
    fn a_pair_undone_with_the_whole_text_is_rejected_the_second_time() {
        let mut lessons = Lessons::default().unlock(&key());
        let pair = |wrong: &str, right: &str| (wrong.to_owned(), right.to_owned());
        let rejected = |lessons: &Lessons| lessons.is_rejected("커스터머", "customer", &key());
        assert!(!lessons.undo(&[], &key()));
        // 한 글에 두 번 있어도 한 번 되돌린 것이다.
        let both = [pair("커스터머", "customer"), pair("커스터머가", "customer가"), pair("유저", "user")];
        assert!(lessons.undo(&both, &key()) && !rejected(&lessons) && !lessons.is_empty());
        let saved = serde_json::to_string(&lessons).unwrap();
        assert!(!saved.contains("customer") && !saved.contains("커스터머"));
        let mut lessons = serde_json::from_str::<Lessons>(&saved).unwrap().unlock(&key());
        assert!(lessons.undo(&[pair("커스터머를", "customer를")], &key()) && rejected(&lessons));
        assert!(!lessons.is_rejected("유저", "user", &key()));
        // 이미 적은 짝은 더 적지 않는다.
        assert!(!lessons.undo(&[pair("커스터머", "customer")], &key()));
        lessons.clear();
        assert!(lessons.is_empty() && !rejected(&lessons));
    }

    #[test]
    fn a_suggestion_tapped_twice_is_chosen_until_it_is_taken_back() {
        let mut lessons = Lessons::default().unlock(&key());
        let past = |lessons: &Lessons| lessons.past("김민수는", "김민서는", &key());
        assert!(lessons.tap("김민수", "김민서", &key()) && past(&lessons) == Past::New && !lessons.is_empty());
        assert!(lessons.tap("김민수가", "김민서가", &key()) && past(&lessons) == Past::Chosen);
        assert_eq!(lessons.past("김민사", "김민서", &key()), Past::New);
        assert!(!lessons.tap("김민수", "김민서", &key()));
        // 한 번이라도 되돌리면 다시 제안이 된다. 그다음에도 되돌릴 때까지 센 것은 남지 않는다.
        for whole in [false, true] {
            let pair = ("김민수".to_owned(), "김민서".to_owned());
            assert!(if whole { lessons.undo(&[pair], &key()) } else { lessons.reject(&pair.0, &pair.1, &key()) });
            assert!(past(&lessons) == Past::New && lessons.is_empty());
            lessons.tap("김민수", "김민서", &key());
            assert_eq!(past(&lessons), Past::New);
            lessons.tap("김민수", "김민서", &key());
            assert_eq!(past(&lessons), Past::Chosen);
        }
    }

    #[test]
    fn a_suggestion_passed_three_times_is_left() {
        let mut lessons = Lessons::default().unlock(&key());
        let past = |lessons: &Lessons| lessons.past("헥사곤", "Hexagon", &key());
        for count in 1..=MOST_PASSED {
            assert!(past(&lessons) == Past::New && lessons.pass("헥사곤이", "Hexagon이", &key()), "{count}");
        }
        assert!(past(&lessons) == Past::Left && !lessons.pass("헥사곤", "Hexagon", &key()));
        let saved = serde_json::to_string(&lessons).unwrap();
        assert!(!saved.contains("헥사곤") && !saved.contains("Hexagon"), "{saved}");
        assert_eq!(serde_json::from_str::<Lessons>(&saved).unwrap(), lessons);
        assert!(lessons.forget_passed() && past(&lessons) == Past::New && !lessons.forget_passed());
        // 그 사이에 누르면 지나친 것을 잊는다.
        lessons.pass("헥사곤", "Hexagon", &key());
        lessons.tap("헥사곤", "Hexagon", &key());
        assert!(lessons.passed.is_empty());
        for number in 0..MOST_REJECTED + 20 {
            assert!(lessons.pass(&format!("{number}가"), &format!("{number}나"), &key()));
        }
        assert!(lessons.passed.len() == MOST_REJECTED && lessons.passed.is_sorted());
    }
}
