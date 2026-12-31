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
        let mut asr = Asr::open(&model, 4, Placement::Gpu(&gpu.id)).unwrap();
        assert!(asr.on_gpu() && !asr.on_npu());
        let result = check::run(&mut asr);
        assert!(result.passed(), "{result:?}");
        println!("{} ms for {} ms of audio", result.wall_ms, result.audio_ms);
        // 쉬고 나서도 GPU에서 실행한다.
        asr.trim();
        assert!(check::run(&mut asr).passed() && asr.on_gpu());
    }
    assert_eq!(gpus, gpu::list().unwrap());
    assert!(Asr::open(&model, 4, Placement::Gpu("gone")).is_err());
}
