//! adb로 넘긴 intent extra로 실행하는 자동 시험과 성능 측정.
//!
//! ```text
//! adb shell am start -n dev.verbatim.demo/.Autotest --es autotest ko-26s \
//!     [--es model 2b-q8_0] [--es language ko|auto] [--ei threads 6] \
//!     [--ez clean true] [--ez partials true] [--ez realtime true] \
//!     [--ef vadThreshold 0.4] [--es device cpu|npu] [--ez words true] [--ez keep true] [--ez save true] \
//!     [--ez diarize true] [--ez partialBudget true] [--ez rarePartials true] [--ez writeEarly true] [--ez recheck true] [--ez keyboard true] [--ez compare true] \
//!     [--ez import true] [--ez pack false] [--es fix <지시>] [--es answer <글>] \
//!     [--es tidy <찾을 글=>바꿀 글> [--ei tidyMs 500]]
//! adb shell am start -n dev.verbatim.demo/.Autotest --ei bench 60 [--ei benchIdle 15] \
//!     [--es model ...] [--es device ...] [--ei threads 6] [--es language ...] [--ez clean ...] [--ez recheck true]
//! adb shell am start -n dev.verbatim.demo/.Autotest --es rewrite <지시> --es text <글> \
//!     [--es writer lfm3-1.7b-q4_0] [--ez think true] [--ez prepare true] [--ei stopAfter 5]
//! adb shell am start -n dev.verbatim.demo/.Autotest --ez stop true [다음에 실행할 시험의 값]
//! ```

use std::{collections::HashMap, time::Duration};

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
    /// 실행 장치의 이름([`Device::key`](crate::device::Device::key)). `None`이면 NPU를 우선으로 쓴다.
    pub device: Option<String>,
    /// NPU가 이 모델을 올바르게 실행하는지 저장해 둔 확인 결과를 지우고 다시 확인한다.
    pub recheck: bool,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Dictation(Dictation),
    Bench(Bench),
    Rewrite(Rewrite),
}

/// 글과 지시를 언어 모델에 넘기고 답을 logcat에 남긴다. 음성과 전사 모델은 쓰지 않는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewrite {
    pub text: String,
    pub said: String,
    /// 이 모델이 답하기 전에 생각할지 여부. 설정에 저장한다. `None`이면 설정을 그대로 쓴다.
    pub think: Option<bool>,
    /// 묻기 전에 모델을 열고 지시문을 읽어 둔다. 지시를 말하는 동안 준비해 둔 것과 같은 조건이다.
    pub prepare: bool,
    /// 물은 뒤 이만큼 지나면 멈춘다.
    pub stop_after_sec: Option<u64>,
}

/// 음성 파일을 받아쓰기에 넣고 결과를 logcat에 남긴다.
#[derive(Clone, Debug, PartialEq)]
pub struct Dictation {
    /// 내장 샘플의 이름. `file:<이름>`이면 앱 전용 외부 저장소의 `autotest` 폴더에 넣어 둔 WAV 파일을 읽는다.
    pub sample: String,
    /// 음성을 실제 시간에 맞춰 내보내 마이크 입력과 같은 조건으로 만든다.
    pub realtime: bool,
    /// 방금 받아쓴 글에 이어 붙인다. 결과에는 이번 시험이 만든 구간만 적는다.
    pub keep: bool,
    /// 기록으로 남긴다.
    pub save: bool,
    /// false면 느린 중간 결과를 건너뛰는 규칙([`Pace`](crate::partial::Pace))을 끈다.
    pub partial_budget: bool,
    /// 오래 받아쓸 때처럼 처음부터 중간 결과를 드물게 뽑는다.
    pub rare_partials: bool,
    /// 말이 잠깐 멈추면 확정할 글을 미리 받아쓸지 여부. 정하지 않았으면 앱의 값을 쓴다.
    pub write_early: Option<bool>,
    /// 바로 앞에 한 말까지 합쳐 함께 듣는 시간(초). 0이면 구간마다 따로 듣는다. 정하지 않았으면 `None`.
    pub joined: Option<u32>,
    /// 앱의 화면 대신 음성 키보드에 넣는다. 음성 키보드가 열릴 때까지 기다렸다가 시작한다.
    pub keyboard: bool,
    /// 받아쓰지 않고, 받은 음성 모델마다 받아써 견준다. 설정은 바꾸지 않는다.
    pub compare: bool,
    /// 마이크 대신 넣지 않고, 앱에서 고른 음성 파일처럼 사본을 만들어 받아쓴다. `sample`은 `file:<이름>`이어야 한다.
    pub import: bool,
    /// false면 음성 파일의 구간을 묶지 않고 하나씩 전사한다.
    pub pack: bool,
    /// 음성 키보드의 고치기 버튼으로 이 음성을 넣고, 전사한 말 대신 이 지시로 읽는다. 고칠 글이 생길 때까지 기다린다. `|`로
    /// 나누면 차례로 이어서 고친다.
    ///
    /// 받아쓴 글을 고치려면 `keyboard`와 함께 쓴다. `keyboard`가 false면 받아쓰지 않고, 선택한 글을 고친다.
    pub fix: Option<String>,
    /// 규칙이 `fix`를 읽지 못하면 언어 모델의 답 대신 쓰는 글. 3초 뒤에 온 것으로 한다. `|`로 나누면
    /// 지시마다 하나씩 쓴다.
    pub answer: Option<String>,
    /// 받아쓴 글을 저절로 다듬을 때 언어 모델 대신 쓰는 답. `None`이면 모델에 묻는다.
    pub tidy: Option<Script>,
}

/// 언어 모델 대신, 받은 글에서 정한 곳만 바꿔 정한 시간 뒤에 주는 답. 글을 나눠 맡겨도 맞는 답이 나온다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// 찾을 글과 바꿀 글.
    changes: Vec<(String, String)>,
    pub after: Duration,
}

impl Script {
    /// `changes`는 `찾을 글=>바꿀 글`이고, `|`로 나누면 차례로 바꾼다. 줄바꿈은 adb로 넘기기 어려우므로 바꿀 글에 `\n`으로 적는다.
    pub fn new(changes: &str, after_ms: i32) -> Self {
        let changes = changes.split('|').filter_map(|change| change.split_once("=>"));
        let changes = changes.filter(|(from, _)| !from.is_empty());
        Self {
            changes: changes.map(|(from, to)| (from.to_owned(), to.replace("\\n", "\n"))).collect(),
            after: Duration::from_millis(u64::try_from(after_ms).unwrap_or(0)),
        }
    }

    pub fn answer(&self, said: &str) -> String {
        self.changes.iter().fold(said.to_owned(), |text, (from, to)| text.replace(from, to))
    }
}

/// 내장 샘플에서 잘라 낸 짧은 음성과 긴 음성을 번갈아 전사하면서 걸린 시간과 배터리 전력을 잰다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bench {
    /// 전사를 되풀이하는 최소 시간. 이 시간이 지난 뒤 음성 묶음을 끝까지 전사하면 멈춘다.
    pub min_sec: u64,
    /// 전사를 시작하기 전에 아무것도 하지 않으면서 전력을 재는 시간.
    pub idle_sec: u64,
}

/// 실행하고 있는 자동 시험을 멈추라는 extra가 있는지 여부. [`parse`]한 시험은 멈춘 다음에 실행한다.
pub fn stops(extras: &Extras) -> bool {
    extras.get("stop") == Some(&Extra::Bool(true))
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
            realtime: flag("realtime").unwrap_or(true),
            keep: flag("keep").unwrap_or(false),
            save: flag("save").unwrap_or(false),
            partial_budget: flag("partialBudget").unwrap_or(true),
            rare_partials: flag("rarePartials").unwrap_or(false),
            write_early: flag("writeEarly"),
            // 숫자가 아니면 구간마다 따로 듣는다.
            joined: text("joined").map(|seconds| seconds.parse().unwrap_or(0)),
            keyboard: flag("keyboard").unwrap_or(false),
            compare: flag("compare").unwrap_or(false),
            import: flag("import").unwrap_or(false),
            pack: flag("pack").unwrap_or(true),
            fix: text("fix").map(str::to_owned),
            answer: text("answer").map(str::to_owned),
            tidy: text("tidy").map(|changes| Script::new(changes, int("tidyMs").unwrap_or(500))),
        })
    } else if let (Some(said), Some(target)) = (text("rewrite"), text("text")) {
        Run::Rewrite(Rewrite {
            text: target.to_owned(),
            said: said.to_owned(),
            think: flag("think"),
            prepare: flag("prepare").unwrap_or(false),
            stop_after_sec: int("stopAfter").and_then(|v| u64::try_from(v).ok()),
        })
    } else {
        let min_sec = int("bench").and_then(|v| u64::try_from(v).ok()).filter(|&v| v > 0)?;
        let idle_sec = int("benchIdle").map_or(15, |v| u64::try_from(v).unwrap_or(0));
        Run::Bench(Bench { min_sec, idle_sec })
    };

    let language = text("language").map(|code| (code != "auto").then(|| code.to_owned()));
    let changes = [
        text("model").and_then(Model::transcriber_by_id).map(Change::Model),
        text("writer").and_then(Model::writer_by_id).map(Change::Writer),
        // 모르는 이름이면 다시 받아쓰지 않는다.
        text("second").map(|id| Change::Second(Model::transcriber_by_id(id))),
        language.map(Change::Language),
        int("threads").and_then(|v| usize::try_from(v).ok()).filter(|&v| v > 0).map(Change::Threads),
        flag("clean").map(Change::Clean),
        flag("partials").map(Change::Partials),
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
    fn stopping_can_be_asked_alone_or_before_another_test() {
        let alone = extras(&[("stop", Extra::Bool(true))]);
        assert!(stops(&alone) && parse(&alone).is_none());
        let next = extras(&[("stop", Extra::Bool(true)), ("autotest", text("ko-10s"))]);
        assert!(stops(&next) && parse(&next).is_some());
        assert!(!stops(&extras(&[("stop", Extra::Bool(false))])) && !stops(&Extras::new()));
    }

    #[test]
    fn a_dictation_test_keeps_the_settings_it_does_not_name() {
        let request = parse(&extras(&[("autotest", text("ko-26s"))])).unwrap();
        assert_eq!(
            request,
            Request {
                run: Run::Dictation(Dictation {
                    sample: "ko-26s".to_owned(),
                    realtime: true,
                    keep: false,
                    save: false,
                    partial_budget: true,
                    rare_partials: false,
                    write_early: None,
                    joined: None,
                    keyboard: false,
                    compare: false,
                    import: false,
                    pack: true,
                    fix: None,
                    answer: None,
                    tidy: None,
                }),
                device: None,
                recheck: false,
                changes: Vec::new(),
            },
        );
    }

    #[test]
    fn a_script_changes_only_what_it_names() {
        let extras = extras(&[
            ("autotest", text("ko-26s")),
            ("tidy", text("세 시. 아니 네 시에=>네 시에|음 =>")),
            ("tidyMs", Extra::Int(900)),
        ]);
        let Some(Request { run: Run::Dictation(Dictation { tidy: Some(script), .. }), .. }) = parse(&extras) else {
            panic!("it is a dictation with a script");
        };
        assert_eq!(script.after, Duration::from_millis(900));
        assert_eq!(script.answer("음 회의는 세 시. 아니 네 시에 해요."), "회의는 네 시에 해요.");
        assert_eq!(script.answer("고칠 것이 없어요."), "고칠 것이 없어요.");
    }

    #[test]
    fn a_script_can_break_lines() {
        let script = Script::new(r"우유랑 계란 사야 해.=>사야 할 것:\n- 우유\n- 계란", 0);
        assert_eq!(script.answer("우유랑 계란 사야 해."), "사야 할 것:\n- 우유\n- 계란");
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
    }

    #[test]
    fn an_unknown_model_is_ignored() {
        let request = parse(&extras(&[("autotest", text("ko-10s")), ("model", text("nope"))])).unwrap();
        assert!(request.changes.is_empty());
    }

    #[test]
    fn a_rewrite_needs_both_the_text_and_the_order() {
        let order = [("rewrite", text("더 짧게")), ("text", text("내일 봐요.")), ("writer", text("qwen3-1.7b-q4_k_m"))];
        let request = parse(&extras(&order)).unwrap();
        let run = Rewrite {
            text: "내일 봐요.".to_owned(),
            said: "더 짧게".to_owned(),
            think: None,
            prepare: false,
            stop_after_sec: None,
        };
        assert_eq!(request.run, Run::Rewrite(run));
        assert_eq!(request.changes, [Change::Writer(Model::writer_by_id("qwen3-1.7b-q4_k_m").unwrap())]);
        assert_eq!(parse(&extras(&order[..1])), None);
    }

    #[test]
    fn a_benchmark_has_an_idle_period_by_default() {
        let bench = |pairs: &[(&str, Extra)]| parse(&extras(pairs)).unwrap().run;
        assert_eq!(bench(&[("bench", Extra::Int(60))]), Run::Bench(Bench { min_sec: 60, idle_sec: 15 }));
        let custom = [("bench", Extra::Int(5)), ("benchIdle", Extra::Int(-1))];
        assert_eq!(bench(&custom), Run::Bench(Bench { min_sec: 5, idle_sec: 0 }));
    }
}
