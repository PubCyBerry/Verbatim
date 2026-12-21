//! 말하는 도중에 보여 주는 중간 결과의 규칙.

/// 중간 결과를 다시 뽑는 최소 간격.
pub const INTERVAL_MS: u32 = 600;

/// 구간이 이만큼 쌓인 뒤부터 중간 결과를 뽑는다.
pub const MIN_AUDIO_MS: u32 = 800;

/// 중간 결과 하나에 쓸 수 있는 처리 시간. [`fits`] 참고.
pub const BUDGET_MS: u64 = 1500;

/// 끝까지 실행한 전사 한 번의 음성 길이와 처리 시간.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measured {
    pub audio_ms: u64,
    pub wall_ms: u64,
}

/// 길이가 `audio_ms`인 중간 결과가 제때 끝날 것으로 보이는지 여부.
///
/// 중간 결과의 encoder 실행은 도중에 멈출 수 없어서, 그동안 구간이 닫히면 최종 결과가 그 뒤에서 기다린다.
/// 마지막 전사의 처리 시간으로 다음 중간 결과의 처리 시간을 예측해, [`BUDGET_MS`]와 음성 길이의 절반을
/// 모두 넘으면 건너뛴다. 음성 길이와 무관하게 같은 시간을 쓰는 모델(`fixed_cost`)은 한 번 재기 전에는
/// 예측할 수 없으므로 건너뛴다.
pub fn fits(fixed_cost: bool, last: Option<Measured>, audio_ms: u64) -> bool {
    let Some(last) = last.filter(|last| last.audio_ms > 0) else {
        return !fixed_cost;
    };
    let predicted = if fixed_cost { last.wall_ms } else { last.wall_ms * audio_ms / last.audio_ms };
    predicted <= BUDGET_MS.max(audio_ms / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(audio_ms: u64, wall_ms: u64) -> Option<Measured> {
        Some(Measured { audio_ms, wall_ms })
    }

    #[test]
    fn before_any_measurement_only_a_model_whose_cost_follows_the_audio_length_runs() {
        assert!(fits(false, None, 1000));
        assert!(!fits(true, None, 1000));
    }

    #[test]
    fn a_fast_model_keeps_its_partial_results_at_any_length() {
        // Galaxy S25, Cohere Transcribe 2 Q8_0, CPU 8스레드: RTF 약 0.15
        for audio_ms in [800, 3000, 10_000, 28_000] {
            assert!(fits(false, measured(5000, 750), audio_ms), "audio={audio_ms}");
        }
    }

    #[test]
    fn a_slow_model_skips_them() {
        // RTF 2.2: 깨진 GPU 결과가 나오던 상태
        assert!(!fits(false, measured(3300, 7300), 2000));
    }

    #[test]
    fn a_fixed_cost_model_skips_short_audio_and_keeps_long_audio() {
        // Whisper large-v3-turbo, CPU: 음성 길이와 무관하게 약 6초
        assert!(!fits(true, measured(2400, 6000), 3000));
        assert!(fits(true, measured(2400, 6000), 12_000));
        // 같은 모델이 0.5초에 끝나는 장치에서는 짧은 음성에도 중간 결과를 낸다.
        assert!(fits(true, measured(2400, 500), 1000));
    }

    #[test]
    fn a_fixed_cost_model_seeded_with_the_gpu_check_time_runs_from_the_first_segment() {
        // GPU 결과 검증: 음성 5.4초를 0.5초에 전사
        assert!(fits(true, measured(5400, 500), 800));
        // 검증이 3초 걸린 장치에서는 음성이 6초를 넘은 뒤부터 낸다.
        assert!(!fits(true, measured(5400, 3000), 4000));
        assert!(fits(true, measured(5400, 3000), 6000));
    }
}
