//! TinyASR의 원래 구현(c2e03f264)이 낸 음성 특징, encoder의 출력, 토큰과 비교한다. 기준값과 압축을 푼 모델 파일은
//! `models/tiny-ref/`(한국어)와 `models/tiny-ref-en-f32/`(영어)에 있다. 영어의 기준값은 정수 가중치를 f32로 풀어 계산한 것이다. 원래 구현이
//! 정수로 계산한 값은 그 값과 우리 값보다 더 멀다.

use std::{fs, path::PathBuf, sync::atomic::AtomicBool};

use verbatim_nn::{
    audio::Fbank,
    kernels::Pool,
    tiny::{Decoder, Encoder, File, Token},
};

fn models() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../models")
}

/// 기준값과 모델이 있는 폴더.
struct Reference(PathBuf);

impl Reference {
    fn floats(&self, name: &str) -> Vec<f32> {
        let bytes = fs::read(self.0.join(name)).unwrap();
        bytes.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect()
    }

    fn tokens(&self, name: &str) -> Vec<Token> {
        let text = fs::read_to_string(self.0.join(name)).unwrap();
        let token = |line: &str| {
            let fields: Vec<&str> = line.split(' ').collect();
            Token {
                id: fields[0].parse().unwrap(),
                frame: fields[1].parse().unwrap(),
                score: fields[2].parse().unwrap(),
            }
        };
        text.lines().map(token).collect()
    }
}

/// 두 배열의 차이의 크기를 기준값의 크기로 나눈 값.
fn error(values: &[f32], expected: &[f32]) -> f64 {
    assert_eq!(values.len(), expected.len());
    let sum = |values: &mut dyn Iterator<Item = f32>| values.map(|x| f64::from(x).powi(2)).sum::<f64>();
    let difference = sum(&mut values.iter().zip(expected).map(|(a, b)| a - b));
    (difference / sum(&mut expected.iter().copied())).sqrt()
}

#[test]
#[ignore = "needs the models"]
fn matches_the_original_in_korean() {
    compare("tiny-ref", "ko.tzf", true);
}

#[test]
#[ignore = "needs the models"]
fn matches_the_original_in_english() {
    compare("tiny-ref-en-f32", "en-ru-uk.tzf", false);
}

/// `whole`이면 토큰을 우리 encoder의 출력에서 찾는다. 아니면 기준값인 encoder의 출력에서 찾는다. 영어의 긴 음성에는 양자화 오차만으로도
/// 토큰이 달라지는 곳이 있다.
fn compare(folder: &str, model: &str, whole: bool) {
    let reference = Reference(models().join(folder));
    let file = File::parse(fs::read(reference.0.join(model)).unwrap()).unwrap();
    let mut pool = Pool::new(4);
    let mut encoder = Encoder::load(&file, &mut pool, 0).unwrap();
    let mut decoder = Decoder::load(&file, &mut pool, encoder.width()).unwrap();
    let stop = AtomicBool::new(false);
    let mut names: Vec<String> = fs::read_dir(&reference.0)
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.file_name().to_str()?.strip_suffix(".pcm")?.to_owned()))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    for name in names {
        let mel = Fbank::default().compute(&reference.floats(&format!("{name}.pcm")));
        let mel_error = error(&mel, &reference.floats(&format!("{name}.fbank")));
        let encoded = encoder.run(&mut pool, &mel, &stop).unwrap();
        let expected = reference.floats(&format!("{name}.enc"));
        let encoder_error = error(encoded, &expected);
        let encoded = if whole { encoded } else { &expected };
        println!("{name}: mel {mel_error:.1e}, encoder {encoder_error:.1e}");
        // 잰 값은 2.3e-7과 2.7e-2보다 크지 않았다. encoder의 입력을 양자화하는 방법이 원래 구현과 다르다.
        assert!(mel_error < 1e-6 && encoder_error < 0.06);
        for (kind, written) in [("greedy", decoder.greedy(encoded, &stop)), ("tokens", decoder.beam(encoded, 4, &stop))]
        {
            let (written, expected) = (written.unwrap(), reference.tokens(&format!("{name}.{kind}")));
            let ids = |tokens: &[Token]| tokens.iter().map(|token| (token.id, token.frame)).collect::<Vec<_>>();
            assert_eq!(ids(&written), ids(&expected), "{name} {kind}");
        }
    }
}
