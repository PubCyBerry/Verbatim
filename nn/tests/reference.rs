//! transcribe.cpp가 낸 결과와 비교하는 시험. 모델과 기준값이 저장소 밖에 있어서 따로 실행한다.
//!
//! 기준값은 `models/nn-ref/<이름>/`에, 중간 결과의 기준값은 `models/nn-ref/partials/`에 있다. transcribe.cpp를 지우기 전의 커밋에 있는
//! `nn/tests/reference.sh`와 `nn/tests/partials.sh`로 만들었다. 기준값이 없으면 실패한다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test reference -- --ignored --nocapture --test-threads 1
//! ```

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use common::{Case, relative_error};
use verbatim_nn::{
    audio::{Mel, MelConfig},
    cohere::{
        Boundary, Config, Ctc, DECODER, Encoder, External, ExternalDecoder, ExternalEncoder, Labels, Options, Output,
        Scores, Session,
    },
    decoder::Decoder,
    draft::Previous,
    generate::{Limits, Model, Pools, Stop, generate},
    gguf::Gguf,
    is_saved,
    kernels::Pool,
    text::Tokenizer,
    transcript::Word,
};

const THREADS: usize = 4;
const LIMITS: Limits = Limits { tokens: usize::MAX, stop_repeats: false };

fn cohere_cases() -> Vec<Case> {
    Case::of("cohere")
}

fn argmax(values: &[f32]) -> u32 {
    (0..values.len()).max_by(|&a, &b| values[a].total_cmp(&values[b]).then(b.cmp(&a))).unwrap() as u32
}

#[test]
#[ignore = "needs model files"]
fn the_decoder_gives_the_same_tokens_and_scores() {
    let mut pool = Pool::new(THREADS);
    for case in cohere_cases() {
        let gguf = Gguf::open(&case.model).unwrap();
        let config = Config::load(&gguf).unwrap();
        let tokenizer = Tokenizer::load(&gguf).unwrap();
        let mut decoder = Decoder::load(&gguf, &config.decoder, &DECODER, &mut pool).unwrap();
        let prompt = config.prompt(Some(&case.language), case.style).unwrap();
        decoder.start(&mut pool, &mut case.floats("dec.enc_out"));

        // 기준 토큰을 모두 넣고 토큰마다 점수를 비교한다.
        let reference = case.floats("dec.forced.logits_raw");
        let rows: Vec<_> = reference.chunks_exact(config.decoder.vocab).collect();
        let mut tokens: Vec<u32> = rows[prompt.len() - 1..].iter().map(|row| argmax(row)).collect();
        assert_eq!(tokens.pop(), Some(config.decoder.end));
        assert_eq!(tokenizer.decode(&tokens), case.text(), "{}", case.name());
        let sequence = [&prompt[..], &tokens].concat();
        // 점수는 한 번에 16자리까지 남으므로 나눠 넣는다.
        let (mut batch, mut together) = (Vec::new(), Vec::new());
        for tokens in sequence.chunks(16) {
            batch.extend(decoder.advance(&mut pool, tokens, None, 0));
            together.extend((0..tokens.len()).map(|index| decoder.logits(index).to_vec()));
        }
        assert_eq!(batch.len(), rows.len());
        let (mut worst, mut sum) = (0.0f32, 0.0);
        for (own, row) in together.iter().zip(&rows) {
            for (own, reference) in own.iter().zip(*row) {
                worst = worst.max((own - reference).abs());
                sum += f64::from((own - reference).powi(2));
            }
        }
        let rms = (sum / reference.len() as f64).sqrt();
        println!("{}: {} tokens, rms {rms:.4}, max {worst:.3}", case.name(), sequence.len());
        assert_eq!(batch[prompt.len() - 1..], [&tokens[..], &[config.decoder.end]].concat(), "{}", case.name());

        // 하나씩 넣어도 비트까지 같다.
        decoder.truncate(0);
        assert_eq!(decoder.advance(&mut pool, &sequence, None, 0), batch);
        decoder.truncate(0);
        for (token, together) in sequence.iter().zip(&together) {
            decoder.advance(&mut pool, &[*token], None, 0);
            assert!(decoder.logits(0) == together, "{}", case.name());
        }
    }
}

#[test]
#[ignore = "needs model files"]
fn the_heads_give_the_same_words() {
    let mut pool = Pool::new(THREADS);
    for case in cohere_cases() {
        let gguf = Arc::new(Gguf::open(&case.model).unwrap());
        let config = Config::load(&gguf).unwrap();
        let tokenizer = Tokenizer::load(&gguf).unwrap();
        let labels = Labels::load(&gguf, &tokenizer).unwrap();
        let ctc = Ctc::load(&gguf, &config).unwrap();
        let boundary = Boundary::load(&gguf, &config, &mut pool).unwrap();
        let targets = labels.targets(&tokenizer, &case.text(), Some(&case.language), false).unwrap();

        let layer = |index: usize| case.floats(&format!("enc.block.{index}.out"));
        let own = ctc.run(&mut pool, &layer(Ctc::layer(&gguf).unwrap()), &targets.classes).unwrap();
        let reference = case.floats("ctc.logits");
        let all = gguf.size("stt.cohere_v2.ts.ctc.n_classes").unwrap();
        let used: Vec<usize> = targets.classes.iter().copied().chain([all - 1]).collect();
        let reference = reference.chunks_exact(all).flat_map(|row| used.iter().map(|&class| row[class]));
        let error = own.iter().zip(reference).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);

        let expected = case.floats("wbh.logits");
        let mel = case.mel(config.encoder.mels);
        let mut scores = vec![[0.0; 2]; expected.len() / 2];
        boundary.run(&mut pool, &mut layer(Boundary::layer(&gguf).unwrap()), &mel, &mut scores);
        let flat = scores.as_flattened();
        let boundary_error = flat.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);

        let words = targets.place(&Scores { ctc: &own, boundary: &scores });
        let expected = case.words();
        assert_eq!(words.len(), expected.len());
        let mut moved = 0;
        for (word, (start, end, text)) in words.iter().zip(&expected) {
            assert_eq!(word.text, *text);
            let (start, end) = (start / 10, end / 10);
            moved += usize::from((word.start, word.end) != (start, end));
            assert!(word.start.abs_diff(start) <= 5 && word.end.abs_diff(end) <= 5, "{word:?} {start} {end}");
        }
        println!(
            "{}: ctc max error {error:.3}, boundary {boundary_error:.3}, {moved} of {} words moved",
            case.name(),
            words.len()
        );
    }
}

/// 말하는 도중의 중간 결과를 차례로 전사한다. 앞선 중간 결과를 초안으로 쓴다.
#[test]
#[ignore = "needs model files"]
fn a_draft_from_the_previous_partial_saves_passes_and_changes_nothing() {
    let mut pool = Pool::new(THREADS);
    let mut pools = Pools::new(THREADS);
    let folders = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/nn-ref/partials"));
    for folder in folders.expect("no reference values in models/nn-ref/partials") {
        let folder = folder.unwrap().file_name().into_string().unwrap();
        let cases = Case::list(&format!("partials/{folder}"));
        let gguf = Gguf::open(&cases[0].model).unwrap();
        let config = Config::load(&gguf).unwrap();
        let tokenizer = Tokenizer::load(&gguf).unwrap();
        let mut decoder = Decoder::load(&gguf, &config.decoder, &DECODER, &mut pool).unwrap();
        let prompt = config.prompt(Some(&cases[0].language), cases[0].style).unwrap();
        let mut draft = Vec::new();
        let (mut tokens, mut passes, mut same) = (0, 0, 0);
        for case in &cases {
            decoder.start(&mut pool, &mut case.floats("dec.enc_out"));
            decoder.truncate(0);
            let plain = generate(&mut decoder, &mut pools, &prompt, None, &mut Previous::new(&[]), LIMITS, &|| false);
            decoder.truncate(0);
            let drafted =
                generate(&mut decoder, &mut pools, &prompt, None, &mut Previous::new(&draft), LIMITS, &|| false);
            assert_eq!(plain.tokens, drafted.tokens);
            assert_eq!(drafted.stop, plain.stop);
            let text = tokenizer.decode(&plain.tokens);
            same += usize::from(text == case.text());
            println!("{} {:3} -> {:3} passes  {text}", case.name(), plain.passes, drafted.passes);
            tokens += plain.passes;
            passes += drafted.passes;
            draft = drafted.tokens;
        }
        println!("{folder}: {tokens} -> {passes} passes, {same} of {} texts equal the reference", cases.len());
    }
}

#[test]
#[ignore = "needs model files"]
fn the_encoder_gives_the_same_values() {
    let mut pool = Pool::new(THREADS);
    let mut pools = Pools::new(THREADS);
    for case in cohere_cases() {
        let gguf = Gguf::open(&case.model).unwrap();
        let config = Config::load(&gguf).unwrap();
        let tokenizer = Tokenizer::load(&gguf).unwrap();
        let taken = [Ctc::layer(&gguf).unwrap(), Boundary::layer(&gguf).unwrap()];
        let mut encoder = Encoder::load(&gguf, &config, taken, &mut pool).unwrap();
        let mut decoder = Decoder::load(&gguf, &config.decoder, &DECODER, &mut pool).unwrap();
        let mel = case.mel(config.encoder.mels);
        let encoded = encoder.run(&mut pool, &mel, &AtomicBool::new(false)).unwrap();
        let errors = [
            relative_error(encoded.ctc, &case.floats(&format!("enc.block.{}.out", taken[0])), config.encoder.width),
            relative_error(
                encoded.boundary,
                &case.floats(&format!("enc.block.{}.out", taken[1])),
                config.encoder.width,
            ),
            relative_error(encoded.out, &case.floats("dec.enc_out"), config.decoder.width),
        ];
        decoder.start(&mut pool, encoded.out);
        let prompt = config.prompt(Some(&case.language), case.style).unwrap();
        let text = tokenizer.decode(
            &generate(&mut decoder, &mut pools, &prompt, None, &mut Previous::new(&[]), LIMITS, &|| false).tokens,
        );
        println!("{}: relative errors {errors:.4?}", case.name());
        assert_eq!(text, case.text(), "{}", case.name());
        assert!(errors.iter().all(|&error| error < 0.03));
    }
}

/// GPU가 낸 값이 기준값과 가까운지 본다. GPU가 없으면 CPU로 흉내 내는 장치를 쓴다.
#[cfg(windows)]
#[test]
#[ignore = "needs model files"]
fn the_gpu_encoder_gives_the_same_values() {
    use verbatim_nn::{
        cohere::GpuEncoder,
        gpu::{D3d12, Gpu, adapters},
    };
    let mut pool = Pool::new(THREADS);
    let mut open: Option<(PathBuf, GpuEncoder<D3d12>)> = None;
    for case in cohere_cases() {
        let gguf = Gguf::open(&case.model).unwrap();
        if open.as_ref().is_none_or(|(model, _)| *model != case.model) {
            let gpu = adapters().unwrap().first().map_or_else(D3d12::software, D3d12::new).unwrap();
            println!("{}", gpu.name());
            open = Some((case.model.clone(), GpuEncoder::load(gpu, &gguf, &mut pool).unwrap()));
        }
        let config = Config::load(&gguf).unwrap();
        let mel = case.mel(config.encoder.mels);
        let count = (mel.len() / config.encoder.mels).div_ceil(8);
        let hidden = vec![0.0; count * config.encoder.width];
        let encoded = vec![0.0; count * config.decoder.width];
        let mut out = Output { encoded, ctc: hidden.clone(), boundary: hidden };
        assert!(open.as_mut().unwrap().1.encode(&mel, true, &mut out).unwrap());
        let layer = |index| case.floats(&format!("enc.block.{index}.out"));
        let errors = [
            relative_error(&out.ctc, &layer(Ctc::layer(&gguf).unwrap()), config.encoder.width),
            relative_error(&out.boundary, &layer(Boundary::layer(&gguf).unwrap()), config.encoder.width),
            relative_error(&out.encoded, &case.floats("dec.enc_out"), config.decoder.width),
        ];
        println!("{}: relative errors {errors:.4?}", case.name());
        assert!(errors.iter().all(|&error| error < 0.03));
    }
}

/// GPU의 decoder가 기준과 같은 토큰을 고르고, 토큰을 한 번에 넣어도 하나씩 넣은 것과 같은 토큰을 고르는지 본다.
#[cfg(windows)]
#[test]
#[ignore = "needs model files"]
fn the_gpu_decoder_gives_the_same_tokens() {
    use verbatim_nn::{
        cohere::load_gpu_decoder,
        gpu::{D3d12, adapters},
    };
    let mut pool = Pool::new(THREADS);
    for case in cohere_cases() {
        let gguf = Gguf::open(&case.model).unwrap();
        let config = Config::load(&gguf).unwrap();
        let gpu = adapters().unwrap().first().map_or_else(D3d12::software, D3d12::new).unwrap();
        let mut decoder = load_gpu_decoder(gpu, &gguf, &mut pool).unwrap();
        let prompt = config.prompt(Some(&case.language), case.style).unwrap();
        decoder.start(&case.floats("dec.enc_out")).unwrap();
        let vocab = config.decoder.vocab;
        let reference = case.floats("dec.forced.logits_raw");
        let expected: Vec<u32> = reference.chunks_exact(vocab).map(argmax).collect();
        let text = &expected[prompt.len() - 1..expected.len() - 1];
        let sequence = [&prompt[..], text].concat();

        let (mut together, mut logits, mut worst) = (Vec::new(), Vec::new(), 0f32);
        for (tokens, reference) in sequence.chunks(16).zip(reference.chunks(16 * vocab)) {
            decoder.advance(tokens, 0, &mut together, &mut logits).unwrap();
            let errors = logits.iter().zip(reference).map(|(own, reference)| (own - reference).abs());
            worst = errors.fold(worst, f32::max);
        }
        assert_eq!(together[prompt.len() - 1..], expected[prompt.len() - 1..], "{}", case.name());
        let mut one_by_one = Vec::new();
        decoder.truncate(0);
        for token in &sequence {
            decoder.advance(&[*token], 0, &mut one_by_one, &mut logits).unwrap();
        }
        assert_eq!(one_by_one, together, "{}", case.name());
        // 앞부분만 남기고 이어도 같다. 앞의 결과는 구하지 않는다.
        decoder.truncate(prompt.len());
        let mut rest = Vec::new();
        decoder.advance(text, text.len() - 1, &mut rest, &mut logits).unwrap();
        assert_eq!(rest, [config.decoder.end]);
        println!("{}: {} tokens, largest error {worst:.3}", case.name(), sequence.len());
    }
}

/// 정한 횟수만큼 계산하고 실패하는 decoder. 그 전까지는 CPU의 decoder로 계산한다.
struct FailingDecoder {
    decoder: Decoder,
    pool: Pool,
    /// 실패하기 전에 시작하는 횟수와 계산하는 횟수.
    starts: usize,
    left: usize,
}

impl ExternalDecoder for FailingDecoder {
    fn start(&mut self, encoded: &[f32]) -> verbatim_nn::Result<()> {
        self.starts = self.starts.checked_sub(1).ok_or("the device is lost")?;
        self.decoder.start(&mut self.pool, &mut encoded.to_vec());
        Ok(())
    }

    fn advance(
        &mut self,
        tokens: &[u32],
        from: usize,
        best: &mut Vec<u32>,
        logits: &mut Vec<f32>,
    ) -> verbatim_nn::Result<()> {
        self.left = self.left.checked_sub(1).ok_or("the device is lost")?;
        best.extend_from_slice(self.decoder.advance(&mut self.pool, tokens, None, from));
        // 한 번에 넣는 토큰은 점수가 남는 수를 넘지 않는다.
        *logits = (0..tokens.len() - from).flat_map(|index| self.decoder.logits(index)).copied().collect();
        Ok(())
    }

    fn truncate(&mut self, len: usize) {
        self.decoder.truncate(len);
    }

    fn trim(&mut self) {
        self.decoder.trim();
    }
}

/// 어디에서 실패해도 CPU만 쓴 것과 글, 단어의 시각, 고른 언어, 헷갈린 낱말이 같다.
#[test]
#[ignore = "needs model files"]
fn the_cpu_takes_over_when_the_external_decoder_fails() {
    let cases = cohere_cases();
    let case = cases.iter().find(|case| case.language == "ko" && case.text().contains("동굴만큼")).unwrap();
    let gguf = Gguf::open(&case.model).unwrap();
    let config = Config::load(&gguf).unwrap();
    let mut pool = Pool::new(THREADS);
    let languages = ["ko", "en"].map(String::from);
    let go = AtomicBool::new(false);
    // 모델이 헷갈리지 않은 음성이라, 한 낱말에 아는 말을 주어 견줄 것을 만든다.
    let known = |text: &str| -> Vec<_> {
        let places = text.match_indices("동굴만큼");
        places.map(|(at, word)| (at..at + word.len(), "동물만큼".to_owned())).collect()
    };
    for language in [Some("ko"), None] {
        let options = Options {
            language,
            candidates: if language.is_none() { &languages } else { &[] },
            split: false,
            said: "",
            said_samples: 0,
            style: case.style,
            words: true,
        };
        let mut cpu = Session::open(&case.model, THREADS, None, None).unwrap();
        let expected = cpu.transcribe(&case.pcm(), &options, &go).unwrap();
        assert_eq!(expected.text, case.text());
        assert_eq!(expected.chosen.is_some(), language.is_none());
        let doubts = cpu.doubts(&expected.text, &known(&expected.text), &go);
        assert!(!expected.words.is_empty() && !doubts.is_empty());
        // 아는 말만 먼저 견줘도 그 뒤에 찾는 것이 같다.
        let again = cpu.transcribe(&case.pcm(), &options, &go).unwrap();
        let known_only = cpu.recheck(&again.text, &known(&again.text), &go);
        assert!(known_only.iter().flat_map(|doubt| &doubt.others).all(|other| other.known) && !known_only.is_empty());
        assert_eq!(cpu.doubts(&again.text, &known(&again.text), &go), doubts);
        // 시작하면서, 처음 계산하면서, 글을 쓰는 도중에, 글을 다 쓴 뒤에 실패한다.
        for (starts, left) in [(0, 0), (1, 0), (1, 1), (1, 7), (1, usize::MAX)] {
            let decoder = Decoder::load(&gguf, &config.decoder, &DECODER, &mut pool).unwrap();
            let failing = FailingDecoder { decoder, pool: Pool::new(THREADS), starts, left };
            let external = External { encoder: None, decoder: Some(Box::new(failing)) };
            let mut session = Session::open_on(&case.model, THREADS, external, None).unwrap();
            let result = session.transcribe(&case.pcm(), &options, &go).unwrap();
            let what = format!("{language:?} after {starts} starts and {left} passes");
            assert_eq!((&result.text, &result.words), (&expected.text, &expected.words), "{what}");
            assert_eq!(result.chosen, expected.chosen, "{what}");
            assert_eq!(session.doubts(&result.text, &known(&result.text), &go), doubts, "{what}");
            if left == usize::MAX {
                // 밖의 decoder로도 아는 말을 먼저 견줄 수 있다.
                let again = session.transcribe(&case.pcm(), &options, &go).unwrap();
                assert_eq!(session.recheck(&again.text, &known(&again.text), &go), known_only, "{what}");
                assert_eq!(session.doubts(&again.text, &known(&again.text), &go), doubts, "{what}");
            }
            let failures: &[&str] = if left == usize::MAX { &[] } else { &["external decoder: the device is lost"] };
            assert_eq!(result.failures, failures, "{what}");
            // 그 뒤로는 CPU에서 하고 실패를 다시 적지 않는다.
            if left != usize::MAX {
                let result = session.transcribe(&case.pcm(), &options, &go).unwrap();
                assert_eq!((result.text, result.failures.len()), (case.text(), 0), "{what}");
            }
        }
    }
}

/// GPU의 decoder가 실패하면 encoder도 놓아, 잃은 장치를 붙잡지 않는다.
#[cfg(windows)]
#[test]
#[ignore = "needs model files"]
fn the_encoder_leaves_the_gpu_when_the_decoder_fails() {
    use verbatim_nn::{
        cohere::GpuEncoder,
        gpu::{D3d12, adapters},
    };
    let case = cohere_cases().remove(0);
    let gguf = Gguf::open(&case.model).unwrap();
    let config = Config::load(&gguf).unwrap();
    let mut pool = Pool::new(THREADS);
    let gpu = adapters().unwrap().first().map_or_else(D3d12::software, D3d12::new).unwrap();
    let encoder = Box::new(GpuEncoder::load(gpu, &gguf, &mut pool).unwrap());
    let decoder = Decoder::load(&gguf, &config.decoder, &DECODER, &mut pool).unwrap();
    let decoder = Box::new(FailingDecoder { decoder, pool, starts: 2, left: 3 });
    let external = External { encoder: Some(encoder), decoder: Some(decoder) };
    let mut session = Session::open_on(&case.model, THREADS, external, None).unwrap();
    assert!(session.has_external());
    let options = Options {
        language: Some(&case.language),
        candidates: &[],
        split: false,
        said: "",
        said_samples: 0,
        style: case.style,
        words: true,
    };
    let result = session.transcribe(&case.pcm(), &options, &AtomicBool::new(false)).unwrap();
    assert_eq!((result.text, result.failures.len()), (case.text(), 1));
    assert!(!session.has_external());
    // 그 뒤에는 encoder도 CPU에서 실행한다.
    session.trim();
    let result = session.transcribe(&case.pcm(), &options, &AtomicBool::new(false)).unwrap();
    assert_eq!((result.text, result.failures.len()), (case.text(), 0));
}

/// 음성에서 글과 단어 타임스탬프까지 이어서 실행한다.
#[test]
#[ignore = "needs model files"]
fn the_session_gives_the_same_transcripts() {
    let mut open: Option<(PathBuf, Session)> = None;
    for case in cohere_cases() {
        if open.as_ref().is_none_or(|(model, _)| *model != case.model) {
            drop(open.take());
            open = Some((case.model.clone(), Session::open(&case.model, THREADS, None, None).unwrap()));
        }
        let session = &mut open.as_mut().unwrap().1;
        let pcm = case.pcm();
        let options = Options {
            language: Some(&case.language),
            candidates: &[],
            split: false,
            said: "",
            said_samples: 0,
            style: case.style,
            words: true,
        };
        let go = AtomicBool::new(false);
        let result = session.transcribe(&pcm, &options, &go).unwrap();
        assert_eq!(result.text, case.text(), "{}", case.name());
        assert_eq!(result.stop, Stop::End);
        // encoder의 양자화 오차 때문에 경계가 CTC 프레임 한 칸(80 ms)까지는 옮겨질 수 있다. 옮겨진 단어의 수를 센다.
        let moved = |words: &[Word]| {
            assert_eq!(words.len(), case.words().len(), "{}", case.name());
            let pairs = words.iter().zip(case.words());
            let moved = pairs.filter(|(word, (start, end, text))| {
                let by = word.start_ms.abs_diff(*start).max(word.end_ms.abs_diff(*end));
                assert!(word.text == *text && by <= 80, "{word:?} {start} {end}");
                by > 0
            });
            moved.count()
        };
        let own = moved(&result.words);
        let aligned = moved(&session.align(&pcm, Some(&case.language), &case.text(), &go).unwrap());

        // 같은 음성을 다시 전사하면 앞의 글이 초안이 되고, 결과는 그대로다.
        let again = session.transcribe(&pcm, &options, &go).unwrap();
        assert_eq!((&again.text, &again.words), (&result.text, &result.words));
        assert_eq!(again.passes, 1);
        // 한 번에 들어가는 음성이면 encoder도 다시 실행하지 않는다.
        assert_eq!(again.times.encoder.is_zero(), pcm.len() <= 30 * 16_000, "{}", case.name());
        let stopped = session.transcribe(&pcm, &options, &AtomicBool::new(true)).unwrap();
        assert_eq!((stopped.stop, stopped.text.as_str()), (Stop::Aborted, ""));
        // 메모리를 돌려준 뒤에도 결과가 같다.
        session.trim();
        assert_eq!(session.transcribe(&pcm, &options, &go).unwrap().text, result.text);
        println!(
            "{}: {} passes, then 1; {own} and {aligned} of {} words moved",
            case.name(),
            result.passes,
            result.words.len()
        );
    }
}

/// 다시 놓은 가중치를 파일로 저장하기 전과 뒤, 그리고 그 파일로 다시 연 모델의 결과가 같다.
#[test]
#[ignore = "needs model files"]
fn saved_weights_give_the_same_transcripts() {
    let mut models = Vec::new();
    for case in cohere_cases() {
        if models.contains(&case.model) {
            continue;
        }
        models.push(case.model.clone());
        let name = case.model.file_name().unwrap().to_string_lossy();
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        let started = std::time::Instant::now();
        let open = |external| Session::open(&case.model, THREADS, external, Some(&dir)).unwrap();
        // encoder가 도중에 실패해 CPU용 encoder와 단어 경계 head를 나중에 읽는 것부터 시작한다.
        let mut session = open(Some(Box::new(Failing { outputs: None })));
        let first = started.elapsed();
        assert!(!is_saved(&case.model, &dir, true));
        let options = Options {
            language: Some(&case.language),
            candidates: &[],
            split: false,
            said: "",
            said_samples: 0,
            style: case.style,
            words: true,
        };
        let pcm = case.pcm();
        let run = |session: &mut Session| {
            session.trim();
            let result = session.transcribe(&pcm, &options, &AtomicBool::new(false)).unwrap();
            (result.text, result.words)
        };
        let expected = run(&mut session);
        assert_eq!(expected.0, case.text());

        let unsaved = session.unsaved().unwrap();
        let bytes = unsaved.bytes();
        unsaved.save().unwrap();
        assert!(is_saved(&case.model, &dir, false));
        session.reopen().unwrap();
        assert_eq!(run(&mut session), expected);
        drop(session);

        let started = std::time::Instant::now();
        let mut session = open(None);
        let second = started.elapsed();
        assert_eq!(run(&mut session), expected);
        assert!(session.unsaved().is_none());
        println!("{name}: {} MB, opened in {first:.0?} without the encoder, then {second:.0?} with it", bytes >> 20);
        drop(session);
        fs::remove_dir_all(dir).unwrap();
    }
}

/// 정한 일에서 실패하는, crate 밖의 encoder. 그 전까지는 기준값을 돌려준다.
struct Failing {
    /// decoder의 입력, CTC head의 입력, 단어 경계 head의 입력. 비어 있으면 encoder부터 실패한다.
    outputs: Option<[Vec<f32>; 3]>,
}

impl ExternalEncoder for Failing {
    fn encode(&mut self, _mel: &[f32], heads: bool, out: &mut Output) -> verbatim_nn::Result<bool> {
        let fill = |out: &mut [f32], from: &[f32]| out.copy_from_slice(&from[..out.len()]);
        let [encoded, ctc, boundary] = self.outputs.as_ref().ok_or("the device is gone")?;
        fill(&mut out.encoded, encoded);
        if heads {
            fill(&mut out.ctc, ctc);
            fill(&mut out.boundary, boundary);
        }
        Ok(true)
    }

    fn boundary(&mut self, _scores: &mut [[f32; 2]]) -> verbatim_nn::Result<bool> {
        Err("the device is gone".into())
    }
}

#[test]
#[ignore = "needs model files"]
fn the_cpu_takes_over_when_the_external_encoder_fails() {
    let case = cohere_cases().into_iter().find(|case| case.name().contains("ko10")).expect("no reference of ko10");
    let gguf = Gguf::open(&case.model).unwrap();
    let layer = |index: usize| case.floats(&format!("enc.block.{index}.out"));
    let recorded =
        [case.floats("dec.enc_out"), layer(Ctc::layer(&gguf).unwrap()), layer(Boundary::layer(&gguf).unwrap())];
    let options = Options {
        language: Some(&case.language),
        candidates: &[],
        split: false,
        said: "",
        said_samples: 0,
        style: case.style,
        words: true,
    };
    for outputs in [None, Some(recorded)] {
        let mut session = Session::open(&case.model, THREADS, Some(Box::new(Failing { outputs })), None).unwrap();
        assert!(session.has_external());
        for failures in [1, 0] {
            let result = session.transcribe(&case.pcm(), &options, &AtomicBool::new(false)).unwrap();
            assert_eq!(result.text, case.text());
            assert_eq!(result.words.len(), case.words().len());
            assert_eq!(result.failures.len(), failures, "{:?}", result.failures);
            assert!(!session.has_external());
            // NPU와 나눠 쓰던 스레드 수를 도중에 늘린다.
            session.set_threads(THREADS + 2);
        }
    }
}

/// 이 crate가 계산한 mel과 기준값의 차이.
#[test]
#[ignore = "needs model files"]
fn the_mel_is_the_same() {
    for case in cohere_cases() {
        let gguf = Gguf::open(&case.model).unwrap();
        let config = MelConfig::read(&gguf).unwrap();
        let expected = case.mel(config.n_mels);
        let mut own = Vec::new();
        Mel::new(config).unwrap().compute(&case.pcm(), 0, &mut own).unwrap();
        assert_eq!(own.len(), expected.len(), "{}", case.name());
        let error = own.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        println!("{}: mel max error {error:.6}", case.name());
        assert!(error < 0.01);
    }
}

/// 자동으로 고른 언어의 결과는 그 언어를 정해 준 결과와 같다.
#[test]
#[ignore = "needs model files"]
fn the_chosen_language_gives_the_same_text_as_when_it_is_given() {
    let phone = |codes: &[&str]| codes.iter().map(|&code| code.to_owned()).collect::<Vec<_>>();
    let phones = [phone(&["ko", "en", "ja"]), phone(&["ja", "en", "ko"]), phone(&["ko", "en", "ru"]), phone(&["ko"])];
    let cases = cohere_cases();
    let mut session = Session::open(&cases[0].model, THREADS, None, None).unwrap();
    let go = AtomicBool::new(false);
    for case in cases.iter().filter(|case| case.model == cases[0].model) {
        let pcm = case.pcm();
        let mut run = |language: Option<&str>, candidates: &[String], pcm: &[f32]| {
            session.trim();
            let options = Options {
                language,
                candidates,
                split: true,
                said: "",
                said_samples: 0,
                style: case.style,
                words: true,
            };
            session.transcribe(pcm, &options, &go).unwrap()
        };
        let given = run(Some(&case.language), &[], &pcm);
        assert!(given.chosen.is_none());
        assert_eq!(given.encoded, pcm.len());
        for candidates in &phones {
            let auto = run(None, candidates, &pcm);
            // encoder는 전체를 한 번, 후보가 둘 이상이면 언어가 바뀌는지 보는 창을 띄엄띄엄 하나씩만 실행한다.
            let all = if candidates.len() > 1 { windows(pcm.len()) } else { 0 };
            // 말이 없는 곳처럼 뚜렷하지 않은 창이 있으면 그 옆도 본다.
            let seen = (auto.encoded - pcm.len()) / WINDOW;
            println!("{seen} of {all} windows");
            assert!(first_windows(all, 0) <= seen && seen <= all);
            assert_eq!(auto.encoded, pcm.len() + seen * WINDOW);
            let chosen = auto.chosen.unwrap();
            println!(
                "{} {candidates:?}: {chosen:?}, {:?} and {:?}",
                case.name(),
                auto.times.decoder,
                given.times.decoder
            );
            if candidates.contains(&case.language) {
                assert_eq!(chosen.language, case.language);
                assert_eq!((&auto.text, &auto.words), (&given.text, &given.words));
            } else {
                assert_eq!((chosen.language.as_str(), chosen.lead), ("ko", None));
            }
        }
        // 모델이 첫째 언어를 모르면 모델이 정한다.
        assert!(run(None, &phone(&["ru", "en", "ko"]), &pcm).chosen.is_none());

        // 말하는 동안처럼 늘려 가며 전사해도 처음부터 전사한 것과 같다.
        session.trim();
        for end in (1..).map(|second| second * 16_000).take_while(|end| *end < pcm.len()).chain([pcm.len()]) {
            let options = Options {
                language: None,
                candidates: &phones[0],
                split: true,
                said: "",
                said_samples: 0,
                style: case.style,
                words: false,
            };
            let partial = session.transcribe(&pcm[..end], &options, &go).unwrap();
            let chosen = partial.chosen.unwrap();
            assert!(end < 3 * 16_000 || chosen.language == case.language, "{} {end}: {chosen:?}", case.name());
            assert!(end < pcm.len() || partial.text == given.text);
        }
    }
}

/// 언어가 바뀌는지 보는 창의 길이. 1초마다 하나씩 있고, 두 개보다 적으면 보지 않는다.
const WINDOW: usize = 3 * 16_000;

fn windows(samples: usize) -> usize {
    let count = (samples + 16_000).saturating_sub(WINDOW) / 16_000;
    if count < 2 { 0 } else { count }
}

/// 언어가 바뀐 낌새가 없을 때 `count`개 가운데 보는 창의 수. `known`번보다 앞의 창은 이미 봤다.
fn first_windows(count: usize, known: usize) -> usize {
    (known..count).filter(|index| index % 3 == 0 || index + 1 == count).count()
}

/// 두 언어를 이어 말하면 언어가 바뀐 곳에서 나눠, 둘 다 저마다의 언어로 받아쓴다.
#[test]
#[ignore = "needs model files"]
fn two_languages_in_one_segment_are_both_written() {
    let cases = Case::of("cohere");
    let find = |language: &str| {
        let case = cases.iter().find(|case| case.language == language).expect("no reference values");
        let pcm = case.pcm();
        (case, pcm[..pcm.len().min(10 * 16_000)].to_vec())
    };
    let ((korean, ko), (_, en)) = (find("ko"), find("en"));
    let mut session = Session::open(&korean.model, THREADS, None, None).unwrap();
    let phone = ["ko", "en", "ja"].map(str::to_owned);
    let go = AtomicBool::new(false);
    for (first, second, last) in [(&ko, &en, "en"), (&en, &ko, "ko")] {
        let pcm = [&first[..], second].concat();
        let options = Options {
            language: None,
            candidates: &phone,
            split: true,
            said: "",
            said_samples: 0,
            style: korean.style,
            words: true,
        };
        session.trim();
        let whole = session.transcribe(&pcm, &options, &go).unwrap();
        println!("{}", whole.text);
        let letters = |range: std::ops::RangeInclusive<char>| whole.text.chars().filter(|c| range.contains(c)).count();
        assert!(letters('가'..='힣') > 15 && letters('a'..='z') > 50);
        assert_eq!(whole.chosen.unwrap().language, last);
        assert!(whole.words.is_sorted_by_key(|word| word.start_ms));
        assert!(whole.words.last().unwrap().end_ms > first.len() / 16);
        // 나눠도 조각의 길이를 더하면 전체와 같다.
        let all = windows(pcm.len());
        let seen = (whole.encoded - pcm.len()) / WINDOW;
        assert!(first_windows(all, 0) < seen && seen <= all, "{seen} of {all}");
        assert_eq!(whole.encoded, pcm.len() + seen * WINDOW);

        // 늘려 가며 전사해도 마지막 글은 같다. 한 언어를 정해 주면 나누지 않는다.
        session.trim();
        let partial = Options { words: false, ..options };
        let (mut text, mut seen) = (String::new(), 0);
        for end in (1..).map(|second| second * 16_000).take_while(|end| *end < pcm.len()).chain([pcm.len()]) {
            let result = session.transcribe(&pcm[..end], &partial, &go).unwrap();
            // 앞의 전사에서 본 창은 다시 계산하지 않는다.
            assert_eq!(result.encoded, end + (windows(end) - seen) * WINDOW, "{end}");
            (text, seen) = (result.text, windows(end));
        }
        assert_eq!(text, whole.text);
        let given = session.transcribe(&pcm, &Options { language: Some("ko"), ..partial }, &go).unwrap();
        assert!(given.chosen.is_none());
        // 앞부분만 전사한 뒤에 다른 음성이 이어지면, 앞에서 본 창 가운데 그 앞부분의 것만 다시 쓴다.
        let kept = 7 * 16_000;
        let other = [&pcm[..kept], &pcm[..kept]].concat();
        session.trim();
        session.transcribe(&pcm, &partial, &go).unwrap();
        session.transcribe(&pcm[..kept], &partial, &go).unwrap();
        let result = session.transcribe(&other, &partial, &go).unwrap();
        let (all, known) = (windows(other.len()), windows(kept));
        let seen = (result.encoded - other.len()) / WINDOW;
        assert!(first_windows(all, known) <= seen && seen <= all - known, "{seen}");
        // 나누지 않기로 하면 전체를 한 번만 계산한다.
        session.trim();
        let single = session.transcribe(&pcm, &Options { split: false, ..partial }, &go).unwrap();
        assert_eq!(single.encoded, pcm.len());
        // 멈추라는 신호가 있으면 창도 계산하지 않는다.
        session.trim();
        let stopped = session.transcribe(&pcm, &partial, &AtomicBool::new(true)).unwrap();
        assert_eq!((stopped.stop, stopped.text.as_str()), (Stop::Aborted, ""));
    }
}

#[test]
#[ignore = "needs model files"]
fn listening_in_english_does_not_change_the_doubts() {
    let cases = cohere_cases();
    let go = AtomicBool::new(false);
    let (mut found, mut heard) = (0, 0);
    let mut session = Session::open(&cases[0].model, THREADS, None, None).unwrap();
    for case in cases.iter().filter(|case| case.model == cases[0].model && case.language == "ko") {
        let pcm = case.pcm();
        // 소음을 섞어 헷갈리게 한다.
        let mut seed = 7_u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as f32 / 32_768.0 - 1.0
        };
        let pcm: Vec<f32> = pcm.iter().map(|x| x + 0.005 * noise()).collect();
        let mut run = |least: Option<f32>, asked: bool| {
            session.trim();
            let options = Options {
                language: Some("ko"),
                candidates: &[],
                split: false,
                said: "",
                said_samples: 0,
                style: case.style,
                words: false,
            };
            let text = session.transcribe(&pcm, &options, &go).unwrap().text;
            if asked {
                // 사전의 단어를 먼저 되물으면 decoder의 상태가 글의 도중까지만 남는다.
                let last = text.rfind(' ').map_or(0, |at| at + 1);
                session.recheck(&text, &[(last..text.len(), "사전".to_owned())], &go);
            }
            if let Some(least) = least {
                let again = session.again(&pcm, &text, ["ko", "en"], case.style, least, &go).unwrap();
                assert!(again.is_none() || least < 0.0);
                heard += usize::from(again.is_some());
            }
            session.doubts(&text, &[], &go)
        };
        let plain = run(None, false);
        println!("{}: {} doubts", case.name(), plain.len());
        found += plain.len();
        // 끝까지 들었을 때와, 언어의 점수만 보고 그만두었을 때
        for (least, asked) in [(f32::MIN, false), (f32::MAX, false), (f32::MIN, true), (f32::MAX, true)] {
            let after = run(Some(least), asked);
            assert_eq!(plain.len(), after.len());
            for (a, b) in plain.iter().zip(&after) {
                assert_eq!((&a.range, a.others.len()), (&b.range, b.others.len()));
                assert!((a.margin - b.margin).abs() < 1e-3, "{a:?} {b:?}");
            }
        }
    }
    println!("{found} doubts, {heard} heard in English");
    assert!(found > 0 && heard > 0);
}
