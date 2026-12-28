//! 한글을 소리 나는 대로 견준다. "입행"과 "이팽"과 "이펭"은 적는 법이 다르고 소리가 같다.
//!
//! 받침과 ㅎ이 이어져 거센소리가 되는 것, 받침을 뒤로 이어 읽는 것, ㅐ와 ㅔ를 같게 읽는 것만 본다. 소리가 같다고 보는 말이 늘수록 맞는 말을
//! 다른 말로 잘못 볼 수 있으므로 필요할 때만 더한다.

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
    fn every_syllable_is_read() {
        for first in ('가'..='힣').step_by(7) {
            for second in ('가'..='힣').step_by(101) {
                assert_eq!(read([first, second].into_iter()).map(|read| read.len()), Some(2));
            }
        }
        assert_eq!(read("가a".chars()), None);
        assert_eq!(read("".chars()), Some(Vec::new()));
    }
}
