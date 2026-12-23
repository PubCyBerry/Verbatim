//! 앱에 넣은 VAD 모델과 음성으로 확인한다.

use std::path::Path;

use verbatim_nn::{audio::Vad, gguf::Gguf};

/// transcribe.cpp가 같은 음성에 낸 확률. 네 번째 프레임부터 열두 프레임마다 하나씩이다.
#[rustfmt::skip]
const EXPECTED: [f32; 26] = [
    0.0138197, 0.0062327, 0.0039246, 0.0028617, 0.0025883, 0.002519, 0.0029269, 0.7035313, 0.9996724,
    0.999846, 0.9998841, 0.9994704, 0.9999615, 0.9999323, 0.9991315, 0.9986749, 0.9999881, 0.9940348,
    0.0493556, 0.0134883, 0.0094022, 0.0046844, 0.0026107, 0.0016082, 0.001061, 0.0009031,
];

fn vad() -> Vad {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/assets/silero-vad-v6.2-F32.gguf");
    Vad::new(&Gguf::open(Path::new(path)).unwrap()).unwrap()
}

fn voice() -> Vec<f32> {
    let wav = include_bytes!("../../engine/assets/samples/ko_10s.wav");
    wav[44..].as_chunks::<2>().0.iter().map(|&b| f32::from(i16::from_le_bytes(b)) / 32768.0).collect()
}

/// 음성을 `size`개씩 넣어 얻은 확률.
fn feed(vad: &mut Vad, pcm: &[f32], size: usize) -> Vec<f32> {
    let mut probs = Vec::new();
    pcm.chunks(size).for_each(|chunk| vad.feed(chunk, |p| probs.push(p)).unwrap());
    probs
}

#[test]
fn vad_matches_the_original() {
    let probs = feed(&mut vad(), &voice(), 512);
    assert_eq!(probs.len(), 313);
    for (p, expected) in probs.iter().skip(4).step_by(12).zip(EXPECTED) {
        assert!((p - expected).abs() < 5e-5, "{p} {expected}");
    }
}

#[test]
fn vad_does_not_depend_on_the_size_of_the_input() {
    let (mut vad, pcm) = (vad(), voice());
    let pcm = &pcm[..16_000];
    let expected = feed(&mut vad, pcm, 512);
    for size in [1, 160, 700, 5000] {
        vad.reset();
        assert_eq!(feed(&mut vad, pcm, size), expected);
    }
}

#[test]
fn vad_refuses_values_that_are_not_finite() {
    let mut vad = vad();
    assert!(vad.feed(&[f32::NAN; 512], |_| {}).is_err());
    assert_eq!(feed(&mut vad, &[0.0; 512], 512).len(), 1);
}
