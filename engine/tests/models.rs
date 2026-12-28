//! 실제 모델 파일로 하는 시험. 모델이 크고 느려서 따로 실행한다.
//!
//! 저장소의 models 폴더에 카탈로그의 파일 이름으로 모델을 두고 실행한다. 모델이 없으면 실패한다. 여러 모델을 확인하는 시험은 없는
//! 모델을 건너뛰고 그 이름을 출력하며, 모델이 하나도 없으면 실패한다.
//!
//! ```text
//! cargo test -p verbatim-engine --release --test models -- --ignored --nocapture --test-threads 1
//! ```

use std::{path::PathBuf, sync::mpsc, time::Duration};

use verbatim_core::{
    catalog::{self, ALIGNER, ALL, DIARIZER, Model},
    check::{CLIPS, LENGTH_CLIPS, mismatch},
    pack::{Packer, Piece},
    sample::Sample,
};
use verbatim_engine::{
    asr::{Asr, AsrOptions, Placement},
    before::{self, Before},
    check,
    diarizer::Diarizer,
    followup::SpeakerLabeler,
    pack, samples,
};

const THREADS: usize = 8;

fn path(model: Model) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../models").join(model.file_name)
}

fn required(model: Model) -> PathBuf {
    let path = path(model);
    assert!(path.is_file(), "no model: {}", path.display());
    path
}

#[test]
#[ignore = "needs model files"]
fn every_model_transcribes_the_reference_clips() {
    let mut tested = 0;
    for model in ALL {
        let path = path(model);
        if !path.is_file() {
            println!("skipped {}: no {}", model.id, path.display());
            continue;
        }
        let mut asr = Asr::open(&path, THREADS, Placement::Cpu).unwrap();
        assert_eq!(asr.supports_words, model.word_timestamps, "{}", model.id);
        let check = check::run(&mut asr);
        println!("{} [{}] rtfx={:.1} {:?}", model.id, asr.description, check.rtfx(), check.failure);
        assert!(check.passed(), "{}: {:?}", model.id, check.failure);
        tested += 1;
    }
    println!("{tested} models tested");
    assert!(tested > 0, "no model in models");
}

/// NPU의 그래프를 길이마다 확인할 때 쓰는 음성. 그래프가 여러 개인 encoder가 있는 모델로 시험한다.
#[test]
#[ignore = "needs model files"]
fn the_clips_of_every_length_match_their_references() {
    let path = required(catalog::DEFAULT);
    let mut asr = Asr::open(&path, THREADS, Placement::Cpu).unwrap();
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, ..AsrOptions::default() };
    for (index, clip) in LENGTH_CLIPS.iter().enumerate() {
        let text = asr.transcribe(&samples::clip(clip), &options).text;
        println!("{text}");
        assert_eq!(mismatch(index, &text, clip.reference), None);
    }
}

#[test]
#[ignore = "needs model files"]
fn the_aligner_times_a_text_written_by_another_model() {
    let path = required(ALIGNER);
    let mut asr = Asr::open(&path, THREADS, Placement::Cpu).unwrap();
    assert!(asr.can_align);
    let pcm = samples::clip(&CLIPS[0]);
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, words: true, ..AsrOptions::default() };
    let transcript = asr.transcribe(&pcm, &options);
    // 전사하면서 구한 시각을 기준으로 삼아, 같은 글을 정렬한 시각과 비교한다.
    let aligned = asr.align(&pcm, Some("ko"), &transcript.text);
    println!("{aligned:?}");
    assert_eq!(aligned.len(), transcript.text.split_whitespace().count());
    assert_eq!(aligned.len(), transcript.words.len());
    for (word, own) in aligned.iter().zip(&transcript.words) {
        assert!((word.start_ms - own.start_ms).abs() <= 200, "{word:?} {own:?}");
    }
    // 띄어쓰기가 없는 글은 언어를 알려 주지 않아도 나뉜다.
    let japanese = "今夜の結果を見ました。はい、そうです。";
    let [told, untold] = [Some("ja"), None].map(|language| asr.align(&pcm, language, japanese).len());
    assert!(told > 5 && untold == told, "{told} {untold}");
}

#[test]
#[ignore = "needs model files"]
fn the_diarizer_tells_two_voices_apart_and_remembers_them() {
    let path = required(DIARIZER);
    let mut diarizer = Diarizer::open(&path, THREADS).unwrap();
    let (korean, english) = (samples::pcm(Sample::Ko26), samples::pcm(Sample::En26));
    let mut speaker_of = |pcm: &[f32]| {
        let turns = diarizer.label(0, pcm).unwrap();
        println!("{turns:?}");
        verbatim_core::speaker::dominant(&turns)
    };
    assert_eq!(speaker_of(&korean[16_000 * 2..16_000 * 10]), Some(1));
    assert_eq!(speaker_of(&english[16_000 * 2..16_000 * 10]), Some(2));
    assert_eq!(speaker_of(&korean[16_000 * 12..16_000 * 20]), Some(1));
}

/// 받아쓰기가 끝나면 모델이 기억하는 구간만 한 번 더 구한 화자를 받는다.
#[test]
#[ignore = "needs model files"]
fn the_second_look_covers_what_the_model_remembers() {
    let path = required(DIARIZER);
    let diarizer = Diarizer::open(&path, THREADS).unwrap().looking_twice();
    let (heard, speakers) = mpsc::channel();
    let (looked, looks) = mpsc::channel();
    let labeler =
        SpeakerLabeler::new(diarizer, |id| id != 99, move |s| heard.send(s).unwrap(), move |l| looked.send(l).unwrap());
    let (korean, english) = (samples::pcm(Sample::Ko26), samples::pcm(Sample::En26));
    let submit = |id: i32, record: u64, known: i32| {
        let from = 16_000 * (2 + id as usize % 10);
        let pcm = if id % 2 == 1 { &korean } else { &english };
        labeler.submit(id, pcm[from..from + 16_000 * 8].to_vec(), record, known);
    };
    let look = |record: u64| {
        labeler.finish(record);
        let look = looks.recv_timeout(Duration::from_secs(60)).unwrap();
        assert_eq!(look.record, record);
        println!("{} ms {:?}", look.wall_ms, look.segments);
        look.segments
    };
    let ids = |segments: &[(i32, Vec<_>)]| segments.iter().map(|(id, _)| *id).collect::<Vec<_>>();

    // 구간이 하나면 다시 구할 것이 없다.
    submit(1, 10, 0);
    assert!(look(10).is_empty());
    // 버린 구간(99)은 없다. 구간의 결과는 모두 먼저 받는다.
    (2..=6).for_each(|id| submit(id, 10, 2));
    submit(99, 10, 2);
    let first = look(10);
    assert_eq!(ids(&first), [1, 2, 3, 4, 5, 6]);
    assert_eq!(speakers.try_iter().count(), 6);
    let who = |turns: &[verbatim_core::speaker::SpeakerTurn]| verbatim_core::speaker::dominant(turns).unwrap();
    let people: Vec<i32> = first.iter().map(|(_, turns)| who(turns)).collect();
    assert_eq!(people, [1, 2, 1, 2, 1, 2]);
    // 같은 기록에 이어 말하면 앞의 구간까지 다시 받는다.
    submit(7, 10, 2);
    assert_eq!(ids(&look(10)), [1, 2, 3, 4, 5, 6, 7]);
    // 다른 기록을 시작하면 앞의 기록은 잊는다.
    submit(8, 20, 0);
    submit(9, 20, 1);
    assert!(look(10).is_empty());
    assert_eq!(ids(&look(20)), [8, 9]);
    // 앞의 기록으로 돌아가 이어 말하면, 모델이 그 뒤에 들은 구간만 있다.
    submit(3, 10, 2);
    submit(4, 10, 3);
    assert_eq!(ids(&look(10)), [3, 4]);
    // 음성 파일처럼 넣기만 하면 구간의 결과는 오지 않고, 구간이 하나여도 끝난 뒤에 받는다.
    let _ = speakers.try_iter().count();
    labeler.hear(5, korean[16_000 * 2..16_000 * 10].to_vec(), 30);
    let one = look(30);
    assert_eq!((ids(&one), who(&one[0].1)), (vec![5], 1));
    labeler.hear(6, english[16_000 * 2..16_000 * 10].to_vec(), 30);
    let two = look(30);
    assert_eq!((ids(&two), who(&two[1].1)), (vec![5, 6], 2));
    assert_eq!(speakers.try_iter().count(), 0);
    assert_eq!(labeler.waiting(), 0);
}

/// 음성 파일과 마이크의 화자는 가중치를 함께 쓰면서도 서로 섞이지 않는다.
#[test]
#[ignore = "needs model files"]
fn another_diarizer_remembers_its_own_speakers() {
    let mut first = Diarizer::open(&required(DIARIZER), THREADS).unwrap();
    let mut second = Diarizer::sharing(&first.weights(), 2).looking_twice();
    let (korean, english) = (samples::pcm(Sample::Ko26), samples::pcm(Sample::En26));
    let (korean, english) = (&korean[16_000 * 2..16_000 * 10], &english[16_000 * 2..16_000 * 10]);
    let who = |turns: &[_]| verbatim_core::speaker::dominant(turns);
    assert_eq!(who(&first.label(0, korean).unwrap()), Some(1));
    second.hear(0, english).unwrap();
    assert_eq!(who(&first.label(1, english).unwrap()), Some(2));
    second.hear(1, korean).unwrap();
    let look = second.second_look();
    assert_eq!((who(&look[0].1), who(&look[1].1)), (Some(1), Some(2)));
}

/// 후보 가운데서 언어를 고른다. encoder를 필요한 만큼만 실행하는지는 `nn/tests/reference.rs`가 샘플 수로 본다.
#[test]
#[ignore = "needs model files"]
fn the_language_is_chosen_from_the_candidates() {
    let path = required(ALIGNER);
    let mut asr = Asr::open(&path, THREADS, Placement::Cpu).unwrap();
    let pcm = samples::clip(&CLIPS[0]);
    let mut run = |language: Option<&str>, candidates: &[&str]| {
        let candidates = candidates.iter().map(|&code| code.to_owned()).collect();
        let options = AsrOptions { language: language.map(str::to_owned), candidates, ..AsrOptions::default() };
        let result = asr.transcribe(&pcm, &options);
        println!("{language:?} {:?} enc={:.0} ms {}", result.language, result.encode_ms, result.text);
        asr.trim();
        result
    };
    let auto = run(None, &[]);
    let kept = run(None, &["ko", "en"]);
    assert_eq!((&kept.text, kept.language.as_deref()), (&auto.text, Some("ko")));
    let japanese = run(Some("ja"), &[]);
    let again = run(None, &["ja", "en"]);
    assert_eq!((&again.text, again.language.as_deref()), (&japanese.text, Some("ja")));
    // 고른 언어는 바꾸지 않는다.
    assert_eq!(run(Some("ko"), &["ja", "en"]).language.as_deref(), Some("ko"));
}

/// 한 묶음에서 언어가 바뀌어도 구간마다 말한 언어로 적는다.
#[test]
#[ignore = "needs model files"]
fn segments_of_a_pack_keep_their_own_languages() {
    let mut asr = Asr::open(&required(catalog::DEFAULT), THREADS, Placement::Cpu).unwrap();
    let candidates = ["ko", "en"].map(str::to_owned).to_vec();
    let options = AsrOptions { candidates, split: true, clean: true, words: true, ..AsrOptions::default() };
    let mut packer = Packer::default();
    let mut start = 0;
    for pcm in [&samples::pcm(Sample::Ko26)[..], &samples::pcm(Sample::En26), &samples::pcm(Sample::Ko10)] {
        let pcm = pcm[24_000..136_000].to_vec();
        let end = start + pcm.len() as u64;
        assert!(packer.push(Piece { start, end, follows: false, pcm }).is_empty());
        start = end + 16_000;
    }
    let mut runs = 0;
    let parts = pack::transcribe(&packer.finish().unwrap(), |pcm, _| {
        runs += 1;
        Some(asr.transcribe(pcm, &options))
    });
    let parts = parts.unwrap();
    parts.iter().for_each(|part| println!("{:?} {} {}", part.language, part.mixed, part.text));
    assert_eq!(runs, 1);
    assert!(parts.iter().map(|part| part.language.as_deref().unwrap()).eq(["ko", "en", "ko"]));
    assert!(parts.iter().all(|part| !part.text.is_empty()));
}

/// 사전에 넣은 단어를 Qwen3-ASR이 사전의 표기대로 적고, 사전을 비우면 앞의 단어가 남지 않는다.
#[test]
#[ignore = "needs model files"]
fn a_word_of_the_dictionary_is_written_as_it_is_there() {
    let path = required(Model::by_id("qwen3-asr-0.6b-q8_0").unwrap());
    let mut asr = Asr::open(&path, THREADS, Placement::Cpu).unwrap();
    let pcm = samples::pcm(Sample::Ko10);
    let mut run = |words: &[&str]| {
        let vocabulary = words.iter().map(|&word| word.to_owned()).collect();
        let options = AsrOptions { language: Some("ko".to_owned()), vocabulary, ..AsrOptions::default() };
        let text = asr.transcribe(&pcm, &options).text;
        println!("{words:?} {text}");
        text
    };
    let plain = run(&[]);
    assert!(plain.contains("에어로스미스"));
    assert_eq!(run(&["에어로 스미스"]), plain.replace("에어로스미스", "에어로 스미스"));
    assert_eq!(run(&[]), plain);
}

/// 앞에 한 말을 함께 들어도 지금 구간의 글과 단어의 시각만 돌려준다. 앞의 끝을 다시 적거나 뒤의 첫 낱말을 빠뜨리지 않는다.
#[test]
#[ignore = "needs model files"]
fn a_segment_heard_with_what_was_said_before_gives_only_its_own_words() {
    let mut asr = Asr::open(&required(catalog::DEFAULT), THREADS, Placement::Cpu).unwrap();
    let options = |language: Option<&str>| AsrOptions {
        language: language.map(str::to_owned),
        candidates: ["ko", "en"].map(str::to_owned).to_vec(),
        split: true,
        clean: true,
        words: true,
        joined: before::USUAL,
        affordable: usize::MAX,
        ..AsrOptions::default()
    };
    let pcm = &samples::pcm(Sample::Ko26)[..22 * 16_000];
    let whole = asr.transcribe(pcm, &options(Some("ko")));
    // 낱말과 낱말 사이에서 나눈다.
    let (at, word) = whole.words.iter().enumerate().find(|(_, word)| word.start_ms > 9_000).unwrap();
    let cut = (whole.words[at - 1].end_ms + word.start_ms) / 2;
    let (first, second) = pcm.split_at(cut as usize * 16);
    let mut before = Before::default();
    before.add(0, None, first, &asr.transcribe(first, &options(Some("ko"))));
    for language in [Some("ko"), None] {
        let mut options = options(language);
        options.before = before.of(Some(0)).to_vec();
        // 언어가 자동이어도 앞과 같은 언어이면 함께 듣는다.
        options.joined = 30 * 16_000;
        let result = asr.transcribe(second, &options);
        println!("{} ms: {}", result.before_ms, result.text);
        assert_eq!((result.before_ms, result.audio_ms), (first.len() as u64 / 16, second.len() as u64 / 16));
        let own = &whole.words[at..];
        assert_eq!(result.words.len(), result.text.split_whitespace().count());
        assert_eq!(result.words.len(), own.len(), "{:?}", result.words);
        for (word, own) in result.words.iter().zip(own) {
            assert!((word.start_ms + cut - own.start_ms).abs() <= 200, "{word:?} {own:?} {cut}");
        }
    }
    // 정해 준 언어가 앞의 언어와 다르면 따로 듣는다. 언어를 자동으로 정한 글을 다른 모델로 다시 받아쓸 때도 이렇게 부른다.
    let mut told = options(Some("en"));
    (told.before, told.joined) = (before.of(Some(0)).to_vec(), 30 * 16_000);
    let result = asr.transcribe(&samples::pcm(Sample::En26)[..8 * 16_000], &told);
    assert!(result.before_ms == 0 && result.text.starts_with("Appropriate"), "{}", result.text);
    // 짧은 영어는 한국어 뒤에 이어 말해도 영어로 적는다.
    let (from, to) = (1_000 * 16, 3_900 * 16);
    let short = &samples::pcm(Sample::En26)[from..to];
    let mut auto = options(None);
    (auto.before, auto.joined) = (before.of(Some(0)).to_vec(), 30 * 16_000);
    let result = asr.transcribe(short, &auto);
    println!("{} ms: {}", result.before_ms, result.text);
    assert!(result.text.is_ascii() && result.text.split_whitespace().count() > 4, "{}", result.text);
    // 다른 언어로 길게 이어 말하면 앞의 언어에 끌려가지 않는다.
    let mut options = options(None);
    (options.before, options.joined) = (before.of(Some(0)).to_vec(), 30 * 16_000);
    let english = asr.transcribe(&samples::pcm(Sample::En26)[..8 * 16_000], &options);
    println!("{}", english.text);
    assert_eq!((english.before_ms, english.language.as_deref()), (0, Some("en")));
}

/// 말하는 도중에 뽑은 중간 결과가 많든 적든, 없든 확정한 글과 단어의 시각은 같다.
#[test]
#[ignore = "needs model files"]
fn the_final_text_does_not_depend_on_the_partial_results() {
    let mut asr = Asr::open(&required(catalog::DEFAULT), THREADS, Placement::Cpu).unwrap();
    let options = |language: Option<&str>| AsrOptions {
        language: language.map(str::to_owned),
        candidates: ["ko", "en"].map(str::to_owned).to_vec(),
        split: true,
        words: true,
        retry: true,
        joined: 30 * 16_000,
        affordable: usize::MAX,
        ..AsrOptions::default()
    };
    let same = |asr: &mut Asr, pcm: &[f32], options: &AsrOptions| {
        let partial = AsrOptions { words: false, retry: false, ..options.clone() };
        // 앞의 전사에서 남은 것을 비우는 데 쓴다.
        let other: Vec<f32> = pcm[..2 * 16_000].iter().rev().copied().collect();
        // 중간 결과를 뽑는 간격(ms). 0이면 뽑지 않는다.
        let [plain, often, rare] = [0, 600, 4_000].map(|every| {
            asr.transcribe(&other, &partial);
            let heard = (1..).map(|i| i * every * 16).take_while(|&end| end > 0 && end < pcm.len());
            heard.for_each(|end| drop(asr.transcribe(&pcm[..end], &partial)));
            let result = asr.transcribe(pcm, options);
            (result.text, result.words, result.language, result.before_ms)
        });
        println!("before={}ms {}", plain.3, plain.0);
        assert!(!plain.0.is_empty());
        assert_eq!((&often, &rare), (&plain, &plain));
        plain.3
    };
    for language in [Some("ko"), None] {
        let options = options(language);
        for sample in [Sample::Ko10, Sample::En26] {
            same(&mut asr, &samples::pcm(sample), &options);
        }
        // 앞에 한 말과 함께 듣는다.
        let pcm = &samples::pcm(Sample::Ko26)[..20 * 16_000];
        let (first, second) = pcm.split_at(9 * 16_000);
        let mut before = Before::default();
        before.add(0, None, first, &asr.transcribe(first, &options));
        let options = AsrOptions { before: before.of(Some(0)).to_vec(), ..options };
        assert_eq!(same(&mut asr, second, &options), 9_000);
    }
}
