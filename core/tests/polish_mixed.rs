//! 말한 글과 모델의 답을 아무렇게나 섞어도 답의 확인이 멈추지 않고, 문장으로 받은 답의 낱말은 모두 말한 글에서 차례대로 온 것인지 본다.
//!
//! 앱의 release 빌드는 확인하다 panic이 나면 답을 버린다(`verbatim_core::guard`). 그러면 이 시험이 결함을 볼 수 없으므로, 더 많이 섞을 때는
//! 잡지 않게 하고 빠르게 돌린다.
//!
//! ```text
//! ROUNDS=200000 CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true cargo test --release -p verbatim-core --test polish_mixed
//! ```

use std::{env, panic, str::FromStr};

use verbatim_core::{
    keyboard::tidying::Answer,
    polish::{self, Tongue},
    rewrite::Writer,
};

/// 소문자로 바꾸면 길이가 달라지거나, 한 글자가 여러 바이트이거나, 목록과 문장의 모양을 바꾸는 것.
#[rustfmt::skip]
const ODD: [&str; 30] = [
    "İ", "ß", "ﬁ", "½", "㎏", "Ａ", "e\u{301}", "ᄀ", "ㄱ", "😀", "日本", "\u{200b}", "\u{a0}", "…", "“", "'", ",", ".", "?", "!", ":", "- ", "\n- ", "\n-", "1. ", "\n", "\n\n", "(", "%", "ŉ",
];

/// 기호와 글자가 한 낱말에 섞여, 글자만 남기면 길이가 달라지거나 한 낱말이 두 토막으로 읽히는 것.
#[rustfmt::skip]
const MARKED: [&str; 16] = [
    "20%로", "5%로", "℃는", "3.5도로", "$5를", "(20%)로", "'네'", "1/2로", "C++로", "node.js를", "2~3개를", "두세 개", "010-1234-5678로", "①은", "5㎏을", "10,000원을",
];

struct Dice(u64);

impl Dice {
    fn pick(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count as u64) as usize
    }

    /// 낱말 몇 개를 빼거나, `words`나 [`MARKED`]의 것을 끼우거나, 되풀이하거나, 자리를 바꾼다.
    fn shuffle(&mut self, text: &str, words: &[&str]) -> String {
        let mut list: Vec<&str> = text.split(' ').collect();
        for _ in 0..=self.pick(3) {
            let (at, other) = (self.pick(list.len()), self.pick(list.len()));
            match self.pick(5) {
                0 if list.len() > 1 => drop(list.remove(at)),
                1 => list.insert(at, words[self.pick(words.len())]),
                4 => list.insert(at, MARKED[self.pick(MARKED.len())]),
                2 => list.insert(at, list[at]),
                _ => list.swap(at, other),
            }
        }
        list.join(" ")
    }

    /// 글자 몇 개를 빼거나, [`ODD`]의 것을 끼우거나, 되풀이하거나, 대문자로 바꾼다.
    fn spoil(&mut self, text: &str) -> String {
        let mut letters: Vec<String> = text.chars().map(String::from).collect();
        // 낱말이 모두 빠지면 빈 글이 온다.
        if letters.is_empty() {
            return String::new();
        }
        for _ in 0..self.pick(4) {
            let at = self.pick(letters.len());
            match self.pick(5) {
                0 if letters.len() > 1 => drop(letters.remove(at)),
                1 | 2 => letters.insert(at, ODD[self.pick(ODD.len())].to_owned()),
                3 => letters.insert(at, letters[at].clone()),
                _ => letters[at] = letters[at].to_uppercase(),
            }
        }
        letters.concat()
    }
}

fn number<T: FromStr>(name: &str, default: T) -> T {
    env::var(name).ok().and_then(|text| text.parse().ok()).unwrap_or(default)
}

/// 부호를 뗀 낱말.
fn spoken(text: &str) -> Vec<String> {
    let words = text.split_whitespace().map(|word| word.chars().filter(|c| c.is_alphanumeric()).collect::<String>());
    words.filter(|word| !word.is_empty()).map(|word| word.to_lowercase()).collect()
}

#[test]
fn no_mixed_answer_stops_the_check() {
    if !cfg!(debug_assertions) {
        panic!("the check hides its panics in this build: set debug assertions as told above");
    }
    // 길면 한 번에 오래 걸리므로 짧은 것만 섞는다.
    const LONGEST: usize = 160;
    let shown = Tongue::ALL.map(|tongue| polish::opening(Writer::Gemma4, tongue));
    let pairs: Vec<(String, String)> = shown
        .iter()
        .flat_map(|messages| messages[1..].as_chunks::<2>().0)
        .map(|pair| (pair[0].text.trim_start_matches("Message:\n").to_owned(), pair[1].text.clone()))
        .collect();
    assert!(pairs.len() > 20);
    let words: Vec<&str> =
        pairs.iter().flat_map(|(said, answer)| [said, answer]).flat_map(|text| text.split(' ')).collect();
    let mut dice = Dice(number("SEED", 1));
    for _ in 0..number("ROUNDS", 1000) {
        let ((said, answer), (other, others)) = (&pairs[dice.pick(pairs.len())], &pairs[dice.pick(pairs.len())]);
        let (mut said, mut answer) = match dice.pick(6) {
            0 => (said.clone(), others.clone()),
            1 => (format!("{said} {other}"), format!("{answer} {others}")),
            2 => (dice.shuffle(said, &words), answer.clone()),
            3 => (said.clone(), dice.shuffle(answer, &words)),
            4 => {
                let said = dice.shuffle(said, &words);
                let answer = dice.shuffle(&said, &words);
                (said, answer)
            }
            _ => (said.clone(), answer.clone()),
        };
        for text in [&mut said, &mut answer] {
            if dice.pick(2) == 0 {
                *text = dice.spoil(text);
            }
        }
        if said.chars().count() > LONGEST {
            continue;
        }
        let lines = dice.pick(2) == 0;
        let checked = panic::catch_unwind(|| Answer::check(&said, &answer, lines));
        let Ok(checked) = checked else { panic!("{said:?} -> {answer:?} {lines}") };
        if let Answer::Tidied(text) | Answer::Unsure(text) = &checked
            && !text.contains('\n')
        {
            let mut words = spoken(&said).into_iter();
            assert!(spoken(text).iter().all(|word| words.any(|said| said == *word)), "{said:?} -> {text:?}");
        }
    }
}
