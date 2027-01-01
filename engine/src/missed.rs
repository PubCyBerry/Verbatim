//! 글에 없는 말. 한 구간에서 두 언어를 이어 말하면 모델이 한쪽을 통째로 빠뜨리기도 한다.
//!
//! 말소리가 있는데 어느 단어도 놓이지 않은 곳을 찾아, 그곳만 다른 언어로 다시 듣고 그 자리에 끼워 넣는다.

use std::{collections::HashSet, ops::Range};

use verbatim_core::{audio::SAMPLE_RATE, speaker::Word};

/// 소리의 크기를 재는 프레임 하나의 샘플 수(10 ms).
const FRAME: usize = SAMPLE_RATE / 100;

/// 단어가 놓이지 않은 곳의 말소리가 이만큼(프레임 수)을 넘으면 빠진 말로 본다. 0.9초다.
///
/// 한 언어로만 말한 합성 음성에서는 0.53초를 넘지 않았고, 한 문장이 빠지면 1.03초부터였다.
const LEAST: usize = 90;

/// 단어의 앞뒤로 이만큼(프레임 수)은 그 단어의 소리로 본다. 단어의 시각은 소리보다 조금 짧게 나온다.
const EDGE: i64 = 15;

/// 큰 소리와 조용한 때의 차이(dB). 소음이 크면 작다. 조용한 곳에서 말하면 30보다 크고, 신호 대 잡음비가 15 dB이면 19쯤이다.
pub fn contrast(pcm: &[f32]) -> f32 {
    // 완전히 조용한 음성에서도 셀 수 있게, 16비트 소리의 가장 작은 크기를 더한다.
    const LEAST: f32 = 1.0 / (32_768.0 * 32_768.0);
    let mean = |frame: &[f32]| frame.iter().map(|x| x * x).sum::<f32>() / FRAME as f32 + LEAST;
    let mut power: Vec<f32> = pcm.as_chunks::<FRAME>().0.iter().map(|frame| mean(frame)).collect();
    power.sort_by(f32::total_cmp);
    let at = |percent: usize| power.get((power.len().max(1) - 1) * percent / 100).copied().unwrap_or(LEAST);
    10.0 * (at(95) / at(10)).log10()
}

/// 프레임마다 말소리로 볼 만큼 큰지 여부.
pub struct Loud(Vec<bool>);

impl Loud {
    pub fn new(pcm: &[f32]) -> Self {
        let power: Vec<f32> = pcm.chunks(FRAME).map(|frame| frame.iter().map(|x| x * x).sum()).collect();
        let smooth: Vec<f32> = (0..power.len())
            .map(|at| {
                let near = &power[at.saturating_sub(2)..(at + 3).min(power.len())];
                near.iter().sum::<f32>() / near.len() as f32
            })
            .collect();
        let mut sorted = smooth.clone();
        sorted.sort_by(f32::total_cmp);
        // 가장 큰 말소리보다 20 dB 넘게 작으면 말소리가 아니다.
        let floor = sorted.get(sorted.len() * 95 / 100).map_or(0.0, |loud| loud / 100.0);
        Self(smooth.into_iter().map(|power| power > floor).collect())
    }

    /// 빠진 말이 있을 만큼 말소리가 긴지 여부. 짧으면 단어의 시각을 구하지 않아도 된다.
    pub fn is_long(&self) -> bool {
        self.count(0..self.0.len()) > LEAST
    }

    /// 말소리가 있는데 `words`가 놓이지 않은 곳의 샘플 자리.
    pub fn without(&self, words: &[Word]) -> Vec<Range<usize>> {
        let mut covered = vec![false; self.0.len()];
        for word in words {
            let at = |frame: i64| usize::try_from(frame).unwrap_or(0).min(covered.len());
            let (start, end) = (at(word.start_ms / 10 - EDGE), at(word.end_ms / 10 + EDGE));
            covered[start..end.max(start)].fill(true);
        }
        let mut start = 0;
        let runs = covered.chunk_by(|a, b| a == b).map(|run| {
            start += run.len();
            (run[0], start - run.len()..start)
        });
        runs.filter(|(covered, run)| !covered && self.count(run.clone()) > LEAST)
            .map(|(_, run)| run.start * FRAME..run.end * FRAME)
            .collect()
    }

    fn count(&self, frames: Range<usize>) -> usize {
        self.0[frames].iter().filter(|&&loud| loud).count()
    }
}

/// 다시 들은 글이 말인지 여부. "음…"처럼 길게 끄는 소리는 모델이 일부러 적지 않으므로, 다른 언어로 들어 "Oh."나 "La la la."가 나와도 넣지
/// 않는다.
///
/// 되풀이한 낱말은 한 번만 센다. 0.9초가 넘는 말이면 영어로 여덟 자, 한글로 네 자는 된다.
pub fn is_speech(text: &str) -> bool {
    const SOUNDS: [&str; 20] = [
        "um", "umm", "uh", "uhh", "mm", "mmm", "hm", "hmm", "mhm", "ah", "oh", "er", "erm", "음", "어", "아", "에",
        "흠", "응", "으",
    ];
    let lower = text.to_lowercase();
    let words: HashSet<&str> = lower.split(|c: char| !c.is_alphanumeric()).collect();
    let said = words.into_iter().filter(|word| !SOUNDS.contains(word));
    said.flat_map(str::chars).map(|c| if c.is_ascii() { 1 } else { 2 }).sum::<usize>() >= 8
}

/// 빠진 말이 영어 문장의 첫 낱말 바로 뒤이면 그 문장의 앞으로 옮긴다.
///
/// 한국어 뒤에 한 영어만 적었을 때, 첫 낱말("I", "He")이 앞의 한국어 위에 놓이기도 한다. 그대로 끼우면 한국어가 영어 문장의 가운데에 들어간다.
pub fn before_sentence(gap: &mut Range<usize>, words: &mut [Word]) {
    let per_ms = SAMPLE_RATE / 1_000;
    let ends = |word: &Word| word.text.ends_with(['.', '?', '!', ',']);
    if let [first, second, ..] = words
        && !ends(first)
        && first.end_ms <= (gap.start / per_ms) as i64
        && (gap.end / per_ms) as i64 <= second.start_ms
    {
        (first.start_ms, first.end_ms) = (second.start_ms, second.start_ms);
        gap.start = 0;
    }
}

/// `at_ms`에 빠졌던 `added`를 `text`에 끼워 넣는다. `added`의 단어의 시각도 `at_ms`부터 센 것이다. `text`가 `words`와 맞지 않으면 아무것도 바꾸지
/// 않고 false를 돌려준다.
pub fn insert(text: &mut String, words: &mut Vec<Word>, at_ms: i64, added: &str, added_words: &[Word]) -> bool {
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).count();
    let count = |words: &[Word]| words.iter().map(|word| letters(&word.text)).sum::<usize>();
    if count(words) != letters(text) {
        return false;
    }
    let place = words.iter().take_while(|word| word.start_ms < at_ms).count();
    let before = count(&words[..place]);
    // 단어에 붙은 문장 부호까지 앞에 남긴다.
    let last =
        before.checked_sub(1).and_then(|last| text.char_indices().filter(|(_, c)| c.is_alphanumeric()).nth(last));
    let from = last.map_or(0, |(at, _)| at);
    let split = if before == 0 { 0 } else { text[from..].find(char::is_whitespace).map_or(text.len(), |at| from + at) };
    let parts = [text[..split].trim(), added.trim(), text[split..].trim()];
    *text = parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    let moved = |word: &Word| Word { start_ms: word.start_ms + at_ms, end_ms: word.end_ms + at_ms, ..word.clone() };
    words.splice(place..place, added_words.iter().map(moved));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start_ms: i64, end_ms: i64) -> Word {
        Word { text: text.to_owned(), start_ms, end_ms }
    }

    /// (크기, ms)를 이은 소리.
    fn sound(parts: &[(f32, usize)]) -> Vec<f32> {
        parts.iter().flat_map(|&(size, ms)| (0..ms * 16).map(move |i| if i % 2 == 0 { size } else { -size })).collect()
    }

    #[test]
    fn a_long_sound_without_words_is_found() {
        let pcm = sound(&[(0.0, 300), (0.3, 1_500), (0.001, 200), (0.2, 1_600), (0.001, 400)]);
        let loud = Loud::new(&pcm);
        assert!(loud.is_long());
        let found = |words: &[Word]| -> Vec<_> {
            loud.without(words).into_iter().map(|part| (part.start / 16, part.end / 16)).collect()
        };
        assert_eq!(found(&[word("오늘은", 300, 900), word("여기까지", 950, 1_800)]), [(1_950, 4_000)]);
        // 모두 단어가 놓였다.
        assert!(found(&[word("가", 300, 1_800), word("나", 2_000, 3_600)]).is_empty());
        // 앞이 빠졌다.
        assert_eq!(found(&[word("나", 2_000, 3_600)]), [(0, 1_850)]);
    }

    #[test]
    fn noise_lowers_the_contrast() {
        let quiet = sound(&[(0.0, 300), (0.3, 1_000), (0.0, 300)]);
        let noisy: Vec<f32> =
            quiet.iter().enumerate().map(|(i, x)| x + if i % 3 == 0 { 0.09 } else { -0.045 }).collect();
        assert!(contrast(&quiet) > 60.0 && contrast(&noisy) < 20.0, "{} {}", contrast(&quiet), contrast(&noisy));
        assert!(contrast(&[]).abs() < 0.1);
    }

    #[test]
    fn a_pause_and_a_short_sound_are_not_missed_words() {
        let words = [word("네", 0, 1_000), word("그럼", 3_000, 4_000)];
        for middle in [&[(0.001, 2_000)][..], &[(0.3, 700), (0.001, 1_300)]] {
            let pcm = sound(&[&[(0.3, 1_000)], middle, &[(0.3, 1_000)]].concat());
            assert!(Loud::new(&pcm).without(&words).is_empty(), "{middle:?}");
        }
        assert!(!Loud::new(&sound(&[(0.0, 1_000), (0.3, 800), (0.0, 1_000)])).is_long());
        assert!(!Loud::new(&[]).is_long() && !Loud::new(&sound(&[(0.0, 3_000)])).is_long());
    }

    #[test]
    fn missed_words_are_put_where_they_were_said() {
        let put = |text: &str, times: &[(i64, i64)], at_ms, added: &str| {
            let mut words: Vec<Word> =
                text.split_whitespace().zip(times).map(|(text, &(start, end))| word(text, start, end)).collect();
            let mut text = text.to_owned();
            let given: Vec<Word> = added.split(' ').map(|text| word(text, 100, 200)).collect();
            assert!(insert(&mut text, &mut words, at_ms, added, &given));
            assert!(words.iter().map(|word| word.text.as_str()).eq(text.split_whitespace()));
            assert!(words.is_sorted_by_key(|word| word.start_ms));
            text
        };
        let times = [(0, 500), (600, 1_000), (4_000, 4_500)];
        assert_eq!(put("회의는 끝났습니다. 네.", &times, 1_100, "See you."), "회의는 끝났습니다. See you. 네.");
        assert_eq!(put("회의는 끝났습니다. 네.", &times, 5_000, "See you."), "회의는 끝났습니다. 네. See you.");
        assert_eq!(put("네. 그럼", &[(3_000, 3_500), (3_600, 4_000)], 0, "See you."), "See you. 네. 그럼");
    }

    #[test]
    fn words_missed_after_the_first_english_word_come_before_the_sentence() {
        let moved = |text: &str| {
            let times = [(100, 300), (2_400, 2_600), (2_700, 3_000)];
            let mut words: Vec<Word> =
                text.split(' ').zip(times).map(|(text, (start, end))| word(text, start, end)).collect();
            let mut gap = 450 * 16..2_250 * 16;
            before_sentence(&mut gap, &mut words);
            (gap.start / 16, words[0].start_ms)
        };
        assert_eq!(moved("I called you."), (0, 2_400));
        // 첫 문장을 마친 뒤이면 그 자리가 맞다.
        assert_eq!(moved("Okay. Call me."), (450, 100));
    }

    #[test]
    fn a_drawn_out_sound_is_not_speech() {
        for text in ["Um.", "Oh.", "La la la la la la.", "No, no, no, no, no.", "음, 어…", "", "...", "You."] {
            assert!(!is_speech(text), "{text}");
        }
        for text in ["See you later.", "Um, let me check.", "감사합니다.", "다음 역이야."] {
            assert!(is_speech(text), "{text}");
        }
    }

    #[test]
    fn a_text_that_differs_from_its_words_is_left_alone() {
        let (mut text, mut words) = ("하나 둘".to_owned(), vec![word("하나", 0, 500)]);
        assert!(!insert(&mut text, &mut words, 600, "three", &[]));
        assert_eq!((text.as_str(), words.len()), ("하나 둘", 1));
    }
}
