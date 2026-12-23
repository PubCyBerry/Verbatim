//! NPU가 모델을 올바르게 실행하는지 확인하는 전사.

use verbatim_core::check::{CLIPS, DeviceCheck, mismatch};

use crate::{
    asr::{Asr, AsrOptions},
    samples,
};

/// 내용을 아는 음성을 차례로 전사해 기준 글과 비교한다. 하나라도 다르면 거기서 멈춘다.
pub fn run(asr: &mut Asr) -> DeviceCheck {
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, ..AsrOptions::default() };
    let mut check = DeviceCheck::default();
    for (index, clip) in CLIPS.iter().enumerate() {
        let result = asr.transcribe(&samples::clip(clip), &options);
        check.audio_ms += result.audio_ms;
        check.wall_ms += result.wall_ms;
        check.failure = if result.usable() {
            mismatch(index, &result.text, clip.reference)
        } else {
            Some(format!("실행 오류 ({})", result.status_text()))
        };
        if check.failure.is_some() {
            break;
        }
    }
    check
}
