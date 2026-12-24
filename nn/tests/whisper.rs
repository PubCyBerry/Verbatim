//! Whisper를 transcribe.cpp가 낸 결과와 비교하는 시험. 모델과 기준값이 저장소 밖에 있어서 따로 실행한다.
//!
//! 기준값은 `models/nn-ref/whisper/<이름>/`에 있고, transcribe.cpp를 지우기 전의 커밋에 있는 `nn/tests/whisper.sh`로 만들었다.
//! 없으면 실패한다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test whisper -- --ignored --nocapture --test-threads 1
//! ```

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use verbatim_nn::{
    generate::Stop,
    gguf::Gguf,
    is_saved,
    kernels::{Pool, vec},
    text::ByteTokenizer,
    whisper::{Config, Decoder, Encoder, Options, Session},
};

const THREADS: usize = 4;

struct Case {
    dir: PathBuf,
    model: PathBuf,
    language: Option<String>,
    wav: PathBuf,
    range: Option<(usize, usize)>,
    vocabulary: Vec<String>,
}

impl Case {
    fn all() -> Vec<Self> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let dirs = fs::read_dir(root.join("models/nn-ref/whisper")).expect("no reference values");
        let read = |dir: PathBuf| {
            let text = fs::read_to_string(dir.join("case.txt")).ok()?;
            let fields: Vec<&str> = text.split_whitespace().collect();
            let [model, language, wav, options @ ..] = &fields[..] else { return None };
            let terms = options.iter().position(|option| *option == "--vocabulary");
            let vocabulary = terms.map_or_else(Vec::new, |at| options[at + 1].split(',').map(str::to_owned).collect());
            let range = match options[..terms.unwrap_or(options.len())] {
                [start, end] => Some((start.parse().ok()?, end.parse().ok()?)),
                _ => None,
            };
            let model = root.join("models").join(model);
            let language = (*language != "auto").then(|| (*language).to_owned());
            Some(Self { dir, model, language, wav: root.join(wav), range, vocabulary })
        };
        let read = |dir: PathBuf| {
            let name = dir.display().to_string();
            read(dir).or_else(|| {
                println!("skipped {name}: no usable case.txt");
                None
            })
        };
        let mut cases: Vec<_> =
            dirs.map(|entry| entry.unwrap().path()).filter(|path| path.is_dir()).filter_map(read).collect();
        assert!(!cases.is_empty(), "no reference values");
        cases.sort_by(|a, b| a.dir.cmp(&b.dir));
        cases
    }

    fn name(&self) -> &str {
        self.dir.file_name().unwrap().to_str().unwrap()
    }

    fn floats(&self, name: &str) -> Vec<f32> {
        let bytes = fs::read(self.dir.join(format!("{name}.f32"))).unwrap();
        bytes.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect()
    }

    fn pcm(&self) -> Vec<f32> {
        let bytes = fs::read(&self.wav).unwrap();
        let data = bytes.windows(4).position(|name| name == b"data").unwrap() + 8;
        let pcm = bytes[data..].as_chunks().0.iter().map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0);
        let (start, end) = self.range.unwrap_or((0, usize::MAX / 16));
        pcm.skip(start * 16).take((end - start) * 16).collect()
    }

    fn text(&self) -> String {
        fs::read_to_string(self.dir.join("result.txt")).unwrap().lines().next().unwrap().to_owned()
    }
}

/// 값의 크기에 견준 오차를 행마다 구한 것의 중앙값.
///
/// 두 구현 모두 입력을 8비트로 줄여 곱하므로 encoder의 층을 지날수록 값이 벌어지고, 말이 없는 프레임에서 특히 크다. ko10에서
/// 줄이지 않고 계산한 값과 견준 마지막 출력의 오차는 말이 있는 프레임이 6.9%, 없는 프레임이 19.2%이고, transcribe.cpp는
/// 7.4%와 19.8%다.
fn relative_error(own: &[f32], reference: &[f32], width: usize) -> f64 {
    assert_eq!(own.len(), reference.len());
    let square = |value: f32| f64::from(value) * f64::from(value);
    let rows = own.chunks_exact(width).zip(reference.chunks_exact(width));
    let mut errors: Vec<f64> = rows
        .map(|(own, reference)| {
            let error: f64 = own.iter().zip(reference).map(|(a, b)| square(a - b)).sum();
            (error / reference.iter().map(|&value| square(value)).sum::<f64>()).sqrt()
        })
        .collect();
    errors.sort_by(f64::total_cmp);
    errors[errors.len() / 2]
}

/// 기준 mel을 넣은 encoder의 출력과, 기준 encoder의 출력을 넣은 decoder의 첫 점수를 비교한다.
#[test]
#[ignore = "needs model files"]
fn the_encoder_and_the_decoder_give_the_same_values() {
    let mut pool = Pool::new(THREADS);
    let cases = Case::all();
    let first = &cases[0];
    let gguf = Gguf::open(&first.model).unwrap();
    let tokenizer = ByteTokenizer::load(&gguf).unwrap();
    let config = Config::load(&gguf, &tokenizer).unwrap();
    let mut encoder = Encoder::load(&gguf, &config, &mut pool).unwrap();
    let mut decoder = Decoder::load(&gguf, &config, &mut pool).unwrap();
    for case in &cases {
        let encoded = encoder.run(&mut pool, &case.floats("enc.mel.in"), &AtomicBool::new(false)).unwrap();
        let mut reference = case.floats("enc.final");
        let encoder_error = relative_error(encoded, &reference, config.encoder.width);

        let mut prompt = config.vocabulary(&tokenizer, &case.vocabulary);
        let t = &config.tokens;
        // 언어를 찾게 한 기준값은 고른 언어를 이름에서 읽는다. 침묵에는 정해진 언어가 없다.
        let detected = case.name().ends_with("auto").then(|| &case.name()[..2]);
        let Some(language) = case.language.as_deref().or(detected) else {
            println!("{}: relative errors: encoder {encoder_error:.4}, decoder skipped: no language", case.name());
            assert!(encoder_error < 0.15, "{}", case.name());
            continue;
        };
        let language = config.language(language).unwrap();
        prompt.extend([t.start, language, t.transcribe, t.no_timestamps]);
        let logits = case.floats("dec.logits_raw");
        assert_eq!(logits.len(), prompt.len() * config.vocab, "{}", case.name());
        decoder.start(&mut pool, &mut reference);
        decoder.advance(&mut pool, &prompt, 0);
        let own: Vec<f32> = (0..prompt.len()).flat_map(|index| decoder.logits(index).to_vec()).collect();
        let decoder_error = relative_error(&own, &logits, config.vocab);

        // 어느 자리에서도 고르는 토큰이 같거나, 기준값에서 점수가 거의 같은 토큰이다.
        for (own, reference) in own.chunks_exact(config.vocab).zip(logits.chunks_exact(config.vocab)) {
            let best = reference[vec::argmax(reference)];
            assert!(best - reference[vec::argmax(own)] < 0.05, "{}", case.name());
        }

        // 하나씩 넣어도 비트까지 같다.
        decoder.truncate(0);
        for (token, together) in prompt.iter().zip(own.chunks_exact(config.vocab)) {
            decoder.advance(&mut pool, &[*token], 0);
            assert!(decoder.logits(0) == together, "{}", case.name());
        }
        println!("{}: relative errors: encoder {encoder_error:.4}, decoder {decoder_error:.4}", case.name());
        assert!(encoder_error < 0.15 && decoder_error < 0.03);
    }
}

#[test]
#[ignore = "needs model files"]
fn the_session_gives_the_same_transcripts() {
    let cases = Case::all();
    let first = &cases[0];
    let mut session = Session::open(&first.model, THREADS, None, None).unwrap();
    let go = AtomicBool::new(false);
    let mut different = 0;
    for case in &cases {
        let pcm = case.pcm();
        let options = Options { language: case.language.as_deref(), vocabulary: &case.vocabulary, retry: false };
        let result = session.transcribe(&pcm, &options, &go).unwrap();
        println!("{}: {} passes  {}", case.name(), result.passes, result.text);
        // `long`에는 점수가 0.02밖에 차이 나지 않는 두 토큰이 있다. 어느 쪽을 고르는지에 따라 뒤의 조사 한 글자가 바뀐다.
        let allowed = usize::from(case.name() == "long");
        let expected = case.text();
        let changed = result.text.chars().zip(expected.chars()).filter(|(a, b)| a != b).count();
        if changed > allowed || result.text.chars().count() != expected.chars().count() {
            println!("  reference: {expected}");
            different += 1;
        }

        // 한 번에 30초를 계산하므로 나머지는 음성 하나로만 확인한다.
        if case.name() != "ko10" {
            continue;
        }
        // 같은 음성을 다시 전사하면 앞의 글이 초안이 되고, 결과는 그대로다.
        let again = session.transcribe(&pcm, &options, &go).unwrap();
        assert_eq!((again.passes, again.text.as_str()), (1, result.text.as_str()));
        let stopped = session.transcribe(&pcm, &options, &AtomicBool::new(true)).unwrap();
        assert_eq!((stopped.stop, stopped.text.as_str()), (Stop::Aborted, ""));
        session.trim();
        assert_eq!(session.transcribe(&pcm, &options, &go).unwrap().text, result.text);
    }
    assert_eq!(different, 0, "of {} transcripts differ from the reference", cases.len());
}

/// 창보다 160샘플이나 256샘플이 긴 음성. 그 끝만 든 창을 만들지 않으므로 글이 붙지 않는다.
#[test]
#[ignore = "needs model files"]
fn a_segment_cut_at_the_limit_gets_no_extra_text() {
    const WINDOW: usize = 480_000;
    let cases = Case::all();
    let case = cases.iter().find(|case| case.name() == "long").expect("no long");
    let mut session = Session::open(&case.model, THREADS, None, None).unwrap();
    let options = Options { language: case.language.as_deref(), vocabulary: &[], retry: false };
    let pcm = case.pcm();
    let mut run = |samples: usize| {
        session.trim();
        let result = session.transcribe(&pcm[..samples], &options, &AtomicBool::new(false)).unwrap();
        println!("{samples}: {} passes  {}", result.passes, result.text);
        result.text
    };
    let expected = run(WINDOW);
    assert!(!expected.is_empty());
    for extra in [160, 256] {
        assert_eq!(run(WINDOW + extra), expected);
    }
}

/// 앱은 구간을 29초까지만 늘린다. 창의 끝에 침묵이 남아야 말하는 도중에 끝난 마지막 문장도 적는다.
#[test]
#[ignore = "needs model files"]
fn the_last_sentence_of_the_longest_segment_is_written() {
    // 29초를 넘긴 첫 프레임의 끝.
    const LONGEST: usize = 464_384;
    let cases = Case::all();
    let case = cases.iter().find(|case| case.name() == "long").expect("no long");
    let mut session = Session::open(&case.model, THREADS, None, None).unwrap();
    let options = Options { language: case.language.as_deref(), vocabulary: &[], retry: false };
    let result = session.transcribe(&case.pcm()[..LONGEST], &options, &AtomicBool::new(false)).unwrap();
    println!("{}", result.text);
    assert!(result.text.contains("에어로"));
}

/// 말한 만큼 글이 나온 음성은 나눠서 다시 전사하지 않는다. 글이 없는 침묵은 다시 전사해도 지어낸 글로 바뀌지 않는다.
#[test]
#[ignore = "needs model files"]
fn a_full_text_is_not_written_again() {
    let cases = Case::all();
    let mut session = Session::open(&cases[0].model, THREADS, None, None).unwrap();
    for name in ["ko21", "en26", "silence"] {
        let case = cases.iter().find(|case| case.name() == name).expect("no reference values");
        // 10초보다 짧은 음성은 다시 전사하지 않으므로 침묵은 두 번 이어 붙인다.
        let pcm = case.pcm().repeat(if name == "silence" { 2 } else { 1 });
        let mut run = |retry: bool| {
            session.trim();
            let options = Options { language: case.language.as_deref(), vocabulary: &[], retry };
            session.transcribe(&pcm, &options, &AtomicBool::new(false)).unwrap()
        };
        let [plain, retried] = [false, true].map(&mut run);
        println!("{name}: {} and {} passes  {}", plain.passes, retried.passes, retried.text);
        assert_eq!(plain.text, retried.text);
        assert_eq!(plain.passes == retried.passes, name != "silence");
    }
}

/// 말하는 도중의 중간 결과를 차례로 전사한다. 초안을 쓰지 않은 결과와 같아야 한다.
#[test]
#[ignore = "needs model files"]
fn a_draft_from_the_previous_partial_changes_nothing() {
    let cases = Case::all();
    let case = cases.iter().find(|case| case.name() == "ko10").expect("no ko10");
    let open = || Session::open(&case.model, THREADS, None, None).unwrap();
    let (mut growing, mut fresh) = (open(), open());
    let (pcm, go) = (case.pcm(), AtomicBool::new(false));
    let options = Options { language: case.language.as_deref(), vocabulary: &[], retry: false };
    let (mut plain, mut drafted) = (0, 0);
    for end in (32_000..=pcm.len()).step_by(32_000) {
        let own = growing.transcribe(&pcm[..end], &options, &go).unwrap();
        // 다른 음성을 사이에 넣어 앞의 상태를 버리게 한다.
        fresh.transcribe(&[0.1; 16_000], &options, &AtomicBool::new(true)).unwrap();
        let expected = fresh.transcribe(&pcm[..end], &options, &go).unwrap();
        assert_eq!(own.text, expected.text);
        println!("{:3} -> {:3} passes  {}", expected.passes, own.passes, own.text);
        (plain, drafted) = (plain + expected.passes, drafted + own.passes);
    }
    assert!(drafted < plain);
}

/// 다시 놓은 가중치를 파일로 저장하기 전과 뒤, 그리고 그 파일로 다시 연 모델의 글이 같다.
#[test]
#[ignore = "needs model files"]
fn saved_weights_give_the_same_text() {
    let case = Case::all().into_iter().find(|case| case.name() == "ko10").expect("no ko10");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-{}", module_path!(), std::process::id()));
    let open = || Session::open(&case.model, THREADS, None, Some(&dir)).unwrap();
    let pcm = case.pcm();
    let run = |session: &mut Session| {
        session.trim();
        session
            .transcribe(
                &pcm,
                &Options { language: case.language.as_deref(), vocabulary: &[], retry: false },
                &AtomicBool::new(false),
            )
            .unwrap()
            .text
    };
    let mut session = open();
    let expected = run(&mut session);
    assert!(!expected.is_empty());
    session.unsaved().unwrap().save().unwrap();
    session.reopen().unwrap();
    assert_eq!(run(&mut session), expected);
    drop(session);
    assert!(is_saved(&case.model, &dir, false));
    let mut session = open();
    assert_eq!(run(&mut session), expected);
    assert!(session.unsaved().is_none());
    drop(session);
    fs::remove_dir_all(dir).unwrap();
}

/// 정한 횟수만큼 틀린 값을 내고, 그 뒤로는 배열을 망가뜨린 채 실패한다.
struct Failing(usize);

impl verbatim_nn::whisper::ExternalEncoder for Failing {
    fn encode(&mut self, _: &[f32], keys: &mut [f32], values: &mut [f32]) -> verbatim_nn::Result<()> {
        if self.0 == 0 {
            keys.fill(f32::NAN);
            values.fill(f32::NAN);
            return Err("lost".into());
        }
        self.0 -= 1;
        keys.fill(0.1);
        values.fill(0.1);
        Ok(())
    }
}

/// 처음부터 실패하는 경우와 중간 결과를 하나 낸 뒤에 실패하는 경우. 앞의 틀린 글이 초안으로 남아도 결과는 CPU만 쓴 것과 같다.
#[test]
#[ignore = "needs model files"]
fn the_cpu_takes_over_when_the_external_encoder_fails() {
    let cases = Case::all();
    let case = cases.iter().find(|case| case.name() == "ko10").expect("no ko10");
    let (pcm, go) = (case.pcm(), AtomicBool::new(false));
    let options = Options { language: case.language.as_deref(), vocabulary: &[], retry: false };
    let expected =
        Session::open(&case.model, THREADS, None, None).unwrap().transcribe(&pcm, &options, &go).unwrap().text;
    for works in [0, 1] {
        let mut session = Session::open(&case.model, THREADS, Some(Box::new(Failing(works))), None).unwrap();
        for _ in 0..works {
            let wrong = session.transcribe(&pcm[..pcm.len() / 2], &options, &go).unwrap();
            println!("before the failure: {:?} {}", wrong.stop, wrong.text);
            assert!(session.has_external() && wrong.failures.is_empty());
        }
        for failures in [1, 0] {
            let result = session.transcribe(&pcm, &options, &go).unwrap();
            assert_eq!((result.text.as_str(), result.failures.len()), (expected.as_str(), failures));
            assert!(!session.has_external());
            session.set_threads(THREADS + 2);
        }
    }
}
