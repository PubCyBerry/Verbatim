//! 기록에서 같은 말이 여러 가지로 적힌 것 같은 곳을 찾는다. "가온누리", "가운누리", "가온우리"
//!
//! 사전에 없는 이름과 용어는 나올 때마다 다르게 적힌다. 흔한 말이 아닌 명사를 모아 소리가 비슷한 것끼리 묶는다. 엉뚱한 묶음이 섞이면 목록을
//! 믿고 볼 수 없으므로, 명사인 것이 분명하지 않거나 서로 다른 말일 때가 많은 짝은 묶지 않는다.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    alike::{self, Place},
    dictionary::is_common,
    keys::lexicon,
    refine::words::{attaches, is_hangul, split_josa},
    sound::{self, Syllable},
    state::Segment,
};

/// 같은 말로 보이는 모양들.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spellings {
    /// 많이 나온 것부터 있다.
    pub forms: Vec<Spelling>,
    /// 모두 합쳐 나온 수.
    pub count: usize,
}

/// 모양 하나와 그 모양이 나온 곳.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spelling {
    /// 조사를 뺀 글.
    pub form: String,
    pub count: usize,
    /// 이 모양으로 센 낱말들. 조사가 붙어 있다. 고칠 때는 이 낱말만 고치므로, 고친 곳의 수가 `count`와 같다.
    pub words: Vec<String>,
    /// 처음 나온 곳의 앞과 뒤에 있는 글.
    pub before: String,
    pub after: String,
}

/// 이만큼은 나와야 보여 준다. 한두 번 나온 말은 직접 고치는 것이 빠르다.
const LEAST: usize = 3;

/// 명사의 뒤에만 붙는 조사. "은", "가", "도"는 "하면은", "들어가"처럼 용언의 끝에도 있다.
#[rustfmt::skip]
const NOUN_JOSA: [&str; 22] = [
    "을", "를", "의", "에", "에서", "에서는", "에서도", "에는", "에도", "에게", "한테", "으로", "으로는", "로", "로는", "과", "와", "랑", "이랑", "하고",
    "까지", "부터",
];

/// 용언의 끝. 이렇게 끝나는 낱말은 세지 않는다.
#[rustfmt::skip]
const VERB_ENDS: [&str; 59] = [
    "인지",
    "래서",
    "거나", "므로", "으며", "으므", "하며",
    "는데", "는데요", "은데", "은데요", "면서", "면서도", "면은", "으면", "하면", "어서", "아서", "해서", "여서", "습니다", "합니다", "됩니다", "입니다",
    "어요", "아요", "해요", "에요", "예요", "지만", "니까", "니깐", "는지", "은지", "려고", "거든", "거든요", "잖아", "잖아요", "더라", "더라고", "더라고요",
    "게요", "네요", "세요", "든지", "도록", "다고", "라고", "냐고", "자고", "다는", "라는", "던데", "시죠", "하죠", "하는", "되는", "하게",
];

/// 흔한 명사의 뒤에 붙어 용언을 만드는 말. "검토하기로", "진행되면"
const VERB_STARTS: [&str; 14] = ["하", "해", "했", "할", "한", "합", "함", "되", "돼", "됐", "된", "될", "됩", "시키"];

/// 용언의 줄기 바로 뒤에 오는 글자.
const AFTER_VERB: &str = "는면고지게기자던여니다려도서요야세시실신습겠거든며러라네죠잖데줘주보봐가놓키";

/// 흔한 성. 성이 같은 세 글자 이름은 한 글자만 달라도 다른 사람일 때가 많다.
const SURNAMES: &str = "김이박최정강조윤장임한오서신권황안송전홍유고문양손배백허남심노";

/// 앱의 낱말 목록으로 안 것.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Known {
    No,
    /// 목록에 있는 두 낱말을 이은 말. "꾸러미박스"
    Joined,
    Listed,
}

/// 조사를 뗀 낱말 하나.
struct Term {
    form: String,
    count: usize,
    /// 조사까지 붙은 낱말들.
    words: Vec<String>,
    /// 명사의 뒤에만 붙는 조사와 함께 나온 수.
    noun: usize,
    known: Known,
    sound: Vec<Syllable>,
}

impl Term {
    fn spelling(&self) -> Spelling {
        let Self { form, count, words, .. } = self;
        Spelling { form: form.clone(), count: *count, words: words.clone(), ..Spelling::default() }
    }
}

/// 확정된 구간들에서 같은 말이 여러 가지로 적힌 것 같은 묶음. 많이 나온 것부터 있다.
///
/// 모양이 모두 `apart`의 한 묶음에 있으면 사용자가 서로 다른 말이라고 한 것이므로 뺀다.
pub fn spellings(segments: &[Segment], apart: &[Vec<String>]) -> Vec<Spellings> {
    let texts = alike::texts(segments);
    let mut groups = group(terms(texts.iter().copied()));
    let known =
        |group: &Spellings| apart.iter().any(|apart| group.forms.iter().all(|spelling| apart.contains(&spelling.form)));
    groups.retain(|group| !known(group));
    for spelling in groups.iter_mut().flat_map(|group| &mut group.forms) {
        if let Some(place) = places(&texts, &[&*spelling]).first() {
            (spelling.before, spelling.after) = alike::around(&texts, place);
        }
    }
    groups
}

/// 구간들에서 `spellings`로 적힌 곳을 모두 `right`로 고친다. 바뀐 구간과 그 자리, 고친 곳의 수를 돌려준다.
pub fn replace(segments: &[Segment], right: &str, spellings: &[Spelling]) -> (Vec<(usize, Segment)>, usize) {
    let chosen: Vec<&Spelling> = spellings.iter().filter(|spelling| spelling.form != right).collect();
    alike::put(segments, places(&alike::texts(segments), &chosen), right)
}

/// `spellings`로 센 낱말이 있는 곳. 글의 차례대로다.
fn places(texts: &[&str], spellings: &[&Spelling]) -> Vec<Place> {
    let forms: HashMap<&str, usize> = spellings
        .iter()
        .flat_map(|spelling| spelling.words.iter().map(|word| (word.as_str(), spelling.form.len())))
        .collect();
    let place = |(text, start, word): (usize, usize, &str)| {
        let range = start..start + forms.get(word)?;
        Some(Place { text, range, end: start + word.len() })
    };
    texts
        .iter()
        .enumerate()
        .flat_map(|(at, text)| words(text).map(move |(start, word)| (at, start, word)))
        .filter_map(place)
        .collect()
}

/// 글의 낱말과 그 자리.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut end = 0;
    text.split_inclusive(|c: char| !c.is_alphanumeric()).map(move |part| {
        let start = end;
        end += part.len();
        (start, part.trim_end_matches(|c: char| !c.is_alphanumeric()))
    })
}

/// 성이 같은 세 글자 이름들인지 여부. 서로 다른 사람일 때가 많다.
fn are_names(group: &Spellings) -> bool {
    let first = group.forms[0].form.chars().next();
    let is_name = |spelling: &Spelling| {
        let form = &spelling.form;
        form.chars().count() == 3 && form.chars().next() == first && common_head(form).is_none()
    };
    first.is_some_and(|first| SURNAMES.contains(first)) && group.forms.iter().all(is_name)
}

/// 글에서 흔한 말도 용언도 아닌 낱말과 나온 수.
fn terms<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<Term> {
    let mut words: HashMap<&str, usize> = HashMap::new();
    for (_, word) in texts.flat_map(self::words) {
        if word.chars().nth(1).is_some() && word.chars().all(is_hangul) {
            *words.entry(word).or_default() += 1;
        }
    }
    let mut counts: HashMap<&str, (usize, usize, Vec<&str>)> = HashMap::new();
    let mut left = Vec::new();
    for (&word, &count) in &words {
        let (stem, josa) = split_josa(word);
        // "한빛나"처럼 조사로 끝나는 이름은 다른 조사가 붙은 것이 있으면 통째로 본다.
        // "측정이랑"의 "측정이"는 흔한 낱말에 조사가 붙은 것이다.
        let single = josa.chars().count() == 1 && stem.chars().nth(1).is_some() && !is_common(stem);
        let whole = single && NOUN_JOSA.iter().any(|josa| words.contains_key(&*format!("{word}{josa}")));
        let (stem, josa) = if whole { (word, "") } else { (stem, josa) };
        if is_verb(word) || is_verb(stem) {
            left.push((word, count));
        } else {
            let term = counts.entry(stem).or_default();
            term.0 += count;
            term.1 += if NOUN_JOSA.contains(&josa) { count } else { 0 };
            term.2.push(word);
        }
    }
    // "가온누리입니다", "가온누리였는데"는 끝만 보면 용언이다. 앞부분이 이미 나온 명사이면 그 명사로 센다.
    let nouns: HashSet<&str> = counts.keys().copied().collect();
    for (word, count) in left {
        let ends = word.char_indices().rev().map(|(at, _)| at).filter(|&at| word[..at].chars().nth(1).is_some());
        let noun =
            ends.map(|at| word.split_at(at)).find(|(stem, rest)| nouns.contains(stem) && attaches(stem, rest, false));
        if let Some((stem, _)) = noun {
            let term = counts.entry(stem).or_default();
            term.0 += count;
            term.2.push(word);
        }
    }
    let term = |(form, (count, noun, mut words)): (&str, (usize, usize, Vec<&str>))| {
        // "안에서의"에서 "의"만 떼면 "안에서"가 남는다.
        let (stem, josa) = split_josa(form);
        if stem.chars().nth(1).is_none() && josa.chars().nth(1).is_some() {
            return None;
        }
        // "측정이"는 "측정"에 조사가 붙은 것이다.
        if form.strip_suffix(['이', '가', '은', '는', '도', '만']).is_some_and(is_common) {
            return None;
        }
        let sound = sound::read(form.chars()).filter(|_| form.chars().nth(1).is_some())?;
        let known = match () {
            () if lexicon::contains(form) => Known::Listed,
            () if is_common(form) => Known::Joined,
            () => Known::No,
        };
        words.sort_unstable();
        let words = words.into_iter().map(str::to_owned).collect();
        Some(Term { form: form.to_owned(), count, words, noun, known, sound })
    };
    counts.into_iter().filter_map(term).collect()
}

/// 용언의 활용한 꼴로 보이는지 여부.
fn is_verb(word: &str) -> bool {
    let past = word.chars().any(|c| (c as u32 - '가' as u32) % 28 == 20);
    let made = || {
        word.char_indices().skip(2).any(|(at, _)| {
            let (noun, rest) = word.split_at(at);
            // "모두한텍"의 "한텍"은 용언의 끝이 아니다.
            let ends = rest.chars().nth(1).is_none_or(|next| AFTER_VERB.contains(next));
            ends && VERB_STARTS.iter().any(|start| rest.starts_with(start)) && is_common(noun)
        })
    };
    let plain = word.ends_with('다') && word.chars().nth(2).is_some();
    // "알릴지"
    let whether = || {
        word.strip_suffix('지').and_then(|stem| stem.chars().last()).is_some_and(|c| (c as u32 - '가' as u32) % 28 == 8)
    };
    // "아닌지"와 "아니지", "그러지"와 "그렇지"
    let points =
        || ["아니", "아닌", "그러", "그렇", "이러", "이렇", "어떻", "어쩌"].iter().any(|start| word.starts_with(start));
    past || plain || whether() || points() || VERB_ENDS.iter().any(|end| word.ends_with(end)) || made()
}

fn group(mut terms: Vec<Term>) -> Vec<Spellings> {
    // 많이 나온 모양에 나머지를 모은다. 모인 것에 다시 모으면 서로 먼 말까지 이어진다.
    terms.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.form.cmp(&b.form)));
    let mut taken = vec![false; terms.len()];
    let mut groups = Vec::new();
    for seed in 0..terms.len() {
        if taken[seed] {
            continue;
        }
        let near: Vec<usize> =
            (seed + 1..terms.len()).filter(|&at| !taken[at] && is_same(&terms[seed], &terms[at])).collect();
        let all: Vec<usize> = [seed].into_iter().chain(near).collect();
        let count = all.iter().map(|&at| terms[at].count).sum();
        if all.len() < 2 || count < LEAST || !all.iter().any(|&at| terms[at].noun > 0) {
            continue;
        }
        all.iter().for_each(|&at| taken[at] = true);
        groups.push(Spellings { forms: all.iter().map(|&at| terms[at].spelling()).collect(), count });
    }
    // 서로 다른 말일 때가 많은 것은 맨 뒤에 묻는다.
    groups.sort_by_key(|group| (are_names(group), std::cmp::Reverse(group.count)));
    groups
}

/// 한 글자의 첫소리와 가운뎃소리가 모두 다른 만큼.
const ONE_SYLLABLE: u32 = 8;

/// 처음과 끝이 아닌 한 글자만 다르고 나머지는 똑같이 적혔는지 여부. "시뮬레이터"와 "에뮬레이터"처럼 처음이 다르면 다른 말일 때가 많다.
fn inner_syllable_differs(a: &str, b: &str) -> bool {
    let count = a.chars().count();
    let mut different = a.chars().zip(b.chars()).enumerate().filter(|(_, (a, b))| a != b).map(|(at, _)| at);
    count == b.chars().count()
        && different.next().is_some_and(|at| at > 0 && at + 1 < count)
        && different.next().is_none()
}

/// 세 글자 낱말의 앞 두 글자가 흔한 낱말이면 그 낱말. "영업부"의 "영업"
fn common_head(form: &str) -> Option<&str> {
    let head = &form[..form.char_indices().nth(2)?.0];
    is_common(head).then_some(head)
}

/// 같은 말을 다르게 적은 것으로 볼 만한지 여부.
fn is_same(a: &Term, b: &Term) -> bool {
    // 목록에 있는 말끼리는 서로 다른 말이다.
    if a.known != Known::No && b.known != Known::No || a.sound.len().abs_diff(b.sound.len()) > 1 {
        return false;
    }
    let length = a.sound.len().max(b.sound.len());
    // 짧은 말은 소리가 같고 둘 다 목록에 없는 명사일 때만 본다. "바다"와 "받아"는 서로 다른 흔한 말이다.
    if length == 2 && ![a, b].iter().all(|term| term.noun > 0 && term.known == Known::No) {
        return false;
    }
    let most = match length {
        2 => 0,
        3 => 4,
        _ => length as u32 * 4 / 3,
    };
    // 글을 견주는 것보다 소리를 견주는 것이 빠르고, 대부분은 소리에서 걸러진다.
    let distance = sound::distance(&a.sound, &b.sound);
    if distance > most.max(ONE_SYLLABLE) || length <= 3 && distance > most {
        return false;
    }
    let ends = |form: &str, last: &[char]| form.ends_with(last);
    let same_end = a.form.chars().last() == b.form.chars().last();
    // "라이브러리"와 "라이브러리용"은 뒤에 말이 붙은 것이다.
    if a.form.starts_with(&b.form) || b.form.starts_with(&a.form) {
        return false;
    }
    // "만들기"와 "만들고", "들어가야"와 "들어가요"는 용언의 활용한 꼴이다.
    const ENDINGS: [char; 11] = ['기', '고', '지', '게', '면', '니', '며', '자', '야', '요', '서'];
    if !same_end && ends(&a.form, &ENDINGS) && ends(&b.form, &ENDINGS) {
        return false;
    }
    // "나르기"와 "누르기", "흐리게"와 "느리게". "회색지"처럼 명사로 자주 나온 것이 있으면 견준다.
    let noun = || [a, b].iter().any(|term| term.noun * 5 >= term.count) && ends(&a.form, &['지', '면', '니', '자']);
    if same_end && ends(&a.form, &ENDINGS[..8]) && length <= 3 && !noun() {
        return false;
    }
    let surname = || a.form.chars().next().filter(|first| b.form.starts_with(*first));
    let most = match length {
        // "재훈이"와 "지훈이"
        3 if ends(&a.form, &['이']) && same_end => 0,
        // "유리지"처럼 흔한 낱말로 시작하면 사람 이름이 아니다.
        3 if surname().is_some_and(|first| SURNAMES.contains(first)) && common_head(&a.form).is_none() => 2,
        // 긴 낱말은 가운데의 한 글자가 아주 다르게 들려도 나머지로 알아볼 수 있다. "코톨라인"과 "코플라인"
        4.. if inner_syllable_differs(&a.form, &b.form) && !ends(&a.form, &['기', '고']) => most.max(ONE_SYLLABLE),
        _ => most,
    };
    // 목록에 있는 말과 비슷한 말은 목록에 없는 다른 말일 수 있다. 거의 같은 소리만 본다.
    let most = if a.known == Known::Listed || b.known == Known::Listed { most.min(2) } else { most };
    // "영업부"와 "영역부"는 서로 다른 흔한 낱말에 같은 말이 붙은 것이다.
    let two_words = || {
        let heads = [common_head(&a.form), common_head(&b.form)];
        length == 3 && heads.iter().all(Option::is_some) && heads[0] != heads[1]
    };
    distance <= most && (distance == 0 || !two_words() && !shares_a_common_word(&a.form, &b.form))
}

/// 흔한 낱말 하나에 서로 다른 말이 붙은 두 낱말인지 여부. "사업부"와 "사업비", "서울지사"와 "부산지사"
///
/// "누리마루"와 "누니마루"의 "마루"도 흔한 낱말이지만 "누니"는 낱말이 아니다. 다른 부분이 한 글자이면 낱말의 앞뒤에 흔히 붙는 말일 때만 다른
/// 말로 본다. "회색지"와 "회색제"는 같은 말일 수 있다.
fn shares_a_common_word(a: &str, b: &str) -> bool {
    /// 낱말의 뒤와 앞에 붙어 다른 낱말을 만드는 말.
    const AFTER: &str = "부비팀장과실국원사자용품표권률율량성화관점식학인가금세료법론안서소";
    const BEFORE: &str = "신시재미불비무대소고저최전후총부주준초구본";
    let long = |part: &str| part.chars().nth(1).is_some();
    let word = |part: &str, short: &str| if long(part) { is_common(part) } else { short.contains(part) };
    a.char_indices().skip(1).any(|(at, _)| {
        let (head, tail) = a.split_at(at);
        let ends = |other: &str| word(tail, AFTER) && word(other, AFTER);
        let begins = |other: &str| word(head, BEFORE) && word(other, BEFORE);
        long(head) && is_common(head) && b.strip_prefix(head).is_some_and(ends)
            || long(tail) && is_common(tail) && b.strip_suffix(tail).is_some_and(begins)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SegmentState;

    fn found(texts: &[&str]) -> Vec<String> {
        let done = |text: &&str| Segment { state: SegmentState::Done, text: (*text).to_owned(), ..Segment::default() };
        let segments: Vec<Segment> = texts.iter().map(done).collect();
        let line = |group: Spellings| {
            assert_eq!(group.count, group.forms.iter().map(|spelling| spelling.count).sum::<usize>());
            group
                .forms
                .iter()
                .map(|spelling| format!("{} {}", spelling.form, spelling.count))
                .collect::<Vec<_>>()
                .join(", ")
        };
        spellings(&segments, &[]).into_iter().map(line).collect()
    }

    #[test]
    fn a_term_written_in_several_ways_is_gathered() {
        let texts = [
            "가운누리를 먼저 볼게요. 가운누리는 다음 달에 나와요.",
            "가온누리에서 연락이 왔어요. 가온누리입니다.",
            "가온우리가 뭐예요? 가운누리랑 같은 거예요.",
        ];
        assert_eq!(found(&texts), ["가운누리 3, 가온누리 2, 가온우리 1"]);
        // 목록에 있는 말을 이은 이름과, 용언처럼 끝나는 이름도 찾는다.
        assert_eq!(
            found(&["꾸러미박스를 열어요. 꾸러미박스가 커요. 꾸러미받스에 넣어요."]),
            ["꾸러미박스 2, 꾸러미받스 1"]
        );
        assert_eq!(
            found(&["모두한텍에 물어봐요. 모두한텍은 멀어요. 모드한텍이 가까워요."]),
            ["모두한텍 2, 모드한텍 1"]
        );
        assert_eq!(found(&["이펭을 봤어요. 이팽이 좋아요. 이팽을 살래요."]), ["이팽 2, 이펭 1"]);
    }

    #[test]
    fn one_form_that_is_clearly_a_noun_is_enough() {
        // 바른 말은 조사 없이만 나오고, 틀린 말의 앞은 흔한 낱말이다.
        assert!(is_common("회색"));
        let texts =
            ["호색지 관련 얘기예요. 회색지를 봐요. 회색지에 적어요. 회색지 쪽이요. 호색지 쪽이요. 회색제 어디 있어요?"];
        assert_eq!(found(&texts), ["회색지 3, 호색지 2, 회색제 1"]);
        assert_eq!(
            found(&["유리지를 봐요. 유리지에 적어요. 유리제 어디 있어요? 유리지 쪽이요."]),
            ["유리지 3, 유리제 1"]
        );
        assert_eq!(found(&["코톨라인을 봐요. 코톨라인 쪽이요. 코플라인만 봐요."]), ["코톨라인 2, 코플라인 1"]);
        assert_eq!(found(&["코톨라인을 봐요. 코톨라인 쪽이요. 코플라인 쪽이요."]), ["코톨라인 2, 코플라인 1"]);
    }

    #[test]
    fn words_that_are_different_are_not_gathered() {
        for texts in [
            // 다른 사람
            "김민수를 불러요. 김민서를 불러요. 김민수한테 줘요. 김민서한테 줘요.",
            "재훈이를 불러요. 지훈이를 불러요. 재훈이한테 줘요.",
            // 둘 다 흔한 말
            "바다를 봐요. 바다에 가요. 받아를 적어요. 받아에 줄을 그어요.",
            "결제를 했어요. 결재를 올려요. 결제를 다시 해요.",
            // 흔한 말에 다른 말이 붙은 것
            "사업부에 물어봐요. 사업비를 정해요. 사업부를 만나요.",
            // 서로 다른 흔한 말에 같은 말이 붙은 것
            "영업부에 물어봐요. 영역부를 만나요. 영업부를 불러요.",
            "신제품을 봐요. 시제품을 봐요. 신제품에 넣어요.",
            // 용언의 활용한 꼴
            "그렇게 하면은 돼요. 그렇게 하면서 봐요. 그렇게 하면은 늦어요.",
            "만들기를 해요. 만들고를 봐요. 만들기에 좋아요.",
            "측정기를 켜요. 측정이 끝나요. 측정이랑 봐요. 측정이요. 측정기로 해요. 측정이에를 봐요.",
            "아닌지 봐요. 그건 아니지. 아닌지를 물어요.",
            "알리지 않아요. 알릴지를 정해요. 알리지 말아요.",
            "되돌리기를 눌러요. 되살리기를 눌러요. 되돌리기에 있어요.",
            "시뮬레이터를 켜요. 에뮬레이터를 켜요. 시뮬레이터에 넣어요.",
            "라이브러리를 봐요. 라이브러리용을 봐요. 라이브러리에 있어요.",
            // 두 번뿐인 말
            "가온누리를 봐요. 가운누리를 봐요.",
            "",
        ] {
            assert_eq!(found(&[texts]), Vec::<String>::new(), "{texts}");
        }
    }

    fn talk(texts: &[&str]) -> Vec<Segment> {
        let done = |text: &&str| Segment { state: SegmentState::Done, text: (*text).to_owned(), ..Segment::default() };
        texts.iter().map(done).collect()
    }

    /// 보여 준 수만큼 고친다. 조사는 받침에 맞추고, 앞의 묶음을 고쳐도 뒤의 묶음을 그대로 고칠 수 있다.
    #[test]
    fn as_many_places_are_fixed_as_were_shown() {
        let mut segments = talk(&[
            "가운누리를 먼저 볼게요. 가운누리는 다음 달에 나와요.",
            "가온누리에서 연락이 왔어요. 가온누리입니다. 꾸러미박스를 열어요.",
            "가온우리가 뭐예요? 가운누리랑 같은 거예요. 꾸러미박스가 커요. 꾸러미받스에 넣어요.",
        ]);
        let groups = spellings(&segments, &[]);
        assert_eq!(groups.len(), 2);
        assert_eq!((&*groups[0].forms[1].before, &*groups[0].forms[1].after), ("", "에서 연락이 왔어요. "));
        for (group, right) in groups.iter().zip(["가온뜰", "꾸러미박스"]) {
            let shown: usize = group.forms.iter().filter(|s| s.form != right).map(|s| s.count).sum();
            let (changed, count) = replace(&segments, right, &group.forms);
            assert_eq!(count, shown);
            changed.into_iter().for_each(|(at, segment)| segments[at] = segment);
        }
        let texts: Vec<_> = segments.iter().map(|segment| segment.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "가온뜰을 먼저 볼게요. 가온뜰은 다음 달에 나와요.",
                "가온뜰에서 연락이 왔어요. 가온뜰입니다. 꾸러미박스를 열어요.",
                "가온뜰이 뭐예요? 가온뜰이랑 같은 거예요. 꾸러미박스가 커요. 꾸러미박스에 넣어요.",
            ]
        );
    }

    /// 고르지 않은 모양과, 그 모양으로 시작하는 다른 낱말은 그대로 둔다.
    #[test]
    fn only_the_chosen_forms_are_fixed() {
        let segments = talk(&["가운누리를 봐요. 가온우리도 봐요. 가온누리에 가요. 가운누리꾼이 왔어요."]);
        let group = spellings(&segments, &[]).remove(0);
        let chosen: Vec<_> = group.forms.into_iter().filter(|spelling| spelling.form == "가운누리").collect();
        let (changed, count) = replace(&segments, "가온누리", &chosen);
        assert_eq!(count, 1);
        assert_eq!(changed[0].1.text, "가온누리를 봐요. 가온우리도 봐요. 가온누리에 가요. 가운누리꾼이 왔어요.");
    }

    #[test]
    fn words_said_to_be_different_are_not_asked_again() {
        let segments = talk(&["가운누리를 봐요. 가온우리도 봐요. 가온누리에 가요."]);
        let forms = |forms: &[&str]| vec![forms.iter().map(|form| (*form).to_owned()).collect::<Vec<_>>()];
        assert_eq!(spellings(&segments, &forms(&["가운누리", "가온우리", "가온누리"])), []);
        // 처음 보는 모양이 섞여 있으면 다시 묻는다.
        assert_eq!(spellings(&segments, &forms(&["가운누리", "가온누리"])).len(), 1);
    }

    #[test]
    fn names_that_may_be_different_people_come_last() {
        let name = |forms: &[&str]| {
            let spelling = |form: &&str| Spelling { form: (*form).to_owned(), ..Spelling::default() };
            are_names(&Spellings { forms: forms.iter().map(spelling).collect(), count: 0 })
        };
        assert!(name(&["김민서", "김민수"]));
        assert!(!name(&["김민서", "박민서"]) && !name(&["유리지", "유리제"]) && !name(&["가온누리", "가운누리"]));
        let found = found(&[
            "한지혜를 불러요. 한지해를 불러요. 한지혜한테 줘요. 한지혜와 가요. 한지해와 가요.",
            "가온누리를 봐요. 가운누리를 봐요. 가온누리에 가요.",
        ]);
        assert_eq!(found, ["가온누리 2, 가운누리 1", "한지혜 3, 한지해 2"]);
    }

    #[test]
    fn only_finished_segments_are_read() {
        let segment =
            |state| Segment {
                state, text: "가온누리를, 가운누리를, 가온누리에".to_owned(), ..Segment::default()
            };
        assert_eq!(spellings(&[segment(SegmentState::Done)], &[]).len(), 1);
        assert_eq!(spellings(&[segment(SegmentState::Queued)], &[]), []);
    }
}
