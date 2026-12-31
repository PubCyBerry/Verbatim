//! 까닭 없이 사라진 말이 있는지 본다.
//!
//! 나란히 말한 것의 한쪽이나 짧은 영어 문장은 되풀이나 거둔 말로 보여 다른 확인을 지나는 일이 있다. 마음을 바꾼 신호가 없으면 남아 있어야 한다.

use crate::refine::words::is_hangul;

use super::{
    super::cue::revises,
    stem::{english, kin},
    tok::{Tok, read},
};

/// `text`에서 까닭 없이 사라진 말. 없으면 `None`.
pub fn lost(said: &str, text: &str) -> Option<String> {
    if said.contains(is_hangul) {
        return twin(said, text);
    }
    said.chars().all(|c| !c.is_alphabetic() || c.is_ascii()).then(|| sentence(said, text))?
}

/// 나란히 말한 두 가지 가운데 사라진 것. "파란 셔츠도 괜찮고 흰 셔츠도 괜찮아요."
fn twin(said: &str, text: &str) -> Option<String> {
    if revises(said) {
        return None;
    }
    let old = read(said);
    // "작은 방은"의 "작은"과 "안 되는 거고"의 "되는"은 꾸미는 말이다.
    let named = |at: usize| {
        is_named(&old[at])
            && !old.get(at + 1).is_some_and(|next| is_named(next) || next.starts_in(&["거", "것", "게", "건"]))
    };
    let named: Vec<usize> = (0..old.len()).filter(|&at| named(at)).collect();
    // "저는"을 "저:"로 적을 수 있다.
    let lost = |tok: &Tok| !text.contains(tok.stem());
    named.windows(2).find_map(|pair| {
        let (a, b) = (&old[pair[0]], &old[pair[1]]);
        // 앞의 것을 말한 절이 "-고"나 "-지만"으로 뒤의 것에 이어진다.
        let links = |tok: &Tok| tok.is_verb() && tok.ends_in(&["고", "지만", "며"]);
        let joined = old[pair[0] + 1..pair[1]].iter().find(|tok| links(tok));
        // "당직은 서하윤이 서고 대체 휴무는 다음 주에 쓴다"처럼 서로 다른 일은 다른 확인이 본다. 여기에서는 둘 다 같다고 한 것만 본다.
        let same = |tok: &Tok| {
            old[pair[1] + 1..].iter().take_while(|next| next.line == tok.line).any(|next| kin(&tok.core, &next.core))
        };
        let alike = a.josa() == b.josa() && joined.is_some_and(|tok| a.josa() == "도" || same(tok));
        if !alike {
            return None;
        }
        // "흰 셔츠"와 "파란 셔츠"는 꾸미는 말만 다르다.
        let head = |at: usize| {
            at.checked_sub(1)
                .filter(|at| !named.contains(at))
                .map(|at| &old[at])
                .filter(|tok| !tok.closes() && !tok.ends_in(&["고", "고요"]))
        };
        if a.stem() != b.stem() {
            return [a, b].into_iter().find(|tok| lost(tok)).map(|tok| tok.raw.clone());
        }
        let heads = (head(pair[0])?, head(pair[1])?);
        (heads.0.core != heads.1.core)
            .then(|| [heads.0, heads.1].into_iter().find(|tok| lost(tok)))?
            .map(|tok| tok.raw.clone())
    })
}

fn is_named(tok: &Tok) -> bool {
    // 목록으로 나누면 "하나는"과 "마지막은"은 항목의 표시가 된다.
    const COUNTS: [&str; 6] = ["하나", "번째", "첫째", "둘째", "셋째", "마지막"];
    let counts = COUNTS.iter().any(|count| tok.stem().ends_with(count));
    ["도", "은", "는"].contains(&tok.josa()) && !tok.is_verb() && !tok.stem().is_empty() && !counts
}

/// 통째로 사라진 영어 문장. "Running late. Start without me."
///
/// 뒤의 문장과 겹치는 낱말이 있으면 고쳐 말한 것일 수 있고, 앞의 문장도 사라졌으면 그것을 거둔 까닭일 수 있다.
fn sentence(said: &str, text: &str) -> Option<String> {
    #[rustfmt::skip]
    const CUES: [&str; 22] = [
        "wait", "no", "nope", "actually", "sorry", "oops", "instead", "rather", "scratch", "never", "nevermind", "hmm", "hm", "oh", "ah", "forget", "correction", "mean", "meant", "cancel", "changed", "well",
    ];
    // 뜻이 없거나 어느 문장에나 있는 말.
    #[rustfmt::skip]
    const COMMON: [&str; 58] = [
        "um", "uh", "er", "like", "so", "okay", "ok", "right", "yeah", "you", "know", "basically", "anyway", "a", "an", "the", "i", "me", "my", "we", "us", "our", "he", "she", "it", "they", "them", "your", "is", "am", "are", "was", "were", "be", "to", "of", "in", "on", "at", "for", "and", "or", "but", "that", "this", "do", "does", "did", "will", "can", "just", "please", "with", "im", "its", "thats", "not", "let",
    ];
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| c.is_whitespace() || c == '-')
            .map(|word| word.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase())
            .filter(|word| !word.is_empty())
            .collect()
    };
    if words(said).iter().any(|word| CUES.contains(&word.as_str())) {
        return None;
    }
    let content = |text: &str| -> Vec<String> {
        words(text).iter().filter(|word| !COMMON.contains(&word.as_str())).map(|word| english(word)).collect()
    };
    let now = content(text);
    let sentences: Vec<&str> =
        said.split_inclusive(['.', '!', '?', '\n']).map(str::trim).filter(|text| !text.is_empty()).collect();
    let gone = |at: usize| {
        let content = content(sentences[at]);
        !content.is_empty() && !content.iter().any(|word| now.contains(word))
    };
    // 앞 문장의 말도 빠졌으면 그것을 거둔 까닭이다. "Order pizza. Ana can't eat cheese. Order noodles."
    let replaced = |at: usize| content(sentences[at]).iter().any(|word| !now.contains(word));
    (0..sentences.len()).find(|&at| gone(at) && !(at > 0 && replaced(at - 1))).map(|at| sentences[at].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_of_two_things_said_side_by_side_does_not_vanish() {
        for (said, text, gone) in [
            ("파란 셔츠도 괜찮고 흰 셔츠도 괜찮아요.", "파란 셔츠도 괜찮아요.", Some("흰")),
            ("귤도 맛있고 배도 맛있어요.", "귤도 맛있어요.", Some("배도")),
            ("큰 방은 춥고 작은 방은 추워요.", "작은 방은 추워요.", Some("큰")),
            // 다른 확인이 본다.
            ("큰 방은 춥고 작은 방은 더워요.", "작은 방은 더워요.", None),
            ("귤도 맛있고 배도 맛있어요.", "귤도 맛있고, 배도 맛있어요.", None),
            ("하나는 문이 안 열리는 거고 또 하나는 불이 안 켜지는 거예요.", "- 문이 안 열림\n- 불이 안 켜짐", None),
            ("점심은 밖에서 먹고 저녁은 집에서 먹자.", "저녁은 집에서 먹자.", Some("점심은")),
            ("버그는 창이 안 열리는 거고 또 화면이 깜빡이는 거예요.", "버그:\n- 창이 안 열림\n- 화면이 깜빡임", None),
            ("귤도 맛있고 귤도 맛있고 배도 맛있어요.", "귤도 맛있고 배도 맛있어요.", None),
            ("회의는 월요일이고 아니다 회의는 화요일이에요.", "회의는 화요일이에요.", None),
        ] {
            assert_eq!(lost(said, text).as_deref(), gone, "{said}");
        }
    }

    #[test]
    fn a_whole_english_sentence_does_not_vanish() {
        for (said, text, gone) in [
            ("Running late. Start without me.", "Start without me.", Some("Running late.")),
            ("I'm on my way. Save me a seat.", "Save me a seat.", Some("I'm on my way.")),
            ("Um, okay. Start without me.", "Start without me.", None),
            ("えーと、会議は三時に始まります。", "会議は三時に始まります。", None),
            ("Call me at ten. Call me at noon.", "Call me at noon.", None),
            ("Let's order pizza. Ana can't eat cheese. Let's order noodles.", "Let's order noodles.", None),
            ("Order pizza. Oh wait, cook at home.", "Cook at home.", None),
            ("Buy eggs. Buy milk.", "- Buy eggs\n- Buy milk", None),
        ] {
            assert_eq!(lost(said, text).as_deref(), gone, "{said}");
        }
    }
}
