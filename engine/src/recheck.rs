//! 받아쓴 말이 사전의 단어로도 들리는지 음성 모델에 되물어, 그런 자리만 남긴다.

use verbatim_core::mishear::Guess;

use crate::asr::Doubt;

/// 되물은 것 `guesses`에서, 그 결과 `doubts`를 보아 그 단어로도 들린 것. 글의 차례대로 있고 겹치지 않는다.
pub fn heard<'a>(doubts: &[Doubt], guesses: &'a [Guess]) -> Vec<&'a Guess> {
    let best = |doubt: &Doubt| {
        let heard = doubt.others.iter().filter_map(|other| {
            let asked = |guess: &&Guess| guess.range == doubt.range && guess.text == other.text;
            let guess = guesses.iter().find(asked).filter(|_| other.known)?;
            (other.gap <= guess.room).then_some((other.gap, guess))
        });
        heard.min_by(|a, b| a.0.total_cmp(&b.0))
    };
    let mut found: Vec<(f32, &Guess)> = doubts.iter().filter_map(best).collect();
    // 두 낱말을 함께 바꾸는 것이 그 안의 낱말을 바꾸는 것과 겹치면 더 잘 들리는 쪽만 바꾼다.
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best: Vec<&Guess> = Vec::new();
    for (_, guess) in found {
        if best.iter().all(|other| other.range.end <= guess.range.start || guess.range.end <= other.range.start) {
            best.push(guess);
        }
    }
    best.sort_by_key(|guess| guess.range.start);
    best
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

    fn put(text: &str, found: &[&Guess]) -> String {
        let swaps: Vec<_> = found.iter().map(|guess| (guess.range.clone(), guess.text.clone())).collect();
        dictionary::put(text, &[], &swaps).0
    }

    #[test]
    fn only_a_listed_word_that_was_heard_is_put_in() {
        let text = "턱바지가 상추를 가져왔어요.";
        let guesses = mishear::find(text, &["턱받이", "턱바기"].map(str::to_owned), &|_, _| false);
        let room = guesses[0].room;
        let settled = |gap: f32| {
            let others = [("탁바지가", 0.1, false), ("턱바기가", room, true), ("턱받이가", gap, true)];
            let doubts = [doubt(text, "턱바지가", &others), doubt(text, "가져왔어요.", &[("가져갔어요.", 0.5, false)])];
            put(text, &heard(&doubts, &guesses))
        };
        assert_eq!(settled(room - 1.0), "턱받이가 상추를 가져왔어요.");
        assert_eq!(settled(room + 1.0), "턱바기가 상추를 가져왔어요.");
        assert_eq!(heard(&[doubt(text, "턱바지가", &[("턱받이가", room + 0.1, true)])], &guesses), [] as [&Guess; 0]);
    }

    #[test]
    fn a_word_is_not_put_in_twice_where_two_words_meet() {
        let text = "그 고들 배기김치가 좋아요.";
        let guesses = mishear::find(text, &["고들빼기김치", "백이김치"].map(str::to_owned), &|_, _| false);
        let settled = |one: f32, two: f32| {
            let doubts = [
                doubt(text, "고들 배기김치가", &[("고들빼기김치가", two, true)]),
                doubt(text, "배기김치가", &[("백이김치가", one, true)]),
            ];
            put(text, &heard(&doubts, &guesses))
        };
        assert_eq!(settled(5.0, 2.0), "그 고들빼기김치가 좋아요.");
        assert_eq!(settled(2.0, 5.0), "그 고들 백이김치가 좋아요.");
    }
}
