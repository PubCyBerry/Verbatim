//! 받아쓰기의 기록과 사용량.

use serde::{Deserialize, Serialize};

use crate::{
    catalog::Model,
    divide::Divided,
    import::Origin,
    moves::{HAND, Move},
    prose,
    say::{common, terms},
    speaker::{Cast, SpeakerTurn, renumber},
    state::{Segment, SegmentState},
    trim::Rest,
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
    /// 앱이 목소리를 알아보고 붙인 이름. 사용자가 붙인 것이 아니므로 [`Self::names`]에 넣지 않는다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guessed: Vec<(i32, String)>,
    /// 앱이 붙인 이름을 사용자가 지웠는지 여부. 그 뒤에는 앱이 이 기록에 이름을 더 붙이지 않는다.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unguessed: bool,
    /// 이 기록에서 얻은 지문을 가리키는 무작위 번호. 지문을 얻은 적이 없으면 `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk: Option<u64>,
    /// 사용자가 자기라고 표시한 화자. 합치면 [`Self::me`]가 따라간다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<i32>,
    /// 사용자가 화자를 바꾼 것. 한 차례대로다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<Move>,
    /// 사용자가 서로 다른 말이라고 한 모양들. 같은 말로 묶어 다시 묻지 않는다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub apart: Vec<Vec<String>>,
    /// 음성 파일을 받아쓴 기록이면 그 파일.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<Origin>,
    /// 받아쓴 음성 모델. 모르거나 목록에서 없어진 모델이면 `None`.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "crate::settings::model_or_none")]
    pub model: Option<Model>,
    /// 말이 끝난 것으로 본 때(epoch ms). 그 뒤에도 받아쓴 것이 있을 수 있다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<u64>,
    /// 화자를 다시 나눴으면 나누기 전의 화자.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub divided: Option<Box<Divided>>,
    /// 다시 나눈 화자를 사용자가 되돌렸는지 여부. 그 뒤에는 이어 말해도 앱이 저절로 나누지 않는다.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub undivided: bool,
    /// 말을 마친 뒤 앱이 저절로 화자를 다시 나누려고 기다리면, 지금까지 시작한 횟수.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owed: Option<u8>,
    /// 끝난 뒤의 것을 잘라 냈고 아직 되돌릴 수 있으면, 잘라 낸 것.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest: Option<Rest>,
    /// 함께 둔 소리의 길이. 소리가 없으면 0이다. 소리 파일이 정하는 값이라 기록 파일에는 적지 않는다.
    pub tape_ms: u64,
    /// 설정에서 녹음을 저장하지 않게 해 둔 채로 말하기 시작했는지 여부. 녹음이 없는 까닭을 알릴 때 쓴다.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub untaped: bool,
    pub segments: Vec<Segment>,
}

impl Record {
    /// 글이 없던 기록을 그 녹음으로 채우고 있거나, 채우려고 한 적이 있는지 여부.
    pub fn is_filled(&self) -> bool {
        self.file.as_ref().is_some_and(|file| file.again == Some(self.id))
    }

    /// 마지막으로 말을 마친 시각(epoch ms). 두는 기간은 이때부터 센다. 음성 파일을 받아쓴 기록이면 받아쓰기 시작한 때다. 녹음을 다시
    /// 받아쓴 기록이면 처음 말한 때이므로 앞의 기록과 함께 지워진다.
    pub fn spoken_at(&self) -> u64 {
        if self.file.as_ref().is_some_and(|file| file.again.is_none()) {
            return self.id;
        }
        self.segments.iter().map(|segment| segment.started_at + segment.audio_ms).fold(self.id, u64::max)
    }

    /// 같은 소리를 받아쓴 기록 `old`에서 사용자가 붙인 화자의 이름과, 자기라고 표시한 화자를 가져온다. 이미 붙인 이름이 있으면 그대로 둔다.
    ///
    /// 두 기록은 구간이 다르므로 소리에서의 자리로 견준다. 같은 사람인지는 [`renumber`]가 정하고, 짝이 없는 이름은 옮기지 않는다.
    pub fn take_names(&mut self, old: &Record) {
        let own = old.me().filter(|_| self.own.is_none());
        if !self.names.is_empty() || old.names.is_empty() && own.is_none() {
            return;
        }
        let before = old.turns();
        let new = self.turns();
        let named: Vec<i32> = old.names.iter().map(|(speaker, _)| *speaker).chain(own).collect();
        // 짝이 없는 화자는 이보다 큰 번호를 받는다.
        let used = before.iter().map(|turn| turn.speaker).chain(named.iter().copied()).max().unwrap_or(0);
        let mut matched = [new.clone()];
        renumber(&[&before], &mut matched, &named, used);
        for (new, matched) in new.iter().zip(&matched[0]) {
            if own == Some(matched.speaker) {
                self.own = Some(new.speaker);
            }
            let name = old.names.iter().find(|(speaker, _)| *speaker == matched.speaker);
            if let Some((_, name)) = name
                && !self.names.iter().any(|(speaker, _)| *speaker == new.speaker)
            {
                self.names.push((new.speaker, name.clone()));
            }
        }
    }

    /// 누가 언제 말했는지. 시각은 소리의 처음부터 잰다. 소리에서의 자리를 모르는 구간은 뺀다.
    fn turns(&self) -> Vec<SpeakerTurn> {
        let placed = self.segments.iter().filter_map(|segment| Some((segment.at_ms? as i64, &segment.turns)));
        let turns = placed.flat_map(|(at, turns)| {
            turns.iter().map(move |turn| SpeakerTurn {
                start_ms: at + turn.start_ms,
                end_ms: at + turn.end_ms,
                ..*turn
            })
        });
        turns.collect()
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
            file: self.file.as_ref().is_some_and(|file| file.again.is_none()),
            again: self.file.as_ref().is_some_and(|file| file.again.is_some()) && !self.is_filled(),
            taped: self.tape_ms > 0,
        }
    }
}

fn total(segments: &[Segment], value: fn(&Segment) -> u64) -> u64 {
    segments.iter().filter(|s| s.state == SegmentState::Done).map(value).sum()
}

/// 화자의 이름. 사용자가 붙이지 않았으면 번호로 부른다.
pub fn speaker_name(names: &[(i32, String)], speaker: i32) -> String {
    let given = names.iter().find(|(number, _)| *number == speaker).map(|(_, name)| name.clone());
    given.unwrap_or_else(|| match speaker - HAND {
        1 => terms::new_speaker().to_owned(),
        number if number > 1 => common::new_speaker(number),
        _ => common::speaker(speaker),
    })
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
    /// 다른 기록의 녹음을 다시 받아쓴 기록인지 여부.
    pub again: bool,
    /// 들을 수 있는 녹음이 있는지 여부.
    pub taped: bool,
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

impl Keep {
    pub const ALL: [Self; 5] = [Self::Forever, Self::Month, Self::Week, Self::Day, Self::Never];

    pub fn label(self) -> &'static str {
        match self {
            Self::Forever => common::keep_forever(),
            Self::Month => common::keep_month(),
            Self::Week => common::keep_week(),
            Self::Day => common::keep_day(),
            Self::Never => common::keep_never(),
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
        let text = match (self, count, words) {
            (_, 0, false) => return None,
            (_, 0, true) => common::delete_learned().to_owned(),
            (Self::Never, _, true) => common::delete_all_and_learned().to_owned(),
            (Self::Never, _, false) => common::delete_all().to_owned(),
            _ => common::delete_older(self.label()),
        };
        let title = if count == 0 {
            common::delete_learned_title().to_owned()
        } else if records.is_none() {
            common::delete_older_title().to_owned()
        } else {
            common::delete_records_title(count)
        };
        Some((title, text))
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
    use crate::catalog;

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
            ("기록 1개를 삭제할까요?", "7일이 지난 기록과 녹음이 삭제되며 복구할 수 없습니다.")
        );
        assert_eq!(ask(Keep::Day, false).unwrap().0, "기록 3개를 삭제할까요?");
        let (title, text) = ask(Keep::Never, true).unwrap();
        assert!(title == "기록 3개를 삭제할까요?" && text.contains("추천 단어"));
        assert!(!ask(Keep::Never, false).unwrap().1.contains("추천 단어"));
        // 몇 개인지 아직 모르면 묻기부터 한다.
        assert_eq!(Keep::Forever.asking(None, true, now), None);
        let (title, text) = Keep::Week.asking(None, true, now).unwrap();
        assert_eq!(
            (title.as_str(), text.as_str()),
            ("이전 기록을 삭제할까요?", "7일이 지난 기록과 녹음이 삭제되며 복구할 수 없습니다.")
        );
        // 기록이 없어도 배운 낱말은 지워진다.
        assert_eq!(Keep::Never.asking(Some(&[]), true, now).unwrap().0, "추천 단어를 초기화할까요?");
        assert_eq!(Keep::Never.asking(Some(&[]), false, now), None);
    }
    use crate::speaker::Word;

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
            divided: None,
            undivided: false,
            owed: None,
            id: 7,
            source: Source::Keyboard,
            names: vec![(2, "민지".to_owned())],
            guessed: Vec::new(),
            unguessed: false,
            talk: None,
            own: None,
            moves: Vec::new(),
            apart: Vec::new(),
            file: None,
            model: None,
            ended: None,
            rest: None,
            tape_ms: 0,
            untaped: false,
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
    fn a_file_is_kept_from_the_day_it_was_transcribed() {
        let segments = vec![Segment { started_at: 7 + 3_600_000, ..segment(0, SegmentState::Done, "네.") }];
        let spoken = Record { id: 7, segments, ..Record::default() };
        assert_eq!((spoken.spoken_at(), spoken.summary().file), (7 + 3_602_000, false));
        let read = Record { file: Some(Origin::default()), ..spoken };
        assert_eq!((read.spoken_at(), read.summary().file), (7, true));
    }

    #[test]
    fn a_record_is_read_even_if_its_model_is_gone() {
        let record = Record { id: 7, model: Some(catalog::DEFAULT), ..Record::default() };
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), record);
        let gone = serde_json::from_str::<Record>(r#"{"id":7,"model":"gone"}"#).unwrap();
        assert_eq!(gone, Record { id: 7, ..Record::default() });
        assert_eq!(serde_json::from_str::<Record>(r#"{"id":7}"#).unwrap(), gone);
    }

    #[test]
    fn a_recording_transcribed_again_expires_with_the_first_record() {
        let segments = vec![Segment { started_at: 7 + 3_600_000, ..segment(0, SegmentState::Done, "네.") }];
        let first = Record { id: 7, segments, ..Record::default() };
        let file = Some(Origin { again: Some(7), ..Origin::default() });
        let again = Record { id: 8, file: file.clone(), ..first.clone() };
        assert_eq!(again.spoken_at(), first.spoken_at());
        assert_eq!((again.summary().file, again.summary().again), (false, true));
        assert_eq!((first.summary().file, first.summary().again), (false, false));
        // 자기 녹음으로 채운 기록은 처음 받아쓴 기록과 같게 보인다.
        let filled = Record { file, ..first.clone() };
        assert!(filled.is_filled() && !filled.summary().file && !filled.summary().again);
    }

    #[test]
    fn names_follow_the_same_person_to_another_transcription() {
        let turn = |speaker, start_ms, end_ms| SpeakerTurn { speaker, start_ms, end_ms };
        let at = |id: i32, at_ms: Option<u64>, turns: Vec<SpeakerTurn>| Segment {
            at_ms,
            turns,
            ..segment(id, SegmentState::Done, "글")
        };
        let names = |names: &[(i32, &str)]| names.iter().map(|(s, name)| (*s, (*name).to_owned())).collect::<Vec<_>>();
        let old = Record {
            names: names(&[(1, "민지"), (2, "준호"), (4, "없는 사람")]),
            segments: vec![
                at(0, Some(0), vec![turn(1, 0, 5000)]),
                at(1, Some(6000), vec![turn(2, 0, 4000), turn(3, 4000, 8000)]),
                // 녹음에 없는 말은 견줄 자리가 없다.
                at(2, None, vec![turn(2, 0, 90_000)]),
            ],
            ..Record::default()
        };
        // 구간을 다르게 나누고 번호도 다르게 매겼다. 이름이 없던 3번은 이름 없이 남는다.
        let again = |names: Vec<(i32, String)>| Record {
            names,
            segments: vec![
                at(0, Some(200), vec![turn(3, 0, 4700), turn(1, 5900, 9700)]),
                at(1, Some(10_100), vec![turn(2, 0, 3800)]),
            ],
            ..Record::default()
        };
        let mut new = again(Vec::new());
        new.take_names(&old);
        assert_eq!(new.names, names(&[(3, "민지"), (1, "준호")]));
        // 자기라고 표시한 화자도 같은 사람에게 옮긴다. 이름이 없어도 된다.
        for names in [old.names.clone(), Vec::new()] {
            let mut new = again(Vec::new());
            new.take_names(&Record { own: Some(2), names, ..old.clone() });
            assert_eq!(new.own, Some(1));
        }
        // 사용자가 그 사이에 붙인 이름은 바꾸지 않는다.
        let mut named = again(names(&[(2, "서연")]));
        named.take_names(&old);
        assert_eq!(named.names, names(&[(2, "서연")]));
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
