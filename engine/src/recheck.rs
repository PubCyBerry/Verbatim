//! 받아쓴 말이 사전의 단어로도 들리는지 음성 모델에 되물어, 그런 자리만 남긴다.

use verbatim_core::mishear::Guess;

/// 되물은 것 `guesses`에서 그 단어로도 들린 것. 글의 차례대로 있고 겹치지 않는다. `gaps`는 적힌 말보다 점수가 낮은 정도이고, 견주지 못했으면 `None`이다.
pub fn heard<'a>(gaps: &[Option<f32>], guesses: &'a [Guess]) -> Vec<&'a Guess> {
    let close = |(gap, guess): (&Option<f32>, &'a Guess)| gap.filter(|gap| *gap <= guess.room).map(|gap| (gap, guess));
    let mut found: Vec<(f32, &Guess)> = gaps.iter().zip(guesses).filter_map(close).collect();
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

    fn put(text: &str, found: &[&Guess]) -> String {
        let swaps: Vec<_> = found.iter().map(|guess| (guess.range.clone(), guess.text.clone())).collect();
        dictionary::put(text, &[], &swaps).0
    }

    #[test]
    fn only_a_listed_word_that_was_heard_is_put_in() {
        let text = "턱바지가 상추를 가져왔어요.";
        let guesses = mishear::find(text, &["턱받이", "턱바기"].map(str::to_owned), &|_, _| false);
        let room = guesses[0].room;
        let gaps = |near: f32, far: f32| -> Vec<_> {
            guesses.iter().map(|guess| Some(if guess.right == "턱받이" { near } else { far })).collect()
        };
        let settled = |gap: f32| put(text, &heard(&gaps(gap, room), &guesses));
        assert_eq!(settled(room - 1.0), "턱받이가 상추를 가져왔어요.");
        assert_eq!(settled(room + 1.0), "턱바기가 상추를 가져왔어요.");
        assert!(heard(&gaps(room + 0.1, room + 0.1), &guesses).is_empty());
        assert!(heard(&[None, None], &guesses).is_empty());
    }

    #[test]
    fn a_word_is_not_put_in_twice_where_two_words_meet() {
        let text = "그 고들 배기김치가 좋아요.";
        let guesses = mishear::find(text, &["고들빼기김치", "백이김치"].map(str::to_owned), &|_, _| false);
        let settled = |one: f32, two: f32| {
            let gap = |guess: &Guess| match guess.text.as_str() {
                "고들빼기김치가" if text[guess.range.clone()].contains(' ') => Some(two),
                "백이김치가" => Some(one),
                _ => None,
            };
            put(text, &heard(&guesses.iter().map(gap).collect::<Vec<_>>(), &guesses))
        };
        assert_eq!(settled(5.0, 2.0), "그 고들빼기김치가 좋아요.");
        assert_eq!(settled(2.0, 5.0), "그 고들 백이김치가 좋아요.");
    }
}
