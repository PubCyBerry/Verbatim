//! transcribe.cpp가 낸 결과와 비교하는 시험. 모델과 기준값이 저장소 밖에 있어서 따로 실행한다.
//!
//! 기준값은 `models/nn-ref/<이름>/`에 있고 `nn/tests/reference.sh`가 만든다. 없으면 건너뛴다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test reference -- --ignored --nocapture --test-threads 1
//! ```

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use verbatim_nn::{
    audio::{Mel, MelConfig},
    cohere::{
        Boundary, Config, Ctc, DECODER, Encoder, ExternalEncoder, Labels, Options, Output, Previous, Scores, Session,
        Style, Word,
    },
    decoder::Decoder,
    generate::{Pools, Stop, generate},
    gguf::Gguf,
    kernels::Pool,
    text::Tokenizer,
};

const THREADS: usize = 4;

struct Case {
    dir: PathBuf,
    model: PathBuf,
    language: String,
    style: Style,
    /// 음성 파일과 그 가운데 쓰는 부분(ms).
    wav: Option<PathBuf>,
    range: Option<(usize, usize)>,
}

impl Case {
    fn all() -> Vec<Self> {
        Self::list("")
    }

    fn list(folder: &str) -> Vec<Self> {
        let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models");
        let Ok(dirs) = fs::read_dir(models.join("nn-ref").join(folder)) else { return Vec::new() };
        let mut cases: Vec<_> = dirs
            .filter_map(|entry| {
                let dir = entry.ok()?.path();
                let text = fs::read_to_string(dir.join("case.txt")).ok()?;
                let mut fields = text.split_whitespace();
                let model = models.join(fields.next()?);
                let language = fields.next()?.to_owned();
                let style = if fields.next()? == "clean" { Style::Clean } else { Style::Verbatim };
                let wav = fields.next().map(|path| models.join("..").join(path));
                let mut ms = || fields.next()?.parse::<usize>().ok();
                let range = ms().zip(ms());
                dir.join("result.txt").exists().then_some(Self { dir, model, language, style, wav, range })
            })
            .collect();
        cases.sort_by(|a, b| (&a.model, &a.dir).cmp(&(&b.model, &b.dir)));
        cases
    }

    fn name(&self) -> &str {
        self.dir.file_name().unwrap().to_str().unwrap()
    }

    fn floats(&self, name: &str) -> Vec<f32> {
        let bytes = fs::read(self.dir.join(format!("{name}.f32"))).unwrap();
        bytes.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect()
    }

    /// `[프레임][mel]`. 기준값은 `[mel][프레임]`이고 끝에 빈 프레임이 하나 더 있다.
    fn mel(&self, mels: usize) -> Vec<f32> {
        let mel = self.floats("enc.mel.in");
        let stride = mel.len() / mels;
        (0..stride - 1).flat_map(|frame| mel[frame..].iter().step_by(stride).copied()).collect()
    }

    fn pcm(&self) -> Vec<f32> {
        let bytes = fs::read(self.wav.as_ref().unwrap()).unwrap();
        let data = bytes.windows(4).position(|name| name == b"data").unwrap() + 8;
        let pcm = bytes[data..].as_chunks().0.iter().map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0);
        let (start, end) = self.range.unwrap_or((0, usize::MAX / 16));
        pcm.skip(start * 16).take((end - start) * 16).collect()
    }

    /// 단어의 시작과 끝(ms)과 글자.
    fn words(&self) -> Vec<(usize, usize, String)> {
        let result = fs::read_to_string(self.dir.join("result.txt")).unwrap();
        let words = result.lines().skip(1).map(|line| {
            let mut fields = line.splitn(3, ' ');
            let mut time = || fields.next().unwrap().parse().unwrap();
            (time(), time(), fields.next().unwrap().to_owned())
        });
        words.collect()
    }

    fn text(&self) -> String {
        fs::read_to_string(self.dir.join("result.txt")).unwrap().lines().next().unwrap().to_owned()
    }
}

fn argmax(values: &[f32]) -> u32 {
    (0..values.len()).max_by(|&a, &b| values[a].total_cmp(&values[b]).then(b.cmp(&a))).unwrap() as u32
}

#[test]
#[ignore = "needs model files"]
fn the_decoder_gives_the_same_tokens_and_scores() {
    let mut pool = Pool::new(THREADS);
    for case in Case::all() {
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
            batch.extend(decoder.advance(&mut pool, tokens, 0));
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
        assert_eq!(decoder.advance(&mut pool, &sequence, 0), batch);
        decoder.truncate(0);
        for (token, together) in sequence.iter().zip(&together) {
            decoder.advance(&mut pool, &[*token], 0);
            assert!(decoder.logits(0) == together, "{}", case.name());
        }
    }
}

#[test]
#[ignore = "needs model files"]
fn the_heads_give_the_same_words() {
    let mut pool = Pool::new(THREADS);
    for case in Case::all() {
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
    for folder in folders.into_iter().flatten() {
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
            let plain = generate(&mut decoder, &mut pools, &prompt, &mut Previous::new(&[]), usize::MAX, &|| false);
            decoder.truncate(0);
            let drafted =
                generate(&mut decoder, &mut pools, &prompt, &mut Previous::new(&draft), usize::MAX, &|| false);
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

/// 프레임마다 구한 상대 오차의 중앙값. 말이 없는 프레임은 정규화 때문에 값이 불안정해서 평균을 쓰지 않는다.
fn relative_error(own: &[f32], reference: &[f32], width: usize) -> f64 {
    let square = |value: f32| f64::from(value) * f64::from(value);
    let mut errors: Vec<f64> = own
        .chunks_exact(width)
        .zip(reference.chunks_exact(width))
        .map(|(own, reference)| {
            let error: f64 = own.iter().zip(reference).map(|(a, b)| square(a - b)).sum();
            (error / reference.iter().map(|&value| square(value)).sum::<f64>()).sqrt()
        })
        .collect();
    errors.sort_by(f64::total_cmp);
    errors[errors.len() / 2]
}

#[test]
#[ignore = "needs model files"]
fn the_encoder_gives_the_same_values() {
    let mut pool = Pool::new(THREADS);
    let mut pools = Pools::new(THREADS);
    for case in Case::all() {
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
            &generate(&mut decoder, &mut pools, &prompt, &mut Previous::new(&[]), usize::MAX, &|| false).tokens,
        );
        println!("{}: relative errors {errors:.4?}", case.name());
        assert_eq!(text, case.text(), "{}", case.name());
        assert!(errors.iter().all(|&error| error < 0.03));
    }
}

/// 음성에서 글과 단어 타임스탬프까지 이어서 실행한다.
#[test]
#[ignore = "needs model files"]
fn the_session_gives_the_same_transcripts() {
    let mut open: Option<(PathBuf, Session)> = None;
    for case in Case::all() {
        if open.as_ref().is_none_or(|(model, _)| *model != case.model) {
            drop(open.take());
            open = Some((case.model.clone(), Session::open(&case.model, THREADS, None).unwrap()));
        }
        let session = &mut open.as_mut().unwrap().1;
        let pcm = case.pcm();
        let options = Options { language: Some(&case.language), style: case.style, words: true };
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
    let Some(case) = Case::all().into_iter().find(|case| case.name().contains("ko10")) else { return };
    let gguf = Gguf::open(&case.model).unwrap();
    let layer = |index: usize| case.floats(&format!("enc.block.{index}.out"));
    let recorded =
        [case.floats("dec.enc_out"), layer(Ctc::layer(&gguf).unwrap()), layer(Boundary::layer(&gguf).unwrap())];
    let options = Options { language: Some(&case.language), style: case.style, words: true };
    for outputs in [None, Some(recorded)] {
        let mut session = Session::open(&case.model, THREADS, Some(Box::new(Failing { outputs }))).unwrap();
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
    for case in Case::all() {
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
