//! NPU나 GPU가 모델을 올바르게 실행하는지 확인하는 전사.

use std::time::Instant;

use verbatim_core::{
    audio::SAMPLE_RATE,
    check::{CLIPS, Clip, DeviceCheck, EDITS, LENGTH_CLIPS, edit_opening, mismatch},
    say,
    speaker::Word,
};

use crate::{
    asr::{Asr, AsrOptions, Transcript},
    error,
    npu::length::Lengths,
    samples,
    writer::{Allows, Writer},
};

/// 내용을 아는 음성을 차례로 전사해 기준 글과 비교한다. 하나라도 다르면 거기서 멈춘다.
///
/// 길이가 다른 그래프가 여러 개면 저마다 한 번은 실행한다. 한 그래프가 맞는 값을 내도 다른 그래프는 틀릴 수 있다.
/// 단어 경계 head도 따로 된 그래프이므로 단어까지 구한다.
pub fn run(asr: &mut Asr) -> DeviceCheck {
    let options = AsrOptions { language: Some("ko".to_owned()), clean: true, words: true, ..AsrOptions::default() };
    let on = |asr: &Asr| (asr.on_npu(), asr.on_gpu());
    let first = on(asr);
    let error = if asr.on_gpu() { say::app::gpu_error() } else { say::app::npu_error() };
    let clips = clips(asr.lengths());
    check(&clips, error, |pcm| {
        let result = asr.transcribe(pcm, &options);
        (result, on(asr) == first)
    })
}

/// [`EDITS`]의 맞는 답에는 말한 글에 없는 낱말이 있다. 받아쓴 글을 다듬을 때처럼 제한하면 맞는 GPU도 늘 틀린다.
const ALLOWS: Allows = Allows::Anything;

/// 언어 모델이 답을 아는 두 가지 부탁을 제대로 하는지 본다. 드라이버가 오류 없이 틀린 값을 내는 GPU를 가린다.
///
/// 읽어 둔 앞부분이 사라지므로 그 뒤에 [`Writer::prepare`]를 부른다. 통과하지 못했는데 [`Writer::on_gpu`]가 false이면 답이 틀린 것이
/// 아니라 도중에 GPU가 실패한 것이다.
pub fn writer(writer: &mut Writer) -> DeviceCheck {
    let first = writer.on_gpu();
    let started = Instant::now();
    let opening = edit_opening();
    let mut check = DeviceCheck::default();
    for edit in &EDITS {
        let answer = writer.ask(&opening, &edit.request(), edit.text, ALLOWS, &|| false);
        check.failure = match answer {
            _ if writer.on_gpu() != first => Some(say::app::gpu_error().to_owned()),
            Err(e) => Some(format!("{e:?}")),
            Ok(None) => Some("no answer".to_owned()),
            Ok(Some(answer)) => edit.mismatch(&answer.text),
        };
        if check.failure.is_some() {
            break;
        }
    }
    check.wall_ms = started.elapsed().as_millis() as u64;
    check
}

/// 확인에 쓸 음성. 배포하는 파일의 그래프에는 저마다 그 그래프로 가는 음성이 하나는 있다.
fn clips(lengths: &Lengths) -> Vec<Clip> {
    let graph = |clip: &Clip| lengths.of((clip.end_ms - clip.start_ms) * SAMPLE_RATE / 1000);
    let mut clips = CLIPS.to_vec();
    for clip in LENGTH_CLIPS {
        if graph(&clip).is_some() && clips.iter().all(|other| graph(other) != graph(&clip)) {
            clips.push(clip);
        }
    }
    // 직접 변환한 파일에는 맞는 음성이 없는 길이가 있을 수 있다.
    for at in (0..lengths.count()).filter(|at| clips.iter().all(|clip| graph(clip) != Some(*at))) {
        error!("verbatim-npu", "no clip checks the encoder graph {at}");
    }
    clips
}

/// 단어가 음성 안에서 차례로 이어지는지 여부.
fn in_order(words: &[Word], audio_ms: u64) -> bool {
    let end = words
        .iter()
        .try_fold(0, |last, word| (last <= word.start_ms && word.start_ms < word.end_ms).then_some(word.end_ms));
    // 마지막 단어는 음성의 끝을 한 프레임 넘을 수 있다.
    !words.is_empty() && end.is_some_and(|end| end <= audio_ms as i64 + 10)
}

/// `transcribe`는 전사한 결과와, 처음에 정한 장치에서 끝까지 실행했는지를 돌려준다. 그러지 못했으면 `error`가 까닭이다. 단어의 시각도 본다.
fn check(clips: &[Clip], error: &str, mut transcribe: impl FnMut(&[f32]) -> (Transcript, bool)) -> DeviceCheck {
    let mut check = DeviceCheck::default();
    for (index, clip) in clips.iter().enumerate() {
        let (result, stayed) = transcribe(&samples::clip(clip));
        check.audio_ms += result.audio_ms;
        check.wall_ms += result.wall_ms;
        check.failure = if let Some(failure) = result.failure() {
            Some(failure.to_owned())
        } else if !stayed {
            // 장치가 실패해 CPU가 대신 낸 글은 맞더라도 그 장치의 결과가 아니다.
            Some(error.to_owned())
        } else {
            let wrong = || say::app::wrong_times().to_owned();
            let words = || (!in_order(&result.words, result.audio_ms)).then(wrong);
            mismatch(index, &result.text, clip.reference).or_else(words)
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
    fn the_writer_can_give_the_right_answers() {
        for edit in EDITS {
            assert!(ALLOWS.writes(edit.text, &edit.right()), "{}", edit.text);
            assert!(!Allows::Copied.writes(edit.text, &edit.right()), "{}", edit.text);
        }
    }

    #[test]
    fn every_graph_is_checked_once() {
        let count = |frames: &[usize]| {
            let lengths = Lengths::new(frames.to_vec());
            let clips = clips(&lengths);
            let graph = |clip: &Clip| lengths.of(samples::clip(clip).len());
            assert!((0..frames.len()).all(|at| clips.iter().any(|clip| graph(clip) == Some(at))), "{frames:?}");
            clips.len()
        };
        // 배포하는 파일: 5초, 10초, 20초, 30초.
        assert_eq!(count(&[501, 1001, 2001, 3001]), CLIPS.len() + 3);
        assert_eq!(count(&[3001]), CLIPS.len());
        assert_eq!(count(&[usize::MAX]), CLIPS.len());
    }

    #[test]
    fn words_must_follow_one_another_within_the_audio() {
        let words = |times: &[(i64, i64)]| -> Vec<Word> {
            times.iter().map(|&(start_ms, end_ms)| Word { text: "말".to_owned(), start_ms, end_ms }).collect()
        };
        assert!(in_order(&words(&[(0, 300), (300, 500), (700, 1010)]), 1000));
        for wrong in [&[][..], &[(300, 300)], &[(300, 500), (400, 600)], &[(0, 1200)]] {
            assert!(!in_order(&words(wrong), 1000), "{wrong:?}");
        }
        let without = check(&CLIPS, "error", |_| (Transcript::fake(CLIPS[0].reference, 1000, 10, false), true));
        assert!(!without.passed());
    }

    #[test]
    fn a_right_text_from_the_cpu_does_not_pass_for_the_npu() {
        let mut clips = CLIPS.iter();
        let mut right = |stayed| {
            let mut said = Transcript::fake(clips.next().unwrap().reference, 1000, 10, false);
            said.words = vec![Word { text: "말".to_owned(), start_ms: 0, end_ms: 1000 }];
            (said, stayed)
        };
        assert!(check(&CLIPS, "error", |_| right(true)).passed());

        let mut runs = 0;
        let failed = check(&CLIPS, "error", |_| {
            runs += 1;
            (Transcript::fake(CLIPS[0].reference, 1000, 10, false), false)
        });
        assert_eq!(failed.failure.as_deref(), Some("error"));
        assert!(!failed.passed());
        assert_eq!(runs, 1);
    }
}
