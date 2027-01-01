//! 처음부터 제안하는 한국어와 영어의 낱말 목록. 출처는 `docs/reference/licenses.md`에 있다.
//!
//! 목록은 `core/examples/lexicon/`가 만든다. 한 줄은 낱말과 두 자리 수이고, 수는 자주 쓰는 정도다. 줄은 글쇠의 순서로 정렬되어
//! 있어, 메모리에 풀어 두지 않고 글에서 바로 이분 탐색한다.

use std::sync::OnceLock;

use super::{aim, words::Strokes};

const KOREAN: &str = include_str!("lexicon/ko.txt");
const ENGLISH: &str = include_str!("lexicon/en.txt");

/// Apache License 2.0의 전문. APK에도 파일로 들어 있다.
const LICENSE: &str = include_str!("lexicon/LICENSE-APACHE");

/// 줄의 끝에 있는 수의 자릿수.
const DIGITS: usize = 2;

/// Apache License 2.0의 전문을 나눈 문단. 화면의 폭에 맞춰 줄을 나눌 수 있게 원래의 줄바꿈을 없앤다.
pub fn license() -> impl Iterator<Item = String> {
    let paragraphs = LICENSE.split("\n\n").map(|part| part.split_whitespace().collect::<Vec<_>>().join(" "));
    paragraphs.filter(|paragraph| !paragraph.is_empty())
}

/// 목록의 낱말과 자주 쓰는 정도(0~99). 글쇠의 순서로 나온다.
///
/// 정도 `n`은 한국어에서 20*log10(빈도)다. 영어는 AOSP의 값을 같은 범위로 옮긴 것이고, 두 언어의 값은 서로 견줄 수 없다.
pub fn words(korean: bool) -> impl Iterator<Item = (&'static str, u8)> {
    lines(if korean { KOREAN } else { ENGLISH })
}

/// 낱말을 적는 글쇠. 목록을 정렬하는 기준이다. 너무 길면 `None`.
pub fn strokes(word: &str) -> Option<Vec<u8>> {
    Strokes::of(word).map(|strokes| strokes.get().to_vec())
}

/// 목록에 있는 낱말인지 여부.
pub fn contains(word: &str) -> bool {
    // 글쇠가 같고 글자가 다른 낱말도 있다.
    let same = |strokes: Strokes| {
        let whole = strokes.get();
        starting(whole)
            .take_while(|(listed, _)| Strokes::of(listed).is_some_and(|s| s.get() == whole))
            .any(|(listed, _)| listed == word)
    };
    Strokes::of(word).filter(|strokes| !strokes.get().is_empty()).is_some_and(same)
}

/// 목록에 있는 낱말이면 자주 쓰는 정도.
pub(crate) fn level(word: &str) -> Option<u8> {
    let strokes = Strokes::of(word).filter(|strokes| !strokes.get().is_empty())?;
    starting(strokes.get()).find(|(listed, _)| *listed == word).map(|(_, level)| level)
}

/// 정도 `level`인 낱말을 그 언어에서 쓰는 비율.
pub(crate) fn share(level: u8, korean: bool) -> f32 {
    static ALL: OnceLock<[f32; 2]> = OnceLock::new();
    let uses = |level: u8| 10_f32.powf(f32::from(level) / 20.0);
    let all = ALL.get_or_init(|| [false, true].map(|korean| words(korean).map(|(_, level)| uses(level)).sum()));
    uses(level) / all[usize::from(korean)]
}

/// 대소문자를 가리지 않고 목록에 있는 낱말인지 여부.
pub fn knows(word: &str) -> bool {
    let same = |strokes: Strokes| {
        let whole = strokes.get();
        starting(whole)
            .take_while(|(listed, _)| Strokes::of(listed).is_some_and(|s| s.get() == whole))
            .any(|(listed, _)| listed.eq_ignore_ascii_case(word))
    };
    Strokes::of(word).filter(|strokes| !strokes.get().is_empty()).is_some_and(same)
}

/// 글쇠가 `start`로 시작하는 낱말.
pub(crate) fn starting(start: &[u8]) -> impl Iterator<Item = (&'static str, u8)> + use<> {
    // 한글의 글쇠는 최상위 비트가 켜져 있다.
    let list = if start.first().is_some_and(|byte| byte & 0x80 != 0) { KOREAN } else { ENGLISH };
    let from = partition(list, |strokes| strokes < start);
    let to = from + partition(&list[from..], |strokes| strokes.starts_with(start));
    lines(&list[from..to])
}

/// 정도 `level`인 낱말을 쓰는 비율. 두 언어의 정도는 뜻이 다르지만, 1이 늘 때 커지는 비율은 비슷하다.
pub(super) fn weight(level: u8) -> f32 {
    (f32::from(level) * 0.12).exp()
}

/// 글쇠 `start`까지 적은 낱말에서 다음 글쇠의 확률. 그렇게 시작해 더 이어지는 낱말이 없으면 `None`이다.
pub(super) fn following(start: &[u8]) -> Option<[f32; aim::SLOTS]> {
    let mut next = [0.0; aim::SLOTS];
    for (word, level) in starting(start) {
        let key = Strokes::of(word).and_then(|strokes| strokes.get().get(start.len()).copied());
        // 영어의 어깻점과 빈칸은 글자 키가 아니다.
        if let Some(slot) = key.and_then(aim::byte_slot) {
            next[slot] += weight(level);
        }
    }
    let all: f32 = next.iter().sum();
    (all > 0.0).then(|| next.map(|n| n / all))
}

/// `before`가 참인 줄이 끝나는 자리. 참인 줄은 모두 거짓인 줄보다 앞에 있어야 한다.
fn partition(list: &str, before: impl Fn(&[u8]) -> bool) -> usize {
    let bytes = list.as_bytes();
    let (mut low, mut high) = (0, bytes.len());
    while low < high {
        let middle = usize::midpoint(low, high);
        let start = bytes[low..middle].iter().rposition(|&byte| byte == b'\n').map_or(low, |at| low + at + 1);
        let end = bytes[middle..].iter().position(|&byte| byte == b'\n').map_or(high, |at| middle + at);
        let word = split(&list[start..end]).and_then(|(word, _)| Strokes::of(word));
        if word.is_some_and(|word| before(word.get())) {
            low = (end + 1).min(high);
        } else {
            high = start;
        }
    }
    low
}

fn lines(list: &str) -> impl Iterator<Item = (&str, u8)> {
    list.lines().filter_map(split)
}

fn split(line: &str) -> Option<(&str, u8)> {
    let (word, level) = line.split_at_checked(line.len().checked_sub(DIGITS)?)?;
    Some((word, level.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Text;

    #[test]
    fn the_lists_are_sorted_by_strokes() {
        for (korean, least) in [(true, 8_000), (false, 10_000)] {
            let list: Vec<_> = words(korean).collect();
            assert!(list.len() > least, "{}", list.len());
            assert!(list.is_sorted_by(|a, b| strokes(a.0) < strokes(b.0)));
            assert!(list.iter().all(|(word, _)| Text::new(word).is_some()));
            assert!(list.iter().all(|(word, _)| (strokes(word).unwrap()[0] & 0x80 != 0) == korean));
        }
        // 못 읽는 줄이 없다.
        assert_eq!(words(true).count(), KOREAN.lines().count());
        assert_eq!(words(false).count(), ENGLISH.lines().count());
    }

    #[test]
    fn the_license_is_whole() {
        let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(words(&license().collect::<Vec<_>>().join(" ")), words(LICENSE));
        assert!(license().count() > 30);
        assert!(license().all(|paragraph| !paragraph.contains('\n')));
    }

    #[test]
    fn a_search_finds_what_a_full_scan_finds() {
        let starts = "ㄱ 안 안녕 안녕하세요 받아ㅆ ㅎ 힣 ㅃ a th the zz i' q wo 뷁";
        for start in starts.split(' ') {
            let start = Strokes::of(start).unwrap();
            let korean = start.get()[0] & 0x80 != 0;
            let all = words(korean).filter(|(word, _)| Strokes::of(word).unwrap().get().starts_with(start.get()));
            assert!(starting(start.get()).eq(all), "{:?}", start.get());
        }
    }
}
