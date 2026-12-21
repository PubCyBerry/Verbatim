//! 앱과 화면(WebView)이 주고받는 메시지.

use serde::{Deserialize, Serialize};

use crate::{
    catalog::Model,
    settings::Change,
    state::{Segment, State},
};

/// 화면이 앱에 보내는 요청.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Command {
    /// 마이크 받아쓰기를 시작한다. 권한이 없으면 먼저 요청한다.
    Start,
    Stop,
    /// 메시지를 모두 지운다.
    Clear,
    Change(Change),
    Download(Model),
    CancelDownload(Model),
    Delete(Model),
    DownloadNpu(Model),
    CancelNpuDownload(Model),
    DeleteNpu(Model),
    /// 장치 확인 결과를 지우고 다시 확인한다. 값은 장치의 id.
    Recheck(String),
    /// 막아 둔 백엔드를 다시 쓴다.
    UnblockDevices,
    OpenUrl(String),
    /// 앱을 끝내지 않고 홈 화면으로 나간다.
    Leave,
    /// 시스템의 화면 모드(밝게, 어둡게)가 바뀌었다. 상태 표시줄의 글자색도 바꿔야 한다.
    ThemeChanged,
    /// 화면의 내용을 처음 그렸다.
    Drawn,
}

/// 앱이 화면에 보내는 변경 사항.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Event {
    State(Box<State>),
    /// 화면의 구간을 모두 이 목록으로 바꾼다.
    Segments(Vec<Segment>),
    /// 구간 하나가 생겼거나 바뀌었다.
    Segment(Box<Segment>),
    /// 이 번호의 구간이 없어졌다.
    Dropped(i32),
    /// 지난번에 보낸 뒤로 처리한 입력 조각들. 오래된 것부터 차례로.
    Meters(Vec<Meter>),
    /// 잠깐 보여 주는 알림.
    Notice(String),
    Look(Look),
}

/// 입력 조각 하나를 처리한 뒤의 입력 크기와 VAD 상태.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    /// VAD가 마지막으로 낸 음성 확률.
    pub prob: f32,
    pub in_speech: bool,
    /// 증폭하기 전 입력의 peak (dBFS).
    pub input_db: f32,
    /// 이 조각에 적용한 증폭량(dB). 증폭하지 않으면 0.
    pub gain_db: f32,
    /// 스테레오 입력일 때 왼쪽, 오른쪽 채널의 peak (dBFS).
    pub channel_db: Option<[f32; 2]>,
}

/// 기기의 색과 화면 여백.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// CSS 변수의 이름과 밝은 화면, 어두운 화면에서 쓰는 색(0xRRGGBB). 기기의 색을 읽을 수 없으면 비어 있다.
    pub colors: Vec<(String, u32, u32)>,
    /// 상태 표시줄, 화면 모서리, 내비게이션 표시줄이 가리는 폭(CSS px). 위, 오른쪽, 아래, 왼쪽 순서.
    pub insets: [f32; 4],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn commands_have_a_readable_form() {
        let json = |command: Command| serde_json::to_string(&command).unwrap();
        assert_eq!(json(Command::Start), r#""start""#);
        assert_eq!(json(Command::Change(Change::Clean(false))), r#"{"change":{"clean":false}}"#);
        assert_eq!(json(Command::Download(catalog::ALIGNER)), r#"{"download":"nano-q8_0"}"#);
    }
}
