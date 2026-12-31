//! 사용자가 자판으로 고친 낱말에서 배운 것. 같은 낱말을 다음에 받아쓰면 바르게 적는다.
//!
//! 고친 까닭은 물어보지 않으면 알 수 없다. 뜻을 바꾸려고 고친 것까지 배우면 맞는 글을 틀리게 바꾸므로, 소리가 비슷하고 흔한 말이 아닌 것만 보고, 같은
//! 짝을 두 번 고쳐야 쓴다. 한 번 고친 것은 글자로 남기지 않고 해시로만 둔다.

use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState};

use serde::{Deserialize, Serialize};

use crate::{
    alike,
    dictionary::{Entry, can_be_heard, is_common},
    refine::words::split_josa,
    sound::{self, Syllable},
};

/// 배운 말의 수. 넘으면 먼저 배운 것부터 버린다.
const MOST: usize = 500;

/// 한 번만 고친 짝을 기억하는 수.
const MOST_ONCE: usize = 500;

/// 이보다 짧은 말은 다른 낱말일 수도 있어, 옆의 낱말까지 같은 곳에서만 고치다가 다른 낱말의 옆에서도 고치면 어디에서나 고친다.
const LONG: usize = 5;

/// 한 번에 고친 낱말이 이보다 많으면 글을 새로 쓴 것으로 본다.
const MOST_AT_ONCE: usize = 3;

/// 낱말이 이보다 많은 글은 견주지 않는다. 키보드가 멈춘다.
const MOST_SAID: usize = 300;
const MOST_SEEN: usize = 1500;

/// 배운 말 하나.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    pub wrong: String,
    pub right: String,
    /// 이 낱말의 옆에서만 고치면 그 낱말의 해시.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beside: Option<u64>,
}

impl Lesson {
    /// 어디에서나 고치는 말.
    pub fn new(wrong: &str, right: &str) -> Self {
        Self { wrong: wrong.to_owned(), right: right.to_owned(), beside: None }
    }
}

/// 한 번 고친 짝.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Once {
    pair: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beside: Option<u64>,
}

/// 사용자가 고친 낱말 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub wrong: String,
    pub right: String,
    /// 옆에 있던 낱말. 조사는 뺀다. 문장이 아니라 해시로만 저장한다.
    beside: Option<String>,
}

/// 배운 것. 앱이 JSON으로 저장한다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lessons {
    /// 새로 배운 것부터 있다.
    list: Vec<Lesson>,
    /// 오래된 것부터 있다.
    once: Vec<Once>,
    /// 해시에 섞는 값. 설치마다 다르다. 아직 정하지 않았으면 0이다.
    salt: u64,
}

impl Lessons {
    pub fn list(&self) -> &[Lesson] {
        &self.list
    }

    /// 한 번 고친 것도 없는지 여부.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.once.is_empty()
    }

    /// 고친 낱말을 배운다. 바뀐 것이 있으면 `true`다. `known`은 사용자의 사전이다.
    ///
    /// 배운 말로 적힌 것을 원래의 말로 되돌렸으면 잊는다.
    pub fn note(&mut self, change: &Change, known: &[Entry]) -> bool {
        let Change { wrong, right, .. } = change;
        let count = self.list.len();
        self.list.retain(|lesson| lesson.right != *wrong || !reads_alike(&lesson.wrong, right));
        if self.list.len() != count {
            return true;
        }
        if !is_misheard(wrong, right) || !can_be_heard(known, right, wrong) {
            return false;
        }
        if self.salt == 0 {
            self.salt = RandomState::new().hash_one(0_u8).max(1);
        }
        let short = wrong.chars().filter(|c| !c.is_whitespace()).count() < LONG;
        let beside = change.beside.as_ref().filter(|_| short).map(|word| self.hash(&[word]));
        if let Some(lesson) = self.list.iter_mut().find(|lesson| lesson.wrong == *wrong && lesson.right == *right) {
            // 다른 낱말의 옆에서도 고쳤다.
            let wider = lesson.beside.is_some() && lesson.beside != beside;
            if wider {
                lesson.beside = None;
            }
            return wider;
        }
        let pair = self.hash(&[wrong, right]);
        let Some(at) = self.once.iter().position(|once| once.pair == pair) else {
            self.once.push(Once { pair, beside });
            self.once.drain(..self.once.len().saturating_sub(MOST_ONCE));
            return true;
        };
        let before = self.once.remove(at);
        let beside = before.beside.filter(|_| before.beside == beside);
        // 같은 말을 이번에는 다르게 고쳤다. 나중에 고친 것이 맞다.
        self.list.retain(|lesson| lesson.wrong != *wrong);
        self.list.insert(0, Lesson { wrong: wrong.clone(), right: right.clone(), beside });
        self.list.truncate(MOST);
        true
    }

    /// `text`에서 바르게 적을, 배운 말. 사전의 단어처럼 쓴다. 옆의 낱말이 같아야 하는 것은 `text`에 그런 곳이 있을 때만 넣는다.
    ///
    /// 사용자가 사전에 직접 넣은 것이 먼저다.
    pub fn entries(&self, text: &str, known: &[Entry]) -> Vec<Entry> {
        let fits = |lesson: &&Lesson| {
            let here = || lesson.beside.is_none_or(|beside| self.stands_beside(text, &lesson.wrong, beside));
            can_be_heard(known, &lesson.right, &lesson.wrong) && text.contains(&*lesson.wrong) && here()
        };
        let entry = |lesson: &Lesson| Entry { word: lesson.right.clone(), heard: vec![lesson.wrong.clone()] };
        self.list.iter().filter(fits).map(entry).collect()
    }

    /// `wrong`이 나온 곳의 옆에 해시가 `beside`인 낱말이 있는지 여부.
    fn stands_beside(&self, text: &str, wrong: &str, beside: u64) -> bool {
        text.match_indices(wrong).any(|(start, _)| {
            let (before, after) = (&text[..start], &text[start + wrong.len()..]);
            // 뒤에 붙은 조사는 옆의 낱말이 아니다.
            let after = after.split_once(char::is_whitespace).map_or("", |(_, after)| after);
            let sides = [before.split_whitespace().next_back(), after.split_whitespace().next()];
            sides.into_iter().flatten().filter_map(stem).any(|word| self.hash(&[&word]) == beside)
        })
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
        *self = Self::default();
    }

    fn hash(&self, parts: &[&str]) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.salt, parts).hash(&mut hasher);
        hasher.finish()
    }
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
        && !is_common(&wrong.split_whitespace().collect::<String>())
        && !is_manner(wrong, right)
        && reads_alike(wrong, right)
}

/// 말끝의 글자만 바꾼 것인지 여부. "수고했어"와 "수고했오"는 둘 다 맞게 들은 것이고 말투가 다르다.
fn is_manner(wrong: &str, right: &str) -> bool {
    const ENDS: &str = "어오아야여유요용욤염엉옹웅당다댱네넹넴지징죠쥬쥐까깡나냐니닝래랭자장게겡구궁든듕";
    let split =
        |word: &str| word.chars().next_back().map(|last| (word[..word.len() - last.len_utf8()].to_owned(), last));
    let (Some((a, from)), Some((b, to))) = (split(wrong), split(right)) else { return false };
    let ends = |c| ENDS.contains(c);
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
    if !latin.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    // "API"를 "에이피아이"로 읽는다.
    let named: String = latin.chars().map(|c| NAMES[(c.to_ascii_uppercase() as u8 - b'A') as usize]).collect();
    if sound::read(named.chars()).zip(sound::read(hangul.chars())).is_some_and(|(a, b)| near(&a, &b)) {
        return true;
    }
    // 모음은 읽는 법이 여럿이라 자음의 차례만 견준다.
    let (heard, spelled) = (consonants(hangul), latin_consonants(latin));
    let length = heard.len().max(spelled.len());
    length >= 2 && apart(&heard, &spelled) * 3 <= length
}

/// 로마자를 하나씩 읽는 이름.
const NAMES: [&str; 26] = [
    "에이",
    "비",
    "씨",
    "디",
    "이",
    "에프",
    "지",
    "에이치",
    "아이",
    "제이",
    "케이",
    "엘",
    "엠",
    "엔",
    "오",
    "피",
    "큐",
    "알",
    "에스",
    "티",
    "유",
    "브이",
    "더블유",
    "엑스",
    "와이",
    "지",
];

/// 한글로 적은 말의 자음을, 로마자의 자음과 견줄 수 있게 묶은 것.
fn consonants(hangul: &str) -> Vec<char> {
    // 첫소리의 차례: ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ
    const FIRSTS: &str = "kknttlmppss-cccktph";
    // 받침의 차례: 없음 ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ
    const LASTS: &str = "-kkknnntllllllllmppttnttktph";
    let mut found = Vec::new();
    let mut closed = '-';
    for c in hangul.chars() {
        let Some(at) = (c as usize).checked_sub('가' as usize) else { continue };
        let first = FIRSTS.chars().nth(at / 588).unwrap_or('-');
        // "헬로"의 ㄹㄹ은 로마자로 한 소리다.
        found.extend(Some(first).filter(|first| *first != '-' && *first != closed));
        closed = LASTS.chars().nth(at % 28).unwrap_or('-');
        found.extend(Some(closed).filter(|last| *last != '-'));
    }
    found
}

fn latin_consonants(latin: &str) -> Vec<char> {
    let letters: Vec<char> = latin.chars().map(|c| c.to_ascii_lowercase()).collect();
    let class = |at: usize| {
        let next = letters.get(at + 1).copied();
        match letters[at] {
            // 겹쳐 적은 것은 한 소리다.
            c if at > 0 && letters[at - 1] == c => "",
            // "server"의 r은 모음 앞에서만 소리가 난다.
            'r' if next.is_none_or(|next| !"aeiouy".contains(next)) => "",
            // "ing"의 g는 받침 ㅇ에 들어 있다.
            'g' if at > 0 && letters[at - 1] == 'n' && next.is_none_or(|next| !"aeiouy".contains(next)) => "",
            'k' | 'c' | 'q' | 'g' => "k",
            'x' => "ks",
            't' | 'd' => "t",
            'p' | 'b' | 'f' | 'v' => "p",
            's' => "s",
            'z' | 'j' => "c",
            'l' | 'r' => "l",
            'm' => "m",
            'n' => "n",
            'h' => "h",
            _ => "",
        }
    };
    (0..letters.len()).flat_map(|at| class(at).chars()).collect()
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
        let Some((wrong, right)) = alike::pair(said, start..end, &put) else { continue };
        let side = |at: Option<usize>| at.and_then(|at| old.get(at)).and_then(|(_, word)| stem(word));
        let beside = side(Some(from.end)).or_else(|| side(from.start.checked_sub(1)));
        found.push(Change { wrong, right, beside });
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

    fn put(lessons: &Lessons, text: &str) -> String {
        dictionary::correct(text, &[], &lessons.entries(text, &[])).map_or(text.to_owned(), |(text, _)| text)
    }

    /// 받아쓴 글을 고친 뒤의 모습으로 배운다.
    fn teach(lessons: &mut Lessons, said: &str, seen: &str) {
        for change in changes(said, seen) {
            lessons.note(&change, &[]);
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
            ("안되요", "안돼요"),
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
            // 맞는 말일 수 있는 것.
            ("결제", "결재"),
            // 말투.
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
            assert!(!lessons.note(&change, &known));
        }
        for said in ["오늘 가운누리 회의", "내일 가운누리 공연"] {
            teach(&mut lessons, said, &said.replace("가운", "가온"));
        }
        assert_eq!(lessons.entries("가운누리에서", &known), []);
        // 지우고 되돌린다.
        let lesson = lessons.list()[0].clone();
        lessons.forget("가운누리", "가온누리");
        assert_eq!(put(&lessons, "가운누리에서"), "가운누리에서");
        lessons.restore(lesson);
        assert_eq!(put(&lessons, "가운누리에서"), "가온누리에서");
    }
}
