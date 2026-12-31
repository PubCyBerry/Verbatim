//! TinyASR의 원래 구현(c2e03f264)이 낸 음성 특징, encoder의 출력, 토큰과 비교한다. 기준값과 압축을 푼 모델 파일은
//! `models/tiny-ref/`에 있다.

use std::{fs, path::PathBuf, sync::atomic::AtomicBool};

use verbatim_nn::{
    kernels::Pool,
    tiny::{Decoder, Encoder, Fbank, File, Token},
};

fn models() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../models")
}

fn floats(name: &str) -> Vec<f32> {
    let bytes = fs::read(models().join("tiny-ref").join(name)).unwrap();
    bytes.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect()
}

fn tokens(name: &str) -> Vec<Token> {
    let text = fs::read_to_string(models().join("tiny-ref").join(name)).unwrap();
    let token = |line: &str| {
        let fields: Vec<&str> = line.split(' ').collect();
        Token { id: fields[0].parse().unwrap(), frame: fields[1].parse().unwrap(), score: fields[2].parse().unwrap() }
    };
    text.lines().map(token).collect()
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
fn matches_the_original() {
    let file = File::parse(fs::read(models().join("tiny-ref/ko.tzf")).unwrap()).unwrap();
    let mut pool = Pool::new(4);
    let mut encoder = Encoder::load(&file, &mut pool, 0).unwrap();
    let mut decoder = Decoder::load(&file, &mut pool, encoder.width()).unwrap();
    let stop = AtomicBool::new(false);
    let mut names: Vec<String> = fs::read_dir(models().join("tiny-ref"))
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.file_name().to_str()?.strip_suffix(".pcm")?.to_owned()))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    for name in names {
        let mel = Fbank::default().compute(&floats(&format!("{name}.pcm")));
        let mel_error = error(&mel, &floats(&format!("{name}.fbank")));
        let encoded = encoder.run(&mut pool, &mel, &stop).unwrap();
        let encoder_error = error(encoded, &floats(&format!("{name}.enc")));
        println!("{name}: mel {mel_error:.1e}, encoder {encoder_error:.1e}");
        // 잰 값은 2.3e-7과 2.7e-2보다 크지 않았다. encoder의 입력을 양자화하는 방법이 원래 구현과 다르다.
        assert!(mel_error < 1e-6 && encoder_error < 0.06);
        for (kind, written) in [("greedy", decoder.greedy(encoded, &stop)), ("tokens", decoder.beam(encoded, 4, &stop))]
        {
            let (written, expected) = (written.unwrap(), tokens(&format!("{name}.{kind}")));
            let ids = |tokens: &[Token]| tokens.iter().map(|token| (token.id, token.frame)).collect::<Vec<_>>();
            assert_eq!(ids(&written), ids(&expected), "{name} {kind}");
        }
    }
}
