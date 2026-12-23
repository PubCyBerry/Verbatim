//! 언어 모델이 다듬은 글에서 믿을 수 있는 고침만 받아들인다.
//!
//! 문장마다 모델의 고침이 모두 허락한 것인지([`verify`]) 확인하고, 하나라도 어긋난 문장은 규칙의 고침으로 되돌린다. 그래서
//! 모델이 문장 하나를 지어내거나 빠뜨려도 나머지 문장은 모델의 결과를 쓸 수 있다.

use std::ops::Range;

use super::{
    Fault, Refined, apply,
    compare::{compare, is_order},
    doc::Doc,
    edit::{Edit, follow},
    verify,
};
use crate::{refine::Piece, speaker::Word};

/// 모델의 고침을 받아들이지 않은 곳.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// 말한 글에서의 자리.
    pub range: Range<usize>,
    pub fault: Fault,
}

/// 문장 하나의 고침.
struct Chunk {
    range: Range<usize>,
    by_rules: Vec<Edit>,
    by_model: Vec<Edit>,
    fault: Option<Fault>,
}

/// 모델의 글 `model`을 확인해 `ruled`와 문장마다 골라 합친다.
///
/// `said`와 `words`는 말한 그대로의 글과 단어 타임스탬프이고, `ruled`는 `said`를 규칙으로 다듬은 결과다. 모델에는 둘 가운데 어느
/// 것을 넣었어도 된다. `names`는 사전의 단어처럼 빠지거나 바뀌면 안 되는 말이다. 결과의 고친 곳은 `said`에서의 자리다.
pub fn accept(said: &str, words: &[Word], ruled: &Refined, model: &str, names: &[String]) -> (Refined, Vec<Refusal>) {
    let modeled = compare(said, model);
    let mut edits: Vec<Edit> = Vec::new();
    let mut refusals = Vec::new();
    let mut parts: Vec<Chunk> = Vec::new();
    for range in chunks(said, &ruled.edits, &modeled) {
        let of = |edits: &[Edit]| -> Vec<Edit> {
            // 문장의 끝에 끼워 넣은 글은 그 문장의 것이고, 처음에 끼워 넣은 글은 다음 문장의 것이다.
            let within = |e: &&Edit| {
                let inserted = e.start == e.end && e.start == range.end && range.end < said.len();
                e.start >= range.start && e.end <= range.end && !inserted
            };
            edits.iter().filter(within).cloned().collect()
        };
        let (by_rules, by_model) = (of(&ruled.edits), of(&modeled));
        let fault = check(said, &range, &by_rules, &by_model, names).err();
        parts.push(Chunk { range, by_rules, by_model, fault });
    }
    // 목록의 가운데 항목만 되돌리면 표지가 끊기므로, 이어진 목록은 함께 되돌린다.
    let mut at = 0;
    while at < parts.len() {
        let mut end = at + 1;
        while end < parts.len() && (lists(&parts[end - 1].by_model) || lists(&parts[end].by_model)) {
            end += 1;
        }
        let put_back = parts[at..end].iter().any(|chunk| chunk.fault.is_some());
        for Chunk { range, by_rules, by_model, fault } in &mut parts[at..end] {
            edits.append(if put_back { by_rules } else { by_model });
            refusals.extend(fault.take().map(|fault| Refusal { range: range.clone(), fault }));
        }
        at = end;
    }
    let refined = Refined { text: apply(said, &edits), words: follow(said, words, &edits), edits };
    (refined, refusals)
}

/// 문장의 자리들. 고친 곳이 두 문장에 걸쳐 있으면 하나로 묶는다. 이으면 글 전체가 된다.
fn chunks(said: &str, ruled: &[Edit], modeled: &[Edit]) -> Vec<Range<usize>> {
    let doc = Doc::new(&[Piece { text: said, words: &[], language: None }]);
    let starts = (1..doc.tokens.len()).filter(|&at| doc.starts_sentence(at)).map(|at| doc.tokens[at].start());
    let crossed = |at: usize| ruled.iter().chain(modeled).any(|e| e.start < at && at < e.end);
    let mut chunks = Vec::new();
    let mut from = 0;
    for at in starts.filter(|&at| !crossed(at)).chain([said.len()]) {
        chunks.push(from..at);
        from = at;
    }
    chunks
}

/// 말한 글의 `range`에서 모델의 고침을 받아들일 수 있는지 확인한다.
fn check(said: &str, range: &Range<usize>, ruled: &[Edit], modeled: &[Edit], names: &[String]) -> Result<(), Fault> {
    let source = &said[range.clone()];
    let written = |edits: &[Edit]| {
        let moved = |e: &Edit| Edit { start: e.start - range.start, end: e.end - range.start, ..e.clone() };
        apply(source, &edits.iter().map(moved).collect::<Vec<_>>())
    };
    let (ruled, modeled) = (written(ruled), written(modeled));
    if modeled == ruled {
        return Ok(());
    }
    verify(source, &modeled, names)
}

/// 목록의 표지를 넣는 고침이 있는지 여부.
fn lists(edits: &[Edit]) -> bool {
    let marked = |line: &str| line.starts_with('-') || line.split([' ', '\n']).next().is_some_and(is_order);
    edits.iter().any(|edit| edit.text.contains('\n') && edit.text.lines().skip(1).any(marked))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refine::{Rules, refine};

    fn accepted(said: &str, model: &str, names: &[&str]) -> (String, usize) {
        let ruled = refine(said, &[], None, Rules::ALL);
        let names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        let (refined, refusals) = accept(said, &[], &ruled, model, &names);
        assert_eq!(apply(said, &refined.edits), refined.text);
        (refined.text, refusals.len())
    }

    #[test]
    fn what_only_a_model_understands_is_accepted() {
        let said = "음 사과 아니 배 주세요. 세 시에 갈게요.";
        assert_eq!(accepted(said, "배 주세요. 3시에 갈게요.", &[]), ("배 주세요. 3시에 갈게요.".to_owned(), 0));
        let said = "회의실 예약했어요. 아 아니다 취소했어요.";
        assert_eq!(accepted(said, "취소했어요.", &[]), ("취소했어요.".to_owned(), 0));
    }

    #[test]
    fn only_the_sentence_that_went_wrong_is_put_back() {
        let said = "음 사과 아니 배 주세요. 세 시에 갈게요. 어 고마워요.";
        let (text, refused) = accepted(said, "배 주세요. 4시에 갈게요. 고마워요.", &[]);
        assert_eq!((text.as_str(), refused), ("배 주세요. 3시에 갈게요. 고마워요.", 1));
        // 문장 하나를 빠뜨렸다.
        let said = "음 창문을 닫았어요. 가스도 잠갔어요. 어 이제 나가요.";
        let (text, refused) = accepted(said, "창문을 닫았어요. 이제 나가요.", &[]);
        assert_eq!((text.as_str(), refused), ("창문을 닫았어요. 가스도 잠갔어요. 이제 나가요.", 1));
    }

    #[test]
    fn numbers_and_names_must_stay() {
        let said = "음 두 개에 삼만 원이에요.";
        assert_eq!(accepted(said, "두 개예요.", &[]), ("두 개에 3만 원이에요.".to_owned(), 1));
        let said = "음 Tauri로 만들었어요.";
        assert_eq!(accepted(said, "타우리로 만들었어요.", &["Tauri"]), ("Tauri로 만들었어요.".to_owned(), 1));
    }

    #[test]
    fn word_times_follow_the_accepted_text() {
        let word = |text: &str, start_ms| Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 };
        let words = [word("사과", 0), word("아니", 100), word("배", 200), word("주세요.", 300)];
        let said = "사과 아니 배 주세요.";
        let ruled = refine(said, &words, None, Rules::ALL);
        let (refined, _) = accept(said, &words, &ruled, "배 주세요.", &[]);
        assert_eq!(refined.words, words[2..]);
    }
}
