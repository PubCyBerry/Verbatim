//! NPU가 모델을 올바르게 실행하는지 확인하는 전사.

use verbatim_core::check::{CLIPS, DeviceCheck, mismatch};

use crate::{
    asr::{Asr, AsrOptions, Transcript},
    samples,
};

/// 내용을 아는 음성을 차례로 전사해 기준 글과 비교한다. 하나라도 다르면 거기서 멈춘다.
pub fn run(asr: &mut Asr) -> DeviceCheck {
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, ..AsrOptions::default() };
    let on_npu = asr.on_npu();
    check(|pcm| {
        let result = asr.transcribe(pcm, &options);
        (result, asr.on_npu() == on_npu)
    })
}

/// `transcribe`는 전사한 결과와, 처음에 정한 장치에서 끝까지 실행했는지를 돌려준다.
fn check(mut transcribe: impl FnMut(&[f32]) -> (Transcript, bool)) -> DeviceCheck {
    let mut check = DeviceCheck::default();
    for (index, clip) in CLIPS.iter().enumerate() {
        let (result, stayed) = transcribe(&samples::clip(clip));
        check.audio_ms += result.audio_ms;
        check.wall_ms += result.wall_ms;
        check.failure = if !result.usable() {
            Some(format!("실행 오류 ({})", result.status_text()))
        } else if !stayed {
            // NPU가 실패해 CPU가 대신 낸 글은 맞더라도 NPU의 결과가 아니다.
            Some("실행 오류 (NPU)".to_owned())
        } else {
            mismatch(index, &result.text, clip.reference)
        };
        if check.failure.is_some() {
            break;
        }
    }
    check
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_text_from_the_cpu_does_not_pass_for_the_npu() {
        let mut clips = CLIPS.iter();
        let mut right = |stayed| (Transcript::fake(clips.next().unwrap().reference, 1000, 10, false), stayed);
        assert!(check(|_| right(true)).passed());

        let mut runs = 0;
        let failed = check(|_| {
            runs += 1;
            (Transcript::fake(CLIPS[0].reference, 1000, 10, false), false)
        });
        assert!(!failed.passed());
        assert_eq!(runs, 1);
    }
}
