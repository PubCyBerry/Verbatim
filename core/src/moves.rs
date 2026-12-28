//! 사용자가 화자를 바꾼 것을 기록에 적용한다.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use serde::{Deserialize, Serialize};

use crate::{
    prose::{self, Paragraph, Part},
    record::Record,
    speaker::{self, Cast, SpeakerTurn},
    state::{Heard, Segment},
};

/// 사용자가 만든 화자의 번호는 이 수보다 크다.
///
/// 받아쓰는 도중에 새 화자를 만들어도 모델이 뒤에 찾은 사람의 번호와 겹치지 않는다. 화면에는 "새 화자", "새 화자 2"로 보인다.
pub const HAND: i32 = 1000;

/// 화면에 보이지 않는 글. 화자를 정하지 못한 글(`None`)과 다르다.
const UNREAD: Option<i32> = Some(i32::MIN);

/// 어디까지 바꿀지. `segment`와 `run`은 화면에서 고른 조각([`Part`](crate::prose::Part))이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reach {
    /// 이 조각만.
    Part { segment: i32, run: usize },
    /// 이 조각이 든 문단만.
    Paragraph { segment: i32, run: usize },
    /// 이 조각부터 끝까지. 문단의 가운데 조각이면 그 앞의 글은 그대로 둔다. 앞으로 이어 말할 글도 포함한다.
    Onward { segment: i32, run: usize },
    /// 이 화자의 글 모두. 앞으로 이어 말할 글도 포함한다.
    All,
}

impl Reach {
    /// 화자 `from`의 글을 이만큼 바꿀 때 바뀌는 문단의 수. 바꿀 수 없으면 0.
    pub fn count(self, segments: &[Segment], from: Option<i32>) -> usize {
        let cast = Cast::of(segments);
        if main_speaker(segments, &cast, from).is_none() {
            return 0;
        }
        let paragraphs = prose::paragraphs(segments, &cast);
        let same = |list: &[Paragraph]| list.iter().filter(|paragraph| paragraph.speaker == from).count();
        match self {
            Self::All => from.map_or(0, |_| same(&paragraphs)),
            _ => match self.chosen(&paragraphs, from) {
                Some((at, _)) if matches!(self, Self::Onward { .. }) => same(&paragraphs[at..]),
                Some(_) => 1,
                None => 0,
            },
        }
    }

    /// 고른 조각이 든 문단이 몇 번째인지와, 그 문단에서 바꿀 조각들. 그 자리에 `from`의 글이 없으면 `None`.
    fn chosen(self, paragraphs: &[Paragraph], from: Option<i32>) -> Option<(usize, &[Part])> {
        let (Self::Part { segment, run } | Self::Paragraph { segment, run } | Self::Onward { segment, run }) = self
        else {
            return None;
        };
        let find = |paragraph: &Paragraph| paragraph.parts.iter().position(|p| (p.segment, p.run) == (segment, run));
        let (at, part) = paragraphs.iter().enumerate().find_map(|(at, paragraph)| Some((at, find(paragraph)?)))?;
        let paragraph = Some(&paragraphs[at]).filter(|paragraph| paragraph.speaker == from)?;
        let parts = match self {
            Self::Part { .. } => &paragraph.parts[part..=part],
            Self::Onward { .. } => &paragraph.parts[part..],
            _ => &paragraph.parts[..],
        };
        Some((at, parts))
    }
}

/// 사용자가 화자를 한 번 바꾼 것.
///
/// 글이 아니라 시각으로 적는다. 글을 말한 그대로 되돌리거나 다시 다듬어도 같은 말에 적용된다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Move {
    /// 바꾸기 전의 화자. 화자가 한 명이라 이름을 보여 주지 않던 기록이면 가장 오래 말한 화자다.
    pub from: i32,
    pub to: i32,
    /// `from`의 글을 바꾸기 시작하는 곳. 뒤에 이어 말한 글에도 적용한다. 고른 글만 바꾸면 `None`.
    pub since: Option<Since>,
    /// 누가 말했는지 따로 정해 둔 곳. 고른 문단이거나, 겹쳐 말한 곳이라 화자의 번호만 바꿔서는 다른 사람의 글까지 달라지는 곳이다.
    pub spots: Vec<Spot>,
    /// 말한 시간이 짧아도 숨기지 않을 화자. 바꿀 때 화면에 보이던 화자와 `to`다.
    pub seen: Vec<i32>,
}

/// 바꾸기 시작하는 곳.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Since {
    Start,
    /// 구간의 번호와 그 안의 시각(ms).
    At(i32, i64),
}

/// 누가 말했는지 정해 둔 곳.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spot {
    pub segment: i32,
    pub speaker: i32,
    /// 구간 안의 시간(ms). 구간 전체이면 `None`.
    pub time: Option<(i64, i64)>,
}

impl Move {
    /// 구간의 화자를 바꾼다.
    fn apply(&self, segment: &Segment, turns: Vec<SpeakerTurn>) -> Vec<SpeakerTurn> {
        let since = match self.since {
            Some(Since::Start) => 0,
            Some(Since::At(first, _)) if segment.id > first => 0,
            Some(Since::At(first, at)) if segment.id == first => at,
            _ => i64::MAX,
        };
        let mut moved = Vec::new();
        for turn in turns {
            if turn.speaker != self.from || turn.end_ms <= since {
                moved.push(turn);
                continue;
            }
            if turn.start_ms < since {
                moved.push(SpeakerTurn { end_ms: since, ..turn });
            }
            moved.push(SpeakerTurn { speaker: self.to, start_ms: turn.start_ms.max(since), ..turn });
        }
        for spot in self.spots.iter().filter(|spot| spot.segment == segment.id) {
            let end = moved.iter().map(|turn| turn.end_ms).fold(segment.audio_ms as i64, i64::max);
            let (start_ms, end_ms) = spot.time.unwrap_or((0, end));
            moved = moved.into_iter().flat_map(|turn| without(turn, start_ms..end_ms)).collect();
            if start_ms < end_ms {
                moved.push(SpeakerTurn { speaker: spot.speaker, start_ms, end_ms });
            }
        }
        moved.sort_by_key(|turn| (turn.start_ms, turn.speaker));
        moved
    }
}

/// 기록에서 가장 오래 말한 화자. `from`의 글을 바꿀 수 없는 기록이면 `None`.
///
/// 화자를 구하지 않은 기록에는 바꿀 화자가 없다. 화자가 여러 명이면 `from`은 그 가운데 하나여야 하고, 한 명이면 이름을 보여 주지
/// 않으므로 `None`이어야 한다.
fn main_speaker(segments: &[Segment], cast: &Cast, from: Option<i32>) -> Option<i32> {
    let known = match from {
        Some(from) => cast.shares().iter().any(|(speaker, _)| *speaker == from),
        None => cast.is_empty(),
    };
    let turns: Vec<SpeakerTurn> = segments.iter().flat_map(|segment| &segment.turns).copied().collect();
    speaker::dominant(&turns).filter(|_| known)
}

/// 발화 시간에서 `time`을 뺀 나머지.
fn without(turn: SpeakerTurn, time: Range<i64>) -> impl Iterator<Item = SpeakerTurn> {
    let before = SpeakerTurn { end_ms: turn.end_ms.min(time.start), ..turn };
    let after = SpeakerTurn { start_ms: turn.start_ms.max(time.end), ..turn };
    [before, after].into_iter().filter(|turn| turn.start_ms < turn.end_ms)
}

impl Record {
    /// 화자 `from`의 글 가운데 `reach`만큼을 `to`의 글로 바꾼다. `to`가 `None`이면 새 화자를 만든다.
    ///
    /// 그 자리에 `from`의 글이 없거나 바꿀 것이 없으면 false.
    pub fn move_speaker(&mut self, from: Option<i32>, to: Option<i32>, reach: Reach) -> bool {
        let cast = Cast::of(&self.segments);
        let shown: Vec<i32> = cast.shares().iter().map(|(speaker, _)| *speaker).collect();
        let Some(main) = main_speaker(&self.segments, &cast, from) else { return false };
        if to.is_some_and(|to| Some(to) == from || !shown.contains(&to)) {
            return false;
        }
        let to = to.unwrap_or_else(|| self.new_speaker());
        let mut seen = if shown.is_empty() { vec![main] } else { shown };
        seen.extend((!seen.contains(&to)).then_some(to));

        // 바꾼 뒤에 낱말마다 누구의 글이어야 하는지 정한다. 이름이 없던 글은 가장 오래 말한 화자의 것이 된다.
        let paragraphs = prose::paragraphs(&self.segments, &cast);
        let mut wanted = self.voices(&paragraphs, &cast);
        let (mut since, mut chosen) = (None, Vec::new());
        let turned = |voice: &mut Option<i32>| *voice = if *voice == from { Some(to) } else { *voice };
        match reach {
            Reach::All if from.is_none() => return false,
            Reach::All => {
                wanted.iter_mut().flatten().for_each(turned);
                since = Some(Since::Start);
            }
            Reach::Part { .. } | Reach::Paragraph { .. } | Reach::Onward { .. } => {
                let Some((_, parts)) = reach.chosen(&paragraphs, from) else { return false };
                let inside = self.voices(&[Paragraph { speaker: from, parts: parts.to_vec(), blank: false }], &cast);
                let words = |index: usize| (0..inside[index].len()).map(move |word| (index, word));
                chosen =
                    (0..inside.len()).flat_map(words).filter(|&(index, word)| inside[index][word] != UNREAD).collect();
                let Some(&(first, word)) = chosen.first() else { return false };
                if matches!(reach, Reach::Onward { .. }) {
                    wanted[first].iter_mut().skip(word).for_each(turned);
                    wanted[first + 1..].iter_mut().flatten().for_each(turned);
                    let at = self.segments[first].words.get(word).filter(|_| word > 0).map_or(0, |word| word.start_ms);
                    since = Some(Since::At(self.segments[first].id, at));
                }
                chosen.iter().for_each(|&(index, word)| wanted[index][word] = Some(to));
            }
        }
        if from.is_none() {
            wanted.iter_mut().flatten().filter(|voice| voice.is_none()).for_each(|voice| *voice = Some(main));
        }
        // 화자를 아직 구하는 중이면 구한 뒤에 정한다. 고른 문단만 지금 정한다.
        for (index, _) in self.segments.iter().enumerate().filter(|(_, segment)| segment.pending() || segment.labeling)
        {
            let chosen = |word: usize| chosen.contains(&(index, word));
            (0..wanted[index].len()).filter(|&word| !chosen(word)).for_each(|word| wanted[index][word] = UNREAD);
        }
        self.moves.push(Move { from: from.unwrap_or(main), to, since, spots: Vec::new(), seen });
        self.pin(&wanted);
        true
    }

    /// 화자가 `wanted`와 다르게 나오는 곳을 마지막으로 바꾼 것에 따로 적는다.
    ///
    /// 화자를 구하지 못한 글은 앞 문단의 화자를 따르므로, 적은 뒤에 달라진 곳이 또 있을 수 있다.
    fn pin(&mut self, wanted: &[Vec<Option<i32>>]) {
        let speakers: BTreeSet<i32> =
            wanted.iter().flatten().copied().filter(|&voice| voice != UNREAD).flatten().collect();
        for again in [false, true, true, true] {
            self.place_all();
            let cast = Cast::of(&self.segments);
            // 모두 한 사람의 글이 되었으면 이름을 보여 주지 않는다.
            if cast.is_empty() && speakers.len() < 2 {
                return;
            }
            let now = self.voices(&prose::paragraphs(&self.segments, &cast), &cast);
            let mut spots = Vec::new();
            for (segment, (now, wanted)) in self.segments.iter().zip(now.iter().zip(wanted)) {
                let settled = |(now, wanted): (&Option<i32>, &Option<i32>)| *wanted == UNREAD || now == wanted;
                if now.iter().zip(wanted).all(settled) {
                    continue;
                }
                let mut word = 0;
                for run in wanted.chunk_by(|a, b| a == b) {
                    let range = word..word + run.len();
                    word = range.end;
                    let Some(speaker) = run[0]
                        .filter(|_| run[0] != UNREAD)
                        .filter(|_| again || now[range.clone()] != wanted[range.clone()])
                    else {
                        continue;
                    };
                    let words = segment.words.get(range).filter(|_| run.len() < wanted.len()).unwrap_or_default();
                    let start = words.first().map(|word| word.start_ms);
                    let end = |start| words.iter().map(|word| word.end_ms).fold(start + 1, i64::max);
                    let time = start.map(|start| (start, end(start)));
                    spots.push(Spot { segment: segment.id, speaker, time });
                }
            }
            let Some(last) = self.moves.last_mut().filter(|_| !spots.is_empty()) else { return };
            last.spots.retain(|spot| spots.iter().all(|new| new.segment != spot.segment || !again));
            last.spots.extend(spots);
        }
        self.place_all();
    }

    /// 구간마다, 그 낱말들이 누구의 글로 보이는지. 낱말의 시각이 없는 구간은 하나로 센다. `paragraphs`에 없는 낱말은 [`UNREAD`]다.
    fn voices(&self, paragraphs: &[Paragraph], cast: &Cast) -> Vec<Vec<Option<i32>>> {
        let mut voices: Vec<Vec<Option<i32>>> =
            self.segments.iter().map(|segment| vec![UNREAD; segment.words.len().max(1)]).collect();
        let places: BTreeMap<i32, usize> =
            self.segments.iter().enumerate().map(|(index, segment)| (segment.id, index)).collect();
        for paragraph in paragraphs {
            for part in &paragraph.parts {
                let index = places[&part.segment];
                let runs = prose::speaker_runs(&self.segments[index], cast);
                let words = runs.get(part.run).map(|run| run.words.clone()).filter(|words| !words.is_empty());
                let all = 0..voices[index].len();
                voices[index][words.unwrap_or(all)].fill(paragraph.speaker);
            }
        }
        voices
    }

    /// 사용자가 자기라고 표시한 화자. 그 화자를 다른 화자와 합쳤으면 합친 화자다.
    pub fn me(&self) -> Option<i32> {
        let follow = |me: i32, known: &Move| {
            let whole = known.from == me && known.since == Some(Since::Start);
            if whole { known.to } else { me }
        };
        self.own.map(|own| self.moves.iter().fold(own, follow))
    }

    /// 마지막으로 바꾼 것을 되돌린다. 되돌릴 것이 없으면 false.
    pub fn undo_move(&mut self) -> bool {
        if self.moves.pop().is_none() {
            return false;
        }
        // 없어진 화자의 이름이 남으면 다음에 만드는 새 화자가 그 이름으로 나온다.
        self.names.retain(|(speaker, _)| *speaker <= HAND || self.moves.iter().any(|known| known.to == *speaker));
        self.place_all();
        true
    }

    /// 받아쓰기를 마친 뒤 구간마다 다시 구한 화자를 넣는다. 번호는 지금 보이는 사람과 맞춘다. 바꾸지 않았으면 false.
    ///
    /// 사용자가 이름을 붙인 화자나, 화자를 바꿀 때 화면에 보이던 화자가 다시 구한 결과에 없으면 하나도 넣지 않는다. 이름을 잃거나,
    /// 바꾼 것이 다른 사람의 글에까지 적용되기 때문이다.
    pub fn look_again(&mut self, found: Vec<(i32, Vec<SpeakerTurn>)>) -> bool {
        let place = |id: i32| self.segments.iter().position(|segment| segment.id == id);
        let (places, mut turns): (Vec<usize>, Vec<_>) =
            found.into_iter().filter_map(|(id, turns)| Some((place(id)?, turns))).unzip();
        let speakers = |turns: &[SpeakerTurn]| turns.iter().map(|turn| turn.speaker).collect::<BTreeSet<i32>>();
        let before: Vec<&[SpeakerTurn]> = places.iter().map(|&index| self.segments[index].heard()).collect();
        let known = speakers(&before.concat());
        let moved = self.moves.iter().flat_map(|moved| {
            let pinned = moved.spots.iter().map(|spot| spot.speaker);
            moved.seen.iter().copied().chain(pinned)
        });
        let chosen: BTreeSet<i32> =
            self.names.iter().map(|(speaker, _)| *speaker).chain(self.own).chain(moved).collect();
        let chosen: Vec<i32> = chosen.intersection(&known).copied().collect();
        let used = self.segments.iter().flat_map(Segment::heard).map(|turn| turn.speaker).max().unwrap_or(0);
        speaker::renumber(&before, &mut turns, &chosen, used);
        let left = speakers(&turns.concat());
        if left.is_empty() || !chosen.iter().all(|speaker| left.contains(speaker)) {
            return false;
        }
        let mut changed = false;
        for (index, turns) in places.into_iter().zip(turns) {
            let segment = &mut self.segments[index];
            // 다시 구하니 아무도 없는 구간은 그대로 둔다. 없어진 화자의 것이면 앞 문단의 화자를 따르게 비운다.
            let stays = turns.is_empty() && speakers(segment.heard()).is_subset(&left);
            if !stays && segment.heard() != turns {
                segment.hear(turns);
                changed = true;
            }
        }
        self.place_all();
        changed
    }

    /// 사용자가 바꾼 것을 `index`번째 구간에 적용한다. 모델이 화자를 새로 구했을 때도 부른다. 여러 번 불러도 같다.
    pub fn place(&mut self, index: usize) {
        let segment = &mut self.segments[index];
        let heard = segment.heard.take().map_or_else(|| std::mem::take(&mut segment.turns), |heard| heard.turns);
        if self.moves.is_empty() {
            segment.turns = heard;
            return;
        }
        segment.turns = self.moves.iter().fold(heard.clone(), |turns, moved| moved.apply(segment, turns));
        let seen: BTreeSet<i32> = self.moves.iter().flat_map(|moved| &moved.seen).copied().collect();
        segment.heard = Some(Heard { turns: heard, seen: seen.into_iter().collect() });
    }

    pub fn place_all(&mut self) {
        (0..self.segments.len()).for_each(|index| self.place(index));
    }

    fn new_speaker(&self) -> i32 {
        self.moves.iter().map(|moved| moved.to).fold(HAND, i32::max) + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        record::speaker_name,
        speaker::Word,
        state::{SegmentState, refine_all},
    };

    fn turn(speaker: i32, start_ms: i64, end_ms: i64) -> SpeakerTurn {
        SpeakerTurn { speaker, start_ms, end_ms }
    }

    /// 낱말마다 0.5초씩 말한 구간. 낱말의 수만큼 화자를 적는다.
    fn segment(id: i32, text: &str, speakers: &[i32]) -> Segment {
        let at = |index: usize| index as i64 * 500;
        let words = text.split_whitespace().enumerate();
        let words: Vec<Word> =
            words.map(|(i, word)| Word { text: word.to_owned(), start_ms: at(i), end_ms: at(i + 1) }).collect();
        assert_eq!(words.len(), speakers.len(), "{text}");
        let mut turns: Vec<SpeakerTurn> = Vec::new();
        for (i, &speaker) in speakers.iter().enumerate() {
            match turns.last_mut().filter(|turn| turn.speaker == speaker) {
                Some(turn) => turn.end_ms = at(i + 1),
                None => turns.push(turn(speaker, at(i), at(i + 1))),
            }
        }
        Segment {
            id,
            state: SegmentState::Done,
            text: text.to_owned(),
            audio_ms: at(words.len()) as u64,
            started_at: id as u64 * 10_000,
            words,
            turns,
            ..Segment::default()
        }
    }

    fn talk(segments: Vec<Segment>) -> Record {
        Record { id: 1, segments, ..Record::default() }
    }

    /// 문단마다 화자와 글.
    fn read(record: &Record) -> Vec<(i32, String)> {
        let paragraphs = prose::paragraphs(&record.segments, &Cast::of(&record.segments));
        paragraphs.iter().map(|paragraph| (paragraph.speaker.unwrap_or(0), paragraph.text())).collect()
    }

    fn expect(list: &[(i32, &str)]) -> Vec<(i32, String)> {
        list.iter().map(|&(speaker, text)| (speaker, text.to_owned())).collect()
    }

    const NEW: i32 = HAND + 1;

    fn three() -> Record {
        talk(vec![
            segment(0, "회의를 시작할게요.", &[1, 1]),
            segment(1, "네, 좋아요. 저도 왔어요.", &[2, 2, 3, 3]),
            segment(2, "자료는 어제 보냈어요.", &[1, 1, 1]),
            segment(3, "잘 받았어요.", &[3, 3]),
        ])
    }

    #[test]
    fn two_speakers_become_one_everywhere() {
        let mut record = three();
        assert!(record.move_speaker(Some(3), Some(2), Reach::All));
        let together = [
            (1, "회의를 시작할게요."),
            (2, "네, 좋아요. 저도 왔어요."),
            (1, "자료는 어제 보냈어요."),
            (2, "잘 받았어요."),
        ];
        assert_eq!(read(&record), expect(&together));
        assert_eq!(record.summary().speakers, 2);
        assert_eq!(Cast::of(&record.segments).shares(), [(1, 45), (2, 55)]);

        // 이어 말하면 모델은 합치기 전의 번호를 낸다.
        let mut later = segment(4, "그럼 끝낼게요.", &[3, 3]);
        let turns = std::mem::take(&mut later.turns);
        record.segments.push(later);
        record.place(4);
        record.segments[4].hear(turns.clone());
        record.place(4);
        assert_eq!(read(&record).last().unwrap(), &(2, "그럼 끝낼게요.".to_owned()));
        assert_eq!(record.segments[4].heard(), turns);
    }

    #[test]
    fn everything_after_a_paragraph_goes_to_a_new_speaker() {
        let mut record = three();
        assert!(record.move_speaker(Some(1), None, Reach::Onward { segment: 2, run: 0 }));
        let split = [
            (1, "회의를 시작할게요."),
            (2, "네, 좋아요."),
            (3, "저도 왔어요."),
            (NEW, "자료는 어제 보냈어요."),
            (3, "잘 받았어요."),
        ];
        assert_eq!(read(&record), expect(&split));
        record.segments.push(segment(4, "이어서 말할게요.", &[1, 1]));
        record.place(4);
        assert_eq!(read(&record).last().unwrap().0, NEW);
        // 하나 더 만들면 다른 사람이다. 사용자가 이름을 붙이기 전에는 번호 대신 이렇게 부른다.
        assert!(record.move_speaker(Some(3), None, Reach::Paragraph { segment: 3, run: 0 }));
        assert_eq!(read(&record)[4].0, NEW + 1);
        let names = [1, NEW, NEW + 1].map(|speaker| speaker_name(&record.names, speaker));
        assert_eq!(names, ["화자 1", "새 화자", "새 화자 2"]);
    }

    #[test]
    fn a_new_speaker_can_start_inside_a_paragraph() {
        // 전화를 넘겨받은 사람이 곧바로 말해 앞사람의 글과 한 문단이 되었다.
        let mut record = talk(vec![
            segment(0, "바꿔 드릴게요.", &[1, 1]),
            segment(1, "네, 전화 바꿨습니다.", &[1, 1, 1]),
            segment(2, "말씀하세요.", &[1]),
            segment(3, "네, 안녕하세요.", &[2, 2]),
        ]);
        (1..3).for_each(|i| record.segments[i].started_at = i as u64 * 1_500);
        assert_eq!(read(&record)[0], (1, "바꿔 드릴게요. 네, 전화 바꿨습니다. 말씀하세요.".to_owned()));
        let (part, onward) = (Reach::Part { segment: 1, run: 0 }, Reach::Onward { segment: 1, run: 0 });
        assert_eq!([part, onward].map(|reach| reach.count(&record.segments, Some(1))), [1, 1]);
        let mut one = record.clone();
        assert!(one.move_speaker(Some(1), None, part));
        let split = [(1, "바꿔 드릴게요."), (NEW, "네, 전화 바꿨습니다."), (1, "말씀하세요."), (2, "네, 안녕하세요.")];
        assert_eq!(read(&one), expect(&split));
        assert!(record.move_speaker(Some(1), None, onward));
        let split = [(1, "바꿔 드릴게요."), (NEW, "네, 전화 바꿨습니다. 말씀하세요."), (2, "네, 안녕하세요.")];
        assert_eq!(read(&record), expect(&split));
    }

    #[test]
    fn half_a_second_in_the_middle_of_a_segment_can_be_someone_else() {
        // 짧게 말한 사람은 숨기는데, 사용자가 고른 사람은 숨기지 않는다.
        let mut record =
            talk(vec![segment(0, "저는 좋은데 음 그래도 볼게요.", &[1, 1, 2, 1, 1]), segment(1, "네.", &[2])]);
        record.segments.extend((2..60).map(|id| segment(id, "계속 이야기할게요.", &[1, 1])));
        assert!(record.move_speaker(Some(2), None, Reach::Paragraph { segment: 0, run: 1 }));
        let first = [(1, "저는 좋은데"), (NEW, "음"), (1, "그래도 볼게요."), (2, "네.")];
        assert_eq!(read(&record)[..4], expect(&first));
        // 남은 사람의 글이 0.5초뿐이어도 그 사람의 글로 남는다.
        assert!(record.move_speaker(Some(1), Some(2), Reach::Onward { segment: 0, run: 2 }));
        assert_eq!(read(&record)[..4], expect(&[(1, "저는 좋은데"), (NEW, "음"), (2, "그래도 볼게요."), (2, "네.")]));
    }

    #[test]
    fn someone_taken_for_the_only_speaker_can_be_split_off() {
        // 화자가 한 명이면 문단에 이름이 없다.
        let mut record =
            talk(vec![segment(0, "전화 바꿀게요.", &[4, 4]), segment(1, "네, 전화 바꿨습니다.", &[4, 4, 4])]);
        record.segments[1].started_at += 60_000;
        assert_eq!(read(&record)[0].0, 0);
        assert!(record.move_speaker(None, None, Reach::Onward { segment: 1, run: 0 }));
        assert_eq!(read(&record), expect(&[(4, "전화 바꿀게요."), (NEW, "네, 전화 바꿨습니다.")]));
        // 화자를 구하지 않은 기록에서는 바꾸지 않는다.
        record.segments.iter_mut().for_each(|segment| segment.hear(Vec::new()));
        record.moves.clear();
        assert!(!record.move_speaker(None, None, Reach::Onward { segment: 1, run: 0 }));
    }

    #[test]
    fn someone_heard_later_keeps_their_own_words() {
        // 화자를 구하는 중인 구간이 있을 때 앞에서부터 새 화자로 바꾼다.
        let mut record = three();
        record.segments.iter_mut().for_each(|segment| segment.turns.iter_mut().for_each(|turn| turn.speaker = 1));
        let turns = std::mem::take(&mut record.segments[3].turns);
        record.segments[3].labeling = true;
        assert!(record.move_speaker(None, None, Reach::Onward { segment: 2, run: 0 }));
        for speaker in [1, 2] {
            let mut record = record.clone();
            record.segments[3].labeling = false;
            record.segments[3].hear(turns.iter().map(|turn| SpeakerTurn { speaker, ..*turn }).collect());
            record.place(3);
            assert_eq!(read(&record).last().unwrap().0, if speaker == 1 { NEW } else { 2 });
        }
    }

    #[test]
    fn a_segment_without_word_times_or_speakers_moves_as_a_whole() {
        let mut record = three();
        record.segments[1].words.clear();
        // 화자를 구하지 못한 구간은 앞 문단의 화자가 말한 것으로 보인다. 쉬었다가 말해 문단은 따로다.
        record.segments[2].hear(Vec::new());
        record.segments[2].started_at += 5_000;
        assert_eq!(read(&record)[1..3], expect(&[(2, "네, 좋아요. 저도 왔어요."), (2, "자료는 어제 보냈어요.")]));
        assert!(record.move_speaker(Some(2), Some(1), Reach::Paragraph { segment: 1, run: 0 }));
        // 앞 문단의 화자를 따르던 글은 앞 문단만 바꾸어도 그대로 있다.
        assert_eq!(read(&record)[2], (2, "자료는 어제 보냈어요.".to_owned()));
        assert!(record.move_speaker(Some(2), None, Reach::Onward { segment: 2, run: 0 }));
        assert_eq!(read(&record)[1..3], expect(&[(1, "네, 좋아요. 저도 왔어요."), (NEW, "자료는 어제 보냈어요.")]));
    }

    #[test]
    fn a_place_that_no_longer_holds_the_speaker_is_left_alone() {
        let mut record = three();
        let before = record.clone();
        for (from, to, reach) in [
            (Some(2), None, Reach::Paragraph { segment: 2, run: 0 }),
            (Some(1), None, Reach::Onward { segment: 9, run: 0 }),
            (Some(1), None, Reach::Paragraph { segment: 0, run: 5 }),
            (Some(1), Some(1), Reach::All),
            (Some(1), Some(7), Reach::All),
            (Some(7), Some(1), Reach::All),
            (None, None, Reach::Onward { segment: 0, run: 0 }),
            (None, Some(1), Reach::All),
        ] {
            assert!(!record.move_speaker(from, to, reach), "{from:?} {to:?} {reach:?}");
        }
        assert!(!record.undo_move());
        assert_eq!(record, before);
    }

    /// 구간마다 한 사람이 말한 것으로 다시 구한 결과.
    fn found(speakers: &[i32]) -> Vec<(i32, Vec<SpeakerTurn>)> {
        (0..).zip(speakers.iter().map(|&speaker| vec![turn(speaker, 0, 1000)])).collect()
    }

    fn alone(speakers: &[i32]) -> Record {
        talk((0..).zip(speakers).map(|(id, &speaker)| segment(id, "말 했어요.", &[speaker; 2])).collect())
    }

    fn speakers(record: &Record) -> Vec<i32> {
        read(record).iter().map(|(speaker, _)| *speaker).collect()
    }

    #[test]
    fn a_second_look_joins_and_splits_people_and_keeps_their_numbers() {
        // 3번은 1번과 같은 사람이고, 2번은 두 사람이다. 다시 구한 번호는 다른 순서로 매겨졌다.
        let mut record = alone(&[1, 2, 3, 1, 2, 2]);
        assert!(record.look_again(found(&[2, 1, 2, 2, 1, 3])));
        assert_eq!(speakers(&record), [1, 2, 1, 1, 2, 4]);
        // 같은 결과를 다시 받으면 바뀌는 것이 없고, 결과에 없는 구간과 지운 구간은 건너뛴다.
        let before = record.clone();
        assert!(!record.look_again(found(&[2, 1, 2, 2, 1, 3])));
        assert!(!record.look_again(vec![(3, vec![turn(1, 0, 1000)]), (90, vec![turn(2, 0, 1000)])]));
        assert!(!record.look_again(Vec::new()));
        assert_eq!(record, before);
    }

    #[test]
    fn a_second_look_that_loses_a_chosen_speaker_is_not_used() {
        // 다시 구하니 1번과 3번이 한 사람이다.
        let look = || found(&[1, 2, 1, 1, 2]);
        let before = alone(&[1, 2, 3, 1, 2]);
        let mut named = before.clone();
        named.names = vec![(1, "민지".to_owned()), (3, "지수".to_owned())];
        let kept = named.clone();
        assert!(!named.look_again(look()));
        assert_eq!(named, kept);
        // 한 사람에게만 이름을 붙였으면 그 이름이 남는다.
        named.names.remove(0);
        assert!(named.look_again(look()));
        assert_eq!(speakers(&named), [3, 2, 3, 3, 2]);

        let mut moved = before.clone();
        assert!(moved.move_speaker(Some(3), Some(2), Reach::All));
        let kept = moved.clone();
        assert!(!moved.look_again(found(&[1, 2, 1, 1, 2])));
        assert_eq!(moved, kept);
    }

    #[test]
    fn what_was_moved_by_hand_stays_after_a_second_look() {
        let mut record = alone(&[1, 2, 3, 1, 2, 3, 3]);
        assert!(record.move_speaker(Some(1), None, Reach::Onward { segment: 3, run: 0 }));
        assert!(record.look_again(found(&[1, 2, 2, 1, 2, 3, 3])));
        assert_eq!(speakers(&record), [1, 2, 2, NEW, 2, 3, 3]);
        assert!(record.undo_move());
        assert_eq!(speakers(&record), [1, 2, 2, 1, 2, 3, 3]);
    }

    #[test]
    fn a_segment_nobody_was_found_in_keeps_its_speaker() {
        let mut record = alone(&[1, 2, 3, 2, 1]);
        let mut look = found(&[1, 2, 1, 2, 1]);
        (look[1].1, look[2].1) = (Vec::new(), Vec::new());
        assert!(record.look_again(look));
        // 3번은 없어졌으므로 앞사람을 따른다.
        assert_eq!(speakers(&record), [1, 2, 2, 2, 1]);
    }

    #[test]
    fn the_text_is_not_polished_again() {
        let mut record = three();
        refine_all(&mut record.segments, crate::settings::Settings::default().rules());
        let text = |record: &Record| {
            record.segments.iter().map(|s| (s.text.clone(), s.said.clone(), s.words.clone())).collect::<Vec<_>>()
        };
        let before = text(&record);
        assert!(record.move_speaker(Some(3), Some(1), Reach::All));
        assert_eq!(text(&record), before);
    }

    #[test]
    fn a_new_speaker_does_not_take_the_name_of_one_that_was_undone() {
        let mut record = three();
        let split = |record: &mut Record| record.move_speaker(Some(1), None, Reach::Onward { segment: 2, run: 0 });
        assert!(split(&mut record));
        record.names = vec![(1, "민지".to_owned()), (NEW, "지수".to_owned())];
        assert!(record.undo_move());
        assert_eq!(record.names, [(1, "민지".to_owned())]);
        assert!(split(&mut record));
        assert_eq!(speaker_name(&record.names, NEW), "새 화자");
    }

    #[test]
    fn records_without_moves_are_written_as_before() {
        let json = serde_json::to_string(&three()).unwrap();
        assert!(!json.contains("moves") && !json.contains("heard"));
        assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), three());
        let mut moved = three();
        moved.move_speaker(Some(1), None, Reach::Onward { segment: 1, run: 0 });
        moved.move_speaker(Some(3), None, Reach::Onward { segment: 1, run: 1 });
        let json = serde_json::to_string(&moved).unwrap();
        assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), moved);
    }

    /// 무작위로 만든 대화에서 고른 글만 바뀌고, 모두 되돌리면 처음과 같아야 한다.
    #[test]
    fn only_the_chosen_text_moves_and_undoing_brings_everything_back() {
        let mut seed = 11_u32;
        let mut pick = |count: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize % count
        };
        // 낱말마다 말한 사람. 모델이 화자를 구하지 못한 구간은 앞 문단에서 정하므로 문단으로 센다.
        let who = |record: &Record| -> Vec<((i32, usize), Option<i32>)> {
            let paragraphs = prose::paragraphs(&record.segments, &Cast::of(&record.segments));
            let words = paragraphs.iter().flat_map(|paragraph| {
                let parts = paragraph.parts.iter();
                parts.flat_map(|part| part.text.split_whitespace().map(|_| (part.segment, paragraph.speaker)))
            });
            let mut last = (-1, 0);
            words
                .map(|(segment, speaker)| {
                    last = if last.0 == segment { (segment, last.1 + 1) } else { (segment, 0) };
                    (last, speaker)
                })
                .collect()
        };
        let mut moved = [0; 4];
        for round in 0..1000 {
            let mut record = talk(Vec::new());
            let mut started = 0;
            for id in 0..5 {
                let count = 1 + pick(6);
                let text = (0..count).map(|_| ["가", "나.", "다"][pick(3)]).collect::<Vec<_>>().join(" ");
                let speakers: Vec<i32> = (0..count).map(|_| 1 + pick(3) as i32).collect();
                let mut segment = segment(id, &text, &speakers);
                // 겹쳐 말하거나, 화자를 구하지 못하거나, 낱말의 시각이 없는 구간도 있다.
                let start = 100 * pick(20) as i64;
                segment.turns.push(turn(1 + pick(3) as i32, start, start + 200 + 100 * pick(20) as i64));
                segment.turns.sort_by_key(|turn| (turn.start_ms, turn.speaker));
                match pick(8) {
                    0 => segment.turns.clear(),
                    1 => segment.words.clear(),
                    _ => {}
                }
                segment.started_at = started;
                started += segment.audio_ms + 2_000 * pick(3) as u64;
                record.segments.push(segment);
            }
            let first = record.clone();
            let mut history = Vec::new();
            for _ in 0..3 {
                let before = record.clone();
                let cast = Cast::of(&record.segments);
                let paragraphs = prose::paragraphs(&record.segments, &cast);
                let at = pick(paragraphs.len());
                let nth = pick(paragraphs[at].parts.len());
                let part = &paragraphs[at].parts[nth];
                let from = paragraphs[at].speaker;
                let (segment, run) = (part.segment, part.run);
                let kind = pick(4);
                let reach = [
                    Reach::Part { segment, run },
                    Reach::Paragraph { segment, run },
                    Reach::Onward { segment, run },
                    Reach::All,
                ][kind];
                let count = reach.count(&record.segments, from);
                let shares = cast.shares();
                let to = if shares.is_empty() || pick(2) == 0 { None } else { Some(shares[pick(shares.len())].0) };
                if !record.move_speaker(from, to, reach) {
                    assert_eq!(record, before, "round {round}");
                    assert!(count == 0 || from == to && from.is_some(), "round {round} {count}");
                    continue;
                }
                moved[kind] += 1;
                let to = record.moves.last().unwrap().to;
                // 고른 문단의 첫 낱말과 끝 낱말이 전체에서 몇 번째인지.
                let words = |list: &[prose::Paragraph]| {
                    list.iter().map(|paragraph| paragraph.text().split_whitespace().count()).sum::<usize>()
                };
                let within = |parts: &[Part]| parts.iter().map(|p| p.text.split_whitespace().count()).sum::<usize>();
                let (top, parts) = (words(&paragraphs[..at]), &paragraphs[at].parts);
                let start = if kind == 1 { top } else { top + within(&parts[..nth]) };
                let end = top + within(if kind == 0 { &parts[..=nth] } else { parts });
                let touched = paragraphs.iter().scan(0, |from, paragraph| {
                    let range = *from..*from + within(&paragraph.parts);
                    *from = range.end;
                    Some(range)
                });
                let after = who(&record);
                let old = who(&before);
                assert_eq!(after.len(), old.len(), "round {round}");
                // 한 사람만 남으면 이름을 보여 주지 않는다.
                let alone = Cast::of(&record.segments).is_empty();
                let (mut left, mut turned) = (BTreeSet::new(), BTreeSet::new());
                for (i, (now, was)) in after.iter().zip(&old).enumerate() {
                    let chosen = i >= start && i < end;
                    let expected = match reach {
                        Reach::Part { .. } | Reach::Paragraph { .. } => chosen,
                        Reach::Onward { .. } => chosen || i >= start && was.1 == from,
                        Reach::All => was.1 == from,
                    };
                    // 이름이 없던 기록에서 나뉜 나머지 글은 한 사람의 것이다.
                    let main = record.moves.last().unwrap().seen[0];
                    let stays = if from.is_none() { Some(main) } else { was.1 };
                    turned.extend(expected.then_some(i));
                    let voice = if expected { Some(to) } else { stays };
                    left.extend(voice);
                    assert_eq!(
                        now.1,
                        voice.filter(|_| !alone),
                        "round {round} {reach:?} {from:?}->{to} word {i} {:?}\n{before:#?}",
                        was.0
                    );
                }
                let touched = touched.filter(|range| turned.range(range.clone()).next().is_some()).count();
                assert_eq!(count, touched, "round {round} {reach:?}");
                assert!(!alone || left.len() == 1, "round {round} {left:?}");
                let placed = record.clone();
                record.place_all();
                assert_eq!(record, placed, "round {round}");
                history.push(before);
            }
            for before in history.into_iter().rev() {
                assert!(record.undo_move());
                assert_eq!(record, before, "round {round}");
            }
            assert_eq!(record, first, "round {round}");
        }
        assert!(moved.iter().all(|&count| count > 200), "{moved:?}");
    }

    #[test]
    fn the_own_mark_follows_a_merge_and_its_undo() {
        let turn = |speaker, start_ms| SpeakerTurn { speaker, start_ms, end_ms: start_ms + 3_000 };
        let segment = |id: i32, speaker| Segment {
            id,
            state: SegmentState::Done,
            text: "글".to_owned(),
            audio_ms: 3_000,
            turns: vec![turn(speaker, 0)],
            ..Segment::default()
        };
        let segments = vec![segment(0, 1), segment(1, 2), segment(2, 3)];
        let mut record = Record { own: Some(3), segments, ..Record::default() };
        // 다른 화자를 바꾼 것은 상관이 없다.
        assert!(record.move_speaker(Some(1), Some(2), Reach::All));
        assert_eq!(record.me(), Some(3));
        assert!(record.move_speaker(Some(3), Some(2), Reach::All));
        assert_eq!(record.me(), Some(2));
        assert!(record.undo_move());
        assert_eq!(record.me(), Some(3));
        assert_eq!(Record::default().me(), None);
    }
}
