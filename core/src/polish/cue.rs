//! 한국어로 말하다가 마음을 바꾼 신호가 있는지 본다.
//!
//! 신호가 있는 글에는 물음 뒤에 안내를 한 줄 붙인다([`order`](super::order)). 바꾼 것이 아닌 글에 붙이면 목록과 단계를 나누지 않거나 할 일을
//! 하나만 남기는 일이 늘어나므로, 애매하면 없는 것으로 본다. 낱말과 문장의 끝만 본다.

/// 어디에 있든 앞의 말을 거두는 말.
#[rustfmt::skip]
const TAKES: [&str; 13] = [
    "아니다", "아니지", "아니야", "아냐", "아니에요", "아니요", "아뇨", "잠깐만", "잠깐만요", "잠시만", "잠시만요", "가만있자", "정정",
];
/// 문장의 처음이거나 앞의 말이 맺거나 조사가 붙은 말일 때만 거두는 말. "지금 잠깐 통화 가능하세요?"
const OPENS: [&str; 6] = ["아니", "잠깐", "가만", "가만있어", "에이", "어라"];
/// 이어서 말하면 거두는 두 낱말. 뒤의 것은 앞부분만 본다.
const PAIRS: [(&str, &str); 6] = [
    ("그러지", "말고"),
    ("다시", "생각해"),
    ("생각해", "보니"),
    ("다시", "보니"),
    ("다시", "계산해"),
    ("잘못", "말했"),
];
#[rustfmt::skip]
const ENDS: [&str; 26] = [
    "자", "줘", "요", "게", "다", "까", "래", "지", "와", "놔", "둬", "어", "아", "라", "죠", "로", "에", "으로", "부터", "까지", "한테", "은", "는", "고", "구나", "네",
];
/// 하려던 일을 말하고 그만두는 말. "살까 하다가"
const DROPS: [&str; 6] = ["하다가", "했는데", "했어", "싶었는데", "싶었어", "싶다가"];
/// 떠올린 말이나 까닭을 꺼내는 말. "아 맞다", "근데"
const TURNS: [&str; 8] = ["아", "앗", "참", "아이고", "근데", "그런데", "그냥", "어"];
/// 정하거나 부탁하는 말의 끝.
#[rustfmt::skip]
const PLANS: [&str; 20] = [
    "자", "줘", "주세요", "세요", "게", "게요", "시다", "하죠", "까", "까요", "겠습니다", "해요", "와요", "봐요", "가요", "라", "둬", "놔", "볼게", "하기",
];

struct Word {
    text: String,
    /// 문장의 첫 낱말인지 여부.
    first: bool,
    /// 뒤에 쉼표가 있는지 여부.
    paused: bool,
    /// 문장을 맺는지 여부.
    stops: bool,
}

impl Word {
    fn is(&self, words: &[&str]) -> bool {
        words.contains(&self.text.as_str())
    }

    fn ends(&self, ends: &[&str]) -> bool {
        ends.iter().any(|end| self.text.ends_with(end))
    }

    /// 두 글자가 넘는 말의 끝이 `ends`인지 여부. "도", "은"처럼 혼자 쓰인 것은 조사가 아니다.
    fn has_josa(&self, ends: &[&str]) -> bool {
        self.text.chars().count() > 1 && self.ends(ends)
    }

    fn plans(&self) -> bool {
        self.has_josa(&PLANS) || self.is(&["와", "해", "둬", "놔", "줘"])
    }
}

/// 규칙이 다듬은 글 `said`에 앞에서 정한 것을 뒤에서 바꾼 신호가 있는지 여부.
pub fn revises(said: &str) -> bool {
    let words = words(said);
    takes_back(&words) || gives_up(&words) || says_again(&words) || recalls(&words)
}

fn words(said: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    for raw in said.split_whitespace() {
        let text = raw.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        if !text.is_empty() {
            let first = words.last().is_none_or(|word| word.stops);
            words.push(Word { text, first, paused: raw.ends_with(','), stops: raw.ends_with(['.', '?', '!']) });
        }
    }
    words
}

/// "아니다", "잠깐만", "다시 생각해 보니까"
fn takes_back(words: &[Word]) -> bool {
    (1..words.len()).any(|at| {
        let (before, word) = (&words[at - 1], &words[at]);
        let opens = word.first || before.paused;
        let next_is = |others: &[&str]| words.get(at + 1).is_some_and(|next| next.is(others));
        // "적자가 아니다", "네가 한 거 아니야?"는 거둔 말이 아니다.
        let denies = !opens && word.text.starts_with("아니") && before.ends(&["이", "가", "거", "것", "게", "건"]);
        word.is(&TAKES) && !denies
            || word.is(&OPENS) && (opens || before.ends(&ENDS))
            || word.is(&["됐다", "됐고", "됐어"])
                && (word.first || next_is(&["그냥"]) || before.is(&["아", "에이", "아이고"]))
            || PAIRS.iter().any(|(one, two)| before.text == *one && word.text.starts_with(two)) && !next_is(&["하나는"])
    })
}

/// "살까 하다가", "빌리려고 했는데"처럼 하려다 그만둔 말.
fn gives_up(words: &[Word]) -> bool {
    words.windows(2).any(|pair| {
        pair[0].ends(&["까"]) && pair[1].is(&DROPS)
            || pair[0].ends(&["려고"]) && pair[1].is(&["했는데", "했다가"])
            || pair[0].ends(&["려다가", "려다"])
    })
}

/// 앞 문장과 같은 말로 다시 맺었는지 여부. "역 앞에서 만나요. 거기 공사하던데요. 약국 앞에서 만나요."
///
/// 새 화제나 더하는 말이 있으면 다른 일을 더한 것이다.
fn says_again(words: &[Word]) -> bool {
    let sentences: Vec<&[Word]> = words.split_inclusive(|word| word.stops).collect();
    let Some((last, before)) = sentences.split_last() else { return false };
    let (Some(start), Some(end)) = (last.first(), last.last()) else { return false };
    if sentences.len() > 4
        || end.text.chars().count() < 2
        || last.iter().any(|word| word.has_josa(&["도"]) || word.is(&["더"]))
    {
        return false;
    }
    if last.len() > 2 && start.has_josa(&["은", "는", "엔"]) {
        return false;
    }
    before.iter().any(|one| one.last().is_some_and(|word| word.text == end.text))
}

/// 떠올린 말이나 까닭을 사이에 두고 다시 정한 말. "안국역에서 보자 아 맞다 나 그날 병원 예약 있어 4시로 하자"
fn recalls(words: &[Word]) -> bool {
    (1..words.len()).any(|at| {
        if !words[at].is(&TURNS) || !words[at - 1].plans() {
            return false;
        }
        let rest = &words[at + 1..];
        let Some(last) = rest.iter().rposition(Word::plans).filter(|&last| last > 1) else { return false };
        let start = |word: &Word| word.text.chars().take(2).collect::<String>();
        // 앞에서 말하지 않은 화제를 꺼냈거나 "도"로 더했으면 다른 일이다.
        !rest[..=last].iter().any(|word| {
            word.has_josa(&["도"])
                || word.is(&["그리고"])
                || word.has_josa(&["은", "는"])
                    && !words[..at].iter().any(|before| start(before) == start(word))
                    && !["그날", "거기", "거긴", "그때", "있는", "오는", "가는", "하는"]
                        .iter()
                        .any(|own| word.text.starts_with(own))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::revises;

    /// 표의 글은 모두 신호를 다듬을 때 본 것이다.
    #[test]
    fn only_a_change_of_mind_has_the_cue() {
        let wrong: Vec<&str> = include_str!("../../tests/polish-cue.tsv")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter(|line| {
                let (cue, said) = line.split_once('\t').expect("each line has two columns");
                revises(said) != (cue == "1")
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_text_without_words_has_no_cue() {
        for said in ["", " ", "...", "아니", "까", "?! ,"] {
            assert!(!revises(said), "{said:?}");
        }
    }
}
