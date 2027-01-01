//! 받아쓴 글에서 사전의 단어를 잘못 들었을 만한 자리를 찾는다.
//!
//! 소리가 조금 다른 말까지 찾으므로 여기에서 나온 것이 모두 틀린 자리는 아니다. 음성 모델에 되물어 그 말로도 들리는 것만 바꾼다. 소리가 같은
//! 것만 저절로 고치는 [`dictionary`](crate::dictionary)와 달리 짧은 한 낱말도 찾는다.
//!
//! 사람의 이름은 찾지 않는다. 사전에 "김민서"만 있어도 "김민수"는 다른 사람일 수 있고, 둘을 음성 모델의 점수로는 가를 수 없다.

use std::ops::Range;

use crate::{
    dictionary::{is_common, is_full_name},
    refine::words::{attaches, fit_josa, split_josa},
    sound::{self, Syllable},
};

/// 글 하나에서 되물을 수. 묻는 만큼 시간이 들고, 더 물어도 고치는 것이 거의 늘지 않는다.
const MOST: usize = 3;

/// 음절마다의 소리가 평균해서 이만큼까지 다르면 되묻는다. 자음이나 모음 하나가 비슷한 소리로 바뀐 것이 2다.
const FAR: f32 = 4.0;

/// 이보다 짧은 단어는 사람을 부르는 이름이거나 다른 낱말과 우연히 비슷할 때가 많아 찾지 않는다.
const LEAST: usize = 3;

/// 받침 뒤에 이어 읽는 조사. "하율이"와 "하유리"는 소리가 같으므로 단어에 붙여 견준다.
const LINKED: [&str; 5] = ["이", "은", "을", "에", "의"];

/// 사전의 단어일지도 모르는 자리.
#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    /// 글에서 띄어쓰기로 나뉜 말 하나의 바이트 범위. 뒤에 붙은 조사와 부호까지다.
    pub range: Range<usize>,
    /// 그 자리에 올 수 있는 글. 조사는 새 단어의 받침에 맞춘다.
    pub text: String,
    /// 음성 모델이 이 글의 로그 확률을 적힌 글보다 이만큼까지 낮게 보아도 이 글로 바꾼다.
    pub room: f32,
}

/// 음절이 `length`개인 단어의 [`Guess::room`]. 긴 단어는 우연히 비슷하게 들리는 일이 드물다.
fn room(length: usize) -> f32 {
    length as f32 * 2.0 - 1.0
}

/// 견줄 말과 그 소리.
struct Target<'a> {
    word: &'a str,
    /// 단어나, 단어에 [`LINKED`]를 붙인 것.
    text: String,
    sound: Vec<Syllable>,
}

/// `text`에서 `words`의 단어를 잘못 들었을 만한 자리를 소리가 가까운 것부터 몇 개만 돌려준다.
///
/// 앱의 낱말 목록이나 `words`에 있는 말이 적힌 자리는 맞는 말로 보고 묻지 않는다. 한글로 된 한 낱말만 찾는다. `rejected`는 적힌 말과 단어의 짝을
/// 사용자가 되돌린 적이 있는지 여부다. 그런 짝도 묻지 않는다.
pub fn find(text: &str, words: &[String], rejected: &dyn Fn(&str, &str) -> bool) -> Vec<Guess> {
    let targets: Vec<Target> = words.iter().flat_map(|word| targets(word)).collect();
    let mut found: Vec<(f32, &str, Guess)> = Vec::new();
    for piece in text.split_whitespace() {
        let start = piece.as_ptr() as usize - text.as_ptr() as usize;
        let word = piece.trim_matches(|c: char| !c.is_alphanumeric());
        if targets.is_empty() || is_right(word, words) {
            continue;
        }
        let at = word.as_ptr() as usize - piece.as_ptr() as usize;
        let (before, after) = (&piece[..at], &piece[at + word.len()..]);
        for (distance, listed, new) in alike(word, &targets, rejected) {
            let (range, text) = (start..start + piece.len(), format!("{before}{new}{after}"));
            let guess = Guess { range, text, room: room(listed.chars().count()) };
            found.push((distance, listed, guess));
        }
    }
    // 거리가 같으면 글의 앞에 있는 것부터다.
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut asked: Vec<(&str, Guess)> = Vec::new();
    for (_, listed, guess) in found {
        // 한 자리에서 한 단어는 가장 가까운 모양으로만 묻는다.
        let again = asked.iter().any(|(word, other)| *word == listed && other.range == guess.range);
        if asked.len() < MOST && !again {
            asked.push((listed, guess));
        }
    }
    asked.into_iter().map(|(_, guess)| guess).collect()
}

fn targets(word: &str) -> Vec<Target<'_>> {
    if word.chars().count() < LEAST || is_full_name(word) {
        return Vec::new();
    }
    let target = |text: String| sound::read(text.chars()).map(|sound| Target { word, text, sound });
    let Some(first) = target(word.to_owned()).filter(|target| target.sound.len() > 1) else { return Vec::new() };
    // 받침이 있으면 "는"이 "은"이 된다.
    let closed = fit_josa(word, "는").is_some_and(|fitted| fitted == "은");
    let linked = LINKED.iter().filter(|_| closed).filter_map(|josa| target(format!("{word}{josa}")));
    [first].into_iter().chain(linked).collect()
}

/// `word`의 앞부분을 `targets`의 말로 바꾼 글과, 소리의 거리와 사전의 단어.
fn alike<'a>(word: &str, targets: &[Target<'a>], rejected: &dyn Fn(&str, &str) -> bool) -> Vec<(f32, &'a str, String)> {
    let cuts = word.char_indices().skip(2).map(|(at, _)| at).chain([word.len()]);
    let cuts: Vec<_> = cuts.map(|end| word.split_at(end)).collect();
    // 조사까지 삼킨 모양으로도 되돌린 짝을 다시 묻지 않는다.
    let taken_back =
        |target: &&Target| cuts.iter().any(|(form, _)| rejected(form, &target.text) || rejected(form, target.word));
    let targets: Vec<&Target> = targets.iter().filter(|target| !taken_back(target)).collect();
    let mut found = Vec::new();
    for &(form, rest) in &cuts {
        if !rest.is_empty() && !attaches(form, rest, false) {
            continue;
        }
        let Some(heard) = sound::read(form.chars()).filter(|heard| heard.len() > 1) else { continue };
        for Target { word: listed, text, sound } in &targets {
            if sound.len().abs_diff(heard.len()) > 1 {
                continue;
            }
            let distance = sound::distance(&heard, sound) as f32 / sound.len() as f32;
            let rest = fit_josa(text, rest).unwrap_or_else(|| rest.to_owned());
            let ends = rest.is_empty() || attaches(text, &rest, false);
            if distance <= FAR && ends {
                found.push((distance, *listed, format!("{text}{rest}")));
            }
        }
    }
    found
}

/// `word`가 이미 아는 말이거나 거기에 조사가 붙은 것인지 여부.
fn is_right(word: &str, words: &[String]) -> bool {
    let known = |form: &str| is_common(form) || words.iter().any(|word| word == form);
    // 목록에는 한 글자 낱말이 없다. "짐이"
    let (stem, josa) = split_josa(word);
    let single = !josa.is_empty() && stem.chars().nth(1).is_none();
    let mut ends = word.char_indices().map(|(at, _)| at).skip(2).chain([word.len()]);
    single || ends.any(|end| known(&word[..end]) && (end == word.len() || attaches(&word[..end], &word[end..], false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guesses(text: &str, words: &[&str]) -> Vec<String> {
        let words: Vec<_> = words.iter().map(|word| (*word).to_owned()).collect();
        find(text, &words, &|_, _| false)
            .into_iter()
            .map(|guess| format!("{}>{}", &text[guess.range], guess.text))
            .collect()
    }

    #[test]
    fn a_word_that_sounds_like_a_listed_one_is_asked_about() {
        assert_eq!(guesses("어제 턱바지가 왔어요.", &["턱받이"]), ["턱바지가>턱받이가"]);
        assert_eq!(guesses("\"크로아상은,\" 맛있어요.", &["크루아상"]), ["\"크로아상은,\">\"크루아상은,\""]);
        assert!(guesses("어제 비가 왔어요.", &["크루아상"]).is_empty());
        assert!(guesses("", &["턱받이"]).is_empty() && guesses("턱바지가 왔어요.", &[]).is_empty());
    }

    #[test]
    fn the_particle_follows_the_new_word() {
        assert_eq!(guesses("쌍화타를 마셨어요.", &["쌍화탕"]), ["쌍화타를>쌍화탕을"]);
        // 받침을 이어 읽어 조사와 섞인 것
        assert_eq!(guesses("붕어찌미 맛있어요.", &["붕어찜"]), ["붕어찌미>붕어찜이"]);
        // 조사가 아닌 말이 이어지면 다른 낱말이다.
        assert!(guesses("턱바지스럽게 왔어요.", &["턱받이"]).is_empty());
    }

    #[test]
    fn the_name_of_a_person_is_not_asked_about() {
        assert!(guesses("김민수가 왔어요.", &["김민서"]).is_empty());
        assert!(guesses("로하랑 민수가 왔어요.", &["로아", "민서"]).is_empty());
    }

    #[test]
    fn a_word_that_is_already_right_is_left() {
        assert!(is_common("자동차"));
        assert!(guesses("자동차를 샀어요.", &["자동채"]).is_empty());
        assert!(guesses("턱바지를 샀어요.", &["턱받이", "턱바지"]).is_empty());
        assert!(guesses("짐이 무거워요.", &["짐이네"]).is_empty());
    }

    #[test]
    fn only_the_nearest_few_are_asked_about() {
        let words = ["턱받이", "턱바기", "턱바디", "턱바치", "턱마지"];
        assert_eq!(guesses("턱바지가 왔어요.", &words).len(), MOST);
    }

    #[test]
    fn a_pair_the_user_took_back_is_not_asked_again() {
        let words = ["턱받이", "턱바기"].map(str::to_owned);
        let asked = |rejected: &dyn Fn(&str, &str) -> bool| {
            find("턱바지를 봤어요.", &words, rejected).into_iter().map(|guess| guess.text).collect::<Vec<_>>()
        };
        assert_eq!(asked(&|_, _| false), ["턱받이를", "턱바기를"]);
        assert_eq!(asked(&|wrong, right| (wrong, right) == ("턱바지", "턱받이")), ["턱바기를"]);
    }

    #[test]
    fn a_long_word_needs_less_evidence() {
        let room = |text: &str, word: &str| find(text, &[word.to_owned()], &|_, _| false)[0].room;
        assert!(room("크로아상을 샀어요.", "크루아상") > room("턱바지를 샀어요.", "턱받이"));
    }

    #[test]
    fn only_a_single_hangul_word_is_looked_for() {
        assert!(guesses("헥사곤이 이팽 축제에 갔어요.", &["Hexagon", "이펭 축제", "솔"]).is_empty());
    }
}
