//! 바로 앞에 한 말. 다음 구간을 받아쓸 때 함께 듣는다.
//!
//! 짧게 끊긴 구간만 들으면 앞뒤를 몰라 많이 틀린다. 앞 구간의 음성을 지금 구간의 앞에 붙여 듣고, 앞의 글은 이미 적은 것으로 두고 지금 구간의
//! 글만 적으면 크게 줄어든다.

use std::sync::Arc;

use verbatim_core::{audio::SAMPLE_RATE, speaker::Word};

use crate::asr::Transcript;

/// 앞 구간까지 합친 길이의 한도. 가장 긴 그래프(30초)보다 조금 짧다.
///
/// 15초보다 길다고 더 나아지지는 않는다. 단어의 시각이 없으면 앞 구간을 통째로만 들으므로, 한도가 짧으면 긴 말 바로 뒤의 짧은 말이 앞을 듣지
/// 못한다.
pub const MOST: usize = 28 * SAMPLE_RATE;

/// 앞 구간까지 합쳐 함께 듣는 길이. 5초보다 15초가 뚜렷이 낫고, 그보다 길면 받아쓰는 시간만 늘어난다.
pub const USUAL: usize = 15 * SAMPLE_RATE;

/// 긴 앞 구간은 뒤쪽만 잘라 듣는다. 이보다 짧게 남으면 듣지 않는다.
const SHORTEST: usize = 3 * SAMPLE_RATE;

/// 고친 글의 글자 수가 이만큼까지 달라지는 것은 짧은 글에서도 받아들인다. 이름 하나를 고친 만큼이다.
const FEW_LETTERS: usize = 6;

/// 1 ms의 샘플 수.
const PER_MS: usize = SAMPLE_RATE / 1_000;

/// 받아쓴 구간 하나.
#[derive(Debug, Default, PartialEq)]
pub struct Spoken {
    pub id: i32,
    pub pcm: Vec<f32>,
    /// 모델이 적은 글. 잘못 들은 말을 고친 글로 바꿀 수 있지만([`reworded`](Self::reworded)), 말한 것을 뺀 글을 넣으면 음성과 어긋난다.
    pub text: String,
    /// 받아쓴 언어의 코드. 모르면 `None`.
    pub language: Option<String>,
    /// `text`의 단어와 시각. 구하지 않았으면 비어 있다.
    pub words: Vec<Word>,
}

impl Spoken {
    /// 같은 음성의 글을 고친 것. 모델은 앞의 글에 적힌 이름을 이어지는 글에도 적는다.
    ///
    /// 글자 수가 많이 달라졌으면 말한 것과 다른 글로 보고 `None`을 돌려준다. 음성에 없는 말이 있거나 있는 말이 빠지면 뒤의 글도 틀려진다.
    pub fn reworded(&self, text: &str, words: Vec<Word>) -> Option<Self> {
        let (before, after) = (count_letters(&self.text), count_letters(text));
        let close = after > 0 && before.abs_diff(after) <= FEW_LETTERS.max(before / 4);
        let (text, language) = (text.trim().to_owned(), self.language.clone());
        close.then(|| Self { id: self.id, pcm: self.pcm.clone(), text, language, words })
    }

    /// 끝에서 `samples`개까지에 온전히 들어가는 첫 단어의 자리와, 그 앞에서 자를 시각(ms). 단어의 시각이 없거나 너무 짧으면 `None`.
    fn cut(&self, samples: usize) -> Option<(usize, usize)> {
        let ms = |samples: usize| i64::try_from(samples / PER_MS).ok();
        let from = ms(self.pcm.len().checked_sub(samples)?)?;
        let at = self.words.iter().position(|word| word.start_ms >= from).filter(|&at| at > 0)?;
        // 단어와 단어의 가운데에서 자른다.
        let (end, start) = (self.words[at - 1].end_ms, self.words[at].start_ms);
        let cut = usize::try_from(i64::midpoint(end, start).clamp(from, start)).ok()?;
        let long = self.pcm.len().checked_sub(cut * PER_MS)? >= SHORTEST;
        let letters: usize = self.words.iter().map(|word| count_letters(&word.text)).sum();
        (long && letters == count_letters(&self.text)).then_some((at, cut))
    }

    /// [`cut`](Self::cut)에서 자른 뒤쪽의 음성과 글.
    fn tail(&self, samples: usize) -> Option<Self> {
        let (at, cut) = self.cut(samples)?;
        let gone: usize = self.words[..at].iter().map(|word| count_letters(&word.text)).sum();
        let mut letters = self.text.char_indices().filter(|(_, c)| c.is_alphanumeric());
        let text = self.text[letters.nth(gone)?.0..].to_owned();
        let shift = i64::try_from(cut).ok()?;
        let word = |word: &Word| Word { start_ms: word.start_ms - shift, end_ms: word.end_ms - shift, ..word.clone() };
        let words = self.words[at..].iter().map(word).collect();
        Some(Self { id: self.id, pcm: self.pcm[cut * PER_MS..].to_vec(), text, language: self.language.clone(), words })
    }
}

fn count_letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

/// 이어서 말한 구간들. 오래된 것부터 있다.
#[derive(Clone, Debug, Default)]
pub struct Before {
    spoken: Vec<Arc<Spoken>>,
}

impl Before {
    /// `near`에 이어지는 구간이 함께 들을 앞 구간. `near`까지 이어지지 않았으면 비어 있다.
    pub fn of(&self, near: Option<i32>) -> &[Arc<Spoken>] {
        if near.is_some() && self.spoken.last().map(|last| last.id) == near { &self.spoken } else { &[] }
    }

    /// 확정한 구간을 더한다. 앞과 이어지지 않으면 앞을 버리고, 믿을 수 없는 글이면 이 구간까지 버린다.
    pub fn add(&mut self, id: i32, near: Option<i32>, pcm: &[f32], result: &Transcript) {
        if self.of(near).last().is_none_or(|last| last.language != result.language) {
            self.clear();
        }
        let text = result.text.trim();
        // 여러 언어가 섞였거나, 끊겼거나, 빈 글 뒤에 이으면 틀린 것이 이어진다.
        if !result.usable() || result.truncated() || result.mixed || text.is_empty() {
            return self.clear();
        }
        let language = result.language.clone();
        let words = result.words.clone();
        self.spoken.push(Arc::new(Spoken { id, pcm: pcm.to_vec(), text: text.to_owned(), language, words }));
        // 뒤쪽만 잘라 들을 수 있으므로 한도에 걸친 구간까지 남긴다.
        let mut length = 0;
        let keep = self.spoken.iter().rev().take_while(|spoken| {
            let needed = length < MOST;
            length += spoken.pcm.len();
            needed
        });
        self.spoken.drain(..self.spoken.len() - keep.count());
    }

    /// 다른 모델로 다시 받아쓴 글로 바꾼다. 여러 언어가 섞였으면 모두 버린다.
    pub fn rewrite(&mut self, id: i32, result: &Transcript) {
        if result.mixed && self.spoken.last().is_some_and(|last| last.id == id) {
            return self.clear();
        }
        let text = result.text.trim();
        if let Some(last) = self.spoken.last_mut().filter(|last| last.id == id && last.text != text) {
            *last = Arc::new(Spoken {
                id,
                pcm: last.pcm.clone(),
                text: text.to_owned(),
                language: last.language.clone(),
                words: result.words.clone(),
            });
        }
    }

    /// 버리거나 지운 구간이 있으면 모두 잊는다.
    pub fn forget(&mut self, gone: impl Fn(i32) -> bool) {
        if self.spoken.iter().any(|spoken| gone(spoken.id)) {
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        self.spoken.clear();
    }
}

/// 통째로 들어가는 뒤쪽 구간들이 시작하는 자리와, 그 앞의 구간을 잘라 넣을 수 있는 샘플 수.
fn fit(spoken: &[Arc<Spoken>], samples: usize, room: usize) -> (usize, usize) {
    let mut used = samples;
    let fits = spoken.iter().rev().take_while(|spoken| {
        let fits = used + spoken.pcm.len() <= room;
        used += if fits { spoken.pcm.len() } else { 0 };
        fits
    });
    (spoken.len() - fits.count(), room.saturating_sub(used))
}

/// 지금 구간(`samples`)까지 합쳐 `room`개 샘플에 들어가는, 뒤쪽의 구간들. 통째로 들어가지 않는 구간은 들어가는 만큼 뒤쪽을 자른다.
pub fn last(spoken: &[Arc<Spoken>], samples: usize, room: usize) -> Vec<Arc<Spoken>> {
    let (whole, left) = fit(spoken, samples, room);
    let cut = whole.checked_sub(1).and_then(|at| spoken[at].tail(left)).map(Arc::new);
    cut.into_iter().chain(spoken[whole..].iter().cloned()).collect()
}

/// [`last`]가 돌려줄 구간들의 샘플 수. 음성을 복사하지 않으므로 음성 조각이 올 때마다 불러도 된다.
pub fn last_length(spoken: &[Arc<Spoken>], samples: usize, room: usize) -> usize {
    let (whole, left) = fit(spoken, samples, room);
    let cut = whole.checked_sub(1).and_then(|at| Some(spoken[at].pcm.len() - spoken[at].cut(left)?.1 * PER_MS));
    cut.unwrap_or(0) + spoken[whole..].iter().map(|spoken| spoken.pcm.len()).sum::<usize>()
}

/// 앞의 글을 이어 적은 글을 다듬는다. 앞 문장을 마치는 부호부터 적기도 한다.
pub fn without_ending(text: &str) -> &str {
    text.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '.' | ',' | '?' | '!' | '。' | '、' | '？' | '！')
    })
}

/// 지금 구간의 글 대신 앞의 글을 다시 적은 것 같은지 여부.
pub fn repeats(text: &str, spoken: &[Arc<Spoken>]) -> bool {
    let flat = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let text = flat(text);
    // 짧은 대답은 거듭 말하기도 한다.
    spoken.iter().map(|spoken| flat(&spoken.text)).any(|said| said.chars().count() >= 8 && text.starts_with(&said))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = SAMPLE_RATE;

    fn said(text: &str, language: Option<&str>) -> Transcript {
        let mut said = Transcript::written(text, 1_000, 1);
        said.language = language.map(str::to_owned);
        said
    }

    fn ids(spoken: &[Arc<Spoken>]) -> Vec<i32> {
        spoken.iter().map(|spoken| spoken.id).collect()
    }

    #[test]
    fn a_text_that_lost_what_was_said_is_not_used() {
        let spoken =
            Spoken {
                id: 3, pcm: vec![0.5; 8], text: "입행 축제는 언제 해요?".to_owned(), ..Spoken::default()
            };
        let reworded = |text: &str| spoken.reworded(text, Vec::new());
        let fixed = reworded("이펭 축제는 언제 해요?").unwrap();
        assert_eq!((fixed.id, fixed.pcm.len(), fixed.text.as_str()), (3, 8, "이펭 축제는 언제 해요?"));
        assert!(reworded("이펭").is_none() && reworded("").is_none());
        assert!(reworded(&"이펭 축제는 언제 해요? ".repeat(2)).is_none());
    }

    #[test]
    fn only_what_was_said_right_before_is_heard_again() {
        let mut before = Before::default();
        assert!(before.of(None).is_empty() && before.of(Some(0)).is_empty());
        before.add(0, None, &vec![0.0; SECOND], &said("하나.", Some("ko")));
        before.add(1, Some(0), &vec![0.0; SECOND], &said("둘.", Some("ko")));
        assert_eq!((ids(before.of(Some(1))), before.of(Some(1))[1].text.as_str()), (vec![0, 1], "둘."));
        // 오래 쉬었거나 새로 시작했거나, 앞 구간이 아직 확정되지 않았다.
        assert!(before.of(None).is_empty() && before.of(Some(0)).is_empty() && before.of(Some(2)).is_empty());
        // 끊긴 뒤에 말하면 거기부터 다시 모은다.
        before.add(2, None, &vec![0.0; SECOND], &said("셋.", Some("ko")));
        assert_eq!(ids(before.of(Some(2))), [2]);
        before.forget(|id| id == 7);
        assert_eq!(ids(before.of(Some(2))), [2]);
        before.forget(|id| id == 2);
        assert!(before.of(Some(2)).is_empty());
    }

    #[test]
    fn a_text_that_cannot_be_trusted_ends_the_chain() {
        let mut mixed = said("오늘은 Let's go", Some("ko"));
        mixed.mixed = true;
        for bad in [said(" ", Some("ko")), mixed, Transcript::fake("반복 반복", 1, 1, true)] {
            let mut before = Before::default();
            before.add(0, None, &[0.0], &said("하나.", Some("ko")));
            before.add(1, Some(0), &[0.0], &bad);
            assert!(before.of(Some(1)).is_empty() && before.of(Some(0)).is_empty());
        }
        // 언어가 바뀌면 바뀐 구간부터 이어진다.
        let mut before = Before::default();
        before.add(0, None, &[0.0], &said("하나.", Some("ko")));
        before.add(1, Some(0), &[0.0], &said("Two.", Some("en")));
        assert_eq!(ids(before.of(Some(1))), [1]);
    }

    #[test]
    fn the_oldest_are_left_out_when_there_is_no_room() {
        let mut before = Before::default();
        for id in 0..10 {
            before.add(id, (id > 0).then_some(id - 1), &vec![0.0; 4 * SECOND], &said("말.", None));
        }
        // 메모리에는 한도에 걸친 것까지만 남는다. 단어의 시각이 없으면 자르지 못한다.
        assert_eq!(ids(before.of(Some(9))), [3, 4, 5, 6, 7, 8, 9]);
        let of = |samples, room| ids(&last(before.of(Some(9)), samples, room));
        assert_eq!(of(2 * SECOND, 10 * SECOND), [8, 9]);
        assert_eq!(of(6 * SECOND, 10 * SECOND), [9]);
        // 지금 구간이 길면 혼자 듣는다.
        assert!(of(6 * SECOND + 1, 10 * SECOND).is_empty() && of(30 * SECOND, USUAL).is_empty());
    }

    #[test]
    fn only_the_end_of_a_long_segment_is_heard() {
        let word = |(at, text): (usize, &str)| {
            let start_ms = at as i64 * 2_000 + 200;
            Word { text: text.to_owned(), start_ms, end_ms: start_ms + 1_000 }
        };
        let texts = ["하나", "둘,", "셋", "넷.", "다섯", "여섯", "일곱", "여덟", "아홉", "열."];
        let long = Spoken {
            pcm: (0..20 * SECOND).map(|at| at as f32).collect(),
            text: texts.join(" "),
            words: texts.into_iter().enumerate().map(word).collect(),
            ..Spoken::default()
        };
        let long = [Arc::new(long)];
        // 지금 구간 5초와 합쳐 15초. 10초부터 들어가고, 10초 뒤에 처음 시작하는 단어는 "여섯"이다.
        let heard = last(&long, 5 * SECOND, 15 * SECOND);
        assert_eq!(
            (heard.len(), heard[0].text.as_str(), heard[0].words[0].start_ms),
            (1, "여섯 일곱 여덟 아홉 열.", 200)
        );
        assert_eq!((heard[0].pcm.len(), heard[0].pcm[0]), (10 * SECOND, (10 * SECOND) as f32));
        // 단어의 가운데에서 시작하지 않는다.
        let heard = last(&long, 5 * SECOND + SECOND / 2, 15 * SECOND);
        assert_eq!(heard[0].text, "일곱 여덟 아홉 열.");
        assert_eq!(heard[0].pcm.len(), 20 * SECOND - (11_200 + 12_200) / 2 * 16);
        // 너무 짧게 남거나, 단어의 시각이 없거나, 글과 단어가 다르면 듣지 않는다.
        assert!(last(&long, 12 * SECOND + SECOND / 2, 15 * SECOND).is_empty());
        let without = |words: Vec<Word>, text: &str| {
            [Arc::new(Spoken { pcm: long[0].pcm.clone(), text: text.to_owned(), words, ..Spoken::default() })]
        };
        assert!(last(&without(Vec::new(), &long[0].text), 5 * SECOND, 15 * SECOND).is_empty());
        assert!(last(&without(long[0].words.clone(), "다른 글"), 5 * SECOND, 15 * SECOND).is_empty());
        // 그 뒤의 구간은 통째로 듣는다.
        let next = Arc::new(Spoken { id: 1, pcm: vec![0.0; 2 * SECOND], text: "네.".to_owned(), ..Spoken::default() });
        let both = [long[0].clone(), next];
        // 길이만 구한 것도 같다.
        for (samples, room) in [(0, 28), (2, 15), (3, 15), (5, 15), (11, 15), (14, 15), (16, 15), (3, 40)] {
            let (samples, room) = (samples * SECOND + 77, room * SECOND);
            let copied: usize = last(&both, samples, room).iter().map(|spoken| spoken.pcm.len()).sum();
            assert_eq!(last_length(&both, samples, room), copied, "{samples} {room}");
            assert!(copied == 0 || copied + samples <= room + PER_MS);
        }
        let heard = last(&both, 3 * SECOND, 15 * SECOND);
        assert_eq!(
            heard.iter().map(|spoken| spoken.text.as_str()).collect::<Vec<_>>(),
            ["여섯 일곱 여덟 아홉 열.", "네."]
        );
    }

    #[test]
    fn the_end_of_the_last_sentence_and_its_words_are_noticed() {
        assert_eq!(without_ending(". 확인해 주세요."), "확인해 주세요.");
        assert_eq!((without_ending("네."), without_ending(" .")), ("네.", ""));
        let spoken = [Arc::new(Spoken {
            id: 0,
            pcm: Vec::new(),
            text: "내일 본관에서 만나요.".to_owned(),
            ..Spoken::default()
        })];
        assert!(repeats("내일 본관에서 만나요. 네.", &spoken));
        assert!(!repeats("본관에서 만나요.", &spoken));
        let short = [Arc::new(Spoken { id: 0, pcm: Vec::new(), text: "네, 네.".to_owned(), ..Spoken::default() })];
        assert!(!repeats("네네 알겠습니다.", &short));
    }
}
