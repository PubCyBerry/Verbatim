//! 활용과 조사만 다른 낱말인지 견준다. 형태소 분석기 없이, 같은 앞부분 뒤에 남은 것이 모두 어미나 조사인지 본다.

use std::{collections::HashSet, sync::OnceLock};

use crate::refine::words::{is_hangul, is_josas};

/// 글자를 말소리의 줄로 바꾼다. "와"와 "오아", "마셔"와 "마시어"가 같아지도록 겹모음과 겹받침을 나눈다.
pub fn sounds(text: &str) -> Vec<char> {
    const FIRST: [char; 19] = [
        'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ',
        'ㅎ',
    ];
    const MIDDLE: [&str; 21] = [
        "ㅏ", "ㅐ", "ㅣㅏ", "ㅣㅐ", "ㅓ", "ㅔ", "ㅣㅓ", "ㅣㅔ", "ㅗ", "ㅗㅏ", "ㅗㅐ", "ㅗㅣ", "ㅣㅗ", "ㅜ", "ㅜㅓ",
        "ㅜㅔ", "ㅜㅣ", "ㅣㅜ", "ㅡ", "ㅡㅣ", "ㅣ",
    ];
    const LAST: [&str; 28] = [
        "", "ㄱ", "ㄲ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ", "ㄹㅅ", "ㄹㅌ", "ㄹㅍ",
        "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅆ", "ㅇㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ", "ㅍ", "ㅎ",
    ];
    let mut out = Vec::new();
    for (i, c) in text.chars().enumerate() {
        if !is_hangul(c) {
            out.push(c);
            continue;
        }
        let at = (c as u32 - 0xac00) as usize;
        let (first, middle, last) = (at / 588, at / 28 % 21, at % 28);
        // 첫소리의 이응은 소리가 없다. 낱말의 처음에서만 적는다.
        if first != 11 || i == 0 {
            out.push(FIRST[first]);
        }
        // "해"는 "하아", "돼"는 "되어"다.
        match (first, middle) {
            (18, 1) => out.extend(['ㅏ', 'ㅏ']),
            (3, 10) => out.extend(['ㅗ', 'ㅣ', 'ㅓ']),
            _ => out.extend(MIDDLE[middle].chars()),
        }
        out.extend(LAST[last].chars());
    }
    out
}

/// 어미의 앞에 오는 말.
const BEFORE: [&str; 9] = ["시", "으시", "았", "었", "겠", "ㅆ", "셨", "으셨", "였"];

#[rustfmt::skip]
const ENDINGS: [&str; 170] = [
    "아야겠다", "어야겠다", "아야겠어", "어야겠어", "아야겠네", "어야겠네",
    "고", "고요", "고서", "고는", "곤", "기", "기는", "긴", "기를", "기가", "기도", "기만", "기로", "기에", "기엔", "ㅁ", "음", "면", "으면", "면은", "면요", "으면요",
    "면서", "으면서", "며", "으며", "니", "으니", "니까", "으니까", "니까요", "으니까요", "아서", "어서", "서", "아서요", "어서요", "아서야", "어서야", "아", "어", "아요", "어요", "요", "아야", "어야", "아도", "어도",
    "다", "ㄴ다", "는다", "ㅂ니다", "습니다", "ㅂ니까", "습니까", "세요", "으세요", "셔요", "십시오", "ㅂ시다", "읍시다", "자", "자고", "자는", "자면", "자고요",
    "ㄹ게", "을게", "ㄹ게요", "을게요", "ㄹ까", "을까", "ㄹ까요", "을까요", "ㄹ래", "을래", "ㄹ래요", "을래요", "ㄹ", "을", "ㄴ", "은", "는", "던", "지", "지요", "죠", "지만", "지는", "지도", "지를", "질",
    "는지", "ㄴ지", "은지", "ㄹ지", "을지", "는지요", "는데", "은데", "ㄴ데", "는데요", "은데요", "ㄴ데요", "다가", "려고", "으려고", "려면", "으려면", "러", "으러", "도록", "게", "게요", "네", "네요",
    "구나", "거든", "거든요", "잖아", "잖아요", "더라", "더라고", "더라고요", "라", "으라", "라고", "으라고", "래", "으래", "래요", "으래요", "ㄴ대", "는대", "대", "대요", "ㄴ대요", "는대요", "ㄴ다고", "는다고", "다고", "다는", "ㄴ다는", "는다는",
    "자마자", "야", "야지", "재", "재요", "너라", "거라", "란다", "련다", "느라", "든지", "거나", "나요", "나", "는가", "ㄴ가", "ㄴ가요", "는가요", "다면", "ㄴ다면",
];

/// 명사 뒤에서 문장을 맺거나 잇는 말.
#[rustfmt::skip]
const COPULAS: [&str; 48] = [
    "이고", "고", "이고요", "고요", "이에요", "에요", "예요", "이야", "야", "입니다", "ㅂ니다", "이다", "다", "임", "ㅁ", "이라", "라", "이라서", "라서", "이라고", "라고", "이라는", "라는",
    "인데", "ㄴ데", "인데요", "ㄴ데요", "이지", "지", "이죠", "죠", "이지만", "지만", "이니까", "니까", "이었고", "였고", "이었어", "였어", "이었어요", "였어요", "인", "입니다만", "인지", "이래", "이래요", "래", "래요",
];

/// 명사를 동사로 만드는 말.
const MAKERS: [&str; 5] = ["하", "되", "시키", "드리", "당하"];

fn set(words: &[&str]) -> HashSet<Vec<char>> {
    words.iter().map(|word| sounds(&format!("ㅇ{word}"))[1..].to_vec()).map(no_quiet).collect()
}

/// 어미만 따로 적은 말의 처음에 있는 소리 없는 이응을 뺀다.
fn no_quiet(mut sounds: Vec<char>) -> Vec<char> {
    if sounds.first() == Some(&'ㅇ') {
        sounds.remove(0);
    }
    sounds
}

/// 동사나 형용사의 어간 뒤에 올 수 있는 말인지 여부.
fn is_ending(rest: &[char]) -> bool {
    static ENDS: OnceLock<HashSet<Vec<char>>> = OnceLock::new();
    static BEFORES: OnceLock<HashSet<Vec<char>>> = OnceLock::new();
    let ends = ENDS.get_or_init(|| set(&ENDINGS));
    let befores = BEFORES.get_or_init(|| set(&BEFORE));
    fn go(rest: &[char], ends: &HashSet<Vec<char>>, befores: &HashSet<Vec<char>>, left: usize) -> bool {
        ends.contains(rest)
            || left > 0
                && (1..rest.len().min(4))
                    .any(|at| befores.contains(&rest[..at]) && go(&rest[at..], ends, befores, left - 1))
    }
    rest.is_empty() || go(rest, ends, befores, 3)
}

/// 명사 뒤에 올 수 있는 말인지 여부.
fn is_tail(rest: &[char], text: &str) -> bool {
    static COPULA: OnceLock<HashSet<Vec<char>>> = OnceLock::new();
    static MAKER: OnceLock<HashSet<Vec<char>>> = OnceLock::new();
    let copulas = COPULA.get_or_init(|| set(&COPULAS));
    let makers = MAKER.get_or_init(|| set(&MAKERS));
    rest.is_empty()
        || is_josas(text)
        || copulas.contains(rest)
        || (1..rest.len().min(6)).any(|at| makers.contains(&rest[..at]) && is_ending(&rest[at..]))
        || makers.contains(rest)
}

/// `word`에서 앞의 `count` 글자를 뺀 것이 조사나 "~이다", "~하다"의 활용이면 true. 명사 `word[..count]`의 뒤로 본다.
fn noun_tail(word: &str, count: usize) -> bool {
    let rest: String = word.chars().skip(count).collect();
    // "화분들도"
    let rest = rest.strip_prefix('들').map_or(rest.clone(), str::to_owned);
    // "내용은요"
    if rest.strip_suffix('요').is_some_and(is_josas) {
        return true;
    }
    is_tail(&no_quiet(sounds(&rest)), &rest)
}

/// `word`가 조사나 어미로 끝난 것일 수 있는지 여부. 줄기가 정말 있는 말인지는 보지 않는다.
pub(crate) fn may_inflect(word: &str) -> bool {
    /// 이만큼 긴 말은 끝의 받침 하나만 보고 활용으로 보지 않는다. "실용음악개론"
    const LONG: usize = 5;
    let count = word.chars().count();
    let all = sounds(word);
    let vowel = |c: &char| ('ㅏ'..='ㅣ').contains(c);
    // 받침 ㅆ은 "먹었노"처럼 동사와 형용사에만 있다.
    let past = |c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 20;
    // "올리므로"에서 조사처럼 보이는 "로"를 뗀 것.
    word.ends_with('므')
        || word.contains(past)
        || (1..count).any(|at| noun_tail(word, at))
        || (2..all.len() - usize::from(count >= LONG)).any(|at| all[..at].iter().any(vowel) && is_ending(&all[at..]))
}

/// 첫소리가 같은지 여부. 어간이 같으면 첫소리도 같으므로, 다르면 더 견주지 않는다.
pub fn starts_alike(a: &str, b: &str) -> bool {
    let first =
        |text: &str| text.chars().next().map(|c| if is_hangul(c) { (c as u32 - 0xac00) / 588 } else { c as u32 });
    first(a) == first(b)
}

/// "꺼"와 "끄기"가 같아지도록, 한 글자 어간의 "ㅡ"가 준 것을 되살린다. "끄어"
fn unfolded(word: &str) -> std::borrow::Cow<'_, str> {
    const PAIRS: [(char, &str); 6] =
        [('꺼', "끄어"), ('껐', "끄었"), ('써', "쓰어"), ('썼', "쓰었"), ('떠', "뜨어"), ('떴', "뜨었")];
    let mut chars = word.chars();
    let found = chars.next().and_then(|first| PAIRS.iter().find(|(short, _)| *short == first));
    let rest = chars.as_str();
    // "꺼내"와 "떠나"는 다른 말이다.
    match found {
        Some((_, long))
            if rest.is_empty()
                || ["요", "서", "도", "야", "줘", "라", "어", "고", "다", "음", "습"]
                    .iter()
                    .any(|tail| rest.starts_with(tail)) =>
        {
            format!("{long}{rest}").into()
        }
        _ => word.into(),
    }
}

/// 활용이나 조사만 다른 말인지 여부. "기다렸다가"와 "기다린", "집세도"와 "집세가", "로그인을"과 "로그인하기"
pub fn kin(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b) = (&*unfolded(a), &*unfolded(b));
    if !starts_alike(a, b) {
        return false;
    }
    if a.is_ascii() && b.is_ascii() {
        return english(a) == english(b);
    }
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    // 한 글자 명사는 조사가 붙은 것만 본다. "장을"과 "장"
    if (1..=same).rev().any(|count| noun_tail(a, count) && noun_tail(b, count) && (count > 1 || is_noun(a, b))) {
        return true;
    }
    let (a, b) = (sounds(a), sounds(b));
    let common = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let vowel = |c: &char| ('ㅏ'..='ㅣ').contains(c);
    (2..=common).rev().any(|at| {
        let (x, y) = (&a[at..], &b[at..]);
        a[..at].iter().any(vowel) && (is_ending(x) && is_ending(y) || irregular(x, y) || irregular(y, x))
    })
}

fn is_noun(a: &str, b: &str) -> bool {
    let tail = |word: &str| word.chars().skip(1).collect::<String>();
    // "옷이에요"와 "옷", "나야"와 "나". "사고"와 "사"는 동사일 수 있다.
    let links = |tail: &str| tail.starts_with('이') || matches!(tail, "야" | "입니다" | "임");
    let copular = [a, b].iter().all(|word| links(&tail(word)));
    let bare = [a, b].iter().any(|word| tail(word).is_empty());
    [a, b]
        .iter()
        .map(|word| tail(word))
        .all(|tail| tail.is_empty() || is_josas(&tail) || (bare || copular) && links(&tail))
}

/// 어간의 끝이 바뀌는 활용. "추워"와 "춥고", "들어"와 "듣고", "멂"과 "멀고", "지어"와 "짓고", "써"와 "쓰고"
fn irregular(x: &[char], y: &[char]) -> bool {
    let after = |rest: &[char], c: char| rest.first() == Some(&c) && is_ending(&rest[1..]);
    after(x, 'ㅂ') && (after(y, 'ㅜ') || after(y, 'ㅗ'))
        || after(x, 'ㄷ') && after(y, 'ㄹ')
        || ['ㅅ', 'ㄹ', 'ㅎ', 'ㅡ', 'ㅜ'].iter().any(|&c| after(x, c) && is_ending(y))
        || after(x, 'ㅡ') && y.first() == Some(&'ㄹ') && is_ending(&y[1..])
}

/// 영어 낱말의 변하지 않는 부분.
pub fn english(word: &str) -> String {
    const ODD: [(&str, &str); 14] = [
        ("met", "meet"),
        ("sent", "send"),
        ("went", "go"),
        ("bought", "buy"),
        ("got", "get"),
        ("made", "make"),
        ("did", "do"),
        ("does", "do"),
        ("done", "do"),
        ("has", "have"),
        ("had", "have"),
        ("is", "be"),
        ("are", "be"),
        ("was", "be"),
    ];
    let word = word.trim_end_matches("'s");
    if let Some((_, base)) = ODD.iter().find(|(form, _)| *form == word) {
        return (*base).to_owned();
    }
    let cut = ["ing", "ed", "es", "s"].iter().find_map(|tail| word.strip_suffix(tail).filter(|rest| rest.len() > 2));
    let base = cut.unwrap_or(word).trim_end_matches('e');
    let mut chars: Vec<char> = base.chars().collect();
    if cut.is_some() && chars.len() > 3 && chars[chars.len() - 1] == chars[chars.len() - 2] {
        chars.pop();
    }
    if chars.last() == Some(&'i') {
        *chars.last_mut().unwrap() = 'y';
    }
    chars.into_iter().collect()
}
