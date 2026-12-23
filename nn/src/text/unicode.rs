//! Unicode 속성과 정규화. 모델이 학습할 때 쓴 Python `unicodedata` 15.1과 같은 결과를 낸다.
//!
//! 표는 `assets/unicode.bin`에 있고 `examples/pack_unicode.rs`가 transcribe.cpp의 표에서 만든다. grapheme만 Unicode 17이다.

use std::sync::OnceLock;

/// 정렬된 표의 원소. 앞의 값으로 찾는다.
type Span = [u32; 2];
type Tagged = [u32; 3];

struct Tables {
    major_start: Vec<u32>,
    major_class: Vec<u32>,
    space: Vec<u32>,
    digit: Vec<u32>,
    combining: Vec<u32>,
    decompose_index: Vec<u32>,
    decompose: Vec<u32>,
    compose: Vec<u32>,
    fold_index: Vec<u32>,
    fold: Vec<u32>,
    grapheme: Vec<u32>,
    extend: Vec<u32>,
    linker: Vec<u32>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut words =
            include_bytes!("../../assets/unicode.bin").as_chunks().0.iter().copied().map(u32::from_le_bytes);
        let mut next = || {
            let len = words.next().expect("unicode.bin is complete") as usize;
            words.by_ref().take(len).collect()
        };
        Tables {
            major_start: next(),
            major_class: next(),
            space: next(),
            digit: next(),
            combining: next(),
            decompose_index: next(),
            decompose: next(),
            compose: next(),
            fold_index: next(),
            fold: next(),
            grapheme: next(),
            extend: next(),
            linker: next(),
        }
    })
}

/// `c`가 들어 있는 `[처음, 끝, 값]`의 값.
fn tag(table: &[u32], c: u32) -> Option<u32> {
    let rows: &[Tagged] = table.as_chunks().0;
    let row = rows[..rows.partition_point(|row| row[0] <= c)].last()?;
    (c <= row[1]).then_some(row[2])
}

fn in_spans(table: &[u32], c: u32) -> bool {
    let rows: &[Span] = table.as_chunks().0;
    rows[..rows.partition_point(|row| row[0] <= c)].last().is_some_and(|row| c <= row[1])
}

/// `[글자, 위치 << 8 | 길이]` 색인으로 찾은 글자들.
fn sequence<'a>(index: &[u32], data: &'a [u32], c: u32) -> Option<&'a [u32]> {
    let rows: &[Span] = index.as_chunks().0;
    let [_, place] = rows[rows.binary_search_by_key(&c, |row| row[0]).ok()?];
    Some(&data[(place >> 8) as usize..][..(place & 0xff) as usize])
}

/// general category의 첫 글자(`L`, `M`, `N`, `P`, `S`, `Z`, `C`).
pub fn major_class(c: char) -> u8 {
    let tables = tables();
    tables.major_class[tables.major_start.partition_point(|&start| start <= c as u32) - 1] as u8
}

/// Python의 `str.isspace`. Rust의 `is_whitespace`와 달리 U+001C부터 U+001F까지도 공백이다.
pub fn is_space(c: char) -> bool {
    if c.is_ascii() {
        matches!(c, ' ' | '\t'..='\r' | '\x1c'..='\x1f')
    } else {
        tables().space.binary_search(&(c as u32)).is_ok()
    }
}

/// Python의 `str.isdigit`.
fn is_digit(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_digit() } else { in_spans(&tables().digit, c as u32) }
}

pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

const S_BASE: u32 = 0xac00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11a7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const S_COUNT: u32 = L_COUNT * V_COUNT * T_COUNT;

fn compose(a: u32, b: u32) -> Option<u32> {
    if (L_BASE..L_BASE + L_COUNT).contains(&a) && (V_BASE..V_BASE + V_COUNT).contains(&b) {
        return Some(S_BASE + ((a - L_BASE) * V_COUNT + (b - V_BASE)) * T_COUNT);
    }
    if (S_BASE..S_BASE + S_COUNT).contains(&a)
        && (a - S_BASE).is_multiple_of(T_COUNT)
        && (T_BASE + 1..T_BASE + T_COUNT).contains(&b)
    {
        return Some(a + (b - T_BASE));
    }
    let rows: &[Tagged] = tables().compose.as_chunks().0;
    rows.binary_search_by_key(&(a, b), |row| (row[0], row[1])).ok().map(|index| rows[index][2])
}

/// 결합 문자의 순서. 결합 문자가 아니면 0이다.
fn combining(c: u32) -> u32 {
    if c < 0x300 { 0 } else { tag(&tables().combining, c).unwrap_or(0) }
}

/// NFC 정규화. 글자 하나로만 바뀌는 드문 글자(예: U+212B)는 그대로 둔다.
pub fn nfc(text: &str) -> String {
    // 결합 문자와 한글 자모가 없으면 바뀔 것이 없다.
    if text.chars().all(|c| combining(c.into()) == 0 && !(L_BASE..0x1200).contains(&c.into())) {
        return text.to_owned();
    }
    let rows: &[Tagged] = tables().compose.as_chunks().0;
    let mut out = Vec::new();
    for c in text.chars().map(u32::from) {
        // 합친 글자를 첫 글자가 더 나뉘지 않을 때까지 나눈다.
        let (mut first, mut rest) = (c, Vec::new());
        while let Some(&[a, b, _]) = rows.iter().find(|row| row[2] == first) {
            first = a;
            rest.push(b);
        }
        out.push((first, combining(first)));
        out.extend(rest.into_iter().rev().map(|c| (c, combining(c))));
    }
    recompose(out).into_iter().collect()
}

/// NFKC 정규화.
pub fn nfkc(text: &str) -> Vec<char> {
    let tables = tables();
    // (글자, 결합 순서)
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(text.len());
    for c in text.chars().map(u32::from) {
        if (S_BASE..S_BASE + S_COUNT).contains(&c) {
            let index = c - S_BASE;
            out.push((L_BASE + index / (V_COUNT * T_COUNT), 0));
            out.push((V_BASE + index % (V_COUNT * T_COUNT) / T_COUNT, 0));
            if !index.is_multiple_of(T_COUNT) {
                out.push((T_BASE + index % T_COUNT, 0));
            }
        } else if let Some(parts) = sequence(&tables.decompose_index, &tables.decompose, c) {
            out.extend(parts.iter().map(|&c| (c, combining(c))));
        } else {
            out.push((c, combining(c)));
        }
    }
    recompose(out)
}

/// 나눈 글자(글자, 결합 순서)를 정해진 순서로 놓고 합친다.
fn recompose(mut out: Vec<(u32, u32)>) -> Vec<char> {
    for run in out.chunk_by_mut(|a, b| a.1 != 0 && b.1 != 0) {
        run.sort_by_key(|&(_, class)| class);
    }

    let Some(&(first, first_class)) = out.first() else { return Vec::new() };
    let (mut starter_at, mut starter, mut len) = (0, first, 1);
    // 맨 앞의 결합 문자는 뒤의 글자와 합치지 않는다.
    let mut last_class = if first_class == 0 { 0 } else { 256 };
    for index in 1..out.len() {
        let (c, class) = out[index];
        if (last_class < class || last_class == 0)
            && let Some(joined) = compose(starter, c)
        {
            (out[starter_at].0, starter) = (joined, joined);
            continue;
        }
        if class == 0 {
            (starter_at, starter) = (len, c);
        }
        last_class = class;
        out[len] = (c, class);
        len += 1;
    }
    out[..len].iter().filter_map(|&(c, _)| char::from_u32(c)).collect()
}

/// 띄어쓰기를 하지 않는 언어인지 여부.
pub fn is_unspaced(language: &str) -> bool {
    matches!(language, "ja" | "zh")
}

/// CTC head가 배운 표기로 바꾼다. 문장 부호를 지우고 소문자로 바꾸며, 숫자 사이의 소수점은 남긴다.
pub fn normalize_ctc(text: &str, language: &str) -> String {
    let tables = tables();
    let spaced = !is_unspaced(language);
    let text = nfkc(text);
    let mut out = String::new();
    for (index, &c) in text.iter().enumerate() {
        if is_space(c) {
            if spaced && !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            continue;
        }
        match major_class(c) {
            b'C' => {}
            b'P' | b'S' => {
                let digit = |at: Option<usize>| at.and_then(|at| text.get(at)).is_some_and(|&c| is_digit(c));
                let inside = digit(index.checked_sub(1)) && digit(Some(index + 1));
                if matches!(c, '.' | '\u{66b}') && (inside || !spaced) {
                    out.push('.');
                }
            }
            _ => match sequence(&tables.fold_index, &tables.fold, c as u32) {
                Some(parts) if !c.is_ascii() => out.extend(parts.iter().filter_map(|&c| char::from_u32(c))),
                _ => out.push(c.to_ascii_lowercase()),
            },
        }
    }
    strip(&out).to_owned()
}

/// 글자의 절반보다 많은 수가 한자나 가나인지 여부.
pub fn is_chinese_or_japanese(text: &str) -> bool {
    let (mut letters, mut cjk) = (0, 0);
    for c in text.chars().filter(|&c| major_class(c) == b'L') {
        letters += 1;
        cjk += usize::from(matches!(u32::from(c),
            0x4e00..=0x9fff | 0x3400..=0x4dbf | 0x20000..=0x2a6df | 0x2a700..=0x2b73f | 0x2b740..=0x2b81f
            | 0x2b820..=0x2ceaf | 0xf900..=0xfaff | 0x2f800..=0x2fa1f | 0x3040..=0x30ff | 0x31f0..=0x31ff
            | 0xff66..=0xff9f));
    }
    2 * cjk > letters
}

/// 표에 있는 grapheme 분류의 번호.
mod category {
    pub const ANY: u32 = 0;
    pub const CR: u32 = 1;
    pub const CONTROL: u32 = 2;
    pub const EXTEND: u32 = 3;
    pub const PICTOGRAPHIC: u32 = 4;
    pub const CONSONANT: u32 = 5;
    pub const L: u32 = 6;
    pub const LF: u32 = 7;
    pub const LV: u32 = 8;
    pub const LVT: u32 = 9;
    pub const PREPEND: u32 = 10;
    pub const REGIONAL: u32 = 11;
    pub const SPACING: u32 = 12;
    pub const T: u32 = 13;
    pub const V: u32 = 14;
    pub const ZWJ: u32 = 15;
}

/// 글을 extended grapheme cluster로 나눈다.
pub fn graphemes(text: &str) -> Vec<&str> {
    use category::*;
    let tables = tables();
    let mut out = Vec::new();
    let mut start = 0;
    let mut before = None;
    // 앞의 글을 되짚어 보는 규칙(GB9c, GB11, GB12, GB13)에 필요한 상태.
    let (mut consonant, mut linked, mut pictographic, mut joined, mut regional) = (false, false, false, false, 0);
    for (at, c) in text.char_indices() {
        let code = u32::from(c);
        let after = tag(&tables.grapheme, code).unwrap_or(ANY);
        let split = match (before, after) {
            (None, _) | (Some(CR), LF) => false,
            (Some(CONTROL | CR | LF), _) | (_, CONTROL | CR | LF) => true,
            (Some(L), L | V | LV | LVT) | (Some(LV | V), V | T) | (Some(LVT | T), T) => false,
            (_, EXTEND | ZWJ | SPACING) | (Some(PREPEND), _) => false,
            (_, CONSONANT) => !(consonant && linked),
            (Some(ZWJ), PICTOGRAPHIC) => !joined,
            (Some(REGIONAL), REGIONAL) => regional % 2 == 0,
            _ => true,
        };
        if split {
            out.push(&text[start..at]);
            start = at;
        }
        if tables.linker.binary_search(&code).is_ok() {
            linked = true;
        } else if !in_spans(&tables.extend, code) {
            (consonant, linked) = (after == CONSONANT, false);
        }
        joined = after == ZWJ && pictographic;
        pictographic = after == PICTOGRAPHIC || (pictographic && after == EXTEND);
        regional = if after == REGIONAL { regional + 1 } else { 0 };
        before = Some(after);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_like_python() {
        let nfkc = |text| nfkc(text).into_iter().collect::<String>();
        assert_eq!(nfkc("ｶﾞ①ﬁ"), "ガ1fi");
        assert_eq!(nfkc("\u{1112}\u{1161}\u{11ab}글"), "한글");
        assert_eq!(nfkc("e\u{323}\u{302}"), "ệ");
        assert_eq!(nfkc("\u{301}a\u{327}\u{301}"), "\u{301}a\u{327}\u{301}".replace("a\u{327}\u{301}", "á\u{327}"));
    }

    #[test]
    fn composes() {
        assert_eq!(nfc("e\u{323}\u{302} \u{1112}\u{1161}\u{11ab} ①"), "ệ 한 ①");
        assert_eq!(nfc("ệ\u{301}"), "ệ\u{301}");
        assert_eq!(nfc("한\u{1100}"), "한\u{1100}");
    }

    #[test]
    fn ctc_text_has_no_punctuation_except_the_decimal_point() {
        assert_eq!(normalize_ctc("Hello,  World! 3.14.", "en"), "hello world 3.14");
        assert_eq!(normalize_ctc("Straße\u{a0}ΑΣ", "de"), "strasse ασ");
        assert_eq!(normalize_ctc("こんにちは、 世界。", "ja"), "こんにちは世界");
    }

    #[test]
    fn splits_graphemes() {
        assert_eq!(graphemes("a\r\n각\u{1100}\u{1161}"), ["a", "\r\n", "각", "\u{1100}\u{1161}"]);
        assert_eq!(graphemes("🇰🇷🇺🇸👨‍👩‍👧e\u{301}"), ["🇰🇷", "🇺🇸", "👨‍👩‍👧", "e\u{301}"]);
        assert_eq!(graphemes("क्षि"), ["क्षि"]);
    }

    #[test]
    fn scripts() {
        assert!(is_chinese_or_japanese("今日は ok"));
        assert!(!is_chinese_or_japanese("오늘은 今日"));
        assert_eq!(strip("\u{1c} 가 \u{3000}"), "가");
    }
}
