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

/// 되물은 결과 `doubts`에서 저절로 바꿀 자리와 말, 그리고 사용자에게 물어볼 자리. 글의 차례대로 있다. `guesses`는 되물은 것이다.
pub fn settle<'a>(doubts: &[Doubt], guesses: &'a [Guess]) -> (Vec<Swap>, Vec<&'a Guess>) {
    let (sure, asked): (Vec<_>, Vec<_>) = guesses.iter().partition(|guess| !guess.asks);
    let sure = heard(doubts, &sure);
    let mut asked = heard(doubts, &asked);
    asked.retain(|asked| {
        sure.iter().all(|sure| sure.range.end <= asked.range.start || asked.range.end <= sure.range.start)
    });
    (sure.into_iter().map(|guess| (guess.range.clone(), guess.text.clone())).collect(), asked)
}

/// `guesses`에서 그 단어로도 들린 것. 글의 차례대로 있고 겹치지 않는다.
fn heard<'a>(doubts: &[Doubt], guesses: &[&'a Guess]) -> Vec<&'a Guess> {
    let best = |doubt: &Doubt| {
        let heard = doubt.others.iter().filter_map(|other| {
            let asked = |guess: &&&Guess| guess.range == doubt.range && guess.text == other.text;
            let guess = *guesses.iter().find(asked).filter(|_| other.known)?;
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
    use verbatim_core::{dictionary, lessons::Past, mishear};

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
        let guesses = mishear::find(text, &["턱받이", "턱바기"].map(str::to_owned), &|_, _| Past::Chosen);
        let room = guesses[0].room;
        let settled = |gap: f32| {
            let others = [("탁바지가", 0.1, false), ("턱바기가", room, true), ("턱받이가", gap, true)];
            let doubts = [doubt(text, "턱바지가", &others), doubt(text, "가져왔어요.", &[("가져갔어요.", 0.5, false)])];
            dictionary::put(text, &[], &settle(&doubts, &guesses).0).0
        };
        assert_eq!(settled(room - 1.0), "턱받이가 상추를 가져왔어요.");
        assert_eq!(settled(room + 1.0), "턱바기가 상추를 가져왔어요.");
        assert_eq!(settle(&[doubt(text, "턱바지가", &[("턱받이가", room + 0.1, true)])], &guesses).0, []);
    }

    #[test]
    fn a_word_is_not_put_in_twice_where_two_words_meet() {
        let text = "그 고들 배기김치가 좋아요.";
        let guesses =
            mishear::find(text, &["고들빼기김치", "백이김치"].map(str::to_owned), &|_, _| Past::Chosen);
        let settled = |one: f32, two: f32| {
            let doubts = [
                doubt(text, "고들 배기김치가", &[("고들빼기김치가", two, true)]),
                doubt(text, "배기김치가", &[("백이김치가", one, true)]),
            ];
            dictionary::put(text, &[], &settle(&doubts, &guesses).0).0
        };
        assert_eq!(settled(5.0, 2.0), "그 고들빼기김치가 좋아요.");
        assert_eq!(settled(2.0, 5.0), "그 고들 백이김치가 좋아요.");
    }

    #[test]
    fn a_word_the_model_cannot_be_sure_of_is_only_asked_about() {
        let text = "턱바지는 김민수가 가져왔어요.";
        let past = |_: &str, right: &str| if right == "턱받이" { Past::Chosen } else { Past::New };
        let guesses = mishear::find(text, &["턱받이", "김민서"].map(str::to_owned), &past);
        let doubts = |name: f32| {
            [doubt(text, "턱바지는", &[("턱받이는", 1.0, true)]), doubt(text, "김민수가", &[("김민서가", name, true)])]
        };
        let offers = |(swaps, asked): (Vec<Swap>, Vec<&Guess>)| {
            let asked: Vec<_> = asked.into_iter().map(|guess| guess.offer(text)).collect();
            (dictionary::put(text, &[], &swaps).0, asked.into_iter().map(|offer| offer.text).collect::<Vec<_>>())
        };
        let put = "턱받이는 김민수가 가져왔어요.".to_owned();
        assert_eq!(offers(settle(&doubts(1.0), &guesses)), (put.clone(), vec!["김민서가".to_owned()]));
        // 들리지 않은 것은 묻지도 않는다.
        assert_eq!(offers(settle(&doubts(90.0), &guesses)), (put, Vec::new()));
    }

    #[test]
    fn doubts_follow_the_text_that_was_changed() {
        let heard = "크로상이 로하랑 상추를 가져왔어요.";
        let (swaps, _) = settle(
            &[doubt(heard, "크로상이", &[("크루아상이", 0.0, true)])],
            &mishear::find(heard, &["크루아상".to_owned()], &|_, _| Past::Chosen),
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
