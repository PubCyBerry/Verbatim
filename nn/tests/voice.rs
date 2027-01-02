//! 목소리의 벡터를 원래 구현(PyTorch)의 결과와 비교하는 시험. 모델과 기준값이 저장소 밖에 있어서 따로 실행한다.
//!
//! ```text
//! cargo test --release -p verbatim-nn --test voice -- --ignored --nocapture
//! ```
//!
//! 기준값은 `models/nn-ref/voice/<이름>.pcm.f32`와 `<이름>.vector.f32`다.

use std::{fs, path::Path};

use verbatim_nn::{gguf::Gguf, kernels::Pool, voice::Voice};

fn floats(path: &Path) -> Vec<f32> {
    fs::read(path).unwrap().as_chunks().0.iter().map(|x| f32::from_le_bytes(*x)).collect()
}

#[test]
#[ignore = "needs the model and the reference values"]
fn vectors_match_the_reference() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models");
    let mut pool = Pool::new(4);
    let mut voice = Voice::load(&Gguf::open(&models.join("campplus-F16.gguf")).unwrap(), &mut pool).unwrap();
    let mut compared = 0;
    for entry in fs::read_dir(models.join("nn-ref/voice")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        let Some(name) = name.strip_suffix(".pcm.f32") else { continue };
        let pcm = floats(&path);
        let expected = floats(&path.with_file_name(format!("{name}.vector.f32")));
        let vector = voice.of(&mut pool, &pcm).unwrap();
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let alike = dot(&vector, &expected) / dot(&expected, &expected).sqrt();
        println!("{name}: {alike:.6}");
        assert!(alike > 0.9999, "{name}: {alike}");
        // 스레드의 수와 앞에서 계산한 음성은 결과를 바꾸지 않는다.
        assert_eq!(voice.of(&mut Pool::new(1), &pcm).unwrap(), vector);
        compared += 1;
    }
    assert!(compared > 0, "no reference values in models/nn-ref/voice");
    assert!(voice.of(&mut pool, &[0.0; 600]).is_none());
}
