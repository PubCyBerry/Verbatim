//! adb로 넘긴 intent extra로 실행하는 자동 시험과 성능 측정.
//!
//! ```text
//! adb shell am start -n dev.verbatim.demo/.MainActivity --es autotest ko-26s \
//!     [--es model 2b-q8_0] [--es language ko|auto] [--ei threads 6] \
//!     [--ez clean true] [--ez partials true] [--ez realtime true] \
//!     [--ef gainDb -30] [--ef noiseDb -75] [--ez autoGain true] [--ef vadThreshold 0.4] \
//!     [--ei stereoDelay 5] [--es device cpu|vulkan|opencl|npu] [--ez words true] [--ez keep true] \
//!     [--ez diarize true] [--ez partialBudget true] [--ez recheck true]
//! adb shell am start -n dev.verbatim.demo/.MainActivity --ei bench 60 [--ei benchIdle 15] \
//!     [--es model ...] [--es device ...] [--ei threads 6] [--es language ...] [--ez clean ...] [--ez recheck true]
//! ```

use std::collections::HashMap;

use crate::{catalog::Model, settings::Change};

/// intent extra의 값 하나. `am start`의 `--es`, `--ei`, `--ez`, `--ef`에 해당한다.
#[derive(Clone, Debug, PartialEq)]
pub enum Extra {
    Text(String),
    Int(i32),
    Bool(bool),
    Float(f32),
}

pub type Extras = HashMap<String, Extra>;

/// 자동 시험이나 성능 측정 한 번.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub run: Run,
    /// 실행 장치. "cpu", 장치의 id, 또는 백엔드 이름("vulkan", "opencl", "npu"). `None`이면 설정을 그대로 쓴다.
    pub device: Option<String>,
    /// 이 모델과 실행 장치에 저장해 둔 확인 결과를 지우고 다시 확인한다.
    pub recheck: bool,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Dictation(Dictation),
    Bench(Bench),
}

/// 음성 파일을 받아쓰기에 넣고 결과를 logcat에 남긴다.
#[derive(Clone, Debug, PartialEq)]
pub struct Dictation {
    /// 내장 샘플의 이름. `file:<이름>`이면 앱 전용 외부 저장소의 `autotest` 폴더에 넣어 둔 WAV 파일을 읽는다.
    pub sample: String,
    pub replay: Replay,
    /// 화면에 있던 메시지를 지우지 않고 그 뒤에 이어 붙인다. 결과 줄에는 앞선 메시지도 함께 집계된다.
    pub keep: bool,
    /// false면 느린 중간 결과를 건너뛰는 규칙([`partial::fits`](crate::partial::fits))을 끈다.
    pub partial_budget: bool,
}

/// 음성 파일을 마이크처럼 흘려보내는 방법.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Replay {
    /// 실제 시간에 맞춰 내보내 마이크 입력과 같은 조건으로 만든다.
    pub realtime: bool,
    /// 음성의 크기를 바꾸는 값(dB). 작게 말한 상황을 시험할 때 음수를 준다.
    pub gain_db: f32,
    /// 더할 백색 잡음의 크기(RMS, dBFS). `None`이면 더하지 않는다.
    pub noise_db: Option<f32>,
    /// 한 채널이 이 샘플 수만큼 늦은 스테레오 입력을 흉내 낸다. 양수면 오른쪽 채널, 음수면 왼쪽 채널이 늦다.
    pub stereo_delay: Option<i32>,
}

/// 내장 샘플에서 잘라 낸 짧은 음성과 긴 음성을 번갈아 전사하면서 걸린 시간과 배터리 전력을 잰다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bench {
    /// 전사를 되풀이하는 최소 시간. 이 시간이 지난 뒤 음성 묶음을 끝까지 전사하면 멈춘다.
    pub min_sec: u64,
    /// 전사를 시작하기 전에 아무것도 하지 않으면서 전력을 재는 시간.
    pub idle_sec: u64,
}

/// 자동 시험이나 성능 측정을 요청하는 extra가 없으면 `None`.
pub fn parse(extras: &Extras) -> Option<Request> {
    let text = |key: &str| match extras.get(key) {
        Some(Extra::Text(v)) => Some(v.as_str()),
        _ => None,
    };
    let int = |key: &str| match extras.get(key) {
        Some(Extra::Int(v)) => Some(*v),
        _ => None,
    };
    let flag = |key: &str| match extras.get(key) {
        Some(Extra::Bool(v)) => Some(*v),
        _ => None,
    };
    let float = |key: &str| match extras.get(key) {
        Some(Extra::Float(v)) => Some(*v),
        _ => None,
    };

    let run = if let Some(sample) = text("autotest") {
        Run::Dictation(Dictation {
            sample: sample.to_owned(),
            replay: Replay {
                realtime: flag("realtime").unwrap_or(true),
                gain_db: float("gainDb").unwrap_or(0.0),
                noise_db: float("noiseDb"),
                stereo_delay: int("stereoDelay"),
            },
            keep: flag("keep").unwrap_or(false),
            partial_budget: flag("partialBudget").unwrap_or(true),
        })
    } else {
        let min_sec = int("bench").and_then(|v| u64::try_from(v).ok()).filter(|&v| v > 0)?;
        let idle_sec = int("benchIdle").map_or(15, |v| u64::try_from(v).unwrap_or(0));
        Run::Bench(Bench { min_sec, idle_sec })
    };

    let language = text("language").map(|code| (code != "auto").then(|| code.to_owned()));
    let changes = [
        text("model").and_then(Model::by_id).map(Change::Model),
        language.map(Change::Language),
        int("threads").and_then(|v| usize::try_from(v).ok()).filter(|&v| v > 0).map(Change::Threads),
        flag("clean").map(Change::Clean),
        flag("partials").map(Change::Partials),
        flag("autoGain").map(Change::AutoGain),
        flag("words").map(Change::WordTimestamps),
        flag("diarize").map(Change::Diarize),
        float("vadThreshold").map(|v| Change::VadThreshold(v.clamp(0.05, 0.95))),
    ];
    Some(Request {
        run,
        device: text("device").map(str::to_owned),
        recheck: flag("recheck").unwrap_or(false),
        changes: changes.into_iter().flatten().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    fn extras(pairs: &[(&str, Extra)]) -> Extras {
        pairs.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
    }

    fn text(value: &str) -> Extra {
        Extra::Text(value.to_owned())
    }

    #[test]
    fn a_plain_launch_requests_nothing() {
        assert_eq!(parse(&Extras::new()), None);
        assert_eq!(parse(&extras(&[("bench", Extra::Int(0)), ("model", text("nano-q8_0"))])), None);
    }

    #[test]
    fn a_dictation_test_keeps_the_settings_it_does_not_name() {
        let request = parse(&extras(&[("autotest", text("ko-26s"))])).unwrap();
        let replay = Replay { realtime: true, gain_db: 0.0, noise_db: None, stereo_delay: None };
        assert_eq!(
            request,
            Request {
                run: Run::Dictation(Dictation {
                    sample: "ko-26s".to_owned(),
                    replay,
                    keep: false,
                    partial_budget: true
                }),
                device: None,
                recheck: false,
                changes: Vec::new(),
            },
        );
    }

    #[test]
    fn extras_become_changes_to_the_settings() {
        let request = parse(&extras(&[
            ("autotest", text("file:two.wav")),
            ("model", text("nano-q8_0")),
            ("language", text("auto")),
            ("threads", Extra::Int(6)),
            ("clean", Extra::Bool(false)),
            ("vadThreshold", Extra::Float(2.0)),
            ("gainDb", Extra::Float(-30.0)),
            ("stereoDelay", Extra::Int(-3)),
            ("device", text("npu")),
        ]))
        .unwrap();
        assert_eq!(
            request.changes,
            [
                Change::Model(catalog::ALIGNER),
                Change::Language(None),
                Change::Threads(6),
                Change::Clean(false),
                Change::VadThreshold(0.95),
            ],
        );
        assert_eq!(request.device.as_deref(), Some("npu"));
        let Run::Dictation(run) = request.run else { panic!("not a dictation test") };
        assert_eq!((run.replay.gain_db, run.replay.stereo_delay), (-30.0, Some(-3)));
    }

    #[test]
    fn an_unknown_model_is_ignored() {
        let request = parse(&extras(&[("autotest", text("ko-10s")), ("model", text("nope"))])).unwrap();
        assert!(request.changes.is_empty());
    }

    #[test]
    fn a_benchmark_has_an_idle_period_by_default() {
        let bench = |pairs: &[(&str, Extra)]| parse(&extras(pairs)).unwrap().run;
        assert_eq!(bench(&[("bench", Extra::Int(60))]), Run::Bench(Bench { min_sec: 60, idle_sec: 15 }));
        let custom = [("bench", Extra::Int(5)), ("benchIdle", Extra::Int(-1))];
        assert_eq!(bench(&custom), Run::Bench(Bench { min_sec: 5, idle_sec: 0 }));
    }
}
