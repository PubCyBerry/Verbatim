//! 받아쓰기 한 번의 수명. 시작하고, 이어 쓰고, 버리고, 지우고, 다 끝나면 기록으로 저장한다.
//!
//! 마이크를 켤 때마다 받아쓰기가 하나 생기고, 이어서 말하면 같은 받아쓰기에 붙는다. 구간은 그 구간을 말한 받아쓰기가 갖고 있고,
//! 화면은 앱에서 말한 가장 새 받아쓰기의 사본을 보여 준다. 앞선 받아쓰기의 전사가 끝나기 전에 새로 말하기 시작하면, 앞선
//! 받아쓰기는 화면 밖에서 마저 채운 뒤 저장한다. 음성 키보드의 받아쓰기는 따로 있어 화면에 보이는 글을 바꾸지 않는다.
//!
//! 구간과 받아쓰기를 바꾸는 일은 모두 `sessions`를 잡은 채로 한다. 여러 lock이 필요하면 `recording`, `engine`, `labeler`,
//! `sessions`, `taping`, `records`, `view`의 순서로 잡는다.

use std::{
    cell::{Cell, RefCell},
    io,
    ops::Range,
    sync::{MutexGuard, atomic::Ordering},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use verbatim_core::{
    alike,
    audio::samples_to_ms,
    catalog::Model,
    dictionary::{self, Entry},
    fix,
    habits::{Lent, Permit, own_words},
    import::{Origin, Step},
    ipc::Event,
    mishear::Offer,
    people::{Heard, with_guessed},
    record::{Keep, Record, Source},
    say,
    settings::Settings,
    speaker::{Cast, Word},
    spellings::{self, Spelling},
    state::{Segment, SegmentState, Session, refine_all, switch_said},
    tidy,
};
use verbatim_engine::{
    error,
    followup::{Finisher, Found},
    info,
};

use super::{
    Controller,
    editing::{Edited, put_segments},
    engine::Engine,
    playing::Ask,
    recognizing::Due,
    spawn,
};
use crate::{
    export,
    prefs::TOLD_TAPE,
    records::{Reader, Records},
    sent,
};

/// 지운 글과 소리를 되돌릴 수 있는 시간. 알림은 이보다 먼저 사라진다.
const UNDO: Duration = Duration::from_secs(60);

/// 받아쓰기가 끝난 글 전체를 다듬었는지 여부.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Refining {
    /// 마지막으로 다듬은 뒤에 글이 바뀌었다.
    Needed,
    /// 어느 스레드가 `sessions`를 놓고 이 번호로 다듬고 있다. 그 사이에 글이 바뀌면 `Needed`가 되고, 다른 스레드가 새 번호로
    /// 다시 다듬을 수 있다. 번호가 다른 결과는 버린다.
    Running(u64),
    Done,
}

/// 다듬을 기록의 사본과 [`Refining::Running`]의 번호.
struct Unrefined {
    record: Record,
    number: u64,
}

/// 받아쓰기 한 번.
pub(super) struct Dictation {
    /// 전사하지 못한 구간과 아직 전사하는 구간도 들어 있다.
    pub(super) record: Record,
    /// 마지막으로 마이크를 켠 뒤 처음 만든 구간의 번호.
    since: i32,
    /// 마지막으로 마이크를 켰을 때 기록의 소리에 들어 있던 샘플의 수. 이번에 말한 것을 버리면 여기까지만 남긴다.
    taped: u64,
    /// 기록하지 않는 입력란에서 말했거나 자동 시험이 만든 글은 저장하지 않는다.
    pub(super) saved: bool,
    /// 비밀번호처럼 남기면 안 되는 글인지 여부. 자동 시험이 만든 글은 시험이 끝난 뒤에 읽으므로 넣지 않는다.
    private: bool,
    /// 마지막으로 말한 것이 자동 시험이 넣은 음성인지 여부.
    replayed: bool,
    /// 모델을 열지 못해 들은 소리를 받아쓰지 못했는지 여부. 말소리가 있었는지 모르므로 글이 없어도 소리를 남긴다.
    unread: bool,
    /// 마이크가 켜져 있는지 여부.
    listening: bool,
    /// 버리려고 녹음이 끝나기를 기다리는 중인지 여부. 녹음이 끝날 때 저장하고 배우지 않게 한다.
    discarding: bool,
    /// 저장한 뒤에 바뀌었는지 여부.
    pub(super) changed: bool,
    /// 저장하지 못했음을 사용자에게 알렸는지 여부.
    pub(super) warned: bool,
    /// 이 번호부터의 구간은 아직 낱말을 배우지 않았다. 이어서 말하거나 이름을 붙여 다시 저장할 때 같은 글을 또 배우지 않게 한다.
    unlearned: i32,
    /// 이 글의 낱말을 배워도 된다는 표시.
    permit: Option<Permit>,
    pub(super) refining: Refining,
    looking: Looking,
    /// 화자마다 지금까지 들은 목소리.
    pub(super) heard: Heard,
    /// 말하는 동안 앱이 붙인 이름. 도중에 앱이 끝나면 남지 않도록 말을 마친 뒤에 기록으로 옮긴다.
    pub(super) guessed: Vec<(i32, String)>,
    /// 말을 마친 뒤 이름을 정하고 목소리에서 배웠는지 여부.
    pub(super) settled: bool,
    /// 음성 파일을 받아쓰는 중인지 여부. 받아쓴 구간의 사이에는 기다리는 구간이 없어도 아직 끝난 것이 아니다.
    reading: bool,
}

/// 음성 파일을 다 받아쓴 뒤 화자를 한꺼번에 구하는 일. 말하는 글은 구간마다 구하고, 말을 마친 뒤에
/// `redivide.rs`가 고친다.
#[derive(Default)]
struct Looking {
    /// 알리고 아직 받지 못한 결과의 수.
    asked: u32,
}

impl Looking {
    fn done(&self) -> bool {
        self.asked == 0
    }
}

impl Dictation {
    /// 이어서 말한 것만 버릴 때 앞서 받아쓰지 못한 소리가 있는지 여부.
    fn keeps_before(&self) -> bool {
        self.unread && self.taped > 0
    }

    /// 받아쓴 글이 없어도 소리를 남겨야 하는지 여부. 말소리가 없었으면 거짓이다.
    fn keeps_sound(&self) -> bool {
        self.unread || self.record.segments.iter().any(|s| s.state == SegmentState::Failed)
    }

    /// 듣고 있거나, 버리는 중이거나, 결과를 기다리는 구간이 있는지 여부.
    fn waiting(&self) -> bool {
        self.listening
            || self.discarding
            || self.reading
            || self.record.segments.iter().any(|s| s.pending() || s.labeling)
    }

    /// 저장하기 전에 할 일이 남았는지 여부.
    pub(super) fn busy(&self) -> bool {
        self.waiting() || !self.looking.done() || self.refining != Refining::Done
    }

    /// 글이 바뀌었다. 음성 키보드의 글은 입력란에 이미 넣은 글과 같아야 하므로 전체를 다듬지 않는다.
    fn touch(&mut self) {
        self.changed = true;
        if self.record.source == Source::App {
            self.refining = Refining::Needed;
        }
    }

    pub(super) fn session(&self) -> Session {
        let Record { id: record, source, ref names, tape_ms, ended, .. } = self.record;
        let names = with_guessed(names, &self.record.guessed_with(&self.guessed));
        Session { record, source, names, me: self.record.me(), tape_ms, ended }
    }

    /// 이 받아쓰기의 목소리에서 배워도 되는지 여부.
    pub(super) fn learns(&self) -> bool {
        self.saved && !self.replayed
    }

    /// 지운 뒤에 되돌릴 수 있게 전사를 마친 구간만 남긴다. 되돌릴 글이 없으면 `None`.
    fn restorable(mut self) -> Option<Self> {
        self.record.segments.retain(|s| s.state == SegmentState::Done);
        for segment in &mut self.record.segments {
            segment.labeling = false;
        }
        // 파일이 없는 글만 이것으로 되돌린다. 소리는 이미 지웠다.
        self.lose_tape();
        self.since = self.record.segments.last()?.id + 1;
        self.listening = false;
        self.looking = Looking::default();
        self.heard = Heard::default();
        if self.refining != Refining::Done {
            self.refining = Refining::Needed;
        }
        Some(self)
    }

    /// 기록의 소리가 없어졌다. 구간의 자리를 남겨 두면 나중에 새로 적은 소리의 다른 말을 가리킨다.
    fn lose_tape(&mut self) {
        self.record.tape_ms = 0;
        self.record.segments.iter_mut().for_each(|segment| segment.at_ms = None);
    }

    /// 전사를 마친 구간의 음성 길이와 걸린 시간의 합.
    fn totals(&self) -> (u64, u64) {
        let done = self.record.segments.iter().filter(|s| !s.pending());
        done.fold((0, 0), |(audio, wall), s| (audio + s.audio_ms, wall + s.wall_ms))
    }
}

/// 마지막에 고친 글. 구간의 자리와 구간이다.
pub(super) struct Fixed {
    record: u64,
    before: Vec<(usize, Segment)>,
    after: Vec<(usize, Segment)>,
    /// 함께 사전에 넣은 단어와, 넣기 전의 항목.
    listed: Option<(String, Option<Entry>)>,
    /// 사전의 단어로 바꾸자는 제안을 고른 것이면, 들은 말과 그 단어.
    offer: Option<(String, String)>,
}

/// 구간을 말한 받아쓰기.
pub struct Owner {
    pub record: u64,
    pub source: Source,
    /// 그 기록에서 이미 쓰고 있어 다른 사람에게 다시 줄 수 없는 화자 번호 가운데 가장 큰 것.
    pub speakers: i32,
    /// 구간을 전사하도록 요청한 언어.
    pub language: Option<String>,
}

/// [`Controller`]가 다루는 받아쓰기들.
#[derive(Default)]
pub struct Sessions {
    /// 앱의 화면에 보이는 받아쓰기.
    live: Option<Dictation>,
    /// 음성 키보드로 마지막에 말한 받아쓰기.
    typing: Option<Dictation>,
    /// 새 받아쓰기에 자리를 내준 뒤에도 전사나 저장이 남아 있는 받아쓰기.
    closing: Vec<Dictation>,
    /// 받아쓰고 있는 음성 파일. 두는 기간이 "저장 안 함"이면 다 받아쓴 뒤에도 다음 파일을 받아쓸 때까지 여기에만 있다.
    file: Option<Dictation>,
    /// 마지막에 지운 받아쓰기. 파일이 없어 [`Records`]가 되돌릴 수 없을 때만 있다. 남기지 않기로 한 글일 수 있으므로 새로 말하기
    /// 시작하거나, 앱이 가려지거나, [`UNDO`]가 지나면 버린다.
    trashed: Option<Dictation>,
    /// 마지막으로 만든 기록의 번호.
    last_id: u64,
    /// 마지막으로 글 전체를 다듬기 시작한 것의 번호.
    last_refining: u64,
    /// 지금까지 지운 수. 오래된 것을 비우는 스레드가 그 뒤에 지운 것까지 비우지 않게 한다.
    deletions: u64,
    /// 뒷부분을 잘랐고 아직 되돌릴 수 있는 기록과, 자른 차례.
    trimmed: Option<(u64, u64)>,
    /// 지금까지 자른 수.
    trims: u64,
}

impl Sessions {
    /// 앱이 끝나 받아쓰던 음성 파일을 잊은 것과 같게 한다.
    #[cfg(test)]
    pub fn lose_file(&mut self) {
        self.file = None;
    }

    #[cfg(test)]
    pub fn start_discarding(&mut self, source: Source) {
        self.latest(source).as_mut().expect("something was said").discarding = true;
    }

    /// 아직 메모리에 있는 기록.
    pub(super) fn find(&self, id: u64) -> Option<&Dictation> {
        self.all().find(|dictation| dictation.record.id == id)
    }

    pub(super) fn find_mut(&mut self, id: u64) -> Option<&mut Dictation> {
        self.all_mut().find(|dictation| dictation.record.id == id)
    }

    /// 앱의 화면에 보이는 받아쓰기인지 여부.
    pub(super) fn is_live(&self, id: u64) -> bool {
        self.live.as_ref().is_some_and(|live| live.record.id == id)
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &Dictation> {
        self.closing.iter().chain(&self.typing).chain(&self.live).chain(&self.file)
    }

    pub(super) fn all_mut(&mut self) -> impl Iterator<Item = &mut Dictation> {
        self.closing.iter_mut().chain(&mut self.typing).chain(&mut self.live).chain(&mut self.file)
    }

    /// 앱이나 음성 키보드로 마지막에 말한 받아쓰기.
    fn latest(&mut self, source: Source) -> &mut Option<Dictation> {
        match source {
            Source::App => &mut self.live,
            Source::Keyboard => &mut self.typing,
        }
    }

    /// 앱이나 음성 키보드로 마지막에 말한 기록의 번호.
    #[cfg(test)]
    pub fn record_of(&mut self, source: Source) -> Option<u64> {
        self.latest(source).as_ref().map(|latest| latest.record.id)
    }

    /// 전체를 다듬어야 하는 기록의 사본. 다듬은 뒤 [`put_refined`](Self::put_refined)에 넣는다. `clean`이 false이면 다듬지 않는다.
    fn take_unrefined(&mut self, clean: bool) -> Option<Unrefined> {
        self.last_refining += 1;
        let number = self.last_refining;
        let mut unrefined =
            self.all_mut().filter(|d| d.refining == Refining::Needed && !d.waiting() && d.looking.done());
        if clean {
            let dictation = unrefined.next()?;
            dictation.refining = Refining::Running(number);
            return Some(Unrefined { record: dictation.record.clone(), number });
        }
        unrefined.for_each(|d| d.refining = Refining::Done);
        None
    }

    /// 다듬은 글을 넣고 달라진 구간을 돌려준다. 그 사이에 글이 바뀌었거나 지운 기록이면 버린다.
    fn put_refined(&mut self, Unrefined { record, number }: Unrefined) -> Vec<Segment> {
        let Some(dictation) = self.all_mut().find(|d| d.refining == Refining::Running(number)) else {
            return Vec::new();
        };
        dictation.refining = Refining::Done;
        // 이어서 말하기 시작했으면 뒤에 구간이 더 있다.
        let mut changed = Vec::new();
        for (known, refined) in dictation.record.segments.iter_mut().zip(record.segments) {
            if *known != refined {
                *known = refined.clone();
                changed.push(refined);
            }
        }
        changed
    }

    /// 듣고 있거나 결과를 기다리거나 다듬고 있는 받아쓰기가 있는지 여부.
    pub fn busy(&self) -> bool {
        self.all().any(Dictation::busy)
    }

    /// 말을 마친 받아쓰기에 할 일이 남았는지 여부. 음성 파일은 모델이 열리기를 기다리므로 세지 않는다. 모델을 여는 쪽이 이것을 기다리면
    /// 서로 기다린다.
    pub fn owes(&self) -> bool {
        self.all().any(|d| !d.listening && !d.reading && d.busy())
    }
}

/// 지금의 epoch ms.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

impl Controller {
    /// 새 구간을 넣을 받아쓰기를 준비한다. `resume`이면 방금 받아쓴 기록에 잇는다.
    ///
    /// 저장하는 글과 저장하지 않는 글은 한 기록에 섞지 않는다. 두는 기간이 지난 기록에 이으면 새로 말한 글도
    /// 바로 지워지므로 새 기록을 만든다.
    pub(super) fn begin(&self, resume: bool, source: Source, saved: bool, first_segment: i32) {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        sessions.trashed = None;
        // 이어서 적을 기록이면 녹음을 먼저 잘라야 자리가 맞는다. 파일이 없는 글은 새 기록에 자리를 내주면 되돌릴 수 없다.
        if resume || keep == Keep::Never {
            self.settle_trim(&mut sessions);
        }
        self.taping.lock().unwrap().start();
        let fits = |live: &Dictation| {
            let expired = keep != Keep::Never && keep.expired(live.record.spoken_at(), now());
            // 자르지 못한 뒷부분이 남아 있으면 다음 실행이 그것을 자르면서 새로 적은 소리까지 자른다.
            resume && live.saved == saved && !expired && live.record.rest.is_none()
        };
        let latest = sessions.latest(source);
        // 다시 받아쓴 기록과 함께 쓰는 녹음의 뒤에 적으면 그 기록에도 들린다.
        let shares = |live: &Dictation| self.records.lock().unwrap().shares_tape(live.record.id);
        let shared = latest.as_ref().is_some_and(|latest| fits(latest) && shares(latest));
        if shared {
            self.view.notice(say::app::tape_shared());
        }
        if let Some(latest) = latest.as_mut().filter(|latest| !shared && fits(latest)) {
            (latest.since, latest.listening, latest.settled) = (first_segment, true, false);
            latest.replayed = self.view.read(|s| s.replaying);
            latest.taped = self.records.lock().unwrap().tape_samples(latest.record.id);
            latest.record.tape_ms = samples_to_ms(latest.taped as usize);
            if latest.record.tape_ms == 0 {
                latest.lose_tape();
            }
            self.aim_tape(latest);
        } else {
            let previous = latest.take();
            sessions.closing.extend(previous);
            self.open(&mut sessions, source, saved, first_segment, Vec::new());
        }
        self.view.update(|s| s.by = source);
        self.save_finished(&mut sessions);
        self.expire(&sessions);
        drop(sessions);
        // 이어서 말하면 아직 끝나지 않은 것이다.
        self.mark_ended(None);
    }

    /// 마이크가 켜진 새 받아쓰기를 만든다.
    fn open(&self, sessions: &mut Sessions, source: Source, saved: bool, since: i32, segments: Vec<Segment>) {
        self.number(sessions);
        let untaped = source == Source::App && !self.view.read(|s| s.settings.tape);
        let record = Record { id: sessions.last_id, source, segments, untaped, ..Record::default() };
        let replayed = self.view.read(|s| s.replaying);
        let private = source == Source::Keyboard && !saved && !replayed;
        let latest = Dictation {
            record,
            since,
            taped: 0,
            saved,
            private,
            replayed,
            unread: false,
            listening: true,
            discarding: false,
            changed: false,
            warned: false,
            unlearned: 0,
            // 음성 키보드는 입력란의 종류를 본 뒤에 거둔다.
            permit: saved.then(Permit::said_in_app),
            refining: Refining::Done,
            looking: Looking::default(),
            heard: Heard::default(),
            guessed: Vec::new(),
            settled: false,
            reading: false,
        };
        self.aim_tape(&latest);
        *sessions.latest(source) = Some(latest);
        self.show(sessions, source);
    }

    /// 방금 시작한 받아쓰기에서 낱말을 배우지 않게 한다. 기록에는 남긴다.
    pub(super) fn teach_nothing(&self, source: Source) {
        if let Some(latest) = self.sessions.lock().unwrap().latest(source) {
            latest.permit = None;
        }
    }

    /// 지금부터 말하는 소리를 이 받아쓰기의 기록에 적는다. 앱에서 말하지 않았거나 저장하지 않는 받아쓰기이면 적지 않는다.
    fn aim_tape(&self, dictation: &Dictation) {
        let replaying = self.view.read(|s| s.replaying);
        let taped = dictation.record.source == Source::App && dictation.saved && !replaying;
        self.taping.lock().unwrap().aim(taped.then_some(dictation.record.id));
    }

    /// 화면에 보이는 받아쓰기의 소리의 길이가 달라졌으면 알린다. 듣는 동안에는 이번에 적기 전의 길이로 둔다.
    ///
    /// 적기를 마쳤다는 것도 함께 알린다. 나눠서 알리면 그 사이에 화면에서 소리의 줄이 없어졌다가 다시 나온다.
    fn show_tape(&self, sessions: &mut Sessions) {
        let ended = !sessions.all().any(|d| d.listening);
        let live = sessions.live.as_mut().filter(|live| !live.listening);
        let session = live.and_then(|live| {
            // 말소리가 없었으면 곧 지울 소리다.
            let empty = live.record.segments.is_empty() && !live.keeps_sound();
            let tape_ms = self.records.lock().unwrap().tape_ms(live.record.id);
            let tape_ms = if empty { 0 } else { live.record.heard_ms(tape_ms) };
            let before = std::mem::replace(&mut live.record.tape_ms, tape_ms);
            (before != tape_ms).then(|| live.session())
        });
        self.view.update(|s| {
            s.taping &= !ended;
            if session.is_some() {
                s.session = session;
            }
        });
    }

    /// 모델을 열지 못해 듣던 것을 받아쓰지 못했다. 저장하던 소리가 있으면 남기고, 까닭에 그것을 덧붙인다.
    pub(super) fn leave_unread(&self, reason: String) -> String {
        let mut sessions = self.sessions.lock().unwrap();
        let listening = sessions.all_mut().find(|d| d.listening);
        let taped = listening.filter(|d| self.taping.lock().unwrap().since(d.record.id).is_some());
        let Some(dictation) = taped else { return reason };
        dictation.unread = true;
        say::app::tape_kept_too(&reason)
    }

    /// 마이크를 켠 뒤로 글이 하나도 없는 채로 끝난 까닭에, 녹음도 남지 않으면 그것을 덧붙인다.
    pub(super) fn with_lost_tape(&self, reason: String) -> String {
        let sessions = self.sessions.lock().unwrap();
        let listening = sessions.all().find(|d| d.listening);
        let empty = listening.filter(|d| d.record.segments.is_empty() && !d.unread).map(|d| d.record.id);
        let lost = empty.is_some_and(|id| self.taping.lock().unwrap().since(id).is_some());
        if lost { say::app::tape_lost_too(&reason) } else { reason }
    }

    /// 마지막에 말한 받아쓰기가 바뀌었음을 화면이나 음성 키보드에 알린다.
    pub(super) fn show(&self, sessions: &mut Sessions, source: Source) {
        let latest = sessions.latest(source).as_ref();
        let segments = latest.map(|latest| latest.record.segments.clone()).unwrap_or_default();
        if source == Source::Keyboard {
            return self.view.set_typed(segments);
        }
        self.view.set_segments(segments);
        self.view.update(|s| {
            s.session = latest.map(Dictation::session);
            (s.total_audio_ms, s.total_wall_ms) = latest.map(Dictation::totals).unwrap_or_default();
        });
    }

    /// 마이크가 꺼지고 마지막 구간까지 전사 대기열에 들어갔다.
    pub(super) fn end(&self) {
        let diarize = self.view.read(|s| s.settings.diarize && s.settings.keep != Keep::Never);
        let mut sessions = self.sessions.lock().unwrap();
        let taped = self.stop_taping();
        for dictation in sessions.all_mut() {
            dictation.listening = false;
            // 말이 없었으면 바뀐 구간이 없다. 저장을 거쳐야 그 소리가 지워진다.
            if taped == Some(dictation.record.id) {
                dictation.changed = true;
                dictation.record.owed = diarize.then_some(0);
            }
        }
        self.show_tape(&mut sessions);
        self.finish(sessions);
    }

    /// 마이크가 켜져 있는지 여부.
    pub(super) fn listening(&self) -> bool {
        self.sessions.lock().unwrap().all().any(|d| d.listening)
    }

    /// 지금 듣는 것을 버리는 중인지 여부.
    pub(super) fn discarding(&self) -> bool {
        self.sessions.lock().unwrap().all().any(|d| d.listening && d.discarding)
    }

    /// `at`은 구간의 첫 샘플이 마이크를 켠 뒤 들은 소리에서 있는 자리다.
    pub(super) fn start_segment(&self, id: i32, at: u64) {
        let mut sessions = self.sessions.lock().unwrap();
        let Some(dictation) = sessions.all_mut().find(|d| d.listening) else { return };
        let at_ms = self.taping.lock().unwrap().place(dictation.record.id, at);
        let segment = Segment { id, started_at: now(), at_ms, ..Segment::default() };
        if dictation.record.source == Source::Keyboard {
            self.echo.lock().unwrap().begin(id, at);
        }
        dictation.record.segments.push(segment.clone());
        match dictation.record.source {
            Source::App => self.view.add_segment(segment),
            Source::Keyboard => self.view.type_segment(segment),
        }
    }

    /// 말소리가 아니어서 구간을 없앤다.
    pub(super) fn drop_segment(&self, id: i32) {
        let mut sessions = self.sessions.lock().unwrap();
        sessions.all_mut().for_each(|d| d.record.segments.retain(|s| s.id != id));
        self.view.drop_segment(id);
        self.view.drop_typed(id);
        self.finish(sessions);
    }

    /// 이 구간을 말한 받아쓰기. 버리거나 지운 구간이면 `None`.
    pub(super) fn owner(&self, id: i32) -> Option<Owner> {
        let sessions = self.sessions.lock().unwrap();
        let find = |d: &Dictation| d.record.segments.iter().rposition(|s| s.id == id);
        let (Record { id: record, source, segments, .. }, index) =
            sessions.all().find_map(|d| Some((&d.record, find(d)?)))?;
        // 화자가 한 명이면 번호를 다시 매겨도 같은 사람으로 본다. 그러지 않으면 혼자 말한 글에 화자가 두 명으로 나온다.
        // 사용자가 화자를 바꾼 기록에서도 모델이 매긴 번호로 센다. 합친 번호를 새 사람에게 주면 그 사람까지 합쳐진다.
        let several = !Cast::heard(segments).is_empty();
        let highest = segments.iter().flat_map(Segment::heard).map(|turn| turn.speaker).max();
        let (speakers, language) = (highest.filter(|_| several).unwrap_or(0), segments[index].language.clone());
        Some(Owner { record: *record, source: *source, speakers, language })
    }

    /// 사용자가 고친 구간이면 고친 말을 말한 그대로의 글에 넣은 것.
    pub(super) fn fixed_text(&self, id: i32) -> Option<(String, Vec<Word>)> {
        let sessions = self.sessions.lock().unwrap();
        let find = |d: &Dictation| d.record.segments.iter().rfind(|s| s.id == id).map(fix::spoken);
        sessions.all().find_map(find)?
    }

    /// 구간을 바꾼다. 버리거나 지운 구간이면 아무것도 하지 않는다.
    pub(super) fn edit(&self, id: i32, edit: impl FnOnce(&mut Segment)) {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        let id_of = |dictation: &Option<Dictation>| dictation.as_ref().map(|d| d.record.id);
        let (live, typing) = (id_of(&sessions.live), id_of(&sessions.typing));
        let owner = sessions.all_mut().find_map(|dictation| {
            let index = dictation.record.segments.iter().rposition(|s| s.id == id)?;
            Some((dictation, index))
        });
        let Some((dictation, index)) = owner else { return };
        edit(&mut dictation.record.segments[index]);
        dictation.record.place(index);
        dictation.touch();
        let segment = dictation.record.segments[index].clone();
        // 더 할 일이 없는 받아쓰기는 바로 아래에서 전체를 저장한다.
        let writes = dictation.saved && !dictation.discarding && dictation.busy();
        if writes && !segment.pending() && keep != Keep::Never {
            let written = self.records.lock().unwrap().append(&dictation.record, &segment);
            written.unwrap_or_else(|e| self.warn(dictation, &e));
        }
        if typing == Some(dictation.record.id) {
            self.view.type_segment(segment);
        } else if live == Some(dictation.record.id) {
            let totals = dictation.totals();
            let done = !segment.pending();
            self.view.edit_segment(id, |s| *s = segment);
            if done {
                self.view.update(|s| (s.total_audio_ms, s.total_wall_ms) = totals);
            }
        } else if dictation.record.file.is_some() {
            self.view.answer(Event::Written { record: dictation.record.id, segments: vec![segment] });
        }
        self.finish(sessions);
    }

    /// 다시 받아쓰는 동안 앱이 종료되어도 처음 글은 기록에 남게 한다. 구간은 아직 확정하지 않는다.
    pub(super) fn keep_first(&self, id: i32, write: impl FnOnce(&mut Segment)) {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        let find = |d: &&mut Dictation| d.record.segments.iter().any(|s| s.id == id);
        let Some(dictation) = sessions.all_mut().find(find) else { return };
        let segment = dictation.record.segments.iter().find(|s| s.id == id && s.pending());
        let Some(mut segment) = segment.filter(|_| dictation.saved && keep != Keep::Never).cloned() else { return };
        write(&mut segment);
        let written = self.records.lock().unwrap().append(&dictation.record, &segment);
        written.unwrap_or_else(|e| self.warn(dictation, &e));
    }

    /// 음성 파일 `record`에서 한꺼번에 구한 화자를 넣는다. 기다리지 않기로 했으면 버린다.
    pub(super) fn on_sound_speakers(&self, record: u64, found: Found) {
        let mut sessions = self.sessions.lock().unwrap();
        let Some(dictation) = sessions.all_mut().find(|d| d.record.id == record) else { return };
        dictation.looking.asked = dictation.looking.asked.saturating_sub(1);
        if dictation.looking.done() && dictation.record.look_again(found) {
            info!("Verbatim", "speakers found in the whole sound");
            if let Some(from) = dictation.record.file.as_ref().and_then(|file| file.again)
                && let Some(old) = self.records.lock().unwrap().load(from)
            {
                dictation.record.take_names(&old);
            }
            dictation.touch();
        }
        self.finish(sessions);
    }

    /// 화자 구분 모델을 닫아 결과가 오지 않을 구간을 더 기다리지 않는다.
    pub(super) fn stop_labeling(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        // 음성 파일의 화자는 따로 연 모델이 구한다.
        for dictation in sessions.all_mut().filter(|d| d.record.file.is_none()) {
            let mut stopped = false;
            for segment in dictation.record.segments.iter_mut().filter(|s| s.labeling) {
                segment.labeling = false;
                stopped = true;
            }
            if stopped {
                dictation.touch();
            }
        }
        self.view.edit_segments(|s| s.labeling = false);
        self.finish(sessions);
    }

    /// 받아쓰기와 전사가 모두 끝난 글을 다듬고 저장한다.
    ///
    /// 긴 글을 다듬는 데는 시간이 걸리므로 그동안 `sessions`를 놓는다. 화면을 여는 메인 스레드도 이 lock을 기다린다.
    pub(super) fn finish<'a>(&'a self, mut sessions: MutexGuard<'a, Sessions>) {
        loop {
            let settings = self.view.settings();
            let Some(mut unrefined) = sessions.take_unrefined(settings.clean) else { break };
            drop(sessions);
            refine(&mut unrefined.record, &settings);
            sessions = self.sessions.lock().unwrap();
            let live = sessions.live.as_ref().is_some_and(|live| live.record.id == unrefined.record.id);
            for segment in sessions.put_refined(unrefined) {
                if live {
                    self.view.edit_segment(segment.id, |s| *s = segment);
                }
            }
        }
        self.save_finished(&mut sessions);
    }

    /// 할 일이 모두 끝난 기록을 저장한다. 저장하지 못한 기록은 두었다가 다음에 다시 저장한다.
    fn save_finished(&self, sessions: &mut Sessions) {
        let keep = self.view.settings().keep;
        let (mut listed, mut silenced, mut named) = (false, false, false);
        let live = sessions.live.as_ref().map(|live| live.record.id);
        for dictation in sessions.all_mut().filter(|d| d.changed && !d.busy()) {
            if !dictation.saved {
                dictation.changed = false;
                continue;
            }
            if dictation.record.file.is_some() {
                listed |= self.save_file(dictation, keep);
                continue;
            }
            self.settle_people(dictation, keep);
            named |= live == Some(dictation.record.id);
            let mut record = dictation.record.clone();
            record.segments.retain(|s| s.state == SegmentState::Done);
            let mut records = self.records.lock().unwrap();
            let had_tape = records.tape_ms(record.id) > 0;
            let sound_only = record.segments.is_empty() && had_tape && dictation.keeps_sound();
            let written = match keep {
                Keep::Never => records.count(&record),
                _ if sound_only => records.save_sound_only(&record),
                _ => records.save(&record),
            };
            let has_tape = records.tape_ms(record.id) > 0;
            drop(records);
            match written {
                Ok(()) => {
                    silenced |= had_tape && !has_tape;
                    if sound_only && has_tape && !dictation.unread {
                        self.view.notice(say::app::tape_kept_too(say::app::words_failed()));
                    }
                    if has_tape && self.prefs.is_first(TOLD_TAPE) {
                        self.view.notice(say::app::tape_saved());
                    }
                    (dictation.changed, dictation.warned, listed) = (false, false, true);
                    // 화자가 여럿이고 누가 사용자인지 모르면 배우지 않고 둔다. "나로 표시"를 켜면 그때 배운다.
                    if let Some((permit, words)) = dictation.permit.zip(own_words(&record)) {
                        for segment in words.into_iter().filter(|s| s.id >= dictation.unlearned) {
                            self.learned.memory.hear(&permit, record.source, record.id, &segment.text);
                        }
                        let last = record.segments.iter().map(|s| s.id).max();
                        dictation.unlearned = last.map_or(0, |id| id + 1).max(dictation.unlearned);
                    }
                }
                Err(e) => self.warn(dictation, &e),
            }
        }
        if let Some(live) = sessions.live.as_ref().filter(|_| named) {
            let session = live.session();
            if self.view.read(|s| s.session.as_ref() != Some(&session)) {
                self.view.update(|s| s.session = Some(session));
            }
        }
        sessions.closing.retain(|d| d.changed || d.busy());
        // 저장한 음성 파일은 기록 파일에서 읽는다.
        sessions.file.take_if(|d| !d.changed && !d.busy() && keep != Keep::Never);
        // 남기면 안 되는 글은 입력란에 다 적은 뒤 메모리에서도 지운다.
        let forgotten = |d: &Dictation| d.private && !d.busy() && !d.record.segments.is_empty();
        if sessions.typing.take_if(|d| forgotten(d)).is_some() {
            self.show(sessions, Source::Keyboard);
        }
        self.show_tape(sessions);
        if silenced {
            self.drop_copies();
        }
        if listed {
            self.show_records();
            self.save_learned();
        }
        self.report_left(sessions);
    }

    /// 다 받아쓴 음성 파일의 기록을 저장한다. 목록에 넣었으면 true.
    ///
    /// 다른 사람의 말일 수 있으므로 사용량에 더하지 않고 낱말도 배우지 않는다.
    fn save_file(&self, dictation: &mut Dictation, keep: Keep) -> bool {
        let mut record = dictation.record.clone();
        record.segments.retain(|s| s.state == SegmentState::Done);
        let kept = keep != Keep::Never;
        // 다 채운 기록은 처음부터 받아쓴 것과 같다. 앱에서 한 말이면 사용량에도 더한다.
        let mut filled = record.is_filled() && record.file.as_ref().is_some_and(|file| file.done);
        if filled {
            record.file.iter_mut().for_each(|file| file.again = None);
            filled = record.file.take_if(|file| file.name.is_empty()).is_some();
        }
        let mut records = self.records.lock().unwrap();
        let saved = if filled && kept { records.save(&record) } else { records.save_file(&record, kept) };
        (record.tape_ms, dictation.record.tape_ms) = (records.tape_ms(record.id), records.tape_ms(record.id));
        drop(records);
        if let Err(e) = saved {
            self.warn(dictation, &e);
            return false;
        }
        (dictation.changed, dictation.warned) = (false, false);
        let unkept = (!kept && !record.segments.is_empty()).then_some(record.id);
        if self.view.read(|s| s.unkept != unkept) {
            self.view.update(|s| s.unkept = unkept);
        }
        if kept && !std::mem::replace(&mut dictation.settled, true) {
            self.owe_hearing(Due::Names(record.id));
        }
        self.view.answer(Event::Record(Box::new(record.for_screen())));
        kept
    }

    /// 앞으로 만들 기록의 번호를 정한다.
    pub(super) fn reserve_record(&self) -> u64 {
        let mut sessions = self.sessions.lock().unwrap();
        self.number(&mut sessions)
    }

    /// 새 기록의 번호. 시계가 뒤로 가거나 앱을 다시 켜도 있는 기록의 번호를 다시 쓰지 않는다.
    fn number(&self, sessions: &mut Sessions) -> u64 {
        let records = self.records.lock().unwrap();
        let first = now().max(sessions.last_id + 1);
        sessions.last_id = (first..).find(|&id| !records.has(id)).expect("there are more numbers than records");
        sessions.last_id
    }

    /// 기록 `from`의 녹음을 다시 받아쓸 새 기록을 만들고 그 녹음을 함께 쓰게 한다. `from`에 글이 없으면 새로 만들지 않고 그 기록을 채운다.
    /// 만들지 못하면 까닭을 돌려준다.
    ///
    /// 말한 때가 같게 보이고 목록에서 `from`의 바로 위에 오도록 그 바로 뒤의 빈 번호를 쓴다. 듣고 있는지 보는 것부터 녹음을 함께 쓰는 것까지
    /// `sessions`를 놓지 않는다. 그 사이에 `from`에 이어 말하면 그 소리를 적을 곳이 없어진다.
    pub(super) fn share_again(&self, from: u64) -> Result<u64, &'static str> {
        self.settle_trimmed(from)?;
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.all().any(|d| d.record.id == from && d.busy()) {
            return Err(say::app::again_later());
        }
        if sessions.file.as_ref().is_some_and(Dictation::busy) {
            return Err(say::app::file_busy());
        }
        let mut records = self.records.lock().unwrap();
        let length_ms = records.tape_ms(from);
        if length_ms == 0 {
            return Err(say::app::no_tape());
        }
        let origin = |id| Origin { length_ms, keep: true, again: Some(id), ..Origin::default() };
        if records.is_sound_only(from) {
            let known = records.load(from).unwrap_or(Record { id: from, ..Record::default() });
            // 음성 파일의 소리였으면 이름을 남겨, 다 채운 뒤에 그 파일의 기록으로 되돌린다.
            let name = match &known.file {
                Some(file) if file.again.is_none() && file.name.is_empty() => say::app::unnamed_file().to_owned(),
                Some(file) => file.name.clone(),
                None => String::new(),
            };
            let record = Record { file: Some(Origin { name, ..origin(from) }), ..known };
            // 받아쓰는 도중에 앱이 또 끝나면 저절로는 다시 하지 않게, 시작하기 전에 적는다.
            records.save_sound_only(&record).map_err(|_| say::app::fill_full())?;
            drop(records);
            // 두면 이어서 말할 때 채운 글을 덮는다.
            if sessions.live.take_if(|live| live.record.id == from).is_some() {
                self.show(&mut sessions, Source::App);
            }
            self.put_import(&mut sessions, record);
            return Ok(from);
        }
        let used = |id: u64| records.has(id) || sessions.all().any(|d| d.record.id == id);
        let id = (from + 1..).find(|id| !used(*id)).expect("there are more numbers than records");
        if let Err(e) = records.share_tape(from, id) {
            error!("Verbatim", "could not share the recording: {e}");
            let _ = records.save_file(&Record { id, ..Record::default() }, false);
            return Err(say::app::unread_tape());
        }
        drop(records);
        sessions.last_id = sessions.last_id.max(id);
        self.put_import(&mut sessions, Record { id, file: Some(origin(from)), ..Record::default() });
        Ok(id)
    }

    /// 음성 파일을 받아쓸 기록을 [`reserve_record`](Self::reserve_record)로 정한 번호로 만든다. 이미 받아쓰고 있으면 false.
    pub(super) fn open_import(&self, id: u64, file: Origin) -> bool {
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.file.as_ref().is_some_and(Dictation::busy) {
            return false;
        }
        self.put_import(&mut sessions, Record { id, file: Some(file), ..Record::default() });
        true
    }

    fn put_import(&self, sessions: &mut Sessions, record: Record) {
        sessions.file = Some(Dictation {
            record: record.clone(),
            since: 0,
            taped: 0,
            saved: true,
            private: false,
            replayed: false,
            unread: false,
            listening: false,
            discarding: false,
            changed: false,
            warned: false,
            unlearned: 0,
            permit: None,
            refining: Refining::Done,
            looking: Looking::default(),
            heard: Heard::default(),
            guessed: Vec::new(),
            settled: false,
            reading: true,
        });
        self.view.update(|s| s.unkept = None);
        self.view.answer(Event::Record(Box::new(record.for_screen())));
    }

    /// 구간 `id`를 받아쓴 음성 모델을 그 기록에 적는다. 구간마다 모델이 다르면 마지막 것이 남는다.
    pub(super) fn note_model(&self, id: i32, model: Option<Model>) {
        let mut sessions = self.sessions.lock().unwrap();
        let owner = sessions.all_mut().find(|d| d.record.segments.iter().any(|segment| segment.id == id));
        if let Some(owner) = owner.filter(|_| model.is_some()) {
            owner.record.model = model;
        }
    }

    /// 음성 파일에서 받아쓴 구간을 기록에 넣는다. `done_ms`는 어디까지 받아썼는지. 그 기록을 지웠거나 멈췄으면 false.
    pub(super) fn write_import(&self, id: u64, segments: Vec<Segment>, done_ms: u64, model: Option<Model>) -> bool {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        let Some(dictation) = sessions.file.as_mut().filter(|d| d.record.id == id && d.reading) else { return false };
        dictation.record.file.iter_mut().for_each(|file| file.done_ms = done_ms);
        dictation.record.segments.extend(segments.iter().cloned());
        if !segments.is_empty() {
            dictation.record.model = model.or(dictation.record.model);
        }
        dictation.touch();
        if keep != Keep::Never && !segments.is_empty() {
            let mut records = self.records.lock().unwrap();
            // 앱이 갑자기 끝나도 어디까지 받아썼는지 보이게 머리도 다시 적는다.
            let written = segments.iter().try_for_each(|segment| records.append(&dictation.record, segment));
            let written = written.and_then(|()| records.append_head(&dictation.record));
            drop(records);
            written.unwrap_or_else(|e| self.warn(dictation, &e));
        }
        if !segments.is_empty() {
            self.view.answer(Event::Written { record: id, segments });
        }
        true
    }

    /// 음성 파일을 다 받아썼거나 멈췄다. `end`로 파일의 정보를 마저 적는다. 화자를 한 번에 구하고 있으면 `finisher`로 알리고 결과를 기다린다.
    /// 받아쓴 글이 없으면 기록을 없애고 false.
    pub(super) fn end_import(&self, id: u64, end: impl FnOnce(&mut Origin), finisher: Option<&Finisher>) -> bool {
        let mut sessions = self.sessions.lock().unwrap();
        let Some(dictation) = sessions.file.as_mut().filter(|d| d.record.id == id && d.reading) else { return false };
        if let Some(file) = &mut dictation.record.file {
            end(file);
        }
        dictation.reading = false;
        let written = !dictation.record.segments.is_empty();
        if written {
            dictation.touch();
            let spans = dictation.record.segments.iter().filter_map(|s| Some((s.id, s.at_ms?, s.audio_ms)));
            dictation.looking.asked = u32::from(finisher.is_some_and(|finisher| finisher.finish(spans.collect())));
        } else {
            let filling = sessions.file.take().filter(|file| file.record.is_filled());
            if let Some(filling) = filling {
                // 녹음은 그대로 둔다. 받아써 보았다는 것은 시작할 때 적었다.
                let tape_ms = self.records.lock().unwrap().tape_ms(id);
                self.view.answer(Event::Record(Box::new(Record { tape_ms, ..filling.record }.for_screen())));
            } else {
                // 소리만 남지 않게 한다.
                let removed = self.records.lock().unwrap().save_file(&Record { id, ..Record::default() }, false);
                removed.unwrap_or_else(|e| self.cannot_remove(&e));
            }
        }
        let splitting = sessions.file.as_ref().is_some_and(|d| !d.looking.done());
        self.view.update(|s| match &mut s.importing {
            Some(importing) if splitting => importing.step = Step::Splitting,
            // 다 저장한 뒤에 차례를 놓으면서 비운다. 먼저 비우면 그 사이에 화면에서 소리 줄이 없어졌다가 다시 나온다.
            _ => {}
        });
        self.finish(sessions);
        written
    }

    /// 화자를 나누기를 기다리지 않고 받아쓴 글만 남긴다.
    pub(super) fn skip_speakers(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        let Some(dictation) = sessions.file.as_mut().filter(|d| !d.reading && !d.looking.done()) else { return };
        dictation.looking = Looking::default();
        self.finish(sessions);
    }

    /// 받아쓰고 있는 음성 파일의 기록이 있는 동안 `run`을 한다. 그 사이에 지우지 못하므로, 지운 기록의 번호로 파일을 만들지 않는다.
    pub(super) fn with_import<T>(&self, id: u64, run: impl FnOnce(&Record) -> T) -> Option<T> {
        let sessions = self.sessions.lock().unwrap();
        let file = sessions.file.as_ref().filter(|file| file.record.id == id && file.reading)?;
        Some(run(&file.record))
    }

    /// 음성 파일 `id`를 지금 받아써도 되는지 여부. 그 기록이 없어졌으면 `None`이다. 말하는 글이 먼저이므로 다른 받아쓰기에 할 일이 남았으면
    /// 쉰다.
    ///
    /// 써도 되면 `sessions`를 잡은 채로 `begin`을 부른다. 그 뒤에 말하기 시작한 쪽이 멈추는 신호를 `begin`이 지우지 않게 한다.
    pub(super) fn may_import(&self, id: u64, begin: impl FnOnce()) -> Option<bool> {
        let sessions = self.sessions.lock().unwrap();
        sessions.file.as_ref().filter(|file| file.record.id == id && file.reading)?;
        let free = !sessions.all().any(|d| !d.reading && d.busy());
        if free {
            begin();
        }
        Some(free)
    }

    /// 다 받아쓴 음성 파일의 화자를 나누고 있는지 여부.
    pub(super) fn splits_speakers(&self, id: u64) -> bool {
        let sessions = self.sessions.lock().unwrap();
        sessions.file.as_ref().is_some_and(|d| d.record.id == id && !d.reading && !d.looking.done())
    }

    /// 다른 일이 끝났을 수 있을 때까지 잠깐 기다린다.
    pub(super) fn await_change(&self, most: Duration) {
        let sessions = self.sessions.lock().unwrap();
        drop(self.settled.wait_timeout(sessions, most));
    }

    /// 아직 갖고 있는 음성 파일의 기록. 받아쓰고 있거나, 남기지 않기로 해 기록 파일이 없는 것이다.
    pub(super) fn imported(&self, id: u64) -> Option<Record> {
        let sessions = self.sessions.lock().unwrap();
        sessions.file.as_ref().map(|d| &d.record).filter(|record| record.id == id).cloned()
    }

    /// 화면이나 음성 키보드에 보이거나 아직 할 일이 남은 받아쓰기의 기록.
    pub(super) fn open_records(&self) -> Vec<u64> {
        self.sessions.lock().unwrap().all().map(|dictation| dictation.record.id).collect()
    }

    /// 남은 일이 달라졌음을 알린다.
    fn report_left(&self, sessions: &Sessions) {
        let finishes =
            |d: &Dictation| d.record.source == Source::App && !d.listening && !d.discarding && !d.reading && d.busy();
        let finishing = sessions.all().any(finishes);
        if self.view.read(|s| s.finishing) != finishing {
            self.view.update(|s| s.finishing = finishing);
        }
        self.settled.notify_all();
    }

    pub(super) fn warn(&self, dictation: &mut Dictation, error: &io::Error) {
        if !std::mem::replace(&mut dictation.warned, true) {
            self.cannot_save(say::app::the_record(), say::app::saves_on_return(), error);
        }
    }

    /// `source`에서 마지막으로 마이크를 켠 뒤에 받아쓴 글을 버린다. 그 전에 받아쓴 글이 없으면 기록도 없앤다.
    pub fn discard(&self, source: Source) {
        self.discard_if(source, |_| true);
    }

    /// 자동 시험이 넣은 음성에서 번호가 `from`부터인 구간만 버린다. 사용자가 말하고 있거나 말한 것은 그대로 둔다.
    pub fn discard_replay(&self, from: i32) {
        let ours = |d: &Dictation| d.replayed && d.since >= from;
        for source in [Source::App, Source::Keyboard] {
            self.discard_if(source, |latest| latest.is_some_and(ours));
        }
        // 그 사이에 사용자가 새로 말하기 시작했으면 시험의 받아쓰기는 자리를 내주고 전사를 기다린다.
        let engine = self.engine.read().unwrap();
        let mut sessions = self.sessions.lock().unwrap();
        for dictation in sessions.closing.iter_mut().filter(|d| ours(d)) {
            let segments = std::mem::take(&mut dictation.record.segments);
            let (waiting, left) = segments.into_iter().partition::<Vec<_>, _>(Segment::pending);
            dictation.record.segments = left;
            cancel(engine.as_ref(), &waiting);
            dictation.touch();
        }
        drop(engine);
        self.finish(sessions);
    }

    /// 마지막에 말한 받아쓰기가 `chosen`에 맞으면 버린다.
    fn discard_if(&self, source: Source, chosen: impl Fn(Option<&Dictation>) -> bool) {
        // 버리는 동안 새로 시작하지 못하도록 끝까지 잡고 있는다.
        let mut recording = self.recording.lock().unwrap();
        if !chosen(self.sessions.lock().unwrap().latest(source).as_ref()) {
            return;
        }
        if let Some(recording) = recording.take_if(|_| self.view.read(|s| s.by == source)) {
            // 녹음 스레드는 끝나면서 다 된 글을 저장하고 배운다.
            if let Some(latest) = self.sessions.lock().unwrap().latest(source) {
                latest.discarding = true;
                let whole = latest.record.segments.iter().all(|s| s.id >= latest.since) && !latest.keeps_before();
                self.drop_take(latest.record.id, latest.taped, whole);
            }
            recording.finish();
        }
        let engine = self.engine.read().unwrap();
        let mut sessions = self.sessions.lock().unwrap();
        let slot = sessions.latest(source);
        let Some(latest) = slot else { return };
        latest.discarding = false;
        let (since, id) = (latest.since, latest.record.id);
        let (left, said) = std::mem::take(&mut latest.record.segments).into_iter().partition(|s| s.id < since);
        latest.record.segments = left;
        cancel(engine.as_ref(), &said);
        // 함께 쓰는 녹음은 자르지 않는다. 이어서 말하면 새 기록에 적으므로, 다시 받아쓴 기록이 있으면 버리는 말도 거기에 들어 있다.
        let mut records = self.records.lock().unwrap();
        if records.shares_with_listed(id) {
            self.view.notice(say::app::words_kept_in_tape());
        } else if records.shares_tape(id) {
            // 다시 받아쓴 기록은 이미 지웠다. 되돌릴 수 있게 두면 버린 말의 소리가 남는다.
            records.empty_trash();
        }
        let uncounted = records.uncount(id);
        drop(records);
        uncounted.unwrap_or_else(|e| self.cannot_remove(&e));
        if latest.record.segments.is_empty() && !latest.keeps_before() {
            *slot = None;
            let mut records = self.records.lock().unwrap();
            let removed = records.save(&Record { id, ..Record::default() }).inspect_err(|_| records.list_again(id));
            drop(records);
            removed.unwrap_or_else(|e| self.cannot_remove(&e));
            self.drop_copies();
            self.show_records();
        } else {
            latest.touch();
            let taped = latest.taped;
            self.records.lock().unwrap().cut_tape(id, taped).unwrap_or_else(|e| self.cannot_remove(&e));
        }
        self.show(&mut sessions, source);
        self.show_tape(&mut sessions);
        drop((engine, recording));
        self.finish(sessions);
    }

    /// 저장한 기록. 새것부터 차례로.
    #[cfg(test)]
    pub fn saved_records(&self) -> Vec<Record> {
        let records = self.records.lock().unwrap();
        records.summaries().iter().filter_map(|summary| records.load(summary.id)).collect()
    }

    /// 지난 실행이 남긴 기록을 읽는다. 많으면 몇 초가 걸릴 수 있어 화면과 음성 키보드를 여는 스레드에서 하지 않는다.
    pub(super) fn read_records(&self) {
        let folder = self.records.lock().unwrap().folder().to_owned();
        let mut reader = Reader::new(&folder);
        for part in reader.by_ref() {
            if !self.records.lock().unwrap().put(part) {
                break;
            }
        }
        let sessions = self.sessions.lock().unwrap();
        self.records.lock().unwrap().end_reading(reader.is_whole());
        // 읽는 동안에는 두는 기간이 지난 기록을 지우지 않았다.
        self.drop_expired(&sessions);
        self.show_records();
        drop(sessions);
        self.view.update(|s| s.reading_records = false);
        self.answer_search();
    }

    /// 마지막으로 찾은 글이 든 기록을 답한다. 아직 읽고 있으면 다 읽은 뒤에 답한다.
    pub(super) fn answer_search(&self) {
        let mut records = self.records.lock().unwrap();
        if records.is_reading() {
            return;
        }
        if let Some(query) = records.asked.take() {
            let found = records.search(&query);
            drop(records);
            self.view.answer(Event::Found(found));
        }
    }

    /// 저장해 둔 목록을 화면에 보낸다. 기록을 다 읽기 전에는 사용량만 보낸다.
    pub(super) fn show_records(&self) {
        let records = self.records.lock().unwrap();
        if !records.is_reading() {
            self.view.set_list(Event::Records(records.summaries()));
            self.lend_words(&records);
        }
        self.view.set_list(Event::Usage(records.usage.clone()));
    }

    /// 자판이 최근의 기록에 있는 낱말을 제안하게 한다. 기록을 지우면 제안에서도 없어진다.
    ///
    /// 기록은 이미 메모리에 있어 파일을 읽지 않는다. 낱말로 나누는 일은 다른 스레드에서 하고, 그사이에 기록이 또 바뀌었으면 버린다.
    fn lend_words(&self, records: &Records) {
        let habits = self.learned.memory.habits.clone();
        let texts = records.recent_texts(habits.since());
        let turn = habits.take_back();
        let lend = move || habits.lend(turn, Lent::of(&texts));
        if cfg!(test) { lend() } else { drop(spawn("verbatim-lend", lend)) }
    }

    pub(super) fn show_dictionary(&self) {
        self.view.set_list(Event::Dictionary(self.records.lock().unwrap().dictionary.clone()));
    }

    pub(super) fn show_phrases(&self) {
        self.view.set_list(Event::Phrases(self.records.lock().unwrap().phrases.clone()));
    }

    /// 저장하지 못한 기록을 다시 저장하고 두는 기간이 지난 기록을 지운다.
    pub(super) fn tidy_records(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        // 이번에도 저장하지 못하면 다시 알린다.
        sessions.all_mut().for_each(|d| d.warned = false);
        self.save_finished(&mut sessions);
        self.expire(&sessions);
    }

    /// 두는 기간이 지난 기록을 지운다. 아직 받아쓰고 있는 기록은 끝난 뒤에 지운다.
    fn expire(&self, sessions: &Sessions) {
        if self.drop_expired(sessions) {
            self.show_records();
        }
    }

    /// 목록에서 지운 것이 있으면 `true`.
    fn drop_expired(&self, sessions: &Sessions) -> bool {
        let busy: Vec<u64> = sessions.all().filter(|d| d.busy()).map(|d| d.record.id).collect();
        let dropped = self.records.lock().unwrap().expire(self.view.settings().keep, now(), &busy);
        if dropped {
            self.drop_copies();
            self.drop_sent();
        }
        dropped
    }

    /// adb로 꺼낸 복사본 가운데 오래되었거나 원래 기록이 없어진 것을 지운다. 외부 저장소는 늦게 답할 수 있어 기다리지 않는다.
    ///
    /// 듣고 있던 소리의 기록이 없어졌으면 그만 듣는다.
    pub(super) fn drop_copies(&self) {
        self.ask_player(Ask::Deleted);
        let (files, external) = (self.dirs.files.clone(), self.dirs.external.clone());
        let dropping = spawn("verbatim-copies", move || export::tidy(&files, &external));
        if cfg!(test) {
            dropping.join().expect("the copies can be deleted");
        }
    }

    /// 다른 앱으로 보낸 복사본을 지운다. 사용자가 기록을 지웠거나 두는 기간이 지났을 때만 부른다. 다른 때에 지우면 받는 앱이 아직 읽지 않은
    /// 것까지 없어진다.
    fn drop_sent(&self) {
        let external = self.dirs.external.clone();
        let dropping = spawn("verbatim-sent", move || sent::clear(&external));
        if cfg!(test) {
            dropping.join().expect("the copies can be deleted");
        }
    }

    pub(super) fn delete_record(&'static self, id: u64) {
        let mut sessions = self.forget(|record| record == id);
        let removed = self.records.lock().unwrap().delete(id);
        if !matches!(removed, Ok(false)) {
            sessions.trashed = None;
        }
        sessions.deletions += 1;
        let number = sessions.deletions;
        spawn("verbatim-undo", move || {
            thread::sleep(UNDO);
            let sessions = self.sessions.lock().unwrap();
            if sessions.deletions == number {
                self.empty_trash(sessions);
            }
        });
        removed.map(drop).unwrap_or_else(|e| self.cannot_remove(&e));
        self.drop_copies();
        self.drop_sent();
        self.show_records();
    }

    /// 되돌리려고 둔 글과 소리를 지운다. 앱을 떠나면 프로세스가 곧 끝나거나 멈출 수 있어 [`UNDO`]를 기다리지 않는다. 뒷부분을 자른
    /// 기록은 다음 실행이 마저 자르므로 그대로 둔다.
    pub(super) fn drop_trashed(&self) {
        self.empty_trash(self.sessions.lock().unwrap());
    }

    fn empty_trash(&self, mut sessions: MutexGuard<Sessions>) {
        sessions.trashed = None;
        self.records.lock().unwrap().empty_trash();
    }

    /// 앱에서 받아쓰고 있는 말이 끝난 것으로 본 때를 적거나 지운다.
    pub(super) fn mark_ended(&self, ended: Option<u64>) {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        let Some(live) = sessions.live.as_mut().filter(|live| live.listening && live.record.ended != ended) else {
            return;
        };
        live.record.ended = ended;
        live.changed = true;
        // 도중에 앱이 종료되어도 남긴다.
        if live.saved && keep != Keep::Never {
            let written = self.records.lock().unwrap().append_head(&live.record);
            written.unwrap_or_else(|e| self.warn(live, &e));
        }
        let session = live.session();
        self.view.update(|s| s.session = Some(session));
    }

    /// 끝난 것으로 본 때까지만 남긴다. 녹음은 되돌릴 수 있는 시간이 지난 뒤에 자른다.
    pub(super) fn trim_record(&'static self, id: u64) {
        let mut sessions = self.sessions.lock().unwrap();
        self.settle_trim(&mut sessions);
        let tape_left = self.records.lock().unwrap().shares_tape(id);
        drop(sessions);
        let edited = self.edit_record(id, true, (say::app::the_trimmed_record(), say::app::then_repeat()), |record| {
            let trimmed = record.trim();
            if tape_left && let Some(rest) = &mut record.rest {
                rest.tape_ms = None;
            }
            trimmed
        });
        if !matches!(edited, Edited::Done { .. }) {
            return;
        }
        let mut sessions = self.sessions.lock().unwrap();
        sessions.trims += 1;
        let number = sessions.trims;
        sessions.trimmed = Some((id, number));
        self.view.update(|s| s.trimmed = Some(id));
        drop(sessions);
        self.view.answer(Event::Trimmed { record: id, tape_left });
        spawn("verbatim-undo", move || {
            thread::sleep(UNDO);
            let mut sessions = self.sessions.lock().unwrap();
            if sessions.trimmed.is_some_and(|(_, last)| last == number) {
                self.settle_trim(&mut sessions);
            }
        });
    }

    pub(super) fn undo_trim(&self, id: u64) {
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.trimmed.take_if(|(trimmed, _)| *trimmed == id).is_none() {
            return self.view.notice(say::app::too_late());
        }
        drop(sessions);
        self.view.update(|s| s.trimmed = None);
        self.edit_record(id, true, (say::app::the_trimmed_record(), say::app::then_repeat()), Record::untrim);
    }

    /// 자른 기록을 더는 되돌릴 수 없게 하고 녹음도 자른다.
    fn settle_trim(&self, sessions: &mut Sessions) {
        let Some((id, _)) = sessions.trimmed.take() else { return };
        self.view.update(|s| s.trimmed = None);
        if self.view.read(|s| s.playing.is_some_and(|playing| playing.record == id)) {
            // 듣고 있는 파일을 자르지 않는다.
            self.hush();
        }
        let settled = self.records.lock().unwrap().settle_rest(id);
        if let Err(e) = settled {
            return self.cannot_remove(&e);
        }
        let open = sessions.all_mut().find(|d| d.record.id == id);
        open.into_iter().for_each(|dictation| dictation.record.rest = None);
    }

    /// 기록 `id`의 녹음을 다른 곳에 쓰기 전에 부른다. 잘랐지만 아직 파일에 있는 뒷부분이 함께 나가지 않게 한다. 자르지 못했으면 쓰지 않게
    /// 까닭을 돌려준다.
    pub(super) fn settle_trimmed(&self, id: u64) -> Result<(), &'static str> {
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.trimmed.is_some_and(|(trimmed, _)| trimmed == id) {
            self.settle_trim(&mut sessions);
        }
        // 자른 뒤에 지웠다가 되돌린 기록은 되돌릴 수 있는 것으로 세지 않지만, 파일에는 뒷부분이 남아 있다.
        self.records.lock().unwrap().settle_rest(id).map_err(|_| say::app::ending_left())
    }

    /// 마지막에 지운 기록을 되돌린다. 저장하지 않은 글은 목록에 없으므로 받아쓰는 화면을 다시 연다.
    pub(super) fn restore_record(&self) {
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(trashed) = sessions.trashed.take() {
            if sessions.live.is_none() {
                sessions.live = Some(trashed);
                self.show(&mut sessions, Source::App);
                self.finish(sessions);
                return self.view.answer(Event::Reopen);
            }
            if trashed.changed {
                // 듣는 중이라 보여 줄 수는 없지만, 저장하지 못했던 글이면 다시 저장한다.
                sessions.closing.push(trashed);
                return self.finish(sessions);
            }
        }
        drop(sessions);
        if !matches!(self.records.lock().unwrap().restore(), Ok(true)) {
            self.view.notice(say::app::not_restored());
        }
        self.show_records();
    }

    pub(super) fn clear_records(&self) {
        let mut sessions = self.forget(|_| true);
        sessions.trashed = None;
        let removed = self.clear_files();
        removed.unwrap_or_else(|e| self.cannot_remove(&e));
        self.drop_copies();
        self.drop_sent();
        self.show_records();
    }

    /// 지우는 기록의 받아쓰기를 없애고 남은 전사를 취소한다. 지금 듣고 있으면 말하는 중인 구간부터 새 기록에 이어 받아쓴다.
    ///
    /// 지운 받아쓰기는 `trashed`에 남긴다. 돌려준 lock은 기록 파일을 지울 때까지 잡고 있어야 한다. 먼저 놓으면 새 기록에 덧붙인 글까지 지울 수 있다.
    fn forget(&self, deleted: impl Fn(u64) -> bool) -> MutexGuard<'_, Sessions> {
        self.stop_dividing(&deleted);
        let engine = self.engine.read().unwrap();
        let mut sessions = self.sessions.lock().unwrap();
        sessions.trashed = None;
        for dictation in sessions.closing.extract_if(.., |d| deleted(d.record.id)).collect::<Vec<_>>() {
            cancel(engine.as_ref(), &dictation.record.segments);
            sessions.trashed = dictation.restorable();
        }
        for source in [Source::App, Source::Keyboard] {
            let latest = sessions.latest(source).take_if(|latest| deleted(latest.record.id));
            let Some(mut latest) = latest else { continue };
            let (listening, saved, since) = (latest.listening, latest.saved, latest.since);
            let (mut speaking, said): (Vec<_>, Vec<_>) = std::mem::take(&mut latest.record.segments)
                .into_iter()
                .partition(|s| listening && s.state == SegmentState::Listening);
            cancel(engine.as_ref(), &said);
            latest.record.segments = said;
            // 음성 키보드의 글은 앱의 화면에서 볼 곳이 없다.
            if source == Source::App {
                sessions.trashed = latest.restorable();
            }
            if listening {
                // 앞부분은 지운 기록의 소리에 있다.
                speaking.iter_mut().for_each(|segment| segment.at_ms = None);
                self.open(&mut sessions, source, saved, since, speaking);
            } else {
                self.show(&mut sessions, source);
            }
        }
        if self.view.read(|s| s.importing.as_ref().is_some_and(|file| deleted(file.record))) {
            self.importer.stopped.store(true, Ordering::SeqCst);
            self.cancel_copying();
        }
        // 받아쓰던 음성 파일은 다음 구간을 넣을 때 기록이 없어진 것을 알고 그만둔다. 파일이 있으면 [`Records`]가 되돌린다.
        if sessions.file.take_if(|file| deleted(file.record.id)).is_some() {
            self.view.update(|s| (s.importing, s.unkept) = (None, None));
        }
        self.report_left(&sessions);
        sessions
    }

    /// 구간의 글을 말한 그대로로 바꾸거나 다시 다듬은 글로 바꾼다.
    pub(super) fn use_said(&self, id: u64, segment: i32, said: bool) {
        self.edit_record(id, false, (say::app::the_changed_text(), say::app::then_change()), |record| {
            // 구간의 번호는 앱을 다시 시작하면 처음부터 다시 매기므로 기록도 같아야 한다.
            let Some(index) = record.segments.iter().position(|s| s.id == segment) else { return false };
            match record.source {
                Source::App => {
                    let changed = switch_said(&record.segments, index, said, self.view.settings().refine);
                    put_segments(record, changed)
                }
                // 음성 키보드의 글은 구간마다 따로 다듬는다.
                Source::Keyboard => {
                    record.segments[index].use_said(said);
                    true
                }
            }
        });
    }

    /// 기록 `id`의 구간을 `change`가 돌려준 것으로 바꾸고, 되돌릴 수 있게 적어 둔다. 바꾼 뒤의 구간들을 돌려준다. 바꿀 것이 없거나 저장하지
    /// 못했으면 `None`이다.
    fn change_text(&self, id: u64, change: impl Fn(&[Segment]) -> Vec<(usize, Segment)>) -> Option<Vec<Segment>> {
        let change = |record: &mut Record| put_segments(record, change(&record.segments));
        let Edited::Done { before, after } =
            self.edit_record(id, false, (say::app::the_changed_text(), say::app::then_change()), change)
        else {
            return None;
        };
        let pairs = before.into_iter().zip(&after).enumerate().filter(|(_, (old, new))| old != *new);
        let (before, after_all) = pairs.map(|(i, (old, new))| ((i, old), (i, new.clone()))).unzip();
        *self.fixed.lock().unwrap() = Some(Fixed { record: id, before, after: after_all, listed: None, offer: None });
        Some(after)
    }

    pub(super) fn fix_text(&self, id: u64, segment: i32, range: Range<usize>, (old, text): (&str, &str), listed: bool) {
        let at = |segments: &[Segment]| segments.iter().position(|s| s.id == segment);
        let words = RefCell::new(None);
        let stale = Cell::new(true);
        let after = self.change_text(id, |segments| {
            let Some(index) = at(segments) else { return Vec::new() };
            let mut segment = segments[index].clone();
            // 고르는 사이에 글이 바뀌었으면 다른 말을 고치게 된다.
            if segment.state != SegmentState::Done || segment.text.get(range.clone()) != Some(old) {
                return Vec::new();
            }
            stale.set(false);
            *words.borrow_mut() = alike::pair(&segment.text, range.clone(), text);
            if fix::apply(&mut segment, range.clone(), text) { vec![(index, segment)] } else { Vec::new() }
        });
        let Some(after) = after else {
            if stale.get() {
                self.view.notice(say::app::text_moved());
            }
            return;
        };
        if let Some((wrong, right)) = words.into_inner() {
            if listed {
                self.learn_word(&right, &[]);
            }
            let known = self.records.lock().unwrap().dictionary.clone();
            let offer = alike::offer(id, &after, (&wrong, &right), listed, &known);
            if !offer.forms.is_empty() {
                self.view.answer(Event::Alike(Box::new(offer)));
            }
        }
        self.view.answer(Event::Fixed { more: 0 });
    }

    /// 앱이 바로잡은 낱말을 음성 모델이 적은 말로 되돌린다.
    pub(super) fn reject_guess(&self, id: u64, segment: i32, range: Range<usize>, old: &str) {
        let guess = RefCell::new(None);
        let changed = self.change_text(id, |segments| {
            let Some(index) = segments.iter().position(|s| s.id == segment) else { return Vec::new() };
            let mut segment = segments[index].clone();
            let same = segment.text.get(range.clone()) == Some(old);
            *guess.borrow_mut() = fix::guesses(&segment).into_iter().find(|guess| guess.range == range);
            if same && fix::reject(&mut segment, &range) { vec![(index, segment)] } else { Vec::new() }
        });
        if changed.is_some() {
            match guess.into_inner() {
                Some(fix::Guess { pair: Some(pair), .. }) => self.put_back_offer(&pair),
                Some(guess) => self.reject_words(&[(guess.said, old.to_owned())]),
                None => {}
            }
            self.view.answer(Event::Fixed { more: 0 });
        } else {
            self.view.notice(say::app::text_moved());
        }
    }

    /// 기록에서 제안한 말을 모두 사전의 단어로 바꾼다. 한 번에 되돌릴 수 있다.
    pub(super) fn take_offer(&self, id: u64, offer: &Offer) {
        let count = Cell::new(0);
        let changed = self.change_text(id, |segments| {
            count.set(0);
            let take = |(index, segment): (usize, &Segment)| {
                let mut segment = segment.clone();
                let taken = fix::take(&mut segment, offer);
                count.set(count.get() + taken);
                (taken > 0).then_some((index, segment))
            };
            let done = |(_, segment): &(usize, &Segment)| segment.state == SegmentState::Done;
            segments.iter().enumerate().filter(done).filter_map(take).collect()
        });
        if changed.is_some() {
            self.tap_offer(offer);
            if let Some(fixed) = &mut *self.fixed.lock().unwrap() {
                fixed.offer = Some((offer.wrong.clone(), offer.right.clone()));
            }
            let count = count.get();
            self.view.answer(if count > 1 { Event::SpellingsFixed(count) } else { Event::Fixed { more: 0 } });
        } else {
            self.view.notice(say::app::text_moved());
        }
    }

    pub(super) fn fix_alike(&self, id: u64, (wrong, right): (&str, &str), forms: &[String], listed: &[String]) {
        self.fix_all(
            id,
            right,
            listed,
            |more| Event::Fixed { more },
            |segments| alike::replace(segments, wrong, right, forms),
        );
    }

    /// 같은 말이 여러 가지로 적힌 것 같은 곳을 찾아 화면에 보낸다.
    pub(super) fn find_spellings(&self, id: u64) {
        let Some((record, _)) = self.read_record(id) else { return };
        let groups = spellings::spellings(&record.segments, &record.apart);
        self.view.answer(Event::Spellings { record: id, groups });
    }

    pub(super) fn fix_spellings(&self, id: u64, right: &str, chosen: &[Spelling], listed: &[String]) {
        self.fix_all(id, right, listed, Event::SpellingsFixed, |segments| spellings::replace(segments, right, chosen));
    }

    /// 여러 곳을 `replace`로 고치고, 고친 수를 `told`로 알린다. `listed`는 사전에서 `right`의 "잘못 인식되는 표기"에 넣을 모양.
    fn fix_all(
        &self,
        id: u64,
        right: &str,
        listed: &[String],
        told: impl FnOnce(usize) -> Event,
        replace: impl Fn(&[Segment]) -> (Vec<(usize, Segment)>, usize),
    ) {
        // 하나도 고치지 못했을 때 앞에서 고친 글을 되돌리지 않게 한다.
        *self.fixed.lock().unwrap() = None;
        let count = Cell::new(0);
        let changed = self.change_text(id, |segments| {
            let (changed, fixed) = replace(segments);
            count.set(fixed);
            changed
        });
        if changed.is_none() {
            if count.get() == 0 {
                self.view.notice(say::app::text_moved());
            }
            return;
        }
        if !listed.is_empty() {
            self.learn_word(right, listed);
        }
        self.view.answer(told(count.get()));
    }

    /// 서로 다른 말이라고 한 것을 `edit`로 바꾸고 기록의 머리에 적는다.
    pub(super) fn keep_apart(&self, id: u64, edit: impl Fn(&mut Vec<Vec<String>>)) {
        self.edit_record(id, false, (say::app::the_difference(), say::app::then_press()), |record| {
            edit(&mut record.apart);
            true
        });
    }

    /// 고친 낱말과 잘못 적힌 모양을 사전에 넣고, 고친 글을 되돌릴 때 함께 되돌리게 적어 둔다.
    fn learn_word(&self, word: &str, forms: &[String]) {
        let mut records = self.records.lock().unwrap();
        let before = records.dictionary.iter().find(|entry| entry.word == word).cloned();
        let Some(entry) = dictionary::learn(&records.dictionary, word, forms) else { return };
        let saved = records.save_word(Some(word), entry);
        drop(records);
        match saved {
            Ok(()) => {
                if let Some(fixed) = &mut *self.fixed.lock().unwrap() {
                    fixed.listed = Some((word.to_owned(), before));
                }
            }
            Err(e) => self.cannot_save(say::app::the_dictionary(), say::app::then_save(), &e),
        }
        self.show_dictionary();
    }

    /// 마지막에 고친 글을 되돌린다. 그 뒤에 글을 또 바꾼 구간은 그대로 둔다.
    pub(super) fn undo_fix(&self) {
        let Some(Fixed { record, before, after, listed, offer }) = self.fixed.lock().unwrap().take() else { return };
        self.change_text(record, |segments| {
            let undone = |((index, before), (_, after)): (&(usize, Segment), &(usize, Segment))| {
                Some((*index, fix::undo(segments.get(*index)?, before, after)?))
            };
            before.iter().zip(&after).filter_map(undone).collect()
        });
        *self.fixed.lock().unwrap() = None;
        if let Some(offer) = offer {
            self.put_back_offer(&offer);
        }
        let Some((word, before)) = listed else { return };
        let mut records = self.records.lock().unwrap();
        let saved = match before {
            Some(entry) => records.save_word(Some(&word), entry),
            None => records.delete_word(&word),
        };
        drop(records);
        saved.unwrap_or_else(|e| self.cannot_save(say::app::the_dictionary(), say::app::then_save(), &e));
        self.show_dictionary();
    }

    /// 기록을 지금의 사전과 자동 포맷으로 다시 정리한다.
    pub(super) fn tidy(&self, id: u64) {
        // 두 번 눌렀으면 한 번만 한다. 두 번째는 달라질 것이 없어, 첫 번째를 되돌리는 버튼을 덮는다.
        let Ok(_tidying) = self.tidying.try_lock() else { return };
        let mut places = 0;
        let edited = self.edit_record(id, true, (say::app::the_changed_text(), say::app::then_change()), |record| {
            if record.source == Source::Keyboard {
                return false;
            }
            let known = self.records.lock().unwrap().dictionary.clone();
            let tidied = tidy::tidy(&record.segments, &known, self.view.settings().rules());
            places = tidied.places;
            put_segments(record, tidied.changed)
        });
        if self.is_answered(id, &edited) {
            self.view.answer(Event::Tidied { record: id, places });
        }
    }

    /// 다시 정리하기 전으로 되돌린다.
    pub(super) fn undo_tidy(&self, id: u64) {
        let _tidying = self.tidying.lock().unwrap();
        let mut notice = String::new();
        let edited = self.edit_record(id, true, (say::app::the_changed_text(), say::app::then_change()), |record| {
            let undone = tidy::undo(&record.segments);
            notice = undone.notice();
            put_segments(record, undone.changed)
        });
        if self.is_answered(id, &edited) {
            self.view.notice_on_screen(notice);
        }
    }

    /// 기록의 화자를 `edit`로 바꾸거나 되돌린다. 바꾸지 못했으면 `edit`가 false를 돌려준다.
    pub(super) fn move_speaker(&'static self, id: u64, edit: impl Fn(&mut Record) -> bool) {
        if matches!(self.change_speakers(id, edit), Edited::Same) {
            self.view.notice(say::app::speaker_moved());
        }
    }

    /// 기록의 화자를 바꾸고, 그 화자들에서 배운 것도 따라 옮긴다.
    fn change_speakers(&'static self, id: u64, edit: impl Fn(&mut Record) -> bool) -> Edited {
        let moved = RefCell::new(None);
        let unsaved = (say::app::the_changed_speaker(), say::app::then_change());
        let edited = self.edit_record(id, false, unsaved, |record| {
            let before = record.clone();
            let changed = edit(record);
            *moved.borrow_mut() = changed.then(|| (before, record.clone()));
            changed
        });
        if let (Edited::Done { .. }, Some((before, after))) = (&edited, moved.take()) {
            self.follow_speakers(id, &before, &after);
        }
        edited
    }

    /// 기록 `id`에 녹음에서 다시 구한 화자를 넣는다. 사람 수가 몇 명에서 몇 명이 되었는지 돌려주고, 바뀐 것이 없으면 안쪽이
    /// `None`이다. 저장하지 못했으면 알리고 바깥쪽이 `None`이다.
    pub(super) fn put_speakers(&'static self, id: u64, found: &Found) -> Option<Option<(usize, usize)>> {
        let people = Cell::new(None);
        let edited = self.change_speakers(id, |record| {
            people.set(record.divide(found.clone()));
            people.get().is_some()
        });
        (!matches!(edited, Edited::Failed)).then(|| people.get())
    }

    /// 기록 `id`의 지금 구간. 지웠으면 비어 있다.
    pub(super) fn segments_of(&self, id: u64) -> Vec<Segment> {
        self.read_record(id).map_or_else(Vec::new, |(record, _)| record.segments)
    }

    /// 화자를 다시 나누기를 기다리는 기록과 시작한 횟수. 새것이 앞이다.
    pub(super) fn owing(&self) -> Vec<(u64, u8)> {
        let open: Vec<(u64, Option<u8>)> =
            self.sessions.lock().unwrap().all().map(|d| (d.record.id, d.record.owed)).collect();
        let known: Vec<u64> = open.iter().map(|(id, _)| *id).collect();
        let mut owing: Vec<_> = open.into_iter().filter_map(|(id, owed)| Some((id, owed?))).collect();
        owing.extend(self.records.lock().unwrap().owing().filter(|(id, _)| !known.contains(id)));
        owing.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
        owing
    }

    /// 기록 `id`가 기다리고 있으면 시작한 횟수를 `tries`로 바꾸거나, 더 기다리지 않는다(`None`).
    pub(super) fn owe(&self, id: u64, tries: Option<u8>) {
        let keep = self.view.settings().keep;
        let mut sessions = self.sessions.lock().unwrap();
        let written = match sessions.find_mut(id) {
            Some(dictation) if dictation.record.owed.is_some() => {
                dictation.record.owed = tries;
                let saved = dictation.saved && keep != Keep::Never;
                if saved { self.records.lock().unwrap().append_head(&dictation.record) } else { Ok(()) }
            }
            Some(_) => Ok(()),
            None => {
                let mut records = self.records.lock().unwrap();
                if records.owing().any(|(known, _)| known == id) {
                    records.edit(id, |record| record.owed = tries).map(drop)
                } else {
                    Ok(())
                }
            }
        };
        if let Err(e) = written {
            // 적지 못하면 앱이 끝난 뒤에 한 번 더 할 뿐이다.
            error!("Verbatim", "could not note the tries: {e}");
        }
    }

    /// 말하고 있거나, 말한 글에 할 일이 남았는지 여부.
    pub(super) fn is_dictating(&self) -> bool {
        self.sessions.lock().unwrap().all().any(|d| !d.reading && d.busy())
    }

    /// 화자를 사용자라고 표시하거나 그 표시를 지운다.
    pub(super) fn mark_own(&self, id: u64, speaker: Option<i32>) {
        self.edit_record(id, false, (say::app::the_own_mark(), say::app::then_mark()), |record| {
            record.own = speaker;
            true
        });
    }
}

/// 글 전체를 다듬는다. 음성 키보드의 글은 입력란에 이미 넣은 글과 같아야 하므로 그대로 둔다.
fn refine(record: &mut Record, settings: &Settings) {
    if record.source == Source::App && settings.clean {
        refine_all(&mut record.segments, settings.rules());
    }
}

/// 이 구간들의 전사를 취소한다. 정렬과 화자 구분은 실행하기 전에 구간이 남아 있는지 스스로 확인한다.
fn cancel(engine: Option<&Engine>, segments: &[Segment]) {
    if let Some(engine) = engine {
        engine.worker.cancel(|id| segments.iter().any(|s| s.id == id));
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::{
        borrow::Cow,
        fs,
        path::{Path, PathBuf},
        sync::{Arc, Mutex, mpsc},
        thread,
        time::Duration,
    };

    use tempfile::{TempDir, tempdir};
    use verbatim_core::{
        habits::TalkPermit,
        import::Importing,
        ipc::Command,
        keys::{Editor, Own},
        lessons,
        moves::Reach,
        refine::{Edit, Kind, Rules, refine as refine_text},
        settings::Change,
        speaker::SpeakerTurn,
        state::Said,
    };

    use verbatim_engine::{
        asr::{AsrOptions, Transcript},
        before::Spoken,
        worker::AsrEvent,
    };

    use super::*;
    use crate::{platform::Dirs, records::Records};

    /// 모델이 없는 제어부. 전사 결과는 시험하는 쪽이 넣는다.
    pub fn controller() -> (&'static Controller, TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let dirs = Dirs {
            files: folder("files"),
            external: folder("ext"),
            models: folder("models"),
            native_libs: folder("lib"),
        };
        (Controller::start(dirs, "1.0.0"), dir)
    }

    /// 마이크를 켠다. 새로 만든 기록이나 이어 쓰는 기록의 번호를 돌려준다.
    pub fn start(controller: &Controller, resume: bool, source: Source, saved: bool, first: i32) -> u64 {
        controller.begin(resume, source, saved, first);
        controller.view.update(|s| s.recording = true);
        controller.sessions.lock().unwrap().latest(source).as_ref().unwrap().record.id
    }

    pub fn stop(controller: &Controller) {
        controller.view.update(|s| s.recording = false);
        controller.end();
    }

    pub fn finish(controller: &Controller, id: i32, text: &str) {
        controller.edit(id, |s| {
            (s.state, s.text, s.audio_ms) = (SegmentState::Done, text.to_owned(), 1000);
        });
    }

    /// 기록을 읽는 동안에는 목록을 보내지 않고, 찾은 것도 다 읽은 뒤에 답한다. 두는 기간이 지난 기록은 그때 지운다.
    #[test]
    fn records_are_shown_when_all_of_them_are_read() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, "사과");
        let old = Record {
            id: 1,
            segments: vec![Segment {
                state: SegmentState::Done, text: "사과 옛것".to_owned(), ..Segment::default()
            }],
            ..Record::default()
        };
        controller.records.lock().unwrap().save(&old).unwrap();
        *controller.records.lock().unwrap() = Records::start(&dir.path().join("files"));
        controller.view.update(|s| s.reading_records = true);

        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        controller.view.set_visible(true);
        controller.view.attach(Box::new(move |event| sink.lock().unwrap().push(event)));
        events.lock().unwrap().clear();
        controller.change([Change::Keep(Keep::Week)]);
        dictate(controller, Source::App, 1, "배");
        controller.act(Command::Search("사과".to_owned()));
        let shown = |event: &Event| matches!(event, Event::Records(_) | Event::Found(_));
        assert!(!events.lock().unwrap().iter().any(shown));

        controller.read_records();
        assert_eq!(saved(controller), ["배", "사과"]);
        assert_eq!(after_restart(&dir), ["배", "사과"]);
        assert!(!controller.view.read(|s| s.reading_records));
        let events = events.lock().unwrap();
        let events: Vec<_> = events.iter().filter(|event| shown(event)).collect();
        assert!(
            matches!(&events[..], [Event::Records(records), Event::Found(found)] if records.len() == 2 && found.len() == 1)
        );
    }

    /// 구간 하나를 말하고 마이크를 끈 뒤 전사까지 마친다.
    fn dictate(controller: &Controller, source: Source, id: i32, text: &str) -> u64 {
        let record = start(controller, false, source, true, id);
        controller.start_segment(id, 0);
        stop(controller);
        finish(controller, id, text);
        record
    }

    fn saved(controller: &Controller) -> Vec<String> {
        previews(&controller.records.lock().unwrap())
    }

    fn previews(records: &Records) -> Vec<String> {
        records.summaries().into_iter().map(|s| s.preview).collect()
    }

    /// 앱을 다시 시작했을 때의 목록.
    fn after_restart(dir: &TempDir) -> Vec<String> {
        previews(&Records::open(&dir.path().join("files")))
    }

    fn shown(controller: &Controller) -> Vec<i32> {
        controller.view.segments().iter().map(|s| s.id).collect()
    }

    fn typed(controller: &Controller) -> Vec<i32> {
        controller.view.typed().iter().map(|s| s.id).collect()
    }

    /// 화면을 열고, 화면이 받는 알림을 모은다.
    fn notices(controller: &'static Controller) -> Arc<Mutex<Vec<String>>> {
        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink = notices.clone();
        controller.view.attach(Box::new(move |event| {
            if let Event::Notice(text) = event {
                sink.lock().unwrap().push(text);
            }
        }));
        controller.set_visible(true);
        notices
    }

    fn record_file(dir: &TempDir, id: u64, extension: &str) -> PathBuf {
        dir.path().join(format!("files/records/{id}.{extension}"))
    }

    fn exists(path: impl AsRef<Path>) -> bool {
        path.as_ref().exists()
    }

    #[test]
    fn a_dictation_is_saved_when_its_last_words_are_ready() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        controller.start_segment(1, 0);
        finish(controller, 0, "하나.");
        controller.edit(1, |s| s.state = SegmentState::Queued);
        stop(controller);
        assert!(saved(controller).is_empty());
        finish(controller, 1, "둘.");
        assert_eq!(saved(controller), ["하나. 둘."]);

        // 이어서 말하면 같은 기록에 붙는다.
        start(controller, true, Source::App, true, 2);
        controller.start_segment(2, 0);
        finish(controller, 2, "셋.");
        stop(controller);
        assert_eq!(saved(controller), ["하나. 둘. 셋."]);
    }

    /// 앱이 글을 버리거나, 답하지 않거나, 커서가 옮겨져 입력란에 넣지 못한 말도 기록에는 남는다. 키보드가 무엇을 넣었는지는 기록과 상관없다.
    #[test]
    fn words_that_never_reach_the_field_are_still_in_the_record() {
        for leaves in [false, true] {
            let (controller, dir) = controller();
            // 온 말을 하나도 넣지 못하는 키보드다.
            controller.set_keyboard(Some(Box::new(|_| {})));
            start(controller, false, Source::Keyboard, true, 0);
            for (id, text) in [(0, "첫째 문장을 말했어요."), (1, "둘째 문장을 말했어요.")] {
                controller.start_segment(id, 0);
                controller.edit(id, |segment| segment.text = "첫째".to_owned());
                finish(controller, id, text);
            }
            controller.start_segment(2, 0);
            controller.edit(2, |segment| segment.state = SegmentState::Queued);
            if leaves {
                // 다른 칸으로 옮긴 뒤에 마지막 결과가 온다. 앱의 `open_field`와 `finish`가 부르는 것이다.
                controller.stop_typing();
                controller.settle_typing();
                controller.forget_spoken(true);
                controller.set_keyboard(None);
            }
            stop(controller);
            finish(controller, 2, "셋째 문장을 말했어요.");
            let whole = "첫째 문장을 말했어요. 둘째 문장을 말했어요. 셋째 문장을 말했어요.";
            assert_eq!(saved(controller), [whole], "leaves={leaves}");
            assert_eq!(after_restart(&dir), [whole], "leaves={leaves}");
        }
    }

    #[test]
    fn the_whole_text_is_refined_when_the_dictation_ends() {
        let (controller, _dir) = controller();
        for (source, first, wanted) in
            [(Source::App, 0, "내일 4시에 만나요."), (Source::Keyboard, 2, "내일 세 시에 만나요. 아니 네 시에 만나요.")]
        {
            start(controller, false, source, true, first);
            let words = || match source {
                Source::App => controller.view.segments(),
                Source::Keyboard => controller.view.typed(),
            };
            for (id, text) in [(first, "내일 세 시에 만나요."), (first + 1, "아니 네 시에 만나요.")] {
                controller.start_segment(id, 0);
                finish(controller, id, text);
            }
            assert_eq!(words()[0].text, "내일 세 시에 만나요.");
            stop(controller);
            assert_eq!(saved(controller)[0], wanted);
            assert_eq!(words()[0].said(), "내일 세 시에 만나요.");
        }
        // 이어서 말하면 말한 그대로의 글에서 다시 다듬는다.
        start(controller, false, Source::App, true, 4);
        controller.start_segment(4, 0);
        finish(controller, 4, "내일 세 시에 만나요.");
        stop(controller);
        assert_eq!(saved(controller)[0], "내일 3시에 만나요.");
        start(controller, true, Source::App, true, 5);
        controller.start_segment(5, 0);
        finish(controller, 5, "아니 네 시에 만나요.");
        stop(controller);
        assert_eq!(saved(controller)[0], "내일 4시에 만나요.");
    }

    #[test]
    fn a_name_does_not_change_the_text() {
        let (controller, dir) = controller();
        let id = dictate(controller, Source::App, 0, "내일 세 시에 만나요.");
        assert_eq!(saved(controller), ["내일 3시에 만나요."]);
        controller.change([Change::Refine(Rules::NONE)]);
        controller.name_speaker(id, 1, "민지");
        assert_eq!(saved(controller), ["내일 3시에 만나요."]);
        assert_eq!(controller.view.segments()[0].text, "내일 3시에 만나요.");
        assert_eq!(after_restart(&dir), saved(controller));
    }

    /// 다듬는 데 시간이 걸리는 받아쓰기. 마지막 구간의 결과만 기다리고 있다.
    fn long_dictation(controller: &Controller) -> (u64, i32) {
        const LAST: i32 = 400;
        let id = start(controller, false, Source::App, true, 0);
        for segment in 0..=LAST {
            controller.start_segment(segment, 0);
        }
        // 구간마다 저장하느라 시험이 오래 걸리지 않게 한다.
        let mut sessions = controller.sessions.lock().unwrap();
        for segment in &mut sessions.live.as_mut().unwrap().record.segments[..LAST as usize] {
            (segment.state, segment.text) = (SegmentState::Done, "음, 내일 세 시에 제가 제가 갈게요.".repeat(8));
        }
        drop(sessions);
        stop(controller);
        (id, LAST)
    }

    /// 마지막 결과를 넣고, 전체를 다듬는 동안 `meanwhile`을 실행한다.
    fn while_refining(controller: &'static Controller, last: i32, meanwhile: impl FnOnce()) {
        thread::scope(|scope| {
            scope.spawn(|| finish(controller, last, "끝."));
            controller.view.wait(|_, segments| segments.iter().any(|s| s.id == last && s.state == SegmentState::Done));
            meanwhile();
        });
    }

    #[test]
    fn other_work_does_not_wait_for_a_long_text_to_be_refined() {
        let (controller, dir) = controller();
        let (_, last) = long_dictation(controller);
        while_refining(controller, last, || {
            assert!(!controller.listening());
            // lock을 얻었는데 아직 다듬는 중이다. 모델을 바꾸거나 앱을 끝내는 쪽은 기다려야 한다.
            assert!(saved(controller).is_empty() && controller.in_use());
            assert!(controller.view.work().transcribing);
        });
        assert!(!controller.in_use() && controller.view.work().idle());
        assert!(saved(controller)[0].starts_with("내일 3시에 제가 갈게요."), "{:?}", saved(controller));
        assert!(controller.view.segments()[0].text.starts_with("내일 3시에"));
        assert_eq!(after_restart(&dir), saved(controller));
    }

    #[test]
    fn a_record_deleted_while_it_is_refined_does_not_come_back() {
        let (controller, dir) = controller();
        let (id, last) = long_dictation(controller);
        while_refining(controller, last, || controller.delete_record(id));
        assert!(saved(controller).is_empty() && after_restart(&dir).is_empty() && !controller.in_use());
        assert!(controller.view.segments().is_empty());
    }

    #[test]
    fn an_older_result_does_not_undo_what_was_put_back_meanwhile() {
        let (controller, _dir) = controller();
        dictate(controller, Source::App, 0, "음, 네.");
        let mut sessions = controller.sessions.lock().unwrap();
        fn live(sessions: &mut Sessions) -> &mut Dictation {
            sessions.live.as_mut().unwrap()
        }
        // 한 스레드가 다듬는 사이에 사용자가 구간을 되돌리고, 다른 스레드가 다시 다듬기 시작한다.
        live(&mut sessions).refining = Refining::Needed;
        let older = sessions.take_unrefined(true).unwrap();
        live(&mut sessions).record.segments[0].use_said(true);
        live(&mut sessions).refining = Refining::Needed;
        let newer = sessions.take_unrefined(true).unwrap();
        // 먼저 시작한 스레드가 먼저 끝난다.
        assert!(sessions.put_refined(older).is_empty());
        assert_eq!(live(&mut sessions).record.segments[0].text, "음, 네.");
        assert!(live(&mut sessions).busy());
        sessions.put_refined(newer);
        assert_eq!(live(&mut sessions).record.segments[0].text, "음, 네.");
        assert!(!live(&mut sessions).busy());
    }

    #[test]
    fn talking_goes_on_while_the_text_is_refined() {
        let (controller, dir) = controller();
        let (id, last) = long_dictation(controller);
        while_refining(controller, last, || {
            assert_eq!(start(controller, true, Source::App, true, last + 1), id);
            controller.start_segment(last + 1, 0);
            controller.name_speaker(id, 1, "민지");
        });
        stop(controller);
        finish(controller, last + 1, "음, 이어서 한 말.");
        let record = controller.saved_records().remove(0);
        assert_eq!((record.segments.len() as i32, record.names.len()), (last + 2, 1));
        assert!(record.segments[0].text.starts_with("내일 3시에"));
        assert_eq!(record.segments.last().unwrap().text, "이어서 한 말.");
        assert_eq!(after_restart(&dir), saved(controller));
    }

    #[test]
    fn a_segment_put_back_as_said_is_saved_and_stays() {
        let (controller, dir) = controller();
        let id = start(controller, false, Source::App, true, 0);
        for (segment, text) in [(0, "내일 세 시에 만나요."), (1, "아니 네 시에 만나요.")] {
            controller.start_segment(segment, 0);
            finish(controller, segment, text);
        }
        stop(controller);
        let put_back = |segment, said| controller.act(Command::UseSaid { record: id, segment, said });
        put_back(1, true);
        assert_eq!(saved(controller), ["내일 3시에 만나요. 아니 네 시에 만나요."]);
        assert_eq!(controller.view.segments()[1].text, "아니 네 시에 만나요.");
        assert_eq!(after_restart(&dir), saved(controller));

        // 다른 받아쓰기를 시작한 뒤에는 저장한 기록을 바꾼다.
        dictate(controller, Source::App, 2, "다음 글");
        put_back(1, false);
        assert_eq!(saved(controller), ["다음 글", "내일 4시에 만나요."]);
        put_back(9, true);
        controller.act(Command::UseSaid { record: 1, segment: 1, said: true });
        assert_eq!(after_restart(&dir), saved(controller));
    }

    /// 기록 화면을 열어 두고, 화면이 받는 기록을 모은다.
    fn opened(controller: &'static Controller) -> Arc<Mutex<Vec<Record>>> {
        let records = Arc::new(Mutex::new(Vec::new()));
        let sink = records.clone();
        controller.view.attach(Box::new(move |event| {
            if let Event::Record(record) = event {
                sink.lock().unwrap().push(*record);
            }
        }));
        controller.set_visible(true);
        records
    }

    #[test]
    fn an_open_record_shows_the_segment_that_was_put_back() {
        // 음성 키보드로 방금 적은 기록과, 전사가 남은 채 새 받아쓰기에 자리를 내준 기록.
        for source in [Source::Keyboard, Source::App] {
            let (controller, dir) = controller();
            let id = start(controller, false, source, true, 0);
            controller.start_segment(0, 0);
            controller.edit(0, |s| {
                (s.state, s.text) = (SegmentState::Done, "음, 네.".to_owned());
                s.set_refined(refine_text(&s.text, &[], None, Rules::ALL.for_segment()));
            });
            controller.start_segment(1, 0);
            stop(controller);
            if source == Source::Keyboard {
                finish(controller, 1, "끝.");
            } else {
                start(controller, false, Source::App, true, 2);
            }
            let records = opened(controller);
            let put_back = |said| {
                controller.act(Command::UseSaid { record: id, segment: 0, said });
                let shown = records.lock().unwrap().pop().expect("the screen gets the record");
                assert_eq!((shown.id, shown.source), (id, source));
                assert_eq!(after_restart(&dir)[0].split(" 끝").next(), Some(shown.segments[0].text.as_str()));
                shown.segments[0].text.clone()
            };
            assert_eq!([put_back(true), put_back(false)], ["음, 네.", "네."], "{source:?}");
        }
    }

    #[test]
    fn putting_a_segment_back_changes_only_what_it_was_refined_with() {
        for on_screen in [true, false] {
            let (controller, dir) = controller();
            let id = start(controller, false, Source::App, true, 0);
            for (segment, text) in [(0, "음, 처음에 한 말."), (1, "내일 세 시에 만나요."), (2, "아니 네 시에 만나요.")]
            {
                controller.start_segment(segment, 0);
                finish(controller, segment, text);
            }
            stop(controller);
            assert_eq!(saved(controller), ["처음에 한 말. 내일 4시에 만나요."]);
            if !on_screen {
                start(controller, false, Source::App, true, 3);
                stop(controller);
            }
            // 규칙이 달라지거나 자동 포맷을 꺼도, 누른 구간과 함께 고친 구간만 바뀐다.
            let put_back = |said| controller.act(Command::UseSaid { record: id, segment: 2, said });
            controller.change([Change::Refine(Rules { fillers: false, ..Rules::ALL })]);
            put_back(true);
            assert_eq!(saved(controller), ["처음에 한 말. 내일 3시에 만나요. 아니 네 시에 만나요."]);
            put_back(false);
            assert_eq!(saved(controller), ["처음에 한 말. 내일 4시에 만나요."]);
            controller.change([Change::Clean(false), Change::Refine(Rules::NONE)]);
            put_back(true);
            assert_eq!(saved(controller), ["처음에 한 말. 내일 3시에 만나요. 아니 네 시에 만나요."]);
            put_back(false);
            assert_eq!(saved(controller), ["처음에 한 말. 내일 4시에 만나요."]);
            assert_eq!(after_restart(&dir), saved(controller));
        }
    }

    #[test]
    fn a_new_dictation_lets_the_previous_one_finish() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        stop(controller);
        start(controller, false, Source::Keyboard, true, 1);
        controller.start_segment(1, 0);
        stop(controller);
        assert_eq!((shown(controller), typed(controller)), (vec![0], vec![1]));
        finish(controller, 0, "앞의 글");
        assert_eq!(saved(controller), ["앞의 글"]);
        finish(controller, 1, "뒤의 글");
        assert_eq!(saved(controller), ["뒤의 글", "앞의 글"]);
    }

    #[test]
    fn the_app_does_not_continue_what_was_typed_with_the_keyboard() {
        let (controller, _dir) = controller();
        let typed = dictate(controller, Source::Keyboard, 0, "입력란의 글");
        let spoken = start(controller, true, Source::App, true, 1);
        assert_ne!(spoken, typed);
        assert!(controller.view.read(|s| s.dictating()) && shown(controller).is_empty());
        stop(controller);

        // 기록하지 않는 입력란에서 말한 글에도 잇지 않는다.
        start(controller, false, Source::Keyboard, false, 1);
        controller.start_segment(1, 0);
        finish(controller, 1, "비밀");
        stop(controller);
        start(controller, true, Source::App, true, 2);
        controller.start_segment(2, 0);
        finish(controller, 2, "앱의 글");
        stop(controller);
        assert_eq!(saved(controller), ["앱의 글", "입력란의 글"]);
    }

    #[test]
    fn the_keyboard_leaves_the_words_in_the_app_alone() {
        let (controller, _dir) = controller();
        let spoken = dictate(controller, Source::App, 0, "앱의 글");
        let session = controller.view.read(|s| s.session.clone());
        for saved in [true, false] {
            start(controller, false, Source::Keyboard, saved, 1);
            assert!(controller.view.read(|s| s.typing() && !s.dictating()));
            controller.start_segment(1, 0);
            stop(controller);
            finish(controller, 1, "입력란의 글");
            controller.discard(Source::Keyboard);
            assert_eq!(shown(controller), [0]);
            assert_eq!(controller.view.read(|s| s.session.clone()), session);
        }
        assert_eq!(saved(controller), ["앱의 글"]);

        // 앱에서는 하던 글에 이어 말한다.
        assert_eq!(start(controller, true, Source::App, true, 2), spoken);
        assert!(controller.view.read(|s| s.dictating()));
    }

    #[test]
    fn discarding_in_the_app_does_not_touch_what_is_being_typed() {
        let (controller, _dir) = controller();
        dictate(controller, Source::App, 0, "앱의 글");
        start(controller, false, Source::Keyboard, true, 1);
        controller.start_segment(1, 0);
        controller.discard(Source::App);
        assert_eq!((shown(controller), typed(controller)), (vec![], vec![1]));
        finish(controller, 1, "입력란의 글");
        stop(controller);
        assert_eq!(saved(controller), ["입력란의 글"]);
    }

    #[test]
    fn discarding_removes_only_what_was_said_last() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, "남는 글");
        let usage = || controller.records.lock().unwrap().usage.clone();
        let before = usage();
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1, 0);
        finish(controller, 1, "버리는 글");
        stop(controller);
        assert_ne!(usage(), before);
        controller.discard(Source::App);
        assert_eq!((saved(controller), usage()), (vec!["남는 글".to_owned()], before.clone()));

        start(controller, false, Source::App, true, 2);
        controller.start_segment(2, 0);
        finish(controller, 2, "버리는 글");
        stop(controller);
        controller.discard(Source::App);
        assert_eq!((saved(controller), after_restart(&dir)), (vec!["남는 글".to_owned()], vec!["남는 글".to_owned()]));
        assert!(controller.view.segments().is_empty() && controller.view.read(|s| s.session.is_none()));
        assert_eq!(usage(), before);
    }

    #[test]
    fn discarding_keeps_earlier_words_that_are_still_being_transcribed() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        stop(controller);
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1, 0);
        stop(controller);
        controller.discard(Source::App);
        assert_eq!(shown(controller), [0]);
        finish(controller, 0, "먼저 한 말");
        finish(controller, 1, "버린 말");
        assert_eq!(saved(controller), ["먼저 한 말"]);
    }

    #[test]
    fn a_record_deleted_before_its_last_words_are_ready_does_not_come_back() {
        let (controller, dir) = controller();
        let old = dictate(controller, Source::App, 0, "먼저 지운 글");
        controller.delete_record(old);
        let id = start(controller, false, Source::App, true, 1);
        controller.start_segment(1, 0);
        finish(controller, 1, "앞 구간");
        controller.start_segment(2, 0);
        stop(controller);
        controller.delete_record(id);
        finish(controller, 2, "늦은 구간");
        assert!(saved(controller).is_empty() && !exists(record_file(&dir, id, "jsonl")));

        // 되돌리면 방금 지운 기록이 돌아온다.
        controller.act(Command::RestoreRecord);
        assert_eq!(saved(controller), ["앞 구간"]);
        controller.delete_record(id);
        assert!(after_restart(&dir).is_empty());
    }

    #[test]
    fn undo_does_not_bring_back_another_record() {
        let (controller, _dir) = controller();
        let old = dictate(controller, Source::App, 0, "먼저 지운 글");
        controller.delete_record(old);
        // 확정된 구간이 없어 파일도 없는 기록.
        let id = start(controller, false, Source::App, true, 1);
        controller.start_segment(1, 0);
        stop(controller);
        controller.delete_record(id);
        controller.act(Command::RestoreRecord);
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn undo_brings_back_words_that_were_never_saved() {
        let (controller, dir) = controller();
        let opened = Arc::new(Mutex::new(0));
        let count = opened.clone();
        controller
            .view
            .attach(Box::new(move |event| *count.lock().unwrap() += i32::from(matches!(event, Event::Reopen))));
        controller.set_visible(true);
        controller.change([Change::Keep(Keep::Never)]);
        let id = dictate(controller, Source::App, 0, "남기지 않은 글");
        controller.delete_record(id);
        assert!(shown(controller).is_empty());
        controller.act(Command::RestoreRecord);
        assert_eq!((shown(controller), *opened.lock().unwrap()), (vec![0], 1));
        assert_eq!(controller.view.segments()[0].text, "남기지 않은 글");
        // 되돌려도 남기지 않고, 이어서 말할 수 있다.
        assert!(saved(controller).is_empty() && after_restart(&dir).is_empty());
        assert_eq!(start(controller, true, Source::App, true, 1), id);
        stop(controller);

        // 두 번 되돌리거나, 새로 말하기 시작한 뒤에는 되돌리지 않는다.
        controller.act(Command::RestoreRecord);
        assert_eq!(*opened.lock().unwrap(), 1);
        controller.delete_record(id);
        let next = dictate(controller, Source::App, 2, "새 글");
        controller.act(Command::RestoreRecord);
        assert_eq!((shown(controller), *opened.lock().unwrap()), (vec![2], 1));
        controller.delete_record(next);
        controller.set_visible(false);
        assert!(controller.sessions.lock().unwrap().trashed.is_none());
        controller.set_visible(true);
        let last = dictate(controller, Source::App, 3, "마지막 글");
        controller.delete_record(last);
        controller.act(Command::ClearRecords);
        controller.act(Command::RestoreRecord);
        assert!(shown(controller).is_empty());
    }

    #[test]
    fn undo_saves_again_what_could_not_be_saved() {
        let (controller, dir) = controller();
        let folder = dir.path().join("files/records");
        fs::remove_dir_all(&folder).unwrap();
        let id = dictate(controller, Source::App, 0, "저장하지 못한 글");
        assert!(saved(controller).is_empty());
        controller.delete_record(id);
        fs::create_dir_all(&folder).unwrap();
        controller.act(Command::RestoreRecord);
        assert_eq!((shown(controller), saved(controller)), (vec![0], vec!["저장하지 못한 글".to_owned()]));
        assert_eq!(after_restart(&dir), ["저장하지 못한 글"]);
    }

    #[test]
    fn undo_that_brings_nothing_back_says_so() {
        let (controller, _dir) = controller();
        let notices = notices(controller);
        controller.act(Command::RestoreRecord);
        assert_eq!(*notices.lock().unwrap(), ["기록을 복구하지 못했습니다"]);
    }

    #[test]
    fn a_record_deleted_while_it_is_being_finished_does_not_come_back() {
        let (controller, dir) = controller();
        let first = dictate(controller, Source::App, 0, "하나.");
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1, 0);
        stop(controller);
        dictate(controller, Source::App, 2, "뒤의 글");
        controller.delete_record(first);
        finish(controller, 1, "둘.");
        assert_eq!((saved(controller), after_restart(&dir)), (vec!["뒤의 글".to_owned()], vec!["뒤의 글".to_owned()]));
    }

    #[test]
    fn what_is_said_after_clearing_the_records_is_saved() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, "지난 글");
        start(controller, false, Source::App, true, 1);
        controller.start_segment(1, 0);
        finish(controller, 1, "지운 글");
        controller.start_segment(2, 0);
        controller.clear_records();
        // 말하는 중인 구간만 남는다.
        assert_eq!(shown(controller), [2]);
        finish(controller, 2, "하던 말.");
        controller.start_segment(3, 0);
        finish(controller, 3, "새 말.");
        stop(controller);
        assert_eq!(
            (saved(controller), after_restart(&dir)),
            (vec!["하던 말. 새 말.".to_owned()], vec!["하던 말. 새 말.".to_owned()])
        );

        controller.clear_records();
        assert!(saved(controller).is_empty() && shown(controller).is_empty());
        assert!(controller.view.read(|s| s.session.is_none()));
    }

    #[test]
    fn nothing_is_kept_when_the_user_or_a_test_asks_so() {
        let (controller, dir) = controller();
        start(controller, false, Source::App, false, 0);
        controller.start_segment(0, 0);
        finish(controller, 0, "시험");
        stop(controller);
        assert!(saved(controller).is_empty() && controller.records.lock().unwrap().usage.is_empty());

        controller.change([Change::Keep(Keep::Never)]);
        let id = dictate(controller, Source::App, 1, "남기지 않는 글");
        assert!(saved(controller).is_empty() && !exists(record_file(&dir, id, "jsonl")));
        assert_eq!(controller.records.lock().unwrap().usage.len(), 1);
    }

    #[test]
    fn the_last_record_is_removed_too_when_the_user_stops_keeping_them() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, "방금 받아쓴 글");
        controller.change([Change::Keep(Keep::Never)]);
        assert!(saved(controller).is_empty());
        assert_eq!(fs::read_dir(dir.path().join("files/records")).unwrap().count(), 0);
        // 화면에는 남아 있어 이어서 말할 수 있다.
        assert_eq!(shown(controller), [0]);
    }

    #[test]
    fn records_expire_without_restarting_the_app() {
        let (controller, _dir) = controller();
        controller.change([Change::Keep(Keep::Day)]);
        let add_old = || {
            let segment = Segment { state: SegmentState::Done, text: "옛 글".to_owned(), ..Segment::default() };
            let old = Record { id: now() - 25 * 60 * 60 * 1000, segments: vec![segment], ..Record::default() };
            controller.records.lock().unwrap().save(&old).unwrap();
            assert_eq!(saved(controller), ["옛 글"]);
        };
        add_old();
        controller.set_visible(false);
        controller.set_visible(true);
        assert!(saved(controller).is_empty());
        add_old();
        start(controller, false, Source::App, true, 0);
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn a_name_given_while_talking_is_saved_with_the_record() {
        let (controller, _dir) = controller();
        let id = start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        controller.name_speaker(id, 1, "민지");
        finish(controller, 0, "글");
        stop(controller);
        let names = || controller.records.lock().unwrap().load(id).unwrap().names;
        assert_eq!(names(), [(1, "민지".to_owned())]);

        // 새로 말하기 시작한 뒤에 붙인 이름도 남는다.
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1, 0);
        stop(controller);
        start(controller, false, Source::App, true, 2);
        controller.name_speaker(id, 1, "수아");
        finish(controller, 1, "글");
        assert_eq!(names(), [(1, "수아".to_owned())]);
        controller.delete_record(id);
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn a_guessed_name_gives_way_to_the_user() {
        for name in ["수아", ""] {
            let (controller, _dir) = controller();
            let id = start(controller, false, Source::App, true, 0);
            controller.start_segment(0, 0);
            finish(controller, 0, "글");
            stop(controller);
            let guessed = [(1, "민지"), (2, "지은")].map(|(speaker, name)| (speaker, name.to_owned()));
            controller.move_speaker(id, |record| {
                record.guessed = guessed.to_vec();
                true
            });
            controller.name_speaker(id, 1, name);
            let record = controller.records.lock().unwrap().load(id).unwrap();
            assert_eq!(record.guessed, guessed[1..]);
            assert_eq!(record.names.len(), usize::from(!name.is_empty()));
        }
    }

    #[test]
    fn the_last_words_are_not_lost_when_a_new_dictation_starts_at_the_same_time() {
        let (controller, dir) = controller();
        const ROUNDS: i32 = 300;
        for round in 0..ROUNDS {
            let id = round * 2;
            start(controller, false, Source::App, true, id);
            controller.start_segment(id, 0);
            stop(controller);
            thread::scope(|scope| {
                scope.spawn(|| finish(controller, id, &format!("{round}번")));
                scope.spawn(|| start(controller, false, Source::App, true, id + 1));
            });
            stop(controller);
        }
        let expected: Vec<String> = (0..ROUNDS).rev().map(|round| format!("{round}번")).collect();
        assert_eq!(saved(controller), expected);
        assert_eq!(after_restart(&dir), expected);
    }

    #[test]
    fn the_user_is_told_when_a_record_cannot_be_saved() {
        let (controller, dir) = controller();
        let notices = notices(controller);
        let id = start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        // 같은 이름의 폴더가 있으면 파일을 쓸 수 없다.
        fs::create_dir(record_file(&dir, id, "tmp")).unwrap();
        stop(controller);
        finish(controller, 0, "글");
        assert!(saved(controller).is_empty());
        assert_eq!(notices.lock().unwrap().len(), 1, "{notices:?}");

        // 쓸 수 있게 되면 앱으로 돌아왔을 때 다시 저장한다. 그 사이에 새로 말하기 시작했어도 같다.
        start(controller, false, Source::App, true, 1);
        stop(controller);
        fs::remove_dir(record_file(&dir, id, "tmp")).unwrap();
        controller.set_visible(false);
        controller.set_visible(true);
        assert_eq!((saved(controller), after_restart(&dir)), (vec!["글".to_owned()], vec!["글".to_owned()]));
        assert_eq!(notices.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_record_that_could_not_be_saved_is_saved_when_the_app_is_opened() {
        let (controller, dir) = controller();
        let id = start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        fs::create_dir(record_file(&dir, id, "tmp")).unwrap();
        stop(controller);
        finish(controller, 0, "글");
        assert!(saved(controller).is_empty());
        fs::remove_dir(record_file(&dir, id, "tmp")).unwrap();
        // 숨길 때 모델을 닫으면서도 저장하므로, 숨기지 않고 연다.
        controller.set_visible(true);
        assert_eq!(saved(controller), ["글"]);
    }

    #[test]
    fn words_are_saved_when_the_last_segment_was_only_noise() {
        let (controller, dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        controller.start_segment(1, 0);
        stop(controller);
        finish(controller, 0, "글");
        assert!(saved(controller).is_empty() && controller.in_use());
        controller.drop_segment(1);
        assert_eq!((saved(controller), after_restart(&dir)), (vec!["글".to_owned()], vec!["글".to_owned()]));
        assert!(!controller.in_use());
    }

    #[test]
    fn words_are_saved_when_the_speakers_will_not_be_known() {
        let (controller, _dir) = controller();
        // 시작할 때 화자 구분을 설정에 맞추면서도 기다리던 화자를 그만둔다.
        controller.settle();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        controller.edit(0, |s| (s.state, s.text, s.labeling) = (SegmentState::Done, "글".to_owned(), true));
        stop(controller);
        assert!(saved(controller).is_empty() && controller.in_use());
        controller.stop_labeling();
        assert_eq!(saved(controller), ["글"]);
        assert!(!controller.in_use());
    }

    #[test]
    fn words_that_are_not_kept_never_join_a_saved_record() {
        for source in [Source::App, Source::Keyboard] {
            for first_saved in [true, false] {
                let (controller, dir) = controller();
                let mut records = Vec::new();
                for (id, saves, text) in [(0, first_saved, "앞의 글"), (1, !first_saved, "뒤의 글")] {
                    records.push(start(controller, true, source, saves, id));
                    controller.start_segment(id, 0);
                    finish(controller, id, text);
                    stop(controller);
                }
                assert_ne!(records[0], records[1], "{source:?}");
                let expected = [if first_saved { "앞의 글" } else { "뒤의 글" }];
                assert_eq!(saved(controller), expected, "{source:?}");
                assert_eq!(after_restart(&dir), expected, "{source:?}");
            }
        }
    }

    /// 마지막으로 앱에서 받아쓴 기록이 25시간 전의 것이 되게 한다.
    fn make_old(controller: &Controller) -> u64 {
        let old = now() - 25 * 60 * 60 * 1000;
        let mut sessions = controller.sessions.lock().unwrap();
        let record = &mut sessions.live.as_mut().unwrap().record;
        let mut records = controller.records.lock().unwrap();
        records.save(&Record { id: record.id, ..Record::default() }).unwrap();
        record.id = old;
        record.segments.iter_mut().for_each(|segment| segment.started_at = old);
        records.save(record).unwrap();
        old
    }

    #[test]
    fn what_is_said_after_a_record_expired_goes_to_a_new_one() {
        let (controller, _dir) = controller();
        dictate(controller, Source::App, 0, "옛 글");
        let old = make_old(controller);
        controller.change([Change::Keep(Keep::Day)]);
        assert_ne!(start(controller, true, Source::App, true, 1), old);
        controller.start_segment(1, 0);
        stop(controller);
        finish(controller, 1, "새 글");
        controller.tidy_records();
        assert_eq!(saved(controller), ["새 글"]);
    }

    #[test]
    fn a_record_does_not_expire_while_it_is_continued() {
        let (controller, dir) = controller();
        dictate(controller, Source::App, 0, "앞의 글");
        let old = make_old(controller);
        assert_eq!(start(controller, true, Source::App, true, 1), old);
        controller.start_segment(1, 0);
        controller.change([Change::Keep(Keep::Day)]);
        // 이때 앱이 갑자기 끝나도 앞의 글이 남는다.
        assert_eq!((saved(controller), after_restart(&dir)), (vec!["앞의 글".to_owned()], vec!["앞의 글".to_owned()]));
        stop(controller);
        finish(controller, 1, "뒤의 글");
        controller.tidy_records();
        // 두는 기간은 마지막으로 말한 때부터 센다.
        assert_eq!(saved(controller), ["앞의 글 뒤의 글"]);
        assert_eq!(after_restart(&dir), ["앞의 글 뒤의 글"]);
        for segment in &mut controller.sessions.lock().unwrap().live.as_mut().unwrap().record.segments {
            segment.started_at = old;
        }
        controller.sessions.lock().unwrap().live.as_mut().unwrap().changed = true;
        controller.tidy_records();
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn a_segment_put_back_while_the_text_is_refined_stays_so() {
        let (controller, _dir) = controller();
        let id = dictate(controller, Source::App, 0, "음, 네.");
        let mut sessions = controller.sessions.lock().unwrap();
        sessions.live.as_mut().unwrap().refining = Refining::Needed;
        let older = sessions.take_unrefined(true).unwrap();
        drop(sessions);
        controller.act(Command::UseSaid { record: id, segment: 0, said: true });
        assert!(controller.sessions.lock().unwrap().put_refined(older).is_empty());
        assert_eq!(controller.view.segments()[0].text, "음, 네.");
        assert_eq!(saved(controller), ["음, 네."]);
    }

    #[test]
    fn a_similar_word_is_changed_from_the_record_and_from_the_keyboard() {
        let offer = || {
            let [heard, text, wrong, right] = ["김민수가", "김민서가", "김민수", "김민서"].map(str::to_owned);
            Offer { heard, text, wrong, right }
        };
        for source in [Source::App, Source::Keyboard] {
            let (controller, _dir) = controller();
            controller.settle();
            let id = start(controller, false, source, true, 0);
            controller.start_segment(0, 0);
            stop(controller);
            controller.edit(0, |s| s.offers = vec![offer()]);
            finish(controller, 0, "김민수가 왔어요.");
            let saved = || {
                let record = controller.saved_records().into_iter().find(|record| record.id == id).unwrap();
                record.segments[0].clone()
            };
            // 바꾸지 않은 말은 적힌 그대로 저장하고, 앱을 다시 열어도 바꿀 수 있다.
            assert_eq!((saved().text.as_str(), fix::offers(&saved()).len()), ("김민수가 왔어요.", 1), "{source:?}");
            if source == Source::App {
                controller.act(Command::TakeOffer { record: id, offer: offer() });
            } else {
                controller.take_typed(&[0], &offer());
            }
            let segment = saved();
            assert_eq!((segment.text.as_str(), fix::offers(&segment).len()), ("김민서가 왔어요.", 0), "{source:?}");
            let guess = fix::guesses(&segment).remove(0);
            assert_eq!(guess.said, "김민수가");
            // 되돌리면 다시 제안이 되고, 다시 바꾸지 않을 짝으로 적지는 않는다.
            let (start, end) = (guess.range.start, guess.range.end);
            let old = segment.text[guess.range].to_owned();
            controller.act(Command::RejectGuess { record: id, segment: 0, start, end, old });
            assert_eq!((saved().text.as_str(), fix::offers(&saved()).len()), ("김민수가 왔어요.", 1), "{source:?}");
            let past = controller.learned.lessons(|all| all.past("김민수", "김민서", &controller.learned.key));
            assert_eq!(past, lessons::Past::New);
        }
    }

    #[test]
    fn a_similar_word_is_changed_in_the_whole_record_and_put_back_at_once() {
        let (controller, _dir) = controller();
        controller.settle();
        let [heard, text, wrong, right] = ["김민수가", "김민서가", "김민수", "김민서"].map(str::to_owned);
        let offer = Offer { heard, text, wrong, right };
        let id = start(controller, false, Source::App, true, 0);
        let said = ["김민수가 왔어요.", "네, 들어오라고 하세요.", "김민수는 내일도 와요. 김민수가 그랬어요."];
        for (at, _) in (0..).zip(said) {
            controller.start_segment(at, 0);
        }
        stop(controller);
        for (at, text) in (0..).zip(said) {
            // 음성 모델이 한 구간에서만 그 단어로 들었어도, 그 기록의 같은 말을 모두 바꾼다.
            controller.edit(at, |s| s.offers.extend((at == 0).then(|| offer.clone())));
            finish(controller, at, text);
        }
        let texts = || {
            let record = controller.saved_records().into_iter().find(|record| record.id == id).unwrap();
            record.segments.into_iter().map(|segment| segment.text).collect::<Vec<_>>()
        };
        controller.act(Command::TakeOffer { record: id, offer: offer.clone() });
        assert_eq!(texts(), ["김민서가 왔어요.", "네, 들어오라고 하세요.", "김민서는 내일도 와요. 김민서가 그랬어요."]);
        // 여러 곳을 바꿔도 한 번 누른 것이다.
        let past = || controller.learned.lessons(|all| all.past("김민수", "김민서", &controller.learned.key));
        assert_eq!(past(), lessons::Past::New);
        controller.act(Command::UndoFix);
        assert_eq!(texts(), said);
        // 되돌렸으면 고른 것으로 세지 않는다. 그래서 거듭해도 다음부터 저절로 바꾸지 않는다.
        controller.act(Command::TakeOffer { record: id, offer: offer.clone() });
        assert_eq!(past(), lessons::Past::New);
        controller.act(Command::UndoFix);
        assert_eq!((texts(), past()), (said.map(str::to_owned).to_vec(), lessons::Past::New));
        // 하나씩 되돌려도, 두 번 골라 저절로 바꾸던 짝이어도 다시 제안한다.
        for taps in [0, 1] {
            (0..taps).for_each(|_| controller.tap_offer(&offer));
            controller.act(Command::TakeOffer { record: id, offer: offer.clone() });
            assert_eq!(past(), if taps == 1 { lessons::Past::Chosen } else { lessons::Past::New });
            for segment in [0, 2, 2] {
                let record = controller.saved_records().into_iter().find(|record| record.id == id).unwrap();
                let text = &record.segments[segment as usize].text;
                let range = fix::guesses(&record.segments[segment as usize]).remove(0).range;
                let (start, end, old) = (range.start, range.end, text[range].to_owned());
                controller.act(Command::RejectGuess { record: id, segment, start, end, old });
                assert_eq!(past(), lessons::Past::New);
            }
            assert_eq!(texts(), said);
        }
    }

    #[test]
    fn a_fixed_word_is_saved_and_the_same_mistake_can_be_fixed_everywhere() {
        for open in [true, false] {
            let (controller, dir) = controller();
            controller.settle();
            let offers = Arc::new(Mutex::new(Vec::new()));
            let sink = offers.clone();
            controller.view.set_visible(true);
            controller.view.attach(Box::new(move |event| {
                if let Event::Alike(offer) = event {
                    sink.lock().unwrap().push(offer);
                }
            }));
            let id = start(controller, false, Source::App, true, 0);
            for (segment, text) in
                ["기한서를 봤어요.", "기안소는 어디 있어요?", "귀안서랑 기안소예요."].iter().enumerate()
            {
                controller.start_segment(segment as i32, 0);
                finish(controller, segment as i32, text);
            }
            stop(controller);
            if !open {
                // 새로 말하면 앞의 받아쓰기는 파일에만 남는다.
                dictate(controller, Source::App, 9, "딴 얘기예요.");
            }
            let texts = || {
                let record = Records::open(&dir.path().join("files")).load(id).unwrap();
                record.segments.iter().map(|s| s.text.clone()).collect::<Vec<_>>()
            };
            let before = texts();
            let fix_text = |old: &str, text: &str, listed| {
                let (record, segment, old, text) = (id, 0, old.to_owned(), text.to_owned());
                controller.act(Command::FixText { record, segment, start: 0, end: old.len(), old, text, listed });
            };
            let fix = |old: &str, text: &str| fix_text(old, text, true);
            // 고르는 사이에 글이 바뀌었으면 고치지 않는다.
            fix("기안서", "품의서");
            assert_eq!(texts(), before);
            fix("기한서", "기안서");
            assert_eq!(texts()[0], "기안서를 봤어요.");
            let offer = offers.lock().unwrap().pop().unwrap();
            let forms: Vec<_> = offer.forms.iter().map(|form| (form.form.as_str(), form.count)).collect();
            assert_eq!((offer.record, forms), (id, vec![("기안소", 2), ("귀안서", 1)]), "open={open}");

            let once = texts();
            let words = || {
                let records = controller.records.lock().unwrap();
                records.dictionary.iter().map(|e| (e.word.clone(), e.heard.join(","))).collect::<Vec<_>>()
            };
            let entry = |heard: &str| vec![("기안서".to_owned(), heard.to_owned())];
            assert!(offer.listed && offer.listable && offer.forms.iter().all(|form| form.listable));
            // 한 곳만 고친 것으로는 고치기 전의 모양을 사전에 넣지 않는다.
            assert_eq!(words(), entry(""));
            let forms = vec!["기안소".to_owned()];
            let (wrong, right) = (offer.wrong, offer.right);
            let listed = vec![wrong.clone(), "기안소".to_owned()];
            let alike = |forms| Command::FixAlike {
                record: id,
                wrong: wrong.clone(),
                right: right.clone(),
                forms,
                listed: listed.clone(),
            };
            controller.act(alike(forms));
            assert_eq!(words(), entry("기한서,기안소"));
            assert_eq!(texts(), ["기안서를 봤어요.", "기안서는 어디 있어요?", "귀안서랑 기안서예요."]);
            controller.act(Command::Search("기안서예요".to_owned()));
            controller.act(Command::UndoFix);
            assert_eq!(texts(), once);
            assert_eq!(words(), entry(""));
            // 한 번만 되돌린다.
            controller.act(Command::UndoFix);
            assert_eq!(texts(), once);
            // 고칠 곳이 없었으면 사전에 넣지 않고, 앞에서 고친 글도 되돌리지 않는다.
            fix_text("기안서", "기한서", false);
            let again = texts();
            controller.act(alike(vec!["없는모양".to_owned()]));
            controller.act(Command::UndoFix);
            assert_eq!((texts(), words()), (again, entry("")));
            fix("기한서", "기안서");
            controller.act(Command::UseSaid { record: id, segment: 0, said: true });
            assert_eq!(texts(), before);
        }
    }

    #[test]
    fn the_next_words_are_heard_after_the_corrected_text() {
        let (controller, _dir) = controller();
        let id = start(controller, false, Source::App, true, 0);
        for (segment, text) in ["음 기한서를 봤어요.", "입행 축제는 언제 해요?"].iter().enumerate() {
            controller.start_segment(segment as i32, 0);
            finish(controller, segment as i32, text);
        }
        let spoken = |id: i32, text: &str| Arc::new(Spoken { id, text: text.to_owned(), ..Spoken::default() });
        let before = vec![spoken(0, "음 기한서를 봤어요."), spoken(1, "입행 축제는 언제 해요?")];
        let options = AsrOptions { before, ..AsrOptions::default() };
        let texts = |live| {
            let options = controller.with_corrected(&options, live);
            options.before.iter().map(|spoken| spoken.text.clone()).collect::<Vec<_>>()
        };
        assert!(matches!(controller.with_corrected(&options, true), Cow::Borrowed(_)));
        // 받아쓰는 도중에 고친 글을 바로 쓴다. 자동 포맷이 뺀 "음"은 남는다.
        let (old, text) = ("기한서".to_owned(), "기안서".to_owned());
        let shown = controller.view.segments()[0].text.clone();
        let start = shown.find(&old).unwrap();
        let end = start + old.len();
        controller.act(Command::FixText { record: id, segment: 0, start, end, old, text, listed: false });
        assert_eq!(texts(true), ["음 기안서를 봤어요.", "입행 축제는 언제 해요?"]);
        // 파일의 구간은 번호가 같아도 다른 말이다.
        assert_eq!(texts(false)[0], "음 기한서를 봤어요.");
        let entry = dictionary::Entry { word: "이펭 축제".to_owned(), heard: Vec::new() };
        controller.records.lock().unwrap().save_word(None, entry).unwrap();
        assert_eq!(texts(true), ["음 기안서를 봤어요.", "이펭 축제는 언제 해요?"]);
        assert_eq!(texts(false)[1], "이펭 축제는 언제 해요?");
        stop(controller);
    }

    #[test]
    fn a_model_is_replaced_only_after_the_last_words_are_ready() {
        for _ in 0..50 {
            let (controller, _dir) = controller();
            // 앞선 받아쓰기의 전사가 화면 밖에 남아 있을 때도 기다린다.
            start(controller, false, Source::App, true, 0);
            controller.start_segment(0, 0);
            stop(controller);
            start(controller, false, Source::App, true, 1);
            controller.start_segment(1, 0);
            let (sender, replaced) = mpsc::channel();
            let waiting = thread::spawn(move || {
                let _recording = controller.wait_for_dictation();
                sender.send(saved(controller)).unwrap();
            });
            stop(controller);
            finish(controller, 1, "뒤의 글");
            assert!(replaced.recv_timeout(Duration::from_millis(5)).is_err() && controller.in_use());
            finish(controller, 0, "앞의 글");
            assert_eq!(replaced.recv(), Ok(vec!["뒤의 글".to_owned(), "앞의 글".to_owned()]));
            waiting.join().unwrap();
            assert!(!controller.in_use());
        }
    }

    #[test]
    fn dictations_and_deletions_at_the_same_time_leave_nothing_behind() {
        let (controller, dir) = controller();
        for id in 0..200 {
            let record = start(controller, false, Source::App, true, id);
            controller.start_segment(id, 0);
            stop(controller);
            thread::scope(|scope| {
                scope.spawn(|| finish(controller, id, "글"));
                scope.spawn(|| controller.delete_record(record));
            });
            assert!(saved(controller).is_empty() && !exists(record_file(&dir, record, "jsonl")));
        }
        assert!(after_restart(&dir).is_empty() && !controller.in_use());
    }

    #[test]
    fn words_discarded_while_they_are_refined_are_not_saved() {
        let (controller, dir) = controller();
        let (id, last) = long_dictation(controller);
        while_refining(controller, last, || {
            assert!(controller.in_use(), "the text is already refined");
            controller.discard(Source::App);
        });
        assert!(saved(controller).is_empty() && !exists(record_file(&dir, id, "jsonl")));
        assert!(after_restart(&dir).is_empty() && controller.view.segments().is_empty() && !controller.in_use());
    }

    #[test]
    fn discarding_at_the_same_time_as_the_last_result_saves_nothing_discarded() {
        // 새 기록이면 모두 없어지고, 이어 말한 기록이면 앞의 글만 남는다.
        for resume in [false, true] {
            let (controller, dir) = controller();
            let kept = if resume { vec!["남는 글".to_owned()] } else { Vec::new() };
            if resume {
                dictate(controller, Source::App, 0, "남는 글");
            }
            for id in 1..=200 {
                start(controller, resume, Source::App, true, id);
                controller.start_segment(id, 0);
                stop(controller);
                thread::scope(|scope| {
                    scope.spawn(|| finish(controller, id, "버린 글"));
                    scope.spawn(|| controller.discard(Source::App));
                });
                assert_eq!(saved(controller), kept, "{id}");
                assert!(!controller.in_use());
            }
            assert_eq!(after_restart(&dir), kept);
        }
    }

    #[test]
    fn the_app_keeps_working_until_its_last_words_are_ready() {
        for next in [Source::Keyboard, Source::App] {
            let (controller, _dir) = controller();
            let working = || controller.view.work();
            start(controller, false, Source::App, true, 0);
            controller.start_segment(0, 0);
            assert!(working().listening);
            controller.edit(0, |s| s.state = SegmentState::Queued);
            controller.view.update(|s| s.pending_finals = 1);
            stop(controller);
            assert!(working().transcribing && !working().listening);
            // 앞의 글이 끝나기 전에 새로 말하고, 새로 말한 것은 먼저 끝난다.
            start(controller, false, next, true, 1);
            assert!(working().transcribing, "{next:?}");
            assert_eq!(working().listening, next == Source::App);
            stop(controller);
            assert!(working().transcribing, "{next:?}");
            controller.edit(0, |s| (s.state, s.labeling) = (SegmentState::Done, true));
            controller.view.update(|s| s.pending_finals = 0);
            assert!(working().transcribing, "{next:?}");
            controller.edit(0, |s| s.labeling = false);
            assert!(working().idle(), "{next:?}");
        }
        // 음성 키보드의 글만 남았으면 앱이 할 일이 아니다.
        let (controller, _dir) = controller();
        start(controller, false, Source::Keyboard, true, 0);
        controller.start_segment(0, 0);
        stop(controller);
        assert!(controller.view.work().idle() && controller.busy());
    }

    #[test]
    fn words_are_attributed_to_the_dictation_they_were_said_in() {
        let (controller, _dir) = controller();
        let spoken = start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        stop(controller);
        let typed = start(controller, false, Source::Keyboard, true, 1);
        controller.start_segment(1, 0);
        let owner = |id| controller.owner(id).map(|owner| (owner.record, owner.source));
        assert_eq!(owner(0), Some((spoken, Source::App)));
        assert_eq!(owner(1), Some((typed, Source::Keyboard)));
        stop(controller);
        controller.discard(Source::Keyboard);
        assert_eq!((owner(0), owner(1)), (Some((spoken, Source::App)), None));
    }

    #[test]
    fn a_speaker_number_is_reserved_only_when_several_people_spoke() {
        let (controller, _dir) = controller();
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        let turn = |speaker| SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 };
        controller.edit(0, |s| s.turns = vec![turn(1)]);
        assert_eq!(controller.owner(0).unwrap().speakers, 0);
        controller.edit(0, |s| s.turns = vec![turn(1), turn(2)]);
        assert_eq!(controller.owner(0).unwrap().speakers, 2);
    }

    /// 두 사람이 번갈아 말한 글. 구간마다 화자가 한 명이다.
    fn talk(controller: &'static Controller, first: i32, lines: &[(i32, &str)]) {
        for (id, &(speaker, text)) in (first..).zip(lines) {
            controller.start_segment(id, 0);
            finish(controller, id, text);
            controller.edit(id, |s| {
                s.audio_ms = 1000;
                s.hear(vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 }]);
            });
        }
    }

    /// 구간마다의 화자.
    fn speakers(segments: &[Segment]) -> Vec<i32> {
        segments.iter().flat_map(|segment| &segment.turns).map(|turn| turn.speaker).collect()
    }

    #[test]
    fn merged_speakers_stay_one_while_talking_goes_on() {
        let (controller, dir) = controller();
        let record = start(controller, false, Source::App, true, 0);
        talk(controller, 0, &[(1, "하나."), (2, "둘."), (3, "셋.")]);
        controller.act(Command::MoveSpeaker { record, from: Some(3), to: Some(1), reach: Reach::All });
        assert_eq!(speakers(&controller.view.segments()), [1, 2, 1]);
        // 아직 마치지 않은 받아쓰기도 갑자기 끝나면 바꾼 대로 남는다.
        let kept = || Records::open(&dir.path().join("files")).load(record).unwrap();
        assert_eq!(speakers(&kept().segments), [1, 2, 1]);
        // 새 사람에게 합친 번호를 주지 않는다.
        assert_eq!(controller.owner(0).unwrap().speakers, 3);
        talk(controller, 3, &[(3, "넷."), (4, "다섯.")]);
        stop(controller);
        assert_eq!(speakers(&controller.view.segments()), [1, 2, 1, 1, 4]);
        assert_eq!(speakers(&kept().segments), [1, 2, 1, 1, 4]);
        start(controller, true, Source::App, true, 5);
        talk(controller, 5, &[(3, "여섯.")]);
        stop(controller);
        assert_eq!(speakers(&kept().segments), [1, 2, 1, 1, 4, 1]);
        controller.act(Command::UndoMoveSpeaker(record));
        assert_eq!(speakers(&controller.view.segments()), [1, 2, 3, 3, 4, 3]);
        assert_eq!(speakers(&kept().segments), [1, 2, 3, 3, 4, 3]);
    }

    /// 소리에서 구한 화자. 구간마다 한 명이다.
    fn found(speakers: &[i32]) -> Found {
        let turns = |&speaker: &i32| vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 1000 }];
        (0..).zip(speakers.iter().map(turns)).collect()
    }

    fn written(id: i32, text: &str, at_ms: u64) -> Segment {
        let (text, state) = (text.to_owned(), SegmentState::Done);
        Segment { id, state, text, audio_ms: 1000, at_ms: Some(at_ms), ..Segment::default() }
    }

    fn open_import(controller: &Controller) -> Option<u64> {
        let id = controller.reserve_record();
        controller.open_import(id, origin()).then_some(id)
    }

    fn origin() -> Origin {
        Origin { name: "회의.m4a".to_owned(), length_ms: 9000, ..Origin::default() }
    }

    #[test]
    fn a_file_is_listed_only_when_all_of_it_is_written() {
        let (controller, dir) = controller();
        let record = open_import(controller).unwrap();
        assert!(open_import(controller).is_none(), "one file at a time");
        assert!(controller.write_import(record, vec![written(100, "하나.", 0), written(101, "둘.", 1000)], 2000, None));
        // 구간 사이에는 기다리는 것이 없어도 끝난 것이 아니다. 모델을 여는 쪽은 파일을 기다리지 않는다.
        assert!(controller.busy() && !controller.sessions.lock().unwrap().owes());
        assert!(saved(controller).is_empty() && !controller.view.read(|s| s.finishing));
        assert_eq!(controller.imported(record).unwrap().segments.len(), 2);
        // 갑자기 끝나면 거기까지의 글이 남는다.
        let kept = || Records::open(&dir.path().join("files")).load(record).unwrap();
        assert_eq!(kept().file.map(|file| (file.done_ms, file.done)), Some((2000, false)));

        // 그동안 앱에서 말한 글은 파일을 기다리지 않는다.
        dictate(controller, Source::App, 0, "말한 글.");
        assert_eq!(saved(controller), ["말한 글."]);
        assert!(controller.write_import(record, vec![written(102, "셋.", 2000)], 3000, None));
        let usage = controller.records.lock().unwrap().usage.len();
        assert!(controller.end_import(record, |file| file.done = true, None));
        assert!(!controller.busy() && controller.imported(record).is_none());
        assert!(saved(controller).contains(&"하나. 둘. 셋.".to_owned()));
        assert!(kept().file.unwrap().done);
        // 다른 사람의 말일 수 있어 사용량에 더하지 않고 낱말도 배우지 않는다.
        assert_eq!(controller.records.lock().unwrap().usage.len(), usage);
        assert!(!learned(&dir).contains("하나"));
    }

    #[test]
    fn the_whole_record_comes_before_the_progress_goes_away() {
        let (controller, _dir) = controller();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        controller.view.attach(Box::new(move |event| {
            let told = match event {
                Event::Record(record) => Some(format!("record {}", record.file.is_some_and(|file| file.done))),
                Event::State(state) => Some(format!("importing {}", state.importing.is_some())),
                _ => None,
            };
            sink.lock().unwrap().extend(told);
        }));
        controller.set_visible(true);
        let turn = controller.take_turn().unwrap();
        let record = open_import(controller).unwrap();
        controller.view.update(|s| s.importing = Some(Importing { record, ..Importing::default() }));
        // 글이 아직 없어도 기록을 열 수 있다.
        controller.act(Command::OpenRecord(record));
        assert!(events.lock().unwrap().contains(&"record false".to_owned()));
        assert!(controller.write_import(record, vec![written(100, "하나.", 0)], 1000, None));
        events.lock().unwrap().clear();
        assert!(controller.end_import(record, |file| file.done = true, None));
        drop(turn);
        let events = events.lock().unwrap();
        let whole = events.iter().position(|event| event == "record true").expect("the whole record is sent");
        let gone = events.iter().position(|event| event == "importing false").expect("the progress goes away");
        assert!(whole < gone, "{events:?}");
    }

    #[test]
    fn a_file_that_is_deleted_or_empty_leaves_nothing() {
        let (controller, dir) = controller();
        let record = open_import(controller).unwrap();
        assert!(controller.write_import(record, vec![written(100, "하나.", 0)], 1000, None));
        controller.delete_record(record);
        assert!(!controller.write_import(record, vec![written(101, "둘.", 1000)], 2000, None));
        assert!(!controller.end_import(record, |_| {}, None) && !controller.busy());
        assert!(after_restart(&dir).is_empty());

        let record = open_import(controller).unwrap();
        assert!(controller.write_import(record, Vec::new(), 9000, None));
        assert!(!controller.end_import(record, |file| file.done = true, None));
        assert!(!controller.busy() && after_restart(&dir).is_empty());
        assert!(!record_file(&dir, record, "jsonl").exists());
    }

    #[test]
    fn a_file_that_is_not_kept_can_be_read_until_the_next_one() {
        let (controller, dir) = controller();
        controller.view.update(|s| s.settings.keep = Keep::Never);
        let record = open_import(controller).unwrap();
        assert!(controller.write_import(record, vec![written(100, "하나.", 0)], 1000, None));
        assert!(controller.end_import(record, |file| file.done = true, None));
        assert!(!controller.busy() && !record_file(&dir, record, "jsonl").exists());
        assert_eq!(controller.view.read(|s| s.unkept), Some(record));
        assert_eq!(controller.imported(record).unwrap().segments[0].text, "하나.");
        open_import(controller).unwrap();
        assert!(controller.view.read(|s| s.unkept).is_none() && controller.imported(record).is_none());
    }

    #[test]
    fn the_speakers_of_a_file_come_at_the_end_or_not_at_all() {
        let (controller, dir) = controller();
        let kept = |record| Records::open(&dir.path().join("files")).load(record).unwrap();
        for stopped in [false, true] {
            let record = open_import(controller).unwrap();
            assert!(controller.write_import(record, vec![written(0, "하나.", 0), written(1, "둘.", 1000)], 2000, None));
            {
                // 화자 구분 모델에 알리고 기다리는 것처럼 한다.
                let mut sessions = controller.sessions.lock().unwrap();
                let file = sessions.file.as_mut().unwrap();
                (file.reading, file.looking.asked) = (false, 1);
                file.touch();
            }
            assert!(controller.busy());
            if stopped {
                controller.skip_speakers();
            } else {
                controller.on_sound_speakers(record, found(&[2, 1]));
            }
            assert!(!controller.busy());
            assert_eq!(speakers(&kept(record).segments), if stopped { vec![] } else { vec![1, 2] });
        }
    }

    #[test]
    fn one_fixed_place_is_told_and_undone_with_its_word() {
        let (controller, dir) = controller();
        controller.settle();
        let id = dictate(controller, Source::App, 0, "기한서를 봤어요.");
        let told = Arc::new(Mutex::new(Vec::new()));
        let sink = told.clone();
        controller.view.set_visible(true);
        controller.view.attach(Box::new(move |event| match event {
            Event::Fixed { more } => sink.lock().unwrap().push(format!("fixed {more}")),
            Event::Notice(text) => sink.lock().unwrap().push(text),
            Event::Alike(_) => sink.lock().unwrap().push("alike".to_owned()),
            _ => {}
        }));
        let text = || Records::open(&dir.path().join("files")).load(id).unwrap().segments[0].text.clone();
        let words = || controller.records.lock().unwrap().dictionary.len();
        let fix = |old: &str, text: &str, listed| {
            let (record, end, old, text) = (id, old.len(), old.to_owned(), text.to_owned());
            controller.act(Command::FixText { record, segment: 0, start: 0, end, old, text, listed });
        };
        fix("기한서", "기안서", true);
        assert_eq!((text().as_str(), words()), ("기안서를 봤어요.", 1));
        controller.act(Command::UndoFix);
        assert_eq!((text().as_str(), words()), ("기한서를 봤어요.", 0));
        // 낱말 하나를 고친 것이 아니어도 되돌릴 수 있다.
        fix("기한서를 봤어요", "못 봤어요", false);
        assert_eq!(text(), "못 봤어요.");
        controller.act(Command::UndoFix);
        assert_eq!(text(), "기한서를 봤어요.");
        // 고르는 사이에 글이 바뀌었다.
        fix("기안서", "품의서", false);
        assert_eq!(*told.lock().unwrap(), ["fixed 0", "fixed 0", say::app::text_moved()]);
    }

    #[test]
    fn a_fix_that_could_not_be_saved_is_not_offered_elsewhere() {
        let (controller, dir) = controller();
        controller.settle();
        let id = dictate(controller, Source::App, 0, "기한서랑 기안소를 봤어요.");
        // 새로 말하면 앞의 받아쓰기는 파일에만 남는다.
        dictate(controller, Source::App, 9, "딴 얘기예요.");
        let offered = Arc::new(Mutex::new(0));
        let count = offered.clone();
        controller.view.set_visible(true);
        controller.view.attach(Box::new(move |event| {
            if let Event::Alike(_) = event {
                *count.lock().unwrap() += 1;
            }
        }));
        let fix = || {
            let (old, text) = ("기한서".to_owned(), "기안서".to_owned());
            let (record, end) = (id, old.len());
            controller.act(Command::FixText { record, segment: 0, start: 0, end, old, text, listed: true });
            (*offered.lock().unwrap(), controller.records.lock().unwrap().dictionary.len())
        };
        let block = record_file(&dir, id, "tmp");
        fs::create_dir(&block).unwrap();
        assert_eq!(fix(), (0, 0));
        assert!(controller.fixed.lock().unwrap().is_none());
        fs::remove_dir(&block).unwrap();
        assert_eq!(fix(), (1, 1));
    }

    #[test]
    fn a_fix_can_be_undone_after_the_speakers_changed() {
        let (controller, dir) = controller();
        controller.settle();
        let record = start(controller, false, Source::App, true, 0);
        talk(controller, 0, &[(1, "기한서를 봤어요."), (2, "저도요."), (1, "그래요?")]);
        stop(controller);
        let old = "기한서".to_owned();
        let (end, text) = (old.len(), "기안서".to_owned());
        controller.act(Command::FixText { record, segment: 0, start: 0, end, old, text, listed: false });
        assert_eq!(controller.view.segments()[0].text, "기안서를 봤어요.");
        controller.act(Command::MoveSpeaker { record, from: Some(1), to: Some(2), reach: Reach::All });
        controller.act(Command::UndoFix);
        let kept = Records::open(&dir.path().join("files")).load(record).unwrap().segments;
        for segments in [controller.view.segments(), kept] {
            assert_eq!(segments[0].text, "기한서를 봤어요.");
            assert_eq!(speakers(&segments), [2, 2, 2]);
        }
    }

    #[test]
    fn speakers_heard_while_talking_stay_when_the_dictation_ends() {
        let (controller, dir) = controller();
        let record = start(controller, false, Source::App, true, 0);
        talk(controller, 0, &[(1, "하나."), (2, "둘."), (3, "셋.")]);
        stop(controller);
        // 화자를 다시 구하느라 저장을 미루지 않는다.
        assert!(!controller.busy());
        let kept = Records::open(&dir.path().join("files")).load(record).unwrap();
        assert_eq!((speakers(&controller.view.segments()), speakers(&kept.segments)), (vec![1, 2, 3], vec![1, 2, 3]));
    }

    #[test]
    fn speakers_of_a_kept_record_can_be_moved_and_put_back() {
        let (first, dir) = controller();
        let record = start(first, false, Source::App, true, 0);
        talk(first, 0, &[(1, "하나."), (2, "둘."), (1, "셋."), (2, "넷.")]);
        stop(first);
        // 앱을 다시 연 뒤에 목록에서 연 기록이다.
        let files = || Records::open(&dir.path().join("files"));
        let before = files().load(record).unwrap();
        *first.records.lock().unwrap() = files();
        first.sessions.lock().unwrap().live = None;
        let onward = |segment| Reach::Onward { segment, run: 0 };
        first.act(Command::MoveSpeaker { record, from: Some(1), to: None, reach: onward(2) });
        let after = files().load(record).unwrap();
        assert_eq!(speakers(&after.segments), [1, 2, 1001, 2]);
        assert_eq!(files().summaries()[0].speakers, 3);
        // 글이 바뀌어 그 자리에 그 화자의 글이 없으면 알리기만 한다.
        let notices = notices(first);
        first.act(Command::MoveSpeaker { record, from: Some(2), to: None, reach: onward(2) });
        assert_eq!(std::mem::take(&mut *notices.lock().unwrap()).len(), 1);
        assert_eq!(files().load(record).unwrap(), after);
        first.act(Command::UndoMoveSpeaker(record));
        assert_eq!(files().load(record).unwrap(), before);
        assert!(notices.lock().unwrap().is_empty());
    }

    #[test]
    fn private_words_are_forgotten_when_they_have_been_typed() {
        let (controller, _dir) = controller();
        start(controller, false, Source::Keyboard, false, 0);
        controller.start_segment(0, 0);
        stop(controller);
        assert_eq!(typed(controller), [0]);
        finish(controller, 0, "비밀");
        assert!(typed(controller).is_empty() && controller.owner(0).is_none());

        // 말하는 동안 전사까지 끝나면 마이크가 꺼지는 때에 지운다. 녹음이 끝났다고 알리기 전에도 키보드의 것으로 남아 있어야 한다.
        start(controller, false, Source::Keyboard, false, 1);
        controller.start_segment(1, 0);
        finish(controller, 1, "비밀");
        assert_eq!(typed(controller), [1]);
        controller.end();
        assert!(typed(controller).is_empty());
        assert!(controller.view.read(|s| s.recording && s.typing()) && controller.view.work().idle());
        assert!(saved(controller).is_empty());
    }

    #[test]
    fn the_models_can_rest_when_only_the_keyboard_was_used() {
        let (controller, _dir) = controller();
        assert!(!controller.view.visible());
        controller.set_keyboard(Some(Box::new(|_| {})));
        assert!(controller.view.visible());
        controller.set_keyboard(None);
        assert!(!controller.view.visible());
    }

    fn learned(dir: &TempDir) -> String {
        fs::read_to_string(dir.path().join("files/habits.json")).unwrap_or_default()
    }

    /// 배운 글에서 이 낱말을 센 횟수. 글자로 남지 않았으면 0이다.
    fn count(dir: &TempDir, word: &str) -> u64 {
        let saved: serde_json::Value = serde_json::from_str(&learned(dir)).unwrap();
        let words = saved["words"].as_array().unwrap();
        words.iter().find(|known| known[0] == word).map_or(0, |known| known[1].as_f64().unwrap().round() as u64)
    }

    #[test]
    fn each_segment_is_learned_once() {
        let (controller, dir) = controller();
        let record = dictate(controller, Source::App, 0, "첫번째 문장");
        assert!(controller.view.read(|s| s.learned));
        assert_eq!(count(&dir, "첫번째"), 0);
        controller.act(Command::NameSpeaker { record, speaker: 1, name: "민지".to_owned() });
        start(controller, true, Source::App, true, 1);
        controller.start_segment(1, 0);
        stop(controller);
        finish(controller, 1, "두번째 문장");
        // 한 받아쓰기에서 되풀이한 말은 한 번 쓴 것이다.
        assert_eq!(["첫번째", "두번째", "문장"].map(|word| count(&dir, word)), [0; 3]);
        dictate(controller, Source::App, 2, "첫번째 문장");
        assert_eq!(["첫번째", "두번째", "문장"].map(|word| count(&dir, word)), [2, 0, 2]);
    }

    #[test]
    fn words_said_into_a_field_that_must_not_be_learned_are_only_recorded() {
        let (controller, _dir) = controller();
        start(controller, false, Source::Keyboard, true, 0);
        controller.teach_nothing(Source::Keyboard);
        controller.start_segment(0, 0);
        stop(controller);
        finish(controller, 0, "이메일은 참새");
        assert_eq!(saved(controller), ["이메일은 참새"]);
        assert!(!controller.learned.memory.has_words());
        // 다음에 말하는 칸에는 이어지지 않는다.
        dictate(controller, Source::Keyboard, 1, "보통의 칸");
        assert!(controller.learned.memory.has_words());
    }

    #[test]
    fn words_of_several_people_are_not_learned_until_the_user_is_known() {
        let (controller, _dir) = controller();
        let record = start(controller, false, Source::App, true, 0);
        for id in [0, 1] {
            controller.start_segment(id, 0);
            controller.edit(id, |s| s.turns = vec![SpeakerTurn { speaker: id + 1, start_ms: 0, end_ms: 1000 }]);
        }
        stop(controller);
        finish(controller, 0, "남의 말");
        finish(controller, 1, "나의 말");
        assert!(saved(controller).len() == 1 && !controller.learned.memory.has_words());
        controller.act(Command::MarkOwn { record, speaker: Some(2) });
        assert!(controller.learned.memory.has_words());
    }

    #[test]
    fn a_learned_ending_is_listed_forgotten_and_put_back_like_a_word() {
        let (controller, dir) = controller();
        let habits = &controller.learned.memory.habits;
        habits.change_manner(|manner| (0..30).for_each(|_| manner.count("벌써 먹었오")));
        let lesson = habits.manner().lessons().remove(0);
        assert_eq!((&*lesson.wrong, &*lesson.right), ("수고했어", "수고했오"));
        let saved = || fs::read_to_string(dir.path().join("files/habits.json")).unwrap();
        controller.act(Command::ForgetLesson { wrong: lesson.wrong.clone(), right: lesson.right.clone() });
        assert!(habits.manner().lessons().is_empty() && !saved().contains("어\":[0,30]"));
        controller.act(Command::RestoreLesson(lesson.clone()));
        assert_eq!(habits.manner().lessons(), [lesson]);
        // 낱말로는 배우지 않는다.
        assert!(controller.learned.lessons(lessons::Lessons::is_empty));
    }

    #[test]
    fn an_ending_fixed_by_hand_in_a_messenger_is_counted_and_saved() {
        let (controller, dir) = controller();
        let talk = TalkPermit::of(&Editor { talks: true, ..Editor::from_editor(1, 0) });
        let fix = |talk| controller.learn_fixes(&lessons::changes("오늘 수고했어.", "오늘 수고했오."), talk);
        let knows = || !controller.learned.memory.habits.manner().is_empty();
        fix(None);
        controller.change([Change::Lessons(false)]);
        fix(talk);
        controller.change([Change::Lessons(true)]);
        assert!(!knows());
        fix(talk);
        let file = fs::read_to_string(dir.path().join("files/habits.json")).unwrap();
        assert!(knows() && file.contains("manner") && !file.contains("수고"), "{file}");
        controller.act(Command::ForgetWords);
        assert!(!knows());
    }

    #[test]
    fn a_fixed_ending_is_never_learned_as_a_word() {
        let (controller, _dir) = controller();
        for (from, to) in [("갈거야", "갈거양"), ("수고했어", "수고했오"), ("예쁘네요", "예쁘네용")]
        {
            for next in ["내일", "모레", "회의"] {
                let said = format!("그럼 {from} {next} 봐");
                controller.learn_fixes(&lessons::changes(&said, &said.replace(from, to)), None);
            }
            assert!(controller.learned.lessons(lessons::Lessons::is_empty), "{from}");
        }
    }

    #[test]
    fn a_word_fixed_twice_by_hand_is_written_right_and_can_be_forgotten() {
        let (controller, dir) = controller();
        let file = || fs::read_to_string(dir.path().join("files/lessons.json")).unwrap_or_default();
        let fix = |next: &str| {
            let said = format!("오늘 가운누리 {next}");
            controller.learn_fixes(&lessons::changes(&said, &said.replace("가운", "가온")), None);
        };
        let put = || controller.correct("가운누리에서 봐요".to_owned(), Vec::new()).0;
        // 끄거나 기록을 두지 않으면 배우지 않는다.
        controller.change([Change::Lessons(false)]);
        fix("회의");
        controller.change([Change::Lessons(true), Change::Keep(Keep::Never)]);
        fix("회의");
        controller.change([Change::Keep(Keep::Forever)]);
        assert!(!file().contains("pair"), "{}", file());
        fix("회의");
        assert!(put().starts_with("가운누리") && !file().contains("누리"), "{}", file());
        fix("공연");
        assert_eq!(put(), "가온누리에서 봐요");
        // 고친 낱말의 짝을 기억하는 것과 낱말의 횟수를 세는 것은 따로다. 바로잡은 글의 낱말은 그 글을 저장할 때 한 번만 센다.
        assert!(!controller.learned.memory.has_words());
        assert!(!file().contains("회의") && !file().contains("공연"), "{}", file());
        // 꺼 두면 쓰지 않지만 지우지는 않는다.
        controller.change([Change::Lessons(false)]);
        assert!(put().starts_with("가운누리"));
        controller.change([Change::Lessons(true)]);
        let lesson = controller.learned.lessons(|lessons| lessons.list()[0].clone());
        controller.act(Command::ForgetLesson { wrong: lesson.wrong.clone(), right: lesson.right.clone() });
        assert!(put().starts_with("가운누리"));
        controller.act(Command::RestoreLesson(lesson));
        assert!(put().starts_with("가온누리"));
        controller.act(Command::ForgetWords);
        assert!(put().starts_with("가운누리") && !file().contains("누리"));
        // 한국어에 없는 말로 잘못 적힌 것은 한 번만 고쳐도 배운다. 지우고 사전에 직접 넣어도 고친다.
        let (wrong, right) = ("프로메태우스", "프로메테우스");
        let put = || controller.correct(format!("{wrong}가 재밌어"), Vec::new()).0;
        let [said, seen] = [wrong, right].map(|word| format!("어제 {word}를 읽었어"));
        controller.learn_fixes(&lessons::changes(&said, &seen), None);
        assert!(put().starts_with(right));
        controller.act(Command::ForgetLesson { wrong: wrong.to_owned(), right: right.to_owned() });
        assert!(put().starts_with(wrong));
        let entry = Entry { word: right.to_owned(), heard: Vec::new() };
        controller.act(Command::SaveWord { word: None, entry });
        assert!(put().starts_with(right));
    }

    #[test]
    fn a_listed_word_changed_back_by_hand_is_remembered_without_its_letters() {
        let (controller, dir) = controller();
        let rejected =
            |wrong: &str| controller.learned.lessons(|l| l.is_rejected(wrong, "로아", &controller.learned.key));
        let fix = || controller.learn_fixes(&lessons::changes("오늘 로아가 온대요", "오늘 로하가 온대요"), None);
        // 사전에 없는 말을 고친 것은 앱이 바꾼 것이 아니다.
        fix();
        assert!(!rejected("로하"));
        controller.act(Command::SaveWord { word: None, entry: Entry { word: "로아".to_owned(), heard: Vec::new() } });
        fix();
        assert!(rejected("로하") && !rejected("노아"));
        let file = fs::read_to_string(dir.path().join("files/lessons.json")).unwrap();
        assert!(!file.contains("로하"), "{file}");
        assert_eq!(controller.options(controller.view.settings(), true).vocabulary, ["로아"]);
    }

    #[test]
    fn a_name_changed_back_by_hand_is_not_put_again_by_its_sound() {
        for (word, said, now) in [
            ("이펭 축제", "어제 입행 축제가 열렸어요.", "어제 이펭 축제가 열렸어요."),
            ("에어로스미스", "저는 애어로스미스를 들어요.", "저는 에어로스미스를 들어요."),
        ] {
            let (controller, _dir) = controller();
            let entry = Entry { word: word.to_owned(), heard: Vec::new() };
            controller.act(Command::SaveWord { word: None, entry });
            let put = || controller.correct(said.to_owned(), Vec::new()).0;
            assert_eq!(put(), now, "{word}: it is written by its sound");
            controller.learn_fixes(&lessons::changes(now, said), None);
            assert_eq!(put(), said, "{word}: it was changed back");
            // 다음에 붙여 적혔어도 같다.
            let joined = said.replace("입행 축제", "입행축제");
            assert_eq!(controller.correct(joined.clone(), Vec::new()).0, joined, "{word}: it was written together");
            // 사용자가 직접 적은 표기는 시킨 대로 고친다.
            let form = if word.contains(' ') { "입행 축제" } else { "애어로스미스" };
            let entry = Entry { word: word.to_owned(), heard: vec![form.to_owned()] };
            controller.act(Command::SaveWord { word: Some(word.to_owned()), entry });
            assert_eq!(put(), now, "{word}: the user told it");
        }
    }

    /// 구간의 처음 글을 얻었고, 한글로 적힌 영어를 찾기 시작했다.
    fn hear_first(controller: &Controller, id: i32, text: &str) {
        controller.edit(id, |s| s.state = SegmentState::Queued);
        controller.on_asr(AsrEvent::First { id, result: Transcript::written(text, 1000, 100) });
    }

    #[test]
    fn the_first_text_is_shown_and_kept_while_it_is_written_again() {
        for source in [Source::App, Source::Keyboard] {
            let (controller, dir) = controller();
            start(controller, false, source, true, 0);
            controller.start_segment(0, 0);
            stop(controller);
            hear_first(controller, 0, "음 처음 글.");
            // 입력란에서는 이대로 보낼 수 있다. 앱에서는 빠지는 말을 확정할 때 보여 준다.
            let segment = match source {
                Source::App => controller.view.segments().remove(0),
                Source::Keyboard => controller.view.typed().remove(0),
            };
            let shown = if source == Source::App { "음 처음 글" } else { "처음 글" };
            assert_eq!((segment.text.as_str(), segment.pending(), controller.busy()), (shown, true, true));
            // 앱이 여기에서 종료되어도 남는다.
            assert_eq!(after_restart(&dir), ["처음 글."]);
            finish(controller, 0, "다시 받아쓴 글.");
            assert_eq!(
                (saved(controller), after_restart(&dir)),
                (vec!["다시 받아쓴 글.".to_owned()], vec!["다시 받아쓴 글.".to_owned()])
            );
        }
        // 남기지 않는 받아쓰기와 버린 받아쓰기는 남지 않는다.
        for kept in [false, true] {
            let (controller, dir) = controller();
            start(controller, false, Source::Keyboard, kept, 0);
            controller.start_segment(0, 0);
            stop(controller);
            hear_first(controller, 0, "처음 글.");
            controller.discard(Source::Keyboard);
            assert!(saved(controller).is_empty() && after_restart(&dir).is_empty(), "{kept}");
        }
    }

    /// 음성 모델이 "줘"를 "주어"로 적어도, 말하는 도중부터 말한 대로 보인다.
    #[test]
    fn a_favor_is_written_as_it_was_said_from_the_first_text_on() {
        for source in [Source::App, Source::Keyboard] {
            let (controller, _dir) = controller();
            start(controller, false, source, true, 0);
            controller.start_segment(0, 0);
            let shown = || match source {
                Source::App => controller.view.segments().remove(0).text,
                Source::Keyboard => controller.view.typed().remove(0).text,
            };
            let result = Transcript::written("문 좀 열어 주어.", 1000, 100);
            controller.on_asr(AsrEvent::Partial { id: 0, result });
            assert_eq!(shown(), "문 좀 열어 줘");
            stop(controller);
            hear_first(controller, 0, "문 좀 열어 주어.");
            assert_eq!(shown(), "문 좀 열어 줘");
            let result = Transcript::written("문 좀 열어 주어.", 1000, 100);
            controller.on_asr(AsrEvent::Final { id: 0, result, pcm: Vec::new() });
            assert_eq!(saved(controller), ["문 좀 열어 줘."]);
        }
    }

    #[test]
    fn moving_to_a_password_keeps_what_is_only_being_written_again() {
        // 다시 받아쓰지 않았으면 이미 끝났을 받아쓰기다. 뒤의 구간이 남았거나 듣고 있으면 비밀번호를 말했을 수 있다.
        for (more, listening, kept) in [(false, false, true), (true, false, false), (false, true, false)] {
            let (controller, dir) = controller();
            start(controller, false, Source::Keyboard, true, 0);
            controller.start_segment(0, 0);
            if more {
                controller.start_segment(1, 0);
                controller.edit(1, |s| s.state = SegmentState::Queued);
            }
            if !listening {
                stop(controller);
            }
            hear_first(controller, 0, "앞 칸의 글.");
            controller.abandon_typing();
            finish(controller, 0, "앞 칸의 글.");
            stop(controller);
            let left = if kept { vec!["앞 칸의 글.".to_owned()] } else { Vec::new() };
            assert_eq!((saved(controller), after_restart(&dir)), (left.clone(), left), "{more} {listening}");
        }
    }

    #[test]
    fn leaving_the_field_settles_only_what_was_typed_by_voice() {
        let (controller, _dir) = controller();
        assert_eq!(controller.end_of_typing(), None);
        start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        // 앱에서 듣는 동안 키보드가 닫혀도 앱의 말은 다시 받아쓴다.
        assert_eq!(controller.end_of_typing(), None);
        stop(controller);
        finish(controller, 0, "앱의 글");
        start(controller, false, Source::Keyboard, true, 1);
        controller.start_segment(1, 0);
        // 멈춘 뒤에 끝나는 구간까지다.
        assert_eq!(controller.end_of_typing(), Some(i32::MAX));
        controller.edit(1, |s| s.state = SegmentState::Queued);
        stop(controller);
        assert_eq!(controller.end_of_typing(), Some(2));
        finish(controller, 1, "입력란의 글");
        assert_eq!(controller.end_of_typing(), None);
    }

    #[test]
    fn moving_to_a_password_leaves_nothing_of_the_speech() {
        let (controller, dir) = controller();
        // 듣는 중에 옮겼을 때와, 멈춘 뒤 마지막 구간을 전사하는 중에 옮겼을 때.
        for listening in [true, false] {
            start(controller, false, Source::Keyboard, true, 0);
            controller.start_segment(0, 0);
            if !listening {
                controller.edit(0, |s| s.state = SegmentState::Queued);
                stop(controller);
            }
            controller.abandon_typing();
            finish(controller, 0, "비밀번호는 참새");
            if listening {
                stop(controller);
            }
            assert!(saved(controller).is_empty() && after_restart(&dir).is_empty());
            assert!(!learned(&dir).contains("참새") && !controller.learned.memory.has_words());
        }
        // 앞에서 확정된 구간도 옮긴 뒤에 말한 것일 수 있어 함께 버린다.
        start(controller, false, Source::Keyboard, true, 0);
        controller.start_segment(0, 0);
        finish(controller, 0, "비밀번호는 참새");
        assert_eq!(controller.next_typed(), 1);
        controller.abandon_typing();
        stop(controller);
        assert!(
            saved(controller).is_empty() && after_restart(&dir).is_empty() && !controller.learned.memory.has_words()
        );
        // 이미 끝난 받아쓰기와 앱에서 하는 받아쓰기는 그대로 둔다.
        dictate(controller, Source::Keyboard, 1, "입력란의 글");
        controller.abandon_typing();
        start(controller, false, Source::App, true, 2);
        controller.start_segment(2, 0);
        controller.abandon_typing();
        finish(controller, 2, "앱의 글");
        stop(controller);
        assert_eq!(saved(controller), ["앱의 글", "입력란의 글"]);
    }

    #[test]
    fn words_that_are_not_kept_are_not_learned() {
        let (controller, dir) = controller();
        // 기록하지 않는 입력란.
        start(controller, false, Source::Keyboard, false, 0);
        controller.start_segment(0, 0);
        stop(controller);
        finish(controller, 0, "비밀번호는 참새");
        // 버린 글.
        start(controller, false, Source::App, true, 1);
        controller.start_segment(1, 0);
        finish(controller, 1, "버리는 문장");
        controller.discard(Source::App);
        stop(controller);
        // 기록을 두지 않는 설정으로 바꾸면 이미 배운 낱말도 지운다.
        assert!(!controller.learned.memory.has_words());
        dictate(controller, Source::App, 4, "지난 문장");
        dictate(controller, Source::App, 7, "지난 문장");
        assert!(learned(&dir).contains("지난"));
        controller.change([Change::Keep(Keep::Never)]);
        dictate(controller, Source::App, 5, "남기지 않는 문장");
        assert!(!controller.learned.memory.has_words() && !controller.view.read(|s| s.learned));
        for word in ["비밀번호는", "참새", "버리는", "지난", "남기지"] {
            assert!(!learned(&dir).contains(word), "{word}");
        }
        controller.change([Change::Keep(Keep::Forever)]);
        dictate(controller, Source::App, 6, "남기는 문장");
        dictate(controller, Source::App, 8, "남기는 문장");
        assert!(learned(&dir).contains("남기는") && !learned(&dir).contains("않는"));
    }

    /// 기록을 지우면 adb로 꺼내 둔 복사본도 없앤다.
    #[test]
    fn a_copy_taken_out_is_deleted_with_its_record() {
        let (controller, _dir) = controller();
        let copy = |id: u64| controller.dirs.external.join(format!("autotest/export-{id}.jsonl"));
        let said = |first| {
            let id = dictate(controller, Source::App, first, "꺼낸 글");
            export::run(&controller.dirs.files, &controller.dirs.external, &id.to_string()).unwrap();
            assert!(copy(id).exists());
            id
        };
        let (first, second) = (said(0), said(1));
        controller.act(Command::DeleteRecord(first));
        assert!(!copy(first).exists() && copy(second).exists());
        controller.act(Command::ClearRecords);
        assert!(!copy(second).exists());
        let third = said(2);
        controller.discard(Source::App);
        assert!(!copy(third).exists());
        let fourth = said(3);
        controller.change([Change::Keep(Keep::Never)]);
        assert!(!copy(fourth).exists());
    }

    #[test]
    fn clearing_records_forgets_their_words() {
        for command in [Command::ClearRecords, Command::ForgetWords] {
            let (controller, dir) = controller();
            dictate(controller, Source::App, 0, "지우는 문장");
            dictate(controller, Source::App, 1, "지우는 문장");
            assert!(learned(&dir).contains("지우는"));
            let kept = if command == Command::ForgetWords { 2 } else { 0 };
            controller.act(command);
            assert_eq!(saved(controller).len(), kept);
            assert!(!learned(&dir).contains("지우는") && !controller.view.read(|s| s.learned));
        }
    }

    /// 자판에 두 글쇠를 적었을 때 제안하는 낱말.
    fn suggested(controller: &Controller, typed: &str) -> Vec<String> {
        let mut out = Vec::new();
        controller.learned.memory.habits.suggest(&Own::default(), typed, "", &mut out);
        out.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn words_in_the_records_are_suggested_only_while_the_records_are_there() {
        let (controller, dir) = controller();
        let has = |word: &str| suggested(controller, "판").contains(&word.to_owned());
        let record = dictate(controller, Source::App, 0, "판교역에 가자");
        assert!(has("판교역") && !learned(&dir).contains("판교역"));
        controller.act(Command::DeleteRecord(record));
        assert!(!has("판교역"));
        controller.act(Command::RestoreRecord);
        assert!(has("판교역"));
        // 배운 낱말을 지우면 남은 기록에서도 더 제안하지 않는다.
        controller.act(Command::ForgetWords);
        assert!(!has("판교역"));
        // 기록의 번호는 시작한 시각(ms)이다. 지운 것과 같은 때에 시작하면 지우기 전의 기록으로 본다.
        let forgotten = now();
        while now() == forgotten {}
        dictate(controller, Source::Keyboard, 1, "판교역은 멀어");
        assert!(has("판교역"));
        controller.act(Command::ClearRecords);
        assert!(!has("판교역"));
    }

    #[test]
    fn learning_stays_off_after_a_restart() {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let open = || {
            let (external, models, native_libs) = (folder("ext"), folder("models"), folder("lib"));
            Controller::start(Dirs { files: folder("files"), external, models, native_libs }, "1.0.0")
        };
        open().change([Change::Keep(Keep::Never)]);
        let controller = open();
        controller.learned.memory.hear(&Permit::said_in_app(), Source::App, 1, "배우지 않는 문장");
        assert!(!controller.learned.memory.has_words());
    }

    /// 지금의 사전과 자동 포맷으로 다시 정리하고, 앱을 다시 연 뒤에 되돌리면 파일이 처음과 같다. 화자와 이름도 그대로다.
    #[test]
    fn an_old_record_is_tidied_and_undone_after_a_restart() {
        let (first, dir) = controller();
        let segment = |id: i32, text: &str, speaker: i32| Segment {
            id,
            state: SegmentState::Done,
            text: text.to_owned(),
            audio_ms: 4_000,
            turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 4_000 }],
            ..Segment::default()
        };
        let record = Record {
            id: 100,
            names: vec![(1, "민지".to_owned())],
            segments: vec![segment(0, "음 다온테크에 보냈어요.", 1), segment(1, "네, 좋아요.", 2)],
            ..Record::default()
        };
        first.records.lock().unwrap().save(&record).unwrap();
        let entry = Entry { word: "다온텍".to_owned(), heard: vec!["다온테크".to_owned()] };
        first.records.lock().unwrap().save_word(None, entry).unwrap();
        let file = record_file(&dir, 100, "jsonl");
        let before = fs::read(&file).unwrap();

        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        first.view.attach(Box::new(move |event| sink.lock().unwrap().push(event)));
        first.set_visible(true);
        first.tidy(100);
        let tidied = first.records.lock().unwrap().load(100).unwrap();
        assert_eq!(tidied.segments[0].text, "다온텍에 보냈어요.");
        assert_eq!((&tidied.segments[1], &tidied.names), (&record.segments[1], &record.names));
        assert!(events.lock().unwrap().contains(&Event::Tidied { record: 100, places: 1 }));
        first.tidy(100);
        assert!(events.lock().unwrap().contains(&Event::Tidied { record: 100, places: 0 }));

        let second = Controller::start(first.dirs.clone(), "1.0.0");
        second.read_records();
        let notices = notices(second);
        second.undo_tidy(100);
        assert_eq!(*notices.lock().unwrap(), ["정리 전으로 되돌렸습니다"]);
        assert_eq!(fs::read(&file).unwrap(), before);
    }

    /// 사용자가 고친 글과 바꾼 화자, 녹음에서의 자리는 정리한 뒤에도 되돌린 뒤에도 그대로다.
    #[test]
    fn tidying_keeps_what_the_user_changed_and_the_places_in_the_sound() {
        let (controller, dir) = controller();
        let segment = |id: i32, speaker: i32| Segment {
            id,
            state: SegmentState::Done,
            text: "음 다온테크요.".to_owned(),
            audio_ms: 4_000,
            at_ms: Some(id as u64 * 5_000),
            turns: vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 4_000 }],
            ..Segment::default()
        };
        let segments = [1, 2, 1, 2].iter().enumerate().map(|(i, speaker)| segment(i as i32, *speaker)).collect();
        let mut record = Record { id: 100, segments, ..Record::default() };
        // 0은 고친 글, 1은 말한 그대로 두고 고친 글이다. 2와 3은 손대지 않았다.
        let at = "음 ".len();
        let word = at..at + "다온테크".len();
        assert!(fix::apply(&mut record.segments[0], word.clone(), "다온 테크"));
        let whole = record.segments[1].text.clone();
        let edits = vec![Edit { start: 0, end: at, text: String::new(), kind: Kind::Filler }];
        record.segments[1].said = Some(Said { text: whole, edits, kept: true, ..Said::default() });
        assert!(fix::apply(&mut record.segments[1], word, "다온 텍"));
        assert!(record.segments[1].said.as_ref().unwrap().plain);
        assert!(record.move_speaker(Some(2), None, Reach::Onward { segment: 3, run: 0 }));
        controller.records.lock().unwrap().save(&record).unwrap();
        let entry = Entry { word: "다온텍".to_owned(), heard: vec!["다온테크".to_owned()] };
        controller.records.lock().unwrap().save_word(None, entry).unwrap();
        let file = record_file(&dir, 100, "jsonl");
        let before = fs::read(&file).unwrap();
        let first = controller.records.lock().unwrap().load(100).unwrap();

        controller.tidy(100);
        let tidied = controller.records.lock().unwrap().load(100).unwrap();
        assert_eq!(tidied.segments[..2], first.segments[..2]);
        assert_eq!(tidied.moves, first.moves);
        for (now, was) in tidied.segments.iter().zip(&first.segments) {
            assert_eq!((now.at_ms, &now.turns, &now.heard), (was.at_ms, &was.turns, &was.heard));
        }
        assert_eq!([&*tidied.segments[2].text, &*tidied.segments[3].text], ["다온텍요.", "다온텍요."]);
        controller.undo_tidy(100);
        assert_eq!(fs::read(&file).unwrap(), before);
    }

    /// 받아쓰는 동안에는 바꾸지 않고 알린다. 다 받아썼으면 화면에 남아 있는 글도 바뀐다.
    #[test]
    fn a_record_still_being_written_is_not_tidied() {
        let (controller, _dir) = controller();
        let notices = notices(controller);
        controller.change([Change::Clean(false)]);
        let record = start(controller, false, Source::App, true, 0);
        controller.start_segment(0, 0);
        finish(controller, 0, "음 사과요.");
        controller.tidy(record);
        assert_eq!(*notices.lock().unwrap(), ["받아쓰기가 끝난 후 다시 시도하세요"]);
        stop(controller);
        controller.change([Change::Clean(true)]);
        controller.tidy(record);
        assert_eq!(controller.view.segments()[0].text, "사과요.");
        assert_eq!(saved(controller), ["사과요."]);
        controller.undo_tidy(record);
        assert_eq!(controller.view.segments()[0].text, "음 사과요.");
        assert_eq!(saved(controller), ["음 사과요."]);
    }

    /// 음성 키보드의 글은 입력란에 넣은 글과 같아야 한다.
    #[test]
    fn a_typed_record_is_not_tidied() {
        let (controller, _dir) = controller();
        controller.change([Change::Clean(false)]);
        let record = dictate(controller, Source::Keyboard, 0, "음 사과요.");
        controller.change([Change::Clean(true)]);
        controller.tidy(record);
        assert_eq!(saved(controller), ["음 사과요."]);
    }

    /// 보여 준 수만큼 고치고 한 번에 되돌린다. 서로 다른 말이라고 한 것은 앱을 다시 열어도 묻지 않는다.
    #[test]
    fn a_word_written_in_several_ways_is_fixed_and_undone() {
        let (first, dir) = controller();
        let text = "가운누리를 봐요. 가온우리도 봐요. 가온누리에 가요. 가운누리에 있어요.";
        let record = dictate(first, Source::App, 0, text);
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        first.view.attach(Box::new(move |event| sink.lock().unwrap().push(event)));
        first.set_visible(true);
        let ask = |controller: &'static Controller, events: &Mutex<Vec<Event>>| {
            controller.find_spellings(record);
            let found = |event: &Event| match event {
                Event::Spellings { groups, .. } => Some(groups.clone()),
                _ => None,
            };
            events.lock().unwrap().iter().rev().find_map(found).unwrap()
        };
        let group = ask(first, &events).remove(0);
        let right = "가온누리".to_owned();
        let spellings: Vec<_> = group.forms.iter().filter(|spelling| spelling.form != right).cloned().collect();
        let shown = spellings.iter().map(|spelling| spelling.count).sum();
        let listed = vec!["가운누리".to_owned()];
        first.act(Command::FixSpellings { record, right, spellings, listed });
        assert!(events.lock().unwrap().contains(&Event::SpellingsFixed(shown)));
        assert_eq!(saved(first), ["가온누리를 봐요. 가온누리도 봐요. 가온누리에 가요. 가온누리에 있어요."]);
        assert_eq!(first.records.lock().unwrap().dictionary[0].heard, ["가운누리"]);
        first.act(Command::UndoFix);
        assert_eq!(saved(first), [text]);
        assert!(first.records.lock().unwrap().dictionary.is_empty());

        let forms: Vec<_> = group.forms.iter().map(|spelling| spelling.form.clone()).collect();
        first.act(Command::KeepApart { record, forms });
        assert_eq!(ask(first, &events), []);
        let second = Controller::start(first.dirs.clone(), "1.0.0");
        second.read_records();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        second.view.attach(Box::new(move |event| sink.lock().unwrap().push(event)));
        second.set_visible(true);
        assert_eq!(ask(second, &heard), []);
        second.act(Command::UndoKeepApart(record));
        assert_eq!(ask(second, &heard), [group]);
        assert_eq!(after_restart(&dir), [text]);
    }

    /// 10초마다 말한 기록 하나와 60초의 녹음. 셋째 말부터는 끝난 뒤에 한 말이다.
    fn ended_meeting(controller: &'static Controller) -> u64 {
        let id = start(controller, false, Source::App, true, 0);
        for (segment, text) in (0..).zip(["하나.", "둘.", "셋.", "넷."]) {
            controller.start_segment(segment, 0);
            finish(controller, segment, text);
            controller.edit(segment, |s| {
                (s.started_at, s.at_ms, s.audio_ms) =
                    (id + segment as u64 * 10_000, Some(segment as u64 * 10_000), 5_000);
            });
        }
        controller.mark_ended(Some(id + 18_000));
        let path = controller.records.lock().unwrap().make_tape(id).unwrap();
        let mut bytes = verbatim_core::audio::wav_header(60 * 16_000).to_vec();
        bytes.resize(bytes.len() + 60 * 16_000 * 2, 0);
        fs::write(path, bytes).unwrap();
        stop(controller);
        assert_eq!(controller.records.lock().unwrap().tape_ms(id), 60_000);
        id
    }

    #[test]
    fn the_end_of_a_meeting_is_cut_with_its_sound_and_can_be_undone() {
        for listed in [false, true] {
            let (controller, dir) = controller();
            let id = ended_meeting(controller);
            if listed {
                // 목록에서 연 기록이다.
                controller.sessions.lock().unwrap().live = None;
            }
            let texts = || {
                let record = Records::open_unsettled(&dir.path().join("files")).load(id).unwrap();
                (record.segments.iter().map(|s| s.text.clone()).collect::<Vec<_>>(), record.tape_ms)
            };
            let whole = texts();
            assert_eq!((whole.0.len(), whole.1), (4, 60_000));
            controller.act(Command::TrimRecord(id));
            assert_eq!(texts(), (vec!["하나.".to_owned(), "둘.".to_owned()], 18_000), "{listed}");
            assert_eq!(controller.records.lock().unwrap().tape_ms(id), 60_000, "the sound can still be put back");
            if !listed {
                assert_eq!(controller.view.segments().len(), 2);
                assert_eq!(controller.view.read(|s| s.session.clone().unwrap().tape_ms), 18_000);
            }
            controller.act(Command::UndoTrim(id));
            assert_eq!(texts(), whole);
            // 앱을 떠나도 되돌릴 수 있고, 시간이 지나면 녹음도 자른다.
            controller.act(Command::TrimRecord(id));
            controller.drop_trashed();
            assert_eq!(controller.view.read(|s| s.trimmed), Some(id));
            controller.act(Command::UndoTrim(id));
            assert_eq!((texts(), controller.view.read(|s| s.trimmed)), (whole, None));
            controller.act(Command::TrimRecord(id));
            controller.settle_trimmed(id).unwrap();
            assert_eq!(controller.records.lock().unwrap().tape_ms(id), 18_000);
            controller.act(Command::UndoTrim(id));
            assert_eq!(texts().0.len(), 2);
        }
    }

    #[test]
    fn a_cut_record_that_was_deleted_and_restored_does_not_send_what_was_cut() {
        let (controller, _dir) = controller();
        let id = ended_meeting(controller);
        controller.act(Command::TrimRecord(id));
        controller.act(Command::DeleteRecord(id));
        // 지운 동안 되돌릴 수 있는 시간이 지났다.
        controller.settle_trimmed(id).unwrap();
        controller.act(Command::RestoreRecord);
        controller.settle_trimmed(id).unwrap();
        assert_eq!(controller.records.lock().unwrap().tape_ms(id), 18_000);
    }

    #[test]
    fn a_cut_interrupted_by_the_end_of_the_app_is_finished_the_next_time() {
        let (controller, dir) = controller();
        let id = ended_meeting(controller);
        controller.act(Command::TrimRecord(id));
        let records = Records::open(&dir.path().join("files"));
        let record = records.load(id).unwrap();
        assert_eq!((record.segments.len(), record.rest, records.tape_ms(id)), (2, None, 18_000));
    }

    #[test]
    fn a_shared_recording_is_left_whole_when_the_text_is_cut() {
        let (controller, _dir) = controller();
        let id = ended_meeting(controller);
        controller.records.lock().unwrap().share_tape(id, id + 1).unwrap();
        controller.act(Command::TrimRecord(id));
        controller.settle_trimmed(id).unwrap();
        assert_eq!(controller.view.segments().len(), 2);
        assert_eq!(controller.records.lock().unwrap().tape_ms(id), 60_000);
    }

    #[test]
    fn talking_on_forgets_that_the_meeting_ended() {
        for trims in [false, true] {
            let (controller, dir) = controller();
            let id = ended_meeting(controller);
            if trims {
                controller.act(Command::TrimRecord(id));
            }
            assert_eq!(start(controller, true, Source::App, true, 4), id);
            // 이어 적기 전에 녹음을 잘라야 자리가 맞는다.
            let tape_ms = if trims { 18_000 } else { 60_000 };
            assert_eq!(controller.records.lock().unwrap().tape_ms(id), tape_ms);
            // 화면에 남으면, 자를 것이 없는데도 자르기가 메뉴에 나온다.
            assert_eq!(controller.view.read(|s| s.session.clone().unwrap().ended), None, "trims={trims}");
            assert_eq!(Records::open_unsettled(&dir.path().join("files")).load(id).unwrap().ended, None);
            stop(controller);
        }
    }

    #[test]
    fn the_cut_part_does_not_leave_with_the_recording() {
        let (controller, _dir) = controller();
        let id = ended_meeting(controller);
        controller.act(Command::TrimRecord(id));
        let again = controller.share_again(id).unwrap();
        assert_eq!(controller.records.lock().unwrap().tape_ms(again), 18_000);
    }

    #[test]
    fn new_words_are_not_written_behind_a_part_that_could_not_be_cut() {
        let (controller, _dir) = controller();
        let id = ended_meeting(controller);
        controller.act(Command::TrimRecord(id));
        // 자르지 못하고 되돌릴 수 없게 된 것과 같다.
        controller.sessions.lock().unwrap().trimmed = None;
        assert_ne!(start(controller, true, Source::App, true, 4), id, "the new words would be cut with the rest");
        assert_eq!(controller.records.lock().unwrap().tape_ms(id), 60_000);
        stop(controller);
    }

    #[test]
    fn speech_heard_again_replaces_the_record_and_can_be_put_back() {
        let (controller, _dir) = controller();
        let record = dictate(controller, Source::Keyboard, 0, "こんにちは。");
        let text = |controller: &Controller| {
            let records = controller.saved_records();
            assert_eq!(records.len(), 1);
            assert_eq!((records[0].id, records[0].segments.len()), (record, 1));
            records[0].segments[0].text.clone()
        };
        let old = controller.view.typed();
        assert_eq!(text(controller), "こんにちは。");
        let again = Segment { text: "안녕하세요.".to_owned(), language: Some("ko".to_owned()), ..old[0].clone() };
        controller.put_typed(vec![again]);
        assert_eq!(
            (text(controller).as_str(), controller.view.typed()[0].text.as_str()),
            ("안녕하세요.", "안녕하세요.")
        );
        controller.put_typed(old);
        assert_eq!(text(controller), "こんにちは。");
    }
}
