//! 구간의 글을 화면에 보여 줄 모습으로 만든다. 다듬은 글과 말한 그대로의 글을 오가고, 문단에 이름과 사이를 정한다.

use std::{borrow::Cow, collections::HashSet};

use crate::{
    prose,
    refine::{Edit, Kind},
    speaker::Cast,
    state::{Segment, SegmentState},
    words::{Token, stem, tokens},
};

/// 다듬기 전의 글로 되돌린 구간. 고친 곳이 없으면 그대로다.
pub fn as_said(segment: &Segment) -> Cow<'_, Segment> {
    match &segment.said {
        Some(said) => Cow::Owned(Segment { text: said.text.clone(), words: said.words.clone(), ..segment.clone() }),
        None => Cow::Borrowed(segment),
    }
}

/// 구간의 `run`번째 조각. `as_it_was`면 말한 그대로의 글이고, 글 다듬기가 뺀 말에 줄을 긋는다. 말한 그대로 쓰기로 한 구간은
/// 뺀 말이 없으므로 긋지 않는다.
pub fn part_text(segment: &Segment, cast: &Cast, run: usize, as_it_was: bool) -> Vec<Token> {
    let shown = if as_it_was { as_said(segment) } else { Cow::Borrowed(segment) };
    let mut runs = prose::runs(&shown, cast);
    if run >= runs.len() {
        return Vec::new();
    }
    let said = segment.said.as_ref().filter(|said| as_it_was && !said.kept);
    // 조각이 시작하는 자리는 앞 조각부터 차례로 찾는다. 되풀이한 말이 있으면 글만으로는 어느 것인지 알 수 없다.
    let place = said.and_then(|said| {
        runs[..=run].iter().try_fold(0..0, |before, (_, text)| {
            let start = before.end + said.text[before.end..].find(text.as_str())?;
            Some(start..start + text.len())
        })
    });
    let text = runs.swap_remove(run).1;
    let struck: Vec<_> = said.zip(place).map_or_else(Vec::new, |(said, place)| {
        let within = |edit: &&Edit| is_removed(edit.kind) && edit.start < place.end && edit.end > place.start;
        let range = |edit: &Edit| edit.start.max(place.start) - place.start..edit.end.min(place.end) - place.start;
        said.edits.iter().filter(within).map(range).collect()
    });
    tokens(&text, &struck)
}

/// 글 다듬기가 뺀 낱말. 다듬지 않았으면 `None`.
pub fn removed_words(segment: &Segment) -> Option<Vec<String>> {
    let said = segment.said.as_ref()?;
    let removed = said.edits.iter().filter(|edit| is_removed(edit.kind));
    let words = removed.flat_map(|edit| tokens(&said.text[edit.start..edit.end], &[]));
    Some(words.map(|word| stem(&word.text).to_owned()).collect())
}

/// 말을 뺀 것인지 여부. 아니면 표기나 줄을 바꾼 것이다.
pub fn is_removed(kind: Kind) -> bool {
    matches!(kind, Kind::Filler | Kind::Repeat | Kind::Repair)
}

/// 글을 뺀 문단의 구성. 글은 조각마다 따로 읽으므로 중간 결과가 바뀌어도 문단을 다시 만들지 않는다.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    /// 첫 조각.
    pub key: (i32, usize),
    /// 이름을 보여 줄 화자. 앞 문단과 같은 사람이면 보여 주지 않는다.
    pub speaker: Option<i32>,
    /// 앞 문단에 바짝 붙일지 여부.
    pub close: bool,
    /// 구간의 번호와 그 구간 안에서 몇 번째 조각인지.
    pub parts: Vec<(i32, usize)>,
}

/// 구간들을 문단으로 묶는다.
pub fn outline(segments: &[&Segment], cast: &Cast, as_it_was: bool) -> Vec<Outline> {
    let shown = |segment: &&'_ Segment| if as_it_was { as_said(segment).into_owned() } else { (*segment).clone() };
    let segments: Vec<_> = segments.iter().map(shown).collect();
    // 글 다듬기가 앞 구간과 줄을 나눈 구간.
    let broken: HashSet<_> = segments.iter().filter(|s| s.text.starts_with('\n')).map(|s| s.id).collect();
    let mut before = None;
    let outline = |paragraph: prose::Paragraph| {
        let parts: Vec<_> = paragraph.parts.iter().map(|part| (part.segment, part.run)).collect();
        let speaker = paragraph.speaker.filter(|&speaker| before != Some(speaker));
        before = paragraph.speaker;
        let (id, run) = parts[0];
        // 빈 줄 없이 나눈 줄은 목록처럼 이어진 글이다.
        let close = !paragraph.blank && run == 0 && broken.contains(&id);
        Outline { key: parts[0], speaker, close, parts }
    };
    prose::paragraphs(&segments, cast).into_iter().map(outline).collect()
}

/// 글 다듬기가 고친 곳의 수. 말한 그대로 쓰기로 한 구간은 세지 않는다.
pub fn edit_count<'a>(segments: impl IntoIterator<Item = &'a Segment>) -> usize {
    let said = segments.into_iter().filter_map(|segment| segment.said.as_ref());
    said.filter(|said| !said.kept).map(|said| said.edits.len()).sum()
}

/// 확정된 글이 있는 구간의 음성 길이와 전사 시간의 합(ms).
pub fn totals<'a>(segments: impl IntoIterator<Item = &'a Segment>) -> (u64, u64) {
    let done = segments.into_iter().filter(|s| s.state == SegmentState::Done);
    done.fold((0, 0), |(audio, wall), s| (audio + s.audio_ms, wall + s.wall_ms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        refine::{Rules, refine},
        speaker::{SpeakerTurn, Word},
        words::concat,
    };

    /// 줄이 그어진 말은 대괄호로 묶어 적는다.
    fn marked(tokens: &[Token]) -> String {
        let mark = |same: &[Token]| {
            let text = concat(same);
            if same[0].struck { format!("[{}] ", text.trim_end()) } else { text }
        };
        tokens.chunk_by(|a, b| a.struck == b.struck).map(mark).collect()
    }

    fn refined(said: &str, words: &[Word], turns: &[SpeakerTurn]) -> Segment {
        let mut segment = Segment {
            state: SegmentState::Done,
            text: said.to_owned(),
            words: words.to_vec(),
            turns: turns.to_vec(),
            ..Segment::default()
        };
        segment.set_refined(refine(said, words, Some("ko"), Rules::ALL));
        segment
    }

    #[test]
    fn what_was_taken_out_is_struck_in_place() {
        let segment = refined("음, 내일 제가 제가 갈게요.", &[], &[]);
        let text = |as_it_was| marked(&part_text(&segment, &Cast::default(), 0, as_it_was));
        assert_eq!(text(false), "내일 제가 갈게요.");
        assert_eq!(text(true), "[음,] 내일 [제가] 제가 갈게요.");
        assert_eq!(removed_words(&segment), Some(vec!["음".to_owned(), "제가".to_owned()]));
    }

    #[test]
    fn only_the_edits_in_use_are_counted() {
        let (mut first, second) = (refined("음, 내일 제가 제가 갈게요.", &[], &[]), refined("음, 네.", &[], &[]));
        let plain = refined("좋아요.", &[], &[]);
        assert_eq!(edit_count([&first, &second, &plain]), 3);
        first.said.as_mut().unwrap().kept = true;
        assert_eq!(edit_count([&first, &second, &plain]), 1);
        assert_eq!(edit_count([&first, &plain]), 0);
    }

    #[test]
    fn a_segment_used_as_said_has_nothing_struck() {
        let said = "내일 세 시, 아니 네 시에 만나요.";
        let mut segment = refined(said, &[], &[]);
        let text = |segment: &Segment, as_it_was| marked(&part_text(segment, &Cast::default(), 0, as_it_was));
        let (before, struck) = (text(&segment, false), text(&segment, true));
        assert!(struck.contains('['), "{struck}");

        segment.use_said(true);
        assert_eq!((text(&segment, false), text(&segment, true)), (said.to_owned(), said.to_owned()));

        segment.use_said(false);
        assert_eq!((text(&segment, false), text(&segment, true)), (before, struck));
    }

    #[test]
    fn each_speaker_keeps_what_they_said() {
        let word = |text: &str, i: i64| Word { text: text.to_owned(), start_ms: i * 1000, end_ms: i * 1000 + 900 };
        let words = [word("음,", 0), word("네.", 1), word("음,", 2), word("좋아요.", 3)];
        let turn = |speaker, i: i64| SpeakerTurn { speaker, start_ms: i * 1000, end_ms: i * 1000 + 1900 };
        let segment = refined("음, 네. 음, 좋아요.", &words, &[turn(1, 0), turn(2, 2)]);
        let cast = Cast::of([&segment]);
        let part = |run, as_it_was| marked(&part_text(&segment, &cast, run, as_it_was));
        assert_eq!((part(0, false), part(1, false)), ("네.".to_owned(), "좋아요.".to_owned()));
        assert_eq!((part(0, true), part(1, true)), ("[음,] 네.".to_owned(), "[음,] 좋아요.".to_owned()));
    }
}
