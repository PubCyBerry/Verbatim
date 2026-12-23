//! 받아쓴 글을 언어 모델에 물어보고, 답에서 믿을 수 있는 고침만 구간에 넣는다.
//!
//! 모델은 오래 걸리므로 다른 스레드에서 실행한다. 그동안 구간이 바뀔 수 있어서, 물어본 때의 글을 함께 두었다가 그대로일 때만
//! 답을 넣는다. 모델이 없으면 묻지 않고, 구간에는 규칙으로 다듬은 글이 남는다.

use std::ops::Range;

use crate::{
    refine::{Edit, Kind, Piece, Refined, Refusal, Rules, accept, apply, follow, refine_all},
    speaker::Word,
    state::{Segment, together},
};

/// 모델에 한 번에 묻는 글. 한 사람이 이어 말한 구간들이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// 모델에 넣을, 말한 그대로의 글.
    pub text: String,
    parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    segment: i32,
    /// [`Question::text`]에서 이 구간의 글이 있는 자리.
    range: Range<usize>,
}

/// 물어볼 글들. 한 번에 `limit`자를 넘지 않게 구간 사이에서 나눈다. 구간 하나가 그보다 길면 그 구간은 묻지 않는다.
///
/// 말한 그대로 쓰기로 한 구간과, 화자가 섞여 한 사람의 말로 볼 수 없는 구간은 묻지 않는다.
pub fn questions(segments: &[Segment], limit: usize) -> Vec<Question> {
    let mut questions = Vec::new();
    for run in together(segments).into_iter().filter(|run| !run.mixed) {
        let mut question = Question { text: String::new(), parts: Vec::new() };
        for segment in run.indices.iter().map(|&i| &segments[i]) {
            let said = segment.said();
            let long = |text: &str| text.chars().count() + said.chars().count() + 1 > limit;
            if long(&question.text) && !question.parts.is_empty() {
                questions.push(std::mem::replace(&mut question, Question { text: String::new(), parts: Vec::new() }));
            }
            if long("") || said.trim().is_empty() {
                continue;
            }
            if !question.text.is_empty() {
                question.text.push(' ');
            }
            let start = question.text.len();
            question.text += said;
            question.parts.push(Part { segment: segment.id, range: start..question.text.len() });
        }
        if !question.parts.is_empty() {
            questions.push(question);
        }
    }
    questions
}

/// 모델의 답을 구간들에 넣고, 받아들이지 않은 곳을 돌려준다. 물어본 뒤에 구간이 바뀌었으면 아무것도 하지 않고 `None`.
///
/// `names`는 사전의 단어다. 받아들이지 않은 문장에는 `rules`로 다듬은 글을 넣는다.
pub fn settle(
    segments: &mut [Segment],
    question: &Question,
    answer: &str,
    names: &[String],
    rules: Rules,
) -> Option<Vec<Refusal>> {
    let find = |part: &Part| {
        let index = segments.iter().position(|s| s.id == part.segment)?;
        let same = segments[index].said() == &question.text[part.range.clone()] && !segments[index].keeps_said();
        same.then_some(index)
    };
    let indices: Vec<usize> = question.parts.iter().map(find).collect::<Option<_>>()?;
    let words: Vec<Vec<Word>> = indices.iter().map(|&i| segments[i].said_words().to_vec()).collect();
    let pieces: Vec<Piece> = indices
        .iter()
        .zip(&words)
        .map(|(&i, words)| Piece { text: segments[i].said(), words, language: segments[i].language.as_deref() })
        .collect();
    let ruled = question.join(&refine_all(&pieces, rules));
    let (accepted, refusals) = accept(&question.text, &[], &ruled, answer.trim(), names);
    let edits = question.split(&accepted.edits);
    for ((index, edits), words) in indices.into_iter().zip(edits).zip(&words) {
        let said = segments[index].said();
        let refined = Refined { text: apply(said, &edits), words: follow(said, words, &edits), edits };
        segments[index].set_whole(refined);
    }
    Some(refusals)
}

impl Question {
    /// 구간마다 있는 고친 곳을 이은 글에서의 자리로 옮긴다.
    fn join(&self, refined: &[Refined]) -> Refined {
        let mut edits: Vec<Edit> = Vec::new();
        for (part, refined) in self.parts.iter().zip(refined) {
            let start = part.range.start;
            edits.extend(refined.edits.iter().map(|edit| {
                // 구간의 처음에 있는 줄바꿈은 구간 사이의 빈칸을 바꾼 것이다.
                let leads = edit.start == 0 && edit.end == 0 && start > 0 && edit.text.starts_with('\n');
                Edit { start: edit.start + start - usize::from(leads), end: edit.end + start, ..edit.clone() }
            }));
        }
        Refined { text: apply(&self.text, &edits), words: Vec::new(), edits }
    }

    /// 이은 글에서 고친 곳을 구간마다 나눈다. 두 구간에 걸쳐 바꾼 말은 앞 구간에 넣는다.
    fn split(&self, edits: &[Edit]) -> Vec<Vec<Edit>> {
        let mut split: Vec<Vec<Edit>> = vec![Vec::new(); self.parts.len()];
        for edit in edits {
            let mut text = edit.text.as_str();
            let first = self.parts.iter().position(|part| edit.start <= part.range.end).unwrap_or(0);
            for (index, part) in self.parts.iter().enumerate().skip(first) {
                let Range { start, end } = part.range;
                if edit.end < start {
                    break;
                }
                // 구간 사이의 빈칸에 넣은 줄바꿈은 다음 구간의 처음에 넣는다.
                let between = index > first || edit.start < start;
                let after = index + 1 < self.parts.len() && edit.start == end;
                if after && let Some(at) = text.find('\n') {
                    let (here, next) = text.split_at(at);
                    if !here.is_empty() {
                        split[index].push(Edit {
                            start: end - start,
                            end: end - start,
                            kind: edit.kind,
                            text: here.to_owned(),
                        });
                    }
                    let gap = if next.ends_with(['\n', ' ']) { "" } else { " " };
                    let lead = Edit { start: 0, end: 0, kind: Kind::Layout, text: format!("{next}{gap}") };
                    split[index + 1].push(lead);
                    text = "";
                    if edit.end <= self.parts[index + 1].range.start {
                        break;
                    }
                    continue;
                }
                let (from, to) = (edit.start.max(start) - start, edit.end.min(end) - start);
                let text = std::mem::take(&mut text);
                let text = if between { text.trim_start_matches(' ') } else { text };
                if from < to || !text.is_empty() {
                    split[index].push(Edit { start: from, end: to, kind: edit.kind, text: text.to_owned() });
                }
            }
        }
        split
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SegmentState;

    fn segments(texts: &[&str]) -> Vec<Segment> {
        let segment = |(id, text): (i32, &&str)| {
            let state = SegmentState::Done;
            Segment { id, state, text: (*text).to_owned(), language: Some("ko".to_owned()), ..Segment::default() }
        };
        (0..).zip(texts).map(segment).collect()
    }

    /// 물어본 뒤 답을 넣은 구간들의 글과 받아들이지 않은 문장의 수.
    fn answered(said: &[&str], answer: &str) -> (Vec<String>, usize) {
        let mut segments = segments(said);
        let question = questions(&segments, 1000).pop().unwrap();
        let refusals = settle(&mut segments, &question, answer, &[], Rules::ALL).unwrap();
        assert!(segments.iter().zip(said).all(|(segment, said)| segment.said() == *said));
        (segments.into_iter().map(|s| s.text).collect(), refusals.len())
    }

    #[test]
    fn an_answer_is_shared_out_among_the_segments() {
        let said = ["음 사과", "아니 배 주세요.", "세 시에 갈게요."];
        assert_eq!(
            answered(&said, "배 주세요. 3시에 갈게요."),
            (vec!["".into(), "배 주세요.".into(), "3시에 갈게요.".into()], 0)
        );
        let said = ["살 것은 다음과 같아요.", "우유", "빵"];
        let (texts, refused) = answered(&said, "살 것은 다음과 같아요.\n- 우유\n- 빵");
        assert_eq!((texts, refused), (vec!["살 것은 다음과 같아요.".into(), "\n- 우유".into(), "\n- 빵".into()], 0));
    }

    #[test]
    fn a_wrong_sentence_keeps_the_rules_result() {
        let said = ["음 사과 아니 배 주세요.", "네 시에 갈게요."];
        assert_eq!(answered(&said, "배 주세요. 1시에 갈게요."), (vec!["배 주세요.".into(), "4시에 갈게요.".into()], 1));
    }

    #[test]
    fn an_answer_to_an_old_question_is_dropped() {
        let mut segments = segments(&["음 네.", "가요."]);
        let question = questions(&segments, 1000).pop().unwrap();
        segments[0].text = "음 아니요.".to_owned();
        let before = segments.clone();
        assert_eq!(settle(&mut segments, &question, "네. 가요.", &[], Rules::ALL), None);
        assert_eq!(segments, before);
    }

    #[test]
    fn long_text_is_asked_in_parts() {
        let segments = segments(&["가나다라마바사", "아자차카", "파하", "너무 길어서 물을 수 없는 구간", "끝"]);
        let texts: Vec<String> = questions(&segments, 13).into_iter().map(|q| q.text).collect();
        assert_eq!(texts, ["가나다라마바사 아자차카", "파하", "끝"]);
    }

    #[test]
    fn a_segment_kept_as_said_is_not_asked() {
        let mut segments = segments(&["음 네.", "어 가요."]);
        crate::state::refine_all(&mut segments, Rules::ALL);
        segments[1].use_said(true);
        assert_eq!(questions(&segments, 100).into_iter().map(|q| q.text).collect::<Vec<_>>(), ["음 네."]);
    }
}
