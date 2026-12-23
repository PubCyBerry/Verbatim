//! 글 다듬기. 간투어와 더듬은 말을 뺀다.
//!
//! Cohere Transcribe 2는 모델이 직접 다듬은 글(clean 모드)을 내므로 쓰지 않는다. 뜻이 바뀌지 않도록, 문장에서 다른
//! 뜻으로 쓰이지 않는 말만 뺀다.

use crate::speaker::Word;

const FILLERS: [&str; 14] =
    ["음", "으음", "음음", "어", "어어", "으", "에", "흠", "um", "umm", "uh", "uhm", "hmm", "mm"];

/// 더듬을 때 되풀이하는 말. "일 일 구"처럼 되풀이해도 뜻이 있는 말은 넣지 않는다.
const STUTTERS: [&str; 7] = ["그", "저", "제", "내", "뭐", "막", "좀"];

/// 다듬은 글과 단어 타임스탬프. 뺄 것이 없으면 `None`.
pub fn polish(text: &str, words: &[Word]) -> Option<(String, Vec<Word>)> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let kept = keep(&tokens);
    if kept.iter().all(|&kept| kept) {
        return None;
    }
    let text =
        tokens.iter().zip(&kept).filter(|(_, kept)| **kept).map(|(token, _)| *token).collect::<Vec<_>>().join(" ");
    let kept = keep(&words.iter().map(|w| w.text.trim()).collect::<Vec<_>>());
    let words = words.iter().zip(kept).filter(|(_, kept)| *kept).map(|(word, _)| word.clone()).collect();
    Some((text, words))
}

/// 단어마다 남길지 여부.
fn keep(tokens: &[&str]) -> Vec<bool> {
    let core = |token: &str| token.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let cores: Vec<String> = tokens.iter().map(|token| core(token)).collect();
    // "그 그 사람"처럼 되풀이하면 마지막 것만 남긴다.
    let stutter = |i: usize| STUTTERS.contains(&cores[i].as_str()) && cores.get(i + 1) == Some(&cores[i]);
    (0..tokens.len()).map(|i| !FILLERS.contains(&cores[i].as_str()) && !stutter(i)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polished(text: &str) -> String {
        polish(text, &[]).map_or_else(|| text.to_owned(), |(text, _)| text)
    }

    #[test]
    fn fillers_and_stutters_are_removed() {
        assert_eq!(polished("음, 다음 주 어... 발표는 그 그 목요일입니다."), "다음 주 발표는 그 목요일입니다.");
        assert_eq!(polished("Um, I think, uh, it works."), "I think, it works.");
    }

    #[test]
    fn words_with_a_meaning_are_kept() {
        for text in
            ["그 사람은 아주 아주 좋아요.", "일 일 구에 전화하세요.", "어제 어머니가 오셨어요.", "네 네, 알겠습니다."]
        {
            assert_eq!(polished(text), text);
        }
    }

    #[test]
    fn word_times_lose_the_same_words() {
        let word = |text: &str| Word { text: text.to_owned(), start_ms: 0, end_ms: 1 };
        let (_, words) = polish("음, 네.", &[word("음,"), word("네.")]).unwrap();
        assert_eq!(words, [word("네.")]);
    }
}
