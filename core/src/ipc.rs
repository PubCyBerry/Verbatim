//! 앱과 화면이 주고받는 메시지.

use crate::{
    alike::Offer,
    catalog::Model,
    compare::Compare,
    dictionary::Entry,
    haptic::Haptic,
    lessons::Lesson,
    mishear,
    moves::Reach,
    people::Known,
    phrases::Phrase,
    play::Play,
    record::{Record, Summary, Usage},
    say::{app, terms},
    send::Parcel,
    settings::Change,
    shortcut::Keys,
    spellings::{Spelling, Spellings},
    state::{Segment, State},
};

/// 받으려는 것. 데이터 요금이 드는 연결로 받아도 되는지 물을 때 쓴다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fetch {
    pub model: Model,
    /// 모델이 아니라 그 모델의 NPU용 encoder를 받는지 여부.
    pub npu: bool,
    /// 앞으로 받을 크기. 함께 받는 모델도 더한다.
    pub bytes: u64,
}

/// 알림을 허용해 달라고 묻는 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notify {
    /// 받는 데 오래 걸리는 파일을 받기 시작했다.
    Received,
    /// 하던 일을 두고 앱을 가린 적이 있다.
    Hidden,
}

impl Notify {
    pub fn text(self) -> &'static str {
        match self {
            Self::Received => app::notify_received(),
            Self::Hidden => app::notify_hidden(),
        }
    }
}

/// 화면이 앱에 보내는 요청.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// 마이크 받아쓰기를 시작한다. 권한이 없으면 먼저 요청한다. `resume`이면 방금 끝난 기록에 이어 쓴다.
    Start {
        resume: bool,
    },
    Stop,
    /// 녹음을 끝낼지 묻는 것([`State::asks_end`])에 계속하겠다고 답한다.
    GoOn,
    /// 듣기를 멈추고 이번에 받아쓴 글을 버린다.
    Discard,
    Change(Change),
    /// PC에서 단축키로 쓸 키를 고르기 시작한다. 고르는 동안에는 쓰던 단축키를 지켜보지 않는다.
    PickShortcut,
    /// 고른 키. 그만두었으면 `None`이다.
    PickedShortcut(Option<Keys>),
    /// 같은 말을 음성 모델마다 받아써 견준다. 결과는 [`State::comparison`]에 있다.
    Compare(Compare),
    /// 음성 키보드의 진동을 이 세기([`Gestures::buzz`](crate::keys::Gestures::buzz))로 한 번 낸다. 세기를 고르는 동안 느껴 보게 한다.
    TryBuzz(u8),
    /// 기록 하나의 내용을 요청한다. [`Event::Record`]로 답한다.
    OpenRecord(u64),
    /// 기록의 화자를 저절로 다시 나누는 동안([`State::redividing`]) 사용자가 화면을 만지고 있는지 여부가 바뀌었다. 창이나 입력란을 열어 두었거나,
    /// 손가락이 닿아 있거나, 스크롤하는 중이면 나눈 것을 넣지 않고 기다린다. 처음에는 `false`다.
    Busy(bool),
    /// 기록과 함께 둔 소리를 듣는다. 듣는 것은 [`State::playing`]에 있다.
    Play(Play),
    /// 받아쓸 음성 파일을 고르는 시스템의 창을 연다. 진행은 [`State::importing`]에 있다.
    PickFile,
    /// 이 기록의 녹음을 음성 모델 `model`로 처음부터 다시 받아써 새 기록을 만든다. 진행은 음성 파일처럼 [`State::importing`]에 있고, 새
    /// 기록의 번호도 거기에 있다. 새 기록은 [`Origin::again`](crate::import::Origin::again)에 이 기록의 번호를 갖는다.
    TranscribeAgain {
        record: u64,
        model: Model,
    },
    /// 받아쓰고 있는 음성 파일을 멈춘다. 그때까지 받아쓴 글은 남는다. 화자를 나누는 중이었으면 화자만 나누지 않는다.
    StopImport,
    /// 글이나 녹음을 다른 앱으로 보내는 시스템의 공유 창을 연다. 보낼 수 없으면 [`Event::Notice`]로 알린다.
    Send(Parcel),
    DeleteRecord(u64),
    /// 마지막에 지운 기록을 되돌린다.
    RestoreRecord,
    /// 끝난 것으로 본 때까지만 남긴다. 자르면 [`Event::Trimmed`]로 답한다.
    TrimRecord(u64),
    UndoTrim(u64),
    /// 기록과 사용량, 배운 낱말을 모두 지운다.
    ClearRecords,
    /// 음성 키보드의 자판이 배운 낱말을 모두 지운다.
    ForgetWords,
    /// 사용자가 고친 낱말에서 배운 말 하나를 잊는다.
    ForgetLesson {
        wrong: String,
        right: String,
    },
    /// 잊은 것을 되돌린다.
    RestoreLesson(Lesson),
    /// 글에 이 말이 들어 있는 기록을 찾는다. [`Event::Found`]로 답한다.
    Search(String),
    /// 화자에게 이름을 붙인다. 이름이 비어 있으면 붙인 이름을 지운다.
    /// 이 화자가 사용자라고 표시한다. `None`이면 표시를 지운다.
    MarkOwn {
        record: u64,
        speaker: Option<i32>,
    },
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
    /// 구간에 보이는 글의 `start`부터 `end` 앞까지를 `text`로 고친다. 위치는 UTF-8 바이트다. `old`는 고른 글이고, 그 자리의 글이 다르면 고치지
    /// 않는다.
    ///
    /// 바뀐 글은 [`Self::UseSaid`]처럼 보내고, 비슷하게 잘못 적힌 곳이 있으면 [`Event::Alike`]로 알린다.
    FixText {
        record: u64,
        segment: i32,
        start: usize,
        end: usize,
        old: String,
        text: String,
        /// 고친 낱말을 사전에도 넣을지 여부. 한 곳만 고친 것으로는 고치기 전의 모양을 넣지 않는다. 그 말이 맞는 곳까지 바꿀 수 있다.
        listed: bool,
    },
    /// 앱이 구간에 보이는 글의 `start`부터 `end` 앞까지에 바로잡은 낱말을 음성 모델이 적은 말로 되돌린다. `old`는 [`Self::FixText`]와 같다.
    RejectGuess {
        record: u64,
        segment: i32,
        start: usize,
        end: usize,
        old: String,
    },
    /// 기록에 보이는 글에서 `offer`의 말을 모두 사전의 단어로 바꾼다.
    TakeOffer {
        record: u64,
        offer: mishear::Offer,
    },
    /// 기록에서 [`Event::Alike`]로 알린 모양 가운데 `forms`로 적힌 곳을 모두 `right`로 고친다.
    FixAlike {
        record: u64,
        wrong: String,
        right: String,
        forms: Vec<String>,
        /// 사전에서 `right`의 "잘못 인식되는 표기"에 넣을 모양.
        listed: Vec<String>,
    },
    /// 기록에서 같은 말이 여러 가지로 적힌 것 같은 곳을 찾는다. [`Event::Spellings`]로 답한다.
    FindSpellings(u64),
    /// 기록에서 `spellings`로 적힌 곳을 모두 `right`로 고친다. [`Event::SpellingsFixed`]로 답하고, [`Self::UndoFix`]로 되돌린다.
    FixSpellings {
        record: u64,
        right: String,
        spellings: Vec<Spelling>,
        /// 사전에서 `right`의 "잘못 인식되는 표기"에 넣을 모양.
        listed: Vec<String>,
    },
    /// 이 모양들은 서로 다른 말이다. 이 기록에서 다시 묻지 않는다.
    KeepApart {
        record: u64,
        forms: Vec<String>,
    },
    /// 이 기록에서 마지막으로 한 [`Command::KeepApart`]를 되돌린다.
    UndoKeepApart(u64),
    /// 마지막에 고친 글을 되돌린다. 그때 사전에 더한 것도 뺀다.
    UndoFix,
    /// 앱에서 받아쓴 기록을 지금의 사전과 자동 포맷으로 다시 정리한다. 자동 포맷을 꺼 두었으면 사전으로만 고친다.
    ///
    /// 바뀐 글은 [`Self::UseSaid`]처럼 보내고, 끝나면 [`Event::Tidied`]로 알린다. 아직 받아쓰고 있거나 저장하지 못했으면
    /// [`Event::Notice`]로 알린다.
    TidyRecord(u64),
    /// 이 기록에서 마지막으로 한 [`Command::TidyRecord`]를 되돌린다. 그 뒤에 글이나 화자를 바꾼 구간은 그대로 둔다. 끝나면
    /// [`Event::Notice`]로 알린다.
    UndoTidy(u64),
    /// 이 기록의 녹음을 처음부터 다시 듣고 화자를 새로 나눈다. 오래 걸리므로 진행을 [`Importing`](crate::import::Importing)으로 보이고,
    /// [`Self::StopImport`]로 멈춘다. 끝나면 [`Event::Divided`]로 알린다.
    DivideAgain(u64),
    /// 이 기록에서 마지막으로 한 [`Self::DivideAgain`]을 되돌린다.
    UndoDivide(u64),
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
    /// 목소리를 아는 사람의 이름을 바꾼다. 이미 있는 이름이면 한 사람으로 모은다.
    RenamePerson {
        old: String,
        new: String,
    },
    /// 목소리를 아는 사람을 지운다. 지난 기록에 적힌 이름은 그대로 둔다.
    RemovePerson(String),
    /// 마지막에 지운 사람을 되돌린다.
    RestorePerson,
    /// 모델을 받는다. 지금 데이터 요금이 드는 연결이면 받지 않고 [`Event::CostsData`]로 묻는다. [`Self::DownloadNpu`]도 같다.
    Download(Model),
    /// [`Event::CostsData`]의 답. `free_only`면 데이터 요금이 들지 않는 연결을 기다려 받고, 아니면 어느 연결로든 받는다.
    DownloadOver {
        fetch: Fetch,
        free_only: bool,
    },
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
    /// 자동 완성 서비스를 고르는 시스템 설정을 연다.
    OpenAutofill,
    /// 찍은 화면을 클립보드에 넣는 설정을 켜고, 사진을 볼 수 있게 허용해 달라고 시스템의 창으로 묻는다.
    AllowImages,
    /// 처음 쓰는 사람에게 짚어 주는 것을 다시 보여 주지 않는다.
    StopGuide,
    /// 알림을 허용해 달라고 시스템의 창으로 묻는다.
    AllowNotifications,
    OpenUrl(String),
    /// 앱의 새 버전이 있는지 확인한다. 진행과 결과는 [`State::update`]에 있다.
    CheckUpdate,
    /// 찾은 새 버전을 받아 설치한다.
    Update,
    /// 받던 새 버전을 그만 받는다.
    CancelUpdate,
    /// 시스템의 앱 정보 화면을 연다. 시스템이 더는 묻지 않는 권한은 거기에서만 켤 수 있다.
    OpenAppSettings,
    /// 진동을 낸다.
    Feel(Haptic),
}

impl Command {
    /// 알림에 이것을 시키는 버튼을 둘 때의 이름.
    pub fn notice_label(&self) -> &'static str {
        match self {
            Self::OpenAppSettings => app::open_settings(),
            _ => terms::undo(),
        }
    }
}

/// 앱이 화면에 보내는 변경 사항.
#[derive(Clone, Debug, PartialEq)]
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
    /// 고친 낱말이 다른 곳에도 비슷하게 잘못 적혀 있다.
    Alike(Box<Offer>),
    /// 기록의 뒷부분을 잘랐다. [`Command::UndoTrim`]으로 되돌릴 수 있다. `tape_left`이면 녹음은 다른 기록도 써서 자르지 않는다.
    Trimmed {
        record: u64,
        tape_left: bool,
    },
    /// 사용자가 시킨 대로 글을 고쳤다. [`Command::UndoFix`]로 되돌릴 수 있다. `more`는 [`Command::FixAlike`]로 함께 고친 곳의 수이고, 고른 곳만
    /// 고쳤으면 0이다. 되돌리면 마지막에 시킨 것만 돌아가므로 둘을 구별해 알린다.
    Fixed {
        more: usize,
    },
    /// [`Command::FixSpellings`]나 [`Command::TakeOffer`]로 고친 곳의 수. [`Command::UndoFix`]로 되돌릴 수 있다.
    SpellingsFixed(usize),
    /// 같은 말이 여러 가지로 적힌 것 같은 묶음. 없으면 비어 있다.
    Spellings {
        record: u64,
        groups: Vec<Spellings>,
    },
    /// 화자를 다시 나눴다. `people`은 나누기 전과 뒤의 사람 수이고, 바뀐 것이 없으면 `None`이다. [`Command::UndoDivide`]로 되돌릴 수 있다.
    Divided {
        record: u64,
        people: Option<(usize, usize)>,
    },
    /// 기록을 다시 정리했다. `places`는 보이는 글에서 달라진 곳의 수.
    Tidied {
        record: u64,
        places: usize,
    },
    /// 찾은 기록의 번호.
    Found(Vec<u64>),
    Dictionary(Vec<Entry>),
    /// 사용자가 고친 낱말에서 배운 말. 새로 배운 것부터 있다.
    Lessons(Vec<Lesson>),
    /// 자주 쓰는 글.
    Phrases(Vec<Phrase>),
    /// 목소리를 아는 사람의 목록.
    People(Vec<Known>),
    /// 데이터 요금이 드는 연결에서 받기를 눌렀다. 어떻게 받을지 [`Command::DownloadOver`]로 답한다.
    CostsData(Fetch),
    /// 알림을 허용해 달라고 묻기 전에 까닭을 보여 준다. [`Command::AllowNotifications`]로 답한다.
    AsksToNotify(Notify),
    /// 잠깐 보여 주는 알림.
    Notice(String),
    /// 권한이 없어 하지 못했고 시스템이 더는 묻지 않는다. 까닭과 함께 [`Command::OpenAppSettings`]를 시키는 버튼을 보여 준다.
    Denied(String),
    /// 되돌린 글이 목록에 없으므로 받아쓰는 화면을 다시 연다.
    Reopen,
    /// 시스템의 키보드 설정에서 앱의 설정을 열었다.
    OpenSettings,
}

/// 입력의 크기. 입력 조각 하나를 처리할 때마다 구한다.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    /// 입력의 peak (dBFS).
    pub db: f32,
    /// VAD가 음성으로 보았는지 여부.
    pub voice: bool,
}
