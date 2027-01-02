//! NPU가 모델을 올바르게 실행하는지 확인하는 기준.
//!
//! 드라이버에 따라 연산 결과가 틀리거나 실행 도중 오류가 날 수 있다. 그러면 전사 결과가 깨진 글로 나오므로,
//! 모델을 NPU로 연 직후 내용을 아는 음성을 전사해 보고 기준 글과 비교한다.

use serde::{Deserialize, Serialize};

use crate::{
    fmt,
    sample::Sample,
    say::models,
    writer::{Message, Role},
};

/// 기준 글과 이만큼 이상 같으면 통과. 모델마다 띄어쓰기와 표기가 조금씩 달라서 1로 두지 않는다.
const PASS_SIMILARITY: f32 = 0.8;

/// 내장 샘플에서 `start_ms`부터 `end_ms`까지의 음성. 내용은 `reference`다.
#[derive(Clone, Copy, Debug)]
pub struct Clip {
    pub sample: Sample,
    pub start_ms: usize,
    pub end_ms: usize,
    pub reference: &'static str,
}

/// 확인에 쓰는 음성. 내용이 다른 음성 두 개를 이어서 전사한다. 드라이버가 첫 실행의 결과를 되풀이해 내면 음성
/// 하나로는 걸러지지 않는다.
pub const CLIPS: [Clip; 2] = [
    Clip {
        sample: Sample::Ko10,
        start_ms: 2000,
        end_ms: 7400,
        reference: "에어로스미스는 투어 콘서트에 남아 있는 공연들을 취소했다",
    },
    Clip {
        sample: Sample::Ko26,
        start_ms: 16900,
        end_ms: 23300,
        reference: "안정적이지는 않지만 지표면의 깊은 구멍에 일치한다고 말했습니다",
    },
];

/// NPU용 encoder에 길이가 다른 그래프가 여러 개 있을 때 더 쓰는 음성. [`CLIPS`]가 실행하지 않는 그래프로 가는 것만 쓴다.
/// 길이는 5초, 12초, 21.5초다.
pub const LENGTH_CLIPS: [Clip; 3] = [
    Clip { end_ms: 6900, ..CLIPS[0] },
    Clip {
        sample: Sample::Ko26,
        start_ms: 11300,
        end_ms: 23300,
        reference: "이러한 열적 거동은 일정한 온도를 유지하는 지구의 큰 동굴만큼 안정적이지는 않지만 \
                    지표면의 깊은 구멍에 일치한다고 말했습니다",
    },
    BENCH_CLIPS[1],
];

/// 언어 모델을 확인할 때 시키는 일. `text`의 `old`를 `new`로 바꾸게 한다.
#[derive(Clone, Copy, Debug)]
pub struct Edit {
    pub text: &'static str,
    order: &'static str,
    old: &'static str,
    new: &'static str,
}

/// 내용이 다른 두 가지를 이어서 시킨다. 까닭은 [`CLIPS`]와 같다.
pub const EDITS: [Edit; 2] = [
    Edit {
        text: "화요일 오후에 서점 앞에서 만나자. 가방은 안 가져와도 돼.",
        order: "화요일을 수요일로 바꿔 줘",
        old: "화요일",
        new: "수요일",
    },
    Edit {
        text: "사과랑 우유는 샀고, 감자는 내일 살게.", order: "우유를 치즈로 바꿔 줘", old: "우유", new: "치즈"
    },
];

/// [`EDITS`]의 부탁 앞에 넣는 지시와 예시.
pub fn edit_opening() -> [Message; 3] {
    [
        message(Role::System, "Apply the instruction to the Korean text and output only the edited text."),
        request("비가 오면 버스를 타자.", "버스를 택시로 바꿔 줘"),
        message(Role::Assistant, "비가 오면 택시를 타자."),
    ]
}

impl Edit {
    pub fn request(&self) -> Message {
        request(self.text, self.order)
    }

    /// 시킨 대로 바꾼 글.
    pub fn right(&self) -> String {
        self.text.replace(self.old, self.new)
    }

    /// `answer`가 시킨 대로 바꾼 글이 아니면 그 이유. 표현이 조금 다른 것은 괜찮다.
    pub fn mismatch(&self, answer: &str) -> Option<String> {
        if answer.contains(self.old) || !answer.contains(self.new) {
            return Some(differs(0, answer));
        }
        mismatch(0, answer, &self.right())
    }
}

fn request(text: &str, order: &str) -> Message {
    message(Role::User, &format!("글: {text}\n지시: {order}"))
}

fn message(role: Role, text: &str) -> Message {
    Message { role, thought: "", text: text.to_owned() }
}

/// 성능 측정에서 되풀이해 전사하는 짧은 음성과 긴 음성.
pub const BENCH_CLIPS: [Clip; 2] = [
    CLIPS[0],
    Clip {
        sample: Sample::Ko26,
        start_ms: 1800,
        end_ms: 23300,
        reference: "미국 지질조사국 천문지질학팀 및 아리조나주 플래그스태프의 노던 아리조나 대학 소속인 글렌 쿠싱은 \
                    이러한 열적 거동은 일정한 온도를 유지하는 지구의 큰 동굴만큼 안정적이지는 않지만 지표면의 깊은 구멍에 일치한다고 말했습니다",
    },
];

/// NPU가 모델 하나를 올바르게 실행하는지 확인한 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCheck {
    /// 실패한 이유. 통과했으면 `None`.
    pub failure: Option<String>,
    /// 확인에 쓴 음성의 길이와 그 음성을 전사하는 데 걸린 시간(음성 여러 개의 합). 실행하지 못했으면 0.
    pub audio_ms: u64,
    pub wall_ms: u64,
}

impl DeviceCheck {
    pub fn failed(reason: impl Into<String>) -> Self {
        Self { failure: Some(reason.into()), ..Self::default() }
    }

    pub fn passed(&self) -> bool {
        self.failure.is_none()
    }

    pub fn rtfx(&self) -> f64 {
        fmt::rtfx(self.audio_ms, self.wall_ms)
    }
}

/// `index`번째 음성을 전사한 `text`가 `reference`와 다르면 실패한 이유, 같으면 `None`.
pub fn mismatch(index: usize, text: &str, reference: &str) -> Option<String> {
    if similarity(text, reference) >= PASS_SIMILARITY {
        return None;
    }
    Some(differs(index, text))
}

fn differs(index: usize, text: &str) -> String {
    let head: String = text.chars().take(40).collect();
    match index {
        0 => models::result_differs(&head),
        _ => models::later_result_differs(index + 1, &head),
    }
}

/// 글자와 숫자만 남겨 비교한 유사도. 같으면 1, 전혀 다르면 0.
pub fn similarity(a: &str, b: &str) -> f32 {
    let letters = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<Vec<_>>();
    let (a, b) = (letters(a), letters(b));
    let longest = a.len().max(b.len());
    if longest == 0 { 1.0 } else { 1.0 - edit_distance(&a, &b) as f32 / longest as f32 }
}

fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(x != y);
            current.push(substitution.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = CLIPS[0].reference;
    const SECOND: &str = CLIPS[1].reference;

    #[test]
    fn spacing_and_punctuation_do_not_count() {
        // 모델마다 띄어쓰기와 마침표가 다르다.
        assert_eq!(similarity("에어로 스미스는 투어 콘서트에 남아있는 공연들을 취소했다.", FIRST), 1.0);
    }

    #[test]
    fn only_the_asked_edit_passes() {
        for edit in EDITS {
            let right = edit.right();
            assert_eq!(edit.mismatch(&right), None);
            assert_eq!(edit.mismatch(right.trim_end_matches('.')), None);
            // 고치지 않은 글, 빈 글, 깨진 글, 되풀이한 글.
            let repeated = edit.new.repeat(30);
            for wrong in [edit.text, "", "ㅁㅁㅁㅁ", edit.new, &repeated] {
                assert!(edit.mismatch(wrong).is_some(), "{wrong}");
            }
        }
    }

    #[test]
    fn a_small_spelling_difference_still_passes() {
        let similarity = similarity("에어로스미스는 투어 콘서트에 남아 있는 공연을 취소했다", FIRST);
        assert!((PASS_SIMILARITY..1.0).contains(&similarity), "similarity={similarity}");
    }

    #[test]
    fn garbage_fails() {
        assert!(similarity("=== === === === === === === ===", FIRST) < PASS_SIMILARITY);
        assert!(similarity("", FIRST) < PASS_SIMILARITY);
    }

    #[test]
    fn a_repeated_phrase_fails() {
        assert!(similarity(&"에어로스미스는 ".repeat(12), FIRST) < PASS_SIMILARITY);
    }

    #[test]
    fn the_first_result_repeated_for_the_second_clip_fails() {
        let stale = "에어로 스미스는 투어 콘서트에 남아있는 공연들을 취소했다.";
        assert_eq!(mismatch(0, stale, FIRST), None);
        assert_eq!(mismatch(1, stale, SECOND).unwrap(), format!("예상과 다른 2번째 결과: \"{stale}\""));
    }

    #[test]
    fn the_second_clip_passes_with_one_misheard_word() {
        // Cohere Transcribe 2 Nano가 CPU에서 낸 결과
        assert_eq!(mismatch(1, "안정적이지는 않지만 깊이면의 깊은 구멍에 일치한다고 말했습니다.", SECOND), None);
    }

    #[test]
    fn the_clips_say_different_things() {
        assert!(similarity(FIRST, SECOND) < 0.3);
        assert!(CLIPS.iter().chain(&BENCH_CLIPS).all(|clip| clip.end_ms > clip.start_ms));
    }

    #[test]
    fn rtfx_is_audio_length_over_wall_time() {
        assert_eq!(DeviceCheck { failure: None, audio_ms: 5400, wall_ms: 2700 }.rtfx(), 2.0);
        assert_eq!(DeviceCheck::failed("x").rtfx(), 0.0);
        assert!(!DeviceCheck::failed("x").passed());
    }
}
