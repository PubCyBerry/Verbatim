//! 구간의 글을 이어 읽는 문단으로 묶는다.

use crate::{
    speaker::{self, Cast, SpeakerRun},
    state::{Segment, SegmentState},
    text,
};

/// 말이 이만큼 끊기면 다음 구간부터 새 문단이다. VAD는 이보다 짧은 쉼에서도 구간을 나눈다.
const BREAK_MS: u64 = 3_000;

/// 문단이 이보다 길면 문장이 끝나는 곳에서 새 문단을 시작한다.
const LONG_CHARS: usize = 240;

/// 이어 읽는 글 한 덩어리.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    /// 화자가 한 명이면 `None`.
    pub speaker: Option<i32>,
    pub parts: Vec<Part>,
    /// 앞 문단과의 사이에 빈 줄을 둘지 여부.
    pub blank: bool,
}

/// 문단에 들어가는 글 조각. 구간 안에서 화자가 바뀌면 구간 하나가 여러 조각이 된다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub segment: i32,
    /// 구간 안에서 몇 번째 조각인지.
    pub run: usize,
    pub text: String,
}

impl Paragraph {
    pub fn text(&self) -> String {
        text::join(self.parts.iter().map(|part| part.text.as_str()))
    }
}

/// 글이 없거나 전사에 실패한 구간은 뺀다. 아직 말하는 중인 구간은 글이 없어도 자리를 만든다.
pub fn paragraphs<'a>(segments: impl IntoIterator<Item = &'a Segment>, cast: &Cast) -> Vec<Paragraph> {
    let mut paragraphs: Vec<Paragraph> = Vec::new();
    let mut spoken_until = 0;
    // 마지막 문단의 글. 조각을 더할 때마다 처음부터 이으면 끝나지 않는 문단에서 걸리는 시간이 글의 길이의 제곱으로 늘어난다.
    let mut whole = Whole::default();
    for segment in segments {
        let blank = !segment.pending() && segment.text.trim().is_empty();
        if blank || matches!(segment.state, SegmentState::Empty | SegmentState::Failed) {
            continue;
        }
        let paused = segment.started_at.saturating_sub(spoken_until) >= BREAK_MS;
        spoken_until = segment.started_at + segment.audio_ms;
        for (run, (speaker, text)) in runs(segment, cast).into_iter().enumerate() {
            let last = paragraphs.last();
            // 끝내 화자를 정하지 못한 글은 앞 문단의 화자가 이어 말한 것으로 본다. 아직 구하는 중이면 문단을 나눠 둔다.
            let waiting = segment.pending() || segment.labeling;
            let speaker = speaker.or_else(|| last.filter(|_| !waiting).and_then(|p| p.speaker));
            let part = Part { segment: segment.id, run, text };
            // 자동 포맷이 줄을 나눈 구간은 새 문단이다.
            let broken = run == 0 && segment.text.starts_with('\n');
            let joined =
                |p: &&mut Paragraph| p.speaker == speaker && !(run == 0 && paused) && !broken && !whole.ended();
            let text = part.text.clone();
            match paragraphs.last_mut().filter(joined) {
                Some(paragraph) => paragraph.parts.push(part),
                None => {
                    let blank = run == 0 && segment.text.starts_with("\n\n");
                    paragraphs.push(Paragraph { speaker, parts: vec![part], blank });
                    whole = Whole::default();
                }
            }
            whole.append(&text);
        }
    }
    paragraphs
}

/// 화자가 바뀌는 곳에서 나눈 글. 화자를 보여 주지 않으면 하나로 둔다.
pub fn runs(segment: &Segment, cast: &Cast) -> Vec<(Option<i32>, String)> {
    // 맨 앞의 줄바꿈은 새 문단이라는 표시다. 글에 남기면 문단의 위에 빈 줄이 생긴다.
    let text = segment.text.trim_start_matches('\n');
    if cast.turns(&segment.turns).is_empty() {
        return vec![(None, text.to_owned())];
    }
    speaker_runs(segment, cast).into_iter().map(|run| (Some(run.speaker), run.text)).collect()
}

/// 화자가 바뀌는 곳에서 나눈 글과 그 단어들. 화자를 보여 주지 않으면 비어 있다.
pub(crate) fn speaker_runs(segment: &Segment, cast: &Cast) -> Vec<SpeakerRun> {
    speaker::split(segment.text.trim_start_matches('\n'), &segment.words, &cast.turns(&segment.turns))
}

/// 문단 하나의 글을 이어 가며 글자의 수를 센다.
#[derive(Default)]
struct Whole {
    text: String,
    chars: usize,
}

impl Whole {
    fn append(&mut self, piece: &str) {
        let before = self.text.len();
        text::append(&mut self.text, piece);
        self.chars += self.text[before..].chars().count();
    }

    /// 충분히 길고 문장이 끝났는지 여부.
    fn ended(&self) -> bool {
        self.chars >= LONG_CHARS && self.text.ends_with(['.', '?', '!', '。', '？', '！'])
    }
}

/// 구간을 모두 이은 글. 문단은 줄을 바꿔 나누고, 화자가 여러 명이면 문단 앞에 이름을 적는다.
pub fn full_text(segments: &[Segment], cast: &Cast, name: impl Fn(i32) -> String) -> String {
    let line = |p: &Paragraph| match p.speaker {
        Some(speaker) => format!("{}: {}", name(speaker), p.text()),
        None => p.text(),
    };
    let mut text = String::new();
    for paragraph in paragraphs(segments, cast) {
        let line = line(&paragraph);
        if !line.is_empty() {
            if !text.is_empty() {
                text += if paragraph.blank { "\n\n" } else { "\n" };
            }
            text += &line;
        }
    }
    text
}

/// 다른 앱으로 보내는 글. 맨 위에 `head`를 적고, 화자가 여러 명이면 이름과 글의 줄을 나눈다. 메신저에서도 누구의 말인지 쉽게 찾는다.
pub fn letter(head: &str, segments: &[Segment], cast: &Cast, name: impl Fn(i32) -> String) -> String {
    let mut text = head.to_owned();
    for (i, paragraph) in paragraphs(segments, cast).iter().filter(|p| !p.text().is_empty()).enumerate() {
        text += if i == 0 || paragraph.blank || paragraph.speaker.is_some() { "\n\n" } else { "\n" };
        if let Some(speaker) = paragraph.speaker {
            text += &name(speaker);
            text.push('\n');
        }
        text += &paragraph.text();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speaker::SpeakerTurn;

    /// 조각마다 이어 간 글은 한꺼번에 이은 글과 같다.
    #[test]
    fn a_paragraph_ends_where_its_whole_text_does() {
        let pieces =
            ["회의를 시작하겠습니다.", " 네", "", "\n- 우유", "今日は。", "OK!", "(", "참고)", "\n\n끝", "3.", "那么"];
        let mut seed = 7_u64;
        for _ in 0..300 {
            let list: Vec<_> = (0..120)
                .map(|i| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    (i * 10, 9, pieces[(seed >> 33) as usize % pieces.len()], &[][..])
                })
                .collect();
            let (mut whole, list) = (Whole::default(), segments(&list));
            for (i, paragraph) in paragraphs(&list, &Cast::default()).iter().enumerate() {
                // 쉼도 화자도 없으므로 줄을 바꿨거나 앞 문단이 끝났을 때만 새로 시작한다.
                let broken = list[paragraph.parts[0].segment as usize].text.starts_with('\n');
                assert!(i == 0 || broken || whole.ended(), "{paragraph:?}");
                whole = Whole::default();
                for (i, part) in paragraph.parts.iter().enumerate() {
                    assert!(i == 0 || !whole.ended(), "{paragraph:?}");
                    whole.append(&part.text);
                }
                assert_eq!((&whole.text, whole.chars), (&paragraph.text(), paragraph.text().chars().count()));
            }
        }
    }

    /// (시작 시각, 길이, 글, 말한 화자)
    fn segments(list: &[(u64, u64, &str, &[i32])]) -> Vec<Segment> {
        let segment = |(id, &(started_at, audio_ms, text, speakers)): (usize, &(u64, u64, &str, &[i32]))| Segment {
            id: id as i32,
            state: SegmentState::Done,
            text: text.to_owned(),
            started_at,
            audio_ms,
            turns: speakers
                .iter()
                .map(|&speaker| SpeakerTurn { speaker, start_ms: 0, end_ms: audio_ms as i64 })
                .collect(),
            ..Segment::default()
        };
        list.iter().enumerate().map(segment).collect()
    }

    fn texts(list: &[(u64, u64, &str, &[i32])]) -> Vec<(Option<i32>, String)> {
        let segments = segments(list);
        paragraphs(&segments, &Cast::of(&segments)).iter().map(|p| (p.speaker, p.text())).collect()
    }

    #[test]
    fn a_letter_has_a_line_for_each_name() {
        let said = |id: i32, speaker: i32, text: &str| Segment {
            id,
            state: crate::state::SegmentState::Done,
            text: text.to_owned(),
            turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 3_000 }],
            ..Segment::default()
        };
        let two = [said(0, 1, "안녕하세요."), said(1, 2, "네, 반가워요."), said(2, 1, "시작할까요?")];
        let name = |speaker| if speaker == 1 { "민지".to_owned() } else { format!("화자 {speaker}") };
        assert_eq!(
            letter("12월 28일", &two, &Cast::of(&two), name),
            "12월 28일\n\n민지\n안녕하세요.\n\n화자 2\n네, 반가워요.\n\n민지\n시작할까요?"
        );
        // 혼자 말한 글에는 이름이 없다.
        let alone = [said(0, 1, "장 보기"), said(1, 1, "\n\n저녁에 전화하기")];
        assert_eq!(letter("12월 28일", &alone, &Cast::of(&alone), name), "12월 28일\n\n장 보기\n\n저녁에 전화하기");
    }

    #[test]
    fn one_person_talking_reads_as_one_paragraph_without_a_name() {
        let got = texts(&[(0, 4000, "안녕하세요.", &[1]), (4800, 3000, "반갑습니다.", &[1])]);
        assert_eq!(got, [(None, "안녕하세요. 반갑습니다.".to_owned())]);
    }

    #[test]
    fn a_line_break_before_the_text_only_starts_a_paragraph() {
        // 단어 타임스탬프가 없는 모델의 글.
        let minutes =
            [(0, 60_000, "살 것은", [1]), (60_000, 60_000, "\n1. 우유", [1]), (120_000, 60_000, "\n\n네.", [2])];
        let list: Vec<_> =
            minutes.iter().map(|(start, length, text, who)| (*start, *length, *text, &who[..])).collect();
        let segments = segments(&list);
        let paragraphs = paragraphs(&segments, &Cast::of(&segments));
        let parts: Vec<_> = paragraphs.iter().map(|p| (p.speaker, p.parts[0].text.as_str())).collect();
        assert_eq!(parts, [(Some(1), "살 것은"), (Some(1), "1. 우유"), (Some(2), "네.")]);
    }

    #[test]
    fn a_long_pause_starts_a_new_paragraph() {
        let got = texts(&[(0, 4000, "하나.", &[]), (7000, 3000, "둘.", &[]), (10_900, 1000, "셋.", &[])]);
        assert_eq!(got, [(None, "하나.".to_owned()), (None, "둘. 셋.".to_owned())]);
    }

    #[test]
    fn every_change_of_speaker_starts_a_new_paragraph() {
        let got = texts(&[
            (0, 4000, "회의는 세 시입니다.", &[1]),
            (4200, 3000, "네.", &[2]),
            (7400, 3000, "감사합니다.", &[2]),
            (10_600, 3000, "아직 모름", &[]),
        ]);
        assert_eq!(
            got,
            [(Some(1), "회의는 세 시입니다.".to_owned()), (Some(2), "네. 감사합니다. 아직 모름".to_owned())]
        );
    }

    #[test]
    fn text_stands_apart_until_its_speaker_is_known() {
        let mut list = segments(&[(0, 4000, "하나.", &[1]), (4000, 4000, "둘.", &[2]), (8000, 1000, "셋", &[])]);
        list[2].state = SegmentState::Listening;
        let speakers =
            |list: &[Segment]| paragraphs(list, &Cast::of(list)).iter().map(|p| p.speaker).collect::<Vec<_>>();
        assert_eq!(speakers(&list), [Some(1), Some(2), None]);
        list[2].state = SegmentState::Done;
        assert_eq!(speakers(&list), [Some(1), Some(2)]);
        // 화자가 한 명이면 나누지 않는다.
        (list[1].turns, list[2].state) = (list[0].turns.clone(), SegmentState::Listening);
        assert_eq!(speakers(&list), [None]);
    }

    #[test]
    fn a_long_paragraph_ends_with_its_sentence() {
        let long = format!("{}.", "가".repeat(LONG_CHARS));
        assert_eq!(texts(&[(0, 4000, &long, &[]), (4000, 1000, "다음", &[])]).len(), 2);
        assert_eq!(texts(&[(0, 4000, long.trim_end_matches('.'), &[]), (4000, 1000, "다음", &[])]).len(), 1);
    }

    #[test]
    fn empty_and_failed_segments_leave_no_trace() {
        let mut list = segments(&[(0, 1000, "", &[]), (1000, 1000, "", &[]), (2000, 1000, "글", &[])]);
        (list[0].state, list[1].state) = (SegmentState::Empty, SegmentState::Failed);
        let paragraphs = paragraphs(&list, &Cast::of(&list));
        assert_eq!(
            paragraphs,
            [Paragraph {
                speaker: None,
                parts: vec![Part { segment: 2, run: 0, text: "글".to_owned() }],
                blank: false
            }]
        );
    }

    #[test]
    fn a_list_across_segments_reads_line_by_line() {
        let list =
            segments(&[(0, 900, "할 일입니다.", &[]), (900, 900, "\n1. 청소", &[]), (1800, 900, "\n\n끝.", &[])]);
        assert_eq!(texts(&[(0, 900, "할 일입니다.", &[]), (900, 900, "\n1. 청소", &[])])[1].1, "1. 청소");
        assert_eq!(full_text(&list, &Cast::of(&list), |_| String::new()), "할 일입니다.\n1. 청소\n\n끝.");
    }

    #[test]
    fn a_segment_left_without_text_does_not_name_its_speaker() {
        let list = segments(&[(0, 4000, "하나.", &[1]), (4000, 900, "", &[2])]);
        assert_eq!(full_text(&list, &Cast::of(&list), |speaker| format!("화자 {speaker}")), "화자 1: 하나.");
    }

    #[test]
    fn the_full_text_names_the_speakers_only_when_there_are_several() {
        let name = |speaker| format!("화자 {speaker}");
        let one = segments(&[(0, 4000, "하나.", &[1])]);
        assert_eq!(full_text(&one, &Cast::of(&one), name), "하나.");
        let two = segments(&[(0, 4000, "하나.", &[1]), (4000, 4000, "둘.", &[2])]);
        assert_eq!(full_text(&two, &Cast::of(&two), name), "화자 1: 하나.\n화자 2: 둘.");
    }
}
