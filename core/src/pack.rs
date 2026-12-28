//! 음성 파일의 구간을 묶어 한 번에 전사하고, 그 글을 다시 구간마다 나눈다.
//!
//! 한 번에 전사하는 구간들을 묶음이라고 부른다. 짧은 구간만 들으면 앞뒤를 몰라 많이 틀리고, 30초짜리 그래프 하나만 있는 encoder는 짧은 구간에도 같은
//! 시간을 쓴다. 뒤의 말까지 이미 있는 파일에서는 묶으면 둘 다 나아진다.

use crate::{
    audio::SAMPLE_RATE,
    speaker::{Word, locate},
};

/// 구간이 둘 이상인 묶음의 가장 긴 길이. 가장 긴 그래프(30초)보다 조금 짧다.
pub const MOST: usize = 28 * SAMPLE_RATE;

/// 되도록 이보다 짧은 묶음을 만들지 않는다. 이보다 짧으면 더 틀린다.
const LEAST: usize = 15 * SAMPLE_RATE;

/// 말한 구간에서 이만큼 낱말이 하나도 시작되지 않으면 빠뜨린 것으로 본다. 구간 안의 쉼은 1초가 되지 않는다.
const MISSED_MS: i64 = 3_000;

/// 말한 구간 하나. 자리는 파일의 처음부터 센 샘플 수다.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    pub start: u64,
    pub end: u64,
    /// 말이 끊기지 않고 앞 구간에서 이어졌는지 여부.
    pub follows: bool,
    pub pcm: Vec<f32>,
}

/// 구간을 차례로 받아 묶는다.
#[derive(Debug, Default)]
pub struct Packer {
    waiting: Vec<Piece>,
}

impl Packer {
    /// 구간을 더하고, 다 찬 묶음을 돌려준다.
    pub fn push(&mut self, piece: Piece) -> Vec<Pack> {
        self.waiting.push(piece);
        let mut packs = Vec::new();
        while self.waiting.len() > 1 && samples(&self.waiting) > MOST {
            let rest = self.waiting.split_off(self.cut());
            packs.push(Pack { pieces: std::mem::replace(&mut self.waiting, rest) });
        }
        packs
    }

    /// 남은 구간의 묶음. 파일이 끝났을 때나, 말이 오래 없어 기다리지 않을 때 부른다. 그 뒤에도 구간을 이어 넣을 수 있다.
    pub fn finish(&mut self) -> Option<Pack> {
        (!self.waiting.is_empty()).then(|| Pack { pieces: std::mem::take(&mut self.waiting) })
    }

    /// 넘친 구간들을 자를 곳. [`LEAST`]를 채운 뒤의 사이 가운데 가장 오래 쉰 곳이고, 그런 사이가 없으면 들어가는 만큼이다.
    fn cut(&self) -> usize {
        let (mut length, mut fits, mut best) = (0, 1, None);
        for (at, pair) in self.waiting.windows(2).enumerate() {
            length += pair[0].pcm.len();
            if length > MOST {
                break;
            }
            fits = at + 1;
            let pause = pair[1].start.saturating_sub(pair[0].end);
            if length >= LEAST && best.is_none_or(|(longest, _)| pause >= longest) {
                best = Some((pause, fits));
            }
        }
        best.map_or(fits, |(_, at)| at)
    }
}

fn samples(pieces: &[Piece]) -> usize {
    pieces.iter().map(|piece| piece.pcm.len()).sum()
}

/// 한 번에 전사하는 구간들. 비어 있지 않다.
#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    pieces: Vec<Piece>,
}

impl Pack {
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    pub fn into_pieces(self) -> Vec<Piece> {
        self.pieces
    }

    /// 이어 붙인 소리. 구간 사이의 쉼은 구간에 이미 담긴 앞뒤의 여유만 남는다.
    pub fn pcm(&self) -> Vec<f32> {
        self.pieces.iter().flat_map(|piece| &piece.pcm).copied().collect()
    }

    /// 묶음을 전사한 글과 단어를 구간마다 나눈다. 돌려주는 시각은 구간의 시작을 0으로 센다.
    ///
    /// 단어를 글에서 찾지 못하거나, 말한 곳에 글이 없으면 `None`이다. 그러면 구간마다 따로 전사해야 한다.
    pub fn split(&self, text: &str, words: &[Word]) -> Option<Vec<(String, Vec<Word>)>> {
        let ms = |samples: usize| (samples * 1000 / SAMPLE_RATE) as i64;
        // 구간마다 묶음에서 끝나는 자리.
        let ends: Vec<i64> = self
            .pieces
            .iter()
            .scan(0, |end, piece| {
                *end += piece.pcm.len();
                Some(ms(*end))
            })
            .collect();
        let starts = words.iter().map(|word| word.start_ms).chain(ends.last().copied());
        let mut last = 0;
        for start in starts {
            if start - last >= MISSED_MS {
                return None;
            }
            last = last.max(start);
        }

        let places = locate(text, words)?;
        let mut parts = vec![(String::new(), Vec::new()); self.pieces.len()];
        let (mut piece, mut from) = (0, 0);
        for (n, (word, &place)) in words.iter().zip(&places).enumerate() {
            let middle = (word.start_ms + word.end_ms) / 2;
            // 글의 순서를 지키도록 앞 단어의 구간보다 앞으로는 가지 않는다.
            let own = ends.partition_point(|&end| end <= middle).clamp(piece, self.pieces.len() - 1);
            if own > piece {
                // 단어 앞의 따옴표는 그 단어와 함께 간다.
                let before = if n == 0 { 0 } else { places[n - 1] + words[n - 1].text.trim().len() };
                let cut = text[before..place].rfind(char::is_whitespace).map_or(place, |at| before + at);
                let cut = if n == 0 { 0 } else { cut };
                parts[piece].0 = text[from..cut].trim().to_owned();
                (piece, from) = (own, cut);
            }
            let (start, end) = (if piece == 0 { 0 } else { ends[piece - 1] }, ends[piece]);
            let within = |at: i64| at.clamp(start, end) - start;
            let word = Word { start_ms: within(word.start_ms), end_ms: within(word.end_ms), ..word.clone() };
            parts[piece].1.push(word);
        }
        parts[piece].0 = text[from..].trim().to_owned();
        Some(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(시작, 길이)`(ms)의 구간들.
    fn pieces(times: &[(u64, u64)]) -> Vec<Piece> {
        let at = |ms: u64| ms * SAMPLE_RATE as u64 / 1000;
        let piece = |&(start, length)| Piece {
            start: at(start),
            end: at(start + length),
            follows: false,
            pcm: vec![start as f32; at(length) as usize],
        };
        times.iter().map(piece).collect()
    }

    fn pack(pieces: Vec<Piece>) -> Vec<Pack> {
        let mut packer = Packer::default();
        let mut packs: Vec<Pack> = pieces.into_iter().flat_map(|piece| packer.push(piece)).collect();
        packs.extend(packer.finish());
        assert_eq!(packer.finish(), None);
        packs
    }

    fn lengths(times: &[(u64, u64)]) -> Vec<usize> {
        pack(pieces(times)).iter().map(|pack| pack.pieces().len()).collect()
    }

    fn word(text: &str, start_ms: i64, end_ms: i64) -> Word {
        Word { text: text.to_owned(), start_ms, end_ms }
    }

    /// 시험에서만 쓰는 난수. `below`보다 작은 수를 낸다.
    struct Random(u64);

    impl Random {
        fn below(&mut self, below: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % below
        }
    }

    #[test]
    fn a_full_pack_is_cut_at_the_longest_pause_after_fifteen_seconds() {
        assert!(lengths(&[]).is_empty());
        assert_eq!(lengths(&[(0, 9_000), (9_500, 9_000), (19_000, 9_000)]), [3]);
        // 16초 뒤에서 2초를 쉬었다. 8초 뒤의 5초는 너무 이르다.
        assert_eq!(lengths(&[(0, 8_000), (13_000, 8_000), (23_000, 8_000), (31_500, 8_000)]), [2, 2]);
        // 똑같이 쉬었으면 많이 담는다.
        assert_eq!(lengths(&[(0, 8_000), (8_500, 8_000), (17_000, 8_000), (25_500, 8_000)]), [3, 1]);
        // 15초를 채우고 자를 곳이 없다.
        assert_eq!(lengths(&[(0, 5_000), (6_000, 5_000), (12_000, 27_000), (40_000, 1_000)]), [2, 2]);
        // 혼자서 넘치는 구간은 나누지 않는다.
        assert_eq!(lengths(&[(0, 29_400), (30_000, 29_400), (60_000, 1_000)]), [1, 1, 1]);
    }

    #[test]
    fn every_piece_is_in_one_pack_and_every_word_in_one_piece() {
        let mut random = Random(619);
        for _ in 0..40 {
            let mut at = 0;
            let times: Vec<(u64, u64)> = (0..random.below(40))
                .map(|_| {
                    let long = if random.below(4) == 0 { 29_000 } else { 6_000 };
                    let (start, length) = (at + random.below(4_000), 450 + random.below(long));
                    at = start + length;
                    (start, length)
                })
                .collect();
            let given = pieces(&times);
            let ends: Vec<(u64, u64)> = given.iter().map(|piece| (piece.start, piece.end)).collect();
            let packs = pack(given);
            assert!(packs.iter().flat_map(|pack| pack.pieces()).map(|piece| (piece.start, piece.end)).eq(ends));
            for pack in packs {
                let length = pack.pcm().len();
                assert!(length <= 472_000 && (length <= MOST || pack.pieces().len() == 1), "{length}");
                assert_eq!(length, samples(pack.pieces()));

                let (mut text, mut words, mut at) = (String::new(), Vec::new(), 0);
                while at < (length / 16) as i64 {
                    let (token, end) =
                        (["네,", "\"그래서", "회의를", "3시에", "네"][random.below(5) as usize], at + 1_500);
                    text += [" ", "  ", "\n"][random.below(3) as usize];
                    text += token;
                    // 모델에 따라 부호는 단어에 없기도 하다.
                    let bare = token.trim_matches(['"', ',']);
                    words.push(word(if random.below(2) == 0 { bare } else { token }, at + 100, end));
                    at = end;
                }
                let parts = pack.split(&text, &words).unwrap();
                assert_eq!(parts.len(), pack.pieces().len());
                let tokens = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
                assert_eq!(parts.iter().flat_map(|(text, _)| tokens(text)).collect::<Vec<_>>(), tokens(&text));
                let kept = parts.iter().flat_map(|(_, words)| words).map(|word| &word.text);
                assert!(kept.eq(words.iter().map(|word| &word.text)));
                for ((text, words), piece) in parts.iter().zip(pack.pieces()) {
                    assert_eq!(tokens(text).len(), words.len(), "{text:?} {words:?}");
                    let end = (piece.pcm.len() / 16) as i64 + 1;
                    assert!(words.iter().all(|word| 0 <= word.start_ms && word.start_ms <= word.end_ms));
                    assert!(words.iter().all(|word| word.end_ms <= end), "{words:?} {end}");
                }
            }
        }
    }

    #[test]
    fn words_go_to_the_piece_they_were_said_in() {
        let [pack] = &pack(pieces(&[(1_000, 2_000), (5_000, 1_000), (9_000, 2_000)]))[..] else { panic!() };
        let words = [
            word("네", 100, 400),
            word("알겠습니다", 500, 1_900),
            word("다음은", 1_950, 3_500),
            word("끝", 3_400, 4_900),
        ];
        let parts = pack.split("네, 알겠습니다. \"다음은 끝\"", &words).unwrap();
        // 구간의 경계에 걸친 단어의 시각은 구간 안으로 줄인다.
        let expected = [
            ("네, 알겠습니다.", vec![word("네", 100, 400), word("알겠습니다", 500, 1_900)]),
            ("\"다음은", vec![word("다음은", 0, 1_000)]),
            ("끝\"", vec![word("끝", 400, 1_900)]),
        ];
        assert_eq!(parts, expected.map(|(text, words)| (text.to_owned(), words)));
        // 짧은 소음이었던 구간에는 글이 없다.
        let parts = pack.split("네 끝", &[word("네", 100, 1_900), word("끝", 3_050, 4_900)]).unwrap();
        assert!(parts.iter().map(|(text, _)| text).eq(["네", "", "끝"]));
        // 띄어 쓰지 않는 글은 단어의 앞에서 나눈다.
        let parts = pack.split(
            "はい、次は終わり",
            &[word("はい", 0, 900), word("次は", 2_100, 2_900), word("終わり", 3_100, 4_000)],
        );
        assert!(parts.unwrap().iter().map(|(text, _)| text).eq(["はい、", "次は", "終わり"]));
    }

    #[test]
    fn a_text_that_misses_what_was_said_is_not_split() {
        let [pack] = &pack(pieces(&[(0, 4_000), (5_000, 4_000)]))[..] else { panic!() };
        let said = |times: &[i64]| {
            let words: Vec<Word> = times.iter().map(|&at| word("말", at, at + 300)).collect();
            pack.split(&vec!["말"; times.len()].join(" "), &words)
        };
        assert!(said(&[200, 2_500, 4_300, 6_500]).is_some());
        // 처음, 가운데, 끝을 빠뜨렸다.
        for times in [&[3_100, 5_000, 6_500][..], &[200, 2_500, 6_000], &[200, 2_500, 4_300], &[]] {
            assert_eq!(said(times), None, "{times:?}");
        }
        assert_eq!(pack.split("다른 글", &[2_000, 4_500, 6_000].map(|at| word("말", at, at + 300))), None);
    }
}
