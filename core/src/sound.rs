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

/// 로마자를 하나씩 읽는 이름.
#[rustfmt::skip]
const NAMES: [&str; 26] = [
    "에이", "비", "씨", "디", "이", "에프", "지", "에이치", "아이", "제이", "케이", "엘", "엠", "엔", "오", "피", "큐", "알", "에스", "티", "유",
    "브이", "더블유", "엑스", "와이", "지",
];

/// 로마자를 하나씩 읽은 소리. "API"는 "에이피아이"다. 로마자가 아닌 글자가 있으면 `None`이다.
pub fn read_letters(latin: &str) -> Option<Vec<Syllable>> {
    let name = |c: char| c.is_ascii_alphabetic().then(|| NAMES[(c.to_ascii_uppercase() as u8 - b'A') as usize]);
    let names = latin.chars().map(name).collect::<Option<String>>()?;
    read(names.chars()).filter(|read| !read.is_empty())
}

/// 한글로 적은 말이 로마자로 적은 낱말을 읽은 것과 비슷한 정도. 0부터 1까지고, 자음의 차례가 같으면 1이다.
///
/// 모음은 읽는 법이 여럿이라 보지 않는다. 자음도 ㅂ과 ㅍ과 f처럼 한글로 적으면 하나로 모이는 것은 같게 본다.
pub fn consonants_alike(hangul: &str, latin: &str) -> f32 {
    let (heard, spelled) = (consonants(hangul), latin_consonants(latin));
    let mut row: Vec<usize> = (0..=spelled.len()).collect();
    for (i, from) in heard.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (at, to) in spelled.iter().enumerate() {
            let changed = before + usize::from(from != to);
            before = row[at + 1];
            row[at + 1] = changed.min(row[at] + 1).min(before + 1);
        }
    }
    1.0 - row[spelled.len()] as f32 / heard.len().max(spelled.len()).max(1) as f32
}

/// 로마자로 적은 낱말을 읽을 때 나는 자음의 수. 적을수록 우연히 비슷한 말이 많다.
pub fn count_consonants(latin: &str) -> usize {
    latin_consonants(latin).len()
}

/// 한글로 적은 말의 자음을, 로마자의 자음과 견줄 수 있게 묶은 것.
fn consonants(hangul: &str) -> Vec<char> {
    let mut found = Vec::new();
    for_each_sound(hangul, |consonant, _| found.extend(consonant));
    found
}

/// 한글의 소리를 차례대로 넘긴다. 자음이면 묶음을, 모음이면 유니코드가 정한 번호를 준다.
fn for_each_sound(hangul: &str, mut tell: impl FnMut(Option<char>, Option<u32>)) {
    // 첫소리의 차례: ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ
    const FIRSTS: &[u8; 19] = b"kknttlmppss-cccktph";
    // 받침의 차례: 없음 ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ
    const LASTS: &[u8; 28] = b"-kkknnntllllllllmppttnttktph";
    let mut closed = b'-';
    for at in hangul.chars().filter_map(|c| (c as u32).checked_sub(FIRST).filter(|at| *at < 19 * VOWELS * FINALS)) {
        let first = FIRSTS[(at / (VOWELS * FINALS)) as usize];
        // "헬로"의 ㄹㄹ은 로마자로 한 소리다.
        if first != b'-' && first != closed {
            tell(Some(char::from(first)), None);
        }
        tell(None, Some(at / FINALS % VOWELS));
        closed = LASTS[(at % FINALS) as usize];
        if closed != b'-' {
            tell(Some(char::from(closed)), None);
        }
    }
}

fn latin_consonants(latin: &str) -> Vec<char> {
    let consonant = |sound| if let Spelled::Consonant(c) = sound { Some(c) } else { None };
    spelled(latin).into_iter().filter_map(consonant).collect()
}

/// 로마자로 적은 낱말을 읽을 때의 소리 하나.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spelled {
    /// [`consonants`]와 같게 묶은 자음.
    Consonant(char),
    /// 이 글자가 날 수 있는 모음들. 한글로 적을 때 없어도 되면 뒤의 값이 참이다.
    Vowel(&'static str, bool),
}

fn spelled(latin: &str) -> Vec<Spelled> {
    /// 적은 글자와 소리가 다른 것. 자주 나오는 것만 본다. 대문자와 `@`는 이미 정한 소리다.
    #[rustfmt::skip]
    const SPELLED: [(&str, &str); 21] = [
        ("tion", "S@n"), ("sion", "S@n"), ("ture", "C@r"), ("sch", "Sk"), ("ough", "o"), ("igh", "I"), ("ph", "f"), ("sh", "S"),
        ("ch", "C"), ("ck", "k"), ("th", "S"), ("kn", "n"), ("wr", "r"), ("qu", "kw"), ("x", "ks"), ("ce", "Se"), ("ci", "Si"),
        ("cy", "Sy"), ("ge", "Ce"), ("dg", "C"), ("mb", "m"),
    ];
    let vowels = |letter: char| {
        Some(match letter {
            'a' => "ㅏㅐㅔㅓㅑㅘㅗ",
            'e' => "ㅔㅐㅣㅓㅖㅕ",
            'i' => "ㅣㅏㅟㅢㅡ",
            'o' => "ㅗㅏㅓㅜㅛㅘ",
            'u' => "ㅜㅓㅠㅏㅡㅝ",
            'y' => "ㅣㅏㅑㅛㅠ",
            'w' => "ㅜㅝㅟㅘㅞㅙ",
            '@' => "ㅕㅑㅓㅛ",
            'I' => "ㅏ",
            _ => return None,
        })
    };
    let mut found = Vec::new();
    // "GitHub"의 "tH"는 "th"가 아니다.
    let capital = |c: char| c.is_ascii_uppercase();
    let parts = latin.split(|c: char| !c.is_ascii_alphabetic()).flat_map(|word| {
        let starts = word.char_indices().filter(|&(at, c)| at > 0 && capital(c) && !word[..at].ends_with(capital));
        let cuts: Vec<usize> = std::iter::once(0).chain(starts.map(|(at, _)| at)).chain([word.len()]).collect();
        cuts.windows(2).map(|cut| &word[cut[0]..cut[1]]).collect::<Vec<_>>()
    });
    for word in parts {
        let mut word = word.to_ascii_lowercase();
        for (spelled, sound) in SPELLED {
            word = word.replace(spelled, sound);
        }
        let letters: Vec<char> = word.chars().collect();
        let voiced = |at: usize| letters.get(at).is_some_and(|&c| c != 'w' && vowels(c).is_some());
        for (at, &letter) in letters.iter().enumerate() {
            let before = at.checked_sub(1).map(|at| letters[at]);
            let consonant = match letter {
                // 겹쳐 적은 것은 한 소리다.
                c if before == Some(c) => continue,
                // "server"의 r은 모음 앞에서만 소리가 난다.
                'r' if !voiced(at + 1) => continue,
                // "ing"의 g는 받침 ㅇ에 들어 있다.
                'g' if before == Some('n') && !voiced(at + 1) => continue,
                'k' | 'c' | 'q' | 'g' => 'k',
                't' | 'd' => 't',
                'p' | 'b' | 'f' | 'v' => 'p',
                's' | 'S' => 's',
                'z' | 'j' | 'C' => 'c',
                'l' | 'r' => 'l',
                'm' | 'n' | 'h' => letter,
                _ => {
                    let silent = letter == 'w' || letter == 'e' && at + 1 == letters.len();
                    found.extend(vowels(letter).map(|vowels| Spelled::Vowel(vowels, silent)));
                    continue;
                }
            };
            // "excel"의 x와 c에서 같은 소리가 이어진다.
            if found.last() != Some(&Spelled::Consonant(consonant)) {
                found.push(Spelled::Consonant(consonant));
            }
        }
    }
    found
}

/// 한글로 적은 말이 로마자로 적은 낱말을 읽은 것과 다른 정도. 자음 하나에 다른 소리가 평균 얼마나 있는지이고, 같으면 0이다.
///
/// [`consonants_alike`]와 달리 모음도 본다. "Slack"과 "슬릭", "Notion"과 "모션"처럼 다른 영어 낱말을 가려야 할 때 쓴다.
pub fn apart_from_english(hangul: &str, latin: &str) -> f32 {
    const VOWEL: f32 = 0.5;
    const NAMES: [char; VOWELS as usize] = [
        'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ', 'ㅞ', 'ㅟ', 'ㅠ',
        'ㅡ', 'ㅢ', 'ㅣ',
    ];
    #[derive(Clone, Copy)]
    enum Heard {
        Consonant(char),
        Vowel(char),
    }
    let mut heard = Vec::new();
    for_each_sound(hangul, |sound, vowel| {
        heard.extend(sound.map(Heard::Consonant));
        heard.extend(vowel.map(|vowel| Heard::Vowel(NAMES[vowel as usize])));
    });
    let spelled = spelled(latin);
    // 한글로 적으면 자음 사이에 ㅡ와 ㅣ가 생긴다.
    let extra = |heard: Heard| match heard {
        Heard::Consonant(_) => 1.0,
        Heard::Vowel('ㅡ') => 0.0,
        Heard::Vowel('ㅣ') => VOWEL / 2.0,
        Heard::Vowel(_) => VOWEL,
    };
    let missing = |spelled: &Spelled| match spelled {
        Spelled::Consonant(_) => 1.0,
        Spelled::Vowel(_, true) => 0.0,
        Spelled::Vowel(..) => VOWEL,
    };
    let changed = |heard: Heard, spelled: &Spelled| match (heard, spelled) {
        (Heard::Consonant(a), Spelled::Consonant(b)) => f32::from(u8::from(a != *b)),
        (Heard::Vowel(a), Spelled::Vowel(b, _)) => {
            if b.contains(a) {
                0.0
            } else {
                VOWEL
            }
        }
        _ => f32::INFINITY,
    };
    let mut row = vec![0.0];
    for sound in &spelled {
        row.push(row[row.len() - 1] + missing(sound));
    }
    for &from in &heard {
        let mut before = row[0];
        row[0] += extra(from);
        for (at, to) in spelled.iter().enumerate() {
            let same = before + changed(from, to);
            before = row[at + 1];
            row[at + 1] = same.min(row[at] + missing(to)).min(before + extra(from));
        }
    }
    let consonants = heard.iter().filter(|heard| matches!(heard, Heard::Consonant(_))).count();
    let spoken = spelled.iter().filter(|spelled| matches!(spelled, Spelled::Consonant(_))).count();
    row[spelled.len()] / consonants.max(spoken).max(1) as f32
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

    #[test]
    fn a_name_in_hangul_shares_its_consonants() {
        for (hangul, english) in [
            ("헥사곤", "Hexagon"),
            ("노션", "Notion"),
            ("깃허브", "GitHub"),
            ("쿠버네티스", "Kubernetes"),
            ("엑스피어런스", "experience"),
            ("커스터머", "customer"),
            ("퍼포먼스", "performance"),
            ("리퀘스트", "request"),
            ("풀리퀘스트", "pull request"),
            ("샌드미더", "send me the"),
        ] {
            assert!(consonants_alike(hangul, english) >= 0.7, "{hangul} {}", consonants_alike(hangul, english));
        }
        for (hangul, english) in
            [("정하기로", "next week"), ("회의실", "customer"), ("문화", "that"), ("냉장고", "Notion")]
        {
            assert!(consonants_alike(hangul, english) < 0.7, "{hangul} {}", consonants_alike(hangul, english));
        }
        assert_eq!(read_letters("API"), read("에이피아이".chars()));
        assert_eq!((read_letters("S25"), read_letters("")), (None, None));
    }

    #[test]
    fn another_english_word_is_farther_than_the_same_one() {
        for (latin, same, other) in [
            ("Hexagon", "헥사곤", "헥사노드"),
            ("Slack", "슬랙", "슬릭"),
            ("Notion", "노션", "모션"),
            ("Docker", "도커", "도카인"),
            ("GitHub", "깃허브", "깃랩"),
            ("Kubernetes", "쿠버네티스", "쿠버플로"),
            ("Swift", "스위프트", "스위치"),
        ] {
            let (near, far) = (apart_from_english(same, latin), apart_from_english(other, latin));
            assert!(near < 0.1 && far > 0.15, "{latin} {near} {far}");
        }
    }
}
