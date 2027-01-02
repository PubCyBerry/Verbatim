//! 언어 모델의 답을 말한 낱말의 옮겨 적기로 제한한다.
//!
//! 답에 적을 수 있는 것은 말한 낱말을 차례대로 옮긴 것, 문장 부호, 줄바꿈, 목록의 표시뿐이다. 낱말은 건너뛸 수 있다. 목록에서는 줄의
//! 끝말을 "-기", "-음"이나 조사를 뗀 꼴로 바꿀 수 있다. 꼴은 틀린 것까지 넉넉히 만들고, 어느 것을 적을지는 모델이 고른다.
//!
//! token의 경계와 상관없도록 UTF-8의 바이트로 맞춘다. 한 글자가 여러 낱말의 처음일 수 있어 있을 수 있는 자리를 모두 들고 간다.

use std::collections::{BTreeMap, BTreeSet};

use super::drops::{CUES, FILLERS};
use crate::{refine::words::has_hangul, text::unspaced};

const MARKS: &[u8] = b",.?!:";
const WIDE_MARKS: [&str; 4] = ["、", "。", "？", "！"];

/// 낱말의 꼴을 적을 수 있는 곳.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Use {
    /// 어디에나.
    Plain,
    /// 목록의 항목 안.
    Item,
    /// 항목의 끝이나, 목록 앞의 머리글의 끝.
    Last,
}

#[derive(Clone, Debug)]
struct Word {
    /// 뒤의 부호를 뗀 낱말.
    plain: String,
    marks: String,
    forms: Vec<(String, Use)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum At {
    /// 줄의 처음. 빈 줄을 하나 더 둘 수 있으면 true.
    Line(bool),
    Dash,
    /// 지금까지 적은 번호의 자릿수.
    Number(u8),
    Dot,
    /// 빈칸을 적은 뒤. 낱말이 와야 한다.
    Space,
    /// 낱말의 꼴과, 그 가운데 적은 바이트의 수.
    Word(u16, u16, u16),
    /// 여러 바이트인 부호의 종류와, 적은 바이트의 수.
    Mark(u8, u8),
    /// 낱말 뒤. 이어서 적은 부호의 수.
    After(u8),
    /// 줄의 끝에서만 쓰는 꼴의 뒤.
    Ended,
    /// 머리글의 쌍점 뒤. 줄을 바꿔야 한다.
    Colon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    /// 아직 적을 수 있는 첫 낱말.
    next: u16,
    item: bool,
    at: At,
}

const START: Place = Place { next: 0, item: false, at: At::Line(false) };

/// 말한 글 하나를 옮겨 적는 동안의 자리.
#[derive(Clone, Debug)]
pub struct Copy {
    words: Vec<Word>,
    /// 낱말을 띄어 쓰지 않는 글인지 여부.
    joined: bool,
    places: Vec<Place>,
}

impl Copy {
    pub fn new(said: &str) -> Self {
        let joined = said.contains(|c| ('ぁ'..='ヿ').contains(&c));
        let words = pieces(said, joined).into_iter().filter_map(|piece| Word::read(&piece)).collect();
        Self { words, joined, places: vec![START] }
    }

    /// 지금 자리에 이어 적어도 되는지 여부. `bytes`는 글자의 중간에서 끝나도 된다.
    pub fn fits(&self, bytes: &[u8]) -> bool {
        !bytes.is_empty() && !self.after(bytes).is_empty()
    }

    /// 적은 것으로 하고 자리를 옮긴다.
    pub fn take(&mut self, bytes: &[u8]) {
        self.places = self.after(bytes);
    }

    /// 여기서 답을 끝내도 되는지 여부.
    pub fn may_end(&self) -> bool {
        self.places.iter().any(|place| place.ends())
    }

    fn after(&self, bytes: &[u8]) -> Vec<Place> {
        let mut places = self.places.clone();
        for &byte in bytes {
            let mut next = Vec::new();
            for &place in &places {
                self.step(place, byte, &mut |place| next.push(place));
            }
            next.sort_unstable();
            next.dedup();
            places = next;
            if places.is_empty() {
                break;
            }
        }
        places
    }

    /// 다 적은 글 `answer`에 옮긴 낱말마다 그것이 끝나는 자리. 뺀 낱말은 `None`이고, 옮겨 적은 글이 아니면 전체가 `None`이다. 같은 낱말이
    /// 여럿이면 첫째는 앞의 것을, 둘째는 뒤의 것을 옮긴 것으로 본다.
    pub fn kept(&self, answer: &str) -> Option<[Vec<Option<usize>>; 2]> {
        let mut steps: Vec<BTreeMap<Place, [Place; 2]>> = Vec::new();
        let mut places = vec![START];
        for &byte in answer.as_bytes() {
            let mut from: BTreeMap<Place, [Place; 2]> = BTreeMap::new();
            for &place in &places {
                self.step(place, byte, &mut |next| {
                    let [early, late] = from.entry(next).or_insert([place; 2]);
                    *early = place.min(*early);
                    *late = place.max(*late);
                });
            }
            places = from.keys().copied().collect();
            steps.push(from);
        }
        let ends = || places.iter().copied().filter(|place| place.ends());
        let back = |mut place: Place, side: usize| {
            let mut kept = vec![None; self.words.len()];
            for (at, from) in steps.iter().enumerate().rev() {
                // 줄의 끝에서만 쓰는 꼴은 뒤의 부호까지 `Ended`다. 거꾸로 가므로 낱말의 끝이 남는다.
                if matches!(place.at, At::After(0) | At::Ended) {
                    kept[usize::from(place.next) - 1] = Some(at + 1);
                }
                place = from[&place][side];
            }
            kept
        };
        Some([back(ends().min()?, 0), back(ends().max()?, 1)])
    }

    /// 말한 낱말과 그 뒤의 부호.
    pub fn words(&self) -> impl Iterator<Item = (&str, &str)> {
        self.words.iter().map(|word| (word.plain.as_str(), word.marks.as_str()))
    }

    fn step(&self, place: Place, byte: u8, out: &mut dyn FnMut(Place)) {
        let to = |at| Place { at, ..place };
        match place.at {
            At::Line(blank) => {
                match byte {
                    b'-' => out(to(At::Dash)),
                    b'1'..=b'9' => out(to(At::Number(1))),
                    // 엔진이 답의 앞에 붙은 빈칸을 지운다.
                    b' ' if place == START => out(place),
                    b'\n' if blank => out(to(At::Line(false))),
                    _ => {}
                }
                self.begin(place, byte, out);
            }
            At::Number(1) if byte.is_ascii_digit() => out(to(At::Number(2))),
            At::Number(_) if byte == b'.' => out(to(At::Dot)),
            At::Dash | At::Dot if byte == b' ' => out(Place { at: At::Space, item: true, ..place }),
            At::Space => self.begin(place, byte, out),
            At::Word(word, form, at) => {
                if self.words[usize::from(word)].forms[usize::from(form)].0.as_bytes()[usize::from(at)] == byte {
                    out(self.wrote(place, word, form, at + 1));
                }
            }
            At::Mark(mark, at) => {
                let bytes = WIDE_MARKS[usize::from(mark)].as_bytes();
                if bytes[usize::from(at)] == byte {
                    let done = usize::from(at) + 1 == bytes.len();
                    out(to(if done { At::After(1) } else { At::Mark(mark, at + 1) }));
                }
            }
            At::After(marks) => {
                match byte {
                    b' ' => out(to(At::Space)),
                    b'\n' => out(Place { at: At::Line(true), item: false, ..place }),
                    // 말하지 않은 머리글을 만들지 않도록, 줄 가운데의 쌍점은 항목 안이나 말한 글에 있던 곳에만 적는다.
                    b':' if !place.item && !self.words[usize::from(place.next) - 1].marks.contains(':') => {
                        out(to(At::Colon))
                    }
                    _ if MARKS.contains(&byte) && marks < 3 => out(to(At::After(marks + 1))),
                    _ => {}
                }
                if self.joined {
                    for (mark, text) in (0..).zip(WIDE_MARKS) {
                        if text.as_bytes()[0] == byte && marks < 3 {
                            out(to(At::Mark(mark, 1)));
                        }
                    }
                    self.begin(place, byte, out);
                }
            }
            At::Ended => match byte {
                b'\n' if place.item => out(Place { at: At::Line(true), item: false, ..place }),
                b'.' | b',' if place.item => out(to(At::Ended)),
                b':' => out(to(if place.item { At::After(1) } else { At::Colon })),
                _ => {}
            },
            At::Colon if byte == b'\n' => out(Place { at: At::Line(true), item: false, ..place }),
            _ => {}
        }
    }

    /// 아직 적지 않은 낱말 가운데 `byte`로 시작하는 것을 적기 시작한다.
    fn begin(&self, place: Place, byte: u8, out: &mut dyn FnMut(Place)) {
        for (word, said) in (0..).zip(&self.words).skip(usize::from(place.next)) {
            for (form, (text, usage)) in (0..).zip(&said.forms) {
                if text.as_bytes()[0] == byte && (*usage != Use::Item || place.item) {
                    out(self.wrote(place, word, form, 1));
                }
            }
        }
    }

    fn wrote(&self, place: Place, word: u16, form: u16, at: u16) -> Place {
        let (text, usage) = &self.words[usize::from(word)].forms[usize::from(form)];
        if usize::from(at) < text.len() {
            // 어디에서 건너뛰어 왔는지는 그 뒤에 적을 수 있는 것을 바꾸지 않는다. 남기면 자리가 낱말 수의 제곱만큼 늘어난다.
            return Place { next: word, at: At::Word(word, form, at), ..place };
        }
        Place { next: word + 1, at: if *usage == Use::Last { At::Ended } else { At::After(0) }, ..place }
    }
}

impl Place {
    fn ends(self) -> bool {
        matches!(self.at, At::After(_)) || self.at == At::Ended && self.item
    }
}

/// 빈칸으로 나눈 낱말. 띄어 쓰지 않는 글은 글자마다 나누고, 숫자와 로마자, 간투어와 거두는 말은 이어 둔다.
fn pieces(said: &str, joined: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in said.split_whitespace() {
        let mut fresh = true;
        let mut filler = 0;
        for (at, c) in word.char_indices() {
            if joined && at >= filler {
                let starts = FILLERS.iter().chain(&CUES).filter(|one| !one.is_ascii() && word[at..].starts_with(**one));
                filler = at + starts.map(|one| one.len()).max().unwrap_or(0);
                fresh |= filler > at;
            }
            let inside = at < filler && !fresh;
            let mark = MARKS.contains(&(c as u32).try_into().unwrap_or(0))
                || WIDE_MARKS.iter().any(|mark| mark.starts_with(c));
            let apart =
                joined && !inside && !mark && (unspaced(c) || out.last().is_some_and(|last| last.ends_with(unspaced)));
            match out.last_mut().filter(|_| !fresh && !apart) {
                Some(last) => last.push(c),
                None => out.push(c.to_string()),
            }
            fresh = false;
        }
    }
    out
}

impl Word {
    fn read(piece: &str) -> Option<Self> {
        let is_mark =
            |c: char| c.is_ascii() && MARKS.contains(&(c as u8)) || WIDE_MARKS.iter().any(|mark| mark.starts_with(c));
        let plain = piece.trim_end_matches(is_mark);
        if plain.is_empty() {
            return None;
        }
        let mut forms = BTreeSet::new();
        let mut add = |form: String, usage: Use| {
            if !form.is_empty() && (usage == Use::Plain || form != plain) {
                forms.insert((form, usage));
            }
        };
        add(plain.to_owned(), Use::Plain);
        let first = plain.chars().next().filter(char::is_ascii_alphabetic);
        if let Some(first) = first {
            let other =
                if first.is_ascii_lowercase() { first.to_ascii_uppercase() } else { first.to_ascii_lowercase() };
            add(format!("{other}{}", &plain[1..]), Use::Plain);
        }
        if has_hangul(plain) {
            for josa in ["을", "를", "이", "가"] {
                if let Some(bare) = plain.strip_suffix(josa) {
                    add(bare.to_owned(), Use::Item);
                }
            }
            for help in HELPS {
                if let Some(deed) = plain.strip_suffix(help) {
                    add([deed, " ", help].concat(), Use::Plain);
                }
            }
            ends(plain).into_iter().for_each(|form| add(form, Use::Last));
        }
        Some(Self {
            plain: plain.to_owned(),
            marks: piece[plain.len()..].to_owned(),
            forms: forms.into_iter().collect(),
        })
    }
}

/// 앞의 동사와 띄어 써도 뜻이 같은 말.
const HELPS: [&str; 10] = ["줘", "줘요", "주세요", "주시고", "줄래", "줄래요", "놔", "놔줘", "둬", "봐"];

/// 명사 뒤에서 떼어도 되는 말.
#[rustfmt::skip]
const TAILS: [&str; 43] = [
    "이고요", "이고", "고요", "고", "이며", "며", "이에요", "예요", "입니다", "이야", "야", "이랑", "랑", "하고", "과", "와", "을", "를", "은", "는", "이", "가", "도",
    "인데요", "인데", "이거든요", "거든요", "이라", "라", "이요", "요", "하면", "하면요", "해", "해요", "해서", "합니다", "하세요", "하기", "면요", "하자면", "이라는", "에요",
];

/// 동사와 형용사의 어간 뒤에 오는 말.
#[rustfmt::skip]
const ENDINGS: [&str; 56] = [
    "기", "서야", "어서야", "아서야", "고", "시고", "으시고", "셨고", "으셨고", "지만", "는데", "은데", "며", "으며", "면", "으면", "시면", "으시면", "세요", "으세요", "거나", "습니다", "기로", "다가", "다", "다는", "다고", "는다",
    "는다는", "는", "은", "던", "네", "네요", "더라", "대", "래", "자", "도록", "게", "을게", "을", "지", "서", "아서", "어서", "아", "어", "아야", "어야", "십시오", "으십시오", "시는", "시겠어요", "니까", "으니까",
];

/// 목록의 끝에 적을 수 있는 `word`의 다른 꼴. 말이 되지 않는 것도 들어 있다.
fn ends(word: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let whole = match word {
        "게" | "건" | "거" | "거야" | "거예요" | "겁니다" | "거고" | "거고요" | "거랑" | "걸" | "게요" => {
            &["것", "거", "일"][..]
        }
        "주시고" | "주시고요" | "주시면" => &["주세요", "주기"],
        "주고" | "주고요" => &["줘", "주세요"],
        _ => &[],
    };
    out.extend(whole.iter().map(|&form| form.to_owned()));
    out.extend(TAILS.iter().filter_map(|tail| word.strip_suffix(tail)).map(str::to_owned));
    // "점검"의 "점검하기"
    out.push(format!("{word}하기"));
    let bare = word.strip_suffix('요').unwrap_or(word);
    let mut stems = vec![bare.to_owned()];
    for word in [word, bare] {
        stems.extend(ENDINGS.iter().filter_map(|tail| word.strip_suffix(tail)).map(str::to_owned));
    }
    // "합니다"의 "합", "끓인"의 "끓인"
    stems.extend(bare.strip_suffix("니다").map(str::to_owned));
    for stem in stems.clone() {
        opened(&stem, &mut stems);
    }
    for stem in stems.iter().filter(|stem| stem.chars().next_back().is_some_and(|c| split(c).is_some())) {
        out.push(format!("{stem}기"));
        named(stem, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

/// 첫소리, 가운뎃소리, 받침.
fn split(c: char) -> Option<(u32, u32, u32)> {
    let index = (c as u32).checked_sub('가' as u32).filter(|&index| index < 11172)?;
    Some((index / 588, index % 588 / 28, index % 28))
}

fn join(first: u32, middle: u32, last: u32) -> char {
    char::from_u32('가' as u32 + first * 588 + middle * 28 + last).expect("a syllable")
}

/// 받침과 줄어든 어미를 풀어 어간이 될 수 있는 것을 더한다. "끓인"의 "끓이", "했"의 "하", "줬"의 "주"
fn opened(stem: &str, out: &mut Vec<String>) {
    let Some((first, middle, last)) = stem.chars().next_back().and_then(split) else { return };
    let head = &stem[..stem.len() - 3];
    // ㄴ, ㄹ, ㅂ, ㅆ
    if [4, 8, 17, 20].contains(&last) {
        out.push(format!("{head}{}", join(first, middle, 0)));
    }
    // ㅐ, ㅕ, ㅝ, ㅘ, ㅙ, ㅓ, ㅏ에 줄어든 모음
    let full: &[u32] = match middle {
        1 => &[0],
        6 => &[20],
        14 => &[13],
        9 => &[8],
        10 => &[11],
        4 | 0 => &[18],
        _ => &[],
    };
    if last == 0 || last == 20 {
        out.extend(full.iter().map(|&middle| format!("{head}{}", join(first, middle, 0))));
        // "늘었"의 "늘"
        if first == 11 && matches!(middle, 0 | 4) && !head.is_empty() {
            out.push(head.to_owned());
        }
        // "골라"의 "고르"
        if let Some((a, b, 8)) = head.chars().next_back().and_then(split)
            && first == 5
        {
            out.push(format!("{}{}르", &head[..head.len() - 3], join(a, b, 0)));
        }
    }
}

/// 어간을 "-음"으로 맺은 꼴. "가까움"과 "가깝음"처럼 둘 가운데 하나는 틀린 것일 수 있다.
fn named(stem: &str, out: &mut Vec<String>) {
    let Some((first, middle, last)) = stem.chars().next_back().and_then(split) else { return };
    let head = &stem[..stem.len() - 3];
    match last {
        0 => out.push(format!("{head}{}", join(first, middle, 16))),
        // ㄻ
        8 => out.push(format!("{head}{}", join(first, middle, 10))),
        _ => out.push(format!("{stem}음")),
    }
    if last == 17 {
        out.push(format!("{head}{}움", join(first, middle, 0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fits(said: &str, answer: &str) -> bool {
        let mut copy = Copy::new(said);
        for &byte in answer.as_bytes() {
            if !copy.fits(&[byte]) {
                return false;
            }
            copy.take(&[byte]);
        }
        assert_eq!(copy.may_end(), copy.kept(answer).is_some());
        copy.may_end()
    }

    #[test]
    fn an_answer_may_skip_words_and_set_marks() {
        let said = "음 회의는 수요일 아니 목요일에 해요.";
        assert!(fits(said, "회의는 목요일에 해요."));
        assert!(fits(said, "회의는, 수요일!\n해요"));
        assert!(!fits(said, "회의는 금요일에 해요."));
        assert!(!fits(said, "목요일에 회의는 해요."));
        assert!(!fits(said, "회의는 목요일"));
        assert!(!fits(said, "회의: 목요일에 해요."));
        assert!(!fits(said, "회의 는"));
        assert!(fits("문 좀 닫아줘.", "문 좀 닫아 줘."));
        assert_eq!(
            Copy::new("가요 가요 나").kept("가요 나."),
            Some([vec![Some(6), None, Some(10)], vec![None, Some(6), Some(10)]]),
            "either of the same words may be the one that was kept"
        );
    }

    #[test]
    fn a_list_may_change_how_its_lines_end() {
        let said = "이 집을 고른 이유는 일단 역에서 가깝고 햇빛이 잘 들고 전원을 켰고 관리비가 싸기 때문이에요.";
        assert!(fits(said, "이 집을 고른 이유:\n- 역에서 가까움\n- 햇빛이 잘 듦\n- 전원 켜기\n- 관리비가 쌈"));
        assert!(!fits(said, "이 집을 고른 이유 역에서 가까움"));
        assert!(!fits(said, "이 집을 고른 이유:\n100. 역에서 가까움"));
        assert!(fits("이번 달에 고칠 데가 전등하고 문손잡이예요.", "이번 달에 고칠 데:\n- 전등\n- 문손잡이"));
        let said =
            "할 게 라면을 끓인 다음에 로고는 정했고요 인대가 늘어났고 담당자를 골라 주시고요 추가합니다 신고하세요";
        assert!(fits(
            said,
            "할 것:\n1. 라면 끓이기\n2. 로고는 정함\n3. 인대가 늘어남\n4. 담당자 고르기\n5. 추가하기\n6. 신고하기"
        ));
    }

    #[test]
    fn a_language_without_spaces_is_copied_letter_by_letter() {
        let said = "えーと、明日は10時に行きます。";
        assert!(fits(said, "明日は10時に行きます。"));
        assert!(!fits(said, "내일은 10時に行きます。"));
        assert!(!fits(said, "明日は1時に行きます。"));
    }

    #[test]
    fn a_letter_may_be_split_between_tokens() {
        let mut copy = Copy::new("가나 다라");
        let bytes = "다라".as_bytes();
        assert!(copy.fits(&bytes[..4]) && !copy.fits(&bytes[1..]));
        copy.take(&bytes[..4]);
        assert!(!copy.may_end() && copy.fits(&bytes[4..]));
    }
}
