//! 음성 모델이 "해 줘"를 "해 주어"로 풀어 적은 것을 말한 대로 "해 줘"로 적는다.
//!
//! 문법의 "주어"와 헷갈리지 않도록 동사의 이음꼴 뒤에서만 고친다. "주어야", "주어진"은 그대로 둔다.

use crate::{dictionary, refine::words::is_hangul, speaker::Word};

/// 낱말이 이 글자로 끝나면 이음꼴로 본다. ㅕ, ㅝ, ㅙ로 끝나는 것은 적지 않아도 된다.
const LINKS: [char; 15] = ['아', '어', '해', '봐', '놔', '내', '래', '깨', '빼', '러', '라', '다', '써', '꺼', '떠'];

/// 낱말 전체가 이것이면 이음꼴로 본다. "철수가 주어"와 "서술어와 주어"의 앞말은 이음꼴이 아니다.
#[rustfmt::skip]
const WHOLE: [&str; 20] = [
    "가", "나가", "사", "자", "타", "싸", "까", "짜", "따", "대", "재", "매", "서", "건네", "와", "도와", "나와", "가져와", "데려와", "사와",
];

/// 이음꼴로 보이지만 아닌 말의 끝. "영어 주어 동사", "목적어가 아니라 주어"
#[rustfmt::skip]
const NOUNS: [&str; 18] = [
    "국어", "영어", "본어", "단어", "언어", "용어", "술어", "목적어", "보어", "부사어", "관형어", "수식어", "독립어", "외래어", "한자어", "접속어", "검색어", "아니라",
];

/// 고친 글과 그 글에 맞춘 단어 타임스탬프. 고칠 것이 없으면 `None`.
pub fn shorten(text: &str, words: &[Word]) -> Option<(String, Vec<Word>)> {
    let swaps: Vec<_> = text
        .match_indices('주')
        .filter_map(|(start, _)| {
            let rest: String = text[start..].chars().take_while(|&c| is_hangul(c)).collect();
            let short = match rest.as_str() {
                "주어" | "주어요" | "주어서" | "주어서요" => "줘",
                _ if rest.starts_with("주었") => "줬",
                _ => return None,
            };
            let (before, apart) =
                text[..start].strip_suffix(' ').map_or((&text[..start], false), |before| (before, true));
            let before = before.rsplit(|c| !is_hangul(c)).next().unwrap_or_default();
            // 붙여 적은 "가주어"는 "진주어"와 짝인 문법의 말이다.
            let dummy = !apart && before == "가" && short == "줘";
            (is_link(before) && !dummy).then(|| (start..start + "주어".len(), short.to_owned()))
        })
        .collect();
    (!swaps.is_empty()).then(|| dictionary::put(text, words, &swaps))
}

/// 동사의 이음꼴인지 여부.
fn is_link(word: &str) -> bool {
    let Some(last) = word.chars().next_back() else { return false };
    let linked = has_shortened_vowel(last) || LINKS.contains(&last);
    WHOLE.contains(&word) || linked && word != "다" && !NOUNS.iter().any(|noun| word.ends_with(noun))
}

/// "려", "워", "돼"처럼 받침 없이 ㅕ, ㅝ, ㅙ로 끝나는 글자인지 여부. 명사의 끝에는 드물다.
fn has_shortened_vowel(c: char) -> bool {
    (c as u32).checked_sub('가' as u32).is_some_and(|index| index % 28 == 0 && matches!(index / 28 % 21, 6 | 10 | 14))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortened(text: &str) -> String {
        shorten(text, &[]).map_or_else(|| text.to_owned(), |(text, _)| text)
    }

    #[test]
    fn a_favor_is_written_as_it_is_said() {
        for (heard, said) in [
            ("이거 확인해 주어.", "이거 확인해 줘."),
            ("이거 확인해주어", "이거 확인해줘"),
            ("내일까지 보내 주어요.", "내일까지 보내 줘요."),
            ("문 좀 열어 주어", "문 좀 열어 줘"),
            ("불 꺼 주어, 그리고 창문 닫아 주어?", "불 꺼 줘, 그리고 창문 닫아 줘?"),
            ("알려 주어", "알려 줘"),
            ("깨워 주어", "깨워 줘"),
            ("친구가 돼 주어", "친구가 돼 줘"),
            ("물 가져다주어", "물 가져다줘"),
            ("은행에 가 주어", "은행에 가 줘"),
            ("밥 사 주어", "밥 사 줘"),
            ("동생이 청소를 도와주었어.", "동생이 청소를 도와줬어."),
            ("어제 알려 주었는데 잊었어", "어제 알려 줬는데 잊었어"),
            ("승인해 주었습니다.", "승인해 줬습니다."),
            ("도와주어서 고마워.", "도와줘서 고마워."),
            ("기다려 주어서요", "기다려 줘서요"),
            ("은행에 가주었어", "은행에 가줬어"),
            ("짐을 들어 주어서 편했어", "짐을 들어 줘서 편했어"),
        ] {
            assert_eq!(shortened(heard), said);
            assert_eq!(shortened(said), said);
        }
    }

    #[test]
    fn the_subject_of_a_sentence_stays() {
        for text in [
            "주어와 서술어를 찾아봐.",
            "이 문장의 주어가 뭐야?",
            "여기서는 철수가 주어.",
            "서술어와 주어.",
            "영어 주어 동사 순서",
            "목적어 주어",
            "둘 다 주어.",
            "주어.",
            "빠진 주어 찾아 줘",
            "먼저 말해 주어야 알지.",
            "누구에게 주어서 없어.",
            "목적어가 아니라 주어.",
            "가주어 it과 진주어",
            "관형어 주어 서술어",
            "부사어 주어",
            "수식어 주어",
            "독립어 주어",
            "외래어 주어",
            "한자어 주어",
            "접속어 주어",
            "검색어 주어",
            "의미상의 주어",
            "이 문장은 주어 동사",
            "나에게 주어진 시간",
            "기회가 주어지면 할게.",
            "둘을 견주어 봐.",
        ] {
            assert_eq!(shorten(text, &[]), None, "{text}");
        }
    }

    #[test]
    fn the_words_keep_their_times() {
        let word = |text: &str, start_ms| Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 };
        let (text, words) =
            shorten("문 열어 주어 빨리", &[word("문", 0), word("열어", 100), word("주어", 200), word("빨리", 300)])
                .unwrap();
        assert_eq!(text, "문 열어 줘 빨리");
        assert_eq!(words, [word("문", 0), word("열어", 100), word("줘", 200), word("빨리", 300)]);
    }
}
