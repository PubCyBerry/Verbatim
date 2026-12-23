//! 화면이 보여 주는 상태.

use serde::{Deserialize, Serialize};

use crate::{
    catalog::{self, Model},
    check::DeviceCheck,
    device::Device,
    fmt,
    keyboard::Setup,
    record::Source,
    settings::Settings,
    speaker::{SpeakerTurn, Word},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SegmentState {
    /// VAD가 구간을 열었고 아직 말하는 중.
    #[default]
    Listening,
    /// VAD가 구간을 닫았고 전사를 기다리거나 전사하는 중.
    Queued,
    Done,
    /// 전사 결과가 비어 있음.
    Empty,
    Failed,
}

/// VAD가 나눈 구간 하나. 기록 파일에도 저장하므로, 없는 필드는 기본값으로 읽는다.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Segment {
    pub id: i32,
    pub state: SegmentState,
    pub text: String,
    pub audio_ms: u64,
    pub wall_ms: u64,
    pub note: Option<String>,
    /// 구간이 열린 시각(epoch ms).
    pub started_at: u64,
    /// 단어 타임스탬프. 구하지 않았거나 구하지 못했으면 비어 있다.
    pub words: Vec<Word>,
    /// 정렬 모델이 단어 타임스탬프를 구하는 중.
    pub aligning: bool,
    /// 이 구간에서 누가 언제 말했는지. 화자 구분을 쓰지 않았거나 구하지 못했으면 비어 있다.
    pub turns: Vec<SpeakerTurn>,
    /// 화자 구분 모델이 화자를 구하는 중.
    pub labeling: bool,
}

impl Segment {
    pub fn pending(&self) -> bool {
        matches!(self.state, SegmentState::Listening | SegmentState::Queued)
    }

    pub fn rtfx(&self) -> f64 {
        fmt::rtfx(self.audio_ms, self.wall_ms)
    }
}

/// 전사 모델의 상태.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    /// 기기에 받은 모델이 없음.
    #[default]
    NoModel,
    /// `checking`은 NPU가 올바른 결과를 내는지 확인하는 중인지 여부.
    Loading {
        model: Model,
        checking: bool,
    },
    Ready(Ready),
    Failed(String),
}

/// 열려 있는 전사 모델.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ready {
    pub model: Model,
    /// 런타임이 보고한 모델 구조와 이름.
    pub description: String,
    pub device: Device,
    pub load_ms: u64,
    pub threads: usize,
    /// clean과 verbatim 모드를 고를 수 있는 모델인지 여부.
    pub supports_style: bool,
    pub words: WordSource,
}

/// 열려 있는 모델에서 단어 타임스탬프를 구하는 방법.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WordSource {
    /// 설정에서 꺼 둠.
    Off,
    /// 전사 모델이 직접 낸다.
    Model,
    /// 정렬 모델이 전사 결과를 음성에 맞춰 정렬한다.
    Aligner,
    /// 정렬 모델이 필요한데 기기에 없다.
    AlignerMissing,
}

/// 파일을 받는 작업의 진행 상황.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfer {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_sec: u64,
    pub verifying: bool,
}

/// 기기에 받는 파일 하나의 상태.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileState {
    pub installed: bool,
    /// 받다 만 파일의 크기.
    pub partial_bytes: u64,
    pub transfer: Option<Transfer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelState {
    pub model: Model,
    pub file: FileState,
    /// 모델이 NPU 실행을 지원하지 않으면 `None`.
    pub npu: Option<NpuState>,
}

/// 모델을 NPU에서 실행하는 데 필요한 것의 상태.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpuState {
    /// NPU용 encoder 파일.
    pub file: FileState,
    /// NPU가 이 모델을 올바르게 실행하는지 확인한 결과. 아직 확인하지 않았으면 `None`.
    pub check: Option<DeviceCheck>,
}

impl ModelState {
    pub fn new(model: Model) -> Self {
        Self { model, file: FileState::default(), npu: model.npu.map(|_| NpuState::default()) }
    }

    /// 파일이 있고 확인에 실패하지 않아 NPU로 열 수 있는지 여부.
    pub fn fits_npu(&self) -> bool {
        self.npu.as_ref().is_some_and(|npu| npu.file.installed && npu.check.as_ref().is_none_or(DeviceCheck::passed))
    }
}

/// 화면에 구간을 보여 주고 있는 기록.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// [`Record::id`](crate::record::Record::id).
    pub record: u64,
    pub source: Source,
    /// 화자 번호와 사용자가 붙인 이름.
    pub names: Vec<(i32, String)>,
}

/// 구간을 뺀 화면 상태.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub settings: Settings,
    /// CPU 스레드 수로 고를 수 있는 최댓값.
    pub max_threads: usize,
    pub engine: Engine,
    /// 전사 모델과 화자 구분 모델의 파일 상태.
    pub models: Vec<ModelState>,
    pub models_dir: String,
    pub keyboard: Setup,
    /// 음성 키보드의 자판이 배운 낱말이 있는지 여부.
    pub learned: bool,
    /// 이 기기의 NPU. 예: "Hexagon HTP v79". 쓸 수 있는 NPU가 없으면 `None`.
    pub npu: Option<String>,
    /// NPU를 찾던 중 앱이 종료된 적이 있어 NPU를 쓰지 않는지 여부.
    pub npu_blocked: bool,
    /// 지금 받아쓰고 있거나 방금 받아쓴 기록. 앱을 연 뒤 받아쓴 적이 없으면 `None`.
    pub session: Option<Session>,
    pub recording: bool,
    /// 듣기 시작한 시각(epoch ms).
    pub recording_since: u64,
    /// 마이크 대신 샘플 음성을 넣는 중인지 여부.
    pub replaying: bool,
    /// adb로 실행한 성능 측정이 진행 중인지 여부.
    pub benchmarking: bool,
    /// 전사를 기다리거나 전사 중인 구간 수.
    pub pending_finals: usize,
    pub total_audio_ms: u64,
    pub total_wall_ms: u64,
    /// 앱 프로세스가 지금 쓰는 메모리(RSS). 구간을 전사한 뒤에 다시 잰다. 재기 전에는 0.
    pub memory_bytes: u64,
    /// transcribe.cpp의 버전.
    pub runtime_version: String,
}

impl State {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            max_threads: 1,
            engine: Engine::NoModel,
            models: catalog::ALL.iter().chain([&catalog::DIARIZER]).map(|&model| ModelState::new(model)).collect(),
            models_dir: String::new(),
            keyboard: Setup::default(),
            learned: false,
            npu: None,
            npu_blocked: false,
            session: None,
            recording: false,
            recording_since: 0,
            replaying: false,
            benchmarking: false,
            pending_finals: 0,
            total_audio_ms: 0,
            total_wall_ms: 0,
            memory_bytes: 0,
            runtime_version: String::new(),
        }
    }

    pub fn ready(&self) -> Option<&Ready> {
        match &self.engine {
            Engine::Ready(ready) => Some(ready),
            _ => None,
        }
    }

    pub fn model(&self, model: Model) -> &ModelState {
        self.models.iter().find(|m| m.model == model).expect("the list holds every model")
    }

    pub fn model_mut(&mut self, model: Model) -> &mut ModelState {
        self.models.iter_mut().find(|m| m.model == model).expect("the list holds every model")
    }

    /// 앱의 화면에서 받아쓰고 있는지 여부.
    pub fn dictating(&self) -> bool {
        self.recording && !self.typing()
    }

    /// 지금 받아쓰고 있거나 방금 받아쓴 글이 음성 키보드의 것인지 여부.
    pub fn typing(&self) -> bool {
        self.session.as_ref().is_some_and(|session| session.source == Source::Keyboard)
    }

    /// 화면을 켜 두어야 하는 상태인지 여부. 글이 나오는 것을 보고 있거나, 화면이 켜진 조건에서 성능을 재고 있다.
    pub fn needs_screen(&self) -> bool {
        self.recording || self.benchmarking
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_lists_every_model_and_survives_a_round_trip() {
        let mut state = State::new(Settings::default());
        assert_eq!(state.models.len(), 8);
        state.models[6].npu.as_mut().unwrap().file.transfer = Some(Transfer::default());
        state.engine = Engine::Loading { model: catalog::ALIGNER, checking: true };
        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<State>(&json).unwrap(), state);
    }
    #[test]
    fn a_model_runs_on_the_npu_unless_its_check_failed() {
        let mut model = ModelState::new(catalog::DEFAULT);
        assert!(!model.fits_npu());
        let npu = model.npu.as_mut().unwrap();
        npu.file.installed = true;
        assert!(model.fits_npu());
        model.npu.as_mut().unwrap().check = Some(DeviceCheck::failed("wrong"));
        assert!(!model.fits_npu());
        assert!(!ModelState::new(catalog::DIARIZER).fits_npu());
    }
}
