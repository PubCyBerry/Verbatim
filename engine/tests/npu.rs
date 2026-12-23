//! encoder를 NPU에서 실행한 전사 결과를 CPU에서 실행한 결과와 비교한다.
//!
//! QAIRT SDK의 HTP 시뮬레이터로 실행하므로 x86_64 Linux에서만 된다. 시뮬레이터는 실제 NPU보다 매우 느려서 전사 한 번에
//! 몇 분이 걸린다. 실행 방법은 tools/npu/README.md에 있다.

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::path::Path;

use verbatim_core::{catalog::Model, check::CLIPS};
use verbatim_engine::{
    asr::{Asr, AsrOptions, Placement, Transcript},
    npu, runtime, samples,
};

/// 저장소의 `models`에 있는 모델과 `models/npu`에 있는 NPU용 encoder로 시험한다.
fn compare(id: &str) {
    let model = Model::by_id(id).unwrap();
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models");
    let path = models.join(model.file_name);
    let encoder = models.join("npu").join(model.npu.unwrap().dir_name);
    runtime::init().unwrap();
    println!("{}", npu::init(Path::new(".")).unwrap());

    let pcm = samples::clip(&CLIPS[0]);
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, words: true, ..AsrOptions::default() };
    let transcribe = |placement| {
        let mut asr = Asr::open(&path, 4, placement).unwrap();
        assert_eq!(asr.on_npu(), matches!(placement, Placement::Npu(_)));
        let transcript = asr.transcribe(&pcm, &options);
        println!("{placement:?}: {} ms, encoder {:.0} ms", transcript.wall_ms, transcript.encode_ms);
        println!("{}\n{:?}", transcript.text, transcript.words);
        assert!(transcript.usable(), "{}", transcript.status_text());
        transcript
    };
    let (cpu, npu): (Transcript, Transcript) = (transcribe(Placement::Cpu), transcribe(Placement::Npu(&encoder)));
    assert_eq!(npu.text, cpu.text);
    assert_eq!(npu.words.len(), cpu.words.len());
    for (npu, cpu) in npu.words.iter().zip(&cpu.words) {
        assert!((npu.start_ms - cpu.start_ms).abs() <= 80, "{npu:?} {cpu:?}");
    }
}

#[test]
#[ignore = "needs the QAIRT SDK and model files"]
fn cohere_transcribe_2() {
    compare("nano-q8_0");
}

#[test]
#[ignore = "needs the QAIRT SDK and model files"]
fn qwen3_asr() {
    compare("qwen3-asr-0.6b-q8_0");
}

#[test]
#[ignore = "needs the QAIRT SDK and model files"]
fn whisper() {
    compare("whisper-large-v3-turbo-q8_0");
}
