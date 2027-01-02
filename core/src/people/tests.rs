use super::*;
use crate::{
    moves::{HAND, Reach},
    speaker::{SpeakerTurn, Word},
    state::{Segment, SegmentState},
};

const MODEL: &str = "ears-1";
const NEW: i32 = HAND + 1;
/// 두 기록의 번호.
const TALK: u64 = 7;
const OTHER: u64 = 8;

/// 특징이 숫자 하나인 목소리.
fn voice(of: f32) -> Option<Voice> {
    Some(Voice { model: MODEL.to_owned(), traits: vec![of], ms: 60_000 })
}

/// 구간마다 낱말 넷을 말한 기록. 구간의 화자를 적는다.
fn talk(speakers: &[i32]) -> Record {
    let segment = |(id, &speaker): (usize, &i32)| Segment {
        id: id as i32,
        state: SegmentState::Done,
        text: "네, 좋아요. 그렇게 할게요.".to_owned(),
        audio_ms: 4_000,
        words: ["네,", "좋아요.", "그렇게", "할게요."]
            .iter()
            .zip(0..)
            .map(|(word, at)| Word { text: (*word).to_owned(), start_ms: at * 1_000, end_ms: (at + 1) * 1_000 })
            .collect(),
        turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 4_000 }],
        ..Segment::default()
    };
    Record { segments: speakers.iter().enumerate().map(segment).collect(), ..Record::default() }
}

fn names(list: &[(i32, &str)]) -> Vec<(i32, String)> {
    list.iter().map(|&(speaker, name)| (speaker, name.to_owned())).collect()
}

/// 화자 1은 서연, 2는 준호다. 3은 이름이 없다.
fn meeting() -> (Record, People) {
    let record =
        Record { names: names(&[(1, "서연"), (2, "준호")]), talk: Some(TALK), ..talk(&[1, 2, 3, 1, 2, 3]) };
    let mut people = People::default();
    assert!(people.name(TALK, 1, "서연", By::User, voice(1.0)));
    assert!(people.name(TALK, 2, "준호", By::User, voice(2.0)));
    (record, people)
}

/// 사람마다 가진 특징.
fn held(people: &People) -> Vec<(&str, Vec<f32>)> {
    people
        .voices(MODEL)
        .into_iter()
        .map(|(name, all)| (name, all.iter().map(|voice| voice.traits[0]).collect()))
        .collect()
}

/// 시험에서만 쓰는 견주기. 특징이 같은 사람을 찾는다.
fn recognize(people: &People, of: f32) -> Option<&str> {
    let same = |(_, all): &(&str, Vec<&Voice>)| all.iter().any(|voice| voice.traits == [of]);
    people.voices(MODEL).into_iter().find(same).map(|(name, _)| name)
}

#[test]
fn every_named_talk_adds_a_print_to_the_same_person() {
    let (_, mut people) = meeting();
    assert!(people.name(OTHER, 4, " 서연 ", By::User, voice(1.5)));
    assert_eq!(held(&people), [("서연", vec![1.0, 1.5]), ("준호", vec![2.0])]);
    let known = people.known();
    assert_eq!((known[0].talks, known[0].ms, known[1].talks), (2, 120_000, 1));
    // 같은 화자를 다시 들으면 하나 더하지 않고 바꾼다.
    people.name(OTHER, 4, "서연", By::User, voice(1.6));
    assert_eq!(held(&people)[0], ("서연", vec![1.0, 1.6]));
}

#[test]
fn the_app_adds_only_to_people_it_knows_and_never_over_the_user() {
    let (_, mut people) = meeting();
    assert!(people.name(OTHER, 1, "준호", By::App, voice(2.5)));
    assert!(!people.name(OTHER, 2, "하늘", By::App, voice(3.0)));
    assert!(!people.name(TALK, 1, "준호", By::App, voice(1.0)));
    assert_eq!(held(&people), [("서연", vec![1.0]), ("준호", vec![2.0, 2.5])]);
    // 앱이 잘못 붙인 이름을 사용자가 고친다.
    assert!(people.name(OTHER, 1, "서연", By::User, None));
    assert_eq!(held(&people), [("서연", vec![1.0, 2.5]), ("준호", vec![2.0])]);
}

#[test]
fn a_corrected_name_takes_its_print_along() {
    let (_, mut people) = meeting();
    assert!(people.name(TALK, 2, "하늘", By::User, None));
    // 잘못 적은 이름은 목록에 남지 않는다.
    assert_eq!(held(&people), [("서연", vec![1.0]), ("하늘", vec![2.0])]);
    assert_eq!(people.known().len(), 2);
    // 지문이 없던 화자는 들어야 한다.
    assert!(!people.name(TALK, 3, "지은", By::User, None) && !people.knows("지은"));
    assert!(people.name(TALK, 3, "지은", By::User, voice(3.0)));
}

#[test]
fn a_deleted_name_takes_its_print_away() {
    let (_, mut people) = meeting();
    people.name(OTHER, 1, "서연", By::User, voice(1.5));
    assert!(!people.name(TALK, 1, "", By::User, None));
    assert_eq!(held(&people), [("서연", vec![1.5]), ("준호", vec![2.0])]);
}

#[test]
fn merged_speakers_gather_at_the_person_they_became() {
    let (before, mut people) = meeting();
    let mut after = before.clone();
    assert!(after.move_speaker(Some(2), Some(1), Reach::All));
    assert_eq!(people.follow(TALK, &before, &after), []);
    assert_eq!(held(&people), [("서연", vec![1.0, 2.0])]);
    assert_eq!(people.known()[0].talks, 1);

    // 이름이 없는 화자와 합치면 누구의 목소리인지 모른다.
    let (before, mut people) = meeting();
    let mut after = before.clone();
    assert!(after.move_speaker(Some(2), Some(3), Reach::All));
    assert_eq!(people.follow(TALK, &before, &after), []);
    assert_eq!(held(&people), [("서연", vec![1.0])]);
}

#[test]
fn a_split_speaker_has_to_be_heard_again() {
    let (before, mut people) = meeting();
    people.name(OTHER, 1, "서연", By::User, voice(1.5));
    let mut after = before.clone();
    assert!(after.move_speaker(Some(1), None, Reach::Paragraph { segment: 3, run: 0 }));
    assert!(after.segments[3].turns.iter().all(|turn| turn.speaker == NEW));
    let again = people.follow(TALK, &before, &after);
    assert_eq!(again, names(&[(1, "서연")]));
    // 들을 소리가 없으면 빠진 채로 둔다.
    assert_eq!(held(&people), [("서연", vec![1.5]), ("준호", vec![2.0])]);
    assert!(people.name(TALK, 1, "서연", By::User, voice(1.1)));
    assert_eq!(held(&people)[0], ("서연", vec![1.5, 1.1]));
}

#[test]
fn words_given_to_another_speaker_take_both_prints_away() {
    let (before, mut people) = meeting();
    let mut after = before.clone();
    assert!(after.move_speaker(Some(1), Some(2), Reach::Paragraph { segment: 3, run: 0 }));
    assert_eq!(people.follow(TALK, &before, &after), names(&[(1, "서연"), (2, "준호")]));
    assert_eq!(held(&people), []);
}

#[test]
fn an_undone_merge_is_heard_again() {
    let (before, mut people) = meeting();
    let mut merged = before.clone();
    assert!(merged.move_speaker(Some(2), Some(1), Reach::All));
    people.follow(TALK, &before, &merged);
    let mut undone = merged.clone();
    assert!(undone.undo_move());
    assert_eq!(people.follow(TALK, &merged, &undone), names(&[(1, "서연"), (2, "준호")]));
}

#[test]
fn other_speakers_and_other_talks_stay() {
    let (before, mut people) = meeting();
    people.name(OTHER, 3, "하늘", By::User, voice(3.0));
    let mut after = before.clone();
    assert!(after.move_speaker(Some(3), None, Reach::Paragraph { segment: 5, run: 0 }));
    let kept = people.clone();
    assert_eq!(people.follow(TALK, &before, &after), []);
    assert_eq!(held(&people).len(), 3);
    assert_eq!(people.known(), kept.known());
    assert_eq!(people.follow(OTHER, &before, &before), []);
    assert_eq!(held(&people).len(), 3);
}

#[test]
fn a_renamed_person_keeps_the_prints_and_joins_one_of_the_same_name() {
    let (before, mut people) = meeting();
    assert!(people.rename("서연", " 서연(영업) "));
    assert!(!people.rename("없음", "하늘") && !people.rename("준호", " "));
    // 지난 기록에는 앞의 이름이 있다. 그 기록에서 화자를 합쳐도 앞의 이름이 되살아나지 않는다.
    let mut after = before.clone();
    assert!(after.move_speaker(Some(2), Some(1), Reach::All));
    people.follow(TALK, &before, &after);
    assert_eq!(held(&people), [("서연(영업)", vec![1.0, 2.0])]);

    let (_, mut people) = meeting();
    assert!(people.rename("준호", "서연"));
    assert_eq!(held(&people), [("서연", vec![1.0, 2.0])]);
}

#[test]
fn a_removed_person_is_forgotten_until_named_again() {
    let (before, mut people) = meeting();
    people.remove("서연");
    assert_eq!((recognize(&people, 1.0), recognize(&people, 2.0)), (None, Some("준호")));
    // 그 기록의 화자를 고쳐도 되살아나지 않는다.
    let mut after = before.clone();
    assert!(after.move_speaker(Some(1), None, Reach::Paragraph { segment: 3, run: 0 }));
    assert_eq!(people.follow(TALK, &before, &after), []);
    let mut after = before.clone();
    assert!(after.move_speaker(Some(2), Some(1), Reach::All));
    people.follow(TALK, &before, &after);
    assert_eq!(held(&people), []);
    assert!(people.name(TALK, 1, "서연", By::User, voice(1.0)));
    assert_eq!(recognize(&people, 1.0), Some("서연"));
}

#[test]
fn prints_of_another_model_are_heard_again_or_dropped() {
    let (_, mut people) = meeting();
    people.name(OTHER, 1, "준호", By::User, voice(2.5));
    let heard = |speaker: i32| {
        let mut heard = Heard::default();
        heard.add(speaker, Piece { traits: vec![1.0], ms: 50_000 });
        heard
    };
    assert!(people.outdated(MODEL).is_empty());
    assert_eq!(people.outdated("ears-2"), BTreeSet::from([TALK, OTHER]));
    // 준호의 말은 다시 들어도 짧아서 구하지 못했다.
    people.renew(TALK, &heard(1), "ears-2");
    assert_eq!(people.outdated("ears-2"), BTreeSet::from([OTHER]));
    people.drop_outdated("ears-2", |_| true);
    assert_eq!(people.outdated("ears-2"), BTreeSet::from([OTHER]));
    // 녹음이 없으면 버리고, 이름은 남긴다.
    people.drop_outdated("ears-2", |_| false);
    assert_eq!(people.known()[1], Known { name: "준호".to_owned(), talks: 0, ms: 0 });
    assert_eq!(people.voices("ears-2").len(), 1);
    // 다른 사람을 고쳐도 남는다.
    people.name(TALK, 1, "하늘", By::User, None);
    assert!(people.knows("준호") && !people.knows("서연"));
    // 그사이에 지운 지문은 다시 생기지 않는다.
    people.remove("하늘");
    people.renew(TALK, &heard(1), "ears-2");
    assert_eq!(people.voices("ears-2"), []);
}

#[test]
fn traits_do_not_reach_the_log() {
    let (_, people) = meeting();
    let log = format!("{people:?}");
    assert!(log.contains("Voice") && !log.contains("1.0") && !log.contains(MODEL), "{log}");
}

#[test]
fn someone_always_talked_over_stays_who_they_are() {
    let (mut before, mut people) = meeting();
    people.name(TALK, 3, "하늘", By::User, voice(3.0));
    // 준호가 말할 때마다 하늘도 함께 말했다.
    for segment in &mut before.segments {
        if segment.turns[0].speaker == 2 {
            segment.turns.push(SpeakerTurn { speaker: 3, start_ms: 0, end_ms: 4_000 });
        }
    }
    assert_eq!(people.follow(TALK, &before, &before), []);
    assert_eq!(held(&people), [("서연", vec![1.0]), ("준호", vec![2.0]), ("하늘", vec![3.0])]);
}

/// 특징은 방향이다. `degrees`만큼 기울어진 것을 만든다.
fn turned(degrees: f32) -> Vec<f32> {
    let (up, right) = degrees.to_radians().sin_cos();
    vec![right, up]
}

fn leaning(degrees: f32) -> Option<Voice> {
    Some(Voice { model: MODEL.to_owned(), traits: turned(degrees), ms: 60_000 })
}

/// 20도보다 가까운 사람을 찾고, 10도보다 가까우면 확실하다고 한다.
struct Near;

impl Ears for Near {
    fn model(&self) -> &str {
        MODEL
    }

    fn hear(&self, _: &[f32]) -> Option<Vec<f32>> {
        None
    }

    fn recognize(&self, voice: &Voice, _: u64, known: &[(&str, Vec<&Voice>)]) -> Option<Likeness> {
        let near = |all: &[&Voice]| all.iter().map(|of| dot(&of.traits, &voice.traits)).fold(f32::MIN, f32::max);
        let scores = known.iter().map(|(_, all)| near(all)).enumerate();
        let (index, score) = scores.max_by(|a, b| a.1.total_cmp(&b.1))?;
        let within = |degrees: f32| score > degrees.to_radians().cos();
        within(20.0).then_some(Likeness { index, score, sure: within(10.0) })
    }
}

/// 서연은 0도, 준호는 90도다.
fn two() -> People {
    let mut people = People::default();
    assert!(people.name(TALK, 1, "서연", By::User, leaning(0.0)));
    assert!(people.name(TALK, 2, "준호", By::User, leaning(90.0)));
    people
}

fn heard(voices: &[(i32, f32)]) -> Heard {
    let mut heard = Heard::default();
    voices.iter().for_each(|&(speaker, of)| heard.add(speaker, Piece { traits: turned(of), ms: 60_000 }));
    heard
}

fn guess(speaker: i32, name: &str, sure: bool) -> Guess {
    Guess { speaker, name: name.to_owned(), sure }
}

#[test]
fn known_people_are_named_once_and_strangers_are_not() {
    let people = two();
    let record = talk(&[1, 2, 3, 1, 2, 3]);
    let voices = heard(&[(1, 78.0), (2, 87.0), (3, 200.0)]);
    // 화자 둘이 한 사람으로 보이면 더 닮은 쪽에만 붙인다.
    assert_eq!(record.recognize(&voices, &[], &people, &Near), [guess(2, "준호", true)]);
    // 이미 나온 이름은 더 닮은 화자가 나와도 옮기지 않는다.
    let kept = names(&[(1, "준호")]);
    assert_eq!(record.recognize(&voices, &kept, &people, &Near), []);
    // 사용자가 쓴 이름도 또 붙이지 않는다.
    let named = Record { names: names(&[(3, "준호")]), ..record.clone() };
    assert_eq!(named.recognize(&voices, &[], &people, &Near), []);
    // 혼자 말한 글에는 이름이 나오지 않는다.
    assert_eq!(talk(&[1, 1]).recognize(&heard(&[(1, 0.0)]), &[], &people, &Near), []);
}

#[test]
fn names_are_settled_at_once_when_the_talk_ends() {
    let people = two();
    let settle = |shown: &[(i32, &str)], voices: &[(i32, f32)]| {
        let mut record = Record { guessed: names(shown), ..talk(&[1, 2, 3, 1, 2, 3]) };
        let found = record.settle_guesses(&heard(voices), &people, &Near);
        (found, record.guessed)
    };
    // 말하는 동안 잘못 붙인 이름이 맞는 화자에게 간다. 듣지 못한 화자의 이름은 둔다.
    let (found, guessed) = settle(&[(1, "준호"), (3, "하늘")], &[(1, 15.0), (2, 90.0)]);
    assert_eq!(found, [guess(2, "준호", true), guess(1, "서연", false)]);
    assert_eq!(guessed, names(&[(3, "하늘"), (2, "준호"), (1, "서연")]));
    // 마친 뒤에 누구인지 모르게 되어도 보이던 이름은 번호로 돌아가지 않고, 거기에서 배우지도 않는다.
    assert_eq!(settle(&[(1, "서연")], &[(1, 40.0), (2, 200.0)]), (vec![], names(&[(1, "서연")])));
    // 다른 사람이었으면 그 이름이 된다.
    assert_eq!(settle(&[(1, "서연")], &[(1, 90.0)]), (vec![guess(1, "준호", true)], names(&[(1, "준호")])));
    // 그 사람이 다른 화자였으면 보이던 이름은 없어진다.
    assert_eq!(settle(&[(1, "서연")], &[(1, 40.0), (2, 0.0)]), (vec![guess(2, "서연", true)], names(&[(2, "서연")])));
    // 듣지 못한 화자의 이름은 다른 화자에게 주지 않는다.
    assert_eq!(settle(&[(3, "서연")], &[(1, 0.0)]), (vec![], names(&[(3, "서연")])));
    // 사용자가 그 이름을 다른 화자에게 썼으면 겹쳐 남기지 않는다.
    let mut record = Record { names: names(&[(2, "서연")]), guessed: names(&[(1, "서연")]), ..talk(&[1, 2, 1, 2]) };
    assert_eq!(record.settle_guesses(&heard(&[(1, 40.0)]), &people, &Near), []);
    assert_eq!(record.shown_names(), names(&[(2, "서연")]));
    // 사용자가 앱이 붙인 이름을 지웠으면 더 붙이지 않는다.
    let mut record = Record { unguessed: true, guessed: names(&[(1, "서연")]), ..talk(&[1, 2, 1, 2]) };
    assert_eq!(record.settle_guesses(&heard(&[(2, 90.0)]), &people, &Near), []);
    assert_eq!(record.guessed, names(&[(1, "서연")]));
}

#[test]
fn pieces_follow_their_speakers() {
    let mut voices = heard(&[(1, 0.0), (2, 90.0)]);
    let (before, _) = meeting();
    let mut after = before.clone();
    assert!(after.move_speaker(Some(2), Some(1), Reach::All));
    voices.follow(&before, &after);
    assert_eq!((voices.ms(1), voices.ms(2)), (120_000, 0));
    let merged = after.clone();
    assert!(after.undo_move());
    voices.follow(&merged, &after);
    assert_eq!(voices, Heard::default());
}

#[test]
fn a_voice_is_mixed_by_length_without_the_odd_pieces() {
    let mut voices = Heard::default();
    let angle = |voices: &Heard| {
        let voice = voices.voice(1, MODEL).unwrap();
        (voice.traits[1].atan2(voice.traits[0]).to_degrees().round(), voice.ms)
    };
    for (degrees, ms) in [(0.0, 1_500), (4.0, 4_000), (-4.0, 4_000), (2.0, 4_000)] {
        voices.add(1, Piece { traits: turned(degrees), ms });
    }
    assert_eq!(angle(&voices), (1.0, 13_500));
    // 다른 사람의 말이 섞인 조각은 버린다.
    voices.add(1, Piece { traits: turned(120.0), ms: 4_000 });
    assert_eq!((angle(&voices), voices.ms(1)), ((1.0, 13_500), 17_500));
    assert!(voices.voice(2, MODEL).is_none());
}

#[test]
fn only_what_one_person_says_alone_is_heard() {
    let turn = |speaker, start_ms, end_ms| SpeakerTurn { speaker, start_ms, end_ms };
    let turns = [turn(1, 0, 6_000), turn(2, 2_000, 3_000), turn(3, 5_500, 9_000), turn(2, 2_500, 2_700)];
    assert_eq!(alone(&turns), [turn(1, 0, 2_000), turn(1, 3_000, 5_500), turn(3, 6_000, 9_000)]);
    // 길게 이어 말한 것은 나눈다.
    assert_eq!(
        alone(&[turn(1, 1_000, 11_000)]),
        [turn(1, 1_000, 4_333), turn(1, 4_333, 7_666), turn(1, 7_666, 11_000)]
    );
    assert_eq!(alone(&[turn(1, 0, 1_199), turn(2, 2_000, 7_900)]), [turn(2, 2_000, 7_900)]);
}

#[test]
fn a_removed_person_can_be_put_back() {
    let (_, mut people) = meeting();
    let before = people.clone();
    let removed = people.remove("서연").unwrap();
    assert!(!people.learn(TALK, 1, "서연", voice(1.0)) && !people.knows("서연"));
    people.restore(removed);
    assert_eq!(people, before);
    assert!(people.remove("없음").is_none());
}

#[test]
fn a_removed_or_renamed_person_returns_only_when_the_user_says_so() {
    let (_, mut people) = meeting();
    people.remove("서연");
    assert!(people.rename("준호", "지은"));
    for name in ["서연", "준호"] {
        // 이 사람들을 본 적이 없는 기록에서도 배우지 않는다.
        assert!(!people.learn(OTHER, 5, name, voice(1.0)) && !people.knows(name), "{name}");
        people.welcome(name);
        assert!(people.learn(OTHER, 5, name, voice(1.0)), "{name}");
    }
    // 지운 이름은 파일에 글자로 남지 않는다.
    people.remove("서연");
    assert!(!serde_json::to_string(&people).unwrap().contains("서연"));
}

#[test]
fn a_speaker_is_compared_only_when_enough_more_was_heard() {
    let mut voices = Heard::default();
    let mut asked = Vec::new();
    for second in 1..=70 {
        let before = voices.clone();
        voices.add(1, Piece { traits: turned(0.0), ms: 1_000 });
        if voices.due(&before).ms(1) > 0 {
            asked.push(second);
        }
    }
    assert_eq!(asked, [3, 5, 8, 12, 20, 30, 60]);
    let before = voices.clone();
    voices.add(2, Piece { traits: turned(0.0), ms: 9_000 });
    assert_eq!((voices.due(&before).ms(1), voices.due(&before).ms(2)), (0, 9_000));
}
