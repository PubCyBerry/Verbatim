//! 처음 쓸 때 [`Aim`](super::aim::Aim)이 배운 것 대신 쓰는, 이어지는 글쇠의 확률.
//!
//! `first.bin`은 저장소의 시험 문장과, 대화에서 자모만 적는 말 몇 가지에서 센 것이다. 영어는 문장이 적어 앱에 든
//! 낱말 목록([`lexicon`](super::lexicon))의 빈도를 더했다. 시험 문장이 바뀌어도 저절로 바뀌지 않는다. 다시 만들려면 아래의 명령을 쓴다.
//!
//! ```text
//! cargo test -p verbatim-core --lib first::tests::write_the_table -- --ignored
//! ```

use super::{
    Language,
    aim::{ROWS, SLOTS},
};

/// 언어마다 앞의 글쇠 하나를 본 표와 둘을 본 표가 차례로 있다. 값은 확률의 자연로그에 `-SCALE`을 곱한 것이다.
const TABLE: &[u8; 2 * SIZE] = include_bytes!("first.bin");
const ONE: usize = ROWS * SLOTS;
const SIZE: usize = ONE + ROWS * ONE;
const SCALE: f32 = 20.0;

/// `before` 다음에 `slot`을 누를 확률의 자연로그.
pub fn after_one(language: Language, before: usize, slot: usize) -> f32 {
    read(language, before * SLOTS + slot)
}

/// `before`의 둘을 차례로 누른 다음에 `slot`을 누를 확률의 자연로그.
pub fn after_two(language: Language, before: [usize; 2], slot: usize) -> f32 {
    read(language, ONE + (before[0] * ROWS + before[1]) * SLOTS + slot)
}

fn read(language: Language, at: usize) -> f32 {
    let start = if language == Language::Hangul { 0 } else { SIZE };
    -f32::from(TABLE[start + at]) / SCALE
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{
        super::aim::{START, byte_slot},
        *,
    };
    use crate::keys::{hangul, lexicon};

    /// 적은 횟수를 글쇠를 덜 본 확률과 섞는 정도.
    const BLEND: f32 = 5.0;

    /// 영어의 낱말 목록을 이만큼의 글쇠로 센다. 한국어는 문장만으로 넉넉해 목록을 더해도 거의 나아지지 않는다.
    const LISTED: f32 = 30_000.0;

    /// 대화에서 자모만 적는 말. 시험 문장에는 없다.
    const CHAT: [&str; 14] = [
        "ㅋㅋ",
        "ㅋㅋㅋ",
        "ㅎㅎ",
        "ㅎㅎㅎ",
        "ㅠㅠ",
        "ㅜㅜ",
        "ㅇㅇ",
        "ㅇㅋ",
        "ㄱㄱ",
        "ㄴㄴ",
        "ㄷㄷ",
        "ㄱㅅ",
        "ㅈㅅ",
        "ㅊㅋ",
    ];
    /// 그 말마다 적은 것으로 세는 횟수.
    const CHATS: usize = 40;

    /// 저장소의 시험 문장. 같은 문장은 한 번만 센다.
    fn sentences() -> Vec<String> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let mut files = vec![folder.join("polish.tsv")];
        for name in ["refine", "rewrite"] {
            files.extend(fs::read_dir(folder.join(name)).unwrap().map(|entry| entry.unwrap().path()));
        }
        files.sort();
        let mut sentences: Vec<String> = Vec::new();
        for file in files {
            let text = fs::read_to_string(&file).unwrap();
            let lines = text.lines().filter(|line| !line.starts_with('#'));
            if file.extension().is_some_and(|kind| kind == "tsv") {
                sentences.extend(lines.flat_map(|line| line.split('\t').skip(1)).map(str::to_owned));
            } else {
                // `>`는 바로 앞의 문장을 다듬은 것이다.
                sentences.extend(lines.filter(|line| !line.starts_with('>')).map(str::to_owned));
            }
        }
        // 판정과 종류를 적은 칸은 문장이 아니다.
        sentences.retain(|sentence| sentence.chars().count() > 12);
        sentences.sort();
        sentences.dedup();
        sentences
    }

    /// 낱말마다 누르는 글쇠.
    fn words(language: Language) -> Vec<Vec<usize>> {
        let slot = |c: char| usize::from(c.to_ascii_lowercase() as u8 - b'a');
        let mut words = Vec::new();
        let chat = CHAT.iter().flat_map(|word| std::iter::repeat_n((*word).to_owned(), CHATS));
        for sentence in sentences().into_iter().chain(chat) {
            let mut word = Vec::new();
            for c in sentence.chars().chain([' ']) {
                let known = word.len();
                match language {
                    Language::Hangul => {
                        hangul::strokes(c, |jamo| word.extend(hangul::latin(jamo).map(|key| slot(key.into()))));
                    }
                    Language::Latin if c.is_ascii_alphabetic() => word.push(slot(c)),
                    // "don't"은 한 낱말이다.
                    Language::Latin if c == '\'' => continue,
                    Language::Latin => {}
                }
                if word.len() == known && !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
        }
        words
    }

    /// 한 언어의 표.
    fn table(language: Language) -> Vec<u8> {
        let mut any = [0.0; SLOTS];
        let (mut one, mut two) = (vec![0.0; ONE], vec![0.0; ROWS * ONE]);
        let mut count = |word: &[usize], times: f32| {
            let mut before = [START; 2];
            for &slot in word {
                any[slot] += times;
                one[before[1] * SLOTS + slot] += times;
                two[(before[0] * ROWS + before[1]) * SLOTS + slot] += times;
                before = [before[1], slot];
            }
        };
        words(language).iter().for_each(|word| count(word, 1.0));
        if language == Language::Latin {
            // "don't"은 한 낱말이고, 낱말 둘을 띄어 쓴 것은 나눈다.
            let parts = |(word, level): (&'static str, u8)| word.split(' ').map(move |part| (part, level));
            let list: Vec<(Vec<usize>, f32)> = lexicon::words(false)
                .flat_map(parts)
                .map(|(word, level)| (word.bytes().filter_map(byte_slot).collect(), lexicon::weight(level)))
                .collect();
            let strokes: f32 = list.iter().map(|(word, weight)| word.len() as f32 * weight).sum();
            list.iter().for_each(|(word, weight)| count(word, weight * LISTED / strokes));
        }
        let all = any.iter().sum::<f32>() + SLOTS as f32;
        any.iter_mut().for_each(|n| *n = (*n + 1.0) / all);
        let blend = |counts: &mut [f32], less: &dyn Fn(usize) -> f32| {
            for (at, row) in counts.chunks_mut(SLOTS).enumerate() {
                let total = row.iter().sum::<f32>() + BLEND;
                row.iter_mut().enumerate().for_each(|(slot, n)| *n = (*n + BLEND * less(at * SLOTS + slot)) / total);
            }
        };
        blend(&mut one, &|at| any[at % SLOTS]);
        blend(&mut two, &|at| one[at % ONE]);
        one.iter().chain(&two).map(|p| (-p.ln() * SCALE).round().min(255.0) as u8).collect()
    }

    #[test]
    #[ignore = "표를 다시 만든다"]
    fn write_the_table() {
        let bytes = [table(Language::Hangul), table(Language::Latin)].concat();
        fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/keys/first.bin"), bytes).unwrap();
    }

    #[test]
    fn every_row_is_a_probability() {
        let sum = |row: &dyn Fn(usize) -> f32| (0..SLOTS).map(|slot| row(slot).exp()).sum::<f32>();
        for language in [Language::Hangul, Language::Latin] {
            for last in 0..ROWS {
                let one = sum(&|slot| after_one(language, last, slot));
                assert!((one - 1.0).abs() < 0.05, "{language:?} {last} {one}");
                for first in 0..ROWS {
                    let two = sum(&|slot| after_two(language, [first, last], slot));
                    assert!((two - 1.0).abs() < 0.05, "{language:?} {first} {last} {two}");
                }
            }
        }
    }

    #[test]
    fn common_strokes_are_more_likely() {
        let slot = |c: char| usize::from(c as u8 - b'a');
        // 낱말의 처음에 "ㄱ"을 눌렀으면 다음은 모음이다. "ㅗ"와 "ㅎ"은 나란히 있다.
        let after = |keys: [usize; 2], c| after_two(Language::Hangul, keys, slot(c));
        assert!(after([START, slot('r')], 'h') > after([START, slot('r')], 'g') + 2.0);
        let after = |keys: [usize; 2], c| after_two(Language::Latin, keys, slot(c));
        assert!(after([slot('t'), slot('h')], 'e') > after([slot('t'), slot('h')], 'w') + 2.0);
    }
}
