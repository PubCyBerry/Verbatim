//! 뜻이 있는 부호가 그대로인지 본다. 쉼표, 마침표, 느낌표, 따옴표는 자유롭게 바꿀 수 있다.

use crate::refine::words::is_hangul;
use crate::rewrite::{
    check::{asking, sentences},
    facts::{Value, Word, facts, words},
};

/// 값의 일부가 아닌 부호의 줄. 줄 앞에 붙인 목록의 표시는 뺀다.
fn symbols(text: &str) -> Vec<char> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_start().trim_start_matches(['-', '•', '*']);
        let words = words(line);
        let valued = facts(&words);
        for (at, word) in words.iter().enumerate() {
            let number =
                valued.iter().any(|fact| (fact.from..fact.to).contains(&at) && !matches!(fact.value, Value::Day(_)));
            if number {
                continue;
            }
            let chars: Vec<char> = word.raw.chars().collect();
            for (i, &c) in chars.iter().enumerate() {
                let near = |at: Option<usize>| at.and_then(|at| chars.get(at)).is_some_and(|c| c.is_alphanumeric());
                let inside = near(i.checked_sub(1)) && near(Some(i + 1));
                let digits = |at: Option<usize>| at.and_then(|at| chars.get(at)).is_some_and(char::is_ascii_digit);
                let between = digits(i.checked_sub(1)) && digits(Some(i + 1));
                let keeps = "%$€£₩#@/+=&*_~°^|<>\\()[]{}".contains(c)
                    || matches!(c, '-' | '\'' | '’') && inside
                    || matches!(c, ':' | '.' | ',') && between;
                if keeps {
                    out.push(if c == '’' { '\'' } else { c });
                }
            }
        }
    }
    out
}

pub fn same_symbols(said: &str, tidied: &str) -> bool {
    let (old, new) = (symbols(said), symbols(tidied));
    // 뺀 낱말에 있던 부호는 함께 없어진다.
    let mut left = old.iter();
    new.iter().all(|c| left.any(|other| other == c)) && {
        let count = |list: &[char], c: char| list.iter().filter(|other| **other == c).count();
        old.iter().all(|&c| matches!(c, '-' | '\'') || count(&old, c) == count(&new, c))
    }
}

/// 묻는 문장이 그대로 묻는 문장인지 여부. 묻는 말로 끝나는데 물음표가 없던 문장에는 붙일 수 있다.
pub fn same_questions(said: &str, tidied: &str) -> bool {
    let last = |sentence: &str| {
        let word = sentence.split_whitespace().next_back().unwrap_or_default();
        word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>()
    };
    let asked =
        |text: &str| -> Vec<String> { sentences(text).filter(|sentence| sentence.ends_with('?')).map(last).collect() };
    let (old, new) = (asked(said), asked(tidied));
    let fits = |sentence: &str| {
        let end = last(sentence);
        !sentence.ends_with('?')
            || is_question(sentence)
            || old.iter().any(|other| other.ends_with(&end) || end.ends_with(other.as_str()))
    };
    // 물음표가 있던 말이 물음표 없이 문장의 끝에 있다.
    let dropped = sentences(tidied).filter(|sentence| !sentence.ends_with('?')).map(last);
    let lost = dropped.into_iter().any(|end| old.contains(&end) && !new.contains(&end));
    sentences(tidied).all(fits) && !lost
}

/// 물음표를 붙여도 되는 문장인지 여부.
pub fn is_question(sentence: &str) -> bool {
    asking(sentence) || wonders(sentence)
}

/// 물음표 없이도 묻는 말인 것을 알 수 있는지 여부. "언제 도착해", "나랑 놀래", "Did you eat"
fn wonders(sentence: &str) -> bool {
    #[rustfmt::skip]
    const WORDS: [&str; 16] =
        ["언제", "어디", "누구", "누가", "뭐", "뭘", "무엇", "무슨", "왜", "몇", "얼마", "어떻게", "어떤", "어느", "어때", "어땠"];
    let words = words(sentence);
    let Some(last) = words.last() else { return false };
    // "언제 한번 봐요", "왜 그런지 몰라요"
    let told = ["다", "요", "네", "자", "지만", "몰라", "라", "게", "든", "봐", "대로"]
        .iter()
        .any(|end| last.core.ends_with(end));
    // "언제든", "누구나", "왜냐하면"은 묻는 말이 아니고, "무슨 일이 있어도"도 그렇다.
    let any = |word: &Word| {
        let key = word.core.as_str();
        ["든", "든지", "든가"].iter().any(|end| key.ends_with(end))
            || ["누구나", "언제나", "어디나", "누구라도", "언제라도", "어디라도", "왜냐"]
                .iter()
                .any(|start| key.starts_with(start))
    };
    let named = words.iter().any(|word| WORDS.iter().any(|name| word.core.starts_with(name)) && !any(word));
    let despite = words[..words.len() - 1]
        .iter()
        .any(|word| ["어도", "아도", "여도", "해도", "라도"].iter().any(|end| word.core.ends_with(end)));
    let invites = ["래", "니", "냐", "을까"].iter().any(|end| last.core.ends_with(end))
        && last.core.chars().count() > 1
        && !is_name(&last.core);
    // "큰가", "좋은가"
    let doubts = !["누군가", "언젠가", "무언가", "어딘가", "전문가", "사진가", "혁신가", "군가"]
        .contains(&last.core.as_str())
        && last
            .core
            .strip_suffix('가')
            .and_then(|rest| rest.chars().last())
            .is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 4)
        && sentence.trim_end_matches(['?', '.', '!']).ends_with('가');
    // "何時ですか"
    // "혹시 우산 있어요". "혹시 몰라서 챙겼어요"는 아니다.
    let maybe = words.iter().any(|word| word.core == "혹시")
        && ["있", "없", "계", "괜찮", "돼", "되", "될", "아세", "알아"]
            .iter()
            .any(|start| last.core.starts_with(start));
    // "왜 그러는지 말해"의 "왜"는 묻는 말이 아니다.
    let told = told
        || despite
        || words[..words.len() - 1].iter().any(|word| word.core.ends_with("는지") || word.core.ends_with("은지"));
    named && !told || invites || maybe || doubts || asks_in_japanese(&last.core) || asks_in_english(&words)
}

/// "래"와 "니"로 끝나지만 묻는 말이 아닌 명사인지 여부. "저분이 우리 어머니", "제일 좋아하는 노래"
fn is_name(word: &str) -> bool {
    #[rustfmt::skip]
    const NAMES: [&str; 20] = [
        "노래", "미래", "아래", "모래", "고래", "빨래", "유래", "거래", "또래", "본래", "원래", "어머니", "할머니", "주머니", "언니", "바구니", "비니", "끼니", "테니", "어금니",
    ];
    NAMES.iter().any(|name| word.ends_with(name))
}

/// "ですか"처럼 묻는 말끝인지 여부. "静か", "確か"는 아니다.
fn asks_in_japanese(word: &str) -> bool {
    ["ですか", "ますか", "でしたか", "ましたか", "ませんか", "んか", "のか", "たか", "るか"]
        .iter()
        .any(|end| word.ends_with(end))
}

/// 영어의 묻는 문장인지 여부. "Do it now", "Have a nice day", "What a day"도 같은 낱말로 시작하므로 둘째 낱말까지 본다.
fn asks_in_english(words: &[Word]) -> bool {
    const HELPS: [&str; 19] = [
        "do", "does", "did", "are", "is", "was", "were", "can", "could", "will", "would", "should", "has", "have",
        "am", "may", "shall", "isn't", "don't",
    ];
    const PEOPLE: [&str; 9] = ["you", "we", "i", "they", "he", "she", "anyone", "anybody", "someone"];
    const THINGS: [&str; 14] =
        ["it", "the", "this", "that", "these", "those", "there", "your", "my", "his", "her", "our", "their", "any"];
    const ASKS: [&str; 11] =
        ["what", "when", "where", "who", "why", "how", "which", "what's", "where's", "who's", "how's"];
    let word = |at: usize| words.get(at).map_or("", |word| word.core.as_str());
    let (first, second) = (word(0), word(1));
    if ["what's", "where's", "who's", "how's"].contains(&first) {
        return words.len() > 1;
    }
    if ASKS.contains(&first) {
        let counts = first == "how" && ["many", "much", "long", "far", "about", "old", "often"].contains(&second);
        let names = ["what", "which"].contains(&first) && ["time", "kind", "color", "day", "one"].contains(&second);
        return HELPS.contains(&second) || counts || names && HELPS.contains(&word(2));
    }
    // "Do the dishes", "Have it ready"는 시키는 말이다.
    let orders = ["do", "have", "don't"].contains(&first);
    HELPS.contains(&first) && (PEOPLE.contains(&second) || !orders && THINGS.contains(&second))
}

/// 줄 앞에 있는 목록의 표시가 그대로인지 여부.
pub fn same_bullet(old: &str, new: &str) -> bool {
    let bullet = |line: &str| {
        let line = line.trim_start();
        let mark = line.chars().next().filter(|c| "-*•‣◦·#>".contains(*c));
        mark.filter(|c| line[c.len_utf8()..].starts_with(char::is_whitespace) || *c == '#')
    };
    bullet(old) == bullet(new)
}

/// 글자, 숫자, 문장 부호가 아닌 것과 대문자로 쓴 약어가 그대로인지 여부. 이모지, 화살표, 보이지 않는 글자가 여기에 든다.
///
/// 받아쓴 글에는 드물고, 있으면 말하거나 친 것이므로 없어져도 받아들이지 않는다.
pub fn same_signs(said: &str, tidied: &str) -> bool {
    const FREE: &str = " .,?!、。，？！";
    // `symbols`가 값과 함께 견주는 것.
    const WEIGHED: &str = "%$€£₩#@/+=&*_~°^|<>\\()[]{}-:'’\u{2103}";
    let signs = |text: &str| {
        let mut signs: Vec<char> =
            text.chars().filter(|&c| !c.is_alphanumeric() && !FREE.contains(c) && !WEIGHED.contains(c)).collect();
        signs.sort_unstable();
        signs
    };
    // "봐요 ^^", "봐요~", "우유: 빵"처럼 수에 붙지 않은 부호. 수에 붙은 것은 `symbols`가 값과 함께 본다.
    let loose = |text: &str| {
        let chars: Vec<char> = text.chars().collect();
        let digit = |at: Option<usize>| at.and_then(|at| chars.get(at)).is_some_and(char::is_ascii_digit);
        let free = |at: usize| !digit(at.checked_sub(1)) && !digit(Some(at + 1));
        let mut loose: Vec<char> = (0..chars.len())
            .filter(|&at| "^~:()[]{}*_=+|<>\\/".contains(chars[at]) && free(at))
            .map(|at| chars[at])
            .collect();
        loose.sort_unstable();
        loose
    };
    // 말끝을 흐린 "음…"과 함께 없어질 수 있다.
    let (old, new) = (signs(said), signs(tidied));
    let without = |signs: &[char]| signs.iter().copied().filter(|c| *c != '…').collect::<Vec<_>>();
    let trails = |signs: &[char]| signs.iter().filter(|c| **c == '…').count();
    // 답을 따옴표로 감싼 것이다. "don't"의 것은 `symbols`가 본다.
    let quoted = |text: &str| {
        text.trim().starts_with(['\'', '’', '‘']) || text.trim_end_matches(['.', ' ']).ends_with(['\'', '’'])
    };
    // "봐요!!!"
    let shouts = |text: &str| ["!!", "??", "?!", "!?"].iter().any(|mark| text.contains(mark));
    // "IT팀"을 "it팀"으로 적으면 다른 말이 된다.
    let lowered = said.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
        let short = word.len() > 1 && word.chars().all(|c| c.is_ascii_uppercase());
        short && !tidied.contains(word) && tidied.to_ascii_lowercase().contains(&word.to_ascii_lowercase())
    });
    !lowered
        && loose(said) == loose(tidied)
        && (shouts(said) || !shouts(tidied))
        && without(&old) == without(&new)
        && trails(&new) <= trails(&old)
        && (quoted(said) || !quoted(tidied))
}
