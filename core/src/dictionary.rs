//! 사용자가 사전에 넣은 단어. 받아쓴 글에 다르게 적힌 말을 이 단어로 고친다.
//!
//! 맞게 적힌 글을 틀리게 바꾸지 않도록 비슷한 말은 고치지 않는다. 한두 글자만 다른 말은 "김민정"과 "김민성", "S24"와
//! "S25", "전자결재"와 "전자결제"처럼 둘 다 맞는 말일 때가 많고, 글자만 보아서는 구별할 수 없다.
//!
//! 두 낱말 이상으로 된 이름과 긴 한 낱말만 전체의 소리가 같으면 고친다. "입행 축제"와 "이팽 축제"는 "이펭 축제"다. 짧은 한 낱말은
//! "입행 동기들"의 "입행"처럼 소리가 같은 다른 말일 수 있다. 다르게 적힌 낱말이 흔한 말이어도 그대로 둔다. 사전에 "전자 결재"가 있어도
//! "전자 결제"는 맞는 말이다.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::{
    keys::lexicon,
    refine::Edit,
    sound,
    speaker::{Word, locate},
    state::Said,
    text::unspaced,
};

/// 띄어 쓴 말을 붙여도 되는 가장 짧은 길이. "시리"와 "세 시 리허설", "우리은행"과 "우리 은행"처럼 짧은 말은 띄어 쓰면
/// 다른 말일 때가 많다.
const MIN_JOINED: usize = 5;

/// 붙일 말의 조각마다 있어야 하는 글자의 수. 한 글자는 "한 국가"의 "한"처럼 따로 쓰는 말일 때가 많다.
const MIN_PIECE: usize = 2;

/// 이보다 짧은 한글 표기는 "깃"과 "깃발"처럼 더 긴 말의 앞부분일 때가 많아, 뒤가 단어의 끝이나 조사일 때만 고친다.
const MIN_PREFIX: usize = 3;

/// 소리로 찾는 이름의 가장 짧은 길이(글자). "새 집"과 "세 집"처럼 짧은 말은 소리가 같은 다른 말일 때가 많다.
const MIN_SOUND: usize = 4;

/// 소리로 찾는 한 낱말의 가장 짧은 길이(글자). "전자결재"와 "전자결제"는 네 글자인데 둘 다 맞는 말이다.
const MIN_SOUND_WORD: usize = 5;

/// 성의 뒤에 붙여 부르는 직함. "윤이사"처럼 세 글자여도 소리로 찾는다.
#[rustfmt::skip]
const TITLES: [&str; 24] = [
    "이사", "과장", "대리", "부장", "차장", "팀장", "실장", "사장", "상무", "전무", "대표", "책임", "선임", "수석", "주임", "회장", "소장", "원장",
    "국장", "반장", "위원", "고문", "교수", "본부장",
];

/// 성의 뒤에 붙는, 직함이 아닌 일의 이름. "백이사"와 소리가 같은 "배기사"는 배씨인 기사일 수 있다.
const JOBS: [&str; 8] = ["기사", "의사", "교사", "박사", "판사", "검사", "감사", "간사"];

/// 한 글자 성.
const SURNAMES: &str = "김이박최정강조윤장임한오서신권황안송전홍유고문양손배백허남심노하곽성차주우구민류나진지엄채원천방공현함변염여추도소석선\
    설마길연위표명기반왕금옥육인맹제모탁국어은편용예경봉사부가복태목형피두감음빈동온호범좌팽승간상시갈";

/// 단어 뒤에 붙는 조사와 서술어. 단어 뒤의 한글이 이 가운데 하나가 아니면 더 긴 다른 말의 앞부분으로 본다.
const PARTICLES: &str = "은 는 이 가 을 를 의 에 에는 에도 에만 에서 에서는 에서도 에서만 에게 에게는 에게도 에게서 \
    께 께서 께서는 한테 한테는 한테서 와 와는 와의 과 과는 과의 랑 이랑 하고 로 로는 로도 로서 로써 으로 으로는 으로도 \
    으로서 으로써 도 만 만은 만을 만의 뿐 까지 까지는 까지도 부터 부터는 마저 조차 마다 보다 보다는 보다도 처럼 같이 밖에 \
    이나 라고 이라고 라는 이라는 란 이란 라도 이라도 들 들이 들은 들을 들의 \
    이다 이고 이며 입니다 이에요 예요 이었다 였다";

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub word: String,
    /// 이 단어로 고칠 다른 표기. 발음은 같지만 글자가 많이 다른 말("헥사곤"과 "Hexagon")에 쓴다.
    pub heard: Vec<String>,
}

/// 이 글자에서 단어가 시작될 수 있는지 여부.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    Word,
    /// 띄어 쓰지 않는 글의 안쪽이라 단어의 경계를 알 수 없다.
    Unclear,
    Inside,
}

/// 글에서 공백을 뺀 글자 하나.
struct Letter {
    char: char,
    folded: char,
    start: usize,
    end: usize,
    start_of: Start,
    /// 앞을 띄어 썼는지 여부.
    spaced: bool,
    /// 줄의 첫 글자인지 여부.
    starts_line: bool,
}

/// 글에서 찾을 표기와 그 표기를 바꿀 단어.
struct Pattern<'a> {
    form: Vec<Letter>,
    word: &'a str,
    /// 사용자가 "다르게 적히는 말"에 적은 표기인지 여부.
    listed: bool,
    /// 소리로도 찾을 이름이면 그 소리.
    sound: Option<Vec<sound::Syllable>>,
    /// 성과 직함으로 된 이름인지 여부. "윤이사"
    titled: bool,
}

/// 글의 `start`부터 `end` 앞까지를 `word`로 바꾼다.
struct Fix<'a> {
    start: usize,
    end: usize,
    word: &'a str,
}

/// 사전의 단어로 고친 글과, 그 글에 맞춘 단어 타임스탬프. 고칠 것이 없으면 `None`.
pub fn correct(text: &str, words: &[Word], entries: &[Entry]) -> Option<(String, Vec<Word>)> {
    correct_but(text, words, entries, &|_, _| false)
}

/// [`correct`]와 같고, 사용자가 되돌린 적이 있는 짝은 소리로 고치지 않는다. `rejected`에 적힌 말과 사전의 말을 넘긴다. 사용자가 직접 적은 "다르게
/// 적히는 말"은 그대로 고친다.
pub fn correct_but(
    text: &str,
    words: &[Word],
    entries: &[Entry],
    rejected: &dyn Fn(&str, &str) -> bool,
) -> Option<(String, Vec<Word>)> {
    let mut fixes = find(text, entries);
    fixes.retain(|fix| {
        let heard = &text[fix.start..fix.end];
        // 사용자는 여러 낱말로 된 이름에서 틀린 낱말만 고친다. 붙여 적힌 것도 사전에 적은 띄어쓰기로 나눠 견준다.
        let mut rest = heard.chars().filter(|c| c.is_alphanumeric());
        let mut words = fix.word.split_whitespace().map(|new| {
            let length = new.chars().filter(|c| c.is_alphanumeric()).count();
            (rest.by_ref().take(length).collect::<String>(), new)
        });
        let undone = rejected(heard, fix.word) || words.any(|(old, new)| old != new && rejected(&old, new));
        !undone || entries.iter().any(|entry| entry.word == fix.word && is_told(entry, heard))
    });
    if fixes.is_empty() {
        return None;
    }
    let fixed = replace(text, &fixes);
    let words = rewrite(text, &fixed, words, &fixes);
    Some((fixed, words))
}

/// 말한 그대로의 글을 사전의 단어로 고치고, 다듬은 곳을 고친 글에 맞춰 옮긴다. 다듬은 말과 겹치는 곳은 고치지 않는다. 고칠 것이 없으면
/// `None`.
pub fn correct_refined(said: &Said, entries: &[Entry]) -> Option<Said> {
    let mut fixes = find(&said.text, entries);
    fixes.retain(|fix| !said.edits.iter().any(|edit| edit.start < fix.end && fix.start < edit.end));
    if fixes.is_empty() {
        return None;
    }
    let text = replace(&said.text, &fixes);
    let words = rewrite(&said.text, &text, &said.words, &fixes);
    let edit = |edit: &Edit| Edit { start: moved(edit.start, &fixes), end: moved(edit.end, &fixes), ..edit.clone() };
    Some(Said { edits: said.edits.iter().map(edit).collect(), text, words, ..said.clone() })
}

/// `text`의 자리들을 새 말로 바꾼 글과, 그 글에 맞춘 단어 타임스탬프. 자리는 서로 겹치지 않고 글의 차례대로 있어야 한다.
pub fn put(text: &str, words: &[Word], swaps: &[(Range<usize>, String)]) -> (String, Vec<Word>) {
    let fixes: Vec<_> =
        swaps.iter().map(|(range, word)| Fix { start: range.start, end: range.end, word: word.as_str() }).collect();
    let fixed = replace(text, &fixes);
    let words = rewrite(text, &fixed, words, &fixes);
    (fixed, words)
}

/// 사용자가 `heard`를 그 단어의 "다르게 적히는 말"로 적어 두었는지 여부.
fn is_told(entry: &Entry, heard: &str) -> bool {
    let same = |form: &String| letters(form).iter().map(|letter| letter.char).eq(letters(heard).iter().map(|l| l.char));
    entry.heard.iter().any(same)
}

fn replace(text: &str, fixes: &[Fix]) -> String {
    let mut fixed = String::new();
    let mut end = 0;
    for fix in fixes {
        fixed += &text[end..fix.start];
        fixed += fix.word;
        end = fix.end;
    }
    fixed + &text[end..]
}

fn find<'a>(text: &str, entries: &'a [Entry]) -> Vec<Fix<'a>> {
    let letters = letters(text);
    let mut patterns: Vec<Pattern> = Vec::new();
    for Entry { word, heard } in entries {
        let pattern = |form: &str, listed: bool| {
            let form = self::letters(form);
            let titled = !listed && is_titled(&form.iter().map(|letter| letter.char).collect::<String>(), &TITLES);
            let sound = (!listed).then(|| heard_as(&form, titled)).flatten();
            Pattern { form, word, listed, sound, titled }
        };
        patterns.push(pattern(word, false));
        patterns.extend(heard.iter().map(|form| pattern(form, true)));
    }
    patterns.retain(|pattern| !pattern.form.is_empty());
    // 긴 표기를 먼저 찾는다. 길이가 같으면 사전의 단어를 먼저 찾아, 바르게 적힌 단어를 다른 단어로 바꾸지 않는다.
    patterns.sort_by_key(|pattern| (std::cmp::Reverse(pattern.form.len()), pattern.listed));

    let names: Vec<&Pattern> = patterns.iter().filter(|pattern| pattern.sound.is_some()).collect();

    let mut fixes = Vec::new();
    let mut at = 0;
    while at < letters.len() {
        let spelled = || patterns.iter().find(|pattern| pattern.fits(text, &letters[at..]));
        let Some(Pattern { form, word, .. }) = spelled().or_else(|| sounding(&names, text, &letters[at..])) else {
            at += 1;
            continue;
        };
        let (start, end) = (letters[at].start, letters[at + form.len() - 1].end);
        if text[start..end] != **word {
            fixes.push(Fix { start, end, word });
        }
        at += form.len();
    }
    fixes
}

/// 성 한 글자와 `titles` 가운데 하나로 된 이름인지 여부. 뒤에 "님"이 있어도 된다.
fn is_titled(name: &str, titles: &[&str]) -> bool {
    let name = name.strip_suffix('님').unwrap_or(name);
    name.chars().next().is_some_and(|first| SURNAMES.contains(first) && titles.contains(&&name[first.len_utf8()..]))
}

/// 두 글자 성.
const LONG_SURNAMES: [&str; 8] = ["남궁", "황보", "제갈", "사공", "선우", "서문", "독고", "동방"];

/// 사람의 이름으로 보이는지 여부. 성의 뒤에 한두 글자가 있거나, 뒤에 "씨"나 "님"이 붙어 있다. "김민수네"도 이름이다.
pub(crate) fn is_full_name(name: &str) -> bool {
    let called = name.strip_suffix(['씨', '님']).filter(|name| !name.is_empty());
    let name = called.or(name.strip_suffix('네')).unwrap_or(name);
    let given = |rest: &str| (1..=2).contains(&rest.chars().count());
    let long = LONG_SURNAMES.iter().filter_map(|surname| name.strip_prefix(surname)).any(given);
    let short = name.strip_prefix(|first: char| SURNAMES.contains(first)).is_some_and(given);
    name.chars().all(|c| ('가'..='힣').contains(&c)) && (called.is_some() || long || short)
}

/// 이름의 뒤에 두고 사람을 부르는 말인지 여부. "씨", "님", "팀장님", "교수"
pub(crate) fn is_title(word: &str) -> bool {
    let bare = word.strip_suffix('님').unwrap_or(word);
    bare.is_empty()
        || ["씨", "양", "군", "선생", "선배"].contains(&bare)
        || TITLES.contains(&bare)
        || JOBS.contains(&bare)
}

/// 단어를 소리로도 찾을 수 있으면 그 소리. 한글로만 된 두 낱말 이상의 이름이거나, 긴 한 낱말이거나, 성과 직함으로 된 이름이어야 한다.
fn heard_as(form: &[Letter], titled: bool) -> Option<Vec<sound::Syllable>> {
    let parted = form.iter().skip(1).any(|letter| letter.spaced);
    (titled || form.len() >= if parted { MIN_SOUND } else { MIN_SOUND_WORD })
        .then(|| sound::read(form.iter().map(|letter| letter.char)))
        .flatten()
}

/// `letters`의 맨 앞에 소리가 같은 이름이 있으면 그 이름. 소리가 같은 이름이 둘이면 어느 것인지 알 수 없다.
fn sounding<'a, 'b>(names: &[&'b Pattern<'a>], text: &str, letters: &[Letter]) -> Option<&'b Pattern<'a>> {
    if letters[0].start_of != Start::Word {
        return None;
    }
    let mut found = names.iter().copied().filter(|name| name.sounds(text, letters));
    let first = found.next()?;
    let same = found.any(|other| other.form.len() == first.form.len() && other.word != first.word);
    (!same && !first.differs_by_a_common_word(letters)).then_some(first)
}

/// `word`를 사전에 넣고 `forms`를 "다르게 적히는 말"에 더한 항목. 이미 있는 단어면 새 표기만 더한다. 달라질 것이 없으면 `None`이다.
///
/// 흔한 낱말은 다른 뜻으로 쓴 곳까지 바꾸므로 넣지 않는다. 다른 단어의 표기도 넣지 않는다.
pub fn learn(entries: &[Entry], word: &str, forms: &[String]) -> Option<Entry> {
    let known = entries.iter().find(|entry| entry.word == word);
    let mut entry = known.cloned().unwrap_or_else(|| Entry { word: word.to_owned(), heard: Vec::new() });
    for form in forms {
        if can_be_heard(entries, word, form) && !entry.heard.contains(form) {
            entry.heard.push(form.clone());
        }
    }
    (known != Some(&entry)).then_some(entry)
}

/// `form`을 `word`의 "다르게 적히는 말"로 넣어도 되는지 여부. 그대로 맞는 말일 수 있는 것은 넣지 않는다.
///
/// 앱의 낱말 목록에 있는 말, 사전의 다른 단어와 그 표기, "손 이사"처럼 다른 사람일 수 있는 성과 직함이 그렇다.
pub fn can_be_heard(entries: &[Entry], word: &str, form: &str) -> bool {
    let letters: String = form.split_whitespace().collect();
    let long = letters.chars().nth(1).is_some();
    let mut others = entries.iter().filter(|other| other.word != word);
    let taken = others.any(|other| other.word == form || other.heard.iter().any(|heard| heard == form));
    let titled = is_titled(&letters, &TITLES) || is_titled(&letters, &JOBS);
    form != word && long && !is_common(&letters) && !titled && !taken
}

/// `word`가 이름이나 용어로 보여 사전에 넣을 만한지 여부. 흔한 낱말과 한 글자는 아니다.
pub fn is_worth_listing(word: &str) -> bool {
    word.chars().nth(1).is_some() && !word.split_whitespace().all(is_common)
}

/// 받아쓴 낱말 `word`를 `entries`의 항목마다 고쳐 본 말. 조사는 그대로 남는다.
///
/// "결제"와 "결재"처럼 둘 다 맞는 말이라 저절로 고칠 수 없는 짝에서, 문맥을 보고 고를 후보를 만든다.
pub fn others(word: &str, entries: &[Entry]) -> Vec<String> {
    let mut others = Vec::new();
    for entry in entries {
        if let Some((other, _)) = correct(word, &[], std::slice::from_ref(entry))
            && !others.contains(&other)
        {
            others.push(other);
        }
    }
    others
}

/// 앱의 낱말 목록에 있거나, 목록에 있는 두 낱말을 붙인 말인지 여부.
pub(crate) fn is_common(word: &str) -> bool {
    let listed = lexicon::contains;
    let long = |part: &str| part.chars().nth(1).is_some();
    let mut splits = word.char_indices().skip(1).map(|(at, _)| word.split_at(at));
    listed(word) || splits.any(|(first, second)| long(first) && long(second) && listed(first) && listed(second))
}

impl Pattern<'_> {
    /// `letters`의 맨 앞에 이 이름과 소리가 같은 말이 있는지 여부.
    fn sounds(&self, text: &str, letters: &[Letter]) -> bool {
        let Some(sound) = &self.sound else { return false };
        let Some(found) = letters.get(..self.form.len()) else { return false };
        // 가운뎃소리는 이어 읽어도 바뀌지 않으므로 먼저 본다.
        let vowels = || found.iter().zip(&self.form).all(|(l, f)| sound::vowel(l.char) == sound::vowel(f.char));
        let after = &text[found[found.len() - 1].end..];
        let after = if self.titled { after.strip_prefix('님').unwrap_or(after) } else { after };
        // "소니사에서"는 "손이사"가 아니라 회사다.
        let place = || self.titled && names_place(after);
        vowels()
            && ends_word(after)
            && !place()
            && self.spaced_alike(found, after)
            && sound::read(found.iter().map(|letter| letter.char)).as_ref() == Some(sound)
    }

    /// `letters`의 맨 앞에 있는 말에서 이 이름과 다르게 적힌 낱말이 흔한 말인지 여부. 낱말은 이 이름의 띄어쓰기로 나눈다.
    fn differs_by_a_common_word(&self, letters: &[Letter]) -> bool {
        if self.titled {
            // "채부장"과 "배기사"는 다른 사람의 이름일 수 있다.
            let found = letters[..self.form.len()].iter().map(|letter| letter.char).collect::<String>();
            return is_common(&found) || is_titled(&found, &TITLES) || is_titled(&found, &JOBS);
        }
        let mut at = 0;
        self.form.chunk_by(|_, next| !next.spaced).any(|word| {
            let found = &letters[at..at + word.len()];
            at += word.len();
            found.iter().zip(word).any(|(l, f)| l.char != f.char)
                && is_common(&found.iter().map(|letter| letter.char).collect::<String>())
        })
    }

    /// `letters`의 맨 앞에 이 표기가 있고 그 말을 고쳐도 되는지 여부.
    fn fits(&self, text: &str, letters: &[Letter]) -> bool {
        let Some(found) = letters.get(..self.form.len()) else { return false };
        let (first, last) = (&found[0], &found[found.len() - 1]);
        let starts = match first.start_of {
            Start::Word => true,
            Start::Unclear => self.stands_out(),
            Start::Inside => false,
        };
        if !starts || found.iter().zip(&self.form).any(|(l, f)| l.folded != f.folded) {
            return false;
        }
        let (before, after) = (&text[..first.start], &text[last.end..]);
        if spelled(last.char) && after.chars().next().is_some_and(spelled) {
            return false;
        }
        if katakana(last.char) && after.starts_with(katakana) {
            return false;
        }
        if hangul(last.char) && found.len() < MIN_PREFIX && !ends_word(after) {
            return false;
        }
        if !self.spaced_alike(found, after) {
            return false;
        }
        // "it works"의 it은 사전에 IT가 있어도 고치지 않는다. 소문자로 적은 외국어 문장에서는 다른 말일 수 있다.
        let recased = found.iter().zip(&self.form).any(|(l, f)| l.char != f.char);
        self.listed || !recased || !(lowercase(before.chars().rev()) || lowercase(after.chars()))
    }

    /// 띄어 쓰지 않는 글의 안쪽에 있어도 단어로 볼 수 있는 표기인지 여부. 히라가나 두세 글자는 다른 말의 일부일 때가 많다.
    fn stands_out(&self) -> bool {
        let han = self.form.iter().any(|l| unspaced(l.char) && !kana(l.char));
        self.form.len() >= if han { 2 } else { 4 }
    }

    /// 띄어쓰기가 표기와 같거나, 달라도 같은 말로 볼 수 있는지 여부. `after`는 찾은 말의 뒤에 있는 글.
    fn spaced_alike(&self, found: &[Letter], after: &str) -> bool {
        let inside = || found.iter().zip(&self.form).skip(1);
        if inside().any(|(l, _)| l.starts_line) {
            return false;
        }
        if inside().all(|(l, f)| l.spaced == f.spaced) {
            return true;
        }
        // "every day"와 "everyday"처럼 소문자로 이어지는 외국어는 띄어 쓴 것이 맞을 수 있다.
        let joins = inside().any(|(l, f)| l.spaced && !f.spaced);
        let joinable = || {
            let starts =
                (0..found.len()).filter(|&i| i == 0 || found[i].spaced).chain([found.len()]).collect::<Vec<_>>();
            found.len() >= MIN_JOINED
                && starts.windows(2).all(|piece| piece[1] - piece[0] >= MIN_PIECE)
                && !inside().any(|(l, _)| l.spaced && l.char.is_lowercase())
        };
        ends_word(after) && (!joins || joinable())
    }
}

/// `after`의 앞에서 단어가 끝나는지 여부. 조사는 단어에 넣지 않는다.
pub(crate) fn ends_word(after: &str) -> bool {
    if !after.starts_with(char::is_alphanumeric) {
        return true;
    }
    let rest = after.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    PARTICLES.split_whitespace().any(|particle| particle == rest)
}

/// 앞말이 사람이 아니라 곳임을 알려 주는 조사로 시작하는지 여부. "에게"는 사람의 뒤에 온다.
fn names_place(after: &str) -> bool {
    let josa = after.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    ["에", "에는", "에도", "에만", "에서", "에서는", "에서도", "에서만"].contains(&josa)
}

fn letters(text: &str) -> Vec<Letter> {
    let mut previous = None;
    let (mut spaced, mut starts_line) = (false, false);
    let mut letters = Vec::new();
    for (start, char) in text.char_indices() {
        if char.is_whitespace() {
            (spaced, starts_line) = (true, starts_line || char == '\n');
        } else {
            let folded = char.to_lowercase().next().unwrap_or(char);
            let start_of = previous.map_or(Start::Word, |previous| start_of(previous, char));
            letters.push(Letter { char, folded, start, end: start + char.len_utf8(), start_of, spaced, starts_line });
            (spaced, starts_line) = (false, false);
        }
        previous = Some(char);
    }
    letters
}

/// `previous`의 바로 뒤에 있는 `char`에서 단어가 시작될 수 있는지 여부.
fn start_of(previous: char, char: char) -> Start {
    if !previous.is_alphanumeric() {
        return Start::Word;
    }
    match (unspaced(previous), unspaced(char)) {
        (false, false) => Start::Inside,
        (true, true) if katakana(previous) && katakana(char) => Start::Inside,
        // 가타카나는 다른 글자와 만나는 곳에서 단어가 나뉜다.
        (true, true) if !katakana(char) => Start::Unclear,
        _ => Start::Word,
    }
}

fn katakana(c: char) -> bool {
    ('\u{30A1}'..='\u{30FA}').contains(&c) || c == 'ー'
}

fn kana(c: char) -> bool {
    katakana(c) || ('\u{3041}'..='\u{3096}').contains(&c)
}

fn hangul(c: char) -> bool {
    ('가'..='힣').contains(&c)
}

/// 로마자나 숫자처럼 조사 없이 띄어 쓰는 글자인지 여부.
fn spelled(c: char) -> bool {
    c.is_alphanumeric() && !hangul(c) && !unspaced(c)
}

/// 처음 나오는 단어가 소문자로만 적혀 있는지 여부.
fn lowercase(text: impl Iterator<Item = char>) -> bool {
    let mut word = text.skip_while(|c| !c.is_alphanumeric()).take_while(|&c| spelled(c)).peekable();
    word.peek().is_some() && word.all(char::is_lowercase)
}

/// `at`을 고친 글에서의 위치로 바꾼다. 고친 말의 안쪽을 가리키면 그 말의 끝으로 본다.
fn moved(at: usize, fixes: &[Fix]) -> usize {
    let mut shift = 0;
    for fix in fixes {
        if at <= fix.start {
            break;
        }
        shift += fix.word.len() as isize - (fix.end - fix.start) as isize;
        if at < fix.end {
            return (fix.end as isize + shift) as usize;
        }
    }
    (at as isize + shift) as usize
}

/// 단어 타임스탬프의 글을 고친 글에 맞춘다. 단어 여러 개에 걸쳐 고친 말은 단어 하나로 합친다.
fn rewrite(text: &str, fixed: &str, words: &[Word], fixes: &[Fix]) -> Vec<Word> {
    let Some(starts) = locate(text, words) else { return words.to_vec() };
    let mut merged: Vec<(usize, usize, Word)> = Vec::new();
    for (word, &start) in words.iter().zip(&starts) {
        let end = start + word.text.trim().len();
        // 앞 단어와 같은 말 안에 있으면 앞 단어에 붙인다.
        let joined = |last: &(usize, usize, Word)| fixes.iter().any(|f| f.start < last.1 && start < f.end);
        match merged.last_mut().filter(|last| joined(last)) {
            Some(last) => (last.1, last.2.end_ms) = (end, word.end_ms),
            None => merged.push((start, end, word.clone())),
        }
    }
    merged
        .into_iter()
        .map(|(start, end, word)| Word { text: fixed[moved(start, fixes)..moved(end, fixes)].to_owned(), ..word })
        .collect()
}

#[cfg(test)]
mod learn_tests {
    use super::*;

    fn entry(word: &str, heard: &[&str]) -> Entry {
        Entry { word: word.to_owned(), heard: heard.iter().map(|&form| form.to_owned()).collect() }
    }

    #[test]
    fn forms_are_added_to_the_word_except_common_ones() {
        let forms = |forms: &[&str]| forms.iter().map(|&form| form.to_owned()).collect::<Vec<_>>();
        let learned = learn(&[], "기안서", &forms(&["기안소", "기한", "안", "기안서", "기 안서", "손 이사", "기안소"]));
        assert_eq!(learned, Some(entry("기안서", &["기안소", "기 안서"])));
        let known = [entry("기안서", &["기안소"]), entry("기안석", &["귀안서"])];
        assert_eq!(learn(&known, "기안서", &forms(&["기한소"])), Some(entry("기안서", &["기안소", "기한소"])));
        // 이미 있거나 다른 단어의 표기면 바꾸지 않는다.
        assert_eq!(learn(&known, "기안서", &forms(&["기안소", "귀안서", "기안석"])), None);
        assert_eq!(correct("기한소를 봐.", &[], &[entry("기안서", &["기한소"])]).unwrap().0, "기안서를 봐.");
    }

    #[test]
    fn names_are_worth_listing_and_common_words_are_not() {
        assert!(["기안서", "이펭 축제", "Verbatim"].iter().all(|word| is_worth_listing(word)));
        assert!(["기한", "운동장", "안", ""].iter().all(|word| !is_worth_listing(word)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(word: &str, heard: &[&str]) -> Entry {
        Entry { word: word.to_owned(), heard: heard.iter().map(|&h| h.to_owned()).collect() }
    }

    fn fixed(text: &str, entries: &[Entry]) -> String {
        correct(text, &[], entries).map_or_else(|| text.to_owned(), |(text, _)| text)
    }

    /// 사전에 단어가 있어도 그대로 두어야 하는 글.
    fn kept(cases: &[(&str, &str)]) {
        for (word, text) in cases {
            assert_eq!(fixed(text, &[entry(word, &[])]), *text, "{word}");
        }
    }

    #[test]
    fn a_pair_of_common_words_gives_the_other_word() {
        let entry = |word: &str, heard: &str| Entry { word: word.to_owned(), heard: vec![heard.to_owned()] };
        let pairs = [entry("결재", "결제"), entry("결제", "결재"), entry("결제", "결게")];
        assert_eq!(others("결제를", &pairs), ["결재를"]);
        assert_eq!(others("결재.", &pairs), ["결제."]);
        assert_eq!(others("결제창", &pairs), [""; 0]);
        assert_eq!(others("회의", &pairs), [""; 0]);
    }

    #[test]
    fn a_word_that_only_looks_alike_is_kept() {
        kept(&[
            // 이름
            ("김민정", "오늘 김민성 씨를 만났다"),
            ("김재민", "김제민 씨가 왔다"),
            // 숫자와 모델 이름
            ("Galaxy S25", "Galaxy S24를 샀다"),
            ("아이폰 16", "아이폰 15를 샀다"),
            ("Qwen3-ASR-1.7B", "Qwen3-ASR-0.6B를 받았다"),
            ("010-1234-5678", "010-1234-5679로 전화하세요"),
            // 뜻이 다른 말
            ("전성비", "전선비가 좋다"),
            ("삼성전자", "삼성전지 주가"),
            ("전자결재", "전자결제로 냈다"),
            ("developer", "developed 제품"),
            ("Tauri", "Taurine이 든 음료"),
            ("Иван", "иванович пришёл"),
        ]);
    }

    #[test]
    fn a_name_of_two_words_is_found_by_its_sound() {
        let entries = [entry("이펭 축제", &[]), entry("한강 음악 축제", &[]), entry("글렌 쿠싱", &[])];
        for (text, wanted) in [
            ("내일 입행 축제 가자", "내일 이펭 축제 가자"),
            ("입행축제를 봤어", "이펭 축제를 봤어"),
            ("이팽 축제에서 만나", "이펭 축제에서 만나"),
            ("한강 으막 축제는 언제야?", "한강 음악 축제는 언제야?"),
            ("글랜 쿠싱은 말했다", "글렌 쿠싱은 말했다"),
        ] {
            assert_eq!(fixed(text, &entries), wanted);
        }
        for text in [
            "입행 동기들이랑 저녁 먹기로 했어.",
            // 소리가 다르다.
            "이팬 축제 가자",
            // 더 긴 말이거나 말의 가운데다.
            "입행 축제장 앞에서",
            "신입행 축제",
            "입행. 축제",
            "입행\n축제",
        ] {
            assert_eq!(fixed(text, &entries), text);
        }
    }

    #[test]
    fn a_long_word_is_found_by_its_sound() {
        let entries = ["플래그스태프", "에어로스미스", "코난테크놀로지"].map(|word| entry(word, &[]));
        for (text, wanted) in [
            ("플레그스테프에 갔어", "플래그스태프에 갔어"),
            ("플레그 스테프의 대학", "플래그스태프의 대학"),
            ("애어로스미스 공연", "에어로스미스 공연"),
            ("코난태크놀로지입니다", "코난테크놀로지입니다"),
        ] {
            assert_eq!(fixed(text, &entries), wanted);
        }
        for text in ["플래그스테이프", "에어로스미스풍", "코난테크놀러지"] {
            assert_eq!(fixed(text, &entries), text);
        }
    }

    #[test]
    fn a_common_word_is_not_changed_by_its_sound() {
        kept(&[
            ("전자 결재", "전자 결제 올려 주세요."),
            ("전자 결재", "전자결제로 냈다"),
            ("전자 결제", "전자결재 서류"),
            ("이펭 축제", "입행 축재"),
            // 두 낱말을 붙인 말이다.
            ("온라인결재", "온라인결제로 냈다"),
        ]);
        assert_eq!(fixed("전자결재 서류", &[entry("전자 결재", &[])]), "전자 결재 서류");
        // 꼭 바꿀 말은 사용자가 적는다.
        assert_eq!(fixed("전자결제 서류", &[entry("전자 결재", &["전자 결제"])]), "전자 결재 서류");
    }

    #[test]
    fn a_surname_with_a_title_is_found_by_its_sound() {
        let entries = ["윤이사", "임이사님", "신 이사", "배대리"].map(|word| entry(word, &[]));
        for (text, wanted) in [
            ("유니사가 말했어", "윤이사가 말했어"),
            ("유니사님은 언제 오세요?", "윤이사님은 언제 오세요?"),
            ("이미사님께 여쭤볼게요", "임이사님께 여쭤볼게요"),
            ("시니사 자리예요", "신 이사 자리예요"),
            ("베대리한테 줘", "배대리한테 줘"),
            ("유니사에게 물어봐", "윤이사에게 물어봐"),
        ] {
            assert_eq!(fixed(text, &entries), wanted);
        }
        kept(&[
            // 다른 사람일 수 있다.
            ("정이사", "정의사가 왔어"),
            ("백이사", "배기사님이 왔어"),
            ("체부장", "채부장이 왔어"),
            // 회사다.
            ("손이사", "소니사에서 견적이 왔어요"),
            ("손이사", "소니사에는 없대요"),
            // 더 긴 말이거나 띄어 쓴 다른 말이다.
            ("윤이사", "유니사업부에서 왔어"),
            ("임이사", "이미 사 왔어"),
            ("윤이사", "유니 사과를 샀어"),
            // 성과 직함이 아니면 짧은 낱말은 소리로 찾지 않는다.
            ("이펭", "입행 동기들"),
        ]);
    }

    #[test]
    fn a_short_word_is_not_found_by_its_sound() {
        kept(&[
            ("이펭", "입행 동기들이랑 저녁 먹기로 했어."),
            ("전자결재", "전자결제로 냈다"),
            // 짧은 말은 소리가 같은 다른 말일 때가 많다.
            ("새 집", "세 집이 이사했다"),
        ]);
    }

    #[test]
    fn a_name_that_sounds_like_another_is_left() {
        let entries = [entry("이펭 축제", &[]), entry("이팽 축제", &[])];
        for text in ["입행 축제", "이펭 축제", "이팽 축제"] {
            assert_eq!(correct(text, &[], &entries), None, "{text}");
        }
        // 적어 둔 표기가 먼저다.
        let entries = [entry("이펭 축제", &[]), entry("은행 축제", &["입행 축제"])];
        assert_eq!(fixed("입행 축제", &entries), "은행 축제");
    }

    #[test]
    #[ignore = "measures the speed"]
    fn speed() {
        let sounds = ["이펭", "한강", "음악", "글렌", "새벽", "축하", "강릉", "봄날", "가을", "동백"];
        let entries: Vec<Entry> = (0..1000)
            .map(|n| entry(&format!("{}{} {} 축제", sounds[n % 10], sounds[n / 10 % 10], sounds[n / 100]), &[]))
            .collect();
        let text = "내일 입행 축제 가기 전에 강릉에서 음악을 듣고 새벽에 돌아오자. ".repeat(8);
        let started = std::time::Instant::now();
        for _ in 0..20 {
            std::hint::black_box(correct(&text, &[], &entries));
        }
        println!("{} letters, 1000 words: {:?}", text.chars().count(), started.elapsed() / 20);
    }

    #[test]
    fn a_word_in_the_dictionary_is_not_changed_to_another() {
        for entries in [
            [entry("김민정", &[]), entry("김민성", &[])],
            [entry("김민성", &[]), entry("김민정", &[])],
            [entry("김민정", &["김민성"]), entry("김민성", &[])],
        ] {
            assert_eq!(correct("김민성 씨와 김민정 씨", &[], &entries), None);
        }
    }

    #[test]
    fn letter_case_follows_the_dictionary_outside_of_foreign_sentences() {
        let entries = ["IT", "US", "Apple", "Tauri", "NPU"].map(|word| entry(word, &[]));
        assert_eq!(fixed("it 업계에서 tauri로, Hexagon npu와", &entries), "IT 업계에서 Tauri로, Hexagon NPU와");
        for text in ["I think it works.", "그가 tell us라고 했다", "an apple", "it's 좋다"] {
            assert_eq!(fixed(text, &entries), text);
        }
        assert_eq!(fixed("it works", &[entry("IT", &["it"])]), "IT works");
    }

    #[test]
    fn a_word_written_with_another_spacing_is_corrected() {
        let entries = [entry("플래그스태프", &[])];
        assert_eq!(fixed("아리조나주 플래그 스태프에서", &entries), "아리조나주 플래그스태프에서");
        assert_eq!(correct("플래그스태프의", &[], &entries), None);
        assert_eq!(fixed("플래그\n스태프", &entries), "플래그\n스태프");
        assert_eq!(fixed("글렌쿠싱은", &[entry("글렌 쿠싱", &[])]), "글렌 쿠싱은");
        assert_eq!(fixed("Open AI의 GPT5.5", &[entry("OpenAI", &[]), entry("GPT 5", &[])]), "OpenAI의 GPT 5.5");
        assert_eq!(fixed("전 성비가 좋다", &[entry("전성비", &["전 성비"])]), "전성비가 좋다");
    }

    #[test]
    fn words_that_only_line_up_across_a_space_are_kept() {
        kept(&[
            ("시리", "세 시 리허설입니다"),
            ("정아", "정 아니면 말고"),
            ("정아", "정 아는 사람이 없으면"),
            ("이유", "이 유리는 깨졌다"),
            ("한국", "한 국가 안에서"),
            ("나이", "나 이 말 처음 들어"),
            ("수도", "그럴 수 도 있다"),
            ("우리은행", "우리 은행에는 돈이 없다"),
            ("서울시장", "서울 시장에서 만나요"),
            ("강남대로변", "강남 대로변두리"),
            ("everyday", "every day 운동"),
            ("Login", "log in 버튼"),
        ]);
    }

    #[test]
    fn listed_spellings_are_replaced_only_at_the_start_of_a_word() {
        let entries = [entry("Hexagon", &["헥사곤", "핵사곤"]), entry("Tauri", &["타우리"])];
        assert_eq!(fixed("헥사곤 NPU와 타우리로", &entries), "Hexagon NPU와 Tauri로");
        assert_eq!(fixed("스타우리, tauri, Taurine", &entries), "스타우리, Tauri, Taurine");
    }

    #[test]
    fn a_short_listed_spelling_is_replaced_only_as_a_whole_word() {
        let entries = [entry("Git", &["깃"]), entry("Jira", &["지라"])];
        assert_eq!(
            fixed("깃으로 관리하고 지라에 적는다. 깃, 지라", &entries),
            "Git으로 관리하고 Jira에 적는다. Git, Jira"
        );
        for text in ["깃발을 들고", "지라시를 돌렸다"] {
            assert_eq!(fixed(text, &entries), text);
        }
        assert_eq!(fixed("헥사곤용 코드", &[entry("Hexagon", &["헥사곤"])]), "Hexagon용 코드");
    }

    #[test]
    fn a_word_is_found_inside_text_without_spaces() {
        let entries = [
            entry("Hexagon", &["ヘキサゴン"]),
            entry("Snapdragon", &["骁龙"]),
            entry("Tauri", &[]),
            entry("AI", &["アイ"]),
            entry("Kana", &["かな"]),
        ];
        assert_eq!(fixed("私はヘキサゴンを使う", &entries), "私はHexagonを使う");
        assert_eq!(fixed("我们使用骁龙芯片", &entries), "我们使用Snapdragon芯片");
        assert_eq!(fixed("私はtauriを使う", &entries), "私はTauriを使う");
        for text in ["冷たいアイスを食べる", "静かな部屋", "ミヘキサゴン", "ヘキサゴンズ"] {
            assert_eq!(fixed(text, &entries), text);
        }
    }

    #[test]
    fn a_saved_dictionary_is_read_even_if_its_fields_differ() {
        let saved = r#"[{"word":"Hexagon","heard":["헥사곤"]}]"#;
        assert_eq!(serde_json::from_str::<Vec<Entry>>(saved).unwrap(), [entry("Hexagon", &["헥사곤"])]);
        let other = r#"[{"word":"Hexagon","new":1}]"#;
        assert_eq!(serde_json::from_str::<Vec<Entry>>(other).unwrap(), [entry("Hexagon", &[])]);
    }

    #[test]
    fn the_longest_entry_wins() {
        let entries = [entry("코난", &["코낭"]), entry("코난테크놀로지", &["코낭 테크놀로지"])];
        assert_eq!(fixed("코낭 테크놀로지와 코낭", &entries), "코난테크놀로지와 코난");
    }

    #[test]
    fn word_times_follow_the_corrected_text() {
        let word = |text: &str, start_ms| Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 };
        let words = [word("그", 0), word("플래그", 100), word("스태프의", 200), word("대학", 300)];
        let (text, words) = correct("그 플래그 스태프의 대학", &words, &[entry("플래그스태프", &[])]).unwrap();
        assert_eq!(text, "그 플래그스태프의 대학");
        let got: Vec<_> = words.iter().map(|w| (w.text.as_str(), w.start_ms, w.end_ms)).collect();
        assert_eq!(got, [("그", 0, 100), ("플래그스태프의", 100, 300), ("대학", 300, 400)]);
    }

    #[test]
    fn a_word_time_covers_the_corrected_part_of_its_text() {
        let words = [Word { text: "使用骁龙芯片".to_owned(), start_ms: 0, end_ms: 900 }];
        let (_, words) = correct("使用骁龙芯片。", &words, &[entry("Snapdragon", &["骁龙"])]).unwrap();
        assert_eq!(words[0].text, "使用Snapdragon芯片");
    }

    #[test]
    fn any_text_is_accepted() {
        let entries = [entry("Hexagon", &["헥사곤", "👍", "…"]), entry("각", &[]), entry("مرحبا", &[])];
        for text in
            ["", " \n ", "...!?", "👨\u{200d}👩\u{200d}👧", "\u{1112}\u{1166}\u{11a8}", "العربية مرحبا", "İ ß ﬀ"]
        {
            assert_eq!(fixed(text, &entries), text);
        }
        let long = "헥사곤 ".repeat(20_000);
        assert_eq!(fixed(&long, &entries), "Hexagon ".repeat(20_000));
    }

    #[test]
    fn words_that_cannot_be_located_are_left_alone() {
        let words = [Word { text: "다른".to_owned(), start_ms: 0, end_ms: 10 }];
        assert_eq!(correct("헥사곤", &words, &[entry("Hexagon", &["헥사곤"])]).unwrap().1, words);
    }
}
