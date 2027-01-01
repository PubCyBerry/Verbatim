//! GPU에서 모델을 실행하는 시험. GPU와 `models/`의 모델 파일이 있어야 한다.
//!
//! ```text
//! cargo test --release -p verbatim-engine --test gpu -- --ignored --nocapture
//! ```

#![cfg(windows)]

use std::path::Path;

use verbatim_engine::{
    asr::{Asr, Placement},
    check, gpu,
    writer::{Keep, Writer},
};

#[test]
#[ignore = "needs a GPU and model files"]
fn every_gpu_passes_the_check() {
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/cohere-transcribe-2.0-nano-Q8_0.gguf");
    let gpus = gpu::list().unwrap();
    assert!(!gpus.is_empty(), "no GPU");
    for gpu in &gpus {
        println!("{gpu:?}");
        assert!(!gpu.driver.is_empty());
        let started = std::time::Instant::now();
        let before = gpu::room(&gpu.id).unwrap();
        println!("{} MiB left of {}, read in {:?}", before >> 20, gpu.memory >> 20, started.elapsed());
        assert!(before > 0 && before < gpu.memory);
        for _ in 0..3 {
            let started = std::time::Instant::now();
            gpu::room(&gpu.id).unwrap();
            println!("read again in {:?}", started.elapsed());
        }
        let store = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gpu-{}", std::process::id()));
        let mut asr = Asr::open_stored(&model, 4, Placement::Gpu(&gpu.id), Some(&store)).unwrap();
        // CPU용 가중치를 만들지 않았으므로 저장할 것이 없다.
        assert!(asr.unsaved().is_none());
        let left = gpu::room(&gpu.id).unwrap();
        println!("{} MiB left with the model", left >> 20);
        assert!(asr.on_gpu() && !asr.on_npu());
        let result = check::run(&mut asr);
        assert!(result.passed(), "{result:?}");
        println!("unsaved after transcribing: {:?}", asr.unsaved().map(|unsaved| unsaved.bytes()));
        println!("{} ms for {} ms of audio", result.wall_ms, result.audio_ms);
        // 쉬고 나서도 GPU에서 실행한다.
        asr.trim();
        assert!(check::run(&mut asr).passed() && asr.on_gpu());
    }
    assert_eq!(gpus, gpu::list().unwrap());
    assert!(Asr::open(&model, 4, Placement::Gpu("gone")).is_err());
    assert!(gpu::room("gone").is_err());
}

/// 음성 모델을 올린 뒤에 언어 모델도 올려 확인한다. CPU로 열어도 같은 확인을 통과한다.
#[test]
#[ignore = "needs a GPU and model files"]
fn the_writer_passes_the_check_next_to_the_speech_model() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models");
    let gemma = models.join("gemma-4-E2B-gguf/gemma-4-E2B_q4_0-it.gguf");
    let gpu = &gpu::list().unwrap()[0];
    let speech = models.join("cohere-transcribe-2.0-nano-Q8_0.gguf");
    let mut asr = Asr::open(&speech, 4, Placement::Gpu(&gpu.id)).unwrap();
    let before = gpu::room(&gpu.id).unwrap();
    assert!(gpu::fits_writer(Some(before)));
    let mut writer = Writer::open_on_gpu(&gemma, 4, &gpu.id).unwrap();
    let used = before.saturating_sub(gpu::room(&gpu.id).unwrap());
    println!("the writer uses {} MiB", used >> 20);
    for _ in 0..2 {
        let result = check::writer(&mut writer);
        println!("{result:?}");
        assert!(result.passed() && writer.on_gpu());
        assert!(check::run(&mut asr).passed() && asr.on_gpu());
        writer.trim();
    }
    drop(writer);
    let mut writer = Writer::open(&gemma, 4, &Keep::default()).unwrap();
    assert!(check::writer(&mut writer).passed() && !writer.on_gpu());
}
