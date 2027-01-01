//! 지난 기록을 지금의 사전과 자동 포맷으로 다시 정리하고, 정리하기 전으로 되돌린다.

use serde::{Deserialize, Serialize};

use crate::{
    dictionary::{Entry, correct, correct_refined},
    fix,
    refine::Rules,
    rewrite::diff::diff,
    say::fixing,
    speaker::Word,
    state::{Said, Segment, SegmentState, refine_all},
};

/// 다시 정리하기 전의 글. 달라진 구간에만 있다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<Said>,
    /// 보이던 글과 단어 타임스탬프. `said`에서 똑같이 구할 수 있으면 `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown: Option<(String, Vec<Word>)>,
    /// 다시 정리한 직후의 [`mark`]. 구간의 것과 다르면 그 뒤에 사용자가 글이나 화자를 바꾼 것이다.
    pub mark: u64,
}

impl Before {
    fn of(old: &Segment, new: &Segment) -> Self {
        let mut before = Self { said: old.said.clone(), shown: None, mark: mark(new) };
        let mut again = new.clone();
        before.put(&mut again);
        if before.said.is_none() || (&again.text, &again.words) != (&old.text, &old.words) {
            before.shown = Some((old.text.clone(), old.words.clone()));
        }
        before
    }

    fn put(&self, segment: &mut Segment) {
        segment.said.clone_from(&self.said);
        match &self.shown {
            Some((text, words)) => (segment.text, segment.words) = (text.clone(), words.clone()),
            None => segment.show_said(),
        }
    }
}

/// 다시 정리한 결과.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tidied {
    /// 바꿀 구간과 그 자리.
    pub changed: Vec<(usize, Segment)>,
    /// 보이는 글에서 달라진 곳의 수.
    pub places: usize,
}

/// 되돌린 결과.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Undone {
    pub changed: Vec<(usize, Segment)>,
    /// 정리한 뒤에 사용자가 글이나 화자를 바꾸어 되돌리지 않은 구간의 수.
    pub left: usize,
}

impl Undone {
    /// 화면에 알리는 말.
    pub fn notice(&self) -> String {
        match (self.changed.len() - self.left, self.left) {
            (0, 0) => fixing::nothing_to_undo().to_owned(),
            (0, _) => fixing::all_changed_by_hand().to_owned(),
            (_, 0) => fixing::tidying_undone().to_owned(),
            (_, left) => fixing::tidying_undone_but(left),
        }
    }
}

/// 말한 그대로의 글을 사전으로 고치고 글 전체를 다시 다듬는다. 자동 포맷을 쓰지 않으면(`rules`가 [`Rules::NONE`]) 앞서 다듬은 것은 두고
/// 사전으로만 고친다.
///
/// 사용자가 직접 고쳤거나 말한 그대로 쓰기로 한 구간과, 보이는 글이 같은 구간은 바꾸지 않는다.
pub fn tidy(segments: &[Segment], entries: &[Entry], rules: Rules) -> Tidied {
    let mut fresh = segments.to_vec();
    for segment in fresh.iter_mut().filter(|segment| is_free(segment)) {
        if rules == Rules::NONE { correct_only(segment, entries) } else { start_over(segment, entries) }
    }
    if rules != Rules::NONE {
        refine_around(&mut fresh, segments, rules);
    }
    let mut tidied = Tidied::default();
    for (index, (old, mut new)) in segments.iter().zip(fresh).enumerate() {
        if is_free(old) && old.text != new.text {
            // 줄만 나눈 것은 낱말이 같아 바뀐 곳으로 나오지 않을 수 있다.
            tidied.places += diff(&old.text, new.text.clone()).parts.len().max(1);
            new.before = Some(Box::new(Before::of(old, &new)));
            tidied.changed.push((index, new));
        } else if old.before.is_some() {
            tidied.changed.push((index, Segment { before: None, ..old.clone() }));
        }
    }
    // 달라진 것이 없으면 앞서 정리한 것을 되돌릴 수 있게 둔다.
    if tidied.places == 0 { Tidied::default() } else { tidied }
}

/// 다시 정리하기 전으로 되돌린다. 그 뒤에 사용자가 글이나 화자를 바꾼 구간은 그대로 둔다.
pub fn undo(segments: &[Segment]) -> Undone {
    let mut undone = Undone::default();
    for (index, segment) in segments.iter().enumerate() {
        let mut segment = segment.clone();
        let Some(before) = segment.before.take() else { continue };
        if before.mark == mark(&segment) {
            before.put(&mut segment);
        } else {
            undone.left += 1;
        }
        undone.changed.push((index, segment));
    }
    undone
}

/// 정리하기 전으로 되돌릴 구간이 있는지 여부.
pub fn can_undo(segments: &[Segment]) -> bool {
    segments.iter().any(|segment| segment.before.as_ref().is_some_and(|before| before.mark == mark(segment)))
}

fn is_free(segment: &Segment) -> bool {
    let touched = |said: &Said| said.kept || said.plain || said.fixes.iter().any(|fix| fix.by.is_user());
    segment.state == SegmentState::Done && !segment.said.as_ref().is_some_and(touched)
}

/// 앞서 다듬은 것을 버리고, 말한 그대로의 글을 사전으로 고친다. 앱이 바꾼 낱말은 그대로 둔다.
fn start_over(segment: &mut Segment, entries: &[Entry]) {
    let was = segment.said.take();
    if let Some(said) = &was {
        (segment.text, segment.words) = (said.text.clone(), said.words.clone());
    }
    if let Some(corrected) = correct(&segment.text, &segment.words, entries) {
        (segment.text, segment.words) = corrected;
    }
    if let Some(was) = was {
        fix::keep(segment, &was);
    }
}

fn correct_only(segment: &mut Segment, entries: &[Entry]) {
    match &segment.said {
        Some(said) => {
            if let Some(corrected) = correct_refined(said, entries) {
                let was = segment.said.replace(Said { fixes: Vec::new(), ..corrected });
                segment.show_said();
                was.iter().for_each(|was| fix::keep(segment, was));
            }
        }
        None => start_over(segment, entries),
    }
}

/// 글 전체를 다듬는다. `old`는 정리하기 전의 구간들이다.
///
/// 직접 고친 구간도 이어진 글로 함께 본다. 다만 그 구간의 다듬은 곳이 달라지면 그 구간은 바꾸지 않으므로, 거기서 글을 끊고 다시 다듬는다.
/// 끊지 않으면 "세 시에. 아니 네 시에."처럼 두 구간에 걸쳐 고친 말이 한쪽에만 적용될 수 있다.
fn refine_around(fresh: &mut Vec<Segment>, old: &[Segment], rules: Rules) {
    let fixed: Vec<usize> = (0..old.len()).filter(|&i| old[i].said.is_some() && !is_free(&old[i])).collect();
    let edits = |segment: &Segment| segment.said.as_ref().map(|said| said.edits.clone());
    let mut walls: Vec<usize> = Vec::new();
    loop {
        let mut refined = fresh.clone();
        // 말한 그대로 쓰는 구간의 앞뒤는 함께 보지 않는다.
        for &index in &walls {
            refined[index].said.iter_mut().for_each(|said| said.kept = true);
        }
        refine_all(&mut refined, rules);
        let differs = |&index: &usize| !walls.contains(&index) && edits(&refined[index]) != edits(&old[index]);
        let more: Vec<usize> = fixed.iter().copied().filter(differs).collect();
        if more.is_empty() {
            *fresh = refined;
            return;
        }
        walls.extend(more);
    }
}

/// 사용자가 바꿀 수 있는 것, 곧 보이는 글과 화자를 줄인 값(FNV-1a). 기록에 저장하므로 앱의 판이 달라도 같아야 한다.
fn mark(segment: &Segment) -> u64 {
    let mut mark = 0xcbf2_9ce4_8422_2325;
    let mut add = |bytes: &[u8]| {
        for &byte in bytes {
            mark = (mark ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    add(segment.text.as_bytes());
    let chosen = |said: &Said| [u8::from(said.kept), u8::from(said.plain), said.fixes.len().min(255) as u8];
    add(&segment.said.as_ref().map_or([0; 3], chosen));
    add(&(segment.words.len() as u64).to_le_bytes());
    for turn in &segment.turns {
        add(&turn.speaker.to_le_bytes());
        add(&(turn.start_ms as u64).to_le_bytes());
        add(&(turn.end_ms as u64).to_le_bytes());
    }
    mark
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mishear::Offer,
        moves::Reach,
        record::Record,
        refine::{Kind, refine},
        speaker::SpeakerTurn,
        state::switch_said,
    };

    fn entry(word: &str, heard: &str) -> Entry {
        Entry { word: word.to_owned(), heard: vec![heard.to_owned()] }
    }

    fn segment(id: i32, text: &str, speaker: i32) -> Segment {
        let mut at = 0;
        let word = |text: &str| {
            at += 200;
            Word { text: text.to_owned(), start_ms: at, end_ms: at + 100 }
        };
        Segment {
            id,
            state: SegmentState::Done,
            text: text.to_owned(),
            audio_ms: 5_000,
            started_at: 1_000 + id as u64 * 5_000,
            words: text.split(' ').map(word).collect(),
            turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 4_000 }],
            ..Segment::default()
        }
    }

    /// 앱이 낱말을 바꾼 구간도 다시 정리하고, 바꾼 낱말은 남는다.
    #[test]
    fn a_segment_with_words_the_app_swapped_is_tidied_too() {
        let said = "음 다온텍에서 커스터머 얘기를 했어요.";
        let mut one = segment(0, said, 1);
        fix::swap(&mut one, said, [(2..3, "customer")], fix::By::English);
        one.set_refined(refine(said, &one.words.clone(), Some("ko"), Rules { fillers: false, ..Rules::ALL }));
        assert_eq!(one.text, "음 다온텍에서 customer 얘기를 했어요.");
        let guess = |segment: &Segment| fix::guesses(segment).into_iter().map(|guess| guess.said).collect::<Vec<_>>();
        for (rules, text) in [
            (Rules::ALL, "다온테크에서 customer 얘기를 했어요."),
            (Rules::NONE, "음 다온테크에서 customer 얘기를 했어요."),
        ] {
            let mut segments = vec![one.clone()];
            let tidied = tidy(&segments, &[entry("다온테크", "다온텍")], rules);
            put(&mut segments, tidied.changed);
            assert_eq!((segments[0].text.as_str(), guess(&segments[0])), (text, vec!["커스터머".to_owned()]));
            // 정리하기 전으로 돌아가도 바꾼 낱말을 안다.
            let undone = undo(&segments);
            put(&mut segments, undone.changed);
            assert_eq!((&segments[0].text, guess(&segments[0]).len()), (&one.text, 1));
        }
        // 바꾼 낱말을 사전에 넣었으면 사전을 따른다.
        let mut segments = vec![one.clone()];
        let tidied = tidy(&segments, &[entry("고객", "커스터머")], Rules::ALL);
        put(&mut segments, tidied.changed);
        assert_eq!((segments[0].text.as_str(), guess(&segments[0]).len()), ("다온텍에서 고객 얘기를 했어요.", 0));
        // 사용자가 고친 구간은 전처럼 그대로 둔다.
        let mut fixed = one.clone();
        let at = fixed.text.find("얘기").unwrap();
        assert!(fix::apply(&mut fixed, at..at + "얘기".len(), "이야기"));
        assert!(tidy(&[fixed], &[entry("다온테크", "다온텍")], Rules::ALL).changed.is_empty());
    }

    /// 눌러서 바꾼 말은 뒤의 부호를 품지 않는다. 앞의 말이 길어져도 그 자리에 남고, 되돌리면 잊을 짝도 그대로다.
    #[test]
    fn a_taken_offer_stays_beside_its_mark() {
        let offer = |heard: &str, text: &str, [wrong, right]: [&str; 2]| Offer {
            heard: heard.to_owned(),
            text: text.to_owned(),
            wrong: wrong.to_owned(),
            right: right.to_owned(),
        };
        let mut one = segment(0, "음 다온텍의 박지훈은, 박지훈과 왔어요.", 1);
        assert_eq!(fix::take(&mut one, &offer("박지훈은", "박지후는", ["박지훈", "박지후"])), 2);
        for (rules, text) in [
            (Rules::ALL, "다온테크놀로지의 박지후는, 박지후와 왔어요."),
            (Rules::NONE, "음 다온테크놀로지의 박지후는, 박지후와 왔어요."),
        ] {
            let mut segments = vec![one.clone()];
            let tidied = tidy(&segments, &[entry("다온테크놀로지", "다온텍")], rules);
            put(&mut segments, tidied.changed);
            assert_eq!(segments[0].text, text);
            let pair = Some(("박지훈".to_owned(), "박지후".to_owned()));
            assert!(fix::guesses(&segments[0]).iter().map(|guess| &guess.pair).eq([&pair, &pair]));
        }
    }

    /// 간투어를 빼지 않던 때에 받아쓴 기록.
    fn old(texts: &[&str]) -> Vec<Segment> {
        let mut segments: Vec<_> = texts.iter().enumerate().map(|(i, text)| segment(i as i32, text, 1)).collect();
        refine_all(&mut segments, Rules { fillers: false, ..Rules::ALL });
        segments
    }

    fn put(segments: &mut [Segment], changed: Vec<(usize, Segment)>) {
        changed.into_iter().for_each(|(index, segment)| segments[index] = segment);
    }

    fn texts(segments: &[Segment]) -> Vec<&str> {
        segments.iter().map(|segment| segment.text.as_str()).collect()
    }

    fn saved(segments: &[Segment]) -> String {
        serde_json::to_string(segments).unwrap()
    }

    #[test]
    fn an_old_record_gets_the_new_dictionary_and_rules_and_comes_back_the_same() {
        let first = old(&["음 다온테크에 보냈어요.", "그대로인 말이에요.", "어 다온테크 견적서예요."]);
        let mut segments = first.clone();
        let entries = [entry("다온텍", "다온테크")];
        let tidied = tidy(&segments, &entries, Rules::ALL);
        assert_eq!(tidied.changed.iter().map(|(index, _)| *index).collect::<Vec<_>>(), [0, 2]);
        put(&mut segments, tidied.changed);
        assert_eq!(texts(&segments), ["다온텍에 보냈어요.", "그대로인 말이에요.", "다온텍 견적서예요."]);
        assert_eq!(segments[0].said(), "음 다온텍에 보냈어요.");
        assert!(can_undo(&segments));

        // 파일에 적었다가 읽어도 되돌릴 수 있다.
        let mut segments: Vec<Segment> = serde_json::from_str(&saved(&segments)).unwrap();
        let undone = undo(&segments);
        assert_eq!(undone.left, 0);
        put(&mut segments, undone.changed);
        assert_eq!(saved(&segments), saved(&first));
        assert!(!can_undo(&segments));
    }

    /// 말을 쉰 자리의 마침표도 빠지고, 되돌리면 다시 생긴다.
    #[test]
    fn periods_left_by_pauses_are_removed_from_an_old_record() {
        let said = ["이번 행사는.", "다음 주 토요일에.", "시청 앞 광장에서 합니다."];
        let first: Vec<_> = said.iter().enumerate().map(|(i, text)| segment(i as i32, text, 1)).collect();
        let mut segments = first.clone();
        let tidied = tidy(&segments, &[], Rules::ALL);
        assert_eq!(tidied.places, 2);
        put(&mut segments, tidied.changed);
        assert_eq!(texts(&segments), ["이번 행사는", "다음 주 토요일에", "시청 앞 광장에서 합니다."]);
        let undone = undo(&segments);
        put(&mut segments, undone.changed);
        assert_eq!(segments, first);
    }

    #[test]
    fn places_are_counted_in_the_shown_text() {
        let segments = old(&["다온테크하고 음 다온테크 얘기를 어 했어요."]);
        let tidied = tidy(&segments, &[entry("다온텍", "다온테크")], Rules::ALL);
        assert_eq!(tidied.changed[0].1.text, "다온텍하고 다온텍 얘기를 했어요.");
        // 앞의 셋은 이어져 있어 한 곳이다.
        assert_eq!(tidied.places, 2);
    }

    #[test]
    fn nothing_to_change_keeps_the_last_undo() {
        let mut segments = old(&["음 사과요.", "배요."]);
        let tidied = tidy(&segments, &[], Rules::ALL);
        put(&mut segments, tidied.changed);
        assert_eq!(tidy(&segments, &[], Rules::ALL), Tidied::default());
        assert!(can_undo(&segments));
        // 다시 정리해 달라지면 그때의 것만 되돌린다.
        let tidied = tidy(&segments, &[entry("바나나", "배요")], Rules::ALL);
        put(&mut segments, tidied.changed);
        assert_eq!(texts(&segments), ["사과요.", "바나나."]);
        let undone = undo(&segments);
        put(&mut segments, undone.changed);
        assert_eq!(texts(&segments), ["사과요.", "배요."]);
    }

    #[test]
    fn what_the_user_fixed_or_kept_is_left_alone() {
        let mut segments = old(&["음 다온테크요.", "음 다온테크요.", "음 다온테크요."]);
        let at = segments[0].text.find("다온테크").unwrap();
        assert!(fix::apply(&mut segments[0], at..at + "다온테크".len(), "다온 테크"));
        // 고친 곳이 있어야 말한 그대로 쓸 수 있다.
        segments[1].set_refined(refine("음 다온테크요.", &[], None, Rules::ALL.for_segment()));
        segments[1].said.as_mut().unwrap().text = "음 다온테크요.".to_owned();
        segments[1].use_said(true);
        let first = segments.clone();
        let tidied = tidy(&segments, &[entry("다온텍", "다온테크")], Rules::ALL);
        assert_eq!(tidied.changed.iter().map(|(index, _)| *index).collect::<Vec<_>>(), [2]);
        put(&mut segments, tidied.changed);
        assert_eq!(segments[..2], first[..2]);
        assert_eq!(segments[2].text, "다온텍요.");
    }

    /// 두 구간에 걸쳐 고친 말은 직접 고친 구간을 바꾸지 못하면 다른 구간에서도 적용하지 않는다.
    #[test]
    fn a_correction_across_a_fixed_segment_is_not_half_applied() {
        let said = ["분리수거는 수요일이야.", "아니 목요일. 늦지 마."];
        let mut segments: Vec<_> = said.iter().enumerate().map(|(i, text)| segment(i as i32, text, 1)).collect();
        let whole = tidy(&segments, &[], Rules::ALL);
        assert_eq!(whole.changed.len(), 2);
        assert!(fix::apply(&mut segments[0], 0.."분리수거".len(), "재활용"));
        let first = segments[0].clone();
        let tidied = tidy(&segments, &[], Rules::ALL);
        put(&mut segments, tidied.changed);
        assert_eq!(segments[0], first);
        assert_eq!(segments[1].text, said[1]);
    }

    #[test]
    fn undoing_leaves_what_was_changed_after_tidying() {
        let mut segments = old(&["음 사과요.", "음 포도요.", "음 딸기요.", "음 수박요."]);
        let first = segments.clone();
        let tidied = tidy(&segments, &[], Rules::ALL);
        put(&mut segments, tidied.changed);
        assert!(fix::apply(&mut segments[0], 0.."사과".len(), "능금"));
        let changed = switch_said(&segments, 1, true, Rules::ALL);
        put(&mut segments, changed);
        let mut record = Record { segments, ..Record::default() };
        assert!(record.move_speaker(None, None, Reach::Onward { segment: 3, run: 0 }));
        let mut segments = record.segments;
        let last = segments[3].turns.clone();
        assert_ne!(last, first[3].turns);

        let undone = undo(&segments);
        assert_eq!(undone.left, 3);
        assert_eq!(undone.notice(), "되돌렸습니다. 직접 바꾼 3곳은 그대로 두었습니다");
        put(&mut segments, undone.changed);
        assert_eq!(texts(&segments), ["능금요.", "음 포도요.", "음 딸기요.", "수박요."]);
        assert_eq!(segments[3].turns, last);
        assert!(segments.iter().all(|segment| segment.before.is_none()));
    }

    /// 고친 것을 되돌려 정리한 직후와 같아졌으면 정리하기 전으로도 되돌린다.
    #[test]
    fn a_fix_that_was_undone_does_not_stop_undoing() {
        let mut segments = old(&["음 사과요."]);
        let first = segments.clone();
        let tidied = tidy(&segments, &[], Rules::ALL);
        put(&mut segments, tidied.changed);
        let tidy = segments[0].clone();
        assert!(fix::apply(&mut segments[0], 0.."사과".len(), "능금"));
        assert!(!can_undo(&segments));
        segments[0] = tidy;
        let undone = undo(&segments);
        put(&mut segments, undone.changed);
        assert_eq!(segments, first);
    }

    #[test]
    fn only_the_dictionary_is_used_when_formatting_is_off() {
        let mut segments = vec![segment(0, "음 다온테크 그 어 견적서요.", 1), segment(1, "음 사과요.", 1)];
        refine_all(&mut segments, Rules::ALL);
        let (first, edits) = (segments.clone(), segments[0].said.clone().unwrap().edits.len());
        assert!(edits > 0);
        let shown = segments[0].text.clone();
        let tidied = tidy(&segments, &[entry("다온소프트텍", "다온테크")], Rules::NONE);
        assert_eq!((tidied.changed.len(), tidied.places), (1, 1));
        put(&mut segments, tidied.changed);
        assert_eq!(segments[0].text, shown.replace("다온테크", "다온소프트텍"));
        assert_eq!(segments[0].said(), "음 다온소프트텍 그 어 견적서요.");
        assert_eq!(segments[0].said.as_ref().unwrap().edits.len(), edits);
        assert_eq!(segments[1], first[1]);
        let undone = undo(&segments);
        put(&mut segments, undone.changed);
        assert_eq!(segments, first);
    }

    /// 다듬은 말의 안쪽은 사전으로 고치지 않는다.
    #[test]
    fn the_dictionary_does_not_cut_a_refined_place() {
        let mut one = segment(0, "가나 다라", 1);
        let edit =
            crate::refine::Edit { start: 0, end: "가나 다".len(), kind: Kind::Notation, text: "바".to_owned() };
        one.said = Some(Said { text: one.text.clone(), edits: vec![edit], ..Said::default() });
        one.show_said();
        assert_eq!(tidy(&[one], &[entry("마바사", "다라")], Rules::NONE), Tidied::default());
    }

    #[test]
    fn an_hour_long_record_is_tidied_quickly() {
        let mut segments: Vec<_> = (0..900)
            .map(|i| segment(i, "음 다온테크에서 어 견적서를 다시 보내 주기로 했습니다.", i / 7 % 4 + 1))
            .collect();
        for i in (3..900).step_by(50) {
            assert!(fix::apply(&mut segments[i], 0.."음".len(), "네"));
        }
        let started = std::time::Instant::now();
        let tidied = tidy(&segments, &[entry("다온텍", "다온테크")], Rules::ALL);
        assert_eq!(tidied.changed.len(), 900 - 18);
        println!("{:?}", started.elapsed());
    }
}
