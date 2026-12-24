//! Qwen3-ASR을 transcribe.cpp의 결과와 비교하는 시험. 기준값은 `models/nn-ref/`에 있고, transcribe.cpp를 지우기 전의 커밋에 있는
//! `nn/tests/reference.sh`로 만들었다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test qwen -- --ignored --nocapture --test-threads 1
//! ```

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use common::{Case, relative_error};
use verbatim_nn::{
    Result,
    generate::Stop,
    gguf::Gguf,
    is_saved,
    kernels::Pool,
    qwen::{Encoder, EncoderConfig, ExternalEncoder, Options, Session},
    transcript::Transcript,
};

const THREADS: usize = 4;

fn cases() -> Vec<Case> {
    Case::of("Qwen3-ASR")
}

#[test]
#[ignore = "needs model files"]
fn the_encoder_gives_the_same_values() {
    let mut pool = Pool::new(THREADS);
    for case in cases() {
        let gguf = Gguf::open(&case.model).unwrap();
        let config = EncoderConfig::load(&gguf).unwrap();
        let mut encoder = Encoder::load(&gguf, &mut pool).unwrap();
        let mel = case.floats("enc.mel.in");
        let frames = mel.len() / config.mels;
        let mel: Vec<f32> = (0..frames).flat_map(|frame| mel[frame..].iter().step_by(frames).copied()).collect();
        let mut out = Vec::new();
        assert!(encoder.run(&mut pool, &mel, &AtomicBool::new(false), &mut out));
        let expected = case.floats("enc.proj.out");
        assert_eq!(out.len(), expected.len());
        let error = relative_error(&out, &expected, config.out);
        println!("{}: relative error {error:.4}", case.name());
        assert!(error < 0.05);
        assert!(!encoder.run(&mut pool, &mel, &AtomicBool::new(true), &mut out));
    }
}

/// 글자가 기준값과 같은지 확인하고, 띄어쓰기와 문장 부호까지 같은지를 돌려준다.
///
/// 8비트 계산의 반올림이 달라서 점수가 거의 같은 두 토큰의 순위는 바뀔 수 있다. 지금의 기준값에서는 띄어쓰기와 끝의
/// 마침표가 그렇다.
fn compare(case: &Case, result: &Transcript) -> bool {
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let same = result.text == case.text();
    println!("{}: {} tokens in {} passes, same {same}", case.name(), result.tokens, result.passes);
    if !same {
        println!("  own       {}\n  reference {}", result.text, case.text());
    }
    assert_eq!(letters(&result.text), letters(&case.text()));
    same
}

/// 기준값의 encoder 출력을 그대로 내는 encoder.
struct Recorded(Vec<f32>);

impl ExternalEncoder for Recorded {
    fn encode(&mut self, _mel: &[f32], out: &mut [f32]) -> Result<bool> {
        out.copy_from_slice(&self.0);
        Ok(true)
    }
}

/// encoder의 차이를 빼고 decoder만 비교한다.
#[test]
#[ignore = "needs model files"]
fn the_decoder_gives_the_same_texts() {
    for case in cases() {
        let encoder = Recorded(case.floats("enc.proj.out"));
        let mut session = Session::open(&case.model, THREADS, Some(Box::new(encoder)), None).unwrap();
        let options = Options { language: Some(&case.language), vocabulary: &[] };
        let result = session.transcribe(&case.pcm(), &options, &AtomicBool::new(false)).unwrap();
        compare(&case, &result);
    }
}

struct Failing;

impl ExternalEncoder for Failing {
    fn encode(&mut self, _mel: &[f32], _out: &mut [f32]) -> Result<bool> {
        Err("the device is gone".into())
    }
}

#[test]
#[ignore = "needs model files"]
fn the_session_gives_the_same_texts() {
    let mut open: Option<(PathBuf, Session)> = None;
    let (mut same, mut count) = (0, 0);
    for case in cases() {
        if open.as_ref().is_none_or(|(model, _)| *model != case.model) {
            drop(open.take());
            // 처음에는 crate 밖의 encoder가 실패해 CPU가 대신한다.
            open =
                Some((case.model.clone(), Session::open(&case.model, THREADS, Some(Box::new(Failing)), None).unwrap()));
        }
        let session = &mut open.as_mut().unwrap().1;
        let options = Options { language: Some(&case.language), vocabulary: &[] };
        let (pcm, go) = (case.pcm(), AtomicBool::new(false));
        let result = session.transcribe(&pcm, &options, &go).unwrap();
        assert!(!session.has_external());
        assert_eq!(result.stop, Stop::End);
        let again = session.transcribe(&pcm, &options, &go).unwrap();
        assert_eq!((again.text.as_str(), again.passes), (result.text.as_str(), 1));
        let stopped = session.transcribe(&pcm, &options, &AtomicBool::new(true)).unwrap();
        assert_eq!(stopped.stop, Stop::Aborted);

        // 언어를 정하지 않으면 모델이 언어의 이름부터 쓰지만 글에는 남지 않는다.
        let auto = session.transcribe(&pcm, &Options { language: None, vocabulary: &[] }, &go).unwrap();
        assert!(!auto.text.contains("language") && !auto.text.is_empty(), "{}", auto.text);

        (same, count) = (same + usize::from(compare(&case, &result)), count + 1);
    }
    println!("{same} of {count} texts are the same");
}

/// 다시 놓은 가중치를 파일로 저장하기 전과 뒤, 그리고 그 파일로 다시 연 모델의 글이 같다.
#[test]
#[ignore = "needs model files"]
fn saved_weights_give_the_same_text() {
    let case = cases().into_iter().find(|case| case.name().ends_with("ko5")).expect("no ko5");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-{}", module_path!(), std::process::id()));
    let open = || Session::open(&case.model, THREADS, None, Some(&dir)).unwrap();
    let pcm = case.pcm();
    let run = |session: &mut Session| {
        session.trim();
        session
            .transcribe(&pcm, &Options { language: Some(&case.language), vocabulary: &[] }, &AtomicBool::new(false))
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
struct FailsLater(usize);

impl ExternalEncoder for FailsLater {
    fn encode(&mut self, _: &[f32], out: &mut [f32]) -> Result<bool> {
        if self.0 == 0 {
            out.fill(f32::NAN);
            return Err("lost".into());
        }
        self.0 -= 1;
        out.fill(0.01);
        Ok(true)
    }
}

#[test]
#[ignore = "needs model files"]
fn the_cpu_takes_over_when_the_external_encoder_fails() {
    let case = &cases()[0];
    let (pcm, go) = (case.pcm(), AtomicBool::new(false));
    let options = Options { language: Some(&case.language), vocabulary: &[] };
    let expected =
        Session::open(&case.model, THREADS, None, None).unwrap().transcribe(&pcm, &options, &go).unwrap().text;
    for works in [0, 1] {
        let mut session = Session::open(&case.model, THREADS, Some(Box::new(FailsLater(works))), None).unwrap();
        for _ in 0..works {
            let wrong = session.transcribe(&pcm[..pcm.len() / 2], &options, &go).unwrap();
            println!("before the failure: {:?} {}", wrong.stop, wrong.text);
        }
        for failures in [1, 0] {
            let result = session.transcribe(&pcm, &options, &go).unwrap();
            assert_eq!((result.text.as_str(), result.failures.len()), (expected.as_str(), failures));
            assert!(!session.has_external());
            session.set_threads(THREADS + 2);
        }
    }
}
