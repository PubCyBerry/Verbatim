//! 음성 파일을 받아써 기록으로 남긴다.
//!
//! 파일을 조금씩 풀어 말한 구간을 나누고, 구간을 묶어 한 번에 전사한 뒤 다시 구간마다 남긴다. 전사 스레드의 대기열에 넣지 않고 모델을 바로
//! 부른다. 대기열에 넣으면 말한 글이 파일의 뒤로 밀린다. 말하기 시작하면 하던 전사를 그만두고 쉬었다가, 그 묶음을 처음부터 다시 전사한다.

use std::{
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

use verbatim_core::{
    audio::{AudioBuffer, CHUNK_SAMPLES, SAMPLE_RATE, samples_to_ms},
    catalog,
    catalog::Model,
    import::{Importing, Origin, Step},
    pack::{Pack, Packer, Piece},
    record::{Keep, Record, Source},
    say,
    settings::Settings,
    state::{self, Segment, SegmentState},
    vad::{VadConfig, VadEvent, VadSegmenter},
};
use verbatim_engine::{
    asr::{Abort, AsrOptions, Transcript},
    before::{self, Before, Spoken},
    diarizer::Diarizer,
    error,
    followup::SoundListener,
    info, pack,
    vad::Vad,
};

use super::{Controller, again::Chosen, spawn, writer::SPARE_MEMORY};
use crate::{
    platform,
    sound::{Ended, SoundSource, Step as Read},
    tape::{Halt, Tape},
};

/// 음성 파일의 구간이 쓰는 첫 번호. 말한 구간의 번호는 듣기가 끝날 때 덮어쓰므로 따로 센다.
const FIRST: i32 = 1 << 30;

/// 말을 마친 뒤 이만큼은 쉰다. 음성 키보드는 최종 글을 받은 뒤에 정리를 맡기므로, 바로 이어 가면 언어 모델과 CPU를 다툰다.
pub(super) const AFTER_SPEECH: Duration = Duration::from_secs(1);

/// 화자 구분 모델이 열리기를 기다리는 시간. 전사 모델을 먼저 열므로 그것을 여는 시간까지 넣는다.
const OPENING: Duration = Duration::from_secs(30);

/// 다시 받아쓰려고 연 모델을 둔 채 메모리가 이만큼 모자라면 멈춘다. 가중치를 되풀이해 읽느라 매우 느려지고 다른 앱도 느려진다.
const SHORT: Duration = Duration::from_secs(10);

/// 쉬는 동안 다시 해도 되는지 보는 간격.
pub(super) const GLANCE: Duration = Duration::from_millis(200);

/// 화자를 구하는 스레드가 이만큼(초쯤)보다 많이 밀리면 기다린다. 1초에 64 KB다.
const UNHEARD: usize = 60;

/// 낱말의 시각을 구하지 못한 구간이 이보다 많이 밀리면 기다린다. 밀린 만큼 음성이 메모리에 쌓인다.
const BEHIND: usize = 8;

/// 쉰 길이(샘플)가 이보다 길지 않으면 앞 구간을 함께 듣는다. 마이크로 말할 때와 같은 값이다.
const NEAR: u64 = 3 * SAMPLE_RATE as u64;

/// 말이 이만큼(샘플) 없으면 묶음을 채우려고 기다리지 않는다.
const QUIET: u64 = 30 * SAMPLE_RATE as u64;

/// 이보다 짧은 음성에서 고른 언어는 틀리기 쉽다. 말이 이어졌으면 앞 구간의 언어로 전사한다.
pub(super) const LONG: usize = 5 * SAMPLE_RATE;

pub(super) struct Importer {
    /// 하던 전사를 멈추는 신호.
    abort: Abort,
    pub(super) stopped: AtomicBool,
    next: AtomicI32,
    /// 마지막으로 받아쓴 기록의 번호. 자동 시험이 읽는다.
    last: AtomicU64,
    pub(super) opening: Mutex<Opening>,
    /// 가져오거나 받아쓰고 있는 파일이 있는지 여부.
    pub(super) taken: AtomicBool,
    /// 구간을 묶어 전사할지 여부. 자동 시험에서만 끈다.
    pub(super) packs: AtomicBool,
    /// 녹음을 다시 받아쓰려고 연 모델.
    pub(super) chosen: Chosen,
}

/// 고른 뒤 아직 열고 있는 파일.
#[derive(Default)]
pub(super) struct Opening {
    /// 멈춘 파일의 표는 뺀다. 그 파일은 열려도 버린다.
    pub(super) tickets: Vec<u64>,
    pub(super) last: u64,
}

impl Default for Importer {
    fn default() -> Self {
        Self {
            abort: Abort::default(),
            stopped: AtomicBool::new(false),
            next: AtomicI32::new(FIRST),
            last: AtomicU64::new(0),
            opening: Mutex::default(),
            taken: AtomicBool::new(false),
            packs: AtomicBool::new(true),
            chosen: Chosen::default(),
        }
    }
}

/// 파일을 받아쓰는 데 필요한 것. 시험에서는 모델 없이 순서만 본다.
trait Desk {
    /// 푼 소리를 기록과 함께 남긴다. 파일의 처음부터 빠짐없이 차례대로 부른다.
    fn keep(&mut self, sound: &[f32]);

    /// 받아써도 될 때까지 기다린다. 멈췄거나 기록이 없어졌으면 false.
    fn wait(&mut self) -> bool;

    /// 여러 구간을 묶어 한 번에 전사해도 되는지 여부.
    fn packs(&self) -> bool;

    /// 구간 하나나 묶음 하나를 전사한다. 도중에 그만두었으면 `None`이고, 기다렸다가 다시 부른다. `language`는 이어지는 앞 구간의 언어이고,
    /// `before`는 함께 들을 앞 구간들이다.
    fn transcribe(&mut self, pcm: &[f32], language: Option<&str>, before: &[Arc<Spoken>]) -> Option<Transcript>;

    /// 전사한 구간을 남긴다. `start`와 `end`는 파일에서의 샘플 자리다. 기록이 없어졌으면 false.
    fn write(&mut self, result: Transcript, pcm: Vec<f32>, start: u64, end: u64) -> bool;
}

/// 파일을 읽는 일이 끝난 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    Ended(Ended),
    Stopped,
}

/// 앞에서 전사한 구간에서 다음 구간으로 이어지는 것.
#[derive(Clone, Default)]
pub(super) struct Past {
    pub before: Before,
    /// 마지막 구간이 몇 번째인지와 끝난 자리.
    last: Option<(i32, u64)>,
    /// 마지막 구간의 언어. 믿을 수 없으면 `None`.
    heard: Option<String>,
}

impl Past {
    /// 오래 쉬지 않고 이어 말했으면 앞 구간의 번호.
    pub fn near(&self, piece: &Piece) -> Option<i32> {
        self.last.filter(|(_, end)| piece.start.saturating_sub(*end) <= NEAR).map(|(id, _)| id)
    }

    /// `piece`부터 `samples`개를 전사할 때 쓸 앞 구간의 언어.
    pub fn language(&self, piece: &Piece, samples: usize) -> Option<&str> {
        self.heard.as_deref().filter(|_| piece.follows && samples < LONG)
    }

    /// 전사한 구간을 더한다. `sure`는 그 언어를 믿을 수 있는지 여부다.
    pub fn add(&mut self, piece: &Piece, result: &Transcript, sure: bool) {
        let id = self.last.map_or(0, |(id, _)| id + 1);
        self.before.add(id, self.near(piece), &piece.pcm, result);
        self.last = Some((id, piece.end));
        self.heard = result.language.clone().filter(|_| sure && result.usable() && !result.mixed);
    }
}

/// 말한 구간을 받아 전사하고 남긴다.
struct Reader<'a> {
    desk: &'a mut dyn Desk,
    packer: Packer,
    past: Past,
    /// 마지막으로 받은 구간이 끝난 자리.
    end: u64,
}

/// 받아쓰기를 멈춘 자리.
struct Halted(u64);

impl Reader<'_> {
    fn take(&mut self, piece: Piece) -> Result<(), Halted> {
        self.end = piece.end;
        let full = self.packer.push(piece);
        full.into_iter().try_for_each(|pack| self.read(pack))?;
        if self.desk.packs() { Ok(()) } else { self.flush() }
    }

    /// 모으던 구간을 더 기다리지 않고 전사한다.
    fn flush(&mut self) -> Result<(), Halted> {
        self.packer.finish().map_or(Ok(()), |pack| self.read(pack))
    }

    fn read(&mut self, pack: Pack) -> Result<(), Halted> {
        let pieces = pack.pieces();
        let (results, past) = loop {
            if !self.desk.wait() {
                return Err(Halted(pieces[0].start));
            }
            // 도중에 그만두면 처음부터 다시 하므로, 그때까지 더한 것도 버린다.
            let (mut past, mut whole) = (self.past.clone(), None);
            let results = pack::transcribe(&pack, |pcm, place| {
                let first = &pieces[place.unwrap_or(0)];
                let language = past.language(first, pcm.len()).map(str::to_owned);
                let sure = pcm.len() >= LONG || language.is_some();
                // 긴 묶음은 앞을 함께 들어도 나아지지 않는다.
                let near = past.near(first).filter(|_| place.is_some() || pcm.len() < before::USUAL);
                let result = self.desk.transcribe(pcm, language.as_deref(), past.before.of(near))?;
                match place {
                    Some(_) => {
                        past.add(first, &result, sure);
                        whole = None;
                    }
                    None => whole = Some(sure),
                }
                Some(result)
            });
            let Some(results) = results else { continue };
            if let Some(sure) = whole {
                pieces.iter().zip(&results).for_each(|(piece, result)| past.add(piece, result, sure));
            }
            break (results, past);
        };
        self.past = past;
        for (piece, result) in pack.into_pieces().into_iter().zip(results) {
            let Piece { start, end, pcm, .. } = piece;
            if !self.desk.write(result, pcm, start, end) {
                return Err(Halted(end));
            }
        }
        Ok(())
    }
}

/// 파일을 앞에서부터 끝까지 받아쓴다. 푼 샘플의 수도 돌려준다.
fn read_through(
    source: &mut dyn SoundSource,
    vad: &mut Vad,
    config: &VadConfig,
    desk: &mut dyn Desk,
) -> Result<(Finish, u64), String> {
    let config = VadConfig { frame_samples: vad.frame_samples(), ..*config };
    let (mut segmenter, mut buffer) = (VadSegmenter::new(&config), AudioBuffer::default());
    // 말이 시작되면 그 앞부분까지 구간에 넣는다.
    let keep = verbatim_core::vad::ms_to_samples(config.pre_roll_ms) + 2 * config.frame_samples as u64;
    let mut follows = false;
    let mut reader = Reader { desk, packer: Packer::default(), past: Past::default(), end: 0 };
    let (mut sound, mut ended) = (Vec::new(), None);
    while ended.is_none() {
        sound.clear();
        if let Read::Done(why) = source.read(&mut sound) {
            ended = Some(why);
        }
        reader.desk.keep(&sound);
        let total = buffer.end_sample() + sound.len() as u64;
        if ended.is_some() {
            // 마지막 말이 닫히게 침묵을 덧붙인다.
            sound.resize(sound.len() + SAMPLE_RATE, 0.0);
        }
        for chunk in sound.chunks(CHUNK_SAMPLES) {
            buffer.append(chunk);
            let mut events = Vec::new();
            for prob in vad.feed(chunk)? {
                events.extend(segmenter.accept(prob));
            }
            if ended.is_some() && buffer.end_sample() >= total + SAMPLE_RATE as u64 {
                events.extend(segmenter.flush(total));
            }
            for event in events {
                match event {
                    VadEvent::Start { follows: joined, .. } => follows = joined,
                    VadEvent::Discard { .. } => {}
                    VadEvent::End { start, end, .. } => {
                        // 덧붙인 침묵은 파일에 없다.
                        let end = end.min(total);
                        let piece = Piece { start, end, follows, pcm: buffer.copy_range(start, end) };
                        buffer.drop_before(end);
                        if let Err(Halted(at)) = reader.take(piece) {
                            return Ok((Finish::Stopped, at));
                        }
                    }
                }
            }
            if segmenter.current().is_none() {
                buffer.drop_before(buffer.end_sample().saturating_sub(keep));
            }
        }
        // 다음 말이 오래 오지 않으면 모으던 말을 먼저 보인다.
        let quiet = segmenter.current().is_none() && buffer.end_sample() > reader.end + QUIET;
        if (quiet || ended.is_some())
            && let Err(Halted(at)) = reader.flush()
        {
            return Ok((Finish::Stopped, at));
        }
        // 말이 없는 긴 곳에서도 멈출 수 있어야 한다.
        if !reader.desk.wait() {
            return Ok((Finish::Stopped, buffer.end_sample().min(total)));
        }
        if let Some(why) = ended {
            return Ok((Finish::Ended(why), total));
        }
    }
    unreachable!("the loop ends with the sound")
}

/// 푼 소리를 이만큼(초쯤) 앞서 쌓아 둔다. 1초에 64 KB다.
const READY: usize = 60;

/// 다른 스레드에서 앞서 풀어 두는 파일. 압축된 파일은 푸는 데도 시간이 걸려, 번갈아 하면 전사가 그만큼 늦어진다.
struct Ahead {
    length_ms: Option<u64>,
    pieces: Receiver<(Vec<f32>, Read)>,
    ended: Option<Ended>,
}

impl Ahead {
    fn new(mut source: Box<dyn SoundSource>) -> Self {
        let length_ms = source.length_ms();
        let (sender, pieces) = mpsc::sync_channel(READY);
        spawn("verbatim-sound", move || {
            loop {
                let mut piece = Vec::new();
                let step = source.read(&mut piece);
                // 받는 쪽이 그만두었으면 더 풀지 않는다.
                if sender.send((piece, step)).is_err() || step != Read::More {
                    return;
                }
            }
        });
        Self { length_ms, pieces, ended: None }
    }
}

impl SoundSource for Ahead {
    fn length_ms(&self) -> Option<u64> {
        self.length_ms
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Read {
        if let Some(why) = self.ended {
            return Read::Done(why);
        }
        // 푸는 스레드가 끝을 알리지 않고 없어졌으면 끊긴 것이다.
        let (piece, step) = self.pieces.recv().unwrap_or((Vec::new(), Read::Done(Ended::Cut)));
        out.extend(piece);
        if let Read::Done(why) = step {
            self.ended = Some(why);
        }
        step
    }
}

/// 앱의 모델과 기록으로 하는 [`Desk`].
struct Work {
    controller: &'static Controller,
    record: u64,
    /// 전사 모델이 아닌 모델로 받아쓸 때 그 모델. 녹음을 다시 받아쓰려고 고른 것이거나, 파일이면 말이 끝난 구간을 다시 받아쓰는 모델이다.
    chosen: Option<Model>,
    /// `chosen`을 사용자가 골랐는지 여부. 아니면 열지 못했을 때 전사 모델로 받아쓴다.
    picked: bool,
    listener: Option<SoundListener>,
    /// 아직 `listener`에 넣지 않은 소리.
    unheard: Vec<f32>,
    /// 푼 소리를 적는 파일. 남기지 않기로 했거나 더 적지 못하면 `None`.
    tape: Option<Tape>,
    /// 전사하지 못한 구간이 있음을 알렸는지 여부.
    told: bool,
    /// 메모리가 모자라기 시작한 때.
    short: Option<Instant>,
}

/// 모자란 채로 [`SHORT`]가 지났는지 여부. 잠깐 모자란 것은 넘긴다.
fn stays_short(since: &mut Option<Instant>, short: bool, now: Instant) -> bool {
    *since = short.then(|| since.unwrap_or(now));
    since.is_some_and(|since| now.duration_since(since) >= SHORT)
}

impl Work {
    fn options(&self) -> AsrOptions {
        let settings = self.controller.view.settings();
        let model = self.chosen.unwrap_or(settings.model);
        let options = self.controller.options(Settings { model, ..settings }, false);
        // 글을 나누고 말한 사람을 가리는 데 낱말의 시각을 쓴다. 파일은 말하는 속도를 따라갈 필요가 없으므로, CPU가 느려도 앞의 말을 다 함께
        // 듣는다.
        // 여러 구간을 묶으면 한 번에 전사하는 말에 두 언어가 길게 들어갈 수 있어 나눈다.
        let split = model.language_split;
        AsrOptions { split, words: true, retry: true, affordable: usize::MAX, ..options }
    }

    /// 확정하는 모델을 더 쓸 수 없으면 닫고 전사 모델로 이어 받아쓴다. 사용자가 고른 모델이면 다른 모델의 글을 섞지 않으므로 `false`를
    /// 돌려준다.
    fn go_on_without(&mut self) -> bool {
        if self.picked || self.chosen.is_none() {
            return false;
        }
        self.controller.close_chosen();
        (self.chosen, self.short) = (None, None);
        true
    }

    fn halt(&mut self, halt: &Halt) {
        error!("Verbatim", "the sound of the file is not kept: {halt}");
        self.controller.view.notice(match halt {
            Halt::Full => say::app::sound_full(),
            Halt::Failed(_) => say::app::sound_failed(),
        });
        self.close();
    }

    /// 모은 소리를 화자를 구하는 스레드에 넘긴다.
    fn listen(&mut self) {
        let sound = std::mem::take(&mut self.unheard);
        if let Some(listener) = self.listener.as_ref().filter(|_| !sound.is_empty()) {
            listener.hear(sound);
        }
    }

    fn close(&mut self) {
        let Some(tape) = self.tape.take() else { return };
        if let Err(e) = tape.finish().and_then(|file| file.sync_all()) {
            error!("Verbatim", "could not finish the sound: {e}");
        }
    }
}

impl Desk for Work {
    fn keep(&mut self, sound: &[f32]) {
        if self.listener.is_some() {
            self.unheard.extend_from_slice(sound);
            if self.unheard.len() >= SAMPLE_RATE {
                self.listen();
            }
        }
        if let Some(Err(halt)) = self.tape.as_mut().map(|tape| tape.append(sound)) {
            self.halt(&halt);
        }
    }

    fn wait(&mut self) -> bool {
        let (controller, importer) = (self.controller, &self.controller.importer);
        loop {
            if importer.stopped.load(Ordering::SeqCst) {
                return false;
            }
            if controller.view.read(|s| matches!(s.engine, state::Engine::NoModel | state::Engine::Failed(_))) {
                controller.view.notice(say::app::file_no_model());
                return false;
            }
            // 오래 쓰지 않아 닫아 두었으면 연다.
            controller.wake();
            let spoke = *controller.released.lock().unwrap();
            let short = controller.is_chosen_short();
            if stays_short(&mut self.short, short, Instant::now()) && !self.go_on_without() {
                controller.view.notice(say::app::again_cut());
                return false;
            }
            let ready = !short
                && spoke.is_none_or(|at| at.elapsed() >= AFTER_SPEECH)
                && controller.engine.read().unwrap().is_some()
                && !controller.is_comparing()
                && !controller.writer.busy()
                && self.listener.as_ref().is_none_or(|listener| listener.waiting() < UNHEARD)
                && controller.aligning_imports(self.record) < BEHIND;
            let free = if ready {
                controller.may_import(self.record, || importer.abort.set(false))
            } else {
                controller.imported(self.record).map(|_| false)
            };
            let Some(free) = free else { return false };
            if let Some(model) = self.chosen.filter(|&model| free && controller.needs_chosen(model)) {
                // 말하는 글과 저장소와 CPU를 다투지 않게 쉴 때만 연다. 오래 걸릴 수 있어, 연 뒤에 처음부터 다시 본다.
                if let Err(why) = controller.open_chosen(model)
                    && !self.go_on_without()
                {
                    controller.view.notice(why);
                    return false;
                }
                continue;
            }
            controller.show_import(if free { Step::Writing } else { Step::Resting });
            if free {
                return true;
            }
            controller.await_change(GLANCE);
        }
    }

    fn packs(&self) -> bool {
        self.controller.importer.packs.load(Ordering::Relaxed)
            && self.controller.can_pack_import(self.chosen, &self.options())
    }

    fn transcribe(&mut self, pcm: &[f32], language: Option<&str>, before: &[Arc<Spoken>]) -> Option<Transcript> {
        let mut options = self.options();
        options.language = options.language.or_else(|| language.map(str::to_owned));
        (options.before, options.joined) = (before.to_vec(), before::USUAL);
        let result = self.controller.run_import(self.chosen, &self.controller.importer.abort, pcm, &options)?;
        (!result.aborted()).then_some(result)
    }

    fn write(&mut self, result: Transcript, pcm: Vec<f32>, start: u64, end: u64) -> bool {
        let (controller, done_ms) = (self.controller, samples_to_ms(end as usize));
        if result.failure().is_some() && !std::mem::replace(&mut self.told, true) {
            controller.view.notice(say::app::part_failed());
        }
        let model = result.model;
        let id = controller.importer.next.fetch_add(1, Ordering::Relaxed);
        let mut segment = controller.imported_segment(id, self.record, result, samples_to_ms(start as usize));
        controller.view.update(|s| s.importing.iter_mut().for_each(|file| file.done_ms = done_ms));
        let aligns = segment.as_ref().is_some_and(|segment| segment.words.is_empty()) && controller.has_aligner();
        segment.iter_mut().for_each(|segment| segment.aligning = aligns);
        let written = controller.write_import(self.record, segment.iter().cloned().collect(), done_ms, model);
        // 결과를 받을 구간이 기록에 있어야 하므로 남긴 뒤에 맡긴다.
        if let Some(segment) = segment.filter(|_| written && aligns)
            && !controller.align_import(&segment, &pcm)
        {
            controller.edit(id, |segment| segment.aligning = false);
        }
        written
    }
}

impl Controller {
    /// 고른 파일의 소리를 기록 `record`로 받아쓰기 시작한다. 이미 받아쓰는 파일이 있으면 알리고 false.
    pub(super) fn transcribe_file(&'static self, record: u64, name: String, source: Box<dyn SoundSource>) -> bool {
        let length_ms = source.length_ms().unwrap_or(0);
        let origin = Origin { name: name.clone(), length_ms, keep: self.view.settings().tape, ..Origin::default() };
        if !self.open_import(record, origin) {
            self.view.notice(say::app::file_busy());
            return false;
        }
        self.transcribe_sound(record, name, None, source);
        true
    }

    /// 만들어 둔 기록 `record`에 소리를 받아쓴다. `chosen`은 녹음을 다시 받아쓸 모델과 앱이 스스로 하는지 여부이고, 그
    /// 녹음은 이미 기록에 있다.
    pub(super) fn transcribe_sound(
        &'static self,
        record: u64,
        name: String,
        chosen: Option<(Model, bool)>,
        source: Box<dyn SoundSource>,
    ) {
        let settings = self.view.settings();
        let length_ms = source.length_ms().unwrap_or(0);
        self.importer.last.store(record, Ordering::SeqCst);
        let by_itself = chosen.is_some_and(|(_, by_itself)| by_itself);
        let chosen = chosen.map(|(model, _)| model);
        let step = Step::Writing;
        let importing = Importing { record, name, step, total_ms: length_ms, by_itself, ..Importing::default() };
        self.view.update(|s| s.importing = Some(importing));
        spawn("verbatim-file", move || {
            let started = Instant::now();
            self.await_diarizer(&settings);
            let listener = self.file_listener(record);
            let mut source = Ahead::new(source);
            let mut work = Work {
                controller: self,
                record,
                chosen: chosen.or_else(|| self.usable_second()),
                picked: chosen.is_some(),
                listener,
                unheard: Vec::new(),
                tape: None,
                told: false,
                short: None,
            };
            // 끄면 처음부터 적지 않으므로, 받아쓰는 도중에 앱이 끝나도 소리가 남지 않는다.
            if chosen.is_none() && settings.tape && settings.keep != Keep::Never {
                match self.make_import_tape(record) {
                    Some(Ok(tape)) => work.tape = Some(tape),
                    Some(Err(halt)) => work.halt(&halt),
                    None => {}
                }
            }
            let config = settings.vad_config();
            let read = read_through(&mut source, &mut Vad::new(), &config, &mut work);
            let (finish, samples) = read.unwrap_or_else(|e| {
                error!("Verbatim", "could not transcribe the file: {e}");
                self.view.notice(e);
                (Finish::Stopped, 0)
            });
            work.close();
            self.close_chosen();
            let heard_ms = samples_to_ms(samples as usize);
            info!("Verbatim", "file {finish:?} audio={heard_ms}ms wall={}ms", started.elapsed().as_millis());
            let end = |file: &mut Origin| {
                // 뒤가 잘렸을 수 있는 파일을 다 받아썼다고 하지 않는다. 어디까지 받아썼는지만 보인다.
                file.done = finish == Finish::Ended(Ended::Whole);
                if let Finish::Ended(why) = finish {
                    file.done_ms = heard_ms;
                    // 도중에 끊긴 파일은 적힌 길이를 남겨 어디까지 받아썼는지 보인다.
                    file.length_ms = if why == Ended::Cut { file.length_ms.max(heard_ms) } else { heard_ms };
                }
            };
            work.listen();
            let finisher = work.listener.as_ref().map(SoundListener::finisher);
            // 까닭을 먼저 알린다. 들린 말이 없었으면 화면이 진행이 없어진 것을 보고 알린다.
            match finish {
                Finish::Ended(Ended::Cut) => self.view.notice(say::app::file_cut()),
                Finish::Ended(Ended::Unsure) => self.view.notice(say::app::file_unsure()),
                Finish::Ended(Ended::Whole) | Finish::Stopped => {}
            }
            self.end_import(record, end, finisher.as_ref());
            // 화자를 구한 결과는 화자 구분 모델의 스레드가 전달한다. 그 전에 닫으면 오지 않는다.
            while self.splits_speakers(record) {
                self.await_change(GLANCE);
            }
            // 읽던 파일을 닫은 뒤에 사본을 지운다.
            drop((source, work));
            self.release_import();
            self.fill_sounds();
        });
    }

    /// 음성 파일 `record`의 소리를 적을 파일을 연다. 그 기록이 없어졌으면 `None`.
    fn make_import_tape(&self, record: u64) -> Option<Result<Tape, Halt>> {
        let open = |known: &Record| {
            let path = self.records.lock().unwrap().make_tape(record)?;
            let files = self.dirs.files.clone();
            let tape = Tape::open(&path, move || platform::free_bytes(&files)).inspect_err(|_| {
                let _ = path.parent().map(fs::remove_dir);
            })?;
            // 첫 글이 나오기 전에 앱이 끝나도 어느 파일의 소리인지 알 수 있다.
            let _ = self.records.lock().unwrap().begin(known);
            Ok(tape)
        };
        self.with_import(record, open)
    }

    /// 마지막으로 받아쓴 음성 파일의 기록. 들린 말이 없었으면 `None`.
    pub fn last_import(&self) -> Option<Record> {
        let id = self.importer.last.load(Ordering::SeqCst);
        self.imported(id).or_else(|| self.records.lock().unwrap().load(id))
    }

    /// 음성 파일의 구간을 묶어 전사할지 정한다. 자동 시험에서 두 방법을 견줄 때 쓴다.
    pub fn set_packs(&self, packs: bool) {
        self.importer.packs.store(packs, Ordering::Relaxed);
    }

    /// 음성 파일을 멈춘다. 받아쓴 글은 남는다. 화자를 나누는 중이었으면 화자만 나누지 않는다.
    pub fn stop_import(&self) {
        // 글이 없는 기록은 화면이 닫으면서 들린 말이 없다고 알린다. 사용자가 멈춘 것이면 그렇게 말하지 않게 까닭을 먼저 보낸다.
        let record = self.view.read(|s| s.importing.as_ref().filter(|file| !file.dividing).map(|file| file.record));
        if record.is_some_and(|id| self.imported(id).is_none_or(|record| record.segments.is_empty())) {
            self.view.notice(say::app::file_stopped());
        }
        self.importer.stopped.store(true, Ordering::SeqCst);
        self.importer.abort.set(true);
        self.cancel_copying();
        self.skip_speakers();
        self.settled.notify_all();
    }

    /// 하던 전사를 그만두게 한다. 쉬었다가 그 구간을 다시 전사한다.
    pub(super) fn yield_import(&self) {
        self.importer.abort.set(true);
    }

    pub(super) fn show_import(&self, step: Step) {
        if self.view.read(|s| s.importing.as_ref().is_some_and(|file| file.step != step)) {
            self.view.update(|s| s.importing.iter_mut().for_each(|file| file.step = step));
        }
    }

    /// 화자 구분 모델이 열릴 때까지 기다린다. 앱을 켜자마자 공유받은 파일이나, 오래 쉬어 모델을 닫아 둔 뒤에 고른 파일이면 아직 열리는 중이다.
    /// [`OPENING`]이 지나도 열리지 않으면 화자 없이 받아쓴다. 여는 데 실패한 때에도 그만큼 기다린다.
    fn await_diarizer(&self, settings: &Settings) {
        let started = Instant::now();
        let waits = || {
            settings.diarize
                && self.files.installed(catalog::DIARIZER)
                && self.diarizer_weights.lock().unwrap().is_none()
                && !self.importer.stopped.load(Ordering::SeqCst)
                && started.elapsed() < OPENING
        };
        if waits() {
            self.wake();
        }
        while waits() {
            self.await_change(GLANCE);
        }
    }

    /// 파일의 화자를 구하는 모델. 말하는 글의 화자와 섞이지 않게 따로 열고, 가중치만 함께 쓴다. 쓰지 않기로 했거나 메모리가 모자라면 `None`.
    fn file_listener(&'static self, record: u64) -> Option<SoundListener> {
        let settings = self.view.settings();
        let weights = self.diarizer_weights.lock().unwrap().clone().filter(|_| settings.diarize)?;
        if platform::available_memory() < SPARE_MEMORY {
            self.view.notice(say::app::no_speakers());
            return None;
        }
        let diarizer = Diarizer::sharing(&weights, (settings.threads / 2).max(1)).listening();
        Some(SoundListener::new(diarizer, move |found| self.on_sound_speakers(record, found)))
    }

    /// 전사한 결과로 만든 구간. 남길 글이 없으면 `None`.
    fn imported_segment(&self, id: i32, record: u64, result: Transcript, at_ms: u64) -> Option<Segment> {
        let segment = self.write_segment(result, self.view.settings().language, Source::App);
        // 문단은 이 시각의 사이로 나눈다.
        let segment = Segment { id, at_ms: Some(at_ms), started_at: record + at_ms, ..segment };
        (segment.state == SegmentState::Done).then_some(segment)
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::{sample::Sample, speaker::Word};
    use verbatim_engine::samples;

    use super::*;

    /// 소리를 `piece`개씩 나눠 주는 파일.
    struct Sound {
        pcm: Vec<f32>,
        piece: usize,
        ended: Ended,
    }

    impl SoundSource for Sound {
        fn length_ms(&self) -> Option<u64> {
            Some(samples_to_ms(self.pcm.len()))
        }

        fn read(&mut self, out: &mut Vec<f32>) -> Read {
            out.extend(self.pcm.drain(..self.piece.min(self.pcm.len())));
            if self.pcm.is_empty() { Read::Done(self.ended) } else { Read::More }
        }
    }

    /// 전사한 자리를 적어 두는 가짜.
    #[derive(Default)]
    struct Fake {
        /// 전사를 부를 때마다 하나씩 꺼내, true이면 그만둔다.
        interrupted: Vec<bool>,
        /// 이만큼 기다린 뒤에는 멈춘다.
        waits: Option<usize>,
        /// 남긴 소리의 길이.
        kept: usize,
        asked: Vec<usize>,
        near: Vec<bool>,
        /// 구간을 묶는지 여부.
        packs: bool,
        /// 이보다 긴 소리에서는 글을 빠뜨린다.
        loses: Option<usize>,
        written: Vec<(u64, u64)>,
        texts: Vec<String>,
    }

    impl Desk for Fake {
        fn keep(&mut self, sound: &[f32]) {
            self.kept += sound.len();
        }

        fn wait(&mut self) -> bool {
            let goes = self.waits != Some(0);
            self.waits = self.waits.map(|left| left.saturating_sub(1));
            goes
        }

        fn packs(&self) -> bool {
            self.packs
        }

        fn transcribe(&mut self, pcm: &[f32], _: Option<&str>, before: &[Arc<Spoken>]) -> Option<Transcript> {
            self.asked.push(pcm.len());
            self.near.push(!before.is_empty());
            if self.interrupted.pop().unwrap_or(false) {
                return None;
            }
            // 0.5초마다 한 낱말씩 말한다.
            let count = if self.loses.is_some_and(|most| pcm.len() > most) { 1 } else { pcm.len().div_ceil(8_000) };
            let word =
                |n: usize| Word { text: "말".to_owned(), start_ms: n as i64 * 500, end_ms: n as i64 * 500 + 400 };
            let mut said = Transcript::written(&vec!["말"; count].join(" "), samples_to_ms(pcm.len()), 1);
            said.words = (0..count).map(word).collect();
            Some(said)
        }

        fn write(&mut self, result: Transcript, pcm: Vec<f32>, start: u64, end: u64) -> bool {
            assert_eq!(pcm.len() as u64, end - start);
            self.written.push((start, end));
            self.texts.push(result.text);
            true
        }
    }

    fn read(sound: &mut Sound, desk: &mut Fake) -> (Finish, u64) {
        read_through(sound, &mut Vad::new(), &Settings::default().vad_config(), desk).unwrap()
    }

    fn sound(piece: usize) -> Sound {
        let mut pcm = samples::pcm(Sample::Ko26);
        // 말은 1.75초부터 6.5초까지다. 오래 쉰 뒤에 한 번, 잠깐 쉰 뒤에 한 번 더 말한다.
        let said = &samples::pcm(Sample::Ko10)[3 * SAMPLE_RATE / 2..7 * SAMPLE_RATE];
        for rest in [5, 1] {
            pcm.extend(vec![0.0; rest * SAMPLE_RATE]);
            pcm.extend(said);
        }
        Sound { pcm, piece, ended: Ended::Whole }
    }

    #[test]
    fn every_word_is_read_once_however_the_file_is_cut() {
        let total = sound(1).pcm.len() as u64;
        let mut first = Fake::default();
        assert_eq!(read(&mut sound(usize::MAX), &mut first), (Finish::Ended(Ended::Whole), total));
        assert_eq!(first.kept as u64, total);
        assert!(first.written.len() >= 2 && first.written.iter().all(|&(_, end)| end <= total));
        assert!(first.written.windows(2).all(|pair| pair[0].1 <= pair[1].0), "{:?}", first.written);
        // 3초 넘게 쉰 곳에서는 앞 구간을 함께 듣지 않는다.
        let gaps = first.written.windows(2).map(|pair| pair[1].0 - pair[0].1 <= NEAR);
        assert_eq!(first.near, std::iter::once(false).chain(gaps).collect::<Vec<_>>());
        assert!(first.near.contains(&true) && first.near[1..].contains(&false), "{:?}", first.written);
        for piece in [777, SAMPLE_RATE] {
            let mut desk = Fake::default();
            read(&mut sound(piece), &mut desk);
            assert_eq!((&desk.written, desk.kept), (&first.written, first.kept), "{piece}");
        }
    }

    #[test]
    fn reading_ahead_changes_nothing() {
        let mut first = Fake::default();
        read(&mut sound(SAMPLE_RATE), &mut first);
        for ended in [Ended::Whole, Ended::Cut, Ended::Unsure] {
            let mut ahead = Ahead::new(Box::new(Sound { ended, ..sound(SAMPLE_RATE) }));
            let mut desk = Fake::default();
            let config = Settings::default().vad_config();
            let (finish, _) = read_through(&mut ahead, &mut Vad::new(), &config, &mut desk).unwrap();
            assert_eq!((finish, &desk.written), (Finish::Ended(ended), &first.written));
            assert_eq!(ahead.read(&mut Vec::new()), Read::Done(ended));
        }
        // 다 읽지 않고 그만두면 푸는 스레드도 끝난다. 소리를 풀던 파일이 닫혀야 사본을 지울 수 있다.
        struct Endless(mpsc::Sender<()>);
        impl SoundSource for Endless {
            fn length_ms(&self) -> Option<u64> {
                None
            }
            fn read(&mut self, _: &mut Vec<f32>) -> Read {
                Read::More
            }
        }
        impl Drop for Endless {
            fn drop(&mut self) {
                self.0.send(()).unwrap();
            }
        }
        let (dropped, drops) = mpsc::channel();
        drop(Ahead::new(Box::new(Endless(dropped))));
        drops.recv_timeout(Duration::from_secs(60)).expect("the decoding thread ends");
    }

    #[test]
    fn a_segment_that_was_interrupted_is_read_again() {
        let mut whole = Fake::default();
        read(&mut sound(SAMPLE_RATE), &mut whole);
        let mut desk = Fake { interrupted: vec![false, true, true], ..Fake::default() };
        read(&mut sound(SAMPLE_RATE), &mut desk);
        assert_eq!(desk.written, whole.written);
        assert_eq!(desk.asked[..3], [desk.asked[0]; 3]);
        assert_eq!(desk.asked.len(), whole.asked.len() + 2);
    }

    #[test]
    fn packed_segments_are_written_one_by_one() {
        let mut apart = Fake::default();
        read(&mut sound(SAMPLE_RATE), &mut apart);
        let mut desk = Fake { packs: true, ..Fake::default() };
        read(&mut sound(SAMPLE_RATE), &mut desk);
        assert_eq!(desk.written, apart.written);
        assert!(desk.asked.len() < apart.asked.len(), "{:?} {:?}", desk.asked, apart.asked);
        assert_eq!(desk.asked.iter().sum::<usize>(), apart.asked.iter().sum::<usize>());
        assert!(desk.texts.iter().all(|text| !text.is_empty()));

        // 말하기 시작해 그만둔 묶음은 처음부터 다시 한다. 구간마다 다시 하던 도중이어도 같다.
        let fails = Some(12 * SAMPLE_RATE);
        let mut broken = Fake { packs: true, loses: fails, ..Fake::default() };
        read(&mut sound(SAMPLE_RATE), &mut broken);
        assert_eq!((&broken.written, &broken.texts.len()), (&apart.written, &apart.texts.len()));
        for before in 0..broken.asked.len() {
            let mut interrupted = vec![true];
            interrupted.extend(vec![false; before]);
            let mut desk = Fake { packs: true, loses: fails, interrupted, ..Fake::default() };
            read(&mut sound(SAMPLE_RATE), &mut desk);
            assert_eq!((&desk.written, &desk.texts), (&broken.written, &broken.texts), "{before}");
            // 다시 할 때 그만둔 시도에서 전사한 것을 앞에 한 말로 듣지 않는다.
            let first = desk.asked.iter().zip(&desk.near).filter(|(asked, _)| **asked == broken.asked[1]);
            assert!(first.into_iter().all(|(_, near)| !near), "{before}");
        }
    }

    #[test]
    fn a_long_silence_does_not_hold_back_what_was_said() {
        let quiet = || {
            let mut sound = sound(SAMPLE_RATE);
            sound.pcm.extend(vec![0.0; 40 * SAMPLE_RATE]);
            sound
        };
        let mut whole = Fake { packs: true, ..Fake::default() };
        read(&mut quiet(), &mut whole);
        // 다 풀기 전에 멈춰도 침묵 앞의 말은 이미 남아 있다.
        let waits = Some(quiet().pcm.len() / SAMPLE_RATE);
        let mut desk = Fake { packs: true, waits, ..Fake::default() };
        assert_eq!(read(&mut quiet(), &mut desk).0, Finish::Stopped);
        assert!(!desk.written.is_empty());
        assert_eq!(desk.written, whole.written);
    }

    #[test]
    fn a_stopped_or_broken_file_keeps_what_was_read() {
        let mut whole = Fake::default();
        read(&mut sound(SAMPLE_RATE), &mut whole);
        // 첫 구간을 쓴 뒤 다음 구간을 쓰기 전에 멈춘다.
        let mut desk = Fake { waits: Some(15), ..Fake::default() };
        let (finish, at) = read(&mut sound(SAMPLE_RATE), &mut desk);
        assert_eq!(finish, Finish::Stopped);
        assert_eq!(desk.written, whole.written[..desk.written.len()]);
        assert!(desk.written.last().is_none_or(|&(_, end)| end <= at));

        let mut cut = Sound { ended: Ended::Cut, ..sound(SAMPLE_RATE) };
        cut.pcm.truncate(12 * SAMPLE_RATE);
        let mut desk = Fake::default();
        assert_eq!(read(&mut cut, &mut desk), (Finish::Ended(Ended::Cut), 12 * SAMPLE_RATE as u64));
        // 말하는 도중에 끊겨도 거기까지의 말을 쓴다.
        assert!(desk.written.last().is_some_and(|&(_, end)| end <= 12 * SAMPLE_RATE as u64), "{:?}", desk.written);
    }

    /// 확정하는 모델을 쓸 수 없게 되면 전사 모델로 끝까지 받아쓴다. 사용자가 고른 모델이면 그만둔다.
    #[test]
    fn a_file_goes_on_without_the_model_that_was_not_picked() {
        let dir = tempfile::tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external) = (folder("files"), folder("external"));
        let dirs = platform::Dirs { files, external, models: folder("models"), native_libs: folder("libs") };
        let controller = Controller::start(dirs, "1.0.0");
        controller.settle();
        let goes_on = |chosen: Option<Model>, picked: bool| {
            // 기기에 없는 모델이라 열지 못한다.
            assert!(controller.open_chosen(catalog::DEFAULT).is_err() && !controller.chosen_is_closed());
            let mut work = Work {
                controller,
                record: 1,
                chosen,
                picked,
                listener: None,
                unheard: Vec::new(),
                tape: None,
                told: false,
                short: Some(Instant::now()),
            };
            let goes_on = work.go_on_without();
            (goes_on, work.chosen, work.short.is_some(), controller.chosen_is_closed())
        };
        let model = Some(catalog::DEFAULT);
        assert_eq!(goes_on(model, false), (true, None, false, true));
        assert_eq!(goes_on(model, true), (false, model, true, false));
        // 전사 모델까지 쓸 수 없으면 더 바꿀 것이 없다.
        assert_eq!(goes_on(None, false), (false, None, true, false));
    }

    #[test]
    fn only_a_lasting_shortage_stops_it() {
        let (start, mut since) = (Instant::now(), None);
        let after = |seconds| start + Duration::from_secs(seconds);
        assert!(!stays_short(&mut since, true, start) && !stays_short(&mut since, true, after(9)));
        assert!(!stays_short(&mut since, false, after(10)), "it was short only for a moment");
        assert!(!stays_short(&mut since, true, after(11)) && !stays_short(&mut since, true, after(20)));
        assert!(stays_short(&mut since, true, after(21)));
    }

    #[test]
    fn a_silent_file_writes_nothing() {
        let mut desk = Fake::default();
        let mut silent = Sound { pcm: vec![0.0; 5 * SAMPLE_RATE], piece: SAMPLE_RATE, ended: Ended::Whole };
        assert_eq!(read(&mut silent, &mut desk), (Finish::Ended(Ended::Whole), 5 * SAMPLE_RATE as u64));
        assert!(desk.written.is_empty() && desk.asked.is_empty());
    }

    #[test]
    fn a_file_whose_first_words_never_came_is_listed_by_its_name() {
        let (controller, dir) = crate::controller::session::tests::controller();
        let id = controller.reserve_record();
        assert!(controller.open_import(id, Origin { name: "회의.m4a".to_owned(), ..Origin::default() }));
        let mut tape = controller.make_import_tape(id).unwrap().unwrap();
        tape.append(&[0.5; SAMPLE_RATE]).unwrap();
        drop(tape);
        // 앱이 여기에서 끝났다.
        let records = crate::records::Records::open(&dir.path().join("files"));
        let listed: Vec<_> = records.summaries().iter().map(|s| (s.id, s.file, s.audio_ms, s.spoken_at)).collect();
        assert_eq!(listed, [(id, true, 1000, id)]);
        assert_eq!(records.load(id).unwrap().file.unwrap().name, "회의.m4a");
        // 다시 열어 채우면 그 파일의 기록이 된다.
        *controller.records.lock().unwrap() = records;
        controller.sessions.lock().unwrap().lose_file();
        assert_eq!(controller.share_again(id), Ok(id));
        let segment = Segment { state: SegmentState::Done, text: "네.".to_owned(), ..Segment::default() };
        assert!(controller.write_import(id, vec![segment], 1000, None));
        assert!(controller.end_import(id, |file| file.done = true, None));
        let saved = controller.saved_records().remove(0);
        assert_eq!((saved.id, saved.summary().file, saved.summary().again), (id, true, false));
        assert!(controller.records.lock().unwrap().usage.is_empty());
    }
}
