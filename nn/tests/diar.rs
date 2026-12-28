//! 화자 구분을 양자화하지 않고 계산한 결과와 비교하는 시험. 모델과 기준값이 저장소 밖에 있어서 따로 실행한다.
//!
//! ```text
//! cargo test --release -p verbatim-nn --test diar -- --ignored --nocapture
//! ```
//!
//! 기준값은 `models/nn-ref/diar/<이름>/turns-f32.txt`에 있다. `Nemotron-3-Diarization-Q8_0.gguf`의 가중치를 모두 f32로 푼 모델을
//! transcribe.cpp v0.6.0으로 실행한 결과다. 같은 폴더의 `turns.txt`는 양자화한 모델을 그대로 실행한 결과다. 두 값을 만든 도구
//! `diar_ref`는 이 저장소에 없다. 줄마다 구간 번호, 화자, 구간의 처음부터 센 발화의 시작과 끝(ms)이 있다.

use std::{collections::BTreeMap, fs, path::Path};

use verbatim_nn::{diar::Diarizer, gguf::Gguf, kernels::Pool};

#[path = "common/speech.rs"]
mod speech;

/// 구간 번호, 화자, 시작, 끝.
type Turn = (usize, usize, usize, usize);

/// 앱은 이보다 짧은 발화를 쓰지 않는다.
const SHORTEST: usize = 200;
/// 발화의 시작과 끝이 이만큼까지는 어긋나도 된다.
const APART: usize = 80;
/// 모든 음성에서 [`APART`]보다 많이 어긋나도 되는 경계의 수.
///
/// 화자 기억은 점수가 높은 프레임을 정해진 수만큼 골라 만들므로, 양자화의 작은 오차로도 고르는 것이 바뀌고 그 뒤의 경계가
/// 달라진다. 표본마다 -1, 0, 1을 무작위로 더한 음성 24개(여덟 명과 1.5초씩 번갈아 말하는 음성을 12개씩)에서는 경계 2,038개
/// 가운데 이 엔진이 72개, transcribe.cpp가 80개 어긋났다.
const ALLOWED: usize = 4;

fn length(turn: &Turn) -> usize {
    turn.3 - turn.2
}

/// 화자마다 말한 시간. `turns`에는 쓰는 발화만 있다.
fn totals<'a>(turns: impl Iterator<Item = &'a Turn>) -> BTreeMap<usize, usize> {
    let mut totals = BTreeMap::new();
    turns.for_each(|turn| *totals.entry(turn.1).or_default() += length(turn));
    totals
}

/// 구간마다 가장 오래 말한 화자.
fn longest(turns: &[Turn], segments: usize) -> Vec<Option<usize>> {
    let speaker = |segment| {
        let totals = totals(turns.iter().filter(|turn| turn.0 == segment));
        totals.into_iter().max_by_key(|&(speaker, length)| (length, usize::MAX - speaker)).map(|(speaker, _)| speaker)
    };
    (0..segments).map(speaker).collect()
}

#[test]
#[ignore = "needs the model and the reference values"]
fn speakers_match_the_reference() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models");
    let mut pool = Pool::new(4);
    let mut diarizer =
        Diarizer::load(&Gguf::open(&models.join("Nemotron-3-Diarization-Q8_0.gguf")).unwrap(), &mut pool).unwrap();
    let mut folders: Vec<_> = fs::read_dir(models.join("nn-ref/diar")).unwrap().map(|e| e.unwrap().path()).collect();
    folders.retain(|path| path.is_dir());
    folders.retain(|folder| {
        let known = folder.join("turns-f32.txt").exists();
        if !known {
            println!("skipped {}: no turns-f32.txt", folder.display());
        }
        known
    });
    folders.sort();
    assert!(!folders.is_empty());
    let (mut all, mut far) = (0, 0);
    for folder in &folders {
        let name = folder.file_name().unwrap().display();
        let segments = speech::segments(folder);
        diarizer.reset();
        let mut turns: Vec<Turn> = Vec::new();
        for (index, segment) in segments.iter().enumerate() {
            let found = speech::label(&mut diarizer, &mut pool, segment);
            turns.extend(found.into_iter().map(|(speaker, from, to)| (index, speaker, from, to)));
        }
        let mut expected: Vec<Turn> = fs::read_to_string(folder.join("turns-f32.txt"))
            .unwrap()
            .lines()
            .map(|line| {
                let mut numbers = line.split(' ').map(|number| number.parse().unwrap());
                let mut next = || numbers.next().unwrap();
                (next(), next(), next(), next())
            })
            .collect();
        for turns in [&mut turns, &mut expected] {
            turns.retain(|turn| length(turn) >= SHORTEST);
        }

        assert!(totals(turns.iter()).keys().eq(totals(expected.iter()).keys()), "{name}: the speakers differ");
        assert_eq!(longest(&turns, segments.len()), longest(&expected, segments.len()), "{name}");
        let edges = expected.iter().flat_map(|&(segment, speaker, from, to)| {
            let same = turns.iter().filter(move |turn| (turn.0, turn.1) == (segment, speaker));
            let start = same.clone().map(|turn| turn.2.abs_diff(from)).min();
            [start, same.map(|turn| turn.3.abs_diff(to)).min()]
        });
        let edges: Vec<usize> = edges.map(|apart| apart.unwrap_or(usize::MAX)).collect();
        let wrong = edges.iter().filter(|&&apart| apart > APART).count();
        println!("{name}: {} edges, {wrong} apart, worst {:?} ms", edges.len(), edges.iter().max());
        (all, far) = (all + edges.len(), far + wrong);
    }
    assert!(far <= ALLOWED, "{far} of {all} edges are more than {APART} ms apart");
}

/// 구간마다 넣으면서 뒤따라 다시 구한 결과는 음성을 한꺼번에 넣은 결과와 같다.
#[test]
#[ignore = "needs the model and the reference values"]
fn the_second_look_is_the_same_as_hearing_everything_at_once() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models");
    let mut pool = Pool::new(4);
    let mut open =
        || Diarizer::load(&Gguf::open(&models.join("Nemotron-3-Diarization-Q8_0.gguf")).unwrap(), &mut pool).unwrap();
    let (mut whole, mut parts) = (open(), open());
    parts.look_twice();
    for name in ["nemotron38", "three_long"] {
        let segments = speech::segments(&models.join("nn-ref/diar").join(name));
        let half = segments.len() / 2;
        whole.reset();
        parts.reset();
        assert!(parts.second_look(&mut pool).is_none());
        for (index, segment) in segments.iter().enumerate() {
            speech::label(&mut parts, &mut pool, segment);
            parts.catch_up(&mut pool);
            // 도중에 한 번 받아 가도 뒤의 결과는 같다.
            if index == half {
                assert!(parts.second_look(&mut pool).is_some());
            }
        }
        let joined: Vec<f32> = segments.iter().flat_map(|segment| segment.iter().copied().chain([0.0; 3200])).collect();
        let expected = whole.feed(&mut pool, &joined).unwrap();
        println!("{name}: {} turns", expected.len());
        assert_eq!(parts.second_look(&mut pool).unwrap(), expected, "{name}");

        // 처음에 구하지 않고 넣기만 해도 같다.
        parts.reset();
        for segment in &segments {
            parts.hear(&mut pool, &[segment, &[0.0; 3200][..]].concat()).unwrap();
            parts.catch_up(&mut pool);
        }
        assert_eq!(parts.second_look(&mut pool).unwrap(), expected, "{name}");
    }
}
