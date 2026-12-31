//! 긴 음성을 조용한 곳에서 나눈다. 모델은 나눈 조각을 따로 전사한다.

use std::ops::Range;

const SAMPLE_RATE: usize = 16_000;
/// 한 번에 전사하는 음성의 한도.
const MAX: usize = 35 * SAMPLE_RATE;
/// 조각의 끝에서 이만큼 앞까지 조용한 곳을 찾는다.
const SEARCH: usize = 5 * SAMPLE_RATE;
/// 소리의 크기를 재는 단위.
const WINDOW: usize = SAMPLE_RATE / 10;

/// 음성을 나눌 범위. 30초까지는 나누지 않는다.
pub(crate) fn split(pcm: &[f32]) -> Vec<Range<usize>> {
    if pcm.len() <= MAX - SEARCH {
        return std::iter::once(0..pcm.len()).collect();
    }
    let mut out = Vec::new();
    let mut start = 0;
    while pcm.len() - start > MAX {
        let from = start + MAX - SEARCH;
        // 마지막 창은 보지 않는다. 모델을 만든 쪽의 코드가 이렇게 나눈다.
        let windows = pcm[from..from + SEARCH - WINDOW].as_chunks::<WINDOW>().0.iter();
        let energy = windows.map(|window| window.iter().map(|x| f64::from(x * x)).sum::<f64>());
        let quietest = energy.enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |(index, _)| index);
        let end = from + quietest * WINDOW;
        out.push(start..end);
        start = end;
    }
    out.push(start..pcm.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_audio_is_cut_at_the_quietest_window() {
        let mut pcm = vec![0.5; 80 * SAMPLE_RATE];
        assert_eq!(split(&pcm[..30 * SAMPLE_RATE]).len(), 1);
        assert_eq!(split(&pcm[..34 * SAMPLE_RATE]).len(), 1);
        pcm[32 * SAMPLE_RATE..33 * SAMPLE_RATE].fill(0.0);
        let parts = split(&pcm);
        assert_eq!(parts[0], 0..32 * SAMPLE_RATE);
        assert_eq!(parts[1].start, parts[0].end);
        assert_eq!(parts.last().unwrap().end, pcm.len());
        assert!(parts.iter().all(|part| part.len() <= MAX));
    }
}
