//! 화면이 보여 주는 상태.

use std::{borrow::Cow, ops::Range};

use serde::{Deserialize, Serialize};

use crate::{
    catalog::{self, Model, NpuSpec},
    check::DeviceCheck,
    compare::Comparison,
    device::Device,
    ending::Question,
    fix::{self, Fix},
    fmt,
    import::Importing,
    keyboard::Setup,
    mishear::Offer,
    play::Playing,
    record::Source,
    refine::{self, Around, Edit, Next, Piece, Refined, Rules},
    say::{self, Locale, models, terms},
    settings::Settings,
    shortcut::{Keys, Way},
    speaker::{self, Cast, SpeakerRun, SpeakerTurn, Word},
    tidy::Before,
    writer,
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

/// 다듬기 전의 글과 고친 곳.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    pub text: String,
    pub words: Vec<Word>,
    /// `text`에서 고친 곳. 앞에서부터 순서대로 있고 겹치지 않는다.
    pub edits: Vec<Edit>,
    /// 받아쓰기가 끝난 뒤 글 전체를 보고 다듬었는지 여부. 아니면 이 구간만 보고 다듬었다.
    ///
    /// 전체를 다듬으면 뒤 구간에서 한 말 때문에 이 구간에 고친 곳이 생기거나 없어질 수 있다.
    pub whole: bool,
    /// 사용자가 직접 고친 곳. 앞에서부터 순서대로 있고 겹치지 않는다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<Fix>,
    /// 말한 그대로 쓰기로 한 글을 사용자가 고쳤는지 여부. 자동 포맷을 하지 않는다.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
    /// 사용자가 말한 그대로의 글을 쓰기로 했는지 여부. 구간의 글은 `text`와 같고 `edits`는 다시 다듬을 때를 위해 남아 있다.
    pub kept: bool,
}

impl Said {
    /// 지금 보이는 글이 되게 `text`에서 바꿀 곳. 자동 포맷이 고친 곳과 사용자가 고친 곳이다.
    pub fn changes(&self) -> Vec<Edit> {
        if self.kept { Vec::new() } else { fix::merge(&self.edits, &self.fixes) }
    }

    /// 화면에 이미 반영한 `before`와 견주어 새로 고친 곳.
    pub fn added<'a>(&'a self, before: Option<&'a Said>) -> impl Iterator<Item = &'a Edit> {
        self.edits.iter().filter(move |edit| !before.is_some_and(|before| before.edits.contains(edit)))
    }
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
    /// 글을 쓸 수 없거나 끝까지 받지 못한 까닭. 온전히 받아쓴 글이면 `None`.
    pub note: Option<String>,
    /// 구간이 열린 시각(epoch ms).
    pub started_at: u64,
    /// 기록과 함께 둔 소리에서 이 구간이 시작하는 자리. 소리의 처음부터 잰다. 소리에 이 구간이 없으면 `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
    /// 단어 타임스탬프. 구하지 않았거나 구하지 못했으면 비어 있다.
    pub words: Vec<Word>,
    /// 다듬기 전의 글. 고친 곳이 없으면 `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<Said>,
    /// 사전의 단어로도 들린 말. 잘 들린 것부터 있다. 사용자가 고르면 바꾼다. 글에 없는 말이 있을 수 있다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub offers: Vec<Offer>,
    /// 이 구간을 전사한 언어의 코드. 모델이 언어를 정했거나 알 수 없으면 `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// 정렬 모델이 단어 타임스탬프를 구하는 중.
    pub aligning: bool,
    /// 이 구간에서 누가 언제 말했는지. 화자 구분을 쓰지 않았거나 구하지 못했으면 비어 있다.
    pub turns: Vec<SpeakerTurn>,
    /// 사용자가 화자를 바꾼 기록이면, 바꾸기 전에 모델이 구한 값. [`Self::turns`]에는 바꾼 것이 있다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heard: Option<Heard>,
    /// 화자 구분 모델이 화자를 구하는 중.
    pub labeling: bool,
    /// 기록을 다시 정리해 글이 달라졌으면, 정리하기 전의 글.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Box<Before>>,
}

/// 사용자가 화자를 바꾸기 전에 모델이 구한 값.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heard {
    pub turns: Vec<SpeakerTurn>,
    /// 말한 시간이 짧아도 숨기지 않을 화자.
    pub seen: Vec<i32>,
}

impl Segment {
    /// 저장할 모습. 사용자가 지운 글이 [`Self::offers`]에 남지 않게, 글에 없는 말은 뺀다.
    pub fn kept(&self) -> Cow<'_, Self> {
        let said = self.said.as_ref().map_or("", |said| &said.text);
        let there = |offer: &Offer| [&self.text, said].iter().any(|text| !offer.places(text).is_empty());
        if self.offers.iter().all(there) {
            return Cow::Borrowed(self);
        }
        let offers = self.offers.iter().filter(|offer| there(offer)).cloned().collect();
        Cow::Owned(Self { offers, ..self.clone() })
    }

    pub fn pending(&self) -> bool {
        matches!(self.state, SegmentState::Listening | SegmentState::Queued)
    }

    pub fn rtfx(&self) -> f64 {
        fmt::rtfx(self.audio_ms, self.wall_ms)
    }

    /// 전사한 결과 `written`을 적는다. 번호, 시각, 화자는 그대로 둔다.
    pub fn write(&mut self, written: Self) {
        let Self { state, note, text, words, said, language, audio_ms, wall_ms, offers, .. } = written;
        (self.state, self.note, self.language) = (state, note, language);
        (self.text, self.words, self.said, self.offers) = (text, words, said, offers);
        (self.audio_ms, self.wall_ms) = (audio_ms, wall_ms);
    }

    /// 모델이 되풀이에 빠졌거나 한도에 닿아 멈춘 글인지 여부. 온전해 보여도 뒤가 없거나 숫자가 틀릴 수 있다.
    pub fn cut_short(&self) -> bool {
        self.state == SegmentState::Done && self.note.is_some()
    }

    /// 모델이 구한 화자를 넣는다. 사용자가 바꾼 것은 [`Record::place`](crate::record::Record::place)가 다시 적용한다.
    pub fn hear(&mut self, turns: Vec<SpeakerTurn>) {
        (self.turns, self.heard) = (turns, None);
    }

    /// 모델이 구한 화자.
    pub fn heard(&self) -> &[SpeakerTurn] {
        self.heard.as_ref().map_or(&self.turns, |heard| &heard.turns)
    }

    /// 말한 그대로의 글.
    pub fn said(&self) -> &str {
        self.said.as_ref().map_or(&self.text, |said| &said.text)
    }

    /// 말한 그대로의 글을 쓰거나(`said`), 다시 다듬은 글을 쓴다. 고친 곳이 없으면 아무것도 하지 않는다.
    pub fn use_said(&mut self, said: bool) {
        let Some(original) = &mut self.said else { return };
        original.kept = said;
        self.show_said();
    }

    /// 말한 그대로의 글에서 바꿀 곳을 바꿔 보이는 글로 삼는다.
    pub(crate) fn show_said(&mut self) {
        let Some(said) = &self.said else { return };
        let changes = said.changes();
        self.text = refine::apply(&said.text, &changes);
        self.words = refine::follow(&said.text, &said.words, &changes);
    }

    /// 말한 그대로의 글에 맞춘 단어 타임스탬프.
    fn said_words(&self) -> &[Word] {
        self.said.as_ref().map_or(&self.words, |said| &said.words)
    }

    pub fn keeps_said(&self) -> bool {
        self.said.as_ref().is_some_and(|said| said.kept || said.plain)
    }

    /// 말한 그대로의 글에 맞춘 단어 타임스탬프를 넣는다.
    pub fn set_words(&mut self, words: Vec<Word>) {
        self.words = match &mut self.said {
            Some(said) => {
                said.words = words;
                refine::follow(&said.text, &said.words, &said.changes())
            }
            None => words,
        };
    }

    /// 말한 그대로의 글을 다듬은 글로 바꾼다.
    pub fn set_refined(&mut self, refined: Refined) {
        let Said { text, words, fixes, plain, .. } = self.take_said();
        let changed = !refined.edits.is_empty() || !fixes.is_empty() || plain;
        (self.text, self.words) = (refined.text, refined.words);
        if changed {
            let fixed = !fixes.is_empty();
            self.said = Some(Said { text, words, edits: refined.edits, fixes, plain, ..Said::default() });
            if fixed {
                self.show_said();
            }
        }
    }

    /// 글 전체를 보고 다듬은 글로 바꾼다.
    fn set_whole(&mut self, refined: Refined) {
        self.set_refined(refined);
        if let Some(said) = &mut self.said {
            said.whole = true;
        }
    }

    fn take_said(&mut self) -> Said {
        self.said.take().unwrap_or_else(|| Said {
            text: std::mem::take(&mut self.text),
            words: std::mem::take(&mut self.words),
            ..Said::default()
        })
    }
}

/// 이어진 글로 함께 볼 구간들.
struct Run {
    /// 구간의 목록에서의 자리.
    indices: Vec<usize>,
    /// 화자가 섞여 한 사람의 말로 볼 수 없는지 여부. 이런 구간은 혼자 있다.
    mixed: bool,
    /// 화자가 둘 이상인 기록인지 여부.
    talk: bool,
}

/// 전사를 마친 구간을 한 사람이 이어 말한 것끼리 묶는다. 사용자가 말한 그대로 쓰기로 한 구간은 뺀다.
///
/// 말한 그대로 쓰는 구간의 앞뒤도 함께 묶지 않는다. 그 구간에 있는 말 때문에 앞의 글이 바뀔 수 있다.
fn together(segments: &[Segment]) -> Vec<Run> {
    let cast = Cast::of(segments);
    // 화자가 여러 명인데 한 명으로 정할 수 없는 구간은 `None`.
    let speaker = |segment: &Segment| {
        let turns = cast.turns(&segment.turns);
        let first = turns.first().map(|turn| turn.speaker);
        first.filter(|&speaker| turns.iter().all(|turn| turn.speaker == speaker))
    };
    let mut runs: Vec<Run> = Vec::new();
    let mut last = None;
    for (index, segment) in segments.iter().enumerate().filter(|(_, s)| s.state == SegmentState::Done) {
        if segment.keeps_said() {
            last = None;
            continue;
        }
        let speaker = speaker(segment);
        let mixed = !cast.is_empty() && speaker.is_none();
        match runs.last_mut().filter(|_| !mixed && last == Some(speaker)) {
            Some(run) => run.indices.push(index),
            None => runs.push(Run { indices: vec![index], mixed, talk: !cast.is_empty() }),
        }
        last = (!mixed).then_some(speaker);
    }
    runs
}

/// 받아쓰기가 끝난 글 전체를 다듬는다. 구간마다 다듬은 결과는 버리고 말한 그대로의 글에서 다시 시작한다.
///
/// 한 사람이 이어 말한 구간끼리만 함께 본다. 남의 말을 받아 고친 것은 스스로 고친 말이 아니다.
pub fn refine_all(segments: &mut [Segment], rules: Rules) {
    together(segments).iter().for_each(|run| refine_run(segments, run, rules));
}

/// 말한 그대로의 글을 화자마다 나눈 것. 화자가 둘인데 낱말의 시각이 없어 나눌 수 없으면 비어 있다.
fn voices(segment: &Segment, cast: &Cast) -> Vec<SpeakerRun> {
    let turns = cast.turns(&segment.turns);
    let mixed = turns.iter().any(|turn| turn.speaker != turns[0].speaker);
    if mixed && segment.said_words().is_empty() {
        return Vec::new();
    }
    speaker::split(segment.said(), segment.said_words(), &turns)
}

/// `index`번째 구간의 바로 앞에서 다른 사람이 물었는지 여부.
fn was_asked(segments: &[Segment], index: usize, cast: &Cast) -> bool {
    let before = segments[..index].iter().rfind(|segment| segment.state == SegmentState::Done);
    before.is_some_and(|before| {
        // 앞 구간은 이미 다듬어 묻는 말의 끝에 물음표가 있다.
        let asks = before.text.trim_end().ends_with(['?', '？']);
        let last = || voices(before, cast).last().map(|run| run.speaker);
        let first = || voices(&segments[index], cast).first().map(|run| run.speaker);
        asks && last().zip(first()).is_some_and(|(last, first)| last != first)
    })
}

/// `index`번째 구간의 마지막 말을 한 사람이 다음 구간의 처음에도 말했으면, 이어 한 말과 쉰 시간, 이 구간에서 그 사람의 말이 시작하는 자리.
fn said_next(segments: &[Segment], index: usize, cast: &Cast) -> Option<(String, u64, usize)> {
    let segment = &segments[index];
    let next = segments[index + 1..].iter().find(|segment| segment.state == SegmentState::Done)?;
    if next.keeps_said() {
        return None;
    }
    let (last, first) = (voices(segment, cast).pop()?, voices(next, cast).into_iter().next()?);
    let from = segment.said().trim_end().strip_suffix(last.text.as_str())?.len();
    let silence = next.started_at.saturating_sub(segment.started_at + segment.audio_ms);
    (last.speaker == first.speaker).then_some((first.text, silence, from))
}

fn refine_run(segments: &mut [Segment], run: &Run, rules: Rules) {
    let piece = |&index: &usize| {
        let segment = &segments[index];
        Piece { text: segment.said(), words: segment.said_words(), language: segment.language.as_deref() }
    };
    let pieces: Vec<Piece> = run.indices.iter().map(piece).collect();
    let rules = if run.mixed { rules.for_segment() } else { rules };
    let span = |&index: &usize| {
        let Segment { started_at, audio_ms, .. } = segments[index];
        started_at..started_at + audio_ms
    };
    let spans: Vec<Range<u64>> = run.indices.iter().map(span).collect();
    let cast = Cast::of(&*segments);
    let asked: Vec<bool> = run.indices.iter().map(|&index| was_asked(segments, index, &cast)).collect();
    let next = run.indices.last().and_then(|&index| said_next(segments, index, &cast));
    let next = next.as_ref().map(|(text, silence, from)| Next { text, silence: *silence, from: *from });
    let around = Around { talk: run.talk, spans: &spans, asked: &asked, next };
    let refined = refine::refine_record(&pieces, around, rules);
    for (&index, refined) in run.indices.iter().zip(refined) {
        segments[index].set_whole(refined);
    }
}

/// `index`번째 구간에 말한 그대로의 글을 쓰거나(`said`) 다시 다듬은 글을 쓸 때 바뀌는 구간과 그 자리.
///
/// 이 구간에서 고친 말이 다른 구간의 글도 바꾸었을 수 있다. 이 구간을 함께 볼 때와 보지 않을 때의 결과를 견주어 달라지는
/// 구간만 바꾼다. 나머지는 규칙이 그 사이에 달라졌어도 그대로 둔다. 지금 끈 종류의 규칙도 앞서 이 글을 고치는 데 썼으면 쓴다.
pub fn switch_said(segments: &[Segment], index: usize, said: bool, rules: Rules) -> Vec<(usize, Segment)> {
    let mut target = segments[index].clone();
    if target.said.as_ref().is_none_or(|kept| kept.kept == said) {
        return Vec::new();
    }
    target.use_said(said);
    let mut with = segments.to_vec();
    with[index].use_said(false);
    let mut without = with.clone();
    without[index].use_said(true);
    let Some(run) = together(&with).into_iter().find(|run| run.indices.contains(&index)) else {
        return vec![(index, target)];
    };
    let edits = run.indices.iter().filter_map(|&index| segments[index].said.as_ref()).flat_map(|said| &said.edits);
    let rules = edits.fold(rules, |rules, edit| rules.with(edit.kind));
    refine_run(&mut with, &run, rules);
    for part in together(&without).iter().filter(|part| run.indices.contains(&part.indices[0])) {
        refine_run(&mut without, part, rules);
    }
    if !said && with[index].said.is_some() {
        target = with[index].clone();
    }
    let mut changed = vec![(index, target)];
    for &other in run.indices.iter().filter(|&&other| other != index && with[other] != without[other]) {
        changed.push((other, if said { without[other].clone() } else { with[other].clone() }));
    }
    changed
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
    /// 받지 못하고 기다리는 중이면 그 까닭.
    #[serde(default)]
    pub waiting: Option<Wait>,
}

impl Transfer {
    /// 앞으로 더 받을 크기.
    fn left(self) -> u64 {
        self.total_bytes.saturating_sub(self.done_bytes)
    }

    /// 지금의 빠르기로 다 받을 때까지 남은 시간(초). 받고 있지 않으면 `None`.
    pub fn seconds_left(self) -> Option<u64> {
        let going = self.bytes_per_sec > 0 && !self.verifying && self.waiting.is_none();
        going.then(|| self.left().div_ceil(self.bytes_per_sec))
    }

    /// 받은 비율(%).
    pub fn percent(self) -> u8 {
        (self.done_bytes * 100 / self.total_bytes.max(1)).min(100) as u8
    }
}

/// 파일을 받다가 기다리는 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Wait {
    /// 연결이 끊겼다.
    Connection,
    /// 데이터 요금이 들지 않는 연결에서 시작했는데 지금은 요금이 드는 연결만 있다.
    Free,
}

impl Wait {
    /// 진행 상황에 적는 글.
    pub fn text(self) -> &'static str {
        match self {
            Self::Connection => models::waits_for_connection(),
            Self::Free => models::waits_for_wifi(),
        }
    }
}

/// 기기에 받는 파일 하나의 상태.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileState {
    pub installed: bool,
    /// 기기에 있는 모델 파일의 크기. 언어 모델은 받은 뒤에 작은 파일로 바꾸므로 받은 크기와 다르다. 다른 파일이면 0이다.
    #[serde(default)]
    pub own_bytes: u64,
    /// 다른 파일로 만들었거나 끊겨서 쓸 수 없는 모델 파일의 크기.
    #[serde(default)]
    pub stray_bytes: u64,
    /// 언어 모델을 작은 파일로 바꾸려면 더 비워야 하는 공간. 바꿨거나 공간이 있으면 0이다.
    #[serde(default)]
    pub short_bytes: u64,
    /// 언어 모델의 파일이 상한 것으로 보이는지 여부.
    #[serde(default)]
    pub suspect: bool,
    /// 사용자가 지운 모델인지 여부. 직접 받기 전에는 권하지 않고, 다른 모델과 함께 받지도 않는다.
    #[serde(default)]
    pub dropped: bool,
    /// 받다 만 파일의 크기.
    pub partial_bytes: u64,
    /// 모델을 빨리 열려고 다시 놓아 저장한 가중치의 크기.
    #[serde(default)]
    pub packed_bytes: u64,
    pub transfer: Option<Transfer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelState {
    pub model: Model,
    pub file: FileState,
    /// 이 기기의 NPU에서 실행할 수 없는 모델이면 `None`.
    pub npu: Option<NpuState>,
}

/// 모델을 NPU에서 실행하는 데 필요한 것의 상태.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpuState {
    /// NPU용 encoder 파일.
    pub file: FileState,
    /// NPU용 파일을 둔 폴더의 크기. PC에서 변환해 넣은 것도 센다.
    #[serde(default)]
    pub stored_bytes: u64,
    /// NPU가 이 모델을 올바르게 실행하는지 확인한 결과. 아직 확인하지 않았으면 `None`.
    pub check: Option<DeviceCheck>,
}

impl ModelState {
    pub fn new(model: Model) -> Self {
        Self { model, file: FileState::default(), npu: model.npu(catalog::HEXAGON_V79).map(|_| NpuState::default()) }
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
    /// [`Record::me`](crate::record::Record::me).
    pub me: Option<i32>,
    /// [`Record::tape_ms`](crate::record::Record::tape_ms). 소리를 적고 있는 동안에는 이번에 적기 전의 길이다.
    pub tape_ms: u64,
    /// [`Record::ended`](crate::record::Record::ended).
    pub ended: Option<u64>,
}

/// 구간을 뺀 화면 상태.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub settings: Settings,
    /// 화면의 글을 적고 있는 언어. 바뀌면 화면을 다시 배치한다.
    pub locale: Locale,
    /// CPU 스레드 수로 고를 수 있는 최댓값.
    pub max_threads: usize,
    pub engine: Engine,
    /// 목록에 있는 모든 모델의 파일 상태.
    pub models: Vec<ModelState>,
    pub models_dir: String,
    /// 언어 모델의 상태.
    pub writer: writer::Status,
    pub keyboard: Setup,
    /// 시스템에서 고른 자동 완성 서비스의 이름. 읽을 수 없으면 `None`이다.
    pub autofill: Option<String>,
    /// 찍은 화면을 알아차릴 수 있게 사진을 모두 볼 수 있는지 여부.
    pub sees_images: bool,
    /// 녹음 권한이 있는지 여부.
    pub hears: bool,
    /// 처음 쓰는 사람에게 다음에 누를 것을 짚어 줄지 여부. 무엇을 짚을지는 [`crate::guide::Step`]이 정한다.
    pub guide: bool,
    /// 녹음을 끝낼지 묻고 있는 것.
    pub asks_end: Option<Question>,
    /// 뒷부분을 잘랐고 아직 되돌릴 수 있는 기록.
    pub trimmed: Option<u64>,
    /// 이 PC에서 처음 값으로 쓰는 단축키. 오른쪽 Alt가 한/영 키인 PC에서는 다르다.
    pub usual_keys: Keys,
    /// 음성 키보드의 자판이 배운 낱말이 있는지 여부.
    pub learned: bool,
    /// 이 기기의 NPU. 예: "Hexagon HTP v79". 쓸 수 있는 NPU가 없으면 `None`.
    pub npu: Option<String>,
    /// 이 기기의 NPU가 실행하는 Hexagon의 세대. NPU가 없거나 아직 찾지 않았으면 [`catalog::HEXAGON_V79`]다.
    pub hexagon: u32,
    /// NPU를 찾던 중 앱이 종료된 적이 있어 NPU를 쓰지 않는지 여부.
    pub npu_blocked: bool,
    /// 앱에서 받아쓰고 있거나 방금 받아쓴 기록. 앱을 연 뒤 받아쓴 적이 없으면 `None`.
    pub session: Option<Session>,
    pub recording: bool,
    /// 말은 마쳤고, 그동안 모은 음성이 모델이 열리기를 기다리는지 여부.
    pub held: bool,
    /// 마지막으로 마이크를 켠 쪽.
    pub by: Source,
    /// 듣기 시작한 시각(epoch ms). 첫 소리가 들어오면 그때로 고친다.
    pub recording_since: u64,
    /// 마이크를 켰지만 들리지 않는 까닭. 소리가 들리면 `None`.
    pub unheard: Option<Unheard>,
    /// 말하는 소리를 녹음 파일에 적는 중인지 여부.
    pub taping: bool,
    /// 듣고 있거나 멈춰 둔 소리.
    pub playing: Option<Playing>,
    /// 받아쓰고 있는 음성 파일.
    pub importing: Option<Importing>,
    /// 말을 마친 뒤 앱이 저절로 화자를 다시 나누고 있는 기록. 사용자가 시킨 것이 아니므로 알림에는 나오지 않는다.
    pub redividing: Option<u64>,
    /// 두는 기간이 "남기지 않음"일 때 다 받아쓴 음성 파일의 기록. 목록에 없으므로 이 번호로 다시 연다. 다음 파일을 고르면 없어진다.
    pub unkept: Option<u64>,
    /// 마이크 대신 샘플 음성을 넣는 중인지 여부.
    pub replaying: bool,
    /// 음성 모델마다 받아써 견주는 말. 견주는 화면을 나가면 `None`.
    pub comparison: Option<Comparison>,
    /// adb로 실행한 성능 측정이 진행 중인지 여부.
    pub benchmarking: bool,
    /// 전사를 기다리거나 전사 중인 구간 수.
    pub pending_finals: usize,
    /// 그 구간이 하나뿐이고, 처음 모델의 글을 보이며 다른 모델로 다시 받아쓰는 중인지 여부.
    pub rewriting: bool,
    /// 앱에서 말을 마친 받아쓰기에 전사나 단어 타임스탬프, 화자를 기다리는 구간이 남아 있는지 여부. 화면을 새 받아쓰기에 내준
    /// 것도 센다.
    pub finishing: bool,
    pub total_audio_ms: u64,
    pub total_wall_ms: u64,
    /// 앱 프로세스가 지금 쓰는 메모리(RSS). 구간을 전사한 뒤에 다시 잰다. 재기 전에는 0.
    pub memory_bytes: u64,
    /// 말이 끝난 구간을 다시 받아쓰는 모델의 상태.
    pub second: Second,
    /// 지난 실행이 남긴 기록을 아직 읽고 있는지 여부. 그동안에는 화면에 기록의 목록을 보내지 않는다.
    pub reading_records: bool,
}

/// 마이크를 켰지만 들리지 않는 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unheard {
    /// 마이크를 켰지만 첫 소리가 아직 들어오지 않았다. 이때 한 말은 잘리므로 듣는 중으로 보이지 않는다.
    Opening,
    /// [`Self::Opening`]이 눈에 띄게 길어졌다.
    Slow,
    /// 통화나 다른 앱이 마이크를 쓴다.
    Taken,
    /// 기기의 마이크 접근을 꺼 두었거나, 시스템이 이 앱에 마이크를 주지 않는다.
    Blocked,
}

impl Unheard {
    /// "듣는 중"과 파형의 자리에 적는 글. 곧 지나갈 것이면 비어 있다. 글이 잠깐 나왔다 사라지면 깜박여 보인다.
    pub fn text(self) -> &'static str {
        match self {
            Self::Opening => "",
            Self::Slow => models::microphone_opening(),
            Self::Taken => models::microphone_taken(),
            Self::Blocked => models::microphone_blocked(),
        }
    }
}

/// 말이 끝난 구간을 다시 받아쓰는 모델을 마지막으로 쓴 결과. 쓰지 못한 구간은 전사 모델의 글로 확정한다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Second {
    #[default]
    Closed,
    Ready,
    /// 마지막으로 쓰려 할 때 메모리가 모자라 열지 않았다. 다음에 다시 연다.
    Short,
    /// 다시 받아쓰는 데 너무 오래 걸려 더 쓰지 않는다.
    Slow,
    Failed,
}

impl Second {
    /// 설정의 줄에서 이름 아래에 적는 글. 알릴 것이 없으면 비어 있다.
    pub fn note(self) -> &'static str {
        match self {
            Self::Closed => "",
            Self::Ready => models::second_ready(),
            Self::Short => models::second_short(),
            Self::Slow => models::second_slow(),
            Self::Failed => models::second_failed(),
        }
    }
}

/// 자동 포맷을 켜 두어도 언어 모델로는 정리하지 못하는 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TidyNeed {
    /// 받아 둔 언어 모델이 없다. 하나라도 받으면 그것을 고르고, 고른 것을 지우면 남은 것을 고른다.
    Download,
    /// 언어 모델을 받고 있다. 받은 비율(%)이다.
    Downloading(u8),
    /// 언어 모델을 받다가 연결을 기다리며 멈췄다.
    Waiting,
}

impl TidyNeed {
    /// 설정의 줄에 적는, 해야 하는 일이나 하고 있는 일.
    pub fn label(self) -> String {
        match self {
            Self::Download => terms::download().to_owned(),
            Self::Downloading(percent) => format!("{percent}%"),
            Self::Waiting => models::waiting().to_owned(),
        }
    }
}

impl State {
    /// 지금 쓰는 단축키와 듣는 방법.
    pub fn shortcut(&self) -> (Keys, Way) {
        let keys = self.settings.shortcut.unwrap_or(self.usual_keys);
        (keys, if self.settings.hold && keys.can_hold() { Way::Hold } else { Way::Press })
    }

    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            locale: Locale::default(),
            max_threads: 1,
            usual_keys: Keys::RightAlt,
            engine: Engine::NoModel,
            models: catalog::every().map(ModelState::new).collect(),
            models_dir: String::new(),
            writer: writer::Status::default(),
            keyboard: Setup::default(),
            autofill: None,
            sees_images: false,
            hears: false,
            guide: false,
            asks_end: None,
            trimmed: None,
            learned: false,
            npu: None,
            hexagon: catalog::HEXAGON_V79,
            npu_blocked: false,
            session: None,
            recording: false,
            held: false,
            by: Source::App,
            recording_since: 0,
            unheard: None,
            taping: false,
            playing: None,
            importing: None,
            redividing: None,
            unkept: None,
            replaying: false,
            comparison: None,
            benchmarking: false,
            pending_finals: 0,
            rewriting: false,
            finishing: false,
            total_audio_ms: 0,
            total_wall_ms: 0,
            memory_bytes: 0,
            second: Second::default(),
            reading_records: false,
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

    /// 말이 끝난 구간을 다시 받아쓸 모델. 쓰지 않거나 쓸 수 없으면 `None`.
    pub fn second_model(&self) -> Option<Model> {
        match self.settings.second {
            Some(model) => {
                Some(model).filter(|&model| self.settings.model != model && self.model(model).file.installed)
            }
            None => self.most_accurate().filter(|_| self.settings.settles),
        }
    }

    /// 받아 둔 것 가운데 지금 쓰는 모델보다 정확한 것. 여럿이면 가장 정확한 것이고, 정확한 정도가 같으면 메모리를 덜 쓰는 것이다.
    pub fn most_accurate(&self) -> Option<Model> {
        let better = self.more_accurate().filter(|&model| self.model(model).file.installed);
        better.min_by(|a, b| a.error_rate.total_cmp(&b.error_rate).then(a.memory_bytes.cmp(&b.memory_bytes)))
    }

    /// 목록에서 지금 쓰는 모델보다 정확한 것. 정확한 정도를 재지 않은 모델은 잰 모델보다 정확하다고 보지 않는다.
    pub fn more_accurate(&self) -> impl Iterator<Item = Model> {
        let used = self.settings.model.error_rate;
        catalog::ALL.into_iter().filter(move |model| model.error_rate > 0.0 && (used <= 0.0 || model.error_rate < used))
    }

    /// 화자 구분을 켜 두었는데 모델이 없어 받으라고 할지 여부. 직접 지웠으면 권하지 않는다.
    pub fn suggests_diarizer(&self) -> bool {
        let file = self.model(catalog::DIARIZER).file;
        self.settings.diarize && !file.installed && !file.dropped
    }

    /// 받으라고 할 언어 모델. 받고 있는 것이 있으면 그것이고, 쓸 일이 없거나 직접 지웠으면 `None`이다.
    pub fn suggests_writer(&self) -> Option<Model> {
        self.tidy_need()?;
        let moving = catalog::WRITERS.into_iter().find(|&model| self.model(model).file.transfer.is_some());
        moving.or(Some(catalog::DEFAULT_WRITER).filter(|&model| !self.model(model).file.dropped))
    }

    /// 음성 키보드에서 말이 끝난 글을 언어 모델이 저절로 다듬는지 여부.
    pub fn tidies(&self) -> bool {
        self.settings.clean && self.tidy_need().is_none()
    }

    /// 자동 포맷을 켜 두어도 언어 모델로는 정리하지 못하는 까닭. 껐으면 `None`이다.
    pub fn tidy_need(&self) -> Option<TidyNeed> {
        if !self.settings.clean || self.writer_model().is_some() {
            return None;
        }
        let transfers = || catalog::WRITERS.iter().filter_map(|&model| self.model(model).file.transfer);
        // 하나라도 받고 있으면 멈춘 것이 아니다.
        let going = transfers().find(|transfer| transfer.waiting.is_none());
        Some(match going {
            Some(transfer) => TidyNeed::Downloading(transfer.percent()),
            None if transfers().next().is_some() => TidyNeed::Waiting,
            None => TidyNeed::Download,
        })
    }

    /// 고른 언어 모델. 기기에 없으면 `None`.
    pub fn writer_model(&self) -> Option<Model> {
        Some(self.settings.writer).filter(|&model| self.model(model).file.installed)
    }

    /// 이 모델이 쓰는 저장 공간. 받지 않은 모델이면 받을 파일의 크기다.
    pub fn stored_bytes(&self, model: Model) -> u64 {
        let file = &self.model(model).file;
        let own = if file.installed && file.own_bytes > 0 { file.own_bytes } else { model.size_bytes };
        own + file.packed_bytes
    }

    /// 이 모델이 쓰는 저장 공간을 적은 글. 받다 만 모델이면 받은 크기도 함께 적는다.
    pub fn storage_text(&self, model: Model) -> String {
        let file = &self.model(model).file;
        let whole = fmt::bytes(self.stored_bytes(model));
        if file.installed || file.partial_bytes == 0 {
            return whole;
        }
        format!("{} / {whole}", fmt::bytes(file.partial_bytes))
    }

    /// 모델을 지울지 물을 때 적는 글.
    pub fn delete_note(&self, model: Model) -> String {
        let own = fmt::bytes(self.stored_bytes(model));
        let Some((npu, bytes)) = self.npu_left_by(model) else {
            let again = fmt::bytes(model.size_bytes);
            let kept = self.npu_shared_by(model).map(|other| models::encoder_stays(&other.title()));
            return say::join(
                &[Some(models::delete_file(&own, &again)), kept].into_iter().flatten().collect::<Vec<_>>(),
            );
        };
        let again = fmt::bytes(model.size_bytes + npu.transfer_bytes());
        models::delete_file_and_encoder(&own, &fmt::bytes(bytes), &again)
    }

    /// 모델을 지우면 쓸 모델이 없어 함께 지울 NPU용 파일과 그 크기. 받는 중이면 지우지 않는다.
    pub fn npu_left_by(&self, model: Model) -> Option<(&'static NpuSpec, u64)> {
        let (npu, state) = (self.npu_of(model)?, self.model(model).npu.as_ref()?);
        let leaves = state.stored_bytes > 0 && state.file.transfer.is_none() && self.npu_user(model).is_none();
        leaves.then_some((npu, state.stored_bytes))
    }

    /// 모델을 지워도 남기는 NPU용 파일을 쓰는 다른 모델. 파일이 없거나 이 모델만 쓰면 `None`.
    fn npu_shared_by(&self, model: Model) -> Option<Model> {
        self.model(model).npu.as_ref().filter(|npu| npu.stored_bytes > 0)?;
        self.npu_user(model)
    }

    /// 같은 NPU용 파일을 쓰는, 기기에 있거나 받고 있는 다른 모델.
    fn npu_user(&self, model: Model) -> Option<Model> {
        let npu = self.npu_of(model)?;
        let uses = |other: &&ModelState| {
            let file = &other.file;
            other.model != model && self.npu_of(other.model) == Some(npu) && (file.installed || file.transfer.is_some())
        };
        self.models.iter().find(uses).map(|other| other.model)
    }

    /// 이 기기의 NPU에서 모델의 encoder를 실행하는 파일. 이 세대에 맞는 것이 없으면 `None`.
    pub fn npu_of(&self, model: Model) -> Option<&'static NpuSpec> {
        model.npu(self.hexagon)
    }

    /// 찾은 NPU의 세대에 맞춰 모델마다 쓸 파일을 바꾼다. 파일의 상태는 새로 읽어야 한다.
    pub fn use_hexagon(&mut self, hexagon: u32) {
        self.hexagon = hexagon;
        for entry in &mut self.models {
            entry.npu = entry.model.npu(hexagon).map(|_| NpuState::default());
        }
    }

    /// 기기에 있는 NPU용 encoder를 지우는 버튼 옆에 적는 글. 없거나 받는 중이면 `None`.
    pub fn npu_file_note(&self, model: Model) -> Option<String> {
        let NpuState { file, stored_bytes, check } = self.model(model).npu.as_ref()?;
        if !file.installed || file.transfer.is_some() {
            return None;
        }
        let note = if self.npu.is_none() {
            models::encoder_unused
        } else if check.as_ref().is_some_and(|check| !check.passed()) {
            models::encoder_failed
        } else {
            models::encoder_used
        };
        Some(note(&fmt::bytes(*stored_bytes)))
    }

    /// 모델의 NPU용 encoder를 지울지 물을 때 적는 글. 같은 파일을 NPU에서 쓰는 다른 모델이 있으면 함께 적는다.
    pub fn delete_npu_note(&self, model: Model) -> String {
        let bytes = self.model(model).npu.as_ref().map_or(0, |npu| npu.stored_bytes);
        let again = match self.npu_of(model).filter(|npu| npu.can_download()) {
            Some(npu) => models::encoder_again(&fmt::bytes(npu.transfer_bytes())),
            None => models::encoder_from_pc().to_owned(),
        };
        let shares = |other: &&ModelState| {
            other.model != model
                && self.npu_of(other.model) == self.npu_of(model)
                && other.file.installed
                && other.fits_npu()
        };
        let others = self.models.iter().filter(|_| self.npu.is_some()).filter(shares);
        let others: Vec<_> = others.map(|other| other.model.title()).collect();
        let mut sentences = vec![models::delete_encoder(&fmt::bytes(bytes)), again];
        if !others.is_empty() {
            sentences.push(models::also_on_cpu(&others.join(", ")));
        }
        say::join(&sentences)
    }

    /// 받고 있는 파일들이 앞으로 더 쓸 저장 공간.
    pub fn incoming_bytes(&self) -> u64 {
        let models = self.models.iter().filter_map(|entry| {
            // 언어 모델은 다 받은 뒤에 작은 파일로 바꾸므로 그 파일의 공간도 든다.
            Some(entry.file.transfer?.left() + entry.model.writer.map_or(0, |writer| writer.bundle_bytes))
        });
        let models = models.sum::<u64>();
        let mut seen = Vec::new();
        let npus = self.models.iter().filter_map(|entry| {
            let (npu, transfer) = (self.npu_of(entry.model)?, entry.npu.as_ref()?.file.transfer?);
            // 양자화 수준만 다른 모델은 같은 파일을 함께 쓴다.
            if seen.contains(&npu.dir_name) {
                return None;
            }
            seen.push(npu.dir_name);
            // 압축된 것은 다 받은 뒤에 풀므로 푼 파일의 공간도 든다.
            Some(transfer.left() + npu.unpacked_bytes())
        });
        models + npus.sum::<u64>()
    }

    /// 단어 타임스탬프에 필요한 정렬 모델이 기기에 없는지 여부.
    pub fn needs_aligner(&self) -> bool {
        self.ready().is_some_and(|ready| ready.words == WordSource::AlignerMissing)
            // 받아쓰는 동안에는 받은 뒤에도 바로 열지 않는다.
            && !self.model(catalog::ALIGNER).file.installed
    }

    /// 지울 수 있는 받다 만 파일의 크기. 받는 중이거나 없으면 `None`.
    pub fn part_bytes(&self, model: Model) -> Option<u64> {
        let entry = self.model(model);
        let files = [Some(entry.file), entry.npu.as_ref().map(|npu| npu.file)];
        if files.iter().flatten().any(|file| file.transfer.is_some()) {
            return None;
        }
        Some(files.iter().flatten().map(|file| file.partial_bytes + file.stray_bytes).sum()).filter(|&bytes| bytes > 0)
    }

    /// 언어 모델의 파일을 두고 사용자가 할 일이 있을 때 적는 글. 파일이 상한 것으로 보이거나, 공간이 모자라 작은 파일로 바꾸지 못하고 있을
    /// 때다.
    pub fn file_note(&self, model: Model) -> Option<String> {
        if self.model(model).file.suspect {
            return Some(models::writer_suspect().to_owned());
        }
        let short = self.model(model).file.short_bytes;
        let small = model.writer.filter(|_| short > 0)?.bundle_bytes;
        // 바꾼 파일이 받은 파일보다 조금 큰 모델도 있다.
        let shrinks = small < model.size_bytes;
        let (short, small) = (fmt::bytes(short), fmt::bytes(small));
        Some(if shrinks { models::room_to_shrink(&short, &small) } else { models::room_to_hurry(&short) })
    }

    /// 모델은 두고 지울 수 있는, 빨리 열기 위한 파일의 크기. 없거나 지금 전사에 쓰는 모델이면 `None`이다. 열려 있는 전사 모델은
    /// 지우면 다시 열면서 바로 다시 만든다. 언어 모델은 파일 하나로 쓰고 따로 남는 것은 작으므로 언제나 `None`이다.
    pub fn spare_bytes(&self, model: Model) -> Option<u64> {
        let aligning = || self.ready().is_some_and(|ready| ready.words == WordSource::Aligner);
        let kept = model.writer.is_some()
            || self.settings.model == model
            || self.second_model() == Some(model)
            || model.is_diarizer() && self.settings.diarize
            || model == catalog::ALIGNER && aligning();
        let file = &self.model(model).file;
        Some(file.packed_bytes).filter(|&bytes| bytes > 0 && file.installed && !kept)
    }

    /// 듣던 글을 버리기 전에 묻는 말. 제목과 설명이고, 마이크를 켠 뒤에 말한 글이 없으면 물을 것도 없다. `segments`는 받아쓰고 있는 기록의
    /// 모든 구간이다.
    pub fn discarding<'a>(
        &self,
        segments: impl IntoIterator<Item = &'a Segment>,
    ) -> Option<(&'static str, &'static str)> {
        let (new, old): (Vec<_>, Vec<_>) = segments
            .into_iter()
            .filter(|segment| !segment.text.is_empty())
            .partition(|segment| segment.started_at >= self.recording_since);
        (!new.is_empty()).then_some(match old.is_empty() {
            true => (models::discard_title(), ""),
            false => (models::discard_new_title(), models::discard_new_note()),
        })
    }

    /// 앱의 화면에서 받아쓰고 있는지 여부.
    pub fn dictating(&self) -> bool {
        self.recording && !self.typing()
    }

    /// 지금 받아쓰고 있거나 방금 받아쓴 글이 음성 키보드의 것인지 여부.
    pub fn typing(&self) -> bool {
        self.by == Source::Keyboard
    }

    /// 앱의 화면에서 받아쓴 글의 전사가 남아 있는지 여부.
    pub fn transcribing(&self) -> bool {
        self.owes_words() && !self.typing()
    }

    /// 말을 마친 음성에 아직 글로 옮기지 않은 것이 있는지 여부.
    pub fn owes_words(&self) -> bool {
        self.held || self.pending_finals > 0
    }

    /// 말을 마쳤지만 모델이 열리지 않아 받아쓰지 못하고 있는지 여부. 그동안에는 새로 듣지 못한다.
    pub fn waits_for_model(&self) -> bool {
        self.held && matches!(self.engine, Engine::Loading { .. })
    }

    /// 화면을 켜 두어야 하는 상태인지 여부. 글이 나오는 것을 보고 있거나, 화면이 켜진 조건에서 성능을 재고 있거나, 소리를 듣고 있다. 화면이
    /// 꺼지면 앱이 가려진 것이 되어 듣던 소리도 멈춘다.
    pub fn needs_screen(&self) -> bool {
        let comparing = self.comparison.as_ref().is_some_and(|comparison| !comparison.finished());
        let listening = self.playing.is_some_and(|playing| playing.since.is_some());
        self.recording || self.benchmarking || comparing || listening
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refine::Kind;
    use crate::settings::Change;

    /// 받아 둔 것 가운데 가장 정확한 것으로 확정한다. 지금 쓰는 모델보다 정확해야 한다.
    #[test]
    fn the_most_accurate_model_on_the_device_settles_the_text() {
        let by_id = |id| Model::transcriber_by_id(id).unwrap();
        let [nano, large, small, qwen, tiny] =
            ["nano-q8_0", "2b-q8_0", "2b-q4_k_m", "qwen3-asr-0.6b-q8_0", "tinyasr-ko"].map(by_id);
        let second = |used: Model, here: &[Model]| {
            let mut state = State::new(Settings { model: used, settles: true, ..Settings::default() });
            here.iter().for_each(|&model| state.model_mut(model).file.installed = true);
            state.second_model()
        };
        assert_eq!(second(nano, &[nano]), None);
        assert_eq!(second(nano, &[nano, qwen, tiny]), None);
        assert_eq!(second(nano, &[nano, large]), Some(large));
        // 정확한 정도가 같으면 메모리를 덜 쓰는 것이다.
        assert_eq!(second(nano, &[nano, large, small]), Some(small));
        assert_eq!(second(qwen, &[qwen, nano]), Some(nano));
        // 이미 가장 정확하다.
        assert_eq!(second(large, &[large, small, nano]), None);
        // 정확한 정도를 재지 않은 모델은 잰 모델로 확정한다.
        assert_eq!(second(tiny, &[tiny, nano]), Some(nano));

        let mut state = State::new(Settings { model: nano, settles: true, ..Settings::default() });
        for model in [nano, small] {
            state.model_mut(model).file.installed = true;
        }
        // 확정하는 데 쓰는 모델의 가중치는 지울 수 있는 것으로 보이지 않는다.
        state.model_mut(small).file.packed_bytes = 5;
        assert_eq!(state.spare_bytes(small), None);
        state.settings.settles = false;
        assert_eq!((state.spare_bytes(small), state.second_model()), (Some(5), None));
        // 자동 시험이 정한 모델은 덜 정확해도 쓴다.
        state.model_mut(qwen).file.installed = true;
        state.settings.apply(Change::Second(Some(qwen)));
        assert_eq!(state.second_model(), Some(qwen));
        state.settings.apply(Change::Second(None));
        assert_eq!(state.second_model(), None);
    }

    #[test]
    fn only_words_said_after_the_microphone_was_turned_on_are_asked_about() {
        let state = State { recording_since: 100, ..State::new(Settings::default()) };
        let said = |started_at, text: &str| Segment { started_at, text: text.to_owned(), ..Segment::default() };
        let title = |segments: &[Segment]| state.discarding(segments).map(|(title, _)| title);
        assert_eq!(title(&[]), None);
        assert_eq!(title(&[said(50, "앞서 한 말."), said(100, "")]), None);
        assert_eq!(title(&[said(100, "네.")]), Some("받아쓴 글을 버릴까요?"));
        assert_eq!(title(&[said(50, "앞서 한 말."), said(120, "네.")]), Some("이번에 말한 글을 버릴까요?"));
    }

    #[test]
    fn deleting_the_last_model_takes_its_npu_file_too() {
        let [model, other] = ["2b-q4_k_m", "2b-q8_0"].map(|id| Model::by_id(id).unwrap());
        let mut state = State::new(Settings::default());
        for model in [model, other] {
            let entry = state.model_mut(model);
            entry.file.installed = true;
            let npu = entry.npu.as_mut().unwrap();
            (npu.file.installed, npu.stored_bytes) = (true, 4_106_371_072);
        }
        // 다른 모델도 쓰면 남긴다.
        assert_eq!(state.npu_left_by(model), None);
        let kept = format!("NPU용 encoder는 {}도 쓰므로 남깁니다.", other.title());
        assert!(state.delete_note(model).ends_with(&kept), "{}", state.delete_note(model));
        state.model_mut(other).file.installed = false;
        assert_eq!(state.npu_left_by(model), state.npu_of(model).map(|npu| (npu, 4_106_371_072)));
        assert_eq!(
            state.delete_note(model),
            "파일 1.40 GB와 NPU용 encoder 4.11 GB를 기기에서 지웁니다. 다시 쓰려면 5.51 GB를 새로 받아야 합니다."
        );
        // 받고 있는 모델도 곧 쓴다.
        state.model_mut(other).file.transfer = Some(Transfer::default());
        assert_eq!(state.npu_left_by(model), None);
        state.model_mut(other).file.transfer = None;
        // NPU용 파일을 받는 중이면 지우지 않는다.
        state.model_mut(model).npu.as_mut().unwrap().file.transfer = Some(Transfer::default());
        assert_eq!(state.npu_left_by(model), None);
        // NPU용 파일이 없으면 모델만 적는다.
        *state.model_mut(model).npu.as_mut().unwrap() = NpuState::default();
        assert!(!state.delete_note(model).contains("NPU"));
    }

    #[test]
    fn each_device_uses_the_encoders_of_its_own_npu() {
        let nano = catalog::DEFAULT;
        let mut state = State::new(Settings::default());
        assert_eq!(state.npu_of(nano).unwrap().hexagon, catalog::HEXAGON_V79);
        state.model_mut(nano).npu.as_mut().unwrap().file.installed = true;
        state.use_hexagon(catalog::HEXAGON_V75);
        assert_eq!(state.npu_of(nano).unwrap().hexagon, catalog::HEXAGON_V75);
        assert!(!state.model(nano).fits_npu(), "the file belongs to another NPU");
        // 이 세대의 파일이 없는 모델은 NPU의 줄도 없다.
        let whisper = Model::by_id("whisper-large-v3-turbo-q8_0").unwrap();
        assert!(state.npu_of(whisper).is_none() && state.model(whisper).npu.is_none());
        // 맞는 파일이 하나도 없는 세대에서는 모두 CPU로 실행한다.
        state.use_hexagon(73);
        assert!(state.models.iter().all(|entry| entry.npu.is_none() && !entry.fits_npu()));
    }

    #[test]
    fn an_npu_file_can_be_deleted_whenever_it_is_there() {
        let shared = catalog::ALL.into_iter().filter(|model| {
            !model.npus.is_empty() && catalog::ALL.iter().filter(|other| other.npus == model.npus).count() == 2
        });
        let [model, other] = shared.take(2).collect::<Vec<_>>().try_into().unwrap();
        assert_eq!(model.npus, other.npus);
        let mut state = State::new(Settings::default());
        state.npu = Some("NPU".to_owned());
        assert_eq!(state.npu_file_note(model), None);
        for model in [model, other] {
            let entry = state.model_mut(model);
            entry.file.installed = true;
            let npu = entry.npu.as_mut().unwrap();
            (npu.file.installed, npu.stored_bytes) = (true, 500_000_000);
        }
        let also = format!("함께 CPU로 바뀌는 모델: {}.", other.title());
        assert_eq!(state.npu_file_note(model).unwrap(), "NPU로 실행합니다. 용량 500 MB");
        assert!(state.delete_npu_note(model).ends_with(&also), "{}", state.delete_npu_note(model));
        // 다른 모델이 기기에 없거나 이미 CPU로 실행하면 적지 않는다.
        state.model_mut(other).file.installed = false;
        assert!(!state.delete_npu_note(model).contains(&also));
        state.model_mut(other).file.installed = true;
        state.model_mut(model).npu.as_mut().unwrap().check = Some(DeviceCheck::failed("wrong"));
        assert_eq!(state.npu_file_note(model).unwrap(), "검증에 실패해 CPU로 실행합니다. 용량 500 MB");
        assert!(state.delete_npu_note(model).ends_with(&also));
        state.npu = None;
        assert_eq!(state.npu_file_note(model).unwrap(), "NPU를 쓰지 않아 CPU로 실행합니다. 용량 500 MB");
        assert!(!state.delete_npu_note(model).contains(&also));
    }

    #[test]
    fn what_was_said_is_tidied_with_any_chosen_model() {
        for model in catalog::WRITERS {
            let mut state = State::new(Settings { writer: model, ..Settings::default() });
            assert!(state.settings.clean && !state.tidies());
            assert_eq!(state.tidy_need().unwrap().label(), "받기");
            state.model_mut(model).file.installed = true;
            assert!(state.tidies() && state.tidy_need().is_none(), "{}", model.id);
            // 껐으면 받으라고 하지 않는다.
            state.settings.clean = false;
            assert!(!state.tidies() && state.tidy_need().is_none());
            state.model_mut(model).file.installed = false;
            assert!(!state.tidies() && state.tidy_need().is_none());
        }
    }

    #[test]
    fn a_language_model_on_its_way_shows_how_far_it_is() {
        let mut state = State::new(Settings::default());
        let transfer =
            |done_bytes, waiting| Some(Transfer { done_bytes, total_bytes: 1_000, waiting, ..Transfer::default() });
        let [_, first, second, _] = catalog::WRITERS;
        let label = |state: &State| state.tidy_need().unwrap().label();
        for (done, shown) in [(0, "0%"), (429, "42%"), (1_000, "100%")] {
            state.model_mut(second).file.transfer = transfer(done, None);
            assert_eq!(label(&state), shown);
        }
        state.model_mut(first).file.transfer = transfer(429, Some(Wait::Free));
        assert_eq!(label(&state), "100%");
        state.model_mut(second).file.transfer = None;
        for wait in [Wait::Free, Wait::Connection] {
            state.model_mut(first).file.transfer = transfer(429, Some(wait));
            assert_eq!(label(&state), "기다리는 중");
        }
        // 쓸 수 있는 모델이 있으면 다른 것을 받는 중인지 적지 않는다.
        state.model_mut(catalog::DEFAULT_WRITER).file.installed = true;
        assert_eq!(state.tidy_need(), None);
    }

    #[test]
    fn the_state_lists_every_model_and_survives_a_round_trip() {
        let mut state = State::new(Settings::default());
        assert_eq!(state.models.len(), catalog::every().count());
        assert_eq!(state.writer_model(), None);
        state.model_mut(catalog::DEFAULT_WRITER).file.installed = true;
        assert_eq!(state.writer_model(), Some(catalog::DEFAULT_WRITER));
        state.models[6].npu.as_mut().unwrap().file.transfer = Some(Transfer::default());
        state.engine = Engine::Loading { model: catalog::ALIGNER, checking: true };
        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<State>(&json).unwrap(), state);
    }

    #[test]
    fn a_file_left_halfway_is_shown_and_can_be_deleted_unless_it_is_moving() {
        let mut state = State::new(Settings::default());
        let model = Model::by_id("whisper-large-v3-turbo-q8_0").unwrap();
        let whole = fmt::bytes(model.size_bytes);
        assert_eq!((state.storage_text(model), state.part_bytes(model)), (whole.clone(), None));
        state.model_mut(model).file.partial_bytes = 88_000_000;
        assert_eq!(
            (state.storage_text(model), state.part_bytes(model)),
            (format!("88 MB / {whole}"), Some(88_000_000))
        );
        // NPU용 encoder를 받다 만 것도 함께 지운다. 어느 쪽이든 받고 있으면 지우지 않는다.
        state.model_mut(model).npu.as_mut().unwrap().file.partial_bytes = 12_000_000;
        assert_eq!(state.part_bytes(model), Some(100_000_000));
        state.model_mut(model).npu.as_mut().unwrap().file.transfer = Some(Transfer::default());
        assert_eq!(state.part_bytes(model), None);
    }

    #[test]
    fn everything_on_its_way_needs_space() {
        let mut state = State::new(Settings::default());
        assert_eq!(state.incoming_bytes(), 0);
        let transfer = |done_bytes, total_bytes| Some(Transfer { done_bytes, total_bytes, ..Transfer::default() });
        state.model_mut(catalog::DEFAULT).file.transfer = transfer(30, 100);
        assert_eq!(state.incoming_bytes(), 70);
        // 두 모델이 함께 쓰는 파일은 한 번만 센다.
        for id in ["2b-q8_0", "2b-q4_k_m"] {
            state.model_mut(Model::by_id(id).unwrap()).npu.as_mut().unwrap().file.transfer = transfer(0, 5);
        }
        assert_eq!(state.incoming_bytes(), 75);
        let whisper = Model::by_id("whisper-large-v3-turbo-q8_0").unwrap();
        state.model_mut(whisper).npu.as_mut().unwrap().file.transfer = transfer(10, 20);
        let unpacked = whisper.npus[0].unpacked_bytes();
        assert_eq!(state.incoming_bytes(), 85 + unpacked);
        state.model_mut(catalog::DEFAULT_WRITER).file.transfer = transfer(60, 100);
        let bundle = catalog::DEFAULT_WRITER.writer.unwrap().bundle_bytes;
        assert_eq!(state.incoming_bytes(), 125 + unpacked + bundle);
    }

    #[test]
    fn only_files_that_are_not_made_again_at_once_are_spare() {
        let mut state = State::new(Settings::default());
        let (used, other, writer) = (catalog::ALIGNER, catalog::ALL[3], state.settings.writer);
        for model in [used, other, writer, catalog::DIARIZER] {
            assert_eq!((state.stored_bytes(model), state.spare_bytes(model)), (model.size_bytes, None));
            let file = &mut state.model_mut(model).file;
            (file.installed, file.packed_bytes) = (true, 5);
            assert_eq!(state.stored_bytes(model), model.size_bytes + 5);
        }
        // 쓸 수 없는 파일은 받다 만 파일과 함께 지울 수 있다.
        state.model_mut(writer).file.stray_bytes = 7;
        assert_eq!((state.part_bytes(writer), state.file_note(writer)), (Some(7), None));
        state.model_mut(writer).file.short_bytes = 1_100_000_000;
        assert_eq!(
            state.file_note(writer).unwrap(),
            "저장 공간 1.10 GB를 더 비우면 이 모델이 2.63 GB로 줄고 여는 시간도 짧아집니다"
        );
        let bigger = catalog::WRITERS[1];
        state.model_mut(bigger).file.short_bytes = 361_000_000;
        assert_eq!(state.file_note(bigger).unwrap(), "저장 공간 361 MB를 더 비우면 이 모델을 여는 시간이 짧아집니다");
        state.model_mut(bigger).file.suspect = true;
        assert_eq!(state.file_note(bigger).unwrap(), models::writer_suspect());
        // 작은 파일로 바꾼 언어 모델은 그 크기를 센다.
        state.model_mut(writer).file.own_bytes = 100;
        assert_eq!(state.stored_bytes(writer), 105);
        let spare = |state: &State| [used, other, writer, catalog::DIARIZER].map(|model| state.spare_bytes(model));
        assert_eq!(spare(&state), [None, Some(5), None, None]);
        state.settings.diarize = false;
        state.settings.model = other;
        assert_eq!(spare(&state), [Some(5), None, None, Some(5)]);
        // 고른 모델 대신 단어 타임스탬프를 구하느라 열려 있다.
        state.engine = Engine::Ready(Ready {
            model: other,
            description: String::new(),
            device: Device::Cpu,
            load_ms: 0,
            threads: 1,
            supports_style: false,
            words: WordSource::Aligner,
        });
        assert_eq!(state.spare_bytes(used), None);
    }

    fn done(id: i32, text: &str, speaker: i32) -> Segment {
        let turns = vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 }];
        Segment { id, state: SegmentState::Done, text: text.to_owned(), turns, ..Segment::default() }
    }

    fn texts(segments: &[Segment]) -> Vec<&str> {
        segments.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn a_correction_reaches_the_segment_before_it() {
        let mut segments = [done(0, "내일 세 시에 만나요.", 1), done(1, "아니 네 시에 만나요.", 1)];
        for segment in &mut segments {
            let refined = refine::refine(&segment.text, &[], None, Rules::ALL.for_segment());
            segment.set_refined(refined);
        }
        assert_eq!(texts(&segments), ["내일 3시에 만나요.", "아니 4시에 만나요."]);
        let before = segments[0].said.clone();
        refine_all(&mut segments, Rules::ALL);
        assert_eq!(texts(&segments), ["내일", "4시에 만나요."]);
        let said = segments[0].said.as_ref().unwrap();
        assert!(said.whole && !before.as_ref().unwrap().whole);
        assert_eq!(said.added(before.as_ref()).map(|edit| edit.kind).collect::<Vec<_>>(), [Kind::Repair]);
        assert_eq!(segments[1].said(), "아니 네 시에 만나요.");
        // 여러 번 다듬어도 결과가 같고, 끄면 말한 그대로가 된다.
        let once = segments.clone();
        refine_all(&mut segments, Rules::ALL);
        assert_eq!(segments, once);
        refine_all(&mut segments, Rules::NONE);
        assert_eq!(texts(&segments), ["내일 세 시에 만나요.", "아니 네 시에 만나요."]);
        assert!(segments.iter().all(|s| s.said.is_none()));
    }

    #[test]
    fn a_segment_can_go_back_to_what_was_said() {
        let mut segments = [done(0, "내일 세 시에 만나요.", 1), done(1, "음, 아니 네 시에 만나요.", 1)];
        let word = |text: &str, start_ms| Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 };
        refine_all(&mut segments, Rules::ALL);
        segments[1].use_said(true);
        let words: Vec<Word> = segments[1].said().split(' ').zip(0..).map(|(text, i)| word(text, i * 100)).collect();
        segments[1].set_words(words.clone());
        assert_eq!((segments[1].text.as_str(), &segments[1].words), ("음, 아니 네 시에 만나요.", &words));
        // 전체를 다시 다듬어도 그대로이고, 이 구간 때문에 앞의 글이 바뀌지도 않는다.
        refine_all(&mut segments, Rules::ALL);
        assert_eq!(texts(&segments), ["내일 3시에 만나요.", "음, 아니 네 시에 만나요."]);
        let json = serde_json::to_string(&segments[1]).unwrap();
        assert_eq!(serde_json::from_str::<Segment>(&json).unwrap(), segments[1]);

        segments[1].use_said(false);
        refine_all(&mut segments, Rules::ALL);
        assert_eq!(texts(&segments), ["내일", "4시에 만나요."]);
        // 고친 곳이 없는 구간에는 되돌릴 것이 없다.
        let mut plain = done(2, "네.", 1);
        plain.use_said(true);
        assert_eq!(plain, done(2, "네.", 1));
    }

    #[test]
    fn a_value_said_again_can_go_back_to_what_was_said() {
        // 한 구간 안에서 고친 것
        let mut one = [done(0, "분리수거는 수요일이야. 아니 목요일.", 1)];
        refine_all(&mut one, Rules::ALL);
        assert_eq!(texts(&one), ["분리수거는 목요일이야."]);
        assert_eq!(one[0].said(), "분리수거는 수요일이야. 아니 목요일.");
        one[0].use_said(true);
        refine_all(&mut one, Rules::ALL);
        assert_eq!(texts(&one), ["분리수거는 수요일이야. 아니 목요일."]);
        // 두 구간에 걸친 것. 뒤의 구간을 말한 그대로 두면 앞의 구간도 돌아온다.
        let mut two = [done(0, "분리수거는 수요일이야.", 1), done(1, "아니 목요일.", 1)];
        refine_all(&mut two, Rules::ALL);
        assert_eq!(texts(&two), ["분리수거는 목요일이야.", ""]);
        two[1].use_said(true);
        refine_all(&mut two, Rules::ALL);
        assert_eq!(texts(&two), ["분리수거는 수요일이야.", "아니 목요일."]);
        // 다른 사람이 한 말은 고친 것이 아니다.
        let mut others = [done(0, "분리수거는 수요일이야.", 1), done(1, "아니 목요일.", 2)];
        refine_all(&mut others, Rules::ALL);
        assert_eq!(texts(&others), ["분리수거는 수요일이야.", "아니 목요일."]);
    }

    #[test]
    fn each_segment_keeps_the_language_it_was_spoken_in() {
        let spoken = |id, text, language: &str| Segment { language: Some(language.to_owned()), ..done(id, text, 1) };
        let mut segments = [spoken(0, "음, 네.", "ko"), spoken(1, "Eu tenho um carro.", "pt")];
        refine_all(&mut segments, Rules::ALL);
        assert_eq!(texts(&segments), ["네.", "Eu tenho um carro."]);
        // 예전 기록에는 언어가 없다.
        let mut old: Segment = serde_json::from_str(r#"{"id":0,"state":"done","text":"음, 네."}"#).unwrap();
        refine_all(std::slice::from_mut(&mut old), Rules::ALL);
        assert_eq!(old.text, "네.");
    }

    #[test]
    fn more_fillers_are_removed_when_several_people_talk() {
        let said = ["그 우리가 정한 거예요.", "거기에 뭐 이런 식으로 적어요."];
        let mut alone = [done(0, said[0], 1), done(1, said[1], 1)];
        refine_all(&mut alone, Rules::ALL);
        assert_eq!(texts(&alone), said);
        let mut many = [done(0, said[0], 1), done(1, said[1], 2)];
        refine_all(&mut many, Rules::ALL);
        assert_eq!(texts(&many), ["우리가 정한 거예요.", "거기에 이런 식으로 적어요."]);
        // 말한 그대로로 돌아갈 수 있다.
        for (index, segment) in switch_said(&many, 0, true, Rules::ALL) {
            many[index] = segment;
        }
        assert_eq!(texts(&many), [said[0], "거기에 이런 식으로 적어요."]);
        refine_all(&mut many, Rules { fillers: false, ..Rules::ALL });
        assert_eq!(texts(&many), said);
    }

    #[test]
    fn a_pause_does_not_break_a_sentence_of_one_speaker() {
        let at = |started_at, segment: Segment| Segment { started_at, audio_ms: 2_000, ..segment };
        let said = ["이번 행사는.", "시청 앞에서 합니다."];
        let mut segments = [at(0, done(0, said[0], 1)), at(2_500, done(1, said[1], 1))];
        refine_all(&mut segments, Rules::ALL);
        assert_eq!(texts(&segments), ["이번 행사는", said[1]]);
        for (index, segment) in switch_said(&segments, 0, true, Rules::ALL) {
            segments[index] = segment;
        }
        assert_eq!(texts(&segments), said);
        // 다른 사람이 말했거나 오래 쉬었으면 그대로 둔다.
        for (started_at, speaker) in [(2_500, 2), (5_000, 1)] {
            let mut segments = [at(0, done(0, said[0], 1)), at(started_at, done(1, said[1], speaker))];
            refine_all(&mut segments, Rules::ALL);
            assert_eq!(texts(&segments), said);
        }
    }

    /// 낱말마다 200 ms인 구간. `speakers`는 낱말마다 말한 사람이다.
    fn spoken(id: i32, started_at: u64, text: &str, speakers: &[i32]) -> Segment {
        let at = |i: usize| i as i64 * 200;
        let words = text.split(' ').enumerate().map(|(i, word)| Word {
            text: word.trim_matches(['.', '?', ',']).to_owned(),
            start_ms: at(i),
            end_ms: at(i + 1),
        });
        let turns = speakers.iter().enumerate();
        let turns = turns.map(|(i, &speaker)| SpeakerTurn { speaker, start_ms: at(i), end_ms: at(i + 1) }).collect();
        let audio_ms = at(speakers.len()) as u64;
        Segment { started_at, audio_ms, words: words.collect(), turns, ..done(id, text, 1) }
    }

    #[test]
    fn a_sentence_goes_on_past_a_segment_shared_by_two_speakers() {
        // 두 사람이 모두 대화에 남을 만큼 말한다.
        let talk = |first: Segment, second: Segment| {
            let long = [
                spoken(7, 60_000, "저는 어제 하루 종일 집에 있었어요.", &[1; 6]),
                spoken(8, 90_000, "저는 어제 하루 종일 밖에 있었어요.", &[2; 6]),
            ];
            let mut segments = [vec![first, second], long.to_vec()].concat();
            refine_all(&mut segments, Rules::ALL);
            [segments[0].text.clone(), segments[1].text.clone()]
        };
        let second = |speakers: &[i32]| spoken(1, 2_000, "시청 앞에서 합니다.", speakers);
        // 앞 구간의 끝과 뒤 구간의 처음이 같은 사람이다.
        let first = || spoken(0, 0, "알겠습니다. 이번 행사는.", &[1, 2, 2]);
        assert_eq!(talk(first(), second(&[2; 3])), ["알겠습니다. 이번 행사는", "시청 앞에서 합니다."]);
        assert_eq!(talk(first(), second(&[1; 3])), ["알겠습니다. 이번 행사는.", "시청 앞에서 합니다."]);
        // 앞사람의 물음에 짧게 답한 것이다.
        let answer = || spoken(0, 0, "누가 가요? 내일 회의에 제가.", &[1, 1, 2, 2, 2]);
        assert_eq!(talk(answer(), second(&[2; 3]))[0], "누가 가요? 내일 회의에 제가.");
    }

    #[test]
    fn another_speaker_does_not_correct_what_was_said() {
        let mut segments = [done(0, "내일 세 시에 만나요.", 1), done(1, "아니 네 시에 만나요.", 2)];
        refine_all(&mut segments, Rules::ALL);
        assert_eq!(texts(&segments), ["내일 3시에 만나요.", "아니 4시에 만나요."]);
    }

    #[test]
    fn word_times_found_later_follow_the_refined_text() {
        let mut segment = done(0, "음, 네.", 1);
        segment.set_refined(refine::refine("음, 네.", &[], None, Rules::ALL));
        let word = |text: &str, start_ms| Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 };
        segment.set_words(vec![word("음,", 0), word("네.", 100)]);
        assert_eq!(segment.words, [word("네.", 100)]);
        assert_eq!(segment.said.unwrap().words.len(), 2);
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
