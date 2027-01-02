//! 목소리의 벡터를 원래 구현(3D-Speaker의 PyTorch 모델)의 결과와 비교하는 시험.
//!
//! 소리는 여기에서 지어낸다. `voice/vector.txt`는 같은 소리로 원래 구현이 낸 값 192개이고, 길이를 1로 맞춰 두었다.

use std::f64::consts::TAU;

use verbatim_nn::{
    gguf::Gguf,
    kernels::Pool,
    voice::{Voice, WEIGHTS},
};

/// 높이가 흔들리는 목소리를 흉내 낸 배음과 잡음 3초.
fn sound() -> Vec<f32> {
    let mut noise = 1u64;
    let sample = |i: u32| {
        let t = f64::from(i) / 16_000.0;
        noise = (noise * 1_103_515_245 + 12_345) % (1 << 31);
        let phase = TAU * (120.0 + 30.0 * (TAU * 3.0 * t).sin()) * t;
        let tone: f64 = (1..=20).map(f64::from).map(|k| (phase * k).sin() / k).sum();
        let loudness = 0.05 * (0.6 + 0.4 * (TAU * 4.0 * t).sin());
        (tone * loudness + (noise as f64 / f64::from(1u32 << 31) - 0.5) * 0.01) as f32
    };
    (0..48_000).map(sample).collect()
}

#[test]
fn a_vector_matches_the_original() {
    let expected: Vec<f32> = include_str!("voice/vector.txt").lines().map(|x| x.parse().unwrap()).collect();
    let (mut pool, sound) = (Pool::new(4), sound());
    let mut voice = Voice::load(&Gguf::from_bytes(WEIGHTS).unwrap(), &mut pool).unwrap();
    let vector = voice.of(&mut pool, &sound).unwrap();
    assert_eq!(vector.len(), expected.len());
    let alike: f32 = vector.iter().zip(&expected).map(|(a, b)| a * b).sum();
    assert!(alike > 0.9999, "{alike}");
    // 스레드의 수와 앞에서 계산한 소리는 결과를 바꾸지 않는다.
    assert_eq!(voice.of(&mut Pool::new(1), &sound).unwrap(), vector);
    assert!(voice.of(&mut pool, &[0.0; 600]).is_none());
}
