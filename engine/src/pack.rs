//! 묶음을 전사해 구간마다의 결과로 나눈다.

use verbatim_core::{
    audio::samples_to_ms,
    pack::{Pack, Piece},
};

use crate::{asr::Transcript, info};

/// 묶음을 한 번에 전사하고, 결과를 구간마다 하나씩 돌려준다. 글이 끊겼거나 구간마다 나누지 못하면 그 묶음만 구간마다 다시 전사한다.
///
/// `run`은 음성을 전사한다. 둘째 값은 묶음에서 몇 번째 구간인지이고, 묶음을 한 번에 전사할 때는 `None`이다. 구간이 하나뿐인 묶음은 구간으로
/// 전사한다. `run`이 도중에 그만두어 `None`을 돌려주면 이 함수도 `None`이고, 나중에 묶음을 처음부터 다시 전사하면 된다.
///
/// 단어의 시각으로 나누므로, 시각을 내지 못하는 모델로 부르면 묶음마다 헛되이 한 번 더 전사한다.
pub fn transcribe(
    pack: &Pack,
    mut run: impl FnMut(&[f32], Option<usize>) -> Option<Transcript>,
) -> Option<Vec<Transcript>> {
    let pieces = pack.pieces();
    if pieces.len() > 1 {
        let whole = run(&pack.pcm(), None)?;
        let sound = whole.usable() && !whole.truncated();
        if let Some(parts) = sound.then(|| pack.split(&whole.text, &whole.words)).flatten() {
            let (mut start, mut read, mut word) = (0, 0, 0);
            let part = |((text, words), piece): ((String, _), &Piece)| {
                // 나눈 글은 전체의 글에 차례대로 있다.
                let at = whole.text[read..].find(&text).map_or(read..read, |at| read + at..read + at + text.len());
                read = at.end;
                let listed = whole.listed.as_ref().filter(|listed| listed.text == whole.text);
                let listed = listed.and_then(|listed| listed.part(at));
                let count = text.split_whitespace().count();
                let mut part = whole.part(text, words, samples_to_ms(start) as i64, piece.pcm.len());
                (part.listed, part.swaps) = (listed, whole.swaps_in(word..word + count));
                word += count;
                start += piece.pcm.len();
                part
            };
            return Some(parts.into_iter().zip(pieces).map(part).collect());
        }
        info!("verbatim-native", "transcribing {} segments one by one: {}", pieces.len(), whole.status());
    }
    pieces.iter().enumerate().map(|(n, piece)| run(&piece.pcm, Some(n))).collect()
}

#[cfg(test)]
mod tests {
    use verbatim_core::{audio::SAMPLE_RATE, fix::Listed, pack::Packer, speaker::Word};

    use super::*;

    /// 1초를 쉬면서 2초씩 말한 구간들의 묶음.
    fn pack(count: u64) -> Pack {
        let mut packer = Packer::default();
        let second = SAMPLE_RATE as u64;
        for n in 0..count {
            let (start, end) = (3 * n * second, (3 * n + 2) * second);
            assert!(packer.push(Piece { start, end, follows: false, pcm: vec![0.0; 2 * SAMPLE_RATE] }).is_empty());
        }
        packer.finish().unwrap()
    }

    fn said(text: &str, starts: &[i64], pcm: &[f32]) -> Transcript {
        let word = |(text, &start_ms): (&str, _)| Word { text: text.to_owned(), start_ms, end_ms: start_ms + 500 };
        let mut said = Transcript::written(text, pcm.len() as u64 / 16, 600);
        said.words = text.split(' ').zip(starts).map(word).collect();
        said.language = Some("ko".to_owned());
        said
    }

    #[test]
    fn a_pack_is_transcribed_once_and_split() {
        let mut calls = Vec::new();
        let parts = transcribe(&pack(3), |pcm, piece| {
            calls.push((pcm.len() / SAMPLE_RATE, piece));
            Some(said("하나 둘. 셋", &[100, 2_100, 4_100], pcm))
        });
        assert_eq!(calls, [(6, None)]);
        let parts = parts.unwrap();
        assert!(parts.iter().map(|part| part.text.as_str()).eq(["하나", "둘.", "셋"]));
        for part in parts {
            assert!(part.usable() && !part.truncated());
            assert_eq!((part.audio_ms, part.wall_ms, part.words[0].start_ms), (2_000, 200, 100));
            assert_eq!(part.language.as_deref(), Some("ko"));
        }
    }

    #[test]
    fn a_swapped_word_stays_in_the_segment_it_was_said_in() {
        let text = "꽈리고추 꽈리고추 볶음";
        let word = "꽈리고추".len();
        let parts = transcribe(&pack(2), |pcm, _| {
            let swaps = vec![(0..word, "과리고추".to_owned())];
            let mut said = said(text, &[100, 2_100, 2_700], pcm);
            said.listed = Some(Listed { text: text.to_owned(), swaps });
            Some(said)
        });
        let parts = parts.unwrap();
        let back = |part: &Transcript| part.listed.as_ref().map(|listed| listed.take_back(&part.text, &[]).0);
        assert_eq!(parts.iter().map(back).collect::<Vec<_>>(), [Some("과리고추".to_owned()), None]);
    }

    #[test]
    fn only_a_pack_that_failed_is_transcribed_piece_by_piece() {
        let failures: [fn(&[f32]) -> Transcript; 4] = [
            // 끝을 빠뜨렸다.
            |pcm| said("하나", &[100], pcm),
            // 단어의 시각이 없다.
            |pcm| said("하나 둘 셋", &[], pcm),
            |pcm| Transcript::fake_repeated("하나 하나 하나", pcm.len() as u64 / 16),
            |pcm| said("", &[], pcm),
        ];
        for fail in failures {
            let mut calls = Vec::new();
            let parts = transcribe(&pack(3), |pcm, piece| {
                calls.push(piece);
                Some(if piece.is_none() { fail(pcm) } else { said("말", &[100], pcm) })
            });
            assert_eq!(calls, [None, Some(0), Some(1), Some(2)]);
            assert!(parts.unwrap().iter().map(|part| part.text.as_str()).eq(["말"; 3]));
        }
        // 하나뿐인 구간은 한 번만 전사하고, 글이 없어도 그대로 돌려준다.
        let mut calls = Vec::new();
        let parts = transcribe(&pack(1), |pcm, piece| {
            calls.push(piece);
            Some(said("", &[], pcm))
        });
        assert_eq!((calls, parts.unwrap().len()), (vec![Some(0)], 1));
    }

    #[test]
    fn nothing_is_given_when_it_was_interrupted() {
        for stop in 0..4 {
            let mut calls = 0;
            let parts = transcribe(&pack(3), |pcm, _| {
                calls += 1;
                (calls <= stop).then(|| said("하나", &[], pcm))
            });
            assert!(parts.is_none());
            assert_eq!(calls, stop + 1);
        }
    }
}
