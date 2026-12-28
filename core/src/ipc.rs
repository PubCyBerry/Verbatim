//! 앱과 화면(WebView)이 주고받는 메시지.

use serde::{Deserialize, Serialize};

use crate::{
    catalog::Model,
    compare::Compare,
    dictionary::Entry,
    haptic::Haptic,
    moves::Reach,
    phrases::Phrase,
    play::Play,
    record::{Record, Summary, Usage},
    settings::Change,
    state::{Segment, State},
};

/// 화면이 앱에 보내는 요청.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Command {
    /// 마이크 받아쓰기를 시작한다. 권한이 없으면 먼저 요청한다. `resume`이면 방금 끝난 기록에 이어 쓴다.
    Start {
        resume: bool,
    },
    Stop,
    /// 듣기를 멈추고 이번에 받아쓴 글을 버린다.
    Discard,
    Change(Change),
    /// 같은 말을 음성 모델마다 받아써 견준다. 결과는 [`State::comparison`]에 있다.
    Compare(Compare),
    /// 음성 키보드의 진동을 이 세기([`Gestures::buzz`](crate::keys::Gestures::buzz))로 한 번 낸다. 세기를 고르는 동안 느껴 보게 한다.
    TryBuzz(u8),
    /// 기록 하나의 내용을 요청한다. [`Event::Record`]로 답한다.
    OpenRecord(u64),
    /// 기록과 함께 둔 소리를 듣는다. 듣는 것은 [`State::playing`]에 있다.
    Play(Play),
    /// 받아쓸 음성 파일을 고르는 시스템의 창을 연다. 진행은 [`State::importing`]에 있다.
    PickFile,
    /// 받아쓰고 있는 음성 파일을 멈춘다. 그때까지 받아쓴 글은 남는다. 화자를 나누는 중이었으면 화자만 나누지 않는다.
    StopImport,
    DeleteRecord(u64),
    /// 마지막에 지운 기록을 되돌린다.
    RestoreRecord,
    /// 기록과 사용량, 배운 낱말을 모두 지운다.
    ClearRecords,
    /// 음성 키보드의 자판이 배운 낱말을 모두 지운다.
    ForgetWords,
    /// 글에 이 말이 들어 있는 기록을 찾는다. [`Event::Found`]로 답한다.
    Search(String),
    /// 화자에게 이름을 붙인다. 이름이 비어 있으면 붙인 이름을 지운다.
    NameSpeaker {
        record: u64,
        speaker: i32,
        name: String,
    },
    /// 화자 `from`의 글 가운데 `reach`만큼을 화자 `to`의 글로 바꾼다. `to`가 `None`이면 새 화자의 글로 바꾼다.
    ///
    /// `from`은 화면에 보인 문단의 화자([`Paragraph::speaker`](crate::prose::Paragraph::speaker))다. 화자가 한 명이라 이름을 보여 주지
    /// 않은 기록이면 `None`이다. 받아쓰고 있는 기록이면 [`Event::Segments`]로, 저장한 기록이면 [`Event::Record`]로 답한다. 그 사이에
    /// 글이 바뀌어 그 자리에 `from`의 글이 없으면 바꾸지 않고 [`Event::Notice`]로 알린다.
    MoveSpeaker {
        record: u64,
        from: Option<i32>,
        to: Option<i32>,
        reach: Reach,
    },
    /// 이 기록에서 마지막으로 한 [`Command::MoveSpeaker`]를 되돌린다. 답은 `MoveSpeaker`와 같다.
    UndoMoveSpeaker(u64),
    /// 구간 하나를 말한 그대로의 글로 바꾸거나(`said`), 다시 다듬은 글로 바꾼다.
    ///
    /// 받아쓰고 있는 기록이면 [`Event::Segment`]로, 저장한 기록이면 [`Event::Record`]로 답한다.
    UseSaid {
        record: u64,
        segment: i32,
        said: bool,
    },
    /// 사전에 단어를 넣거나, 원래 `word`였던 단어를 고친다.
    SaveWord {
        word: Option<String>,
        entry: Entry,
    },
    DeleteWord(String),
    /// 자주 쓰는 글을 넣거나, 부르는 말이 원래 `call`이던 것을 고친다.
    SavePhrase {
        call: Option<String>,
        phrase: Phrase,
    },
    /// 부르는 말이 이것인 글을 지운다.
    DeletePhrase(String),
    Download(Model),
    CancelDownload(Model),
    Delete(Model),
    /// 다시 놓아 저장한 가중치만 지운다. 다음에 모델을 열 때 다시 만든다.
    DeletePacked(Model),
    /// 받다 만 파일을 지운다. NPU용 encoder를 받다 만 것도 지운다.
    DeletePart(Model),
    DownloadNpu(Model),
    CancelNpuDownload(Model),
    DeleteNpu(Model),
    /// NPU가 이 모델을 올바르게 실행하는지 다시 확인한다.
    RecheckNpu(Model),
    /// NPU를 막아 둔 상태를 푼다.
    UnblockNpu,
    /// 음성 키보드를 켜거나 고르는 시스템의 창을 연다.
    SetUpKeyboard,
    /// 사진을 볼 수 있게 허용해 달라고 왜 묻는지 보여 주었다. 다시 보여 주지 않는다.
    ExplainedImages,
    /// 찍은 화면을 클립보드에 넣는 설정을 켜고, 사진을 볼 수 있게 허용해 달라고 시스템의 창으로 묻는다.
    AllowImages,
    OpenUrl(String),
    /// 진동을 낸다.
    Feel(Haptic),
    /// 앱을 끝내지 않고 홈 화면으로 나간다.
    Leave,
    /// WebView 없이 그리는 화면을 쓸지 정하고 앱을 끝낸다. 다음에 열 때부터 적용된다.
    UseNewScreen(bool),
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
    Level(Level),
    /// 기록의 목록. 새것부터 차례로.
    Records(Vec<Summary>),
    Usage(Vec<Usage>),
    Record(Box<Record>),
    /// 음성 파일을 받아쓰고 있는 기록에서 생겼거나 바뀐 구간. 그 기록을 열어 두었을 때만 쓴다.
    Written {
        record: u64,
        segments: Vec<Segment>,
    },
    /// 찾은 기록의 번호.
    Found(Vec<u64>),
    Dictionary(Vec<Entry>),
    /// 자주 쓰는 글.
    Phrases(Vec<Phrase>),
    /// 잠깐 보여 주는 알림.
    Notice(String),
    Look(Look),
    /// 사용자가 기기의 뒤로 가기를 눌렀다.
    Back,
    /// 되돌린 글이 목록에 없으므로 받아쓰는 화면을 다시 연다.
    Reopen,
}

/// 입력의 크기. 입력 조각 하나를 처리할 때마다 구한다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Level {
    /// 입력의 peak (dBFS).
    pub db: f32,
    /// VAD가 음성으로 보았는지 여부.
    pub voice: bool,
}

/// 기기가 정하는 화면의 모양.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// 상태 표시줄, 화면 모서리, 내비게이션 막대가 가리는 폭(CSS px). 위, 오른쪽, 아래, 왼쪽 순서.
    pub insets: [f32; 4],
    /// 화면 키보드가 열려 있는지 여부. 화면은 키보드의 위까지로 줄어들어 있다.
    pub typing: bool,
    /// 시스템의 글자 크기 설정. WebView는 글자에만 곱하고 CSS의 길이에는 곱하지 않는다.
    pub text: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { insets: [0.0; 4], typing: false, text: 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn commands_have_a_readable_form() {
        let json = |command: Command| serde_json::to_string(&command).unwrap();
        assert_eq!(json(Command::Stop), r#""stop""#);
        assert_eq!(json(Command::Start { resume: true }), r#"{"start":{"resume":true}}"#);
        assert_eq!(json(Command::Change(Change::Clean(false))), r#"{"change":{"clean":false}}"#);
        assert_eq!(json(Command::Download(catalog::ALIGNER)), r#"{"download":"nano-q8_0"}"#);
    }
}
