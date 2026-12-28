//! 받아쓰기의 기록과 사용량.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    import::Origin,
    prose,
    speaker::{self, Cast, SpeakerTurn},
    state::{Segment, SegmentState},
};

/// 목록에 보여 주는 글의 길이.
const PREVIEW_CHARS: usize = 160;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// 사용량을 보여 주는 날의 수.
pub const DAYS: usize = 14;

/// 어디에서 받아썼는지.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    #[default]
    App,
    Keyboard,
}

/// 받아쓰기 한 번. 이어서 말한 글은 같은 기록에 붙는다.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// 시작한 시각(epoch ms). 기록을 가리키는 번호로도 쓴다.
    pub id: u64,
    pub source: Source,
    /// 화자 번호와 사용자가 붙인 이름.
    pub names: Vec<(i32, String)>,
    /// 음성 파일을 받아쓴 기록이면 그 파일.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<Origin>,
    /// 함께 둔 소리의 길이. 소리가 없으면 0이다. 소리 파일이 정하는 값이라 기록 파일에는 적지 않는다.
    pub tape_ms: u64,
    pub segments: Vec<Segment>,
}

impl Record {
    /// 마지막으로 말을 마친 시각(epoch ms). 두는 기간은 이때부터 센다. 음성 파일을 받아쓴 기록이면 받아쓰기 시작한 때다.
    pub fn spoken_at(&self) -> u64 {
        if self.file.is_some() {
            return self.id;
        }
        self.segments.iter().map(|segment| segment.started_at + segment.audio_ms).fold(self.id, u64::max)
    }

    /// 받아쓰기를 마친 뒤 구간마다 다시 구한 화자를 넣는다. 번호는 지금 보이는 사람과 맞춘다. 바꾸지 않았으면 false.
    ///
    /// 사용자가 이름을 붙인 화자가 다시 구한 결과에 없으면 이름을 잃게 되므로 하나도 넣지 않는다.
    pub fn look_again(&mut self, found: Vec<(i32, Vec<SpeakerTurn>)>) -> bool {
        let place = |id: i32| self.segments.iter().position(|segment| segment.id == id);
        let (places, mut turns): (Vec<usize>, Vec<_>) =
            found.into_iter().filter_map(|(id, turns)| Some((place(id)?, turns))).unzip();
        let speakers = |turns: &[SpeakerTurn]| turns.iter().map(|turn| turn.speaker).collect::<BTreeSet<i32>>();
        let before: Vec<&[SpeakerTurn]> = places.iter().map(|&index| &self.segments[index].turns[..]).collect();
        let known = speakers(&before.concat());
        let named: Vec<i32> = self.names.iter().map(|(speaker, _)| *speaker).filter(|s| known.contains(s)).collect();
        let used = self.segments.iter().flat_map(|segment| &segment.turns).map(|turn| turn.speaker).max().unwrap_or(0);
        speaker::renumber(&before, &mut turns, &named, used);
        let left = speakers(&turns.concat());
        if left.is_empty() || !named.iter().all(|speaker| left.contains(speaker)) {
            return false;
        }
        let mut changed = false;
        for (index, turns) in places.into_iter().zip(turns) {
            let segment = &mut self.segments[index];
            // 다시 구하니 아무도 없는 구간은 그대로 둔다. 없어진 화자의 것이면 앞 문단의 화자를 따르게 비운다.
            let stays = turns.is_empty() && speakers(&segment.turns).is_subset(&left);
            if !stays && segment.turns != turns {
                segment.turns = turns;
                changed = true;
            }
        }
        changed
    }

    pub fn summary(&self) -> Summary {
        let cast = Cast::of(&self.segments);
        let text = prose::paragraphs(&self.segments, &cast).iter().map(|p| p.text()).collect::<Vec<_>>().join(" ");
        Summary {
            id: self.id,
            spoken_at: self.spoken_at(),
            source: self.source,
            preview: text.chars().take(PREVIEW_CHARS).collect(),
            chars: text.chars().filter(|c| !c.is_whitespace()).count(),
            audio_ms: total(&self.segments, |s| s.audio_ms),
            wall_ms: total(&self.segments, |s| s.wall_ms),
            speakers: cast.len(),
            file: self.file.is_some(),
        }
    }
}

fn total(segments: &[Segment], value: fn(&Segment) -> u64) -> u64 {
    segments.iter().filter(|s| s.state == SegmentState::Done).map(value).sum()
}

/// 화자의 이름. 사용자가 붙이지 않았으면 번호로 부른다.
pub fn speaker_name(names: &[(i32, String)], speaker: i32) -> String {
    let given = names.iter().find(|(number, _)| *number == speaker).map(|(_, name)| name.clone());
    given.unwrap_or_else(|| format!("화자 {speaker}"))
}

/// 목록에 보여 주는 기록.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Summary {
    pub id: u64,
    /// 마지막으로 말을 마친 시각(epoch ms).
    pub spoken_at: u64,
    pub source: Source,
    pub preview: String,
    /// 공백을 뺀 글자의 수.
    pub chars: usize,
    pub audio_ms: u64,
    pub wall_ms: u64,
    /// 구분한 화자의 수. 한 명이면 0.
    pub speakers: usize,
    /// 음성 파일을 받아쓴 기록인지 여부.
    pub file: bool,
}

/// 기록을 이 기기에 두는 기간.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Keep {
    #[default]
    Forever,
    Month,
    Week,
    Day,
    Never,
}

/// "녹음도 저장" 아래에 적는 글. `keep`은 지금의 두는 기간이다.
pub fn describe_tape(keep: Keep) -> &'static str {
    match keep {
        Keep::Never => "기록을 남기지 않으면 녹음도 남지 않습니다",
        _ => "앱에서 말한 소리를 저장합니다. 다른 사람의 목소리도 이 기기에 남습니다",
    }
}

impl Keep {
    pub const ALL: [Self; 5] = [Self::Forever, Self::Month, Self::Week, Self::Day, Self::Never];

    pub fn label(self) -> &'static str {
        match self {
            Self::Forever => "계속",
            Self::Month => "30일",
            Self::Week => "7일",
            Self::Day => "24시간",
            Self::Never => "남기지 않음",
        }
    }

    /// `at`에 마지막으로 말한 기록을 `now`에 지워야 하는지 여부(epoch ms).
    pub fn expired(self, at: u64, now: u64) -> bool {
        let days = match self {
            Self::Forever => return false,
            Self::Month => 30,
            Self::Week => 7,
            Self::Day => 1,
            Self::Never => 0,
        };
        now.saturating_sub(at) >= days * DAY_MS
    }

    /// 두는 기간을 이것으로 바꾸기 전에 묻는 말. 제목과 설명이고, 지워지는 것이 없으면 물을 것도 없다. `learned`는 배운 낱말이
    /// 있는지 여부. 기록을 아직 읽고 있으면 `records`가 `None`이고, 지워지는 것이 있다고 본다.
    pub fn asking(self, records: Option<&[Summary]>, learned: bool, now: u64) -> Option<(String, String)> {
        let count = records.map_or(usize::from(self != Self::Forever), |records| {
            records.iter().filter(|record| self.expired(record.spoken_at, now)).count()
        });
        let words = self == Self::Never && learned;
        let what = match (self, count, words) {
            (_, 0, false) => return None,
            (_, 0, true) => "음성 키보드가 제안하려고 배운 낱말을 모두".to_owned(),
            (Self::Never, _, true) => "지금까지의 기록과 녹음, 배운 낱말을 모두".to_owned(),
            (Self::Never, _, false) => "지금까지의 기록과 녹음을 모두".to_owned(),
            _ => format!("{}이 지난 기록과 녹음을", self.label()),
        };
        let title = if count == 0 {
            "배운 낱말을 지울까요?".to_owned()
        } else if records.is_none() {
            "지난 기록을 지울까요?".to_owned()
        } else {
            format!("기록 {count}개를 지울까요?")
        };
        Some((title, format!("{what} 지웁니다. 되돌릴 수 없습니다.")))
    }
}

/// 받아쓰기 한 번의 사용량. 기록을 지워도 남고 글은 들어 있지 않다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    /// 시작한 시각(epoch ms).
    pub at: u64,
    pub audio_ms: u64,
    pub wall_ms: u64,
    pub chars: usize,
}

impl From<&Summary> for Usage {
    fn from(summary: &Summary) -> Self {
        let &Summary { id: at, audio_ms, wall_ms, chars, .. } = summary;
        Self { at, audio_ms, wall_ms, chars }
    }
}

/// 화면에 보여 줄 필요가 없는 오래된 사용량인지 여부.
pub fn outdated(usage: &Usage, now: u64) -> bool {
    now.saturating_sub(usage.at) > (DAYS as u64 + 1) * DAY_MS
}

/// 지난 7일의 사용량과 하루씩 나눈 받아쓴 시간.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Week {
    /// 하루에 받아쓴 시간(ms). 끝이 오늘이다.
    pub days: [u64; DAYS],
    pub audio_ms: u64,
    pub wall_ms: u64,
    pub chars: usize,
}

impl Week {
    /// `day`는 epoch ms를 이 기기의 시간대에서 센 날의 번호로 바꾸고, `today`는 오늘의 번호다.
    pub fn of(usages: &[Usage], today: i64, day: impl Fn(u64) -> i64) -> Self {
        let mut week = Self::default();
        for usage in usages {
            let Some(ago) = usize::try_from(today - day(usage.at)).ok().filter(|&ago| ago < DAYS) else { continue };
            week.days[DAYS - 1 - ago] += usage.audio_ms;
            if ago < 7 {
                week.audio_ms += usage.audio_ms;
                week.wall_ms += usage.wall_ms;
                week.chars += usage.chars;
            }
        }
        week
    }

    /// 1분에 말한 글자의 수.
    pub fn chars_per_minute(&self) -> usize {
        (self.chars as u64 * 60_000).checked_div(self.audio_ms).unwrap_or(0) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 구간마다 한 사람이 말한 기록과, 그렇게 다시 구한 결과.
    fn alone(speakers: &[i32]) -> Record {
        let segments = found(speakers).into_iter().map(|(id, turns)| Segment { id, turns, ..Segment::default() });
        Record { segments: segments.collect(), ..Record::default() }
    }

    fn found(speakers: &[i32]) -> Vec<(i32, Vec<SpeakerTurn>)> {
        let turns = |&speaker: &i32| vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 }];
        (0..).zip(speakers.iter().map(turns)).collect()
    }

    fn speakers(record: &Record) -> Vec<Option<i32>> {
        record.segments.iter().map(|segment| segment.turns.first().map(|turn| turn.speaker)).collect()
    }

    #[test]
    fn a_second_look_joins_and_splits_people_and_keeps_their_numbers() {
        // 3번은 1번과 같은 사람이고, 2번은 두 사람이다. 다시 구한 번호는 다른 순서로 매겨졌다.
        let mut record = alone(&[1, 2, 3, 1, 2, 2]);
        assert!(record.look_again(found(&[2, 1, 2, 2, 1, 3])));
        assert_eq!(speakers(&record), [1, 2, 1, 1, 2, 4].map(Some));
        // 같은 결과를 다시 받으면 바뀌는 것이 없고, 결과에 없는 구간과 지운 구간은 건너뛴다.
        let before = record.clone();
        assert!(!record.look_again(found(&[2, 1, 2, 2, 1, 3])));
        let turn = |speaker| vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 }];
        assert!(!record.look_again(vec![(3, turn(1)), (90, turn(2))]));
        assert!(!record.look_again(Vec::new()));
        assert_eq!(record, before);
    }

    #[test]
    fn a_second_look_that_loses_a_named_speaker_is_not_used() {
        // 다시 구하니 1번과 3번이 한 사람이다.
        let mut record = alone(&[1, 2, 3, 1, 2]);
        record.names = vec![(1, "민지".to_owned()), (3, "지수".to_owned())];
        let kept = record.clone();
        assert!(!record.look_again(found(&[1, 2, 1, 1, 2])));
        assert_eq!(record, kept);
        // 한 사람에게만 이름을 붙였으면 그 이름이 남는다.
        record.names.remove(0);
        assert!(record.look_again(found(&[1, 2, 1, 1, 2])));
        assert_eq!(speakers(&record), [3, 2, 3, 3, 2].map(Some));
    }

    #[test]
    fn a_segment_nobody_was_found_in_keeps_its_speaker() {
        let mut record = alone(&[1, 2, 3, 2, 1]);
        let mut look = found(&[1, 2, 1, 2, 1]);
        (look[1].1, look[2].1) = (Vec::new(), Vec::new());
        assert!(record.look_again(look));
        // 3번은 없어졌으므로 앞사람을 따른다.
        assert_eq!(speakers(&record), [Some(1), Some(2), None, Some(2), Some(1)]);
    }

    #[test]
    fn a_shorter_time_asks_only_when_something_is_deleted() {
        let now = 100 * DAY_MS;
        let records = [1, 5, 20].map(|days| Summary { spoken_at: now - days * DAY_MS, ..Summary::default() });
        let ask = |keep: Keep, learned| keep.asking(Some(&records), learned, now);
        assert_eq!(ask(Keep::Forever, true), None);
        assert_eq!(ask(Keep::Month, true), None);
        let (title, text) = ask(Keep::Week, true).unwrap();
        assert_eq!(
            (title.as_str(), text.as_str()),
            ("기록 1개를 지울까요?", "7일이 지난 기록과 녹음을 지웁니다. 되돌릴 수 없습니다.")
        );
        assert_eq!(ask(Keep::Day, false).unwrap().0, "기록 3개를 지울까요?");
        let (title, text) = ask(Keep::Never, true).unwrap();
        assert!(title == "기록 3개를 지울까요?" && text.contains("배운 낱말"));
        assert!(!ask(Keep::Never, false).unwrap().1.contains("배운 낱말"));
        // 몇 개인지 아직 모르면 묻기부터 한다.
        assert_eq!(Keep::Forever.asking(None, true, now), None);
        let (title, text) = Keep::Week.asking(None, true, now).unwrap();
        assert_eq!(
            (title.as_str(), text.as_str()),
            ("지난 기록을 지울까요?", "7일이 지난 기록과 녹음을 지웁니다. 되돌릴 수 없습니다.")
        );
        // 기록이 없어도 배운 낱말은 지워진다.
        assert_eq!(Keep::Never.asking(Some(&[]), true, now).unwrap().0, "배운 낱말을 지울까요?");
        assert_eq!(Keep::Never.asking(Some(&[]), false, now), None);
    }
    use crate::speaker::{SpeakerTurn, Word};

    fn segment(id: i32, state: SegmentState, text: &str) -> Segment {
        Segment { id, state, text: text.to_owned(), audio_ms: 2000, wall_ms: 100, ..Segment::default() }
    }

    #[test]
    fn a_summary_counts_only_what_was_transcribed() {
        let segments = vec![
            segment(0, SegmentState::Done, "안녕 하세요."),
            segment(1, SegmentState::Empty, ""),
            segment(2, SegmentState::Failed, ""),
            segment(3, SegmentState::Done, "네."),
        ];
        let summary = Record { id: 7, segments, ..Record::default() }.summary();
        assert_eq!((summary.preview.as_str(), summary.chars), ("안녕 하세요. 네.", 8));
        assert_eq!((summary.audio_ms, summary.wall_ms, summary.speakers), (4000, 200, 0));
        let long = vec![segment(0, SegmentState::Done, &"가 ".repeat(200))];
        assert_eq!(Record { segments: long, ..Record::default() }.summary().preview.chars().count(), PREVIEW_CHARS);
    }

    #[test]
    fn saved_values_are_read_even_if_their_fields_differ() {
        let saved = r#"{"id":7,"source":"keyboard","names":[[2,"민지"]],"segments":[{"id":3,"state":"done",
            "text":"네.","audio_ms":900,"wall_ms":40,"note":null,"started_at":8,
            "words":[{"text":"네.","start_ms":10,"end_ms":300}],"aligning":false,
            "turns":[{"speaker":2,"start_ms":0,"end_ms":800}],"labeling":false}]}"#;
        let expected = Record {
            id: 7,
            source: Source::Keyboard,
            names: vec![(2, "민지".to_owned())],
            file: None,
            tape_ms: 0,
            segments: vec![Segment {
                id: 3,
                state: SegmentState::Done,
                text: "네.".to_owned(),
                audio_ms: 900,
                wall_ms: 40,
                started_at: 8,
                words: vec![Word { text: "네.".to_owned(), start_ms: 10, end_ms: 300 }],
                turns: vec![SpeakerTurn { speaker: 2, start_ms: 0, end_ms: 800 }],
                ..Segment::default()
            }],
        };
        assert_eq!(serde_json::from_str::<Record>(saved).unwrap(), expected);
        let usage = r#"{"at":7,"audio_ms":900,"wall_ms":40,"chars":2}"#;
        assert_eq!(
            serde_json::from_str::<Usage>(usage).unwrap(),
            Usage { at: 7, audio_ms: 900, wall_ms: 40, chars: 2 }
        );

        let other = r#"{"id":7,"new":1,"segments":[{"id":3,"state":"done","text":"네.","new":1,
            "words":[{"text":"네.","new":1}],"turns":[{"speaker":2,"new":1}]}]}"#;
        let read = serde_json::from_str::<Record>(other).unwrap();
        assert_eq!((read.id, read.segments[0].text.as_str(), read.segments[0].turns[0].speaker), (7, "네.", 2));
        assert_eq!(serde_json::from_str::<Usage>(r#"{"at":7,"new":1}"#).unwrap(), Usage { at: 7, ..Usage::default() });
    }

    #[test]
    fn a_speaker_has_a_number_until_it_is_named() {
        let names = [(2, "민지".to_owned())];
        assert_eq!([1, 2].map(|speaker| speaker_name(&names, speaker)), ["화자 1", "민지"]);
    }

    #[test]
    fn records_expire_after_their_period() {
        let now = 40 * DAY_MS;
        let kept = |keep: Keep| [0, 9, 35, 39].map(|day| !keep.expired(day * DAY_MS + 1, now));
        assert_eq!(kept(Keep::Forever), [true; 4]);
        assert_eq!(kept(Keep::Month), [false, false, true, true]);
        assert_eq!(kept(Keep::Week), [false, false, true, true]);
        assert_eq!(kept(Keep::Day), [false, false, false, true]);
        assert_eq!(kept(Keep::Never), [false; 4]);
    }

    #[test]
    fn a_week_adds_up_the_last_seven_days() {
        let usage = |day: u64, audio_ms| Usage { at: day * DAY_MS, audio_ms, wall_ms: 10, chars: 100 };
        let usages =
            [usage(100, 60_000), usage(100, 60_000), usage(94, 30_000), usage(93, 5), usage(87, 7), usage(86, 9)];
        let week = Week::of(&usages, 100, |at| (at / DAY_MS) as i64);
        assert_eq!((week.days[13], week.days[7], week.days[6], week.days[0]), (120_000, 30_000, 5, 7));
        assert_eq!((week.audio_ms, week.wall_ms, week.chars), (150_000, 30, 300));
        assert_eq!(week.chars_per_minute(), 120);
        assert_eq!(Week::default().chars_per_minute(), 0);
        assert!(outdated(&usage(84, 1), 100 * DAY_MS) && !outdated(&usage(87, 1), 100 * DAY_MS));
    }
}
