//! 받아쓴 말이 사전의 단어로도 들리는지 음성 모델에 되물어, 그런 자리만 사전의 단어로 바꾼다.

use std::ops::Range;

use verbatim_core::{fix::Listed, mishear::Guess};

use crate::asr::Doubt;

/// 글의 바이트 범위와 그 자리에 넣을 말.
pub type Swap = (Range<usize>, String);

/// 사전의 단어로 바꾼 글.
pub(crate) struct Swapped {
    /// 음성 모델이 적은 글.
    pub heard: String,
    /// 바꾼 자리. 글의 차례대로 있다.
    pub swaps: Vec<Swap>,
    /// 바꾼 글.
    pub text: String,
}

impl Swapped {
    /// 바꾼 글에서 바꾼 낱말의 자리와 음성 모델이 적은 말.
    pub fn listed(&self) -> Listed {
        let mut shift = 0isize;
        let back = |(at, new): &Swap| {
            let start = at.start.saturating_add_signed(shift);
            shift += new.len() as isize - at.len() as isize;
            (start..start + new.len(), self.heard[at.clone()].to_owned())
        };
        Listed { swaps: self.swaps.iter().map(back).collect(), text: self.text.clone() }
    }

    /// 음성 모델이 적은 글에서 찾은 `doubts`를 바꾼 글의 자리로 옮긴다. 바꾼 단어는 뺀다.
    pub fn carry(&self, doubts: Vec<Doubt>) -> Vec<Doubt> {
        let carried = |doubt: Doubt| {
            let (start, end) = (doubt.range.start, doubt.range.end);
            if self.swaps.iter().any(|(at, _)| at.start < end && start < at.end) {
                return None;
            }
            let before = self.swaps.iter().filter(|(at, _)| at.end <= start);
            let (added, removed) = before.fold((0, 0), |(a, r), (at, new)| (a + new.len(), r + at.len()));
            Some(Doubt { range: start + added - removed..end + added - removed, ..doubt })
        };
        doubts.into_iter().filter_map(carried).collect()
    }
}

/// 되물은 결과 `doubts`에서 바꿀 자리와 말. 글의 차례대로 있다. `guesses`는 되물은 것이다.
pub fn settle(doubts: &[Doubt], guesses: &[Guess]) -> Vec<Swap> {
    let best = |doubt: &Doubt| {
        let heard = doubt.others.iter().filter(|other| {
            let asked = |guess: &&Guess| guess.range == doubt.range && guess.text == other.text;
            other.known && guesses.iter().find(asked).is_some_and(|guess| other.gap <= guess.room)
        });
        let best = heard.min_by(|a, b| a.gap.total_cmp(&b.gap))?;
        Some((doubt.range.clone(), best.text.clone()))
    };
    doubts.iter().filter_map(best).collect()
}

#[cfg(test)]
mod tests {
    use verbatim_core::{dictionary, mishear};

    use super::*;
    use crate::asr::Other;

    fn doubt(text: &str, word: &str, others: &[(&str, f32, bool)]) -> Doubt {
        let start = text.find(word).unwrap();
        let other = |&(text, gap, known): &(&str, f32, bool)| Other { text: text.to_owned(), gap, known };
        Doubt { range: start..start + word.len(), margin: 1.0, others: others.iter().map(other).collect() }
    }

    #[test]
    fn only_a_listed_word_that_was_heard_is_put_in() {
        let text = "턱바지가 상추를 가져왔어요.";
        let guesses = mishear::find(text, &["턱받이", "턱바기"].map(str::to_owned), &|_, _| false);
        let room = guesses[0].room;
        let settled = |gap: f32| {
            let others = [("탁바지가", 0.1, false), ("턱바기가", room, true), ("턱받이가", gap, true)];
            let doubts = [doubt(text, "턱바지가", &others), doubt(text, "가져왔어요.", &[("가져갔어요.", 0.5, false)])];
            dictionary::put(text, &[], &settle(&doubts, &guesses)).0
        };
        assert_eq!(settled(room - 1.0), "턱받이가 상추를 가져왔어요.");
        assert_eq!(settled(room + 1.0), "턱바기가 상추를 가져왔어요.");
        assert_eq!(settle(&[doubt(text, "턱바지가", &[("턱받이가", room + 0.1, true)])], &guesses), []);
    }

    #[test]
    fn doubts_follow_the_text_that_was_changed() {
        let heard = "크로상이 로하랑 상추를 가져왔어요.";
        let swaps = settle(
            &[doubt(heard, "크로상이", &[("크루아상이", 0.0, true)])],
            &mishear::find(heard, &["크루아상".to_owned()], &|_, _| false),
        );
        let (text, _) = dictionary::put(heard, &[], &swaps);
        assert_eq!(text, "크루아상이 로하랑 상추를 가져왔어요.");
        let swapped = Swapped { heard: heard.to_owned(), swaps, text: text.clone() };
        let others = [("다른", 1.0, false)];
        let doubts = ["크로상이", "크로상이 로하랑", "상추를"].map(|word| doubt(heard, word, &others));
        assert_eq!(swapped.carry(doubts.to_vec()), [doubt(&text, "상추를", &others)]);
        let listed = swapped.listed();
        assert_eq!(listed.swaps, [(0.."크루아상이".len(), "크로상이".to_owned())]);
        assert_eq!(listed.take_back(&text, &[]).0, heard);
    }
}
