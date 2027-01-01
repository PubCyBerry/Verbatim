//! 한글로 적힌 영어를 영어로 바꾼다.
//!
//! 한국어로 말하면서 섞은 영어를 음성 모델이 "유저 엑스피어런스가"처럼 한글로 적기도 한다. 같은 음성을 영어로 한 번 더 받아쓴 글에서, 소리가
//! 비슷한 영어를 찾아 그 낱말만 바꾼다. 글 전체를 바꾸면 한국어 낱말이 틀려진다.

use std::{ops::Range, sync::LazyLock};

use crate::{keys::lexicon, sound};

/// 두 낱말의 소리가 이만큼 비슷해야 같은 말로 본다([`sound::like_english`]).
const ALIKE: f32 = 0.7;
/// 조사를 떼고도 비슷하면 그쪽을 고르게 더하는 값.
const PARTICLE: f32 = 0.2;
/// 함께 견주는 낱말의 수. "case by case"는 셋이다.
const TOGETHER: usize = 4;
/// 한글로 이만큼 짧은 말은 소리가 우연히 비슷하기 쉬워, 모델이 헷갈렸을 때만 바꾼다.
const SHORT: usize = 2;
/// 영어가 이보다 짧으면(글자 수) 바꾸지 않는다.
const LEAST: usize = 3;

/// 낱말의 끝에서 떼어 보는 조사와 어미. 긴 것부터 있다.
const PARTICLES: [&str; 96] = [
    "이었습니다",
    "이라고는",
    "이라고도",
    "이라고만",
    "였습니다",
    "에서는",
    "에서도",
    "으로는",
    "이랑은",
    "하면서",
    "하였다",
    "이라고",
    "라고는",
    "라고도",
    "라고만",
    "이라는",
    "이라면",
    "이라서",
    "이라도",
    "입니다",
    "이에요",
    "이었어",
    "이지만",
    "이니까",
    "에서만",
    "으로만",
    "까지만",
    "까지는",
    "까지도",
    "부터는",
    "보다는",
    "까지",
    "들은",
    "들을",
    "들이",
    "랑은",
    "로는",
    "마다",
    "보다",
    "부터",
    "에게",
    "에는",
    "에도",
    "에서",
    "으로",
    "이나",
    "이라",
    "이랑",
    "이야",
    "처럼",
    "하게",
    "하고",
    "하는",
    "하면",
    "하여",
    "해서",
    "해줘",
    "했어",
    "라고",
    "라는",
    "라면",
    "라서",
    "라도",
    "예요",
    "였어",
    "이며",
    "이고",
    "인데",
    "한테",
    "밖에",
    "만큼",
    "대로",
    "조차",
    "로만",
    "에만",
    "가",
    "과",
    "나",
    "는",
    "도",
    "들",
    "라",
    "랑",
    "로",
    "를",
    "만",
    "야",
    "에",
    "와",
    "은",
    "을",
    "의",
    "이",
    "인",
    "한",
    "해",
];

/// 한 글자여도 낱말의 끝일 수 없는 조사. "디자인"의 "인"이나 "디플로이"의 "이"와 달리, 붙어 있으면 늘 조사로 본다.
const ALWAYS: [&str; 6] = ["는", "를", "에", "은", "을", "의"];

/// 이런 낱말로 시작하는 영어로는 바꾸지 않는다. 한국어에 섞는 영어는 이름씨와 움직씨이고, 한국어만 말한 음성을 영어로 받아쓰면 "on our goals"처럼
/// 이런 낱말이 많이 나온다.
const FUNCTION_WORDS: [&str; 83] = [
    "a", "am", "an", "and", "are", "as", "at", "be", "been", "but", "by", "can", "could", "did", "do", "does", "don't",
    "for", "from", "had", "has", "have", "he", "he's", "her", "here", "him", "his", "how", "i", "i'm", "if", "in",
    "is", "it", "it's", "its", "may", "me", "might", "must", "my", "no", "not", "of", "on", "or", "our", "shall",
    "she", "she's", "should", "so", "than", "that", "that's", "the", "their", "them", "then", "there", "these", "they",
    "they're", "this", "those", "to", "us", "was", "we", "we're", "were", "what", "when", "where", "who", "why",
    "will", "with", "would", "you", "you're", "your",
];

/// 한글로 적는 것이 자연스러운 외래어. 영어로 바꾸지 않는다. 한 줄에 하나씩, 정렬되어 있다. 자판의 낱말 목록에 이미 있는 것은 없다.
const LOANWORDS: &str = include_str!("loanwords.txt");

/// 떼어 보는 "하다"와 "되다"의 가장 긴 길이. "하겠습니다"는 다섯 자다.
const VERB: usize = 5;

/// 바꿀 낱말. `words`는 빈칸으로 나눈 낱말의 자리이고 `text`도 빈칸으로 나눈 낱말들이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    pub words: Range<usize>,
    pub text: String,
}

/// 한글로 적힌 영어로 의심할 낱말이 있는지 여부. 없으면 영어로 다시 받아쓸 까닭이 없다.
pub fn is_suspected(text: &str) -> bool {
    text.split_whitespace().any(is_unknown)
}

/// `korean`에서 바꿀 낱말. `english`는 같은 음성을 영어로 받아쓴 글이다.
///
/// `kept`에 있는 말이 들어 있는 낱말은 바꾸지 않는다. 사용자가 사전에 넣은 말이다. 여러 낱말이면 낱말마다 본다.
///
/// `confident`는 `korean`의 낱말마다 모델이 헷갈리지 않았는지 여부다. 낱말의 수와 맞지 않으면 모두 헷갈린 것으로 본다.
pub fn swaps(korean: &str, english: &str, confident: &[bool], kept: &[String]) -> Vec<Swap> {
    let (ours, theirs): (Vec<&str>, Vec<&str>) =
        (korean.split_whitespace().collect(), english.split_whitespace().collect());
    let known = confident.len() == ours.len();
    let sure = |words: Range<usize>| known && confident[words].iter().all(|&sure| sure);
    let kept: Vec<&str> =
        kept.iter().flat_map(|kept| kept.split_whitespace()).filter(|part| part.chars().count() >= 2).collect();
    let open = |at: usize| is_unknown(ours[at]) && !kept.iter().any(|kept| ours[at].contains(kept));
    let mut found = Vec::new();
    for (mine, other) in differing(&ours, &theirs) {
        let (mut at, mut from) = (mine.start, other.start);
        while at < mine.end {
            let Some(best) = best(&ours, at..mine.end, &theirs, from..other.end, &open, &sure) else {
                at += 1;
                continue;
            };
            from = best.english.end;
            found.push(Swap { words: at..at + best.count, text: best.text(ours[at + best.count - 1]) });
            at += best.count;
        }
    }
    found
}

/// 한글 낱말들과 소리가 비슷한 영어.
struct Match {
    /// (비슷한 정도, 한글 낱말의 수, 조사의 길이). 클수록 낫다.
    score: (f32, usize, usize),
    count: usize,
    english: Range<usize>,
    words: Vec<String>,
    particle: String,
}

impl Match {
    /// 영어에 한국어 글의 조사와 문장 부호를 붙인 것. `last`는 바꾸는 마지막 한글 낱말이다.
    fn text(&self, last: &str) -> String {
        let end = last.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_').len();
        format!("{}{}{}", self.words.join(" "), self.particle, &last[end..])
    }
}

/// `mine`의 첫 낱말부터 이어지는 한글 낱말과 소리가 가장 비슷한 영어.
fn best(
    ours: &[&str],
    mine: Range<usize>,
    theirs: &[&str],
    other: Range<usize>,
    open: &dyn Fn(usize) -> bool,
    sure: &dyn Fn(Range<usize>) -> bool,
) -> Option<Match> {
    let mut best: Option<Match> = None;
    for count in 1..=TOGETHER.min(mine.len()) {
        let words = mine.start..mine.start + count;
        if !open(words.end - 1) {
            break;
        }
        let before: String = ours[words.start..words.end - 1].iter().map(|word| hangul(word)).collect();
        let sure = sure(words.clone());
        for start in other.clone() {
            for length in 1..=TOGETHER.min(other.end - start) {
                let Some(english) = english_words(&theirs[start..start + length]) else { continue };
                let whole = english.join(" ");
                let last = hangul(ours[words.end - 1]);
                let alike = |stem: &str| sound::like_english(&format!("{before}{stem}"), &whole);
                // 조사의 소리까지 영어와 비슷해도 조사는 남긴다.
                let least = ending(&last).chars().count();
                let short = |stem: &str| before.chars().count() + stem.chars().count() <= SHORT;
                // "셔터를"을 "셔터"로 보면 바꾸지 않을 말인데, 조사까지 소리에 넣어 "shutter"로 바꾸면 안 된다.
                if sure && stems(&last).any(|(stem, _)| short(stem) && alike(stem) >= ALIKE) {
                    continue;
                }
                for (stem, particle) in stems(&last) {
                    // 한 글자만으로는 어떤 낱말인지 알 수 없다.
                    let lone = before.is_empty() && stem.chars().count() < 2;
                    if lone || (sure && short(stem)) || particle.chars().count() < least {
                        continue;
                    }
                    let alike = alike(stem);
                    let bonus = if particle.is_empty() { 0.0 } else { PARTICLE };
                    let score = (alike + bonus, count, particle.chars().count());
                    if alike >= ALIKE && best.as_ref().is_none_or(|best| score > best.score) {
                        let english = english.clone();
                        best = Some(Match {
                            score,
                            count,
                            english: start..start + length,
                            words: english,
                            particle: particle.to_owned(),
                        });
                    }
                }
            }
        }
    }
    best
}

/// 영어로만 된 낱말들. 영어 낱말 목록에 없는 말이 있거나 너무 짧으면 `None`이다. 한국어를 로마자로 적은 "nunchi"를 막는다.
fn english_words(words: &[&str]) -> Option<Vec<String>> {
    let (last, before) = words.split_last()?;
    if before.iter().any(|word| word.contains(sound::is_hangul)) {
        return None;
    }
    let parts = |word: &&str| -> Vec<String> {
        let latin = |c: char| c.is_ascii_alphabetic() || c == '\'';
        word.split(|c: char| !latin(c)).filter(|part| !part.is_empty()).map(str::to_owned).collect()
    };
    let found: Vec<String> = before.iter().chain([last]).flat_map(parts).collect();
    let long = found.iter().map(String::len).sum::<usize>() >= LEAST;
    let listed = |word: &String| {
        let word = word.to_ascii_lowercase();
        [word.as_str(), word.trim_end_matches('s'), &word.replace("'s", "")].into_iter().any(lexicon::knows)
    };
    let first = found.first().map(|word| word.to_ascii_lowercase()).unwrap_or_default();
    let plain = !FUNCTION_WORDS.contains(&first.as_str());
    (found.len() >= words.len() && long && plain && found.iter().all(listed)).then_some(found)
}

/// 한글로만 적었는데 한국어 낱말도, 한글로 적는 외래어도 아닌지 여부.
pub(crate) fn is_unknown(word: &str) -> bool {
    let letters: Vec<char> = word.chars().filter(|c| sound::is_hangul(*c)).collect();
    if letters.len() < 2 || word.contains(|c: char| c.is_ascii_alphabetic()) {
        return false;
    }
    let text: String = letters.iter().collect();
    // 목록에는 어미가 붙은 말이 적다. 끝의 두 글자까지는 떼고 본다.
    let shorter =
        (letters.len().saturating_sub(2).max(2)..letters.len()).map(|length| letters[..length].iter().collect());
    let listed = |word: String| is_korean(&word);
    !stems(&text).any(|(stem, _)| stem.chars().count() >= 2 && is_korean(stem)) && !shorter.into_iter().any(listed)
}

/// 한국어 낱말이나 한글로 적는 외래어인지 여부.
fn is_korean(word: &str) -> bool {
    static SORTED: LazyLock<Vec<&str>> = LazyLock::new(|| LOANWORDS.lines().collect());
    lexicon::knows(word) || SORTED.binary_search(&word).is_ok()
}

/// 낱말의 끝에 겹쳐 붙은 조사. "이라고만은"은 셋이다. 한 글자 조사는 낱말의 일부일 수 있어, [`ALWAYS`]에 있거나 다른 조사 뒤에 붙었을 때만 뗀다.
fn ending(word: &str) -> &str {
    /// 가장 많이 뗀 줄기의 길이. "밖에만"은 "에만"이 아니라 "만"과 "밖에"다.
    fn stem(word: &str) -> usize {
        let sure = |particle: &str| particle.chars().count() >= 2 || ALWAYS.contains(&particle);
        let follows =
            |left: &str| PARTICLES.into_iter().any(|before| before.chars().count() >= 2 && left.ends_with(before));
        let cut = |particle: &str| {
            let left = word.strip_suffix(particle)?;
            // "핏이라고"의 "핏"처럼 한 글자만 남아도 두 글자 넘는 조사는 뗀다.
            let least = if particle.chars().count() >= 2 { 1 } else { 2 };
            (left.chars().count() >= least && (sure(particle) || follows(left))).then(|| stem(left))
        };
        PARTICLES.into_iter().filter_map(cut).min().unwrap_or(word.len())
    }
    &word[stem(word)..]
}

/// 낱말 자체와, 조사를 뗀 것. [`ending`]을 뗀 줄기만 한 글자일 수 있다.
fn stems(word: &str) -> impl Iterator<Item = (&str, &str)> {
    let long = |stem: &str| stem.chars().count() >= 2;
    let cut = move |particle: &str| {
        word.strip_suffix(particle).filter(|stem| long(stem)).map(|stem| word.split_at(stem.len()))
    };
    // "디플로이하자"의 "하자"처럼 "하다"와 "되다"가 붙은 것은 어떻게 바뀌어도 뗀다.
    let verb = move |&(at, c): &(usize, char)| {
        "하했할한합해되됐된될됩돼".contains(c) && long(&word[..at]) && word[at..].chars().count() <= VERB
    };
    let verbs = word.char_indices().filter(verb).map(|(at, _)| word.split_at(at));
    let whole = word.split_at(word.len() - ending(word).len());
    [(word, ""), whole].into_iter().chain(PARTICLES.into_iter().filter_map(cut)).chain(verbs)
}

fn hangul(word: &str) -> String {
    word.chars().filter(|c| sound::is_hangul(*c)).collect()
}

/// 두 글에서 서로 다른 곳들의 낱말의 자리. 한쪽에만 있는 곳은 뺀다. 부호와 대소문자는 보지 않는다.
fn differing(ours: &[&str], theirs: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    let plain = |words: &[&str]| -> Vec<String> {
        let letters = |word: &&str| word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
        words.iter().map(letters).collect()
    };
    let (a, b) = (plain(ours), plain(theirs));
    let mut same = Vec::new();
    common(&a, 0..a.len(), &b, 0..b.len(), &mut same);
    same.push((a.len(), b.len(), 0));
    let (mut i, mut j) = (0, 0);
    let mut gaps = Vec::new();
    for (x, y, length) in same {
        if i < x && j < y {
            gaps.push((i..x, j..y));
        }
        (i, j) = (x + length, y + length);
    }
    gaps
}

/// 가장 길게 같은 곳을 찾고 그 앞과 뒤에서 되풀이한다. (`a`의 자리, `b`의 자리, 길이)가 차례대로 `out`에 들어간다.
fn common(a: &[String], mine: Range<usize>, b: &[String], other: Range<usize>, out: &mut Vec<(usize, usize, usize)>) {
    let mut best = (mine.start, other.start, 0);
    for i in mine.clone() {
        for j in other.clone() {
            let length = a[i..mine.end].iter().zip(&b[j..other.end]).take_while(|(a, b)| a == b).count();
            if length > best.2 {
                best = (i, j, length);
            }
        }
    }
    let (i, j, length) = best;
    if length == 0 {
        return;
    }
    common(a, mine.start..i, b, other.start..j, out);
    out.push(best);
    common(a, i + length..mine.end, b, j + length..other.end, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swapped(korean: &str, english: &str) -> String {
        let mut words: Vec<String> = korean.split_whitespace().map(str::to_owned).collect();
        for Swap { words: old, text } in swaps(korean, english, &[], &[]).into_iter().rev() {
            words.splice(old, [text]);
        }
        words.join(" ")
    }

    #[test]
    fn english_written_in_hangul_is_swapped_and_keeps_its_particle() {
        for (korean, english, wanted) in [
            (
                "UI는 깔끔한데 유저 엑스피어런스가 별로야.",
                "UI는 깔끔한데 user experience가 별로야.",
                "UI는 깔끔한데 유저 experience가 별로야.",
            ),
            (
                "API 다큐멘테이션 업데이트하는 작업을 완료해야 돼.",
                "API documentation update하는 작업을 완료해야 돼.",
                "API documentation 업데이트하는 작업을 완료해야 돼.",
            ),
            ("이번 이터레이션에서는 뺐어.", "이번 iteration에서는 뺐어.", "이번 iteration에서는 뺐어."),
            ("좀 제대로 하고 디플로이하자.", "좀 제대로 하고 deploy하자.", "좀 제대로 하고 deploy하자."),
            ("시큐리티는 좋은데 약해.", "Security is good, but 약해.", "Security는 좋은데 약해."),
            (
                "그건 디플로이먼트라고 하셔서 적었어.",
                "그건 deployment 하셔서 적었어.",
                "그건 deployment라고 하셔서 적었어.",
            ),
            ("그건 이터레이션이라고만 했어.", "그건 iteration 했어.", "그건 iteration이라고만 했어."),
        ] {
            assert!(is_suspected(korean));
            assert_eq!(swapped(korean, english), wanted);
        }
    }

    #[test]
    fn particles_are_never_lost() {
        for (word, particles) in [
            ("디플로이먼트이라고만", "이라고만"),
            ("디플로이먼트라고만은", "라고만은"),
            ("디플로이먼트에서까지도", "에서까지도"),
            ("디플로이먼트를", "를"),
            ("핏이라고만", "이라고만"),
            ("디자인", ""),
            ("디플로이", ""),
        ] {
            assert_eq!(ending(word), particles, "{word}");
        }
        assert_eq!(swapped("그건 핏이라고만 적었어.", "그건 fit 적었어."), "그건 핏이라고만 적었어.");
        assert_eq!(
            swapped("그건 디플로이먼트 핏이라고만 적었어.", "그건 deployment fit 적었어."),
            "그건 deployment fit이라고만 적었어."
        );
        // 조사의 자음까지 영어와 비슷해도 남긴다.
        for particle in PARTICLES.into_iter().filter(|particle| !ending(&format!("디플로이먼트{particle}")).is_empty())
        {
            // 한 글자 조사 뒤에는 다른 조사가 겹치지 않는다.
            let tails: &[&str] = if particle.chars().count() >= 2 { &["", "만", "도", "는"] } else { &[""] };
            for tail in tails {
                for english in ["deployment", "deployment log", "deployment look", "deployment article"] {
                    let korean = format!("그건 디플로이먼트{particle}{tail} 적었어.");
                    let new = swapped(&korean, &format!("그건 {english} 적었어."));
                    assert!(new.contains(&format!("{particle}{tail} ")), "{korean} -> {new}");
                }
            }
        }
    }

    #[test]
    fn korean_words_are_left_alone() {
        for (korean, english) in [
            // 한국어를 로마자로 적은 것
            ("The team struggled with 눈치보기 문화 again.", "The team struggled with nunchibogi munhwa again."),
            // 낱말 목록에 있는 한국어
            ("떡볶이가 정말 맛있어.", "Took poke 정말 맛있어."),
            // 한국어만 말한 것을 영어로 들은 것
            ("물이 튀서 안약을 넣었어.", "물이 튀서 on our goals 넣었어."),
            // 소리가 다른 말
            ("다음 주에 정하기로 했습니다.", "We will decide next week."),
        ] {
            assert_eq!(swapped(korean, english), korean);
        }
        assert!(!is_suspected("오늘 저녁에 학교에 가요.") && !is_suspected("See you at 7.") && !is_suspected(""));
    }

    #[test]
    fn loanwords_written_in_hangul_are_left_alone() {
        assert!(LOANWORDS.lines().is_sorted() && !LOANWORDS.lines().any(lexicon::knows));
        assert!(!is_suspected("회의 링크, 다음 세션에서, 새 인터페이스를."));
        assert_eq!(swapped("유저 엑스피어런스가 별로야.", "user experience가 별로야."), "유저 experience가 별로야.");
    }

    #[test]
    fn a_short_word_is_swapped_only_when_the_model_was_unsure() {
        let (korean, english) = ("이 무비 정말 좋아.", "이 movie 정말 좋아.");
        assert!(swaps(korean, english, &[true; 4], &[]).is_empty());
        let swap = Swap { words: 1..2, text: "movie".to_owned() };
        assert_eq!(swaps(korean, english, &[true, false, true, true], &[]), [swap]);
        // 조사가 붙어도 두 글자 낱말이다.
        let cut = |sure| swaps("커터로 잘랐어.", "Cutter 잘랐어.", &[sure, true], &[]);
        assert!(cut(true).is_empty());
        assert_eq!(cut(false), [Swap { words: 0..1, text: "Cutter로".to_owned() }]);
    }

    #[test]
    fn words_in_the_dictionary_are_kept() {
        let (korean, english) = ("새 커스터머 디플로이먼트를 봐.", "새 customer deployment를 봐.");
        let texts = |kept: &[&str]| -> Vec<String> {
            let kept: Vec<String> = kept.iter().map(|&word| word.to_owned()).collect();
            swaps(korean, english, &[], &kept).into_iter().map(|swap| swap.text).collect()
        };
        assert_eq!(texts(&[]).join(" "), "customer deployment를");
        assert_eq!(texts(&["디플로이먼트"]), ["customer"]);
        assert!(texts(&["커스터머 디플로이먼트"]).is_empty());
    }

    #[test]
    fn only_the_places_that_differ_are_compared() {
        let split = |text: &'static str| text.split(' ').collect::<Vec<_>>();
        assert_eq!(differing(&split("a b c d"), &split("a x c y")), [(1..2, 1..2), (3..4, 3..4)]);
        assert_eq!(differing(&split("A, b"), &split("a b c")), []);
        assert_eq!(differing(&split("a"), &split("b")), [(0..1, 0..1)]);
    }
}
