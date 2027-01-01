//! 받아쓴 글에서 사전의 단어를 잘못 들었을 만한 자리를 찾는다.
//!
//! 소리가 조금 다른 말까지 찾으므로 여기에서 나온 것이 모두 틀린 자리는 아니다. 음성 모델에 되물어 그 말로도 들리는 것만 남긴다. 소리가 같은
//! 것만 고치는 [`dictionary`](crate::dictionary)와 달리 짧은 한 낱말도 찾는다.
//!
//! 음성 모델의 점수로는 비슷한 다른 말과 가를 수 없다. 사전에 "김민서"만 있어도 "김민수"는 다른 사람일 수 있고, "소금창호"는 "소금창고"와 다른 가게다.
//! 그래서 저절로 바꾸지 않고 사용자에게 [`Offer`]로 보여 준다. 사용자가 두 번 고른 짝만 저절로 바꾼다.

use std::ops::Range;

use crate::{
    dictionary::is_common,
    lessons::Past,
    refine::words::{attaches, fit_josa, split_josa},
    sound::{self, Syllable},
};

/// 글 하나에서 되물을 수. 묻는 만큼 시간이 들고, 더 물어도 고치는 것이 거의 늘지 않는다.
const MOST: usize = 3;

/// 음절마다의 소리가 평균해서 이만큼까지 다르면 되묻는다. 자음이나 모음 하나가 비슷한 소리로 바뀐 것이 2다.
const FAR: f32 = 4.0;
/// 띄어 적힌 두 낱말을 이어서 견줄 때의 [`FAR`]. 앞뒤가 저마다 다른 낱말일 때가 많다.
const FAR_PARTED: f32 = 2.0;

/// 한글로 적힌 말을 로마자로 적은 단어로 바꿀 때의 [`Guess::room`]. 음성 모델은 한국어 글에서 로마자를 드물게 적으므로 소리가 맞아도 점수가 낮다.
/// 적힌 말이 흔한 낱말이면 더 좁게 본다. 소리가 다른 만큼도 뺀다.
const LATIN_ROOM: f32 = 14.0;
const LATIN_ROOM_COMMON: f32 = 12.0;

/// 로마자로 적은 단어와 소리가 이만큼까지 다르면 되묻는다([`sound::apart_from_english`]). 사전에 "Notion"만 있어도 "모션"은 다른 말이다.
const LATIN_FAR: f32 = 0.15;

/// 자음이 이보다 적은 로마자 단어는 우연히 비슷한 말이 많아 자음으로 찾지 않는다. 띄어 적힌 두 낱말에서는 더 많아야 한다.
const LATIN_LEAST: usize = 2;
const LATIN_LEAST_PARTED: usize = 3;

/// 받침 뒤에 이어 읽는 조사. "하율이"와 "하유리"는 소리가 같으므로 단어에 붙여 견준다.
const LINKED: [&str; 5] = ["이", "은", "을", "에", "의"];

/// 사전의 단어일지도 모르는 자리.
#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    /// 글에서 띄어쓰기로 나뉜 말 하나나 이어진 둘의 바이트 범위. 뒤에 붙은 조사와 부호까지다.
    pub range: Range<usize>,
    /// 그 자리에 올 수 있는 글. 조사는 새 단어의 받침에 맞춘다.
    pub text: String,
    /// 음성 모델이 이 글의 로그 확률을 적힌 글보다 이만큼까지 낮게 보아도 이 글로 바꾼다.
    pub room: f32,
    /// `range`의 글에서 단어로 들은 부분과, `text`에서 그 단어.
    pub wrong: String,
    pub right: String,
    /// 저절로 바꾸지 않고 사용자에게 물어볼지 여부.
    pub asks: bool,
}

/// 사용자가 누르면 사전의 단어로 바꿀 말. 글에서의 자리가 아니라 말로 적는다. 글은 그 뒤에 다듬으면서 달라진다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// 글에 적힌 말과 바꿀 말. 조사까지 있고 앞뒤의 부호는 없다.
    pub heard: String,
    pub text: String,
    /// 그 가운데 단어로 들은 부분과 사전의 단어. 사용자에게 보이고, 배우는 것도 이 짝이다.
    pub wrong: String,
    pub right: String,
}

impl Offer {
    /// 같은 말을 같은 단어로 바꾸자는 것인지 여부. 조사는 다를 수 있다.
    pub fn is_same(&self, other: &Self) -> bool {
        (&self.wrong, &self.right) == (&other.wrong, &other.right)
    }

    /// `text`에서 이 말이 적힌 자리와 거기에 넣을 글. 다른 낱말의 일부는 보지 않는다. 조사는 다듬으면서 달라졌을 수 있다.
    pub fn places(&self, text: &str) -> Vec<(Range<usize>, String)> {
        let inside = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let whole = |at: &usize| {
            !inside(text[..*at].chars().next_back()) && !inside(text[at + self.heard.len()..].chars().next())
        };
        let exact = text.match_indices(&*self.heard).map(|(at, _)| at).filter(whole);
        let mut found: Vec<_> = exact.map(|at| (at..at + self.heard.len(), self.text.clone())).collect();
        for (start, _) in text.match_indices(&*self.wrong) {
            let rest = &text[start + self.wrong.len()..];
            let josa = &rest[..rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())];
            let range = start..start + self.wrong.len() + josa.len();
            let attached = josa.is_empty() || attaches(&self.wrong, josa, false);
            let free = found.iter().all(|(other, _)| other.end <= range.start || range.end <= other.start);
            if !inside(text[..start].chars().next_back()) && attached && free {
                let fitted = fit_josa(&self.right, josa).filter(|_| !self.right.is_ascii());
                found.push((range, format!("{}{}", self.right, fitted.as_deref().unwrap_or(josa))));
            }
        }
        found.sort_by_key(|(range, _)| range.start);
        found
    }
}

impl Guess {
    /// `said`는 [`find`]에 준 글이다.
    pub fn offer(&self, said: &str) -> Offer {
        let bare = |text: &str| text.trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
        let (heard, text) = (bare(&said[self.range.clone()]), bare(&self.text));
        Offer { heard, text, wrong: self.wrong.clone(), right: self.right.clone() }
    }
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
    sound: Sound,
}

enum Sound {
    Hangul(Vec<Syllable>),
    /// 로마자로 적은 단어를 한 글자씩 읽은 소리.
    Latin(Vec<Syllable>),
}

/// `text`에서 `words`의 단어를 잘못 들었을 만한 자리를 소리가 가까운 것부터 몇 개만 돌려준다.
///
/// 앱의 낱말 목록이나 `words`에 있는 말이 적힌 자리는 맞는 말로 보고 묻지 않는다. 한글이나 로마자로 된 한 낱말만 찾는다. `past`는 적힌 말과 단어의 짝을
/// 사용자가 앞서 어떻게 했는지다. 되돌린 짝은 묻지 않고, 두 번 고른 짝은 저절로 바꿀 것으로 본다.
pub fn find(text: &str, words: &[String], past: &dyn Fn(&str, &str) -> Past) -> Vec<Guess> {
    let targets: Vec<Target> = words.iter().flat_map(|word| targets(word)).collect();
    let mut found: Vec<(f32, &str, Guess)> = Vec::new();
    let mut ask = |range: Range<usize>, [before, word, after]: [&str; 3], parted: usize| {
        // 사전에 영어로 넣은 말은 한글로 적으면 "엑셀"처럼 흔한 낱말일 수 있다.
        let right = is_right(word, words);
        for Alike { distance, listed, new, wrong, target, chosen } in alike(word, &targets, right, parted, past) {
            let room = match listed.is_ascii() {
                true if right => LATIN_ROOM_COMMON - distance,
                true => LATIN_ROOM - distance,
                false => room(listed.chars().count()),
            };
            let (text, asks) = (format!("{before}{new}{after}"), !chosen);
            let right = target.to_owned();
            found.push((distance, listed, Guess { range: range.clone(), text, room, wrong, right, asks }));
        }
    };
    let mut last: Option<(usize, [&str; 3])> = None;
    for piece in text.split_whitespace() {
        let start = piece.as_ptr() as usize - text.as_ptr() as usize;
        let word = piece.trim_matches(|c: char| !c.is_alphanumeric());
        let at = word.as_ptr() as usize - piece.as_ptr() as usize;
        let parts = [&piece[..at], word, &piece[at + word.len()..]];
        ask(start..start + piece.len(), parts, 0);
        // "일레스틱 서치"처럼 띄어 적힌 말. 사이에 부호가 있으면 잇지 않는다.
        if let Some((from, [before, first, ""])) = last
            && at == 0
        {
            ask(from..start + piece.len(), [before, &format!("{first}{word}"), parts[2]], first.len());
        }
        last = Some((start, parts));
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
    if let Some(sound) = sound::read_letters(word).filter(|_| word.len() > 1) {
        return vec![Target { word, text: word.to_owned(), sound: Sound::Latin(sound) }];
    }
    let target = |text: String| {
        let sound = Sound::Hangul(sound::read(text.chars())?);
        Some(Target { word, text, sound })
    };
    // 한 글자 단어는 어디에나 있다.
    let Some(first) = target(word.to_owned()).filter(|_| word.chars().nth(1).is_some()) else { return Vec::new() };
    // 받침이 있으면 "는"이 "은"이 된다.
    let closed = fit_josa(word, "는").is_some_and(|fitted| fitted == "은");
    let linked = LINKED.iter().filter(|_| closed).filter_map(|josa| target(format!("{word}{josa}")));
    [first].into_iter().chain(linked).collect()
}

/// 낱말의 앞부분을 사전의 단어로 바꾼 것.
struct Alike<'w, 'a> {
    distance: f32,
    /// 사전의 단어.
    listed: &'a str,
    /// 낱말 전체를 바꾼 글.
    new: String,
    /// 낱말에서 단어로 들은 부분과, 그 자리에 넣은 말.
    wrong: String,
    target: &'w str,
    /// 사용자가 이 짝을 두 번 골랐는지 여부.
    chosen: bool,
}

/// `word`의 앞부분을 `targets`의 말로 바꾼 것들. `right`이면 로마자로 적은 단어만 본다. `parted`는 두 낱말을
/// 이은 것이면 첫 낱말의 길이다. 그때는 둘째 낱말까지 걸치고 소리가 더 가까운 것만 본다.
fn alike<'w, 'a>(
    word: &'w str,
    targets: &'w [Target<'a>],
    right: bool,
    parted: usize,
    past: &dyn Fn(&str, &str) -> Past,
) -> Vec<Alike<'w, 'a>> {
    let far = if parted > 0 { FAR_PARTED } else { FAR };
    let cuts = word.char_indices().skip(2).map(|(at, _)| at).filter(|at| *at > parted).chain([word.len()]);
    let cuts: Vec<_> = cuts.map(|end| word.split_at(end)).collect();
    // 조사까지 삼킨 모양으로도 되돌린 짝을 다시 묻지 않는다.
    // 띄어 적힌 두 낱말은 적힌 모양으로 견준다. 되돌릴 때도 그 모양으로 적는다.
    let written = |form: &str| match form.split_at(parted) {
        ("", form) => form.to_owned(),
        (first, rest) => format!("{first} {rest}"),
    };
    let was = |target: &Target, past_is: Past| {
        let same = |form: &str, word: &str| past(form, word) == past_is;
        cuts.iter().map(|(form, _)| written(form)).any(|form| same(&form, &target.text) || same(&form, target.word))
    };
    let taken_back = |target: &&Target| was(target, Past::Left);
    let targets: Vec<&Target> = targets.iter().filter(|target| !taken_back(target)).collect();
    let mut found = Vec::new();
    for &(form, rest) in &cuts {
        if !rest.is_empty() && !attaches(form, rest, false) {
            continue;
        }
        let Some(heard) = sound::read(form.chars()).filter(|heard| heard.len() > 1) else { continue };
        for target in &targets {
            let Target { word: listed, text, sound } = target;
            let alike = |distance: f32, new: String| {
                let chosen = was(target, Past::Chosen);
                Alike { distance, listed, new, wrong: written(form), target: text, chosen }
            };
            let sound = match sound {
                Sound::Hangul(sound) if !right => sound,
                Sound::Hangul(_) => continue,
                Sound::Latin(named) => {
                    let distance = latin_distance(form, &heard, listed, named, parted > 0);
                    if distance <= FAR {
                        // 읽는 소리가 같으므로 조사도 그대로 맞는다.
                        found.push(alike(distance, format!("{text}{rest}")));
                    }
                    continue;
                }
            };
            if sound.len().abs_diff(heard.len()) > 1 {
                continue;
            }
            let distance = sound::distance(&heard, sound) as f32 / sound.len() as f32;
            let rest = fit_josa(text, rest).unwrap_or_else(|| rest.to_owned());
            let ends = rest.is_empty() || attaches(text, &rest, false);
            if distance <= far && ends {
                found.push(alike(distance, format!("{text}{rest}")));
            }
        }
    }
    found
}

/// 한글로 적힌 `form`과 로마자로 적은 `word`의 소리가 다른 정도. 한글끼리의 거리와 함께 견줄 수 있게 [`LATIN_FAR`]를 [`FAR`]로 맞춘다.
fn latin_distance(form: &str, heard: &[Syllable], word: &str, named: &[Syllable], parted: bool) -> f32 {
    /// "에이피케이"가 "API"가 되지 않게, 한 글자씩 읽은 소리는 더 가까워야 한다.
    const NAMED: f32 = 5.5;
    let named = sound::distance(heard, named) as f32 / named.len() as f32 * NAMED;
    if sound::count_consonants(word) < if parted { LATIN_LEAST_PARTED } else { LATIN_LEAST } {
        return named;
    }
    named.min(sound::apart_from_english(form, word) * FAR / LATIN_FAR)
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
        find(text, &words, &|_, _| Past::New)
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
    fn everything_is_offered_until_it_was_chosen_twice() {
        let words = ["김민서", "Hexagon", "턱받이"].map(str::to_owned);
        let text = "\"김민수가,\" 헥사곤 턱바지를 샀어요.";
        let found = find(text, &words, &|_, _| Past::New);
        let pair = |guess: &Guess| (guess.wrong.clone(), guess.right.clone());
        let asked: Vec<_> = found.iter().filter(|guess| guess.asks).map(pair).collect();
        for (wrong, right) in [("김민수", "김민서"), ("헥사곤", "Hexagon"), ("턱바지", "턱받이")] {
            assert!(asked.contains(&(wrong.to_owned(), right.to_owned())), "{asked:?}");
        }
        let name = found.iter().find(|guess| guess.right == "김민서").unwrap().offer(text);
        assert_eq!((name.heard.as_str(), name.text.as_str()), ("김민수가", "김민서가"));
        // 두 번 고른 짝은 물어보지 않는다.
        let chosen = |wrong: &str, right: &str| {
            if (wrong, right) == ("김민수", "김민서") { Past::Chosen } else { Past::New }
        };
        let found = find(text, &words, &chosen);
        assert!(!found.iter().find(|guess| guess.right == "김민서").unwrap().asks);
        assert!(found.iter().find(|guess| guess.right == "Hexagon").unwrap().asks);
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
        let asked = |past: &dyn Fn(&str, &str) -> Past| {
            find("턱바지를 봤어요.", &words, past).into_iter().map(|guess| guess.text).collect::<Vec<_>>()
        };
        assert_eq!(asked(&|_, _| Past::New), ["턱받이를", "턱바기를"]);
        // 띄어 적힌 말은 적힌 모양으로 기억한다.
        let parted = |wrong: &str, _: &str| if wrong == "일레스틱 서치" { Past::Left } else { Past::New };
        assert!(find("일레스틱 서치가 좋아요.", &["Elasticsearch".to_owned()], &parted).is_empty());
        assert_eq!(
            asked(&|wrong, right| if (wrong, right) == ("턱바지", "턱받이") { Past::Left } else { Past::New }),
            ["턱바기를"]
        );
    }

    #[test]
    fn a_word_in_latin_letters_is_found_by_how_it_is_read() {
        assert_eq!(guesses("헥사곤이 빨라요.", &["Hexagon", "Notion"]), ["헥사곤이>Hexagon이"]);
        assert_eq!(guesses("쿠버네트스는 어때요?", &["Kubernetes"]), ["쿠버네트스는>Kubernetes는"]);
        assert_eq!(guesses("쿠엔엔을 써요.", &["QNN"]), ["쿠엔엔을>QNN을"]);
        assert!(guesses("냉장고가 비었어요.", &["Hexagon", "Notion", "API"]).is_empty());
        assert!(guesses("제피어를 써요.", &["API"]).is_empty());
        // 흔한 낱말이면 점수를 더 좁게 본다.
        let room = |text: &str, word: &str| find(text, &[word.to_owned()], &|_, _| Past::New)[0].room;
        assert!(is_common("엑셀") && !is_common("헥사곤"));
        assert!(room("엑셀로 보내요.", "Excel") < room("헥사곤이 빨라요.", "Hexagon"));
        assert!(room("쿠버네트스로 가요.", "Kubernetes") < room("쿠버네티스로 가요.", "Kubernetes"));
        // 비슷한 다른 영어 이름
        assert!(guesses("깃허브랑 모션을 써요. 에이피케이도 써요.", &["GitLab", "Notion", "API"]).is_empty());
    }

    #[test]
    fn a_word_written_apart_is_found() {
        assert_eq!(guesses("일레스틱 서치가 좋아요.", &["Elasticsearch"]), ["일레스틱 서치가>Elasticsearch가"]);
        let asked = guesses("\"고들 배기김치를\" 샀어요.", &["고들빼기김치"]);
        assert_eq!(asked[0], "\"고들 배기김치를\">\"고들빼기김치를\"");
        assert!(guesses("일레스틱, 서치가 좋아요.", &["Elasticsearch"]).is_empty());
        // 자음이 적은 이름은 두 낱말의 어디에나 있다.
        assert!(guesses("글씨가 안 보여요.", &["NPU"]).is_empty());
        assert!(guesses("턱바지 샀어요.", &["턱받이"]).iter().all(|guess| guess == "턱바지>턱받이"));
    }

    #[test]
    fn an_offer_finds_its_word_after_the_text_was_tidied() {
        let offer = |text: &str, word: &str| {
            let guess = find(text, &[word.to_owned()], &|_, _| Past::New).remove(0);
            guess.offer(text)
        };
        let put = |offer: &Offer, text: &str| crate::dictionary::put(text, &[], &offer.places(text)).0;
        let name = offer("김민수가 왔어요.", "김민서");
        assert_eq!(
            (name.wrong.as_str(), put(&name, "음, 김민수가 왔어요.")),
            ("김민수", "음, 김민서가 왔어요.".to_owned())
        );
        // 조사가 달라졌거나 여러 번 나와도 찾고, 다른 낱말의 일부는 두고 간다.
        assert_eq!(
            put(&name, "김민수는 \"김민수\"예요. 이김민수가 김민수정"),
            "김민서는 \"김민서\"예요. 이김민수가 김민수정"
        );
        assert!(name.places("아무도 안 왔어요.").is_empty());
        let parted = offer("일레스틱 서치가 좋아요.", "Elasticsearch");
        assert_eq!(parted.wrong, "일레스틱 서치");
        assert_eq!(put(&parted, "저는 일레스틱 서치가 좋아요."), "저는 Elasticsearch가 좋아요.");
    }

    #[test]
    fn a_long_word_needs_less_evidence() {
        let room = |text: &str, word: &str| find(text, &[word.to_owned()], &|_, _| Past::New)[0].room;
        assert!(room("크로아상을 샀어요.", "크루아상") > room("턱바지를 샀어요.", "턱받이"));
    }

    #[test]
    fn only_a_single_word_is_looked_for() {
        assert!(guesses("헥사곤이 이팽 축제에 갔어요.", &["S25", "이펭 축제", "솔", ""]).is_empty());
    }
}
