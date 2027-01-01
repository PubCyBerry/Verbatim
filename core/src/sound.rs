//! 한글을 소리 나는 대로 견준다. "입행"과 "이팽"과 "이펭"은 적는 법이 다르고 소리가 같다.
//!
//! 받침과 ㅎ이 이어져 거센소리가 되는 것, 받침을 뒤로 이어 읽는 것, ㅐ와 ㅔ를 같게 읽는 것만 본다. 소리가 같다고 보는 말이 늘수록 맞는 말을
//! 다른 말로 잘못 볼 수 있으므로 필요할 때만 더한다.
//!
//! 사용자가 눈으로 보고 고를 때는 소리가 조금 다른 말도 찾는다. 얼마나 다른지는 [`distance`]가 센다.

const FIRST: u32 = '가' as u32;
const VOWELS: u32 = 21;
const FINALS: u32 = 28;

/// 첫소리의 번호. 유니코드가 정한 차례다.
const G: u32 = 0;
const D: u32 = 3;
const B: u32 = 7;
const SILENT: u32 = 11;
const J: u32 = 12;
const CH: u32 = 14;
const K: u32 = 15;
const T: u32 = 16;
const P: u32 = 17;
const H: u32 = 18;

/// 받침 ㅎ의 번호
const FINAL_H: u32 = 27;
/// 받침 ㅇ의 번호
const FINAL_NG: u32 = 21;

/// 소리 나는 대로 적은 음절.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Syllable {
    first: u32,
    vowel: u32,
    last: u32,
}

fn syllable(c: char) -> Option<Syllable> {
    let at = (c as u32).checked_sub(FIRST).filter(|at| *at < 19 * VOWELS * FINALS)?;
    Some(Syllable { first: at / (VOWELS * FINALS), vowel: vowel(c)?, last: at % FINALS })
}

/// 가운뎃소리의 번호. ㅐ와 ㅔ는 같다. 한글이 아니면 `None`이다.
///
/// 소리 나는 대로 적어도 바뀌지 않으므로, 소리가 같을 수 있는 말을 먼저 고르는 데 쓴다.
pub fn vowel(c: char) -> Option<u32> {
    /// ㅔ의 번호
    const E: u32 = 5;
    let at = (c as u32).checked_sub(FIRST).filter(|at| *at < 19 * VOWELS * FINALS)?;
    let vowel = at / FINALS % VOWELS;
    Some(if vowel == 1 { E } else { vowel })
}

/// 받침을 뒤로 이어 읽을 때 남는 받침과 옮겨 가는 첫소리.
fn split(last: u32) -> Option<(u32, u32)> {
    Some(match last {
        1 => (0, G),
        2 => (0, 1),
        3 => (1, 9),
        4 => (0, 2),
        5 => (4, J),
        // "많아"의 ㅎ은 소리가 없다.
        6 => (0, 2),
        7 => (0, D),
        8 => (0, 5),
        9 => (8, G),
        10 => (8, 6),
        11 => (8, B),
        12 => (8, 9),
        13 => (8, T),
        14 => (8, P),
        15 => (0, 5),
        16 => (0, 6),
        17 => (0, B),
        18 => (17, 9),
        19 => (0, 9),
        20 => (0, 10),
        22 => (0, J),
        23 => (0, CH),
        24 => (0, K),
        25 => (0, T),
        26 => (0, P),
        _ => return None,
    })
}

/// 받침 뒤에 ㅎ이 올 때 남는 받침과 거세게 나는 첫소리. "입행"과 "축하"
fn breathe(last: u32) -> Option<(u32, u32)> {
    Some(match last {
        1 | 2 | 24 => (0, K),
        9 => (8, K),
        // "못해"는 "모태"로 읽는다.
        7 | 19 | 20 | 23 | 25 => (0, T),
        17 | 26 => (0, P),
        11 => (8, P),
        22 => (0, CH),
        5 => (4, CH),
        _ => return None,
    })
}

/// 받침 ㅎ의 뒤에서 거세게 나는 첫소리. "좋고"
fn after_h(first: u32) -> Option<u32> {
    Some(match first {
        G => K,
        D => T,
        J => CH,
        _ => return None,
    })
}

/// 글자를 소리 나는 대로 적은 것. 한글이 아닌 글자가 있으면 `None`이다. 띄어 쓴 곳도 이어 읽는다.
pub fn read(letters: impl Iterator<Item = char>) -> Option<Vec<Syllable>> {
    let mut read = letters.map(syllable).collect::<Option<Vec<_>>>()?;
    for at in 1..read.len() {
        let (before, here) = (read[at - 1], read[at]);
        let (last, first) = match (before.last, here.first) {
            (0 | FINAL_NG, _) => continue,
            (FINAL_H, SILENT) => (0, SILENT),
            (FINAL_H, first) => match after_h(first) {
                Some(first) => (0, first),
                None => continue,
            },
            // ㄶ과 ㅀ
            (last @ (6 | 15), first) if after_h(first).is_some() => {
                (if last == 6 { 4 } else { 8 }, after_h(first).unwrap_or(first))
            }
            (last, SILENT) => split(last).unwrap_or((last, SILENT)),
            (last, H) => breathe(last).unwrap_or((last, H)),
            _ => continue,
        };
        (read[at - 1].last, read[at].first) = (last, first);
    }
    Some(read)
}

/// 소리가 같은지 여부. 둘 다 한글이어야 한다.
pub fn alike(a: impl Iterator<Item = char>, b: impl Iterator<Item = char>) -> bool {
    read(a).zip(read(b)).is_some_and(|(a, b)| a == b)
}

/// 받침이 나는 소리. 일곱 가지로 줄고, 받침이 없으면 0이다.
fn closing(last: u32) -> u32 {
    match last {
        1 | 2 | 3 | 9 | 24 => 1,
        4..=6 => 4,
        7 | 19 | 20 | 22 | 23 | 25 | FINAL_H => 7,
        8 | 11 | 12 | 13 | 15 => 8,
        10 | 16 => 16,
        14 | 17 | 18 | 26 => 17,
        last => last,
    }
}

/// 잘못 알아듣기 쉬운 첫소리. 소리 나는 자리가 같거나, 첫머리에서 콧소리가 약해진 것이다.
const NEAR_FIRSTS: [&[u32]; 9] =
    [&[G, 1, K], &[D, 4, T], &[B, 8, P], &[J, 13, CH], &[9, 10], &[SILENT, H], &[2, 5], &[2, D], &[6, B]];

/// 잘못 알아듣기 쉬운 가운뎃소리. 번호는 유니코드가 정한 차례다.
#[rustfmt::skip]
const NEAR_VOWELS: [&[u32]; 18] = [
    // ㅙ ㅚ ㅞ는 거의 같다.
    &[10, 11, 15],
    // ㅏㅓ, ㅓㅗ, ㅓㅡ, ㅗㅜ, ㅜㅡ
    &[0, 4], &[4, 8], &[4, 18], &[8, 13], &[13, 18],
    // ㅣㅟㅢ, ㅡㅢ
    &[20, 16, 19], &[18, 19],
    // ㅏㅑ, ㅓㅕ, ㅔㅖㅒ, ㅗㅛ, ㅜㅠ
    &[0, 2], &[4, 6], &[5, 7, 3], &[8, 12], &[13, 17],
    // ㅏㅘ, ㅓㅝ, ㅔㅚ, ㅕㅛ, ㅟㅚ
    &[0, 9], &[4, 14], &[5, 11], &[6, 12], &[16, 11],
];

/// 잘못 알아듣기 쉬운 받침. 콧소리끼리와, 막히는 소리끼리다.
const NEAR_LASTS: [&[u32]; 2] = [&[4, 16, FINAL_NG], &[1, 7, 17]];

/// 비슷한 소리와 다른 소리로 바뀐 것, 받침이 생기거나 없어진 것, 음절이 생기거나 없어진 것의 크기.
const NEAR: u32 = 2;
const FAR: u32 = 4;
const CLOSED: u32 = 3;
pub const MISSING: u32 = 6;

impl Syllable {
    fn distance(self, other: Self) -> u32 {
        let near = |groups: &[&[u32]], a, b| match () {
            () if a == b => 0,
            () if groups.iter().any(|group| group.contains(&a) && group.contains(&b)) => NEAR,
            () => FAR,
        };
        let (a, b) = (closing(self.last), closing(other.last));
        let last = if (a == 0) != (b == 0) { CLOSED } else { near(&NEAR_LASTS, a, b) };
        near(&NEAR_FIRSTS, self.first, other.first) + near(&NEAR_VOWELS, self.vowel, other.vowel) + last
    }
}

/// 두 소리가 다른 정도. 소리가 같으면 0이고, 자음이나 모음 하나가 비슷한 소리로 바뀔 때마다 2씩 는다.
pub fn distance(a: &[Syllable], b: &[Syllable]) -> u32 {
    let mut row: Vec<u32> = (0..=b.len() as u32).map(|count| count * MISSING).collect();
    for from in a {
        let mut before = row[0];
        row[0] += MISSING;
        for (at, to) in b.iter().enumerate() {
            let changed = before + from.distance(*to);
            before = row[at + 1];
            row[at + 1] = changed.min(row[at] + MISSING).min(before + MISSING);
        }
    }
    row[b.len()]
}

/// 소리마디인 한글인지 여부.
pub fn is_hangul(c: char) -> bool {
    matches!(c, '가'..='힣')
}

/// 한글로 적은 영어와 영어의 소리가 비슷한 정도. 0부터 1까지다.
///
/// 자음만 본다. 한글로 적으면 모음은 늘거나 바뀌고, ㅂ과 ㅍ과 ㅍ으로 적는 f처럼 자음도 하나로 모인다. 한글에는 r이 빠질 때가 많아 r과 l과 h는
/// 달라도 조금만 뺀다.
pub fn like_english(hangul: &str, english: &str) -> f32 {
    let (a, b) = (hangul_consonants(hangul), english_consonants(english));
    let cost = |c: u8| if matches!(c, b'L' | b'H') { 0.4 } else { 1.0 };
    let mut row: Vec<f32> = vec![0.0; b.len() + 1];
    for j in 1..=b.len() {
        row[j] = row[j - 1] + cost(b[j - 1]);
    }
    for &x in &a {
        let mut corner = row[0];
        row[0] += cost(x);
        for j in 1..=b.len() {
            let swap = corner + if x == b[j - 1] { 0.0 } else { 1.0 };
            corner = row[j];
            row[j] = (row[j] + cost(x)).min(row[j - 1] + cost(b[j - 1])).min(swap);
        }
    }
    1.0 - row[b.len()] / a.len().max(b.len()).max(1) as f32
}

/// 한글의 자음을 소리가 비슷한 것끼리 묶은 것. 첫소리 ㅇ은 소리가 없다. 이어지는 같은 소리는 하나로 본다.
fn hangul_consonants(text: &str) -> Vec<u8> {
    /// 첫소리의 묶음. `-`는 소리가 없다.
    const FIRSTS: &[u8; 19] = b"KKNTTLMPPSS-SSSKTPH";
    /// 받침의 묶음
    const LASTS: &[u8; 28] = b"-KKKNNNTLKMPLLPHMPPSSNSSKTPH";
    let mut out = Vec::new();
    for at in text.chars().filter(|c| is_hangul(*c)).map(|c| (c as u32 - FIRST) as usize) {
        out.extend([FIRSTS[at / (VOWELS * FINALS) as usize], LASTS[at % FINALS as usize]]);
    }
    out.retain(|&c| c != b'-');
    out.dedup();
    out
}

/// 영어의 자음을 [`hangul_consonants`]와 같게 묶은 것. 소리와 적는 법이 다른 것은 자주 나오는 것만 본다.
fn english_consonants(text: &str) -> Vec<u8> {
    const SPELLED: [(&str, &str); 22] = [
        ("tion", "Sn"),
        ("sion", "Sn"),
        ("ture", "Sr"),
        ("sch", "Sk"),
        ("ough", ""),
        ("igh", ""),
        ("ph", "f"),
        ("sh", "S"),
        ("ch", "S"),
        ("ck", "k"),
        ("th", "T"),
        ("wh", "w"),
        ("kn", "n"),
        ("wr", "r"),
        ("qu", "k"),
        ("x", "ks"),
        ("ce", "s"),
        ("ci", "s"),
        ("cy", "s"),
        ("ge", "S"),
        ("dg", "S"),
        ("mb", "m"),
    ];
    let mut out = Vec::new();
    for word in text.split(|c: char| !c.is_ascii_alphabetic()) {
        let mut word = word.to_ascii_lowercase();
        for (spelled, sound) in SPELLED {
            word = word.replace(spelled, sound);
        }
        out.extend(word.bytes().filter_map(|c| {
            Some(match c {
                b'b' | b'p' | b'f' | b'v' => b'P',
                b'd' | b't' | b'T' => b'T',
                b'c' | b'k' | b'g' | b'q' => b'K',
                b's' | b'z' | b'j' | b'S' => b'S',
                b'r' | b'l' => b'L',
                b'm' => b'M',
                b'n' => b'N',
                b'h' => b'H',
                _ => return None,
            })
        }));
    }
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: &str, b: &str) -> bool {
        alike(a.chars(), b.chars())
    }

    #[test]
    fn words_that_sound_alike_are_the_same() {
        for (a, b) in [
            ("입행", "이팽"),
            ("입행", "이펭"),
            ("이팽", "이펭"),
            ("축하", "추카"),
            ("못해", "모태"),
            ("좋고", "조코"),
            ("좋아", "조아"),
            ("않고", "안코"),
            ("많아", "마나"),
            ("잃어", "이러"),
            ("음악", "으막"),
            ("읽어", "일거"),
            ("앉아", "안자"),
            ("값이", "갑시"),
            ("맏형", "마텽"),
            ("꽂히다", "꼬치다"),
            ("새", "세"),
        ] {
            assert!(same(a, b), "{a} {b}");
        }
    }

    #[test]
    fn words_that_sound_different_are_not() {
        for (a, b) in [
            ("이팬", "이펭"),
            ("김수연", "김수영"),
            ("입행", "입앵"),
            ("동생", "도생"),
            ("영어", "여너"),
            ("강아지", "가가지"),
            ("외", "왜"),
            ("S25", "S25"),
        ] {
            assert!(!same(a, b), "{a} {b}");
        }
    }

    #[test]
    fn words_are_farther_the_more_they_differ() {
        let far = |a: &str, b: &str| distance(&read(a.chars()).unwrap(), &read(b.chars()).unwrap());
        for (a, b, expected) in [
            ("이펭", "입행", 0),
            ("기안서", "기한서", 2),
            ("기안서", "기안소", 2),
            ("기안서", "귀안서", 2),
            ("기안서", "기한소", 4),
            ("기안서", "기한", MISSING + 2),
            ("이펭", "이팬", 2),
            ("한결", "한겨", 3),
            ("기안서", "", 3 * MISSING),
        ] {
            assert_eq!((far(a, b), far(b, a)), (expected, expected), "{a} {b}");
        }
        assert!(far("기안서", "자동차") > 3 * 2 * NEAR);
    }

    #[test]
    fn every_syllable_is_read() {
        for first in ('가'..='힣').step_by(7) {
            for second in ('가'..='힣').step_by(101) {
                assert_eq!(read([first, second].into_iter()).map(|read| read.len()), Some(2));
            }
        }
        assert_eq!(read("가a".chars()), None);
        assert_eq!(read("".chars()), Some(Vec::new()));
    }

    #[test]
    fn english_in_hangul_sounds_like_english() {
        for (hangul, english) in [
            ("엑스피어런스", "experience"),
            ("커스터머", "customer"),
            ("퍼포먼스", "performance"),
            ("리퀘스트", "request"),
            ("풀리퀘스트", "pull request"),
            ("샌드미더", "send me the"),
        ] {
            assert!(like_english(hangul, english) >= 0.7, "{hangul} {}", like_english(hangul, english));
        }
        for (hangul, english) in [("정하기로", "next week"), ("회의실", "customer"), ("문화", "that")] {
            assert!(like_english(hangul, english) < 0.7, "{hangul} {}", like_english(hangul, english));
        }
        assert!((like_english("", "") - 1.0).abs() < 1e-6);
    }
}
