use std::{collections::HashSet, fs, path::Path};

use tempfile::TempDir;
use verbatim_core::{
    audio::{encode_pcm, wav_header},
    import::Origin,
    ipc::Command,
    moves::Reach,
    people::{Likeness, Voice, dot},
    state::SegmentState,
};
use verbatim_engine::{diarizer::Span, followup::Speakers};

use super::*;
use crate::{
    controller::{
        dividing::Ear,
        session::tests::{controller, finish, start, stop},
    },
    people::Voices,
};

/// 목소리 대신 소리의 크기로 사람을 가린다. 크기 0.1이 18도다. 9도보다 가까우면 그 사람이고, 4도보다 가까우면 확실하다.
struct Loudness(&'static str);

/// 소리의 크기 `of`의 특징.
fn traits(of: f32) -> Vec<f32> {
    let (up, right) = (of * 180.0).to_radians().sin_cos();
    vec![right, up]
}

impl Ears for Loudness {
    fn model(&self) -> &str {
        self.0
    }

    fn hear(&self, sound: &[f32]) -> Option<Vec<f32>> {
        Some(traits(sound.iter().sum::<f32>() / sound.len() as f32))
    }

    fn recognize(&self, voice: &Voice, _: u64, known: &[(&str, Vec<&Voice>)]) -> Option<Likeness> {
        let near = |all: &[&Voice]| all.iter().map(|of| dot(&of.traits, &voice.traits)).fold(f32::MIN, f32::max);
        let all = known.iter().map(|(_, all)| near(all)).enumerate();
        let (index, score) = all.max_by(|a, b| a.1.total_cmp(&b.1))?;
        let within = |degrees: f32| score > degrees.to_radians().cos();
        within(9.0).then_some(Likeness { index, score, sure: within(4.0) })
    }
}

const SEOYEON: f32 = 0.1;
const JUNHO: f32 = 0.3;
const STRANGER: f32 = 0.6;
const RECORD: u64 = 7;

fn listen(controller: &Controller) {
    *controller.ears.write().unwrap() = Some(Arc::new(Loudness("ears-1")));
}

fn known(controller: &Controller) -> Vec<(String, usize)> {
    let people = controller.voices.read(|people| people.known());
    people.into_iter().map(|person| (person.name, person.talks)).collect()
}

fn list(people: &[(&str, usize)]) -> Vec<(String, usize)> {
    people.iter().map(|&(name, talks)| (name.to_owned(), talks)).collect()
}

fn names(list: &[(i32, &str)]) -> Vec<(i32, String)> {
    list.iter().map(|&(speaker, name)| (speaker, name.to_owned())).collect()
}

/// 전에 이름을 붙인 사람.
fn meet(controller: &Controller, people: &[(&str, f32)]) {
    for (talk, &(name, of)) in people.iter().enumerate() {
        let voice = Voice { model: "ears-1".to_owned(), traits: traits(of), ms: 1_000 };
        let change = controller.voices.change(|all| all.name(talk as u64, 1, name, By::User, Some(voice)));
        assert!(change.unwrap());
    }
}

/// 구간 `id`에서 화자 `speaker`가 `of`의 크기로 2초 말했다.
fn say(controller: &Controller, id: i32, speaker: i32, of: f32) {
    controller.start_segment(id, 0);
    finish(controller, id, "그렇게 할게요.");
    let turns = vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 2_000 }];
    controller.on_speakers(Speakers { id, turns, pcm: vec![of; 2_000 * SAMPLES_PER_MS], wall_ms: 1 });
}

fn shown(controller: &Controller) -> Vec<(i32, String)> {
    controller.view.read(|s| s.session.as_ref().unwrap().names.clone())
}

fn load(controller: &Controller, id: u64) -> Record {
    controller.records.lock().unwrap().load(id).unwrap()
}

fn write_tape(path: &Path, voices: &[f32]) {
    let sound: Vec<f32> = voices.iter().flat_map(|&of| vec![of; 2 * SAMPLE_RATE]).collect();
    let mut bytes = wav_header(sound.len() as u64).to_vec();
    encode_pcm(&sound, &mut bytes);
    fs::write(path, bytes).unwrap();
}

/// 2초마다 화자가 바뀌는 녹음이 있는 지난 기록. 화자와 그 목소리를 적는다.
fn keep(controller: &Controller, record: Record, voices: &[(i32, f32)]) {
    let segment = |(id, &(speaker, _)): (usize, &(i32, f32))| Segment {
        id: id as i32,
        state: SegmentState::Done,
        text: "그렇게 할게요.".to_owned(),
        audio_ms: 2_000,
        at_ms: Some(id as u64 * 2_000),
        turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 2_000 }],
        ..Segment::default()
    };
    let record = Record { segments: voices.iter().enumerate().map(segment).collect(), ..record };
    let mut records = controller.records.lock().unwrap();
    write_tape(&records.make_tape(record.id).unwrap(), &voices.iter().map(|(_, of)| *of).collect::<Vec<_>>());
    records.save(&record).unwrap();
}

fn hear_all(controller: &Controller) {
    while let Some(due) = controller.next_due() {
        controller.hear_due(&due);
    }
}

fn full() -> Power {
    Power { plugged: true, percent: Some(100), heat: 0 }
}

fn learn_old(controller: &Controller) {
    let mut tried = HashSet::new();
    while let Some(old) = controller.next_old(&tried) {
        assert!(controller.hear_old(old, &full));
        tried.insert(old.record());
    }
}

fn ready() -> (&'static Controller, TempDir) {
    let (controller, dir) = controller();
    listen(controller);
    (controller, dir)
}

#[test]
fn a_known_person_is_named_while_talking_and_written_when_it_ends() {
    let (controller, dir) = ready();
    meet(controller, &[("서연", SEOYEON), ("준호", JUNHO)]);
    let id = start(controller, false, Source::App, true, 0);
    say(controller, 0, 1, SEOYEON);
    // 혼자 말하는 동안에는 이름을 보이지 않는다.
    assert_eq!(shown(controller), []);
    say(controller, 1, 2, STRANGER);
    say(controller, 2, 1, SEOYEON);
    assert_eq!(shown(controller), names(&[(1, "서연")]));
    // 도중에 앱이 끝나면 번호로 남고, 아무것도 배우지 않는다.
    assert_eq!(load(controller, id).shown_names(), []);
    assert_eq!(known(controller), list(&[("서연", 1), ("준호", 1)]));
    stop(controller);
    let record = load(controller, id);
    assert_eq!((record.names, record.guessed), (vec![], names(&[(1, "서연")])));
    assert_eq!(known(controller), list(&[("서연", 2), ("준호", 1)]));
    let file = fs::read_to_string(dir.path().join("files/people.json")).unwrap();
    assert!(!file.contains(&id.to_string()), "the time of the talk must not be kept");
}

#[test]
fn a_shown_name_stays_until_the_end() {
    let (controller, _dir) = ready();
    meet(controller, &[("서연", SEOYEON)]);
    let id = start(controller, false, Source::App, true, 0);
    say(controller, 0, 1, SEOYEON + 0.04);
    say(controller, 1, 2, SEOYEON);
    // 3초가 쌓이기 전에는 견주지 않는다.
    assert_eq!(shown(controller), []);
    say(controller, 2, 2, SEOYEON);
    assert_eq!(shown(controller), names(&[(2, "서연")]));
    say(controller, 3, 1, SEOYEON - 0.04);
    say(controller, 4, 2, SEOYEON + 0.06);
    say(controller, 5, 2, SEOYEON + 0.06);
    assert_eq!(shown(controller), names(&[(2, "서연")]));
    // 마친 뒤에는 더 닮은 화자에게 간다. 끝난 기록의 화면도 함께 바뀐다.
    stop(controller);
    assert_eq!((load(controller, id).guessed, shown(controller)), (names(&[(1, "서연")]), names(&[(1, "서연")])));
}

#[test]
fn a_name_given_while_talking_is_learned_only_when_it_ends() {
    let (controller, _dir) = ready();
    meet(controller, &[("서연", SEOYEON)]);
    let id = start(controller, false, Source::App, true, 0);
    say(controller, 0, 1, SEOYEON);
    say(controller, 1, 2, JUNHO);
    controller.name_speaker(id, 2, "준호");
    controller.name_speaker(id, 1, "하늘");
    assert_eq!(known(controller), list(&[("서연", 1)]));
    // 사용자가 붙인 이름은 앱이 바꾸지 않는다.
    say(controller, 2, 1, SEOYEON);
    let given = names(&[(2, "준호"), (1, "하늘")]);
    assert_eq!(shown(controller), given);
    stop(controller);
    assert_eq!((load(controller, id).names, load(controller, id).guessed), (given, vec![]));
    assert_eq!(known(controller), list(&[("서연", 1), ("준호", 1), ("하늘", 1)]));
}

#[test]
fn a_record_the_app_died_in_is_learned_from_when_the_user_names_it() {
    let (controller, _dir) = ready();
    keep(controller, Record { id: RECORD, ..Record::default() }, &[(1, SEOYEON), (2, JUNHO)]);
    controller.name_speaker(RECORD, 1, "서연");
    assert_eq!(known(controller), []);
    hear_all(controller);
    assert_eq!(known(controller), list(&[("서연", 1)]));
    controller.name_speaker(RECORD, 1, "지은");
    assert_eq!((known(controller), controller.next_due()), (list(&[("지은", 1)]), None));
    controller.name_speaker(RECORD, 1, "");
    assert_eq!((known(controller), controller.next_due()), (vec![], None));
}

#[test]
fn a_talk_without_a_recording_is_learned_from_until_the_next_one() {
    let (controller, _dir) = ready();
    let talk = |first: i32| {
        let id = start(controller, false, Source::App, true, first);
        say(controller, first, 1, SEOYEON);
        say(controller, first + 1, 2, JUNHO);
        stop(controller);
        id
    };
    let first = talk(0);
    controller.name_speaker(first, 1, "서연");
    assert_eq!(known(controller), list(&[("서연", 1)]));
    let second = talk(2);
    assert_eq!(load(controller, second).guessed, names(&[(1, "서연")]));
    // 앞의 말은 이제 들을 수 없다.
    controller.name_speaker(first, 2, "준호");
    hear_all(controller);
    assert_eq!(known(controller), list(&[("서연", 2)]));
}

#[test]
fn a_talk_that_is_not_kept_is_learned_from_only_when_the_user_names_it() {
    let (controller, _dir) = ready();
    controller.view.update(|s| s.settings.keep = Keep::Never);
    meet(controller, &[("서연", SEOYEON)]);
    let id = start(controller, false, Source::App, true, 0);
    say(controller, 0, 1, SEOYEON);
    say(controller, 1, 2, JUNHO);
    stop(controller);
    assert_eq!((shown(controller), known(controller)), (names(&[(1, "서연")]), list(&[("서연", 1)])));
    controller.name_speaker(id, 2, "준호");
    assert_eq!(known(controller), list(&[("서연", 1), ("준호", 1)]));
}

#[test]
fn old_records_are_learned_from_once_and_a_removed_person_does_not_return() {
    let (controller, _dir) = ready();
    let old = |id, list: &[(i32, &str)]| Record { id, names: names(list), ..Record::default() };
    keep(controller, old(1, &[(1, "서연")]), &[(1, SEOYEON), (2, JUNHO)]);
    keep(controller, old(2, &[(1, "서연"), (2, "준호")]), &[(1, SEOYEON), (2, JUNHO)]);
    // 충전하지 않으면 하지 않는다.
    let old = controller.next_old(&HashSet::new()).unwrap();
    assert!(!controller.hear_old(old, &|| Power { plugged: false, ..full() }));
    learn_old(controller);
    assert_eq!(known(controller), list(&[("서연", 2), ("준호", 1)]));
    // 이름이 적힌 지난 기록은 그대로지만 다시 배우지 않는다.
    controller.act(Command::RemovePerson("서연".to_owned()));
    learn_old(controller);
    assert_eq!((known(controller), load(controller, 1).names), (list(&[("준호", 1)]), names(&[(1, "서연")])));
    controller.act(Command::RestorePerson);
    assert_eq!(known(controller), list(&[("서연", 2), ("준호", 1)]));
    // 아직 배우지 않은 기록에서도 되살아나지 않는다.
    let old = Record { id: 3, names: names(&[(1, "준호")]), ..Record::default() };
    keep(controller, old, &[(1, JUNHO), (2, SEOYEON)]);
    controller.act(Command::RemovePerson("준호".to_owned()));
    learn_old(controller);
    assert_eq!(known(controller), list(&[("서연", 2)]));
}

#[test]
fn a_recording_transcribed_again_teaches_only_what_the_user_names() {
    let (controller, _dir) = ready();
    meet(controller, &[("서연", SEOYEON)]);
    let file = Origin { again: Some(1), ..Origin::default() };
    let record = Record { id: RECORD, file: Some(file), names: names(&[(2, "준호")]), ..Record::default() };
    keep(controller, record, &[(1, SEOYEON), (2, JUNHO)]);
    learn_old(controller);
    controller.owe_hearing(Due::Names(RECORD));
    hear_all(controller);
    assert_eq!(load(controller, RECORD).guessed, names(&[(1, "서연")]));
    assert_eq!(known(controller), list(&[("서연", 1)]));
    controller.name_speaker(RECORD, 2, "하늘");
    hear_all(controller);
    assert_eq!(known(controller), list(&[("서연", 1), ("하늘", 1)]));
}

/// 처음부터 끝까지 들은 뒤, 구간의 차례마다 정해 둔 화자를 답한다.
struct Told(Vec<i32>);

impl Ear for Told {
    fn listen(&mut self, _: &[f32]) -> Result<(), String> {
        Ok(())
    }

    fn speakers(&mut self, spans: &[Span]) -> Found {
        let turn = |speaker| vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 2_000 }];
        spans.iter().zip(&self.0).map(|(&(id, ..), &speaker)| (id, turn(speaker))).collect()
    }
}

#[test]
fn a_divided_record_gets_its_speakers_and_names_together() {
    let (controller, _dir) = ready();
    meet(controller, &[("서연", SEOYEON), ("준호", JUNHO)]);
    // 말하는 동안 서연이 둘로 나뉘었고, 준호의 이름이 다른 사람에게 붙었다.
    let record = Record { id: RECORD, owed: Some(0), guessed: names(&[(3, "준호")]), ..Record::default() };
    keep(controller, record, &[(1, SEOYEON), (2, JUNHO), (3, SEOYEON), (4, STRANGER)]);
    controller.divide_one_owed(RECORD, Told(vec![1, 2, 1, 4]), &full);
    let record = load(controller, RECORD);
    assert_eq!(record.segments.iter().map(|s| s.turns[0].speaker).collect::<Vec<_>>(), [1, 2, 1, 4]);
    assert_eq!((record.names.len(), record.guessed.len(), record.owed), (0, 2, None));
    assert!([(1, "서연"), (2, "준호")].iter().all(|(at, name)| record.guessed.contains(&(*at, (*name).to_owned()))));
    assert_eq!(known(controller), list(&[("서연", 2), ("준호", 2)]));
}

#[test]
fn a_name_the_user_took_off_is_not_put_back() {
    let (controller, _dir) = ready();
    meet(controller, &[("서연", SEOYEON)]);
    let record = Record { id: RECORD, owed: Some(0), guessed: names(&[(1, "서연")]), ..Record::default() };
    keep(controller, record, &[(1, SEOYEON), (2, JUNHO), (3, SEOYEON)]);
    controller.name_speaker(RECORD, 1, "");
    controller.divide_one_owed(RECORD, Told(vec![1, 2, 1]), &full);
    let record = load(controller, RECORD);
    assert_eq!((record.shown_names(), record.segments[2].turns[0].speaker), (vec![], 1));
    assert_eq!(known(controller), list(&[("서연", 1)]));
}

#[test]
fn a_split_speaker_is_heard_again_from_the_recording() {
    let (controller, _dir) = ready();
    let record = Record { id: RECORD, names: names(&[(1, "서연"), (2, "준호")]), ..Record::default() };
    keep(controller, record, &[(1, SEOYEON), (2, JUNHO), (1, STRANGER), (2, JUNHO)]);
    learn_old(controller);
    let loudness = |voice: &Voice| voice.traits[1].atan2(voice.traits[0]).to_degrees() / 180.0;
    let traits =
        || controller.voices.read(|people| people.voices("ears-1").iter().map(|(_, v)| loudness(v[0])).collect());
    let close = |a: Vec<f32>, b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    assert!(close(traits(), &[(SEOYEON + STRANGER) / 2.0, JUNHO]));
    // 셋째 구간은 다른 사람의 말이었다.
    let reach = Reach::Paragraph { segment: 2, run: 0 };
    controller.act(Command::MoveSpeaker { record: RECORD, from: Some(1), to: None, reach });
    assert!(close(traits(), &[JUNHO]));
    hear_all(controller);
    assert!(close(traits(), &[JUNHO, SEOYEON]));
    controller.act(Command::MoveSpeaker { record: RECORD, from: Some(2), to: Some(1), reach: Reach::All });
    assert_eq!((known(controller), controller.next_due()), (list(&[("서연", 1)]), None));
}

#[test]
fn voices_of_another_model_are_heard_again_while_charging() {
    let (controller, _dir) = ready();
    meet(controller, &[("준호", JUNHO)]);
    let record = Record { id: RECORD, names: names(&[(1, "서연")]), ..Record::default() };
    keep(controller, record, &[(1, SEOYEON), (2, STRANGER)]);
    learn_old(controller);
    *controller.ears.write().unwrap() = Some(Arc::new(Loudness("ears-2")));
    learn_old(controller);
    // 녹음이 없는 준호는 이름만 남는다.
    assert_eq!(known(controller), list(&[("준호", 0), ("서연", 1)]));
    assert_eq!(controller.voices.read(|people| people.voices("ears-2").len()), 1);
}

#[test]
fn without_the_model_speakers_keep_their_numbers() {
    let (controller, dir) = controller();
    meet(controller, &[("서연", SEOYEON)]);
    let id = start(controller, false, Source::App, true, 0);
    say(controller, 0, 1, SEOYEON);
    say(controller, 1, 2, JUNHO);
    stop(controller);
    controller.name_speaker(id, 2, "준호");
    let record = load(controller, id);
    assert_eq!((record.guessed, record.talk), (vec![], None));
    assert_eq!((known(controller), controller.next_due()), (list(&[("서연", 1)]), None));
    // 기록을 모두 지워도 아는 사람은 남는다.
    controller.act(Command::ClearRecords);
    let people = Voices::open(&dir.path().join("files"), controller.learned.key).read(|people| people.known());
    assert_eq!(people.len(), 1);
}

#[test]
fn voices_heard_without_a_recording_follow_merged_speakers() {
    let (controller, _dir) = ready();
    let record = start(controller, false, Source::App, true, 0);
    for (id, speaker, of) in [(0, 1, SEOYEON), (1, 2, JUNHO), (2, 3, SEOYEON)] {
        say(controller, id, speaker, of);
    }
    stop(controller);
    controller.act(Command::MoveSpeaker { record, from: Some(3), to: Some(1), reach: Reach::All });
    controller.name_speaker(record, 1, "서연");
    let people = controller.voices.read(|people| people.known());
    assert_eq!(people.iter().map(|person| person.ms).collect::<Vec<_>>(), [4_000]);
}

/// 이름을 붙인 뒤 녹음을 듣기 전이나 말하는 중에 목록에서 지우거나 바꾼 이름은 되살아나지 않는다.
#[test]
fn a_person_removed_or_renamed_in_the_meantime_does_not_return() {
    let remove = || Command::RemovePerson("서연".to_owned());
    let rename = || Command::RenamePerson { old: "서연".to_owned(), new: "수아".to_owned() };
    for (command, left) in [(remove(), list(&[])), (rename(), list(&[("수아", 1)]))] {
        // 녹음을 들을 일이 남았다.
        let (controller, _dir) = ready();
        meet(controller, &[("서연", SEOYEON)]);
        keep(controller, Record { id: RECORD, ..Record::default() }, &[(1, SEOYEON), (2, JUNHO), (1, JUNHO)]);
        controller.name_speaker(RECORD, 1, "서연");
        controller.act(command.clone());
        hear_all(controller);
        assert_eq!(known(controller), left, "{command:?}");
        // 그 기록의 화자를 나눠도 같다.
        let reach = Reach::Paragraph { segment: 2, run: 0 };
        controller.act(Command::MoveSpeaker { record: RECORD, from: Some(1), to: Some(2), reach });
        hear_all(controller);
        assert_eq!(known(controller), left, "{command:?}");
        // 사용자가 다시 붙이면 배운다.
        controller.name_speaker(RECORD, 1, "서연");
        hear_all(controller);
        assert!(known(controller).contains(&("서연".to_owned(), 1)), "{command:?}");

        // 말하는 중이다.
        let (controller, _dir) = ready();
        meet(controller, &[("서연", SEOYEON)]);
        let id = start(controller, false, Source::App, true, 0);
        say(controller, 0, 1, SEOYEON);
        controller.name_speaker(id, 1, "서연");
        controller.act(command.clone());
        say(controller, 1, 2, JUNHO);
        stop(controller);
        assert_eq!(known(controller), left, "{command:?}");
    }
}

#[test]
fn silence_is_not_anyones_voice() {
    let (controller, _dir) = ready();
    let record = Record { id: RECORD, names: names(&[(1, "서연"), (2, "준호")]), ..Record::default() };
    keep(controller, record, &[(1, 0.0), (2, 0.0), (1, 0.0005), (2, JUNHO)]);
    learn_old(controller);
    // 말소리가 없던 서연에게서는 배우지 않고, 준호에게서는 말한 것만 배운다.
    assert_eq!(known(controller), list(&[("준호", 1)]));
    assert_eq!(controller.voices.read(|people| people.known()[0].ms), 2_000);
    let id = start(controller, false, Source::App, true, 0);
    say(controller, 0, 1, 0.0);
    say(controller, 1, 2, JUNHO);
    say(controller, 2, 1, 0.0);
    stop(controller);
    assert_eq!(load(controller, id).guessed, names(&[(2, "준호")]));
}

/// 못 알아본 화자에게 아는 사람의 이름을 붙이면 새 사람이 생기지 않고, 그 목소리까지 알아보게 된다.
#[test]
fn a_known_name_given_by_hand_adds_to_the_same_person() {
    let (controller, _dir) = ready();
    meet(controller, &[("서연", SEOYEON)]);
    let hoarse = SEOYEON + 0.1;
    let talk = |first: i32| {
        let id = start(controller, false, Source::App, true, first);
        for (at, speaker, of) in [(0, 1, hoarse), (1, 2, STRANGER), (2, 1, hoarse)] {
            say(controller, first + at, speaker, of);
        }
        stop(controller);
        id
    };
    let id = talk(0);
    assert_eq!(load(controller, id).guessed, []);
    controller.name_speaker(id, 1, "서연");
    assert_eq!(known(controller), list(&[("서연", 2)]));
    let id = talk(3);
    assert_eq!(load(controller, id).guessed, names(&[(1, "서연")]));
}

/// 말하는 도중에 화자 구분을 끄면 보이던 이름은 기록에 남고, 사용자가 붙인 이름은 나중에 그 녹음에서 배운다.
#[test]
fn nothing_is_lost_when_the_model_closes_while_talking() {
    let (controller, _dir) = ready();
    meet(controller, &[("서연", SEOYEON)]);
    let id = start(controller, false, Source::App, true, 0);
    for (segment, speaker, of) in [(0, 1, SEOYEON), (1, 2, JUNHO), (2, 1, SEOYEON)] {
        say(controller, segment, speaker, of);
    }
    controller.name_speaker(id, 2, "준호");
    let both = names(&[(2, "준호"), (1, "서연")]);
    assert_eq!(shown(controller), both);
    *controller.ears.write().unwrap() = None;
    stop(controller);
    assert_eq!((load(controller, id).shown_names(), shown(controller)), (both.clone(), both));
    assert_eq!(known(controller), list(&[("서연", 1)]));
    // 녹음이 있으면 다시 켰을 때 배운다.
    let mut records = controller.records.lock().unwrap();
    write_tape(&records.make_tape(id).unwrap(), &[SEOYEON, JUNHO, SEOYEON]);
    let place = |record: &mut Record| (0..).zip(&mut record.segments).for_each(|(i, s)| s.at_ms = Some(i * 2_000));
    records.edit(id, place).unwrap();
    drop(records);
    controller.begin(false, Source::App, true, 9);
    controller.end();
    listen(controller);
    learn_old(controller);
    assert_eq!(known(controller), list(&[("서연", 1), ("준호", 1)]));
}

/// 다시 나눈 화자의 목소리를 듣다가 새로 말하기 시작하면 쉬었다가 이어 듣는다.
#[test]
fn hearing_a_divided_record_steps_aside_for_a_new_dictation() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// 처음 들을 때 새로 말하기 시작하고, 말하는 동안 들은 수를 센다.
    struct Interrupted(&'static Controller, AtomicUsize, AtomicUsize);

    impl Ears for Interrupted {
        fn model(&self) -> &str {
            "ears-1"
        }

        fn hear(&self, sound: &[f32]) -> Option<Vec<f32>> {
            if self.1.fetch_add(1, Ordering::SeqCst) == 0 {
                start(self.0, false, Source::App, false, 100);
            } else if self.0.is_dictating() {
                self.2.fetch_add(1, Ordering::SeqCst);
            }
            Loudness("ears-1").hear(sound)
        }

        fn recognize(&self, voice: &Voice, ms: u64, known: &[(&str, Vec<&Voice>)]) -> Option<Likeness> {
            Loudness("ears-1").recognize(voice, ms, known)
        }
    }

    let (controller, _dir) = ready();
    meet(controller, &[("서연", SEOYEON)]);
    let ears = Arc::new(Interrupted(controller, AtomicUsize::new(0), AtomicUsize::new(0)));
    *controller.ears.write().unwrap() = Some(ears.clone());
    let record = Record { id: RECORD, owed: Some(0), ..Record::default() };
    keep(controller, record, &[(1, SEOYEON), (2, JUNHO), (3, SEOYEON)]);
    std::thread::scope(|scope| {
        let working = scope.spawn(|| controller.divide_one_owed(RECORD, Told(vec![1, 2, 1]), &full));
        controller.view.wait(|s, _| s.recording);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!working.is_finished() && ears.1.load(Ordering::SeqCst) == 1);
        stop(controller);
        working.join().unwrap();
    });
    assert_eq!((ears.1.load(Ordering::SeqCst), ears.2.load(Ordering::SeqCst)), (3, 0));
    let record = load(controller, RECORD);
    assert_eq!((record.guessed, record.owed), (names(&[(1, "서연")]), None));
}
